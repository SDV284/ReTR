//! Интеграционные тесты IPC-команд ReTR через mock-рантайм Tauri.

use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use retr_app_lib::commands;
use retr_app_lib::AppState;
use serde::de::DeserializeOwned;
use serde_json::{json, Value};
use tauri::ipc::{CallbackFn, InvokeBody};
use tauri::test::{
    get_ipc_response, mock_builder, mock_context, noop_assets, MockRuntime, INVOKE_KEY,
};
use tauri::webview::InvokeRequest;
use tauri::Manager;

type MockApp = tauri::App<MockRuntime>;
type MockWebview = tauri::WebviewWindow<MockRuntime>;

#[cfg(any(windows, target_os = "android"))]
const LOCAL_URL: &str = "http://tauri.localhost";
#[cfg(not(any(windows, target_os = "android")))]
const LOCAL_URL: &str = "tauri://localhost";

fn build_app_with_state(state: AppState) -> (MockApp, MockWebview) {
    let app = mock_builder()
        .manage(state)
        .invoke_handler(tauri::generate_handler![
            commands::app::app_about,
            commands::app::app_exit,
            commands::app::app_set_unsaved_state,
            commands::app::app_set_window_icon,
            commands::settings::settings_get,
            commands::settings::settings_set,
            commands::retr::retr_list_recent_projects,
            commands::retr::retr_language_progress,
            commands::retr::retr_set_source_lang,
            commands::retr::retr_remove_recent_project,
            commands::retr::retr_detect_languages,
            commands::retr::retr_open_project,
            commands::retr::retr_prepare_project,
            commands::retr::retr_project_state,
            commands::retr::retr_list_scenes,
            commands::retr::retr_speaker_counts,
            commands::retr::retr_query_entries,
            commands::retr::retr_search_entries,
            commands::retr::retr_update_entry,
            commands::retr::retr_set_bookmarked,
            commands::retr::retr_set_review_status,
            commands::retr::retr_approve_entries,
            commands::retr::retr_stage_edits,
            commands::retr::retr_accept_single,
            commands::retr::retr_accept_scope,
            commands::retr::retr_reject_scope,
            commands::retr::retr_list_checkpoints,
            commands::retr::retr_rollback_checkpoint,
            commands::retr::retr_get_bible,
            commands::retr::retr_update_style_rules,
            commands::retr::retr_set_bible_write_policy,
            commands::retr::retr_upsert_character,
            commands::retr::retr_delete_character,
            commands::retr::retr_upsert_glossary_term,
            commands::retr::retr_delete_glossary_term,
            commands::retr::retr_save_bible_batch,
            commands::retr::retr_recompute_qa,
            commands::retr::retr_export_tl,
            commands::retr::retr_find_tm_exact,
            commands::retr::retr_open_in_explorer,
            commands::agent::retr_endpoints_list,
            commands::agent::retr_endpoint_upsert,
            commands::agent::retr_endpoint_delete,
            commands::agent::retr_endpoint_set_active,
            commands::agent::retr_endpoint_key_set,
            commands::agent::retr_endpoint_key_delete,
            commands::agent::retr_endpoint_list_models,
            commands::agent::retr_endpoint_probe_models,
            commands::agent::retr_endpoint_list_models_info,
            commands::agent::retr_endpoint_probe_models_info,
            commands::agent::retr_harnesses_detect,
            commands::agent::retr_harness_upsert,
            commands::agent::retr_harness_delete,
            commands::agent::retr_harness_set_active,
            commands::agent::retr_harness_list_models,
            commands::agent::retr_harness_saved_models,
            commands::agent::retr_harness_quotas,
            commands::agent::retr_harness_auth_check,
            commands::agent::retr_harness_auth_login,
            commands::agent::retr_harness_auth_submit_input,
            commands::agent::retr_harness_auth_cancel,
            commands::agent::retr_harness_auth_logout,
            commands::agent::retr_resolve_qa_issue,
            commands::agent::retr_clear_qa_resolution,
            commands::agent::retr_list_qa_rules,
            commands::agent::retr_upsert_qa_rule,
            commands::agent::retr_delete_qa_rule,
            commands::agent::retr_list_sessions,
            commands::agent::retr_create_session,
            commands::agent::retr_rename_session,
            commands::agent::retr_finish_session,
            commands::agent::retr_delete_session,
            commands::agent::retr_list_messages,
            commands::agent::retr_preview_message_rewind,
            commands::agent::retr_delete_chat_message,
            commands::agent::retr_edit_chat_message,
            commands::agent::retr_agent_send,
            commands::agent::retr_agent_retry,
            commands::agent::retr_agent_compact_session,
            commands::agent::retr_agent_queue,
            commands::agent::retr_agent_unqueue,
            commands::agent::retr_agent_cancel,
            commands::agent::retr_agent_build_bible,
            commands::agent::retr_agent_inline_edit,
            commands::agent::retr_batch_list,
            commands::agent::retr_batch_start,
            commands::agent::retr_batch_pause,
            commands::agent::retr_batch_resume,
            commands::agent::retr_batch_cancel,
        ])
        .build(mock_context(noop_assets()))
        .expect("failed to build mock app");
    let webview = tauri::WebviewWindowBuilder::new(&app, "main", Default::default())
        .build()
        .expect("failed to build webview");
    (app, webview)
}

fn build_app(config_dir: Option<PathBuf>) -> (MockApp, MockWebview) {
    build_app_with_state(AppState::new(config_dir))
}

fn build_app_memory_keys(config_dir: Option<PathBuf>) -> (MockApp, MockWebview) {
    build_app_with_state(AppState::with_key_store(
        config_dir,
        Box::new(retr_app_lib::keystore::MemoryKeyStore::new()),
    ))
}

fn invoke_cmd<T: DeserializeOwned>(
    webview: &MockWebview,
    cmd: &str,
    args: Value,
) -> Result<T, Value> {
    let map = match args {
        Value::Object(map) => map,
        Value::Null => serde_json::Map::new(),
        other => panic!("args must be object or null, got {other}"),
    };
    let req = InvokeRequest {
        cmd: cmd.to_string(),
        callback: CallbackFn(0),
        error: CallbackFn(1),
        url: LOCAL_URL.parse().unwrap(),
        body: InvokeBody::Json(Value::Object(map)),
        headers: Default::default(),
        invoke_key: INVOKE_KEY.to_string(),
    };
    match get_ipc_response(webview, req) {
        Ok(body) => Ok(body.deserialize().expect("failed to deserialize ok body")),
        Err(val) => Err(val),
    }
}

fn invoke_ok<T: DeserializeOwned>(webview: &MockWebview, cmd: &str, args: Value) -> T {
    invoke_cmd(webview, cmd, args).unwrap_or_else(|e| panic!("command {cmd} failed: {e}"))
}

fn invoke_err(webview: &MockWebview, cmd: &str, args: Value) -> Value {
    invoke_cmd::<Value>(webview, cmd, args).expect_err(&format!("expected command {cmd} to fail"))
}

fn temp_dir(name: &str) -> PathBuf {
    let ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir =
        std::env::temp_dir().join(format!("retr-cmd-test-{name}-{}-{ts}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn app_about_returns_version_and_tools() {
    let (_app, webview) = build_app(None);
    let about: Value = invoke_ok(&webview, "app_about", Value::Null);
    assert!(!about["version"].as_str().unwrap_or("").is_empty());
    assert!(about["unrpyc_available"].is_boolean());
}

#[test]
fn settings_persist_and_corrupt_json_creates_backup() {
    let dir = temp_dir("settings-backup");
    {
        let (_app, webview) = build_app(Some(dir.clone()));
        let s: Value = invoke_ok(&webview, "settings_get", Value::Null);
        assert_eq!(s["settings"]["theme"], "carbon");
        assert_eq!(s["settings"]["logo_variant"], "auto");
        assert_eq!(s["settings"]["default_tl_language"], "");

        let patched: Value = invoke_ok(
            &webview,
            "settings_set",
            json!({ "patch": { "theme": "obsidian", "logo_variant": "index" } }),
        );
        assert_eq!(patched["settings"]["theme"], "obsidian");
        assert_eq!(patched["settings"]["logo_variant"], "index");

        let _: Value = invoke_ok(
            &webview,
            "app_set_window_icon",
            json!({ "variant": "carbon" }),
        );
        let bad_icon = invoke_err(&webview, "app_set_window_icon", json!({ "variant": "d6" }));
        assert_eq!(bad_icon["code"], "E_VALIDATION");
    }

    // Повторная загрузка читает сохранённые настройки с диска.
    {
        let (_app, webview) = build_app(Some(dir.clone()));
        let s: Value = invoke_ok(&webview, "settings_get", Value::Null);
        assert_eq!(s["settings"]["theme"], "obsidian");
        assert_eq!(s["settings"]["logo_variant"], "index");
    }

    // Повреждённый JSON -> создаётся `.bak` копия и загружаются defaults.
    std::fs::write(dir.join("settings.json"), "{ invalid json !!!").unwrap();
    {
        let (_app, webview) = build_app(Some(dir.clone()));
        let s: Value = invoke_ok(&webview, "settings_get", Value::Null);
        assert_eq!(s["settings"]["theme"], "carbon");
        let backups: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .filter_map(|e| e.ok())
            .filter(|e| e.file_name().to_string_lossy().contains(".corrupt."))
            .collect();
        assert_eq!(
            backups.len(),
            1,
            "ожидался backup повреждённого settings.json"
        );
    }

    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn retr_stage2_full_ipc_review_merge_bible_rollback_export() {
    let dir = temp_dir("retr-stage2-ipc");
    let game_root = dir.join("my_vn");
    let tl_dir = game_root.join("game/tl/russian");
    std::fs::create_dir_all(&tl_dir).unwrap();
    let tl_file = tl_dir.join("script.rpy");
    std::fs::write(
        &tl_file,
        r#"# script.rpy:10
translate russian start_11111111:

    # s "Good morning, [player]!"
    s ""

# script.rpy:14
translate russian start_22222222:

    # "Welcome to the Literature Club."
    ""

translate russian strings:

    # script.rpy:30
    old "Start Game"
    new ""
"#,
    )
    .unwrap();

    let (_app, webview) = build_app(Some(dir.join("cfg")));

    // 1. Автодетект языков и открытие проекта.
    let detected: Value = invoke_ok(
        &webview,
        "retr_detect_languages",
        json!({ "game_root": game_root.to_string_lossy() }),
    );
    assert_eq!(detected["languages"], json!(["russian"]));
    assert_eq!(detected["recommended_lang"], "russian");

    let opened: Value = invoke_ok(
        &webview,
        "retr_open_project",
        json!({ "game_root": game_root.to_string_lossy(), "target_lang": "russian" }),
    );
    assert_eq!(opened["name"], "my_vn");
    assert_eq!(opened["overview"]["total_entries"], 3);
    assert_eq!(opened["files"].as_array().unwrap().len(), 1);
    let file_id = opened["files"][0]["id"].as_i64().unwrap();

    let recents: Value = invoke_ok(&webview, "retr_list_recent_projects", Value::Null);
    assert_eq!(recents.as_array().unwrap().len(), 1);
    assert_eq!(recents[0]["overview"]["total_entries"], 3);

    // 2. Выборка строк и FTS5 поиск.
    let entries: Value = invoke_ok(
        &webview,
        "retr_query_entries",
        json!({ "filter": { "file_id": file_id, "only_staged": false, "only_conflicts": false, "only_qa_issues": false, "only_bookmarked": false } }),
    );
    let rows = entries.as_array().unwrap();
    assert_eq!(rows.len(), 3);
    let e0 = rows[0]["id"].as_i64().unwrap();
    let e1 = rows[1]["id"].as_i64().unwrap();
    let e2 = rows[2]["id"].as_i64().unwrap();
    let wrong_language = invoke_err(
        &webview,
        "retr_update_entry",
        json!({
            "entry_id": e0, "new_text": "must not be saved", "expected_project_key": "other::spanish"
        }),
    );
    assert_eq!(wrong_language["code"], "E_CONFLICT");

    let fts: Value = invoke_ok(
        &webview,
        "retr_search_entries",
        json!({ "query": "Literature", "limit": 20 }),
    );
    assert_eq!(fts.as_array().unwrap().len(), 1);
    assert_eq!(fts[0]["id"].as_i64().unwrap(), e1);

    // 3. Staging: e0 — с QA-ошибкой (потерян [player]), e1 — чистая, e2 — чистая.
    let staged: Value = invoke_ok(
        &webview,
        "retr_stage_edits",
        json!({
            "edits": [
                { "entry_id": e0, "proposed_text": "Доброе утро!", "expected_rev": 1, "reason": "draft" },
                { "entry_id": e1, "proposed_text": "Добро пожаловать в Литературный клуб.", "expected_rev": 1, "reason": "ok" },
                { "entry_id": e2, "proposed_text": "Начать игру", "expected_rev": 1, "reason": "ui" }
            ],
            "driver_kind": "builtin_api",
            "model": "test-model",
            "summary": "stage test"
        }),
    );
    assert_eq!(staged["error_count"], 1);

    let merged: Value = invoke_ok(
        &webview,
        "retr_accept_scope",
        json!({ "scope": { "kind": "all" }, "clean_only": true }),
    );
    assert_eq!(merged["report"]["accepted_count"], 2);
    assert_eq!(merged["report"]["skipped_qa"], 1);
    assert_eq!(merged["overview"]["draft_count"], 2);
    assert_eq!(merged["overview"]["approved_count"], 0);
    let cp_merge = merged["report"]["checkpoint_id"].as_i64().unwrap();

    // Ручная правка e0 + закладка + approve.
    let upd: Value = invoke_ok(
        &webview,
        "retr_update_entry",
        json!({ "entry_id": e0, "new_text": "Доброе утро, [player]!", "review_status": null }),
    );
    assert_eq!(upd["entry"]["qa_status"], "ok");
    let bm: Value = invoke_ok(
        &webview,
        "retr_set_bookmarked",
        json!({ "entry_id": e0, "bookmarked": true }),
    );
    assert_eq!(bm["bookmarked"], true);
    let ov_app: Value = invoke_ok(
        &webview,
        "retr_approve_entries",
        json!({ "entry_ids": [e0] }),
    );
    assert_eq!(ov_app["approved_count"], 1);

    // 4. Библия: правила, персонажи, глоссарий, удаление и откат.
    let b1: Value = invoke_ok(
        &webview,
        "retr_update_style_rules",
        json!({ "rules_md": "Используйте букву ё." }),
    );
    assert_eq!(b1["bible"]["style_rules_md"], "Используйте букву ё.");

    let b2: Value = invoke_ok(
        &webview,
        "retr_upsert_character",
        json!({
            "card": {
                "tag": "s",
                "original_name": "Sayori",
                "translated_name": "Сайори",
                "gender": "f",
                "speech_style": "живая",
                "addressing": { "mc": "ты" },
                "notes": null
            }
        }),
    );
    assert_eq!(b2["bible"]["characters"].as_array().unwrap().len(), 1);

    let b3: Value = invoke_ok(
        &webview,
        "retr_upsert_glossary_term",
        json!({
            "term": {
                "source_term": "Literature Club",
                "target_term": "Литературный клуб",
                "case_sensitive": false,
                "forbidden": ["Клуб литературы"],
                "notes": null
            }
        }),
    );
    assert_eq!(b3["bible"]["glossary"].as_array().unwrap().len(), 1);

    let b_del: Value = invoke_ok(&webview, "retr_delete_character", json!({ "tag": "s" }));
    assert!(b_del["bible"]["characters"].as_array().unwrap().is_empty());
    let cp_del_char = b_del["checkpoint_id"].as_i64().unwrap();
    invoke_ok::<Value>(
        &webview,
        "retr_rollback_checkpoint",
        json!({ "checkpoint_id": cp_del_char }),
    );
    let bible_after_rb: Value = invoke_ok(&webview, "retr_get_bible", Value::Null);
    assert_eq!(bible_after_rb["characters"].as_array().unwrap().len(), 1);

    // 5. Экспорт в tl/ и tripwire внешней модификации.
    let exp: Value = invoke_ok(
        &webview,
        "retr_export_tl",
        json!({ "force_overwrite_external": false }),
    );
    assert_eq!(exp["report"]["files_exported"], 1);
    assert_eq!(exp["overview"]["dirty_files_count"], 0);
    let disk = std::fs::read_to_string(&tl_file).unwrap();
    assert!(disk.contains("s \"Доброе утро, [player]!\""));
    assert!(disk.contains("\"Добро пожаловать в Литературный клуб.\""));

    let rb: Value = invoke_ok(
        &webview,
        "retr_rollback_checkpoint",
        json!({ "checkpoint_id": cp_merge }),
    );
    assert_eq!(rb["restored_count"], 2);

    let tm: Value = invoke_ok(
        &webview,
        "retr_find_tm_exact",
        json!({ "original_text": "Good morning, [player]!" }),
    );
    assert_eq!(tm["translated_text"], "Доброе утро, [player]!");

    std::fs::write(&tl_file, format!("{disk}\n# external edit\n")).unwrap();
    let conflict: Value = invoke_ok(
        &webview,
        "retr_export_tl",
        json!({ "force_overwrite_external": false }),
    );
    assert_eq!(conflict["report"]["files_exported"], 0);
    let failed = conflict["report"]["failed_files"].as_array().unwrap();
    assert_eq!(failed.len(), 1);
    assert_eq!(failed[0]["reason"], "external_modified");
    assert!(std::fs::read_to_string(&tl_file)
        .unwrap()
        .ends_with("# external edit\n"));

    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn retr_stage3_endpoints_qa_rules_and_multi_sessions_ipc() {
    let dir = temp_dir("retr-stage3-ipc");
    let game_root = dir.join("vn_s3");
    let tl_dir = game_root.join("game/tl/russian");
    std::fs::create_dir_all(&tl_dir).unwrap();
    std::fs::write(
        tl_dir.join("script.rpy"),
        r#"translate russian strings:

    old "Save"
    new "Сохранить текущую игру сейчас немедленно"
"#,
    )
    .unwrap();

    let (_app, webview) = build_app_memory_keys(Some(dir.join("cfg")));

    // 1. API Endpoints CRUD + keyring
    let eps: Value = invoke_ok(
        &webview,
        "retr_endpoint_upsert",
        json!({
            "endpoint": {
                "id": "or",
                "name": "OpenRouter",
                "protocol": "open_ai_compat",
                "base_url": "https://openrouter.ai/api/v1",
                "default_model": "anthropic/claude-sonnet-4",
                "reasoning": "auto",
                "max_concurrency": 2,
                "request_delay_ms": 100
            },
            "api_key": "sk-or-secret-9999"
        }),
    );
    assert_eq!(eps["active_endpoint_id"], "or");
    assert_eq!(eps["endpoints"][0]["key_present"], true);
    assert_eq!(eps["endpoints"][0]["masked_tail"], "...9999");

    // 2. Открываем проект -> строка Save имеет QA Warning QA_LENGTH_OVERFLOW.
    let opened: Value = invoke_ok(
        &webview,
        "retr_open_project",
        json!({ "game_root": game_root.to_string_lossy(), "target_lang": "russian" }),
    );
    assert_eq!(opened["overview"]["qa_warning_count"], 1);

    let rule_res: Value = invoke_ok(
        &webview,
        "retr_upsert_qa_rule",
        json!({
            "rule": {
                "qa_code": "QA_LENGTH_OVERFLOW",
                "scope": "project",
                "scope_value": null,
                "pattern_type": "length_ratio",
                "pattern_value": "12.0",
                "reason": "Широкие кнопки",
                "enabled": true
            }
        }),
    );
    assert_eq!(rule_res["overview"]["qa_warning_count"], 0);
    assert_eq!(rule_res["rules"].as_array().unwrap().len(), 1);

    // 3. Мульти-сессии чата внутри проекта
    let s1: Value = invoke_ok(
        &webview,
        "retr_create_session",
        json!({ "title": "Акт 1", "driver_kind": "builtin_api", "profile_id": "or", "model": null }),
    );
    let s2: Value = invoke_ok(
        &webview,
        "retr_create_session",
        json!({ "title": "Сборка Библии", "driver_kind": "builtin_api", "profile_id": "or", "model": null }),
    );
    let list: Value = invoke_ok(&webview, "retr_list_sessions", Value::Null);
    assert_eq!(list.as_array().unwrap().len(), 2);

    let renamed: Value = invoke_ok(
        &webview,
        "retr_rename_session",
        json!({ "session_id": s1["id"], "title": "Акт 1 — Финал" }),
    );
    assert_eq!(renamed["title"], "Акт 1 — Финал");

    // 4. Предпросмотр/редактирование/удаление сообщений чата
    let sid = s1["id"].as_i64().unwrap();
    let msg_id = {
        let st = _app.state::<retr_app_lib::AppState>();
        let guard = st.retr.lock().unwrap();
        let proj = guard.as_ref().unwrap();
        let m1 = proj
            .db
            .append_chat_message(sid, None, "user", "Первое сообщение", None, None)
            .unwrap();
        proj.db
            .append_chat_message(sid, None, "assistant", "Ответ агента", None, None)
            .unwrap();
        m1.id
    };
    let preview: Value = invoke_ok(
        &webview,
        "retr_preview_message_rewind",
        json!({ "session_id": sid, "message_id": msg_id, "mode": "edit" }),
    );
    assert_eq!(preview["deleted_messages_count"], 1);
    assert_eq!(preview["pending_staged_count"], 0);

    let edited: Value = invoke_ok(
        &webview,
        "retr_edit_chat_message",
        json!({
            "session_id": sid,
            "message_id": msg_id,
            "new_content": "Исправленное сообщение",
            "discard_staged": false,
            "resend": false,
            "endpoint_id": null,
            "model": null
        }),
    );
    assert_eq!(edited["deleted_messages"], 1);
    assert_eq!(edited["messages"].as_array().unwrap().len(), 1);
    assert_eq!(edited["messages"][0]["content"], "Исправленное сообщение");

    let del_msg: Value = invoke_ok(
        &webview,
        "retr_delete_chat_message",
        json!({ "session_id": sid, "message_id": msg_id, "discard_staged": true }),
    );
    assert_eq!(del_msg["deleted_messages"], 1);
    assert_eq!(del_msg["messages"].as_array().unwrap().len(), 0);

    let finish = |finished: bool| -> Value {
        invoke_ok(
            &webview,
            "retr_finish_session",
            json!({ "session_id": sid, "finished": finished }),
        )
    };
    let done = finish(true);
    assert!(done["finished_at"].is_i64());
    let listed: Value = invoke_ok(&webview, "retr_list_sessions", json!({}));
    let same = listed
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["id"] == sid)
        .unwrap();
    assert_eq!(same["finished_at"], done["finished_at"]);
    assert_eq!(same["updated_at"], done["updated_at"]);
    assert!(finish(false)["finished_at"].is_null());

    let deleted: Value = invoke_ok(
        &webview,
        "retr_delete_session",
        json!({ "session_id": s2["id"] }),
    );
    assert_eq!(deleted, true);

    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn retr_harnesses_crud_and_active_switch_ipc() {
    let dir = temp_dir("retr-harnesses-crud");
    let (_app, webview) = build_app_memory_keys(Some(dir.join("cfg")));

    let fake_bin = std::env::current_exe()
        .unwrap()
        .to_string_lossy()
        .into_owned();
    let added: Value = invoke_ok(
        &webview,
        "retr_harness_upsert",
        json!({
            "profile": {
                "id": "codex-work",
                "kind": "codex",
                "name": "Codex Work",
                "driver_kind": "codex",
                "binary_override": fake_bin,
                "extra_args": [],
                "default_model": "gpt-5.4",
                "reasoning": "medium",
                "strict_isolation": true,
                "enabled": true
            }
        }),
    );
    let profiles = added["harnesses"].as_array().unwrap();
    assert!(profiles.iter().any(|h| h["id"] == "codex-work"));

    let active: Value = invoke_ok(
        &webview,
        "retr_harness_set_active",
        json!({ "id": "codex-work" }),
    );
    assert_eq!(active["active_harness_id"], "codex-work");

    let removed: Value = invoke_ok(
        &webview,
        "retr_harness_delete",
        json!({ "id": "codex-work", "wipe_profile_data": true }),
    );
    assert!(removed["active_harness_id"].is_null());
    assert!(!removed["harnesses"]
        .as_array()
        .unwrap()
        .iter()
        .any(|h| h["id"] == "codex-work"));

    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn retr_staged_ids_and_unnamed_scene_ipc() {
    let dir = temp_dir("retr-staged-ids-ipc");
    let game_root = dir.join("vn_game");
    let tl_dir = game_root.join("game/tl/russian");
    std::fs::create_dir_all(&tl_dir).unwrap();
    std::fs::write(
        tl_dir.join("script.rpy"),
        r#"translate russian intro_1111:

    # m "Hello, [player]!"
    m ""

translate russian strings:

    old "Start Game"
    new ""
"#,
    )
    .unwrap();
    let ctx_dir = game_root.join(".retr/cache");
    std::fs::create_dir_all(&ctx_dir).unwrap();
    std::fs::write(
        ctx_dir.join("context.json"),
        r#"{
  "version": 1,
  "lang": "russian",
  "characters": [],
  "entries": {
    "intro_1111": {
      "source_file": "script.rpy",
      "line": 10,
      "scene_label": "intro",
      "block_kind": "dialogue",
      "speaker_tag": "m",
      "speaker_attrs": [],
      "stage_directions": []
    }
  },
  "strings": {}
}"#,
    )
    .unwrap();

    let (_app, webview) = build_app_memory_keys(Some(dir.join("cfg")));
    let opened: Value = invoke_ok(
        &webview,
        "retr_open_project",
        json!({ "game_root": game_root.to_string_lossy(), "target_lang": "russian" }),
    );
    let file_id = opened["files"][0]["id"].as_i64().unwrap();

    // Фильтр безымянной сцены (scene_label_is_null: true) возвращает только strings (SQL NULL).
    let unnamed: Value = invoke_ok(
        &webview,
        "retr_query_entries",
        json!({
            "filter": {
                "file_id": file_id,
                "scene_label": null,
                "scene_label_is_null": true,
                "speaker_tag": null,
                "review_status": null,
                "only_staged": false,
                "only_conflicts": false,
                "only_qa_issues": false,
                "only_bookmarked": false,
                "offset": null,
                "limit": null
            }
        }),
    );
    let unnamed_arr = unnamed.as_array().unwrap();
    assert_eq!(unnamed_arr.len(), 1);
    assert_eq!(unnamed_arr[0]["original_text"], "Start Game");
    let e_unnamed = unnamed_arr[0]["id"].as_i64().unwrap();

    let all_rows: Value = invoke_ok(
        &webview,
        "retr_query_entries",
        json!({
            "filter": {
                "file_id": file_id,
                "scene_label": null,
                "speaker_tag": null,
                "review_status": null,
                "only_staged": false,
                "only_conflicts": false,
                "only_qa_issues": false,
                "only_bookmarked": false,
                "offset": null,
                "limit": null
            }
        }),
    );
    assert_eq!(all_rows.as_array().unwrap().len(), 2);
    let e_named = all_rows
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["id"].as_i64().unwrap() != e_unnamed)
        .unwrap()["id"]
        .as_i64()
        .unwrap();

    // Ставим 2 предложения, принимаем только выбранное по staged_ids, затем отклоняем второе по staged_ids.
    let staged: Value = invoke_ok(
        &webview,
        "retr_stage_edits",
        json!({
            "edits": [
                { "entry_id": e_named, "proposed_text": "Привет, [player]!", "expected_rev": 1, "reason": null },
                { "entry_id": e_unnamed, "proposed_text": "Начать игру", "expected_rev": 1, "reason": null }
            ],
            "driver_kind": "builtin_api",
            "model": "test",
            "summary": null
        }),
    );
    let s_named = staged["outcomes"][0]["staged_id"].as_i64().unwrap();
    let s_unnamed = staged["outcomes"][1]["staged_id"].as_i64().unwrap();

    let acc: Value = invoke_ok(
        &webview,
        "retr_accept_scope",
        json!({ "scope": { "kind": "staged_ids", "staged_ids": [s_unnamed] }, "clean_only": true }),
    );
    assert_eq!(acc["report"]["accepted_count"], 1);

    let rej: Value = invoke_ok(
        &webview,
        "retr_reject_scope",
        json!({ "target": { "kind": "staged_ids", "staged_ids": [s_named] } }),
    );
    assert_eq!(rej.as_u64().unwrap(), 1);

    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn retr_save_bible_batch_atomic_swap_chain_conflict_and_rollback_ipc() {
    let dir = temp_dir("retr-bible-batch-ipc");
    let game_root = dir.join("vn_bible");
    let tl_dir = game_root.join("game/tl/russian");
    std::fs::create_dir_all(&tl_dir).unwrap();
    std::fs::write(
        tl_dir.join("script.rpy"),
        r#"translate russian s_1001:

    # m "Go to Station."
    m "Иди на вокзал."
"#,
    )
    .unwrap();

    let (_app, webview) = build_app_memory_keys(Some(dir.join("cfg")));
    invoke_ok::<Value>(
        &webview,
        "retr_open_project",
        json!({ "game_root": game_root.to_string_lossy(), "target_lang": "russian" }),
    );

    // 1. Засеиваем две карточки персонажей и два термина одним пакетным вызовом.
    let seeded: Value = invoke_ok(
        &webview,
        "retr_save_bible_batch",
        json!({
            "batch": {
                "characters": [
                    {
                        "previous_tag": null,
                        "card": {
                            "tag": "mira",
                            "original_name": "Mira",
                            "translated_name": "Мира",
                            "gender": "f",
                            "speech_style": "Коротко",
                            "addressing": {},
                            "notes": null
                        }
                    },
                    {
                        "previous_tag": null,
                        "card": {
                            "tag": "ren",
                            "original_name": "Ren",
                            "translated_name": "Рен",
                            "gender": "m",
                            "speech_style": "Спокойно",
                            "addressing": {},
                            "notes": null
                        }
                    }
                ],
                "glossary": [
                    {
                        "previous_source_term": null,
                        "term": {
                            "source_term": "Station",
                            "target_term": "Станция",
                            "case_sensitive": false,
                            "forbidden": [],
                            "notes": null
                        }
                    },
                    {
                        "previous_source_term": null,
                        "term": {
                            "source_term": "Ticket",
                            "target_term": "Билет",
                            "case_sensitive": false,
                            "forbidden": [],
                            "notes": null
                        }
                    }
                ],
                "style_rules_md": "Базовые правила"
            }
        }),
    );
    assert_eq!(seeded["bible"]["characters"].as_array().unwrap().len(), 2);
    assert_eq!(seeded["bible"]["glossary"].as_array().unwrap().len(), 2);
    assert_eq!(seeded["overview"]["qa_warning_count"], 1);
    let cp_count_after_seed = seeded["checkpoints"].as_array().unwrap().len();

    // 2. Попытка переименовать mira -> ren без освобождения ren -> E_CONFLICT, БД и чекпоинты неизменны.
    let conflict = invoke_err(
        &webview,
        "retr_save_bible_batch",
        json!({
            "batch": {
                "characters": [
                    {
                        "previous_tag": "mira",
                        "card": {
                            "tag": "ren",
                            "original_name": "Mira",
                            "translated_name": "Мира",
                            "gender": "f",
                            "speech_style": "Коротко",
                            "addressing": {},
                            "notes": null
                        }
                    }
                ],
                "glossary": [],
                "style_rules_md": "Не должно записаться"
            }
        }),
    );
    assert_eq!(conflict["code"], "E_CONFLICT");
    let bible_after_err: Value = invoke_ok(&webview, "retr_get_bible", Value::Null);
    assert_eq!(bible_after_err["style_rules_md"], "Базовые правила");
    let cps_after_err: Value = invoke_ok(&webview, "retr_list_checkpoints", json!({ "limit": 20 }));
    assert_eq!(cps_after_err.as_array().unwrap().len(), cp_count_after_seed);

    // 3. Обмен ключами mira <-> ren и переименование Station -> Terminal (с пересчётом QA) в одном чекпоинте.
    let swapped: Value = invoke_ok(
        &webview,
        "retr_save_bible_batch",
        json!({
            "batch": {
                "characters": [
                    {
                        "previous_tag": "mira",
                        "card": {
                            "tag": "ren",
                            "original_name": "Mira",
                            "translated_name": "Мира",
                            "gender": "f",
                            "speech_style": "Коротко",
                            "addressing": {},
                            "notes": null
                        }
                    },
                    {
                        "previous_tag": "ren",
                        "card": {
                            "tag": "mira",
                            "original_name": "Ren",
                            "translated_name": "Рен",
                            "gender": "m",
                            "speech_style": "Спокойно",
                            "addressing": {},
                            "notes": null
                        }
                    }
                ],
                "glossary": [
                    {
                        "previous_source_term": "Station",
                        "term": {
                            "source_term": "Terminal",
                            "target_term": "Станция",
                            "case_sensitive": false,
                            "forbidden": [],
                            "notes": null
                        }
                    }
                ],
                "style_rules_md": null
            }
        }),
    );
    let cp_swap = swapped["checkpoint_id"].as_i64().unwrap();
    assert!(cp_swap > 0);
    assert_eq!(swapped["overview"]["qa_warning_count"], 0);
    assert_eq!(
        swapped["checkpoints"].as_array().unwrap().len(),
        cp_count_after_seed + 1
    );

    // 4. Откат единого чекпоинта возвращает и обмен персонажей, и переименование термина + QA.
    let rb: Value = invoke_ok(
        &webview,
        "retr_rollback_checkpoint",
        json!({ "checkpoint_id": cp_swap }),
    );
    assert_eq!(rb["overview"]["qa_warning_count"], 1);
    let bible_rb: Value = invoke_ok(&webview, "retr_get_bible", Value::Null);
    let chars_rb = bible_rb["characters"].as_array().unwrap();
    assert_eq!(
        chars_rb.iter().find(|c| c["tag"] == "mira").unwrap()["translated_name"],
        "Мира"
    );
    assert_eq!(
        chars_rb.iter().find(|c| c["tag"] == "ren").unwrap()["translated_name"],
        "Рен"
    );
    let gloss_rb = bible_rb["glossary"].as_array().unwrap();
    assert!(gloss_rb.iter().any(|g| g["source_term"] == "Station"));
    assert!(!gloss_rb.iter().any(|g| g["source_term"] == "Terminal"));

    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn retr_legacy_beta1_migration_language_isolation_and_batch_restart_recovery_ipc() {
    let dir = temp_dir("retr-mig-batch-rec");
    let game_root = dir.join("vn_legacy");
    let ru_tl = game_root.join("game/tl/russian");
    let es_tl = game_root.join("game/tl/spanish");
    std::fs::create_dir_all(&ru_tl).unwrap();
    std::fs::create_dir_all(&es_tl).unwrap();
    std::fs::write(
        ru_tl.join("script.rpy"),
        "translate russian s_1:\n    # s \"Hello\"\n    s \"Привет\"\n",
    )
    .unwrap();
    std::fs::write(
        es_tl.join("script.rpy"),
        "translate spanish s_1:\n    # s \"Hello\"\n    s \"Hola\"\n",
    )
    .unwrap();

    // Имитируем legacy БД из beta.1 в `.retr/project.db` + зависший после крэша running-батч.
    let legacy_db = game_root.join(".retr/project.db");
    {
        let mut db = retr_project::ProjectDb::open(&legacy_db).unwrap();
        db.set_meta("target_lang", "russian").unwrap();
        db.import_tl_dir(&ru_tl, None).unwrap();
        let rows = db
            .query_entries(&retr_project::EntryFilter::default())
            .unwrap();
        let file_id = rows[0].file_id;
        let entry_id = rows[0].id;
        let job = db
            .create_batch_job(
                "builtin_api",
                Some("mock"),
                Some("m"),
                "{}",
                &[(file_id, None, vec![entry_id])],
            )
            .unwrap();
        let chunk = db.list_batch_chunks(job.id).unwrap()[0].clone();
        db.update_batch_chunk(chunk.id, "running", 1, None).unwrap();
        let worker = db
            .create_chat_session(
                "script.rpy",
                "batch_worker",
                None,
                Some(job.id),
                Some(chunk.id),
                Some("builtin_api"),
                Some("mock"),
                Some("m"),
            )
            .unwrap();
        db.update_chat_session_telemetry(worker.id, "running", 0, 0, None, None)
            .unwrap();
    }

    let (_app, webview) = build_app_memory_keys(Some(dir.join("cfg")));
    // 1. Открытие проекта без явного target_lang находит legacy russian и мигрирует в .retr/langs/russian/project.db,
    //    сохраняя исходную .retr/project.db как нетронутый бэкап (R1).
    let opened_ru: Value = invoke_ok(
        &webview,
        "retr_open_project",
        json!({ "game_root": game_root.to_string_lossy(), "target_lang": null }),
    );
    assert_eq!(opened_ru["target_lang"], "russian");
    assert!(game_root.join(".retr/langs/russian/project.db").is_file());
    assert!(legacy_db.is_file());

    // 2. Зависший после перезапуска running-батч автоматически переведён в paused, чанк в pending, воркер не running.
    let jobs: Value = invoke_ok(&webview, "retr_batch_list", Value::Null);
    assert_eq!(jobs.as_array().unwrap().len(), 1);
    assert_eq!(jobs[0]["status"], "paused");
    assert_eq!(jobs[0]["running_chunks"], 0);
    let sessions: Value = invoke_ok(&webview, "retr_list_sessions", Value::Null);
    assert_eq!(sessions[0]["status"], "cancelled");

    // 3. Переключение на spanish открывает изолированную БД, не затирая russian.
    let opened_es: Value = invoke_ok(
        &webview,
        "retr_open_project",
        json!({ "game_root": game_root.to_string_lossy(), "target_lang": "spanish" }),
    );
    assert_eq!(opened_es["target_lang"], "spanish");
    assert!(game_root.join(".retr/langs/spanish/project.db").is_file());
    let es_jobs: Value = invoke_ok(&webview, "retr_batch_list", Value::Null);
    assert!(es_jobs.as_array().unwrap().is_empty());

    // Язык оригинала общий для всех переводов игры, готовность у каждого своя.
    let root = game_root.to_string_lossy().into_owned();
    invoke_ok::<Value>(
        &webview,
        "retr_set_source_lang",
        json!({ "game_root": root, "code": "ja" }),
    );
    for lang in ["russian", "spanish"] {
        let opened: Value = invoke_ok(
            &webview,
            "retr_open_project",
            json!({ "game_root": root, "target_lang": lang }),
        );
        assert_eq!(opened["overview"]["source_lang"], "ja", "{lang}");
    }
    let langs: Value = invoke_ok(
        &webview,
        "retr_language_progress",
        json!({ "game_root": root }),
    );
    assert_eq!(langs.as_array().unwrap().len(), 2);
    assert!(langs[1]["progress"].is_object(), "{langs}");
    invoke_err(
        &webview,
        "retr_prepare_project",
        json!({ "game_root": root, "target_lang": "pt-BR", "force": false }),
    );

    std::fs::remove_dir_all(&dir).ok();
}

/// Ждёт выполнения условия не дольше 15 секунд.
fn wait_until(what: &str, mut ready: impl FnMut() -> bool) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(15);
    while !ready() {
        assert!(std::time::Instant::now() < deadline, "timed out: {what}");
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
}

/// Проект с одной строкой и чатом. Возвращает приложение, окно, корень игры и id чата.
fn app_with_chat(dir: &std::path::Path) -> (MockApp, MockWebview, i64) {
    let game_root = dir.join("vn_game");
    let tl_dir = game_root.join("game/tl/russian");
    std::fs::create_dir_all(&tl_dir).unwrap();
    std::fs::write(
        tl_dir.join("script.rpy"),
        "translate russian strings:\n\n    old \"Save\"\n    new \"\"\n",
    )
    .unwrap();
    let (app, webview) = build_app_memory_keys(Some(dir.join("cfg")));
    let _: Value = invoke_ok(
        &webview,
        "retr_open_project",
        json!({ "game_root": game_root.to_string_lossy(), "target_lang": "russian" }),
    );
    let session: Value = invoke_ok(&webview, "retr_create_session", json!({ "title": "Чат" }));
    let session_id = session["id"].as_i64().unwrap();
    (app, webview, session_id)
}

fn session_status(webview: &MockWebview, session_id: i64) -> String {
    let list: Value = invoke_ok(webview, "retr_list_sessions", Value::Null);
    let session = list
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["id"] == session_id)
        .unwrap();
    session["status"].as_str().unwrap().to_string()
}

fn message_texts(webview: &MockWebview, session_id: i64) -> Vec<String> {
    let list: Value = invoke_ok(
        webview,
        "retr_list_messages",
        json!({ "session_id": session_id }),
    );
    list.as_array()
        .unwrap()
        .iter()
        .map(|m| m["content"].as_str().unwrap().to_string())
        .collect()
}

#[test]
fn stop_works_on_a_turn_that_replaced_a_running_one() {
    use std::io::Read;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    // Сервер принимает запрос и молчит: ход «работает», пока его не остановят.
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let (opened, closed) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
    let (srv_opened, srv_closed) = (opened.clone(), closed.clone());
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { return };
            srv_opened.fetch_add(1, Ordering::SeqCst);
            let done = srv_closed.clone();
            std::thread::spawn(move || {
                let mut buf = [0u8; 4096];
                while matches!(stream.read(&mut buf), Ok(n) if n > 0) {}
                done.fetch_add(1, Ordering::SeqCst);
            });
        }
    });

    let dir = temp_dir("replace-turn");
    let (app, webview, session_id) = app_with_chat(&dir);
    let _: Value = invoke_ok(
        &webview,
        "retr_endpoint_upsert",
        json!({
            "endpoint": {
                "id": "local",
                "name": "Local",
                "protocol": "open_ai_compat",
                "base_url": format!("http://127.0.0.1:{port}/v1"),
                "default_model": "test-model",
                "reasoning": "auto",
                "max_concurrency": 2,
                "request_delay_ms": 0
            },
            "api_key": "sk-test"
        }),
    );
    let send = |prompt: &str| {
        let _: Value = invoke_ok(
            &webview,
            "retr_agent_send",
            json!({ "session_id": session_id, "prompt": prompt, "endpoint_id": "local" }),
        );
    };

    send("Первое");
    wait_until("first request", || opened.load(Ordering::SeqCst) == 1);
    send("Второе");
    wait_until("second request", || opened.load(Ordering::SeqCst) == 2);

    // Старый ход уже завершён и не тронул ни статус, ни запись нового.
    assert_eq!(closed.load(Ordering::SeqCst), 1);
    assert_eq!(session_status(&webview, session_id), "running");
    assert_eq!(app.state::<AppState>().chat_turns.active_count(), 1);
    assert_eq!(
        retr_app_lib::compute_exit_guard(&app.state::<AppState>()).active_jobs,
        1
    );

    let stopped: bool = invoke_ok(
        &webview,
        "retr_agent_cancel",
        json!({ "session_id": session_id }),
    );
    assert!(stopped);
    wait_until("second request aborted", || {
        closed.load(Ordering::SeqCst) == 2
    });
    wait_until("chat is idle", || {
        session_status(&webview, session_id) == "idle"
    });
    assert_eq!(message_texts(&webview, session_id), ["Первое", "Второе"]);
    assert_eq!(app.state::<AppState>().chat_turns.active_count(), 0);
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn external_turn_waits_for_the_previous_one_and_stops_before_launch() {
    let dir = temp_dir("external-turn");
    let (app, webview, session_id) = app_with_chat(&dir);
    let _: Value = invoke_ok(
        &webview,
        "settings_set",
        json!({ "patch": { "external_harnesses": retr_agent::default_harness_profiles() } }),
    );

    // Предыдущий ход остановлен, но ещё закрывается.
    let state = app.state::<AppState>();
    let db_path = dir.join("vn_game/.retr/langs/russian/project.db");
    assert!(db_path.is_file());
    let key = (retr_app_lib::db_scope_key(&db_path), session_id);
    let closing = state
        .chat_turns
        .begin(key.clone(), tokio_util::sync::CancellationToken::new());
    assert!(state.chat_turns.cancel(&key));

    let _: Value = invoke_ok(
        &webview,
        "retr_agent_send",
        json!({ "session_id": session_id, "prompt": "Новое", "harness_id": "codex" }),
    );
    std::thread::sleep(std::time::Duration::from_millis(300));
    assert!(message_texts(&webview, session_id).is_empty());
    assert_eq!(state.chat_turns.active_count(), 1);

    // Остановка во время ожидания: сообщение сохраняется, но внешняя программа не запускается.
    let stopped: bool = invoke_ok(
        &webview,
        "retr_agent_cancel",
        json!({ "session_id": session_id }),
    );
    assert!(stopped);
    drop(closing);
    wait_until("message saved", || {
        message_texts(&webview, session_id) == ["Новое"]
    });
    wait_until("chat is idle", || {
        session_status(&webview, session_id) == "idle"
    });
    assert_eq!(message_texts(&webview, session_id), ["Новое"]);
    std::fs::remove_dir_all(&dir).ok();
}
