//! Реальные end-to-end тесты Stage 1 на модах DDLC из `C:\Users\gilbert\games\ddlc`.
//!
//! Помечены `#[ignore]`, чтобы CI без локальных игр не падал.
//! Все операции выполняются строго во временной папке (`std::env::temp_dir()`) —
//! исходные папки модов НИКОГДА не изменяются!
//!
//! Запуск: `cargo test -p retr-app --test real_ddlc_e2e -- --ignored --nocapture`

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use retr_app_lib::prepare::{prepare_tl_project, PrepareConfig, ProgressSink};
use retr_app_lib::sidecar;
use retr_project::{EntryFilter, MergeScope, ProjectDb, StageEditInput};
use tokio_util::sync::CancellationToken;

fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "retr-ddlc-{name}-{}-{}",
        std::process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn copy_rpyc_tree(src: &Path, dst: &Path) {
    let mut stack = vec![src.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in rd.flatten() {
            let p = entry.path();
            if entry.file_type().map(|t| t.is_dir()).unwrap_or(false) {
                let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
                if name == "tl" || name == "__pycache__" || name.starts_with('.') {
                    continue;
                }
                stack.push(p);
            } else if p
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("rpyc"))
            {
                let rel = p.strip_prefix(src).unwrap();
                let target = dst.join(rel);
                if let Some(parent) = target.parent() {
                    std::fs::create_dir_all(parent).unwrap();
                }
                std::fs::copy(&p, &target).unwrap();
            }
        }
    }
}

fn noop_progress() -> ProgressSink {
    Arc::new(|_, _, _| {})
}

#[tokio::test]
#[ignore = "uses local DDLC mods in C:\\Users\\gilbert\\games\\ddlc"]
async fn e2e_rosebonds_rpa_to_tl_sqlite_merge_rollback_roundtrip() {
    let mod_game = Path::new(r"C:\Users\gilbert\games\ddlc\RoseBonds-1-Renpy7Mod\game");
    if !mod_game.is_dir() {
        eprintln!("RoseBonds mod not found, skipping");
        return;
    }
    let bin = sidecar::resolve_unrpyc_bin().expect("retr-unrpyc sidecar must be built");

    let work = temp_dir("rosebonds");
    let work_game = work.join("game");
    std::fs::create_dir_all(&work_game).unwrap();
    // Копируем реальный scripts.rpa (1.4 MB, RPA-3.0 с .rpyc внутри!) + loose .rpyc
    std::fs::copy(mod_game.join("scripts.rpa"), work_game.join("scripts.rpa")).unwrap();
    copy_rpyc_tree(mod_game, &work_game);

    let cfg = PrepareConfig {
        force: false,
        unrpyc_bin: Some(bin),
        parallelism: 2,
        file_timeout: Duration::from_secs(60),
        total_timeout: Duration::from_secs(180),
    };

    let rep = prepare_tl_project(
        &work,
        "russian",
        &cfg,
        CancellationToken::new(),
        noop_progress(),
    )
    .await
    .unwrap();

    println!(
        "RoseBonds: rpa_ok={} rpyc_ok={} rpyc_err={} dlg_add={} str_add={} imported={} chars={} dur={}ms",
        rep.rpa_processed,
        rep.rpyc_processed,
        rep.rpyc_errors,
        rep.dialogues_added,
        rep.strings_added,
        rep.overview.total_entries,
        rep.overview.characters_count,
        rep.duration_ms
    );

    assert_eq!(rep.rpa_processed, 1);
    assert_eq!(rep.rpa_errors, 0);
    assert_eq!(rep.rpyc_errors, 0, "errors: {:?}", rep.errors);
    // game/ не замусорена маркером RPA!
    assert!(!rpy_rpa::is_extracted(&work_game.join("scripts.rpa")));
    assert!(work.join(".retr/cache/unpacked").is_dir());

    let expected_total = rep.dialogues_added + rep.strings_added;
    assert_eq!(
        rep.overview.total_entries, expected_total,
        "rpy-core потерял строки при импорте сгенерированного tl!"
    );
    assert!(rep.overview.characters_count >= 5);

    // Прогоняем полный цикл stage → merge → export → rollback → export (100% roundtrip).
    let tl_dir = work_game.join("tl/russian");
    let db_path = retr_project::project_db_path_for_lang(&work, "russian");
    let mut db = ProjectDb::open(&db_path).unwrap();
    let sample_entries = db
        .query_entries(&EntryFilter {
            limit: Some(10),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(sample_entries.len(), 10);

    let file_id = sample_entries[0].file_id;
    let files = db.list_files().unwrap();
    let rel_tl = files
        .iter()
        .find(|f| f.id == file_id)
        .unwrap()
        .rel_tl_path
        .clone();
    let before_bytes = std::fs::read(tl_dir.join(&rel_tl)).unwrap();

    let run = db
        .start_agent_run("builtin_api", Some("test"), None)
        .unwrap();
    let stage_inputs: Vec<StageEditInput> = sample_entries
        .iter()
        .filter(|e| e.file_id == file_id)
        .take(5)
        .map(|e| StageEditInput {
            entry_id: e.id,
            proposed_text: format!("Тестовый перевод #{}", e.id),
            expected_rev: Some(e.rev),
            reason: Some("e2e test".to_string()),
        })
        .collect();
    let st = db.stage_edits(Some(run), &stage_inputs).unwrap();
    assert_eq!(st.stale_count, 0);

    let merged = db
        .accept_scope(&MergeScope::File { file_id }, false, false)
        .unwrap();
    assert_eq!(merged.accepted_count, stage_inputs.len());
    let exp = db.export_dirty_files(&tl_dir, false).unwrap();
    assert_eq!(exp.files_exported, 1);
    assert_eq!(exp.entries_written, stage_inputs.len());

    // Откат чекпоинта и обратный экспорт: байт-в-байт идентично оригиналу!
    db.rollback_checkpoint(merged.checkpoint_id.unwrap())
        .unwrap();
    db.export_dirty_files(&tl_dir, false).unwrap();
    let after_rb_bytes = std::fs::read(tl_dir.join(&rel_tl)).unwrap();
    assert_eq!(after_rb_bytes, before_bytes);

    std::fs::remove_dir_all(&work).ok();
}

#[tokio::test]
#[ignore = "uses local DDLC mods in C:\\Users\\gilbert\\games\\ddlc"]
async fn e2e_save_my_soul_renpy84_pipeline() {
    let mod_game = Path::new(r"C:\Users\gilbert\games\ddlc\DDLC-Save-my-Soul-pc\game");
    if !mod_game.is_dir() {
        eprintln!("DDLC-Save-my-Soul-pc not found, skipping");
        return;
    }
    let bin = sidecar::resolve_unrpyc_bin().expect("retr-unrpyc sidecar must be built");

    let work = temp_dir("save-my-soul");
    let work_game = work.join("game");
    std::fs::create_dir_all(&work_game).unwrap();
    copy_rpyc_tree(mod_game, &work_game);

    let cfg = PrepareConfig {
        force: false,
        unrpyc_bin: Some(bin),
        parallelism: 2,
        file_timeout: Duration::from_secs(60),
        total_timeout: Duration::from_secs(180),
    };
    let rep = prepare_tl_project(
        &work,
        "russian",
        &cfg,
        CancellationToken::new(),
        noop_progress(),
    )
    .await
    .unwrap();

    println!(
        "Save-my-Soul (Ren'Py 8.3+): rpyc_ok={} err={} dlg={} str={} imported={} chars={} dur={}ms",
        rep.rpyc_processed,
        rep.rpyc_errors,
        rep.dialogues_added,
        rep.strings_added,
        rep.overview.total_entries,
        rep.overview.characters_count,
        rep.duration_ms
    );

    assert_eq!(rep.rpyc_errors, 0, "errors: {:?}", rep.errors);
    assert_eq!(
        rep.overview.total_entries,
        rep.dialogues_added + rep.strings_added,
        "rpy-core потерял строки на Ren'Py 8.3+ моде!"
    );

    std::fs::remove_dir_all(&work).ok();
}

#[test]
#[ignore = "uses local DDLC mods in C:\\Users\\gilbert\\games\\ddlc"]
fn e2e_ddu_dev_50k_tl_import_and_fts_benchmark() {
    let tl_dir = Path::new(r"C:\Users\gilbert\games\ddlc\DDU-dev\game\tl\Russian");
    if !tl_dir.is_dir() {
        eprintln!("DDU-dev not found, skipping");
        return;
    }
    let work = temp_dir("ddu-import");
    let t0 = Instant::now();
    let mut db = ProjectDb::open(&work.join("project.db")).unwrap();
    let imp = db.import_tl_dir(tl_dir, None).unwrap();
    let ov = db.overview().unwrap();
    let elapsed = t0.elapsed();

    let t_fts = Instant::now();
    let hits = db.search_entries_fts("Sayori", 25).unwrap();
    let fts_ms = t_fts.elapsed().as_millis();

    println!(
        "DDU-dev import: files={} entries={} inserted={} elapsed={:.2}s | FTS5 'Sayori' -> {} hits in {}ms",
        imp.files_scanned,
        ov.total_entries,
        imp.entries_inserted,
        elapsed.as_secs_f64(),
        hits.len(),
        fts_ms
    );

    assert!(
        ov.total_entries > 45_000,
        "expected >45k entries, got {}",
        ov.total_entries
    );
    assert!(!hits.is_empty());

    std::fs::remove_dir_all(&work).ok();
}
