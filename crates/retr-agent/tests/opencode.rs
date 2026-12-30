//! Optional real CLI smoke test. Uses a temporary isolated OpenCode profile and a loopback mock provider.
//! No personal accounts, no cloud keys, no external network calls.
use retr_agent::harness::{
    build_profile_cli_command, check_harness_auth, delete_cli_session, harness_profile_dir,
    list_harness_models, resolve_harness_binary, set_harness_profiles_base_dir,
    ExternalHarnessRunner, HarnessAuthStatus, HarnessKind, HarnessProfile,
};
use retr_agent::{
    inbox::{Delivery, Inbox, QueuedMessage},
    AgentError,
};
use retr_mcp::McpService;
use retr_project::{EntryFilter, ProjectDb};
use rpy_ai::Reasoning;
use serde_json::{json, Value};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::{
    fs,
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
    sync::mpsc,
};
use tokio_util::sync::CancellationToken;

#[tokio::test]
#[ignore = "requires OpenCode 2 on PATH, no provider credentials needed"]
async fn opencode_local_model_and_mcp() {
    // Отключаем сетевые запросы каталога и плагинов в тестовом прогоне.
    std::env::set_var("OPENCODE_DISABLE_MODELS_FETCH", "1");
    std::env::set_var("OPENCODE_DISABLE_DEFAULT_PLUGINS", "1");

    let dir = std::env::temp_dir().join(format!(
        "retr-opencode-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::create_dir_all(&dir).unwrap();
    set_harness_profiles_base_dir(dir.join("profiles"));
    let profile = HarnessProfile::from_kind(HarnessKind::Opencode, "opencode-test", "Test");
    let config = harness_profile_dir(&profile.id).join("config/opencode");
    fs::create_dir_all(&config).unwrap();

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/v1", listener.local_addr().unwrap());
    let settings = json!({
        "enabled_providers": ["retr-local"],
        "provider": {
            "retr-local": {
                "npm": "@ai-sdk/openai-compatible",
                "name": "Local",
                "options": { "baseURL": url, "apiKey": "dummy" },
                "models": {
                    "demo": { "name": "Demo", "limit": { "context": 32768, "output": 2048 } },
                    "other": { "name": "Other", "limit": { "context": 65536, "output": 2048 } },
                    "noreason": {
                        "name": "NoReason",
                        "reasoning": false,
                        "variants": {},
                        "limit": { "context": 16384, "output": 2048 }
                    }
                }
            }
        },
        "model": "retr-local/demo",
        "small_model": "retr-local/demo"
    });
    fs::write(config.join("opencode.json"), settings.to_string()).unwrap();

    println!("BINARY {:?}", resolve_harness_binary(&profile));

    // 1. Чистый профиль: auth list = [] -> Unauthenticated, без утечки секретов, но локальный каталог моделей доступен.
    let auth = check_harness_auth(&profile).await;
    assert_eq!(auth.status, HarnessAuthStatus::Unauthenticated);
    assert!(auth.account.is_none());

    let catalog = list_harness_models(&profile).await.unwrap();
    assert!(catalog
        .iter()
        .any(|m| m.id == "retr-local/other" && m.context_limit == Some(65536)));
    let noreason_model = catalog
        .iter()
        .find(|m| m.id == "retr-local/noreason")
        .expect("retr-local/noreason in catalog");
    assert_eq!(noreason_model.supports_reasoning, Some(false));

    // 2. Подготовка синтетического проекта Ren'Py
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

    let http_requests = Arc::new(AtomicUsize::new(0));
    let http_requests_s = http_requests.clone();
    let saw_system_prompt = Arc::new(AtomicUsize::new(0));
    let saw_system_s = saw_system_prompt.clone();

    let seen = Arc::new(Mutex::new(Vec::<Value>::new()));
    let seen_s = seen.clone();

    let server = tokio::spawn(async move {
        let step = Arc::new(AtomicUsize::new(0));
        loop {
            let (mut stream, _) = listener.accept().await.unwrap();
            let (http_requests, saw_system, seen, step) = (
                http_requests_s.clone(),
                saw_system_s.clone(),
                seen_s.clone(),
                step.clone(),
            );
            tokio::spawn(async move {
                let mut bytes = Vec::new();
                let request: Value = loop {
                    let mut buf = [0; 8192];
                    let n = stream.read(&mut buf).await.unwrap();
                    if n == 0 {
                        return;
                    }
                    bytes.extend_from_slice(&buf[..n]);
                    if let Some(pos) = bytes.windows(4).position(|s| s == b"\r\n\r\n") {
                        if let Ok(body) = serde_json::from_slice(&bytes[pos + 4..]) {
                            break body;
                        }
                    }
                };
                http_requests.fetch_add(1, Ordering::SeqCst);
                seen.lock().unwrap().push(request.clone());
                let req_str = request.to_string();
                if req_str.contains("stage_edits") && req_str.contains("Ren'Py") {
                    saw_system.fetch_add(1, Ordering::SeqCst);
                }
                let last = request["messages"].as_array().unwrap().last().unwrap();
                let last = last.to_string();
                if last.contains("HANG") {
                    tokio::time::sleep(Duration::from_secs(60)).await;
                    return;
                }
                let mut delta = json!({ "role": "assistant", "content": "mock-ok" });
                let mut finish = "stop";
                if req_str.contains("USE_SHELL")
                    && (last.contains("USE_SHELL") || req_str.contains("STUBBORN"))
                {
                    delta = json!({
                        "role": "assistant",
                        "tool_calls": [{
                            "index": 0,
                            "id": format!("shell_{}", step.fetch_add(1, Ordering::SeqCst)),
                            "type": "function",
                            "function": { "name": "shell", "arguments":
                                json!({ "command": "echo hi", "description": "x" }).to_string() }
                        }]
                    });
                    finish = "tool_calls";
                }
                if request["model"] == "other" {
                    let names: Vec<_> = request["tools"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(|t| t["function"]["name"].as_str())
                        .collect();
                    assert!(names.contains(&"retr_stage_edits"), "{names:?}");
                    assert!(!names.contains(&"shell"), "{names:?}");
                    let call = match step.load(Ordering::SeqCst) {
                        1 => Some((
                            "retr_stage_edits",
                            json!({ "edits": [{ "entry_id": entry, "proposed_text": "Привет" }] }),
                        )),
                        n if n == 0 || last.contains("STEP") => {
                            Some(("retr_project_overview", json!({})))
                        }
                        _ => None,
                    };
                    if let Some((name, args)) = call {
                        let n = step.fetch_add(1, Ordering::SeqCst);
                        delta = json!({
                            "role": "assistant",
                            "tool_calls": [{
                                "index": 0,
                                "id": format!("call_{n}"),
                                "type": "function",
                                "function": { "name": name, "arguments": args.to_string() }
                            }]
                        });
                        finish = "tool_calls";
                    }
                }
                let chunk = |choice: Value| {
                    json!({
                        "id": "test",
                        "object": "chat.completion.chunk",
                        "created": 1,
                        "model": request["model"],
                        "choices": [choice],
                        "usage": {
                            "prompt_tokens": 1000,
                            "completion_tokens": 50,
                            "total_tokens": 1050,
                            "prompt_tokens_details": { "cached_tokens": 900 },
                            "completion_tokens_details": { "reasoning_tokens": 20 }
                        }
                    })
                };
                let data = chunk(json!({ "index": 0, "delta": delta, "finish_reason": null }));
                let end = chunk(json!({ "index": 0, "delta": {}, "finish_reason": finish }));
                let response = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\ndata: {data}\n\ndata: {end}\n\ndata: [DONE]\n\n"
                );
                let _ = stream.write_all(response.as_bytes()).await;
            });
        }
    });

    let (tx, _rx) = mpsc::channel(256);

    // 3. Отказ без генерации: несуществующая модель и неподдерживаемый уровень рассуждения.
    let bad_model_err = tokio::time::timeout(
        Duration::from_secs(25),
        ExternalHarnessRunner::run_single_prompt(
            &path,
            Arc::new(McpService::from_db_path(path.clone())),
            &profile,
            Some("retr-local/nonexistent"),
            Reasoning::Auto,
            1,
            Some(run),
            None,
            "Must fail before generation.",
            &tx,
            CancellationToken::new(),
        ),
    )
    .await
    .unwrap();
    assert!(bad_model_err.is_err(), "unknown model must fail");
    assert_eq!(
        http_requests.load(Ordering::SeqCst),
        0,
        "unknown model must NOT trigger generation"
    );

    let bad_effort_err = tokio::time::timeout(
        Duration::from_secs(25),
        ExternalHarnessRunner::run_single_prompt(
            &path,
            Arc::new(McpService::from_db_path(path.clone())),
            &profile,
            Some("retr-local/noreason"),
            Reasoning::High,
            1,
            Some(run),
            None,
            "Must fail before generation.",
            &tx,
            CancellationToken::new(),
        ),
    )
    .await
    .unwrap();
    assert!(bad_effort_err.is_err(), "unsupported effort must fail");
    assert_eq!(
        http_requests.load(Ordering::SeqCst),
        0,
        "unsupported effort must NOT trigger generation"
    );

    // 4. Модель без рассуждений + Reasoning::Auto должна успешно проходить.
    let auto_turn = tokio::time::timeout(
        Duration::from_secs(30),
        ExternalHarnessRunner::run_single_prompt(
            &path,
            Arc::new(McpService::from_db_path(path.clone())),
            &profile,
            Some("retr-local/noreason"),
            Reasoning::Auto,
            2,
            Some(run),
            None,
            "Say ok.",
            &tx,
            CancellationToken::new(),
        ),
    )
    .await
    .unwrap()
    .unwrap();
    assert_eq!(auto_turn.final_text.trim(), "mock-ok");
    assert_eq!(auto_turn.context_limit, Some(16384));
    assert_eq!(auto_turn.context_used, Some(1050));
    assert_eq!((auto_turn.tokens_in, auto_turn.tokens_out), (100, 50));
    assert_eq!(auto_turn.cache_read_tokens, 900);
    assert_eq!(
        http_requests.load(Ordering::SeqCst),
        1,
        "OpenCode не должен отдельно спрашивать у модели название сессии"
    );

    // 5. Основной цикл: явная модель retr-local/other + High, чтение/запись MCP, возобновление сессии.
    let mut sid = None;
    for _ in 0..2 {
        let turn = tokio::time::timeout(
            Duration::from_secs(35),
            ExternalHarnessRunner::run_single_prompt(
                &path,
                Arc::new(McpService::from_db_path(path.clone())),
                &profile,
                Some("retr-local/other"),
                Reasoning::High,
                1,
                Some(run),
                sid.as_deref(),
                "Check the translation.",
                &tx,
                CancellationToken::new(),
            ),
        )
        .await
        .unwrap()
        .unwrap();
        assert_eq!(turn.final_text.trim(), "mock-ok");
        if sid.is_some() {
            assert_eq!(turn.external_session_id, sid);
        }
        // Инструменты сервер вызывает только в первом ходе.
        if sid.is_none() {
            assert!(
                turn.timeline_blocks
                    .iter()
                    .any(|b| b["name"] == "stage_edits" && b["ok"] == true),
                "{:?}",
                turn.timeline_blocks
            );
        }
        sid = turn.external_session_id;
        assert!(sid.is_some());
        let row = db.get_entry(entry).unwrap();
        assert_eq!(row.pending_staged.len(), 1);
        assert_eq!(row.pending_staged[0].proposed_text, "Привет");
        assert_eq!(row.pending_staged[0].run_id, Some(run));
    }

    // 6. Удалённая сессия: переход на новую сессию с системными инструкциями.
    let deleted = sid.unwrap();
    delete_cli_session(&profile, &deleted).await;
    let before_sys = saw_system_prompt.load(Ordering::SeqCst);
    let fallback_turn = tokio::time::timeout(
        Duration::from_secs(35),
        ExternalHarnessRunner::run_single_prompt(
            &path,
            Arc::new(McpService::from_db_path(path.clone())),
            &profile,
            Some("retr-local/other"),
            Reasoning::High,
            1,
            Some(run),
            Some(&deleted),
            "Check again after lost session.",
            &tx,
            CancellationToken::new(),
        ),
    )
    .await
    .unwrap()
    .unwrap();
    assert_eq!(fallback_turn.final_text.trim(), "mock-ok");
    assert_ne!(
        fallback_turn.external_session_id.as_deref(),
        Some(deleted.as_str())
    );
    assert!(
        saw_system_prompt.load(Ordering::SeqCst) > before_sys,
        "a new session must re-send system instructions"
    );

    // 7. «Авто» после «Высокого» в той же сессии возвращает уровень по умолчанию.
    let chat = db
        .create_chat_session("t", "main", None, None, None, None, None, None)
        .unwrap()
        .id;
    let chat_turn = |text: &str, reasoning: Reasoning, inbox: Inbox, cancel: CancellationToken| {
        seen.lock().unwrap().clear();
        let (path, profile, tx) = (path.clone(), profile.clone(), tx.clone());
        let text = text.to_string();
        async move {
            tokio::time::timeout(
                Duration::from_secs(40),
                ExternalHarnessRunner::run_chat_turn(
                    &path,
                    None,
                    Arc::new(McpService::from_db_path(path.clone())),
                    profile,
                    Some("retr-local/other".into()),
                    Some(reasoning),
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
            .expect("OpenCode не ответил вовремя")
        }
    };
    let effort = || seen.lock().unwrap()[0]["reasoning_effort"].clone();
    let session = || {
        let cli = db.get_cli_session(chat, &profile.id).unwrap();
        cli.unwrap().external_session_id
    };
    let none = CancellationToken::new();
    chat_turn("one", Reasoning::High, Inbox::default(), none.clone())
        .await
        .unwrap();
    assert_eq!(effort(), "high");
    let first = session();
    chat_turn("two", Reasoning::Auto, Inbox::default(), none.clone())
        .await
        .unwrap();
    assert_ne!(effort(), "high");
    assert_eq!(session(), first);

    // 8. Сообщение, отправленное во время шага, попадает в следующий же запрос к модели.
    let inbox = Inbox::open(Delivery::for_harness(&profile));
    inbox.push(QueuedMessage {
        id: "a".into(),
        text: "LATER".into(),
        attachments: Vec::new(),
    });
    let answer = chat_turn("STEP", Reasoning::Auto, inbox, none.clone())
        .await
        .unwrap();
    assert_eq!(answer, "mock-ok");
    {
        let requests = seen.lock().unwrap();
        assert_eq!(requests.len(), 2, "ход не должен начинаться заново");
        assert!(!requests[0].to_string().contains("LATER"));
        assert!(requests[1]["messages"].to_string().contains("LATER"));
    }
    let roles: Vec<_> = db.list_chat_messages(chat).unwrap();
    let roles: Vec<_> = roles.iter().map(|m| m.role.as_str()).collect();
    assert_eq!(roles[4..], ["user", "assistant", "user", "assistant"]);

    // 9. Остановка посреди ответа: та же сессия продолжается со следующего сообщения.
    let cancel = CancellationToken::new();
    let stop = async {
        while seen.lock().unwrap().is_empty() {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        cancel.cancel();
    };
    let hang = chat_turn("HANG", Reasoning::Auto, Inbox::default(), cancel.clone());
    let (stopped, ()) = tokio::join!(hang, stop);
    assert!(matches!(stopped, Err(AgentError::Cancelled)), "{stopped:?}");
    chat_turn("after", Reasoning::Auto, Inbox::default(), none.clone())
        .await
        .unwrap();
    assert_eq!(session(), first);
    assert!(seen.lock().unwrap()[0].to_string().contains("LATER"));

    // 10. Служебный запрос не оставляет после себя сессии.
    let sessions = || async {
        let mut cmd = build_profile_cli_command(
            &resolve_harness_binary(&profile).unwrap(),
            &profile,
            &["api".into(), "session.list".into()],
        );
        let out = cmd.output().await.unwrap();
        String::from_utf8_lossy(&out.stdout)
            .matches("\"ses_")
            .count()
    };
    let before = sessions().await;
    assert!(before > 0);
    let title = ExternalHarnessRunner::run_bare_prompt(
        &path,
        Arc::new(McpService::from_db_path(path.clone())),
        &profile,
        Some("retr-local/noreason"),
        Reasoning::Auto,
        chat,
        "Придумай название.",
        "…",
        none,
    )
    .await
    .unwrap();
    assert_eq!(title, "mock-ok");
    assert_eq!(sessions().await, before);

    // 11. Без выбранной модели встроенные инструменты видны, но каждый вызов отклоняется,
    // и модель продолжает тот же ход.
    for stubborn in [false, true] {
        let ask = if stubborn {
            "USE_SHELL STUBBORN"
        } else {
            "USE_SHELL"
        };
        let turn = tokio::time::timeout(
            Duration::from_secs(30),
            ExternalHarnessRunner::run_single_prompt(
                &path,
                Arc::new(McpService::from_db_path(path.clone())),
                &profile,
                None,
                Reasoning::Auto,
                3,
                Some(run),
                None,
                ask,
                &tx,
                CancellationToken::new(),
            ),
        )
        .await
        .expect("отказ не должен останавливать ход")
        .unwrap();
        let step = turn.timeline_blocks.iter().find(|b| b["type"] == "tool");
        let step = step.expect("нет шага с отказом");
        assert_eq!(step["ok"], false);
        assert_eq!(step["info"], json!({ "denied": true, "text": "echo hi" }));
        assert_eq!(turn.final_text.contains("Ход прерван"), stubborn);
        assert_eq!(turn.final_text.contains("mock-ok"), !stubborn);
    }

    server.abort();
    drop(db);
    let _ = fs::remove_dir_all(dir);
}
