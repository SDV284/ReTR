//! Исполнитель ходов для внешних CLI/ACP harness'ов:
//! - `AcpDriver` (`agy acp`, `opencode acp`);
//! - `ClaudeCodeDriver` (`claude -p --output-format stream-json`);
//! - `CodexDriver` (`codex exec --json`);
//! - `PiRpcDriver` (`pi --mode rpc --no-builtin-tools`).

use std::collections::{HashMap, HashSet};
use std::future::Future;
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use retr_mcp::{
    tool_definitions, CallLog, CallRecord, McpHttpServer, McpService, RunCell, StepHook, TurnScope,
};
use retr_project::{CliSessionRow, ProjectDb};
use rpy_ai::Reasoning;
use serde_json::{json, Value};
use tokio::io::{AsyncBufRead, AsyncBufReadExt, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::process::{ChildStderr, ChildStdin, Command};
use tokio::sync::{mpsc, oneshot};
use tokio::task::JoinHandle;
use tokio_util::sync::CancellationToken;

use crate::handoff::{chat_history, history_budget};
use crate::harness::cli_sessions::{delete_cli_session, pi_session_exists};
use crate::harness::{
    agy_profile_gemini_dir, build_profile_cli_command, detect_unauthorized_disk_edits,
    harness_profile_dir, prepare_sandbox_dir, read_codex_rollout_telemetry_for_profile,
    record_live_harness_quota, remove_sandbox_dir, resolve_harness_binary,
    resolve_harness_model_context_limit, split_agy_reasoning_suffix,
    upsert_live_harness_quota_window, HarnessKind, HarnessProfile, QuotaWindow,
    AGY_APP_DATA_DIR_NAME,
};
use crate::inbox::{prompt_text, Delivery, Inbox, QueuedMessage, TurnLog};
use crate::prompts::{attached_lines, SYSTEM_PROMPT_TRANSLATOR};
use crate::{AgentError, AgentEvent, DriverKind, EntryAttachment};

/// Результат одного прогона внешнего harness'а (используется и в чате, и в `HarnessBatchWorker`).
#[derive(Clone, Debug, Default)]
pub struct HarnessTurnOutput {
    pub final_text: String,
    pub timeline_blocks: Vec<Value>,
    pub external_session_id: Option<String>,
    pub tokens_in: i64,
    pub tokens_out: i64,
    pub cache_read_tokens: i64,
    pub context_used: Option<i64>,
    pub context_limit: Option<i64>,
    pub duration_ms: u64,
}

/// Сколько ждать, пока программа запустится и ответит в первый раз. Дальше предела нет:
/// модель может думать долго.
const STARTUP_TIMEOUT: Duration = Duration::from_secs(90);

/// Текст запроса для двух случаев: сессия CLI продолжается или начинается заново.
struct Prompt<'a> {
    resumed: &'a str,
    fresh: &'a str,
    /// Последнее сообщение чата в этом запросе; `None`, если сессию запоминать не нужно.
    synced_msg_id: Option<i64>,
    /// Сказать в ответе, что прошлая сессия не нашлась.
    announce_lost: bool,
    /// Чат, в который можно писать во время работы.
    live: Option<LiveChat>,
}

struct LiveChat {
    inbox: Inbox,
    log: TurnLog,
}

/// Сообщения, которые нужно передать программе между шагами.
struct Steer {
    messages: Vec<QueuedMessage>,
    /// Срабатывает, когда текст ушёл в программу.
    sent: oneshot::Sender<()>,
}

/// Дольше ответ инструмента из-за сообщения не задерживаем.
const STEER_TIMEOUT: Duration = Duration::from_secs(2);

/// Передаёт сообщения из очереди в драйвер, пока программа ждёт ответа инструмента: так они
/// попадут в следующий же запрос к модели.
fn steer_hook(inbox: Inbox, tx: mpsc::Sender<Steer>) -> StepHook {
    Arc::new(move || {
        let (inbox, tx) = (inbox.clone(), tx.clone());
        Box::pin(async move {
            let messages = inbox.take_for_step();
            if messages.is_empty() {
                return;
            }
            let (sent, done) = oneshot::channel();
            if tx.send(Steer { messages, sent }).await.is_ok() {
                let _ = tokio::time::timeout(STEER_TIMEOUT, done).await;
            }
        })
    })
}

/// Куда записать номер сессии CLI. Пишем сразу, как он стал известен: после остановки
/// или сбоя следующий ход продолжит ту же сессию.
struct SessionStore {
    db_path: PathBuf,
    synced_msg_id: i64,
}

/// Начатый программой шаг, на который ещё нет ответа.
struct PendingCall {
    name: String,
    args: Value,
    started: Instant,
}

struct TurnAccumulator<'a> {
    session_id: i64,
    profile_id: String,
    profile_name: String,
    events_tx: &'a mpsc::Sender<AgentEvent>,
    final_text: String,
    timeline_blocks: Vec<Value>,
    external_session_id: Option<String>,
    tokens_in: i64,
    tokens_out: i64,
    cache_read_tokens: i64,
    context_used: Option<i64>,
    /// Вход последнего запроса к модели, к нему прибавляется растущий ответ.
    context_input: i64,
    context_limit: Option<i64>,
    /// Что на самом деле вызвал агент: записывает наш MCP-сервер.
    log: CallLog,
    pending: HashMap<String, PendingCall>,
    started: Instant,
    /// Когда закончился прошлый шаг: отсюда считается время размышления.
    last_step: Instant,
    /// Инструмент программы, в котором ReTR отказал с начала запроса.
    denied: Option<String>,
    system_prompt: &'static str,
    store: Option<SessionStore>,
    announce_lost: bool,
    /// Служебный запрос: просим программу не сохранять сессию.
    ephemeral: bool,
    startup_timeout: Duration,
    log_to: Option<TurnLog>,
    steers: Option<mpsc::Receiver<Steer>>,
    /// Переданы программе, но она ещё не закончила шаг, после которого их прочитает.
    unread: Vec<QueuedMessage>,
    /// Номер, под которым pi откроет сессию, когда примет запрос.
    planned_session: Option<String>,
}

impl<'a> TurnAccumulator<'a> {
    fn new(session_id: i64, events_tx: &'a mpsc::Sender<AgentEvent>) -> Self {
        Self {
            session_id,
            profile_id: "claude_code".to_string(),
            profile_name: "Claude Code".to_string(),
            events_tx,
            final_text: String::new(),
            timeline_blocks: Vec::new(),
            external_session_id: None,
            tokens_in: 0,
            tokens_out: 0,
            cache_read_tokens: 0,
            context_used: None,
            context_input: 0,
            context_limit: None,
            log: CallLog::default(),
            pending: HashMap::new(),
            started: Instant::now(),
            last_step: Instant::now(),
            denied: None,
            system_prompt: SYSTEM_PROMPT_TRANSLATOR,
            store: None,
            announce_lost: false,
            ephemeral: false,
            startup_timeout: STARTUP_TIMEOUT,
            log_to: None,
            steers: None,
            unread: Vec::new(),
            planned_session: None,
        }
    }

    /// Программа дошла до переданных сообщений: всё, что было до них, становится отдельным ответом.
    async fn settle_messages(&mut self) {
        if self.unread.is_empty() || !self.pending.is_empty() {
            return;
        }
        let messages = std::mem::take(&mut self.unread);
        let Some(log) = &self.log_to else {
            return;
        };
        let ms = self.since_start(Instant::now());
        let read = log
            .messages_read(
                messages,
                &self.final_text,
                &self.timeline_blocks,
                ms,
                self.events_tx,
            )
            .await;
        match read {
            Ok(last) => {
                self.final_text.clear();
                self.timeline_blocks.clear();
                self.started = Instant::now();
                self.last_step = self.started;
                if let Some(store) = &mut self.store {
                    store.synced_msg_id = last;
                }
                if let Some(id) = self.external_session_id.take() {
                    self.set_session(&id);
                }
            }
            Err(e) => tracing::warn!("could not save messages read by the agent: {e}"),
        }
    }

    fn set_session(&mut self, id: &str) {
        if id.is_empty() || self.external_session_id.as_deref() == Some(id) {
            return;
        }
        self.external_session_id = Some(id.to_string());
        if let Some(store) = &self.store {
            let saved = ProjectDb::open(&store.db_path).and_then(|db| {
                db.set_cli_session(&CliSessionRow {
                    session_id: self.session_id,
                    profile_id: self.profile_id.clone(),
                    external_session_id: id.to_string(),
                    synced_msg_id: store.synced_msg_id,
                })
            });
            if let Err(e) = saved {
                tracing::warn!("could not save the CLI session id: {e}");
            }
        }
    }

    /// Прошлая сессия CLI недоступна: дальше идёт новая, с историей чата в запросе.
    async fn session_lost(&mut self) {
        self.external_session_id = None;
        if let Some(store) = &self.store {
            let _ = ProjectDb::open(&store.db_path)
                .and_then(|db| db.delete_cli_session(self.session_id, &self.profile_id));
        }
        if self.announce_lost {
            let notice = format!(
                "> Прошлая сессия {} не нашлась, поэтому агент получил историю этого чата заново.\n\n",
                self.profile_name
            );
            self.push_text(&notice).await;
        }
    }

    fn db_path(&self) -> PathBuf {
        self.log_to
            .as_ref()
            .map(|log| log.db_path.clone())
            .unwrap_or_default()
    }

    /// Программа ещё ничего не ответила.
    fn is_untouched(&self) -> bool {
        self.timeline_blocks.is_empty()
    }

    fn since_start(&self, at: Instant) -> u64 {
        at.saturating_duration_since(self.started).as_millis() as u64
    }

    fn with_profile(mut self, id: impl Into<String>, name: impl Into<String>) -> Self {
        self.profile_id = id.into();
        self.profile_name = name.into();
        self
    }

    async fn push_text(&mut self, delta: &str) {
        if delta.is_empty() {
            return;
        }
        self.settle_messages().await;
        self.final_text.push_str(delta);
        if let Some(last) = self.timeline_blocks.last_mut() {
            if last.get("type").and_then(|v| v.as_str()) == Some("text") {
                if let Some(prev) = last.get("text").and_then(|v| v.as_str()) {
                    let combined = format!("{prev}{delta}");
                    last["text"] = json!(combined);
                }
            } else {
                self.timeline_blocks
                    .push(json!({ "type": "text", "text": delta }));
            }
        } else {
            self.timeline_blocks
                .push(json!({ "type": "text", "text": delta }));
        }
        let _ = self
            .events_tx
            .send(AgentEvent::TextDelta {
                session_id: self.session_id,
                delta: delta.to_string(),
            })
            .await;
    }

    async fn push_reasoning(&mut self, delta: &str) {
        if delta.is_empty() {
            return;
        }
        self.settle_messages().await;
        let is_reasoning =
            |b: &&mut Value| b.get("type").and_then(|v| v.as_str()) == Some("reasoning");
        let ms = self.last_step.elapsed().as_millis() as u64;
        if let Some(last) = self.timeline_blocks.last_mut().filter(is_reasoning) {
            let prev = last["text"].as_str().unwrap_or_default();
            last["text"] = json!(format!("{prev}{delta}"));
            last["ms"] = json!(ms);
        } else {
            self.timeline_blocks
                .push(json!({ "type": "reasoning", "text": delta, "ms": ms }));
        }
        let _ = self
            .events_tx
            .send(AgentEvent::ReasoningDelta {
                session_id: self.session_id,
                delta: delta.to_string(),
            })
            .await;
    }

    async fn push_tool_start(&mut self, call_id: String, name: String, arguments: Value) {
        let name = retr_tool_name(&name).to_string();
        // agy передаёт аргументы строкой с JSON внутри.
        let args = match arguments.as_str().map(serde_json::from_str::<Value>) {
            Some(Ok(parsed)) => parsed,
            _ => arguments,
        };
        self.pending.insert(
            call_id.clone(),
            PendingCall {
                name: name.clone(),
                args: args.clone(),
                started: Instant::now(),
            },
        );
        let _ = self
            .events_tx
            .send(AgentEvent::ToolCallStart {
                session_id: self.session_id,
                call_id: call_id.clone(),
                name: name.clone(),
                arguments: args,
            })
            .await;
        if self.tool_block(&call_id).is_none() {
            self.timeline_blocks.push(json!({
                "type": "tool",
                "id": call_id,
                "name": name,
                "ok": true,
                "summary": "выполняется…",
            }));
        }
    }

    fn tool_block(&mut self, call_id: &str) -> Option<&mut Value> {
        self.timeline_blocks
            .iter_mut()
            .find(|b| b["type"] == "tool" && b["id"] == call_id)
    }

    async fn push_tool_result(&mut self, call_id: String, name: String, ok: bool, summary: String) {
        self.close_step(call_id, name, ok, summary).await;
        self.settle_messages().await;
    }

    async fn close_step(&mut self, call_id: String, name: String, ok: bool, summary: String) {
        let call = self.pending.remove(&call_id).unwrap_or(PendingCall {
            name: retr_tool_name(&name).to_string(),
            args: Value::Null,
            started: Instant::now(),
        });
        let now = Instant::now();
        self.last_step = now;
        if let Some(rec) = self.log.take(&call.name, &call.args) {
            return self.finish_step(call_id, rec, summary).await;
        }
        if !is_retr_tool(&call.name) {
            // Программа вызвала наши инструменты через свою обёртку: показываем их, а не её.
            // Вызовы, о которых она ещё сообщит сама, не трогаем.
            let awaited: Vec<&str> = self.pending.values().map(|p| p.name.as_str()).collect();
            let inner = self.log.take_except(&awaited);
            if !inner.is_empty() {
                for (i, rec) in inner.into_iter().enumerate() {
                    let id = if i == 0 {
                        call_id.clone()
                    } else {
                        format!("{call_id}:{i}")
                    };
                    self.finish_step(id, rec, summary.clone()).await;
                }
                return;
            }
        }
        let info = match &self.denied {
            Some(command) if !ok && !is_retr_tool(&call.name) => {
                json!({ "denied": true, "text": command })
            }
            _ => Value::Null,
        };
        let rec = CallRecord {
            name: call.name,
            args: call.args,
            ok,
            started: call.started,
            ms: now.saturating_duration_since(call.started).as_millis() as u64,
            info,
        };
        self.finish_step(call_id, rec, summary).await;
    }

    async fn finish_step(&mut self, call_id: String, rec: CallRecord, summary: String) {
        let block = json!({
            "type": "tool",
            "id": call_id,
            "name": rec.name,
            "ok": rec.ok,
            "summary": summary,
            "info": rec.info,
            "at": self.since_start(rec.started),
            "ms": rec.ms,
        });
        match self.tool_block(&call_id) {
            Some(b) => *b = block,
            None => self.timeline_blocks.push(block),
        }
        let _ = self
            .events_tx
            .send(AgentEvent::ToolCallResult {
                session_id: self.session_id,
                call_id,
                name: rec.name,
                ok: rec.ok,
                summary,
                info: rec.info,
                ms: rec.ms,
            })
            .await;
    }

    async fn emit_usage(&self) {
        if self.tokens_in > 0 || self.tokens_out > 0 || self.context_used.is_some() {
            let ctx_used = self
                .context_used
                .unwrap_or(self.tokens_in + self.tokens_out);
            let _ = self
                .events_tx
                .send(AgentEvent::UsageUpdate {
                    session_id: self.session_id,
                    tokens_in: self.tokens_in,
                    tokens_out: self.tokens_out,
                    context_used: ctx_used,
                    context_limit: self.context_limit.unwrap_or(0),
                    cache_read_tokens: self.cache_read_tokens,
                })
                .await;
        }
    }
}

/// Ответ инструмента больше ~10 КБ `agy` складывает в файл, и модель идёт разбирать его скриптом.
const AGY_MAX_ANSWER_BYTES: usize = 9_000;

pub struct ExternalHarnessRunner;

/// Предупреждение о файлах `tl/`, изменённых за время хода в обход `stage_edits`.
fn direct_disk_edits_warning(
    db_path: &Path,
    tl_dir: &Path,
    pre_modified: &[String],
) -> Option<String> {
    let touched: Vec<String> = detect_unauthorized_disk_edits(db_path, tl_dir)
        .into_iter()
        .filter(|p| !pre_modified.contains(p))
        .collect();
    (!touched.is_empty()).then(|| {
        format!(
            "> ⚠️ **Integrity Tripwire:** внешний harness напрямую изменил файлы на диске в обход `stage_edits`: `{}`. Проверьте изменения перед экспортом.",
            touched.join("`, `")
        )
    })
}

impl ExternalHarnessRunner {
    /// Запускает один интерактивный ход чата через внешний CLI/ACP harness
    /// с 4-слойной изоляцией (MCP HTTP + bearer token + пустой sandbox + integrity tripwire).
    #[allow(clippy::too_many_arguments)]
    pub async fn run_chat_turn(
        db_path: &Path,
        tl_dir: Option<&Path>,
        mcp: Arc<McpService>,
        profile: HarnessProfile,
        model_override: Option<String>,
        reasoning_override: Option<Reasoning>,
        context_limit_override: Option<i64>,
        session_id: i64,
        user_prompt: String,
        attachments: Vec<EntryAttachment>,
        reuse_user_message_id: Option<i64>,
        inbox: Inbox,
        events_tx: mpsc::Sender<AgentEvent>,
        cancel: CancellationToken,
    ) -> Result<String, AgentError> {
        let model_name = model_override
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(profile.default_model.trim())
            .to_string();
        let reasoning = reasoning_override.unwrap_or(profile.reasoning);
        let resolved_ctx_limit = context_limit_override
            .filter(|&v| v > 0)
            .or_else(|| resolve_harness_model_context_limit(&profile, &model_name));

        let display_model = if model_name.is_empty() {
            profile.name.clone()
        } else {
            format!("{}:{}", profile.id, model_name)
        };
        let model_label = if model_name.is_empty() {
            profile.name.clone()
        } else {
            format!("{} · {}", profile.name, model_name)
        };
        let (prompt, fresh_prompt, run_id, prev_external_sid, user_msg_id) = {
            let db = ProjectDb::open(db_path)?;
            let (prompt, atts) = if let Some(msg_id) = reuse_user_message_id {
                let msg = db.get_chat_message(msg_id)?;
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

            let run_id = db.start_agent_run(
                profile.driver_kind.as_str(),
                Some(&display_model),
                Some(&truncate_chars(&prompt, 80)),
            )?;
            let user_msg_id = if let Some(msg_id) = reuse_user_message_id {
                db.update_chat_message_run_id(msg_id, run_id)?;
                msg_id
            } else {
                let attach_json = if atts.is_empty() {
                    None
                } else {
                    Some(serde_json::to_string(&atts).unwrap_or_default())
                };
                db.append_chat_message(
                    session_id,
                    Some(run_id),
                    "user",
                    &prompt,
                    None,
                    attach_json.as_deref(),
                )?
                .id
            };

            // Сессия этого же CLI продолжается. То, что прошло мимо неё (другое подключение,
            // API), она получает вместе с запросом, а новая сессия получает всю историю.
            let cli = db.get_cli_session(session_id, &profile.id)?;
            let budget = history_budget(resolved_ctx_limit);
            let history = |after| chat_history(&db, session_id, after, user_msg_id, budget);
            let missed = match &cli {
                Some(cli) => history(cli.synced_msg_id)?,
                None => None,
            };
            let full = history(0)?;

            db.set_chat_session_driver_meta(
                session_id,
                profile.driver_kind.as_str(),
                Some(&profile.id),
                if model_name.is_empty() {
                    None
                } else {
                    Some(&model_name)
                },
            )?;
            db.update_chat_session_telemetry(session_id, "running", 0, 0, None, None)?;

            let full_prompt = prompt + &attached_lines(&db, &atts);
            let with = |history: Option<String>| history.unwrap_or_default() + &full_prompt;
            (
                with(missed),
                with(full),
                run_id,
                cli.map(|c| c.external_session_id),
                user_msg_id,
            )
        };

        // Снимок внешне изменённых файлов ДО хода (чтобы tripwire поймал именно новые правки этого хода).
        let pre_modified = tl_dir
            .map(|d| detect_unauthorized_disk_edits(db_path, d))
            .unwrap_or_default();

        let run = RunCell::new(Some(run_id));
        // Ход могли остановить, пока он ждал завершения предыдущего: тогда CLI не запускаем.
        let res = if cancel.is_cancelled() {
            Err(AgentError::Cancelled)
        } else {
            Self::run_prompt(
                db_path,
                mcp,
                &profile,
                if model_name.is_empty() {
                    None
                } else {
                    Some(model_name.as_str())
                },
                reasoning,
                session_id,
                turn_scope(&profile, run.clone()),
                SYSTEM_PROMPT_TRANSLATOR,
                prev_external_sid.as_deref(),
                Prompt {
                    resumed: &prompt,
                    fresh: &fresh_prompt,
                    synced_msg_id: Some(user_msg_id),
                    announce_lost: true,
                    live: Some(LiveChat {
                        inbox: inbox.clone(),
                        log: TurnLog {
                            db_path: db_path.to_path_buf(),
                            session_id,
                            run: run.clone(),
                            driver: profile.driver_kind.as_str(),
                            run_model: display_model,
                            model_label: model_label.clone(),
                        },
                    }),
                },
                &events_tx,
                cancel,
            )
            .await
        };

        inbox.close();
        let run_id = run.get().unwrap_or(run_id);

        // Слой 4 изоляции: проверяем при любом исходе — отменённый или упавший harness
        // тоже мог успеть изменить файлы.
        let tripwire_warning =
            tl_dir.and_then(|dir| direct_disk_edits_warning(db_path, dir, &pre_modified));

        let db = ProjectDb::open(db_path)?;
        if let (Some(warn), Err(_)) = (&tripwire_warning, &res) {
            let _ = db.append_chat_message(session_id, Some(run_id), "assistant", warn, None, None);
        }
        match res {
            Ok(mut out) => {
                if let Some(ref warn) = tripwire_warning {
                    out.final_text.push_str("\n\n");
                    out.final_text.push_str(warn);
                    out.timeline_blocks
                        .push(json!({ "type": "text", "text": warn }));
                }

                let tools_json = Some(
                    serde_json::to_string(&json!({
                        "version": 2,
                        "duration_ms": out.duration_ms,
                        "model": model_label,
                        "blocks": out.timeline_blocks,
                    }))
                    .unwrap_or_default(),
                );
                let answer = db.append_chat_message(
                    session_id,
                    Some(run_id),
                    "assistant",
                    &out.final_text,
                    tools_json.as_deref(),
                    None,
                )?;
                if let Some(ref ext_sid) = out.external_session_id {
                    db.set_cli_session(&CliSessionRow {
                        session_id,
                        profile_id: profile.id.clone(),
                        external_session_id: ext_sid.clone(),
                        synced_msg_id: answer.id,
                    })?;
                }
                db.finish_agent_run(run_id, "completed", out.tokens_in, out.tokens_out)?;
                let eff_ctx_used = out.context_used.or_else(|| {
                    if out.tokens_in > 0 {
                        Some(out.tokens_in + out.tokens_out)
                    } else {
                        None
                    }
                });
                let eff_ctx_limit = out.context_limit.or(resolved_ctx_limit);
                db.update_chat_session_telemetry(
                    session_id,
                    "idle",
                    out.tokens_in,
                    out.tokens_out,
                    eff_ctx_used,
                    eff_ctx_limit,
                )?;
                let _ = db.add_session_cache_read_tokens(session_id, out.cache_read_tokens);
                let _ = events_tx
                    .send(AgentEvent::Done {
                        session_id,
                        run_id,
                        final_text: out.final_text.clone(),
                        duration_ms: out.duration_ms,
                    })
                    .await;
                Ok(out.final_text)
            }
            Err(AgentError::Cancelled) => {
                let _ = db.finish_agent_run(run_id, "cancelled", 0, 0);
                let cancel_status = db
                    .get_chat_session(session_id)
                    .ok()
                    .filter(|s| s.kind == "subagent")
                    .map(|_| "cancelled")
                    .unwrap_or("idle");
                let _ =
                    db.update_chat_session_telemetry(session_id, cancel_status, 0, 0, None, None);
                if let Some(message) = tripwire_warning {
                    let _ = events_tx
                        .send(AgentEvent::Error {
                            session_id,
                            code: "E_TRIPWIRE".to_string(),
                            message,
                        })
                        .await;
                }
                Err(AgentError::Cancelled)
            }
            Err(err) => {
                let _ = db.finish_agent_run(run_id, "failed", 0, 0);
                let _ = db.update_chat_session_telemetry(session_id, "failed", 0, 0, None, None);
                let _ = events_tx
                    .send(AgentEvent::Error {
                        session_id,
                        code: classify_harness_error_code(&err.to_string()).to_string(),
                        message: match &tripwire_warning {
                            Some(warn) => format!("{err}\n\n{warn}"),
                            None => err.to_string(),
                        },
                    })
                    .await;
                Err(err)
            }
        }
    }

    /// Выполняет один промпт через выбранный внешний harness поверх локального `McpHttpServer`
    /// и пустого `sandbox_dir` (используется и в интерактивном чате, и в `HarnessBatchWorker`).
    #[allow(clippy::too_many_arguments)]
    pub async fn run_single_prompt(
        db_path: &Path,
        mcp: Arc<McpService>,
        profile: &HarnessProfile,
        model_override: Option<&str>,
        reasoning: Reasoning,
        session_id: i64,
        run_id: Option<i64>,
        external_session_id: Option<&str>,
        prompt: &str,
        events_tx: &mpsc::Sender<AgentEvent>,
        cancel: CancellationToken,
    ) -> Result<HarnessTurnOutput, AgentError> {
        Self::run_worker_prompt(
            db_path,
            mcp,
            profile,
            model_override,
            reasoning,
            session_id,
            run_id,
            external_session_id,
            prompt,
            prompt,
            events_tx,
            cancel,
        )
        .await
    }

    /// То же, но с отдельным текстом на случай, если прошлая сессия CLI не нашлась.
    #[allow(clippy::too_many_arguments)]
    pub async fn run_worker_prompt(
        db_path: &Path,
        mcp: Arc<McpService>,
        profile: &HarnessProfile,
        model_override: Option<&str>,
        reasoning: Reasoning,
        session_id: i64,
        run_id: Option<i64>,
        external_session_id: Option<&str>,
        prompt: &str,
        fresh_prompt: &str,
        events_tx: &mpsc::Sender<AgentEvent>,
        cancel: CancellationToken,
    ) -> Result<HarnessTurnOutput, AgentError> {
        Self::run_prompt(
            db_path,
            mcp,
            profile,
            model_override,
            reasoning,
            session_id,
            turn_scope(profile, RunCell::new(run_id)),
            SYSTEM_PROMPT_TRANSLATOR,
            external_session_id,
            Prompt {
                resumed: prompt,
                fresh: fresh_prompt,
                synced_msg_id: Some(0),
                announce_lost: false,
                live: None,
            },
            events_tx,
            cancel,
        )
        .await
    }

    /// Короткий служебный запрос рядом с чатом: свой системный промпт, без инструментов
    /// и без следов в самом чате.
    #[allow(clippy::too_many_arguments)]
    pub async fn run_bare_prompt(
        db_path: &Path,
        mcp: Arc<McpService>,
        profile: &HarnessProfile,
        model: Option<&str>,
        reasoning: Reasoning,
        session_id: i64,
        system_prompt: &'static str,
        prompt: &str,
        cancel: CancellationToken,
    ) -> Result<String, AgentError> {
        let mut scope = TurnScope::new(None);
        scope.tools = false;
        let (tx, rx) = mpsc::channel(1);
        drop(rx);
        let out = Self::run_prompt(
            db_path,
            mcp,
            profile,
            model,
            reasoning,
            // Отдельный каталог: в каталоге чата прямо сейчас может работать сам агент.
            -session_id,
            scope,
            system_prompt,
            None,
            Prompt {
                resumed: prompt,
                fresh: prompt,
                synced_msg_id: None,
                announce_lost: false,
                live: None,
            },
            &tx,
            cancel,
        )
        .await;
        // Остальные программы не сохраняют такую сессию сами, а в ACP этого не попросить.
        if let (DriverKind::Acp, Ok(out)) = (profile.driver_kind, &out) {
            if let Some(id) = &out.external_session_id {
                delete_cli_session(profile, id).await;
            }
        }
        remove_sandbox_dir(db_path, -session_id);
        Ok(out?.final_text)
    }

    #[allow(clippy::too_many_arguments)]
    async fn run_prompt(
        db_path: &Path,
        mcp: Arc<McpService>,
        profile: &HarnessProfile,
        model_override: Option<&str>,
        reasoning: Reasoning,
        session_id: i64,
        mut scope: TurnScope,
        system_prompt: &'static str,
        external_session_id: Option<&str>,
        mut prompt: Prompt<'_>,
        events_tx: &mpsc::Sender<AgentEvent>,
        cancel: CancellationToken,
    ) -> Result<HarnessTurnOutput, AgentError> {
        let binary = resolve_harness_binary(profile).ok_or_else(|| {
            AgentError::Other(format!(
                "Внешний harness «{}» не найден в PATH. Проверьте установку или укажите путь в Настройках → Внешние Harness'ы.",
                profile.name
            ))
        })?;
        let sandbox_dir = prepare_sandbox_dir(db_path, session_id)
            .map_err(|e| AgentError::Other(format!("не удалось создать sandbox-каталог: {e}")))?;

        let live = prompt
            .live
            .take()
            .filter(|_| Delivery::for_harness(profile) == Delivery::Step)
            .map(|chat| {
                let (tx, rx) = mpsc::channel(1);
                scope.before_answer = Some(steer_hook(chat.inbox, tx));
                (chat.log, rx)
            });

        let log = scope.log.clone();
        let mut mcp_handle = McpHttpServer::start_for_turn(mcp, scope)
            .await
            .map_err(|e| AgentError::Other(format!("не удалось запустить ReTR MCP HTTP: {e}")))?;

        let mut acc =
            TurnAccumulator::new(session_id, events_tx).with_profile(&profile.id, &profile.name);
        acc.log = log;
        acc.system_prompt = system_prompt;
        if let Some(lim) = resolve_harness_model_context_limit(
            profile,
            model_override.unwrap_or(profile.default_model.as_str()),
        ) {
            acc.context_limit = Some(lim);
        }

        if let Some((log, steers)) = live {
            acc.log_to = Some(log);
            acc.steers = Some(steers);
        }
        acc.ephemeral = prompt.synced_msg_id.is_none();
        acc.announce_lost = prompt.announce_lost;
        acc.store = prompt.synced_msg_id.map(|synced_msg_id| SessionStore {
            db_path: db_path.to_path_buf(),
            synced_msg_id,
        });

        let mut resume = external_session_id.filter(|s| !s.trim().is_empty());
        if let Some(id) = resume {
            if profile.driver_kind == DriverKind::PiRpc
                && !pi_session_exists(profile, id, &sandbox_dir)
            {
                acc.session_lost().await;
                resume = None;
            }
        }
        let driver_res = loop {
            let call = DriverCall {
                binary: &binary,
                profile,
                sandbox_dir: &sandbox_dir,
                mcp_url: &mcp_handle.url,
                mcp_token: &mcp_handle.bearer_token,
                model: model_override.map(str::trim).filter(|m| !m.is_empty()),
                reasoning,
                resume,
                prompt: &prompt,
                cancel: &cancel,
            };
            let res = match profile.driver_kind {
                DriverKind::Acp => run_acp_turn(call, &mut acc).await,
                DriverKind::ClaudeCode => run_claude_turn(call, &mut acc).await,
                DriverKind::Codex => run_codex_turn(call, &mut acc).await,
                DriverKind::PiRpc => run_pi_turn(call, &mut acc).await,
                DriverKind::BuiltinApi => Err(AgentError::Other(
                    "ExternalHarnessRunner cannot execute BuiltinApi driver".into(),
                )),
            };
            match res {
                Err(e) if resume.is_some() && acc.is_untouched() && is_lost_session(&e) => {
                    acc.session_lost().await;
                    resume = None;
                }
                other => break other,
            }
        };

        mcp_handle.shutdown();
        driver_res?;

        // Для Codex подтягиваем точный `last_token_usage` и `model_context_window` из локального rollout-лога,
        // чтобы контекстное окно показывало реальное заполнение, а не сумму всех промежуточных tool-шагов.
        if profile.driver_kind == DriverKind::Codex {
            if let Some(tel) = read_codex_rollout_telemetry_for_profile(
                profile,
                acc.external_session_id.as_deref(),
            ) {
                if let Some(last_ctx) = tel.last_context_tokens {
                    acc.context_used = Some(last_ctx);
                }
                if let Some(win) = tel.model_context_window {
                    acc.context_limit = Some(win);
                }
                if let Some(q) = tel.quota {
                    record_live_harness_quota(q);
                }
            }
        }

        acc.emit_usage().await;

        Ok(HarnessTurnOutput {
            final_text: acc.final_text,
            timeline_blocks: acc.timeline_blocks,
            external_session_id: acc.external_session_id,
            tokens_in: acc.tokens_in,
            tokens_out: acc.tokens_out,
            cache_read_tokens: acc.cache_read_tokens,
            context_used: acc.context_used,
            context_limit: acc.context_limit,
            duration_ms: acc.started.elapsed().as_millis() as u64,
        })
    }
}

fn turn_scope(profile: &HarnessProfile, run: RunCell) -> TurnScope {
    let mut scope = TurnScope::new(None);
    scope.run = run;
    if profile.resolved_kind() == HarnessKind::Antigravity {
        scope.max_bytes = AGY_MAX_ANSWER_BYTES;
    }
    scope
}

/// Всё, что нужно драйверу для одного запуска программы.
struct DriverCall<'a> {
    binary: &'a Path,
    profile: &'a HarnessProfile,
    sandbox_dir: &'a Path,
    mcp_url: &'a str,
    mcp_token: &'a str,
    model: Option<&'a str>,
    reasoning: Reasoning,
    resume: Option<&'a str>,
    prompt: &'a Prompt<'a>,
    cancel: &'a CancellationToken,
}

impl DriverCall<'_> {
    fn text(&self) -> &str {
        if self.resume.is_some() {
            self.prompt.resumed
        } else {
            self.prompt.fresh
        }
    }
}

/// Так Claude Code и Codex отвечают, когда продолжать нечего. ACP-драйвер узнаёт это сам
/// по ответу на `session/load`.
fn is_lost_session(err: &AgentError) -> bool {
    let text = err.to_string().to_ascii_lowercase();
    text.contains("no conversation found") || text.contains("no rollout found")
}

fn startup_error(name: &str, limit: Duration) -> AgentError {
    AgentError::Other(format!(
        "{name} не отвечает уже {} с. Проверьте, что программа запускается и вход выполнен.",
        limit.as_secs()
    ))
}

/// Шаг запуска, на который программа обязана ответить быстро.
async fn startup_step<T>(
    name: &str,
    limit: Duration,
    step: impl Future<Output = Result<T, AgentError>>,
) -> Result<T, AgentError> {
    tokio::time::timeout(limit, step)
        .await
        .unwrap_or_else(|_| Err(startup_error(name, limit)))
}

/// Собирает конец stderr: причина сбоя обычно в последних строках.
fn collect_stderr(stderr: Option<ChildStderr>) -> JoinHandle<String> {
    const MAX: usize = 4000;
    tokio::spawn(async move {
        let mut out = String::new();
        if let Some(stderr) = stderr {
            let mut lines = BufReader::new(stderr).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                out.push_str(&line);
                out.push('\n');
                if out.len() > 2 * MAX {
                    out = last_chars(&out, MAX);
                }
            }
        }
        last_chars(out.trim(), MAX)
    })
}

fn unix_millis() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis())
}

fn last_chars(s: &str, max: usize) -> String {
    let skip = s.chars().count().saturating_sub(max);
    s.chars().skip(skip).collect()
}

/// Разбор потока JSON-строк от Claude Code, Codex и pi.
struct CliStream {
    kind: DriverKind,
    /// Claude присылает ответ по частям, целые блоки повторять не нужно.
    saw_deltas: bool,
    err: Option<String>,
    /// Программа сообщила, что ход завершён. Без этого ответ считается оборванным.
    finished: bool,
}

impl CliStream {
    fn new(kind: DriverKind) -> Self {
        Self {
            kind,
            saw_deltas: false,
            err: None,
            finished: false,
        }
    }

    async fn feed(&mut self, v: &Value, acc: &mut TurnAccumulator<'_>) {
        match self.kind {
            DriverKind::ClaudeCode => parse_claude_stream_event(v, self, acc).await,
            DriverKind::Codex => parse_codex_event(v, self, acc).await,
            DriverKind::PiRpc => parse_pi_event(v, self, acc).await,
            DriverKind::Acp | DriverKind::BuiltinApi => {}
        }
    }
}

/// Сколько ждать выхода программы, которая уже закончила ход.
const EXIT_TIMEOUT: Duration = Duration::from_secs(10);

/// Сообщение для программы, которая читает их со stdin по одному. Codex читает весь ввод
/// как один запрос, поэтому дописать ему нельзя.
fn stdin_message(kind: DriverKind, text: &str, first: bool) -> Option<String> {
    let msg = match kind {
        DriverKind::ClaudeCode => json!({
            "type": "user",
            "message": { "role": "user", "content": [{ "type": "text", "text": text }] }
        }),
        DriverKind::PiRpc => {
            json!({ "type": if first { "prompt" } else { "steer" }, "message": text })
        }
        DriverKind::Codex | DriverKind::Acp | DriverKind::BuiltinApi => return None,
    };
    Some(format!("{msg}\n"))
}

type StdinLine = (String, Option<oneshot::Sender<()>>);

/// Пишет в stdin отдельно от чтения: большой запрос иначе мог бы упереться в заполненный вывод.
/// Ввод закрывается, когда закрыт канал.
fn write_stdin(stdin: Option<ChildStdin>) -> mpsc::UnboundedSender<StdinLine> {
    let (tx, mut rx) = mpsc::unbounded_channel::<StdinLine>();
    tokio::spawn(async move {
        let Some(mut stdin) = stdin else { return };
        while let Some((text, sent)) = rx.recv().await {
            if stdin.write_all(text.as_bytes()).await.is_err() || stdin.flush().await.is_err() {
                return;
            }
            if let Some(sent) = sent {
                let _ = sent.send(());
            }
        }
        let _ = stdin.shutdown().await;
    });
    tx
}

async fn next_steer(steers: &mut Option<mpsc::Receiver<Steer>>) -> Steer {
    if let Some(rx) = steers {
        if let Some(steer) = rx.recv().await {
            return steer;
        }
    }
    std::future::pending().await
}

/// Запускает программу, которая печатает события хода JSON-строками, и читает их до конца.
async fn run_json_lines(
    mut cmd: Command,
    name: &str,
    kind: DriverKind,
    input: &str,
    acc: &mut TurnAccumulator<'_>,
    cancel: &CancellationToken,
) -> Result<(), AgentError> {
    let mut child = cmd
        .spawn()
        .map_err(|e| AgentError::Other(format!("не удалось запустить {name}: {e}")))?;
    let first = stdin_message(kind, input, true);
    let mut stdin = Some(write_stdin(child.stdin.take()));
    if let Some(tx) = &stdin {
        let _ = tx.send((first.clone().unwrap_or_else(|| input.to_string()), None));
    }
    if first.is_none() {
        stdin = None;
    }
    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| AgentError::Other(format!("{name}: stdout unavailable")))?;
    let stderr_task = collect_stderr(child.stderr.take());

    let mut lines = BufReader::new(stdout).lines();
    let mut stream = CliStream::new(kind);
    let mut steers = acc.steers.take();
    let startup = tokio::time::sleep(acc.startup_timeout);
    tokio::pin!(startup);
    let exit = tokio::time::sleep(EXIT_TIMEOUT);
    tokio::pin!(exit);
    let mut answered = false;
    let mut leaving = false;
    let read = loop {
        let line = tokio::select! {
            // Сначала дочитываем вывод: начатый шаг должен быть виден раньше сообщения.
            biased;
            _ = cancel.cancelled() => break Err(AgentError::Cancelled),
            line = lines.next_line() => line,
            steer = next_steer(&mut steers), if stdin.is_some() => {
                let text = ProjectDb::open(&acc.db_path())
                    .map(|db| prompt_text(&db, &steer.messages))
                    .ok()
                    .and_then(|text| stdin_message(kind, &text, false));
                if let (Some(text), Some(tx)) = (text, &stdin) {
                    if tx.send((text, Some(steer.sent))).is_ok() {
                        acc.unread.extend(steer.messages);
                    }
                }
                continue;
            }
            _ = &mut startup, if !answered => break Err(startup_error(name, acc.startup_timeout)),
            _ = &mut exit, if leaving => {
                let _ = child.kill().await;
                break Ok(());
            }
        };
        match line {
            Ok(Some(line)) => {
                if let Ok(v) = serde_json::from_str::<Value>(line.trim()) {
                    answered = true;
                    stream.feed(&v, acc).await;
                }
            }
            Ok(None) => break Ok(()),
            Err(e) => break Err(AgentError::Other(format!("{name}: stdout read: {e}"))),
        }
        // Ввод держали открытым ради новых сообщений, без этого программа не выйдет.
        if stream.finished && stdin.take().is_some() && acc.unread.is_empty() {
            leaving = true;
            exit.as_mut()
                .reset(tokio::time::Instant::now() + EXIT_TIMEOUT);
        }
    };
    acc.steers = steers;
    if let Err(e) = read {
        let _ = child.kill().await;
        return Err(e);
    }

    let status = child
        .wait()
        .await
        .map_err(|e| AgentError::Other(format!("{name}: wait: {e}")))?;
    let stderr = stderr_task.await.unwrap_or_default();
    if let Some(err) = stream.err {
        return Err(AgentError::Other(err));
    }
    if stream.finished {
        return Ok(());
    }
    let what = if acc.is_untouched() {
        "завершился без ответа"
    } else {
        "оборвал ответ на середине"
    };
    let code = status
        .code()
        .map_or_else(|| "неизвестен".to_string(), |c| c.to_string());
    let mut msg = format!("{name} {what} (код {code})");
    if !stderr.is_empty() {
        msg.push_str(&format!(": {}", last_chars(&stderr, 400)));
    }
    Err(AgentError::Other(msg))
}

/// Драйвер 1: ACP (Agent Client Protocol) — Antigravity (`agy acp`) и OpenCode (`opencode acp`).
async fn run_acp_turn(
    call: DriverCall<'_>,
    acc: &mut TurnAccumulator<'_>,
) -> Result<(), AgentError> {
    let profile = call.profile;
    let mut args = vec!["acp".to_string()];
    if profile.resolved_kind() == HarnessKind::Antigravity {
        let pdir = harness_profile_dir(&profile.id);
        args.push("--stdio".to_string());
        args.push("--app-data-dir".to_string());
        // Имя каталога внутри `--gemini-dir`: абсолютный путь `agy` 1.6 отвергает («must not be absolute»).
        args.push(AGY_APP_DATA_DIR_NAME.to_string());
        args.push("--gemini-dir".to_string());
        args.push(agy_profile_gemini_dir(&pdir).to_string_lossy().to_string());
        if profile.strict_isolation {
            args.push("--sandbox".to_string());
        }
    }
    args.extend(profile.extra_args.iter().cloned());

    let mut cmd = build_profile_cli_command(call.binary, profile, &args);
    cmd.current_dir(call.sandbox_dir);
    let ask_builtin_tools = profile.strict_isolation
        && profile.resolved_kind() == HarnessKind::Opencode
        && is_opencode_zen_model(call.model.unwrap_or(&profile.default_model));
    if ask_builtin_tools {
        cmd.env(
            "OPENCODE_CONFIG_CONTENT",
            r#"{"permission":{"*":"ask","retr_*":"allow"}}"#,
        );
    }
    let mut child = cmd.spawn().map_err(|e| {
        AgentError::Other(format!("не удалось запустить {} acp: {e}", profile.name))
    })?;

    let mut stdin = child
        .stdin
        .take()
        .ok_or_else(|| AgentError::Other("ACP stdin unavailable".into()))?;
    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| AgentError::Other("ACP stdout unavailable".into()))?;
    let stderr_task = collect_stderr(child.stderr.take());

    let mut lines = BufReader::new(stdout).lines();
    let is_opencode = profile.resolved_kind() == HarnessKind::Opencode;
    let cwd = call.sandbox_dir.to_string_lossy().into_owned();
    let mcp_servers = json!([{
        "type": "http",
        "name": "retr",
        "url": call.mcp_url,
        "headers": [{ "name": "Authorization", "value": format!("Bearer {}", call.mcp_token) }]
    }]);

    let warn = |text: &str| {
        if ask_builtin_tools {
            format!("{BUILTIN_TOOLS_WARNING}\n\n{text}")
        } else {
            text.to_string()
        }
    };
    let (resumed, fresh) = (warn(call.prompt.resumed), warn(call.prompt.fresh));
    let res = run_acp_protocol(
        &mut lines,
        &mut stdin,
        is_opencode,
        profile.strict_isolation,
        &cwd,
        &mcp_servers,
        call.model,
        call.reasoning,
        call.resume,
        &resumed,
        &fresh,
        acc,
        call.cancel,
    )
    .await;

    drop(stdin);
    let _ = tokio::time::timeout(Duration::from_millis(350), child.wait()).await;
    let _ = child.kill().await;
    let _ = child.wait().await;
    let stderr_str = stderr_task.await.unwrap_or_default();
    if let Err(err) = res {
        if matches!(err, AgentError::Cancelled) {
            return Err(AgentError::Cancelled);
        }
        let extra = stderr_str.trim();
        if !extra.is_empty() && !err.to_string().contains(extra) {
            return Err(AgentError::Other(format!(
                "{err} | stderr: {}",
                truncate_chars(extra, 300)
            )));
        }
        return Err(err);
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
async fn run_acp_protocol<R, W>(
    lines: &mut tokio::io::Lines<R>,
    stdin: &mut W,
    is_opencode: bool,
    strict_isolation: bool,
    cwd: &str,
    mcp_servers: &Value,
    model_override: Option<&str>,
    reasoning: Reasoning,
    external_session_id: Option<&str>,
    resumed_prompt: &str,
    fresh_prompt: &str,
    acc: &mut TurnAccumulator<'_>,
    cancel: &CancellationToken,
) -> Result<(), AgentError>
where
    R: AsyncBufRead + Unpin,
    W: AsyncWrite + Unpin,
{
    // 1. initialize (Слой 2 изоляции: fs и terminal явно отключены в clientCapabilities!)
    let init_req = json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "initialize",
        "params": {
            "protocolVersion": 1,
            "clientInfo": { "name": "ReTR", "version": env!("CARGO_PKG_VERSION") },
            "clientCapabilities": {
                "fs": { "readTextFile": !strict_isolation, "writeTextFile": false },
                "terminal": false
            }
        }
    });
    let limit = acc.startup_timeout;
    let name = acc.profile_name.clone();
    write_ndjson(stdin, &init_req).await?;
    let mut latest_config_options: Option<Value> = None;
    let _init_resp = startup_step(
        &name,
        limit,
        wait_acp_response(
            lines,
            stdin,
            1,
            strict_isolation,
            acc,
            &mut latest_config_options,
            cancel,
        ),
    )
    .await?;

    // 2. session/new (или session/load при наличии сохранённого external_session_id)
    let mut resumed = false;
    let mut next_id: i64 = 2;
    let mut session = None;
    if let Some(prev_id) = external_session_id {
        let req = json!({
            "jsonrpc": "2.0",
            "id": next_id,
            "method": "session/load",
            "params": { "sessionId": prev_id, "cwd": cwd, "mcpServers": mcp_servers }
        });
        write_ndjson(stdin, &req).await?;
        // session/load может переслать всю прошлую переписку — отбрасываем повтор,
        // но сохраняем актуальные config_option_update, если сервер их пришлёт.
        let (discard, sink) = mpsc::channel(1);
        drop(sink);
        let mut replay = TurnAccumulator::new(acc.session_id, &discard);
        latest_config_options = None;
        let loaded = tokio::time::timeout(
            limit,
            wait_acp_response(
                lines,
                stdin,
                next_id,
                strict_isolation,
                &mut replay,
                &mut latest_config_options,
                cancel,
            ),
        )
        .await
        .map_err(|_| startup_error(&name, limit))?;
        match loaded {
            Ok(mut response) => {
                merge_config_options(&mut response, &latest_config_options);
                resumed = true;
                session = Some((prev_id.to_string(), response));
            }
            Err(AgentError::Cancelled) => return Err(AgentError::Cancelled),
            Err(_) => acc.session_lost().await,
        }
        next_id += 1;
    }

    let (acp_session_id, mut metadata) = if let Some(existing) = session {
        existing
    } else {
        latest_config_options = None;
        write_ndjson(
            stdin,
            &json!({
                "jsonrpc": "2.0",
                "id": next_id,
                "method": "session/new",
                "params": { "cwd": cwd, "mcpServers": mcp_servers }
            }),
        )
        .await?;
        let mut resp = startup_step(
            &name,
            limit,
            wait_acp_response(
                lines,
                stdin,
                next_id,
                strict_isolation,
                acc,
                &mut latest_config_options,
                cancel,
            ),
        )
        .await?;
        merge_config_options(&mut resp, &latest_config_options);
        next_id += 1;
        let sid = resp["sessionId"]
            .as_str()
            .ok_or_else(|| AgentError::Other("ACP session/new did not return sessionId".into()))?;
        (sid.to_string(), resp)
    };
    acc.set_session(&acp_session_id);

    // 3. Явный выбор модели и уровня рассуждения строго ДО session/prompt (отказ без генерации!).
    let requested_model = model_override.map(str::trim).filter(|m| !m.is_empty());
    if let Some(model) = requested_model {
        let model_opt = acp_option(&metadata, "model");
        if is_opencode {
            let opt = model_opt.ok_or_else(|| {
                AgentError::Other(
                    "OpenCode ACP не вернул параметр выбора модели (configOptions).".into(),
                )
            })?;
            let config_id = opt["id"].as_str().unwrap_or("model").to_string();
            let current = opt["currentValue"].as_str();
            if current != Some(model) {
                metadata = set_acp_config_option_verified(
                    lines,
                    stdin,
                    &acp_session_id,
                    &mut next_id,
                    "model",
                    &config_id,
                    model,
                    strict_isolation,
                    acc,
                    cancel,
                )
                .await
                .map_err(|e| match e {
                    AgentError::Cancelled => AgentError::Cancelled,
                    other => AgentError::Other(format!(
                        "OpenCode не применил выбранную модель {model}: {other}"
                    )),
                })?;
            }
        } else {
            let request = if let Some(opt) = model_opt {
                json!({
                    "jsonrpc": "2.0",
                    "id": next_id,
                    "method": "session/set_config_option",
                    "params": { "sessionId": acp_session_id, "configId": opt["id"], "value": model }
                })
            } else {
                json!({
                    "jsonrpc": "2.0",
                    "id": next_id,
                    "method": "session/set_model",
                    "params": { "sessionId": acp_session_id, "modelId": model }
                })
            };
            latest_config_options = None;
            write_ndjson(stdin, &request).await?;
            let mut response = startup_step(
                &name,
                limit,
                wait_acp_response(
                    lines,
                    stdin,
                    next_id,
                    strict_isolation,
                    acc,
                    &mut latest_config_options,
                    cancel,
                ),
            )
            .await?;
            merge_config_options(&mut response, &latest_config_options);
            next_id += 1;
            if response["configOptions"].is_array() {
                if let Some(actual) =
                    acp_option(&response, "model").and_then(|o| o["currentValue"].as_str())
                {
                    if !acp_model_matches(&response, actual, model) {
                        return Err(AgentError::Other(format!(
                            "ACP не выбрал модель {model} (активна {actual})"
                        )));
                    }
                }
                metadata = response;
            }
        }
    }

    if is_opencode {
        if let Some((config_id, value)) = opencode_effort(&metadata, reasoning)? {
            let config_id = config_id.to_string();
            let value = value.to_string();
            let response = set_acp_config_option_verified(
                lines,
                stdin,
                &acp_session_id,
                &mut next_id,
                "thought_level",
                &config_id,
                &value,
                strict_isolation,
                acc,
                cancel,
            )
            .await
            .map_err(|e| match e {
                AgentError::Cancelled => AgentError::Cancelled,
                other => AgentError::Other(format!(
                    "OpenCode не применил уровень рассуждения {value}: {other}"
                )),
            })?;
            // Убеждаемся, что после установки thought_level не сбросилась явно запрошенная модель.
            if let Some(model) = requested_model {
                if let Some(actual_model) =
                    acp_option(&response, "model").and_then(|o| o["currentValue"].as_str())
                {
                    if actual_model != model {
                        return Err(AgentError::Other(format!(
                            "OpenCode сбросил выбранную модель {model} (активна {actual_model}) при настройке рассуждения"
                        )));
                    }
                }
            }
        }
    }

    // 4. session/prompt
    let full_text_prompt = if resumed {
        resumed_prompt.to_string()
    } else {
        format!(
            "{}\n\n---\nЗапрос пользователя:\n{fresh_prompt}",
            acc.system_prompt
        )
    };
    let mut text = full_text_prompt;
    for attempt in 0.. {
        let prompt_id = next_id;
        next_id += 1;
        acc.denied = None;
        write_ndjson(
            stdin,
            &json!({
                "jsonrpc": "2.0",
                "id": prompt_id,
                "method": "session/prompt",
                "params": {
                    "sessionId": acp_session_id,
                    "prompt": [{ "type": "text", "text": text }]
                }
            }),
        )
        .await?;

        let mut prompt_cfg: Option<Value> = None;
        let res = wait_acp_response(
            lines,
            stdin,
            prompt_id,
            strict_isolation,
            acc,
            &mut prompt_cfg,
            cancel,
        )
        .await;

        if matches!(res, Err(AgentError::Cancelled)) {
            let cancel_notif = json!({
                "jsonrpc": "2.0",
                "method": "session/cancel",
                "params": { "sessionId": acp_session_id }
            });
            let _ = write_ndjson(stdin, &cancel_notif).await;
            return Err(AgentError::Cancelled);
        }

        // Отмену пользователя обработали выше. Здесь ход прервал сам CLI: `agy` так отвечает
        // на отказ ReTR в разрешении. Модель не виновата, поэтому просим её продолжить.
        if res?["stopReason"] != "cancelled" {
            break;
        }
        if acc.denied.is_some() && attempt < MAX_CONTINUES {
            text = CONTINUE_AFTER_DENIAL.to_string();
            continue;
        }
        acc.push_text(
            "\n\n⚠ Ход прерван: модель снова и снова вызывает инструмент, который ReTR не разрешает. Повторите запрос или выберите другую модель.",
        )
        .await;
        break;
    }
    Ok(())
}

/// Сколько раз ReTR сам продолжает ход, который CLI оборвал из-за отказа в разрешении.
const MAX_CONTINUES: usize = 3;

const CONTINUE_AFTER_DENIAL: &str = "Командная строка, файлы и веб в ReTR недоступны, поэтому последний вызов отклонён. Продолжай ту же задачу с места остановки только инструментами сервера `retr`. Длинные списки читай частями: передай `offset` из `next_offset` прошлого ответа. Не повторяй уже сделанное и не пересказывай этот отказ.";

/// Модели OpenCode Zen (`opencode/…`); без выбранной модели и аккаунта OpenCode берёт одну из них.
///
/// Бесплатные модели отвечают «Free usage limit reached», если запретить все встроенные инструменты,
/// поэтому для них инструменты остаются объявленными, а каждый вызов отклоняет ReTR.
fn is_opencode_zen_model(model: &str) -> bool {
    let model = model.trim();
    model.is_empty() || model.starts_with("opencode/")
}

const BUILTIN_TOOLS_WARNING: &str = "Используй только инструменты сервера `retr` (напрямую или через `execute`, если он есть). Файлы, командная строка, поиск по диску и веб запрещены: попытка обратиться к ним прервёт ход.";

/// Устанавливает `session/set_config_option` и проверяет `currentValue` в ответе.
/// При кратковременном расхождении состояния (например, при инициализации сессии OpenCode)
/// повторяет установку один раз; при неуспехе возвращает ошибку до запуска генерации.
#[allow(clippy::too_many_arguments)]
async fn set_acp_config_option_verified<R, W>(
    lines: &mut tokio::io::Lines<R>,
    stdin: &mut W,
    acp_session_id: &str,
    next_id: &mut i64,
    category: &str,
    config_id: &str,
    expected_value: &str,
    strict_isolation: bool,
    acc: &mut TurnAccumulator<'_>,
    cancel: &CancellationToken,
) -> Result<Value, AgentError>
where
    R: AsyncBufRead + Unpin,
    W: AsyncWrite + Unpin,
{
    let mut last_actual: Option<String> = None;
    for attempt in 0..2 {
        if attempt > 0 {
            tokio::select! {
                _ = cancel.cancelled() => return Err(AgentError::Cancelled),
                _ = tokio::time::sleep(Duration::from_millis(40)) => {}
            }
        }
        let req_id = *next_id;
        *next_id += 1;
        write_ndjson(
            stdin,
            &json!({
                "jsonrpc": "2.0",
                "id": req_id,
                "method": "session/set_config_option",
                "params": {
                    "sessionId": acp_session_id,
                    "configId": config_id,
                    "value": expected_value
                }
            }),
        )
        .await?;
        let mut updated_cfg: Option<Value> = None;
        let (name, limit) = (acc.profile_name.clone(), acc.startup_timeout);
        let mut response = startup_step(
            &name,
            limit,
            wait_acp_response(
                lines,
                stdin,
                req_id,
                strict_isolation,
                acc,
                &mut updated_cfg,
                cancel,
            ),
        )
        .await?;
        merge_config_options(&mut response, &updated_cfg);
        let actual = acp_option(&response, category)
            .or_else(|| acp_option(&response, config_id))
            .and_then(|opt| opt["currentValue"].as_str())
            .map(ToString::to_string);
        if actual.as_deref() == Some(expected_value) {
            return Ok(response);
        }
        last_actual = actual;
    }
    Err(AgentError::Other(match last_actual {
        Some(actual) => format!("активно значение `{actual}` вместо `{expected_value}`"),
        None => format!("сервер не подтвердил параметр `{config_id}`"),
    }))
}

fn merge_config_options(response: &mut Value, update_opts: &Option<Value>) {
    if !response["configOptions"].is_array() {
        if let Some(opts) = update_opts.as_ref().filter(|v| v.is_array()) {
            if let Some(obj) = response.as_object_mut() {
                obj.insert("configOptions".to_string(), opts.clone());
            }
        }
    }
}

async fn write_ndjson<W: AsyncWrite + Unpin>(stdin: &mut W, val: &Value) -> Result<(), AgentError> {
    let mut line =
        serde_json::to_string(val).map_err(|e| AgentError::Other(format!("json encode: {e}")))?;
    line.push('\n');
    stdin
        .write_all(line.as_bytes())
        .await
        .map_err(|e| AgentError::Other(format!("stdin write: {e}")))?;
    stdin
        .flush()
        .await
        .map_err(|e| AgentError::Other(format!("stdin flush: {e}")))?;
    Ok(())
}

fn acp_option<'a>(metadata: &'a Value, category: &str) -> Option<&'a Value> {
    metadata["configOptions"]
        .as_array()?
        .iter()
        .find(|o| o["category"] == category || o["id"] == category)
}

/// `agy` раскладывает `gemini-4-neon-high` на модель `gemini-4-neon` и `thought_level = high`.
fn acp_model_matches(metadata: &Value, actual: &str, requested: &str) -> bool {
    if actual == requested {
        return true;
    }
    let Some((base, level)) = split_agy_reasoning_suffix(requested) else {
        return false;
    };
    let current = acp_option(metadata, "thought_level").and_then(|o| o["currentValue"].as_str());
    actual == base && current.and_then(Reasoning::parse_strict) == Some(level)
}

fn opencode_effort(
    metadata: &Value,
    reasoning: Reasoning,
) -> Result<Option<(&str, &str)>, AgentError> {
    let Some(opt) =
        acp_option(metadata, "thought_level").or_else(|| acp_option(metadata, "effort"))
    else {
        if reasoning == Reasoning::Auto {
            return Ok(None);
        }
        return Err(AgentError::Other(
            "Выбранная модель OpenCode не поддерживает настройку рассуждения. Выберите «Авто»."
                .into(),
        ));
    };
    let options = opt["options"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|v| v["value"].as_str());
    let selected = options.into_iter().find(|v| {
        (*v == "default" && reasoning == Reasoning::Auto)
            || Reasoning::parse_strict(v) == Some(reasoning)
    });
    match (opt["id"].as_str(), selected) {
        (_, None) if reasoning == Reasoning::Auto => Ok(None),
        (Some(_), Some(value)) if opt["currentValue"] == value => Ok(None),
        (Some(id), Some(value)) => Ok(Some((id, value))),
        _ => Err(AgentError::Other(format!(
            "Уровень рассуждения {} недоступен для выбранной модели OpenCode",
            reasoning.as_str()
        ))),
    }
}

async fn wait_acp_response<R, W>(
    lines: &mut tokio::io::Lines<R>,
    stdin: &mut W,
    expected_id: i64,
    strict_isolation: bool,
    acc: &mut TurnAccumulator<'_>,
    latest_config_options: &mut Option<Value>,
    cancel: &CancellationToken,
) -> Result<Value, AgentError>
where
    R: AsyncBufRead + Unpin,
    W: AsyncWrite + Unpin,
{
    loop {
        let line_opt = tokio::select! {
            _ = cancel.cancelled() => return Err(AgentError::Cancelled),
            l = lines.next_line() => l.map_err(|e| AgentError::Other(format!("ACP stdout read: {e}")))?,
        };
        let Some(line) = line_opt else {
            return Err(AgentError::Other(
                "ACP-процесс завершился до ответа (проверьте авторизацию в CLI)".into(),
            ));
        };
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let Ok(msg) = serde_json::from_str::<Value>(trimmed) else {
            continue;
        };

        // Ответ на наш запрос по id
        if msg.get("id").and_then(|v| v.as_i64()) == Some(expected_id)
            && (msg.get("result").is_some() || msg.get("error").is_some())
        {
            if let Some(err) = msg.get("error") {
                let err_msg = err
                    .get("message")
                    .and_then(|m| m.as_str())
                    .unwrap_or("ACP error");
                return Err(AgentError::Other(err_msg.to_string()));
            }
            return Ok(msg.get("result").cloned().unwrap_or(Value::Null));
        }

        // Входящий запрос от ACP-сервера (напр. `session/request_permission` или запрещённые fs/terminal)
        if let (Some(req_id), Some(method)) =
            (msg.get("id"), msg.get("method").and_then(|m| m.as_str()))
        {
            let reply =
                handle_acp_server_request(req_id, method, msg.get("params"), strict_isolation);
            if method == "session/request_permission" {
                let call = msg.pointer("/params/toolCall").unwrap_or(&Value::Null);
                if !permission_allowed(call, strict_isolation) {
                    acc.denied = Some(denied_command(call));
                }
            }
            let _ = write_ndjson(stdin, &reply).await;
            continue;
        }

        // Потоковое уведомление `session/update`
        if msg.get("method").and_then(|m| m.as_str()) == Some("session/update") {
            if let Some(params) = msg.get("params") {
                let upd = params.get("update").unwrap_or(params);
                let kind = upd
                    .get("sessionUpdate")
                    .or_else(|| upd.get("type"))
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                if kind == "config_option_update" {
                    if let Some(opts) = upd.get("configOptions").filter(|v| v.is_array()) {
                        *latest_config_options = Some(opts.clone());
                    }
                }
                handle_acp_update(params, acc).await;
            }
        }
    }
}

/// Обрабатывает входящий JSON-RPC запрос от ACP-сервера:
/// под `strict_isolation` одобряет ТОЛЬКО вызовы инструментов ReTR MCP и отклоняет любые fs/shell запросы.
pub fn handle_acp_server_request(
    req_id: &Value,
    method: &str,
    params: Option<&Value>,
    strict_isolation: bool,
) -> Value {
    if method == "session/request_permission" {
        let p = params.unwrap_or(&Value::Null);
        let allow = permission_allowed(p.get("toolCall").unwrap_or(&Value::Null), strict_isolation);
        let options = p
            .get("options")
            .and_then(|o| o.as_array())
            .cloned()
            .unwrap_or_default();
        let pick_opt = |want_allow: bool| -> Option<String> {
            options.iter().find_map(|o| {
                let kind = o.get("kind").and_then(|k| k.as_str()).unwrap_or("");
                let id = o.get("optionId").and_then(|k| k.as_str())?;
                let matches = if want_allow {
                    kind.starts_with("allow")
                } else {
                    kind.starts_with("reject")
                };
                matches.then(|| id.to_string())
            })
        };
        let outcome = if let Some(opt_id) = pick_opt(allow) {
            json!({ "outcome": "selected", "optionId": opt_id })
        } else {
            json!({ "outcome": "cancelled" })
        };
        return json!({
            "jsonrpc": "2.0",
            "id": req_id,
            "result": { "outcome": outcome }
        });
    }

    // Любые прямые fs/terminal запросы отклоняются на уровне протокола (Слой 2 изоляции).
    json!({
        "jsonrpc": "2.0",
        "id": req_id,
        "error": {
            "code": -32601,
            "message": format!("Method `{method}` disabled by ReTR isolation sandbox")
        }
    })
}

/// Под изоляцией разрешены только инструменты ReTR.
fn permission_allowed(call: &Value, strict_isolation: bool) -> bool {
    let name = acp_tool_name(call).unwrap_or("").to_ascii_lowercase();
    !strict_isolation || is_retr_tool(retr_tool_name(&name))
}

/// Что именно хотела сделать программа: команда, а если её нет, название действия.
fn denied_command(call: &Value) -> String {
    ["/rawInput/CommandLine", "/rawInput/command", "/title"]
        .iter()
        .find_map(|p| call.pointer(p).and_then(|v| v.as_str()))
        .unwrap_or_default()
        .to_string()
}

/// Имя инструмента из ACP `toolCall`. `agy` 1.6 вызывает любой MCP-инструмент через `call_mcp_tool`,
/// поэтому свой инструмент узнаём по серверу и имени из аргументов, а не по заголовку для человека.
fn acp_tool_name(call: &Value) -> Option<&str> {
    let text = |pointer: &str| call.pointer(pointer).and_then(|v| v.as_str());
    match text("/name") {
        Some("call_mcp_tool") if text("/rawInput/ServerName") == Some("retr") => {
            text("/rawInput/ToolName")
        }
        Some(name) => Some(name),
        None => text("/title")
            .or_else(|| text("/rawInput/name"))
            .or_else(|| text("/kind")),
    }
}

async fn handle_acp_update(params: &Value, acc: &mut TurnAccumulator<'_>) {
    let upd = params.get("update").unwrap_or(params);
    let kind = upd
        .get("sessionUpdate")
        .or_else(|| upd.get("type"))
        .and_then(|v| v.as_str())
        .unwrap_or("");
    match kind {
        "agent_message_chunk" => {
            if let Some(txt) = upd.pointer("/content/text").and_then(|v| v.as_str()) {
                acc.push_text(txt).await;
            }
        }
        "agent_thought_chunk" => {
            if let Some(txt) = upd.pointer("/content/text").and_then(|v| v.as_str()) {
                acc.push_reasoning(txt).await;
            }
        }
        "tool_call" => {
            let cid = upd
                .get("toolCallId")
                .and_then(|v| v.as_str())
                .unwrap_or("acp_tool")
                .to_string();
            let title = acp_tool_name(upd).unwrap_or("tool").to_string();
            let raw = upd
                .pointer("/rawInput/Arguments")
                .or_else(|| upd.get("rawInput"))
                .cloned()
                .unwrap_or_else(|| json!({}));
            acc.push_tool_start(cid, title, raw).await;
        }
        "tool_call_update" => {
            let status = upd.get("status").and_then(|v| v.as_str()).unwrap_or("");
            if status == "completed" || status == "failed" {
                let cid = upd
                    .get("toolCallId")
                    .and_then(|v| v.as_str())
                    .unwrap_or("acp_tool")
                    .to_string();
                let title = acp_tool_name(upd).unwrap_or("tool").to_string();
                acc.push_tool_result(
                    cid,
                    title,
                    status == "completed",
                    if status == "completed" {
                        "ok".into()
                    } else {
                        "failed".into()
                    },
                )
                .await;
            }
        }
        "usage_update" => {
            if let Some(used) = upd.get("used").and_then(Value::as_i64).filter(|n| *n > 0) {
                acc.context_used = Some(used);
            }
            if let Some(size) = upd.get("size").and_then(Value::as_i64).filter(|n| *n > 0) {
                acc.context_limit = Some(size);
            }
        }
        _ => {}
    }
}

/// Драйвер 2: Claude Code (`claude -p --output-format stream-json --strict-mcp-config --tools ""`).
async fn run_claude_turn(
    call: DriverCall<'_>,
    acc: &mut TurnAccumulator<'_>,
) -> Result<(), AgentError> {
    let profile = call.profile;
    let mcp_cfg_path = call.sandbox_dir.join(".retr-claude-mcp.json");
    let mcp_cfg = json!({
        "mcpServers": {
            "retr": {
                "type": "http",
                "url": call.mcp_url,
                "headers": {
                    "Authorization": format!("Bearer {}", call.mcp_token)
                }
            }
        }
    });
    std::fs::write(&mcp_cfg_path, mcp_cfg.to_string())
        .map_err(|e| AgentError::Other(format!("write claude mcp config: {e}")))?;

    let mut args = vec![
        "-p".to_string(),
        "--input-format".to_string(),
        "stream-json".to_string(),
        "--output-format".to_string(),
        "stream-json".to_string(),
        "--verbose".to_string(),
        "--include-partial-messages".to_string(),
        "--strict-mcp-config".to_string(),
        "--mcp-config".to_string(),
        mcp_cfg_path.to_string_lossy().to_string(),
        "--permission-mode".to_string(),
        "bypassPermissions".to_string(),
        "--permission-prompts".to_string(),
        "none".to_string(),
        "--disable-slash-commands".to_string(),
        "--system-prompt".to_string(),
        acc.system_prompt.to_string(),
    ];
    if profile.strict_isolation {
        // `--tools ""` отключает все встроенные файловые/shell-инструменты Claude Code, оставляя только ReTR MCP!
        args.push("--tools".to_string());
        args.push(String::new());
    }
    if acc.ephemeral {
        args.push("--no-session-persistence".to_string());
    }
    if let Some(m) = call.model {
        args.push("--model".to_string());
        args.push(m.to_string());
    }
    if let Some(eff) = map_claude_effort(call.reasoning) {
        args.push("--effort".to_string());
        args.push(eff.to_string());
    }
    if let Some(id) = call.resume {
        args.push("--resume".to_string());
        args.push(id.to_string());
    }
    args.extend(profile.extra_args.iter().cloned());

    let mut cmd = build_profile_cli_command(call.binary, profile, &args);
    cmd.current_dir(call.sandbox_dir);
    let res = run_json_lines(
        cmd,
        "Claude Code",
        DriverKind::ClaudeCode,
        call.text(),
        acc,
        call.cancel,
    )
    .await;
    let _ = std::fs::remove_file(&mcp_cfg_path);
    res
}

async fn parse_claude_stream_event(
    v: &Value,
    stream: &mut CliStream,
    acc: &mut TurnAccumulator<'_>,
) {
    // Если сессия не нашлась, `result` повторяет её номер: такой запоминать нельзя.
    if v["type"] != "result" {
        if let Some(sid) = v.get("session_id").and_then(|s| s.as_str()) {
            acc.set_session(sid);
        }
    }
    match v.get("type").and_then(|t| t.as_str()).unwrap_or("") {
        "stream_event" => {
            if let Some(ev) = v.get("event") {
                if v["parent_tool_use_id"].is_null() {
                    track_claude_context(ev, acc);
                }
                if ev.get("type").and_then(|t| t.as_str()) == Some("content_block_delta") {
                    if let Some(delta) = ev.get("delta") {
                        match delta.get("type").and_then(|t| t.as_str()).unwrap_or("") {
                            "text_delta" => {
                                if let Some(txt) = delta.get("text").and_then(|t| t.as_str()) {
                                    stream.saw_deltas = true;
                                    acc.push_text(txt).await;
                                }
                            }
                            "thinking_delta" => {
                                if let Some(txt) = delta.get("thinking").and_then(|t| t.as_str()) {
                                    stream.saw_deltas = true;
                                    acc.push_reasoning(txt).await;
                                }
                            }
                            _ => {}
                        }
                    }
                }
            }
        }
        "assistant" => {
            if let Some(blocks) = v.pointer("/message/content").and_then(|c| c.as_array()) {
                for b in blocks {
                    match b.get("type").and_then(|t| t.as_str()).unwrap_or("") {
                        "tool_use" => {
                            let id = b
                                .get("id")
                                .and_then(|s| s.as_str())
                                .unwrap_or("tool")
                                .to_string();
                            let name = b
                                .get("name")
                                .and_then(|s| s.as_str())
                                .unwrap_or("tool")
                                .to_string();
                            let input = b.get("input").cloned().unwrap_or_else(|| json!({}));
                            acc.push_tool_start(id, name, input).await;
                        }
                        "text" if !stream.saw_deltas => {
                            if let Some(txt) = b.get("text").and_then(|s| s.as_str()) {
                                acc.push_text(txt).await;
                            }
                        }
                        "thinking" if !stream.saw_deltas => {
                            if let Some(txt) = b.get("thinking").and_then(|s| s.as_str()) {
                                acc.push_reasoning(txt).await;
                            }
                        }
                        _ => {}
                    }
                }
            }
        }
        "user" => {
            if let Some(blocks) = v.pointer("/message/content").and_then(|c| c.as_array()) {
                for b in blocks {
                    if b.get("type").and_then(|t| t.as_str()) == Some("tool_result") {
                        let id = b
                            .get("tool_use_id")
                            .and_then(|s| s.as_str())
                            .unwrap_or("tool")
                            .to_string();
                        let is_err = b.get("is_error").and_then(|x| x.as_bool()).unwrap_or(false);
                        acc.push_tool_result(
                            id,
                            "mcp".into(),
                            !is_err,
                            if is_err { "error".into() } else { "ok".into() },
                        )
                        .await;
                    }
                }
            }
        }
        "rate_limit_event" => {
            if let Some(info) = v.get("rate_limit_info").and_then(|x| x.as_object()) {
                let status = info
                    .get("status")
                    .and_then(|s| s.as_str())
                    .unwrap_or("allowed");
                let rl_type = info
                    .get("rateLimitType")
                    .or_else(|| info.get("rate_limit_type"))
                    .and_then(|s| s.as_str())
                    .unwrap_or("Лимит");
                let used = info
                    .get("utilization")
                    .and_then(|n| n.as_f64())
                    .map(|u| if u <= 1.0 { u * 100.0 } else { u }.clamp(0.0, 100.0));
                let resets_at = info
                    .get("resetsAt")
                    .or_else(|| info.get("resets_at"))
                    .and_then(|n| n.as_i64());
                let label = match rl_type {
                    "five_hour" => "5ч".to_string(),
                    "seven_day" => "7д".to_string(),
                    other => other.replace('_', " "),
                };
                // Пока до предела далеко, CLI присылает только статус «allowed» без процентов:
                // показывать его нечего.
                let used = used.or_else(|| (status == "rejected").then_some(100.0));
                if used.is_none() {
                    return;
                }
                upsert_live_harness_quota_window(
                    &acc.profile_id,
                    &acc.profile_name,
                    None,
                    QuotaWindow {
                        label,
                        used_percent: used,
                        resets_at,
                        detail: None,
                    },
                );
            }
        }
        "result" => {
            stream.finished = true;
            if let Some(u) = v.get("usage") {
                acc.tokens_in += u.get("input_tokens").and_then(|x| x.as_i64()).unwrap_or(0);
                acc.tokens_out += u.get("output_tokens").and_then(|x| x.as_i64()).unwrap_or(0);
                acc.cache_read_tokens += u
                    .get("cache_read_input_tokens")
                    .and_then(|x| x.as_i64())
                    .unwrap_or(0);
            }
            if v.get("is_error").and_then(|x| x.as_bool()).unwrap_or(false) {
                let errors: Vec<&str> = v["errors"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str)
                    .collect();
                let msg = v
                    .get("result")
                    .and_then(|s| s.as_str())
                    .map(ToString::to_string)
                    .or_else(|| (!errors.is_empty()).then(|| errors.join("; ")))
                    .unwrap_or_else(|| "Claude Code error".to_string());
                stream.err = Some(msg);
            } else if acc.final_text.trim().is_empty() {
                if let Some(txt) = v.get("result").and_then(|s| s.as_str()) {
                    acc.push_text(txt).await;
                }
            }
        }
        _ => {}
    }
}

/// Сколько контекста занял последний запрос к модели. Почти весь он приходит из кэша,
/// а итоговый `usage` хода складывает все шаги, поэтому для счётчика не годится.
fn track_claude_context(ev: &Value, acc: &mut TurnAccumulator<'_>) {
    let tokens = |v: &Value, key: &str| v[key].as_i64().unwrap_or(0);
    match ev["type"].as_str() {
        Some("message_start") => {
            let u = &ev["message"]["usage"];
            let input = tokens(u, "input_tokens")
                + tokens(u, "cache_read_input_tokens")
                + tokens(u, "cache_creation_input_tokens");
            if input > 0 {
                acc.context_input = input;
                acc.context_used = Some(input);
            }
        }
        Some("message_delta") if acc.context_input > 0 => {
            acc.context_used = Some(acc.context_input + tokens(&ev["usage"], "output_tokens"));
        }
        _ => {}
    }
}

/// Строит аргументы CLI и промпт для `codex exec` / `codex exec resume`
/// с гарантированной read-only песочницей в обоих режимах.
#[allow(clippy::too_many_arguments)]
fn build_codex_exec_args(
    profile: &HarnessProfile,
    sandbox_dir: &Path,
    mcp_url: &str,
    mcp_token: &str,
    model_override: Option<&str>,
    reasoning: Reasoning,
    external_session_id: Option<&str>,
    system_prompt: &str,
    prompt: &str,
) -> (Vec<String>, String) {
    if let Some(ext_id) = external_session_id.filter(|s| !s.trim().is_empty()) {
        let mut a = vec![
            "exec".to_string(),
            "resume".to_string(),
            "--json".to_string(),
            "--skip-git-repo-check".to_string(),
            "--trust".to_string(),
            "-c".to_string(),
            "sandbox_mode=\"read-only\"".to_string(),
            "-c".to_string(),
            "approval_policy=\"never\"".to_string(),
            "-c".to_string(),
            format!(
                "mcp_servers.retr.url={}",
                serde_json::to_string(mcp_url).unwrap_or_default()
            ),
            "-c".to_string(),
            format!(
                "mcp_servers.retr.http_headers={{Authorization={}}}",
                serde_json::to_string(&format!("Bearer {mcp_token}")).unwrap_or_default()
            ),
            "-c".to_string(),
            "mcp_servers.retr.required=true".to_string(),
        ];
        if let Some(m) = model_override.map(str::trim).filter(|s| !s.is_empty()) {
            a.push("-m".to_string());
            a.push(m.to_string());
        }
        if let Some(eff) = map_codex_reasoning_effort(reasoning) {
            a.push("-c".to_string());
            a.push(format!("model_reasoning_effort=\"{eff}\""));
        }
        a.extend(profile.extra_args.iter().cloned());
        a.push(ext_id.to_string());
        a.push("-".to_string());
        (a, prompt.to_string())
    } else {
        let mut a = vec![
            "exec".to_string(),
            "--json".to_string(),
            "--sandbox".to_string(),
            "read-only".to_string(),
            "--skip-git-repo-check".to_string(),
            "--trust".to_string(),
            "-C".to_string(),
            sandbox_dir.to_string_lossy().to_string(),
            "-c".to_string(),
            "approval_policy=\"never\"".to_string(),
            "-c".to_string(),
            format!(
                "mcp_servers.retr.url={}",
                serde_json::to_string(mcp_url).unwrap_or_default()
            ),
            "-c".to_string(),
            format!(
                "mcp_servers.retr.http_headers={{Authorization={}}}",
                serde_json::to_string(&format!("Bearer {mcp_token}")).unwrap_or_default()
            ),
            "-c".to_string(),
            "mcp_servers.retr.required=true".to_string(),
        ];
        if let Some(m) = model_override.map(str::trim).filter(|s| !s.is_empty()) {
            a.push("-m".to_string());
            a.push(m.to_string());
        }
        if let Some(eff) = map_codex_reasoning_effort(reasoning) {
            a.push("-c".to_string());
            a.push(format!("model_reasoning_effort=\"{eff}\""));
        }
        a.extend(profile.extra_args.iter().cloned());
        a.push("-".to_string());
        (
            a,
            format!("{system_prompt}\n\n---\nЗапрос пользователя:\n{prompt}"),
        )
    }
}

/// Драйвер 3: OpenAI Codex (`codex exec --json --sandbox read-only -c mcp_servers.retr...`).
async fn run_codex_turn(
    call: DriverCall<'_>,
    acc: &mut TurnAccumulator<'_>,
) -> Result<(), AgentError> {
    let (mut args, prompt) = build_codex_exec_args(
        call.profile,
        call.sandbox_dir,
        call.mcp_url,
        call.mcp_token,
        call.model,
        call.reasoning,
        call.resume,
        acc.system_prompt,
        call.text(),
    );
    if acc.ephemeral {
        args.insert(1, "--ephemeral".to_string());
    }
    let mut cmd = build_profile_cli_command(call.binary, call.profile, &args);
    cmd.current_dir(call.sandbox_dir);
    run_json_lines(cmd, "Codex", DriverKind::Codex, &prompt, acc, call.cancel).await
}

async fn parse_codex_event(v: &Value, stream: &mut CliStream, acc: &mut TurnAccumulator<'_>) {
    match v.get("type").and_then(|t| t.as_str()).unwrap_or("") {
        "thread.started" => {
            if let Some(tid) = v.get("thread_id").and_then(|s| s.as_str()) {
                acc.set_session(tid);
            }
        }
        "item.started" => {
            if let Some(item) = v.get("item") {
                if item.get("type").and_then(|t| t.as_str()) == Some("mcp_tool_call") {
                    let id = item
                        .get("id")
                        .and_then(|s| s.as_str())
                        .unwrap_or("mcp")
                        .to_string();
                    let tool = item
                        .get("tool")
                        .and_then(|s| s.as_str())
                        .unwrap_or("retr_tool")
                        .to_string();
                    let args = item.get("arguments").cloned().unwrap_or_else(|| json!({}));
                    acc.push_tool_start(id, tool, args).await;
                }
            }
        }
        "item.completed" => {
            if let Some(item) = v.get("item") {
                match item.get("type").and_then(|t| t.as_str()).unwrap_or("") {
                    "reasoning" => {
                        if let Some(txt) = item.get("text").and_then(|s| s.as_str()) {
                            acc.push_reasoning(txt).await;
                        }
                    }
                    "agent_message" => {
                        if let Some(txt) = item.get("text").and_then(|s| s.as_str()) {
                            if !acc.final_text.is_empty() && !acc.final_text.ends_with('\n') {
                                acc.push_text("\n").await;
                            }
                            acc.push_text(txt).await;
                        }
                    }
                    "mcp_tool_call" => {
                        let id = item
                            .get("id")
                            .and_then(|s| s.as_str())
                            .unwrap_or("mcp")
                            .to_string();
                        let tool = item
                            .get("tool")
                            .and_then(|s| s.as_str())
                            .unwrap_or("retr_tool")
                            .to_string();
                        let has_err = item.get("error").is_some_and(|e| !e.is_null());
                        let ok = item.get("status").and_then(|s| s.as_str()) != Some("failed")
                            && !has_err;
                        let summary = item
                            .pointer("/error/message")
                            .and_then(|s| s.as_str())
                            .unwrap_or(if ok { "ok" } else { "failed" })
                            .to_string();
                        acc.push_tool_result(id, tool, ok, summary).await;
                    }
                    _ => {}
                }
            }
        }
        "turn.completed" => {
            stream.finished = true;
            // `error` приходит и при временном обрыве связи, после которого ход продолжается.
            stream.err = None;
            if let Some(u) = v.get("usage") {
                acc.tokens_in += u.get("input_tokens").and_then(|x| x.as_i64()).unwrap_or(0);
                acc.tokens_out += u.get("output_tokens").and_then(|x| x.as_i64()).unwrap_or(0);
                acc.cache_read_tokens += u
                    .get("cached_input_tokens")
                    .and_then(|x| x.as_i64())
                    .unwrap_or(0);
            }
        }
        "error" | "turn.failed" => {
            let msg = v
                .get("message")
                .or_else(|| v.pointer("/error/message"))
                .and_then(|s| s.as_str())
                .unwrap_or("Codex error")
                .to_string();
            stream.err = Some(msg);
        }
        _ => {}
    }
}

/// Драйвер 4: pi (`pi --mode rpc --no-builtin-tools --no-context-files --approve`).
async fn run_pi_turn(
    call: DriverCall<'_>,
    acc: &mut TurnAccumulator<'_>,
) -> Result<(), AgentError> {
    let profile = call.profile;
    let pi_dir = call.sandbox_dir.join(".pi");
    std::fs::create_dir_all(&pi_dir)
        .map_err(|e| AgentError::Other(format!("create .pi sandbox dir: {e}")))?;
    let mcp_json_path = pi_dir.join("mcp.json");
    let mcp_cfg = json!({
        "mcpServers": {
            "retr": {
                "url": call.mcp_url,
                "headers": {
                    "Authorization": format!("Bearer {}", call.mcp_token)
                },
                "exposure": "direct"
            }
        }
    });
    std::fs::write(&mcp_json_path, mcp_cfg.to_string())
        .map_err(|e| AgentError::Other(format!("write .pi/mcp.json: {e}")))?;

    let mut args = vec![
        "--mode".to_string(),
        "rpc".to_string(),
        "--no-context-files".to_string(),
        "--approve".to_string(),
        "--system-prompt".to_string(),
        acc.system_prompt.to_string(),
    ];
    if profile.strict_isolation {
        // `--no-builtin-tools` отключает read/bash/edit/write в pi, оставляя MCP-инструменты ReTR!
        args.push("--no-builtin-tools".to_string());
    }
    if let Some(m) = call.model {
        args.push("--model".to_string());
        args.push(m.to_string());
    }
    if call.reasoning != Reasoning::Auto {
        let th = match call.reasoning {
            Reasoning::Off => "off",
            Reasoning::Minimal => "minimal",
            Reasoning::Low => "low",
            Reasoning::Medium => "medium",
            Reasoning::High => "high",
            Reasoning::Xhigh => "xhigh",
            Reasoning::Max | Reasoning::Ultra => "max",
            Reasoning::Auto => "medium",
        };
        args.push("--thinking".to_string());
        args.push(th.to_string());
    }
    if acc.ephemeral {
        args.push("--no-session".to_string());
    } else {
        // В режиме `rpc` pi не сообщает номер сессии, поэтому новой даём свой.
        let id = call.resume.map_or_else(
            || format!("retr-{}-{}", acc.session_id, unix_millis()),
            ToString::to_string,
        );
        args.push("--session-id".to_string());
        args.push(id.clone());
        acc.planned_session = Some(id);
    }

    args.extend(profile.extra_args.iter().cloned());

    let mut cmd = build_profile_cli_command(call.binary, profile, &args);
    cmd.current_dir(call.sandbox_dir);
    // Запрос идёт через stdin: в аргументах pi принял бы `@…` за имя файла,
    // а длинный запрос не поместился бы в командную строку Windows.
    let res = run_json_lines(cmd, "pi", DriverKind::PiRpc, call.text(), acc, call.cancel).await;
    let _ = std::fs::remove_file(&mcp_json_path);
    res
}

async fn parse_pi_event(v: &Value, stream: &mut CliStream, acc: &mut TurnAccumulator<'_>) {
    match v.get("type").and_then(|t| t.as_str()).unwrap_or("") {
        "turn_start" => {
            // Если pi запустил авто-ретрай после временной ошибки, очищаем прошлую ошибку.
            stream.err = None;
            stream.finished = false;
        }
        "response" if v["success"] == false => {
            let msg = v["error"].as_str().unwrap_or("pi error");
            stream.err = Some(msg.to_string());
            stream.finished = true;
        }
        "response" if v["command"] == "prompt" => {
            if let Some(id) = acc.planned_session.take() {
                acc.set_session(&id);
            }
        }
        "message_update" => {
            if let Some(ev) = v.get("assistantMessageEvent") {
                match ev.get("type").and_then(|t| t.as_str()).unwrap_or("") {
                    "text_delta" => {
                        if let Some(d) = ev.get("delta").and_then(|s| s.as_str()) {
                            acc.push_text(d).await;
                        }
                    }
                    "thinking_delta" => {
                        if let Some(d) = ev.get("delta").and_then(|s| s.as_str()) {
                            acc.push_reasoning(d).await;
                        }
                    }
                    _ => {}
                }
            }
        }
        "tool_execution_start" => {
            let id = v
                .get("toolCallId")
                .and_then(|s| s.as_str())
                .unwrap_or("pi_tool")
                .to_string();
            let name = v
                .get("toolName")
                .and_then(|s| s.as_str())
                .unwrap_or("tool")
                .to_string();
            let args = v.get("args").cloned().unwrap_or_else(|| json!({}));
            acc.push_tool_start(id, name, args).await;
        }
        "tool_execution_end" => {
            let id = v
                .get("toolCallId")
                .and_then(|s| s.as_str())
                .unwrap_or("pi_tool")
                .to_string();
            let name = v
                .get("toolName")
                .and_then(|s| s.as_str())
                .unwrap_or("tool")
                .to_string();
            let is_err = v.get("isError").and_then(|x| x.as_bool()).unwrap_or(false);
            acc.push_tool_result(
                id,
                name,
                !is_err,
                if is_err { "error".into() } else { "ok".into() },
            )
            .await;
        }
        // После `agent_end` pi ещё может повторить запрос сам.
        "agent_settled" => stream.finished = true,
        "message_end" => {
            if let Some(u) = v.pointer("/message/usage") {
                if let Some(total) = u["totalTokens"].as_i64().filter(|n| *n > 0) {
                    acc.context_used = Some(total);
                }
                acc.tokens_in += u.get("input").and_then(|x| x.as_i64()).unwrap_or(0);
                acc.tokens_out += u.get("output").and_then(|x| x.as_i64()).unwrap_or(0);
                acc.cache_read_tokens += u.get("cacheRead").and_then(|x| x.as_i64()).unwrap_or(0);
            }
            if let Some(err) = v.pointer("/message/errorMessage").and_then(|s| s.as_str()) {
                if !err.trim().is_empty() {
                    stream.err = Some(err.to_string());
                }
            }
        }
        "error" => {
            let msg = v
                .get("message")
                .and_then(|s| s.as_str())
                .unwrap_or("pi error")
                .to_string();
            stream.err = Some(msg);
        }
        _ => {}
    }
}

fn map_claude_effort(reasoning: Reasoning) -> Option<&'static str> {
    match reasoning {
        Reasoning::Auto | Reasoning::Off => None,
        Reasoning::Minimal | Reasoning::Low => Some("low"),
        Reasoning::Medium => Some("medium"),
        Reasoning::High => Some("high"),
        Reasoning::Xhigh => Some("xhigh"),
        Reasoning::Max | Reasoning::Ultra => Some("max"),
    }
}

fn map_codex_reasoning_effort(reasoning: Reasoning) -> Option<&'static str> {
    match reasoning {
        Reasoning::Auto | Reasoning::Off => None,
        Reasoning::Minimal | Reasoning::Low => Some("low"),
        Reasoning::Medium => Some("medium"),
        Reasoning::High => Some("high"),
        Reasoning::Xhigh => Some("xhigh"),
        Reasoning::Max => Some("max"),
        Reasoning::Ultra => Some("ultra"),
    }
}

/// Каждый CLI по-своему называет инструменты ReTR (`mcp__retr__stage_edits`, `retr_stage_edits`…);
/// в чате и в проверке разрешений нужно само имя.
fn is_retr_tool(name: &str) -> bool {
    static NAMES: OnceLock<HashSet<String>> = OnceLock::new();
    NAMES
        .get_or_init(|| tool_definitions().into_iter().map(|t| t.name).collect())
        .contains(name)
}

fn retr_tool_name(name: &str) -> &str {
    ["mcp__retr__", "retr_", "retr/"]
        .iter()
        .find_map(|p| name.strip_prefix(p))
        .unwrap_or(name)
}

pub fn classify_harness_error_code(msg: &str) -> &'static str {
    let lower = msg.to_ascii_lowercase();
    if lower.contains("429")
        || lower.contains("rate limit")
        || lower.contains("quota")
        || lower.contains("usage limit")
    {
        "E_RATE_LIMIT"
    } else if lower.contains("sign in")
        || lower.contains("login")
        || lower.contains("unauthorized")
        || lower.contains("authentication")
    {
        "E_AUTH"
    } else {
        "E_INTERNAL"
    }
}

fn truncate_chars(s: &str, max: usize) -> String {
    let count = s.chars().count();
    if count <= max {
        s.to_string()
    } else {
        format!("{}…", s.chars().take(max).collect::<String>())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_zen_models_get_ask_permissions_and_builtin_tools_are_still_rejected() {
        assert!(is_opencode_zen_model("opencode/big-pickle"));
        assert!(is_opencode_zen_model(""));
        assert!(!is_opencode_zen_model("ollama/qwen4:8b"));
        assert!(!is_opencode_zen_model("opencode-go/model"));

        // Так OpenCode 2.3 спрашивает разрешение на чтение файла.
        let ask = |name: &str, title: &str| {
            let params = json!({
                "options": [
                    { "kind": "allow_once", "optionId": "once" },
                    { "kind": "allow_always", "optionId": "always" },
                    { "kind": "reject_once", "optionId": "reject" }
                ],
                "toolCall": { "name": name, "title": title, "kind": "read", "rawInput": {} }
            });
            handle_acp_server_request(&json!(1), "session/request_permission", Some(&params), true)
                ["result"]["outcome"]["optionId"]
                .clone()
        };
        assert_eq!(ask("read", "note.txt"), "reject");
        assert_eq!(ask("bash", "retr_stage_edits"), "reject");
        assert_eq!(ask("retr_stage_edits", "stage_edits"), "once");
    }

    #[test]
    fn agy_mcp_calls_are_allowed_only_for_the_retr_server() {
        let ask = |name: &str, server: &str, tool: &str| {
            let params = json!({
                "options": [
                    { "kind": "allow_once", "optionId": "allow" },
                    { "kind": "reject_once", "optionId": "deny" }
                ],
                "toolCall": {
                    "name": name, "kind": "execute", "title": format!("MCP Tool {tool}"),
                    "rawInput": { "ServerName": server, "ToolName": tool, "Arguments": {} }
                }
            });
            handle_acp_server_request(&json!(1), "session/request_permission", Some(&params), true)
                ["result"]["outcome"]["optionId"]
                .clone()
        };
        assert_eq!(ask("call_mcp_tool", "retr", "stage_edits"), "allow");
        assert_eq!(ask("call_mcp_tool", "other", "stage_edits"), "deny");
        assert_eq!(ask("call_mcp_tool", "retr", "delete_everything"), "deny");
        assert_eq!(ask("run_command", "retr", "stage_edits"), "deny");
    }

    #[test]
    fn acp_model_with_effort_suffix_matches_split_model_and_level() {
        let state = |level: &str| {
            json!({ "configOptions": [
                { "id": "model", "category": "model", "currentValue": "gemini-4-neon" },
                { "id": "thought_level", "category": "thought_level", "currentValue": level }
            ]})
        };
        let ok = |level, requested| acp_model_matches(&state(level), "gemini-4-neon", requested);
        assert!(ok("high", "gemini-4-neon-high"));
        assert!(ok("low", "gemini-4-neon"));
        assert!(!ok("low", "gemini-4-neon-high"), "другой уровень");
        assert!(!ok("high", "gemini-4-carbon-high"), "другая модель");
    }

    #[test]
    fn acp_isolation_blocks_fs_and_shell_but_allows_retr_mcp_tools() {
        let fs_req = handle_acp_server_request(&json!(10), "fs/read_text_file", None, true);
        assert!(fs_req.get("error").is_some());

        let perm_bash = handle_acp_server_request(
            &json!(11),
            "session/request_permission",
            Some(&json!({
                "toolCall": { "title": "bash" },
                "options": [
                    { "optionId": "allow_once", "kind": "allow_once" },
                    { "optionId": "reject_once", "kind": "reject_once" }
                ]
            })),
            true,
        );
        assert_eq!(perm_bash["result"]["outcome"]["optionId"], "reject_once");

        let perm_retr = handle_acp_server_request(
            &json!(12),
            "session/request_permission",
            Some(&json!({
                "toolCall": { "title": "stage_edits" },
                "options": [
                    { "optionId": "allow_once", "kind": "allow_once" },
                    { "optionId": "reject_once", "kind": "reject_once" }
                ]
            })),
            true,
        );
        assert_eq!(perm_retr["result"]["outcome"]["optionId"], "allow_once");
    }

    #[tokio::test]
    async fn parsers_handle_claude_codex_pi_and_acp_streams() {
        let (tx, _rx) = mpsc::channel(32);

        // Claude stream-json
        let mut acc = TurnAccumulator::new(1, &tx);
        let mut stream = CliStream::new(DriverKind::ClaudeCode);
        parse_claude_stream_event(
            &json!({"type":"stream_event","session_id":"c-1","event":{"type":"content_block_delta","delta":{"type":"thinking_delta","thinking":"plan"}}}),
            &mut stream,
            &mut acc,
        )
        .await;
        parse_claude_stream_event(
            &json!({"type":"stream_event","event":{"type":"content_block_delta","delta":{"type":"text_delta","text":"Готово"}}}),
            &mut stream,
            &mut acc,
        )
        .await;
        assert_eq!(acc.external_session_id.as_deref(), Some("c-1"));
        assert_eq!(acc.final_text, "Готово");
        assert_eq!(acc.timeline_blocks.len(), 2);

        // Codex JSONL
        let mut acc2 = TurnAccumulator::new(2, &tx);
        let mut stream2 = CliStream::new(DriverKind::Codex);
        parse_codex_event(
            &json!({"type":"thread.started","thread_id":"th-9"}),
            &mut stream2,
            &mut acc2,
        )
        .await;
        parse_codex_event(
            &json!({"type":"item.completed","item":{"type":"reasoning","text":"think"}}),
            &mut stream2,
            &mut acc2,
        )
        .await;
        parse_codex_event(
            &json!({"type":"item.completed","item":{"type":"mcp_tool_call","id":"mc1","tool":"get_bible","status":"completed","error":null}}),
            &mut stream2,
            &mut acc2,
        )
        .await;
        parse_codex_event(
            &json!({"type":"item.completed","item":{"type":"agent_message","text":"Ответ"}}),
            &mut stream2,
            &mut acc2,
        )
        .await;
        assert_eq!(acc2.external_session_id.as_deref(), Some("th-9"));
        assert_eq!(acc2.final_text, "Ответ");
        assert!(acc2.timeline_blocks.iter().any(|b| {
            b.get("type").and_then(|v| v.as_str()) == Some("tool")
                && b.get("ok").and_then(|v| v.as_bool()) == Some(true)
        }));

        // pi JSON
        let mut acc3 = TurnAccumulator::new(3, &tx);
        let mut stream3 = CliStream::new(DriverKind::PiRpc);
        parse_pi_event(&json!({"type":"message_update","assistantMessageEvent":{"type":"thinking_delta","delta":"hmm"}}), &mut stream3, &mut acc3).await;
        parse_pi_event(&json!({"type":"message_update","assistantMessageEvent":{"type":"text_delta","delta":"OK"}}), &mut stream3, &mut acc3).await;
        assert_eq!(acc3.final_text, "OK");

        // ACP update
        let mut acc4 = TurnAccumulator::new(4, &tx);
        handle_acp_update(
            &json!({"update":{"sessionUpdate":"agent_thought_chunk","content":{"text":"a"}}}),
            &mut acc4,
        )
        .await;
        handle_acp_update(
            &json!({"update":{"sessionUpdate":"agent_message_chunk","content":{"text":"b"}}}),
            &mut acc4,
        )
        .await;
        assert_eq!(acc4.final_text, "b");
    }

    #[tokio::test]
    #[ignore = "live local codex CLI MCP smoke check"]
    async fn live_codex_mcp_tool_call_smoke() {
        let dir = std::env::temp_dir().join(format!("retr-codex-smoke-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let tl_dir = dir.join("game/tl/russian");
        std::fs::create_dir_all(&tl_dir).unwrap();
        std::fs::write(
            tl_dir.join("script.rpy"),
            "translate russian start_a1b2c3d4:\n    # s \"Hello world!\"\n    s \"\"\n",
        )
        .unwrap();
        let db_path = dir.join(".retr/project.db");
        {
            let mut db = ProjectDb::open(&db_path).unwrap();
            db.import_tl_dir(&tl_dir, None).unwrap();
        }
        let mcp = Arc::new(McpService::from_db_path(db_path.clone()));
        let profile = crate::harness::default_harness_profiles()
            .into_iter()
            .find(|p| p.id == "codex")
            .unwrap();
        let (tx, mut rx) = mpsc::channel(64);
        let res = ExternalHarnessRunner::run_single_prompt(
            &db_path,
            mcp,
            &profile,
            None,
            Reasoning::Low,
            1,
            None,
            None,
            "Вызови `project_overview`, `read_scene` и переведи 1 строку через `stage_edits`, затем кратко отчитайся.",
            &tx,
            CancellationToken::new(),
        )
        .await;
        drop(tx);
        while let Some(ev) = rx.recv().await {
            println!("EV: {ev:?}");
        }
        let out = res.expect("codex turn failed");
        println!("FINAL: {}", out.final_text);
        println!("BLOCKS: {:?}", out.timeline_blocks);
        let ok_tools: Vec<&str> = out
            .timeline_blocks
            .iter()
            .filter(|b| {
                b.get("type").and_then(|v| v.as_str()) == Some("tool")
                    && b.get("ok").and_then(|v| v.as_bool()) == Some(true)
            })
            .filter_map(|b| b.get("name").and_then(|v| v.as_str()))
            .collect();
        let failed_tools: Vec<&str> = out
            .timeline_blocks
            .iter()
            .filter(|b| {
                b.get("type").and_then(|v| v.as_str()) == Some("tool")
                    && b.get("ok").and_then(|v| v.as_bool()) == Some(false)
            })
            .filter_map(|b| b.get("name").and_then(|v| v.as_str()))
            .collect();
        let _ = std::fs::remove_dir_all(&dir);
        assert!(
            !ok_tools.is_empty() && failed_tools.is_empty(),
            "expected all MCP tools to succeed; ok={ok_tools:?}, failed={failed_tools:?}"
        );
    }

    #[test]
    fn tripwire_reports_only_files_touched_during_the_turn() {
        let dir = std::env::temp_dir().join(format!("retr-tripwire-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let tl_dir = dir.join("game/tl/russian");
        std::fs::create_dir_all(&tl_dir).unwrap();
        let block = "translate russian start_a1b2c3d4:\n    # s \"Hi\"\n    s \"\"\n";
        for name in ["before.rpy", "during.rpy"] {
            std::fs::write(tl_dir.join(name), block).unwrap();
        }
        let db_path = dir.join(".retr/project.db");
        ProjectDb::open(&db_path)
            .unwrap()
            .import_tl_dir(&tl_dir, None)
            .unwrap();

        std::fs::write(tl_dir.join("before.rpy"), "# user edit\n").unwrap();
        let pre = detect_unauthorized_disk_edits(&db_path, &tl_dir);
        assert!(direct_disk_edits_warning(&db_path, &tl_dir, &pre).is_none());

        std::fs::write(tl_dir.join("during.rpy"), "# agent edit\n").unwrap();
        let warn = direct_disk_edits_warning(&db_path, &tl_dir, &pre).unwrap();
        assert!(warn.contains("during.rpy"));
        assert!(!warn.contains("before.rpy"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn codex_exec_and_resume_both_enforce_read_only_sandbox() {
        let profile = crate::harness::default_harness_profiles()
            .into_iter()
            .find(|p| p.id == "codex")
            .unwrap();
        let sandbox = Path::new("/tmp/retr-sandbox");

        let (fresh_args, fresh_prompt) = build_codex_exec_args(
            &profile,
            sandbox,
            "http://127.0.0.1:4321/mcp",
            "retr_tok",
            Some("gpt-5.4"),
            Reasoning::High,
            None,
            SYSTEM_PROMPT_TRANSLATOR,
            "translate scene",
        );
        assert!(fresh_args
            .windows(2)
            .any(|w| w == ["--sandbox", "read-only"]));
        assert!(fresh_args.contains(&"model_reasoning_effort=\"high\"".to_string()));
        assert!(fresh_prompt.contains("translate scene"));

        let (resume_args, resume_prompt) = build_codex_exec_args(
            &profile,
            sandbox,
            "http://127.0.0.1:4321/mcp",
            "retr_tok",
            Some("gpt-5.4"),
            Reasoning::Low,
            Some("sess-uuid-123"),
            SYSTEM_PROMPT_TRANSLATOR,
            "continue",
        );
        assert_eq!(&resume_args[0..2], &["exec", "resume"]);
        assert!(
            resume_args.contains(&"sandbox_mode=\"read-only\"".to_string()),
            "codex exec resume must enforce read-only sandbox: {resume_args:?}"
        );
        assert!(resume_args.contains(&"sess-uuid-123".to_string()));
        assert_eq!(resume_prompt, "continue");
    }

    #[test]
    fn opencode_effort_maps_auto_explicit_and_unsupported_levels() {
        let with_effort = json!({
            "configOptions": [
                {
                    "id": "effort",
                    "category": "thought_level",
                    "currentValue": "default",
                    "options": [
                        { "value": "low" },
                        { "value": "medium" },
                        { "value": "high" },
                        { "value": "default" }
                    ]
                }
            ]
        });
        assert_eq!(
            opencode_effort(&with_effort, Reasoning::Auto).unwrap(),
            None
        );
        assert_eq!(
            opencode_effort(&with_effort, Reasoning::High).unwrap(),
            Some(("effort", "high"))
        );
        assert!(opencode_effort(&with_effort, Reasoning::Xhigh).is_err());

        let already_high = json!({
            "configOptions": [
                {
                    "id": "effort",
                    "category": "thought_level",
                    "currentValue": "high",
                    "options": [
                        { "value": "low" },
                        { "value": "high" },
                        { "value": "default" }
                    ]
                }
            ]
        });
        assert_eq!(
            opencode_effort(&already_high, Reasoning::High).unwrap(),
            None
        );
        assert_eq!(
            opencode_effort(&already_high, Reasoning::Auto).unwrap(),
            Some(("effort", "default"))
        );

        let no_effort = json!({
            "configOptions": [
                { "id": "model", "category": "model", "currentValue": "local/plain" }
            ]
        });
        assert_eq!(opencode_effort(&no_effort, Reasoning::Auto).unwrap(), None);
        assert!(opencode_effort(&no_effort, Reasoning::High).is_err());
    }

    #[tokio::test]
    async fn opencode_acp_retries_transient_effort_lag_and_blocks_generation_on_mismatch() {
        use std::sync::atomic::{AtomicUsize, Ordering};

        // 1. Кратковременное расхождение: первый set_config_option(effort=high) вернул default,
        //    повторная установка подтвердила high — ход завершается успешно.
        let (client_io, server_io) = tokio::io::duplex(32 * 1024);
        let (c_read, mut c_write) = tokio::io::split(client_io);
        let (s_read, mut s_write) = tokio::io::split(server_io);
        let prompt_calls = Arc::new(AtomicUsize::new(0));
        let prompt_calls_s = prompt_calls.clone();

        let server = tokio::spawn(async move {
            let mut s_lines = BufReader::new(s_read).lines();
            let mut effort_attempts = 0usize;
            while let Ok(Some(line)) = s_lines.next_line().await {
                let req: Value = serde_json::from_str(&line).unwrap();
                let id = req["id"].as_i64().unwrap();
                let method = req["method"].as_str().unwrap();
                let resp = match method {
                    "initialize" => json!({"jsonrpc":"2.0","id":id,"result":{"protocolVersion":1}}),
                    "session/new" => json!({
                        "jsonrpc":"2.0","id":id,"result":{
                            "sessionId":"ses-1",
                            "configOptions":[
                                {"id":"model","category":"model","currentValue":"local/demo","options":[{"value":"local/demo"},{"value":"local/other"}]},
                                {"id":"effort","category":"thought_level","currentValue":"default","options":[{"value":"low"},{"value":"high"},{"value":"default"}]}
                            ]
                        }
                    }),
                    "session/set_config_option" => {
                        let cid = req["params"]["configId"].as_str().unwrap();
                        let val = req["params"]["value"].as_str().unwrap();
                        let (m_cur, e_cur) = if cid == "model" {
                            (val, "default")
                        } else {
                            effort_attempts += 1;
                            if effort_attempts == 1 {
                                ("local/other", "default")
                            } else {
                                ("local/other", val)
                            }
                        };
                        json!({
                            "jsonrpc":"2.0","id":id,"result":{
                                "configOptions":[
                                    {"id":"model","category":"model","currentValue":m_cur,"options":[{"value":"local/demo"},{"value":"local/other"}]},
                                    {"id":"effort","category":"thought_level","currentValue":e_cur,"options":[{"value":"low"},{"value":"high"},{"value":"default"}]}
                                ]
                            }
                        })
                    }
                    "session/prompt" => {
                        prompt_calls_s.fetch_add(1, Ordering::SeqCst);
                        write_ndjson(
                            &mut s_write,
                            &json!({"jsonrpc":"2.0","method":"session/update","params":{"update":{"sessionUpdate":"agent_message_chunk","content":{"text":"ok-after-retry"}}}}),
                        )
                        .await
                        .unwrap();
                        json!({"jsonrpc":"2.0","id":id,"result":{"stopReason":"end_turn"}})
                    }
                    other => panic!("unexpected method {other}"),
                };
                write_ndjson(&mut s_write, &resp).await.unwrap();
            }
        });

        let (tx, _rx) = mpsc::channel(32);
        let mut acc = TurnAccumulator::new(1, &tx);
        let mut c_lines = BufReader::new(c_read).lines();
        run_acp_protocol(
            &mut c_lines,
            &mut c_write,
            true,
            true,
            "/sandbox",
            &json!([]),
            Some("local/other"),
            Reasoning::High,
            None,
            "hello",
            "hello",
            &mut acc,
            &CancellationToken::new(),
        )
        .await
        .unwrap();
        drop(c_lines);
        drop(c_write);
        let _ = server.await;
        assert_eq!(prompt_calls.load(Ordering::SeqCst), 1);
        assert_eq!(acc.final_text, "ok-after-retry");

        // 2. Устойчивый отказ применить модель или effort: session/prompt НЕ вызывается!
        for fail_mode in ["model_mismatch", "effort_mismatch", "model_error"] {
            let (client_io, server_io) = tokio::io::duplex(32 * 1024);
            let (c_read, mut c_write) = tokio::io::split(client_io);
            let (s_read, mut s_write) = tokio::io::split(server_io);
            let calls = Arc::new(AtomicUsize::new(0));
            let calls_s = calls.clone();
            let mode = fail_mode.to_string();

            let srv = tokio::spawn(async move {
                let mut s_lines = BufReader::new(s_read).lines();
                while let Ok(Some(line)) = s_lines.next_line().await {
                    let req: Value = serde_json::from_str(&line).unwrap();
                    let id = req["id"].as_i64().unwrap();
                    let method = req["method"].as_str().unwrap();
                    let resp = match method {
                        "initialize" => {
                            json!({"jsonrpc":"2.0","id":id,"result":{"protocolVersion":1}})
                        }
                        "session/new" => json!({
                            "jsonrpc":"2.0","id":id,"result":{
                                "sessionId":"ses-fail",
                                "configOptions":[
                                    {"id":"model","category":"model","currentValue":"local/demo","options":[{"value":"local/demo"},{"value":"local/other"}]},
                                    {"id":"effort","category":"thought_level","currentValue":"default","options":[{"value":"high"},{"value":"default"}]}
                                ]
                            }
                        }),
                        "session/set_config_option" => {
                            let cid = req["params"]["configId"].as_str().unwrap();
                            if cid == "model" && mode == "model_error" {
                                json!({"jsonrpc":"2.0","id":id,"error":{"code":-32602,"message":"model not found"}})
                            } else if cid == "model" && mode == "model_mismatch" {
                                json!({"jsonrpc":"2.0","id":id,"result":{"configOptions":[{"id":"model","category":"model","currentValue":"local/demo"}]}})
                            } else {
                                json!({"jsonrpc":"2.0","id":id,"result":{"configOptions":[
                                    {"id":"model","category":"model","currentValue":"local/other"},
                                    {"id":"effort","category":"thought_level","currentValue":"default","options":[{"value":"high"},{"value":"default"}]}
                                ]}})
                            }
                        }
                        "session/prompt" => {
                            calls_s.fetch_add(1, Ordering::SeqCst);
                            json!({"jsonrpc":"2.0","id":id,"result":{"stopReason":"end_turn"}})
                        }
                        other => panic!("unexpected method {other}"),
                    };
                    write_ndjson(&mut s_write, &resp).await.unwrap();
                }
            });

            let mut acc2 = TurnAccumulator::new(2, &tx);
            let mut c_lines = BufReader::new(c_read).lines();
            let err = run_acp_protocol(
                &mut c_lines,
                &mut c_write,
                true,
                true,
                "/sandbox",
                &json!([]),
                Some("local/other"),
                Reasoning::High,
                None,
                "do not generate",
                "do not generate",
                &mut acc2,
                &CancellationToken::new(),
            )
            .await
            .unwrap_err();
            drop(c_lines);
            drop(c_write);
            let _ = srv.await;
            assert_eq!(
                calls.load(Ordering::SeqCst),
                0,
                "session/prompt must NOT run on {fail_mode} (err={err})"
            );
        }
    }

    #[tokio::test]
    async fn acp_session_load_discards_replay_and_failed_load_falls_back_with_system_prompt() {
        // 1. Успешный session/load: пересылаемая история не попадает в final_text, системный промпт не дублируется.
        let (client_io, server_io) = tokio::io::duplex(32 * 1024);
        let (c_read, mut c_write) = tokio::io::split(client_io);
        let (s_read, mut s_write) = tokio::io::split(server_io);
        let captured_prompt = Arc::new(std::sync::Mutex::new(String::new()));
        let cap_s = captured_prompt.clone();

        let srv = tokio::spawn(async move {
            let mut s_lines = BufReader::new(s_read).lines();
            while let Ok(Some(line)) = s_lines.next_line().await {
                let req: Value = serde_json::from_str(&line).unwrap();
                let id = req["id"].as_i64().unwrap();
                let method = req["method"].as_str().unwrap();
                let resp = match method {
                    "initialize" => json!({"jsonrpc":"2.0","id":id,"result":{"protocolVersion":1}}),
                    "session/load" => {
                        write_ndjson(
                            &mut s_write,
                            &json!({"jsonrpc":"2.0","method":"session/update","params":{"update":{"sessionUpdate":"agent_message_chunk","content":{"text":"OLD_HISTORY"}}}}),
                        )
                        .await
                        .unwrap();
                        json!({"jsonrpc":"2.0","id":id,"result":{"configOptions":[{"id":"model","category":"model","currentValue":"local/other"}]}})
                    }
                    "session/prompt" => {
                        let txt = req["params"]["prompt"][0]["text"].as_str().unwrap_or("");
                        *cap_s.lock().unwrap() = txt.to_string();
                        write_ndjson(
                            &mut s_write,
                            &json!({"jsonrpc":"2.0","method":"session/update","params":{"update":{"sessionUpdate":"agent_message_chunk","content":{"text":"NEW_REPLY"}}}}),
                        )
                        .await
                        .unwrap();
                        json!({"jsonrpc":"2.0","id":id,"result":{"stopReason":"end_turn"}})
                    }
                    other => panic!("unexpected method {other}"),
                };
                write_ndjson(&mut s_write, &resp).await.unwrap();
            }
        });

        let (tx, _rx) = mpsc::channel(32);
        let mut acc = TurnAccumulator::new(1, &tx);
        let mut c_lines = BufReader::new(c_read).lines();
        run_acp_protocol(
            &mut c_lines,
            &mut c_write,
            true,
            true,
            "/sandbox",
            &json!([]),
            Some("local/other"),
            Reasoning::Auto,
            Some("ses-existing"),
            "follow up",
            "follow up",
            &mut acc,
            &CancellationToken::new(),
        )
        .await
        .unwrap();
        drop(c_lines);
        drop(c_write);
        let _ = srv.await;
        assert_eq!(acc.final_text, "NEW_REPLY");
        assert_eq!(*captured_prompt.lock().unwrap(), "follow up");

        // 2. Неудачный session/load: создаётся новая сессия и передаётся SYSTEM_PROMPT_TRANSLATOR.
        let (client_io, server_io) = tokio::io::duplex(32 * 1024);
        let (c_read, mut c_write) = tokio::io::split(client_io);
        let (s_read, mut s_write) = tokio::io::split(server_io);
        let fallback_prompt = Arc::new(std::sync::Mutex::new(String::new()));
        let fb_s = fallback_prompt.clone();

        let srv2 = tokio::spawn(async move {
            let mut s_lines = BufReader::new(s_read).lines();
            while let Ok(Some(line)) = s_lines.next_line().await {
                let req: Value = serde_json::from_str(&line).unwrap();
                let id = req["id"].as_i64().unwrap();
                let method = req["method"].as_str().unwrap();
                let resp = match method {
                    "initialize" => json!({"jsonrpc":"2.0","id":id,"result":{"protocolVersion":1}}),
                    "session/load" => {
                        json!({"jsonrpc":"2.0","id":id,"error":{"code":-32000,"message":"session not found"}})
                    }
                    "session/new" => json!({
                        "jsonrpc":"2.0","id":id,"result":{
                            "sessionId":"ses-fresh",
                            "configOptions":[{"id":"model","category":"model","currentValue":"local/other"}]
                        }
                    }),
                    "session/prompt" => {
                        let txt = req["params"]["prompt"][0]["text"].as_str().unwrap_or("");
                        *fb_s.lock().unwrap() = txt.to_string();
                        json!({"jsonrpc":"2.0","id":id,"result":{"stopReason":"end_turn"}})
                    }
                    other => panic!("unexpected method {other}"),
                };
                write_ndjson(&mut s_write, &resp).await.unwrap();
            }
        });

        let mut acc2 = TurnAccumulator::new(2, &tx);
        let mut c_lines = BufReader::new(c_read).lines();
        run_acp_protocol(
            &mut c_lines,
            &mut c_write,
            true,
            true,
            "/sandbox",
            &json!([]),
            Some("local/other"),
            Reasoning::Auto,
            Some("ses-missing"),
            "resumed prompt",
            "fresh prompt",
            &mut acc2,
            &CancellationToken::new(),
        )
        .await
        .unwrap();
        drop(c_lines);
        drop(c_write);
        let _ = srv2.await;
        assert_eq!(acc2.external_session_id.as_deref(), Some("ses-fresh"));
        let sent = fallback_prompt.lock().unwrap().clone();
        assert!(sent.contains(SYSTEM_PROMPT_TRANSLATOR));
        assert!(sent.contains("fresh prompt") && !sent.contains("resumed prompt"));
    }

    #[tokio::test]
    async fn context_counter_includes_the_cache_and_only_the_last_request() {
        let (tx, _rx) = mpsc::channel(32);
        let mut acc = TurnAccumulator::new(1, &tx);
        let mut stream = CliStream::new(DriverKind::ClaudeCode);
        let event = |parent: Value, ev: Value| json!({"type":"stream_event","parent_tool_use_id":parent,"event":ev});
        let start = |cached: i64| json!({"type":"message_start","message":{"usage":{"input_tokens":12,"cache_read_input_tokens":cached,"cache_creation_input_tokens":3000}}});
        let end = json!({"type":"message_delta","usage":{"output_tokens":400}});
        for ev in [
            event(Value::Null, start(50_000)),
            event(Value::Null, end.clone()),
            event(Value::Null, start(90_000)),
            event(Value::Null, end),
            // Субагент самой программы живёт в своём контексте.
            event(json!("toolu_1"), start(5)),
        ] {
            stream.feed(&ev, &mut acc).await;
        }
        assert_eq!(acc.context_used, Some(93_412));

        let mut acc = TurnAccumulator::new(1, &tx);
        handle_acp_update(
            &json!({"update":{"sessionUpdate":"usage_update","used":1200,"size":32000}}),
            &mut acc,
        )
        .await;
        assert_eq!(
            (acc.context_used, acc.context_limit),
            (Some(1200), Some(32000))
        );
    }

    #[tokio::test]
    async fn codex_reconnect_is_not_a_failure_once_the_turn_completes() {
        let (tx, _rx) = mpsc::channel(32);
        let mut acc = TurnAccumulator::new(1, &tx);
        let mut stream = CliStream::new(DriverKind::Codex);
        stream
            .feed(
                &json!({"type":"error","message":"Reconnecting... 1/5"}),
                &mut acc,
            )
            .await;
        assert!(stream.err.is_some() && !stream.finished);
        stream
            .feed(&json!({"type":"turn.completed"}), &mut acc)
            .await;
        assert!(stream.err.is_none() && stream.finished);
    }

    #[tokio::test]
    async fn silent_acp_server_is_reported_instead_of_waiting_forever() {
        let (client_io, _server_io) = tokio::io::duplex(1024);
        let (c_read, mut c_write) = tokio::io::split(client_io);
        let (tx, _rx) = mpsc::channel(32);
        let mut acc = TurnAccumulator::new(1, &tx);
        acc.startup_timeout = Duration::from_millis(50);
        let err = run_acp_protocol(
            &mut BufReader::new(c_read).lines(),
            &mut c_write,
            true,
            true,
            "/sandbox",
            &json!([]),
            None,
            Reasoning::Auto,
            None,
            "x",
            "x",
            &mut acc,
            &CancellationToken::new(),
        )
        .await
        .unwrap_err();
        assert!(err.to_string().contains("не отвечает"), "{err}");
    }

    #[tokio::test]
    async fn silent_cli_is_stopped_and_reported() {
        let mut cmd = if cfg!(windows) {
            let mut c = Command::new("ping");
            c.args(["-n", "30", "127.0.0.1"]);
            c
        } else {
            let mut c = Command::new("sleep");
            c.arg("30");
            c
        };
        cmd.stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped());
        let (tx, _rx) = mpsc::channel(32);
        let mut acc = TurnAccumulator::new(1, &tx);
        acc.startup_timeout = Duration::from_millis(200);
        let started = Instant::now();
        let cancel = CancellationToken::new();
        let err = run_json_lines(cmd, "Codex", DriverKind::Codex, "", &mut acc, &cancel)
            .await
            .unwrap_err();
        assert!(err.to_string().contains("Codex не отвечает"), "{err}");
        assert!(started.elapsed() < Duration::from_secs(10));
    }

    /// Так `agy` ведёт себя на самом деле: отказ в разрешении обрывает весь ход.
    #[tokio::test]
    async fn turn_goes_on_after_the_cli_aborts_it_because_of_a_denied_command() {
        for stubborn in [false, true] {
            let (client_io, server_io) = tokio::io::duplex(32 * 1024);
            let (c_read, mut c_write) = tokio::io::split(client_io);
            let (s_read, mut s_write) = tokio::io::split(server_io);
            let prompts = Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
            let prompts_s = prompts.clone();
            let srv = tokio::spawn(async move {
                let mut s_lines = BufReader::new(s_read).lines();
                while let Ok(Some(line)) = s_lines.next_line().await {
                    let req: Value = serde_json::from_str(&line).unwrap();
                    let id = req["id"].clone();
                    let result = match req["method"].as_str().unwrap() {
                        "initialize" => json!({ "protocolVersion": 1 }),
                        "session/new" => json!({ "sessionId": "s" }),
                        "session/prompt" => {
                            let text = req["params"]["prompt"][0]["text"].as_str().unwrap();
                            let first = {
                                let mut p = prompts_s.lock().unwrap();
                                p.push(text.to_string());
                                p.len() == 1
                            };
                            if first || stubborn {
                                let call = json!({
                                    "toolCallId": "c1", "title": "python -c \"…\"", "kind": "execute",
                                    "rawInput": { "CommandLine": "python -c \"…\"" }
                                });
                                let mut started = call.clone();
                                started["sessionUpdate"] = json!("tool_call");
                                let ask = json!({ "jsonrpc": "2.0", "id": 900, "method": "session/request_permission",
                                    "params": { "toolCall": call, "options": [
                                        { "kind": "allow_once", "optionId": "yes" },
                                        { "kind": "reject_once", "optionId": "no" }] } });
                                for msg in [
                                    json!({ "jsonrpc": "2.0", "method": "session/update", "params": { "update": started } }),
                                    ask,
                                ] {
                                    write_ndjson(&mut s_write, &msg).await.unwrap();
                                }
                                let answer: Value = serde_json::from_str(
                                    &s_lines.next_line().await.unwrap().unwrap(),
                                )
                                .unwrap();
                                assert_eq!(answer["result"]["outcome"]["optionId"], "no");
                                let failed = json!({ "jsonrpc": "2.0", "method": "session/update", "params": { "update": {
                                    "sessionUpdate": "tool_call_update", "toolCallId": "c1", "status": "failed" } } });
                                write_ndjson(&mut s_write, &failed).await.unwrap();
                                json!({ "stopReason": "cancelled" })
                            } else {
                                let done = json!({ "jsonrpc": "2.0", "method": "session/update", "params": { "update": {
                                    "sessionUpdate": "agent_message_chunk", "content": { "text": "Готово." } } } });
                                write_ndjson(&mut s_write, &done).await.unwrap();
                                json!({ "stopReason": "end_turn" })
                            }
                        }
                        other => panic!("unexpected method {other}"),
                    };
                    let resp = json!({ "jsonrpc": "2.0", "id": id, "result": result });
                    write_ndjson(&mut s_write, &resp).await.unwrap();
                }
            });

            let (tx, mut rx) = mpsc::channel(128);
            let mut acc = TurnAccumulator::new(1, &tx);
            let mut c_lines = BufReader::new(c_read).lines();
            run_acp_protocol(
                &mut c_lines,
                &mut c_write,
                false,
                true,
                "/sandbox",
                &json!([]),
                None,
                Reasoning::Auto,
                None,
                "проанализируй мод",
                "проанализируй мод",
                &mut acc,
                &CancellationToken::new(),
            )
            .await
            .unwrap();
            drop(c_lines);
            drop(c_write);
            let _ = srv.await;
            rx.close();

            let prompts = prompts.lock().unwrap();
            let step = acc
                .timeline_blocks
                .iter()
                .find(|b| b["type"] == "tool")
                .unwrap();
            assert_eq!(step["ok"], false);
            assert_eq!(
                step["info"],
                json!({ "denied": true, "text": "python -c \"…\"" })
            );
            assert_eq!(prompts[1], CONTINUE_AFTER_DENIAL);
            if stubborn {
                // Модель, которая не слушает, не гоняет ход бесконечно.
                assert_eq!(prompts.len(), 1 + MAX_CONTINUES);
                assert!(acc.final_text.contains("Ход прерван"));
            } else {
                assert_eq!(prompts.len(), 2);
                assert_eq!(acc.final_text, "Готово.");
            }
        }
    }

    #[tokio::test]
    async fn steps_get_details_from_the_real_calls_even_inside_a_wrapper() {
        let (tx, _rx) = mpsc::channel(128);
        let mut acc = TurnAccumulator::new(1, &tx);
        let record = |name: &str, args: Value, info: Value| CallRecord {
            name: name.into(),
            args,
            ok: true,
            started: Instant::now(),
            ms: 5,
            info,
        };
        // agy: аргументы приходят строкой, а в ответе имени инструмента уже нет.
        let start = json!({ "update": { "sessionUpdate": "tool_call", "toolCallId": "a", "name": "call_mcp_tool",
            "rawInput": { "ServerName": "retr", "ToolName": "read_scene", "Arguments": "{\"file_id\":6}" } } });
        handle_acp_update(&start, &mut acc).await;
        // OpenCode: наши инструменты спрятаны внутри `execute`.
        let wrap = json!({ "update": { "sessionUpdate": "tool_call", "toolCallId": "b", "title": "execute" } });
        handle_acp_update(&wrap, &mut acc).await;
        acc.log
            .push(record("get_bible", json!({}), json!({ "section": "all" })));
        acc.log
            .push(record("run_qa", json!({}), json!({ "count": 2 })));
        acc.log.push(record(
            "read_scene",
            json!({ "file_id": 6 }),
            json!({ "file": "mod.rpy" }),
        ));
        for id in ["b", "a"] {
            let done = json!({ "update": { "sessionUpdate": "tool_call_update", "toolCallId": id, "title": "MCP Tool", "status": "completed" } });
            handle_acp_update(&done, &mut acc).await;
        }
        let steps: Vec<(&str, &Value)> = acc
            .timeline_blocks
            .iter()
            .map(|b| (b["name"].as_str().unwrap(), &b["info"]))
            .collect();
        assert_eq!(steps[0], ("read_scene", &json!({ "file": "mod.rpy" })));
        assert_eq!(steps[1], ("get_bible", &json!({ "section": "all" })));
        assert_eq!(steps[2], ("run_qa", &json!({ "count": 2 })));
    }
}
