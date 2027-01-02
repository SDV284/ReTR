//! Подготовка проекта: распаковка `.rpa` (нативно, rpy-rpa) и декомпиляция
//! `.rpyc` (sidecar unrpyc). Отчёт совместим по смыслу с legacy
//! `project_utils.prepare_project_files` (Фаза 3).

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde::Serialize;
use tokio::sync::Semaphore;
use tokio::task::JoinSet;
use tokio_util::sync::CancellationToken;

use crate::error::AppError;
use crate::sidecar;

/// Таймаут на весь проект.
pub const PROJECT_TIMEOUT: Duration = Duration::from_secs(15 * 60);

/// Отчёт подготовки (PrepReport).
#[derive(Clone, Debug, Default, Serialize)]
pub struct PrepReport {
    pub rpa_processed: usize,
    pub rpa_skipped: usize,
    pub rpa_errors: usize,
    pub rpa_error_details: Vec<String>,
    pub rpyc_processed: usize,
    pub rpyc_skipped: usize,
    pub rpyc_errors: usize,
    pub rpyc_error_details: Vec<String>,
    /// Нативная распаковка RPA всегда доступна.
    pub unrpa_available: bool,
    pub unrpyc_available: bool,
    pub duration_ms: u64,
}

/// Параметры подготовки.
#[derive(Clone, Debug)]
pub struct PrepareConfig {
    /// Переизвлекать/передекомпилировать независимо от маркеров и `.rpy`.
    pub force: bool,
    /// Путь к бинарнику unrpyc; None — декомпиляция недоступна.
    pub unrpyc_bin: Option<PathBuf>,
    /// Параллельность декомпиляции (min(cpus, 4)).
    pub parallelism: usize,
    pub file_timeout: Duration,
    pub total_timeout: Duration,
}

impl PrepareConfig {
    pub fn resolve(force: bool) -> Self {
        let cpus = std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(1);
        Self {
            force,
            unrpyc_bin: sidecar::resolve_unrpyc_bin(),
            parallelism: cpus.clamp(1, 4),
            file_timeout: sidecar::FILE_TIMEOUT,
            total_timeout: PROJECT_TIMEOUT,
        }
    }
}

/// Колбэк прогресса: (done, total, message).
pub type ProgressSink = Arc<dyn Fn(usize, usize, Option<String>) + Send + Sync>;

/// Рекурсивный сбор файлов по расширению. Пропускает скрытые папки и `skip_dirs`.
fn collect_files(root: &Path, ext: &str, skip_dirs: &[&str]) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let is_dir = entry.file_type().map(|t| t.is_dir()).unwrap_or(false);
            if is_dir {
                let name = entry.file_name();
                let name = name.to_string_lossy();
                if name.starts_with('.') || skip_dirs.contains(&name.as_ref()) {
                    continue;
                }
                stack.push(path);
            } else if path
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case(ext))
            {
                out.push(path);
            }
        }
    }
    out.sort();
    out
}

fn file_label(path: &Path) -> String {
    path.file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.display().to_string())
}

fn push_detail(details: &mut Vec<String>, detail: String) {
    // Деталей в отчёте держим разумный лимит (фронт показывает ≤10).
    if details.len() < 100 {
        details.push(detail);
    }
}

/// Основная логика подготовки. Не требует Tauri-рантайма — события шлёт
/// вызывающий через `on_progress`, а `job://finished` эмитит команда.
pub async fn prepare_project(
    root: &Path,
    cfg: &PrepareConfig,
    cancel: CancellationToken,
    on_progress: ProgressSink,
) -> PrepReport {
    let started = Instant::now();
    let mut report = PrepReport {
        unrpa_available: true,
        unrpyc_available: cfg.unrpyc_bin.is_some(),
        ..Default::default()
    };

    let rpa_files = collect_files(root, "rpa", &[]);
    let mut done = 0usize;

    // --- Этап 1: RPA (последовательно — архивов мало, они большие). ---
    // ВАЖНО: .rpyc собираем строго ПОСЛЕ распаковки .rpa, чтобы распакованные
    // из архивов .rpyc декомпилировались в этот же запуск (а не со второго раза).
    let rpa_total = rpa_files.len();
    for rpa in &rpa_files {
        if cancel.is_cancelled() {
            break;
        }
        let label = file_label(rpa);
        let force = cfg.force;
        let path = rpa.clone();
        let result = tokio::task::spawn_blocking(move || rpy_rpa::extract_archive(&path, force))
            .await
            .map_err(|e| AppError::Internal(format!("spawn_blocking: {e}")));
        match result {
            Ok(Ok(rep)) if rep.already_extracted => report.rpa_skipped += 1,
            Ok(Ok(rep)) if rep.is_ok() => report.rpa_processed += 1,
            Ok(Ok(rep)) => {
                report.rpa_errors += 1;
                push_detail(
                    &mut report.rpa_error_details,
                    format!("{label}: {}", rep.errors.join("; ")),
                );
            }
            Ok(Err(e)) => {
                report.rpa_errors += 1;
                push_detail(&mut report.rpa_error_details, format!("{label}: {e}"));
            }
            Err(e) => {
                report.rpa_errors += 1;
                push_detail(&mut report.rpa_error_details, format!("{label}: {e}"));
            }
        }
        done += 1;
        on_progress(done, rpa_total, Some(label));
    }

    if cancel.is_cancelled() {
        report.duration_ms = started.elapsed().as_millis() as u64;
        return report;
    }

    // --- Этап 2: сбор и пакетная декомпиляция .rpyc (уже с учётом распакованных из RPA). ---
    let rpyc_files = collect_files(root, "rpyc", &["__pycache__"]);
    let rpyc_skipped_existing: Vec<&PathBuf> = rpyc_files
        .iter()
        .filter(|p| !cfg.force && p.with_extension("rpy").exists())
        .collect();
    let rpyc_to_do: Vec<PathBuf> = rpyc_files
        .iter()
        .filter(|p| cfg.force || !p.with_extension("rpy").exists())
        .cloned()
        .collect();
    report.rpyc_skipped += rpyc_skipped_existing.len();

    let total = rpa_total + rpyc_to_do.len();
    if !rpyc_to_do.is_empty() {
        let Some(bin) = cfg.unrpyc_bin.clone() else {
            report.rpyc_errors += rpyc_to_do.len();
            push_detail(
                &mut report.rpyc_error_details,
                "unrpyc sidecar недоступен: файлы .rpyc не декомпилированы".to_string(),
            );
            report.duration_ms = started.elapsed().as_millis() as u64;
            return report;
        };

        // Разбиваем файлы на батчи (до 16 файлов на процесс), чтобы не распаковывать
        // PyInstaller --onefile на каждый .rpyc отдельно.
        let parallelism = cfg.parallelism.max(1);
        let chunk_size = rpyc_to_do.len().div_ceil(parallelism).clamp(1, 16);
        let chunks: Vec<Vec<PathBuf>> = rpyc_to_do.chunks(chunk_size).map(|c| c.to_vec()).collect();
        let done_counter = Arc::new(std::sync::atomic::AtomicUsize::new(done));
        let semaphore = Arc::new(Semaphore::new(parallelism));
        type FileOutcome = (PathBuf, Result<sidecar::SidecarLine, AppError>);
        type BatchOutcome = Result<Vec<FileOutcome>, (Vec<PathBuf>, AppError)>;

        let mut set: JoinSet<BatchOutcome> = JoinSet::new();

        for chunk in chunks {
            let sem = semaphore.clone();
            let token = cancel.clone();
            let bin = bin.clone();
            let timeout = cfg.file_timeout;
            let progress = on_progress.clone();
            let counter = done_counter.clone();
            set.spawn(async move {
                let permit = sem.acquire_owned().await;
                let _permit = match permit {
                    Ok(p) => p,
                    Err(_) => {
                        return Err((chunk, AppError::Internal("semaphore closed".to_string())));
                    }
                };
                if token.is_cancelled() {
                    return Err((chunk, AppError::Cancelled("cancelled".to_string())));
                }
                match sidecar::decompile_batch(&bin, &chunk, timeout, |path, _| {
                    let cur = counter.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1;
                    progress(cur, total, Some(file_label(path)));
                })
                .await
                {
                    Ok(res) => Ok(res),
                    Err(e) => Err((chunk, e)),
                }
            });
        }

        let mut timed_out = false;
        let collect = async {
            while let Some(joined) = set.join_next().await {
                if cancel.is_cancelled() {
                    set.abort_all();
                    break;
                }
                match joined {
                    Ok(Ok(batch_results)) => {
                        for (path, res) in batch_results {
                            match res {
                                Ok(line) if line.is_ok() => report.rpyc_processed += 1,
                                Ok(line) if line.is_skipped() => report.rpyc_skipped += 1,
                                Ok(line) => {
                                    report.rpyc_errors += 1;
                                    let err = line.error.unwrap_or_else(|| line.status.clone());
                                    push_detail(
                                        &mut report.rpyc_error_details,
                                        format!("{}: {err}", file_label(&path)),
                                    );
                                }
                                Err(AppError::Cancelled(_)) => {}
                                Err(e) => {
                                    report.rpyc_errors += 1;
                                    push_detail(
                                        &mut report.rpyc_error_details,
                                        format!("{}: {e}", file_label(&path)),
                                    );
                                }
                            }
                        }
                    }
                    Ok(Err((_, AppError::Cancelled(_)))) => {}
                    Ok(Err((chunk, e))) => {
                        report.rpyc_errors += chunk.len();
                        push_detail(
                            &mut report.rpyc_error_details,
                            format!("sidecar batch: {e}"),
                        );
                    }
                    Err(e) => {
                        report.rpyc_errors += 1;
                        push_detail(&mut report.rpyc_error_details, format!("join error: {e}"));
                    }
                }
            }
        };
        if tokio::time::timeout(cfg.total_timeout, collect)
            .await
            .is_err()
        {
            timed_out = true;
            set.abort_all();
        }
        if timed_out {
            let remaining = set.len();
            report.rpyc_errors += remaining;
            push_detail(
                &mut report.rpyc_error_details,
                format!(
                    "таймаут подготовки проекта ({} мин): осталось батчей — {remaining}",
                    cfg.total_timeout.as_secs() / 60
                ),
            );
        }
    }

    report.duration_ms = started.elapsed().as_millis() as u64;
    report
}

/// Отчёт нового `tl`-конвейера ReTR:
/// изолированная распаковка `.rpa` в `.retr/cache/unpacked/` → `retr-unrpyc --generate-tl` → SQLite `.retr/project.db`.
#[derive(Clone, Debug, Default, Serialize)]
pub struct TlPrepReport {
    pub rpa_processed: usize,
    pub rpa_skipped: usize,
    pub rpa_errors: usize,
    pub rpyc_processed: usize,
    pub rpyc_skipped: usize,
    pub rpyc_errors: usize,
    pub dialogues_added: usize,
    pub strings_added: usize,
    pub import_report: retr_project::ImportReport,
    pub overview: retr_project::ProjectOverview,
    pub errors: Vec<String>,
    pub duration_ms: u64,
}

fn rel_posix_under(root: &Path, path: &Path) -> String {
    path.strip_prefix(root)
        .unwrap_or(path)
        .to_string_lossy()
        .replace('\\', "/")
}

/// Итоговый импорт после генерации; отчёт включает сверку, сделанную до неё.
fn import_after(
    db: &mut retr_project::ProjectDb,
    tl_dir: &Path,
    context_path: Option<&Path>,
    pre_import: Option<retr_project::ImportReport>,
    missing_before: usize,
) -> retr_project::Result<retr_project::ImportReport> {
    let mut report = db.import_tl_dir(tl_dir, context_path)?;
    if let Some(pre) = pre_import {
        report.files_updated += pre.files_updated;
        report.entries_inserted += pre.entries_inserted;
        report.entries_updated += pre.entries_updated;
    }
    // Блоки, которые генерация вернула на место, исчезнувшими не считаем.
    report.entries_missing = db.missing_entries_count()?.saturating_sub(missing_before);
    Ok(report)
}

/// Отпечаток архива: у новой версии игры другой размер или время изменения.
fn archive_stamp(rpa: &Path) -> String {
    let Ok(meta) = std::fs::metadata(rpa) else {
        return String::new();
    };
    let mtime = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_nanos());
    format!("{}:{mtime}", meta.len())
}

/// Распакованные скрипты устарели, если любой извлечённый архив с тех пор заменён или удалён.
/// Отметки прежних версий ReTR пустые и тоже считаются устаревшими.
fn unpacked_cache_is_stale(markers_dir: &Path, current: &[(PathBuf, String)]) -> bool {
    collect_files(markers_dir, "extracted", &[])
        .iter()
        .any(|marker| {
            let saved = std::fs::read_to_string(marker).unwrap_or_default();
            !current
                .iter()
                .any(|(path, stamp)| path == marker && *stamp == saved)
        })
}

fn reset_dir(dir: &Path) -> Result<(), AppError> {
    std::fs::remove_dir_all(dir)
        .and_then(|()| std::fs::create_dir_all(dir))
        .map_err(|e| AppError::Internal(format!("{}: {e}", dir.display())))
}

/// Полный цикл импорта игры без замусоривания `game/`:
/// 1. Извлекает скрипты (`.rpyc`/`.rpy`) из `.rpa` в `<game_root>/.retr/cache/unpacked/` (маркеры в `.retr/cache/markers/`).
/// 2. Собирает overlay-манифест `.rpyc` (`game/` поверх `.retr/cache/unpacked/`, пропуская `tl/`).
/// 3. Прогоняет `.rpyc` через `retr-unrpyc --generate-tl <lang> --out <game>/tl/<lang> --context-out .retr/cache/context.json`
///    с merge-семантикой (существующие переводы не затираются).
/// 4. Импортирует `game/tl/<lang>/*.rpy` + `context.json` в `<game_root>/.retr/project.db` и прогоняет `retr-qa`.
pub async fn prepare_tl_project(
    game_root: &Path,
    target_lang: &str,
    cfg: &PrepareConfig,
    cancel: CancellationToken,
    on_progress: ProgressSink,
) -> Result<TlPrepReport, AppError> {
    let started = Instant::now();
    let mut report = TlPrepReport::default();

    let game_dir = if game_root.join("game").is_dir() {
        game_root.join("game")
    } else {
        game_root.to_path_buf()
    };
    let retr_dir = game_root.join(".retr");
    let unpacked_dir = retr_dir.join("cache").join("unpacked");
    let markers_dir = retr_dir.join("cache").join("markers");
    let context_path = retr_dir.join("cache").join("context.json");
    let manifest_path = retr_dir.join("cache").join("rpyc_manifest.json");
    let tl_dir = game_dir.join("tl").join(target_lang);
    let db_path = retr_project::ensure_lang_db_path(game_root, target_lang)
        .map_err(|e| AppError::Internal(e.to_string()))?;
    let _ = retr_project::write_last_lang(game_root, target_lang);
    let source_lang = retr_project::read_source_lang(game_root).unwrap_or_default();

    std::fs::create_dir_all(&unpacked_dir).map_err(|e| AppError::Internal(e.to_string()))?;
    std::fs::create_dir_all(&markers_dir).map_err(|e| AppError::Internal(e.to_string()))?;
    std::fs::create_dir_all(&tl_dir).map_err(|e| AppError::Internal(e.to_string()))?;

    // --- Шаг 1: изолированная распаковка скриптов из .rpa в .retr/cache/unpacked/ ---
    const SCRIPT_EXTS: &[&str] = &["rpyc", "rpy", "rpymc", "rpym"];
    let rpa_files = collect_files(&game_dir, "rpa", &[]);
    let rpa_markers: Vec<(PathBuf, String)> = rpa_files
        .iter()
        .map(|rpa| {
            let rel_key = rel_posix_under(&game_dir, rpa).replace('/', "__");
            (
                markers_dir.join(format!("{rel_key}.extracted")),
                archive_stamp(rpa),
            )
        })
        .collect();
    if unpacked_cache_is_stale(&markers_dir, &rpa_markers) {
        reset_dir(&unpacked_dir)?;
        reset_dir(&markers_dir)?;
    }
    let rpa_total = rpa_files.len();
    for (idx, rpa) in rpa_files.iter().enumerate() {
        if cancel.is_cancelled() {
            return Err(AppError::Cancelled("cancelled".to_string()));
        }
        let label = file_label(rpa);
        let (marker_file, stamp) = rpa_markers[idx].clone();
        let marker_path = marker_file.clone();
        let dest = unpacked_dir.clone();
        let rpa_path = rpa.clone();
        // Без отметки извлекаем с заменой: как и в Ren'Py, важнее архив, стоящий позже по алфавиту.
        let force = cfg.force || !marker_file.is_file();
        let res = tokio::task::spawn_blocking(move || {
            rpy_rpa::extract_archive_to(&rpa_path, &dest, &marker_file, Some(SCRIPT_EXTS), force)
        })
        .await
        .map_err(|e| AppError::Internal(format!("spawn_blocking: {e}")))?;

        match res {
            Ok(rep) if rep.already_extracted => report.rpa_skipped += 1,
            Ok(rep) if rep.is_ok() => {
                report.rpa_processed += 1;
                if let Err(e) = std::fs::write(&marker_path, stamp) {
                    tracing::warn!("archive marker {}: {e}", marker_path.display());
                }
            }
            Ok(rep) => {
                report.rpa_errors += 1;
                push_detail(
                    &mut report.errors,
                    format!("{label}: {}", rep.errors.join("; ")),
                );
            }
            Err(e) => {
                report.rpa_errors += 1;
                push_detail(&mut report.errors, format!("{label}: {e}"));
            }
        }
        on_progress(idx + 1, rpa_total.max(1), Some(label));
    }

    // --- Шаг 2: сбор overlay-карты .rpyc (game/ перекрывает .retr/cache/unpacked/) ---
    let mut rpyc_map: std::collections::BTreeMap<String, PathBuf> =
        std::collections::BTreeMap::new();
    for p in collect_files(&unpacked_dir, "rpyc", &["__pycache__", "tl"]) {
        let rel = rel_posix_under(&unpacked_dir, &p);
        rpyc_map.insert(rel, p);
    }
    for p in collect_files(&game_dir, "rpyc", &["__pycache__", "tl"]) {
        let rel = rel_posix_under(&game_dir, &p);
        rpyc_map.insert(rel, p);
    }

    // Проект только с `.rpy` (без `.rpyc`): автоматическая генерация tl из AST
    // невозможна. Если `.rpa` не падали с ошибкой и готового `game/tl/<lang>` тоже нет,
    // возвращаем явную ошибку вместо ложного успеха с нулём строк.
    if rpyc_map.is_empty() && report.rpa_errors == 0 {
        let rpy_sources = collect_files(&game_dir, "rpy", &["__pycache__", "tl"]);
        let existing_tl = collect_files(&tl_dir, "rpy", &[]);
        if existing_tl.is_empty() && !rpy_sources.is_empty() {
            return Err(AppError::Validation(
                "В проекте нет .rpyc; автоматическая генерация tl невозможна. \
                 Укажите существующий game/tl/<lang> или скомпилируйте игру (запустите её один раз в Ren'Py)."
                    .to_string(),
            ));
        }
    }

    // Сверяем БД с диском до генерации: удалённые снаружи блоки сейчас появятся снова, но
    // пустыми. Без пометки `missing_on_disk` пустая заготовка затёрла бы сохранённый перевод.
    let (pre_import, missing_before) = {
        let (db_path, tl_dir) = (db_path.clone(), tl_dir.clone());
        tokio::task::spawn_blocking(move || {
            let mut db = retr_project::ProjectDb::open(&db_path)?;
            let missing_before = db.missing_entries_count()?;
            if db.overview()?.files_count == 0 {
                return Ok((None, missing_before));
            }
            Ok::<_, retr_project::ProjectError>((
                Some(db.import_tl_dir(&tl_dir, None)?),
                missing_before,
            ))
        })
        .await
        .map_err(|e| AppError::Internal(format!("spawn_blocking: {e}")))?
        .map_err(|e| AppError::Internal(e.to_string()))?
    };

    // --- Шаг 3: генерация/мердж tl/<lang>/*.rpy и context.json через retr-unrpyc ---
    if !rpyc_map.is_empty() {
        let Some(bin) = cfg.unrpyc_bin.as_ref() else {
            report.rpyc_errors += rpyc_map.len();
            push_detail(
                &mut report.errors,
                "retr-unrpyc sidecar недоступен: генерация tl из .rpyc пропущена".to_string(),
            );
            // Всё равно импортируем уже существующие tl-файлы, если они есть.
            let mut db = retr_project::ProjectDb::open(&db_path)
                .map_err(|e| AppError::Internal(e.to_string()))?;
            db.set_meta("game_root", &game_root.to_string_lossy())
                .map_err(|e| AppError::Internal(e.to_string()))?;
            db.set_meta("target_lang", target_lang)
                .map_err(|e| AppError::Internal(e.to_string()))?;
            db.set_meta("source_lang", &source_lang)
                .map_err(|e| AppError::Internal(e.to_string()))?;
            report.import_report = import_after(&mut db, &tl_dir, None, pre_import, missing_before)
                .map_err(|e| AppError::Internal(e.to_string()))?;
            report.overview = db
                .overview()
                .map_err(|e| AppError::Internal(e.to_string()))?;
            report.duration_ms = started.elapsed().as_millis() as u64;
            return Ok(report);
        };

        let manifest_items: Vec<sidecar::TlManifestItem> = rpyc_map
            .iter()
            .map(|(rel, p)| sidecar::TlManifestItem {
                rel: rel.clone(),
                path: p.to_string_lossy().into_owned(),
            })
            .collect();
        let manifest_json = serde_json::to_string_pretty(&manifest_items)
            .map_err(|e| AppError::Internal(e.to_string()))?;
        std::fs::write(&manifest_path, manifest_json)
            .map_err(|e| AppError::Internal(e.to_string()))?;

        let total_rpyc = manifest_items.len();
        let mut seen_rpyc = 0usize;
        let progress_cb = on_progress.clone();
        let lines = sidecar::generate_tl_manifest(
            bin,
            target_lang,
            Some(&tl_dir),
            Some(&context_path),
            &manifest_path,
            cfg.total_timeout,
            &cancel,
            |line| {
                seen_rpyc += 1;
                progress_cb(
                    seen_rpyc,
                    total_rpyc,
                    Some(file_label(Path::new(&line.file))),
                );
            },
        )
        .await?;

        for line in lines {
            if line.is_ok() {
                report.rpyc_processed += 1;
                report.dialogues_added += line.dialogues_added;
                report.strings_added += line.strings_added;
                // Файл обработан, но часть реплик игра не сможет перевести.
                if let Some(msg) = line.error {
                    push_detail(
                        &mut report.errors,
                        format!("{}: {msg}", file_label(Path::new(&line.file))),
                    );
                }
            } else if line.is_skipped() {
                report.rpyc_skipped += 1;
            } else {
                report.rpyc_errors += 1;
                let msg = line.error.unwrap_or_else(|| line.status.clone());
                push_detail(
                    &mut report.errors,
                    format!("{}: {msg}", file_label(Path::new(&line.file))),
                );
            }
        }
    }

    if cancel.is_cancelled() {
        return Err(AppError::Cancelled("cancelled".to_string()));
    }

    // --- Шаг 4: импорт tl + context.json в SQLite (.retr/project.db) ---
    let db_path_c = db_path.clone();
    let tl_dir_c = tl_dir.clone();
    let ctx_opt = if context_path.is_file() {
        Some(context_path.clone())
    } else {
        None
    };
    let game_root_str = game_root.to_string_lossy().into_owned();
    let lang_str = target_lang.to_string();

    let (import_report, overview) = tokio::task::spawn_blocking(move || {
        let mut db = retr_project::ProjectDb::open(&db_path_c)?;
        db.set_meta("game_root", &game_root_str)?;
        db.set_meta("target_lang", &lang_str)?;
        db.set_meta("source_lang", &source_lang)?;
        let imp = import_after(
            &mut db,
            &tl_dir_c,
            ctx_opt.as_deref(),
            pre_import,
            missing_before,
        )?;
        let ov = db.overview()?;
        Ok::<_, retr_project::ProjectError>((imp, ov))
    })
    .await
    .map_err(|e| AppError::Internal(format!("spawn_blocking: {e}")))?
    .map_err(|e| AppError::Internal(e.to_string()))?;

    report.import_report = import_report;
    report.overview = overview;
    report.duration_ms = started.elapsed().as_millis() as u64;
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "rpyedit-prepare-{name}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn noop_progress() -> ProgressSink {
        Arc::new(|_, _, _| {})
    }

    fn write_file(path: &Path, content: &[u8]) {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).unwrap();
        }
        std::fs::write(path, content).unwrap();
    }

    #[tokio::test]
    async fn collects_files_skipping_pycache_and_hidden() {
        let dir = temp_dir("collect");
        write_file(&dir.join("game/script.rpyc"), b"x");
        write_file(&dir.join("game/__pycache__/cached.rpyc"), b"x");
        write_file(&dir.join(".hidden/a.rpyc"), b"x");
        write_file(&dir.join("game/tl/deep/b.rpyc"), b"x");
        let files = collect_files(&dir, "rpyc", &["__pycache__"]);
        let names: Vec<String> = files
            .iter()
            .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names, vec!["script.rpyc", "b.rpyc"]);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[tokio::test]
    async fn rpa_extracted_rpyc_without_sidecar_errors() {
        let dir = temp_dir("mixed");
        // Синтетический RPA2 в game/.
        let content = b"label start:\n    \"hi\"\n".to_vec();
        let files = vec![rpy_rpa::testutil::SynthFile {
            path: "script.rpy",
            content: &content,
            prefix_len: 0,
            split_at: 0,
        }];
        let archive_bytes = rpy_rpa::testutil::build_archive(&files, rpy_rpa::RpaVersion::Rpa2, 0);
        let game = dir.join("game");
        write_file(&game.join("archive.rpa"), &archive_bytes);
        // Два .rpyc-файла (заглушки, sidecar недоступен).
        write_file(&game.join("a.rpyc"), b"fake");
        write_file(&game.join("tl/b.rpyc"), b"fake");

        let cfg = PrepareConfig {
            force: false,
            unrpyc_bin: None,
            parallelism: 2,
            file_timeout: Duration::from_secs(5),
            total_timeout: Duration::from_secs(30),
        };
        let report = prepare_project(&dir, &cfg, CancellationToken::new(), noop_progress()).await;

        assert_eq!(
            report.rpa_processed, 1,
            "rpa ошибки: {:?}",
            report.rpa_error_details
        );
        assert!(report.unrpa_available);
        assert!(!report.unrpyc_available);
        assert_eq!(report.rpyc_errors, 2);
        assert_eq!(report.rpyc_processed, 0);
        // RPA извлечён рядом с архивом.
        assert!(game.join("script.rpy").exists());
        assert!(rpy_rpa::is_extracted(&game.join("archive.rpa")));
        std::fs::remove_dir_all(&dir).ok();
    }

    #[tokio::test]
    async fn second_run_skips_by_marker_and_existing_rpy() {
        let dir = temp_dir("second-run");
        let content = b"\"x\"\n".to_vec();
        let files = vec![rpy_rpa::testutil::SynthFile {
            path: "s.rpy",
            content: &content,
            prefix_len: 0,
            split_at: 0,
        }];
        let archive_bytes = rpy_rpa::testutil::build_archive(&files, rpy_rpa::RpaVersion::Rpa2, 0);
        let game = dir.join("game");
        write_file(&game.join("a.rpa"), &archive_bytes);
        write_file(&game.join("c.rpyc"), b"fake");

        let cfg = PrepareConfig {
            force: false,
            unrpyc_bin: None,
            parallelism: 1,
            file_timeout: Duration::from_secs(5),
            total_timeout: Duration::from_secs(30),
        };
        let r1 = prepare_project(&dir, &cfg, CancellationToken::new(), noop_progress()).await;
        assert_eq!(r1.rpa_processed, 1);
        assert_eq!(r1.rpyc_errors, 1); // sidecar недоступен

        // Имитация: декомпиляция когда-то создала c.rpy.
        write_file(&game.join("c.rpy"), b"done");
        let r2 = prepare_project(&dir, &cfg, CancellationToken::new(), noop_progress()).await;
        assert_eq!(r2.rpa_skipped, 1); // маркер
        assert_eq!(r2.rpa_processed, 0);
        assert_eq!(r2.rpyc_skipped, 1); // .rpy существует
        assert_eq!(r2.rpyc_errors, 0);
        std::fs::remove_dir_all(&dir).ok();
    }

    /// Валидный `.rpyc` (синтезирован `sidecar/build/make_sample_rpyc.py`).
    const SAMPLE_RPYC: &[u8] = include_bytes!("../tests/fixtures/sample.rpyc");

    /// End-to-end декомпиляция настоящего `.rpyc` реальным sidecar-бинарником.
    /// Пропускается, если бинарник не собран (заглушка/CI без PyInstaller).
    #[tokio::test]
    async fn real_rpyc_decompiled_when_sidecar_available() {
        let Some(bin) = crate::sidecar::resolve_unrpyc_bin() else {
            eprintln!("sidecar не собран — тест пропущен");
            return;
        };
        let dir = temp_dir("real-rpyc");
        let game = dir.join("game");
        write_file(&game.join("sample.rpyc"), SAMPLE_RPYC);

        let cfg = PrepareConfig {
            force: false,
            unrpyc_bin: Some(bin),
            parallelism: 1,
            file_timeout: Duration::from_secs(60),
            total_timeout: Duration::from_secs(120),
        };
        let report = prepare_project(&dir, &cfg, CancellationToken::new(), noop_progress()).await;

        assert!(report.unrpyc_available);
        assert_eq!(
            report.rpyc_processed, 1,
            "ошибки: {:?}",
            report.rpyc_error_details
        );
        let rpy = game.join("sample.rpy");
        assert!(rpy.exists(), "декомпилированный .rpy не появился");
        let text = std::fs::read_to_string(&rpy).unwrap();
        assert!(text.contains("label start:"));
        assert!(text.contains("\"Hello, world!\""));

        // Повторный пропуск: .rpy уже существует → skipped.
        let r2 = prepare_project(&dir, &cfg, CancellationToken::new(), noop_progress()).await;
        assert_eq!(r2.rpyc_skipped, 1);
        assert_eq!(r2.rpyc_processed, 0);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[tokio::test]
    async fn rpa_containing_rpyc_is_collected_and_decompiled_in_same_run() {
        let dir = temp_dir("rpa-then-rpyc");
        let files = vec![rpy_rpa::testutil::SynthFile {
            path: "from_archive.rpyc",
            content: SAMPLE_RPYC,
            prefix_len: 0,
            split_at: 0,
        }];
        let archive_bytes = rpy_rpa::testutil::build_archive(&files, rpy_rpa::RpaVersion::Rpa2, 0);
        let game = dir.join("game");
        write_file(&game.join("scripts.rpa"), &archive_bytes);

        let sidecar_bin = crate::sidecar::resolve_unrpyc_bin();
        let cfg = PrepareConfig {
            force: false,
            unrpyc_bin: sidecar_bin.clone(),
            parallelism: 2,
            file_timeout: Duration::from_secs(60),
            total_timeout: Duration::from_secs(120),
        };
        let report = prepare_project(&dir, &cfg, CancellationToken::new(), noop_progress()).await;

        assert_eq!(report.rpa_processed, 1);
        assert!(game.join("from_archive.rpyc").exists());
        if sidecar_bin.is_some() {
            assert_eq!(
                report.rpyc_processed, 1,
                "unpacked .rpyc must be decompiled in the same run; errors: {:?}",
                report.rpyc_error_details
            );
            assert!(game.join("from_archive.rpy").exists());
        } else {
            // Без sidecar .rpyc всё равно должен быть найден в этот же запуск и попасть в ошибки.
            assert_eq!(report.rpyc_errors, 1);
        }
        std::fs::remove_dir_all(&dir).ok();
    }

    #[tokio::test]
    async fn broken_rpa_reported_as_error() {
        let dir = temp_dir("broken-rpa");
        let game = dir.join("game");
        write_file(&game.join("bad.rpa"), b"RPA-2.0 0000000000000019\nzzz");
        let cfg = PrepareConfig {
            force: false,
            unrpyc_bin: None,
            parallelism: 1,
            file_timeout: Duration::from_secs(5),
            total_timeout: Duration::from_secs(30),
        };
        let report = prepare_project(&dir, &cfg, CancellationToken::new(), noop_progress()).await;
        assert_eq!(report.rpa_errors, 1);
        assert!(!report.rpa_error_details.is_empty());
        std::fs::remove_dir_all(&dir).ok();
    }

    #[tokio::test]
    async fn prepare_tl_project_reports_missing_sidecar_errors_without_false_success() {
        let dir = temp_dir("tl-no-sidecar");
        let game = dir.join("game");
        write_file(&game.join("script.rpy"), b"label start:\n    m \"Hi\"\n");
        write_file(&game.join("script.rpyc"), b"fake-rpyc");
        let cfg = PrepareConfig {
            force: false,
            unrpyc_bin: None,
            parallelism: 1,
            file_timeout: Duration::from_secs(5),
            total_timeout: Duration::from_secs(30),
        };
        let rep = prepare_tl_project(
            &dir,
            "russian",
            &cfg,
            CancellationToken::new(),
            noop_progress(),
        )
        .await
        .unwrap();
        assert_eq!(rep.rpyc_errors, 1);
        assert!(!rep.errors.is_empty());
        assert!(rep.errors[0].contains("sidecar"));
        std::fs::remove_dir_all(&dir).ok();
    }

    #[tokio::test]
    async fn prepare_tl_project_without_rpyc_or_tl_reports_explicit_error() {
        let dir = temp_dir("rpy-only");
        let game = dir.join("game");
        write_file(&game.join("script.rpy"), b"label start:\n    m \"Hi\"\n");
        write_file(&game.join("options.rpy"), b"define config.name = \"X\"\n");
        let cfg = PrepareConfig {
            force: false,
            unrpyc_bin: None,
            parallelism: 1,
            file_timeout: Duration::from_secs(5),
            total_timeout: Duration::from_secs(30),
        };
        let err = prepare_tl_project(
            &dir,
            "russian",
            &cfg,
            CancellationToken::new(),
            noop_progress(),
        )
        .await
        .unwrap_err();
        let msg = err.to_string();
        assert!(msg.contains(".rpyc"), "unexpected error: {msg}");
        assert!(msg.contains("tl"), "unexpected error: {msg}");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[tokio::test]
    async fn prepare_tl_project_with_broken_rpa_and_rpy_preserves_rpa_errors() {
        let dir = temp_dir("broken-rpa-and-rpy");
        let game = dir.join("game");
        write_file(&game.join("options.rpy"), b"define config.name = \"X\"\n");
        write_file(&game.join("archive.rpa"), b"not-a-valid-rpa");
        let cfg = PrepareConfig {
            force: false,
            unrpyc_bin: None,
            parallelism: 1,
            file_timeout: Duration::from_secs(5),
            total_timeout: Duration::from_secs(30),
        };
        let rep = prepare_tl_project(
            &dir,
            "russian",
            &cfg,
            CancellationToken::new(),
            noop_progress(),
        )
        .await
        .unwrap();
        assert_eq!(rep.rpa_errors, 1);
        assert!(!rep.errors.is_empty());
        std::fs::remove_dir_all(&dir).ok();
    }

    #[tokio::test]
    async fn prepare_tl_project_without_rpyc_imports_existing_tl() {
        let dir = temp_dir("rpy-existing-tl");
        let game = dir.join("game");
        write_file(&game.join("script.rpy"), b"label start:\n    m \"Hi\"\n");
        write_file(
            &game.join("tl/russian/script.rpy"),
            "translate russian start_abc:\n\n    # m \"Hi\"\n    m \"Привет\"\n".as_bytes(),
        );
        let cfg = PrepareConfig {
            force: false,
            unrpyc_bin: None,
            parallelism: 1,
            file_timeout: Duration::from_secs(5),
            total_timeout: Duration::from_secs(30),
        };
        let rep = prepare_tl_project(
            &dir,
            "russian",
            &cfg,
            CancellationToken::new(),
            noop_progress(),
        )
        .await
        .unwrap();
        assert_eq!(rep.overview.total_entries, 1);
        std::fs::remove_dir_all(&dir).ok();
    }

    /// Новая версия игры кладёт архив с тем же именем: читаем его, а не прошлую распаковку.
    #[tokio::test]
    async fn replaced_archives_are_unpacked_again_in_renpy_order() {
        let dir = temp_dir("rpa-replaced");
        let game = dir.join("game");
        let unpacked = dir.join(".retr/cache/unpacked");
        let archive = |files: &[(&'static str, &'static [u8])]| {
            let files: Vec<_> = files
                .iter()
                .map(|&(path, content)| rpy_rpa::testutil::SynthFile {
                    path,
                    content,
                    prefix_len: 0,
                    split_at: 0,
                })
                .collect();
            rpy_rpa::testutil::build_archive(&files, rpy_rpa::RpaVersion::Rpa2, 0)
        };
        let cfg = PrepareConfig {
            force: false,
            unrpyc_bin: None,
            parallelism: 1,
            file_timeout: Duration::from_secs(5),
            total_timeout: Duration::from_secs(30),
        };
        let run = || {
            prepare_tl_project(
                &dir,
                "russian",
                &cfg,
                CancellationToken::new(),
                noop_progress(),
            )
        };

        write_file(
            &game.join("a.rpa"),
            &archive(&[("script.rpyc", b"base"), ("old.rpyc", b"old")]),
        );
        write_file(&game.join("b.rpa"), &archive(&[("script.rpyc", b"patch")]));
        assert_eq!(run().await.unwrap().rpa_processed, 2);
        assert_eq!(
            std::fs::read(unpacked.join("script.rpyc")).unwrap(),
            b"patch"
        );
        assert_eq!(run().await.unwrap().rpa_skipped, 2);

        write_file(
            &game.join("a.rpa"),
            &archive(&[("script.rpyc", b"base v2")]),
        );
        std::fs::remove_file(game.join("b.rpa")).unwrap();
        assert_eq!(run().await.unwrap().rpa_processed, 1);
        assert_eq!(
            std::fs::read(unpacked.join("script.rpyc")).unwrap(),
            b"base v2"
        );
        assert!(!unpacked.join("old.rpyc").exists());

        // Пустая отметка прежней версии ReTR не говорит, какой архив был распакован.
        std::fs::write(dir.join(".retr/cache/markers/a.rpa.extracted"), "").unwrap();
        assert_eq!(run().await.unwrap().rpa_processed, 1);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[tokio::test]
    async fn prepare_tl_project_extracts_rpa_to_retr_cache_and_populates_sqlite() {
        let Some(bin) = crate::sidecar::resolve_unrpyc_bin() else {
            eprintln!("sidecar не собран — тест пропущен");
            return;
        };
        let dir = temp_dir("tl-e2e");
        let game = dir.join("game");
        let fake_png = b"not-a-script-asset";
        let files = vec![
            rpy_rpa::testutil::SynthFile {
                path: "sample.rpyc",
                content: SAMPLE_RPYC,
                prefix_len: 0,
                split_at: 0,
            },
            rpy_rpa::testutil::SynthFile {
                path: "images/bg.png",
                content: fake_png,
                prefix_len: 0,
                split_at: 0,
            },
        ];
        let archive_bytes = rpy_rpa::testutil::build_archive(&files, rpy_rpa::RpaVersion::Rpa2, 0);
        write_file(&game.join("scripts.rpa"), &archive_bytes);

        let cfg = PrepareConfig {
            force: false,
            unrpyc_bin: Some(bin),
            parallelism: 1,
            file_timeout: Duration::from_secs(60),
            total_timeout: Duration::from_secs(120),
        };
        let rep = prepare_tl_project(
            &dir,
            "russian",
            &cfg,
            CancellationToken::new(),
            noop_progress(),
        )
        .await
        .unwrap();

        assert_eq!(rep.rpa_processed, 1);
        assert_eq!(rep.rpyc_processed, 1, "errors: {:?}", rep.errors);
        assert!(rep.dialogues_added >= 1);
        assert!(rep.overview.total_entries >= 1);

        // Папка game/ НЕ замусорена распакованным .rpyc, картинками и маркером!
        assert!(!game.join("sample.rpyc").exists());
        assert!(!game.join("images/bg.png").exists());
        assert!(!rpy_rpa::is_extracted(&game.join("scripts.rpa")));
        assert!(dir.join(".retr/cache/unpacked/sample.rpyc").exists());
        assert!(!dir.join(".retr/cache/unpacked/images/bg.png").exists());

        // Валидный game/tl/russian/sample.rpy и .retr/project.db созданы.
        let tl_file = game.join("tl/russian/sample.rpy");
        assert!(tl_file.exists());
        let tl_before = std::fs::read_to_string(&tl_file).unwrap();
        assert!(tl_before.contains("translate russian "));
        assert!(tl_before.contains("Hello, world!"));

        // Полный цикл stage → merge → export → rollback поверх реальной БД.
        let db_path = retr_project::project_db_path_for_lang(&dir, "russian");
        let mut db = retr_project::ProjectDb::open(&db_path).unwrap();
        let entries = db
            .query_entries(&retr_project::EntryFilter::default())
            .unwrap();
        assert!(!entries.is_empty());
        let eid = entries[0].id;
        let run = db
            .start_agent_run("builtin_api", Some("test"), None)
            .unwrap();
        let st = db
            .stage_edits(
                Some(run),
                &[retr_project::StageEditInput {
                    entry_id: eid,
                    proposed_text: "Привет, мир!".to_string(),
                    expected_rev: Some(entries[0].rev),
                    reason: None,
                }],
            )
            .unwrap();
        assert_eq!(st.error_count, 0);
        let merge = db
            .accept_scope(&retr_project::MergeScope::All, true, false)
            .unwrap();
        assert_eq!(merge.accepted_count, 1);
        let exp = db
            .export_dirty_files(&game.join("tl/russian"), false)
            .unwrap();
        assert_eq!(exp.files_exported, 1);
        assert!(std::fs::read_to_string(&tl_file)
            .unwrap()
            .contains("Привет, мир!"));

        // Откат чекпоинта и обратный экспорт дают 100% точный roundtrip.
        db.rollback_checkpoint(merge.checkpoint_id.unwrap())
            .unwrap();
        db.export_dirty_files(&game.join("tl/russian"), false)
            .unwrap();
        assert_eq!(std::fs::read_to_string(&tl_file).unwrap(), tl_before);

        // Переведённый файл удалили снаружи: генерация создаёт его пустым, но перевод не теряется.
        db.update_entry_text(eid, "Привет, мир!", None).unwrap();
        db.export_dirty_files(&game.join("tl/russian"), false)
            .unwrap();
        let translated = std::fs::read_to_string(&tl_file).unwrap();
        std::fs::remove_file(&tl_file).unwrap();
        let rep = prepare_tl_project(
            &dir,
            "russian",
            &cfg,
            CancellationToken::new(),
            noop_progress(),
        )
        .await
        .unwrap();
        assert_eq!(rep.import_report.entries_missing, 0);
        assert!(rep.import_report.conflicts.is_empty());
        assert_eq!(db.get_entry(eid).unwrap().current_text, "Привет, мир!");
        db.export_dirty_files(&game.join("tl/russian"), false)
            .unwrap();
        assert_eq!(std::fs::read_to_string(&tl_file).unwrap(), translated);

        std::fs::remove_dir_all(&dir).ok();
    }
}
