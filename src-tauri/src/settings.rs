//! Настройки: JSON в app config dir, схема v4, pull-модель,
//! односторонняя best-effort миграция не-ключевых полей из legacy.

use std::path::PathBuf;

use retr_agent::HarnessProfile;
use rpy_ai::{ApiEndpoint, Reasoning};
use serde::{Deserialize, Serialize};

use crate::error::AppError;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ModeMethod {
    Auto,
    Manual,
}

/// Канал автообновлений ReTR: стабильные релизы (`main`) или ночные сборки (`dev`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UpdateChannel {
    Release,
    Nightly,
}

pub const RELEASE_UPDATER_ENDPOINT: &str =
    "https://github.com/SDV284/ReTR/releases/latest/download/latest.json";
pub const NIGHTLY_UPDATER_ENDPOINT: &str =
    "https://github.com/SDV284/ReTR/releases/download/nightly/latest.json";

impl UpdateChannel {
    pub fn endpoint_url(self) -> &'static str {
        match self {
            Self::Release => RELEASE_UPDATER_ENDPOINT,
            Self::Nightly => NIGHTLY_UPDATER_ENDPOINT,
        }
    }

    /// Канал по умолчанию для установленной сборки: prerelease (`-nightly`, `-beta`, …) → `Nightly`.
    pub fn default_for_version(version: &str) -> Self {
        if version.contains('-') {
            Self::Nightly
        } else {
            Self::Release
        }
    }

    pub fn resolve(configured: Option<Self>, current_version: &str) -> Self {
        configured.unwrap_or_else(|| Self::default_for_version(current_version))
    }
}

/// Минимальный внутренний размер главного окна (синхронизирован с `tauri.conf.json`).
pub const WINDOW_MIN_W: u32 = 920;
pub const WINDOW_MIN_H: u32 = 600;
/// Безопасный размер по умолчанию для некорректных/слишком маленьких сохранённых значений.
pub const WINDOW_DEFAULT_W: u32 = 1200;
pub const WINDOW_DEFAULT_H: u32 = 800;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct WindowSettings {
    pub w: u32,
    pub h: u32,
    pub maximized: bool,
}

impl Default for WindowSettings {
    fn default() -> Self {
        Self {
            w: WINDOW_DEFAULT_W,
            h: WINDOW_DEFAULT_H,
            maximized: false,
        }
    }
}

impl WindowSettings {
    /// Нормализует сохранённую геометрию: отбрасывает нулевые/абсурдно малые размеры
    /// (подставляет безопасный размер по умолчанию) и ограничивает размер доступной
    /// рабочей областью экрана (в логических пикселях).
    pub fn normalized(&self, max_w: Option<u32>, max_h: Option<u32>) -> Self {
        let mut w = if self.w >= WINDOW_MIN_W {
            self.w
        } else {
            WINDOW_DEFAULT_W
        };
        let mut h = if self.h >= WINDOW_MIN_H {
            self.h
        } else {
            WINDOW_DEFAULT_H
        };
        if let Some(mw) = max_w {
            w = w.min(mw.max(WINDOW_MIN_W));
        }
        if let Some(mh) = max_h {
            h = h.min(mh.max(WINDOW_MIN_H));
        }
        Self {
            w: w.max(WINDOW_MIN_W),
            h: h.max(WINDOW_MIN_H),
            maximized: self.maximized,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecentProjectEntry {
    pub game_root: String,
    pub name: String,
    pub target_lang: String,
    #[serde(default)]
    pub last_opened_at: i64,
}

/// Профиль маршрутизации модели для субагентов и батча (`fast` / `strong`).
/// Может указывать как на встроенный API Endpoint (`endpoint_id`),
/// так и на внешний CLI/ACP Harness (`harness_id`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelSlot {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub harness_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub endpoint_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reasoning: Option<Reasoning>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub schema_version: u32,
    /// None — спросить при первом запуске (welcome).
    pub mode_selection_method: Option<ModeMethod>,
    pub default_source_language: String,
    pub default_target_language: String,
    /// Имя папки целевого языка Ren'Py в `game/tl/<lang>/` (напр. `"russian"`).
    pub default_tl_language: String,
    pub default_provider: Option<String>,
    pub default_model: String,
    pub default_reasoning: Reasoning,
    pub openai_base_url: Option<String>,
    pub use_detected_target_lang: bool,
    /// Автоматически синхронизировать dirty-файлы в `game/tl/` после Merge.
    pub auto_export_on_merge: bool,
    pub context_lines: u32,
    pub request_delay_ms: u32,
    pub batch_delay_ms: u32,
    pub allow_empty_strings: bool,
    /// Carbon, Index, Obsidian или системная тема. Старые имена разрешает фронтенд.
    pub theme: String,
    pub ui_animations: bool,
    /// Плотность интерфейса: `"comfortable"` (по умолчанию) или `"compact"`.
    pub ui_density: String,
    /// Вариант значка приложения: `"auto"` (по теме) или `"carbon"` / `"index"` / `"obsidian"`.
    /// Старые значения `"d1"`..`"d6"` трактуются как `"auto"`.
    pub logo_variant: String,
    pub ui_language: String,
    /// Максимум шагов вызова инструментов за один ход агента (`0` = без лимита).
    pub agent_max_tool_turns: usize,
    /// Автоматически сжимать контекст сессии при достижении порога.
    pub auto_compact_enabled: bool,
    /// Порог авто-суммаризации контекста в % от окна модели (50..95).
    pub auto_compact_threshold_pct: u8,
    /// Проверять обновления при старте (Tauri updater, Фаза 5).
    pub check_updates_on_start: bool,
    /// Выбранный канал обновлений (`release` | `nightly`). `None` — автовыбор по текущей сборке.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub update_channel: Option<UpdateChannel>,
    /// Версия обновления, которую пользователь явно пропустил («Пропустить эту версию»).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skipped_update_version: Option<String>,
    /// Opt-in локальный crash-лог при панике (без сети).
    pub crash_reports: bool,
    /// Недавние проекты переводов для боковой панели Agent Focus.
    pub recent_projects: Vec<RecentProjectEntry>,
    /// Единые профили API Endpoints (OpenAI-compat / Gemini / Anthropic / Local).
    pub api_endpoints: Vec<ApiEndpoint>,
    /// ID активного API Endpoint для чата и батч-перевода.
    pub active_endpoint_id: Option<String>,
    /// Пройден ли мастер первоначальной настройки (выбор и вход в харнессы / API Endpoints).
    pub onboarding_completed: bool,
    /// Профили внешних CLI/ACP harness'ов (экземпляры/аккаунты с полной изоляцией).
    pub external_harnesses: Vec<HarnessProfile>,
    /// ID активного внешнего harness'а (если `Some`, чат и батч идут через него вместо API Endpoint).
    pub active_harness_id: Option<String>,
    /// Слот быстрой/экономичной модели для `spawn_subagent(profile="fast")` и `start_batch_translate`.
    pub subagent_fast_slot: ModelSlot,
    /// Слот сильной модели для `spawn_subagent(profile="strong")`.
    pub subagent_strong_slot: ModelSlot,
    /// Разрешать ли агенту явно указывать произвольный настроенный `endpoint_id`/`model` при вызове субагента/батча.
    pub subagent_allow_model_override: bool,
    /// Придумывать ли названия новым чатам по первому сообщению.
    pub session_titles: bool,
    /// Модель для названий. Пустой слот: слабая модель того же подключения, что и чат.
    pub session_title_slot: ModelSlot,
    pub window: WindowSettings,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            schema_version: 4,
            // null: спросить при первом запуске (welcome, как в legacy).
            mode_selection_method: None,
            default_source_language: "en".into(),
            default_target_language: "ru".into(),
            default_tl_language: "russian".into(),
            default_provider: Some("gemini".into()),
            default_model: "gemini-2.0-flash".into(),
            default_reasoning: Reasoning::Auto,
            openai_base_url: None,
            use_detected_target_lang: true,
            auto_export_on_merge: false,
            context_lines: 15,
            request_delay_ms: 1000,
            batch_delay_ms: 100,
            allow_empty_strings: true,
            theme: "carbon".into(),
            ui_animations: true,
            ui_density: "comfortable".into(),
            logo_variant: "auto".into(),
            ui_language: "system".into(),
            agent_max_tool_turns: 200,
            auto_compact_enabled: true,
            auto_compact_threshold_pct: 80,
            check_updates_on_start: true,
            update_channel: None,
            skipped_update_version: None,
            crash_reports: false,
            recent_projects: Vec::new(),
            api_endpoints: Vec::new(),
            active_endpoint_id: None,
            onboarding_completed: false,
            external_harnesses: Vec::new(),
            active_harness_id: None,
            subagent_fast_slot: ModelSlot::default(),
            subagent_strong_slot: ModelSlot::default(),
            subagent_allow_model_override: false,
            session_titles: true,
            session_title_slot: ModelSlot::default(),
            window: WindowSettings::default(),
        }
    }
}

pub struct SettingsStore {
    settings: Settings,
    path: Option<PathBuf>,
}

impl SettingsStore {
    /// Загрузка из `config_dir/settings.json`; при отсутствии — best-effort
    /// миграция из `~/.rpyedit/settings.json` (без ключевых полей).
    pub fn load(config_dir: Option<PathBuf>) -> Self {
        let path = config_dir.map(|d| d.join("settings.json"));
        let settings = match path.as_ref() {
            Some(p) => match std::fs::read_to_string(p).ok() {
                Some(text) => {
                    let raw_has_onboarding = serde_json::from_str::<serde_json::Value>(&text)
                        .ok()
                        .and_then(|v| v.get("onboarding_completed").cloned())
                        .is_some();
                    let mut parsed: Settings = match serde_json::from_str(&text) {
                        Ok(s) => s,
                        Err(e) => {
                            tracing::warn!(
                                "failed to parse settings, backing up and using defaults: {e}"
                            );
                            let ts = std::time::SystemTime::now()
                                .duration_since(std::time::UNIX_EPOCH)
                                .map(|d| d.as_secs())
                                .unwrap_or(0);
                            let backup = p.with_extension(format!("json.corrupt.{ts}.bak"));
                            let _ = std::fs::copy(p, &backup);
                            Settings::default()
                        }
                    };
                    if !raw_has_onboarding
                        && (!parsed.api_endpoints.is_empty()
                            || !parsed.external_harnesses.is_empty())
                    {
                        parsed.onboarding_completed = true;
                    }
                    // Инвариант: активен ровно один источник. CLI-харнесс имеет приоритет
                    // над устаревшим active_endpoint_id из старых версий настроек.
                    if parsed.active_harness_id.is_some() {
                        parsed.active_endpoint_id = None;
                    }
                    parsed
                }
                None => Self::migrate_legacy().unwrap_or_default(),
            },
            None => Settings::default(),
        };
        Self { settings, path }
    }

    fn migrate_legacy() -> Option<Settings> {
        let legacy = dirs_home()?.join(".rpyedit").join("settings.json");
        let text = std::fs::read_to_string(&legacy).ok()?;
        let value: serde_json::Value = serde_json::from_str(&text).ok()?;
        let mut s = Settings::default();
        // Ключевые поля (api_key/api_key_set) намеренно не переносятся (безопасность).
        if let Some(v) = value.get("mode_selection_method").and_then(|v| v.as_str()) {
            s.mode_selection_method = match v {
                "auto" => Some(ModeMethod::Auto),
                "manual" => Some(ModeMethod::Manual),
                _ => None,
            };
        } else if value
            .get("mode_selection_method")
            .map(|v| v.is_null())
            .unwrap_or(false)
        {
            s.mode_selection_method = None;
        }
        if let Some(v) = value
            .get("use_detected_target_lang")
            .and_then(|v| v.as_bool())
        {
            s.use_detected_target_lang = v;
        }
        if let Some(v) = value.get("context_lines").and_then(|v| v.as_u64()) {
            s.context_lines = v as u32;
        }
        if let Some(v) = value.get("model_name").and_then(|v| v.as_str()) {
            s.default_model = v.to_string();
        }
        if let Some(v) = value.get("target_lang").and_then(|v| v.as_str()) {
            if let Some(code) = legacy_lang_code(v) {
                s.default_target_language = code.into();
            }
        }
        if let Some(v) = value.get("source_lang").and_then(|v| v.as_str()) {
            if let Some(code) = legacy_lang_code(v) {
                s.default_source_language = code.into();
            }
        }
        let mut window = WindowSettings::default();
        if let Some(v) = value.get("window_size_w").and_then(|v| v.as_u64()) {
            window.w = v as u32;
        }
        if let Some(v) = value.get("window_size_h").and_then(|v| v.as_u64()) {
            window.h = v as u32;
        }
        if let Some(v) = value.get("window_maximized").and_then(|v| v.as_bool()) {
            window.maximized = v;
        }
        s.window = window;
        tracing::info!("migrated settings from legacy {:?}", legacy);
        Some(s)
    }

    pub fn get(&self) -> &Settings {
        &self.settings
    }

    /// Патч верхнего уровня (merge объектов), сохранение на диск.
    /// Runtime-состояние обновляется только после успешной записи на диск.
    pub fn patch(&mut self, patch: serde_json::Value) -> Result<&Settings, AppError> {
        let mut current =
            serde_json::to_value(&self.settings).map_err(|e| AppError::Internal(e.to_string()))?;
        merge_value(&mut current, patch);
        let mut next: Settings = serde_json::from_value(current)
            .map_err(|e| AppError::Validation(format!("invalid settings patch: {e}")))?;
        // Инвариант: активен ровно один источник (API Endpoint или CLI Harness).
        let harness_changed = next.active_harness_id != self.settings.active_harness_id;
        let endpoint_changed = next.active_endpoint_id != self.settings.active_endpoint_id;
        if harness_changed && next.active_harness_id.is_some() {
            next.active_endpoint_id = None;
        } else if endpoint_changed && next.active_endpoint_id.is_some() {
            next.active_harness_id = None;
        } else if next.active_harness_id.is_some() {
            next.active_endpoint_id = None;
        }
        Self::save_to(self.path.as_deref(), &next)?;
        self.settings = next;
        Ok(&self.settings)
    }

    pub fn save(&self) -> Result<(), AppError> {
        Self::save_to(self.path.as_deref(), &self.settings)
    }

    fn save_to(path: Option<&std::path::Path>, settings: &Settings) -> Result<(), AppError> {
        static TMP_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

        let Some(path) = path else {
            return Ok(()); // тестовый/без config dir — только память
        };
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let text = serde_json::to_string_pretty(settings)
            .map_err(|e| AppError::Internal(e.to_string()))?;
        let parent = path.parent().unwrap_or_else(|| std::path::Path::new("."));
        let fname = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("settings.json");
        let seq = TMP_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let tmp = parent.join(format!(".{fname}.tmp_{}_{seq}", std::process::id()));
        {
            use std::io::Write;
            let mut f = std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&tmp)?;
            f.write_all(text.as_bytes())?;
            f.flush()?;
        }
        if let Err(err) = std::fs::rename(&tmp, path) {
            if path.exists() {
                std::fs::write(path, &text)?;
                let _ = std::fs::remove_file(&tmp);
            } else {
                let _ = std::fs::remove_file(&tmp);
                return Err(err.into());
            }
        }
        Ok(())
    }
}

fn merge_value(base: &mut serde_json::Value, patch: serde_json::Value) {
    match (base, patch) {
        (serde_json::Value::Object(b), serde_json::Value::Object(p)) => {
            for (k, v) in p {
                match b.get_mut(&k) {
                    Some(slot) if slot.is_object() && v.is_object() => merge_value(slot, v),
                    _ => {
                        b.insert(k, v);
                    }
                }
            }
        }
        (slot, v) => *slot = v,
    }
}

fn dirs_home() -> Option<PathBuf> {
    #[cfg(windows)]
    {
        std::env::var_os("USERPROFILE").map(PathBuf::from)
    }
    #[cfg(not(windows))]
    {
        std::env::var_os("HOME").map(PathBuf::from)
    }
}

/// Legacy хранил полные имена языков; переводим известные в коды.
fn legacy_lang_code(name: &str) -> Option<&'static str> {
    match name.to_ascii_lowercase().as_str() {
        "russian" | "русский" => Some("ru"),
        "english" => Some("en"),
        "ukrainian" => Some("uk"),
        "spanish" => Some("es"),
        "french" => Some("fr"),
        "german" => Some("de"),
        "portuguese" => Some("pt"),
        "chinese" => Some("zh-CN"),
        "japanese" => Some("ja"),
        "korean" => Some("ko"),
        s if s.len() <= 8 && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') => None,
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_settings_match_schema_v4() {
        let s = Settings::default();
        assert_eq!(s.schema_version, 4);
        let v = serde_json::to_value(&s).unwrap();
        assert_eq!(v["schema_version"], 4);
        assert!(v["mode_selection_method"].is_null());
        assert_eq!(v["default_reasoning"], "auto");
        assert!(v.get("ollama_url").is_none());
        assert_eq!(v["check_updates_on_start"], true);
        assert_eq!(v["crash_reports"], false);
        assert_eq!(v["window"]["w"], 1200);
    }

    #[test]
    fn v3_settings_load_with_phase5_defaults() {
        let json = r#"{"schema_version":3,"theme":"dark"}"#;
        let s: Settings = serde_json::from_str(json).unwrap();
        assert_eq!(s.theme, "dark");
        assert!(s.check_updates_on_start);
        assert!(!s.crash_reports);
    }

    #[test]
    fn old_settings_with_ollama_url_still_load() {
        let json = r#"{"schema_version":2,"ollama_url":"http://localhost:11434"}"#;
        let s: Settings = serde_json::from_str(json).unwrap();
        assert_eq!(s.default_reasoning, Reasoning::Auto);
        assert_eq!(s.default_provider.as_deref(), Some("gemini"));
    }

    #[test]
    fn patch_merges_top_level_and_nested() {
        let mut store = SettingsStore {
            settings: Settings::default(),
            path: None,
        };
        let patched = store
            .patch(serde_json::json!({
                "mode_selection_method": "manual",
                "context_lines": 5,
                "window": { "maximized": true }
            }))
            .unwrap()
            .clone();
        assert_eq!(patched.mode_selection_method, Some(ModeMethod::Manual));
        assert_eq!(patched.context_lines, 5);
        assert!(patched.window.maximized);
        assert_eq!(patched.window.w, 1200); // не затронуто
    }

    #[test]
    fn invalid_patch_is_rejected() {
        let mut store = SettingsStore {
            settings: Settings::default(),
            path: None,
        };
        let res = store.patch(serde_json::json!({ "allow_empty_strings": "nope" }));
        assert!(matches!(res, Err(AppError::Validation(_))));
    }

    #[test]
    fn model_slot_patch_switches_between_endpoint_and_harness_cleanly() {
        let mut store = SettingsStore {
            settings: Settings::default(),
            path: None,
        };
        let s1 = store
            .patch(serde_json::json!({
                "subagent_fast_slot": {
                    "endpoint_id": "ep_gem",
                    "harness_id": null,
                    "model": "gemini-2.5-flash",
                    "reasoning": "low"
                }
            }))
            .unwrap()
            .clone();
        assert_eq!(s1.subagent_fast_slot.endpoint_id.as_deref(), Some("ep_gem"));
        assert_eq!(s1.subagent_fast_slot.harness_id, None);

        let s2 = store
            .patch(serde_json::json!({
                "subagent_fast_slot": {
                    "endpoint_id": null,
                    "harness_id": "codex",
                    "model": "gpt-5.3-codex",
                    "reasoning": "medium"
                }
            }))
            .unwrap()
            .clone();
        assert_eq!(s2.subagent_fast_slot.endpoint_id, None);
        assert_eq!(s2.subagent_fast_slot.harness_id.as_deref(), Some("codex"));
        assert_eq!(
            s2.subagent_fast_slot.model.as_deref(),
            Some("gpt-5.3-codex")
        );
        assert_eq!(s2.subagent_fast_slot.reasoning, Some(Reasoning::Medium));
    }

    #[test]
    fn switching_active_source_keeps_exactly_one_active() {
        let mut store = SettingsStore {
            settings: Settings::default(),
            path: None,
        };
        let s1 = store
            .patch(serde_json::json!({ "active_endpoint_id": "mock-local" }))
            .unwrap()
            .clone();
        assert_eq!(s1.active_endpoint_id.as_deref(), Some("mock-local"));
        assert_eq!(s1.active_harness_id, None);

        let s2 = store
            .patch(serde_json::json!({ "active_harness_id": "opencode" }))
            .unwrap()
            .clone();
        assert_eq!(s2.active_harness_id.as_deref(), Some("opencode"));
        assert_eq!(s2.active_endpoint_id, None);

        let s3 = store
            .patch(serde_json::json!({ "active_endpoint_id": "mock-local" }))
            .unwrap()
            .clone();
        assert_eq!(s3.active_endpoint_id.as_deref(), Some("mock-local"));
        assert_eq!(s3.active_harness_id, None);
    }

    #[test]
    fn legacy_settings_with_both_sources_keep_harness_only() {
        let dir = std::env::temp_dir().join(format!(
            "rpyedit-settings-active-src-{}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("settings.json"),
            r#"{"schema_version":4,"active_endpoint_id":"mock-local","active_harness_id":"opencode"}"#,
        )
        .unwrap();
        let store = SettingsStore::load(Some(dir.clone()));
        let s = store.get();
        assert_eq!(s.active_harness_id.as_deref(), Some("opencode"));
        assert_eq!(s.active_endpoint_id, None);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn window_settings_clamp_small_values_to_safe_defaults() {
        let tiny = WindowSettings {
            w: 160,
            h: 28,
            maximized: false,
        };
        let norm = tiny.normalized(None, None);
        assert_eq!(norm.w, WINDOW_DEFAULT_W);
        assert_eq!(norm.h, WINDOW_DEFAULT_H);
        assert!(norm.w >= WINDOW_MIN_W && norm.h >= WINDOW_MIN_H);

        let zero = WindowSettings {
            w: 0,
            h: 0,
            maximized: true,
        };
        let norm = zero.normalized(None, None);
        assert_eq!(norm.w, WINDOW_DEFAULT_W);
        assert_eq!(norm.h, WINDOW_DEFAULT_H);
        assert!(norm.maximized);
    }

    #[test]
    fn window_settings_preserve_valid_size_and_clamp_to_monitor() {
        let valid = WindowSettings {
            w: 1200,
            h: 800,
            maximized: false,
        };
        assert_eq!(valid.normalized(Some(2560), Some(1440)), valid);
        let clamped = valid.normalized(Some(1600), Some(900));
        assert_eq!((clamped.w, clamped.h), (1200, 800));
        let oversized = WindowSettings {
            w: 3000,
            h: 2000,
            maximized: false,
        };
        let clamped = oversized.normalized(Some(1600), Some(900));
        assert_eq!((clamped.w, clamped.h), (1600, 900));
        let tiny_screen = valid.normalized(Some(800), Some(500));
        assert_eq!((tiny_screen.w, tiny_screen.h), (WINDOW_MIN_W, WINDOW_MIN_H));
    }

    #[test]
    fn update_channel_defaults_and_endpoints() {
        assert_eq!(
            UpdateChannel::default_for_version("1.0.0"),
            UpdateChannel::Release
        );
        assert_eq!(
            UpdateChannel::default_for_version("1.0.0-beta.2"),
            UpdateChannel::Nightly
        );
        assert_eq!(
            UpdateChannel::default_for_version("1.0.0-nightly.20261218.1"),
            UpdateChannel::Nightly
        );
        assert_eq!(
            UpdateChannel::resolve(None, "1.0.0-nightly.20261218.1"),
            UpdateChannel::Nightly
        );
        assert_eq!(
            UpdateChannel::resolve(Some(UpdateChannel::Release), "1.0.0-nightly.20261218.1"),
            UpdateChannel::Release
        );
        assert_eq!(
            UpdateChannel::resolve(Some(UpdateChannel::Nightly), "1.0.0"),
            UpdateChannel::Nightly
        );
        assert_eq!(
            UpdateChannel::Release.endpoint_url(),
            RELEASE_UPDATER_ENDPOINT
        );
        assert_eq!(
            UpdateChannel::Nightly.endpoint_url(),
            NIGHTLY_UPDATER_ENDPOINT
        );
    }

    #[test]
    fn load_persists_and_reads_back() {
        let dir = std::env::temp_dir().join(format!("rpyedit-settings-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut store = SettingsStore::load(Some(dir.clone()));
        store
            .patch(serde_json::json!({
                "context_lines": 7,
                "update_channel": "nightly"
            }))
            .unwrap();
        drop(store);
        let store2 = SettingsStore::load(Some(dir.clone()));
        assert_eq!(store2.get().context_lines, 7);
        assert_eq!(store2.get().update_channel, Some(UpdateChannel::Nightly));
        std::fs::remove_dir_all(&dir).ok();
    }
}
