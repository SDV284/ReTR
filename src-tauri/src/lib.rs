//! retr-app: Tauri-бэкенд ReTR (Integrated Translation Environment for Ren'Py).

pub mod commands;
pub mod error;
pub mod icon;
pub mod jobs;
pub mod keystore;
pub mod prepare;
pub mod settings;
pub mod sidecar;
pub mod turns;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Mutex, MutexGuard};

use serde::Serialize;
use tauri::{Emitter, Manager};
use tracing_subscriber::fmt;
use tracing_subscriber::layer::SubscriberExt;
use tracing_subscriber::util::SubscriberInitExt;
use tracing_subscriber::EnvFilter;

/// Нормализованный ключ пути БД для изоляции отмен задач по проектам и языкам.
pub fn db_scope_key(path: &Path) -> PathBuf {
    let norm = path
        .to_string_lossy()
        .replace('\\', "/")
        .trim_end_matches('/')
        .to_lowercase();
    PathBuf::from(norm)
}

/// Нормализованный ключ пары `(game_root, target_lang)` (совпадает с фронтендом `makeProjectKey`).
pub fn make_project_key(game_root: &Path, target_lang: &str) -> String {
    let norm_root = game_root
        .to_string_lossy()
        .trim()
        .replace('\\', "/")
        .trim_end_matches('/')
        .to_lowercase();
    format!("{}::{}", norm_root, target_lang.trim().to_lowercase())
}

pub struct AppState {
    pub settings: Mutex<settings::SettingsStore>,
    pub jobs: Mutex<jobs::JobRegistry>,
    /// Активный открытый проект ReTR (`.retr/langs/<lang>/project.db`).
    pub retr: Mutex<Option<commands::retr::ActiveRetrProject>>,
    /// Монотонный счётчик переключений проекта/языка для защиты от гонки `retr_open_project`.
    pub open_epoch: AtomicU64,
    /// Выполняющиеся ходы чат-сессий агента, изолированные по `(db_scope_key, session_id)`.
    pub chat_turns: turns::ChatTurns,
    /// Токены отмены активных задач BatchEngine, изолированные по `(db_scope_key, job_id)`.
    pub batch_cancels: Mutex<HashMap<(PathBuf, i64), tokio_util::sync::CancellationToken>>,
    /// Токены отмены активных процессов входа в аккаунт внешних CLI harness'ов.
    pub harness_auth_cancels: Mutex<HashMap<String, tokio_util::sync::CancellationToken>>,
    /// Каналы stdin для процессов входа, ожидающих ввод кода/URL (напр. `agy login --no-browser`).
    pub harness_auth_inputs: Mutex<HashMap<String, tokio::sync::mpsc::Sender<String>>>,
    /// Кэш результатов детекции/авторизации харнессов для мгновенных CRUD-операций.
    pub harness_detected_cache: Mutex<HashMap<String, retr_agent::HarnessDetectedInfo>>,
    /// Кэш 5 пресетов CLI в PATH (обновляется при `retr_harnesses_detect`).
    pub harness_presets_cache: Mutex<Vec<retr_agent::HarnessPresetInfo>>,
    /// API-ключи: keyring в проде, память в тестах.
    pub keys: Box<dyn keystore::KeyStore>,
    /// Количество несохранённых черновиков в редакторе фронтенда (R6 exit guard).
    pub unsaved_drafts: AtomicUsize,
    /// Количество выполняющихся асинхронных записей черновиков в БД (R6 exit guard).
    pub pending_saves: AtomicUsize,
    /// Дескриптор последнего найденного обновления (для двухканального Tauri updater).
    pub pending_update: Mutex<Option<tauri_plugin_updater::Update>>,
    /// true после подтверждения выхода — не препятствовать закрытию окон.
    pub exiting: AtomicBool,
}

impl AppState {
    pub fn new(config_dir: Option<PathBuf>) -> Self {
        Self::with_key_store(config_dir, Box::new(keystore::SystemKeyStore))
    }

    pub fn with_key_store(config_dir: Option<PathBuf>, keys: Box<dyn keystore::KeyStore>) -> Self {
        if let Some(ref dir) = config_dir {
            retr_agent::set_harness_profiles_base_dir(dir.join("harness-profiles"));
        }
        Self {
            settings: Mutex::new(settings::SettingsStore::load(config_dir)),
            jobs: Mutex::new(jobs::JobRegistry::new()),
            retr: Mutex::new(None),
            open_epoch: AtomicU64::new(0),
            chat_turns: turns::ChatTurns::default(),
            batch_cancels: Mutex::new(HashMap::new()),
            harness_auth_cancels: Mutex::new(HashMap::new()),
            harness_auth_inputs: Mutex::new(HashMap::new()),
            harness_detected_cache: Mutex::new(HashMap::new()),
            harness_presets_cache: Mutex::new(Vec::new()),
            keys,
            unsaved_drafts: AtomicUsize::new(0),
            pending_saves: AtomicUsize::new(0),
            pending_update: Mutex::new(None),
            exiting: AtomicBool::new(false),
        }
    }
}

/// Payload события `app://exit_requested` при наличии несинхронизированных файлов,
/// несохранённых черновиков, выполняющихся записей или активных задач.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ExitRequestedPayload {
    pub dirty_files: usize,
    pub active_jobs: usize,
    pub unsaved_drafts: usize,
    pub pending_saves: usize,
}

impl ExitRequestedPayload {
    pub fn should_block_close(&self) -> bool {
        self.dirty_files > 0
            || self.active_jobs > 0
            || self.unsaved_drafts > 0
            || self.pending_saves > 0
    }
}

/// Lock с восстановлением после poisoning (состояние не теряется).
pub fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Opt-in локальный crash-лог: при панике пишет `crash-<ts>.log` в log dir.
fn install_crash_hook(log_dir: PathBuf) {
    std::panic::set_hook(Box::new(move |info| {
        let ts = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let backtrace = std::backtrace::Backtrace::force_capture();
        let content = format!(
            "ReTR crash report\nversion: {}\nunix_time: {ts}\n\npanic: {info}\n\nbacktrace:\n{backtrace}\n",
            env!("CARGO_PKG_VERSION")
        );
        let path = log_dir.join(format!("crash-{ts}.log"));
        if let Err(e) = std::fs::write(&path, &content) {
            eprintln!("ReTR panic (crash log failed: {e}): {info}");
        } else {
            eprintln!("ReTR panic; crash log written to {}", path.display());
        }
    }));
}

fn init_tracing(log_dir: Option<&Path>) {
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info"));
    let registry = tracing_subscriber::registry()
        .with(filter)
        .with(fmt::layer());
    let file = log_dir.and_then(|d| std::fs::File::create(d.join("retr.log")).ok());
    match file {
        Some(f) => registry
            .with(fmt::layer().with_writer(Mutex::new(f)).with_ansi(false))
            .init(),
        None => registry.init(),
    }
}

/// Сколько ждать начала загрузки страницы, прежде чем показать окно без неё.
const SHOW_WINDOW_ANYWAY: std::time::Duration = std::time::Duration::from_secs(3);

/// Фон окна до первой отрисовки страницы: `--s-dim` выбранной темы из `global.css`.
/// Без него WebView показывает белый экран, пока страница загружается.
fn startup_background(theme: &str, system_is_light: bool) -> tauri::window::Color {
    use icon::IconVariant as Variant;
    match icon::resolve_icon_variant("auto", theme, system_is_light) {
        Variant::Carbon => tauri::window::Color(0x10, 0x11, 0x13, 0xff),
        Variant::Obsidian => tauri::window::Color(0x07, 0x08, 0x0a, 0xff),
        Variant::Index => tauri::window::Color(0xf3, 0xf3, 0xee, 0xff),
    }
}

/// Создаёт главное окно из `tauri.conf.json` (там `create: false`). Фон нужен WebView сразу:
/// если задать его готовому окну, при холодном запуске успевает мелькнуть фон самого Edge.
/// Показываем окно, когда у него есть размер и страница начала загружаться: до этого Edge
/// закрашивает его по-своему, на светлой системе белым.
fn create_main_window<R: tauri::Runtime>(app: &tauri::App<R>) -> tauri::Result<()> {
    let theme = lock(&app.state::<AppState>().settings).get().theme.clone();
    let config = app
        .config()
        .app
        .windows
        .first()
        .ok_or(tauri::Error::WindowNotFound)?;
    let window = tauri::WebviewWindowBuilder::from_config(app.handle(), config)?
        .background_color(startup_background(&theme, false))
        .visible(false)
        .on_page_load(|window, _| show_once(&window))
        .build()?;
    // Какая тема в системе, известно только готовому окну.
    if matches!(window.theme(), Ok(tauri::Theme::Light)) {
        window.set_background_color(Some(startup_background(&theme, true)))?;
    }
    apply_window_settings(app);
    // Страница может и не открыться, но невидимое окно хуже пустого.
    std::thread::spawn(move || {
        std::thread::sleep(SHOW_WINDOW_ANYWAY);
        show_once(&window);
    });
    Ok(())
}

fn show_once<R: tauri::Runtime>(window: &tauri::WebviewWindow<R>) {
    // Страница загружается и при обновлении, а свёрнутое окно трогать не нужно.
    if window.is_visible().unwrap_or(false) {
        return;
    }
    if let Err(e) = window.show().and_then(|()| window.set_focus()) {
        tracing::error!("failed to show the main window: {e}");
    }
}

fn apply_window_settings<R: tauri::Runtime>(app: &tauri::App<R>) {
    let Some(window) = app.get_webview_window("main") else {
        return;
    };
    let scale = window.scale_factor().unwrap_or(1.0).max(1.0);
    let monitor_bounds = window.current_monitor().ok().flatten().map(|monitor| {
        let mscale = monitor.scale_factor().max(1.0);
        let logical = monitor.size().to_logical::<u32>(mscale);
        (logical.width, logical.height)
    });
    let w = lock(&app.state::<AppState>().settings)
        .get()
        .window
        .normalized(
            monitor_bounds.map(|(mw, _)| mw),
            monitor_bounds.map(|(_, mh)| mh),
        );
    let _ = window.set_min_size(Some(tauri::LogicalSize::new(
        settings::WINDOW_MIN_W as f64,
        settings::WINDOW_MIN_H as f64,
    )));
    let _ = window.set_size(tauri::LogicalSize::new(w.w, w.h));
    if w.maximized {
        let _ = window.maximize();
    }
    tracing::debug!(
        scale,
        w = w.w,
        h = w.h,
        maximized = w.maximized,
        "applied window settings"
    );
}

fn save_window_geometry<R: tauri::Runtime>(window: &tauri::Window<R>) {
    let Some(state) = window.try_state::<AppState>() else {
        return;
    };
    // При закрытии свёрнутого окна на Windows inner_size() == 0×0 — не перезаписываем размер.
    if window.is_minimized().unwrap_or(false) {
        return;
    }
    let maximized = match window.is_maximized() {
        Ok(m) => m,
        Err(_) => return,
    };
    // В развёрнутом состоянии сохраняем только флаг maximized, оставляя нормальный размер.
    let patch = if maximized {
        serde_json::json!({ "window": { "maximized": true } })
    } else {
        let physical = match window.inner_size() {
            Ok(size) => size,
            Err(_) => return,
        };
        let scale = window.scale_factor().unwrap_or(1.0).max(1.0);
        let logical = physical.to_logical::<u32>(scale);
        let bounds = window.current_monitor().ok().flatten().map(|monitor| {
            let mscale = monitor.scale_factor().max(1.0);
            let l = monitor.size().to_logical::<u32>(mscale);
            (l.width, l.height)
        });
        let normalized = settings::WindowSettings {
            w: logical.width,
            h: logical.height,
            maximized: false,
        }
        .normalized(bounds.map(|(mw, _)| mw), bounds.map(|(_, mh)| mh));
        serde_json::json!({
            "window": { "w": normalized.w, "h": normalized.h, "maximized": false }
        })
    };
    let mut store = lock(&state.settings);
    if let Err(e) = store.patch(patch) {
        tracing::warn!("failed to save window geometry: {e}");
    }
}

pub fn compute_exit_guard(state: &AppState) -> ExitRequestedPayload {
    let dirty_files = lock(&state.retr)
        .as_ref()
        .and_then(|proj| proj.db.overview().ok())
        .map(|ov| ov.dirty_files_count)
        .unwrap_or(0);
    let active_jobs = state.chat_turns.active_count() + lock(&state.batch_cancels).len();
    let unsaved_drafts = state.unsaved_drafts.load(Ordering::SeqCst);
    let pending_saves = state.pending_saves.load(Ordering::SeqCst);
    ExitRequestedPayload {
        dirty_files,
        active_jobs,
        unsaved_drafts,
        pending_saves,
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_process::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .setup(|app| {
            let config_dir = app.path().app_config_dir().ok();
            let log_dir = app.path().app_log_dir().ok();
            if let Some(dir) = &config_dir {
                let _ = std::fs::create_dir_all(dir);
            }
            if let Some(dir) = &log_dir {
                let _ = std::fs::create_dir_all(dir);
            }
            init_tracing(log_dir.as_deref());
            tracing::info!(config_dir = ?config_dir, "ReTR started");
            app.manage(AppState::new(config_dir));
            if lock(&app.state::<AppState>().settings).get().crash_reports {
                if let Some(dir) = &log_dir {
                    install_crash_hook(dir.clone());
                }
            }
            create_main_window(app)?;
            {
                let settings = lock(&app.state::<AppState>().settings).get().clone();
                icon::apply_window_icon_from_settings(app.handle(), &settings);
            }
            Ok(())
        })
        .on_window_event(|window, event| match event {
            tauri::WindowEvent::ThemeChanged(theme) => {
                if let Some(state) = window.try_state::<AppState>() {
                    let settings = lock(&state.settings).get().clone();
                    let variant = icon::resolve_icon_variant(
                        &settings.logo_variant,
                        &settings.theme,
                        matches!(theme, tauri::Theme::Light),
                    );
                    if let Some(main_win) = window.app_handle().get_webview_window("main") {
                        icon::apply_window_icon_variant(&main_win, variant);
                    }
                }
            }
            tauri::WindowEvent::CloseRequested { api, .. } => {
                save_window_geometry(window);
                let Some(state) = window.try_state::<AppState>() else {
                    return;
                };
                if state.exiting.load(Ordering::SeqCst) {
                    return;
                }
                let guard = compute_exit_guard(&state);
                if guard.should_block_close() {
                    api.prevent_close();
                    if let Err(e) = window.emit("app://exit_requested", guard) {
                        tracing::warn!("failed to emit app://exit_requested: {e}");
                    }
                }
            }
            _ => {}
        })
        .invoke_handler(tauri::generate_handler![
            commands::app::app_about,
            commands::app::app_exit,
            commands::app::app_set_unsaved_state,
            commands::app::app_set_window_icon,
            commands::app::app_check_update,
            commands::app::app_install_update,
            commands::settings::settings_get,
            commands::settings::settings_set,
            commands::retr::retr_list_recent_projects,
            commands::retr::retr_language_progress,
            commands::retr::retr_set_source_lang,
            commands::retr::retr_remove_recent_project,
            commands::retr::retr_detect_languages,
            commands::retr::retr_open_project,
            commands::retr::retr_prepare_project,
            commands::retr::retr_cancel_job,
            commands::retr::retr_project_state,
            commands::retr::retr_list_scenes,
            commands::retr::retr_speaker_counts,
            commands::retr::retr_query_entries,
            commands::retr::retr_search_entries,
            commands::retr::retr_update_entry,
            commands::retr::retr_set_bookmarked,
            commands::retr::retr_set_review_status,
            commands::retr::retr_approve_entries,
            commands::retr::retr_stage_edits,
            commands::retr::retr_accept_single,
            commands::retr::retr_accept_scope,
            commands::retr::retr_reject_scope,
            commands::retr::retr_list_checkpoints,
            commands::retr::retr_rollback_checkpoint,
            commands::retr::retr_get_bible,
            commands::retr::retr_update_style_rules,
            commands::retr::retr_set_bible_write_policy,
            commands::retr::retr_upsert_character,
            commands::retr::retr_delete_character,
            commands::retr::retr_upsert_glossary_term,
            commands::retr::retr_delete_glossary_term,
            commands::retr::retr_save_bible_batch,
            commands::retr::retr_recompute_qa,
            commands::retr::retr_export_tl,
            commands::retr::retr_find_tm_exact,
            commands::retr::retr_open_in_explorer,
            commands::agent::retr_endpoints_list,
            commands::agent::retr_endpoint_upsert,
            commands::agent::retr_endpoint_delete,
            commands::agent::retr_endpoint_set_active,
            commands::agent::retr_endpoint_key_set,
            commands::agent::retr_endpoint_key_delete,
            commands::agent::retr_endpoint_list_models,
            commands::agent::retr_endpoint_probe_models,
            commands::agent::retr_endpoint_list_models_info,
            commands::agent::retr_endpoint_probe_models_info,
            commands::agent::retr_harnesses_detect,
            commands::agent::retr_harness_upsert,
            commands::agent::retr_harness_delete,
            commands::agent::retr_harness_set_active,
            commands::agent::retr_harness_list_models,
            commands::agent::retr_harness_saved_models,
            commands::agent::retr_harness_quotas,
            commands::agent::retr_harness_auth_check,
            commands::agent::retr_harness_auth_login,
            commands::agent::retr_harness_auth_submit_input,
            commands::agent::retr_harness_auth_cancel,
            commands::agent::retr_harness_auth_logout,
            commands::agent::retr_resolve_qa_issue,
            commands::agent::retr_clear_qa_resolution,
            commands::agent::retr_list_qa_rules,
            commands::agent::retr_upsert_qa_rule,
            commands::agent::retr_delete_qa_rule,
            commands::agent::retr_list_sessions,
            commands::agent::retr_create_session,
            commands::agent::retr_rename_session,
            commands::agent::retr_finish_session,
            commands::agent::retr_delete_session,
            commands::agent::retr_list_messages,
            commands::agent::retr_preview_message_rewind,
            commands::agent::retr_delete_chat_message,
            commands::agent::retr_edit_chat_message,
            commands::agent::retr_agent_send,
            commands::agent::retr_agent_retry,
            commands::agent::retr_agent_compact_session,
            commands::agent::retr_agent_queue,
            commands::agent::retr_agent_unqueue,
            commands::agent::retr_agent_cancel,
            commands::agent::retr_agent_build_bible,
            commands::agent::retr_agent_inline_edit,
            commands::agent::retr_batch_list,
            commands::agent::retr_batch_start,
            commands::agent::retr_batch_pause,
            commands::agent::retr_batch_resume,
            commands::agent::retr_batch_cancel,
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}

#[cfg(test)]
mod tests {
    use super::startup_background;

    /// Цвета повторяют CSS, иначе при запуске будет заметна смена фона.
    #[test]
    fn startup_background_matches_theme_css() {
        let css = include_str!("../../frontend/src/styles/global.css");
        for theme in ["carbon", "obsidian", "index"] {
            let block = css
                .split_once(&format!(":root[data-theme=\"{theme}\"]"))
                .expect("theme block")
                .1;
            let value = block.split_once("--s-dim: #").expect("--s-dim").1;
            let c = startup_background(theme, false);
            assert_eq!(
                value[..6],
                format!("{:02x}{:02x}{:02x}", c.0, c.1, c.2),
                "{theme}"
            );
        }
        assert_eq!(
            startup_background("system", true),
            startup_background("index", false)
        );
        assert_eq!(
            startup_background("system", false),
            startup_background("carbon", false)
        );
    }
}
