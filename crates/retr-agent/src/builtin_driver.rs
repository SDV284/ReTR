//! Встроенный стриминговый агент `BuiltinApiDriver` поверх единого `API Endpoint` и `retr-mcp`
//! (RETR_ARCH §7.2) + компактный inline `Ctrl+K` редактор.

use std::path::Path;
use std::sync::Arc;

use retr_mcp::{tool_definitions, McpService};
use retr_project::{EntryRow, ProjectDb, StageEditInput, StageEditsReport};
use rpy_ai::{AiError, ApiEndpoint, EndpointClient, LlmMessage};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use crate::prompts::{
    build_compaction_prompt, build_inline_edit_prompt, extract_json_array, SYSTEM_PROMPT_TRANSLATOR,
};
use crate::{AgentError, AgentEvent, EntryAttachment};

/// Потолок шагов tool-calling по умолчанию (200 — не зажимает умные модели; 0 = без лимита).
pub const DEFAULT_MAX_TOOL_TURNS: usize = 200;
const DOOM_LOOP_REPEAT_LIMIT: usize = 4;
const KEEP_RECENT_ON_COMPACT: usize = 6;
const MAX_HISTORY_MESSAGES: usize = 60;

/// Конфигурация агентского хода (передаётся из пользовательских настроек).
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AgentRunConfig {
    /// Максимум шагов tool-loop за ход (`0` = без лимита).
    pub max_tool_turns: usize,
    /// Реальный размер контекстного окна выбранной модели (если известен).
    pub context_limit: Option<i64>,
    /// Включена ли авто-суммаризация после завершения хода.
    pub auto_compact_enabled: bool,
    /// Порог авто-суммаризации в % от `context_limit` (50..95).
    pub auto_compact_threshold_pct: u8,
}

impl Default for AgentRunConfig {
    fn default() -> Self {
        Self {
            max_tool_turns: DEFAULT_MAX_TOOL_TURNS,
            context_limit: None,
            auto_compact_enabled: true,
            auto_compact_threshold_pct: 80,
        }
    }
}

/// Оценочное окно модели по её имени, если провайдер не вернул `context_limit`.
pub fn fallback_context_limit(model: &str, protocol: rpy_ai::ApiProtocol) -> i64 {
    let lower = model.to_ascii_lowercase();
    if lower.contains("gemini-2.") || lower.contains("gemini-3") || lower.contains("gemini-1.5") {
        1_048_576
    } else if lower.contains("gpt-4.1") {
        1_047_576
    } else if lower.contains("claude") {
        200_000
    } else if lower.contains("gemma-4") || lower.contains("gpt-4o") || lower.contains("deepseek") {
        128_000
    } else {
        match protocol {
            rpy_ai::ApiProtocol::GeminiNative => 1_048_576,
            rpy_ai::ApiProtocol::Anthropic => 200_000,
            rpy_ai::ApiProtocol::OpenAiCompat => 128_000,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct InlineEditRequest {
    pub entry_ids: Vec<i64>,
    pub instruction: String,
    pub model_override: Option<String>,
}

pub struct BuiltinApiDriver;

impl BuiltinApiDriver {
    /// Запускает один ход интерактивного агента в указанной `chat_session` с tool calling,
    /// стримингом дельт в `events_tx` и сохранением полной истории в `chat_messages`.
    #[allow(clippy::too_many_arguments)]
    pub async fn run_chat_turn(
        db_path: &Path,
        mcp: Arc<McpService>,
        endpoint: ApiEndpoint,
        api_key: Option<String>,
        model_override: Option<String>,
        session_id: i64,
        user_prompt: String,
        attachments: Vec<EntryAttachment>,
        events_tx: mpsc::Sender<AgentEvent>,
        cancel: CancellationToken,
    ) -> Result<String, AgentError> {
        Self::run_chat_turn_inner(
            db_path,
            mcp,
            endpoint,
            api_key,
            model_override,
            session_id,
            user_prompt,
            attachments,
            None,
            AgentRunConfig::default(),
            events_tx,
            cancel,
        )
        .await
    }

    /// Запускает ход агента с пользовательской конфигурацией (`max_tool_turns`, `context_limit`, авто-компакция).
    #[allow(clippy::too_many_arguments)]
    pub async fn run_chat_turn_with_config(
        db_path: &Path,
        mcp: Arc<McpService>,
        endpoint: ApiEndpoint,
        api_key: Option<String>,
        model_override: Option<String>,
        session_id: i64,
        user_prompt: String,
        attachments: Vec<EntryAttachment>,
        reuse_user_message_id: Option<i64>,
        config: AgentRunConfig,
        events_tx: mpsc::Sender<AgentEvent>,
        cancel: CancellationToken,
    ) -> Result<String, AgentError> {
        let (prompt, atts) = if let Some(msg_id) = reuse_user_message_id {
            let db = ProjectDb::open(db_path)?;
            let msg = db.get_chat_message(msg_id)?;
            if msg.session_id != session_id || msg.role != "user" {
                return Err(AgentError::Other(
                    "невозможно повторить: указанное сообщение не принадлежит пользователю в этой сессии".into(),
                ));
            }
            let saved_atts: Vec<EntryAttachment> = msg
                .attachments_json
                .as_deref()
                .and_then(|raw| serde_json::from_str(raw).ok())
                .unwrap_or_default();
            (
                msg.content,
                if attachments.is_empty() {
                    saved_atts
                } else {
                    attachments
                },
            )
        } else {
            (user_prompt, attachments)
        };
        Self::run_chat_turn_inner(
            db_path,
            mcp,
            endpoint,
            api_key,
            model_override,
            session_id,
            prompt,
            atts,
            reuse_user_message_id,
            config,
            events_tx,
            cancel,
        )
        .await
    }

    /// Повторяет (или перезапускает после редактирования) ход агента по существующему
    /// `user`-сообщению без дублирования его в `chat_messages`.
    #[allow(clippy::too_many_arguments)]
    pub async fn run_chat_turn_for_existing_message(
        db_path: &Path,
        mcp: Arc<McpService>,
        endpoint: ApiEndpoint,
        api_key: Option<String>,
        model_override: Option<String>,
        session_id: i64,
        existing_user_message_id: i64,
        events_tx: mpsc::Sender<AgentEvent>,
        cancel: CancellationToken,
    ) -> Result<String, AgentError> {
        Self::run_chat_turn_with_config(
            db_path,
            mcp,
            endpoint,
            api_key,
            model_override,
            session_id,
            String::new(),
            Vec::new(),
            Some(existing_user_message_id),
            AgentRunConfig::default(),
            events_tx,
            cancel,
        )
        .await
    }

    /// Выполняет суммаризацию контекста сессии (`/compact` или авто-компакция после завершения хода).
    /// Сжимает старую переписку в структурированную сводку, сохраняя всю видимую историю в UI.
    pub async fn compact_session(
        db_path: &Path,
        endpoint: ApiEndpoint,
        api_key: Option<String>,
        model_override: Option<String>,
        session_id: i64,
        keep_recent: usize,
        events_tx: Option<mpsc::Sender<AgentEvent>>,
    ) -> Result<String, AgentError> {
        let model_name = model_override
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(&endpoint.default_model)
            .to_string();

        let (prev_summary, until_msg_id, transcript) = {
            let db = ProjectDb::open(db_path)?;
            let sess = db.get_chat_session(session_id)?;
            let all_msgs = db.list_chat_messages(session_id)?;
            let since = sess.compacted_until_msg_id.unwrap_or(0);
            let active_msgs: Vec<_> = all_msgs
                .into_iter()
                .filter(|m| m.id > since && (m.role == "user" || m.role == "assistant"))
                .collect();
            if active_msgs.len() < 2 {
                return Err(AgentError::Other(
                    "Недостаточно сообщений для сжатия контекста.".into(),
                ));
            }
            let cut = if active_msgs.len() > keep_recent {
                active_msgs.len() - keep_recent
            } else {
                active_msgs.len()
            };
            let to_compact = &active_msgs[..cut];
            let until_id = to_compact.last().map(|m| m.id).unwrap_or(since);
            let mut buf = String::new();
            for m in to_compact {
                let role_lbl = if m.role == "user" {
                    "Пользователь"
                } else {
                    "Агент"
                };
                buf.push_str(&format!("### {role_lbl}\n{}\n\n", m.content.trim()));
            }
            (sess.compacted_summary, until_id, buf)
        };

        let prompt = build_compaction_prompt(prev_summary.as_deref(), &transcript);
        let client = EndpointClient::new(endpoint, api_key);
        let resp = client
            .chat_stream(
                Some(&model_name),
                &[
                    LlmMessage::System {
                        content: "Ты лаконично суммируешь рабочие сессии локализации Ren'Py, сохраняя все решения и прогресс.".into(),
                    },
                    LlmMessage::User { content: prompt },
                ],
                &[],
                |_| {},
            )
            .await?;

        let summary = resp.text.trim().to_string();
        let est_tokens = ((summary.len() as i64) / 3).max(64);
        {
            let db = ProjectDb::open(db_path)?;
            db.record_session_compaction(session_id, &summary, until_msg_id, est_tokens)?;
        }
        if let Some(tx) = events_tx {
            let _ = tx
                .send(AgentEvent::Compacted {
                    session_id,
                    summary: summary.clone(),
                })
                .await;
        }
        Ok(summary)
    }

    #[allow(clippy::too_many_arguments)]
    async fn run_chat_turn_inner(
        db_path: &Path,
        mcp: Arc<McpService>,
        endpoint: ApiEndpoint,
        api_key: Option<String>,
        model_override: Option<String>,
        session_id: i64,
        user_prompt: String,
        attachments: Vec<EntryAttachment>,
        reuse_user_message_id: Option<i64>,
        config: AgentRunConfig,
        events_tx: mpsc::Sender<AgentEvent>,
        cancel: CancellationToken,
    ) -> Result<String, AgentError> {
        let model_name = model_override
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(&endpoint.default_model)
            .to_string();
        let effective_context_limit = endpoint
            .context_limit
            .or(config.context_limit)
            .filter(|&n| n > 0)
            .unwrap_or_else(|| fallback_context_limit(&model_name, endpoint.protocol));

        // 1. Фиксируем user-сообщение (или переиспользуем существующее при retry/edit) и старт `agent_run` в SQLite.
        // Важно для KV-кэша: системный промпт статичен, порядок инструментов фиксирован,
        // а все прошлые сообщения добавляются строго append-only без перезаписи на ходу.
        let (run_id, mut llm_messages) = {
            let db = ProjectDb::open(db_path)?;
            let run_id = db.start_agent_run(
                "builtin_api",
                Some(&model_name),
                Some(&truncate_chars(&user_prompt, 80)),
            )?;
            if let Some(msg_id) = reuse_user_message_id {
                db.update_chat_message_run_id(msg_id, run_id)?;
            } else {
                let attach_json = if attachments.is_empty() {
                    None
                } else {
                    Some(serde_json::to_string(&attachments).unwrap_or_default())
                };
                db.append_chat_message(
                    session_id,
                    Some(run_id),
                    "user",
                    &user_prompt,
                    None,
                    attach_json.as_deref(),
                )?;
            }
            db.update_chat_session_telemetry(
                session_id,
                "running",
                0,
                0,
                None,
                Some(effective_context_limit),
            )?;

            let sess = db.get_chat_session(session_id)?;
            let mut msgs = vec![LlmMessage::System {
                content: SYSTEM_PROMPT_TRANSLATOR.to_string(),
            }];

            if let Some(ref summary) = sess.compacted_summary {
                if !summary.trim().is_empty() {
                    msgs.push(LlmMessage::User {
                        content: format!(
                            "[Сводка предыдущей части сессии после сжатия контекста]\n{}",
                            summary.trim()
                        ),
                    });
                    msgs.push(LlmMessage::Assistant {
                        content: "Принято, продолжаю работу с учётом этой сводки.".to_string(),
                        tool_calls: Vec::new(),
                    });
                }
            }

            let compacted_until = sess.compacted_until_msg_id.unwrap_or(0);
            let history: Vec<_> = db
                .list_chat_messages(session_id)?
                .into_iter()
                .filter(|m| m.id > compacted_until && (m.role == "user" || m.role == "assistant"))
                .collect();
            let start_idx = history.len().saturating_sub(MAX_HISTORY_MESSAGES);
            for m in &history[start_idx..] {
                match m.role.as_str() {
                    "user" => msgs.push(LlmMessage::User {
                        content: m.content.clone(),
                    }),
                    "assistant" if !m.content.trim().is_empty() => {
                        msgs.push(LlmMessage::Assistant {
                            content: m.content.clone(),
                            tool_calls: Vec::new(),
                        });
                    }
                    _ => {}
                }
            }

            // Если прикреплены конкретные строки (`@file #row` из Workbench), добавляем их компактно в последнее user-сообщение.
            if !attachments.is_empty() {
                let mut ctx_lines = Vec::new();
                for att in &attachments {
                    if let Ok(row) = db.get_entry(att.entry_id) {
                        ctx_lines.push(format!(
                            "- entry_id={} (rev={}, file_id={}, scene={:?}, speaker={:?}): orig={:?} | cur={:?}",
                            row.id,
                            row.rev,
                            row.file_id,
                            row.scene_label,
                            row.speaker_tag,
                            row.original_text,
                            row.current_text
                        ));
                    }
                }
                if !ctx_lines.is_empty() {
                    if let Some(LlmMessage::User { content }) = msgs.last_mut() {
                        content.push_str("\n\n[Прикреплённый контекст из Workbench]\n");
                        content.push_str(&ctx_lines.join("\n"));
                    }
                }
            }

            (run_id, msgs)
        };

        let client = EndpointClient::new(endpoint.clone(), api_key.clone());
        let tools = tool_definitions();
        let session_key = format!("chat_session:{session_id}");
        let turn_started = std::time::Instant::now();
        let mut total_in = 0i64;
        let mut total_out = 0i64;
        let mut total_cache_read = 0i64;
        let mut last_context_used = 0i64;
        let mut final_text = String::new();
        // Хронологические блоки ответа: рассуждения, текст и вызовы инструментов ровно в том порядке, в каком они происходили.
        let mut timeline_blocks: Vec<Value> = Vec::new();
        let mut last_call_sig: Option<String> = None;
        let mut repeated_sig_count: usize = 0;

        let loop_res: Result<(), AgentError> = async {
            let mut step: usize = 0;
            loop {
                if config.max_tool_turns > 0 && step >= config.max_tool_turns {
                    let notice = format!(
                        "\n\n> Достигнут лимит шагов инструментов ({}) за один ход. Вы можете продолжить диалог или увеличить/отключить лимит в Настройках → Агент и контекст.",
                        config.max_tool_turns
                    );
                    final_text.push_str(&notice);
                    timeline_blocks.push(json!({ "type": "text", "text": notice.trim() }));
                    break;
                }
                step += 1;

                if cancel.is_cancelled() {
                    return Err(AgentError::Cancelled);
                }

                let tx_delta = events_tx.clone();
                let tx_reason = events_tx.clone();
                let resp = tokio::select! {
                    _ = cancel.cancelled() => return Err(AgentError::Cancelled),
                    r = client.chat_stream_with_reasoning(
                        Some(&model_name),
                        &llm_messages,
                        &tools,
                        |delta| {
                            let _ = tx_delta.try_send(AgentEvent::TextDelta {
                                session_id,
                                delta: delta.to_string(),
                            });
                        },
                        |reasoning_delta| {
                            let _ = tx_reason.try_send(AgentEvent::ReasoningDelta {
                                session_id,
                                delta: reasoning_delta.to_string(),
                            });
                        },
                    ) => r?,
                };

                total_in += resp.usage.input_tokens;
                total_out += resp.usage.output_tokens;
                total_cache_read += resp.usage.cache_read_tokens;
                if resp.usage.input_tokens > 0 {
                    last_context_used = resp.usage.input_tokens + resp.usage.output_tokens;
                }
                let _ = events_tx
                    .send(AgentEvent::UsageUpdate {
                        session_id,
                        tokens_in: total_in,
                        tokens_out: total_out,
                        context_used: last_context_used,
                        context_limit: effective_context_limit,
                        cache_read_tokens: total_cache_read,
                    })
                    .await;

                if !resp.reasoning.trim().is_empty() {
                    timeline_blocks.push(json!({
                        "type": "reasoning",
                        "text": resp.reasoning,
                    }));
                }

                if !resp.text.trim().is_empty() {
                    if !final_text.is_empty() && !final_text.ends_with('\n') {
                        final_text.push('\n');
                    }
                    final_text.push_str(&resp.text);
                    timeline_blocks.push(json!({
                        "type": "text",
                        "text": resp.text,
                    }));
                }

                if resp.tool_calls.is_empty() {
                    // Пустой ответ модели (нет текста, рассуждений и выполненных шагов)
                    // нельзя сохранять как пустой пузырь — возвращаем типизированный E_BLOCKED.
                    let has_prior_activity =
                        !resp.reasoning.trim().is_empty() || !timeline_blocks.is_empty();
                    if final_text.trim().is_empty() && !has_prior_activity {
                        return Err(AgentError::Ai(AiError::Blocked(
                            "пустой ответ модели — нет текста, рассуждений или вызовов инструментов"
                                .into(),
                        )));
                    }
                    break;
                }

                // Детектор зацикливания (doom-loop): если модель 4 раза подряд повторяет
                // абсолютно идентичный набор вызовов инструментов с теми же аргументами.
                let sig = serde_json::to_string(
                    &resp
                        .tool_calls
                        .iter()
                        .map(|t| (&t.name, &t.arguments))
                        .collect::<Vec<_>>(),
                )
                .unwrap_or_default();
                if last_call_sig.as_deref() == Some(sig.as_str()) {
                    repeated_sig_count += 1;
                } else {
                    last_call_sig = Some(sig);
                    repeated_sig_count = 1;
                }
                if repeated_sig_count >= DOOM_LOOP_REPEAT_LIMIT {
                    let notice = "\n\n> Обнаружено зацикливание одинаковых вызовов инструментов — ход остановлен автоматически, чтобы не тратить токены.";
                    final_text.push_str(notice);
                    timeline_blocks.push(json!({ "type": "text", "text": notice.trim() }));
                    break;
                }

                // Append-only для сохранения Prompt Cache (KV-кэша): предыдущие сообщения и ToolResult не изменяются!
                llm_messages.push(LlmMessage::Assistant {
                    content: resp.text,
                    tool_calls: resp.tool_calls.clone(),
                });

                // Запускаем все вызовы инструментов этого хода параллельно (сохраняя
                // детерминированный порядок `ToolResult` для KV-кэша и протоколов).
                for tc in &resp.tool_calls {
                    if cancel.is_cancelled() {
                        return Err(AgentError::Cancelled);
                    }
                    let _ = events_tx
                        .send(AgentEvent::ToolCallStart {
                            session_id,
                            call_id: tc.id.clone(),
                            name: tc.name.clone(),
                            arguments: tc.arguments.clone(),
                        })
                        .await;
                }

                let mut join_set = tokio::task::JoinSet::new();
                for (idx, tc) in resp.tool_calls.into_iter().enumerate() {
                    let mcp_clone = mcp.clone();
                    let sk = session_key.clone();
                    let events_tx_c = events_tx.clone();
                    join_set.spawn(async move {
                        let name_c = tc.name.clone();
                        let args_c = tc.arguments.clone();
                        let tool_res = tokio::task::spawn_blocking(move || {
                            mcp_clone.call_tool(&sk, Some(run_id), &name_c, args_c)
                        })
                        .await
                        .map_err(|e| format!("spawn_blocking: {e}"))
                        .and_then(|r| r);

                        let (ok, content_str, summary) = match tool_res {
                            Ok(val) => {
                                let s = val.to_string();
                                let sum = summarize_tool_result(&tc.name, &val);
                                (true, s, sum)
                            }
                            Err(err) => (false, json!({ "error": err }).to_string(), err),
                        };

                        let _ = events_tx_c
                            .send(AgentEvent::ToolCallResult {
                                session_id,
                                call_id: tc.id.clone(),
                                name: tc.name.clone(),
                                ok,
                                summary: summary.clone(),
                            })
                            .await;

                        (idx, tc.id, tc.name, ok, content_str, summary)
                    });
                }

                let mut completed = Vec::new();
                while let Some(joined) = tokio::select! {
                    _ = cancel.cancelled() => {
                        join_set.abort_all();
                        return Err(AgentError::Cancelled);
                    }
                    res = join_set.join_next() => res,
                } {
                    let item =
                        joined.map_err(|e| AgentError::Other(format!("tool task join: {e}")))?;
                    completed.push(item);
                }
                completed.sort_by_key(|(idx, ..)| *idx);

                for (_, tc_id, tc_name, ok, content_str, summary) in completed {
                    timeline_blocks.push(json!({
                        "type": "tool",
                        "id": tc_id,
                        "name": tc_name,
                        "ok": ok,
                        "summary": summary,
                    }));
                    llm_messages.push(LlmMessage::ToolResult {
                        tool_call_id: tc_id,
                        name: tc_name,
                        content: content_str,
                    });
                }
            }
            Ok(())
        }
        .await;

        let duration_ms = turn_started.elapsed().as_millis() as u64;
        let db = ProjectDb::open(db_path)?;
        match loop_res {
            Ok(()) => {
                let tools_json = Some(
                    serde_json::to_string(&json!({
                        "version": 2,
                        "duration_ms": duration_ms,
                        "model": model_name,
                        "blocks": timeline_blocks,
                    }))
                    .unwrap_or_default(),
                );
                db.append_chat_message(
                    session_id,
                    Some(run_id),
                    "assistant",
                    &final_text,
                    tools_json.as_deref(),
                    None,
                )?;
                db.finish_agent_run(run_id, "completed", total_in, total_out)?;
                db.update_chat_session_telemetry(
                    session_id,
                    "idle",
                    total_in,
                    total_out,
                    if last_context_used > 0 {
                        Some(last_context_used)
                    } else {
                        None
                    },
                    Some(effective_context_limit),
                )?;
                let _ = db.add_session_cache_read_tokens(session_id, total_cache_read);
                drop(db);

                // Авто-суммаризация строго МЕЖДУ ходами (никогда не ломает KV-кэш внутри цикла!).
                if config.auto_compact_enabled
                    && effective_context_limit > 0
                    && last_context_used > 0
                {
                    let pct = config.auto_compact_threshold_pct.clamp(50, 95) as i64;
                    let threshold = (effective_context_limit * pct) / 100;
                    if last_context_used >= threshold {
                        let _ = Self::compact_session(
                            db_path,
                            endpoint,
                            api_key,
                            model_override,
                            session_id,
                            KEEP_RECENT_ON_COMPACT,
                            Some(events_tx.clone()),
                        )
                        .await;
                    }
                }

                let _ = events_tx
                    .send(AgentEvent::Done {
                        session_id,
                        run_id,
                        final_text: final_text.clone(),
                        duration_ms,
                    })
                    .await;
                Ok(final_text)
            }
            Err(AgentError::Cancelled) => {
                if !final_text.is_empty() {
                    let _ = db.append_chat_message(
                        session_id,
                        Some(run_id),
                        "assistant",
                        &format!("{final_text}\n\n[Остановлено пользователем]"),
                        None,
                        None,
                    );
                }
                let _ = db.finish_agent_run(run_id, "cancelled", total_in, total_out);
                let cancel_status = db
                    .get_chat_session(session_id)
                    .ok()
                    .filter(|s| s.kind == "subagent")
                    .map(|_| "cancelled")
                    .unwrap_or("idle");
                let _ = db.update_chat_session_telemetry(
                    session_id,
                    cancel_status,
                    total_in,
                    total_out,
                    None,
                    None,
                );
                Err(AgentError::Cancelled)
            }
            Err(err) => {
                let code = match &err {
                    AgentError::Ai(a) => a.code().to_string(),
                    _ => "E_INTERNAL".to_string(),
                };
                let _ = db.finish_agent_run(run_id, "failed", total_in, total_out);
                let _ = db.update_chat_session_telemetry(
                    session_id, "failed", total_in, total_out, None, None,
                );
                let _ = events_tx
                    .send(AgentEvent::Error {
                        session_id,
                        code,
                        message: err.to_string(),
                    })
                    .await;
                Err(err)
            }
        }
    }

    /// Быстрая inline-правка `Ctrl+K` для 1..N выделенных строк — пишет результат сразу в `staged_edits`!
    pub async fn run_inline_edit(
        db_path: &Path,
        endpoint: ApiEndpoint,
        api_key: Option<String>,
        req: InlineEditRequest,
    ) -> Result<StageEditsReport, AgentError> {
        if req.entry_ids.is_empty() {
            return Err(AgentError::Other("no entries selected".into()));
        }
        let model_name = req
            .model_override
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(&endpoint.default_model)
            .to_string();

        let (entries, bible, run_id) = {
            let db = ProjectDb::open(db_path)?;
            let mut rows: Vec<EntryRow> = Vec::with_capacity(req.entry_ids.len());
            for &eid in &req.entry_ids {
                rows.push(db.get_entry(eid)?);
            }
            let bible = db.get_bible()?;
            let run_id = db.start_agent_run(
                "builtin_api",
                Some(&model_name),
                Some(&format!("Ctrl+K: {}", truncate_chars(&req.instruction, 60))),
            )?;
            (rows, bible, run_id)
        };

        let prompt = build_inline_edit_prompt(&entries, &req.instruction, &bible);
        let client = EndpointClient::new(endpoint, api_key);
        let resp = client
            .chat_stream(
                Some(&model_name),
                &[
                    LlmMessage::System {
                        content:
                            "Ты — редактор переводов Ren'Py. Отвечай строго валидным JSON-массивом."
                                .into(),
                    },
                    LlmMessage::User { content: prompt },
                ],
                &[],
                |_| {},
            )
            .await?;

        let items = extract_json_array(&resp.text).map_err(AgentError::Other)?;
        let rev_by_id: std::collections::HashMap<i64, i64> =
            entries.iter().map(|e| (e.id, e.rev)).collect();

        let mut edits = Vec::new();
        for item in items {
            let Some(eid) = item.get("id").and_then(|v| v.as_i64()) else {
                continue;
            };
            let Some(text) = item.get("text").and_then(|v| v.as_str()) else {
                continue;
            };
            if !rev_by_id.contains_key(&eid) {
                continue;
            }
            let reason = item
                .get("reason")
                .and_then(|v| v.as_str())
                .map(ToString::to_string)
                .or_else(|| Some(format!("Ctrl+K: {}", truncate_chars(&req.instruction, 48))));
            edits.push(StageEditInput {
                entry_id: eid,
                proposed_text: text.to_string(),
                expected_rev: rev_by_id.get(&eid).copied(),
                reason,
            });
        }

        let mut db = ProjectDb::open(db_path)?;
        let report = db.stage_edits(Some(run_id), &edits)?;
        let _ = db.finish_agent_run(
            run_id,
            "completed",
            resp.usage.input_tokens,
            resp.usage.output_tokens,
        );
        Ok(report)
    }
}

fn summarize_tool_result(name: &str, val: &Value) -> String {
    match name {
        "project_overview" => {
            let total = val["overview"]["total_entries"].as_u64().unwrap_or(0);
            let files = val["overview"]["files_count"].as_u64().unwrap_or(0);
            format!("{files} файлов, {total} строк")
        }
        "read_scene" => {
            let count = val["count"].as_u64().unwrap_or(0);
            format!("прочитано {count} строк")
        }
        "stage_edits" => {
            let n = val["outcomes"].as_array().map_or(0, Vec::len);
            let errs = val["error_count"].as_u64().unwrap_or(0);
            format!("+{n} staged (QA err: {errs})")
        }
        "run_qa" => {
            let n = val["count"].as_u64().unwrap_or(0);
            format!("находок QA: {n}")
        }
        "spawn_subagent" => {
            let model = val["model"].as_str().unwrap_or("subagent");
            if val["background"].as_bool() == Some(true) {
                let sid = val["session_id"].as_i64().unwrap_or(0);
                format!("фон #{sid} ({model})")
            } else {
                format!("субагент ({model})")
            }
        }
        "subagent_status" => {
            if let Some(st) = val["status"].as_str() {
                format!("статус: {st}")
            } else {
                let n = val["count"].as_u64().unwrap_or(0);
                format!("субагентов: {n}")
            }
        }
        "cancel_subagent" => {
            let sid = val["session_id"].as_i64().unwrap_or(0);
            if val["was_running"].as_bool() == Some(true) {
                format!("остановлен #{sid}")
            } else {
                format!("статус #{sid}: {}", val["status"].as_str().unwrap_or("ok"))
            }
        }
        "start_batch_translate" => {
            let chunks = val["total_chunks"].as_u64().unwrap_or(0);
            format!("батч: {chunks} чанков")
        }
        _ => "ok".to_string(),
    }
}

fn truncate_chars(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        s.to_string()
    } else {
        format!("{}…", s.chars().take(max).collect::<String>())
    }
}
