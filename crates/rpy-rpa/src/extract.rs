//! Извлечение файлов из RPA-архива.
//!
//! Файлы пишутся по путям из индекса относительно папки, в которой лежит архив
//! (аналог запуска `unrpa` с CWD = папка архива, как в legacy). Существующие файлы
//! пропускаются, если не задан `force`. После успешного извлечения создаётся маркер
//! `<имя-архива>.extracted_by_rpyedit` (совместимость с legacy 1:1).

use std::collections::BTreeMap;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Component, Path, PathBuf};

use crate::error::RpaError;
use crate::header;

/// Отчёт об извлечении одного архива.
#[derive(Debug, Default)]
pub struct ExtractReport {
    /// Записано файлов.
    pub extracted: usize,
    /// Пропущено (уже существуют, без force).
    pub skipped: usize,
    /// Ошибки по отдельным файлам (`"path: причина"`).
    pub errors: Vec<String>,
    /// Архив уже распакован ранее (маркер найден, force не задан).
    pub already_extracted: bool,
}

impl ExtractReport {
    pub fn is_ok(&self) -> bool {
        self.errors.is_empty()
    }
}

/// Маркер распаковки: `<archive>.rpa.extracted_by_rpyedit` рядом с архивом
/// (legacy: `rpa_path.with_suffix(rpa_path.suffix + '.extracted_by_rpyedit')`).
pub fn marker_path(archive: &Path) -> PathBuf {
    let mut name = archive
        .file_name()
        .map(|s| s.to_os_string())
        .unwrap_or_default();
    name.push(".extracted_by_rpyedit");
    match archive.parent() {
        Some(parent) => parent.join(name),
        None => PathBuf::from(name),
    }
}

/// Существует ли маркер распаковки архива.
pub fn is_extracted(archive: &Path) -> bool {
    marker_path(archive).is_file()
}

#[cold]
fn tracing_marker_warn(archive: &Path, e: &std::io::Error) {
    // rpy-rpa не зависит от tracing; предупреждение печатаем в stderr —
    // отсутствие маркера не делает распаковку неуспешной.
    eprintln!(
        "rpy-rpa: не удалось создать маркер {}: {e}",
        marker_path(archive).display()
    );
}

/// Нормализует путь из индекса в относительный путь ФС.
/// Отклоняет абсолютные пути и выхода за пределы корня (`..`).
fn normalize_entry_path(raw: &str) -> Result<PathBuf, RpaError> {
    let normalized = raw.replace('\\', "/");
    let mut out = PathBuf::new();
    let mut depth: i32 = 0;
    for part in normalized.split('/') {
        if part.is_empty() || part == "." {
            continue;
        }
        if part == ".." {
            depth -= 1;
            if depth < 0 {
                return Err(RpaError::Corrupt(format!(
                    "путь в индексе выходит за пределы архива: {raw:?}"
                )));
            }
            continue;
        }
        // Запрет абсолютных/дисковых путей внутри компонентов.
        if part.contains(':') {
            return Err(RpaError::Corrupt(format!(
                "недопустимый компонент пути в индексе: {raw:?}"
            )));
        }
        depth += 1;
        out.push(part);
    }
    if out.as_os_str().is_empty() {
        return Err(RpaError::Corrupt(format!("пустой путь в индексе: {raw:?}")));
    }
    // Финальная проверка: только Normal-компоненты.
    for c in out.components() {
        if !matches!(c, Component::Normal(_)) {
            return Err(RpaError::Corrupt(format!(
                "недопустимый путь в индексе: {raw:?}"
            )));
        }
    }
    Ok(out)
}

/// Извлекает архив в его собственную папку.
///
/// - `force = true` — перезаписывать существующие файлы и игнорировать маркер.
pub fn extract_archive(archive: &Path, force: bool) -> Result<ExtractReport, RpaError> {
    let dest = archive.parent().map(Path::to_path_buf).unwrap_or_default();
    let marker = marker_path(archive);
    extract_archive_impl(archive, &dest, &marker, None, force)
}

/// Извлекает архив в произвольную изолированную папку (например `<game_root>/.retr/cache/unpacked`),
/// не замусоривая исходную папку `game/`. Если задан `only_extensions` (в нижнем регистре без точки,
/// напр. `&["rpyc", "rpy"]`), извлекаются только файлы с указанными расширениями.
pub fn extract_archive_to(
    archive: &Path,
    dest_dir: &Path,
    marker_file: &Path,
    only_extensions: Option<&[&str]>,
    force: bool,
) -> Result<ExtractReport, RpaError> {
    extract_archive_impl(archive, dest_dir, marker_file, only_extensions, force)
}

fn extract_archive_impl(
    archive: &Path,
    dest_dir: &Path,
    marker_file: &Path,
    only_extensions: Option<&[&str]>,
    force: bool,
) -> Result<ExtractReport, RpaError> {
    if !force && marker_file.is_file() {
        return Ok(ExtractReport {
            already_extracted: true,
            ..Default::default()
        });
    }

    let mut file = File::open(archive)?;
    let header = header::open_archive(&mut file)?;

    std::fs::create_dir_all(dest_dir)?;
    let canon_dest = std::fs::canonicalize(dest_dir)?;

    let mut report = ExtractReport::default();
    // BTreeMap — детерминированный порядок извлечения.
    let entries: BTreeMap<&String, &header::RpaEntry> = header.index.iter().collect();

    for (raw_path, entry) in entries {
        let rel = match normalize_entry_path(raw_path) {
            Ok(rel) => rel,
            Err(e) => {
                report.errors.push(format!("{raw_path}: {e}"));
                continue;
            }
        };
        if let Some(exts) = only_extensions {
            let matches_ext = rel
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| exts.iter().any(|want| e.eq_ignore_ascii_case(want)));
            if !matches_ext {
                report.skipped += 1;
                continue;
            }
        }
        let target = match verify_contained_target(dest_dir, &canon_dest, &rel) {
            Ok(t) => t,
            Err(e) => {
                report.errors.push(format!("{raw_path}: {e}"));
                continue;
            }
        };
        if target.exists() && !force {
            report.skipped += 1;
            continue;
        }
        if let Err(e) = extract_entry(&mut file, entry, &target, &canon_dest) {
            report.errors.push(format!("{raw_path}: {e}"));
            continue;
        }
        report.extracted += 1;
    }

    if report.is_ok() {
        if let Some(parent) = marker_file.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        if let Err(e) = File::create(marker_file) {
            tracing_marker_warn(marker_file, &e);
        }
    }
    Ok(report)
}

/// Проверяет, что ни один существующий сегмент пути (включая сам target) не является symlink'ом,
/// чтобы распаковка не могла выйти за пределы `canon_dest`.
fn verify_contained_target(
    dest_dir: &Path,
    canon_dest: &Path,
    rel: &Path,
) -> Result<PathBuf, RpaError> {
    let mut cur = dest_dir.to_path_buf();
    for comp in rel.components() {
        cur.push(comp);
        if let Ok(meta) = std::fs::symlink_metadata(&cur) {
            if meta.file_type().is_symlink() {
                return Err(RpaError::Corrupt(format!(
                    "symlink на пути извлечения запрещён: {}",
                    cur.display()
                )));
            }
        }
    }
    if let Some(parent) = cur.parent() {
        if parent.exists() {
            let canon_parent = std::fs::canonicalize(parent)?;
            if !canon_parent.starts_with(canon_dest) {
                return Err(RpaError::Corrupt(format!(
                    "путь извлечения выходит за пределы каталога назначения: {}",
                    cur.display()
                )));
            }
        }
    }
    Ok(cur)
}

fn extract_entry(
    file: &mut File,
    entry: &header::RpaEntry,
    target: &Path,
    canon_dest: &Path,
) -> Result<(), RpaError> {
    static TMP_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

    let parent = target.parent().ok_or_else(|| {
        RpaError::Corrupt(format!("некорректный путь файла: {}", target.display()))
    })?;
    std::fs::create_dir_all(parent)?;
    let canon_parent = std::fs::canonicalize(parent)?;
    if !canon_parent.starts_with(canon_dest) {
        return Err(RpaError::Corrupt(format!(
            "каталог извлечения выходит за пределы назначения: {}",
            parent.display()
        )));
    }
    if let Ok(meta) = std::fs::symlink_metadata(target) {
        if meta.file_type().is_symlink() {
            return Err(RpaError::Corrupt(format!(
                "целевой файл является symlink'ом: {}",
                target.display()
            )));
        }
    }

    let seq = TMP_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let fname = target
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("entry");
    let tmp_path = parent.join(format!(".{fname}.rpa_tmp_{}_{seq}", std::process::id()));

    let write_res: Result<(), RpaError> = (|| {
        let mut out = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&tmp_path)?;
        // Файл = конкатенация сегментов: prefix_i + [offset_i .. offset_i+length_i].
        for segment in &entry.segments {
            if !segment.prefix.is_empty() {
                out.write_all(&segment.prefix)?;
            }
            file.seek(SeekFrom::Start(segment.offset))?;
            copy_exact(file, &mut out, segment.length)?;
        }
        out.flush()?;
        Ok(())
    })();

    if let Err(err) = write_res {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(err);
    }

    if let Err(err) = std::fs::rename(&tmp_path, target) {
        // На Windows rename поверх существующего файла (force=true) может потребовать remove + rename.
        if target.exists() {
            let _ = std::fs::remove_file(target);
            if let Err(err2) = std::fs::rename(&tmp_path, target) {
                let _ = std::fs::remove_file(&tmp_path);
                return Err(err2.into());
            }
        } else {
            let _ = std::fs::remove_file(&tmp_path);
            return Err(err.into());
        }
    }
    Ok(())
}

/// Копирует ровно `len` байт (ошибка при преждевременном EOF).
fn copy_exact<R: Read, W: Write>(r: &mut R, w: &mut W, len: u64) -> Result<(), RpaError> {
    let mut buf = vec![0u8; 64 * 1024];
    let mut remaining = len;
    while remaining > 0 {
        let want = buf.len().min(remaining as usize);
        let n = r.read(&mut buf[..want])?;
        if n == 0 {
            return Err(RpaError::Corrupt(format!(
                "неожиданный EOF: не хватает {} байт данных",
                remaining
            )));
        }
        w.write_all(&buf[..n])?;
        remaining -= n as u64;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn marker_path_matches_legacy() {
        let p = Path::new("/proj/game/archive.rpa");
        assert_eq!(
            marker_path(p),
            PathBuf::from("/proj/game/archive.rpa.extracted_by_rpyedit")
        );
    }

    #[test]
    fn normalize_rejects_escape_and_absolute() {
        assert!(normalize_entry_path("game/script.rpy").is_ok());
        assert!(normalize_entry_path("game\\tl\\ru.rpy").is_ok());
        assert!(normalize_entry_path("../evil.rpy").is_err());
        assert!(normalize_entry_path("game/../../evil.rpy").is_err());
        assert!(normalize_entry_path("C:/evil.rpy").is_err());
        assert!(normalize_entry_path("").is_err());
        assert!(normalize_entry_path("./a/./b.rpy").is_ok());
    }

    #[test]
    fn truncated_archive_does_not_leave_partial_output_file() {
        let root = std::env::temp_dir().join(format!(
            "retr-rpa-trunc-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&root).unwrap();
        let archive_path = root.join("bad.rpa");
        let dest = root.join("out");
        let marker = root.join("bad.marker");

        // Создаём короткий файл-архив и передаём в extract_entry завышенную длину сегмента (имитация битого индекса).
        std::fs::write(&archive_path, b"tiny-rpa-body").unwrap();
        std::fs::create_dir_all(&dest).unwrap();
        let canon_dest = std::fs::canonicalize(&dest).unwrap();
        let mut f = File::open(&archive_path).unwrap();
        let bad_entry = header::RpaEntry {
            segments: vec![header::RpaSegment {
                offset: 0,
                length: 1024 * 1024, // больше размера файла -> EOF
                prefix: b"partial".to_vec(),
            }],
        };
        let target = dest.join("script.rpy");
        let err = extract_entry(&mut f, &bad_entry, &target, &canon_dest).unwrap_err();
        assert!(matches!(err, RpaError::Corrupt(_)));
        assert!(
            !target.exists(),
            "при ошибке извлечения не должен оставаться усечённый файл"
        );
        let _ = marker;
        std::fs::remove_dir_all(&root).ok();
    }
}
