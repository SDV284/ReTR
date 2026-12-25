//! Optional real CLI check. Antigravity cannot be pointed at a local mock model, so this test makes
//! one short request with a signed-in ReTR profile. Set RETR_LIVE_PROFILES to the `harness-profiles`
//! directory and, if needed, RETR_LIVE_AGY_PROFILE to the profile id.
use retr_agent::harness::{
    check_harness_auth, set_harness_profiles_base_dir, ExternalHarnessRunner, HarnessAuthStatus,
    HarnessKind, HarnessProfile,
};
use retr_agent::titles::title_by_harness;
use retr_mcp::McpService;
use retr_project::{EntryFilter, ProjectDb};
use rpy_ai::Reasoning;
use std::{fs, sync::Arc, time::Duration};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

#[tokio::test]
#[ignore = "requires a signed-in Antigravity profile, makes one short model request"]
async fn antigravity_model_and_mcp() {
    let base = std::env::var("RETR_LIVE_PROFILES").expect("RETR_LIVE_PROFILES");
    set_harness_profiles_base_dir(base.into());
    let id = std::env::var("RETR_LIVE_AGY_PROFILE").unwrap_or_else(|_| "antigravity".into());
    let profile = HarnessProfile::from_kind(HarnessKind::Antigravity, id, "Test");
    assert_eq!(
        check_harness_auth(&profile).await.status,
        HarnessAuthStatus::Authenticated
    );

    let dir = std::env::temp_dir().join(format!("retr-agy-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    let tl = dir.join("tl/russian");
    fs::create_dir_all(&tl).unwrap();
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

    let turn = tokio::time::timeout(
        Duration::from_secs(90),
        ExternalHarnessRunner::run_single_prompt(
            &path,
            Arc::new(McpService::from_db_path(path.clone())),
            &profile,
            Some("gemini-4-neon-low"),
            Reasoning::Low,
            1,
            Some(run),
            None,
            &format!("Вызови только stage_edits: entry_id {entry}, proposed_text «Привет». Затем ответь «готово»."),
            &tx,
            CancellationToken::new(),
        ),
    )
    .await
    .expect("agy не ответил вовремя")
    .unwrap();
    println!("TURN {:?} {:?}", turn.final_text, turn.timeline_blocks);
    assert!(turn
        .timeline_blocks
        .iter()
        .any(|b| b["name"] == "stage_edits" && b["ok"] == true));
    let row = db.get_entry(entry).unwrap();
    assert_eq!(row.pending_staged.len(), 1);
    assert_eq!(row.pending_staged[0].proposed_text, "Привет");
    drop(db);
    let _ = fs::remove_dir_all(dir);
}

/// agy складывает длинный ответ инструмента в файл, и модель идёт читать его командой, которую
/// ReTR не разрешает. Здесь модель должна дочитать длинный файл порциями и дойти до конца хода.
#[tokio::test]
#[ignore = "requires a signed-in Antigravity profile, makes one model request over a long file"]
async fn antigravity_reads_a_long_file_to_the_end() {
    let base = std::env::var("RETR_LIVE_PROFILES").expect("RETR_LIVE_PROFILES");
    set_harness_profiles_base_dir(base.into());
    let id = std::env::var("RETR_LIVE_AGY_PROFILE").unwrap_or_else(|_| "antigravity".into());
    let profile = HarnessProfile::from_kind(HarnessKind::Antigravity, id, "Test");

    let dir = std::env::temp_dir().join(format!("retr-agy-long-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    let tl = dir.join("tl/russian");
    fs::create_dir_all(&tl).unwrap();
    let script: String = (1..=180)
        .map(|i| {
            let word = if i == 180 { "lighthouse" } else { "rooftop" };
            format!(
                "translate russian start_{i}:\n    # a \"Line number {i} talks about the {word}.\"\n    a \"\"\n\n"
            )
        })
        .collect();
    fs::write(tl.join("long.rpy"), script).unwrap();
    let path = dir.join("project.db");
    let mut db = ProjectDb::open(&path).unwrap();
    db.import_tl_dir(&tl, None).unwrap();
    let run = db.start_agent_run("test", None, None).unwrap();
    let (tx, _rx) = mpsc::channel(1024);

    let turn = tokio::time::timeout(
        Duration::from_secs(150),
        ExternalHarnessRunner::run_single_prompt(
            &path,
            Arc::new(McpService::from_db_path(path.clone())),
            &profile,
            Some("gemini-4-neon-low"),
            Reasoning::Low,
            2,
            Some(run),
            None,
            "Прочитай файл long.rpy целиком через read_scene, без поиска. Ничего не переводи. \
             Ответь последним словом последней реплики файла.",
            &tx,
            CancellationToken::new(),
        ),
    )
    .await
    .expect("agy не ответил вовремя")
    .unwrap();
    for b in &turn.timeline_blocks {
        println!(
            "BLOCK {} ok={} ms={} info={}",
            b["name"], b["ok"], b["ms"], b["info"]
        );
    }
    println!("TEXT {:?}", turn.final_text);
    let reads = turn
        .timeline_blocks
        .iter()
        .filter(|b| b["name"] == "read_scene" && b["ok"] == true);
    assert!(reads.count() >= 2, "файл должен читаться порциями");
    assert!(turn.final_text.to_lowercase().contains("lighthouse"));
    drop(db);
    let _ = fs::remove_dir_all(dir);
}

#[tokio::test]
#[ignore = "requires a signed-in Antigravity profile, makes one tiny request to its weakest model"]
async fn antigravity_names_a_chat() {
    let base = std::env::var("RETR_LIVE_PROFILES").expect("RETR_LIVE_PROFILES");
    set_harness_profiles_base_dir(base.into());
    let id = std::env::var("RETR_LIVE_AGY_PROFILE").unwrap_or_else(|_| "antigravity".into());
    let profile = HarnessProfile::from_kind(HarnessKind::Antigravity, id, "Test");
    let dir = std::env::temp_dir().join(format!("retr-agy-title-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join("project.db");
    drop(ProjectDb::open(&path).unwrap());
    let title = title_by_harness(
        &path,
        &profile,
        None,
        Reasoning::Auto,
        "gemini-4-neon-low",
        3,
        "Переведи сцену на крыше до конца. Мира говорит резко, с Эмили они на «ты».",
    )
    .await
    .unwrap()
    .expect("названия нет");
    println!("TITLE {title}");
    assert!(title.chars().any(|c| ('а'..='я').contains(&c)));
    let _ = fs::remove_dir_all(dir);
}
