//! Драйвер Codex: `codex app-server`, свой процесс на каждый ход.
//!
//! `codex exec` читает весь ввод как один запрос, а сервер принимает сообщения и во время хода.

use super::*;
use crate::harness::CodexAppServer;

/// Сколько ждать, пока сервер остановит ход.
const INTERRUPT_TIMEOUT: Duration = Duration::from_secs(2);

fn closed() -> AgentError {
    AgentError::Other("Codex закрылся".into())
}

async fn ask(
    server: &mut CodexAppServer,
    method: &str,
    params: Value,
) -> Result<Value, AgentError> {
    let mut reply = server.request(method, params).await.ok_or_else(closed)?;
    match reply["error"]["message"].as_str() {
        Some(why) => Err(AgentError::Other(plain_error(why))),
        None => Ok(reply["result"].take()),
    }
}

/// Ошибку провайдера Codex передаёт как есть, часто это целый JSON.
fn plain_error(message: &str) -> String {
    serde_json::from_str::<Value>(message)
        .ok()
        .and_then(|v| Some(v.pointer("/error/message")?.as_str()?.to_string()))
        .unwrap_or_else(|| message.to_string())
}

/// Настройки сессии, новой и продолжаемой. Запись на диск запрещена в обоих случаях, а спросить
/// разрешение нельзя: отвечать некому.
fn thread_params(call: &DriverCall<'_>) -> Value {
    json!({
        "model": call.model,
        "cwd": call.sandbox_dir,
        "sandbox": "read-only",
        "approvalPolicy": "never",
        "config": { "mcp_servers.retr": {
            "url": call.mcp_url,
            "http_headers": { "Authorization": format!("Bearer {}", call.mcp_token) },
            "required": true
        }}
    })
}

fn user_input(text: &str) -> Value {
    json!([{ "type": "text", "text": text, "text_elements": [] }])
}

#[derive(Clone, Copy, Default)]
struct Usage {
    input: i64,
    cached: i64,
    output: i64,
}

impl Usage {
    fn read(v: &Value) -> Self {
        let n = |key: &str| v[key].as_i64().unwrap_or(0);
        Self {
            input: n("inputTokens"),
            cached: n("cachedInputTokens"),
            output: n("outputTokens"),
        }
    }
}

/// Идущий ход: разбирает события сервера.
#[derive(Default)]
struct Turn {
    thread: String,
    id: String,
    /// Ответ, который сейчас приходит по частям.
    message: String,
    /// То же для размышления: номер и часть.
    reasoning: (String, i64),
    /// Переданы Codex, но модель их ещё не видела.
    waiting: HashMap<String, Vec<QueuedMessage>>,
    /// Расход сессии до этого хода: Codex считает его с самого начала разговора.
    before: Option<Usage>,
}

impl Turn {
    /// `Some`, когда ход закончен.
    async fn on_event(
        &mut self,
        event: &Value,
        acc: &mut TurnAccumulator<'_>,
    ) -> Option<Result<(), AgentError>> {
        let data = &event["params"];
        let turn = data["turnId"].as_str().or(data["turn"]["id"].as_str());
        if data["threadId"] != self.thread.as_str() || turn != Some(&self.id) {
            return None;
        }
        let text = |key: &str| data[key].as_str().unwrap_or_default();
        match event["method"].as_str().unwrap_or_default() {
            "item/agentMessage/delta" => {
                self.start_message(text("itemId"), acc).await;
                acc.push_text(text("delta")).await;
            }
            "item/reasoning/summaryTextDelta" => {
                let part = data["summaryIndex"].as_i64().unwrap_or(0);
                self.start_reasoning(text("itemId"), part, acc).await;
                acc.push_reasoning(text("delta")).await;
            }
            "item/started" => self.item_started(&data["item"], acc).await,
            "item/completed" => self.item_completed(&data["item"], acc).await,
            "thread/tokenUsage/updated" => self.usage(&data["tokenUsage"], acc),
            "turn/completed" => {
                let turn = &data["turn"];
                return Some(match turn["status"].as_str() {
                    Some("completed") => Ok(()),
                    status => {
                        let why = turn["error"]["message"].as_str().map(plain_error);
                        Err(AgentError::Other(why.unwrap_or_else(|| {
                            format!("Codex прервал ход ({})", status.unwrap_or("без причины"))
                        })))
                    }
                });
            }
            // `error` приходит и при временном обрыве связи, после которого ход продолжается.
            _ => {}
        }
        None
    }

    async fn item_started(&mut self, item: &Value, acc: &mut TurnAccumulator<'_>) {
        match item["type"].as_str() {
            Some("mcpToolCall") => {
                let (id, tool) = mcp_call(item);
                acc.push_tool_start(id, tool, item["arguments"].clone())
                    .await;
            }
            // Модель получила сообщение, отправленное во время хода.
            Some("userMessage") => {
                let id = item["clientId"].as_str().unwrap_or_default();
                if let Some(messages) = self.waiting.remove(id) {
                    acc.unread.extend(messages);
                    acc.settle_messages().await;
                }
            }
            _ => {}
        }
    }

    async fn item_completed(&mut self, item: &Value, acc: &mut TurnAccumulator<'_>) {
        let id = item["id"].as_str().unwrap_or_default();
        match item["type"].as_str() {
            // Не каждый провайдер присылает ответ по частям.
            Some("agentMessage") if self.message != id => {
                self.start_message(id, acc).await;
                acc.push_text(item["text"].as_str().unwrap_or_default())
                    .await;
            }
            Some("reasoning") if self.reasoning.0 != id => {
                for (part, text) in item["summary"].as_array().into_iter().flatten().enumerate() {
                    self.start_reasoning(id, part as i64, acc).await;
                    acc.push_reasoning(text.as_str().unwrap_or_default()).await;
                }
            }
            Some("mcpToolCall") => {
                let (id, tool) = mcp_call(item);
                let ok = item["status"] == "completed" && item["error"].is_null();
                let why = item["error"]["message"].as_str();
                let summary = why.unwrap_or(if ok { "ok" } else { "failed" });
                acc.push_tool_result(id, tool, ok, summary.into()).await;
            }
            _ => {}
        }
    }

    async fn start_message(&mut self, id: &str, acc: &mut TurnAccumulator<'_>) {
        if self.message == id {
            return;
        }
        self.message = id.to_string();
        if !acc.final_text.is_empty() && !acc.final_text.ends_with('\n') {
            acc.push_text("\n").await;
        }
    }

    async fn start_reasoning(&mut self, id: &str, part: i64, acc: &mut TurnAccumulator<'_>) {
        if self.reasoning.0 == id && self.reasoning.1 == part {
            return;
        }
        self.reasoning = (id.to_string(), part);
        let last = acc.timeline_blocks.last();
        if last.is_some_and(|b| b["type"] == "reasoning") {
            acc.push_reasoning("\n\n").await;
        }
    }

    fn usage(&mut self, usage: &Value, acc: &mut TurnAccumulator<'_>) {
        let (total, last) = (Usage::read(&usage["total"]), Usage::read(&usage["last"]));
        let before = *self.before.get_or_insert(Usage {
            input: total.input - last.input,
            cached: total.cached - last.cached,
            output: total.output - last.output,
        });
        acc.tokens_in = total.input - before.input;
        acc.cache_read_tokens = total.cached - before.cached;
        acc.tokens_out = total.output - before.output;
        let positive = |v: &Value| v.as_i64().filter(|n| *n > 0);
        if let Some(used) = positive(&usage["last"]["totalTokens"]) {
            acc.context_used = Some(used);
        }
        if let Some(limit) = positive(&usage["modelContextWindow"]) {
            acc.context_limit = Some(limit);
        }
    }
}

fn mcp_call(item: &Value) -> (String, String) {
    let text = |key: &str, default: &str| item[key].as_str().unwrap_or(default).to_string();
    (text("id", "mcp"), text("tool", "retr_tool"))
}

/// Драйвер 3: OpenAI Codex (`codex app-server`).
pub(super) async fn run_codex_turn(
    call: DriverCall<'_>,
    acc: &mut TurnAccumulator<'_>,
) -> Result<(), AgentError> {
    let mut args = vec!["app-server".to_string()];
    args.extend(call.profile.extra_args.iter().cloned());
    let mut cmd = build_profile_cli_command(call.binary, call.profile, &args);
    cmd.current_dir(call.sandbox_dir);
    let mut server = CodexAppServer::spawn(cmd)
        .map_err(|e| AgentError::Other(format!("не удалось запустить Codex: {e}")))?;
    let stderr = collect_stderr(server.child.stderr.take());

    let res = converse(&call, &mut server, acc).await;

    // Без ввода сервер выходит сам.
    let CodexAppServer {
        child,
        stdin,
        closed,
        ..
    } = server;
    drop(stdin);
    let (code, stderr) = wait_child(child, stderr, Duration::from_secs(2)).await;
    match res {
        Err(AgentError::Other(_)) if closed => {
            Err(broken_off("Codex", acc.is_untouched(), code, &stderr))
        }
        other => other,
    }
}

async fn converse(
    call: &DriverCall<'_>,
    server: &mut CodexAppServer,
    acc: &mut TurnAccumulator<'_>,
) -> Result<(), AgentError> {
    let (name, limit) = (acc.profile_name.clone(), acc.startup_timeout);
    let mut turn = tokio::select! {
        biased;
        _ = call.cancel.cancelled() => return Err(AgentError::Cancelled),
        started = startup_step(&name, limit, start(call, server, acc)) => started?,
    };
    let mut steers = acc.steers.take();
    let mut sent = 0;
    let res = loop {
        let event = if let Some(event) = server.backlog.pop_front() {
            event
        } else {
            tokio::select! {
                // Сначала дочитываем вывод: начатый шаг должен быть виден раньше сообщения.
                biased;
                _ = call.cancel.cancelled() => {
                    let params = json!({ "threadId": turn.thread, "turnId": turn.id });
                    let stop = server.request("turn/interrupt", params);
                    let _ = tokio::time::timeout(INTERRUPT_TIMEOUT, stop).await;
                    break Err(AgentError::Cancelled);
                }
                event = server.read() => match event {
                    Some(event) => event,
                    None => break Err(closed()),
                },
                steer = next_steer(&mut steers) => {
                    sent += 1;
                    let id = format!("retr-{sent}");
                    match deliver(server, &turn, acc, &id, &steer.messages).await {
                        Ok(()) => {
                            turn.waiting.insert(id, steer.messages);
                        }
                        Err(e) => tracing::warn!("Codex did not take a message: {e}"),
                    }
                    let _ = steer.sent.send(());
                    continue;
                }
            }
        };
        if !event["id"].is_null() {
            server.refuse(&event).await;
        } else if let Some(end) = turn.on_event(&event, acc).await {
            break end;
        }
    };
    acc.steers = steers;
    res
}

/// Открывает сессию и начинает ход.
async fn start(
    call: &DriverCall<'_>,
    server: &mut CodexAppServer,
    acc: &mut TurnAccumulator<'_>,
) -> Result<Turn, AgentError> {
    server.hello().await.ok_or_else(closed)?;
    let mut resumed = None;
    if let Some(id) = call.resume {
        let mut params = thread_params(call);
        params["threadId"] = json!(id);
        params["excludeTurns"] = json!(true);
        match ask(server, "thread/resume", params).await {
            Ok(_) => resumed = Some(id.to_string()),
            Err(e) if e.to_string().contains("no rollout found") => acc.session_lost().await,
            Err(e) => return Err(e),
        }
    }
    let (thread, text) = match resumed {
        Some(id) => (id, call.prompt.resumed.to_string()),
        None => {
            let mut params = thread_params(call);
            params["ephemeral"] = json!(acc.ephemeral);
            let opened = ask(server, "thread/start", params).await?;
            let id = opened["thread"]["id"].as_str().unwrap_or_default();
            let text = format!(
                "{}\n\n---\nЗапрос пользователя:\n{}",
                acc.system_prompt, call.prompt.fresh
            );
            (id.to_string(), text)
        }
    };
    let params = json!({
        "threadId": thread,
        "input": user_input(&text),
        "effort": map_codex_reasoning_effort(call.reasoning)
    });
    let started = ask(server, "turn/start", params).await?;
    acc.set_session(&thread);
    Ok(Turn {
        thread,
        id: started["turn"]["id"].as_str().unwrap_or_default().into(),
        ..Turn::default()
    })
}

async fn deliver(
    server: &mut CodexAppServer,
    turn: &Turn,
    acc: &TurnAccumulator<'_>,
    id: &str,
    messages: &[QueuedMessage],
) -> Result<(), AgentError> {
    let text = prompt_text(&ProjectDb::open(&acc.db_path())?, messages);
    let params = json!({
        "threadId": turn.thread,
        "expectedTurnId": turn.id,
        "clientUserMessageId": id,
        "input": user_input(&text)
    });
    ask(server, "turn/steer", params).await.map(drop)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_session_is_read_only_and_never_asks() {
        let profile = HarnessProfile::from_kind(HarnessKind::Codex, "codex-unit", "Codex");
        let (prompt, cancel) = (
            Prompt {
                resumed: "",
                fresh: "",
                synced_msg_id: None,
                announce_lost: false,
                live: None,
            },
            CancellationToken::new(),
        );
        let params = thread_params(&DriverCall {
            binary: Path::new("codex"),
            profile: &profile,
            sandbox_dir: Path::new("/tmp/retr-sandbox"),
            mcp_url: "http://127.0.0.1:4321/mcp",
            mcp_token: "retr_tok",
            model: Some("gpt-5.4"),
            reasoning: Reasoning::High,
            resume: Some("id"),
            prompt: &prompt,
            cancel: &cancel,
        });
        assert_eq!(params["sandbox"], "read-only");
        assert_eq!(params["approvalPolicy"], "never");
        assert_eq!(params["model"], "gpt-5.4");
        let retr = &params["config"]["mcp_servers.retr"];
        assert_eq!(retr["required"], true);
        assert_eq!(retr["http_headers"]["Authorization"], "Bearer retr_tok");
    }

    /// Порядок событий записан с настоящего Codex 0.179.0.
    #[tokio::test]
    async fn events_of_a_turn_become_steps_text_and_usage() {
        let (tx, _rx) = mpsc::channel(64);
        let mut acc = TurnAccumulator::new(1, &tx);
        let mut turn = Turn {
            thread: "th".into(),
            id: "tu".into(),
            ..Turn::default()
        };
        let usage = |total: i64, last: i64| {
            let tokens = |n: i64| {
                json!({ "totalTokens": n * 1050, "inputTokens": n * 1000,
                    "cachedInputTokens": n * 900, "outputTokens": n * 50 })
            };
            json!({ "tokenUsage": { "total": tokens(total), "last": tokens(last),
                "modelContextWindow": 272_000 } })
        };
        let call = |status: &str, error: Value| {
            json!({ "item": { "type": "mcpToolCall", "id": "c1", "tool": "project_overview",
                "arguments": {}, "status": status, "error": error } })
        };
        let summary = |part: i64, delta: &str| json!({ "itemId": "r1", "summaryIndex": part, "delta": delta });
        let mut end = None;
        for (method, mut params) in [
            ("item/reasoning/summaryTextDelta", summary(0, "раз")),
            ("item/reasoning/summaryTextDelta", summary(1, "два")),
            (
                "item/completed",
                json!({ "item": { "type": "reasoning", "id": "r1", "summary": ["раз", "два"] } }),
            ),
            ("item/started", call("inProgress", Value::Null)),
            ("item/completed", call("completed", Value::Null)),
            // Сессия уже потратила два запроса до этого хода.
            ("thread/tokenUsage/updated", usage(3, 1)),
            ("thread/tokenUsage/updated", usage(4, 1)),
            (
                "item/agentMessage/delta",
                json!({ "itemId": "m1", "delta": "При" }),
            ),
            (
                "item/agentMessage/delta",
                json!({ "itemId": "m1", "delta": "вет" }),
            ),
            (
                "item/completed",
                json!({ "item": { "type": "agentMessage", "id": "m1", "text": "Привет" } }),
            ),
            (
                "item/completed",
                json!({ "item": { "type": "agentMessage", "id": "m2", "text": "целиком" } }),
            ),
            (
                "item/agentMessage/delta",
                json!({ "itemId": "m3", "delta": "чужое", "threadId": "other" }),
            ),
            (
                "error",
                json!({ "error": { "message": "Reconnecting... 1/5" }, "willRetry": true }),
            ),
            (
                "turn/completed",
                json!({ "turn": { "id": "tu", "status": "completed" } }),
            ),
        ] {
            if params["threadId"].is_null() {
                params["threadId"] = json!("th");
            }
            if params["turn"].is_null() {
                params["turnId"] = json!("tu");
            }
            let event = json!({ "method": method, "params": params });
            end = turn.on_event(&event, &mut acc).await;
        }
        assert!(matches!(end, Some(Ok(()))), "{end:?}");
        assert_eq!(acc.final_text, "Привет\nцеликом");
        assert_eq!(acc.timeline_blocks[0]["text"], "раз\n\nдва");
        assert_eq!(acc.timeline_blocks[1]["name"], "project_overview");
        assert_eq!(acc.timeline_blocks[1]["ok"], true);
        assert_eq!((acc.tokens_in, acc.tokens_out), (2000, 100));
        assert_eq!(acc.cache_read_tokens, 1800);
        assert_eq!(acc.context_used, Some(1050));
        assert_eq!(acc.context_limit, Some(272_000));

        let failed = json!({ "method": "turn/completed", "params": { "threadId": "th", "turn": {
            "id": "tu", "status": "failed",
            "error": { "message": "{\"error\":{\"message\":\"model is not supported\"}}" } } } });
        let err = turn.on_event(&failed, &mut acc).await.unwrap().unwrap_err();
        assert_eq!(err.to_string(), "model is not supported");
    }
}
