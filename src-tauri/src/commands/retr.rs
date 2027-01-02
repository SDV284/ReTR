//! Команды ReTR Stage 2 поверх `retr-project` (SQLite WAL + FTS5) и `retr-qa`.

use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::time::{SystemTime, UNIX_EPOCH};

use retr_project::{
    detect_saved_target_lang, ensure_lang_db_path, find_existing_db_path_for_lang,
    has_any_project_db, read_source_lang, write_last_lang, write_source_lang, BibleSaveBatch,
    BibleSnapshot, BibleWritePolicy, CharacterCard, CheckpointRow, EntryFilter, EntryRow,
    ExportReport, FileSummary, GlossaryTermInput, LineProgress, MergeReport, MergeScope, ProjectDb,
    ProjectOverview, RejectTarget, ReviewStatus, SceneSummary, StageEditInput, StageEditsReport,
    TmMatch,
};
use rpy_ai::languages::{by_code, by_folder, is_valid_folder};
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Manager, Runtime, State};

use crate::error::AppError;
use crate::jobs::{self, JobId};
use crate::prepare::{self, PrepareConfig};
use crate::settings::RecentProjectEntry;
use crate::{lock, make_project_key, AppState};

/// Активный открытый проект ReTR в `AppState`.
pub struct ActiveRetrProject {
    pub game_root: PathBuf,
    pub name: String,
    pub target_lang: String,
    pub db_path: PathBuf,
    pub tl_dir: PathBuf,
    pub db: ProjectDb,
    /// Файлы не в UTF-8, пропущенные первичным импортом при открытии.
    pub import_encoding_errors: Vec<String>,
}

impl ActiveRetrProject {
    pub fn project_key(&self) -> String {
        make_project_key(&self.game_root, &self.target_lang)
    }
}

/// Полный снимок состояния активного проекта для фронтенда.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RetrProjectState {
    pub game_root: String,
    pub name: String,
    pub target_lang: String,
    pub available_langs: Vec<String>,
    pub has_game_dir: bool,
    pub needs_prepare: bool,
    pub overview: ProjectOverview,
    pub files: Vec<FileSummary>,
    pub checkpoints: Vec<CheckpointRow>,
    pub external_modified: Vec<String>,
    #[serde(default)]
    pub import_encoding_errors: Vec<String>,
}

/// Элемент списка недавних проектов в боковой панели Agent Focus.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RecentProjectSummary {
    pub game_root: String,
    pub name: String,
    pub target_lang: String,
    pub last_opened_at: i64,
    pub exists: bool,
    pub overview: Option<ProjectOverview>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DetectedLanguages {
    pub game_root: String,
    pub name: String,
    pub has_game_dir: bool,
    pub has_db: bool,
    pub languages: Vec<String>,
    pub recommended_lang: String,
    pub source_lang: Option<String>,
}

/// Готовность одного из языков игры. `None`: ReTR его ещё не открывал.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct LanguageProgress {
    pub lang: String,
    pub progress: Option<LineProgress>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PrepareJobStarted {
    pub job_id: JobId,
    pub game_root: String,
    pub target_lang: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct UpdateEntryResult {
    pub entry: EntryRow,
    pub overview: ProjectOverview,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct MergeActionResult {
    pub report: MergeReport,
    pub overview: ProjectOverview,
    pub files: Vec<FileSummary>,
    pub checkpoints: Vec<CheckpointRow>,
    pub auto_exported: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RollbackResult {
    pub restored_count: usize,
    pub overview: ProjectOverview,
    pub files: Vec<FileSummary>,
    pub checkpoints: Vec<CheckpointRow>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct BibleMutationResult {
    pub checkpoint_id: i64,
    pub bible: BibleSnapshot,
    pub overview: ProjectOverview,
    pub checkpoints: Vec<CheckpointRow>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ExportTlResult {
    pub report: ExportReport,
    pub overview: ProjectOverview,
    pub files: Vec<FileSummary>,
    pub external_modified: Vec<String>,
}

fn now_ts() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn resolve_game_dir(game_root: &Path) -> PathBuf {
    let sub = game_root.join("game");
    if sub.is_dir() {
        sub
    } else {
        game_root.to_path_buf()
    }
}

fn project_display_name(game_root: &Path) -> String {
    game_root
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| game_root.display().to_string())
}

fn scan_tl_languages(game_root: &Path) -> Vec<String> {
    let tl_root = resolve_game_dir(game_root).join("tl");
    let Ok(entries) = std::fs::read_dir(&tl_root) else {
        return Vec::new();
    };
    let mut langs = Vec::new();
    for entry in entries.flatten() {
        if entry.file_type().map(|t| t.is_dir()).unwrap_or(false) {
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with('.') || name == "__pycache__" || name.eq_ignore_ascii_case("none") {
                continue;
            }
            langs.push(name);
        }
    }
    langs.sort_by_key(|s| s.to_lowercase());
    langs
}

fn dir_has_rpy_files(dir: &Path) -> bool {
    if !dir.is_dir() {
        return false;
    }
    let mut stack = vec![dir.to_path_buf()];
    while let Some(cur) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&cur) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if entry.file_type().map(|t| t.is_dir()).unwrap_or(false) {
                let name = entry.file_name().to_string_lossy().into_owned();
                if !name.starts_with('.') && name != "__pycache__" {
                    stack.push(path);
                }
            } else if path
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("rpy"))
            {
                return true;
            }
        }
    }
    false
}

/// `russian`, `Russian` и `ru` — один и тот же язык.
fn same_lang(a: &str, b: &str) -> bool {
    a.eq_ignore_ascii_case(b)
        || matches!((by_folder(a), by_folder(b)), (Some(x), Some(y)) if x.0 == y.0)
}

/// Новый перевод можно начать только с именем, которое Ren'Py прочитает. Папки, которые уже
/// есть в игре, принимаем как есть.
fn ensure_lang_name(game_root: &Path, available: &[String], lang: &str) -> Result<(), AppError> {
    if available.iter().any(|l| l.eq_ignore_ascii_case(lang))
        || is_valid_folder(lang)
        || find_existing_db_path_for_lang(game_root, lang).is_some()
    {
        return Ok(());
    }
    Err(AppError::Validation(format!(
        "Ren'Py не примет имя папки «{lang}»: подойдут латинские буквы, цифры и «_», первой должна быть буква"
    )))
}

fn pick_recommended_lang(game_root: &Path, available: &[String], default_lang: &str) -> String {
    if let Some(saved) = detect_saved_target_lang(game_root) {
        return saved;
    }
    if let Some(matched) = available.iter().find(|l| same_lang(l, default_lang)) {
        return matched.clone();
    }
    if let Some(first) = available.first() {
        return first.clone();
    }
    default_lang.to_string()
}

/// Обновляет запись в `recent_projects` на месте (без перестановки списка при переключении),
/// а новый проект добавляет в начало списка (до 16 записей).
fn upsert_recent_project_in_place(
    recents: &mut Vec<RecentProjectEntry>,
    entry: RecentProjectEntry,
) {
    if let Some(existing) = recents
        .iter_mut()
        .find(|r| r.game_root.eq_ignore_ascii_case(&entry.game_root))
    {
        existing.name = entry.name;
        existing.target_lang = entry.target_lang;
        existing.last_opened_at = entry.last_opened_at;
    } else {
        recents.insert(0, entry);
        recents.truncate(16);
    }
}

fn record_recent_project(state: &AppState, game_root: &Path, name: &str, target_lang: &str) {
    let root_str = game_root.to_string_lossy().into_owned();
    let mut store = lock(&state.settings);
    let mut recents = store.get().recent_projects.clone();
    upsert_recent_project_in_place(
        &mut recents,
        RecentProjectEntry {
            game_root: root_str,
            name: name.to_string(),
            target_lang: target_lang.to_string(),
            last_opened_at: now_ts(),
        },
    );
    if let Err(e) = store.patch(serde_json::json!({ "recent_projects": recents })) {
        tracing::warn!("failed to persist recent_projects: {e}");
    }
}

fn build_state_snapshot(proj: &ActiveRetrProject) -> Result<RetrProjectState, AppError> {
    let overview = proj.db.overview()?;
    let files = proj.db.list_files()?;
    let checkpoints = proj.db.list_checkpoints(30)?;
    let external_modified = proj
        .db
        .check_external_modifications(&proj.tl_dir)
        .unwrap_or_default();
    let available_langs = scan_tl_languages(&proj.game_root);
    let has_game_dir = proj.game_root.join("game").is_dir();
    let needs_prepare = overview.total_entries == 0 && !dir_has_rpy_files(&proj.tl_dir);

    Ok(RetrProjectState {
        game_root: proj.game_root.to_string_lossy().into_owned(),
        name: proj.name.clone(),
        target_lang: proj.target_lang.clone(),
        available_langs,
        has_game_dir,
        needs_prepare,
        overview,
        files,
        checkpoints,
        external_modified,
        import_encoding_errors: proj.import_encoding_errors.clone(),
    })
}

fn open_project_sync(game_root: &Path, target_lang: &str) -> Result<ActiveRetrProject, AppError> {
    let game_dir = resolve_game_dir(game_root);
    let tl_dir = game_dir.join("tl").join(target_lang);
    let retr_dir = game_root.join(".retr");
    let db_path = ensure_lang_db_path(game_root, target_lang)?;
    let context_path = retr_dir.join("cache").join("context.json");

    let mut db = ProjectDb::open(&db_path)?;
    db.set_meta("game_root", &game_root.to_string_lossy())?;
    db.set_meta("target_lang", target_lang)?;
    db.set_meta(
        "source_lang",
        &read_source_lang(game_root).unwrap_or_default(),
    )?;
    let _ = write_last_lang(game_root, target_lang);

    let ov = db.overview()?;
    let mut import_encoding_errors = Vec::new();
    // Если языковая БД ещё пустая и на диске есть tl-файлы этого языка — импортируем их сразу.
    if ov.total_entries == 0 && dir_has_rpy_files(&tl_dir) {
        let ctx_opt = if context_path.is_file() {
            Some(context_path.as_path())
        } else {
            None
        };
        import_encoding_errors = db.import_tl_dir(&tl_dir, ctx_opt)?.encoding_errors;
    }

    Ok(ActiveRetrProject {
        game_root: game_root.to_path_buf(),
        name: project_display_name(game_root),
        target_lang: target_lang.to_string(),
        db_path,
        tl_dir,
        db,
        import_encoding_errors,
    })
}

fn with_active_project<T>(
    state: &State<'_, AppState>,
    f: impl FnOnce(&mut ActiveRetrProject) -> Result<T, AppError>,
) -> Result<T, AppError> {
    with_active_project_scoped(state, None, f)
}

fn with_active_project_scoped<T>(
    state: &State<'_, AppState>,
    expected_project_key: Option<&str>,
    f: impl FnOnce(&mut ActiveRetrProject) -> Result<T, AppError>,
) -> Result<T, AppError> {
    let mut guard = lock(&state.retr);
    let proj = guard
        .as_mut()
        .ok_or_else(|| AppError::NotFound("no active ReTR project".to_string()))?;
    if let Some(expected) = expected_project_key
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        if proj.project_key() != expected {
            return Err(AppError::Conflict(
                "активный проект или язык уже переключён — операция отменена для защиты данных"
                    .to_string(),
            ));
        }
    }
    f(proj)
}

/// Список недавних проектов с живой сводкой из их языковой БД (или совместимой legacy-БД beta.1).
#[tauri::command(rename_all = "snake_case")]
pub async fn retr_list_recent_projects(
    state: State<'_, AppState>,
) -> Result<Vec<RecentProjectSummary>, AppError> {
    let recents = lock(&state.settings).get().recent_projects.clone();
    let summaries = tokio::task::spawn_blocking(move || {
        recents
            .into_iter()
            .map(|r| {
                let root = PathBuf::from(&r.game_root);
                let exists = root.is_dir();
                let overview = if exists {
                    find_existing_db_path_for_lang(&root, &r.target_lang).and_then(|db_path| {
                        ProjectDb::open(&db_path)
                            .ok()
                            .and_then(|db| db.overview().ok())
                    })
                } else {
                    None
                };
                RecentProjectSummary {
                    game_root: r.game_root,
                    name: r.name,
                    target_lang: r.target_lang,
                    last_opened_at: r.last_opened_at,
                    exists,
                    overview,
                }
            })
            .collect::<Vec<_>>()
    })
    .await
    .map_err(|e| AppError::Internal(format!("spawn_blocking: {e}")))?;

    Ok(summaries)
}

/// Готовность каждого перевода игры для меню языков.
#[tauri::command(rename_all = "snake_case")]
pub async fn retr_language_progress(game_root: String) -> Result<Vec<LanguageProgress>, AppError> {
    tokio::task::spawn_blocking(move || {
        let root = PathBuf::from(game_root);
        scan_tl_languages(&root)
            .into_iter()
            .map(|lang| LanguageProgress {
                progress: find_existing_db_path_for_lang(&root, &lang)
                    .and_then(|path| ProjectDb::open(&path).ok())
                    .and_then(|db| db.overview().ok())
                    .map(|ov| ov.progress),
                lang,
            })
            .collect()
    })
    .await
    .map_err(|e| AppError::Internal(format!("spawn_blocking: {e}")))
}

/// Язык оригинала, общий для всех переводов игры. `None`: его определяет модель.
#[tauri::command(rename_all = "snake_case")]
pub async fn retr_set_source_lang(
    state: State<'_, AppState>,
    game_root: String,
    code: Option<String>,
) -> Result<(), AppError> {
    let root = PathBuf::from(&game_root);
    if let Some(code) = &code {
        if by_code(code).is_none() {
            return Err(AppError::Validation(format!("unknown language: {code}")));
        }
    }
    write_source_lang(&root, code.as_deref())?;
    let guard = lock(&state.retr);
    if let Some(proj) = guard.as_ref().filter(|p| p.game_root == root) {
        proj.db
            .set_meta("source_lang", code.as_deref().unwrap_or_default())?;
    }
    Ok(())
}

/// Удаляет проект из списка недавних (файлы на диске не затрагиваются).
#[tauri::command(rename_all = "snake_case")]
pub async fn retr_remove_recent_project(
    state: State<'_, AppState>,
    game_root: String,
) -> Result<Vec<RecentProjectEntry>, AppError> {
    let mut store = lock(&state.settings);
    let mut recents = store.get().recent_projects.clone();
    recents.retain(|r| !r.game_root.eq_ignore_ascii_case(&game_root));
    store.patch(serde_json::json!({ "recent_projects": recents }))?;
    Ok(recents)
}

/// Определяет доступные языки `game/tl/*` и рекомендуемый целевой язык для папки игры.
#[tauri::command(rename_all = "snake_case")]
pub async fn retr_detect_languages(
    state: State<'_, AppState>,
    game_root: String,
) -> Result<DetectedLanguages, AppError> {
    let root = PathBuf::from(&game_root);
    if !root.is_dir() {
        return Err(AppError::NotFound(format!(
            "directory not found: {}",
            root.display()
        )));
    }
    let default_lang = lock(&state.settings).get().default_tl_language.clone();
    let languages = scan_tl_languages(&root);
    let recommended_lang = pick_recommended_lang(&root, &languages, &default_lang);
    let has_game_dir = root.join("game").is_dir();
    let has_db = has_any_project_db(&root);

    Ok(DetectedLanguages {
        source_lang: read_source_lang(&root),
        game_root,
        name: project_display_name(&root),
        has_game_dir,
        has_db,
        languages,
        recommended_lang,
    })
}

/// Открывает проект ReTR (создаёт/читает `.retr/project.db`, импортирует существующие `tl/<lang>/*.rpy`).
#[tauri::command(rename_all = "snake_case")]
pub async fn retr_open_project(
    state: State<'_, AppState>,
    game_root: String,
    target_lang: Option<String>,
) -> Result<RetrProjectState, AppError> {
    let root = PathBuf::from(&game_root);
    if !root.is_dir() {
        return Err(AppError::NotFound(format!(
            "directory not found: {}",
            root.display()
        )));
    }
    let default_lang = lock(&state.settings).get().default_tl_language.clone();
    let available = scan_tl_languages(&root);
    let lang = target_lang
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| pick_recommended_lang(&root, &available, &default_lang));
    ensure_lang_name(&root, &available, &lang)?;

    let open_epoch = state.open_epoch.fetch_add(1, Ordering::SeqCst) + 1;
    let root_clone = root.clone();
    let lang_clone = lang.clone();
    let proj = tokio::task::spawn_blocking(move || open_project_sync(&root_clone, &lang_clone))
        .await
        .map_err(|e| AppError::Internal(format!("spawn_blocking: {e}")))??;

    let snapshot = build_state_snapshot(&proj)?;
    {
        let mut guard = lock(&state.retr);
        if state.open_epoch.load(Ordering::SeqCst) != open_epoch {
            return Err(AppError::Cancelled(
                "переключение проекта устарело (открыт другой проект или язык)".to_string(),
            ));
        }
        let scope_key = proj.db_path.to_string_lossy().to_lowercase();
        let active_ids: std::collections::HashSet<i64> = lock(&state.batch_cancels)
            .keys()
            .filter(|(k, _)| k == &scope_key)
            .map(|(_, id)| *id)
            .collect();
        let _ = proj.db.recover_interrupted_batches(&active_ids);
        record_recent_project(&state, &proj.game_root, &proj.name, &proj.target_lang);
        state.unsaved_drafts.store(0, Ordering::SeqCst);
        *guard = Some(proj);
    }

    Ok(snapshot)
}

/// Решает, можно ли заменить активный проект результатом завершившейся подготовки:
/// если пользователь не переключал проект во время подготовки — заменяем; если переключил —
/// только когда он уже открыл именно целевой проект.
fn can_replace_active_project(
    user_switched: bool,
    active_key_before: Option<&str>,
    current_key: Option<&str>,
    expected_key: &str,
) -> bool {
    if !user_switched {
        current_key == active_key_before
    } else {
        current_key == Some(expected_key)
    }
}

/// Запускает фоновый `tl`-конвейер подготовки (`.rpa` → `.retr/cache/unpacked` → `retr-unrpyc --generate-tl` → SQLite).
#[tauri::command(rename_all = "snake_case")]
pub async fn retr_prepare_project<R: Runtime>(
    app: AppHandle<R>,
    state: State<'_, AppState>,
    game_root: String,
    target_lang: Option<String>,
    force: bool,
) -> Result<PrepareJobStarted, AppError> {
    let root = PathBuf::from(&game_root);
    if !root.is_dir() {
        return Err(AppError::NotFound(format!(
            "directory not found: {}",
            root.display()
        )));
    }
    let default_lang = lock(&state.settings).get().default_tl_language.clone();
    let available = scan_tl_languages(&root);
    let lang = target_lang
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| pick_recommended_lang(&root, &available, &default_lang));
    ensure_lang_name(&root, &available, &lang)?;

    let epoch_before = state.open_epoch.load(Ordering::SeqCst);
    let active_key_before = lock(&state.retr).as_ref().map(|p| p.project_key());
    let (job_id, token) = lock(&state.jobs).start();
    let cfg = PrepareConfig::resolve(force);
    let app2 = app.clone();
    let root_bg = root.clone();
    let lang_bg = lang.clone();

    tauri::async_runtime::spawn(async move {
        let sink: prepare::ProgressSink = {
            let app3 = app2.clone();
            std::sync::Arc::new(move |done, total, message| {
                jobs::emit_progress(&app3, job_id, done, total, message);
            })
        };
        let res = prepare::prepare_tl_project(&root_bg, &lang_bg, &cfg, token.clone(), sink).await;
        let cancelled = token.is_cancelled();
        match res {
            Ok(report) => {
                // Обновляем активный проект в AppState только если задача не была отменена и
                // пользователь не переключился на другой проект/язык во время подготовки.
                if !cancelled {
                    let expected_key = make_project_key(&root_bg, &lang_bg);
                    if let Ok(proj) = open_project_sync(&root_bg, &lang_bg) {
                        let st = app2.state::<AppState>();
                        record_recent_project(&st, &proj.game_root, &proj.name, &proj.target_lang);
                        let epoch_now = st.open_epoch.load(Ordering::SeqCst);
                        let mut guard = lock(&st.retr);
                        let cur_key = guard.as_ref().map(|cur| cur.project_key());
                        let user_switched = epoch_now != epoch_before;
                        let can_replace = can_replace_active_project(
                            user_switched,
                            active_key_before.as_deref(),
                            cur_key.as_deref(),
                            &expected_key,
                        );
                        if cur_key.as_deref() == Some(expected_key.as_str()) {
                            // Обновлён уже открытый проект: черновики и сессии остаются в силе.
                            if let Some(cur) = guard.as_mut() {
                                cur.import_encoding_errors =
                                    report.import_report.encoding_errors.clone();
                            }
                        } else if can_replace {
                            *guard = Some(proj);
                            drop(guard);
                            if !user_switched {
                                st.open_epoch.fetch_add(1, Ordering::SeqCst);
                                st.unsaved_drafts.store(0, Ordering::SeqCst);
                            }
                        }
                    }
                }
                let value = serde_json::to_value(&report).ok();
                jobs::emit_finished(&app2, job_id, cancelled, value);
            }
            Err(err) => {
                let value = Some(serde_json::json!({
                    "error": err.to_string(),
                    "code": err.code(),
                }));
                jobs::emit_finished(&app2, job_id, cancelled, value);
            }
        }
        let st = app2.state::<AppState>();
        lock(&st.jobs).finish(job_id);
    });

    Ok(PrepareJobStarted {
        job_id,
        game_root,
        target_lang: lang,
    })
}

/// Отменяет активный фоновый job (например, подготовку проекта) по его id.
#[tauri::command(rename_all = "snake_case")]
pub async fn retr_cancel_job(state: State<'_, AppState>, job_id: u64) -> Result<bool, AppError> {
    let mut jobs = lock(&state.jobs);
    if !jobs.is_active(job_id) {
        return Ok(false);
    }
    Ok(jobs.cancel(job_id))
}

/// Текущий снимок активного проекта (если открыт).
#[tauri::command(rename_all = "snake_case")]
pub async fn retr_project_state(
    state: State<'_, AppState>,
) -> Result<Option<RetrProjectState>, AppError> {
    let guard = lock(&state.retr);
    match guard.as_ref() {
        Some(proj) => Ok(Some(build_state_snapshot(proj)?)),
        None => Ok(None),
    }
}

/// Список сцен (`label`) активного проекта.
#[tauri::command(rename_all = "snake_case")]
pub async fn retr_list_scenes(
    state: State<'_, AppState>,
    file_id: Option<i64>,
) -> Result<Vec<SceneSummary>, AppError> {
    with_active_project(&state, |proj| Ok(proj.db.list_scenes(file_id)?))
}

/// Число реплик по говорящим активного проекта.
#[tauri::command(rename_all = "snake_case")]
pub async fn retr_speaker_counts(
    state: State<'_, AppState>,
) -> Result<std::collections::HashMap<String, usize>, AppError> {
    with_active_project(&state, |proj| Ok(proj.db.speaker_counts()?))
}

/// Выборка строк с фильтрами (без сломанной 5k-пагинации).
#[tauri::command(rename_all = "snake_case")]
pub async fn retr_query_entries(
    state: State<'_, AppState>,
    filter: EntryFilter,
) -> Result<Vec<EntryRow>, AppError> {
    with_active_project(&state, |proj| Ok(proj.db.query_entries(&filter)?))
}

/// Полнотекстовый FTS5-поиск по всему проекту.
#[tauri::command(rename_all = "snake_case")]
pub async fn retr_search_entries(
    state: State<'_, AppState>,
    query: String,
    limit: Option<usize>,
) -> Result<Vec<EntryRow>, AppError> {
    let lim = limit.unwrap_or(200).clamp(1, 2000);
    with_active_project(&state, |proj| {
        Ok(proj.db.search_entries_fts(&query, lim)?)
    })
}

/// Ручная правка строки в слое 1 (`entries`) с мгновенным пересчётом QA.
#[tauri::command(rename_all = "snake_case")]
pub async fn retr_update_entry(
    state: State<'_, AppState>,
    entry_id: i64,
    new_text: String,
    review_status: Option<ReviewStatus>,
    expected_project_key: Option<String>,
) -> Result<UpdateEntryResult, AppError> {
    with_active_project_scoped(&state, expected_project_key.as_deref(), |proj| {
        proj.db
            .update_entry_text(entry_id, &new_text, review_status)?;
        let entry = proj.db.get_entry(entry_id)?;
        let overview = proj.db.overview()?;
        Ok(UpdateEntryResult { entry, overview })
    })
}

/// Переключает закладку (`bookmarked`) на строке.
#[tauri::command(rename_all = "snake_case")]
pub async fn retr_set_bookmarked(
    state: State<'_, AppState>,
    entry_id: i64,
    bookmarked: bool,
    expected_project_key: Option<String>,
) -> Result<EntryRow, AppError> {
    with_active_project_scoped(&state, expected_project_key.as_deref(), |proj| {
        proj.db.set_bookmarked(entry_id, bookmarked)?;
        Ok(proj.db.get_entry(entry_id)?)
    })
}

/// Явно меняет `review_status` одной строки (напр. `approved` ↔ `draft`).
#[tauri::command(rename_all = "snake_case")]
pub async fn retr_set_review_status(
    state: State<'_, AppState>,
    entry_id: i64,
    review_status: ReviewStatus,
    expected_project_key: Option<String>,
) -> Result<UpdateEntryResult, AppError> {
    with_active_project_scoped(&state, expected_project_key.as_deref(), |proj| {
        proj.db.set_entry_review_status(entry_id, review_status)?;
        let entry = proj.db.get_entry(entry_id)?;
        let overview = proj.db.overview()?;
        Ok(UpdateEntryResult { entry, overview })
    })
}

/// Массово помечает строки как литературно вычитанные человеком (`approved`).
#[tauri::command(rename_all = "snake_case")]
pub async fn retr_approve_entries(
    state: State<'_, AppState>,
    entry_ids: Vec<i64>,
    expected_project_key: Option<String>,
) -> Result<ProjectOverview, AppError> {
    with_active_project_scoped(&state, expected_project_key.as_deref(), |proj| {
        proj.db.approve_entries(&entry_ids)?;
        Ok(proj.db.overview()?)
    })
}

/// Записывает предложенные правки в слой 2 (`staged_edits`) с немедленной проверкой `retr-qa`.
#[tauri::command(rename_all = "snake_case")]
pub async fn retr_stage_edits(
    state: State<'_, AppState>,
    edits: Vec<StageEditInput>,
    driver_kind: Option<String>,
    model: Option<String>,
    summary: Option<String>,
    expected_project_key: Option<String>,
) -> Result<StageEditsReport, AppError> {
    with_active_project_scoped(&state, expected_project_key.as_deref(), |proj| {
        let run_id = if let Some(drv) = driver_kind.as_deref() {
            let rid = proj
                .db
                .start_agent_run(drv, model.as_deref(), summary.as_deref())?;
            proj.db.finish_agent_run(rid, "completed", 0, 0)?;
            Some(rid)
        } else {
            None
        };
        Ok(proj.db.stage_edits(run_id, &edits)?)
    })
}

/// Принимает одну staged-правку (с созданием чекпоинта).
#[tauri::command(rename_all = "snake_case")]
pub async fn retr_accept_single(
    state: State<'_, AppState>,
    staged_id: i64,
    override_text: Option<String>,
    mark_approved: bool,
    expected_project_key: Option<String>,
) -> Result<MergeActionResult, AppError> {
    let auto_export = lock(&state.settings).get().auto_export_on_merge;
    with_active_project_scoped(&state, expected_project_key.as_deref(), |proj| {
        let report = proj
            .db
            .accept_single(staged_id, override_text.as_deref(), mark_approved)?;
        let auto_exported = if auto_export && report.accepted_count > 0 {
            proj.db
                .export_dirty_files(&proj.tl_dir, false)
                .map(|rep| rep.is_complete())
                .unwrap_or(false)
        } else {
            false
        };
        Ok(MergeActionResult {
            report,
            overview: proj.db.overview()?,
            files: proj.db.list_files()?,
            checkpoints: proj.db.list_checkpoints(30)?,
            auto_exported,
        })
    })
}

/// Массовый мердж в черновики или сразу в `approved` при `mark_approved`.
#[tauri::command(rename_all = "snake_case")]
pub async fn retr_accept_scope(
    state: State<'_, AppState>,
    scope: MergeScope,
    clean_only: bool,
    mark_approved: Option<bool>,
    expected_project_key: Option<String>,
) -> Result<MergeActionResult, AppError> {
    let auto_export = lock(&state.settings).get().auto_export_on_merge;
    with_active_project_scoped(&state, expected_project_key.as_deref(), |proj| {
        let report = proj
            .db
            .accept_scope(&scope, clean_only, mark_approved.unwrap_or(false))?;
        let auto_exported = if auto_export && report.accepted_count > 0 {
            proj.db
                .export_dirty_files(&proj.tl_dir, false)
                .map(|rep| rep.is_complete())
                .unwrap_or(false)
        } else {
            false
        };
        Ok(MergeActionResult {
            report,
            overview: proj.db.overview()?,
            files: proj.db.list_files()?,
            checkpoints: proj.db.list_checkpoints(30)?,
            auto_exported,
        })
    })
}

/// Отклоняет `pending` предложения без изменения `entries`.
#[tauri::command(rename_all = "snake_case")]
pub async fn retr_reject_scope(
    state: State<'_, AppState>,
    target: RejectTarget,
    expected_project_key: Option<String>,
) -> Result<usize, AppError> {
    with_active_project_scoped(&state, expected_project_key.as_deref(), |proj| {
        Ok(proj.db.reject_scope(&target)?)
    })
}

/// Список чекпоинтов (`entries` и `bible`).
#[tauri::command(rename_all = "snake_case")]
pub async fn retr_list_checkpoints(
    state: State<'_, AppState>,
    limit: Option<usize>,
) -> Result<Vec<CheckpointRow>, AppError> {
    let lim = limit.unwrap_or(40).clamp(1, 200);
    with_active_project(&state, |proj| Ok(proj.db.list_checkpoints(lim)?))
}

/// Откатывает чекпоинт (либо `entries`, либо `bible`).
#[tauri::command(rename_all = "snake_case")]
pub async fn retr_rollback_checkpoint(
    state: State<'_, AppState>,
    checkpoint_id: i64,
    expected_project_key: Option<String>,
) -> Result<RollbackResult, AppError> {
    with_active_project_scoped(&state, expected_project_key.as_deref(), |proj| {
        let restored_count = proj.db.rollback_checkpoint(checkpoint_id)?;
        Ok(RollbackResult {
            restored_count,
            overview: proj.db.overview()?,
            files: proj.db.list_files()?,
            checkpoints: proj.db.list_checkpoints(30)?,
        })
    })
}

/// Читает полный снимок Библии перевода.
#[tauri::command(rename_all = "snake_case")]
pub async fn retr_get_bible(state: State<'_, AppState>) -> Result<BibleSnapshot, AppError> {
    with_active_project(&state, |proj| Ok(proj.db.get_bible()?))
}

/// Обновляет правила стиля Библии (от имени человека, с записью чекпоинта).
#[tauri::command(rename_all = "snake_case")]
pub async fn retr_update_style_rules(
    state: State<'_, AppState>,
    rules_md: String,
    expected_project_key: Option<String>,
) -> Result<BibleMutationResult, AppError> {
    with_active_project_scoped(&state, expected_project_key.as_deref(), |proj| {
        let checkpoint_id = proj.db.update_style_rules(&rules_md, false, None)?;
        Ok(BibleMutationResult {
            checkpoint_id,
            bible: proj.db.get_bible()?,
            overview: proj.db.overview()?,
            checkpoints: proj.db.list_checkpoints(30)?,
        })
    })
}

/// Меняет политику записи агента в Библию (`checkpoint` | `read_only`).
#[tauri::command(rename_all = "snake_case")]
pub async fn retr_set_bible_write_policy(
    state: State<'_, AppState>,
    policy: BibleWritePolicy,
    expected_project_key: Option<String>,
) -> Result<BibleSnapshot, AppError> {
    with_active_project_scoped(&state, expected_project_key.as_deref(), |proj| {
        proj.db.set_bible_write_policy(policy)?;
        Ok(proj.db.get_bible()?)
    })
}

/// Создаёт или обновляет карточку персонажа Библии.
#[tauri::command(rename_all = "snake_case")]
pub async fn retr_upsert_character(
    state: State<'_, AppState>,
    card: CharacterCard,
    expected_project_key: Option<String>,
) -> Result<BibleMutationResult, AppError> {
    with_active_project_scoped(&state, expected_project_key.as_deref(), |proj| {
        let checkpoint_id = proj.db.upsert_character(&card, false, None)?;
        Ok(BibleMutationResult {
            checkpoint_id,
            bible: proj.db.get_bible()?,
            overview: proj.db.overview()?,
            checkpoints: proj.db.list_checkpoints(30)?,
        })
    })
}

/// Удаляет карточку персонажа Библии (с чекпоинтом для отката).
#[tauri::command(rename_all = "snake_case")]
pub async fn retr_delete_character(
    state: State<'_, AppState>,
    tag: String,
    expected_project_key: Option<String>,
) -> Result<BibleMutationResult, AppError> {
    with_active_project_scoped(&state, expected_project_key.as_deref(), |proj| {
        let checkpoint_id = proj.db.delete_character(&tag, false, None)?;
        Ok(BibleMutationResult {
            checkpoint_id,
            bible: proj.db.get_bible()?,
            overview: proj.db.overview()?,
            checkpoints: proj.db.list_checkpoints(30)?,
        })
    })
}

/// Добавляет или обновляет термин глоссария и пересчитывает QA по проекту.
#[tauri::command(rename_all = "snake_case")]
pub async fn retr_upsert_glossary_term(
    state: State<'_, AppState>,
    term: GlossaryTermInput,
    expected_project_key: Option<String>,
) -> Result<BibleMutationResult, AppError> {
    with_active_project_scoped(&state, expected_project_key.as_deref(), |proj| {
        let checkpoint_id = proj.db.upsert_glossary_term(&term, false, None)?;
        let _ = proj.db.recompute_all_qa()?;
        Ok(BibleMutationResult {
            checkpoint_id,
            bible: proj.db.get_bible()?,
            overview: proj.db.overview()?,
            checkpoints: proj.db.list_checkpoints(30)?,
        })
    })
}

/// Удаляет термин глоссария и пересчитывает QA по проекту.
#[tauri::command(rename_all = "snake_case")]
pub async fn retr_delete_glossary_term(
    state: State<'_, AppState>,
    source_term: String,
    expected_project_key: Option<String>,
) -> Result<BibleMutationResult, AppError> {
    with_active_project_scoped(&state, expected_project_key.as_deref(), |proj| {
        let checkpoint_id = proj.db.delete_glossary_term(&source_term, false, None)?;
        let _ = proj.db.recompute_all_qa()?;
        Ok(BibleMutationResult {
            checkpoint_id,
            bible: proj.db.get_bible()?,
            overview: proj.db.overview()?,
            checkpoints: proj.db.list_checkpoints(30)?,
        })
    })
}

/// Атомарно сохраняет пакет изменений Библии (персонажи, глоссарий, правила стиля)
/// в одной транзакции SQLite с общим чекпоинтом и пересчётом QA при изменении глоссария.
#[tauri::command(rename_all = "snake_case")]
pub async fn retr_save_bible_batch(
    state: State<'_, AppState>,
    batch: BibleSaveBatch,
    expected_project_key: Option<String>,
) -> Result<BibleMutationResult, AppError> {
    with_active_project_scoped(&state, expected_project_key.as_deref(), |proj| {
        let checkpoint_id = proj.db.save_bible_batch(&batch, false, None)?.unwrap_or(0);
        Ok(BibleMutationResult {
            checkpoint_id,
            bible: proj.db.get_bible()?,
            overview: proj.db.overview()?,
            checkpoints: proj.db.list_checkpoints(30)?,
        })
    })
}

/// Полный пересчёт `retr-qa` по всем `entries` и `pending` `staged_edits`.
#[tauri::command(rename_all = "snake_case")]
pub async fn retr_recompute_qa(
    state: State<'_, AppState>,
    expected_project_key: Option<String>,
) -> Result<ProjectOverview, AppError> {
    with_active_project_scoped(&state, expected_project_key.as_deref(), |proj| {
        proj.db.recompute_all_qa()?;
        Ok(proj.db.overview()?)
    })
}

/// Lossless-синхронизация dirty-файлов из SQLite в `game/tl/<lang>/*.rpy` через `rpy-core`.
#[tauri::command(rename_all = "snake_case")]
pub async fn retr_export_tl(
    state: State<'_, AppState>,
    force_overwrite_external: Option<bool>,
    expected_project_key: Option<String>,
) -> Result<ExportTlResult, AppError> {
    let force = force_overwrite_external.unwrap_or(false);
    with_active_project_scoped(&state, expected_project_key.as_deref(), |proj| {
        let report = proj.db.export_dirty_files(&proj.tl_dir, force)?;
        let overview = proj.db.overview()?;
        let files = proj.db.list_files()?;
        let external_modified = proj
            .db
            .check_external_modifications(&proj.tl_dir)
            .unwrap_or_default();
        Ok(ExportTlResult {
            report,
            overview,
            files,
            external_modified,
        })
    })
}

/// Поиск точного совпадения в Translation Memory (`tm_entries`).
#[tauri::command(rename_all = "snake_case")]
pub async fn retr_find_tm_exact(
    state: State<'_, AppState>,
    original_text: String,
) -> Result<Option<TmMatch>, AppError> {
    with_active_project(&state, |proj| Ok(proj.db.find_tm_exact(&original_text)?))
}

/// Открывает папку активного проекта (или указанный путь) в системном Проводнике / Finder.
#[tauri::command(rename_all = "snake_case")]
pub async fn retr_open_in_explorer(
    state: State<'_, AppState>,
    path: Option<String>,
) -> Result<(), AppError> {
    let target = match path {
        Some(p) if !p.trim().is_empty() => PathBuf::from(p),
        _ => {
            let guard = lock(&state.retr);
            guard
                .as_ref()
                .map(|p| p.game_root.clone())
                .ok_or_else(|| AppError::NotFound("no active ReTR project".to_string()))?
        }
    };
    if !target.exists() {
        return Err(AppError::NotFound(format!(
            "path not found: {}",
            target.display()
        )));
    }

    #[cfg(windows)]
    {
        std::process::Command::new("explorer")
            .arg(&target)
            .spawn()
            .map_err(AppError::Io)?;
    }
    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("open")
            .arg(&target)
            .spawn()
            .map_err(AppError::Io)?;
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        std::process::Command::new("xdg-open")
            .arg(&target)
            .spawn()
            .map_err(AppError::Io)?;
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognises_the_users_language_under_any_folder_name() {
        assert!(same_lang("Russian", "russian") && same_lang("ru", "russian"));
        assert!(!same_lang("french", "russian") && !same_lang("pirate", "parrot"));
        let root = Path::new("no-such-game");
        let langs = ["french".to_string(), "ru".to_string()];
        assert_eq!(pick_recommended_lang(root, &langs, "russian"), "ru");
    }

    #[test]
    fn new_language_needs_a_name_renpy_accepts() {
        let root = Path::new("no-such-game");
        let langs = ["zh-CN".to_string()];
        assert!(ensure_lang_name(root, &langs, "zh-cn").is_ok());
        assert!(ensure_lang_name(root, &langs, "spanish").is_ok());
        for bad in ["pt-BR", "../x", "", "none"] {
            assert!(ensure_lang_name(root, &langs, bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn recent_projects_order_stays_stable_when_switching_projects() {
        let mut recents = vec![
            RecentProjectEntry {
                game_root: "C:/games/Alpha".into(),
                name: "Alpha".into(),
                target_lang: "russian".into(),
                last_opened_at: 100,
            },
            RecentProjectEntry {
                game_root: "C:/games/Beta".into(),
                name: "Beta".into(),
                target_lang: "russian".into(),
                last_opened_at: 200,
            },
            RecentProjectEntry {
                game_root: "C:/games/Gamma".into(),
                name: "Gamma".into(),
                target_lang: "russian".into(),
                last_opened_at: 300,
            },
        ];

        // Переключение на уже существующий проект Beta обновляет его поля на месте, не поднимая наверх.
        upsert_recent_project_in_place(
            &mut recents,
            RecentProjectEntry {
                game_root: "c:/games/beta".into(),
                name: "Beta Updated".into(),
                target_lang: "spanish".into(),
                last_opened_at: 999,
            },
        );
        assert_eq!(recents.len(), 3);
        assert_eq!(recents[0].name, "Alpha");
        assert_eq!(recents[1].name, "Beta Updated");
        assert_eq!(recents[1].target_lang, "spanish");
        assert_eq!(recents[1].last_opened_at, 999);
        assert_eq!(recents[2].name, "Gamma");

        // Новый проект вставляется в начало списка.
        upsert_recent_project_in_place(
            &mut recents,
            RecentProjectEntry {
                game_root: "C:/games/Delta".into(),
                name: "Delta".into(),
                target_lang: "russian".into(),
                last_opened_at: 1000,
            },
        );
        assert_eq!(recents.len(), 4);
        assert_eq!(recents[0].name, "Delta");
        assert_eq!(recents[1].name, "Alpha");
        assert_eq!(recents[2].name, "Beta Updated");
        assert_eq!(recents[3].name, "Gamma");
    }

    #[test]
    fn prepare_replaces_active_project_only_without_user_switch() {
        let a = "c:/games/a::russian";
        let b = "c:/games/b::russian";
        let c = "c:/games/c::russian";

        assert!(can_replace_active_project(false, Some(a), Some(a), b));
        assert!(can_replace_active_project(false, None, None, b));
        assert!(!can_replace_active_project(true, Some(a), Some(c), b));
        assert!(can_replace_active_project(true, Some(a), Some(b), b));
        assert!(!can_replace_active_project(true, Some(a), None, b));
    }
}
