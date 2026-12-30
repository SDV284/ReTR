//! Подключение внешних CLI/ACP harness'ов:
//! автодетект в `PATH`, профили настроек, изолированный `sandbox` + integrity tripwire
//! и драйверы для Antigravity (`agy acp`), OpenCode (`opencode serve`), Claude Code, Codex и pi.

mod claude_usage;
mod cli_sessions;
pub mod runner;

use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use retr_project::ProjectDb;
use rpy_ai::Reasoning;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader, Lines};
use tokio::process::{Child, ChildStdin, ChildStdout, Command};
use tokio_util::sync::CancellationToken;

use crate::DriverKind;

pub use cli_sessions::delete_cli_session;
pub use runner::{ExternalHarnessRunner, HarnessTurnOutput};

fn default_true() -> bool {
    true
}

/// Поддерживаемый тип внешнего CLI/ACP harness'а (не зависит от пользовательского `id` или имени аккаунта).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HarnessKind {
    Antigravity,
    Opencode,
    ClaudeCode,
    Codex,
    Pi,
}

impl HarnessKind {
    pub fn all() -> &'static [HarnessKind] {
        &[
            HarnessKind::Antigravity,
            HarnessKind::Opencode,
            HarnessKind::ClaudeCode,
            HarnessKind::Codex,
            HarnessKind::Pi,
        ]
    }

    pub fn as_str(self) -> &'static str {
        match self {
            HarnessKind::Antigravity => "antigravity",
            HarnessKind::Opencode => "opencode",
            HarnessKind::ClaudeCode => "claude_code",
            HarnessKind::Codex => "codex",
            HarnessKind::Pi => "pi",
        }
    }

    pub fn default_driver_kind(self) -> DriverKind {
        match self {
            HarnessKind::Antigravity | HarnessKind::Opencode => DriverKind::Acp,
            HarnessKind::ClaudeCode => DriverKind::ClaudeCode,
            HarnessKind::Codex => DriverKind::Codex,
            HarnessKind::Pi => DriverKind::PiRpc,
        }
    }

    pub fn default_name(self) -> &'static str {
        match self {
            HarnessKind::Antigravity => "Antigravity (agy)",
            HarnessKind::Opencode => "OpenCode",
            HarnessKind::ClaudeCode => "Claude Code",
            HarnessKind::Codex => "OpenAI Codex",
            HarnessKind::Pi => "pi (Coding Agent)",
        }
    }

    pub fn default_binary(self) -> &'static str {
        match self {
            HarnessKind::Antigravity => "agy",
            HarnessKind::Opencode => "opencode",
            HarnessKind::ClaudeCode => "claude",
            HarnessKind::Codex => "codex",
            HarnessKind::Pi => "pi",
        }
    }

    /// Версии старее не проверялись: в них может не быть команд и параметров, которыми
    /// пользуется ReTR.
    fn min_version(self) -> [u32; 3] {
        match self {
            HarnessKind::Antigravity => [1, 5, 22],
            HarnessKind::Opencode => [2, 2, 6],
            HarnessKind::ClaudeCode => [2, 1, 280],
            HarnessKind::Codex => [0, 156, 0],
            HarnessKind::Pi => [1, 0, 0],
        }
    }

    /// Предупреждение для карточки подключения, если программа слишком старая.
    pub fn version_warning(self, version: &str) -> Option<String> {
        let parts: Vec<u32> = version
            .split(['.', '-', '+', ' '])
            .take(3)
            .map_while(|p| p.parse().ok())
            .collect();
        let min = self.min_version();
        (parts.len() == 3 && parts.as_slice() < min.as_slice()).then(|| {
            format!(
                "Версия {version} старая, нужна {}.{}.{} или новее. Обновите программу, иначе возможны ошибки.",
                min[0], min[1], min[2]
            )
        })
    }

    pub fn install_hint(self) -> &'static str {
        match self {
            HarnessKind::Antigravity => "Установите Antigravity CLI (`agy`) и добавьте его в PATH",
            HarnessKind::Opencode => "Установите OpenCode CLI (`opencode`) и добавьте его в PATH",
            HarnessKind::ClaudeCode => "npm i -g @anthropic-ai/claude-code",
            HarnessKind::Codex => "npm i -g @openai/codex",
            HarnessKind::Pi => "npm i -g @earendil-works/pi-coding-agent",
        }
    }

    /// `"oauth"` — браузерный OAuth прямо из ReTR; `"interactive"` — интерактивный TUI-мастер в терминале.
    pub fn login_mode(self) -> &'static str {
        match self {
            HarnessKind::Antigravity | HarnessKind::ClaudeCode | HarnessKind::Codex => "oauth",
            HarnessKind::Opencode | HarnessKind::Pi => "interactive",
        }
    }

    /// CLI ждёт код из браузера на stdin (`agy` — всегда, `claude` — если страница входа показала код).
    fn login_accepts_code(self) -> bool {
        matches!(self, HarnessKind::Antigravity | HarnessKind::ClaudeCode)
    }

    /// Ссылку входа должен открыть ReTR: `agy login --no-browser` сам браузер не открывает.
    /// `claude auth login` открывает его сам, и второе окно не нужно.
    pub fn login_needs_browser_open(self) -> bool {
        self == HarnessKind::Antigravity
    }

    /// Обратно-совместимое определение `HarnessKind` для старых профилей без поля `kind`.
    pub fn infer(id: &str, driver_kind: DriverKind) -> Self {
        let lower = id.trim().to_ascii_lowercase();
        if lower == "antigravity" || lower.starts_with("antigravity-") || lower.starts_with("agy") {
            return HarnessKind::Antigravity;
        }
        if lower == "opencode" || lower.starts_with("opencode-") {
            return HarnessKind::Opencode;
        }
        if lower == "claude_code" || lower.starts_with("claude") {
            return HarnessKind::ClaudeCode;
        }
        if lower == "codex" || lower.starts_with("codex-") {
            return HarnessKind::Codex;
        }
        if lower == "pi" || lower.starts_with("pi-") {
            return HarnessKind::Pi;
        }
        match driver_kind {
            DriverKind::Acp => HarnessKind::Opencode,
            DriverKind::ClaudeCode => HarnessKind::ClaudeCode,
            DriverKind::Codex => HarnessKind::Codex,
            DriverKind::PiRpc => HarnessKind::Pi,
            DriverKind::BuiltinApi => HarnessKind::Opencode,
        }
    }
}

/// Статус авторизации изолированного профиля harness'а.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HarnessAuthStatus {
    NotInstalled,
    Authenticated,
    Unauthenticated,
    #[default]
    Unknown,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct HarnessAuthInfo {
    pub status: HarnessAuthStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

/// Информация о доступности каждого из 5 пресетов CLI на машине (для Onboarding и кнопки «+ Добавить»).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HarnessPresetInfo {
    pub kind: HarnessKind,
    pub driver_kind: DriverKind,
    pub default_name: String,
    pub default_binary: String,
    pub install_hint: String,
    pub login_mode: String,
    pub installed: bool,
    pub binary_path: Option<String>,
    pub version: Option<String>,
}

/// Сохранённый профиль (экземпляр/аккаунт) внешнего CLI/ACP harness'а (`Settings.external_harnesses`).
/// Каждый экземпляр работает строго в собственной изолированной директории `<app_config>/harness-profiles/<id>/`,
/// не затрагивая обычную работу CLI вне ReTR.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HarnessProfile {
    pub id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<HarnessKind>,
    pub driver_kind: DriverKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub binary_override: Option<String>,
    #[serde(default)]
    pub default_model: String,
    #[serde(default)]
    pub reasoning: Reasoning,
    #[serde(default)]
    pub extra_args: Vec<String>,
    #[serde(default = "default_true")]
    pub strict_isolation: bool,
}

impl HarnessProfile {
    pub fn resolved_kind(&self) -> HarnessKind {
        self.kind
            .unwrap_or_else(|| HarnessKind::infer(&self.id, self.driver_kind))
    }

    pub fn from_kind(kind: HarnessKind, id: impl Into<String>, name: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            kind: Some(kind),
            driver_kind: kind.default_driver_kind(),
            binary_override: None,
            default_model: String::new(),
            reasoning: Reasoning::Auto,
            extra_args: Vec::new(),
            strict_isolation: true,
        }
    }
}

/// Вариант уровня размышлений, поддерживаемый конкретной моделью внешнего harness'а.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HarnessReasoningOption {
    pub value: Reasoning,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// Если уровень размышлений кодируется отдельным ID модели в CLI (например `agy`: `gemini-4-neon-high`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model_id_override: Option<String>,
}

/// Структурированные метаданные модели внешнего CLI/ACP harness'а (для 3-колоночного селектора и Настроек).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HarnessModelInfo {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub display_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context_limit: Option<i64>,
    #[serde(default)]
    pub disabled: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub badge: Option<String>,
    /// `Some(false)` — модель не поддерживает размышления; `Some(true)` — поддерживает (см. `reasoning_levels`);
    /// `None` — неизвестно (использовать дефолтные опции драйвера).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub supports_reasoning: Option<bool>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub reasoning_levels: Vec<HarnessReasoningOption>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_reasoning: Option<Reasoning>,
}

impl HarnessModelInfo {
    pub fn simple(id: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            display_name: None,
            context_limit: None,
            disabled: false,
            badge: None,
            supports_reasoning: None,
            reasoning_levels: Vec::new(),
            default_reasoning: None,
        }
    }
}

/// Результат автодетекта и проверки статуса конкретного экземпляра harness'а для фронтенда.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HarnessDetectedInfo {
    pub id: String,
    pub name: String,
    pub kind: HarnessKind,
    pub driver_kind: DriverKind,
    pub installed: bool,
    pub binary_path: Option<String>,
    pub version: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version_warning: Option<String>,
    pub auth_status: HarnessAuthStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auth_account: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auth_detail: Option<String>,
    pub install_hint: String,
    pub login_mode: String,
    pub profile_dir: String,
    pub default_model: String,
    pub reasoning: Reasoning,
    pub extra_args: Vec<String>,
    pub strict_isolation: bool,
    pub binary_override: Option<String>,
    pub supports_model_listing: bool,
}

/// Стартовая пятёрка поддерживаемых внешних harness'ов (пресеты для онбординга и тестов).
pub fn default_harness_profiles() -> Vec<HarnessProfile> {
    HarnessKind::all()
        .iter()
        .copied()
        .map(|k| HarnessProfile::from_kind(k, k.as_str(), k.default_name()))
        .collect()
}

/// Объединяет сохранённые профили со стартовой пятёркой (оставлено для обратной совместимости/тестов).
pub fn merge_with_default_harnesses(saved: &[HarnessProfile]) -> Vec<HarnessProfile> {
    let mut out = Vec::new();
    for def in default_harness_profiles() {
        if let Some(existing) = saved.iter().find(|p| p.id == def.id) {
            out.push(existing.clone());
        } else {
            out.push(def);
        }
    }
    for custom in saved {
        if !out.iter().any(|p| p.id == custom.id) {
            out.push(custom.clone());
        }
    }
    out
}

// ── Полная изоляция профилей внешних CLI ───────────────────

fn profiles_base_dir_lock() -> &'static Mutex<Option<PathBuf>> {
    static BASE: OnceLock<Mutex<Option<PathBuf>>> = OnceLock::new();
    BASE.get_or_init(|| Mutex::new(None))
}

/// Задаёт корневой каталог изолированных профилей (`<app_config_dir>/harness-profiles`).
/// Вызывается при старте `AppState` в Tauri.
pub fn set_harness_profiles_base_dir(dir: PathBuf) {
    if let Ok(mut guard) = profiles_base_dir_lock().lock() {
        *guard = Some(dir);
    }
}

fn default_profiles_base_dir() -> PathBuf {
    #[cfg(windows)]
    {
        if let Some(app_data) = std::env::var_os("APPDATA") {
            return PathBuf::from(app_data)
                .join("ReTR")
                .join("harness-profiles");
        }
    }
    #[cfg(target_os = "macos")]
    {
        if let Some(home) = user_home_dir() {
            return home
                .join("Library")
                .join("Application Support")
                .join("ReTR")
                .join("harness-profiles");
        }
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        if let Some(xdg) = std::env::var_os("XDG_CONFIG_HOME") {
            return PathBuf::from(xdg).join("ReTR").join("harness-profiles");
        }
        if let Some(home) = user_home_dir() {
            return home.join(".config").join("ReTR").join("harness-profiles");
        }
    }
    std::env::temp_dir().join("retr-harness-profiles")
}

pub fn harness_profiles_base_dir() -> PathBuf {
    if let Ok(guard) = profiles_base_dir_lock().lock() {
        if let Some(ref p) = *guard {
            return p.clone();
        }
    }
    default_profiles_base_dir()
}

pub fn sanitize_profile_id(id: &str) -> String {
    let clean: String = id
        .trim()
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    if clean.is_empty() {
        "default".to_string()
    } else {
        clean
    }
}

/// Возвращает изолированный каталог конкретного профиля харнесса (`<base>/<id>`).
pub fn harness_profile_dir(profile_id: &str) -> PathBuf {
    harness_profiles_base_dir().join(sanitize_profile_id(profile_id))
}

/// Единый путь `.gemini` внутри изолированного профиля Antigravity (`agy`).
pub fn agy_profile_gemini_dir(dir: &Path) -> PathBuf {
    dir.join("home").join(".gemini")
}

/// Имя `appDataDir` внутри `.gemini` (так его принимает `agy acp --app-data-dir`).
pub const AGY_APP_DATA_DIR_NAME: &str = "antigravity-cli";

/// Единый путь `appDataDir` внутри изолированного профиля Antigravity (`agy login`, `agy usage`, `agy models`, `agy acp`).
pub fn agy_profile_app_data_dir(dir: &Path) -> PathBuf {
    agy_profile_gemini_dir(dir).join(AGY_APP_DATA_DIR_NAME)
}

/// Создаёт структуру изолированного профиля для указанного `HarnessKind`.
pub fn ensure_profile_dir(kind: HarnessKind, dir: &Path) -> Result<(), String> {
    std::fs::create_dir_all(dir)
        .map_err(|e| format!("не удалось создать каталог профиля {}: {e}", dir.display()))?;
    match kind {
        HarnessKind::Antigravity => {
            for sub in ["home/.gemini/antigravity-cli", "config", "data"] {
                std::fs::create_dir_all(dir.join(sub))
                    .map_err(|e| format!("не удалось создать каталог профиля agy: {e}"))?;
            }
        }
        HarnessKind::Codex => {
            // Принудительно используем файловое хранилище внутри CODEX_HOME,
            // чтобы Codex не писал токены в общий OS Credential Manager / Keychain.
            let cfg_path = dir.join("config.toml");
            if !cfg_path.exists() {
                let _ = std::fs::write(&cfg_path, "cli_auth_credentials_store = \"file\"\n");
            }
        }
        HarnessKind::Opencode => {
            for sub in [
                "config",
                "data",
                "state",
                "cache",
                "home",
                "appdata",
                "localappdata",
            ] {
                std::fs::create_dir_all(dir.join(sub))
                    .map_err(|e| format!("не удалось создать каталог профиля: {e}"))?;
            }
        }
        HarnessKind::Pi => {
            std::fs::create_dir_all(dir.join("sessions"))
                .map_err(|e| format!("не удалось создать каталог сессий pi: {e}"))?;
        }
        _ => {}
    }
    Ok(())
}

/// Удаляет изолированный каталог профиля при удалении подключения.
pub fn delete_harness_profile_dir(profile_id: &str) -> Result<(), String> {
    let dir = harness_profile_dir(profile_id);
    if dir.exists() {
        std::fs::remove_dir_all(&dir)
            .map_err(|e| format!("не удалось удалить каталог профиля {}: {e}", dir.display()))?;
    }
    clear_live_harness_quota(profile_id);
    Ok(())
}

/// Возвращает пары `(ENV_KEY, VALUE)` для полной герметичной изоляции CLI от системного профиля
/// и от глобального OS Keyring / Credential Manager (поддержка произвольного числа аккаунтов).
pub fn profile_env_vars_for_dir(kind: HarnessKind, dir: &Path) -> Vec<(String, String)> {
    let ds = dir.to_string_lossy().to_string();
    match kind {
        HarnessKind::Codex => vec![("CODEX_HOME".into(), ds)],
        HarnessKind::ClaudeCode => vec![("CLAUDE_CONFIG_DIR".into(), ds)],
        HarnessKind::Antigravity => {
            let home_dir = dir.join("home").to_string_lossy().to_string();
            let app_data_dir = agy_profile_app_data_dir(dir).to_string_lossy().to_string();
            #[cfg_attr(not(windows), allow(unused_mut))]
            let mut vars = vec![
                ("HOME".into(), home_dir.clone()),
                ("GEMINI_HOME".into(), home_dir.clone()),
                ("ANTIGRAVITY_APP_DATA_DIR".into(), app_data_dir),
                ("AGY_ACP_FORCE_FILE_STORAGE".into(), "1".into()),
                ("AGY_CLI_DISABLE_AUTO_UPDATE".into(), "true".into()),
                // Принудительно включает файловое хранилище токенов в `composite_token_storage`
                // вместо глобального Windows Credential Manager / macOS Keychain,
                // чтобы каждый профиль Antigravity в ReTR хранил свой независимый аккаунт.
                ("SSH_CONNECTION".into(), "127.0.0.1 0 127.0.0.1 0".into()),
                (
                    "XDG_CONFIG_HOME".into(),
                    dir.join("config").to_string_lossy().to_string(),
                ),
                (
                    "XDG_DATA_HOME".into(),
                    dir.join("data").to_string_lossy().to_string(),
                ),
            ];
            #[cfg(windows)]
            vars.push(("USERPROFILE".into(), home_dir));
            vars
        }
        HarnessKind::Opencode => vec![
            (
                "HOME".into(),
                dir.join("home").to_string_lossy().into_owned(),
            ),
            (
                "USERPROFILE".into(),
                dir.join("home").to_string_lossy().into_owned(),
            ),
            (
                "APPDATA".into(),
                dir.join("appdata").to_string_lossy().into_owned(),
            ),
            (
                "LOCALAPPDATA".into(),
                dir.join("localappdata").to_string_lossy().into_owned(),
            ),
            ("OPENCODE_DISABLE_PROJECT_CONFIG".into(), "1".into()),
            ("OPENCODE_DISABLE_AUTOUPDATE".into(), "1".into()),
            ("OPENCODE_DISABLE_CLAUDE_CODE".into(), "1".into()),
            (
                "XDG_CONFIG_HOME".into(),
                dir.join("config").to_string_lossy().to_string(),
            ),
            (
                "XDG_DATA_HOME".into(),
                dir.join("data").to_string_lossy().to_string(),
            ),
            (
                "XDG_STATE_HOME".into(),
                dir.join("state").to_string_lossy().to_string(),
            ),
            (
                "XDG_CACHE_HOME".into(),
                dir.join("cache").to_string_lossy().to_string(),
            ),
        ],
        HarnessKind::Pi => vec![
            ("PI_CODING_AGENT_DIR".into(), ds),
            (
                "PI_CODING_AGENT_SESSION_DIR".into(),
                dir.join("sessions").to_string_lossy().to_string(),
            ),
        ],
    }
}

/// Создаёт `Command` для внешнего CLI с полной изоляцией профиля (env + флаги файлового хранилища).
pub fn build_profile_cli_command(
    binary: &Path,
    profile: &HarnessProfile,
    args: &[String],
) -> Command {
    let kind = profile.resolved_kind();
    let dir = harness_profile_dir(&profile.id);
    let _ = ensure_profile_dir(kind, &dir);

    let mut effective_args = Vec::with_capacity(args.len() + 4);
    match kind {
        HarnessKind::Codex => {
            if !args
                .iter()
                .any(|a| a.contains("cli_auth_credentials_store"))
            {
                effective_args.push("-c".to_string());
                effective_args.push("cli_auth_credentials_store=\"file\"".to_string());
            }
            if profile.strict_isolation {
                // Плагины и коннекторы ChatGPT для перевода не нужны. Кроме того, при старте Codex
                // синхронизирует плагины через `git`, и этот процесс остаётся висеть после выхода CLI.
                // Песочница `read-only` запрещает только запись: командной строкой и просмотром
                // картинок модель могла бы читать чужие файлы, поэтому убираем и их.
                for feature in [
                    "plugins",
                    "remote_plugin",
                    "apps",
                    "shell_tool",
                    "unified_exec",
                    "view_image",
                ] {
                    effective_args.push("-c".to_string());
                    effective_args.push(format!("features.{feature}=false"));
                }
                effective_args.push("-c".to_string());
                effective_args.push("web_search=\"disabled\"".to_string());
            }
            effective_args.extend(args.iter().cloned());
        }
        HarnessKind::Opencode => {
            // `serve` сам и есть отдельный сервер. Остальные команды без `--standalone` пошли бы
            // в общий фоновый сервер пользователя.
            if args.first().map(String::as_str) != Some("serve") {
                effective_args.push("--standalone".to_string());
            }
            effective_args.extend(args.iter().cloned());
        }
        HarnessKind::Pi => {
            if !args.iter().any(|a| a == "--agent-dir") {
                effective_args.push("--agent-dir".to_string());
                effective_args.push(dir.to_string_lossy().to_string());
            }
            effective_args.extend(args.iter().cloned());
        }
        _ => {
            effective_args.extend(args.iter().cloned());
        }
    }

    let mut cmd = build_cli_command(binary, &effective_args);
    for key in stripped_env_keys(kind) {
        cmd.env_remove(key);
    }
    if kind == HarnessKind::Opencode {
        cmd.current_dir(&dir);
    }
    for (k, v) in profile_env_vars_for_dir(kind, &dir) {
        cmd.env(k, v);
    }
    cmd
}

/// Переменные окружения хоста, которые убираются для герметичной изоляции профилей: внешние конфиги
/// OpenCode и ключи провайдеров. Иначе CLI тратил бы системный ключ вместо аккаунта из профиля ReTR.
pub const STRIPPED_ENV_KEYS: &[&str] = &[
    "OPENCODE_CONFIG",
    "OPENCODE_CONFIG_DIR",
    "OPENCODE_CONFIG_CONTENT",
    "OPENCODE_AUTH_CONTENT",
    "OPENCODE_SERVER_URL",
    "OPENCODE_SERVER_PASSWORD",
    "OPENCODE_PASSWORD",
    "OPENCODE_DATABASE",
    "OPENCODE_TEST_HOME",
    "OPENCODE_API_KEY",
    "OPENAI_API_KEY",
    "ANTHROPIC_API_KEY",
    "GEMINI_API_KEY",
    "GOOGLE_GENERATIVE_AI_API_KEY",
    "OPENROUTER_API_KEY",
    "DEEPSEEK_API_KEY",
    "XAI_API_KEY",
    "MISTRAL_API_KEY",
    "GROQ_API_KEY",
    "TOGETHER_API_KEY",
    "FIREWORKS_API_KEY",
    "CEREBRAS_API_KEY",
    "COHERE_API_KEY",
    "PERPLEXITY_API_KEY",
    "AZURE_OPENAI_API_KEY",
    "AWS_ACCESS_KEY_ID",
    "AWS_SECRET_ACCESS_KEY",
    "AWS_SESSION_TOKEN",
    "AWS_BEARER_TOKEN_BEDROCK",
    "VERTEX_API_KEY",
    "GITHUB_TOKEN",
    "GH_TOKEN",
    "COPILOT_GITHUB_TOKEN",
    // Claude Code, Codex, Antigravity
    "ANTHROPIC_AUTH_TOKEN",
    "ANTHROPIC_OAUTH_TOKEN",
    "ANTHROPIC_IDENTITY_TOKEN_FILE",
    "CLAUDE_CODE_OAUTH_TOKEN",
    "CODEX_API_KEY",
    "CODEX_ACCESS_TOKEN",
    "GOOGLE_API_KEY",
    // Остальные провайдеры pi
    "AI_GATEWAY_API_KEY",
    "ANT_LING_API_KEY",
    "AWS_WEB_IDENTITY_TOKEN_FILE",
    "BASETEN_API_KEY",
    "CLOUDFLARE_API_KEY",
    "GOOGLE_APPLICATION_CREDENTIALS",
    "HF_TOKEN",
    "KIMI_API_KEY",
    "META_API_KEY",
    "MINIMAX_API_KEY",
    "MINIMAX_CN_API_KEY",
    "MOONSHOT_API_KEY",
    "NVIDIA_API_KEY",
    "QWEN_TOKEN_PLAN_INDIVIDUAL_API_KEY",
    "QWEN_TOKEN_PLAN_INDIVIDUAL_CN_API_KEY",
    "QWEN_TOKEN_PLAN_TEAM_API_KEY",
    "QWEN_TOKEN_PLAN_TEAM_CN_API_KEY",
    "RADIUS_API_KEY",
    "TYPESAFE_API_KEY",
    "XIAOMI_API_KEY",
    "XIAOMI_TOKEN_PLAN_AMS_API_KEY",
    "XIAOMI_TOKEN_PLAN_CN_API_KEY",
    "XIAOMI_TOKEN_PLAN_SGP_API_KEY",
    "ZAI_API_KEY",
    "ZAI_CODING_CN_API_KEY",
];

/// Из-за этих переменных OpenCode и pi показывают платные модели Google Vertex без всякого входа.
/// Antigravity они могут быть нужны для рабочего аккаунта Google.
const VERTEX_ENV_KEYS: &[&str] = &[
    "GOOGLE_CLOUD_PROJECT",
    "GOOGLE_VERTEX_PROJECT",
    "GCP_PROJECT",
    "GCLOUD_PROJECT",
];

fn stripped_env_keys(kind: HarnessKind) -> impl Iterator<Item = &'static str> {
    let vertex = if kind == HarnessKind::Antigravity {
        &[]
    } else {
        VERTEX_ENV_KEYS
    };
    STRIPPED_ENV_KEYS.iter().chain(vertex).copied()
}

pub fn default_binary_name(profile: &HarnessProfile) -> &str {
    profile.resolved_kind().default_binary()
}

pub fn supports_live_model_listing(_profile: &HarnessProfile) -> bool {
    true
}

/// Ищет исполняемый файл harness'а (учитывая `binary_override` и Windows `.exe` / `.cmd` / `.bat`).
pub fn resolve_harness_binary(profile: &HarnessProfile) -> Option<PathBuf> {
    if let Some(ref custom) = profile.binary_override {
        let trimmed = custom.trim();
        if !trimmed.is_empty() {
            let p = PathBuf::from(trimmed);
            if p.is_file() {
                return Some(p);
            }
            if let Some(found) = find_in_path(trimmed) {
                return Some(found);
            }
        }
    }
    find_in_path(default_binary_name(profile))
}

fn find_in_path(name: &str) -> Option<PathBuf> {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return None;
    }
    let path_var = std::env::var_os("PATH")?;
    #[cfg_attr(not(windows), allow(unused_mut))]
    let mut dirs: Vec<PathBuf> = std::env::split_paths(&path_var).collect();

    // На Windows часто ставят `claude.exe` в `%USERPROFILE%\.local\bin`, который может отсутствовать в PATH GUI-процесса.
    #[cfg(windows)]
    if let Some(home) = std::env::var_os("USERPROFILE") {
        let local_bin = PathBuf::from(home).join(".local").join("bin");
        if local_bin.is_dir() && !dirs.iter().any(|d| d == &local_bin) {
            dirs.push(local_bin);
        }
    }

    #[cfg(windows)]
    {
        let has_ext = Path::new(trimmed).extension().is_some();
        let exts = ["exe", "cmd", "bat"];
        for dir in dirs {
            if has_ext {
                let direct = dir.join(trimmed);
                if direct.is_file() {
                    return Some(direct);
                }
            }
            // На Windows ВСЕГДА предпочитаем `.exe` / `.cmd` / `.bat` файлу без расширения:
            // npm кладёт рядом POSIX bash-скрипт `bin/pi` (без расширения), который CreateProcessW
            // не может запустить (`os error 193`), и рядом `bin/pi.cmd`.
            for ext in exts {
                let with_ext = dir.join(format!("{trimmed}.{ext}"));
                if with_ext.is_file() {
                    return Some(with_ext);
                }
            }
        }
        None
    }

    #[cfg(not(windows))]
    {
        for dir in dirs {
            let direct = dir.join(trimmed);
            if direct.is_file() {
                return Some(direct);
            }
        }
        None
    }
}

/// Разворачивает стандартный npm `.cmd`-шим на Windows (например `pi.cmd`) напрямую в `(node.exe, cli.js)`,
/// чтобы запускать CLI напрямую через `CreateProcessW` без `cmd.exe /C` (который ломает многострочный
/// `--system-prompt` и спецсимволы `& | > < ^ %`).
#[cfg(windows)]
fn resolve_npm_cmd_shim(cmd_path: &Path) -> Option<(PathBuf, PathBuf)> {
    let content = std::fs::read_to_string(cmd_path).ok()?;
    let rel_js = extract_npm_shim_js_rel(&content)?;
    let dp0 = cmd_path.parent()?;
    let js_path = dp0.join(rel_js);
    if !js_path.is_file() {
        return None;
    }
    let candidates = [
        dp0.join("node.exe"),
        dp0.parent().map(|p| p.join("node.exe")).unwrap_or_default(),
    ];
    let node_bin = candidates
        .into_iter()
        .find(|p| p.is_file())
        .or_else(|| find_in_path("node"))?;
    Some((node_bin, js_path))
}

#[cfg_attr(not(windows), allow(dead_code))]
fn extract_npm_shim_js_rel(content: &str) -> Option<String> {
    for marker in ["%dp0%\\", "%~dp0\\", "%dp0%/", "%~dp0/"] {
        let mut rest = content;
        while let Some(pos) = rest.find(marker) {
            let after = &rest[pos + marker.len()..];
            let end = after
                .find(|c: char| c == '"' || c == '\'' || c.is_whitespace())
                .unwrap_or(after.len());
            let rel = &after[..end];
            let lower = rel.to_ascii_lowercase();
            if lower.ends_with(".js") || lower.ends_with(".mjs") || lower.ends_with(".cjs") {
                return Some(rel.replace('/', "\\"));
            }
            rest = &after[end..];
        }
    }
    None
}

/// Создаёт `tokio::process::Command` с корректным запуском `.cmd`/`.bat` на Windows и без всплывающего окна консоли.
pub fn build_cli_command(binary: &Path, args: &[String]) -> Command {
    #[cfg(windows)]
    let mut cmd = {
        let ext = binary
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        if ext == "cmd" || ext == "bat" {
            if let Some((node_bin, js_path)) = resolve_npm_cmd_shim(binary) {
                let mut c = Command::new(node_bin);
                c.arg(js_path);
                c.args(args);
                c
            } else {
                let mut c = Command::new("cmd.exe");
                c.arg("/C").arg(binary);
                c.args(args);
                c
            }
        } else {
            let mut c = Command::new(binary);
            c.args(args);
            c
        }
    };

    #[cfg(not(windows))]
    let mut cmd = {
        let mut c = Command::new(binary);
        c.args(args);
        c
    };

    #[cfg(windows)]
    {
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }

    cmd.stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    cmd
}

fn strip_ansi(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut chars = input.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\x1b' {
            if chars.peek() == Some(&'[') {
                chars.next();
                for ch in chars.by_ref() {
                    if ('@'..='~').contains(&ch) {
                        break;
                    }
                }
            }
            continue;
        }
        out.push(c);
    }
    out
}

/// Извлекает чистый номер версии (`2.3.2`, `0.174.0`, `1.8.0`) из вывода `<cli> --version`.
fn extract_version_token(raw: &str) -> Option<String> {
    let clean = strip_ansi(raw);
    for line in clean.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('[') {
            continue;
        }
        for tok in trimmed.split_whitespace() {
            let stripped = tok
                .trim_matches(|c: char| matches!(c, '(' | ')' | ',' | ';' | ':' | '[' | ']'))
                .trim_start_matches(['v', 'V']);
            if stripped.contains('.')
                && stripped.chars().next().is_some_and(|c| c.is_ascii_digit())
                && stripped
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '+'))
            {
                return Some(stripped.to_string());
            }
        }
    }
    None
}

/// Сканирует 5 поддерживаемых CLI в PATH (для Onboarding Wizard и кнопки «+ Добавить»).
pub async fn scan_harness_presets() -> Vec<HarnessPresetInfo> {
    let mut set = tokio::task::JoinSet::new();
    for (idx, &kind) in HarnessKind::all().iter().enumerate() {
        set.spawn(async move {
            let bin = find_in_path(kind.default_binary());
            let version = match &bin {
                Some(path) => probe_cli_version(path).await,
                None => None,
            };
            (
                idx,
                HarnessPresetInfo {
                    kind,
                    driver_kind: kind.default_driver_kind(),
                    default_name: kind.default_name().to_string(),
                    default_binary: kind.default_binary().to_string(),
                    install_hint: kind.install_hint().to_string(),
                    login_mode: kind.login_mode().to_string(),
                    installed: bin.is_some(),
                    binary_path: bin.map(|p| p.to_string_lossy().to_string()),
                    version,
                },
            )
        });
    }
    let mut collected = Vec::new();
    while let Some(Ok(item)) = set.join_next().await {
        collected.push(item);
    }
    collected.sort_by_key(|(idx, _)| *idx);
    collected.into_iter().map(|(_, info)| info).collect()
}

/// Детект одного конкретного экземпляра harness'а (быстро используется при добавлении/редактировании).
pub async fn detect_single_harness(
    profile: HarnessProfile,
    probe_auth: bool,
) -> HarnessDetectedInfo {
    let kind = profile.resolved_kind();
    let bin = resolve_harness_binary(&profile);
    let version = match &bin {
        Some(path) => probe_cli_version(path).await,
        None => None,
    };
    let auth = if bin.is_none() {
        HarnessAuthInfo {
            status: HarnessAuthStatus::NotInstalled,
            account: None,
            detail: Some(kind.install_hint().to_string()),
        }
    } else if probe_auth {
        check_harness_auth(&profile).await
    } else {
        HarnessAuthInfo {
            status: HarnessAuthStatus::Unauthenticated,
            account: None,
            detail: Some("Изолированный профиль — нажмите «Войти»".into()),
        }
    };
    let profile_dir = harness_profile_dir(&profile.id);
    HarnessDetectedInfo {
        id: profile.id.clone(),
        name: profile.name.clone(),
        kind,
        driver_kind: profile.driver_kind,
        installed: bin.is_some(),
        binary_path: bin.map(|p| p.to_string_lossy().to_string()),
        version_warning: version.as_deref().and_then(|v| kind.version_warning(v)),
        version,
        auth_status: auth.status,
        auth_account: auth.account,
        auth_detail: auth.detail,
        install_hint: kind.install_hint().to_string(),
        login_mode: kind.login_mode().to_string(),
        profile_dir: profile_dir.to_string_lossy().to_string(),
        default_model: profile.default_model.clone(),
        reasoning: profile.reasoning,
        extra_args: profile.extra_args.clone(),
        strict_isolation: profile.strict_isolation,
        binary_override: profile.binary_override.clone(),
        supports_model_listing: supports_live_model_listing(&profile),
    }
}

/// Детект и проверка статуса ТОЛЬКО сохранённых пользователем экземпляров harness'ов
/// (без принудительного подмешивания отсутствующих пресетов).
pub async fn detect_harnesses(saved: &[HarnessProfile]) -> Vec<HarnessDetectedInfo> {
    let profiles: Vec<HarnessProfile> = saved.to_vec();
    let mut set = tokio::task::JoinSet::new();

    for (idx, profile) in profiles.into_iter().enumerate() {
        set.spawn(async move { (idx, detect_single_harness(profile, true).await) });
    }

    let mut collected = Vec::new();
    while let Some(Ok(item)) = set.join_next().await {
        collected.push(item);
    }
    collected.sort_by_key(|(idx, _)| *idx);
    collected.into_iter().map(|(_, info)| info).collect()
}

async fn probe_cli_version(binary: &Path) -> Option<String> {
    let mut cmd = build_cli_command(binary, &["--version".to_string()]);
    cmd.stdin(Stdio::null());
    let output = tokio::time::timeout(Duration::from_secs(4), cmd.output())
        .await
        .ok()?
        .ok()?;
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    extract_version_token(&stdout)
        .or_else(|| extract_version_token(&stderr))
        .or_else(|| {
            let clean = strip_ansi(&stdout);
            clean
                .lines()
                .map(str::trim)
                .find(|l| !l.is_empty() && !l.starts_with('['))
                .map(|l| l.chars().take(48).collect())
        })
}

#[cfg(not(windows))]
fn user_home_dir() -> Option<PathBuf> {
    std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .map(PathBuf::from)
}

fn push_unique_model(out: &mut Vec<HarnessModelInfo>, item: HarnessModelInfo) {
    let trimmed = item.id.trim();
    if !trimmed.is_empty() && !out.iter().any(|x| x.id == trimmed) {
        out.push(item);
    }
}

fn parse_compact_token_count(raw: &str) -> Option<i64> {
    let s = raw.trim().to_ascii_uppercase();
    if s.is_empty() {
        return None;
    }
    if let Some(num) = s.strip_suffix('M') {
        let v: f64 = num.trim().parse().ok()?;
        return Some((v * 1_000_000.0).round() as i64);
    }
    if let Some(num) = s.strip_suffix('K') {
        let v: f64 = num.trim().parse().ok()?;
        return Some((v * 1_000.0).round() as i64);
    }
    s.parse::<i64>().ok()
}

fn is_claude_short_alias(id: &str) -> bool {
    matches!(
        id.trim().to_ascii_lowercase().as_str(),
        "opus" | "sonnet" | "haiku" | "fable" | "default" | "best"
    )
}

/// Модели из ответов `model/list` (`result.data[]` всех страниц).
fn parse_codex_model_list(
    arr: &[Value],
    cached_limits: &HashMap<String, i64>,
) -> Option<Vec<HarnessModelInfo>> {
    let mut out = Vec::new();
    let mut default_id: Option<String> = None;

    for m in arr {
        if m.get("hidden").and_then(|b| b.as_bool()).unwrap_or(false) {
            continue;
        }
        let Some(id) = m
            .get("id")
            .or_else(|| m.get("model"))
            .and_then(|s| s.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
        else {
            continue;
        };
        if m.get("isDefault")
            .and_then(|b| b.as_bool())
            .unwrap_or(false)
        {
            default_id = Some(id.to_string());
        }
        let display_name = m
            .get("displayName")
            .or_else(|| m.get("display_name"))
            .and_then(|s| s.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToString::to_string);
        let context_limit = m
            .get("contextWindow")
            .or_else(|| m.get("context_window"))
            .and_then(|n| n.as_i64())
            .filter(|&n| n > 0)
            .or_else(|| cached_limits.get(id).copied())
            .or_else(|| heuristic_context_limit(id));
        let default_reasoning = m
            .get("defaultReasoningEffort")
            .or_else(|| m.get("default_reasoning_level"))
            .and_then(|s| s.as_str())
            .and_then(Reasoning::parse_strict)
            .filter(|r| *r != Reasoning::Auto);

        let mut reasoning_levels = Vec::new();
        if let Some(effs) = m
            .get("supportedReasoningEfforts")
            .or_else(|| m.get("supported_reasoning_levels"))
            .and_then(|a| a.as_array())
        {
            for lvl in effs {
                let eff = lvl
                    .get("reasoningEffort")
                    .or_else(|| lvl.get("effort"))
                    .and_then(|s| s.as_str())
                    .or_else(|| lvl.as_str());
                if let Some(val) = eff
                    .and_then(Reasoning::parse_strict)
                    .filter(|r| *r != Reasoning::Auto)
                {
                    let desc = lvl
                        .get("description")
                        .and_then(|s| s.as_str())
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(ToString::to_string);
                    if !reasoning_levels
                        .iter()
                        .any(|o: &HarnessReasoningOption| o.value == val)
                    {
                        reasoning_levels.push(HarnessReasoningOption {
                            value: val,
                            description: desc,
                            model_id_override: None,
                        });
                    }
                }
            }
        }

        let supports_reasoning = if reasoning_levels.is_empty() {
            None
        } else {
            Some(true)
        };

        push_unique_model(
            &mut out,
            HarnessModelInfo {
                id: id.to_string(),
                display_name,
                context_limit,
                disabled: false,
                badge: None,
                supports_reasoning,
                reasoning_levels,
                default_reasoning,
            },
        );
    }

    if let Some(def) = default_id {
        if let Some(pos) = out.iter().position(|m| m.id == def) {
            if pos > 0 {
                let item = out.remove(pos);
                out.insert(0, item);
            }
        }
    }

    if out.is_empty() {
        None
    } else {
        Some(out)
    }
}

/// `codex app-server`: на время хода или нескольких служебных запросов, строго в `CODEX_HOME` профиля.
struct CodexAppServer {
    child: Child,
    stdin: ChildStdin,
    lines: Lines<BufReader<ChildStdout>>,
    next_id: i64,
    /// События, которые пришли, пока ждали ответа на запрос.
    backlog: VecDeque<Value>,
    /// Процесс закрыл вывод.
    closed: bool,
}

impl CodexAppServer {
    fn spawn(mut cmd: Command) -> std::io::Result<Self> {
        let mut child = cmd.spawn()?;
        let no_pipe = || std::io::Error::from(std::io::ErrorKind::BrokenPipe);
        let stdin = child.stdin.take().ok_or_else(no_pipe)?;
        let stdout = child.stdout.take().ok_or_else(no_pipe)?;
        Ok(Self {
            child,
            stdin,
            lines: BufReader::new(stdout).lines(),
            next_id: 1,
            backlog: VecDeque::new(),
            closed: false,
        })
    }

    async fn start(bin: &Path, profile: &HarnessProfile) -> Option<Self> {
        let cmd = build_profile_cli_command(bin, profile, &["app-server".to_string()]);
        let mut server = Self::spawn(cmd).ok()?;
        server.hello().await?;
        Some(server)
    }

    async fn hello(&mut self) -> Option<()> {
        let client =
            json!({ "clientInfo": { "name": "retr", "version": env!("CARGO_PKG_VERSION") } });
        self.request("initialize", client).await?;
        self.send(json!({ "jsonrpc": "2.0", "method": "initialized" }))
            .await
    }

    async fn send(&mut self, msg: Value) -> Option<()> {
        self.stdin
            .write_all(format!("{msg}\n").as_bytes())
            .await
            .ok()?;
        self.stdin.flush().await.ok()
    }

    /// Следующее сообщение сервера. Ожидание можно прервать без потерь.
    async fn read(&mut self) -> Option<Value> {
        loop {
            let Ok(Some(line)) = self.lines.next_line().await else {
                self.closed = true;
                return None;
            };
            if let Ok(msg) = serde_json::from_str(&line) {
                return Some(msg);
            }
        }
    }

    /// Ответ целиком, вместе с `error`, если сервер отказал.
    async fn request(&mut self, method: &str, params: Value) -> Option<Value> {
        let id = self.next_id;
        self.next_id += 1;
        self.send(json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }))
            .await?;
        loop {
            let msg = self.read().await?;
            if msg["method"].is_null() {
                if msg["id"] == id {
                    return Some(msg);
                }
            } else {
                self.backlog.push_back(msg);
            }
        }
    }

    /// Отказывает серверу в его просьбе: ReTR не выдаёт разрешений и не отвечает на вопросы.
    async fn refuse(&mut self, msg: &Value) {
        let error = json!({ "code": -32601, "message": "not available in ReTR" });
        self.send(json!({ "jsonrpc": "2.0", "id": msg["id"], "error": error }))
            .await;
    }

    async fn stop(mut self) {
        let _ = self.child.kill().await;
    }
}

/// Живой каталог моделей Codex (`model/list`), все страницы. Заодно обновляется `models_cache.json`.
async fn fetch_codex_models_live(
    bin: &Path,
    profile: &HarnessProfile,
) -> Option<Vec<HarnessModelInfo>> {
    let models = tokio::time::timeout(Duration::from_secs(15), async {
        let mut server = CodexAppServer::start(bin, profile).await?;
        let mut models: Vec<Value> = Vec::new();
        let mut cursor = Value::Null;
        loop {
            let params = if cursor.is_null() {
                json!({})
            } else {
                json!({ "cursor": cursor })
            };
            let reply = server.request("model/list", params).await?;
            let page = reply["result"]["data"].as_array()?;
            models.extend(page.iter().cloned());
            let next = reply["result"]["nextCursor"].clone();
            if next.is_null() || next == cursor {
                break;
            }
            cursor = next;
        }
        server.stop().await;
        Some(models)
    })
    .await
    .ok()??;

    // `codex app-server` попутно обновляет `models_cache.json` — подтягиваем оттуда точные `context_window`.
    let dir = harness_profile_dir(&profile.id);
    let cached_limits: HashMap<String, i64> = read_codex_models_from_dir(&dir)
        .into_iter()
        .filter_map(|m| m.context_limit.map(|lim| (m.id, lim)))
        .collect();
    parse_codex_model_list(&models, &cached_limits)
}

/// Читает каталог моделей Codex строго из изолированного профиля ReTR (`<profile_dir>/models_cache.json`).
/// Если профиль новый и кэш ещё не создан, возвращает аккуратный стартовый список моделей Codex.
fn read_codex_models_for_profile(profile: &HarnessProfile) -> Vec<HarnessModelInfo> {
    let dir = harness_profile_dir(&profile.id);
    let models = read_codex_models_from_dir(&dir);
    if !models.is_empty() {
        return models;
    }
    vec![
        HarnessModelInfo {
            id: "gpt-5.3-codex".into(),
            display_name: Some("GPT-5.3 Codex".into()),
            context_limit: Some(272_000),
            disabled: false,
            badge: None,
            supports_reasoning: Some(true),
            reasoning_levels: vec![
                HarnessReasoningOption {
                    value: Reasoning::Low,
                    description: None,
                    model_id_override: None,
                },
                HarnessReasoningOption {
                    value: Reasoning::Medium,
                    description: None,
                    model_id_override: None,
                },
                HarnessReasoningOption {
                    value: Reasoning::High,
                    description: None,
                    model_id_override: None,
                },
                HarnessReasoningOption {
                    value: Reasoning::Xhigh,
                    description: None,
                    model_id_override: None,
                },
            ],
            default_reasoning: Some(Reasoning::Medium),
        },
        HarnessModelInfo {
            id: "gpt-5.2-codex".into(),
            display_name: Some("GPT-5.2 Codex".into()),
            context_limit: Some(272_000),
            disabled: false,
            badge: None,
            supports_reasoning: Some(true),
            reasoning_levels: vec![
                HarnessReasoningOption {
                    value: Reasoning::Low,
                    description: None,
                    model_id_override: None,
                },
                HarnessReasoningOption {
                    value: Reasoning::Medium,
                    description: None,
                    model_id_override: None,
                },
                HarnessReasoningOption {
                    value: Reasoning::High,
                    description: None,
                    model_id_override: None,
                },
            ],
            default_reasoning: Some(Reasoning::Medium),
        },
    ]
}

fn read_codex_models_from_dir(dir: &Path) -> Vec<HarnessModelInfo> {
    let mut preferred_model: Option<String> = None;

    if let Ok(toml_text) = std::fs::read_to_string(dir.join("config.toml")) {
        for line in toml_text.lines() {
            let trimmed = line.trim();
            if trimmed.starts_with('[') {
                break;
            }
            if let Some(rest) = trimmed.strip_prefix("model") {
                let rest = rest.trim_start();
                if let Some(val) = rest.strip_prefix('=') {
                    let val = val
                        .split('#')
                        .next()
                        .unwrap_or("")
                        .trim()
                        .trim_matches('"')
                        .trim_matches('\'');
                    if !val.is_empty() {
                        preferred_model = Some(val.to_string());
                    }
                }
            }
        }
    }

    let mut out: Vec<HarnessModelInfo> = Vec::new();
    if let Ok(raw) = std::fs::read_to_string(dir.join("models_cache.json")) {
        if let Ok(v) = serde_json::from_str::<serde_json::Value>(&raw) {
            if let Some(models) = v.get("models").and_then(|m| m.as_array()) {
                for m in models {
                    let visibility = m
                        .get("visibility")
                        .and_then(|s| s.as_str())
                        .unwrap_or("list");
                    if visibility == "hide" {
                        continue;
                    }
                    let Some(slug) = m
                        .get("slug")
                        .and_then(|s| s.as_str())
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                    else {
                        continue;
                    };
                    let display_name = m
                        .get("display_name")
                        .and_then(|s| s.as_str())
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(ToString::to_string);
                    let context_limit = m.get("context_window").and_then(|n| n.as_i64());
                    let default_reasoning = m
                        .get("default_reasoning_level")
                        .and_then(|s| s.as_str())
                        .and_then(Reasoning::parse_strict)
                        .filter(|r| *r != Reasoning::Auto);

                    let mut reasoning_levels = Vec::new();
                    if let Some(arr) = m
                        .get("supported_reasoning_levels")
                        .and_then(|a| a.as_array())
                    {
                        for lvl in arr {
                            let eff = lvl
                                .get("effort")
                                .and_then(|s| s.as_str())
                                .or_else(|| lvl.as_str());
                            if let Some(val) = eff
                                .and_then(Reasoning::parse_strict)
                                .filter(|r| *r != Reasoning::Auto)
                            {
                                let desc = lvl
                                    .get("description")
                                    .and_then(|s| s.as_str())
                                    .map(str::trim)
                                    .filter(|s| !s.is_empty())
                                    .map(ToString::to_string);
                                if !reasoning_levels
                                    .iter()
                                    .any(|o: &HarnessReasoningOption| o.value == val)
                                {
                                    reasoning_levels.push(HarnessReasoningOption {
                                        value: val,
                                        description: desc,
                                        model_id_override: None,
                                    });
                                }
                            }
                        }
                    }

                    let supports_reasoning = if reasoning_levels.is_empty() {
                        None
                    } else {
                        Some(true)
                    };

                    push_unique_model(
                        &mut out,
                        HarnessModelInfo {
                            id: slug.to_string(),
                            display_name,
                            context_limit,
                            disabled: false,
                            badge: None,
                            supports_reasoning,
                            reasoning_levels,
                            default_reasoning,
                        },
                    );
                }
            }
        }
    }

    if let Some(pref) = preferred_model {
        if let Some(pos) = out.iter().position(|m| m.id == pref) {
            if pos > 0 {
                let item = out.remove(pos);
                out.insert(0, item);
            }
        } else {
            out.insert(0, HarnessModelInfo::simple(pref));
        }
    }

    out
}

/// Читает каталог моделей Claude Code строго из изолированного профиля ReTR (`<profile_dir>/cache/model-catalog`).
/// Если профиль новый и кэша ещё нет, возвращает короткие алиасы.
fn read_claude_models_for_profile(profile: &HarnessProfile) -> Vec<HarnessModelInfo> {
    read_claude_models_from_dir(&harness_profile_dir(&profile.id))
}

/// Модели из ответа `claude` на управляющий запрос `initialize` (`models[]`).
fn parse_claude_initialize_models(reply: &Value) -> Option<Vec<HarnessModelInfo>> {
    let rows = reply["models"].as_array()?;
    let text = |m: &serde_json::Value, key: &str| {
        m.get(key)
            .and_then(|s| s.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToString::to_string)
    };
    // Строка `default` повторяет одну из моделей; берём её последней, чтобы название было от самой модели.
    let (defaults, named): (Vec<_>, Vec<_>) = rows
        .iter()
        .partition(|m| m.get("value").and_then(|s| s.as_str()) == Some("default"));
    let mut out = Vec::new();
    for (m, is_default) in named
        .into_iter()
        .map(|m| (m, false))
        .chain(defaults.into_iter().map(|m| (m, true)))
    {
        // Полный ID вместо алиаса: по нему видно версию и определяется контекст.
        let resolved = text(m, "resolvedModel");
        let Some(id) = resolved.or_else(|| text(m, "value").filter(|_| !is_default)) else {
            continue;
        };
        // «Opus» + «Opus 5.6 · For complex work…» → «Opus 5.6».
        let display_name = if is_default {
            None
        } else {
            let short = text(m, "displayName");
            let versioned = text(m, "description")
                .and_then(|d| d.split(" · ").next().map(|s| s.trim().to_string()));
            match (short, versioned) {
                (Some(s), Some(v)) if v.starts_with(&s) => Some(v),
                (s, _) => s,
            }
        };
        let mut reasoning_levels: Vec<HarnessReasoningOption> = Vec::new();
        for value in m
            .get("supportedEffortLevels")
            .and_then(|a| a.as_array())
            .into_iter()
            .flatten()
            .filter_map(|e| e.as_str().and_then(Reasoning::parse_strict))
            .filter(|r| *r != Reasoning::Auto)
        {
            if !reasoning_levels.iter().any(|o| o.value == value) {
                reasoning_levels.push(HarnessReasoningOption {
                    value,
                    description: None,
                    model_id_override: None,
                });
            }
        }
        push_unique_model(
            &mut out,
            HarnessModelInfo {
                context_limit: heuristic_context_limit(&id),
                display_name,
                disabled: false,
                badge: None,
                supports_reasoning: m.get("supportsEffort").and_then(|b| b.as_bool()),
                reasoning_levels,
                default_reasoning: None,
                id,
            },
        );
    }
    (!out.is_empty()).then_some(out)
}

/// Отправляет `claude` управляющий запрос и возвращает ответ на него. Сообщения модели при этом
/// нет, поэтому лимиты не тратятся.
async fn claude_control(bin: &Path, profile: &HarnessProfile, request: Value) -> Option<Value> {
    let args = [
        "-p",
        "--input-format",
        "stream-json",
        "--output-format",
        "stream-json",
        "--verbose",
        "--strict-mcp-config",
        "--no-session-persistence",
    ]
    .map(ToString::to_string);
    let mut cmd = build_profile_cli_command(bin, profile, &args);
    cmd.current_dir(harness_profile_dir(&profile.id));
    let mut child = cmd.spawn().ok()?;
    let mut stdin = child.stdin.take()?;
    let stdout = child.stdout.take()?;
    let answer = async {
        let mut lines = BufReader::new(stdout).lines();
        // Остальные запросы CLI принимает только после `initialize`.
        let initialize = json!({ "subtype": "initialize" });
        let mut steps = vec![initialize.clone()];
        if request != initialize {
            steps.push(request);
        }
        let mut reply = None;
        for (n, step) in steps.into_iter().enumerate() {
            let id = format!("retr-{n}");
            let msg = json!({ "type": "control_request", "request_id": id, "request": step });
            stdin.write_all(format!("{msg}\n").as_bytes()).await.ok()?;
            stdin.flush().await.ok()?;
            reply = loop {
                let line = lines.next_line().await.ok()??;
                let Ok(v) = serde_json::from_str::<Value>(&line) else {
                    continue;
                };
                if v["type"] == "control_response" && v["response"]["request_id"] == id.as_str() {
                    let ok = v["response"]["subtype"] == "success";
                    break Some(ok.then(|| v["response"]["response"].clone())?);
                }
            };
        }
        reply
    };
    let reply = tokio::time::timeout(Duration::from_secs(10), answer)
        .await
        .ok()
        .flatten();
    let _ = child.kill().await;
    reply
}

/// Объединяет живой список с кэшем каталога: кэш подробнее (точный контекст, старые модели),
/// живой список свежее. Алиасы из запасного списка при живом ответе не нужны.
fn merge_claude_models(
    live: Vec<HarnessModelInfo>,
    cached: Vec<HarnessModelInfo>,
) -> Vec<HarnessModelInfo> {
    let mut out: Vec<HarnessModelInfo> = live
        .into_iter()
        .map(|m| cached.iter().find(|c| c.id == m.id).cloned().unwrap_or(m))
        .collect();
    for m in cached {
        if !is_claude_short_alias(&m.id) {
            push_unique_model(&mut out, m);
        }
    }
    out
}

fn read_claude_models_from_dir(dir: &Path) -> Vec<HarnessModelInfo> {
    let mut preferred_model: Option<String> = None;
    let mut enabled_main: Vec<HarnessModelInfo> = Vec::new();
    let mut enabled_other: Vec<HarnessModelInfo> = Vec::new();
    let mut disabled_main: Vec<HarnessModelInfo> = Vec::new();
    let mut disabled_other: Vec<HarnessModelInfo> = Vec::new();
    let mut had_catalog = false;

    // 1. Официальный кэш каталога моделей Claude Code (`cache/model-catalog/*-cc.json`)
    let catalog_dir = dir.join("cache").join("model-catalog");
    if let Ok(entries) = std::fs::read_dir(&catalog_dir) {
        let mut files: Vec<(std::time::SystemTime, PathBuf)> = entries
            .flatten()
            .filter_map(|e| {
                let p = e.path();
                let name = p.file_name()?.to_str()?;
                if !name.ends_with(".json") || name.ends_with(".badges.json") {
                    return None;
                }
                let mtime = e
                    .metadata()
                    .and_then(|m| m.modified())
                    .unwrap_or(std::time::UNIX_EPOCH);
                Some((mtime, p))
            })
            .collect();
        files.sort_by_key(|a| std::cmp::Reverse(a.0));

        if let Some((_, newest)) = files.first() {
            if let Ok(raw) = std::fs::read_to_string(newest) {
                if let Ok(v) = serde_json::from_str::<serde_json::Value>(&raw) {
                    if let Some(cur) = v
                        .pointer("/catalog/state/model")
                        .and_then(|s| s.as_str())
                        .map(str::trim)
                        .filter(|s| !s.is_empty() && !is_claude_short_alias(s))
                    {
                        preferred_model = Some(cur.to_string());
                    }
                    if let Some(models) = v
                        .pointer("/catalog/config/models")
                        .and_then(|m| m.as_array())
                    {
                        for m in models {
                            let Some(id) = m
                                .get("id")
                                .and_then(|s| s.as_str())
                                .map(str::trim)
                                .filter(|s| !s.is_empty())
                            else {
                                continue;
                            };
                            had_catalog = true;
                            let display_name = m
                                .get("name")
                                .and_then(|s| s.as_str())
                                .map(str::trim)
                                .filter(|s| !s.is_empty())
                                .map(ToString::to_string);
                            let section = m
                                .get("section")
                                .and_then(|s| s.as_str())
                                .unwrap_or("overflow");
                            let disabled =
                                m.get("disabled").and_then(|b| b.as_bool()).unwrap_or(false);
                            let badge = m
                                .pointer("/badge/message")
                                .and_then(|s| s.as_str())
                                .map(str::trim)
                                .filter(|s| !s.is_empty())
                                .map(ToString::to_string);
                            let context_limit = m
                                .pointer("/runtime/max_input_tokens")
                                .and_then(|n| n.as_i64());
                            let default_reasoning = m
                                .pointer("/runtime/default_effort")
                                .and_then(|s| s.as_str())
                                .and_then(Reasoning::parse_strict)
                                .filter(|r| *r != Reasoning::Auto);

                            let mut reasoning_levels = Vec::new();
                            if let Some(effs) = m
                                .pointer("/runtime/effort_levels")
                                .and_then(|a| a.as_array())
                            {
                                for e in effs {
                                    if let Some(val) = e
                                        .as_str()
                                        .and_then(Reasoning::parse_strict)
                                        .filter(|r| *r != Reasoning::Auto)
                                    {
                                        if !reasoning_levels
                                            .iter()
                                            .any(|o: &HarnessReasoningOption| o.value == val)
                                        {
                                            reasoning_levels.push(HarnessReasoningOption {
                                                value: val,
                                                description: None,
                                                model_id_override: None,
                                            });
                                        }
                                    }
                                }
                            }
                            let supports_reasoning = if m.get("runtime").is_some() {
                                Some(!reasoning_levels.is_empty())
                            } else {
                                None
                            };

                            let info = HarnessModelInfo {
                                id: id.to_string(),
                                display_name,
                                context_limit,
                                disabled,
                                badge,
                                supports_reasoning,
                                reasoning_levels,
                                default_reasoning,
                            };

                            match (disabled, section == "main") {
                                (false, true) => push_unique_model(&mut enabled_main, info),
                                (false, false) => push_unique_model(&mut enabled_other, info),
                                (true, true) => push_unique_model(&mut disabled_main, info),
                                (true, false) => push_unique_model(&mut disabled_other, info),
                            }
                        }
                    }
                }
            }
        }
    }

    let mut out: Vec<HarnessModelInfo> = Vec::new();
    for item in enabled_main
        .into_iter()
        .chain(enabled_other)
        .chain(disabled_main)
        .chain(disabled_other)
    {
        push_unique_model(&mut out, item);
    }

    // 2. Пользовательские настройки `~/.claude/settings.json` (`model` и ключи `modelSettings`)
    if let Ok(raw) = std::fs::read_to_string(dir.join("settings.json")) {
        if let Ok(v) = serde_json::from_str::<serde_json::Value>(&raw) {
            if let Some(m) = v.get("model").and_then(|s| s.as_str()).map(str::trim) {
                if !m.is_empty() && (!had_catalog || !is_claude_short_alias(m)) {
                    if preferred_model.is_none() {
                        preferred_model = Some(m.to_string());
                    }
                    if !had_catalog {
                        push_unique_model(&mut out, HarnessModelInfo::simple(m));
                    }
                }
            }
            if !had_catalog {
                if let Some(map) = v.get("modelSettings").and_then(|o| o.as_object()) {
                    for k in map.keys() {
                        if !is_claude_short_alias(k) {
                            push_unique_model(&mut out, HarnessModelInfo::simple(k));
                        }
                    }
                }
            }
        }
    }

    // 3. Недавно использованные модели из `~/.claude/stats-cache.json` (если каталога нет)
    if !had_catalog {
        if let Ok(raw) = std::fs::read_to_string(dir.join("stats-cache.json")) {
            if let Ok(v) = serde_json::from_str::<serde_json::Value>(&raw) {
                if let Some(map) = v.get("modelUsage").and_then(|o| o.as_object()) {
                    for k in map.keys() {
                        if !is_claude_short_alias(k) {
                            push_unique_model(&mut out, HarnessModelInfo::simple(k));
                        }
                    }
                }
            }
        }
    }

    // Поднимаем текущую активную модель наверх (только если она не disabled)
    if let Some(pref) = preferred_model {
        if let Some(pos) = out.iter().position(|m| m.id == pref && !m.disabled) {
            if pos > 0 {
                let item = out.remove(pos);
                out.insert(0, item);
            }
        }
    }

    // 4. Fallback: короткие алиасы только если локального каталога совсем нет
    if out.is_empty() {
        for alias in ["sonnet", "opus", "haiku"] {
            push_unique_model(&mut out, HarnessModelInfo::simple(alias));
        }
    }

    out
}

fn opencode_auth(json: &[u8]) -> Option<HarnessAuthInfo> {
    // Never forward CLI output, credential objects or provider settings to the UI.
    let rows: Vec<serde_json::Value> = serde_json::from_slice(json).ok()?;
    if rows.is_empty() {
        return Some(HarnessAuthInfo {
            status: HarnessAuthStatus::Unauthenticated,
            account: None,
            detail: Some("Бесплатные модели OpenCode и локальные модели работают без входа".into()),
        });
    }
    let labels: Vec<_> = rows
        .iter()
        .filter_map(|v| {
            v.get("integrationID")
                .or_else(|| v.get("providerID"))
                .or_else(|| v.get("name"))
                .and_then(|n| n.as_str())
                .filter(|n| !n.trim().is_empty())
        })
        .collect();
    Some(HarnessAuthInfo {
        status: HarnessAuthStatus::Authenticated,
        account: (!labels.is_empty()).then(|| labels.join(", ")),
        detail: Some(format!("Подключений OpenCode: {}", rows.len())),
    })
}

fn opencode_models(catalog: &Value) -> Vec<HarnessModelInfo> {
    // The catalogue also contains provider settings. Only read model metadata.
    let mut result = Vec::new();
    for row in catalog.as_array().into_iter().flatten() {
        let (Some(provider), Some(id)) = (row["providerID"].as_str(), row["id"].as_str()) else {
            continue;
        };
        if provider.is_empty() || id.is_empty() {
            continue;
        }
        let mut m = HarnessModelInfo::simple(format!("{provider}/{id}"));
        m.display_name = row["name"].as_str().map(|n| format!("{provider}/{n}"));
        m.context_limit = row["limit"]["context"].as_i64().filter(|n| *n > 0);
        m.disabled = row["enabled"] == false || row["status"] == "deprecated";
        let levels: Vec<_> = row["variants"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|v| Reasoning::parse_strict(v["id"].as_str()?))
            .filter(|v| *v != Reasoning::Auto)
            .collect();
        m.supports_reasoning = Some(!levels.is_empty());
        if !levels.is_empty() {
            m.default_reasoning = Some(Reasoning::Auto);
            for value in std::iter::once(Reasoning::Auto).chain(levels) {
                if !m.reasoning_levels.iter().any(|r| r.value == value) {
                    m.reasoning_levels.push(HarnessReasoningOption {
                        value,
                        description: None,
                        model_id_override: None,
                    });
                }
            }
        }
        push_unique_model(&mut result, m);
    }
    result
}

fn read_opencode_default_model_for_profile(profile: &HarnessProfile) -> Option<String> {
    let cfg_path = harness_profile_dir(&profile.id)
        .join("config")
        .join("opencode")
        .join("opencode.json");
    let raw = std::fs::read_to_string(cfg_path).ok()?;
    let v: serde_json::Value = serde_json::from_str(&raw).ok()?;
    v.get("model")
        .and_then(|s| s.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string)
}

fn pi_full_reasoning_levels() -> Vec<HarnessReasoningOption> {
    [
        Reasoning::Off,
        Reasoning::Minimal,
        Reasoning::Low,
        Reasoning::Medium,
        Reasoning::High,
        Reasoning::Xhigh,
        Reasoning::Max,
    ]
    .into_iter()
    .map(|value| HarnessReasoningOption {
        value,
        description: None,
        model_id_override: None,
    })
    .collect()
}

fn parse_pi_models_output(raw_stdout: &str) -> Vec<HarnessModelInfo> {
    let clean = strip_ansi(raw_stdout);
    let mut models = Vec::new();
    // Модели идут только после заголовка таблицы `provider  model  context  max-out  thinking  images`.
    // Без него это сообщение («No models available. Use /login…»), а не список.
    let mut in_table = false;
    for line in clean.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('[') || trimmed.starts_with("---") {
            continue;
        }
        let cols: Vec<&str> = trimmed.split_whitespace().collect();
        if cols.len() >= 2 {
            if cols[0].eq_ignore_ascii_case("provider") && cols[1].eq_ignore_ascii_case("model") {
                in_table = true;
                continue;
            }
            if !in_table || cols[0].starts_with('(') || cols[0].ends_with(':') {
                continue;
            }
            // Провайдер нужен всегда: у OpenRouter и подобных ID модели сам содержит `/`.
            let cand = format!("{}/{}", cols[0], cols[1]);
            let context_limit = cols.get(2).and_then(|c| parse_compact_token_count(c));
            let thinking_col = cols.get(4).map(|s| s.to_ascii_lowercase());
            let (supports_reasoning, reasoning_levels) = match thinking_col.as_deref() {
                Some("yes" | "true") => (Some(true), pi_full_reasoning_levels()),
                Some("no" | "false") => (Some(false), Vec::new()),
                _ => (None, Vec::new()),
            };
            push_unique_model(
                &mut models,
                HarnessModelInfo {
                    id: cand,
                    display_name: None,
                    context_limit,
                    disabled: false,
                    badge: None,
                    supports_reasoning,
                    reasoning_levels,
                    default_reasoning: None,
                },
            );
        }
    }
    models
}

fn split_agy_reasoning_suffix(raw_id: &str) -> Option<(&str, Reasoning)> {
    const SUFFIXES: &[(&str, Reasoning)] = &[
        ("-minimal", Reasoning::Minimal),
        ("-medium", Reasoning::Medium),
        ("-xhigh", Reasoning::Xhigh),
        ("-ultra", Reasoning::Ultra),
        ("-high", Reasoning::High),
        ("-low", Reasoning::Low),
        ("-max", Reasoning::Max),
        ("-off", Reasoning::Off),
    ];
    let lower = raw_id.to_ascii_lowercase();
    for (suf, level) in SUFFIXES {
        if lower.ends_with(suf) && raw_id.len() > suf.len() {
            return Some((&raw_id[..raw_id.len() - suf.len()], *level));
        }
    }
    None
}

fn strip_agy_display_reasoning_suffix(raw_display: &str) -> String {
    let trimmed = raw_display.trim();
    if let Some(open) = trimmed.rfind('(') {
        if trimmed.ends_with(')') {
            let inside = trimmed[open + 1..trimmed.len() - 1].trim();
            if Reasoning::parse_strict(inside).is_some() {
                return trimmed[..open].trim().to_string();
            }
        }
    }
    trimmed.to_string()
}

/// Парсит вывод `agy models` (формат `<id>   <Display Name (Level)>`),
/// схлопывая дубликаты одного семейства с суффиксами уровня размышлений (`-low`, `-medium`, `-high`, `-xhigh`)
/// в единую модель с `reasoning_levels[].model_id_override`.
fn parse_agy_models_output(raw_stdout: &str) -> Vec<HarnessModelInfo> {
    let clean = strip_ansi(raw_stdout);
    let mut models: Vec<HarnessModelInfo> = Vec::new();

    for line in clean.lines() {
        let l = line.trim();
        let lower = l.to_ascii_lowercase();
        if l.is_empty()
            || lower.starts_with("fetching")
            || lower.starts_with("available")
            || lower.starts_with("model")
            || lower.starts_with("error:")
            || l.starts_with("---")
        {
            continue;
        }
        let Some(first_ws) = l.find(char::is_whitespace) else {
            let tok = l.trim_start_matches(['-', '*', '•']).trim();
            if !tok.is_empty()
                && tok.chars().any(|c| c.is_ascii_alphanumeric())
                && tok.chars().all(|c| {
                    c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | '/' | ':' | '@')
                })
            {
                insert_agy_model_row(&mut models, tok, None);
            }
            continue;
        };

        let raw_id = l[..first_ws].trim_start_matches(['-', '*', '•']).trim();
        let raw_display = l[first_ws..].trim();
        if raw_id.is_empty()
            || !raw_id.chars().any(|c| c.is_ascii_alphanumeric())
            || !raw_id.chars().all(|c| {
                c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | '/' | ':' | '@')
            })
        {
            continue;
        }
        let disp = if raw_display.is_empty() {
            None
        } else {
            Some(raw_display)
        };
        insert_agy_model_row(&mut models, raw_id, disp);
    }

    for m in &mut models {
        if !m.reasoning_levels.is_empty() {
            m.reasoning_levels.sort_by_key(|o| o.value);
            m.supports_reasoning = Some(true);
        }
    }

    models
}

fn insert_agy_model_row(
    models: &mut Vec<HarnessModelInfo>,
    raw_id: &str,
    raw_display: Option<&str>,
) {
    if let Some((base_id, level)) = split_agy_reasoning_suffix(raw_id) {
        let clean_name = raw_display
            .map(strip_agy_display_reasoning_suffix)
            .filter(|s| !s.is_empty());
        if let Some(existing) = models.iter_mut().find(|m| m.id == base_id) {
            if existing.display_name.is_none() && clean_name.is_some() {
                existing.display_name = clean_name;
            }
            // Сам `agy` без явного уровня берёт high; порядок строк в `agy models` этого не показывает.
            if level == Reasoning::High {
                existing.default_reasoning = Some(level);
            }
            if !existing.reasoning_levels.iter().any(|o| o.value == level) {
                existing.reasoning_levels.push(HarnessReasoningOption {
                    value: level,
                    description: None,
                    model_id_override: Some(raw_id.to_string()),
                });
            }
        } else {
            models.push(HarnessModelInfo {
                id: base_id.to_string(),
                display_name: clean_name,
                context_limit: None,
                disabled: false,
                badge: None,
                supports_reasoning: Some(true),
                reasoning_levels: vec![HarnessReasoningOption {
                    value: level,
                    description: None,
                    model_id_override: Some(raw_id.to_string()),
                }],
                default_reasoning: Some(level),
            });
        }
    } else {
        push_unique_model(
            models,
            HarnessModelInfo {
                id: raw_id.to_string(),
                display_name: raw_display.map(ToString::to_string),
                context_limit: None,
                disabled: false,
                badge: None,
                supports_reasoning: Some(false),
                reasoning_levels: Vec::new(),
                default_reasoning: None,
            },
        );
    }
}

/// Загружает структурированный список доступных моделей для выбранного экземпляра внешнего harness'а
/// строго в его изолированном профиле.
pub async fn list_harness_models(
    profile: &HarnessProfile,
) -> Result<Vec<HarnessModelInfo>, String> {
    let bin = resolve_harness_binary(profile).ok_or_else(|| {
        format!(
            "CLI-бинарник для «{}» не найден в PATH. Укажите путь в Настройках → Внешние Harness'ы.",
            profile.name
        )
    })?;

    match profile.resolved_kind() {
        HarnessKind::Opencode => {
            match runner::read_opencode_catalog(&bin, profile).await {
                Ok(catalog) => {
                    let models = opencode_models(&catalog);
                    if !models.is_empty() {
                        return Ok(models);
                    }
                }
                Err(e) => tracing::warn!("could not read the OpenCode catalogue: {e}"),
            }
            let mut cmd = build_profile_cli_command(&bin, profile, &["models".to_string()]);
            cmd.stdin(Stdio::null());
            let out = tokio::time::timeout(Duration::from_secs(12), cmd.output())
                .await
                .map_err(|_| "таймаут `opencode models`".to_string())?
                .map_err(|e| format!("не удалось запустить opencode: {e}"))?;
            if !out.status.success() {
                return Err(format!(
                    "Не удалось загрузить каталог моделей OpenCode (код выхода {}).",
                    out.status
                        .code()
                        .map(|c| c.to_string())
                        .unwrap_or_else(|| "?".into())
                ));
            }
            let text = strip_ansi(&String::from_utf8_lossy(&out.stdout));
            let mut primary = Vec::new();
            let mut openrouter = Vec::new();
            if let Some(def) = read_opencode_default_model_for_profile(profile) {
                push_unique_model(&mut primary, HarnessModelInfo::simple(def));
            }
            for line in text.lines() {
                let trimmed = line.trim();
                if trimmed.is_empty()
                    || !trimmed.contains('/')
                    || trimmed.starts_with('[')
                    || trimmed.contains(' ')
                {
                    continue;
                }
                if trimmed.starts_with("openrouter/") {
                    push_unique_model(&mut openrouter, HarnessModelInfo::simple(trimmed));
                } else {
                    push_unique_model(&mut primary, HarnessModelInfo::simple(trimmed));
                }
            }
            for m in openrouter {
                push_unique_model(&mut primary, m);
            }
            Ok(primary)
        }
        HarnessKind::Pi => {
            let mut cmd = build_profile_cli_command(&bin, profile, &["--list-models".to_string()]);
            cmd.stdin(Stdio::null());
            let out = tokio::time::timeout(Duration::from_secs(12), cmd.output())
                .await
                .map_err(|_| "таймаут `pi --list-models`".to_string())?
                .map_err(|e| format!("не удалось запустить pi: {e}"))?;
            let text = String::from_utf8_lossy(&out.stdout);
            let models = parse_pi_models_output(&text);
            if models.is_empty() && !out.status.success() {
                let err = strip_ansi(&String::from_utf8_lossy(&out.stderr))
                    .trim()
                    .to_string();
                if !err.is_empty() {
                    return Err(err);
                }
            }
            Ok(models)
        }
        HarnessKind::Antigravity => {
            let mut cmd = build_profile_cli_command(&bin, profile, &["models".to_string()]);
            cmd.stdin(Stdio::null());
            let out = tokio::time::timeout(Duration::from_secs(12), cmd.output())
                .await
                .map_err(|_| "таймаут `agy models`".to_string())?
                .map_err(|e| format!("не удалось запустить agy: {e}"))?;
            let stdout = strip_ansi(&String::from_utf8_lossy(&out.stdout));
            let stderr = strip_ansi(&String::from_utf8_lossy(&out.stderr));
            let combined = format!("{stdout}\n{stderr}");
            if combined.to_ascii_lowercase().contains("please sign in") {
                return Err(format!(
                    "Профиль «{}» не авторизован — нажмите «Войти» в Настройках → Внешние Harness'ы.",
                    profile.name
                ));
            }
            if !out.status.success() {
                let msg = stderr.trim();
                if !msg.is_empty() {
                    return Err(msg.to_string());
                }
            }
            Ok(parse_agy_models_output(&stdout))
        }
        HarnessKind::ClaudeCode => {
            let live = claude_control(&bin, profile, json!({ "subtype": "initialize" }))
                .await
                .and_then(|reply| parse_claude_initialize_models(&reply));
            let cached = read_claude_models_for_profile(profile);
            Ok(match live {
                Some(live) => merge_claude_models(live, cached),
                None => cached,
            })
        }
        HarnessKind::Codex => {
            if let Some(live) = fetch_codex_models_live(&bin, profile).await {
                if !live.is_empty() {
                    return Ok(live);
                }
            }
            Ok(read_codex_models_for_profile(profile))
        }
    }
}

/// Готовит пустой изолированный каталог `.retr/sandbox/<session_id>/` для запуска внешнего CLI.
pub fn prepare_sandbox_dir(db_path: &Path, session_id: i64) -> Result<PathBuf, std::io::Error> {
    let dir = sandbox_dir(db_path, session_id);
    std::fs::create_dir_all(&dir)?;
    Ok(dir)
}

fn sandbox_dir(db_path: &Path, session_id: i64) -> PathBuf {
    db_path
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_else(std::env::temp_dir)
        .join("sandbox")
        .join(format!("session-{session_id}"))
}

/// Удаляет рабочий каталог чата.
pub fn remove_sandbox_dir(db_path: &Path, session_id: i64) {
    let _ = std::fs::remove_dir_all(sandbox_dir(db_path, session_id));
}

/// Слой 4 изоляции (integrity tripwire):
/// проверяет, не модифицировал ли внешний агент файлы `game/tl/<lang>/*.rpy` на диске напрямую
/// в обход ReTR MCP `stage_edits`.
pub fn detect_unauthorized_disk_edits(db_path: &Path, tl_dir: &Path) -> Vec<String> {
    let Ok(db) = ProjectDb::open(db_path) else {
        return Vec::new();
    };
    db.check_external_modifications(tl_dir).unwrap_or_default()
}

// ── Лимиты аккаунтов / Квоты и реальное контекстное окно внешних CLI ────────

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct QuotaWindow {
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub used_percent: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resets_at: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct HarnessQuotaInfo {
    pub harness_id: String,
    pub harness_name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plan: Option<String>,
    pub windows: Vec<QuotaWindow>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub updated_at: Option<i64>,
}

#[derive(Clone, Debug, Default)]
pub struct CodexRolloutTelemetry {
    pub last_context_tokens: Option<i64>,
    pub model_context_window: Option<i64>,
    pub quota: Option<HarnessQuotaInfo>,
}

fn live_quota_cache() -> &'static Mutex<HashMap<String, HarnessQuotaInfo>> {
    static CACHE: OnceLock<Mutex<HashMap<String, HarnessQuotaInfo>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

pub fn record_live_harness_quota(info: HarnessQuotaInfo) {
    if let Ok(mut map) = live_quota_cache().lock() {
        map.insert(info.harness_id.clone(), info);
    }
}

/// Добавляет или обновляет конкретное окно лимита (напр. 5ч + 7д у Claude Code)
/// без затирания остальных уже полученных окон того же профиля.
pub fn upsert_live_harness_quota_window(
    harness_id: &str,
    harness_name: &str,
    plan: Option<String>,
    window: QuotaWindow,
) {
    if let Ok(mut map) = live_quota_cache().lock() {
        let entry = map
            .entry(harness_id.to_string())
            .or_insert_with(|| HarnessQuotaInfo {
                harness_id: harness_id.to_string(),
                harness_name: harness_name.to_string(),
                plan: plan.clone(),
                windows: Vec::new(),
                note: None,
                updated_at: Some(now_unix_secs()),
            });
        entry.harness_name = harness_name.to_string();
        if plan.is_some() {
            entry.plan = plan;
        }
        entry.note = None;
        entry.updated_at = Some(now_unix_secs());
        if let Some(existing) = entry.windows.iter_mut().find(|w| w.label == window.label) {
            *existing = window;
        } else {
            entry.windows.push(window);
        }
    }
}

pub fn clear_live_harness_quota(harness_id: &str) {
    if let Ok(mut map) = live_quota_cache().lock() {
        map.remove(harness_id);
    }
    claude_usage::forget(harness_id);
}

fn now_unix_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn heuristic_context_limit(model_name: &str) -> Option<i64> {
    let lower = model_name.trim().to_ascii_lowercase();
    if lower.ends_with("[1m]")
        || lower.contains("gemini-")
        || lower.contains("claude-sonnet-5")
        || lower.contains("claude-opus-5")
        || lower.contains("claude-haiku-5")
        || lower.contains("claude-fable-5")
        || lower.contains("claude-sonnet-4-6")
        || lower.contains("claude-opus-4-")
    {
        Some(1_000_000)
    } else if lower.contains("claude") {
        Some(200_000)
    } else if lower.contains("gpt-6.2-sol") || lower.contains("gpt-6.1-terra") {
        Some(500_000)
    } else if lower.contains("gpt-6") || lower.contains("gpt-5") {
        Some(272_000)
    } else {
        None
    }
}

/// Определяет реальный `context_limit` модели внешнего CLI (из локального каталога профиля или безопасного фолбэка).
pub fn resolve_harness_model_context_limit(
    profile: &HarnessProfile,
    model_name: &str,
) -> Option<i64> {
    let trimmed = model_name.trim();
    match profile.resolved_kind() {
        HarnessKind::Codex => {
            let models = read_codex_models_for_profile(profile);
            if !trimmed.is_empty() {
                if let Some(lim) = models
                    .iter()
                    .find(|m| m.id == trimmed)
                    .and_then(|m| m.context_limit)
                {
                    return Some(lim);
                }
            }
            if let Some(lim) = models.first().and_then(|m| m.context_limit) {
                return Some(lim);
            }
        }
        HarnessKind::ClaudeCode => {
            let models = read_claude_models_for_profile(profile);
            if !trimmed.is_empty() {
                if let Some(lim) = models
                    .iter()
                    .find(|m| m.id == trimmed)
                    .and_then(|m| m.context_limit)
                {
                    return Some(lim);
                }
            }
            if let Some(lim) = models
                .iter()
                .find(|m| !m.disabled)
                .and_then(|m| m.context_limit)
            {
                return Some(lim);
            }
        }
        HarnessKind::Opencode => {
            // Не приписываем неизвестный размер контекста эвристикой для OpenCode:
            // реальный лимит передаётся из `api model.list` (`limit.context`).
            return None;
        }
        _ => {}
    }
    heuristic_context_limit(trimmed)
}

fn format_window_label(window_minutes: i64) -> String {
    if window_minutes >= 1440 && window_minutes % 1440 == 0 {
        format!("{}д", window_minutes / 1440)
    } else if window_minutes >= 60 && window_minutes % 60 == 0 {
        format!("{}ч", window_minutes / 60)
    } else {
        format!("{window_minutes}м")
    }
}

fn title_case_plan(raw: &str) -> String {
    let mut chars = raw.trim().chars();
    match chars.next() {
        Some(first) => format!("{}{}", first.to_uppercase(), chars.as_str()),
        None => String::new(),
    }
}

/// Парсит объект `rate_limits` / `rateLimits` из rollout-файла Codex (snake_case)
/// или из ответа `codex app-server` `account/rateLimits/read` (camelCase).
fn parse_codex_rate_limits_snapshot(
    rl: &serde_json::Value,
    updated_at: i64,
) -> Option<HarnessQuotaInfo> {
    if rl.is_null() || !rl.is_object() {
        return None;
    }
    let mut windows = Vec::new();
    for key in ["primary", "secondary"] {
        if let Some(w) = rl.get(key).filter(|x| x.is_object()) {
            let used = w
                .get("used_percent")
                .or_else(|| w.get("usedPercent"))
                .and_then(|n| n.as_f64());
            let mins = w
                .get("window_minutes")
                .or_else(|| w.get("windowDurationMins"))
                .and_then(|n| n.as_i64())
                .filter(|&m| m > 0)
                .unwrap_or(if key == "primary" { 300 } else { 10080 });
            let resets_at = w
                .get("resets_at")
                .or_else(|| w.get("resetsAt"))
                .and_then(|n| n.as_i64())
                .filter(|&ts| ts > 0);
            if used.is_some() {
                windows.push(QuotaWindow {
                    label: format!("{} лимит", format_window_label(mins)),
                    used_percent: used.map(|u| u.clamp(0.0, 100.0)),
                    resets_at,
                    detail: None,
                });
            }
        }
    }
    if let Some(cred) = rl.get("credits").filter(|x| x.is_object()) {
        let unlimited = cred
            .get("unlimited")
            .and_then(|b| b.as_bool())
            .unwrap_or(false);
        let has_credits = cred
            .get("has_credits")
            .or_else(|| cred.get("hasCredits"))
            .and_then(|b| b.as_bool())
            .unwrap_or(false);
        let balance = cred
            .get("balance")
            .and_then(|s| s.as_str())
            .unwrap_or("0")
            .trim();
        if unlimited {
            windows.push(QuotaWindow {
                label: "Кредиты".into(),
                used_percent: None,
                resets_at: None,
                detail: Some("безлимит".into()),
            });
        } else if has_credits && balance != "0" && !balance.is_empty() {
            windows.push(QuotaWindow {
                label: "Кредиты".into(),
                used_percent: None,
                resets_at: None,
                detail: Some(balance.to_string()),
            });
        }
    }
    let plan = rl
        .get("plan_type")
        .or_else(|| rl.get("planType"))
        .and_then(|s| s.as_str())
        .filter(|s| !s.eq_ignore_ascii_case("unknown"))
        .map(title_case_plan)
        .filter(|s| !s.is_empty());
    if windows.is_empty() && plan.is_none() {
        return None;
    }
    Some(HarnessQuotaInfo {
        harness_id: "codex".into(),
        harness_name: "OpenAI Codex".into(),
        plan,
        windows,
        note: None,
        updated_at: Some(updated_at),
    })
}

/// Парсит ответ JSON-RPC `account/rateLimits/read` от `codex app-server`.
fn parse_codex_rate_limits_reply(v: &Value, updated_at: i64) -> Option<HarnessQuotaInfo> {
    if let Some(err) = v.get("error") {
        let msg = err
            .get("message")
            .and_then(|s| s.as_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        if msg.contains("auth")
            || msg.contains("login")
            || msg.contains("sign in")
            || msg.contains("unauthorized")
            || msg.contains("401")
        {
            return Some(HarnessQuotaInfo {
                harness_id: "codex".into(),
                harness_name: "OpenAI Codex".into(),
                plan: None,
                windows: Vec::new(),
                note: Some("Требуется вход в аккаунт (Настройки → Внешние Harness'ы)".into()),
                updated_at: Some(updated_at),
            });
        }
        return None;
    }
    let rl = v
        .pointer("/result/rateLimits")
        .or_else(|| v.pointer("/result/rate_limits"))?;
    parse_codex_rate_limits_snapshot(rl, updated_at)
}

/// Запрашивает живые квоты Codex сразу после авторизации (до первого хода в чате)
/// через официальный `codex app-server` (`account/rateLimits/read`) в изолированном `CODEX_HOME`.
async fn fetch_codex_quotas_live(bin: &Path, profile: &HarnessProfile) -> Option<HarnessQuotaInfo> {
    let reply = tokio::time::timeout(Duration::from_secs(8), async {
        let mut server = CodexAppServer::start(bin, profile).await?;
        let reply = server.request("account/rateLimits/read", Value::Null).await;
        server.stop().await;
        reply
    })
    .await
    .ok()??;

    let mut q = parse_codex_rate_limits_reply(&reply, now_unix_secs())?;
    q.harness_id = profile.id.clone();
    q.harness_name = profile.name.clone();
    if !q.windows.is_empty() {
        record_live_harness_quota(q.clone());
    }
    Some(q)
}

fn parse_codex_token_count_line(line: &str, updated_at: i64) -> Option<CodexRolloutTelemetry> {
    if !line.contains("\"token_count\"") {
        return None;
    }
    let v: serde_json::Value = serde_json::from_str(line).ok()?;
    let payload = v.get("payload")?;
    if payload.get("type").and_then(|s| s.as_str()) != Some("token_count") {
        return None;
    }
    let last_context_tokens = payload
        .pointer("/info/last_token_usage/total_tokens")
        .and_then(|n| n.as_i64())
        .or_else(|| {
            let inp = payload
                .pointer("/info/last_token_usage/input_tokens")
                .and_then(|n| n.as_i64())?;
            let out = payload
                .pointer("/info/last_token_usage/output_tokens")
                .and_then(|n| n.as_i64())
                .unwrap_or(0);
            Some(inp + out)
        });
    let model_context_window = payload
        .pointer("/info/model_context_window")
        .and_then(|n| n.as_i64())
        .filter(|&n| n > 0);

    let quota = payload
        .get("rate_limits")
        .and_then(|rl| parse_codex_rate_limits_snapshot(rl, updated_at));

    Some(CodexRolloutTelemetry {
        last_context_tokens,
        model_context_window,
        quota,
    })
}

fn find_codex_rollout_files(dir: &Path, thread_id: Option<&str>) -> Vec<(SystemTime, PathBuf)> {
    let mut stack = vec![dir.to_path_buf()];
    let mut files: Vec<(SystemTime, PathBuf)> = Vec::new();
    while let Some(cur) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&cur) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
                continue;
            }
            let Some(name) = path.file_name().and_then(|s| s.to_str()) else {
                continue;
            };
            if !name.ends_with(".jsonl") {
                continue;
            }
            if let Some(tid) = thread_id {
                if !name.contains(tid) {
                    continue;
                }
            }
            let mtime = entry
                .metadata()
                .and_then(|m| m.modified())
                .unwrap_or(UNIX_EPOCH);
            files.push((mtime, path));
        }
    }
    files.sort_by_key(|a| std::cmp::Reverse(a.0));
    files
}

/// Читает локальную телеметрию (последний `token_count` и `rate_limits`) строго из
/// изолированного профиля Codex `<profile_dir>/sessions/**/rollout-*.jsonl` (без чтения `auth.json`).
pub fn read_codex_rollout_telemetry_for_profile(
    profile: &HarnessProfile,
    thread_id: Option<&str>,
) -> Option<CodexRolloutTelemetry> {
    let sessions_dir = harness_profile_dir(&profile.id).join("sessions");
    if !sessions_dir.is_dir() {
        return None;
    }
    let mut tel = read_codex_rollout_telemetry_from_dir(&sessions_dir, thread_id)?;
    if let Some(ref mut q) = tel.quota {
        q.harness_id = profile.id.clone();
        q.harness_name = profile.name.clone();
    }
    Some(tel)
}

fn read_codex_rollout_telemetry_from_dir(
    sessions_dir: &Path,
    thread_id: Option<&str>,
) -> Option<CodexRolloutTelemetry> {
    let files = find_codex_rollout_files(sessions_dir, thread_id);
    for (mtime, path) in files.into_iter().take(5) {
        let Ok(raw) = std::fs::read_to_string(&path) else {
            continue;
        };
        let ts = mtime
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or_else(|_| now_unix_secs());
        for line in raw.lines().rev() {
            if let Some(tel) = parse_codex_token_count_line(line, ts) {
                if tel.quota.is_some() || tel.last_context_tokens.is_some() {
                    return Some(tel);
                }
            }
        }
    }
    None
}

fn parse_rfc3339_utc_secs(raw: &str) -> Option<i64> {
    let time = chrono::DateTime::parse_from_rfc3339(raw.trim()).ok()?;
    Some(time.timestamp()).filter(|ts| *ts > 0)
}

fn short_agy_group_name(raw: &str) -> String {
    let lower = raw.trim().to_ascii_lowercase();
    if lower.starts_with("gemini") {
        "Gemini".to_string()
    } else if lower.contains("claude") && lower.contains("gpt") {
        "Claude/GPT".to_string()
    } else {
        raw.trim()
            .trim_end_matches(" models")
            .trim_end_matches(" Models")
            .to_string()
    }
}

fn parse_agy_usage_json(raw: &str) -> Option<HarnessQuotaInfo> {
    let clean = strip_ansi(raw);
    let trimmed = clean.trim();
    if trimmed.is_empty() {
        return None;
    }
    let v: serde_json::Value = serde_json::from_str(trimmed).ok()?;
    let mut windows = Vec::new();
    let plan = v
        .get("plan")
        .or_else(|| v.get("tier"))
        .or_else(|| v.get("planName"))
        .or_else(|| v.pointer("/command/data/plan"))
        .or_else(|| v.pointer("/command/data/tier"))
        .and_then(|s| s.as_str())
        .map(title_case_plan)
        .filter(|s| !s.is_empty());

    // 1. Официальный формат `agy usage --json`: `command.data.groups[].buckets[]`
    if let Some(groups) = v
        .pointer("/command/data/groups")
        .or_else(|| v.get("groups"))
        .and_then(|a| a.as_array())
    {
        for grp in groups {
            let grp_name = grp
                .get("name")
                .and_then(|s| s.as_str())
                .map(short_agy_group_name)
                .unwrap_or_else(|| "Antigravity".to_string());
            let Some(buckets) = grp.get("buckets").and_then(|b| b.as_array()) else {
                continue;
            };
            let mut group_windows: Vec<(u8, QuotaWindow)> = Vec::new();
            for b in buckets {
                let win_raw = b.get("window").and_then(|s| s.as_str()).unwrap_or("");
                let (sort_key, win_label) = match win_raw.to_ascii_lowercase().as_str() {
                    "5h" | "five_hour" => (0u8, "5ч".to_string()),
                    "weekly" | "7d" | "seven_day" => (1u8, "7д".to_string()),
                    "" => (
                        2u8,
                        b.get("name")
                            .and_then(|s| s.as_str())
                            .unwrap_or("лимит")
                            .to_string(),
                    ),
                    other => (2u8, other.to_string()),
                };
                let used_percent = b
                    .get("remaining_fraction")
                    .or_else(|| b.get("remainingFraction"))
                    .and_then(|n| n.as_f64())
                    .map(|rem| ((1.0 - rem) * 100.0).clamp(0.0, 100.0))
                    .or_else(|| {
                        b.get("used_percent")
                            .or_else(|| b.get("usedPercent"))
                            .and_then(|n| n.as_f64())
                            .map(|u| u.clamp(0.0, 100.0))
                    });
                let resets_at = b
                    .get("reset_time")
                    .or_else(|| b.get("resetTime"))
                    .and_then(|s| s.as_str())
                    .and_then(parse_rfc3339_utc_secs)
                    .or_else(|| {
                        b.get("resets_at")
                            .or_else(|| b.get("resetsAt"))
                            .and_then(|n| n.as_i64())
                            .filter(|&ts| ts > 0)
                    });
                if used_percent.is_some() {
                    group_windows.push((
                        sort_key,
                        QuotaWindow {
                            label: format!("{grp_name} · {win_label}"),
                            used_percent,
                            resets_at,
                            detail: None,
                        },
                    ));
                }
            }
            group_windows.sort_by_key(|(k, _)| *k);
            for (_, w) in group_windows {
                windows.push(w);
            }
        }
    }

    // 2. Fallback для плоских форматов (`quotas` / `models` / `buckets`)
    if windows.is_empty() {
        let extract_item = |obj: &serde_json::Map<String, serde_json::Value>,
                            fallback_label: Option<&str>|
         -> Option<QuotaWindow> {
            let label = obj
                .get("label")
                .or_else(|| obj.get("displayName"))
                .or_else(|| obj.get("model"))
                .or_else(|| obj.get("name"))
                .or_else(|| obj.get("id"))
                .and_then(|s| s.as_str())
                .or(fallback_label)?
                .trim()
                .to_string();
            let used_percent = obj
                .get("usedPercent")
                .or_else(|| obj.get("used_percent"))
                .and_then(|n| n.as_f64())
                .or_else(|| {
                    obj.get("remainingPercent")
                        .or_else(|| obj.get("remaining_percent"))
                        .and_then(|n| n.as_f64())
                        .map(|rem| (100.0 - rem).clamp(0.0, 100.0))
                })
                .or_else(|| {
                    obj.get("remainingFraction")
                        .or_else(|| obj.get("remaining_fraction"))
                        .and_then(|n| n.as_f64())
                        .map(|f| ((1.0 - f) * 100.0).clamp(0.0, 100.0))
                });
            let resets_at = obj
                .get("reset_time")
                .or_else(|| obj.get("resetTime"))
                .and_then(|s| s.as_str())
                .and_then(parse_rfc3339_utc_secs)
                .or_else(|| {
                    obj.get("resetsAt")
                        .or_else(|| obj.get("resets_at"))
                        .and_then(|n| n.as_i64())
                        .filter(|&ts| ts > 0)
                });
            used_percent.map(|u| QuotaWindow {
                label,
                used_percent: Some(u.clamp(0.0, 100.0)),
                resets_at,
                detail: None,
            })
        };

        if let Some(arr) = v
            .as_array()
            .or_else(|| v.get("quotas").and_then(|a| a.as_array()))
            .or_else(|| v.get("models").and_then(|a| a.as_array()))
            .or_else(|| v.get("buckets").and_then(|a| a.as_array()))
        {
            for item in arr {
                if let Some(obj) = item.as_object() {
                    if let Some(w) = extract_item(obj, None) {
                        windows.push(w);
                    }
                }
            }
        }
    }

    if windows.is_empty() && plan.is_none() {
        return None;
    }
    Some(HarnessQuotaInfo {
        harness_id: "antigravity".into(),
        harness_name: "Antigravity (agy)".into(),
        plan,
        windows,
        note: None,
        updated_at: Some(now_unix_secs()),
    })
}

fn read_claude_stats_window(profile_id: &str) -> Option<QuotaWindow> {
    let claude_dir = harness_profile_dir(profile_id);
    let raw = std::fs::read_to_string(claude_dir.join("stats-cache.json")).ok()?;
    let v: serde_json::Value = serde_json::from_str(&raw).ok()?;
    let last_day = v
        .get("dailyModelTokens")
        .and_then(|a| a.as_array())
        .and_then(|a| a.last())?;
    let date = last_day
        .get("date")
        .and_then(|s| s.as_str())
        .unwrap_or("последний день");
    let total_tokens: i64 = last_day
        .get("tokensByModel")
        .and_then(|o| o.as_object())
        .map(|m| m.values().filter_map(|x| x.as_i64()).sum())
        .unwrap_or(0);
    let formatted_toks = if total_tokens >= 1_000_000 {
        format!("{:.1}M ток.", total_tokens as f64 / 1_000_000.0)
    } else if total_tokens >= 1_000 {
        format!("{:.1}k ток.", total_tokens as f64 / 1_000.0)
    } else {
        format!("{total_tokens} ток.")
    };
    Some(QuotaWindow {
        label: format!("Активность ({date})"),
        used_percent: None,
        resets_at: None,
        detail: Some(formatted_toks),
    })
}

/// Извлекает статус авторизации и тариф Claude Code из официального `claude auth status --json`.
fn parse_claude_auth_plan_status(raw: &str) -> Option<(bool, Option<String>)> {
    let clean = strip_ansi(raw);
    let v: serde_json::Value = serde_json::from_str(clean.trim()).ok()?;
    let logged_in = v.get("loggedIn").and_then(|b| b.as_bool())?;
    let plan = v
        .get("subscriptionType")
        .and_then(|s| s.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty() && !s.eq_ignore_ascii_case("none"))
        .map(title_case_plan);
    Some((logged_in, plan))
}

async fn fetch_claude_quotas_for_profile(
    bin: &Path,
    profile: &HarnessProfile,
) -> Option<HarnessQuotaInfo> {
    // Официальный `claude auth status --json` (без чтения OAuth-токенов и без хода в модели):
    // узнаём, авторизован ли профиль и какой тариф (Pro / Max / Team).
    let mut cmd = build_profile_cli_command(
        bin,
        profile,
        &["auth".into(), "status".into(), "--json".into()],
    );
    cmd.stdin(Stdio::null());
    let status = async {
        match tokio::time::timeout(Duration::from_secs(6), cmd.output()).await {
            Ok(Ok(res)) => parse_claude_auth_plan_status(&String::from_utf8_lossy(&res.stdout)),
            _ => None,
        }
    };
    let (auth, usage) = tokio::join!(status, claude_usage::fetch(bin, profile));

    let info = |plan, windows, note: Option<&str>| {
        Some(HarnessQuotaInfo {
            harness_id: profile.id.clone(),
            harness_name: profile.name.clone(),
            plan,
            windows,
            note: note.map(ToString::to_string),
            updated_at: Some(now_unix_secs()),
        })
    };
    if let Some((false, _)) = auth {
        return info(None, Vec::new(), Some("Нужен вход: Главная, Подключения"));
    }
    let known = auth.is_some();
    let plan = auth.and_then(|(_, plan)| plan);
    if let Some(windows) = usage {
        return info(plan, windows, None);
    }
    // Старые версии CLI называют проценты только вместе с ответом модели.
    let live = live_quota_cache()
        .lock()
        .ok()
        .and_then(|c| c.get(&profile.id).cloned());
    if let Some(live) = live {
        return info(live.plan.or(plan), live.windows, None);
    }
    let stats: Vec<QuotaWindow> = read_claude_stats_window(&profile.id).into_iter().collect();
    if !known && stats.is_empty() {
        return None;
    }
    info(
        plan,
        stats,
        Some("Обновите Claude Code, чтобы видеть проценты лимитов сразу"),
    )
}

/// Собирает актуальные лимиты аккаунтов / квоты по КАЖДОМУ настроенному пользователем экземпляру CLI
/// (строго в его изолированном профиле, без чтения секретов).
pub async fn fetch_harness_quotas(saved: &[HarnessProfile]) -> Vec<HarnessQuotaInfo> {
    let mut set = tokio::task::JoinSet::new();

    for (idx, profile) in saved.iter().cloned().enumerate() {
        set.spawn(async move {
            let Some(bin) = resolve_harness_binary(&profile) else {
                return (idx, None);
            };
            let quota = match profile.resolved_kind() {
                HarnessKind::Codex => {
                    let live = fetch_codex_quotas_live(&bin, &profile).await;
                    match live {
                        Some(q) if !q.windows.is_empty() || q.note.is_some() => Some(q),
                        _ => read_codex_rollout_telemetry_for_profile(&profile, None)
                            .and_then(|t| t.quota)
                            .or_else(|| {
                                live_quota_cache()
                                    .lock()
                                    .ok()
                                    .and_then(|c| c.get(&profile.id).cloned())
                                    .map(|mut q| {
                                        q.harness_name = profile.name.clone();
                                        q
                                    })
                            }),
                    }
                }
                HarnessKind::ClaudeCode => fetch_claude_quotas_for_profile(&bin, &profile).await,
                HarnessKind::Antigravity => {
                    let mut cmd = build_profile_cli_command(
                        &bin,
                        &profile,
                        &["usage".into(), "--json".into()],
                    );
                    cmd.stdin(Stdio::null());
                    if let Ok(Ok(res)) =
                        tokio::time::timeout(Duration::from_secs(10), cmd.output()).await
                    {
                        let stdout = String::from_utf8_lossy(&res.stdout);
                        let stderr = String::from_utf8_lossy(&res.stderr);
                        let combined_lower = format!("{stdout}\n{stderr}").to_ascii_lowercase();
                        if combined_lower.contains("please sign in") {
                            Some(HarnessQuotaInfo {
                                harness_id: profile.id.clone(),
                                harness_name: profile.name.clone(),
                                plan: None,
                                windows: Vec::new(),
                                note: Some(
                                    "Требуется вход в аккаунт (Настройки → Внешние Harness'ы)"
                                        .into(),
                                ),
                                updated_at: Some(now_unix_secs()),
                            })
                        } else {
                            parse_agy_usage_json(&stdout).map(|mut q| {
                                q.harness_id = profile.id.clone();
                                q.harness_name = profile.name.clone();
                                q
                            })
                        }
                    } else {
                        None
                    }
                }
                HarnessKind::Opencode | HarnessKind::Pi => None,
            };
            (idx, quota)
        });
    }

    let mut collected = Vec::new();
    while let Some(Ok((idx, q))) = set.join_next().await {
        if let Some(info) = q {
            collected.push((idx, info));
        }
    }
    collected.sort_by_key(|(idx, _)| *idx);
    collected.into_iter().map(|(_, info)| info).collect()
}

// ── Авторизация изолированных профилей (status / login / logout) ────────────

/// Извлекает первый `https://...` / `http://...` URL из строки вывода CLI (напр. при OAuth-входе).
pub fn extract_first_url(text: &str) -> Option<String> {
    let clean = strip_ansi(text);
    for tok in clean.split_whitespace() {
        let trimmed =
            tok.trim_matches(|c: char| matches!(c, '(' | ')' | '<' | '>' | '"' | '\'' | ',' | ';'));
        if trimmed.starts_with("https://") || trimmed.starts_with("http://") {
            let trimmed = trimmed.trim_end_matches('.');
            if trimmed.len() > 10 {
                return Some(trimmed.to_string());
            }
        }
    }
    None
}

/// Подсказки CLI, которые ReTR показывает своим текстом по-русски.
fn is_login_prompt_noise(line: &str) -> bool {
    let lower = line.to_ascii_lowercase();
    [
        "open this url",
        "paste the authorization",
        "opening browser to sign in",
        "if the browser didn't open",
        "paste code here",
    ]
    .iter()
    .any(|p| lower.starts_with(p))
}

/// `claude auth login` принимает только `код#state`; из вставленного адреса страницы собираем его сами.
fn normalize_login_code(kind: HarnessKind, input: &str) -> String {
    let input = input.trim();
    if kind == HarnessKind::ClaudeCode && input.starts_with("http") {
        let query = input.split_once('?').map_or("", |(_, q)| q);
        let query = query.split('#').next().unwrap_or_default();
        let param = |name: &str| {
            query
                .split('&')
                .filter_map(|p| p.split_once('='))
                .find(|(k, v)| *k == name && !v.is_empty())
                .map(|(_, v)| v)
        };
        if let (Some(code), Some(state)) = (param("code"), param("state")) {
            return format!("{code}#{state}");
        }
    }
    input.to_string()
}

/// Причина неудачного входа для пользователя: код выхода сам по себе ничего не объясняет.
fn describe_login_failure(name: &str, code: i32, last_error: Option<&str>) -> String {
    match last_error {
        Some(e) if e.contains("code wasn't accepted") => {
            "Код не подошёл: он неполный, устарел или уже использован. Войдите заново и вставьте новый код."
                .into()
        }
        Some(e) => format!("Вход для «{name}» не удался: {e}"),
        None => format!("Вход для «{name}» завершился с кодом {code}"),
    }
}

fn parse_claude_auth_status_json(raw: &str) -> Option<HarnessAuthInfo> {
    let clean = strip_ansi(raw);
    let v: serde_json::Value = serde_json::from_str(clean.trim()).ok()?;
    let logged_in = v.get("loggedIn").and_then(|b| b.as_bool())?;
    if !logged_in {
        return Some(HarnessAuthInfo {
            status: HarnessAuthStatus::Unauthenticated,
            account: None,
            detail: Some("Не авторизован".into()),
        });
    }
    let email = v
        .get("email")
        .and_then(|s| s.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string);
    let sub = v
        .get("subscriptionType")
        .and_then(|s| s.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(title_case_plan);
    let method = v
        .get("authMethod")
        .and_then(|s| s.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty() && *s != "none")
        .map(ToString::to_string);
    let account = match (email, sub) {
        (Some(e), Some(s)) => Some(format!("{e} ({s})")),
        (Some(e), None) => Some(e),
        (None, Some(s)) => Some(s),
        (None, None) => method.clone(),
    };
    Some(HarnessAuthInfo {
        status: HarnessAuthStatus::Authenticated,
        account,
        detail: method,
    })
}

fn parse_codex_auth_status(stdout: &str, stderr: &str, success: bool) -> HarnessAuthInfo {
    let combined = format!("{}\n{}", strip_ansi(stdout), strip_ansi(stderr));
    let meaningful: Vec<String> = combined
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with("WARNING:"))
        .map(ToString::to_string)
        .collect();
    let lower = meaningful.join("\n").to_ascii_lowercase();
    if lower.contains("not logged in") || lower.contains("logged out") {
        return HarnessAuthInfo {
            status: HarnessAuthStatus::Unauthenticated,
            account: None,
            detail: Some("Не авторизован".into()),
        };
    }
    if success || lower.contains("logged in") {
        let line = meaningful.into_iter().next();
        return HarnessAuthInfo {
            status: HarnessAuthStatus::Authenticated,
            account: line.clone(),
            detail: line,
        };
    }
    HarnessAuthInfo {
        status: HarnessAuthStatus::Unauthenticated,
        account: None,
        detail: meaningful.into_iter().next(),
    }
}

fn read_saved_account_label(profile_id: &str) -> Option<String> {
    let p = harness_profile_dir(profile_id).join("retr-account-label.txt");
    let text = std::fs::read_to_string(p).ok()?;
    let trimmed = text.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_string())
    }
}

fn save_account_label(profile_id: &str, label: &str) {
    let trimmed = label.trim();
    if trimmed.is_empty() {
        return;
    }
    let dir = harness_profile_dir(profile_id);
    let _ = std::fs::create_dir_all(&dir);
    let _ = std::fs::write(dir.join("retr-account-label.txt"), trimmed);
}

fn clear_saved_account_label(profile_id: &str) {
    let _ = std::fs::remove_file(harness_profile_dir(profile_id).join("retr-account-label.txt"));
}

fn extract_first_email(text: &str) -> Option<String> {
    let clean = strip_ansi(text);
    for tok in clean.split_whitespace() {
        let trimmed = tok.trim_matches(|c: char| {
            matches!(
                c,
                '(' | ')' | '<' | '>' | '"' | '\'' | ',' | ';' | ':' | '[' | ']'
            )
        });
        if let Some((local, domain)) = trimmed.split_once('@') {
            if !local.is_empty()
                && domain.contains('.')
                && !domain.starts_with('.')
                && !domain.ends_with('.')
                && trimmed.len() <= 120
                && !trimmed.contains('/')
            {
                return Some(trimmed.to_string());
            }
        }
    }
    None
}

fn summarize_quota_windows(windows: &[QuotaWindow]) -> Option<String> {
    let parts: Vec<String> = windows
        .iter()
        .take(3)
        .filter_map(|w| {
            w.used_percent
                .map(|u| format!("{}: {}%", w.label, u.round() as i64))
                .or_else(|| w.detail.as_ref().map(|d| format!("{}: {d}", w.label)))
        })
        .collect();
    if parts.is_empty() {
        None
    } else {
        Some(parts.join(" · "))
    }
}

/// Проверяет статус авторизации конкретного изолированного профиля через официальную CLI-команду.
pub async fn check_harness_auth(profile: &HarnessProfile) -> HarnessAuthInfo {
    let kind = profile.resolved_kind();
    let Some(bin) = resolve_harness_binary(profile) else {
        return HarnessAuthInfo {
            status: HarnessAuthStatus::NotInstalled,
            account: None,
            detail: Some(kind.install_hint().to_string()),
        };
    };

    match kind {
        HarnessKind::Codex => {
            let mut cmd =
                build_profile_cli_command(&bin, profile, &["login".into(), "status".into()]);
            cmd.stdin(Stdio::null());
            match tokio::time::timeout(Duration::from_secs(6), cmd.output()).await {
                Ok(Ok(out)) => {
                    let mut info = parse_codex_auth_status(
                        &String::from_utf8_lossy(&out.stdout),
                        &String::from_utf8_lossy(&out.stderr),
                        out.status.success(),
                    );
                    if info.status == HarnessAuthStatus::Authenticated {
                        if let Some(tel) = read_codex_rollout_telemetry_for_profile(profile, None) {
                            if let Some(q) = tel.quota {
                                if let Some(plan) = q.plan {
                                    let base = info
                                        .account
                                        .take()
                                        .unwrap_or_else(|| "ChatGPT".to_string());
                                    info.account = Some(if base.contains(&plan) {
                                        base
                                    } else {
                                        format!("{base} · {plan}")
                                    });
                                }
                                if let Some(sum) = summarize_quota_windows(&q.windows) {
                                    info.detail = Some(sum);
                                }
                            }
                        }
                    }
                    info
                }
                _ => HarnessAuthInfo {
                    status: HarnessAuthStatus::Unknown,
                    account: None,
                    detail: Some("Не удалось проверить статус Codex".into()),
                },
            }
        }
        HarnessKind::ClaudeCode => {
            let mut cmd = build_profile_cli_command(
                &bin,
                profile,
                &["auth".into(), "status".into(), "--json".into()],
            );
            cmd.stdin(Stdio::null());
            match tokio::time::timeout(Duration::from_secs(6), cmd.output()).await {
                Ok(Ok(out)) => {
                    let stdout = String::from_utf8_lossy(&out.stdout);
                    if let Some(parsed) = parse_claude_auth_status_json(&stdout) {
                        parsed
                    } else if out.status.success() {
                        HarnessAuthInfo {
                            status: HarnessAuthStatus::Authenticated,
                            account: Some("Claude".into()),
                            detail: None,
                        }
                    } else {
                        HarnessAuthInfo {
                            status: HarnessAuthStatus::Unauthenticated,
                            account: None,
                            detail: Some("Не авторизован".into()),
                        }
                    }
                }
                _ => HarnessAuthInfo {
                    status: HarnessAuthStatus::Unknown,
                    account: None,
                    detail: Some("Не удалось проверить статус Claude Code".into()),
                },
            }
        }
        HarnessKind::Antigravity => {
            // 1. Быстрая официальная проверка `agy login --status` (возвращает email/статус)
            let mut status_cmd =
                build_profile_cli_command(&bin, profile, &["login".into(), "--status".into()]);
            status_cmd.stdin(Stdio::null());
            let status_out =
                tokio::time::timeout(Duration::from_secs(6), status_cmd.output()).await;

            let mut status_email: Option<String> = None;
            let mut status_line: Option<String> = None;
            let mut status_signed_in: Option<bool> = None;
            if let Ok(Ok(out)) = status_out {
                let s_out = strip_ansi(&String::from_utf8_lossy(&out.stdout));
                let s_err = strip_ansi(&String::from_utf8_lossy(&out.stderr));
                let combined = format!("{s_out}\n{s_err}");
                status_email = extract_first_email(&combined);
                status_line = s_out
                    .lines()
                    .map(str::trim)
                    .find(|l| !l.is_empty())
                    .map(ToString::to_string);
                let low = combined.to_ascii_lowercase();
                if low.contains("not signed in") || low.contains("please sign in") {
                    status_signed_in = Some(false);
                } else if out.status.success() {
                    status_signed_in = Some(true);
                }
            }

            if status_signed_in == Some(false) {
                return HarnessAuthInfo {
                    status: HarnessAuthStatus::Unauthenticated,
                    account: None,
                    detail: Some("Требуется вход в Antigravity".into()),
                };
            }

            // 2. Подтягиваем квоты/тариф через `agy usage --json`
            let mut cmd =
                build_profile_cli_command(&bin, profile, &["usage".into(), "--json".into()]);
            cmd.stdin(Stdio::null());
            match tokio::time::timeout(Duration::from_secs(8), cmd.output()).await {
                Ok(Ok(out)) => {
                    let stdout = strip_ansi(&String::from_utf8_lossy(&out.stdout));
                    let stderr = strip_ansi(&String::from_utf8_lossy(&out.stderr));
                    let combined_lower = format!("{stdout}\n{stderr}").to_ascii_lowercase();
                    if combined_lower.contains("please sign in")
                        || combined_lower.contains("not signed in")
                        || combined_lower.contains("unauthenticated")
                    {
                        HarnessAuthInfo {
                            status: HarnessAuthStatus::Unauthenticated,
                            account: None,
                            detail: Some("Требуется вход в Antigravity".into()),
                        }
                    } else if let Some(mut q) = parse_agy_usage_json(&stdout) {
                        q.harness_id = profile.id.clone();
                        q.harness_name = profile.name.clone();
                        let plan = q.plan.clone();
                        let summary = summarize_quota_windows(&q.windows);
                        record_live_harness_quota(q);
                        let saved_label = read_saved_account_label(&profile.id);
                        let account = match (status_email.or(saved_label), plan, status_line) {
                            (Some(em), Some(pl), _) => Some(format!("{em} ({pl})")),
                            (Some(em), None, _) => Some(em),
                            (None, Some(pl), _) => Some(format!("Google · {pl}")),
                            (None, None, Some(line)) => Some(line),
                            (None, None, None) => Some("Google / Antigravity".into()),
                        };
                        HarnessAuthInfo {
                            status: HarnessAuthStatus::Authenticated,
                            account,
                            detail: summary,
                        }
                    } else if out.status.success() || status_signed_in == Some(true) {
                        HarnessAuthInfo {
                            status: HarnessAuthStatus::Authenticated,
                            account: status_email
                                .or(status_line)
                                .or_else(|| Some("Google / Antigravity".into())),
                            detail: None,
                        }
                    } else {
                        HarnessAuthInfo {
                            status: HarnessAuthStatus::Unauthenticated,
                            account: None,
                            detail: stderr.lines().next().map(ToString::to_string),
                        }
                    }
                }
                _ => {
                    if status_signed_in == Some(true) {
                        HarnessAuthInfo {
                            status: HarnessAuthStatus::Authenticated,
                            account: status_email
                                .or(status_line)
                                .or_else(|| Some("Google / Antigravity".into())),
                            detail: None,
                        }
                    } else {
                        HarnessAuthInfo {
                            status: HarnessAuthStatus::Unknown,
                            account: None,
                            detail: Some("Таймаут проверки Antigravity".into()),
                        }
                    }
                }
            }
        }
        HarnessKind::Opencode => {
            let mut cmd = build_profile_cli_command(
                &bin,
                profile,
                &[
                    "auth".into(),
                    "list".into(),
                    "--format".into(),
                    "json".into(),
                ],
            );
            cmd.stdin(Stdio::null());
            if let Ok(Ok(out)) = tokio::time::timeout(Duration::from_secs(12), cmd.output()).await {
                if out.status.success() {
                    if let Some(info) = opencode_auth(&out.stdout) {
                        return info;
                    }
                }
            }
            HarnessAuthInfo { status: HarnessAuthStatus::Unknown, account: None,
                detail: Some("Не удалось проверить статус. Нужен OpenCode 2 с поддержкой auth list --format json.".into()) }
        }
        HarnessKind::Pi => {
            let mut cmd = build_profile_cli_command(&bin, profile, &["--list-models".into()]);
            cmd.stdin(Stdio::null());
            match tokio::time::timeout(Duration::from_secs(8), cmd.output()).await {
                Ok(Ok(out)) => {
                    let stdout = String::from_utf8_lossy(&out.stdout);
                    let models = parse_pi_models_output(&stdout);
                    if !models.is_empty() {
                        HarnessAuthInfo {
                            status: HarnessAuthStatus::Authenticated,
                            account: Some(format!("Готово моделей: {}", models.len())),
                            detail: None,
                        }
                    } else {
                        HarnessAuthInfo {
                            status: HarnessAuthStatus::Unauthenticated,
                            account: None,
                            detail: Some("Нет авторизованных провайдеров в профиле pi".into()),
                        }
                    }
                }
                _ => HarnessAuthInfo {
                    status: HarnessAuthStatus::Unknown,
                    account: None,
                    detail: Some("Не удалось проверить статус pi".into()),
                },
            }
        }
    }
}

/// Запускает официальный вход в аккаунт для изолированного профиля harness'а.
/// - Для `Antigravity` запускает `agy login --no-browser` с файловым хранилищем токенов (`SSH_CONNECTION`),
///   чтобы `agy` никогда не открывал браузер с подменённым `USERPROFILE` и не писал в общий Windows Credential Manager;
///   ReTR сам открывает полученный OAuth URL в реальном браузере пользователя и передаёт вставленный код через `stdin_rx`.
/// - `ClaudeCode` сам открывает браузер и обычно завершает вход через `localhost`; если страница вместо этого
///   показала код, он вставляется в ReTR и тоже передаётся через `stdin_rx`.
/// - Для `Codex` / `ClaudeCode` (и `Pi` с указанным `provider_arg`) запускает команду входа напрямую
///   с изолированными env и стримит строки/URL в `on_output`.
/// - Для интерактивных TUI-мастеров (`Opencode` и `Pi` без указанного провайдера) открывает
///   системное окно терминала через `.cmd`-скрипт без ошибок экранирования кавычек.
pub async fn run_harness_login<F>(
    profile: &HarnessProfile,
    provider_arg: Option<&str>,
    stdin_rx: Option<tokio::sync::mpsc::Receiver<String>>,
    on_output: F,
    cancel: CancellationToken,
) -> Result<HarnessAuthInfo, String>
where
    F: Fn(String, Option<String>, bool) + Send + Sync + 'static,
{
    let kind = profile.resolved_kind();
    let bin = resolve_harness_binary(profile).ok_or_else(|| {
        format!(
            "CLI-бинарник для «{}» не найден. {}",
            profile.name,
            kind.install_hint()
        )
    })?;
    let dir = harness_profile_dir(&profile.id);
    ensure_profile_dir(kind, &dir)?;

    let clean_prov = provider_arg.map(str::trim).filter(|s| !s.is_empty());

    // Интерактивный TUI в отдельном терминале для OpenCode и pi (если провайдер не указан)
    if matches!(kind, HarnessKind::Opencode) || (kind == HarnessKind::Pi && clean_prov.is_none()) {
        spawn_interactive_login_terminal(&bin, profile, &dir, false)?;
        on_output(
            if kind == HarnessKind::Pi {
                "Открыто окно терминала с pi. Введите в нём /login, выберите провайдера и завершите вход, затем нажмите «Проверить»."
            } else {
                "Открыто окно терминала для входа в изолированный профиль ReTR. Завершите вход в окне и нажмите «Проверить»."
            }
            .into(),
            None,
            false,
        );
        return Ok(check_harness_auth(profile).await);
    }

    let needs_code_input = kind.login_accepts_code();
    let args: Vec<String> = match kind {
        HarnessKind::Codex => vec!["login".into()],
        HarnessKind::ClaudeCode => vec!["auth".into(), "login".into()],
        HarnessKind::Antigravity => vec!["login".into(), "--no-browser".into()],
        HarnessKind::Pi => vec![
            "auth".into(),
            "login".into(),
            clean_prov.unwrap_or("anthropic").to_string(),
        ],
        HarnessKind::Opencode => vec!["auth".into(), "login".into()],
    };

    let mut cmd = build_profile_cli_command(&bin, profile, &args);
    if !needs_code_input {
        cmd.stdin(Stdio::null());
    }
    let mut child = cmd
        .spawn()
        .map_err(|e| format!("не удалось запустить вход для «{}»: {e}", profile.name))?;

    let stdin_task = if needs_code_input {
        let child_stdin = child.stdin.take();
        let mut rx = stdin_rx;
        Some(tokio::spawn(async move {
            if let (Some(mut writer), Some(ref mut rx)) = (child_stdin, &mut rx) {
                while let Some(code) = rx.recv().await {
                    let line = format!("{}\n", normalize_login_code(kind, &code));
                    if writer.write_all(line.as_bytes()).await.is_err() {
                        break;
                    }
                    let _ = writer.flush().await;
                }
            }
        }))
    } else {
        None
    };

    on_output(
        if kind == HarnessKind::Antigravity {
            format!(
                "Запрашиваю ссылку входа Google для изолированного профиля «{}»…",
                profile.name
            )
        } else {
            format!(
                "Запущен вход для «{}» (изолированный профиль). Подтвердите вход в браузере…",
                profile.name
            )
        },
        None,
        false,
    );

    let on_output = std::sync::Arc::new(on_output);
    let captured_email: std::sync::Arc<Mutex<Option<String>>> =
        std::sync::Arc::new(Mutex::new(None));
    let last_error: std::sync::Arc<Mutex<Option<String>>> = std::sync::Arc::new(Mutex::new(None));
    let stdout = child.stdout.take();
    let stderr = child.stderr.take();
    let code_hint = if kind == HarnessKind::ClaudeCode {
        "Войдите в аккаунт Claude в открывшемся браузере. Обычно вход завершается сам. Если страница показала код, вставьте его ниже:"
    } else {
        "Ссылка входа открыта в вашем основном браузере. Войдите в нужный Google-аккаунт, скопируйте код авторизации (или полный URL страницы) и вставьте его ниже:"
    };

    let cb_out = on_output.clone();
    let email_out = captured_email.clone();
    let out_task = tokio::spawn(async move {
        if let Some(s) = stdout {
            let mut lines = BufReader::new(s).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                let clean = strip_ansi(&line).trim().to_string();
                if !clean.is_empty() {
                    if let Some(em) = extract_first_email(&clean) {
                        if let Ok(mut g) = email_out.lock() {
                            *g = Some(em);
                        }
                    }
                    let url = extract_first_url(&clean);
                    if needs_code_input && url.is_some() {
                        cb_out(code_hint.into(), url, true);
                    } else if needs_code_input && is_login_prompt_noise(&clean) {
                        // Заменяем сырые английские подсказки CLI нашей локализованной подсказкой выше.
                    } else {
                        cb_out(clean, url, false);
                    }
                }
            }
        }
    });

    let cb_err = on_output.clone();
    let email_err = captured_email.clone();
    let last_error_task = last_error.clone();
    let err_task = tokio::spawn(async move {
        if let Some(s) = stderr {
            let mut lines = BufReader::new(s).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                let clean = strip_ansi(&line).trim().to_string();
                if !clean.is_empty() && !clean.starts_with("WARNING:") {
                    if let Some(em) = extract_first_email(&clean) {
                        if let Ok(mut g) = email_err.lock() {
                            *g = Some(em);
                        }
                    }
                    let url = extract_first_url(&clean);
                    let ask_input = needs_code_input && url.is_some();
                    if let Ok(mut g) = last_error_task.lock() {
                        *g = Some(clean.clone());
                    }
                    cb_err(clean, url, ask_input);
                }
            }
        }
    });

    let wait_res = tokio::select! {
        _ = cancel.cancelled() => {
            if let Some(t) = stdin_task {
                t.abort();
            }
            let _ = child.kill().await;
            let _ = out_task.await;
            let _ = err_task.await;
            return Err("Вход отменён пользователем".into());
        }
        status = tokio::time::timeout(Duration::from_secs(300), child.wait()) => {
            if let Some(t) = stdin_task {
                t.abort();
            }
            match status {
                Ok(Ok(s)) => Ok(s),
                Ok(Err(e)) => Err(format!("ошибка процесса входа: {e}")),
                Err(_) => {
                    let _ = child.kill().await;
                    Err("Таймаут ожидания входа (5 минут)".into())
                }
            }
        }
    };

    let _ = out_task.await;
    let _ = err_task.await;

    let status = wait_res?;
    if let Ok(g) = captured_email.lock() {
        if let Some(ref em) = *g {
            save_account_label(&profile.id, em);
        }
    }
    let mut auth = check_harness_auth(profile).await;
    if auth.status == HarnessAuthStatus::Authenticated && auth.account.is_none() {
        if let Ok(g) = captured_email.lock() {
            if let Some(ref em) = *g {
                auth.account = Some(em.clone());
            }
        }
    }
    if !status.success() && auth.status != HarnessAuthStatus::Authenticated {
        let last_error = last_error.lock().ok().and_then(|g| g.clone());
        return Err(describe_login_failure(
            &profile.name,
            status.code().unwrap_or(-1),
            last_error.as_deref(),
        ));
    }
    Ok(auth)
}

/// Генерирует чистый Windows `.cmd`-скрипт запуска интерактивного входа (без багов экранирования `\"` в `cmd.exe /K`).
#[cfg_attr(not(windows), allow(dead_code))]
fn render_windows_login_cmd_script(
    binary: &Path,
    cli_args: &str,
    title: &str,
    envs: &[(String, String)],
    unset_keys: &[&str],
) -> String {
    let clean_title = title
        .replace(['"', '&', '|', '<', '>', '^', '%'], " ")
        .trim()
        .to_string();
    let mut script = String::new();
    script.push_str("@echo off\r\n");
    script.push_str("chcp 65001 >nul\r\n");
    script.push_str(&format!("title {clean_title}\r\n"));
    for key in unset_keys {
        script.push_str(&format!("set \"{key}=\"\r\n"));
    }
    for (k, v) in envs {
        let safe_val = v.replace('%', "%%");
        script.push_str(&format!("set \"{k}={safe_val}\"\r\n"));
    }
    let safe_bin = binary.to_string_lossy().replace('%', "%%");
    let safe_args = cli_args.replace('%', "%%");
    // `call` обязателен: если `binary` — это `.cmd`/`.bat` (например `pi.cmd`), без `call`
    // интерпретатор не вернётся на строку `pause` и окно закроется мгновенно.
    if safe_args.trim().is_empty() {
        script.push_str(&format!("call \"{safe_bin}\"\r\n"));
    } else {
        script.push_str(&format!("call \"{safe_bin}\" {safe_args}\r\n"));
    }
    script.push_str("echo.\r\n");
    script.push_str("pause\r\n");
    script
}

fn spawn_interactive_login_terminal(
    binary: &Path,
    profile: &HarnessProfile,
    dir: &Path,
    logout: bool,
) -> Result<(), String> {
    let kind = profile.resolved_kind();
    let envs = profile_env_vars_for_dir(kind, dir);
    let unset_keys: Vec<&str> = stripped_env_keys(kind).collect();
    let cli_args = match kind {
        HarnessKind::Opencode if logout => "--standalone auth logout".to_string(),
        HarnessKind::Opencode => "--standalone auth login".to_string(),
        HarnessKind::Pi => format!("--agent-dir \"{}\"", dir.display()),
        HarnessKind::Codex => "login".to_string(),
        HarnessKind::ClaudeCode => "auth login".to_string(),
        HarnessKind::Antigravity => "login --no-browser".to_string(),
    };

    #[cfg(windows)]
    {
        let title = format!("ReTR Login - {}", profile.name);
        let script_content =
            render_windows_login_cmd_script(binary, &cli_args, &title, &envs, &unset_keys);
        let script_path = dir.join("retr-login.cmd");
        std::fs::write(&script_path, script_content).map_err(|e| {
            format!(
                "не удалось создать скрипт входа {}: {e}",
                script_path.display()
            )
        })?;
        let mut cmd = std::process::Command::new("cmd.exe");
        cmd.args(["/C", "start", "", &script_path.to_string_lossy()]);
        cmd.spawn()
            .map_err(|e| format!("не удалось открыть окно терминала: {e}"))?;
        Ok(())
    }

    #[cfg(target_os = "macos")]
    {
        let mut env_prefix = String::new();
        if !unset_keys.is_empty() {
            env_prefix.push_str("env ");
            for key in unset_keys {
                env_prefix.push_str(&format!("-u {key} "));
            }
        }
        for (k, v) in envs {
            env_prefix.push_str(&format!("{k}='{}' ", v.replace('\'', "'\\''")));
        }
        let script_cmd = format!("{env_prefix}'{}' {cli_args}", binary.display());
        let apple_script = format!(
            "tell application \"Terminal\" to do script \"{}\"",
            script_cmd.replace('\\', "\\\\").replace('"', "\\\"")
        );
        std::process::Command::new("osascript")
            .args(["-e", &apple_script])
            .spawn()
            .map_err(|e| format!("не удалось открыть Terminal.app: {e}"))?;
        Ok(())
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let mut cmd = std::process::Command::new("x-terminal-emulator");
        cmd.args(["-e", &format!("'{}' {cli_args}", binary.display())]);
        for key in unset_keys {
            cmd.env_remove(key);
        }
        for (k, v) in envs {
            cmd.env(k, v);
        }
        cmd.spawn()
            .map_err(|e| format!("не удалось открыть терминал: {e}"))?;
        Ok(())
    }
}

/// Выход из аккаунта строго внутри изолированного профиля ReTR (системный CLI на ПК не затрагивается).
pub async fn run_harness_logout(profile: &HarnessProfile) -> Result<HarnessAuthInfo, String> {
    let kind = profile.resolved_kind();
    let dir = harness_profile_dir(&profile.id);
    if kind == HarnessKind::Opencode {
        let bin =
            resolve_harness_binary(profile).ok_or_else(|| "OpenCode не найден".to_string())?;
        ensure_profile_dir(kind, &dir)?;
        spawn_interactive_login_terminal(&bin, profile, &dir, true)?;
        return Ok(HarnessAuthInfo {
            status: HarnessAuthStatus::Unknown,
            account: None,
            detail: Some("Завершите выход в терминале и нажмите «Проверить».".into()),
        });
    }
    clear_live_harness_quota(&profile.id);
    clear_saved_account_label(&profile.id);

    if let Some(bin) = resolve_harness_binary(profile) {
        let args: Option<Vec<String>> = match kind {
            HarnessKind::Codex => Some(vec!["logout".into()]),
            HarnessKind::ClaudeCode => Some(vec!["auth".into(), "logout".into()]),
            HarnessKind::Antigravity => Some(vec!["logout".into()]),
            HarnessKind::Opencode => None,
            HarnessKind::Pi => None,
        };
        if let Some(args) = args {
            let mut cmd = build_profile_cli_command(&bin, profile, &args);
            cmd.stdin(Stdio::null());
            let _ = tokio::time::timeout(Duration::from_secs(10), cmd.output()).await;
        }
    }

    // Для `pi` (где logout может требовать интерактивного выбора провайдера)
    // очищаем auth-файл строго внутри изолированного каталога профиля ReTR.
    if kind == HarnessKind::Pi {
        let _ = std::fs::remove_file(dir.join("auth.json"));
    }

    Ok(check_harness_auth(profile).await)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_harnesses_cover_all_five_and_merge_preserves_custom() {
        let defs = default_harness_profiles();
        assert_eq!(defs.len(), 5);
        assert!(defs.iter().all(|p| p.strict_isolation));

        let mut custom = defs[2].clone();
        custom.default_model = "opus".into();
        custom.strict_isolation = false;
        let merged = merge_with_default_harnesses(&[custom]);
        assert_eq!(merged.len(), 5);
        let cc = merged.iter().find(|p| p.id == "claude_code").unwrap();
        assert_eq!(cc.default_model, "opus");
        assert!(!cc.strict_isolation);
    }

    #[test]
    fn parses_versions_npm_shims_and_pi_codex_claude_model_catalogs() {
        assert_eq!(
            extract_version_token("opencode v2.3.2\n"),
            Some("2.3.2".into())
        );
        assert_eq!(
            extract_version_token("codex-cli 0.174.0"),
            Some("0.174.0".into())
        );
        assert_eq!(
            extract_version_token("2.1.339 (Claude Code)"),
            Some("2.1.339".into())
        );
        assert_eq!(
            extract_version_token("\x1b[32m1.8.0\x1b[0m"),
            Some("1.8.0".into())
        );

        let shim = r#"@ECHO off
"%_prog%"  "%dp0%\node_modules\@earendil-works\pi-coding-agent\dist\bundle\cli.js" %*"#;
        assert_eq!(
            extract_npm_shim_js_rel(shim).as_deref(),
            Some(r"node_modules\@earendil-works\pi-coding-agent\dist\bundle\cli.js")
        );

        let pi_out = "[llama-cpp] failed\nprovider  model                          context  max-out  thinking  images\nstrata    qwen4-35b-a3b-gsq-rco-q2_k_xl  262.1K   16.4K    yes       yes\nlocal     plain-model                    128K     4K       no        no\nopenrouter  deepseek/chat                 64K      4K       no        no\n";
        let mut pi_models = parse_pi_models_output(pi_out);
        assert_eq!(pi_models.pop().unwrap().id, "openrouter/deepseek/chat");
        assert!(parse_pi_models_output(
            "No models available. Use /login to log into a provider. See:\n  /usr/lib/pi/docs/providers.md\n"
        )
        .is_empty());
        assert_eq!(pi_models.len(), 2);
        assert_eq!(pi_models[0].id, "strata/qwen4-35b-a3b-gsq-rco-q2_k_xl");
        assert_eq!(pi_models[0].context_limit, Some(262_100));
        assert_eq!(pi_models[0].supports_reasoning, Some(true));
        assert_eq!(pi_models[0].reasoning_levels.len(), 7);
        assert_eq!(pi_models[1].id, "local/plain-model");
        assert_eq!(pi_models[1].supports_reasoning, Some(false));
        assert!(pi_models[1].reasoning_levels.is_empty());

        let agy_out = "\
gemini-4-neon-high               Gemini 4 Neon (High)
gemini-4-neon-xhigh              Gemini 4 Neon (XHigh)
gemini-4-neon-medium             Gemini 4 Neon (Medium)
gemini-4-neon-low                Gemini 4 Neon (Low)
gemini-pro-orchestrator-neon     Orchestrator (Neon)
gemini-pro-orchestrator          Orchestrator (Carbon)
claude-opus-5-5-low              Claude Opus 5.5 (Low)
claude-opus-5-5-high             Claude Opus 5.5 (High)
";
        let agy_models = parse_agy_models_output(agy_out);
        assert_eq!(agy_models.len(), 4);
        assert_eq!(agy_models[0].id, "gemini-4-neon");
        assert_eq!(agy_models[0].display_name.as_deref(), Some("Gemini 4 Neon"));
        assert_eq!(agy_models[0].default_reasoning, Some(Reasoning::High));
        let neon_levels: Vec<(Reasoning, Option<&str>)> = agy_models[0]
            .reasoning_levels
            .iter()
            .map(|o| (o.value, o.model_id_override.as_deref()))
            .collect();
        assert_eq!(
            neon_levels,
            vec![
                (Reasoning::Low, Some("gemini-4-neon-low")),
                (Reasoning::Medium, Some("gemini-4-neon-medium")),
                (Reasoning::High, Some("gemini-4-neon-high")),
                (Reasoning::Xhigh, Some("gemini-4-neon-xhigh")),
            ]
        );
        assert_eq!(agy_models[1].id, "gemini-pro-orchestrator-neon");
        assert_eq!(
            agy_models[1].display_name.as_deref(),
            Some("Orchestrator (Neon)")
        );
        assert_eq!(agy_models[1].supports_reasoning, Some(false));
        assert_eq!(agy_models[3].id, "claude-opus-5-5");
        assert_eq!(agy_models[3].reasoning_levels.len(), 2);
        assert_eq!(agy_models[3].default_reasoning, Some(Reasoning::High));

        let base = std::env::temp_dir().join(format!("retr_harness_test_{}", std::process::id()));
        let codex_tmp = base.join("codex");
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&codex_tmp).unwrap();
        std::fs::write(
            codex_tmp.join("config.toml"),
            "model = \"gpt-6.1-sol\"\n[tui]\n",
        )
        .unwrap();
        std::fs::write(
            codex_tmp.join("models_cache.json"),
            r#"{"models":[{"slug":"gpt-6.2-sol","display_name":"GPT-6.2-Sol","context_window":500000,"default_reasoning_level":"low","supported_reasoning_levels":[{"effort":"low","description":"Fast"},{"effort":"ultra","description":"Deep"}],"visibility":"list"},{"slug":"gpt-hidden","visibility":"hide"},{"slug":"gpt-6.1-sol","display_name":"GPT-6.1-Sol","context_window":272000,"visibility":"list"}]}"#,
        )
        .unwrap();
        let codex_models = read_codex_models_from_dir(&codex_tmp);
        assert_eq!(codex_models.len(), 2);
        assert_eq!(codex_models[0].id, "gpt-6.1-sol");
        assert_eq!(codex_models[0].context_limit, Some(272_000));
        assert_eq!(codex_models[1].id, "gpt-6.2-sol");
        assert_eq!(codex_models[1].default_reasoning, Some(Reasoning::Low));
        assert_eq!(codex_models[1].reasoning_levels.len(), 2);
        assert_eq!(codex_models[1].reasoning_levels[1].value, Reasoning::Ultra);

        let claude_tmp = base.join("claude");
        let cat_dir = claude_tmp.join("cache").join("model-catalog");
        std::fs::create_dir_all(&cat_dir).unwrap();
        std::fs::write(
            cat_dir.join("abc-cc.json"),
            r#"{"catalog":{"state":{"model":"claude-sonnet-5-5"},"config":{"models":[{"id":"claude-opus-5-5","name":"Opus 5.5","section":"main","disabled":true,"badge":{"message":"Pro"},"runtime":{"max_input_tokens":1000000,"effort_levels":["low","high","max"],"default_effort":"high"}},{"id":"claude-sonnet-5-5","name":"Sonnet 5.5","section":"main","runtime":{"max_input_tokens":1000000,"effort_levels":["low","medium","high","xhigh","max"],"default_effort":"medium"}},{"id":"claude-haiku-4-5","name":"Haiku 4.5","section":"overflow","runtime":{"max_input_tokens":200000}}]}}}"#,
        )
        .unwrap();
        let claude_models = read_claude_models_from_dir(&claude_tmp);
        assert_eq!(claude_models.len(), 3);
        assert_eq!(claude_models[0].id, "claude-sonnet-5-5");
        assert_eq!(claude_models[0].display_name.as_deref(), Some("Sonnet 5.5"));
        assert!(!claude_models[0].disabled);
        assert_eq!(claude_models[0].reasoning_levels.len(), 5);
        assert_eq!(claude_models[1].id, "claude-haiku-4-5");
        assert_eq!(claude_models[1].supports_reasoning, Some(false));
        assert_eq!(claude_models[2].id, "claude-opus-5-5");
        assert!(claude_models[2].disabled);
        assert_eq!(claude_models[2].badge.as_deref(), Some("Pro"));
        assert!(!claude_models.iter().any(|m| m.id == "sonnet"));

        // Парсер локальной телеметрии и квот Codex (из rollout JSONL)
        let codex_line = r#"{"type":"event_msg","payload":{"type":"token_count","info":{"last_token_usage":{"total_tokens":48366},"model_context_window":828400},"rate_limits":{"plan_type":"plus","primary":{"used_percent":3.0,"window_minutes":300,"resets_at":1796777769},"secondary":{"used_percent":12.0,"window_minutes":10080,"resets_at":1796930336}}}}"#;
        let tel = parse_codex_token_count_line(codex_line, 1000).unwrap();
        assert_eq!(tel.last_context_tokens, Some(48_366));
        assert_eq!(tel.model_context_window, Some(828_400));
        let q = tel.quota.unwrap();
        assert_eq!(q.plan.as_deref(), Some("Plus"));
        assert_eq!(q.windows.len(), 2);
        assert_eq!(q.windows[0].label, "5ч лимит");
        assert_eq!(q.windows[0].used_percent, Some(3.0));
        assert_eq!(q.windows[1].label, "7д лимит");
        assert_eq!(q.windows[1].used_percent, Some(12.0));

        // Парсер реального JSON `agy usage --json` (`command.data.groups[].buckets[]`)
        let agy_q = parse_agy_usage_json(
            r#"{"status":"SUCCESS","command":{"name":"usage","data":{"groups":[{"name":"Gemini Models","buckets":[{"id":"gemini-weekly","window":"weekly","remaining_fraction":0.22,"reset_time":"2026-12-13T12:21:56Z"},{"id":"gemini-5h","window":"5h","remaining_fraction":0.38,"reset_time":"2026-12-08T23:24:00Z"}]},{"name":"Claude and GPT models","buckets":[{"id":"3p-weekly","window":"weekly","remaining_fraction":1,"reset_time":"1970-01-01T00:00:00Z"},{"id":"3p-5h","window":"5h","remaining_fraction":1,"reset_time":"1970-01-01T00:00:00Z"}]}]}}}"#,
        )
        .unwrap();
        assert_eq!(agy_q.windows.len(), 4);
        assert_eq!(agy_q.windows[0].label, "Gemini · 5ч");
        assert!((agy_q.windows[0].used_percent.unwrap() - 62.0).abs() < 0.01);
        assert!(agy_q.windows[0].resets_at.is_some());
        assert_eq!(agy_q.windows[1].label, "Gemini · 7д");
        assert!((agy_q.windows[1].used_percent.unwrap() - 78.0).abs() < 0.01);
        assert_eq!(agy_q.windows[2].label, "Claude/GPT · 5ч");
        assert_eq!(agy_q.windows[2].used_percent, Some(0.0));
        assert_eq!(agy_q.windows[2].resets_at, None);

        let _ = std::fs::remove_dir_all(&base);
    }

    #[tokio::test]
    #[ignore = "live local CLI smoke check"]
    async fn live_detect_and_list_models_smoke() {
        let detected = detect_harnesses(&[]).await;
        for h in &detected {
            println!(
                "HARNESS {} | installed={} | version={:?} | path={:?}",
                h.id, h.installed, h.version, h.binary_path
            );
            let prof = default_harness_profiles()
                .into_iter()
                .find(|p| p.id == h.id)
                .unwrap();
            match list_harness_models(&prof).await {
                Ok(models) => {
                    let preview: Vec<String> = models
                        .iter()
                        .take(10)
                        .map(|m| {
                            format!(
                                "{} (name={:?}, disabled={}, badge={:?}, levels={})",
                                m.id,
                                m.display_name,
                                m.disabled,
                                m.badge,
                                m.reasoning_levels.len()
                            )
                        })
                        .collect();
                    println!("  MODELS ({}): {:?}", models.len(), preview);
                }
                Err(e) => println!("  MODELS ERR: {e}"),
            }
        }
    }

    #[test]
    fn opencode_catalog_exposes_only_model_metadata() {
        let data = serde_json::json!([{"id":"demo","providerID":"mock","name":"Demo",
            "settings":{"apiKey":"not-for-ui"},"variants":[{"id":"low"},{"id":"high"},{"id":"unknown"}],
            "limit":{"context":8192}}, {"id":"other","providerID":"mock","enabled":false}]);
        let models = opencode_models(&data);
        assert_eq!(models[0].id, "mock/demo");
        assert_eq!(models[0].context_limit, Some(8192));
        assert_eq!(
            models[0]
                .reasoning_levels
                .iter()
                .map(|x| x.value)
                .collect::<Vec<_>>(),
            vec![Reasoning::Auto, Reasoning::Low, Reasoning::High]
        );
        assert!(models[1].disabled);
        assert_eq!(models[1].supports_reasoning, Some(false));
        assert!(!serde_json::to_string(&models)
            .unwrap()
            .contains("not-for-ui"));
        assert_eq!(
            opencode_auth(b"[]").unwrap().status,
            HarnessAuthStatus::Unauthenticated
        );
        assert!(opencode_auth(b"CLI startup failed").is_none());
        assert_eq!(
            opencode_auth(br#"[{"providerID":"mock","token":"not-for-ui"}]"#)
                .unwrap()
                .account
                .as_deref(),
            Some("mock")
        );
    }

    #[test]
    fn isolated_profile_env_and_auth_parsers_work_for_all_kinds() {
        assert_eq!(sanitize_profile_id("codex / work #2!"), "codex___work__2_");
        assert_eq!(sanitize_profile_id("   "), "default");

        let p_legacy = HarnessProfile {
            id: "antigravity".into(),
            name: "Antigravity".into(),
            kind: None,
            driver_kind: DriverKind::Acp,
            binary_override: None,
            default_model: String::new(),
            reasoning: Reasoning::Auto,
            extra_args: Vec::new(),
            strict_isolation: true,
        };
        assert_eq!(p_legacy.resolved_kind(), HarnessKind::Antigravity);

        let p_multi =
            HarnessProfile::from_kind(HarnessKind::Codex, "codex-alt-2", "Codex Запасной");
        assert_eq!(p_multi.resolved_kind(), HarnessKind::Codex);
        assert_eq!(p_multi.driver_kind, DriverKind::Codex);

        let fake_dir = PathBuf::from("/tmp/retr-test-prof");
        let codex_env = profile_env_vars_for_dir(HarnessKind::Codex, &fake_dir);
        assert_eq!(codex_env[0].0, "CODEX_HOME");

        let claude_env = profile_env_vars_for_dir(HarnessKind::ClaudeCode, &fake_dir);
        assert_eq!(claude_env[0].0, "CLAUDE_CONFIG_DIR");

        let agy_env = profile_env_vars_for_dir(HarnessKind::Antigravity, &fake_dir);
        assert!(agy_env.iter().any(|(k, _)| k == "ANTIGRAVITY_APP_DATA_DIR"));
        assert!(agy_env.iter().any(|(k, _)| k == "GEMINI_HOME"));
        assert!(agy_env
            .iter()
            .any(|(k, v)| k == "AGY_ACP_FORCE_FILE_STORAGE" && v == "1"));
        assert!(agy_env
            .iter()
            .any(|(k, v)| k == "SSH_CONNECTION" && !v.is_empty()));
        assert_eq!(
            extract_first_email("Signed in as alice.dev@gmail.com (Pro)"),
            Some("alice.dev@gmail.com".to_string())
        );

        let win_script = render_windows_login_cmd_script(
            Path::new(r"C:\Users\dev\scoop\shims\opencode.exe"),
            "--standalone auth login",
            "ReTR Login - OpenCode",
            &[("XDG_CONFIG_HOME".into(), r"C:\Users\dev\cfg".into())],
            &["OPENCODE_CONFIG", "OPENAI_API_KEY"],
        );
        assert!(win_script.contains(
            "call \"C:\\Users\\dev\\scoop\\shims\\opencode.exe\" --standalone auth login"
        ));
        assert!(!win_script.contains("\\\""));
        assert!(win_script.contains("set \"OPENCODE_CONFIG=\""));
        assert!(win_script.contains("set \"OPENAI_API_KEY=\""));
        assert!(win_script.contains("set \"XDG_CONFIG_HOME=C:\\Users\\dev\\cfg\""));

        let mut limits = HashMap::new();
        limits.insert("gpt-6.2-astra".to_string(), 272_000);
        let live_codex = parse_codex_model_list(
            serde_json::from_str::<Vec<Value>>(r#"[{"id":"gpt-hidden","hidden":true},{"id":"gpt-6.2-astra","displayName":"GPT-6.2-Astra","hidden":false,"isDefault":false,"defaultReasoningEffort":"low","supportedReasoningEfforts":[{"reasoningEffort":"low","description":"Fast"},{"reasoningEffort":"ultra","description":"Deep"}]},{"id":"gpt-6.2-sol","displayName":"GPT-6.2-Sol","hidden":false,"isDefault":true,"defaultReasoningEffort":"medium","supportedReasoningEfforts":[{"reasoningEffort":"medium"}]}]"#).unwrap().as_slice(),
            &limits,
        )
        .unwrap();
        assert_eq!(live_codex.len(), 2);
        assert_eq!(live_codex[0].id, "gpt-6.2-sol");
        assert_eq!(live_codex[0].context_limit, Some(500_000));
        assert_eq!(live_codex[1].id, "gpt-6.2-astra");
        assert_eq!(live_codex[1].context_limit, Some(272_000));
        assert_eq!(live_codex[1].reasoning_levels.len(), 2);

        let oc_env = profile_env_vars_for_dir(HarnessKind::Opencode, &fake_dir);
        assert!(oc_env
            .iter()
            .any(|(k, v)| k == "HOME" && Path::new(v).starts_with(&fake_dir)));
        assert!(oc_env
            .iter()
            .any(|(k, v)| k == "USERPROFILE" && Path::new(v).starts_with(&fake_dir)));
        assert!(oc_env
            .iter()
            .any(|(k, v)| k == "APPDATA" && Path::new(v).starts_with(&fake_dir)));
        assert!(oc_env
            .iter()
            .any(|(k, v)| k == "LOCALAPPDATA" && Path::new(v).starts_with(&fake_dir)));
        assert!(oc_env.iter().any(|(k, _)| k == "XDG_CONFIG_HOME"));
        assert!(oc_env.iter().any(|(k, _)| k == "XDG_DATA_HOME"));
        assert!(oc_env.iter().any(|(k, _)| k == "XDG_STATE_HOME"));
        assert!(oc_env.iter().any(|(k, _)| k == "XDG_CACHE_HOME"));

        let oc_profile = HarnessProfile::from_kind(HarnessKind::Opencode, "opencode-unit", "OC");
        let serve_cmd = build_profile_cli_command(
            Path::new("opencode.exe"),
            &oc_profile,
            &["serve".to_string()],
        );
        assert!(serve_cmd.as_std().get_args().eq(["serve"]));
        assert!(serve_cmd
            .as_std()
            .get_envs()
            .any(|(k, v)| k == "OPENAI_API_KEY" && v.is_none()));

        let auth_cmd = build_profile_cli_command(
            Path::new("opencode.exe"),
            &oc_profile,
            &[
                "auth".into(),
                "list".into(),
                "--format".into(),
                "json".into(),
            ],
        );
        let auth_args: Vec<String> = auth_cmd
            .as_std()
            .get_args()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        assert_eq!(
            auth_args,
            vec!["--standalone", "auth", "list", "--format", "json"]
        );
        assert!(resolve_harness_model_context_limit(&oc_profile, "unknown/model").is_none());

        let pi_env = profile_env_vars_for_dir(HarnessKind::Pi, &fake_dir);
        assert!(pi_env.iter().any(|(k, _)| k == "PI_CODING_AGENT_DIR"));
        assert!(pi_env
            .iter()
            .any(|(k, _)| k == "PI_CODING_AGENT_SESSION_DIR"));

        let cc_ok = parse_claude_auth_status_json(
            r#"{"loggedIn":true,"email":"alice@example.com","subscriptionType":"max","authMethod":"claude.ai"}"#,
        )
        .unwrap();
        assert_eq!(cc_ok.status, HarnessAuthStatus::Authenticated);
        assert_eq!(cc_ok.account.as_deref(), Some("alice@example.com (Max)"));

        let cc_no =
            parse_claude_auth_status_json(r#"{"loggedIn":false,"authMethod":"none"}"#).unwrap();
        assert_eq!(cc_no.status, HarnessAuthStatus::Unauthenticated);

        let cx_no = parse_codex_auth_status("Not logged in\n", "", false);
        assert_eq!(cx_no.status, HarnessAuthStatus::Unauthenticated);
        let cx_ok = parse_codex_auth_status("Logged in using ChatGPT\n", "", true);
        assert_eq!(cx_ok.status, HarnessAuthStatus::Authenticated);

        assert_eq!(
            extract_first_url("Open https://auth.openai.com/device?code=1234 in your browser."),
            Some("https://auth.openai.com/device?code=1234".to_string())
        );
    }

    #[test]
    fn claude_models_come_from_the_cli_with_versions_and_merge_with_the_cache() {
        let reply = |raw: &str| serde_json::from_str::<Value>(raw).unwrap();
        let raw = r#"{"models":[
            {"value":"default","resolvedModel":"claude-opus-5-6","displayName":"Default (recommended)","description":"Use the default model"},
            {"value":"opus","resolvedModel":"claude-opus-5-6","displayName":"Opus","description":"Opus 5.6 · For complex work · $4/$20","supportsEffort":true,"supportedEffortLevels":["low","high","max"]},
            {"value":"sonnet[1m]","resolvedModel":"claude-sonnet-4-6[1m]","displayName":"Sonnet (1M)","description":"For long sessions"},
            {"value":"custom","displayName":"Custom"}]}"#;
        let live = parse_claude_initialize_models(&reply(raw)).unwrap();
        let ids: Vec<_> = live.iter().map(|m| m.id.as_str()).collect();
        assert_eq!(ids, ["claude-opus-5-6", "claude-sonnet-4-6[1m]", "custom"]);
        assert_eq!(live[0].display_name.as_deref(), Some("Opus 5.6"));
        assert_eq!(live[0].context_limit, Some(1_000_000));
        assert_eq!(live[0].reasoning_levels.len(), 3);
        assert_eq!(live[1].display_name.as_deref(), Some("Sonnet (1M)"));
        assert_eq!(live[1].context_limit, Some(1_000_000));

        // Модель аккаунта, которой нет в списке отдельно, не теряется.
        let only_default = r#"{"models":[{"value":"default","resolvedModel":"claude-x"}]}"#;
        assert_eq!(
            parse_claude_initialize_models(&reply(only_default)).unwrap()[0].id,
            "claude-x"
        );
        assert!(parse_claude_initialize_models(&reply("{}")).is_none());

        let mut exact = HarnessModelInfo::simple("claude-opus-5-6");
        exact.context_limit = Some(777);
        let cached = vec![
            exact,
            HarnessModelInfo::simple("claude-opus-5-5"),
            HarnessModelInfo::simple("sonnet"),
        ];
        let merged = merge_claude_models(live, cached);
        let ids: Vec<_> = merged.iter().map(|m| m.id.as_str()).collect();
        assert_eq!(
            ids,
            [
                "claude-opus-5-6",
                "claude-sonnet-4-6[1m]",
                "custom",
                "claude-opus-5-5"
            ]
        );
        assert_eq!(merged[0].context_limit, Some(777));
    }

    #[test]
    fn only_really_old_versions_are_warned_about() {
        let warned = |kind: HarnessKind, v: &str| kind.version_warning(v).is_some();
        assert!(warned(HarnessKind::ClaudeCode, "2.1.279"));
        assert!(warned(HarnessKind::Codex, "0.155.9"));
        for v in ["2.1.280", "2.2.0", "3.0.1-beta", "", "unknown", "2.1"] {
            assert!(!warned(HarnessKind::ClaudeCode, v), "{v}");
        }
    }

    #[test]
    fn strict_codex_has_no_shell_and_no_web() {
        let mut profile = HarnessProfile::from_kind(HarnessKind::Codex, "codex-strict", "T");
        let args = |p: &HarnessProfile| {
            let cmd = build_profile_cli_command(Path::new("codex"), p, &["exec".into()]);
            let args: Vec<_> = cmd.as_std().get_args().map(|a| a.to_os_string()).collect();
            args
        };
        let off = [
            "features.shell_tool=false",
            "features.unified_exec=false",
            "features.view_image=false",
            "web_search=\"disabled\"",
        ];
        let strict = args(&profile);
        assert!(
            off.iter().all(|f| strict.iter().any(|a| a == f)),
            "{strict:?}"
        );
        profile.strict_isolation = false;
        let open = args(&profile);
        assert!(!off.iter().any(|f| open.iter().any(|a| a == f)), "{open:?}");
        let _ = std::fs::remove_dir_all(harness_profile_dir("codex-strict"));
    }

    #[test]
    fn provider_keys_from_the_system_do_not_reach_any_cli() {
        for kind in [
            HarnessKind::Antigravity,
            HarnessKind::ClaudeCode,
            HarnessKind::Codex,
            HarnessKind::Opencode,
            HarnessKind::Pi,
        ] {
            let profile = HarnessProfile::from_kind(kind, format!("env-test-{kind:?}"), "Env");
            let cmd = build_profile_cli_command(Path::new("cli"), &profile, &[]);
            let _ = std::fs::remove_dir_all(harness_profile_dir(&profile.id));
            for key in ["ANTHROPIC_API_KEY", "OPENAI_API_KEY", "GEMINI_API_KEY"] {
                assert!(
                    cmd.as_std()
                        .get_envs()
                        .any(|(k, v)| k == key && v.is_none()),
                    "{kind:?}: {key}"
                );
            }
        }
    }

    #[test]
    fn claude_login_code_is_taken_from_a_pasted_address() {
        let k = HarnessKind::ClaudeCode;
        assert_eq!(normalize_login_code(k, " abc#xyz \n"), "abc#xyz");
        assert_eq!(
            normalize_login_code(k, "https://example.com/callback?code=abc&state=xyz"),
            "abc#xyz"
        );
        // Адрес без кода и ввод для agy передаются как есть.
        for (kind, raw) in [
            (k, "https://example.com/callback?state=xyz"),
            (HarnessKind::Antigravity, "https://e.com/cb?code=a&state=b"),
        ] {
            assert_eq!(normalize_login_code(kind, raw), raw);
        }
    }

    /// Поддельный `claude`, который ведёт себя как настоящий: печатает ссылку, ждёт код на stdin
    /// и завершается с ошибкой, если код не подошёл.
    fn fake_claude(dir: &Path) -> PathBuf {
        std::fs::create_dir_all(dir).unwrap();
        #[cfg(windows)]
        let (name, body) = (
            "claude.cmd",
            concat!(
                "@echo off\r\n",
                "if \"%2\"==\"status\" goto status\r\n",
                "echo Opening browser to sign in...\r\n",
                "echo If the browser didn't open, visit:\r\n",
                "echo https://claude.ai/oauth/authorize?x\r\n",
                "set /p CODE=Paste code here if prompted: \r\n",
                "if \"%CODE%\"==\"good#state\" goto ok\r\n",
                "echo Couldn't log in: That code wasn't accepted. 1>&2\r\n",
                "exit /b 1\r\n",
                ":ok\r\n",
                "echo ok> \"%~dp0logged-in\"\r\n",
                "exit /b 0\r\n",
                ":status\r\n",
                "if exist \"%~dp0logged-in\" (echo {\"loggedIn\":true}) else (echo {\"loggedIn\":false})\r\n",
            ),
        );
        #[cfg(not(windows))]
        let (name, body) = (
            "claude",
            r#"#!/bin/sh
here=$(dirname "$0")
if [ "$2" = status ]; then
  if [ -e "$here/logged-in" ]; then echo '{"loggedIn":true}'; else echo '{"loggedIn":false}'; fi
  exit 0
fi
echo "Opening browser to sign in..."
echo "If the browser didn't open, visit:"
echo "https://claude.ai/oauth/authorize?x"
printf 'Paste code here if prompted > '
read -r code
if [ "$code" = "good#state" ]; then touch "$here/logged-in"; exit 0; fi
echo "Couldn't log in: That code wasn't accepted." >&2
exit 1
"#,
        );
        let path = dir.join(name);
        std::fs::write(&path, body).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        path
    }

    #[tokio::test]
    async fn claude_login_asks_for_a_code_and_passes_it_to_the_cli() {
        let id = format!("claude-login-test-{}", std::process::id());
        let dir = std::env::temp_dir().join(format!("retr_{id}"));
        let mut profile = HarnessProfile::from_kind(HarnessKind::ClaudeCode, &id, "Claude Test");
        profile.binary_override = Some(fake_claude(&dir).to_string_lossy().into_owned());

        let mut results = Vec::new();
        for code in ["bad", "https://example.com/callback?code=good&state=state"] {
            let (tx, rx) = tokio::sync::mpsc::channel(1);
            let events = std::sync::Arc::new(Mutex::new(Vec::new()));
            let seen = events.clone();
            let result = run_harness_login(
                &profile,
                None,
                Some(rx),
                move |line, url, needs_input| {
                    if needs_input {
                        assert_eq!(url.as_deref(), Some("https://claude.ai/oauth/authorize?x"));
                        tx.try_send(code.to_string()).unwrap();
                    }
                    seen.lock().unwrap().push((line, needs_input));
                },
                CancellationToken::new(),
            )
            .await;
            let events = events.lock().unwrap();
            assert_eq!(events.iter().filter(|(_, ask)| *ask).count(), 1);
            assert!(
                !events
                    .iter()
                    .any(|(l, _)| l.contains("Paste code") || l.contains("browser")),
                "сырые подсказки CLI: {events:?}"
            );
            results.push(result);
        }
        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::remove_dir_all(harness_profile_dir(&id));

        assert!(results[0].as_ref().unwrap_err().contains("Код не подошёл"));
        assert_eq!(
            results[1].as_ref().unwrap().status,
            HarnessAuthStatus::Authenticated
        );
        // Настоящий `claude` открывает браузер сам, `agy` — нет.
        assert!(!HarnessKind::ClaudeCode.login_needs_browser_open());
        assert!(HarnessKind::Antigravity.login_needs_browser_open());
    }

    #[test]
    fn codex_app_server_rate_limits_and_claude_plan_parsers_work_before_first_turn() {
        let raw = r#"{"jsonrpc":"2.0","id":2,"result":{"rateLimits":{"planType":"plus","primary":{"usedPercent":14,"windowDurationMins":300,"resetsAt":1800000000},"secondary":{"usedPercent":5,"windowDurationMins":10080,"resetsAt":1800500000},"credits":{"hasCredits":true,"unlimited":false,"balance":"12.50"}}}}"#;
        let reply = |raw: &str| serde_json::from_str::<Value>(raw).unwrap();
        let parsed = parse_codex_rate_limits_reply(&reply(raw), 1700000000).unwrap();
        assert_eq!(parsed.plan.as_deref(), Some("Plus"));
        assert_eq!(parsed.windows.len(), 3);
        assert_eq!(parsed.windows[0].label, "5ч лимит");
        assert_eq!(parsed.windows[0].used_percent, Some(14.0));
        assert_eq!(parsed.windows[1].label, "7д лимит");
        assert_eq!(parsed.windows[1].used_percent, Some(5.0));
        assert_eq!(parsed.windows[2].detail.as_deref(), Some("12.50"));

        let unauth = parse_codex_rate_limits_reply(
            &reply(r#"{"jsonrpc":"2.0","id":2,"error":{"code":-32000,"message":"Unauthorized: please login first"}}"#),
            1700000000,
        )
        .unwrap();
        assert!(unauth.windows.is_empty());
        assert!(unauth
            .note
            .as_deref()
            .unwrap_or("")
            .contains("Требуется вход"));

        assert_eq!(
            parse_claude_auth_plan_status(
                r#"{"loggedIn":true,"email":"u@example.com","subscriptionType":"max"}"#
            ),
            Some((true, Some("Max".to_string())))
        );
        assert_eq!(
            parse_claude_auth_plan_status(r#"{"loggedIn":false,"subscriptionType":"none"}"#),
            Some((false, None))
        );

        let tid = "test-claude-multi-win";
        clear_live_harness_quota(tid);
        upsert_live_harness_quota_window(
            tid,
            "Claude Test",
            Some("Max".into()),
            QuotaWindow {
                label: "5ч лимит".into(),
                used_percent: Some(20.0),
                resets_at: Some(1800000000),
                detail: None,
            },
        );
        upsert_live_harness_quota_window(
            tid,
            "Claude Test",
            None,
            QuotaWindow {
                label: "7д лимит".into(),
                used_percent: Some(8.0),
                resets_at: Some(1800500000),
                detail: None,
            },
        );
        let cached = live_quota_cache()
            .lock()
            .unwrap()
            .get(tid)
            .cloned()
            .unwrap();
        assert_eq!(cached.plan.as_deref(), Some("Max"));
        assert_eq!(cached.windows.len(), 2);
        clear_live_harness_quota(tid);
    }
}
