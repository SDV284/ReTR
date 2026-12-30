//! Optional real CLI smoke test. Uses a temporary isolated OpenCode profile and a loopback mock provider.
//! No personal accounts, no cloud keys, no external network calls.
use retr_agent::harness::{
    check_harness_auth, delete_cli_session, harness_profile_dir, list_harness_models,
    set_harness_profiles_base_dir, ExternalHarnessRunner, HarnessAuthStatus, HarnessKind,
    HarnessProfile,
};
use retr_mcp::McpService;
use retr_project::{EntryFilter, ProjectDb};
use rpy_ai::Reasoning;
use serde_json::{json, Value};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::{fs, sync::Arc, time::Duration};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
    sync::mpsc,
};
use tokio_util::sync::CancellationToken;

#[tokio::test]
#[ignore = "requires OpenCode 2 on PATH, no provider credentials needed"]
async fn opencode_acp_local_model_and_mcp() {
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

    let server = tokio::spawn(async move {
        let mut step = 0;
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
            http_requests_s.fetch_add(1, Ordering::SeqCst);
            let req_str = request.to_string();
            if req_str.contains("stage_edits") && req_str.contains("Ren'Py") {
                saw_system_s.fetch_add(1, Ordering::SeqCst);
            }
            let is_main_turn = request["tools"].is_array();
            if is_main_turn {
                assert_ne!(
                    request["model"], "demo",
                    "default model `demo` must never be invoked for main generation when explicit model was requested"
                );
            }
            let mut delta = json!({ "role": "assistant", "content": "mock-ok" });
            let mut finish = "stop";
            if request["model"] == "other" && is_main_turn {
                let tools = request["tools"].as_array().unwrap();
                let names: Vec<_> = tools
                    .iter()
                    .filter_map(|t| t["function"]["name"].as_str())
                    .collect();
                assert!(names.contains(&"retr_stage_edits"), "{names:?}");
                if step < 2 {
                    let (name, args) = if step == 0 {
                        ("retr_project_overview", json!({}))
                    } else {
                        (
                            "retr_stage_edits",
                            json!({ "edits": [{ "entry_id": entry, "proposed_text": "Привет" }] }),
                        )
                    };
                    delta = json!({
                        "role": "assistant",
                        "tool_calls": [{
                            "index": 0,
                            "id": format!("call_{step}"),
                            "type": "function",
                            "function": { "name": name, "arguments": args.to_string() }
                        }]
                    });
                    finish = "tool_calls";
                }
                step += 1;
            }
            let data = json!({
                "id": "test",
                "object": "chat.completion.chunk",
                "created": 1,
                "model": request["model"],
                "choices": [{ "index": 0, "delta": delta, "finish_reason": null }]
            });
            let end = json!({
                "id": "test",
                "object": "chat.completion.chunk",
                "created": 1,
                "model": request["model"],
                "choices": [{ "index": 0, "delta": {}, "finish_reason": finish }]
            });
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\ndata: {data}\n\ndata: {end}\n\ndata: [DONE]\n\n"
            );
            let _ = stream.write_all(response.as_bytes()).await;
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
    assert!(auto_turn.context_limit.is_none());

    // 5. Основной цикл: явная модель retr-local/other + High, чтение/запись MCP, возобновление session/load без повтора истории.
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

    // 6. Неудачный session/load: переход на новую сессию с системными инструкциями.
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
        "fallback to session/new must re-send system instructions"
    );

    server.abort();
    drop(db);
    let _ = fs::remove_dir_all(dir);
}
