//! Локальный Streamable HTTP MCP Server (`127.0.0.1:<ephemeral_port>` + Bearer-токен).
//!
//! Реализован напрямую поверх `tokio::net::TcpListener` (без тяжёлых web-фреймворков),
//! поддерживает JSON-RPC 2.0 `initialize`, `notifications/initialized`, `ping`, `tools/list`, `tools/call`.

use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::Arc;
use std::time::Instant;

use serde_json::{json, Value};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::oneshot;

use crate::answer::DEFAULT_MAX_BYTES;
use crate::call_log::{CallLog, CallRecord};
use crate::service::{CallCtx, McpService};
use crate::tools::tool_definitions;

pub struct McpHttpHandle {
    pub url: String,
    pub bearer_token: String,
    shutdown_tx: Option<oneshot::Sender<()>>,
}

impl McpHttpHandle {
    pub fn shutdown(&mut self) {
        if let Some(tx) = self.shutdown_tx.take() {
            let _ = tx.send(());
        }
    }
}

impl Drop for McpHttpHandle {
    fn drop(&mut self) {
        self.shutdown();
    }
}

/// Номер текущего запуска агента. Посреди хода меняется, когда агент прочитал новое сообщение.
#[derive(Clone, Default)]
pub struct RunCell(Arc<AtomicI64>);

impl RunCell {
    pub fn new(run_id: Option<i64>) -> Self {
        Self(Arc::new(AtomicI64::new(run_id.unwrap_or(0))))
    }

    pub fn get(&self) -> Option<i64> {
        Some(self.0.load(Ordering::SeqCst)).filter(|id| *id > 0)
    }

    pub fn set(&self, run_id: i64) {
        self.0.store(run_id, Ordering::SeqCst);
    }
}

/// Выполняется, когда инструмент закончил, но агент ещё не получил ответ.
pub type StepHook = Arc<dyn Fn() -> Pin<Box<dyn Future<Output = ()> + Send>> + Send + Sync>;

/// Ход, к которому относятся вызовы инструментов.
#[derive(Clone)]
pub struct TurnScope {
    pub run: RunCell,
    /// Ответ какого размера программа отдаёт модели целиком.
    pub max_bytes: usize,
    pub log: CallLog,
    /// Для служебных запросов инструменты не объявляем: они только занимают контекст.
    pub tools: bool,
    pub before_answer: Option<StepHook>,
}

impl TurnScope {
    pub fn new(run_id: Option<i64>) -> Self {
        Self {
            run: RunCell::new(run_id),
            max_bytes: DEFAULT_MAX_BYTES,
            log: CallLog::default(),
            tools: true,
            before_answer: None,
        }
    }
}

pub struct McpHttpServer;

impl McpHttpServer {
    /// Запускает локальный MCP HTTP сервер на `127.0.0.1:0` с одноразовым Bearer-токеном.
    pub async fn start(service: Arc<McpService>) -> Result<McpHttpHandle, std::io::Error> {
        Self::start_for_turn(service, TurnScope::new(None)).await
    }

    /// Запускает локальный MCP HTTP сервер для одного хода агента.
    pub async fn start_for_turn(
        service: Arc<McpService>,
        scope: TurnScope,
    ) -> Result<McpHttpHandle, std::io::Error> {
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let addr = listener.local_addr()?;
        let token = generate_session_token();
        let token_clone = token.clone();
        let (shutdown_tx, mut shutdown_rx) = oneshot::channel::<()>();

        tokio::spawn(async move {
            loop {
                tokio::select! {
                    _ = &mut shutdown_rx => break,
                    accepted = listener.accept() => {
                        let Ok((stream, _)) = accepted else { break; };
                        let svc = service.clone();
                        let tok = token_clone.clone();
                        let scope = scope.clone();
                        tokio::spawn(async move {
                            let _ = handle_connection(stream, svc, &tok, scope).await;
                        });
                    }
                }
            }
        });

        Ok(McpHttpHandle {
            url: format!("http://127.0.0.1:{}/mcp", addr.port()),
            bearer_token: token,
            shutdown_tx: Some(shutdown_tx),
        })
    }
}

pub fn generate_session_token() -> String {
    let mut bytes = [0u8; 32];
    if getrandom::getrandom(&mut bytes).is_ok() {
        return format!("retr_{}", hex::encode(bytes));
    }
    // Крайний fallback, если ОС-генератор энтропии недоступен.
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let pid = std::process::id();
    format!("retr_{pid:x}_{nanos:x}")
}

async fn handle_connection(
    mut stream: TcpStream,
    service: Arc<McpService>,
    expected_token: &str,
    scope: TurnScope,
) -> std::io::Result<()> {
    let mut raw = Vec::with_capacity(4096);
    let mut buf = [0u8; 4096];
    let header_end;

    loop {
        let n = stream.read(&mut buf).await?;
        if n == 0 {
            return Ok(());
        }
        raw.extend_from_slice(&buf[..n]);
        if let Some(pos) = find_header_end(&raw) {
            header_end = pos;
            break;
        }
        if raw.len() > 64 * 1024 {
            write_http(&mut stream, 431, r#"{"error":"headers too large"}"#, None).await?;
            return Ok(());
        }
    }

    let head_str = String::from_utf8_lossy(&raw[..header_end]);
    let mut method = "POST".to_string();
    let mut content_length = 0usize;
    let mut auth_header: Option<String> = None;
    let mut session_id = "retr-mcp-session".to_string();

    for (idx, line) in head_str.lines().enumerate() {
        if idx == 0 {
            if let Some(m) = line.split_whitespace().next() {
                method = m.to_ascii_uppercase();
            }
            continue;
        }
        if let Some((k, v)) = line.split_once(':') {
            let kl = k.trim().to_ascii_lowercase();
            let val = v.trim();
            if kl == "content-length" {
                content_length = val.parse::<usize>().unwrap_or(0);
            } else if kl == "authorization" {
                auth_header = Some(val.to_string());
            } else if kl == "mcp-session-id" && !val.is_empty() {
                session_id = val.to_string();
            }
        }
    }

    if method == "OPTIONS" {
        write_http(&mut stream, 204, "", None).await?;
        return Ok(());
    }

    let expected_auth = format!("Bearer {expected_token}");
    if auth_header.as_deref() != Some(expected_auth.as_str()) {
        write_http(&mut stream, 401, r#"{"error":"unauthorized"}"#, None).await?;
        return Ok(());
    }

    if method == "GET" {
        write_http(&mut stream, 405, "", Some(&session_id)).await?;
        return Ok(());
    }
    if method == "DELETE" {
        write_http(&mut stream, 200, "{}", Some(&session_id)).await?;
        return Ok(());
    }

    if content_length > 8 * 1024 * 1024 {
        write_http(&mut stream, 413, r#"{"error":"payload too large"}"#, None).await?;
        return Ok(());
    }

    let body_start = header_end + 4;
    while raw.len() < body_start + content_length {
        let n = stream.read(&mut buf).await?;
        if n == 0 {
            break;
        }
        raw.extend_from_slice(&buf[..n]);
    }

    let body_bytes = &raw[body_start..raw.len().min(body_start + content_length)];
    let Ok(req) = serde_json::from_slice::<Value>(body_bytes) else {
        let err = json!({
            "jsonrpc": "2.0",
            "id": Value::Null,
            "error": { "code": -32700, "message": "Parse error" }
        });
        write_http(&mut stream, 400, &err.to_string(), None).await?;
        return Ok(());
    };

    // JSON-RPC 2.0 уведомления без `id` (напр. `notifications/initialized`) возвращают 202 Accepted.
    if req.get("id").is_none() {
        write_http(&mut stream, 202, "", Some(&session_id)).await?;
        return Ok(());
    }

    let svc_blocking = service.clone();
    let sid_blocking = session_id.clone();
    let hook = scope
        .before_answer
        .clone()
        .filter(|_| req["method"] == "tools/call");
    let response = tokio::task::spawn_blocking(move || {
        dispatch_for_turn(&svc_blocking, &sid_blocking, &scope, &req)
    })
    .await
    .unwrap_or_else(|e| {
        json!({
            "jsonrpc": "2.0",
            "id": Value::Null,
            "error": { "code": -32603, "message": format!("MCP worker panicked: {e}") }
        })
    });
    if let Some(hook) = hook {
        hook().await;
    }
    write_http(&mut stream, 200, &response.to_string(), Some(&session_id)).await?;
    Ok(())
}

fn find_header_end(buf: &[u8]) -> Option<usize> {
    buf.windows(4).position(|w| w == b"\r\n\r\n")
}

async fn write_http(
    stream: &mut TcpStream,
    status: u16,
    body: &str,
    session_id: Option<&str>,
) -> std::io::Result<()> {
    let reason = match status {
        200 => "OK",
        202 => "Accepted",
        204 => "No Content",
        400 => "Bad Request",
        401 => "Unauthorized",
        405 => "Method Not Allowed",
        413 => "Payload Too Large",
        431 => "Request Header Fields Too Large",
        _ => "Error",
    };
    let sid_hdr = session_id
        .map(|s| format!("Mcp-Session-Id: {s}\r\n"))
        .unwrap_or_default();
    let resp = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: application/json\r\n{sid_hdr}Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    stream.write_all(resp.as_bytes()).await
}

/// Обработчик JSON-RPC 2.0 запросов MCP (`initialize`, `tools/list`, `tools/call`, `ping`).
pub fn dispatch_jsonrpc(service: &McpService, session_key: &str, req: &Value) -> Value {
    dispatch_jsonrpc_with_run(service, session_key, None, req)
}

pub fn dispatch_jsonrpc_with_run(
    service: &McpService,
    session_key: &str,
    run_id: Option<i64>,
    req: &Value,
) -> Value {
    dispatch_for_turn(service, session_key, &TurnScope::new(run_id), req)
}

pub fn dispatch_for_turn(
    service: &McpService,
    session_key: &str,
    scope: &TurnScope,
    req: &Value,
) -> Value {
    let id = req.get("id").cloned().unwrap_or(Value::Null);
    let method = req.get("method").and_then(|m| m.as_str()).unwrap_or("");
    let params = req.get("params").cloned().unwrap_or_else(|| json!({}));

    match method {
        "initialize" => json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": {
                "protocolVersion": "2024-11-05",
                "capabilities": { "tools": {} },
                "serverInfo": { "name": "retr-mcp", "version": env!("CARGO_PKG_VERSION") }
            }
        }),
        "notifications/initialized" | "ping" => json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": {}
        }),
        "tools/list" => {
            let tools: Vec<Value> = tool_definitions()
                .into_iter()
                .filter(|_| scope.tools)
                .map(|t| {
                    let read_only = matches!(
                        t.name.as_str(),
                        "project_overview"
                            | "list_scenes"
                            | "read_scene"
                            | "search_entries"
                            | "get_bible"
                            | "run_qa"
                            | "subagent_status"
                    );
                    json!({
                        "name": t.name,
                        "description": t.description,
                        "inputSchema": t.parameters,
                        "annotations": {
                            "readOnlyHint": read_only,
                            "destructiveHint": false,
                            "idempotentHint": read_only,
                            "openWorldHint": false
                        }
                    })
                })
                .collect();
            json!({
                "jsonrpc": "2.0",
                "id": id,
                "result": { "tools": tools }
            })
        }
        "tools/call" => {
            let tool_name = params.get("name").and_then(|v| v.as_str()).unwrap_or("");
            let tool_args = params
                .get("arguments")
                .cloned()
                .unwrap_or_else(|| json!({}));
            let ctx = CallCtx {
                session_key,
                run_id: scope.run.get(),
                max_bytes: scope.max_bytes,
            };
            let started = Instant::now();
            let res = service.call_tool_in(&ctx, tool_name, tool_args.clone());
            let ms = started.elapsed().as_millis() as u64;
            scope.log.push(CallRecord {
                name: tool_name.to_string(),
                ok: res.is_ok(),
                started,
                ms,
                info: service.describe(tool_name, &tool_args, &res),
                args: tool_args,
            });
            match res {
                Ok(val) => json!({
                    "jsonrpc": "2.0",
                    "id": id,
                    "result": {
                        "content": [{ "type": "text", "text": val.to_string() }],
                        "isError": false
                    }
                }),
                Err(msg) => json!({
                    "jsonrpc": "2.0",
                    "id": id,
                    "result": {
                        "content": [{ "type": "text", "text": msg }],
                        "isError": true
                    }
                }),
            }
        }
        other => json!({
            "jsonrpc": "2.0",
            "id": id,
            "error": { "code": -32601, "message": format!("Method not found: {other}") }
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use retr_project::ProjectDb;
    use std::sync::Mutex;

    #[tokio::test]
    async fn http_mcp_enforces_bearer_token_and_serves_13_tools() {
        let db = ProjectDb::open_in_memory().unwrap();
        let svc = Arc::new(McpService::from_shared(Arc::new(Mutex::new(db))));
        let mut handle = McpHttpServer::start(svc).await.unwrap();

        let client = reqwest::Client::new();

        // Без токена -> 401
        let unauth = client
            .post(&handle.url)
            .json(&json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list" }))
            .send()
            .await
            .unwrap();
        assert_eq!(unauth.status().as_u16(), 401);

        // С правильным токеном -> 16 инструментов
        let ok = client
            .post(&handle.url)
            .bearer_auth(&handle.bearer_token)
            .json(&json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/list" }))
            .send()
            .await
            .unwrap();
        assert_eq!(ok.status().as_u16(), 200);
        let body: Value = ok.json().await.unwrap();
        assert_eq!(body["result"]["tools"].as_array().unwrap().len(), 16);

        // Вызов tools/call project_overview
        let call = client
            .post(&handle.url)
            .bearer_auth(&handle.bearer_token)
            .json(&json!({
                "jsonrpc": "2.0",
                "id": 3,
                "method": "tools/call",
                "params": { "name": "project_overview", "arguments": {} }
            }))
            .send()
            .await
            .unwrap();
        let call_body: Value = call.json().await.unwrap();
        assert_eq!(call_body["result"]["isError"], false);

        handle.shutdown();
    }

    #[test]
    fn session_token_uses_csprng_and_is_unique() {
        let t1 = generate_session_token();
        let t2 = generate_session_token();
        assert!(t1.starts_with("retr_"));
        assert!(t2.starts_with("retr_"));
        assert_ne!(t1, t2);
        // "retr_" (5) + 64 hex chars (32 bytes = 256 bits)
        assert_eq!(t1.len(), 69);
        assert!(t1[5..].chars().all(|c| c.is_ascii_hexdigit()));
    }
}
