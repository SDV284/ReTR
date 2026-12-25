use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use retr_mcp::http_server::{dispatch_for_turn, dispatch_jsonrpc_with_run};
use retr_mcp::{tool_definitions, CallCtx, McpService, TurnScope};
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

/// Файл на 160 реплик и Библия с длинными правилами: на таких ответах программы сдавались.
fn setup_long(name: &str) -> (PathBuf, McpService, i64) {
    let dir = temp_dir(name);
    let tl_dir = dir.join("game/tl/russian");
    std::fs::create_dir_all(&tl_dir).unwrap();
    let text: String = (0..160)
        .map(|i| {
            format!("translate russian mod_{i:08x}:\n\n    # n \"Line number {i} of the scene.\"\n    n \"\"\n\n")
        })
        .collect();
    std::fs::write(tl_dir.join("mod.rpy"), text).unwrap();
    let mut db = ProjectDb::open_in_memory().unwrap();
    db.import_tl_dir(&tl_dir, None).unwrap();
    let file_id = db.list_files().unwrap()[0].id;
    let svc = McpService::from_shared(Arc::new(Mutex::new(db)));
    svc.call_tool(
        "s",
        None,
        "update_bible_rules",
        json!({ "rules_md": "Правило. ".repeat(300) }),
    )
    .unwrap();
    svc.call_tool(
        "s",
        None,
        "upsert_character",
        json!({ "tag": "n", "original_name": "Natsuki", "translated_name": "Нацуки" }),
    )
    .unwrap();
    (dir, svc, file_id)
}

#[test]
fn long_reads_fit_the_limit_and_continue_from_next_offset() {
    let (dir, svc, file_id) = setup_long("paging");
    let ctx = CallCtx {
        session_key: "agy",
        run_id: Some(1),
        max_bytes: 9_000,
    };
    let (mut offset, mut seen, mut cards) = (0, Vec::new(), 0);
    loop {
        let out = svc
            .call_tool_in(
                &ctx,
                "read_scene",
                json!({ "file_id": file_id, "offset": offset, "limit": 200 }),
            )
            .unwrap();
        assert!(out.to_string().len() <= 9_500, "{}", out.to_string().len());
        assert_eq!(out["total"], 160);
        cards += out["characters"].as_array().map_or(0, Vec::len);
        for e in out["entries"].as_array().unwrap() {
            // Пустой перевод и прочие пустые поля не передаются.
            assert!(e.get("current").is_none() && e.get("qa_issues").is_none());
            seen.push(e["entry_id"].as_i64().unwrap());
        }
        match out["next_offset"].as_u64() {
            Some(n) => offset = n,
            None => break,
        }
    }
    seen.dedup();
    assert_eq!(seen.len(), 160);
    assert_eq!(cards, 1, "карточка персонажа приходит один раз за ход");

    // Реплики, которых модель не увидела, прочитанными не считаются: их правка не устареет.
    let bible = svc
        .call_tool_in(&ctx, "get_bible", json!({ "section": "all" }))
        .unwrap();
    assert!(bible["style_rules_md"].as_str().unwrap().len() > 4_000);
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn every_call_leaves_details_for_the_chat() {
    let (dir, svc, file_id) = setup_long("details");
    let scope = TurnScope::new(None);
    let call = |name: &str, args: Value| {
        dispatch_for_turn(
            &svc,
            "s",
            &scope,
            &json!({ "id": 1, "method": "tools/call", "params": { "name": name, "arguments": args } }),
        )
    };
    let first = json!({ "file_id": file_id, "offset": 0, "limit": 5 });
    let second = json!({ "file_id": file_id, "offset": 5, "limit": 5 });
    call("read_scene", first.clone());
    let read: Value = serde_json::from_str(
        call("read_scene", second.clone())["result"]["content"][0]["text"]
            .as_str()
            .unwrap(),
    )
    .unwrap();
    // Одновременные чтения различаем по аргументам, а не по порядку.
    let rec = scope.log.take("read_scene", &second).unwrap();
    assert_eq!(rec.info["file"], "mod.rpy");
    assert_eq!(
        (&rec.info["from"], &rec.info["to"]),
        (&json!(6), &json!(10))
    );
    assert_eq!(rec.info["total"], 160);
    assert_eq!(
        scope.log.take("read_scene", &first).unwrap().info["from"],
        1
    );

    let id = read["entries"][0]["entry_id"].as_i64().unwrap();
    let edits = json!({ "edits": [{ "entry_id": id, "proposed_text": "Строка." }] });
    call("stage_edits", edits.clone());
    let staged = scope.log.take("stage_edits", &edits).unwrap().info;
    assert_eq!(staged["count"], 1);
    assert_eq!(staged["file"], "mod.rpy");
    assert_eq!(staged["rows"][0]["n"], 6);
    assert_eq!(staged["rows"][0]["original"], "Line number 5 of the scene.");
    assert_eq!(staged["rows"][0]["text"], "Строка.");

    call("read_scene", json!({}));
    let failed = scope.log.take_except(&[]).remove(0);
    assert!(!failed.ok);
    assert!(failed.info["reason"].as_str().unwrap().contains("file_id"));
    std::fs::remove_dir_all(&dir).ok();
}
