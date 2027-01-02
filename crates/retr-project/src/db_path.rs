//! Изолированные пути БД по языкам (`.retr/langs/<lang>/project.db`) и
//! lossless-совместимость со старой единой БД beta.1 (`.retr/project.db`).

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::SystemTime;

use rusqlite::{Connection, OptionalExtension};

use crate::error::Result;
use crate::sha256_bytes;

static CLONE_TMP_SEQ: AtomicU64 = AtomicU64::new(0);

fn is_windows_reserved_name(s: &str) -> bool {
    matches!(
        s,
        "con"
            | "prn"
            | "aux"
            | "nul"
            | "com1"
            | "com2"
            | "com3"
            | "com4"
            | "com5"
            | "com6"
            | "com7"
            | "com8"
            | "com9"
            | "lpt1"
            | "lpt2"
            | "lpt3"
            | "lpt4"
            | "lpt5"
            | "lpt6"
            | "lpt7"
            | "lpt8"
            | "lpt9"
    )
}

/// Нормализует имя целевого языка в безопасное и детерминированное имя подкаталога.
pub fn normalize_lang_slug(target_lang: &str) -> String {
    let trimmed = target_lang.trim();
    if trimmed.is_empty() {
        return "default".to_string();
    }
    let lower = trimmed.to_lowercase();
    let is_plain_ascii = lower.len() <= 64
        && !is_windows_reserved_name(&lower)
        && lower
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-');
    if is_plain_ascii {
        return lower;
    }

    let safe_prefix: String = lower
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' || c == '-' {
                c
            } else {
                '_'
            }
        })
        .take(32)
        .collect();
    let prefix = safe_prefix.trim_matches('_');
    let prefix = if prefix.is_empty() || is_windows_reserved_name(prefix) {
        "lang"
    } else {
        prefix
    };
    let digest = sha256_bytes(lower.as_bytes());
    format!("{prefix}_{}", &digest[..8])
}

/// Исторический путь БД из `1.0.0-beta.1`: `<game_root>/.retr/project.db`.
pub fn legacy_project_db_path(game_root: &Path) -> PathBuf {
    game_root.join(".retr").join("project.db")
}

/// Изолированный путь БД для конкретного языка: `<game_root>/.retr/langs/<slug>/project.db`.
pub fn project_db_path_for_lang(game_root: &Path, target_lang: &str) -> PathBuf {
    game_root
        .join(".retr")
        .join("langs")
        .join(normalize_lang_slug(target_lang))
        .join("project.db")
}

/// Файл-маркер последнего активного языка проекта: `<game_root>/.retr/last_lang`.
pub fn last_lang_marker_path(game_root: &Path) -> PathBuf {
    game_root.join(".retr").join("last_lang")
}

/// Читает сохранённый последний язык проекта (если есть).
pub fn read_last_lang(game_root: &Path) -> Option<String> {
    let raw = std::fs::read_to_string(last_lang_marker_path(game_root)).ok()?;
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_string())
    }
}

fn source_lang_marker_path(game_root: &Path) -> PathBuf {
    game_root.join(".retr").join("source_lang")
}

/// Код языка оригинала. Он один на игру, поэтому лежит рядом с базами языков, а не в них.
pub fn read_source_lang(game_root: &Path) -> Option<String> {
    let raw = std::fs::read_to_string(source_lang_marker_path(game_root)).ok()?;
    let code = raw.trim();
    (!code.is_empty()).then(|| code.to_string())
}

/// `None`: язык оригинала определяет модель.
pub fn write_source_lang(game_root: &Path, code: Option<&str>) -> Result<()> {
    let path = source_lang_marker_path(game_root);
    match code.map(str::trim).filter(|c| !c.is_empty()) {
        Some(code) => {
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent)?;
            }
            std::fs::write(path, code)?;
        }
        None if path.exists() => std::fs::remove_file(path)?,
        None => {}
    }
    Ok(())
}

/// Сохраняет последний открытый/подготовленный язык проекта.
pub fn write_last_lang(game_root: &Path, target_lang: &str) -> Result<()> {
    let trimmed = target_lang.trim();
    if trimmed.is_empty() {
        return Ok(());
    }
    let path = last_lang_marker_path(game_root);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(path, trimmed)?;
    Ok(())
}

/// Читает `project_meta.target_lang` из существующей SQLite БД без изменения её схемы/данных.
pub fn peek_db_target_lang(db_path: &Path) -> Option<String> {
    if !db_path.is_file() {
        return None;
    }
    let conn = Connection::open(db_path).ok()?;
    let _ = conn.busy_timeout(std::time::Duration::from_millis(2000));
    let val: Option<String> = conn
        .query_row(
            "SELECT value FROM project_meta WHERE key = 'target_lang'",
            [],
            |r| r.get(0),
        )
        .optional()
        .ok()
        .flatten();
    val.map(|s| s.trim().to_string()).filter(|s| !s.is_empty())
}

/// Проверяет, есть ли у проекта хотя бы одна языковая БД или legacy-БД beta.1.
pub fn has_any_project_db(game_root: &Path) -> bool {
    if legacy_project_db_path(game_root).is_file() {
        return true;
    }
    let langs_dir = game_root.join(".retr").join("langs");
    let Ok(rd) = std::fs::read_dir(&langs_dir) else {
        return false;
    };
    for entry in rd.flatten() {
        if entry.file_type().map(|t| t.is_dir()).unwrap_or(false)
            && entry.path().join("project.db").is_file()
        {
            return true;
        }
    }
    false
}

/// Ищет существующую БД для `target_lang` без создания новой и без миграции.
/// Используется для чтения сводки в списке недавних проектов и инспекции.
pub fn find_existing_db_path_for_lang(game_root: &Path, target_lang: &str) -> Option<PathBuf> {
    let lang_db = project_db_path_for_lang(game_root, target_lang);
    if lang_db.is_file() {
        return Some(lang_db);
    }
    let legacy_db = legacy_project_db_path(game_root);
    if legacy_db.is_file() {
        if let Some(saved_lang) = peek_db_target_lang(&legacy_db) {
            if saved_lang.eq_ignore_ascii_case(target_lang.trim()) {
                return Some(legacy_db);
            }
        }
    }
    None
}

/// Определяет сохранённый язык проекта: маркер `.retr/last_lang`, затем legacy beta.1 БД,
/// затем самую свежую БД в `.retr/langs/*/project.db`.
pub fn detect_saved_target_lang(game_root: &Path) -> Option<String> {
    if let Some(last) = read_last_lang(game_root) {
        return Some(last);
    }
    if let Some(legacy_lang) = peek_db_target_lang(&legacy_project_db_path(game_root)) {
        return Some(legacy_lang);
    }
    let langs_dir = game_root.join(".retr").join("langs");
    let Ok(rd) = std::fs::read_dir(&langs_dir) else {
        return None;
    };
    let mut best: Option<(SystemTime, String)> = None;
    for entry in rd.flatten() {
        let db_path = entry.path().join("project.db");
        if !db_path.is_file() {
            continue;
        }
        let Some(lang) = peek_db_target_lang(&db_path) else {
            continue;
        };
        let mtime = std::fs::metadata(&db_path)
            .and_then(|m| m.modified())
            .unwrap_or(SystemTime::UNIX_EPOCH);
        if best.as_ref().map_or(true, |(best_t, _)| mtime > *best_t) {
            best = Some((mtime, lang));
        }
    }
    best.map(|(_, lang)| lang)
}

/// Lossless-клонирование существующей SQLite БД (включая все кадры WAL) в `dest_db_path`
/// без изменения и без удаления исходного файла.
fn clone_sqlite_db_lossless(src_db_path: &Path, dest_db_path: &Path) -> Result<()> {
    let parent = dest_db_path
        .parent()
        .ok_or_else(|| std::io::Error::other("invalid destination db path"))?;
    std::fs::create_dir_all(parent)?;

    let seq = CLONE_TMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp_path = parent.join(format!(".migrate_{}_{seq}.db", std::process::id()));
    if tmp_path.exists() {
        let _ = std::fs::remove_file(&tmp_path);
    }

    let src_conn = Connection::open(src_db_path)?;
    src_conn.busy_timeout(std::time::Duration::from_millis(5000))?;
    let tmp_str = tmp_path.to_string_lossy().into_owned();
    if let Err(err) = src_conn.execute("VACUUM INTO ?1", [&tmp_str]) {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(err.into());
    }
    drop(src_conn);

    if let Err(err) = std::fs::rename(&tmp_path, dest_db_path) {
        if dest_db_path.is_file() {
            // Другой поток/процесс уже успел завершить миграцию — не перезаписываем.
            let _ = std::fs::remove_file(&tmp_path);
            return Ok(());
        }
        let _ = std::fs::remove_file(&tmp_path);
        return Err(err.into());
    }
    Ok(())
}

/// Возвращает путь к изолированной языковой БД `.retr/langs/<slug>/project.db`.
/// Если этой БД ещё нет, но существует legacy `.retr/project.db` из beta.1 с тем же `target_lang`,
/// выполняет lossless-копирование (с учётом WAL) и оставляет исходный `.retr/project.db` нетронутым.
pub fn ensure_lang_db_path(game_root: &Path, target_lang: &str) -> Result<PathBuf> {
    let lang_db = project_db_path_for_lang(game_root, target_lang);
    if lang_db.is_file() {
        return Ok(lang_db);
    }

    let legacy_db = legacy_project_db_path(game_root);
    if legacy_db.is_file() {
        if let Some(legacy_lang) = peek_db_target_lang(&legacy_db) {
            if legacy_lang.eq_ignore_ascii_case(target_lang.trim()) {
                clone_sqlite_db_lossless(&legacy_db, &lang_db)?;
                return Ok(lang_db);
            }
        }
    }

    if let Some(parent) = lang_db.parent() {
        std::fs::create_dir_all(parent)?;
    }
    Ok(lang_db)
}
