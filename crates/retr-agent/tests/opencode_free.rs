//! Optional real CLI check: OpenCode without any account. Makes one short anonymous request to a free
//! OpenCode Zen model (synthetic text only). Override the model with RETR_LIVE_OPENCODE_MODEL.
use retr_agent::harness::{
    list_harness_models, set_harness_profiles_base_dir, ExternalHarnessRunner, HarnessKind,
    HarnessProfile,
};
use retr_mcp::McpService;
use retr_project::{EntryFilter, ProjectDb};
use rpy_ai::Reasoning;
use std::{fs, sync::Arc, time::Duration};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

#[tokio::test]
#[ignore = "requires OpenCode 2 on PATH and network, makes one request to a free model"]
async fn free_model_works_without_an_account() {
    // Из-за этой переменной OpenCode добавляет платные модели Google Vertex.
    std::env::set_var("GOOGLE_CLOUD_PROJECT", "must-not-leak");
    let dir = std::env::temp_dir().join(format!("retr-opencode-free-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    let tl = dir.join("tl/russian");
    fs::create_dir_all(&tl).unwrap();
    set_harness_profiles_base_dir(dir.join("profiles"));
    let profile = HarnessProfile::from_kind(HarnessKind::Opencode, "opencode-free", "Test");

    let models = list_harness_models(&profile).await.unwrap();
    let ids: Vec<_> = models.iter().map(|m| m.id.as_str()).collect();
    println!("MODELS {ids:?}");
    assert!(ids.iter().any(|id| id.starts_with("opencode/")), "{ids:?}");
    assert!(
        !ids.iter().any(|id| id.starts_with("google-vertex/")),
        "{ids:?}"
    );

    fs::write(
        tl.join("test.rpy"),
        "translate russian start_1:\n    # a \"Hi\"\n    a \"\"\n",
    )
    .unwrap();
    let path = dir.join("project.db");
    let mut db = ProjectDb::open(&path).unwrap();
    db.import_tl_dir(&tl, None).unwrap();
    let entry = db.query_entries(&EntryFilter::default()).unwrap()[0].id;
    let run = db.start_agent_run("test", None, None).unwrap();
    let (tx, _rx) = mpsc::channel(256);
    let model = std::env::var("RETR_LIVE_OPENCODE_MODEL")
        .unwrap_or_else(|_| "opencode/deepseek-v4.1-flash-free".into());

    let turn = tokio::time::timeout(
        Duration::from_secs(90),
        ExternalHarnessRunner::run_single_prompt(
            &path,
            Arc::new(McpService::from_db_path(path.clone())),
            &profile,
            Some(&model),
            Reasoning::Auto,
            1,
            Some(run),
            None,
            &format!("Вызови только stage_edits: entry_id {entry}, proposed_text «Привет». Затем ответь «готово»."),
            &tx,
            CancellationToken::new(),
        ),
    )
    .await
    .expect("модель не ответила вовремя")
    .unwrap();
    println!("TURN {:?} {:?}", turn.final_text, turn.timeline_blocks);
    let row = db.get_entry(entry).unwrap();
    assert_eq!(row.pending_staged.len(), 1);
    assert_eq!(row.pending_staged[0].proposed_text, "Привет");
    drop(db);
    let _ = fs::remove_dir_all(dir);
}
