//! Драйвер OpenCode: на каждый ход свой `opencode serve`, запросы и события идут по HTTP.
//!
//! ACP у OpenCode не принимает второе сообщение, пока идёт ход, а сервер принимает и отдаёт его
//! модели между шагами.

use reqwest::{Client, Method, StatusCode};
use retr_mcp::generate_session_token;

use super::*;
use crate::harness::cli_sessions::same_dir;

/// Сколько ждать ответа на запрос, без которого ход всё равно закончится.
const FAREWELL_TIMEOUT: Duration = Duration::from_secs(2);

/// Сколько ждать, пока выбранная модель появится в каталоге.
const MODEL_TIMEOUT: Duration = Duration::from_secs(3);

const CATALOG_TIMEOUT: Duration = Duration::from_secs(12);

const POLL: Duration = Duration::from_millis(50);

struct Server {
    http: Client,
    url: String,
    password: String,
    cwd: String,
}

impl Server {
    /// Ждёт, пока программа напечатает адрес своего сервера.
    async fn connect<R: AsyncBufRead + Unpin>(
        lines: &mut tokio::io::Lines<R>,
        password: &str,
        cwd: &Path,
    ) -> Result<Self, AgentError> {
        let url = loop {
            let Ok(Some(line)) = lines.next_line().await else {
                return Err(closed_early());
            };
            let line = serde_json::from_str::<Value>(&line).unwrap_or_default();
            if let Some(url) = line["url"].as_str() {
                break url.trim_end_matches('/').to_string();
            }
        };
        Ok(Self {
            // Системный прокси к своему же компьютеру не нужен.
            http: Client::builder().no_proxy().build().map_err(http_error)?,
            url,
            password: password.to_string(),
            cwd: cwd.to_string_lossy().into_owned(),
        })
    }

    fn request(&self, method: Method, path: &str) -> reqwest::RequestBuilder {
        self.http
            .request(method, format!("{}{path}", self.url))
            .basic_auth("opencode", Some(&self.password))
            .query(&[("location[directory]", &self.cwd)])
    }

    async fn send(
        &self,
        method: Method,
        path: &str,
        body: Option<Value>,
    ) -> Result<(StatusCode, Value), AgentError> {
        let mut req = self.request(method, path);
        if let Some(body) = &body {
            req = req.json(body);
        }
        let resp = req.send().await.map_err(http_error)?;
        let status = resp.status();
        let text = resp.text().await.map_err(http_error)?;
        Ok((status, serde_json::from_str(&text).unwrap_or(Value::Null)))
    }

    /// То же, но любой ответ, кроме успешного, считается ошибкой.
    async fn call(
        &self,
        method: Method,
        path: &str,
        body: Option<Value>,
    ) -> Result<Value, AgentError> {
        let (status, mut answer) = self.send(method, path, body).await?;
        if status.is_success() {
            return Ok(answer["data"].take());
        }
        Err(rejected(path, status, &answer))
    }

    /// Подписка на события. Готова, когда сервер прислал первое из них.
    async fn subscribe(&self) -> Result<mpsc::Receiver<Value>, AgentError> {
        let mut resp = self
            .request(Method::GET, "/api/event")
            .send()
            .await
            .and_then(reqwest::Response::error_for_status)
            .map_err(http_error)?;
        let (tx, mut rx) = mpsc::channel(256);
        tokio::spawn(async move {
            let mut buf = Vec::new();
            loop {
                let chunk = tokio::select! {
                    _ = tx.closed() => return,
                    chunk = resp.chunk() => chunk,
                };
                let Ok(Some(chunk)) = chunk else { return };
                buf.extend_from_slice(&chunk);
                for event in take_events(&mut buf) {
                    if tx.send(event).await.is_err() {
                        return;
                    }
                }
            }
        });
        rx.recv().await.ok_or_else(closed_early)?;
        Ok(rx)
    }

    /// Есть ли ещё эта сессия и ведётся ли она в папке этого чата.
    async fn has_session(&self, id: &str) -> Result<bool, AgentError> {
        let (status, answer) = self
            .send(Method::GET, &format!("/api/session/{id}"), None)
            .await?;
        if status != StatusCode::NOT_FOUND && !status.is_success() {
            return Err(rejected("session", status, &answer));
        }
        let dir = answer.pointer("/data/location/directory");
        Ok(dir
            .and_then(Value::as_str)
            .is_some_and(|dir| same_dir(dir, &self.cwd)))
    }

    /// Состояние нашего MCP-сервера. `None`, пока OpenCode не прочитал настройки: до этого
    /// и каталог моделей у него пустой или не тот.
    async fn tools_status(&self) -> Result<Option<Value>, AgentError> {
        let servers = self.call(Method::GET, "/api/mcp", None).await?;
        let mut servers = servers.as_array().into_iter().flatten();
        let retr = servers.find(|s| s["name"] == "retr");
        Ok(retr.map(|s| s["status"].clone()))
    }

    /// Ждёт инструменты ReTR: без них первый запрос к модели ушёл бы с пустым списком.
    async fn wait_for_tools(&self) -> Result<(), AgentError> {
        loop {
            let status = self.tools_status().await?.unwrap_or_default();
            match status["status"].as_str() {
                Some("connected") => return Ok(()),
                Some("pending") | None => tokio::time::sleep(POLL).await,
                Some(other) => {
                    let why = status["error"].as_str().unwrap_or(other);
                    return Err(AgentError::Other(format!(
                        "OpenCode не подключился к инструментам ReTR: {why}"
                    )));
                }
            }
        }
    }

    /// Описание модели из каталога OpenCode.
    async fn model(&self, requested: Option<&str>) -> Result<Option<Value>, AgentError> {
        let Some(requested) = requested else {
            let model = self.call(Method::GET, "/api/model/default", None).await?;
            return Ok(Some(model).filter(Value::is_object));
        };
        // Модели, которые провайдер отдаёт по сети, могут появиться чуть позже остальных.
        let deadline = Instant::now() + MODEL_TIMEOUT;
        loop {
            let catalog = self.call(Method::GET, "/api/model", None).await?;
            let found = catalog.as_array().into_iter().flatten().find(|m| {
                requested
                    .split_once('/')
                    .is_some_and(|(provider, id)| m["providerID"] == provider && m["id"] == id)
            });
            if let Some(model) = found {
                return Ok(Some(model.clone()));
            }
            if Instant::now() > deadline {
                return Err(AgentError::Other(format!(
                    "Модель {requested} недоступна в OpenCode. Выберите другую."
                )));
            }
            tokio::time::sleep(POLL).await;
        }
    }

    async fn reply_to_permission(&self, ask: &Value, allow: bool) -> Result<(), AgentError> {
        let session = ask["sessionID"].as_str().unwrap_or_default();
        let id = ask["id"].as_str().unwrap_or_default();
        let answer = if allow {
            json!({ "decision": "once" })
        } else {
            // С объяснением модель продолжает ход, без него OpenCode его обрывает.
            json!({ "decision": "reject", "message": CONTINUE_AFTER_DENIAL })
        };
        self.call(
            Method::POST,
            &format!("/api/session/{session}/permission/{id}/reply"),
            Some(answer),
        )
        .await
        .map(drop)
    }
}

fn http_error(e: reqwest::Error) -> AgentError {
    AgentError::Other(format!("нет связи с OpenCode: {e}"))
}

fn rejected(what: &str, status: StatusCode, answer: &Value) -> AgentError {
    let why = answer["message"].as_str().unwrap_or("без объяснения");
    AgentError::Other(format!(
        "OpenCode отклонил запрос {what} ({}): {why}",
        status.as_u16()
    ))
}

fn closed_early() -> AgentError {
    AgentError::Other("OpenCode завершился, не начав работу".into())
}

/// Забирает из буфера целые строки `data: {…}`.
fn take_events(buf: &mut Vec<u8>) -> Vec<Value> {
    let Some(end) = buf.iter().rposition(|b| *b == b'\n') else {
        return Vec::new();
    };
    let ready: Vec<u8> = buf.drain(..=end).collect();
    ready
        .split(|b| *b == b'\n')
        .filter_map(|line| line.strip_prefix(b"data:"))
        .filter_map(|json| serde_json::from_slice(json).ok())
        .collect()
}

/// Настройки этого запуска поверх настроек профиля.
fn server_config(call: &DriverCall<'_>, ask_builtin_tools: bool) -> Value {
    let permission = if !call.profile.strict_isolation {
        // На вопрос в окне OpenCode отвечать некому.
        json!({ "question": "deny" })
    } else if ask_builtin_tools {
        json!({ "*": "ask", "retr_*": "allow" })
    } else {
        json!({ "*": "deny", "retr_*": "allow" })
    };
    json!({
        "permission": permission,
        "mcp": { "retr": {
            "type": "remote",
            "url": call.mcp_url,
            "oauth": false,
            "headers": { "Authorization": format!("Bearer {}", call.mcp_token) }
        }}
    })
}

/// Уровень рассуждения из тех, что есть у модели. `None`: оставить тот, что по умолчанию.
fn variant(model: Option<&Value>, reasoning: Reasoning) -> Result<Option<&str>, AgentError> {
    if reasoning == Reasoning::Auto {
        return Ok(None);
    }
    let mut ids = model
        .and_then(|m| m["variants"].as_array())
        .into_iter()
        .flatten()
        .filter_map(|v| v["id"].as_str())
        .peekable();
    if ids.peek().is_none() {
        return Err(AgentError::Other(
            "Выбранная модель OpenCode не поддерживает настройку рассуждения. Выберите «Авто»."
                .into(),
        ));
    }
    match ids.find(|id| Reasoning::parse_strict(id) == Some(reasoning)) {
        Some(id) => Ok(Some(id)),
        None => Err(AgentError::Other(format!(
            "Уровень рассуждения {} недоступен для выбранной модели OpenCode",
            reasoning.as_str()
        ))),
    }
}

/// Идущий ход: разбирает события сервера.
#[derive(Default)]
struct Turn {
    session: String,
    /// Имя инструмента приходит раньше самого вызова, отдельным событием.
    tools: HashMap<String, String>,
    /// Вызовы, в которых ReTR отказал, и что именно в них было.
    denied: HashMap<String, String>,
    /// Переданы OpenCode, но модель их ещё не видела.
    waiting: HashMap<String, Vec<QueuedMessage>>,
    /// Отказы подряд, между которыми не было ни одного удачного шага.
    denials: usize,
    finished: bool,
}

impl Turn {
    /// `Some`, когда ход закончен.
    async fn on_event(
        &mut self,
        event: &Value,
        acc: &mut TurnAccumulator<'_>,
    ) -> Option<Result<(), AgentError>> {
        let data = &event["data"];
        if data["sessionID"] != self.session.as_str() {
            return None;
        }
        let text = |key: &str| data[key].as_str().unwrap_or_default();
        match event["type"].as_str().unwrap_or_default() {
            "session.text.delta" => acc.push_text(text("delta")).await,
            "session.reasoning.delta" => acc.push_reasoning(text("delta")).await,
            "session.tool.input.started" => {
                self.tools.insert(text("id").into(), text("name").into());
            }
            "session.tool.called" => {
                let name = self.tool_name(text("id"));
                acc.push_tool_start(text("id").into(), name, data["input"].clone())
                    .await;
            }
            "session.tool.success" => {
                self.denials = 0;
                let name = self.tool_name(text("id"));
                acc.push_tool_result(text("id").into(), name, true, "ok".into())
                    .await;
            }
            "session.tool.failed" => {
                let name = self.tool_name(text("id"));
                acc.denied = self.denied.remove(text("id"));
                acc.push_tool_result(text("id").into(), name, false, "failed".into())
                    .await;
            }
            "session.inbox.delivered" => {
                if let Some(messages) = self.waiting.remove(text("inboxID")) {
                    acc.unread.extend(messages);
                    acc.settle_messages().await;
                }
            }
            "session.step.ended" => {
                let count = |path: &str| {
                    data.pointer(path)
                        .and_then(Value::as_f64)
                        .map_or(0, |n| n as i64)
                };
                let input = count("/tokens/input");
                let output = count("/tokens/output") + count("/tokens/reasoning");
                let cached = count("/tokens/cache/read");
                acc.tokens_in += input;
                acc.tokens_out += output;
                acc.cache_read_tokens += cached;
                let used = input + output + cached + count("/tokens/cache/write");
                if used > 0 {
                    acc.context_used = Some(used);
                }
            }
            "session.execution.succeeded" => {
                self.finished = true;
                return Some(Ok(()));
            }
            "session.execution.failed" => {
                self.finished = true;
                let why = data.pointer("/error/message").and_then(Value::as_str);
                return Some(Err(AgentError::Other(
                    why.unwrap_or("OpenCode не смог закончить ход").into(),
                )));
            }
            "session.execution.interrupted" => {
                self.finished = true;
                return Some(Err(AgentError::Other(format!(
                    "OpenCode прервал ход: {}",
                    text("reason")
                ))));
            }
            _ => {}
        }
        None
    }

    fn tool_name(&self, id: &str) -> String {
        self.tools.get(id).cloned().unwrap_or_else(|| "tool".into())
    }
}

fn serve(
    binary: &Path,
    profile: &HarnessProfile,
    cwd: &Path,
    password: &str,
    config: &Value,
) -> Result<Child, AgentError> {
    // С `--stdio` сервер закрывается вместе со своим вводом, даже если ReTR упал.
    let mut args = ["serve", "--stdio", "--hostname=127.0.0.1", "--port=0"]
        .map(String::from)
        .to_vec();
    args.extend(profile.extra_args.iter().cloned());
    build_profile_cli_command(binary, profile, &args)
        .current_dir(cwd)
        .env("OPENCODE_PASSWORD", password)
        .env("OPENCODE_CONFIG_CONTENT", config.to_string())
        .spawn()
        .map_err(|e| AgentError::Other(format!("не удалось запустить OpenCode: {e}")))
}

/// Каталог моделей профиля. Отдельная команда `api model.list` с версии 2.4 отвечает раньше,
/// чем OpenCode прочитает настройки, и список приходит пустым.
pub async fn read_opencode_catalog(
    binary: &Path,
    profile: &HarnessProfile,
) -> Result<Value, AgentError> {
    let (dir, password) = (harness_profile_dir(&profile.id), generate_session_token());
    // Выключенный сервер появится в списке, когда настройки прочитаны.
    let config = json!({ "mcp": { "retr": {
        "type": "remote", "url": "http://127.0.0.1:9", "disabled": true
    }}});
    let mut child = serve(binary, profile, &dir, &password, &config)?;
    let stdin = child.stdin.take();
    let stdout = child.stdout.take().ok_or_else(closed_early)?;
    let stderr = collect_stderr(child.stderr.take());
    let mut lines = BufReader::new(stdout).lines();
    let read = async {
        let server = Server::connect(&mut lines, &password, &dir).await?;
        while server.tools_status().await?.is_none() {
            tokio::time::sleep(POLL).await;
        }
        server.call(Method::GET, "/api/model", None).await
    };
    let catalog = startup_step("OpenCode", CATALOG_TIMEOUT, read).await;
    drop(stdin);
    finish_child(child, stderr, Duration::from_secs(2), Ok(())).await?;
    catalog
}

/// Драйвер 1б: OpenCode (`opencode serve`).
pub(super) async fn run_opencode_turn(
    call: DriverCall<'_>,
    acc: &mut TurnAccumulator<'_>,
) -> Result<(), AgentError> {
    let profile = call.profile;
    let ask_builtin_tools = profile.strict_isolation
        && is_opencode_zen_model(call.model.unwrap_or(&profile.default_model));
    let config = server_config(&call, ask_builtin_tools);
    // Токен хода и так известен этому процессу, второй секрет не нужен.
    let mut child = serve(
        call.binary,
        profile,
        call.sandbox_dir,
        call.mcp_token,
        &config,
    )?;
    let stdin = child.stdin.take();
    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| AgentError::Other("OpenCode: stdout unavailable".into()))?;
    let stderr = collect_stderr(child.stderr.take());

    // Вывод держим открытым до конца хода, хотя после адреса сервера в нём ничего не ждём.
    let mut lines = BufReader::new(stdout).lines();
    let res = converse(&call, &mut lines, ask_builtin_tools, acc).await;

    drop(stdin);
    finish_child(child, stderr, Duration::from_secs(2), res).await
}

async fn converse<R: AsyncBufRead + Unpin>(
    call: &DriverCall<'_>,
    lines: &mut tokio::io::Lines<R>,
    ask_builtin_tools: bool,
    acc: &mut TurnAccumulator<'_>,
) -> Result<(), AgentError> {
    let (name, limit) = (acc.profile_name.clone(), acc.startup_timeout);
    let cancel = call.cancel;
    let (server, mut events, mut turn) = tokio::select! {
        biased;
        _ = cancel.cancelled() => return Err(AgentError::Cancelled),
        started = startup_step(&name, limit, start(call, lines, ask_builtin_tools, acc)) => started?,
    };
    let mut steers = acc.steers.take();
    let res = loop {
        let event = tokio::select! {
            biased;
            _ = cancel.cancelled() => break Err(AgentError::Cancelled),
            event = events.recv() => event,
            steer = next_steer(&mut steers) => {
                match deliver(&server, &turn.session, acc, &steer.messages).await {
                    Ok(id) => {
                        turn.waiting.insert(id, steer.messages);
                        let _ = steer.sent.send(());
                    }
                    Err(e) => tracing::warn!("OpenCode did not take a message: {e}"),
                }
                continue;
            }
        };
        let Some(event) = event else {
            break Err(AgentError::Other(
                "OpenCode оборвал ответ на середине".into(),
            ));
        };
        if event["type"] == "permission.asked" {
            // Вопрос мог задать и помощник со своей сессией, а отвечать нужно всем.
            let ask = &event["data"];
            let action = ask["action"].as_str().unwrap_or_default();
            let allow = !call.profile.strict_isolation || is_retr_tool(retr_tool_name(action));
            if !allow {
                if let Some(id) = ask.pointer("/source/id").and_then(Value::as_str) {
                    turn.denied.insert(id.to_string(), denied_action(ask));
                }
                turn.denials += 1;
                if turn.denials > MAX_CONTINUES {
                    acc.push_text(DENIED_TOO_OFTEN).await;
                    break Ok(());
                }
            }
            if let Err(e) = server.reply_to_permission(ask, allow).await {
                break Err(e);
            }
        } else if let Some(end) = turn.on_event(&event, acc).await {
            break end;
        }
    };
    acc.steers = steers;
    let _ = tokio::time::timeout(FAREWELL_TIMEOUT, farewell(&server, &turn, acc.ephemeral)).await;
    res
}

/// Прерванный ход останавливаем на сервере, чтобы сессию можно было продолжить, а служебную
/// сессию удаляем.
async fn farewell(server: &Server, turn: &Turn, delete: bool) {
    let session = format!("/api/session/{}", turn.session);
    if !turn.finished {
        let _ = server
            .send(Method::POST, &format!("{session}/interrupt"), None)
            .await;
    }
    // Непрочитанные сообщения остались карточками в чате. Из очереди OpenCode их убираем, иначе
    // в следующем ходе модель получила бы их дважды.
    for id in turn.waiting.keys() {
        let _ = server
            .send(Method::DELETE, &format!("{session}/inbox/{id}"), None)
            .await;
    }
    if delete {
        let _ = server.send(Method::DELETE, &session, None).await;
    }
}

fn denied_action(ask: &Value) -> String {
    let what: Vec<&str> = ask["resources"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect();
    if what.is_empty() {
        ask["action"].as_str().unwrap_or_default().to_string()
    } else {
        what.join("; ")
    }
}

/// Запускает работу: сервер, инструменты, модель, сессия, запрос.
async fn start<R: AsyncBufRead + Unpin>(
    call: &DriverCall<'_>,
    lines: &mut tokio::io::Lines<R>,
    ask_builtin_tools: bool,
    acc: &mut TurnAccumulator<'_>,
) -> Result<(Server, mpsc::Receiver<Value>, Turn), AgentError> {
    let server = Server::connect(lines, call.mcp_token, call.sandbox_dir).await?;
    let events = server.subscribe().await?;
    server.wait_for_tools().await?;

    // Модель и уровень проверяем до запроса: OpenCode молча принимает несуществующие.
    let model = server.model(call.model).await?;
    let level = variant(model.as_ref(), call.reasoning)?;
    if let Some(limit) = model
        .as_ref()
        .and_then(|m| m.pointer("/limit/context"))
        .and_then(Value::as_i64)
        .filter(|n| *n > 0)
    {
        acc.context_limit = Some(limit);
    }
    let choice = model.as_ref().map(|m| {
        let mut choice = json!({ "providerID": m["providerID"], "id": m["id"] });
        if let Some(level) = level {
            choice["variant"] = json!(level);
        }
        choice
    });

    let mut resumed = None;
    if let Some(id) = call.resume {
        if server.has_session(id).await? {
            resumed = Some(id.to_string());
        } else {
            acc.session_lost().await;
        }
    }
    let mut text = match &resumed {
        Some(_) => call.prompt.resumed.to_string(),
        None => format!(
            "{}\n\n---\nЗапрос пользователя:\n{}",
            acc.system_prompt, call.prompt.fresh
        ),
    };
    if ask_builtin_tools {
        text = format!("{BUILTIN_TOOLS_WARNING}\n\n{text}");
    }
    let session = match resumed {
        Some(id) => {
            if let Some(choice) = choice {
                let path = format!("/api/session/{id}/model");
                server
                    .call(Method::POST, &path, Some(json!({ "model": choice })))
                    .await?;
            }
            id
        }
        None => {
            // С готовым названием OpenCode не тратит отдельный запрос к модели, чтобы его придумать.
            let mut body = json!({ "title": "ReTR", "location": { "directory": server.cwd } });
            if let Some(choice) = choice {
                body["model"] = choice;
            }
            let session = server
                .call(Method::POST, "/api/session", Some(body))
                .await?;
            session["id"].as_str().unwrap_or_default().to_string()
        }
    };
    if !acc.ephemeral {
        acc.set_session(&session);
    }
    send_prompt(&server, &session, &text, "queue").await?;
    let turn = Turn {
        session,
        ..Turn::default()
    };
    Ok((server, events, turn))
}

/// Отдаёт запрос серверу и возвращает его номер в очереди сессии.
async fn send_prompt(
    server: &Server,
    session: &str,
    text: &str,
    delivery: &str,
) -> Result<String, AgentError> {
    let answer = server
        .call(
            Method::POST,
            &format!("/api/session/{session}/prompt"),
            Some(json!({ "text": text, "delivery": delivery })),
        )
        .await?;
    Ok(answer["id"].as_str().unwrap_or_default().to_string())
}

async fn deliver(
    server: &Server,
    session: &str,
    acc: &TurnAccumulator<'_>,
    messages: &[QueuedMessage],
) -> Result<String, AgentError> {
    let text = prompt_text(&ProjectDb::open(&acc.db_path())?, messages);
    send_prompt(server, session, &text, "steer").await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn events_are_read_whole_even_when_the_stream_is_cut_anywhere() {
        let stream =
            "data: {\"type\":\"a\",\"t\":\"Привет\"}\n\n: ping\n\ndata: {\"type\":\"b\"}\n\n";
        for cut in 0..stream.len() {
            let mut buf = stream.as_bytes()[..cut].to_vec();
            let mut events = take_events(&mut buf);
            buf.extend_from_slice(&stream.as_bytes()[cut..]);
            events.extend(take_events(&mut buf));
            assert_eq!(
                events,
                [
                    json!({ "type": "a", "t": "Привет" }),
                    json!({ "type": "b" })
                ]
            );
        }
    }

    #[test]
    fn only_levels_the_model_has_are_accepted() {
        let model = json!({ "variants": [{ "id": "low" }, { "id": "high" }] });
        let plain = json!({ "variants": [] });
        assert_eq!(variant(Some(&model), Reasoning::Auto).unwrap(), None);
        assert_eq!(
            variant(Some(&model), Reasoning::High).unwrap(),
            Some("high")
        );
        assert!(variant(Some(&model), Reasoning::Xhigh).is_err());
        assert_eq!(variant(Some(&plain), Reasoning::Auto).unwrap(), None);
        assert!(variant(Some(&plain), Reasoning::High).is_err());
    }

    /// Порядок событий записан с настоящего OpenCode 2.3.2.
    #[tokio::test]
    async fn events_of_a_turn_become_steps_text_and_usage() {
        let (tx, _rx) = mpsc::channel(64);
        let mut acc = TurnAccumulator::new(1, &tx);
        let mut turn = Turn {
            session: "ses_1".into(),
            ..Turn::default()
        };
        turn.denied.insert("c1".into(), "echo hi".into());
        let mut end = None;
        for (kind, mut data) in [
            ("session.reasoning.delta", json!({ "delta": "думаю" })),
            (
                "session.tool.input.started",
                json!({ "id": "c1", "name": "shell" }),
            ),
            (
                "session.tool.called",
                json!({ "id": "c1", "input": { "command": "echo hi" } }),
            ),
            ("session.tool.failed", json!({ "id": "c1" })),
            (
                "session.tool.input.started",
                json!({ "id": "c2", "name": "retr_project_overview" }),
            ),
            ("session.tool.called", json!({ "id": "c2", "input": {} })),
            ("session.tool.success", json!({ "id": "c2" })),
            (
                "session.step.ended",
                json!({ "tokens": { "input": 100, "output": 30, "reasoning": 20,
                    "cache": { "read": 900, "write": 0 } } }),
            ),
            ("session.text.delta", json!({ "delta": "Готово." })),
            (
                "session.text.delta",
                json!({ "delta": "чужое", "sessionID": "ses_2" }),
            ),
            ("session.execution.succeeded", json!({})),
        ] {
            if data["sessionID"].is_null() {
                data["sessionID"] = json!("ses_1");
            }
            let event = json!({ "type": kind, "data": data });
            end = turn.on_event(&event, &mut acc).await;
        }
        assert!(matches!(end, Some(Ok(()))) && turn.finished);
        assert_eq!(acc.final_text, "Готово.");
        let kinds: Vec<_> = acc.timeline_blocks.iter().map(|b| &b["type"]).collect();
        assert_eq!(kinds, ["reasoning", "tool", "tool", "text"]);
        assert_eq!(
            acc.timeline_blocks[1]["info"],
            json!({ "denied": true, "text": "echo hi" })
        );
        assert_eq!(acc.timeline_blocks[2]["name"], "project_overview");
        assert_eq!(acc.timeline_blocks[2]["ok"], true);
        assert_eq!((acc.tokens_in, acc.tokens_out), (100, 50));
        assert_eq!(acc.context_used, Some(1050));

        let failed = json!({ "type": "session.execution.failed",
            "data": { "sessionID": "ses_1", "error": { "message": "Free usage limit reached" } } });
        let err = turn.on_event(&failed, &mut acc).await.unwrap().unwrap_err();
        assert!(err.to_string().contains("Free usage limit reached"));
    }
}
