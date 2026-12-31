//! ReTR Agent Engine (`crates/retr-agent`).
//!
//! Содержит:
//! - `BuiltinApiDriver`: интерактивный стриминговый цикл поверх единого `API Endpoint` и 13 инструментов `retr-mcp`;
//! - `BatchEngine`: возобновляемый конвейер массового перевода по сценам с авто-QA ретраями и дочерними транскриптами `batch_worker`.

pub mod batch;
pub mod builtin_driver;
mod handoff;
pub mod harness;
pub mod inbox;
pub mod prompts;
pub mod titles;

use retr_project::ChatMessageRow;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use thiserror::Error;

pub use batch::{plan_batch_chunks, BatchConfig, BatchEngine, BatchMode};
pub use builtin_driver::{AgentRunConfig, BuiltinApiDriver, InlineEditRequest};
pub use harness::{
    check_harness_auth, clear_live_harness_quota, default_harness_profiles, delete_cli_session,
    delete_harness_profile_dir, detect_harnesses, detect_single_harness, fetch_harness_quotas,
    harness_profile_dir, list_harness_models, merge_with_default_harnesses,
    read_saved_harness_models, remove_sandbox_dir, run_harness_login, run_harness_logout,
    scan_harness_presets, set_harness_profiles_base_dir, ExternalHarnessRunner, HarnessAuthInfo,
    HarnessAuthStatus, HarnessDetectedInfo, HarnessKind, HarnessModelInfo, HarnessPresetInfo,
    HarnessProfile, HarnessQuotaInfo, HarnessReasoningOption, QuotaWindow,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DriverKind {
    BuiltinApi,
    Acp,
    ClaudeCode,
    Codex,
    PiRpc,
}

impl DriverKind {
    pub fn as_str(self) -> &'static str {
        match self {
            DriverKind::BuiltinApi => "builtin_api",
            DriverKind::Acp => "acp",
            DriverKind::ClaudeCode => "claude_code",
            DriverKind::Codex => "codex",
            DriverKind::PiRpc => "pi_rpc",
        }
    }
}

/// Прикреплённый пользователем контекст (`@file #row` из Workbench).
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct EntryAttachment {
    pub entry_id: i64,
    pub file_id: Option<i64>,
    pub scene_label: Option<String>,
}

/// События стриминга агента и батча (`agent://event` на фронтенд).
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum AgentEvent {
    TextDelta {
        session_id: i64,
        delta: String,
    },
    ReasoningDelta {
        session_id: i64,
        delta: String,
    },
    ToolCallStart {
        session_id: i64,
        call_id: String,
        name: String,
        arguments: Value,
    },
    ToolCallResult {
        session_id: i64,
        call_id: String,
        name: String,
        ok: bool,
        summary: String,
        /// Подробности шага, см. `McpService::describe`.
        #[serde(default, skip_serializing_if = "Value::is_null")]
        info: Value,
        #[serde(default)]
        ms: u64,
    },
    /// Модель придумала название чата. Названия самих CLI не берём: `agy` составляет их
    /// по-английски и по нашей инструкции, а не по сообщению.
    TitleSuggested {
        session_id: i64,
        title: String,
    },
    /// Агент прочитал сообщения, отправленные во время работы. `messages` — записи чата:
    /// сделанное до них и сами сообщения.
    MessagesRead {
        session_id: i64,
        ids: Vec<String>,
        messages: Vec<ChatMessageRow>,
    },
    UsageUpdate {
        session_id: i64,
        tokens_in: i64,
        tokens_out: i64,
        context_used: i64,
        #[serde(default)]
        context_limit: i64,
        #[serde(default)]
        cache_read_tokens: i64,
    },
    Compacted {
        session_id: i64,
        summary: String,
    },
    SubagentCreated {
        parent_session_id: Option<i64>,
        child_session_id: i64,
        title: String,
    },
    SubagentCancelled {
        session_id: i64,
        title: String,
    },
    BatchProgress {
        job_id: i64,
        status: String,
        done_chunks: usize,
        total_chunks: usize,
        failed_chunks: usize,
        current_label: Option<String>,
    },
    Done {
        session_id: i64,
        run_id: i64,
        final_text: String,
        #[serde(default)]
        duration_ms: u64,
    },
    Error {
        session_id: i64,
        code: String,
        message: String,
    },
}

#[derive(Debug, Error)]
pub enum AgentError {
    #[error("AI provider error: {0}")]
    Ai(#[from] rpy_ai::AiError),
    #[error("project DB error: {0}")]
    Project(#[from] retr_project::ProjectError),
    #[error("cancelled")]
    Cancelled,
    #[error("{0}")]
    Other(String),
}
