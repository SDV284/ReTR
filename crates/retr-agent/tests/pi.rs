//! Optional real CLI smoke test. Uses a temporary isolated pi profile and a loopback mock provider.
//! No personal accounts, no cloud keys, no external network calls.
use retr_agent::harness::{
    check_harness_auth, delete_cli_session, harness_profile_dir, list_harness_models,
    read_saved_harness_models, set_harness_profiles_base_dir, ExternalHarnessRunner,
    HarnessAuthStatus, HarnessKind, HarnessProfile,
};
use retr_agent::inbox::{Inbox, QueuedMessage};
use retr_mcp::McpService;
use retr_project::{EntryFilter, ProjectDb};
use rpy_ai::Reasoning;
use serde_json::{json, Value};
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

/// OpenAI-совместимый сервер: на вопрос пользователя вызывает два инструмента ReTR, затем отвечает текстом.
async fn serve(listener: TcpListener, entry: i64, seen: Arc<Mutex<Vec<Value>>>) {
    loop {
        let (mut stream, _) = listener.accept().await.unwrap();
        let mut bytes = Vec::new();
        let request: Value = loop {
            let mut buf = [0; 8192];
            let n = stream.read(&mut buf).await.unwrap();
            assert!(n > 0);
            bytes.extend_from_slice(&buf[..n]);
            if let Some(pos) = bytes.windows(4).position(|s| s == b"\r\n\r\n") {
                if let Ok(body) = serde_json::from_slice(&bytes[pos + 4..]) {
                    break body;
                }
            }
        };
        let after_user = request["messages"]
            .as_array()
            .unwrap()
            .iter()
            .rev()
            .take_while(|m| m["role"] != "user")
            .filter(|m| m["role"] == "tool")
            .count();
        let call = match after_user {
            0 => Some(("mcp__retr__project_overview", json!({}))),
            1 => Some((
                "mcp__retr__stage_edits",
                json!({ "edits": [{ "entry_id": entry, "proposed_text": "Привет" }] }),
            )),
            _ => None,
        };
        let (delta, finish) = match call {
            Some((name, args)) => (
                json!({ "role": "assistant", "tool_calls": [{
                    "index": 0,
                    "id": format!("call_{after_user}"),
                    "type": "function",
                    "function": { "name": name, "arguments": args.to_string() }
                }]}),
                "tool_calls",
            ),
            None => (json!({ "role": "assistant", "content": "mock-ok" }), "stop"),
        };
        let chunk = |delta: Value, finish: Value| {
            json!({
                "id": "test", "object": "chat.completion.chunk", "created": 1,
                "model": request["model"],
                "choices": [{ "index": 0, "delta": delta, "finish_reason": finish }]
            })
        };
        let response = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\ndata: {}\n\ndata: {}\n\ndata: [DONE]\n\n",
            chunk(delta, Value::Null),
            chunk(json!({}), json!(finish))
        );
        seen.lock().unwrap().push(request);
        let _ = stream.write_all(response.as_bytes()).await;
    }
}

#[tokio::test]
#[ignore = "requires pi on PATH, no provider credentials needed"]
async fn pi_local_model_and_mcp() {
    std::env::set_var("PI_OFFLINE", "1");
    // Ключ из окружения пользователя не должен превращаться в «подключённый аккаунт» профиля ReTR.
    std::env::set_var("ANTHROPIC_API_KEY", "must-not-leak");

    let dir = std::env::temp_dir().join(format!("retr-pi-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    set_harness_profiles_base_dir(dir.join("profiles"));
    let profile = HarnessProfile::from_kind(HarnessKind::Pi, "pi-test", "Test");
    let profile_dir = harness_profile_dir(&profile.id);
    fs::create_dir_all(&profile_dir).unwrap();

    // 1. Пустой профиль: не авторизован и без моделей.
    let auth = check_harness_auth(&profile).await;
    let models = list_harness_models(&profile).await.unwrap();
    assert_eq!(auth.status, HarnessAuthStatus::Unauthenticated, "{auth:?}");
    assert!(models.is_empty(), "{models:?}");

    // 2. Локальный провайдер.
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/v1", listener.local_addr().unwrap());
    fs::write(
        profile_dir.join("models.json"),
        json!({ "providers": { "retr-local": {
            "baseUrl": url,
            "api": "openai-completions",
            "apiKey": "dummy",
            "models": [
                { "id": "demo", "name": "Demo", "reasoning": true, "contextWindow": 65536, "maxTokens": 2048 },
                { "id": "vendor/other", "contextWindow": 32768, "maxTokens": 2048 }
            ]
        }}})
        .to_string(),
    )
    .unwrap();
    let auth = check_harness_auth(&profile).await;
    let models = list_harness_models(&profile).await.unwrap();
    assert_eq!(auth.status, HarnessAuthStatus::Authenticated);
    let ids: Vec<_> = models.iter().map(|m| m.id.as_str()).collect();
    assert_eq!(ids, ["retr-local/demo", "retr-local/vendor/other"]);
    assert_eq!(models[0].display_name.as_deref(), Some("retr-local/Demo"));
    assert_eq!(models[0].context_limit, Some(65_536));
    // Модель не называла «xhigh» и «max»: pi молча заменил бы их на «high».
    let levels: Vec<_> = models[0].reasoning_levels.iter().map(|r| r.value).collect();
    assert!(levels.contains(&Reasoning::High) && !levels.contains(&Reasoning::Max));
    assert_eq!(models[1].supports_reasoning, Some(false));
    assert_eq!(read_saved_harness_models(&profile.id), Some(models));

    // 3. Проект Ren'Py с одной строкой.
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

    // 4. Ходы: обычный, продолжение, запрос с «@» в начале, запрос длиннее командной строки Windows.
    let long = format!(
        "Проверь перевод. {} КОНЕЦ",
        "Длинный контекст. ".repeat(3000)
    );
    let mut sid: Option<String> = None;
    for (model, reasoning, prompt) in [
        ("retr-local/demo", Reasoning::High, "Проверь перевод."),
        ("retr-local/demo", Reasoning::Auto, "- Продолжай."),
        (
            "retr-local/vendor/other",
            Reasoning::Auto,
            "@ева говорит «Hi»",
        ),
        ("retr-local/demo", Reasoning::Auto, long.as_str()),
    ] {
        seen.lock().unwrap().clear();
        let turn = tokio::time::timeout(
            Duration::from_secs(40),
            ExternalHarnessRunner::run_single_prompt(
                &path,
                Arc::new(McpService::from_db_path(path.clone())),
                &profile,
                Some(model),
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
        .expect("pi не ответил вовремя");
        let head: String = prompt.chars().take(20).collect();
        let turn = turn.unwrap_or_else(|e| panic!("ход «{head}»: {e}"));
        assert_eq!(turn.final_text.trim(), "mock-ok");
        assert_eq!(turn.timeline_blocks[1]["name"], "stage_edits");
        assert_eq!(turn.timeline_blocks[1]["ok"], true);
        if sid.is_some() {
            assert_eq!(turn.external_session_id, sid, "чат должен продолжиться");
        }
        sid = turn.external_session_id;
        assert!(sid.is_some());

        let requests = seen.lock().unwrap();
        let first = &requests[0];
        assert_eq!(
            first["model"].as_str(),
            model.strip_prefix("retr-local/"),
            "выбранная модель"
        );
        let user = first["messages"]
            .as_array()
            .unwrap()
            .iter()
            .rev()
            .find(|m| m["role"] == "user")
            .unwrap()["content"]
            .to_string();
        let expected = serde_json::to_string(prompt).unwrap();
        assert!(
            user.contains(expected.trim_matches('"')),
            "запрос искажён: {}",
            user.chars().take(200).collect::<String>()
        );
        // Только инструменты ReTR: ни чтения файлов, ни командной строки.
        let names: Vec<_> = first["tools"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|t| t["function"]["name"].as_str())
            .collect();
        assert!(names.contains(&"mcp__retr__stage_edits"), "{names:?}");
        assert!(
            names.iter().all(|n| n.starts_with("mcp__retr__")),
            "{names:?}"
        );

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
            Some("retr-local/demo"),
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
    seen.lock().unwrap().clear();
    let chat = db
        .create_chat_session("t", "main", None, None, None, None, None, None)
        .unwrap()
        .id;
    let inbox = Inbox::open();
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
            Some("retr-local/demo".into()),
            None,
            None,
            chat,
            "ЗАДАНИЕ".into(),
            Vec::new(),
            None,
            inbox,
            tx.clone(),
            CancellationToken::new(),
        ),
    )
    .await
    .expect("pi не ответил вовремя")
    .unwrap();
    assert_eq!(answer.trim(), "mock-ok");
    {
        let requests = seen.lock().unwrap();
        assert!(!requests[0].to_string().contains("LATER"));
        assert!(requests[1].to_string().contains("LATER"));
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
