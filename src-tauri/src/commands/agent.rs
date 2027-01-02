//! IPC-команды Этапа 3: API Endpoints, QA-резолвы и правила, мульти-сессии и субагенты,
//! стриминговый BuiltinApiDriver, авто-сборка Библии, inline `Ctrl+K` и возобновляемый `BatchEngine`.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use retr_agent::harness::{resolve_harness_binary, resolve_harness_model_context_limit};
use retr_agent::inbox::{Inbox, QueuedMessage};
use retr_agent::prompts::{build_bible_prompt, language_direction};
use retr_agent::titles::{is_default_title, title_by_api, title_by_harness};
use retr_agent::{
    check_harness_auth, delete_cli_session, delete_harness_profile_dir, detect_harnesses,
    detect_single_harness, fetch_harness_quotas, harness_profile_dir, list_harness_models,
    read_saved_harness_models, remove_sandbox_dir, run_harness_login, run_harness_logout,
    scan_harness_presets, AgentEvent, AgentRunConfig, BatchConfig, BatchEngine, BatchMode,
    BuiltinApiDriver, EntryAttachment, ExternalHarnessRunner, HarnessAuthInfo, HarnessAuthStatus,
    HarnessDetectedInfo, HarnessModelInfo, HarnessPresetInfo, HarnessProfile, HarnessQuotaInfo,
    InlineEditRequest,
};
use retr_mcp::{BatchTriggerFn, McpService, SubagentCancelFn, SubagentTriggerFn};
use retr_project::{
    BatchJobSummary, ChatMessageRow, ChatSessionRow, CheckpointRow, EntryRow, MessageRewindPreview,
    MessageRewindResult, ProjectDb, ProjectOverview, QaAction, QaResolutionRow,
    QaSuppressionRuleInput, QaSuppressionRuleRow, StageEditsReport,
};
use rpy_ai::{ApiEndpoint, ApiProtocol, EndpointClient, ModelInfo, Reasoning};
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Manager, Runtime, State};
use tauri_plugin_opener::OpenerExt;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use crate::error::AppError;
use crate::keystore::mask_key_tail;
use crate::settings::{ModelSlot, Settings};
use crate::turns::PREVIOUS_TURN_TIMEOUT;
use crate::{db_scope_key, lock, AppState};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ApiEndpointInfo {
    #[serde(flatten)]
    pub endpoint: ApiEndpoint,
    pub key_present: bool,
    pub masked_tail: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct EndpointsListOk {
    pub endpoints: Vec<ApiEndpointInfo>,
    pub active_endpoint_id: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct HarnessesListOk {
    pub harnesses: Vec<HarnessDetectedInfo>,
    pub presets: Vec<HarnessPresetInfo>,
    pub active_harness_id: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct HarnessAuthEvent {
    pub harness_id: String,
    pub state: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    #[serde(default)]
    pub needs_input: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auth: Option<HarnessAuthInfo>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct QaRuleMutationResult {
    pub rule: Option<QaSuppressionRuleRow>,
    pub checkpoint_id: i64,
    pub rules: Vec<QaSuppressionRuleRow>,
    pub overview: ProjectOverview,
    pub checkpoints: Vec<CheckpointRow>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct QaResolveResult {
    pub resolution: QaResolutionRow,
    pub entry: EntryRow,
    pub overview: ProjectOverview,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct InlineEditResult {
    pub report: StageEditsReport,
    pub overview: ProjectOverview,
}

fn endpoint_key_name(id: &str) -> String {
    format!("endpoint:{id}")
}

#[derive(Clone, Debug)]
struct ActiveProjectContext {
    db_path: PathBuf,
    game_root: String,
    target_lang: String,
    tl_dir: PathBuf,
}

#[derive(Serialize)]
struct ScopedAgentEvent<'a> {
    game_root: &'a str,
    target_lang: &'a str,
    #[serde(flatten)]
    event: &'a AgentEvent,
}

fn emit_scoped_agent_event<R: Runtime>(
    app: &AppHandle<R>,
    game_root: &str,
    target_lang: &str,
    ev: &AgentEvent,
) {
    let payload = ScopedAgentEvent {
        game_root,
        target_lang,
        event: ev,
    };
    let _ = app.emit("agent://event", &payload);
}

fn ensure_expected_project(
    proj: &crate::commands::retr::ActiveRetrProject,
    expected_project_key: Option<&str>,
) -> Result<(), AppError> {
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
    Ok(())
}

fn active_project_context(
    state: &AppState,
    expected_project_key: Option<&str>,
) -> Result<ActiveProjectContext, AppError> {
    let guard = lock(&state.retr);
    let proj = guard
        .as_ref()
        .ok_or_else(|| AppError::NotFound("no active ReTR project".to_string()))?;
    ensure_expected_project(proj, expected_project_key)?;
    Ok(ActiveProjectContext {
        db_path: proj.db_path.clone(),
        game_root: proj.game_root.to_string_lossy().into_owned(),
        target_lang: proj.target_lang.clone(),
        tl_dir: proj.tl_dir.clone(),
    })
}

fn resolve_harness_profile(
    state: &AppState,
    harness_id: Option<&str>,
    endpoint_id: Option<&str>,
) -> Option<HarnessProfile> {
    let settings = lock(&state.settings).get().clone();
    let explicit_harness = harness_id.map(str::trim).filter(|s| !s.is_empty());
    let explicit_ep = endpoint_id.map(str::trim).filter(|s| !s.is_empty());
    let target_id = if let Some(hid) = explicit_harness {
        Some(hid.to_string())
    } else if explicit_ep.is_none() {
        settings.active_harness_id.clone()
    } else {
        None
    }?;
    settings
        .external_harnesses
        .into_iter()
        .find(|p| p.id == target_id)
}

fn resolve_endpoint_and_key(
    state: &AppState,
    endpoint_id: Option<&str>,
) -> Result<(ApiEndpoint, Option<String>), AppError> {
    let settings = lock(&state.settings).get().clone();
    let target_id = endpoint_id
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .or(settings.active_endpoint_id.as_deref());

    let ep = match target_id {
        Some(id) => settings
            .api_endpoints
            .iter()
            .find(|e| e.id == id)
            .cloned()
            .ok_or_else(|| AppError::NotFound(format!("API endpoint `{id}` not found")))?,
        None => settings.api_endpoints.first().cloned().ok_or_else(|| {
            AppError::Validation(
                "Нет настроенных API Endpoints. Добавьте эндпоинт в Настройках.".into(),
            )
        })?,
    };
    let key = state.keys.get(&endpoint_key_name(&ep.id))?;
    Ok((ep, key))
}

#[derive(Clone, Debug)]
enum ExecutionTarget {
    Api {
        endpoint: ApiEndpoint,
        api_key: Option<String>,
        model_override: Option<String>,
    },
    Harness {
        profile: HarnessProfile,
        model_override: Option<String>,
        reasoning: Reasoning,
    },
}

struct RoutedTarget {
    target: ExecutionTarget,
    note: Option<String>,
}

fn resolve_harness_by_id(
    settings: &crate::settings::Settings,
    harness_id: &str,
) -> Result<HarnessProfile, AppError> {
    settings
        .external_harnesses
        .iter()
        .find(|p| p.id == harness_id)
        .cloned()
        .ok_or_else(|| AppError::NotFound(format!("внешний harness `{harness_id}` не найден")))
}

fn apply_model_and_reasoning(
    parent: &ExecutionTarget,
    model: Option<String>,
    reasoning: Option<Reasoning>,
) -> ExecutionTarget {
    match parent.clone() {
        ExecutionTarget::Api {
            mut endpoint,
            api_key,
            model_override,
        } => {
            if let Some(r) = reasoning {
                endpoint.reasoning = r;
            }
            ExecutionTarget::Api {
                endpoint,
                api_key,
                model_override: model.or(model_override),
            }
        }
        ExecutionTarget::Harness {
            profile,
            model_override,
            reasoning: parent_reasoning,
        } => ExecutionTarget::Harness {
            profile,
            model_override: model.or(model_override),
            reasoning: reasoning.unwrap_or(parent_reasoning),
        },
    }
}

fn resolve_routed_target(
    state: &AppState,
    parent: &ExecutionTarget,
    profile: Option<&str>,
    req_harness_id: Option<&str>,
    req_endpoint_id: Option<&str>,
    req_model: Option<&str>,
) -> Result<RoutedTarget, AppError> {
    let settings = lock(&state.settings).get().clone();
    let clean_hid = req_harness_id.map(str::trim).filter(|s| !s.is_empty());
    let clean_ep_id = req_endpoint_id.map(str::trim).filter(|s| !s.is_empty());
    let clean_model = req_model.map(str::trim).filter(|s| !s.is_empty());
    let mut note: Option<String> = None;

    if clean_hid.is_some() || clean_ep_id.is_some() || clean_model.is_some() {
        if settings.subagent_allow_model_override {
            if let Some(hid) = clean_hid {
                let hp = resolve_harness_by_id(&settings, hid)?;
                let model_override = clean_model.map(ToString::to_string).or_else(|| {
                    if hp.default_model.trim().is_empty() {
                        None
                    } else {
                        Some(hp.default_model.clone())
                    }
                });
                let reasoning = hp.reasoning;
                return Ok(RoutedTarget {
                    target: ExecutionTarget::Harness {
                        profile: hp,
                        model_override,
                        reasoning,
                    },
                    note: None,
                });
            }
            if let Some(eid) = clean_ep_id {
                let (endpoint, api_key) = resolve_endpoint_and_key(state, Some(eid))?;
                let model_override = clean_model
                    .map(ToString::to_string)
                    .or_else(|| Some(endpoint.default_model.clone()));
                return Ok(RoutedTarget {
                    target: ExecutionTarget::Api {
                        endpoint,
                        api_key,
                        model_override,
                    },
                    note: None,
                });
            }
            return Ok(RoutedTarget {
                target: apply_model_and_reasoning(
                    parent,
                    clean_model.map(ToString::to_string),
                    None,
                ),
                note: None,
            });
        }
        note = Some(
            "Явный выбор harness_id/endpoint_id/model отключён в Настройках — использован настроенный профиль."
                .to_string(),
        );
    }

    let slot = match profile
        .map(str::trim)
        .unwrap_or("same")
        .to_ascii_lowercase()
        .as_str()
    {
        "fast" => Some(&settings.subagent_fast_slot),
        "strong" => Some(&settings.subagent_strong_slot),
        _ => None,
    };

    if let Some(slot) = slot {
        match resolve_slot(state, &settings, slot) {
            Ok(Some(target)) => return Ok(RoutedTarget { target, note }),
            Ok(None) => {
                let model = slot_model(slot);
                if model.is_some() || slot.reasoning.is_some() {
                    return Ok(RoutedTarget {
                        target: apply_model_and_reasoning(parent, model, slot.reasoning),
                        note,
                    });
                }
            }
            Err(err) => note = Some(format!("{err} — использован текущий драйвер.")),
        }
    }

    Ok(RoutedTarget {
        target: parent.clone(),
        note,
    })
}

fn slot_model(slot: &ModelSlot) -> Option<String> {
    slot.model
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string)
}

/// Подключение и модель из слота настроек. `None`: слот не называет подключение.
fn resolve_slot(
    state: &AppState,
    settings: &Settings,
    slot: &ModelSlot,
) -> Result<Option<ExecutionTarget>, String> {
    let clean = |v: &Option<String>| v.as_deref().map(str::trim).unwrap_or("").to_string();
    let (hid, eid) = (clean(&slot.harness_id), clean(&slot.endpoint_id));
    if !hid.is_empty() {
        let profile = resolve_harness_by_id(settings, &hid)
            .map_err(|e| format!("Слот модели указывает на недоступный harness `{hid}` ({e})"))?;
        return Ok(Some(ExecutionTarget::Harness {
            model_override: slot_model(slot)
                .or_else(|| Some(profile.default_model.clone()))
                .filter(|m| !m.trim().is_empty()),
            reasoning: slot.reasoning.unwrap_or(profile.reasoning),
            profile,
        }));
    }
    if !eid.is_empty() {
        let (mut endpoint, api_key) = resolve_endpoint_and_key(state, Some(&eid))
            .map_err(|e| format!("Слот модели указывает на недоступный эндпоинт `{eid}` ({e})"))?;
        if let Some(r) = slot.reasoning {
            endpoint.reasoning = r;
        }
        return Ok(Some(ExecutionTarget::Api {
            model_override: slot_model(slot).or_else(|| Some(endpoint.default_model.clone())),
            endpoint,
            api_key,
        }));
    }
    Ok(None)
}

fn build_endpoints_list(state: &AppState) -> Result<EndpointsListOk, AppError> {
    let s = lock(&state.settings).get().clone();
    let mut out = Vec::with_capacity(s.api_endpoints.len());
    for ep in s.api_endpoints {
        let key = state.keys.get(&endpoint_key_name(&ep.id)).ok().flatten();
        let key_present = key.as_ref().is_some_and(|k| !k.trim().is_empty());
        let masked_tail = key.as_deref().map(mask_key_tail);
        out.push(ApiEndpointInfo {
            endpoint: ep,
            key_present,
            masked_tail,
        });
    }
    Ok(EndpointsListOk {
        endpoints: out,
        active_endpoint_id: s.active_endpoint_id,
    })
}

// ── 1. API Endpoints CRUD + Keyring + List Models ────────────────────────────

#[tauri::command(rename_all = "snake_case")]
pub async fn retr_endpoints_list(state: State<'_, AppState>) -> Result<EndpointsListOk, AppError> {
    build_endpoints_list(&state)
}

#[tauri::command(rename_all = "snake_case")]
pub async fn retr_endpoint_upsert(
    state: State<'_, AppState>,
    endpoint: ApiEndpoint,
    api_key: Option<String>,
) -> Result<EndpointsListOk, AppError> {
    if endpoint.id.trim().is_empty() || endpoint.name.trim().is_empty() {
        return Err(AppError::Validation(
            "id и name эндпоинта не могут быть пустыми".into(),
        ));
    }
    if let Some(k) = api_key {
        let trimmed = k.trim();
        if !trimmed.is_empty() {
            state.keys.set(&endpoint_key_name(&endpoint.id), trimmed)?;
        }
    }
    {
        let mut store = lock(&state.settings);
        let mut list = store.get().api_endpoints.clone();
        if let Some(slot) = list.iter_mut().find(|e| e.id == endpoint.id) {
            *slot = endpoint.clone();
        } else {
            list.push(endpoint.clone());
        }
        let active = if store.get().active_harness_id.is_some() {
            None
        } else {
            store
                .get()
                .active_endpoint_id
                .clone()
                .or_else(|| Some(endpoint.id.clone()))
        };
        store.patch(serde_json::json!({
            "api_endpoints": list,
            "active_endpoint_id": active,
        }))?;
    }
    build_endpoints_list(&state)
}

#[tauri::command(rename_all = "snake_case")]
pub async fn retr_endpoint_delete(
    state: State<'_, AppState>,
    id: String,
) -> Result<EndpointsListOk, AppError> {
    let _ = state.keys.delete(&endpoint_key_name(&id));
    {
        let mut store = lock(&state.settings);
        let mut list = store.get().api_endpoints.clone();
        list.retain(|e| e.id != id);
        let active = if store.get().active_endpoint_id.as_deref() == Some(id.as_str()) {
            list.first().map(|e| e.id.clone())
        } else {
            store.get().active_endpoint_id.clone()
        };
        store.patch(serde_json::json!({
            "api_endpoints": list,
            "active_endpoint_id": active,
        }))?;
    }
    build_endpoints_list(&state)
}

#[tauri::command(rename_all = "snake_case")]
pub async fn retr_endpoint_set_active(
    state: State<'_, AppState>,
    id: Option<String>,
) -> Result<EndpointsListOk, AppError> {
    {
        let mut store = lock(&state.settings);
        let patch = if id.is_some() {
            serde_json::json!({ "active_endpoint_id": id, "active_harness_id": null })
        } else {
            serde_json::json!({ "active_endpoint_id": id })
        };
        store.patch(patch)?;
    }
    build_endpoints_list(&state)
}

// ── 1b. External CLI/ACP Harnesses ──────────────────────

fn build_fast_detected_info(
    profile: &HarnessProfile,
    presets: &[HarnessPresetInfo],
) -> HarnessDetectedInfo {
    let kind = profile.resolved_kind();
    let preset = presets.iter().find(|p| p.kind == kind);
    let (installed, binary_path, version) = if profile
        .binary_override
        .as_deref()
        .is_some_and(|s| !s.trim().is_empty())
    {
        let bin = resolve_harness_binary(profile);
        (
            bin.is_some(),
            bin.map(|p| p.to_string_lossy().to_string()),
            None,
        )
    } else if let Some(p) = preset {
        (p.installed, p.binary_path.clone(), p.version.clone())
    } else {
        let bin = resolve_harness_binary(profile);
        (
            bin.is_some(),
            bin.map(|p| p.to_string_lossy().to_string()),
            None,
        )
    };
    HarnessDetectedInfo {
        id: profile.id.clone(),
        name: profile.name.clone(),
        kind,
        driver_kind: profile.driver_kind,
        installed,
        binary_path,
        version_warning: version.as_deref().and_then(|v| kind.version_warning(v)),
        version,
        auth_status: if installed {
            HarnessAuthStatus::Unauthenticated
        } else {
            HarnessAuthStatus::NotInstalled
        },
        auth_account: None,
        auth_detail: Some(if installed {
            "Изолированный профиль — нажмите «Войти»".into()
        } else {
            kind.install_hint().to_string()
        }),
        install_hint: kind.install_hint().to_string(),
        login_mode: kind.login_mode().to_string(),
        profile_dir: harness_profile_dir(&profile.id)
            .to_string_lossy()
            .to_string(),
        default_model: profile.default_model.clone(),
        reasoning: profile.reasoning,
        extra_args: profile.extra_args.clone(),
        strict_isolation: profile.strict_isolation,
        binary_override: profile.binary_override.clone(),
        supports_model_listing: true,
    }
}

fn assemble_cached_harnesses_list(
    state: &AppState,
    saved: &[HarnessProfile],
    active: Option<String>,
) -> HarnessesListOk {
    let presets = lock(&state.harness_presets_cache).clone();
    let cache = lock(&state.harness_detected_cache);
    let harnesses = saved
        .iter()
        .map(|p| {
            if let Some(cached) = cache.get(&p.id) {
                let mut merged = cached.clone();
                merged.name = p.name.clone();
                merged.default_model = p.default_model.clone();
                merged.reasoning = p.reasoning;
                merged.extra_args = p.extra_args.clone();
                merged.strict_isolation = p.strict_isolation;
                merged.binary_override = p.binary_override.clone();
                merged
            } else {
                build_fast_detected_info(p, &presets)
            }
        })
        .collect();
    HarnessesListOk {
        harnesses,
        presets,
        active_harness_id: active,
    }
}

fn update_cached_auth(state: &AppState, id: &str, auth: &HarnessAuthInfo) {
    if let Some(entry) = lock(&state.harness_detected_cache).get_mut(id) {
        entry.auth_status = auth.status;
        entry.auth_account = auth.account.clone();
        entry.auth_detail = auth.detail.clone();
    }
}

#[tauri::command(rename_all = "snake_case")]
pub async fn retr_harnesses_detect(
    state: State<'_, AppState>,
) -> Result<HarnessesListOk, AppError> {
    let (saved, active) = {
        let s = lock(&state.settings).get().clone();
        (s.external_harnesses, s.active_harness_id)
    };
    let (harnesses, presets) = tokio::join!(detect_harnesses(&saved), scan_harness_presets());
    {
        let mut cache = lock(&state.harness_detected_cache);
        cache.clear();
        for h in &harnesses {
            cache.insert(h.id.clone(), h.clone());
        }
    }
    *lock(&state.harness_presets_cache) = presets.clone();
    Ok(HarnessesListOk {
        harnesses,
        presets,
        active_harness_id: active,
    })
}

#[tauri::command(rename_all = "snake_case")]
pub async fn retr_harness_upsert(
    state: State<'_, AppState>,
    mut profile: HarnessProfile,
) -> Result<HarnessesListOk, AppError> {
    profile.id = profile.id.trim().to_string();
    profile.name = profile.name.trim().to_string();
    if profile.id.is_empty() {
        return Err(AppError::Validation(
            "ID подключения не может быть пустым".into(),
        ));
    }
    let kind = profile.resolved_kind();
    profile.kind = Some(kind);
    profile.driver_kind = kind.default_driver_kind();
    if profile.name.is_empty() {
        profile.name = kind.default_name().to_string();
    }

    let (saved, active, binary_changed) = {
        let mut store = lock(&state.settings);
        let mut list = store.get().external_harnesses.clone();
        let prev_bin = list
            .iter()
            .find(|p| p.id == profile.id)
            .and_then(|p| p.binary_override.clone());
        let binary_changed = prev_bin != profile.binary_override;
        if let Some(slot) = list.iter_mut().find(|p| p.id == profile.id) {
            *slot = profile.clone();
        } else {
            list.push(profile.clone());
        }
        store.patch(serde_json::json!({ "external_harnesses": list }))?;
        let s = store.get();
        (
            s.external_harnesses.clone(),
            s.active_harness_id.clone(),
            binary_changed,
        )
    };

    let has_cached = lock(&state.harness_detected_cache).contains_key(&profile.id);
    if !has_cached {
        // Новый профиль: если путь не переопределён, используем кэш пресетов (мгновенно, 0 подпроцессов!)
        let info = if profile
            .binary_override
            .as_deref()
            .is_some_and(|s| !s.trim().is_empty())
        {
            detect_single_harness(profile.clone(), false).await
        } else {
            let presets = lock(&state.harness_presets_cache).clone();
            build_fast_detected_info(&profile, &presets)
        };
        lock(&state.harness_detected_cache).insert(profile.id.clone(), info);
    } else if binary_changed {
        let info = detect_single_harness(profile.clone(), true).await;
        lock(&state.harness_detected_cache).insert(profile.id.clone(), info);
    }

    Ok(assemble_cached_harnesses_list(&state, &saved, active))
}

#[tauri::command(rename_all = "snake_case")]
pub async fn retr_harness_delete(
    state: State<'_, AppState>,
    id: String,
    wipe_profile_data: Option<bool>,
) -> Result<HarnessesListOk, AppError> {
    if let Some(tok) = lock(&state.harness_auth_cancels).remove(&id) {
        tok.cancel();
    }
    lock(&state.harness_auth_inputs).remove(&id);
    lock(&state.harness_detected_cache).remove(&id);
    if wipe_profile_data.unwrap_or(true) {
        let _ = delete_harness_profile_dir(&id);
    }
    let (saved, active) = {
        let mut store = lock(&state.settings);
        let mut list = store.get().external_harnesses.clone();
        list.retain(|p| p.id != id);
        let next_active = if store.get().active_harness_id.as_deref() == Some(id.as_str()) {
            None
        } else {
            store.get().active_harness_id.clone()
        };
        store.patch(serde_json::json!({
            "external_harnesses": list,
            "active_harness_id": next_active,
        }))?;
        let s = store.get();
        (s.external_harnesses.clone(), s.active_harness_id.clone())
    };
    Ok(assemble_cached_harnesses_list(&state, &saved, active))
}

#[tauri::command(rename_all = "snake_case")]
pub async fn retr_harness_set_active(
    state: State<'_, AppState>,
    id: Option<String>,
) -> Result<HarnessesListOk, AppError> {
    if let Some(ref hid) = id {
        let profile = {
            let s = lock(&state.settings).get().clone();
            resolve_harness_by_id(&s, hid)?
        };
        if resolve_harness_binary(&profile).is_none() {
            return Err(AppError::Validation(format!(
                "CLI-программа для «{}» не установлена на ПК. Установите её или укажите путь к бинарнику.",
                profile.name
            )));
        }
    }
    let (saved, active) = {
        let mut store = lock(&state.settings);
        let patch = if id.is_some() {
            // Активен ровно один источник: выбор CLI снимает активность API Endpoint.
            serde_json::json!({ "active_harness_id": id, "active_endpoint_id": null })
        } else {
            serde_json::json!({ "active_harness_id": id })
        };
        store.patch(patch)?;
        let s = store.get();
        (s.external_harnesses.clone(), s.active_harness_id.clone())
    };
    Ok(assemble_cached_harnesses_list(&state, &saved, active))
}

#[tauri::command(rename_all = "snake_case")]
pub async fn retr_harness_list_models(
    state: State<'_, AppState>,
    id: String,
) -> Result<Vec<HarnessModelInfo>, AppError> {
    let profile = {
        let s = lock(&state.settings).get().clone();
        resolve_harness_by_id(&s, &id)?
    };
    list_harness_models(&profile)
        .await
        .map_err(AppError::Internal)
}

/// Списки моделей с прошлого раза, по ID подключения.
#[tauri::command(rename_all = "snake_case")]
pub async fn retr_harness_saved_models(
    state: State<'_, AppState>,
) -> Result<HashMap<String, Vec<HarnessModelInfo>>, AppError> {
    let saved = lock(&state.settings).get().external_harnesses.clone();
    Ok(saved
        .into_iter()
        .filter_map(|p| Some((p.id.clone(), read_saved_harness_models(&p.id)?)))
        .collect())
}

#[tauri::command(rename_all = "snake_case")]
pub async fn retr_harness_quotas(
    state: State<'_, AppState>,
) -> Result<Vec<HarnessQuotaInfo>, AppError> {
    let saved = lock(&state.settings).get().external_harnesses.clone();
    Ok(fetch_harness_quotas(&saved).await)
}

#[tauri::command(rename_all = "snake_case")]
pub async fn retr_harness_auth_check(
    state: State<'_, AppState>,
    id: String,
) -> Result<HarnessAuthInfo, AppError> {
    let profile = {
        let s = lock(&state.settings).get().clone();
        resolve_harness_by_id(&s, &id)?
    };
    let auth = check_harness_auth(&profile).await;
    update_cached_auth(&state, &id, &auth);
    Ok(auth)
}

#[tauri::command(rename_all = "snake_case")]
pub async fn retr_harness_auth_login<R: Runtime>(
    app: AppHandle<R>,
    state: State<'_, AppState>,
    id: String,
    provider: Option<String>,
) -> Result<(), AppError> {
    let profile = {
        let s = lock(&state.settings).get().clone();
        resolve_harness_by_id(&s, &id)?
    };
    if resolve_harness_binary(&profile).is_none() {
        return Err(AppError::Validation(format!(
            "CLI-программа для «{}» не найдена на ПК. {}",
            profile.name,
            profile.resolved_kind().install_hint()
        )));
    }

    let cancel = CancellationToken::new();
    {
        let mut cancels = lock(&state.harness_auth_cancels);
        if let Some(prev) = cancels.insert(id.clone(), cancel.clone()) {
            prev.cancel();
        }
    }
    let (stdin_tx, stdin_rx) = mpsc::channel::<String>(4);
    lock(&state.harness_auth_inputs).insert(id.clone(), stdin_tx);

    let _ = app.emit(
        "harness://auth-event",
        &HarnessAuthEvent {
            harness_id: id.clone(),
            state: "running".into(),
            message: Some(format!("Запуск входа для «{}»…", profile.name)),
            url: None,
            needs_input: false,
            auth: None,
        },
    );

    let app_bg = app.clone();
    let hid = id.clone();
    tauri::async_runtime::spawn(async move {
        let app_cb = app_bg.clone();
        let hid_cb = hid.clone();
        let opened_browser = Arc::new(AtomicBool::new(false));
        let open_browser = profile.resolved_kind().login_needs_browser_open();
        let res = run_harness_login(
            &profile,
            provider.as_deref(),
            Some(stdin_rx),
            move |line, url, needs_input| {
                if needs_input && open_browser {
                    if let Some(ref u) = url {
                        if !opened_browser.swap(true, Ordering::SeqCst) {
                            let _ = app_cb.opener().open_url(u, None::<&str>);
                        }
                    }
                }
                let _ = app_cb.emit(
                    "harness://auth-event",
                    &HarnessAuthEvent {
                        harness_id: hid_cb.clone(),
                        state: if needs_input {
                            "awaiting_input".into()
                        } else {
                            "output".into()
                        },
                        message: Some(line),
                        url,
                        needs_input,
                        auth: None,
                    },
                );
            },
            cancel,
        )
        .await;

        let st = app_bg.state::<AppState>();
        lock(&st.harness_auth_cancels).remove(&hid);
        lock(&st.harness_auth_inputs).remove(&hid);

        match res {
            Ok(auth) => {
                update_cached_auth(&st, &hid, &auth);
                let _ = app_bg.emit(
                    "harness://auth-event",
                    &HarnessAuthEvent {
                        harness_id: hid,
                        state: "done".into(),
                        message: auth.detail.clone(),
                        url: None,
                        needs_input: false,
                        auth: Some(auth),
                    },
                );
            }
            Err(err) => {
                let _ = app_bg.emit(
                    "harness://auth-event",
                    &HarnessAuthEvent {
                        harness_id: hid,
                        state: "error".into(),
                        message: Some(err),
                        url: None,
                        needs_input: false,
                        auth: None,
                    },
                );
            }
        }
    });

    Ok(())
}

#[tauri::command(rename_all = "snake_case")]
pub async fn retr_harness_auth_submit_input(
    state: State<'_, AppState>,
    id: String,
    input: String,
) -> Result<(), AppError> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return Err(AppError::Validation(
            "Вставьте код авторизации или URL из браузера".into(),
        ));
    }
    let tx = lock(&state.harness_auth_inputs)
        .get(&id)
        .cloned()
        .ok_or_else(|| {
            AppError::NotFound("Нет активного процесса входа для этого профиля".into())
        })?;
    tx.send(trimmed.to_string())
        .await
        .map_err(|_| AppError::Internal("Процесс входа уже завершён".into()))?;
    Ok(())
}

#[tauri::command(rename_all = "snake_case")]
pub async fn retr_harness_auth_cancel(
    state: State<'_, AppState>,
    id: String,
) -> Result<bool, AppError> {
    lock(&state.harness_auth_inputs).remove(&id);
    if let Some(tok) = lock(&state.harness_auth_cancels).remove(&id) {
        tok.cancel();
        return Ok(true);
    }
    Ok(false)
}

#[tauri::command(rename_all = "snake_case")]
pub async fn retr_harness_auth_logout(
    state: State<'_, AppState>,
    id: String,
) -> Result<HarnessAuthInfo, AppError> {
    let profile = {
        let s = lock(&state.settings).get().clone();
        resolve_harness_by_id(&s, &id)?
    };
    let auth = run_harness_logout(&profile)
        .await
        .map_err(AppError::Internal)?;
    update_cached_auth(&state, &id, &auth);
    Ok(auth)
}

#[tauri::command(rename_all = "snake_case")]
pub async fn retr_endpoint_key_set(
    state: State<'_, AppState>,
    id: String,
    key: String,
) -> Result<EndpointsListOk, AppError> {
    let trimmed = key.trim();
    if trimmed.is_empty() {
        return Err(AppError::Validation("API key cannot be empty".into()));
    }
    state.keys.set(&endpoint_key_name(&id), trimmed)?;
    build_endpoints_list(&state)
}

#[tauri::command(rename_all = "snake_case")]
pub async fn retr_endpoint_key_delete(
    state: State<'_, AppState>,
    id: String,
) -> Result<EndpointsListOk, AppError> {
    state.keys.delete(&endpoint_key_name(&id))?;
    build_endpoints_list(&state)
}

#[tauri::command(rename_all = "snake_case")]
pub async fn retr_endpoint_list_models(
    state: State<'_, AppState>,
    id: String,
) -> Result<Vec<String>, AppError> {
    let (ep, key) = resolve_endpoint_and_key(&state, Some(&id))?;
    let client = EndpointClient::new(ep, key);
    Ok(client.list_models().await?)
}

/// Загружает список моделей прямо из формы добавления/редактирования эндпоинта (до сохранения).
/// Если `api_key` не передан, но указан `endpoint_id`, берёт сохранённый ключ из OS Keyring.
#[tauri::command(rename_all = "snake_case")]
pub async fn retr_endpoint_probe_models(
    state: State<'_, AppState>,
    protocol: ApiProtocol,
    base_url: String,
    api_key: Option<String>,
    endpoint_id: Option<String>,
) -> Result<Vec<String>, AppError> {
    let key = match api_key.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        Some(k) => Some(k.to_string()),
        None => match endpoint_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            Some(id) => state.keys.get(&endpoint_key_name(id))?,
            None => None,
        },
    };
    let ep = ApiEndpoint {
        id: endpoint_id.unwrap_or_else(|| "probe".to_string()),
        name: "probe".to_string(),
        protocol,
        base_url: base_url.trim().to_string(),
        default_model: String::new(),
        reasoning: rpy_ai::Reasoning::Auto,
        max_concurrency: 1,
        request_delay_ms: 0,
        context_limit: None,
    };
    let client = EndpointClient::new(ep, key);
    Ok(client.list_models().await?)
}

/// Возвращает список моделей вместе с реальным `context_limit` от провайдера.
#[tauri::command(rename_all = "snake_case")]
pub async fn retr_endpoint_list_models_info(
    state: State<'_, AppState>,
    id: String,
) -> Result<Vec<ModelInfo>, AppError> {
    let (ep, key) = resolve_endpoint_and_key(&state, Some(&id))?;
    let client = EndpointClient::new(ep, key);
    Ok(client.list_models_info().await?)
}

/// Загружает модели вместе с `context_limit` прямо из формы эндпоинта (до сохранения).
#[tauri::command(rename_all = "snake_case")]
pub async fn retr_endpoint_probe_models_info(
    state: State<'_, AppState>,
    protocol: ApiProtocol,
    base_url: String,
    api_key: Option<String>,
    endpoint_id: Option<String>,
) -> Result<Vec<ModelInfo>, AppError> {
    let key = match api_key.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        Some(k) => Some(k.to_string()),
        None => match endpoint_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            Some(id) => state.keys.get(&endpoint_key_name(id))?,
            None => None,
        },
    };
    let ep = ApiEndpoint {
        id: endpoint_id.unwrap_or_else(|| "probe".to_string()),
        name: "probe".to_string(),
        protocol,
        base_url: base_url.trim().to_string(),
        default_model: String::new(),
        reasoning: rpy_ai::Reasoning::Auto,
        max_concurrency: 1,
        request_delay_ms: 0,
        context_limit: None,
    };
    let client = EndpointClient::new(ep, key);
    Ok(client.list_models_info().await?)
}

// ── 2. QA Resolutions & Suppression Rules ──────────────────

#[tauri::command(rename_all = "snake_case")]
pub async fn retr_resolve_qa_issue(
    state: State<'_, AppState>,
    entry_id: i64,
    qa_code: String,
    action: QaAction,
    reason: String,
    expected_project_key: Option<String>,
) -> Result<QaResolveResult, AppError> {
    let mut guard = lock(&state.retr);
    let proj = guard
        .as_mut()
        .ok_or_else(|| AppError::NotFound("no active ReTR project".into()))?;
    ensure_expected_project(proj, expected_project_key.as_deref())?;
    let resolution = proj
        .db
        .resolve_qa_issue(entry_id, &qa_code, action, &reason, false, None)?;
    let entry = proj.db.get_entry(entry_id)?;
    let overview = proj.db.overview()?;
    Ok(QaResolveResult {
        resolution,
        entry,
        overview,
    })
}

#[tauri::command(rename_all = "snake_case")]
pub async fn retr_clear_qa_resolution(
    state: State<'_, AppState>,
    entry_id: i64,
    qa_code: String,
    expected_project_key: Option<String>,
) -> Result<EntryRow, AppError> {
    let mut guard = lock(&state.retr);
    let proj = guard
        .as_mut()
        .ok_or_else(|| AppError::NotFound("no active ReTR project".into()))?;
    ensure_expected_project(proj, expected_project_key.as_deref())?;
    proj.db.clear_qa_resolution(entry_id, &qa_code)?;
    Ok(proj.db.get_entry(entry_id)?)
}

#[tauri::command(rename_all = "snake_case")]
pub async fn retr_list_qa_rules(
    state: State<'_, AppState>,
) -> Result<Vec<QaSuppressionRuleRow>, AppError> {
    let guard = lock(&state.retr);
    let proj = guard
        .as_ref()
        .ok_or_else(|| AppError::NotFound("no active ReTR project".into()))?;
    Ok(proj.db.list_qa_rules()?)
}

#[tauri::command(rename_all = "snake_case")]
pub async fn retr_upsert_qa_rule(
    state: State<'_, AppState>,
    rule: QaSuppressionRuleInput,
    expected_project_key: Option<String>,
) -> Result<QaRuleMutationResult, AppError> {
    let mut guard = lock(&state.retr);
    let proj = guard
        .as_mut()
        .ok_or_else(|| AppError::NotFound("no active ReTR project".into()))?;
    ensure_expected_project(proj, expected_project_key.as_deref())?;
    let (saved, checkpoint_id) = proj.db.upsert_qa_rule(&rule, false, None)?;
    Ok(QaRuleMutationResult {
        rule: Some(saved),
        checkpoint_id,
        rules: proj.db.list_qa_rules()?,
        overview: proj.db.overview()?,
        checkpoints: proj.db.list_checkpoints(30)?,
    })
}

#[tauri::command(rename_all = "snake_case")]
pub async fn retr_delete_qa_rule(
    state: State<'_, AppState>,
    rule_id: i64,
    expected_project_key: Option<String>,
) -> Result<QaRuleMutationResult, AppError> {
    let mut guard = lock(&state.retr);
    let proj = guard
        .as_mut()
        .ok_or_else(|| AppError::NotFound("no active ReTR project".into()))?;
    ensure_expected_project(proj, expected_project_key.as_deref())?;
    let checkpoint_id = proj.db.delete_qa_rule(rule_id, false, None)?;
    Ok(QaRuleMutationResult {
        rule: None,
        checkpoint_id,
        rules: proj.db.list_qa_rules()?,
        overview: proj.db.overview()?,
        checkpoints: proj.db.list_checkpoints(30)?,
    })
}

// ── 3. Multi-Sessions & Subagent Transcripts ───────────────

#[tauri::command(rename_all = "snake_case")]
pub async fn retr_list_sessions(
    state: State<'_, AppState>,
) -> Result<Vec<ChatSessionRow>, AppError> {
    let guard = lock(&state.retr);
    let proj = guard
        .as_ref()
        .ok_or_else(|| AppError::NotFound("no active ReTR project".into()))?;
    Ok(proj.db.list_chat_sessions()?)
}

#[tauri::command(rename_all = "snake_case")]
pub async fn retr_create_session(
    state: State<'_, AppState>,
    title: String,
    driver_kind: Option<String>,
    profile_id: Option<String>,
    model: Option<String>,
    expected_project_key: Option<String>,
) -> Result<ChatSessionRow, AppError> {
    let guard = lock(&state.retr);
    let proj = guard
        .as_ref()
        .ok_or_else(|| AppError::NotFound("no active ReTR project".into()))?;
    ensure_expected_project(proj, expected_project_key.as_deref())?;
    Ok(proj.db.create_chat_session(
        &title,
        "main",
        None,
        None,
        None,
        driver_kind.as_deref().or(Some("builtin_api")),
        profile_id.as_deref(),
        model.as_deref(),
    )?)
}

#[tauri::command(rename_all = "snake_case")]
pub async fn retr_rename_session(
    state: State<'_, AppState>,
    session_id: i64,
    title: String,
    expected_project_key: Option<String>,
) -> Result<ChatSessionRow, AppError> {
    let guard = lock(&state.retr);
    let proj = guard
        .as_ref()
        .ok_or_else(|| AppError::NotFound("no active ReTR project".into()))?;
    ensure_expected_project(proj, expected_project_key.as_deref())?;
    Ok(proj.db.rename_chat_session(session_id, &title)?)
}

/// Завершает чат (`finished`) или возобновляет его. Работающий чат завершить нельзя.
#[tauri::command(rename_all = "snake_case")]
pub async fn retr_finish_session(
    state: State<'_, AppState>,
    session_id: i64,
    finished: bool,
    expected_project_key: Option<String>,
) -> Result<ChatSessionRow, AppError> {
    let guard = lock(&state.retr);
    let proj = guard
        .as_ref()
        .ok_or_else(|| AppError::NotFound("no active ReTR project".into()))?;
    ensure_expected_project(proj, expected_project_key.as_deref())?;
    if finished {
        for id in proj.db.chat_session_tree(session_id)? {
            let key = (db_scope_key(&proj.db_path), id);
            if state.chat_turns.finished(&key).is_some()
                || proj.db.get_chat_session(id)?.status == "running"
            {
                return Err(AppError::Validation(
                    "в этом чате ещё работает агент: дождитесь его или остановите".into(),
                ));
            }
        }
    }
    Ok(proj.db.set_chat_session_finished(session_id, finished)?)
}

#[tauri::command(rename_all = "snake_case")]
pub async fn retr_delete_session(
    state: State<'_, AppState>,
    session_id: i64,
    expected_project_key: Option<String>,
) -> Result<bool, AppError> {
    let guard = lock(&state.retr);
    let proj = guard
        .as_ref()
        .ok_or_else(|| AppError::NotFound("no active ReTR project".into()))?;
    ensure_expected_project(proj, expected_project_key.as_deref())?;
    let tree = proj.db.chat_session_tree(session_id)?;
    let cleanup = CliCleanup::new(&state, proj, &tree)?;
    for id in &tree {
        state.chat_turns.cancel(&(db_scope_key(&proj.db_path), *id));
    }
    let deleted = proj.db.delete_chat_session(session_id)?;
    cleanup.spawn(true);
    Ok(deleted)
}

/// Сессии CLI, которые больше не нужны: чат удалили или откатили.
struct CliCleanup {
    db_path: PathBuf,
    chats: Vec<i64>,
    sessions: Vec<(HarnessProfile, String)>,
    /// Ходы, которые ещё могут писать в эти файлы.
    running: Vec<CancellationToken>,
}

impl CliCleanup {
    fn new(
        state: &AppState,
        proj: &crate::commands::retr::ActiveRetrProject,
        chats: &[i64],
    ) -> Result<Self, AppError> {
        let profiles = lock(&state.settings).get().external_harnesses.clone();
        let mut cleaned = Vec::new();
        let mut sessions = Vec::new();
        let mut running = Vec::new();
        for &id in chats {
            match state
                .chat_turns
                .finished(&(db_scope_key(&proj.db_path), id))
            {
                Some(turn) => running.push(turn),
                // Файл переводит пакетное задание: оно работает и без чата, не мешаем ему.
                None if proj.db.get_chat_session(id)?.status == "running" => continue,
                None => {}
            }
            cleaned.push(id);
            for row in proj.db.list_cli_sessions(id)? {
                if let Some(p) = profiles.iter().find(|p| p.id == row.profile_id) {
                    sessions.push((p.clone(), row.external_session_id));
                }
            }
        }
        Ok(Self {
            db_path: proj.db_path.clone(),
            chats: cleaned,
            sessions,
            running,
        })
    }

    /// Удаляет файлы в фоне, когда остановленные ходы завершатся. У удалённого чата
    /// (`chat_deleted`) не нужны и рабочие каталоги.
    fn spawn(self, chat_deleted: bool) {
        tauri::async_runtime::spawn(async move {
            for turn in self.running {
                let _ = tokio::time::timeout(PREVIOUS_TURN_TIMEOUT, turn.cancelled()).await;
            }
            for (profile, id) in &self.sessions {
                delete_cli_session(profile, id).await;
            }
            for id in self.chats.into_iter().filter(|_| chat_deleted) {
                remove_sandbox_dir(&self.db_path, id);
                // Рядом лежит каталог, в котором придумывали название чата.
                remove_sandbox_dir(&self.db_path, -id);
            }
        });
    }
}

#[tauri::command(rename_all = "snake_case")]
pub async fn retr_list_messages(
    state: State<'_, AppState>,
    session_id: i64,
) -> Result<Vec<ChatMessageRow>, AppError> {
    let guard = lock(&state.retr);
    let proj = guard
        .as_ref()
        .ok_or_else(|| AppError::NotFound("no active ReTR project".into()))?;
    Ok(proj.db.list_chat_messages(session_id)?)
}

/// Предпросмотр последствий редактирования (`mode = "edit"`) или удаления (`mode = "delete"`)
/// сообщения пользователя: сколько будущих сообщений и непринятых `staged_edits` затронуто.
#[tauri::command(rename_all = "snake_case")]
pub async fn retr_preview_message_rewind(
    state: State<'_, AppState>,
    session_id: i64,
    message_id: i64,
    mode: String,
) -> Result<MessageRewindPreview, AppError> {
    let include_self = match mode.as_str() {
        "delete" => true,
        "edit" => false,
        other => {
            return Err(AppError::Validation(format!(
                "invalid rewind mode `{other}` (expected `edit` or `delete`)"
            )))
        }
    };
    let guard = lock(&state.retr);
    let proj = guard
        .as_ref()
        .ok_or_else(|| AppError::NotFound("no active ReTR project".into()))?;
    Ok(proj
        .db
        .preview_message_rewind(session_id, message_id, include_self)?)
}

#[tauri::command(rename_all = "snake_case")]
pub async fn retr_delete_chat_message(
    state: State<'_, AppState>,
    session_id: i64,
    message_id: i64,
    discard_staged: bool,
    expected_project_key: Option<String>,
) -> Result<MessageRewindResult, AppError> {
    let mut guard = lock(&state.retr);
    let proj = guard
        .as_mut()
        .ok_or_else(|| AppError::NotFound("no active ReTR project".into()))?;
    ensure_expected_project(proj, expected_project_key.as_deref())?;
    let cleanup = CliCleanup::new(&state, proj, &[session_id])?;
    let scope_key = (db_scope_key(&proj.db_path), session_id);
    state.chat_turns.cancel(&scope_key);
    let res = proj
        .db
        .delete_chat_message_from(session_id, message_id, discard_staged)?;
    cleanup.spawn(false);
    Ok(res)
}

/// Редактирует сообщение пользователя, стирает будущий чат, при необходимости сбрасывает
/// непринятые `staged_edits` после этого сообщения и сразу запускает новый ход агента (если `resend = true`).
#[allow(clippy::too_many_arguments)]
#[tauri::command(rename_all = "snake_case")]
pub async fn retr_edit_chat_message<R: Runtime>(
    app: AppHandle<R>,
    state: State<'_, AppState>,
    session_id: i64,
    message_id: i64,
    new_content: String,
    discard_staged: bool,
    resend: Option<bool>,
    endpoint_id: Option<String>,
    harness_id: Option<String>,
    model: Option<String>,
    reasoning: Option<Reasoning>,
    expected_project_key: Option<String>,
) -> Result<MessageRewindResult, AppError> {
    let (res, ctx) = {
        let mut guard = lock(&state.retr);
        let proj = guard
            .as_mut()
            .ok_or_else(|| AppError::NotFound("no active ReTR project".into()))?;
        ensure_expected_project(proj, expected_project_key.as_deref())?;
        let cleanup = CliCleanup::new(&state, proj, &[session_id])?;
        let scope_key = (db_scope_key(&proj.db_path), session_id);
        state.chat_turns.cancel(&scope_key);
        let ctx = ActiveProjectContext {
            db_path: proj.db_path.clone(),
            game_root: proj.game_root.to_string_lossy().into_owned(),
            target_lang: proj.target_lang.clone(),
            tl_dir: proj.tl_dir.clone(),
        };
        let res = proj.db.edit_chat_message_and_rewind(
            session_id,
            message_id,
            &new_content,
            discard_staged,
        )?;
        cleanup.spawn(false);
        (res, ctx)
    };

    if resend.unwrap_or(true) {
        if let Some(profile) =
            resolve_harness_profile(&state, harness_id.as_deref(), endpoint_id.as_deref())
        {
            spawn_harness_chat_turn(
                &app,
                &state,
                ctx,
                HarnessTurnArgs {
                    session_id,
                    prompt: new_content,
                    profile,
                    model_override: model,
                    reasoning_override: reasoning,
                    context_limit: None,
                    attachments: Vec::new(),
                    reuse_user_message_id: Some(message_id),
                },
            )?;
        } else {
            let (mut ep, key) = resolve_endpoint_and_key(&state, endpoint_id.as_deref())?;
            if let Some(r) = reasoning {
                ep.reasoning = r;
            }
            spawn_chat_turn(
                &app,
                &state,
                ctx,
                ChatTurnArgs {
                    session_id,
                    prompt: new_content,
                    endpoint: ep,
                    api_key: key,
                    model_override: model,
                    attachments: Vec::new(),
                    reuse_user_message_id: Some(message_id),
                    context_limit: None,
                },
            )?;
        }
    }

    Ok(res)
}

// ── 4. Streaming Agent Chat, Auto-Build Bible & Inline Ctrl+K ───────────────

struct ChatTurnArgs {
    session_id: i64,
    prompt: String,
    endpoint: ApiEndpoint,
    api_key: Option<String>,
    model_override: Option<String>,
    attachments: Vec<EntryAttachment>,
    reuse_user_message_id: Option<i64>,
    context_limit: Option<i64>,
}

/// Создаёт единый MCP-триггер `start_batch_translate`, поддерживающий кросс-харнессную маршрутизацию
/// (API Endpoint ↔ внешний CLI/ACP Harness через слоты `fast`/`strong` или явный override).
fn build_batch_trigger<R: Runtime>(
    app: &AppHandle<R>,
    ctx: ActiveProjectContext,
    session_id: i64,
    parent_target: ExecutionTarget,
) -> BatchTriggerFn {
    let app_batch = app.clone();
    Arc::new(move |req: retr_mcp::BatchTriggerRequest| {
        let st = app_batch.state::<AppState>();
        let RoutedTarget { target, note } = resolve_routed_target(
            &st,
            &parent_target,
            req.profile.as_deref().or(Some("fast")),
            req.harness_id.as_deref(),
            req.endpoint_id.as_deref(),
            req.model.as_deref(),
        )
        .map_err(|e| e.to_string())?;

        let mut db = ProjectDb::open(&ctx.db_path).map_err(|e| e.to_string())?;
        let mode = match req.mode.as_deref() {
            Some("pipeline") => BatchMode::Pipeline,
            Some("autonomous_agent") => BatchMode::AutonomousAgent,
            _ => BatchMode::Auto,
        };
        let cfg = BatchConfig {
            file_ids: req.file_ids,
            scene_labels: req.scene_labels,
            only_untranslated: req.only_untranslated,
            chunk_size: req.chunk_size.unwrap_or(70),
            mode,
            concurrency: req.concurrency.unwrap_or(0),
            prefill_tm: req.prefill_tm,
            ..Default::default()
        };

        let job = match target {
            ExecutionTarget::Api {
                endpoint: target_ep,
                api_key: target_key,
                model_override: target_model,
            } => {
                let effective_model = target_model
                    .as_deref()
                    .filter(|s| !s.trim().is_empty())
                    .unwrap_or(&target_ep.default_model)
                    .to_string();
                let job = BatchEngine::create_job(
                    &mut db,
                    "builtin_api",
                    Some(&target_ep.id),
                    Some(&effective_model),
                    &cfg,
                )
                .map_err(|e| e.to_string())?;
                spawn_batch_job_runner(
                    &app_batch,
                    &st,
                    ctx.clone(),
                    job.id,
                    Some(session_id),
                    target_ep,
                    target_key,
                    target_model,
                );
                job
            }
            ExecutionTarget::Harness {
                profile: target_prof,
                model_override: target_model,
                reasoning: target_reason,
            } => {
                let eff_model = target_model
                    .as_deref()
                    .filter(|s| !s.trim().is_empty())
                    .unwrap_or(target_prof.default_model.as_str());
                let job = BatchEngine::create_job(
                    &mut db,
                    target_prof.driver_kind.as_str(),
                    Some(&target_prof.id),
                    if eff_model.is_empty() {
                        None
                    } else {
                        Some(eff_model)
                    },
                    &cfg,
                )
                .map_err(|e| e.to_string())?;
                spawn_harness_batch_job_runner(
                    &app_batch,
                    &st,
                    ctx.clone(),
                    job.id,
                    Some(session_id),
                    target_prof,
                    target_model,
                    target_reason,
                );
                job
            }
        };

        let mut out = serde_json::to_value(&job).map_err(|e| e.to_string())?;
        if let Some(n) = note {
            if let Some(obj) = out.as_object_mut() {
                obj.insert("note".into(), serde_json::json!(n));
            }
        }
        Ok(out)
    })
}

/// Создаёт единый MCP-триггер `spawn_subagent` для встроенного API-чата и всех внешних CLI/ACP harness'ов.
/// Поддерживает кросс-харнессное делегирование (API ↔ CLI ↔ другой CLI) с изоляцией,
/// отображением в сайдбаре/HUD и индивидуальной отменой.
#[allow(clippy::too_many_arguments)]
fn build_subagent_trigger<R: Runtime>(
    app: &AppHandle<R>,
    ctx: ActiveProjectContext,
    session_id: i64,
    parent_target: ExecutionTarget,
    run_cfg: AgentRunConfig,
    cancel_parent_for_sync: CancellationToken,
) -> SubagentTriggerFn {
    let app_sub = app.clone();
    Arc::new(move |req: retr_mcp::SubagentTriggerRequest| {
        let st = app_sub.state::<AppState>();
        let RoutedTarget { target, note } = resolve_routed_target(
            &st,
            &parent_target,
            req.profile.as_deref().or(Some("fast")),
            req.harness_id.as_deref(),
            req.endpoint_id.as_deref(),
            req.model.as_deref(),
        )
        .map_err(|e| e.to_string())?;

        let (driver_str, profile_id_str, effective_model, ctx_limit, target_meta) = match &target {
            ExecutionTarget::Api {
                endpoint,
                model_override,
                ..
            } => {
                let eff = model_override
                    .as_deref()
                    .filter(|s| !s.trim().is_empty())
                    .unwrap_or(&endpoint.default_model)
                    .to_string();
                (
                    "builtin_api".to_string(),
                    endpoint.id.clone(),
                    eff,
                    endpoint.context_limit,
                    ("endpoint_id", endpoint.id.clone()),
                )
            }
            ExecutionTarget::Harness {
                profile,
                model_override,
                ..
            } => {
                let eff = model_override
                    .as_deref()
                    .filter(|s| !s.trim().is_empty())
                    .unwrap_or(profile.default_model.trim())
                    .to_string();
                let ctx_lim = resolve_harness_model_context_limit(profile, &eff);
                (
                    profile.driver_kind.as_str().to_string(),
                    profile.id.clone(),
                    eff,
                    ctx_lim,
                    ("harness_id", profile.id.clone()),
                )
            }
        };

        let child_session = {
            let db = ProjectDb::open(&ctx.db_path).map_err(|e| e.to_string())?;
            let model_opt = (!effective_model.is_empty()).then_some(effective_model.as_str());
            let sess = db
                .create_chat_session(
                    req.title.trim(),
                    "subagent",
                    Some(session_id),
                    None,
                    None,
                    Some(&driver_str),
                    Some(&profile_id_str),
                    model_opt,
                )
                .map_err(|e| e.to_string())?;
            let _ = db.update_chat_session_telemetry(sess.id, "running", 0, 0, None, ctx_limit);
            sess
        };

        emit_scoped_agent_event(
            &app_sub,
            &ctx.game_root,
            &ctx.target_lang,
            &AgentEvent::SubagentCreated {
                parent_session_id: Some(session_id),
                child_session_id: child_session.id,
                title: child_session.title.clone(),
            },
        );

        // Вложенные субагенты намеренно отключены (без subagent_trigger), чтобы исключить бесконечную рекурсию.
        let child_mcp = Arc::new(McpService::from_db_path(ctx.db_path.clone()));

        // Независимый канал событий и токен отмены для каждого субагента —
        // фоновый субагент продолжает жить и стримить даже после завершения родительского хода,
        // и его можно остановить отдельно из сайдбара.
        let child_cancel = if req.background {
            CancellationToken::new()
        } else {
            cancel_parent_for_sync.child_token()
        };
        let cancel_key = (db_scope_key(&ctx.db_path), child_session.id);
        let child_turn = st.chat_turns.begin(cancel_key, child_cancel.clone());

        let (child_tx, mut child_rx) = mpsc::channel::<AgentEvent>(128);
        let app_child_emit = app_sub.clone();
        let emit_root = ctx.game_root.clone();
        let emit_lang = ctx.target_lang.clone();
        tauri::async_runtime::spawn(async move {
            while let Some(ev) = child_rx.recv().await {
                emit_scoped_agent_event(&app_child_emit, &emit_root, &emit_lang, &ev);
            }
        });

        let child_id = child_session.id;
        let db_run = ctx.db_path.clone();
        let tl_run = ctx.tl_dir.clone();
        let task_run = req.task;
        let eff_model_run = effective_model.clone();
        let run_cfg_child = AgentRunConfig {
            max_tool_turns: if run_cfg.max_tool_turns == 0 {
                60
            } else {
                run_cfg.max_tool_turns.min(60)
            },
            context_limit: ctx_limit,
            auto_compact_enabled: false,
            auto_compact_threshold_pct: run_cfg.auto_compact_threshold_pct,
        };

        let fut = async move {
            match target {
                ExecutionTarget::Api {
                    endpoint, api_key, ..
                } => {
                    BuiltinApiDriver::run_chat_turn_with_config(
                        &db_run,
                        child_mcp,
                        endpoint,
                        api_key,
                        Some(eff_model_run),
                        child_id,
                        task_run,
                        Vec::new(),
                        None,
                        run_cfg_child,
                        Inbox::default(),
                        child_tx,
                        child_cancel,
                    )
                    .await
                }
                ExecutionTarget::Harness {
                    profile, reasoning, ..
                } => {
                    let model_arg = (!eff_model_run.is_empty()).then_some(eff_model_run);
                    ExternalHarnessRunner::run_chat_turn(
                        &db_run,
                        Some(&tl_run),
                        child_mcp,
                        profile,
                        model_arg,
                        Some(reasoning),
                        ctx_limit,
                        child_id,
                        task_run,
                        Vec::new(),
                        None,
                        Inbox::default(),
                        child_tx,
                        child_cancel,
                    )
                    .await
                }
            }
        };

        if req.background {
            tauri::async_runtime::spawn(async move {
                let _turn = child_turn;
                let _ = fut.await;
            });

            let mut out = serde_json::json!({
                "ok": true,
                "background": true,
                "status": "running",
                "session_id": child_session.id,
                "title": child_session.title,
                "driver": driver_str,
                "model": effective_model,
                "note": note,
            });
            if let Some(obj) = out.as_object_mut() {
                obj.insert(target_meta.0.into(), serde_json::json!(target_meta.1));
            }
            return Ok(out);
        }

        let handle = tokio::runtime::Handle::current();
        let child_result = handle.block_on(fut);
        drop(child_turn);
        let final_text = child_result.map_err(|e| e.to_string())?;

        let mut out = serde_json::json!({
            "ok": true,
            "background": false,
            "status": "completed",
            "session_id": child_session.id,
            "title": child_session.title,
            "driver": driver_str,
            "model": effective_model,
            "result": final_text,
            "note": note,
        });
        if let Some(obj) = out.as_object_mut() {
            obj.insert(target_meta.0.into(), serde_json::json!(target_meta.1));
        }
        Ok(out)
    })
}

/// Общая логика отмены чат-сессии/субагента: отменяет активный токен (если есть),
/// немедленно синхронизирует статус в БД (в т.ч. для «зависших» `running` без токена)
/// и эмитит `SubagentCancelled` для субагентов.
fn cancel_session_state<R: Runtime>(
    app: &AppHandle<R>,
    state: &AppState,
    ctx: &ActiveProjectContext,
    session_id: i64,
    require_subagent: bool,
) -> Result<(bool, String, String), String> {
    let db = ProjectDb::open(&ctx.db_path).map_err(|e| e.to_string())?;
    let sess = db.get_chat_session(session_id).map_err(|e| e.to_string())?;
    if require_subagent && sess.kind != "subagent" {
        return Err(format!(
            "cancel_subagent can only cancel sessions with kind=\"subagent\" (session #{session_id} has kind=\"{}\")",
            sess.kind
        ));
    }

    let cancel_key = (db_scope_key(&ctx.db_path), session_id);
    let was_running = state.chat_turns.cancel(&cancel_key);

    let should_sync = was_running || sess.status == "running";
    let next_status = if should_sync {
        let status = if sess.kind == "subagent" {
            "cancelled"
        } else {
            "idle"
        };
        let _ = db.update_chat_session_telemetry(session_id, status, 0, 0, None, None);
        if sess.kind == "subagent" {
            emit_scoped_agent_event(
                app,
                &ctx.game_root,
                &ctx.target_lang,
                &AgentEvent::SubagentCancelled {
                    session_id,
                    title: sess.title.clone(),
                },
            );
        }
        status.to_string()
    } else {
        sess.status
    };

    Ok((was_running || should_sync, sess.title, next_status))
}

fn build_subagent_cancel<R: Runtime>(
    app: &AppHandle<R>,
    ctx: ActiveProjectContext,
) -> SubagentCancelFn {
    let app_cancel = app.clone();
    Arc::new(
        move |target_session_id: i64| -> Result<serde_json::Value, String> {
            let st = app_cancel.state::<AppState>();
            let (was_running, title, next_status) =
                cancel_session_state(&app_cancel, &st, &ctx, target_session_id, true)?;
            Ok(serde_json::json!({
                "ok": true,
                "session_id": target_session_id,
                "title": title,
                "was_running": was_running,
                "status": next_status,
            }))
        },
    )
}

fn spawn_chat_turn<R: Runtime>(
    app: &AppHandle<R>,
    state: &AppState,
    ctx: ActiveProjectContext,
    args: ChatTurnArgs,
) -> Result<(), AppError> {
    let ChatTurnArgs {
        session_id,
        prompt,
        endpoint,
        api_key,
        model_override,
        attachments,
        reuse_user_message_id,
        context_limit,
    } = args;
    let run_cfg = {
        let s = lock(&state.settings).get().clone();
        AgentRunConfig {
            max_tool_turns: s.agent_max_tool_turns,
            context_limit,
            auto_compact_enabled: s.auto_compact_enabled,
            auto_compact_threshold_pct: s.auto_compact_threshold_pct.clamp(50, 95),
        }
    };

    // Отменяем предыдущий незавершённый ход в этой же сессии (в пределах той же БД), если он был.
    let cancel = CancellationToken::new();
    let inbox = Inbox::open();
    let mut turn = state.chat_turns.begin_chat(
        (db_scope_key(&ctx.db_path), session_id),
        cancel.clone(),
        inbox.clone(),
    );

    let (tx, mut rx) = mpsc::channel::<AgentEvent>(128);
    let app_emit = app.clone();
    let emit_root = ctx.game_root.clone();
    let emit_lang = ctx.target_lang.clone();
    tauri::async_runtime::spawn(async move {
        while let Some(ev) = rx.recv().await {
            emit_scoped_agent_event(&app_emit, &emit_root, &emit_lang, &ev);
        }
    });

    let parent_target = ExecutionTarget::Api {
        endpoint: endpoint.clone(),
        api_key: api_key.clone(),
        model_override: model_override.clone(),
    };
    let trigger = build_batch_trigger(app, ctx.clone(), session_id, parent_target.clone());
    let subagent_trigger = build_subagent_trigger(
        app,
        ctx.clone(),
        session_id,
        parent_target,
        run_cfg.clone(),
        cancel.clone(),
    );

    let subagent_cancel = build_subagent_cancel(app, ctx.clone());

    let mcp = Arc::new(
        McpService::from_db_path(ctx.db_path.clone())
            .with_batch_trigger(trigger)
            .with_subagent_trigger(subagent_trigger)
            .with_subagent_cancel(subagent_cancel),
    );
    let db_path = ctx.db_path;
    tauri::async_runtime::spawn(async move {
        turn.wait_previous(PREVIOUS_TURN_TIMEOUT).await;
        let _ = BuiltinApiDriver::run_chat_turn_with_config(
            &db_path,
            mcp,
            endpoint,
            api_key,
            model_override,
            session_id,
            prompt,
            attachments,
            reuse_user_message_id,
            run_cfg,
            inbox,
            tx,
            cancel,
        )
        .await;
        drop(turn);
    });
    Ok(())
}

/// Записывает придуманное название, если чат ещё никто не назвал.
fn save_title(db_path: &Path, session_id: i64, title: &str) -> Option<String> {
    let db = ProjectDb::open(db_path).ok()?;
    let session = db.get_chat_session(session_id).ok()?;
    if session.kind != "main" || !is_default_title(&session.title) {
        return None;
    }
    let renamed = db.rename_chat_session(session_id, title).ok()?;
    Some(renamed.title)
}

fn is_untitled(db_path: &Path, session_id: i64) -> bool {
    ProjectDb::open(db_path)
        .and_then(|db| db.get_chat_session(session_id))
        .is_ok_and(|s| s.kind == "main" && is_default_title(&s.title))
}

/// Придумывает название нового чата рядом с ходом агента и не мешает ему.
fn spawn_title<R: Runtime>(
    app: &AppHandle<R>,
    state: &AppState,
    ctx: &ActiveProjectContext,
    session_id: i64,
    prompt: &str,
    chat: ExecutionTarget,
) {
    let settings = lock(&state.settings).get().clone();
    if !settings.session_titles || !is_untitled(&ctx.db_path, session_id) {
        return;
    }
    // Подключение из настроек могли удалить: тогда называем так же, как по умолчанию.
    let chosen = resolve_slot(state, &settings, &settings.session_title_slot)
        .ok()
        .flatten();
    let auto = chosen.is_none();
    let own_model = |over: &Option<String>, default: &str| {
        over.clone()
            .filter(|m| !m.trim().is_empty())
            .unwrap_or_else(|| default.to_string())
    };
    let chat_model = match &chat {
        ExecutionTarget::Api {
            endpoint,
            model_override,
            ..
        } => own_model(model_override, &endpoint.default_model),
        ExecutionTarget::Harness {
            profile,
            model_override,
            ..
        } => own_model(model_override, &profile.default_model),
    };
    let target = chosen.unwrap_or(chat);
    let (app, ctx, prompt) = (app.clone(), ctx.clone(), prompt.to_string());
    tauri::async_runtime::spawn(async move {
        let res = match target {
            ExecutionTarget::Api {
                endpoint,
                api_key,
                model_override,
            } => {
                let reasoning = if auto {
                    Reasoning::Auto
                } else {
                    endpoint.reasoning
                };
                let model = model_override.filter(|_| !auto);
                title_by_api(endpoint, api_key, model, reasoning, &chat_model, &prompt).await
            }
            ExecutionTarget::Harness {
                profile,
                model_override,
                reasoning,
            } => {
                let reasoning = if auto { Reasoning::Auto } else { reasoning };
                title_by_harness(
                    &ctx.db_path,
                    &profile,
                    model_override.filter(|_| !auto),
                    reasoning,
                    &chat_model,
                    session_id,
                    &prompt,
                )
                .await
            }
        };
        match res {
            Ok(title) => {
                let title = title.and_then(|t| save_title(&ctx.db_path, session_id, &t));
                if let Some(title) = title {
                    emit_scoped_agent_event(
                        &app,
                        &ctx.game_root,
                        &ctx.target_lang,
                        &AgentEvent::TitleSuggested { session_id, title },
                    );
                }
            }
            // Чат просто останется «Новым чатом»: ради названия тревожить не стоит.
            Err(e) => tracing::warn!("chat title: {e}"),
        }
    });
}

struct HarnessTurnArgs {
    session_id: i64,
    prompt: String,
    profile: HarnessProfile,
    model_override: Option<String>,
    reasoning_override: Option<Reasoning>,
    context_limit: Option<i64>,
    attachments: Vec<EntryAttachment>,
    reuse_user_message_id: Option<i64>,
}

fn spawn_harness_chat_turn<R: Runtime>(
    app: &AppHandle<R>,
    state: &AppState,
    ctx: ActiveProjectContext,
    args: HarnessTurnArgs,
) -> Result<(), AppError> {
    let HarnessTurnArgs {
        session_id,
        prompt,
        profile,
        model_override,
        reasoning_override,
        context_limit,
        attachments,
        reuse_user_message_id,
    } = args;
    let run_cfg = {
        let s = lock(&state.settings).get().clone();
        AgentRunConfig {
            max_tool_turns: s.agent_max_tool_turns,
            context_limit,
            auto_compact_enabled: s.auto_compact_enabled,
            auto_compact_threshold_pct: s.auto_compact_threshold_pct.clamp(50, 95),
        }
    };

    let cancel = CancellationToken::new();
    let inbox = Inbox::open();
    let mut turn = state.chat_turns.begin_chat(
        (db_scope_key(&ctx.db_path), session_id),
        cancel.clone(),
        inbox.clone(),
    );

    let (tx, mut rx) = mpsc::channel::<AgentEvent>(128);
    let app_emit = app.clone();
    let emit_root = ctx.game_root.clone();
    let emit_lang = ctx.target_lang.clone();
    tauri::async_runtime::spawn(async move {
        while let Some(ev) = rx.recv().await {
            emit_scoped_agent_event(&app_emit, &emit_root, &emit_lang, &ev);
        }
    });

    let parent_target = ExecutionTarget::Harness {
        profile: profile.clone(),
        model_override: model_override.clone(),
        reasoning: reasoning_override.unwrap_or(profile.reasoning),
    };
    let batch_trigger = build_batch_trigger(app, ctx.clone(), session_id, parent_target.clone());
    let subagent_trigger = build_subagent_trigger(
        app,
        ctx.clone(),
        session_id,
        parent_target,
        run_cfg,
        cancel.clone(),
    );

    let subagent_cancel = build_subagent_cancel(app, ctx.clone());

    let mcp = Arc::new(
        McpService::from_db_path(ctx.db_path.clone())
            .with_batch_trigger(batch_trigger)
            .with_subagent_trigger(subagent_trigger)
            .with_subagent_cancel(subagent_cancel),
    );
    let db_path = ctx.db_path;
    let tl_dir = ctx.tl_dir;
    tauri::async_runtime::spawn(async move {
        turn.wait_previous(PREVIOUS_TURN_TIMEOUT).await;
        let _ = ExternalHarnessRunner::run_chat_turn(
            &db_path,
            Some(&tl_dir),
            mcp,
            profile,
            model_override,
            reasoning_override,
            context_limit,
            session_id,
            prompt,
            attachments,
            reuse_user_message_id,
            inbox,
            tx,
            cancel,
        )
        .await;
        drop(turn);
    });
    Ok(())
}

#[allow(clippy::too_many_arguments)]
#[tauri::command(rename_all = "snake_case")]
pub async fn retr_agent_send<R: Runtime>(
    app: AppHandle<R>,
    state: State<'_, AppState>,
    session_id: i64,
    prompt: String,
    endpoint_id: Option<String>,
    harness_id: Option<String>,
    model: Option<String>,
    attachments: Option<Vec<EntryAttachment>>,
    context_limit: Option<i64>,
    reasoning: Option<Reasoning>,
    expected_project_key: Option<String>,
) -> Result<(), AppError> {
    if prompt.trim().is_empty() {
        return Err(AppError::Validation("empty prompt".into()));
    }
    let ctx = active_project_context(&state, expected_project_key.as_deref())?;
    if let Some(profile) =
        resolve_harness_profile(&state, harness_id.as_deref(), endpoint_id.as_deref())
    {
        let chat = ExecutionTarget::Harness {
            profile: profile.clone(),
            model_override: model.clone(),
            reasoning: reasoning.unwrap_or(profile.reasoning),
        };
        spawn_title(&app, &state, &ctx, session_id, &prompt, chat);
        return spawn_harness_chat_turn(
            &app,
            &state,
            ctx,
            HarnessTurnArgs {
                session_id,
                prompt,
                profile,
                model_override: model,
                reasoning_override: reasoning,
                context_limit,
                attachments: attachments.unwrap_or_default(),
                reuse_user_message_id: None,
            },
        );
    }
    let (mut ep, key) = resolve_endpoint_and_key(&state, endpoint_id.as_deref())?;
    if let Some(r) = reasoning {
        ep.reasoning = r;
    }
    let chat = ExecutionTarget::Api {
        endpoint: ep.clone(),
        api_key: key.clone(),
        model_override: model.clone(),
    };
    spawn_title(&app, &state, &ctx, session_id, &prompt, chat);
    spawn_chat_turn(
        &app,
        &state,
        ctx,
        ChatTurnArgs {
            session_id,
            prompt,
            endpoint: ep,
            api_key: key,
            model_override: model,
            attachments: attachments.unwrap_or_default(),
            reuse_user_message_id: None,
            context_limit,
        },
    )
}

/// Повторяет отправку последнего сообщения пользователя в сессии (напр. после ошибки API)
/// без дублирования сообщения в истории чата.
#[allow(clippy::too_many_arguments)]
#[tauri::command(rename_all = "snake_case")]
pub async fn retr_agent_retry<R: Runtime>(
    app: AppHandle<R>,
    state: State<'_, AppState>,
    session_id: i64,
    endpoint_id: Option<String>,
    harness_id: Option<String>,
    model: Option<String>,
    context_limit: Option<i64>,
    reasoning: Option<Reasoning>,
    expected_project_key: Option<String>,
) -> Result<(), AppError> {
    let (last_user, ctx) = {
        let guard = lock(&state.retr);
        let proj = guard
            .as_ref()
            .ok_or_else(|| AppError::NotFound("no active ReTR project".into()))?;
        ensure_expected_project(proj, expected_project_key.as_deref())?;
        let msgs = proj.db.list_chat_messages(session_id)?;
        let last = msgs
            .into_iter()
            .rev()
            .find(|m| m.role == "user")
            .ok_or_else(|| {
                AppError::NotFound("в этой сессии нет сообщения для повторной отправки".into())
            })?;
        let ctx = ActiveProjectContext {
            db_path: proj.db_path.clone(),
            game_root: proj.game_root.to_string_lossy().into_owned(),
            target_lang: proj.target_lang.clone(),
            tl_dir: proj.tl_dir.clone(),
        };
        (last, ctx)
    };
    if let Some(profile) =
        resolve_harness_profile(&state, harness_id.as_deref(), endpoint_id.as_deref())
    {
        return spawn_harness_chat_turn(
            &app,
            &state,
            ctx,
            HarnessTurnArgs {
                session_id,
                prompt: last_user.content,
                profile,
                model_override: model,
                reasoning_override: reasoning,
                context_limit,
                attachments: Vec::new(),
                reuse_user_message_id: Some(last_user.id),
            },
        );
    }
    let (mut ep, key) = resolve_endpoint_and_key(&state, endpoint_id.as_deref())?;
    if let Some(r) = reasoning {
        ep.reasoning = r;
    }
    spawn_chat_turn(
        &app,
        &state,
        ctx,
        ChatTurnArgs {
            session_id,
            prompt: last_user.content,
            endpoint: ep,
            api_key: key,
            model_override: model,
            attachments: Vec::new(),
            reuse_user_message_id: Some(last_user.id),
            context_limit,
        },
    )
}

/// Ручная суммаризация контекста сессии (`/compact`): сжимает историю в структурированную сводку,
/// оставляя полную историю видимой в UI с разделителем.
#[tauri::command(rename_all = "snake_case")]
pub async fn retr_agent_compact_session<R: Runtime>(
    app: AppHandle<R>,
    state: State<'_, AppState>,
    session_id: i64,
    endpoint_id: Option<String>,
    model: Option<String>,
    expected_project_key: Option<String>,
) -> Result<String, AppError> {
    let ctx = active_project_context(&state, expected_project_key.as_deref())?;
    let (ep, key) = resolve_endpoint_and_key(&state, endpoint_id.as_deref())?;
    let (tx, mut rx) = mpsc::channel::<AgentEvent>(16);
    let app_emit = app.clone();
    let emit_root = ctx.game_root.clone();
    let emit_lang = ctx.target_lang.clone();
    tauri::async_runtime::spawn(async move {
        while let Some(ev) = rx.recv().await {
            emit_scoped_agent_event(&app_emit, &emit_root, &emit_lang, &ev);
        }
    });
    BuiltinApiDriver::compact_session(&ctx.db_path, ep, key, model, session_id, 6, Some(tx))
        .await
        .map_err(|e| match e {
            retr_agent::AgentError::Ai(ai) => AppError::from(ai),
            retr_agent::AgentError::Project(p) => AppError::from(p),
            other => AppError::Internal(other.to_string()),
        })
}

/// Сообщение работающему агенту. `false`, если ход уже закончился: тогда его отправляют обычным.
#[tauri::command(rename_all = "snake_case")]
pub async fn retr_agent_queue(
    state: State<'_, AppState>,
    session_id: i64,
    message_id: String,
    prompt: String,
    attachments: Option<Vec<EntryAttachment>>,
    expected_project_key: Option<String>,
) -> Result<bool, AppError> {
    let ctx = active_project_context(&state, expected_project_key.as_deref())?;
    let key = (db_scope_key(&ctx.db_path), session_id);
    Ok(state.chat_turns.inbox(&key).is_some_and(|inbox| {
        inbox.push(QueuedMessage {
            id: message_id,
            text: prompt,
            attachments: attachments.unwrap_or_default(),
        })
    }))
}

/// Забирает сообщение обратно. `false`, если агент его уже получил или ход закончился.
#[tauri::command(rename_all = "snake_case")]
pub async fn retr_agent_unqueue(
    state: State<'_, AppState>,
    session_id: i64,
    message_id: String,
    expected_project_key: Option<String>,
) -> Result<bool, AppError> {
    let ctx = active_project_context(&state, expected_project_key.as_deref())?;
    let key = (db_scope_key(&ctx.db_path), session_id);
    let inbox = state.chat_turns.inbox(&key);
    Ok(inbox.is_some_and(|inbox| inbox.remove(&message_id)))
}

#[tauri::command(rename_all = "snake_case")]
pub async fn retr_agent_cancel<R: Runtime>(
    app: AppHandle<R>,
    state: State<'_, AppState>,
    session_id: i64,
    expected_project_key: Option<String>,
) -> Result<bool, AppError> {
    let ctx = active_project_context(&state, expected_project_key.as_deref())?;
    let (cancelled, _, _) =
        cancel_session_state(&app, &state, &ctx, session_id, false).map_err(AppError::Internal)?;
    Ok(cancelled)
}

#[allow(clippy::too_many_arguments)]
#[tauri::command(rename_all = "snake_case")]
pub async fn retr_agent_build_bible<R: Runtime>(
    app: AppHandle<R>,
    state: State<'_, AppState>,
    session_id: i64,
    endpoint_id: Option<String>,
    harness_id: Option<String>,
    model: Option<String>,
    reasoning: Option<Reasoning>,
    expected_project_key: Option<String>,
) -> Result<(), AppError> {
    let ctx = active_project_context(&state, expected_project_key.as_deref())?;
    let prompt = build_bible_prompt(&language_direction(&ProjectDb::open(&ctx.db_path)?));
    if let Some(profile) =
        resolve_harness_profile(&state, harness_id.as_deref(), endpoint_id.as_deref())
    {
        return spawn_harness_chat_turn(
            &app,
            &state,
            ctx,
            HarnessTurnArgs {
                session_id,
                prompt,
                profile,
                model_override: model,
                reasoning_override: reasoning,
                context_limit: None,
                attachments: Vec::new(),
                reuse_user_message_id: None,
            },
        );
    }
    let (mut ep, key) = resolve_endpoint_and_key(&state, endpoint_id.as_deref())?;
    if let Some(r) = reasoning {
        ep.reasoning = r;
    }
    spawn_chat_turn(
        &app,
        &state,
        ctx,
        ChatTurnArgs {
            session_id,
            prompt,
            endpoint: ep,
            api_key: key,
            model_override: model,
            attachments: Vec::new(),
            reuse_user_message_id: None,
            context_limit: None,
        },
    )
}

#[tauri::command(rename_all = "snake_case")]
pub async fn retr_agent_inline_edit(
    state: State<'_, AppState>,
    entry_ids: Vec<i64>,
    instruction: String,
    endpoint_id: Option<String>,
    model: Option<String>,
    reasoning: Option<Reasoning>,
    expected_project_key: Option<String>,
) -> Result<InlineEditResult, AppError> {
    let ctx = active_project_context(&state, expected_project_key.as_deref())?;
    let (mut ep, key) = resolve_endpoint_and_key(&state, endpoint_id.as_deref())?;
    if let Some(r) = reasoning {
        ep.reasoning = r;
    }
    let report = BuiltinApiDriver::run_inline_edit(
        &ctx.db_path,
        ep,
        key,
        InlineEditRequest {
            entry_ids,
            instruction,
            model_override: model,
        },
    )
    .await
    .map_err(|e| match e {
        retr_agent::AgentError::Ai(ai) => AppError::from(ai),
        retr_agent::AgentError::Project(p) => AppError::from(p),
        other => AppError::Internal(other.to_string()),
    })?;

    // Читаем overview именно из той БД, в которую записали inline-edit (независимо от переключения активного проекта).
    let overview = ProjectDb::open(&ctx.db_path)?.overview()?;
    Ok(InlineEditResult { report, overview })
}

// ── 5. Resumable BatchEngine Commands ────────────────────────────────────────

#[allow(clippy::too_many_arguments)]
fn spawn_batch_job_runner<R: Runtime>(
    app: &AppHandle<R>,
    state: &AppState,
    ctx: ActiveProjectContext,
    job_id: i64,
    parent_session_id: Option<i64>,
    endpoint: ApiEndpoint,
    api_key: Option<String>,
    model_override: Option<String>,
) {
    let cancel = CancellationToken::new();
    let cancel_key = (db_scope_key(&ctx.db_path), job_id);
    {
        let mut cancels = lock(&state.batch_cancels);
        if let Some(prev) = cancels.insert(cancel_key.clone(), cancel.clone()) {
            prev.cancel();
        }
    }

    let (tx, mut rx) = mpsc::channel::<AgentEvent>(128);
    let app_emit = app.clone();
    let emit_root = ctx.game_root.clone();
    let emit_lang = ctx.target_lang.clone();
    tauri::async_runtime::spawn(async move {
        while let Some(ev) = rx.recv().await {
            emit_scoped_agent_event(&app_emit, &emit_root, &emit_lang, &ev);
        }
    });

    let app_done = app.clone();
    let db_path = ctx.db_path;
    tauri::async_runtime::spawn(async move {
        let _ = BatchEngine::run_job(
            &db_path,
            job_id,
            parent_session_id,
            endpoint,
            api_key,
            model_override,
            tx,
            cancel,
        )
        .await;
        let st = app_done.state::<AppState>();
        lock(&st.batch_cancels).remove(&cancel_key);
    });
}

#[allow(clippy::too_many_arguments)]
fn spawn_harness_batch_job_runner<R: Runtime>(
    app: &AppHandle<R>,
    state: &AppState,
    ctx: ActiveProjectContext,
    job_id: i64,
    parent_session_id: Option<i64>,
    profile: HarnessProfile,
    model_override: Option<String>,
    reasoning: Reasoning,
) {
    let cancel = CancellationToken::new();
    let cancel_key = (db_scope_key(&ctx.db_path), job_id);
    {
        let mut cancels = lock(&state.batch_cancels);
        if let Some(prev) = cancels.insert(cancel_key.clone(), cancel.clone()) {
            prev.cancel();
        }
    }

    let (tx, mut rx) = mpsc::channel::<AgentEvent>(128);
    let app_emit = app.clone();
    let emit_root = ctx.game_root.clone();
    let emit_lang = ctx.target_lang.clone();
    tauri::async_runtime::spawn(async move {
        while let Some(ev) = rx.recv().await {
            emit_scoped_agent_event(&app_emit, &emit_root, &emit_lang, &ev);
        }
    });

    let app_done = app.clone();
    let db_path = ctx.db_path;
    tauri::async_runtime::spawn(async move {
        let _ = BatchEngine::run_job_with_harness(
            &db_path,
            job_id,
            parent_session_id,
            profile,
            model_override,
            reasoning,
            tx,
            cancel,
        )
        .await;
        let st = app_done.state::<AppState>();
        lock(&st.batch_cancels).remove(&cancel_key);
    });
}

#[tauri::command(rename_all = "snake_case")]
pub async fn retr_batch_list(state: State<'_, AppState>) -> Result<Vec<BatchJobSummary>, AppError> {
    let guard = lock(&state.retr);
    let proj = guard
        .as_ref()
        .ok_or_else(|| AppError::NotFound("no active ReTR project".into()))?;
    let scope_key = db_scope_key(&proj.db_path);
    let active_ids: std::collections::HashSet<i64> = lock(&state.batch_cancels)
        .keys()
        .filter(|(k, _)| k == &scope_key)
        .map(|(_, id)| *id)
        .collect();
    let _ = proj.db.recover_interrupted_batches(&active_ids);
    Ok(proj.db.list_batch_jobs(20)?)
}

#[allow(clippy::too_many_arguments)]
#[tauri::command(rename_all = "snake_case")]
pub async fn retr_batch_start<R: Runtime>(
    app: AppHandle<R>,
    state: State<'_, AppState>,
    config: BatchConfig,
    endpoint_id: Option<String>,
    harness_id: Option<String>,
    model: Option<String>,
    parent_session_id: Option<i64>,
    reasoning: Option<Reasoning>,
    expected_project_key: Option<String>,
) -> Result<BatchJobSummary, AppError> {
    if let Some(profile) =
        resolve_harness_profile(&state, harness_id.as_deref(), endpoint_id.as_deref())
    {
        let eff_model = model.as_deref().filter(|s| !s.trim().is_empty()).or(
            if profile.default_model.is_empty() {
                None
            } else {
                Some(profile.default_model.as_str())
            },
        );
        let (job, ctx) = {
            let mut guard = lock(&state.retr);
            let proj = guard
                .as_mut()
                .ok_or_else(|| AppError::NotFound("no active ReTR project".into()))?;
            ensure_expected_project(proj, expected_project_key.as_deref())?;
            let ctx = ActiveProjectContext {
                db_path: proj.db_path.clone(),
                game_root: proj.game_root.to_string_lossy().into_owned(),
                target_lang: proj.target_lang.clone(),
                tl_dir: proj.tl_dir.clone(),
            };
            let job = BatchEngine::create_job(
                &mut proj.db,
                profile.driver_kind.as_str(),
                Some(&profile.id),
                eff_model,
                &config,
            )
            .map_err(|e| AppError::Validation(e.to_string()))?;
            (job, ctx)
        };
        let eff_reasoning = reasoning.unwrap_or(profile.reasoning);
        spawn_harness_batch_job_runner(
            &app,
            &state,
            ctx,
            job.id,
            parent_session_id,
            profile,
            model,
            eff_reasoning,
        );
        return Ok(job);
    }

    let (mut ep, key) = resolve_endpoint_and_key(&state, endpoint_id.as_deref())?;
    if let Some(r) = reasoning {
        ep.reasoning = r;
    }
    let (job, ctx) = {
        let mut guard = lock(&state.retr);
        let proj = guard
            .as_mut()
            .ok_or_else(|| AppError::NotFound("no active ReTR project".into()))?;
        ensure_expected_project(proj, expected_project_key.as_deref())?;
        let ctx = ActiveProjectContext {
            db_path: proj.db_path.clone(),
            game_root: proj.game_root.to_string_lossy().into_owned(),
            target_lang: proj.target_lang.clone(),
            tl_dir: proj.tl_dir.clone(),
        };
        let job = BatchEngine::create_job(
            &mut proj.db,
            "builtin_api",
            Some(&ep.id),
            model.as_deref().or(Some(&ep.default_model)),
            &config,
        )
        .map_err(|e| AppError::Validation(e.to_string()))?;
        (job, ctx)
    };

    spawn_batch_job_runner(&app, &state, ctx, job.id, parent_session_id, ep, key, model);
    Ok(job)
}

#[tauri::command(rename_all = "snake_case")]
pub async fn retr_batch_pause(
    state: State<'_, AppState>,
    job_id: i64,
    expected_project_key: Option<String>,
) -> Result<BatchJobSummary, AppError> {
    let guard = lock(&state.retr);
    let proj = guard
        .as_ref()
        .ok_or_else(|| AppError::NotFound("no active ReTR project".into()))?;
    ensure_expected_project(proj, expected_project_key.as_deref())?;
    let cancel_key = (db_scope_key(&proj.db_path), job_id);
    if let Some(tok) = lock(&state.batch_cancels).remove(&cancel_key) {
        tok.cancel();
    }
    proj.db.update_batch_job_status(job_id, "paused")?;
    Ok(proj.db.get_batch_job(job_id)?)
}

#[allow(clippy::too_many_arguments)]
#[tauri::command(rename_all = "snake_case")]
pub async fn retr_batch_resume<R: Runtime>(
    app: AppHandle<R>,
    state: State<'_, AppState>,
    job_id: i64,
    endpoint_id: Option<String>,
    harness_id: Option<String>,
    model: Option<String>,
    parent_session_id: Option<i64>,
    reasoning: Option<Reasoning>,
    expected_project_key: Option<String>,
) -> Result<BatchJobSummary, AppError> {
    if let Some(profile) =
        resolve_harness_profile(&state, harness_id.as_deref(), endpoint_id.as_deref())
    {
        let (job, ctx) = {
            let guard = lock(&state.retr);
            let proj = guard
                .as_ref()
                .ok_or_else(|| AppError::NotFound("no active ReTR project".into()))?;
            ensure_expected_project(proj, expected_project_key.as_deref())?;
            let ctx = ActiveProjectContext {
                db_path: proj.db_path.clone(),
                game_root: proj.game_root.to_string_lossy().into_owned(),
                target_lang: proj.target_lang.clone(),
                tl_dir: proj.tl_dir.clone(),
            };
            proj.db.update_batch_job_status(job_id, "running")?;
            let job = proj.db.get_batch_job(job_id)?;
            (job, ctx)
        };
        let eff_reasoning = reasoning.unwrap_or(profile.reasoning);
        spawn_harness_batch_job_runner(
            &app,
            &state,
            ctx,
            job_id,
            parent_session_id,
            profile,
            model,
            eff_reasoning,
        );
        return Ok(job);
    }

    let (mut ep, key) = resolve_endpoint_and_key(&state, endpoint_id.as_deref())?;
    if let Some(r) = reasoning {
        ep.reasoning = r;
    }
    let (job, ctx) = {
        let guard = lock(&state.retr);
        let proj = guard
            .as_ref()
            .ok_or_else(|| AppError::NotFound("no active ReTR project".into()))?;
        ensure_expected_project(proj, expected_project_key.as_deref())?;
        let ctx = ActiveProjectContext {
            db_path: proj.db_path.clone(),
            game_root: proj.game_root.to_string_lossy().into_owned(),
            target_lang: proj.target_lang.clone(),
            tl_dir: proj.tl_dir.clone(),
        };
        proj.db.update_batch_job_status(job_id, "running")?;
        let job = proj.db.get_batch_job(job_id)?;
        (job, ctx)
    };
    spawn_batch_job_runner(&app, &state, ctx, job_id, parent_session_id, ep, key, model);
    Ok(job)
}

#[tauri::command(rename_all = "snake_case")]
pub async fn retr_batch_cancel(
    state: State<'_, AppState>,
    job_id: i64,
    expected_project_key: Option<String>,
) -> Result<BatchJobSummary, AppError> {
    let guard = lock(&state.retr);
    let proj = guard
        .as_ref()
        .ok_or_else(|| AppError::NotFound("no active ReTR project".into()))?;
    ensure_expected_project(proj, expected_project_key.as_deref())?;
    let cancel_key = (db_scope_key(&proj.db_path), job_id);
    if let Some(tok) = lock(&state.batch_cancels).remove(&cancel_key) {
        tok.cancel();
    }
    proj.db.update_batch_job_status(job_id, "cancelled")?;
    Ok(proj.db.get_batch_job(job_id)?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keystore::MemoryKeyStore;
    use crate::settings::ModelSlot;

    fn test_state() -> AppState {
        let state = AppState::with_key_store(None, Box::new(MemoryKeyStore::default()));
        {
            let mut store = lock(&state.settings);
            store
                .patch(serde_json::json!({
                    "api_endpoints": [
                        {
                            "id": "ep_gem",
                            "name": "Google Gemini",
                            "protocol": "gemini_native",
                            "base_url": "https://generativelanguage.googleapis.com/v1beta",
                            "default_model": "gemini-2.5-flash",
                            "reasoning": "auto",
                            "max_concurrency": 4,
                            "request_delay_ms": 0,
                            "context_limit": 1000000
                        }
                    ],
                    "active_endpoint_id": "ep_gem",
                    "external_harnesses": retr_agent::default_harness_profiles()
                }))
                .unwrap();
        }
        state
    }

    fn parent_api(state: &AppState) -> ExecutionTarget {
        let (endpoint, api_key) = resolve_endpoint_and_key(state, Some("ep_gem")).unwrap();
        ExecutionTarget::Api {
            endpoint,
            api_key,
            model_override: Some("gemini-2.5-pro".into()),
        }
    }

    fn parent_codex(state: &AppState) -> ExecutionTarget {
        let settings = lock(&state.settings).get().clone();
        let profile = resolve_harness_by_id(&settings, "codex").unwrap();
        ExecutionTarget::Harness {
            profile,
            model_override: Some("gpt-5.3-codex".into()),
            reasoning: Reasoning::High,
        }
    }

    #[test]
    fn routes_cross_harness_via_fast_and_strong_slots() {
        let state = test_state();
        {
            let mut store = lock(&state.settings);
            store
                .patch(serde_json::json!({
                    "subagent_fast_slot": ModelSlot {
                        harness_id: None,
                        endpoint_id: Some("ep_gem".into()),
                        model: Some("gemini-2.5-flash".into()),
                        reasoning: Some(Reasoning::Low),
                    },
                    "subagent_strong_slot": ModelSlot {
                        harness_id: Some("claude_code".into()),
                        endpoint_id: None,
                        model: Some("claude-opus-4-6".into()),
                        reasoning: Some(Reasoning::Max),
                    }
                }))
                .unwrap();
        }

        // Harness parent (Codex) -> fast slot routes to API endpoint (Gemini Flash)
        let r1 = resolve_routed_target(
            &state,
            &parent_codex(&state),
            Some("fast"),
            None,
            None,
            None,
        )
        .unwrap();
        match r1.target {
            ExecutionTarget::Api {
                endpoint,
                model_override,
                ..
            } => {
                assert_eq!(endpoint.id, "ep_gem");
                assert_eq!(endpoint.reasoning, Reasoning::Low);
                assert_eq!(model_override.as_deref(), Some("gemini-2.5-flash"));
            }
            other => panic!("expected Api target, got {other:?}"),
        }

        // API parent (Gemini) -> strong slot routes to external Harness (Claude Code)
        let r2 = resolve_routed_target(
            &state,
            &parent_api(&state),
            Some("strong"),
            None,
            None,
            None,
        )
        .unwrap();
        match r2.target {
            ExecutionTarget::Harness {
                profile,
                model_override,
                reasoning,
            } => {
                assert_eq!(profile.id, "claude_code");
                assert_eq!(model_override.as_deref(), Some("claude-opus-4-6"));
                assert_eq!(reasoning, Reasoning::Max);
            }
            other => panic!("expected Harness target, got {other:?}"),
        }

        // Harness parent (Codex) -> "same" keeps Codex parent target
        let r3 = resolve_routed_target(
            &state,
            &parent_codex(&state),
            Some("same"),
            None,
            None,
            None,
        )
        .unwrap();
        match r3.target {
            ExecutionTarget::Harness {
                profile,
                model_override,
                reasoning,
            } => {
                assert_eq!(profile.id, "codex");
                assert_eq!(model_override.as_deref(), Some("gpt-5.3-codex"));
                assert_eq!(reasoning, Reasoning::High);
            }
            other => panic!("expected Harness target, got {other:?}"),
        }
    }

    #[test]
    fn explicit_harness_override_requires_settings_permission() {
        let state = test_state();
        let parent = parent_codex(&state);

        // Disabled by default -> falls back to parent with informative note
        let blocked = resolve_routed_target(
            &state,
            &parent,
            Some("same"),
            Some("antigravity"),
            None,
            Some("gemini-4-neon-high"),
        )
        .unwrap();
        assert!(blocked.note.is_some());
        match blocked.target {
            ExecutionTarget::Harness { profile, .. } => assert_eq!(profile.id, "codex"),
            other => panic!("expected fallback to codex, got {other:?}"),
        }

        // Enable explicit override -> routes cross-harness to antigravity
        lock(&state.settings)
            .patch(serde_json::json!({ "subagent_allow_model_override": true }))
            .unwrap();
        let allowed = resolve_routed_target(
            &state,
            &parent,
            Some("same"),
            Some("antigravity"),
            None,
            Some("gemini-4-neon-high"),
        )
        .unwrap();
        assert!(allowed.note.is_none());
        match allowed.target {
            ExecutionTarget::Harness {
                profile,
                model_override,
                ..
            } => {
                assert_eq!(profile.id, "antigravity");
                assert_eq!(model_override.as_deref(), Some("gemini-4-neon-high"));
            }
            other => panic!("expected antigravity harness, got {other:?}"),
        }
    }
}
