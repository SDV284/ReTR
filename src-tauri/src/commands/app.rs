//! Команды приложения: информация об окружении и контролируемый выход.

use std::sync::atomic::Ordering;

use serde::Serialize;
use tauri::{Emitter, Manager, State, Url};
use tauri_plugin_updater::UpdaterExt;

use crate::error::AppError;
use crate::settings::UpdateChannel;
use crate::{lock, sidecar, AppState};

use super::EmptyOk;

#[derive(Debug, Serialize)]
pub struct AboutOk {
    pub name: String,
    pub version: String,
    pub log_dir: Option<String>,
    pub config_dir: Option<String>,
    pub unrpyc_available: bool,
    pub default_update_channel: UpdateChannel,
}

#[derive(Debug, Clone, Serialize)]
pub struct AvailableUpdatePayload {
    pub version: String,
    pub current_version: String,
    pub channel: UpdateChannel,
    pub date: Option<String>,
    pub body: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct UpdateCheckResult {
    pub channel: UpdateChannel,
    pub current_version: String,
    pub available: Option<AvailableUpdatePayload>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(tag = "event", content = "data")]
pub enum UpdateProgressPayload {
    #[serde(rename_all = "camelCase")]
    Started {
        content_length: Option<u64>,
    },
    #[serde(rename_all = "camelCase")]
    Progress {
        chunk_length: usize,
    },
    Finished,
}

#[tauri::command(rename_all = "snake_case")]
pub async fn app_about<R: tauri::Runtime>(app: tauri::AppHandle<R>) -> Result<AboutOk, AppError> {
    let name = app.package_info().name.clone();
    let version = app.package_info().version.to_string();
    let default_update_channel = UpdateChannel::default_for_version(&version);
    Ok(AboutOk {
        name,
        version,
        log_dir: app
            .path()
            .app_log_dir()
            .ok()
            .map(|p| p.to_string_lossy().into_owned()),
        config_dir: app
            .path()
            .app_config_dir()
            .ok()
            .map(|p| p.to_string_lossy().into_owned()),
        unrpyc_available: sidecar::unrpyc_available(),
        default_update_channel,
    })
}

/// Подтверждённый пользователем выход из приложения: отменяет активные задачи и закрывает окно.
#[tauri::command(rename_all = "snake_case")]
pub async fn app_exit<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    state: State<'_, AppState>,
) -> Result<EmptyOk, AppError> {
    state.exiting.store(true, Ordering::SeqCst);
    lock(&state.jobs).cancel_all();
    for (_, token) in lock(&state.chat_cancels).drain() {
        token.cancel();
    }
    for (_, token) in lock(&state.batch_cancels).drain() {
        token.cancel();
    }
    for (_, token) in lock(&state.harness_auth_cancels).drain() {
        token.cancel();
    }
    app.exit(0);
    Ok(EmptyOk {})
}

/// Синхронизирует счётчики несохранённых черновиков и активных записей редактора для защиты выхода (R6).
#[tauri::command(rename_all = "snake_case")]
pub async fn app_set_unsaved_state(
    state: State<'_, AppState>,
    unsaved_drafts: usize,
    pending_saves: usize,
) -> Result<EmptyOk, AppError> {
    state.unsaved_drafts.store(unsaved_drafts, Ordering::SeqCst);
    state.pending_saves.store(pending_saves, Ordering::SeqCst);
    Ok(EmptyOk {})
}

/// Устанавливает значок главного окна Tauri (`carbon` / `index` / `obsidian`).
#[tauri::command(rename_all = "snake_case")]
pub async fn app_set_window_icon<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    variant: String,
) -> Result<EmptyOk, AppError> {
    let parsed = crate::icon::parse_explicit_variant(&variant)
        .ok_or_else(|| AppError::Validation(format!("unknown icon variant: {variant}")))?;
    if let Some(window) = app.get_webview_window("main") {
        crate::icon::apply_window_icon_variant(&window, parsed);
    }
    Ok(EmptyOk {})
}

/// Проверяет наличие обновлений в выбранном канале (`release` или `nightly`).
#[tauri::command(rename_all = "snake_case")]
pub async fn app_check_update<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    state: State<'_, AppState>,
    channel: Option<UpdateChannel>,
) -> Result<UpdateCheckResult, AppError> {
    let current_version = app.package_info().version.to_string();
    let configured = lock(&state.settings).get().update_channel;
    let effective_channel = UpdateChannel::resolve(channel.or(configured), &current_version);
    let endpoint = Url::parse(effective_channel.endpoint_url())
        .map_err(|e| AppError::Internal(format!("invalid updater endpoint: {e}")))?;

    let updater = app
        .updater_builder()
        .endpoints(vec![endpoint])
        .map_err(|e| AppError::Internal(format!("updater endpoint error: {e}")))?
        .build()
        .map_err(|e| AppError::Internal(format!("updater init error: {e}")))?;

    let found = updater
        .check()
        .await
        .map_err(|e| AppError::Internal(e.to_string()))?;

    let available = if let Some(update) = found {
        let date = update
            .raw_json
            .get("pub_date")
            .and_then(|v| v.as_str())
            .map(str::to_string);
        let payload = AvailableUpdatePayload {
            version: update.version.clone(),
            current_version: update.current_version.clone(),
            channel: effective_channel,
            date,
            body: update.body.clone(),
        };
        *lock(&state.pending_update) = Some(update);
        Some(payload)
    } else {
        *lock(&state.pending_update) = None;
        None
    };

    Ok(UpdateCheckResult {
        channel: effective_channel,
        current_version,
        available,
    })
}

/// Скачивает и устанавливает последнее найденное обновление, отправляя прогресс через `app://update_progress`.
#[tauri::command(rename_all = "snake_case")]
pub async fn app_install_update<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    state: State<'_, AppState>,
) -> Result<EmptyOk, AppError> {
    let update = lock(&state.pending_update).clone().ok_or_else(|| {
        AppError::NotFound("нет активного дескриптора обновления — повторите проверку".into())
    })?;

    let app_progress = app.clone();
    let app_finish = app.clone();
    let mut first_chunk = true;

    update
        .download_and_install(
            move |chunk_length, content_length| {
                if first_chunk {
                    first_chunk = false;
                    let _ = app_progress.emit(
                        "app://update_progress",
                        UpdateProgressPayload::Started { content_length },
                    );
                }
                let _ = app_progress.emit(
                    "app://update_progress",
                    UpdateProgressPayload::Progress { chunk_length },
                );
            },
            move || {
                let _ = app_finish.emit("app://update_progress", UpdateProgressPayload::Finished);
            },
        )
        .await
        .map_err(|e| AppError::Internal(e.to_string()))?;

    *lock(&state.pending_update) = None;
    Ok(EmptyOk {})
}
