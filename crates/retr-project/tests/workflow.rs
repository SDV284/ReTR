use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use retr_project::{
    ensure_lang_db_path, find_existing_db_path_for_lang, has_any_project_db,
    legacy_project_db_path, project_db_path_for_lang, BibleWritePolicy, CharacterCard, EntryFilter,
    ExportFailReason, ExportSkipReason, GlossaryTermInput, LineProgress, MergeScope, ProjectDb,
    ProjectError, QaAction, QaSuppressionRuleInput, RejectTarget, ReviewStatus, StageEditInput,
};
use retr_qa::QaStatus;

fn temp_dir(name: &str) -> PathBuf {
    let ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir =
        std::env::temp_dir().join(format!("retr-proj-test-{name}-{}-{ts}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn setup_sample_project(name: &str) -> (PathBuf, PathBuf, ProjectDb) {
    let dir = temp_dir(name);
    let tl_dir = dir.join("tl/russian");
    std::fs::create_dir_all(&tl_dir).unwrap();
    std::fs::write(
        tl_dir.join("day1.rpy"),
        r#"# day1.rpy:10
translate russian day1_aaaa1111:

    # m "Hello, [player]!"
    m ""

# day1.rpy:14
translate russian day1_bbbb2222:

    # "The rain started pouring."
    ""

translate russian strings:

    # day1.rpy:20
    old "Save"
    new ""
"#,
    )
    .unwrap();

    let mut db = ProjectDb::open_in_memory().unwrap();
    db.import_tl_dir(&tl_dir, None).unwrap();
    (dir, tl_dir, db)
}

#[test]
fn staging_same_run_supersedes_while_different_runs_create_candidates() {
    let (dir, _tl, mut db) = setup_sample_project("candidates");
    let entries = db.query_entries(&EntryFilter::default()).unwrap();
    let e0 = entries[0].id;

    let run1 = db
        .start_agent_run("builtin_api", Some("m1"), Some("run1"))
        .unwrap();
    // Первая попытка run1 с ошибкой (потерян [player])
    let r1 = db
        .stage_edits(
            Some(run1),
            &[StageEditInput {
                entry_id: e0,
                proposed_text: "Привет!".into(),
                expected_rev: Some(1),
                reason: Some("attempt 1".into()),
            }],
        )
        .unwrap();
    assert_eq!(r1.error_count, 1);

    // Вторая попытка в ТОМ ЖЕ run1 заменяет первую (superseded) — остаётся 1 pending!
    let r2 = db
        .stage_edits(
            Some(run1),
            &[StageEditInput {
                entry_id: e0,
                proposed_text: "Привет, [player]!".into(),
                expected_rev: Some(1),
                reason: Some("attempt 2".into()),
            }],
        )
        .unwrap();
    assert_eq!(r2.error_count, 0);
    let after_retry = db.query_entries(&EntryFilter::default()).unwrap();
    assert_eq!(after_retry[0].pending_staged.len(), 1);
    assert_eq!(
        after_retry[0].pending_staged[0].proposed_text,
        "Привет, [player]!"
    );

    // Второй независимый run2 создаёт конкурирующего кандидата (1/2).
    let run2 = db
        .start_agent_run("codex", Some("m2"), Some("run2"))
        .unwrap();
    db.stage_edits(
        Some(run2),
        &[StageEditInput {
            entry_id: e0,
            proposed_text: "Здравствуй, [player]!".into(),
            expected_rev: Some(1),
            reason: Some("alt".into()),
        }],
    )
    .unwrap();
    let with_two = db.query_entries(&EntryFilter::default()).unwrap();
    assert_eq!(with_two[0].pending_staged.len(), 2);

    // Массовый accept_scope пропускает строку с >1 кандидатом (competing).
    let mass = db.accept_scope(&MergeScope::All, true, false).unwrap();
    assert_eq!(mass.accepted_count, 0);
    assert_eq!(mass.skipped_competing, 1);

    // accept_single выбирает один вариант и переводит остальные в superseded.
    let chosen_id = with_two[0].pending_staged[1].id;
    let single = db.accept_single(chosen_id, None, true).unwrap();
    assert_eq!(single.accepted_count, 1);
    let final_rows = db.query_entries(&EntryFilter::default()).unwrap();
    assert_eq!(final_rows[0].current_text, "Здравствуй, [player]!");
    assert_eq!(final_rows[0].review_status, ReviewStatus::Approved);
    assert!(final_rows[0].pending_staged.is_empty());

    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn stale_conflict_blocks_bulk_merge_and_can_be_rejected() {
    let (dir, _tl, mut db) = setup_sample_project("stale");
    let entries = db.query_entries(&EntryFilter::default()).unwrap();
    let e0 = entries[0].id;
    let e1 = entries[1].id;

    // Пользователь вручную правит e0 -> rev становится 2.
    db.update_entry_text(e0, "Ручная правка, [player]!", None)
        .unwrap();

    // Агент присылает staged с base_rev = 1 -> e0 помечается stale, e1 чистая.
    let staged = db
        .stage_edits(
            None,
            &[
                StageEditInput {
                    entry_id: e0,
                    proposed_text: "Устаревшее, [player]!".into(),
                    expected_rev: Some(1),
                    reason: None,
                },
                StageEditInput {
                    entry_id: e1,
                    proposed_text: "Начался ливень.".into(),
                    expected_rev: Some(1),
                    reason: None,
                },
            ],
        )
        .unwrap();
    assert_eq!(staged.stale_count, 1);

    let report = db.accept_scope(&MergeScope::All, true, false).unwrap();
    assert_eq!(report.accepted_count, 1);
    assert_eq!(report.skipped_conflicts, 1);

    let rejected = db
        .reject_scope(&RejectTarget::Entry { entry_id: e0 })
        .unwrap();
    assert_eq!(rejected, 1);
    let rows = db.query_entries(&EntryFilter::default()).unwrap();
    assert_eq!(rows[0].current_text, "Ручная правка, [player]!");
    assert!(rows[0].pending_staged.is_empty());

    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn bible_read_only_policy_blocks_agent_writes_and_allows_human() {
    let (dir, _tl, mut db) = setup_sample_project("bible-ro");
    db.set_bible_write_policy(BibleWritePolicy::ReadOnly)
        .unwrap();

    // Агент не может менять правила, персонажей или глоссарий в режиме ReadOnly.
    assert!(matches!(
        db.update_style_rules("new rules", true, None),
        Err(ProjectError::BibleReadOnly)
    ));
    assert!(matches!(
        db.upsert_character(
            &CharacterCard {
                tag: "m".into(),
                original_name: "Monika".into(),
                translated_name: "Моника".into(),
                gender: Some("f".into()),
                speech_style: None,
                addressing: Default::default(),
                notes: None,
            },
            true,
            None,
        ),
        Err(ProjectError::BibleReadOnly)
    ));
    assert!(matches!(
        db.upsert_glossary_term(
            &GlossaryTermInput {
                source_term: "rain".into(),
                target_term: "дождь".into(),
                case_sensitive: false,
                forbidden: vec![],
                notes: None,
            },
            true,
            None,
        ),
        Err(ProjectError::BibleReadOnly)
    ));

    // Человек (by_agent = false) всё ещё может обновлять и откатывать Библию.
    let cp = db.update_style_rules("Тёплый стиль.", false, None).unwrap();
    assert_eq!(db.get_bible().unwrap().style_rules_md, "Тёплый стиль.");
    db.rollback_checkpoint(cp).unwrap();
    assert_eq!(db.get_bible().unwrap().style_rules_md, "");

    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn qa_resolution_guardrail_and_rev_invalidation() {
    let (dir, _tl, mut db) = setup_sample_project("qa-guard");
    let entries = db.query_entries(&EntryFilter::default()).unwrap();
    let e0 = entries[0].id;
    let e2 = entries[2].id;

    // 1. Критическая Error (потерян [player]): агент НЕ может подавить её через Ignore -> переводится в NeedsHumanReview и остаётся Error!
    db.update_entry_text(e0, "Привет без переменной!", None)
        .unwrap();
    let res = db
        .resolve_qa_issue(
            e0,
            "QA_VAR_MISMATCH",
            QaAction::Ignore,
            "пробую скрыть",
            true, // by_agent
            None,
        )
        .unwrap();
    assert_eq!(res.action, QaAction::NeedsHumanReview);
    let row0 = db
        .query_entries(&EntryFilter::default())
        .unwrap()
        .into_iter()
        .find(|e| e.id == e0)
        .unwrap();
    assert_eq!(row0.qa_status, QaStatus::Error);

    // 2. Warning (QA_LENGTH_OVERFLOW на UI-кнопке Save): агент МОЖЕТ проигнорировать,
    // но при изменении текста (rev++) резолв автоматически устаревает!
    db.update_entry_text(e2, "Сохранить текущую игру прямо сейчас", None)
        .unwrap();
    let before = db
        .query_entries(&EntryFilter::default())
        .unwrap()
        .into_iter()
        .find(|e| e.id == e2)
        .unwrap();
    assert_eq!(before.qa_status, QaStatus::Warning);

    db.resolve_qa_issue(
        e2,
        "QA_LENGTH_OVERFLOW",
        QaAction::Ignore,
        "широкая кнопка",
        true,
        None,
    )
    .unwrap();
    let after_ignore = db
        .query_entries(&EntryFilter::default())
        .unwrap()
        .into_iter()
        .find(|e| e.id == e2)
        .unwrap();
    assert_eq!(after_ignore.qa_status, QaStatus::Ok);

    // Редактируем строку -> rev растёт -> QA перепроверяет заново!
    db.update_entry_text(e2, "Сохранить прогресс прямо сейчас немедленно", None)
        .unwrap();
    let after_edit = db
        .query_entries(&EntryFilter::default())
        .unwrap()
        .into_iter()
        .find(|e| e.id == e2)
        .unwrap();
    assert_eq!(after_edit.qa_status, QaStatus::Warning);

    // Проектное правило QA можно добавить и откатить через чекпоинт.
    let (_rule, cp) = db
        .upsert_qa_rule(
            &QaSuppressionRuleInput {
                id: None,
                qa_code: "QA_LENGTH_OVERFLOW".into(),
                scope: "project".into(),
                scope_value: None,
                pattern_type: "length_ratio".into(),
                pattern_value: "15.0".into(),
                reason: "wide buttons".into(),
                enabled: true,
            },
            false,
            None,
        )
        .unwrap();
    assert_eq!(db.list_qa_rules().unwrap().len(), 1);
    db.rollback_checkpoint(cp).unwrap();
    assert!(db.list_qa_rules().unwrap().is_empty());

    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn export_matches_by_tl_id_even_when_external_lines_shift() {
    let (dir, tl_dir, mut db) = setup_sample_project("export-shift");
    let entries = db.query_entries(&EntryFilter::default()).unwrap();
    let file_id = entries[0].file_id;
    db.update_entry_text(entries[0].id, "Привет, [player]!", None)
        .unwrap();
    db.update_entry_text(entries[1].id, "Хлынул дождь.", None)
        .unwrap();
    db.update_entry_text(entries[2].id, "Сохранить", None)
        .unwrap();

    // Внешний инструмент вставил новый блок в начало файла (сдвинув order_index всех блоков!).
    let tl_file = tl_dir.join("day1.rpy");
    std::fs::write(
        &tl_file,
        r#"# inserted externally at top
translate russian day1_00000000:

    # m "Brand new intro"
    m ""

# day1.rpy:10
translate russian day1_aaaa1111:

    # m "Hello, [player]!"
    m ""

# day1.rpy:14
translate russian day1_bbbb2222:

    # "The rain started pouring."
    ""

translate russian strings:

    # day1.rpy:20
    old "Save"
    new ""
"#,
    )
    .unwrap();

    // Без force экспорт обязан вернуть ExternalFileModified.
    assert!(matches!(
        db.export_file(&tl_dir, file_id, false),
        Err(ProjectError::ExternalFileModified { .. })
    ));

    // С force экспорт обязан сопоставить переводы по tl_id и original_text (для strings),
    // не тронув вставленный в начало блок day1_00000000!
    let written = db.export_file(&tl_dir, file_id, true).unwrap();
    assert_eq!(written, 3);
    let disk = std::fs::read_to_string(&tl_file).unwrap();
    assert!(disk
        .contains("translate russian day1_00000000:\n\n    # m \"Brand new intro\"\n    m \"\""));
    assert!(disk.contains("translate russian day1_aaaa1111:\n\n    # m \"Hello, [player]!\"\n    m \"Привет, [player]!\""));
    assert!(disk.contains("translate russian day1_bbbb2222:\n\n    # \"The rain started pouring.\"\n    \"Хлынул дождь.\""));
    assert!(disk.contains("old \"Save\"\n    new \"Сохранить\""));

    std::fs::remove_dir_all(&dir).ok();
}

/// Подавленное правилом предупреждение не должно возвращаться после принятия предложения.
#[test]
fn accepting_a_proposal_respects_qa_rules() {
    let scopes = [
        ("project", None),
        ("block_kind", Some("string")),
        ("file", Some("day1.rpy")),
    ];
    for (scope, scope_value) in scopes {
        for bulk in [false, true] {
            let (dir, _tl, mut db) = setup_sample_project("accept-rules");
            db.upsert_qa_rule(
                &QaSuppressionRuleInput {
                    id: None,
                    qa_code: "QA_LENGTH_OVERFLOW".into(),
                    scope: scope.into(),
                    scope_value: scope_value.map(str::to_owned),
                    pattern_type: "always".into(),
                    pattern_value: String::new(),
                    reason: "Широкие кнопки".into(),
                    enabled: true,
                },
                false,
                None,
            )
            .unwrap();
            let entries = db.query_entries(&EntryFilter::default()).unwrap();
            let save = entries.iter().find(|e| e.original_text == "Save").unwrap();
            let hello = entries.iter().find(|e| e.id != save.id).unwrap();
            let edit = |entry_id, text: &str| StageEditInput {
                entry_id,
                proposed_text: text.into(),
                expected_rev: None,
                reason: None,
            };
            let staged = db
                .stage_edits(
                    None,
                    &[
                        edit(save.id, "Сохранить текущую игру сейчас"),
                        edit(hello.id, "Привет!"),
                    ],
                )
                .unwrap();
            assert_eq!(staged.outcomes[0].qa_status, QaStatus::Ok);

            if bulk {
                db.accept_scope(&MergeScope::All, false, true).unwrap();
            } else {
                for o in &staged.outcomes {
                    db.accept_single(o.staged_id, None, true).unwrap();
                }
            }
            let accepted = db.get_entry(save.id).unwrap();
            assert_eq!(accepted.review_status, ReviewStatus::Approved);
            assert_eq!(accepted.qa_status, QaStatus::Ok, "{scope}, bulk: {bulk}");
            // Ошибку правила не скрывают.
            assert_eq!(db.get_entry(hello.id).unwrap().qa_status, QaStatus::Error);
            std::fs::remove_dir_all(&dir).ok();
        }
    }
}

#[test]
fn staged_ids_scope_preserves_accept_rules_and_rejects_only_confirmed() {
    let dir = temp_dir("staged-ids-safety");
    let tl_dir = dir.join("tl/russian");
    std::fs::create_dir_all(&tl_dir).unwrap();
    std::fs::write(
        tl_dir.join("day1.rpy"),
        r#"# day1.rpy:10
translate russian day1_0001:

    # m "Hello, [player]!"
    m ""

# day1.rpy:12
translate russian day1_0002:

    # "The rain started pouring."
    ""

# day1.rpy:14
translate russian day1_0003:

    # "Good morning."
    ""

# day1.rpy:16
translate russian day1_0004:

    # "Hidden outside selection."
    ""

translate russian strings:

    # day1.rpy:20
    old "Save"
    new ""
"#,
    )
    .unwrap();

    let mut db = ProjectDb::open_in_memory().unwrap();
    db.import_tl_dir(&tl_dir, None).unwrap();
    let entries = db.query_entries(&EntryFilter::default()).unwrap();
    assert_eq!(entries.len(), 5);
    let e_stale = entries[0].id;
    let e_comp = entries[1].id;
    let e_clean = entries[2].id;
    let e_hidden = entries[3].id;
    let e_warn = entries[4].id;

    // 1. Ручная правка на e_stale (rev 1 -> 2), затем устаревший staged (base_rev = 1).
    db.update_entry_text(e_stale, "Ручной перевод, [player]!", None)
        .unwrap();

    let run1 = db.start_agent_run("builtin_api", Some("m1"), None).unwrap();
    let run2 = db.start_agent_run("codex", Some("m2"), None).unwrap();

    let r1 = db
        .stage_edits(
            Some(run1),
            &[
                StageEditInput {
                    entry_id: e_stale,
                    proposed_text: "Устаревшее, [player]!".into(),
                    expected_rev: Some(1),
                    reason: None,
                },
                StageEditInput {
                    entry_id: e_comp,
                    proposed_text: "Пошёл дождь.".into(),
                    expected_rev: Some(1),
                    reason: None,
                },
                StageEditInput {
                    entry_id: e_clean,
                    proposed_text: "Доброе утро.".into(),
                    expected_rev: Some(1),
                    reason: None,
                },
                StageEditInput {
                    entry_id: e_warn,
                    proposed_text: "Сохранить текущую игру прямо сейчас".into(),
                    expected_rev: Some(1),
                    reason: None,
                },
                StageEditInput {
                    entry_id: e_hidden,
                    proposed_text: "Скрытая строка.".into(),
                    expected_rev: Some(1),
                    reason: None,
                },
            ],
        )
        .unwrap();
    let s_stale = r1.outcomes[0].staged_id;
    let s_comp1 = r1.outcomes[1].staged_id;
    let s_clean = r1.outcomes[2].staged_id;
    let s_warn = r1.outcomes[3].staged_id;
    let s_hidden = r1.outcomes[4].staged_id;
    assert_eq!(r1.outcomes[3].qa_status, QaStatus::Warning);
    assert_eq!(r1.outcomes[2].qa_status, QaStatus::Ok);

    // Конкурирующий кандидат для e_comp из другого запуска.
    let r2 = db
        .stage_edits(
            Some(run2),
            &[StageEditInput {
                entry_id: e_comp,
                proposed_text: "Хлынул ливень.".into(),
                expected_rev: Some(1),
                reason: None,
            }],
        )
        .unwrap();
    let s_comp2 = r2.outcomes[0].staged_id;

    // Даже если передать только s_comp1 (без s_comp2), БД обязана увидеть второго pending-кандидата и пропустить!
    let clean_report = db
        .accept_scope(
            &MergeScope::StagedIds {
                staged_ids: vec![s_stale, s_comp1, s_clean, s_warn],
            },
            true,
            false,
        )
        .unwrap();
    assert_eq!(clean_report.accepted_count, 1);
    assert_eq!(clean_report.skipped_conflicts, 1);
    assert_eq!(clean_report.skipped_competing, 1);
    assert_eq!(clean_report.skipped_qa, 1);

    // Повторный вызов по тем же staged_ids — безопасный no-op без двойного применения.
    let repeat_report = db
        .accept_scope(
            &MergeScope::StagedIds {
                staged_ids: vec![s_stale, s_comp1, s_clean, s_warn],
            },
            true,
            false,
        )
        .unwrap();
    assert_eq!(repeat_report.accepted_count, 0);

    // Accept All (clean_only = false) по выборке принимает e_warn (QA warning),
    // но по-прежнему защищает e_stale (ручная правка) и e_comp (2 кандидата), и не трогает s_hidden!
    let all_report = db
        .accept_scope(
            &MergeScope::StagedIds {
                staged_ids: vec![s_stale, s_comp1, s_comp2, s_warn],
            },
            false,
            false,
        )
        .unwrap();
    assert_eq!(all_report.accepted_count, 1);
    assert_eq!(all_report.skipped_conflicts, 1);
    assert_eq!(all_report.skipped_competing, 1);

    let after = db.query_entries(&EntryFilter::default()).unwrap();
    assert_eq!(after[0].current_text, "Ручной перевод, [player]!");
    assert_eq!(after[1].current_text, "");
    assert_eq!(after[2].current_text, "Доброе утро.");
    assert_eq!(after[2].review_status, ReviewStatus::Draft);
    assert_eq!(after[3].current_text, ""); // s_hidden не тронут
    assert_eq!(after[3].pending_staged.len(), 1);
    assert_eq!(after[4].current_text, "Сохранить текущую игру прямо сейчас");
    assert_eq!(after[4].review_status, ReviewStatus::Draft);

    // «Утвердить все»: одна точка отката на всю выборку, конкурирующие кандидаты защищены по-прежнему.
    let approved = db
        .accept_scope(
            &MergeScope::StagedIds {
                staged_ids: vec![s_comp1, s_hidden],
            },
            false,
            true,
        )
        .unwrap();
    assert_eq!(approved.accepted_count, 1);
    assert_eq!(approved.skipped_competing, 1);
    let row = db.get_entry(e_hidden).unwrap();
    assert_eq!(row.current_text, "Скрытая строка.");
    assert_eq!(row.review_status, ReviewStatus::Approved);
    // Откат возвращает прежний текст и статус, хотя строка была утверждена.
    assert_eq!(
        db.rollback_checkpoint(approved.checkpoint_id.unwrap())
            .unwrap(),
        1
    );
    let row = db.get_entry(e_hidden).unwrap();
    assert_eq!(row.current_text, "");
    assert_eq!(row.review_status, ReviewStatus::Untranslated);
    // Предложение агента при этом не теряется и не считается устаревшим.
    assert_eq!(row.pending_staged.len(), 1);
    assert_eq!(row.pending_staged[0].id, s_hidden);
    assert!(!row.pending_staged[0].is_stale);

    // RejectTarget::StagedIds удаляет только подтверждённые предложения, оставляя новые и невыбранные.
    let rejected = db
        .reject_scope(&RejectTarget::StagedIds {
            staged_ids: vec![s_stale, s_comp1],
        })
        .unwrap();
    assert_eq!(rejected, 2);

    let after_rej = db.query_entries(&EntryFilter::default()).unwrap();
    assert!(after_rej[0].pending_staged.is_empty());
    assert_eq!(after_rej[1].pending_staged.len(), 1);
    assert_eq!(after_rej[1].pending_staged[0].id, s_comp2);
    assert_eq!(after_rej[3].pending_staged[0].id, s_hidden);

    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn query_entries_distinguishes_unnamed_scene_from_no_scene_filter() {
    let dir = temp_dir("unnamed-scene");
    let tl_dir = dir.join("tl/russian");
    std::fs::create_dir_all(&tl_dir).unwrap();
    std::fs::write(
        tl_dir.join("script.rpy"),
        r#"translate russian intro_1111:

    # m "Named scene line"
    m ""

translate russian strings:

    old "Unnamed global string"
    new ""
"#,
    )
    .unwrap();
    let ctx_path = dir.join("context.json");
    std::fs::write(
        &ctx_path,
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

    let mut db = ProjectDb::open_in_memory().unwrap();
    db.import_tl_dir(&tl_dir, Some(&ctx_path)).unwrap();
    let files = db.list_files().unwrap();
    let file_id = files[0].id;

    // Отсутствие фильтра сцены возвращает обе строки.
    let all_in_file = db
        .query_entries(&EntryFilter {
            file_id: Some(file_id),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(all_in_file.len(), 2);

    // Именованная сцена возвращает только intro.
    let named = db
        .query_entries(&EntryFilter {
            file_id: Some(file_id),
            scene_label: Some("intro".into()),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(named.len(), 1);
    assert_eq!(named[0].scene_label.as_deref(), Some("intro"));

    // Безымянная сцена (scene_label_is_null = true) возвращает только SQL NULL,
    // совпадая с областью MergeScope::Scene { file_id, scene_label: None }.
    let unnamed = db
        .query_entries(&EntryFilter {
            file_id: Some(file_id),
            scene_label: None,
            scene_label_is_null: true,
            ..Default::default()
        })
        .unwrap();
    assert_eq!(unnamed.len(), 1);
    assert_eq!(unnamed[0].scene_label, None);
    assert_eq!(unnamed[0].original_text, "Unnamed global string");

    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn r1_per_language_file_dbs_isolate_edits_staged_checkpoints_and_tm() {
    let dir = temp_dir("r1-lang-isolation");
    let tl_ru = dir.join("game/tl/russian");
    let tl_es = dir.join("game/tl/spanish");
    std::fs::create_dir_all(&tl_ru).unwrap();
    std::fs::create_dir_all(&tl_es).unwrap();

    std::fs::write(
        tl_ru.join("script.rpy"),
        r#"translate russian start_aaaa1111:

    # m "Hello, [player]!"
    m ""

translate russian start_bbbb2222:

    # m "See you soon."
    m ""
"#,
    )
    .unwrap();
    std::fs::write(
        tl_es.join("script.rpy"),
        r#"translate spanish start_aaaa1111:

    # m "Hello, [player]!"
    m ""

translate spanish start_bbbb2222:

    # m "See you soon."
    m ""
"#,
    )
    .unwrap();

    // 1. Импортируем русский, редактируем без экспорта, добавляем staged и checkpoint.
    let ru_db_path = ensure_lang_db_path(&dir, "russian").unwrap();
    assert_eq!(ru_db_path, project_db_path_for_lang(&dir, "russian"));
    {
        let mut ru_db = ProjectDb::open(&ru_db_path).unwrap();
        ru_db.set_meta("target_lang", "russian").unwrap();
        ru_db.import_tl_dir(&tl_ru, None).unwrap();
        let entries = ru_db.query_entries(&EntryFilter::default()).unwrap();
        assert_eq!(entries.len(), 2);

        ru_db
            .update_entry_text(entries[0].id, "Привет, [player]!", None)
            .unwrap();
        let run_id = ru_db
            .start_agent_run("builtin_api", Some("m"), None)
            .unwrap();
        ru_db
            .stage_edits(
                Some(run_id),
                &[StageEditInput {
                    entry_id: entries[1].id,
                    proposed_text: "До скорого.".into(),
                    expected_rev: Some(entries[1].rev),
                    reason: Some("ru draft".into()),
                }],
            )
            .unwrap();
        let ov = ru_db.overview().unwrap();
        assert_eq!(ov.dirty_files_count, 1);
        assert_eq!(ov.pending_staged_count, 1);
        assert_eq!(
            ru_db
                .find_tm_exact("Hello, [player]!")
                .unwrap()
                .unwrap()
                .translated_text,
            "Привет, [player]!"
        );
    }

    // 2. Открываем испанский — полностью изолированная БД.
    let es_db_path = ensure_lang_db_path(&dir, "spanish").unwrap();
    assert_ne!(es_db_path, ru_db_path);
    {
        let mut es_db = ProjectDb::open(&es_db_path).unwrap();
        es_db.set_meta("target_lang", "spanish").unwrap();
        es_db.import_tl_dir(&tl_es, None).unwrap();
        let es_entries = es_db.query_entries(&EntryFilter::default()).unwrap();
        assert_eq!(es_entries.len(), 2);
        assert_eq!(es_entries[0].current_text, "");
        assert_eq!(es_db.overview().unwrap().dirty_files_count, 0);
        assert_eq!(es_db.overview().unwrap().pending_staged_count, 0);
        assert!(es_db.list_checkpoints(10).unwrap().is_empty());
        // В испанском проекте TM НЕ возвращает русский перевод.
        assert!(es_db.find_tm_exact("Hello, [player]!").unwrap().is_none());
    }

    // 3. Возвращаемся в русский — повторно открываем файловую БД.
    {
        let ru_db = ProjectDb::open(&ru_db_path).unwrap();
        let entries = ru_db.query_entries(&EntryFilter::default()).unwrap();
        assert_eq!(entries[0].current_text, "Привет, [player]!");
        assert_eq!(ru_db.overview().unwrap().dirty_files_count, 1);
        assert_eq!(ru_db.overview().unwrap().pending_staged_count, 1);
    }

    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn r1_legacy_beta1_db_migrates_losslessly_with_wal_and_keeps_original_intact() {
    let dir = temp_dir("r1-beta1-compat");
    let tl_ru = dir.join("game/tl/russian");
    let tl_es = dir.join("game/tl/spanish");
    std::fs::create_dir_all(&tl_ru).unwrap();
    std::fs::create_dir_all(&tl_es).unwrap();
    std::fs::write(
        tl_ru.join("script.rpy"),
        "translate russian s_11111111:\n\n    # m \"Hello\"\n    m \"\"\n",
    )
    .unwrap();
    std::fs::write(
        tl_es.join("script.rpy"),
        "translate spanish s_11111111:\n\n    # m \"Hello\"\n    m \"\"\n",
    )
    .unwrap();

    // Создаём legacy-БД beta.1 по пути `.retr/project.db` с WAL-правками, Библией и TM.
    let legacy_path = legacy_project_db_path(&dir);
    let legacy_db = {
        let mut db = ProjectDb::open(&legacy_path).unwrap();
        db.set_meta("game_root", &dir.to_string_lossy()).unwrap();
        db.set_meta("target_lang", "russian").unwrap();
        db.import_tl_dir(&tl_ru, None).unwrap();
        let entries = db.query_entries(&EntryFilter::default()).unwrap();
        db.update_entry_text(entries[0].id, "Привет из beta.1", None)
            .unwrap();
        db.upsert_character(
            &CharacterCard {
                tag: "m".into(),
                original_name: "Mira".into(),
                translated_name: "Мира".into(),
                gender: None,
                speech_style: None,
                addressing: Default::default(),
                notes: None,
            },
            false,
            None,
        )
        .unwrap();
        // Держим соединение открытым, чтобы в .db-wal гарантированно оставались нечекпоинченные кадры!
        db
    };

    assert!(has_any_project_db(&dir));
    assert_eq!(
        find_existing_db_path_for_lang(&dir, "russian").as_deref(),
        Some(legacy_path.as_path())
    );
    assert!(find_existing_db_path_for_lang(&dir, "spanish").is_none());

    // Открытие spanish НЕ должно клонировать русскую legacy-БД.
    let es_path = ensure_lang_db_path(&dir, "spanish").unwrap();
    {
        let mut es_db = ProjectDb::open(&es_path).unwrap();
        es_db.set_meta("target_lang", "spanish").unwrap();
        es_db.import_tl_dir(&tl_es, None).unwrap();
        assert_eq!(es_db.overview().unwrap().dirty_files_count, 0);
        assert!(es_db.get_bible().unwrap().characters.is_empty());
        assert!(es_db.find_tm_exact("Hello").unwrap().is_none());
    }

    // Открытие russian выполняет lossless-клонирование (включая WAL) и НЕ удаляет `.retr/project.db`!
    let ru_path = ensure_lang_db_path(&dir, "russian").unwrap();
    drop(legacy_db);

    assert!(
        legacy_path.is_file(),
        "исходная БД beta.1 не должна удаляться"
    );
    assert!(ru_path.is_file());
    let ru_db = ProjectDb::open(&ru_path).unwrap();
    let entries = ru_db.query_entries(&EntryFilter::default()).unwrap();
    assert_eq!(entries[0].current_text, "Привет из beta.1");
    assert_eq!(ru_db.overview().unwrap().dirty_files_count, 1);
    assert_eq!(ru_db.get_bible().unwrap().characters.len(), 1);
    assert_eq!(
        ru_db
            .find_tm_exact("Hello")
            .unwrap()
            .unwrap()
            .translated_text,
        "Привет из beta.1"
    );

    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn r1_repeated_import_preserves_dirty_edits_and_reports_disk_conflict() {
    let dir = temp_dir("r1-reimport");
    let tl_dir = dir.join("game/tl/russian");
    std::fs::create_dir_all(&tl_dir).unwrap();
    let tl_file = tl_dir.join("script.rpy");
    std::fs::write(
        &tl_file,
        "translate russian s_11111111:\n\n    # m \"Hello\"\n    m \"\"\n",
    )
    .unwrap();

    let db_path = project_db_path_for_lang(&dir, "russian");
    let mut db = ProjectDb::open(&db_path).unwrap();
    db.import_tl_dir(&tl_dir, None).unwrap();
    let e0 = db.query_entries(&EntryFilter::default()).unwrap()[0].id;
    db.update_entry_text(e0, "Локальная правка", None).unwrap();
    assert_eq!(db.overview().unwrap().dirty_files_count, 1);

    // 1. Повторный импорт при неизменённом файле на диске сохраняет локальную правку и dirty_export.
    let rep_same = db.import_tl_dir(&tl_dir, None).unwrap();
    assert!(rep_same.conflicts.is_empty());
    let after_same = db.query_entries(&EntryFilter::default()).unwrap();
    assert_eq!(after_same[0].current_text, "Локальная правка");
    assert_eq!(db.overview().unwrap().dirty_files_count, 1);

    // 2. Внешняя правка файла на диске одновременно с dirty в БД -> конфликт, локальная правка цела!
    std::fs::write(
        &tl_file,
        "translate russian s_11111111:\n\n    # m \"Hello\"\n    m \"Внешняя правка\"\n",
    )
    .unwrap();
    let rep_conflict = db.import_tl_dir(&tl_dir, None).unwrap();
    assert_eq!(rep_conflict.conflicts, vec!["script.rpy"]);

    drop(db);
    let reopened = ProjectDb::open(&db_path).unwrap();
    let after_conflict = reopened.query_entries(&EntryFilter::default()).unwrap();
    assert_eq!(after_conflict[0].current_text, "Локальная правка");
    assert_eq!(reopened.overview().unwrap().dirty_files_count, 1);
    assert_eq!(
        reopened.check_external_modifications(&tl_dir).unwrap(),
        vec!["script.rpy"]
    );

    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn r2_force_export_reports_unmatched_and_ambiguous_keeps_dirty_and_syncs_after_fix() {
    let dir = temp_dir("r2-export-skipped");
    let tl_dir = dir.join("game/tl/russian");
    std::fs::create_dir_all(&tl_dir).unwrap();
    let tl_file = tl_dir.join("day1.rpy");
    let original_disk = r#"# day1.rpy:10
translate russian day1_aaaa1111:

    # m "Hello, [player]!"
    m ""

translate russian strings:

    # day1.rpy:20
    old "Save"
    new ""
"#;
    std::fs::write(&tl_file, original_disk).unwrap();

    let db_path = project_db_path_for_lang(&dir, "russian");
    let mut db = ProjectDb::open(&db_path).unwrap();
    db.import_tl_dir(&tl_dir, None).unwrap();
    let entries = db.query_entries(&EntryFilter::default()).unwrap();
    db.update_entry_text(entries[0].id, "Привет, [player]!", None)
        .unwrap();
    db.update_entry_text(entries[1].id, "Сохранить", None)
        .unwrap();

    // 1. Во внешнем редакторе переименовали tl_id первой реплики.
    std::fs::write(
        &tl_file,
        original_disk.replace("day1_aaaa1111", "day1_renamed99"),
    )
    .unwrap();

    // Обычный Sync сообщает о конфликте.
    let rep_conflict = db.export_dirty_files(&tl_dir, false).unwrap();
    assert_eq!(rep_conflict.failed_files.len(), 1);
    assert_eq!(
        rep_conflict.failed_files[0].reason,
        ExportFailReason::ExternalModified
    );

    // Принудительный Sync честно сообщает о пропущенной реплике и НЕ снимает dirty_export!
    let rep = db.export_dirty_files(&tl_dir, true).unwrap();
    assert_eq!(rep.files_exported, 0);
    assert_eq!(rep.entries_written, 1); // строка Save записалась, но day1_aaaa1111 пропущена!
    assert_eq!(rep.skipped_entries.len(), 1);
    assert_eq!(rep.skipped_entries[0].rel_tl_path, "day1.rpy");
    assert_eq!(
        rep.skipped_entries[0].tl_id.as_deref(),
        Some("day1_aaaa1111")
    );
    assert_eq!(rep.skipped_entries[0].reason, ExportSkipReason::NotFound);
    assert_eq!(db.overview().unwrap().dirty_files_count, 1);

    // 2. Дублирование блока с тем же tl_id и строки Save -> неоднозначное совпадение (Ambiguous).
    let duplicated_disk = r#"translate russian day1_aaaa1111:

    # m "Hello, [player]!"
    m ""

translate russian day1_aaaa1111:

    # m "Hello, [player]!"
    m ""

translate russian strings:

    old "Save"
    new ""

    old "Save"
    new ""
"#;
    std::fs::write(&tl_file, duplicated_disk).unwrap();
    let rep_amb = db.export_dirty_files(&tl_dir, true).unwrap();
    assert_eq!(rep_amb.files_exported, 0);
    assert_eq!(rep_amb.entries_written, 0);
    assert_eq!(rep_amb.skipped_entries.len(), 2);
    assert!(rep_amb
        .skipped_entries
        .iter()
        .all(|s| s.reason == ExportSkipReason::Ambiguous));
    assert_eq!(db.overview().unwrap().dirty_files_count, 1);

    // 3. После разрешения конфликта (и даже со вставкой постороннего блока сверху!) повторный Sync переносит всё.
    let resolved_shifted = format!(
        "translate russian extra_00000000:\n\n    # \"Inserted\"\n    \"\"\n\n{original_disk}"
    );
    std::fs::write(&tl_file, &resolved_shifted).unwrap();
    let rep_ok = db.export_dirty_files(&tl_dir, true).unwrap();
    assert_eq!(rep_ok.files_exported, 1);
    assert_eq!(rep_ok.entries_written, 2);
    assert!(rep_ok.skipped_entries.is_empty());
    assert_eq!(db.overview().unwrap().dirty_files_count, 0);
    let disk_after = std::fs::read_to_string(&tl_file).unwrap();
    assert!(disk_after.contains("m \"Привет, [player]!\""));
    assert!(disk_after.contains("new \"Сохранить\""));

    // 4. Ноль записей допустим, когда текст уже совпадает на диске (без пропусков).
    db.update_entry_text(entries[0].id, "Привет, [player]!", None)
        .unwrap();
    assert_eq!(db.overview().unwrap().dirty_files_count, 1);
    let rep_noop = db.export_dirty_files(&tl_dir, false).unwrap();
    assert_eq!(rep_noop.files_exported, 1);
    assert_eq!(rep_noop.entries_written, 0);
    assert!(rep_noop.skipped_entries.is_empty());
    assert_eq!(db.overview().unwrap().dirty_files_count, 0);

    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn r3_rollback_refuses_newer_text_or_status_and_syncs_tm_on_normal_rollback() {
    let dir = temp_dir("r3-rollback-guard");
    let tl_dir = dir.join("game/tl/russian");
    std::fs::create_dir_all(&tl_dir).unwrap();
    let tl_file = tl_dir.join("day1.rpy");
    let initial_disk = r#"translate russian day1_aaaa1111:

    # m "Hello!"
    m ""

translate russian day1_bbbb2222:

    # m "Goodbye!"
    m ""

translate russian strings:

    old "Save"
    new ""

    old "Save"
    new "Сохранить (база)"
"#;
    std::fs::write(&tl_file, initial_disk).unwrap();
    let initial_bytes = std::fs::read(&tl_file).unwrap();

    let db_path = project_db_path_for_lang(&dir, "russian");
    let mut db = ProjectDb::open(&db_path).unwrap();
    db.import_tl_dir(&tl_dir, None).unwrap();
    let entries = db.query_entries(&EntryFilter::default()).unwrap();
    let e_text = entries[0].id;
    let e_status = entries[1].id;
    let e_save_empty = entries[2].id;

    // 1. Принимаем предложение для e_text, затем вручную правим текст -> откат должен безопасно отказать!
    let st1 = db
        .stage_edits(
            None,
            &[StageEditInput {
                entry_id: e_text,
                proposed_text: "Привет (ИИ)".into(),
                expected_rev: Some(entries[0].rev),
                reason: None,
            }],
        )
        .unwrap();
    let cp1 = db
        .accept_single(st1.outcomes[0].staged_id, None, false)
        .unwrap()
        .checkpoint_id
        .unwrap();

    db.update_entry_text(e_text, "Привет (ручная правка)", None)
        .unwrap();

    let err_text = db.rollback_checkpoint(cp1).unwrap_err();
    match err_text {
        ProjectError::RollbackConflict {
            checkpoint_id,
            conflicts,
        } => {
            assert_eq!(checkpoint_id, cp1);
            assert_eq!(conflicts.len(), 1);
            assert_eq!(conflicts[0].entry_id, e_text);
            assert_eq!(conflicts[0].current_text, "Привет (ручная правка)");
            assert_eq!(conflicts[0].expected_text, "Привет (ИИ)");
        }
        other => panic!("ожидался RollbackConflict, получено: {other:?}"),
    }

    // Повторно открываем файловую БД: ручная правка, TM и сам чекпоинт нетронуты!
    drop(db);
    let mut db = ProjectDb::open(&db_path).unwrap();
    assert_eq!(
        db.get_entry(e_text).unwrap().current_text,
        "Привет (ручная правка)"
    );
    assert_eq!(
        db.find_tm_exact("Hello!").unwrap().unwrap().translated_text,
        "Привет (ручная правка)"
    );
    assert!(db.list_checkpoints(20).unwrap().iter().any(|c| c.id == cp1));

    // 2. Принимаем предложение для e_status в draft, затем меняем только статус на approved -> откат отказывает!
    let st2 = db
        .stage_edits(
            None,
            &[StageEditInput {
                entry_id: e_status,
                proposed_text: "Пока!".into(),
                expected_rev: Some(db.get_entry(e_status).unwrap().rev),
                reason: None,
            }],
        )
        .unwrap();
    let cp2 = db
        .accept_single(st2.outcomes[0].staged_id, None, false)
        .unwrap()
        .checkpoint_id
        .unwrap();
    db.set_entry_review_status(e_status, ReviewStatus::Approved)
        .unwrap();

    assert!(matches!(
        db.rollback_checkpoint(cp2),
        Err(ProjectError::RollbackConflict { .. })
    ));
    assert_eq!(
        db.get_entry(e_status).unwrap().review_status,
        ReviewStatus::Approved
    );
    assert!(db.list_checkpoints(20).unwrap().iter().any(|c| c.id == cp2));

    // 3. Нормальный откат без конфликта: побайтовый цикл export -> rollback -> export и синхронная TM!
    // Вернём e_text и e_status к исходному виду и экспортируем, чтобы проверить побайтовый цикл для e_save_empty.
    let e_save_before_rev = db.get_entry(e_save_empty).unwrap().rev;
    // Для Save уже есть живая вторая строка "Сохранить (база)".
    assert_eq!(
        db.find_tm_exact("Save").unwrap().unwrap().translated_text,
        "Сохранить (база)"
    );
    let st3 = db
        .stage_edits(
            None,
            &[StageEditInput {
                entry_id: e_save_empty,
                proposed_text: "Сохранить (новый)".into(),
                expected_rev: Some(e_save_before_rev),
                reason: None,
            }],
        )
        .unwrap();
    let cp3 = db
        .accept_single(st3.outcomes[0].staged_id, None, false)
        .unwrap()
        .checkpoint_id
        .unwrap();
    assert_eq!(
        db.find_tm_exact("Save").unwrap().unwrap().translated_text,
        "Сохранить (новый)"
    );
    // Откат cp3 восстанавливает e_save_empty в "" и синхронно возвращает TM на живой вариант "Сохранить (база)"!
    assert_eq!(db.rollback_checkpoint(cp3).unwrap(), 1);
    assert_eq!(db.get_entry(e_save_empty).unwrap().current_text, "");
    assert_eq!(
        db.find_tm_exact("Save").unwrap().unwrap().translated_text,
        "Сохранить (база)"
    );

    // Отдельный чистый проект для побайтового цикла export -> rollback -> export и полной очистки TM.
    let dir2 = temp_dir("r3-byte-cycle");
    let tl2 = dir2.join("game/tl/russian");
    std::fs::create_dir_all(&tl2).unwrap();
    let f2 = tl2.join("day1.rpy");
    std::fs::write(&f2, &initial_bytes).unwrap();
    let mut db2 = ProjectDb::open(&project_db_path_for_lang(&dir2, "russian")).unwrap();
    db2.import_tl_dir(&tl2, None).unwrap();
    let row0 = db2.query_entries(&EntryFilter::default()).unwrap()[0].clone();
    let s0 = db2
        .stage_edits(
            None,
            &[StageEditInput {
                entry_id: row0.id,
                proposed_text: "Привет!".into(),
                expected_rev: Some(row0.rev),
                reason: None,
            }],
        )
        .unwrap();
    let cp_clean = db2
        .accept_single(s0.outcomes[0].staged_id, None, false)
        .unwrap()
        .checkpoint_id
        .unwrap();
    db2.export_dirty_files(&tl2, false).unwrap();
    assert_ne!(std::fs::read(&f2).unwrap(), initial_bytes);
    assert_eq!(
        db2.find_tm_exact("Hello!")
            .unwrap()
            .unwrap()
            .translated_text,
        "Привет!"
    );

    db2.rollback_checkpoint(cp_clean).unwrap();
    assert!(db2.find_tm_exact("Hello!").unwrap().is_none());
    db2.export_dirty_files(&tl2, false).unwrap();
    assert_eq!(std::fs::read(&f2).unwrap(), initial_bytes);

    std::fs::remove_dir_all(&dir).ok();
    std::fs::remove_dir_all(&dir2).ok();
}

#[test]
#[ignore = "R7 synthetic 50k multi-file benchmark"]
fn r7_50k_synthetic_benchmark() {
    use std::fmt::Write as _;
    use std::time::Instant;

    const FILES: usize = 20;
    const PER_FILE: usize = 2_500;
    const TOTAL: usize = FILES * PER_FILE;

    let dir = temp_dir("r7-50k-bench");
    let tl_dir = dir.join("game/tl/russian");
    std::fs::create_dir_all(&tl_dir).unwrap();

    for f in 0..FILES {
        let mut buf = String::with_capacity(PER_FILE * 110);
        for i in 0..PER_FILE {
            let _ = writeln!(
                buf,
                "translate russian f{f:02}_{i:05}:\n    # s \"Dialogue line {f}-{i} with [player] and some realistic visual novel text.\"\n    s \"\"\n"
            );
        }
        std::fs::write(tl_dir.join(format!("day_{f:02}.rpy")), buf).unwrap();
    }

    let db_path = project_db_path_for_lang(&dir, "russian");
    let mut db = ProjectDb::open(&db_path).unwrap();

    let t_import = Instant::now();
    let imp = db.import_tl_dir(&tl_dir, None).unwrap();
    let import_ms = t_import.elapsed().as_secs_f64() * 1000.0;
    assert_eq!(imp.entries_inserted, TOTAL);

    let files = db.list_files().unwrap();
    assert_eq!(files.len(), FILES);
    let first_file_id = files[0].id;

    // Ставим 500 staged-правок в первом файле (имитация активного батча).
    let first_rows = db
        .query_entries(&EntryFilter {
            file_id: Some(first_file_id),
            ..Default::default()
        })
        .unwrap();
    let stage_inputs: Vec<StageEditInput> = first_rows
        .iter()
        .take(500)
        .map(|r| StageEditInput {
            entry_id: r.id,
            proposed_text: format!("Перевод строки {} для [player].", r.order_index),
            expected_rev: Some(r.rev),
            reason: Some("batch #1".into()),
        })
        .collect();
    db.stage_edits(None, &stage_inputs).unwrap();

    let t_state = Instant::now();
    let ov = db.overview().unwrap();
    let list_f = db.list_files().unwrap();
    let ext = db.check_external_modifications(&tl_dir).unwrap();
    let state_ms = t_state.elapsed().as_secs_f64() * 1000.0;
    assert_eq!(ov.total_entries, TOTAL);
    assert_eq!(list_f.len(), FILES);
    assert!(ext.is_empty());

    let t_one = Instant::now();
    let one_rows = db
        .query_entries(&EntryFilter {
            file_id: Some(first_file_id),
            ..Default::default()
        })
        .unwrap();
    let one_query_ms = t_one.elapsed().as_secs_f64() * 1000.0;
    let t_one_ser = Instant::now();
    let one_json = serde_json::to_vec(&one_rows).unwrap();
    let one_ser_ms = t_one_ser.elapsed().as_secs_f64() * 1000.0;
    assert_eq!(one_rows.len(), PER_FILE);

    let t_all = Instant::now();
    let all_rows = db.query_entries(&EntryFilter::default()).unwrap();
    let all_query_ms = t_all.elapsed().as_secs_f64() * 1000.0;
    let t_all_ser = Instant::now();
    let all_json = serde_json::to_vec(&all_rows).unwrap();
    let all_ser_ms = t_all_ser.elapsed().as_secs_f64() * 1000.0;
    assert_eq!(all_rows.len(), TOTAL);

    let t_prev = Instant::now();
    let prev_rows = db
        .query_entries(&EntryFilter {
            only_staged: true,
            limit: Some(6),
            ..Default::default()
        })
        .unwrap();
    let prev_ms = t_prev.elapsed().as_secs_f64() * 1000.0;
    let prev_json = serde_json::to_vec(&prev_rows).unwrap();
    assert_eq!(prev_rows.len(), 6);

    println!("=== R7 50k Synthetic Benchmark (20 files x 2,500 = {TOTAL} entries, 500 staged) ===");
    println!("import_tl_dir: {:.1} ms", import_ms);
    println!(
        "project_state (overview+list_files+sha256): {:.1} ms",
        state_ms
    );
    println!(
        "one_file (2,500 rows): query={:.1} ms, json_ser={:.1} ms, payload={:.2} MB ({} bytes)",
        one_query_ms,
        one_ser_ms,
        one_json.len() as f64 / (1024.0 * 1024.0),
        one_json.len()
    );
    println!(
        "whole_project (50,000 rows): query={:.1} ms, json_ser={:.1} ms, payload={:.2} MB ({} bytes)",
        all_query_ms,
        all_ser_ms,
        all_json.len() as f64 / (1024.0 * 1024.0),
        all_json.len()
    );
    println!(
        "staged_preview (limit=6): query={:.1} ms, payload={:.2} KB ({} bytes)",
        prev_ms,
        prev_json.len() as f64 / 1024.0,
        prev_json.len()
    );

    drop(db);
    std::fs::remove_dir_all(&dir).ok();
}

const TWO_BLOCKS: &str = r#"translate russian day1_aaaa1111:

    # m "Hello!"
    m "Привет!"

translate russian day1_bbbb2222:

    # m "Goodbye!"
    m "Пока!"
"#;

const FIRST_BLOCK_ONLY: &str = r#"translate russian day1_aaaa1111:

    # m "Hello!"
    m "Привет!"
"#;

fn setup_tl(name: &str, files: &[(&str, &[u8])]) -> (PathBuf, PathBuf, ProjectDb) {
    let dir = temp_dir(name);
    let tl_dir = dir.join("game/tl/russian");
    std::fs::create_dir_all(&tl_dir).unwrap();
    for (rel, bytes) in files {
        std::fs::write(tl_dir.join(rel), bytes).unwrap();
    }
    let db = ProjectDb::open(&project_db_path_for_lang(&dir, "russian")).unwrap();
    (dir, tl_dir, db)
}

fn entry_by_tl_id(db: &ProjectDb, tl_id: &str) -> retr_project::EntryRow {
    db.query_entries(&EntryFilter::default())
        .unwrap()
        .into_iter()
        .find(|e| e.tl_id.as_deref() == Some(tl_id))
        .unwrap()
}

#[test]
fn removed_block_is_marked_missing_and_does_not_block_sync() {
    let (dir, tl_dir, mut db) = setup_tl("missing-mark", &[("day1.rpy", TWO_BLOCKS.as_bytes())]);
    db.import_tl_dir(&tl_dir, None).unwrap();
    std::fs::write(tl_dir.join("day1.rpy"), FIRST_BLOCK_ONLY).unwrap();

    let rep = db.import_tl_dir(&tl_dir, None).unwrap();
    assert_eq!(rep.entries_missing, 1);
    let ghost = entry_by_tl_id(&db, "day1_bbbb2222");
    assert!(ghost.missing_on_disk);
    assert_eq!(ghost.current_text, "Пока!");
    assert_eq!(db.overview().unwrap().total_entries, 1);
    assert_eq!(db.list_files().unwrap()[0].total_entries, 1);
    let live = db
        .query_entries(&EntryFilter {
            exclude_missing: true,
            ..Default::default()
        })
        .unwrap();
    assert_eq!(live.len(), 1);

    // Правки живой строки синхронизируются сколько угодно раз.
    let live_id = live[0].id;
    for text in ["Здравствуй!", "Приветик!"] {
        db.update_entry_text(live_id, text, None).unwrap();
        let exp = db.export_dirty_files(&tl_dir, false).unwrap();
        assert!(exp.is_complete());
        assert_eq!(exp.files_exported, 1);
        assert!(std::fs::read_to_string(tl_dir.join("day1.rpy"))
            .unwrap()
            .contains(text));
    }
    assert_eq!(db.overview().unwrap().dirty_files_count, 0);
    assert!(db.check_external_modifications(&tl_dir).unwrap().is_empty());
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn returned_empty_block_restores_saved_translation() {
    let (dir, tl_dir, mut db) = setup_tl("missing-return", &[("day1.rpy", TWO_BLOCKS.as_bytes())]);
    let tl_file = tl_dir.join("day1.rpy");
    db.import_tl_dir(&tl_dir, None).unwrap();
    let id = entry_by_tl_id(&db, "day1_bbbb2222").id;
    std::fs::write(&tl_file, FIRST_BLOCK_ONLY).unwrap();
    db.import_tl_dir(&tl_dir, None).unwrap();

    std::fs::write(&tl_file, TWO_BLOCKS.replace("Пока!", "")).unwrap();
    db.import_tl_dir(&tl_dir, None).unwrap();
    let back = entry_by_tl_id(&db, "day1_bbbb2222");
    assert_eq!(back.id, id);
    assert!(!back.missing_on_disk);
    assert_eq!(back.current_text, "Пока!");
    assert!(db.export_dirty_files(&tl_dir, false).unwrap().is_complete());
    assert_eq!(std::fs::read_to_string(&tl_file).unwrap(), TWO_BLOCKS);

    // Непустой текст на диске при возвращении важнее сохранённого.
    std::fs::write(&tl_file, FIRST_BLOCK_ONLY).unwrap();
    db.import_tl_dir(&tl_dir, None).unwrap();
    std::fs::write(&tl_file, TWO_BLOCKS.replace("Пока!", "До встречи!")).unwrap();
    db.import_tl_dir(&tl_dir, None).unwrap();
    assert_eq!(
        entry_by_tl_id(&db, "day1_bbbb2222").current_text,
        "До встречи!"
    );
    std::fs::remove_dir_all(&dir).ok();
}

/// Исчезнувший файл не держит Sync и предупреждение о внешних изменениях, а правки в нём не теряются.
#[test]
fn vanished_file_keeps_edits_and_recovers_when_it_returns() {
    let (dir, tl_dir, mut db) = setup_tl(
        "file-vanished",
        &[
            ("day1.rpy", TWO_BLOCKS.as_bytes()),
            (
                "day2.rpy",
                b"translate russian day2_cccc3333:\n\n    # m \"Hm\"\n    m \"X\"\n",
            ),
        ],
    );
    let tl_file = tl_dir.join("day1.rpy");
    db.import_tl_dir(&tl_dir, None).unwrap();
    let id = entry_by_tl_id(&db, "day1_aaaa1111").id;
    db.update_entry_text(id, "Здравствуй!", None).unwrap();

    std::fs::remove_file(&tl_file).unwrap();
    assert_eq!(
        db.check_external_modifications(&tl_dir).unwrap(),
        vec!["day1.rpy"]
    );
    assert_eq!(db.import_tl_dir(&tl_dir, None).unwrap().entries_missing, 2);
    assert_eq!(db.import_tl_dir(&tl_dir, None).unwrap().entries_missing, 0);
    assert!(db.check_external_modifications(&tl_dir).unwrap().is_empty());
    let ov = db.overview().unwrap();
    assert_eq!((ov.total_entries, ov.dirty_files_count), (1, 0));
    assert!(db.export_dirty_files(&tl_dir, false).unwrap().is_complete());
    assert!(!tl_file.exists());

    // Файл вернулся со старым текстом: несохранённая правка — конфликт, а не молчаливая потеря.
    std::fs::write(&tl_file, TWO_BLOCKS).unwrap();
    assert_eq!(
        db.check_external_modifications(&tl_dir).unwrap(),
        vec!["day1.rpy"]
    );
    let rep = db.import_tl_dir(&tl_dir, None).unwrap();
    assert_eq!(rep.conflicts, vec!["day1.rpy"]);
    assert_eq!(
        entry_by_tl_id(&db, "day1_aaaa1111").current_text,
        "Здравствуй!"
    );
    assert_eq!(db.overview().unwrap().dirty_files_count, 1);
    assert!(!db.export_dirty_files(&tl_dir, false).unwrap().is_complete());
    assert!(db.export_dirty_files(&tl_dir, true).unwrap().is_complete());
    assert!(std::fs::read_to_string(&tl_file)
        .unwrap()
        .contains("Здравствуй!"));
    assert_eq!(db.overview().unwrap().total_entries, 3);
    assert_eq!(db.missing_entries_count().unwrap(), 0);
    std::fs::remove_dir_all(&dir).ok();
}

/// Проекты, уже застрявшие на прежней версии: строки нет на диске, но пометки в БД ещё нет.
#[test]
fn legacy_stuck_file_heals_after_reporting_missing_entry_once() {
    let (dir, tl_dir, mut db) = setup_tl("missing-legacy", &[("day1.rpy", TWO_BLOCKS.as_bytes())]);
    let tl_file = tl_dir.join("day1.rpy");
    db.import_tl_dir(&tl_dir, None).unwrap();
    let id = entry_by_tl_id(&db, "day1_aaaa1111").id;
    db.update_entry_text(id, "Здравствуй!", None).unwrap();
    std::fs::write(&tl_file, FIRST_BLOCK_ONLY).unwrap();

    let first = db.export_dirty_files(&tl_dir, true).unwrap();
    assert_eq!(first.skipped_entries.len(), 1);
    assert_eq!(db.overview().unwrap().dirty_files_count, 1);
    assert!(db.check_external_modifications(&tl_dir).unwrap().is_empty());

    let second = db.export_dirty_files(&tl_dir, false).unwrap();
    assert!(second.is_complete());
    assert_eq!(db.overview().unwrap().dirty_files_count, 0);
    assert!(std::fs::read_to_string(&tl_file)
        .unwrap()
        .contains("Здравствуй!"));
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn non_utf8_file_is_reported_and_left_untouched() {
    // «Привет» в cp1251.
    let mut cp1251 = b"translate russian strings:\n\n    old \"Hi\"\n    new \"".to_vec();
    cp1251.extend([0xCF, 0xF0, 0xE8, 0xE2, 0xE5, 0xF2]);
    cp1251.extend(b"\"\n");
    let (dir, tl_dir, mut db) = setup_tl(
        "non-utf8",
        &[
            ("a_bad.rpy", &cp1251),
            ("b_good.rpy", TWO_BLOCKS.as_bytes()),
        ],
    );
    let rep = db.import_tl_dir(&tl_dir, None).unwrap();
    assert_eq!(rep.encoding_errors, vec!["a_bad.rpy"]);
    assert_eq!(rep.entries_inserted, 2);

    // Файл, уже известный базе, стал не-UTF-8: даже принудительный Sync его не трогает.
    let id = entry_by_tl_id(&db, "day1_aaaa1111").id;
    db.update_entry_text(id, "Здравствуй!", None).unwrap();
    std::fs::write(tl_dir.join("b_good.rpy"), &cp1251).unwrap();
    let exp = db.export_dirty_files(&tl_dir, true).unwrap();
    assert_eq!(exp.failed_files.len(), 1);
    assert_eq!(
        exp.failed_files[0].reason,
        ExportFailReason::InvalidEncoding
    );
    assert_eq!(std::fs::read(tl_dir.join("a_bad.rpy")).unwrap(), cp1251);
    assert_eq!(std::fs::read(tl_dir.join("b_good.rpy")).unwrap(), cp1251);
    assert_eq!(db.overview().unwrap().dirty_files_count, 1);
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn conflict_or_missing_file_does_not_stop_other_files() {
    let block = |id: &str| format!("translate russian {id}:\n\n    # \"Hi\"\n    \"\"\n");
    let (a, b, c) = (block("a_1"), block("b_1"), block("c_1"));
    let (dir, tl_dir, mut db) = setup_tl(
        "partial-sync",
        &[
            ("a.rpy", a.as_bytes()),
            ("b.rpy", b.as_bytes()),
            ("c.rpy", c.as_bytes()),
        ],
    );
    db.import_tl_dir(&tl_dir, None).unwrap();
    for id in ["a_1", "b_1", "c_1"] {
        let eid = entry_by_tl_id(&db, id).id;
        db.update_entry_text(eid, "Привет", None).unwrap();
    }
    let external = format!("# правка снаружи\n{a}");
    std::fs::write(tl_dir.join("a.rpy"), &external).unwrap();
    std::fs::remove_file(tl_dir.join("b.rpy")).unwrap();

    let rep = db.export_dirty_files(&tl_dir, false).unwrap();
    assert_eq!(rep.files_exported, 1);
    let failed: Vec<_> = rep
        .failed_files
        .iter()
        .map(|f| (f.rel_tl_path.as_str(), f.reason))
        .collect();
    assert_eq!(
        failed,
        vec![
            ("a.rpy", ExportFailReason::ExternalModified),
            ("b.rpy", ExportFailReason::Other)
        ]
    );
    assert_eq!(
        std::fs::read_to_string(tl_dir.join("a.rpy")).unwrap(),
        external
    );
    assert!(std::fs::read_to_string(tl_dir.join("c.rpy"))
        .unwrap()
        .contains("Привет"));
    assert_eq!(db.overview().unwrap().dirty_files_count, 2);
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn v3_database_gets_missing_on_disk_column() {
    let (dir, tl_dir, mut db) = setup_tl("migrate-v4", &[("day1.rpy", TWO_BLOCKS.as_bytes())]);
    db.import_tl_dir(&tl_dir, None).unwrap();
    drop(db);
    let path = project_db_path_for_lang(&dir, "russian");
    let conn = rusqlite::Connection::open(&path).unwrap();
    conn.execute_batch("ALTER TABLE entries DROP COLUMN missing_on_disk;")
        .unwrap();
    drop(conn);
    let db = ProjectDb::open(&path).unwrap();
    let rows = db.query_entries(&EntryFilter::default()).unwrap();
    assert_eq!(rows.len(), 2);
    assert!(rows.iter().all(|e| !e.missing_on_disk));
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn forced_sync_picks_up_blocks_added_outside() {
    let (dir, tl_dir, mut db) =
        setup_tl("forced-new", &[("day1.rpy", FIRST_BLOCK_ONLY.as_bytes())]);
    let tl_file = tl_dir.join("day1.rpy");
    db.import_tl_dir(&tl_dir, None).unwrap();
    let first = entry_by_tl_id(&db, "day1_aaaa1111");
    db.update_entry_text(
        first.id,
        "Здравствуй!",
        Some(retr_project::ReviewStatus::Approved),
    )
    .unwrap();
    std::fs::write(&tl_file, TWO_BLOCKS).unwrap();

    let rep = db.export_dirty_files(&tl_dir, true).unwrap();
    assert!(rep.is_complete());
    assert_eq!(rep.entries_added, 1);
    let kept = entry_by_tl_id(&db, "day1_aaaa1111");
    assert_eq!(kept.id, first.id);
    assert_eq!(kept.current_text, "Здравствуй!");
    assert_eq!(kept.review_status, retr_project::ReviewStatus::Approved);
    let added = entry_by_tl_id(&db, "day1_bbbb2222");
    assert_eq!(added.current_text, "Пока!");

    // Новая строка полноценная: правка доходит до диска, повторный Sync ничего не добавляет.
    db.update_entry_text(added.id, "До завтра!", None).unwrap();
    let rep = db.export_dirty_files(&tl_dir, false).unwrap();
    assert_eq!((rep.files_exported, rep.entries_added), (1, 0));
    assert_eq!(
        std::fs::read_to_string(&tl_file).unwrap(),
        TWO_BLOCKS
            .replace("Привет!", "Здравствуй!")
            .replace("Пока!", "До завтра!")
    );
    std::fs::remove_dir_all(&dir).ok();
}

/// Если файл нельзя заменить целиком, прежнее содержимое должно остаться нетронутым.
#[cfg(windows)]
#[test]
fn locked_file_is_reported_and_keeps_its_content() {
    use std::os::windows::fs::OpenOptionsExt;
    const FILE_SHARE_READ_WRITE: u32 = 3;
    let (dir, tl_dir, mut db) = setup_tl("locked", &[("day1.rpy", FIRST_BLOCK_ONLY.as_bytes())]);
    let tl_file = tl_dir.join("day1.rpy");
    db.import_tl_dir(&tl_dir, None).unwrap();
    let id = entry_by_tl_id(&db, "day1_aaaa1111").id;
    db.update_entry_text(id, "Здравствуй!", None).unwrap();

    let lock = std::fs::OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ_WRITE)
        .open(&tl_file)
        .unwrap();
    let rep = db.export_dirty_files(&tl_dir, false).unwrap();
    assert_eq!(rep.failed_files.len(), 1);
    assert_eq!(rep.failed_files[0].reason, ExportFailReason::Other);
    assert_eq!(std::fs::read_to_string(&tl_file).unwrap(), FIRST_BLOCK_ONLY);
    assert_eq!(std::fs::read_dir(&tl_dir).unwrap().count(), 1);

    drop(lock);
    assert!(db.export_dirty_files(&tl_dir, false).unwrap().is_complete());
    assert!(std::fs::read_to_string(&tl_file)
        .unwrap()
        .contains("Здравствуй!"));
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn progress_counts_every_live_line_exactly_once() {
    const BLOCKS: &str = "translate russian a_1:\n\n    # m \"One\"\n    m \"Один\"\n\n\
translate russian a_2:\n\n    # m \"Two\"\n    m \"\"\n\n\
translate russian a_3:\n\n    # m \"Three\"\n    m \"Три\"\n\n\
translate russian a_4:\n\n    # m \"Four\"\n    m \"\"\n\n\
translate russian a_5:\n\n    # m \"Five\"\n    m \"Пять\"\n";
    let (dir, tl_dir, mut db) = setup_tl(
        "progress",
        &[
            ("day1.rpy", BLOCKS.as_bytes()),
            ("day2.rpy", TWO_BLOCKS.as_bytes()),
        ],
    );
    db.import_tl_dir(&tl_dir, None).unwrap();
    let id = |db: &ProjectDb, tl_id: &str| entry_by_tl_id(db, tl_id).id;
    let (approved, draft) = (id(&db, "a_1"), id(&db, "a_3"));
    db.approve_entries(&[approved]).unwrap();
    let stage = |entry_id: i64, text: &str| StageEditInput {
        entry_id,
        proposed_text: text.into(),
        expected_rev: None,
        reason: None,
    };
    // Предложения к пустой строке (два варианта), к черновику и к строке, которая исчезнет.
    let (two, ghost) = (id(&db, "a_2"), id(&db, "a_5"));
    db.stage_edits(None, &[stage(two, "Два"), stage(ghost, "Пятёрка")])
        .unwrap();
    db.stage_edits(None, &[stage(two, "Двойка")]).unwrap();
    db.stage_edits(None, &[stage(draft, "Тройка")]).unwrap();
    let without_last = BLOCKS.split("translate russian a_5").next().unwrap();
    std::fs::write(tl_dir.join("day1.rpy"), without_last).unwrap();
    db.import_tl_dir(&tl_dir, None).unwrap();
    assert!(entry_by_tl_id(&db, "a_5").missing_on_disk);
    assert_eq!(
        entry_by_tl_id(&db, "a_4").review_status,
        ReviewStatus::Untranslated
    );

    let sum = |p: LineProgress| p.staged + p.untranslated + p.draft + p.approved;
    let files = db.list_files().unwrap();
    assert_eq!(
        files[0].progress,
        LineProgress {
            staged: 2,
            untranslated: 1,
            draft: 0,
            approved: 1
        }
    );
    let mut total = LineProgress::default();
    for f in &files {
        assert_eq!(sum(f.progress), f.total_entries, "{}", f.rel_tl_path);
        total += f.progress;
    }
    let overview = db.overview().unwrap();
    assert_eq!(overview.progress, total);
    assert_eq!(sum(overview.progress), overview.total_entries);
    for file_id in [None, Some(files[0].id)] {
        for scene in db.list_scenes(file_id).unwrap() {
            assert_eq!(sum(scene.progress), scene.total_entries);
        }
    }
    // Исчезнувшая из игры реплика говорящему не засчитывается.
    let spoken: usize = db.speaker_counts().unwrap().values().sum();
    let tagged = db
        .query_entries(&EntryFilter::default())
        .unwrap()
        .iter()
        .filter(|e| e.speaker_tag.is_some() && !e.missing_on_disk)
        .count();
    assert_eq!(spoken, tagged);
    assert!(db.speaker_counts().unwrap()["m"] >= 4);
    drop(db);
    std::fs::remove_dir_all(&dir).ok();
}
