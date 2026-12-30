//! Optional real CLI smoke test. Uses a temporary isolated Claude Code profile and a loopback mock
//! of the Anthropic API. No personal accounts, no cloud keys, no external model calls.
use std::{
    fs,
    sync::{Arc, Mutex},
    time::Duration,
};

use retr_agent::harness::{
    delete_cli_session, harness_profile_dir, set_harness_profiles_base_dir, ExternalHarnessRunner,
    HarnessKind, HarnessProfile,
};
use retr_agent::inbox::{Delivery, Inbox, QueuedMessage};
use retr_mcp::McpService;
use retr_project::ProjectDb;
use rpy_ai::Reasoning;
use serde_json::{json, Value};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
    sync::mpsc,
};
use tokio_util::sync::CancellationToken;

async fn serve(listener: TcpListener, seen: Arc<Mutex<Vec<Value>>>) {
    loop {
        let (mut stream, _) = listener.accept().await.unwrap();
        let mut bytes = Vec::new();
        let request: Option<Value> = loop {
            let mut buf = [0; 8192];
            let n = stream.read(&mut buf).await.unwrap_or(0);
            if n == 0 {
                break None;
            }
            bytes.extend_from_slice(&buf[..n]);
            if let Some(pos) = bytes.windows(4).position(|s| s == b"\r\n\r\n") {
                if !bytes.starts_with(b"POST /v1/messages") {
                    break None;
                }
                if let Ok(body) = serde_json::from_slice(&bytes[pos + 4..]) {
                    break Some(body);
                }
            }
        };
        let Some(request) = request else {
            let _ = stream
                .write_all(
                    b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                )
                .await;
            continue;
        };
        let usage = json!({ "input_tokens": 12, "cache_read_input_tokens": 90_000,
            "cache_creation_input_tokens": 3000, "output_tokens": 1 });
        // На «STEP» модель сначала вызывает инструмент ReTR.
        let messages = request["messages"].to_string();
        let step = messages.contains("STEP") && !messages.contains("tool_result");
        let (block, delta, stop) = if step {
            (
                json!({ "type": "tool_use", "id": "toolu_1",
                    "name": "mcp__retr__project_overview", "input": {} }),
                json!({ "type": "input_json_delta", "partial_json": "{}" }),
                "tool_use",
            )
        } else {
            (
                json!({ "type": "text", "text": "" }),
                json!({ "type": "text_delta", "text": "mock-ok" }),
                "end_turn",
            )
        };
        let mut body = String::new();
        for ev in [
            json!({ "type": "message_start", "message": { "id": "msg_1", "type": "message",
                "role": "assistant", "model": request["model"], "content": [],
                "stop_reason": null, "stop_sequence": null, "usage": usage } }),
            json!({ "type": "content_block_start", "index": 0, "content_block": block }),
            json!({ "type": "content_block_delta", "index": 0, "delta": delta }),
            json!({ "type": "content_block_stop", "index": 0 }),
            json!({ "type": "message_delta", "usage": { "output_tokens": 400 },
                "delta": { "stop_reason": stop, "stop_sequence": null } }),
            json!({ "type": "message_stop" }),
        ] {
            let name = ev["type"].as_str().unwrap();
            body.push_str(&format!("event: {name}\ndata: {ev}\n\n"));
        }
        seen.lock().unwrap().push(request);
        let _ = stream
            .write_all(
                format!("HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n{body}")
                    .as_bytes(),
            )
            .await;
    }
}

#[tokio::test]
#[ignore = "requires Claude Code on PATH, no account needed"]
async fn claude_local_model_keeps_and_replaces_the_session() {
    let dir = std::env::temp_dir().join(format!("retr-claude-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    set_harness_profiles_base_dir(dir.join("profiles"));
    let profile = HarnessProfile::from_kind(HarnessKind::ClaudeCode, "claude-test", "Test");
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let home = harness_profile_dir(&profile.id);
    fs::create_dir_all(&home).unwrap();
    fs::write(
        home.join("settings.json"),
        json!({ "env": { "ANTHROPIC_BASE_URL": url, "ANTHROPIC_API_KEY": "dummy",
            "CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC": "1" } })
        .to_string(),
    )
    .unwrap();
    let path = dir.join("project.db");
    let db = ProjectDb::open(&path).unwrap();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let server = tokio::spawn(serve(listener, seen.clone()));
    let (tx, _rx) = mpsc::channel(256);

    let turn = |resume: Option<String>| {
        seen.lock().unwrap().clear();
        let (path, profile, tx) = (path.clone(), profile.clone(), tx.clone());
        async move {
            tokio::time::timeout(
                Duration::from_secs(40),
                ExternalHarnessRunner::run_worker_prompt(
                    &path,
                    Arc::new(McpService::from_db_path(path.clone())),
                    &profile,
                    Some("sonnet"),
                    Reasoning::Auto,
                    1,
                    None,
                    resume.as_deref(),
                    "RESUMED",
                    "FRESH",
                    &tx,
                    CancellationToken::new(),
                ),
            )
            .await
            .expect("claude не ответил вовремя")
            .unwrap()
        }
    };
    let sent = || seen.lock().unwrap().last().unwrap()["messages"].to_string();

    let first = turn(None).await;
    assert_eq!(first.final_text, "mock-ok");
    assert_eq!(first.context_used, Some(93_412));
    let id = first.external_session_id.unwrap();

    let second = turn(Some(id.clone())).await;
    assert_eq!(second.external_session_id.as_deref(), Some(id.as_str()));
    assert!(sent().contains("FRESH") && sent().contains("RESUMED"));

    delete_cli_session(&profile, &id).await;
    let third = turn(Some(id.clone())).await;
    assert_eq!(third.final_text, "mock-ok");
    assert_ne!(third.external_session_id.unwrap(), id);
    assert!(sent().contains("FRESH") && !sent().contains("RESUMED"));

    // Сообщение, отправленное во время шага, попадает в следующий же запрос к модели.
    seen.lock().unwrap().clear();
    let chat = db
        .create_chat_session("t", "main", None, None, None, None, None, None)
        .unwrap()
        .id;
    let inbox = Inbox::open(Delivery::for_harness(&profile));
    inbox.push(QueuedMessage {
        id: "a".into(),
        text: "LATER".into(),
        attachments: Vec::new(),
    });
    let answer = tokio::time::timeout(
        Duration::from_secs(40),
        ExternalHarnessRunner::run_chat_turn(
            &path,
            None,
            Arc::new(McpService::from_db_path(path.clone())),
            profile.clone(),
            Some("sonnet".into()),
            None,
            None,
            chat,
            "STEP".into(),
            Vec::new(),
            None,
            inbox,
            tx.clone(),
            CancellationToken::new(),
        ),
    )
    .await
    .expect("claude не ответил вовремя")
    .unwrap();
    assert_eq!(answer, "mock-ok");
    {
        let requests = seen.lock().unwrap();
        assert_eq!(requests.len(), 2, "ход не должен начинаться заново");
        assert!(!requests[0]["messages"].to_string().contains("LATER"));
        let second = requests[1]["messages"].to_string();
        assert!(second.contains("tool_result") && second.contains("LATER"));
    }
    let roles: Vec<_> = db
        .list_chat_messages(chat)
        .unwrap()
        .into_iter()
        .map(|m| m.role)
        .collect();
    assert_eq!(roles, ["user", "assistant", "user", "assistant"]);

    server.abort();
    drop(db);
    let _ = fs::remove_dir_all(dir);
}
