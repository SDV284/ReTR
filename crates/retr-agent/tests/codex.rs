//! Optional real CLI smoke test. Uses a temporary isolated Codex profile and a loopback mock provider.
//! No personal accounts, no cloud keys, no external model calls.
use retr_agent::harness::{
    check_harness_auth, delete_cli_session, harness_profile_dir, list_harness_models,
    set_harness_profiles_base_dir, ExternalHarnessRunner, HarnessAuthStatus, HarnessKind,
    HarnessProfile,
};
use retr_agent::{
    inbox::{Inbox, QueuedMessage},
    AgentError,
};
use retr_mcp::McpService;
use retr_project::{EntryFilter, ProjectDb};
use rpy_ai::Reasoning;
use serde_json::{json, Value};
use std::{
    fs,
    path::Path,
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
    sync::mpsc,
};
use tokio_util::sync::CancellationToken;

async fn serve(listener: TcpListener, entry: i64, seen: Arc<Mutex<Vec<Value>>>) {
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
                if !bytes.starts_with(b"POST") {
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
        if request["input"]
            .as_array()
            .unwrap()
            .last()
            .unwrap()
            .to_string()
            .contains("HANG")
        {
            seen.lock().unwrap().push(request);
            // Держим соединение открытым, а остальные запросы обслуживаем.
            tokio::spawn(async move {
                tokio::time::sleep(Duration::from_secs(30)).await;
                drop(stream);
            });
            continue;
        }
        let done = request["input"]
            .as_array()
            .unwrap()
            .iter()
            .rev()
            .take_while(|m| m["role"] != "user" || m.to_string().contains("LATER"))
            .filter(|m| m["type"] == "function_call_output")
            .count();
        let call = match done {
            _ if request.to_string().contains("HAS_NO_TOOLS") => None,
            0 => Some(("project_overview", json!({}))),
            1 => Some((
                "stage_edits",
                json!({ "edits": [{ "entry_id": entry, "proposed_text": "Привет" }] }),
            )),
            _ => None,
        };
        let item = match call {
            Some((name, args)) => json!({
                "type": "function_call", "id": format!("fc_{done}"), "call_id": format!("call_{done}"),
                "namespace": "mcp__retr", "name": name, "arguments": args.to_string()
            }),
            None => json!({
                "type": "message", "id": "msg_1", "role": "assistant",
                "content": [{ "type": "output_text", "text": "mock-ok", "annotations": [] }]
            }),
        };
        let mut body = String::new();
        for ev in [
            json!({ "type": "response.created", "response": { "id": "resp_1" } }),
            json!({ "type": "response.output_item.done", "output_index": 0, "item": item }),
            json!({ "type": "response.completed", "response": { "id": "resp_1", "usage": {
                "input_tokens": 10, "input_tokens_details": { "cached_tokens": 0 },
                "output_tokens": 5, "output_tokens_details": { "reasoning_tokens": 0 }, "total_tokens": 15 } } }),
        ] {
            body.push_str(&format!(
                "event: {}\ndata: {ev}\n\n",
                ev["type"].as_str().unwrap()
            ));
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

fn count_files(dir: &Path) -> usize {
    let entries = fs::read_dir(dir).into_iter().flatten().flatten();
    entries
        .map(|e| match e.path() {
            p if p.is_dir() => count_files(&p),
            _ => 1,
        })
        .sum()
}

#[tokio::test]
#[ignore = "requires Codex CLI on PATH, no account needed"]
async fn codex_local_model_and_mcp() {
    let dir = std::env::temp_dir().join(format!("retr-codex-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    set_harness_profiles_base_dir(dir.join("profiles"));
    let profile = HarnessProfile::from_kind(HarnessKind::Codex, "codex-test", "Test");

    let auth = check_harness_auth(&profile).await;
    assert_eq!(auth.status, HarnessAuthStatus::Unauthenticated, "{auth:?}");
    let models = list_harness_models(&profile).await.unwrap();
    assert!(!models.is_empty());

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/v1", listener.local_addr().unwrap());
    fs::write(
        harness_profile_dir(&profile.id).join("config.toml"),
        format!(
            "cli_auth_credentials_store = \"file\"\nmodel_provider = \"mock\"\n\n[model_providers.mock]\nname = \"mock\"\nbase_url = \"{url}\"\nwire_api = \"responses\"\n"
        ),
    )
    .unwrap();

    let path = dir.join("project.db");
    let mut db = ProjectDb::open(&path).unwrap();
    let tl = dir.join("tl/russian");
    fs::create_dir_all(&tl).unwrap();
    fs::write(
        tl.join("test.rpy"),
        "translate russian start_1:\n    # a \"Hi\"\n    a \"\"\n",
    )
    .unwrap();
    db.import_tl_dir(&tl, None).unwrap();
    let entry = db.query_entries(&EntryFilter::default()).unwrap()[0].id;
    let run = db.start_agent_run("test", None, None).unwrap();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let server = tokio::spawn(serve(listener, entry, seen.clone()));
    let (tx, _rx) = mpsc::channel(256);

    let long = format!(
        "Проверь перевод. {} КОНЕЦ",
        "Длинный контекст. ".repeat(3000)
    );
    let mut sid: Option<String> = None;
    for (reasoning, prompt) in [
        (Reasoning::High, "Проверь перевод."),
        (Reasoning::Auto, "- Продолжай."),
        (Reasoning::Auto, long.as_str()),
    ] {
        seen.lock().unwrap().clear();
        let turn = tokio::time::timeout(
            Duration::from_secs(40),
            ExternalHarnessRunner::run_single_prompt(
                &path,
                Arc::new(McpService::from_db_path(path.clone())),
                &profile,
                Some(models[0].id.as_str()),
                reasoning,
                1,
                Some(run),
                sid.as_deref(),
                prompt,
                &tx,
                CancellationToken::new(),
            ),
        )
        .await
        .expect("codex не ответил вовремя")
        .unwrap();
        assert_eq!(turn.final_text.trim(), "mock-ok");
        assert_eq!(turn.timeline_blocks[1]["name"], "stage_edits");
        assert_eq!(turn.timeline_blocks[1]["ok"], true);
        if sid.is_some() {
            assert_eq!(turn.external_session_id, sid, "чат должен продолжиться");
        }
        sid = turn.external_session_id;
        assert!(sid.is_some());

        let requests = seen.lock().unwrap();
        assert_eq!(requests[0]["model"], models[0].id.as_str());
        let effort = &requests[0]["reasoning"]["effort"];
        assert_eq!(effort == "high", reasoning == Reasoning::High, "{effort}");
        // Читать чужие файлы и ходить в сеть нечем.
        let tools = requests[0]["tools"].to_string();
        for name in ["exec_command", "\"shell", "view_image", "web_search"] {
            assert!(!tools.contains(name), "{name}: {tools}");
        }
        let row = db.get_entry(entry).unwrap();
        assert_eq!(row.pending_staged.len(), 1);
        assert_eq!(row.pending_staged[0].proposed_text, "Привет");
        assert_eq!(row.pending_staged[0].run_id, Some(run));
    }

    // Удалённая сессия не мешает чату: начинается новая, и запрос для неё свой.
    let old = sid.unwrap();
    delete_cli_session(&profile, &old).await;
    seen.lock().unwrap().clear();
    let turn = tokio::time::timeout(
        Duration::from_secs(40),
        ExternalHarnessRunner::run_worker_prompt(
            &path,
            Arc::new(McpService::from_db_path(path.clone())),
            &profile,
            Some(models[0].id.as_str()),
            Reasoning::Auto,
            1,
            Some(run),
            Some(&old),
            "RESUMED",
            "FRESH",
            &tx,
            CancellationToken::new(),
        ),
    )
    .await
    .expect("новая сессия не началась вовремя")
    .unwrap();
    assert_eq!(turn.final_text.trim(), "mock-ok");
    assert_ne!(turn.external_session_id.unwrap(), old);
    let first = seen.lock().unwrap()[0].to_string();
    assert!(first.contains("FRESH") && !first.contains("RESUMED"));

    // Сообщение, отправленное во время шага, попадает в следующий же запрос к модели.
    let chat = db
        .create_chat_session("t", "main", None, None, None, None, None, None)
        .unwrap()
        .id;
    let chat_turn = |text: &str, inbox: Inbox, cancel: CancellationToken| {
        seen.lock().unwrap().clear();
        let (path, profile, tx) = (path.clone(), profile.clone(), tx.clone());
        let (text, model) = (text.to_string(), models[0].id.clone());
        async move {
            tokio::time::timeout(
                Duration::from_secs(40),
                ExternalHarnessRunner::run_chat_turn(
                    &path,
                    None,
                    Arc::new(McpService::from_db_path(path.clone())),
                    profile,
                    Some(model),
                    None,
                    None,
                    chat,
                    text,
                    Vec::new(),
                    None,
                    inbox,
                    tx,
                    cancel,
                ),
            )
            .await
            .expect("codex не ответил вовремя")
        }
    };
    let none = CancellationToken::new();
    let inbox = Inbox::open();
    inbox.push(QueuedMessage {
        id: "a".into(),
        text: "LATER".into(),
        attachments: Vec::new(),
    });
    let answer = chat_turn("STEP", inbox, none.clone()).await.unwrap();
    assert_eq!(answer, "mock-ok");
    {
        let requests = seen.lock().unwrap();
        assert_eq!(requests.len(), 3, "ход не должен начинаться заново");
        assert!(!requests[0].to_string().contains("LATER"));
        assert!(requests[1]["input"].to_string().contains("LATER"));
    }
    let rows = db.list_chat_messages(chat).unwrap();
    let roles: Vec<_> = rows.iter().map(|m| m.role.as_str()).collect();
    assert_eq!(roles, ["user", "assistant", "user", "assistant"]);
    let row = db.get_chat_session(chat).unwrap();
    assert_eq!((row.tokens_in, row.tokens_out), (30, 15), "{row:?}");

    // Остановка посреди ответа: та же сессия продолжается со следующего сообщения.
    let session = || {
        let cli = db.get_cli_session(chat, &profile.id).unwrap();
        cli.unwrap().external_session_id
    };
    let first = session();
    let cancel = CancellationToken::new();
    let stop = async {
        while seen.lock().unwrap().is_empty() {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        cancel.cancel();
    };
    let hang = chat_turn("HANG", Inbox::default(), cancel.clone());
    let (stopped, ()) = tokio::join!(hang, stop);
    assert!(matches!(stopped, Err(AgentError::Cancelled)), "{stopped:?}");
    chat_turn("after", Inbox::default(), none.clone())
        .await
        .unwrap();
    assert_eq!(session(), first);
    assert!(seen.lock().unwrap()[0].to_string().contains("LATER"));

    // Служебный запрос не оставляет после себя сессии.
    let sessions = || count_files(&harness_profile_dir(&profile.id).join("sessions"));
    let before = sessions();
    assert!(before > 0);
    let title = ExternalHarnessRunner::run_bare_prompt(
        &path,
        Arc::new(McpService::from_db_path(path.clone())),
        &profile,
        Some(models[0].id.as_str()),
        Reasoning::Auto,
        chat,
        "Придумай название.",
        "HAS_NO_TOOLS",
        none,
    )
    .await
    .unwrap();
    assert_eq!(title, "mock-ok");
    assert_eq!(sessions(), before);

    server.abort();
    drop(db);
    let _ = fs::remove_dir_all(dir);
}
