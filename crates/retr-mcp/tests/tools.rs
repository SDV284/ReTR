use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use retr_mcp::http_server::dispatch_jsonrpc_with_run;
use retr_mcp::{tool_definitions, McpService};
use retr_project::{BibleWritePolicy, ProjectDb};
use serde_json::{json, Value};

fn temp_dir(name: &str) -> PathBuf {
    let ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir =
        std::env::temp_dir().join(format!("retr-mcp-test-{name}-{}-{ts}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn setup_mcp(name: &str) -> (PathBuf, Arc<Mutex<ProjectDb>>, McpService) {
    let dir = temp_dir(name);
    let tl_dir = dir.join("secret_game_dir/game/tl/russian");
    std::fs::create_dir_all(&tl_dir).unwrap();
    std::fs::write(
        tl_dir.join("chapter1.rpy"),
        r#"# chapter1.rpy:10
translate russian ch1_11111111:

    # s "Hello, [player]! Welcome to the Club."
    s ""

# chapter1.rpy:15
translate russian ch1_22222222:

    # "The hallway is quiet."
    ""

translate russian strings:

    # chapter1.rpy:30
    old "OK"
    new "OK"
"#,
    )
    .unwrap();

    let mut db = ProjectDb::open_in_memory().unwrap();
    db.import_tl_dir(&tl_dir, None).unwrap();
    let shared = Arc::new(Mutex::new(db));
    let svc = McpService::from_shared(shared.clone());
    (dir, shared, svc)
}

#[test]
fn mcp_exposes_16_tools_and_never_leaks_absolute_paths() {
    let (dir, _db, svc) = setup_mcp("no-leak");
    assert_eq!(tool_definitions().len(), 16);

    let ov = svc
        .call_tool("s1", None, "project_overview", json!({}))
        .unwrap();
    let scenes = svc.call_tool("s1", None, "list_scenes", json!({})).unwrap();
    assert!(ov["overview"].get("progress").is_none());
    assert!(scenes["scenes"][0].get("progress").is_none());
    let file_id = scenes["scenes"][0]["file_id"].as_i64().unwrap();
    let read = svc
        .call_tool("s1", None, "read_scene", json!({ "file_id": file_id }))
        .unwrap();

    for payload in [&ov, &scenes, &read] {
        let s = payload.to_string();
        assert!(
            !s.contains("secret_game_dir"),
            "абсолютный путь игры утёк в MCP-ответ: {s}"
        );
    }
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn read_scene_tracks_base_rev_and_detects_stale_conflict_on_stage_edits() {
    let (dir, db_arc, svc) = setup_mcp("stale-rev");
    let scenes = svc.call_tool("s1", None, "list_scenes", json!({})).unwrap();
    let file_id = scenes["scenes"][0]["file_id"].as_i64().unwrap();

    // Агент читает сцену -> McpService запоминает last_read_rev = 1 для сессии "s1".
    let read = svc
        .call_tool("s1", None, "read_scene", json!({ "file_id": file_id }))
        .unwrap();
    let entry_id = read["entries"][0]["entry_id"].as_i64().unwrap();

    // Пока агент думал, пользователь отредактировал ту же строку (rev -> 2).
    {
        let mut db = db_arc.lock().unwrap();
        db.update_entry_text(entry_id, "Привет, [player]! Добро пожаловать.", None)
            .unwrap();
    }

    // Агент вызывает stage_edits БЕЗ явного expected_rev -> McpService подставляет запомненный rev=1 -> stale!
    let staged = svc
        .call_tool(
            "s1",
            None,
            "stage_edits",
            json!({
                "edits": [{
                    "entry_id": entry_id,
                    "proposed_text": "Здравствуй, [player]! Добро пожаловать в Клуб.",
                    "reason": "initial"
                }]
            }),
        )
        .unwrap();
    assert_eq!(staged["stale_count"], 1);
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn mcp_bible_search_qa_and_error_guardrail_work_end_to_end() {
    let (dir, db_arc, svc) = setup_mcp("e2e");
    let scenes = svc.call_tool("s1", None, "list_scenes", json!({})).unwrap();
    let file_id = scenes["scenes"][0]["file_id"].as_i64().unwrap();
    let read = svc
        .call_tool("s1", None, "read_scene", json!({ "file_id": file_id }))
        .unwrap();
    let e0 = read["entries"][0]["entry_id"].as_i64().unwrap();
    let e2 = read["entries"][2]["entry_id"].as_i64().unwrap();

    // Обновление Библии через MCP.
    svc.call_tool(
        "s1",
        None,
        "update_bible_rules",
        json!({ "rules_md": "Используйте букву ё." }),
    )
    .unwrap();
    svc.call_tool(
        "s1",
        None,
        "upsert_character",
        json!({
            "tag": "s",
            "original_name": "Sayori",
            "translated_name": "Сайори",
            "gender": "f"
        }),
    )
    .unwrap();
    svc.call_tool(
        "s1",
        None,
        "upsert_glossary_term",
        json!({
            "source_term": "Club",
            "target_term": "клуб",
            "forbidden": ["кружок"]
        }),
    )
    .unwrap();

    let bible = svc
        .call_tool("s1", None, "get_bible", json!({ "section": "all" }))
        .unwrap();
    assert_eq!(bible["style_rules_md"], "Используйте букву ё.");
    assert_eq!(bible["characters"].as_array().unwrap().len(), 1);
    assert_eq!(bible["glossary"].as_array().unwrap().len(), 1);

    // Поиск FTS5 и regex.
    let fts = svc
        .call_tool(
            "s1",
            None,
            "search_entries",
            json!({ "query": "hallway", "field": "original", "regex": false }),
        )
        .unwrap();
    assert_eq!(fts["matches"].as_array().unwrap().len(), 1);

    let re = svc
        .call_tool(
            "s1",
            None,
            "search_entries",
            json!({ "query": "\\[player\\]", "field": "original", "regex": true }),
        )
        .unwrap();
    assert_eq!(re["matches"].as_array().unwrap().len(), 1);

    // Критическая Error на e0 (нет [player]) -> resolve_qa_issue агентом принудительно даёт needs_human_review.
    {
        let mut db = db_arc.lock().unwrap();
        db.update_entry_text(e0, "Привет без переменной!", None)
            .unwrap();
    }
    let err_res = svc
        .call_tool(
            "s1",
            None,
            "resolve_qa_issue",
            json!({
                "entry_id": e0,
                "qa_code": "QA_VAR_MISMATCH",
                "action": "ignore",
                "reason": "trying to bypass"
            }),
        )
        .unwrap();
    assert_eq!(err_res["action"], "needs_human_review");

    // Warning (QA_UNTRANSLATED на "OK") -> агент может добавить проектное правило подавления.
    let rule = svc
        .call_tool(
            "s1",
            None,
            "upsert_qa_rule",
            json!({
                "qa_code": "QA_UNTRANSLATED",
                "scope": "project",
                "pattern_type": "exact_orig",
                "pattern_value": "OK",
                "reason": "Интернациональное междометие"
            }),
        )
        .unwrap();
    assert!(rule["checkpoint_id"].as_i64().is_some());

    // run_qa через JSON-RPC диспетчер подтверждает, что e0 всё ещё в Error, а e2 чист.
    let rpc = dispatch_jsonrpc_with_run(
        &svc,
        "s1",
        None,
        &json!({
            "jsonrpc": "2.0",
            "id": 99,
            "method": "tools/call",
            "params": { "name": "run_qa", "arguments": { "file_id": file_id } }
        }),
    );
    assert_eq!(rpc["result"]["isError"], false);
    let qa_payload: Value =
        serde_json::from_str(rpc["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    let issue_entry_ids: Vec<i64> = qa_payload["issues"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|x| x["entry_id"].as_i64())
        .collect();
    assert!(issue_entry_ids.contains(&e0));
    assert!(!issue_entry_ids.contains(&e2));

    // В режиме BibleWritePolicy::ReadOnly мутация Библии через MCP отклоняется.
    {
        let db = db_arc.lock().unwrap();
        db.set_bible_write_policy(BibleWritePolicy::ReadOnly)
            .unwrap();
    }
    assert!(svc
        .call_tool(
            "s1",
            None,
            "update_bible_rules",
            json!({ "rules_md": "overwrite" })
        )
        .is_err());

    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn cancel_subagent_enforces_subagent_kind_and_invokes_callback() {
    let (dir, db_arc, base_svc) = setup_mcp("cancel-subagent");
    let (main_id, sub_id) = {
        let db = db_arc.lock().unwrap();
        let main = db
            .create_chat_session(
                "Основной чат",
                "main",
                None,
                None,
                None,
                Some("builtin_api"),
                None,
                Some(""),
            )
            .unwrap();
        let sub = db
            .create_chat_session(
                "Вычитка главы 1",
                "subagent",
                Some(main.id),
                None,
                None,
                Some("builtin_api"),
                None,
                Some(""),
            )
            .unwrap();
        (main.id, sub.id)
    };

    let cancelled_ids = Arc::new(Mutex::new(Vec::<i64>::new()));
    let cancelled_clone = cancelled_ids.clone();
    let svc = base_svc.with_subagent_cancel(Arc::new(move |sid| {
        cancelled_clone.lock().unwrap().push(sid);
        Ok(json!({
            "ok": true,
            "session_id": sid,
            "was_running": true,
            "status": "cancelled"
        }))
    }));

    // Попытка отменить main-сессию через cancel_subagent строго отклоняется.
    let err = svc.call_tool(
        "s1",
        None,
        "cancel_subagent",
        json!({ "session_id": main_id }),
    );
    assert!(
        err.is_err(),
        "main session must not be cancellable via cancel_subagent"
    );
    assert!(cancelled_ids.lock().unwrap().is_empty());

    // Субагент успешно отменяется.
    let ok = svc
        .call_tool(
            "s1",
            None,
            "cancel_subagent",
            json!({ "session_id": sub_id }),
        )
        .unwrap();
    assert_eq!(ok["ok"], true);
    assert_eq!(ok["status"], "cancelled");
    assert_eq!(*cancelled_ids.lock().unwrap(), vec![sub_id]);

    std::fs::remove_dir_all(&dir).ok();
}
