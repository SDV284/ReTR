//! Двухслойный движок Review, Staging, Merge и откатов чекпоинтов.

use std::collections::{BTreeSet, HashMap, HashSet};

use retr_qa::{
    lint_entry_with_rules, BlockKind, GlossaryTerm, QaInput, QaRuleContext, QaStatus,
    QaSuppressionRule,
};
use rusqlite::{params, OptionalExtension};

use crate::error::{ProjectError, Result};
use crate::model::{
    CharacterCard, CheckpointRow, GlossaryEntry, MergeReport, MergeScope, QaSuppressionRuleRow,
    RejectTarget, ReviewStatus, RollbackConflictEntry, StageEditInput, StageEditOutcome,
    StageEditsReport,
};
use crate::{normalize_tm_key, now_ts, ProjectDb};

/// Синхронизирует `tm_entries` для заданных нормализованных оригиналов по актуальным живым строкам `entries`.
fn sync_tm_keys_tx(
    tx: &rusqlite::Transaction<'_>,
    affected_norms: &HashSet<String>,
    now: i64,
) -> Result<()> {
    if affected_norms.is_empty() {
        return Ok(());
    }

    let mut best: HashMap<String, (String, String, i64, i64)> = HashMap::new();
    {
        let mut stmt = tx.prepare(
            "SELECT original_text, current_text, updated_at
             FROM entries
             WHERE trim(current_text) != '' AND qa_status != 'error'
             ORDER BY updated_at DESC, id DESC",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, i64>(2)?,
            ))
        })?;
        for row in rows {
            let (orig, cur, ts) = row?;
            let norm = normalize_tm_key(&orig);
            if !affected_norms.contains(&norm) {
                continue;
            }
            best.entry(norm)
                .and_modify(|entry| {
                    entry.2 += 1;
                })
                .or_insert((orig, cur, 1, ts));
        }
    }

    for norm in affected_norms {
        if let Some((orig, trans, hits, ts)) = best.get(norm) {
            tx.execute(
                "INSERT INTO tm_entries (normalized_orig, original_text, translated_text, hits, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5)
                 ON CONFLICT(normalized_orig) DO UPDATE SET
                    original_text = excluded.original_text,
                    translated_text = excluded.translated_text,
                    hits = excluded.hits,
                    updated_at = excluded.updated_at",
                params![norm, orig, trans, hits, (*ts).max(now)],
            )?;
        } else {
            tx.execute("DELETE FROM tm_entries WHERE normalized_orig = ?1", [norm])?;
        }
    }
    Ok(())
}

impl ProjectDb {
    /// Ручное редактирование строки в слое 1 (`entries`).
    /// Инкрементирует `rev` (любые существующие `staged_edits` с меньшим `base_rev`
    /// автоматически станут `stale`), пересчитывает QA и помечает файл `dirty_export = 1`.
    pub fn update_entry_text(
        &mut self,
        entry_id: i64,
        new_text: &str,
        review_status_override: Option<ReviewStatus>,
    ) -> Result<(i64, QaStatus)> {
        let glossary: Vec<GlossaryTerm> = self
            .load_glossary_entries()?
            .iter()
            .map(GlossaryTerm::from)
            .collect();
        let rules: Vec<QaSuppressionRule> = self
            .list_qa_rules()?
            .iter()
            .map(QaSuppressionRule::from)
            .collect();
        let now = now_ts();
        let tx = self.conn.transaction()?;

        let (file_id, orig, block_kind_s, old_rev, scene_label, speaker_tag, file_rel_path): (
            i64,
            String,
            String,
            i64,
            Option<String>,
            Option<String>,
            String,
        ) = tx
            .query_row(
                "SELECT e.file_id, e.original_text, e.block_kind, e.rev,
                        e.scene_label, e.speaker_tag, f.rel_tl_path
                 FROM entries e
                 JOIN files f ON f.id = e.file_id
                 WHERE e.id = ?1",
                [entry_id],
                |r| {
                    Ok((
                        r.get(0)?,
                        r.get(1)?,
                        r.get(2)?,
                        r.get(3)?,
                        r.get(4)?,
                        r.get(5)?,
                        r.get(6)?,
                    ))
                },
            )
            .optional()?
            .ok_or_else(|| ProjectError::NotFound(format!("entry {entry_id}")))?;

        let status = review_status_override.unwrap_or_else(|| {
            if new_text.trim().is_empty() {
                ReviewStatus::Untranslated
            } else {
                ReviewStatus::Draft
            }
        });

        let bk = BlockKind::parse(&block_kind_s);
        let qa = lint_entry_with_rules(
            &QaInput {
                original_text: &orig,
                translated_text: new_text,
                block_kind: bk,
                glossary: &glossary,
                allow_empty: status == ReviewStatus::Untranslated,
            },
            &QaRuleContext {
                file_rel_path: Some(&file_rel_path),
                scene_label: scene_label.as_deref(),
                speaker_tag: speaker_tag.as_deref(),
                block_kind: Some(bk),
            },
            &rules,
            &[],
        );
        let qa_json = serde_json::to_string(&qa.issues)?;
        let new_rev = old_rev + 1;

        tx.execute(
            "UPDATE entries
             SET current_text = ?1, rev = ?2, review_status = ?3,
                 qa_status = ?4, qa_json = ?5, updated_at = ?6
             WHERE id = ?7",
            params![
                new_text,
                new_rev,
                status.as_str(),
                qa.status.as_str(),
                qa_json,
                now,
                entry_id
            ],
        )?;
        tx.execute(
            "UPDATE files SET dirty_export = 1, updated_at = ?1 WHERE id = ?2",
            params![now, file_id],
        )?;

        if !orig.trim().is_empty() && !new_text.trim().is_empty() && qa.status != QaStatus::Error {
            let norm = normalize_tm_key(&orig);
            if !norm.is_empty() {
                tx.execute(
                    "INSERT INTO tm_entries (normalized_orig, original_text, translated_text, hits, updated_at)
                     VALUES (?1, ?2, ?3, 1, ?4)
                     ON CONFLICT(normalized_orig) DO UPDATE SET
                        translated_text = excluded.translated_text,
                        hits = tm_entries.hits + 1,
                        updated_at = excluded.updated_at",
                    params![norm, orig, new_text, now],
                )?;
            }
        } else if !orig.trim().is_empty() {
            let norm = normalize_tm_key(&orig);
            if !norm.is_empty() {
                let mut affected = HashSet::new();
                affected.insert(norm);
                sync_tm_keys_tx(&tx, &affected, now)?;
            }
        }

        tx.commit()?;
        Ok((new_rev, qa.status))
    }

    /// Записывает предложенные агентом/батчем правки в слой 2 (`staged_edits`).
    ///
    /// Гарантирует два ключевых инварианта:
    /// 1. `base_rev` фиксируется из `expected_rev` (момент чтения), позволяя детектировать `stale`-конфликты.
    /// 2. Не более одного `pending`-кандидата на пару `(entry_id, run_id)`: повторный вызов в том же
    ///    запуске (например, QA-ретрай) переводит старую попытку этого `run_id` в `superseded`.
    pub fn stage_edits(
        &mut self,
        run_id: Option<i64>,
        edits: &[StageEditInput],
    ) -> Result<StageEditsReport> {
        let glossary: Vec<GlossaryTerm> = self
            .load_glossary_entries()?
            .iter()
            .map(GlossaryTerm::from)
            .collect();
        let rules: Vec<QaSuppressionRule> = self
            .list_qa_rules()?
            .iter()
            .map(QaSuppressionRule::from)
            .collect();
        let now = now_ts();
        let mut report = StageEditsReport::default();

        let tx = self.conn.transaction()?;
        for edit in edits {
            let (orig, block_kind_s, cur_rev, scene_label, speaker_tag, file_rel_path): (
                String,
                String,
                i64,
                Option<String>,
                Option<String>,
                String,
            ) = tx
                .query_row(
                    "SELECT e.original_text, e.block_kind, e.rev,
                            e.scene_label, e.speaker_tag, f.rel_tl_path
                     FROM entries e
                     JOIN files f ON f.id = e.file_id
                     WHERE e.id = ?1",
                    [edit.entry_id],
                    |r| {
                        Ok((
                            r.get(0)?,
                            r.get(1)?,
                            r.get(2)?,
                            r.get(3)?,
                            r.get(4)?,
                            r.get(5)?,
                        ))
                    },
                )
                .optional()?
                .ok_or_else(|| ProjectError::NotFound(format!("entry {}", edit.entry_id)))?;

            let base_rev = edit.expected_rev.unwrap_or(cur_rev);
            let is_stale = base_rev < cur_rev;

            let superseded_previous = if let Some(rid) = run_id {
                tx.execute(
                    "UPDATE staged_edits SET state = 'superseded'
                     WHERE entry_id = ?1 AND run_id = ?2 AND state = 'pending'",
                    params![edit.entry_id, rid],
                )?
            } else {
                0
            };

            let bk = BlockKind::parse(&block_kind_s);
            let qa = lint_entry_with_rules(
                &QaInput {
                    original_text: &orig,
                    translated_text: &edit.proposed_text,
                    block_kind: bk,
                    glossary: &glossary,
                    allow_empty: false,
                },
                &QaRuleContext {
                    file_rel_path: Some(&file_rel_path),
                    scene_label: scene_label.as_deref(),
                    speaker_tag: speaker_tag.as_deref(),
                    block_kind: Some(bk),
                },
                &rules,
                &[],
            );
            let qa_json = serde_json::to_string(&qa.issues)?;

            tx.execute(
                "INSERT INTO staged_edits (
                    entry_id, run_id, base_rev, proposed_text, reason,
                    qa_status, qa_json, state, created_at
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 'pending', ?8)",
                params![
                    edit.entry_id,
                    run_id,
                    base_rev,
                    edit.proposed_text,
                    edit.reason,
                    qa.status.as_str(),
                    qa_json,
                    now
                ],
            )?;
            let staged_id = tx.last_insert_rowid();

            if qa.status == QaStatus::Error {
                report.error_count += 1;
            } else if qa.status == QaStatus::Warning {
                report.warning_count += 1;
            }
            if is_stale {
                report.stale_count += 1;
            }

            report.outcomes.push(StageEditOutcome {
                staged_id,
                entry_id: edit.entry_id,
                base_rev,
                current_rev: cur_rev,
                is_stale,
                superseded_previous,
                qa_status: qa.status,
                qa_issues: qa.issues,
            });
        }
        tx.commit()?;
        Ok(report)
    }

    /// Принимает конкретную staged-правку (опционально с ручной доработкой и/или сразу `approved`).
    /// Создаёт чекпоинт для отката; остальные `pending`-кандидаты этой строки становятся `superseded`.
    pub fn accept_single(
        &mut self,
        staged_id: i64,
        override_text: Option<&str>,
        mark_approved: bool,
    ) -> Result<MergeReport> {
        let glossary: Vec<GlossaryTerm> = self
            .load_glossary_entries()?
            .iter()
            .map(GlossaryTerm::from)
            .collect();
        let rules: Vec<QaSuppressionRule> = self
            .list_qa_rules()?
            .iter()
            .map(QaSuppressionRule::from)
            .collect();
        let now = now_ts();
        let tx = self.conn.transaction()?;

        let (entry_id, run_id, proposed_text, state): (i64, Option<i64>, String, String) = tx
            .query_row(
                "SELECT entry_id, run_id, proposed_text, state FROM staged_edits WHERE id = ?1",
                [staged_id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )
            .optional()?
            .ok_or_else(|| ProjectError::NotFound(format!("staged_edit {staged_id}")))?;

        if state != "pending" {
            return Err(ProjectError::InvalidArgument(format!(
                "staged_edit {staged_id} уже обработана (state = {state})"
            )));
        }

        let (
            file_id,
            orig,
            before_text,
            before_status,
            old_rev,
            block_kind_s,
            scene_label,
            speaker_tag,
            file_rel_path,
        ): (
            i64,
            String,
            String,
            String,
            i64,
            String,
            Option<String>,
            Option<String>,
            String,
        ) = tx.query_row(
            "SELECT e.file_id, e.original_text, e.current_text, e.review_status, e.rev,
                    e.block_kind, e.scene_label, e.speaker_tag, f.rel_tl_path
             FROM entries e
             JOIN files f ON f.id = e.file_id
             WHERE e.id = ?1",
            [entry_id],
            |r| {
                Ok((
                    r.get(0)?,
                    r.get(1)?,
                    r.get(2)?,
                    r.get(3)?,
                    r.get(4)?,
                    r.get(5)?,
                    r.get(6)?,
                    r.get(7)?,
                    r.get(8)?,
                ))
            },
        )?;

        let final_text = override_text.unwrap_or(&proposed_text);
        let after_status = if mark_approved {
            ReviewStatus::Approved
        } else {
            ReviewStatus::Draft
        };
        let bk = BlockKind::parse(&block_kind_s);
        let qa = lint_entry_with_rules(
            &QaInput {
                original_text: &orig,
                translated_text: final_text,
                block_kind: bk,
                glossary: &glossary,
                allow_empty: false,
            },
            &QaRuleContext {
                file_rel_path: Some(&file_rel_path),
                scene_label: scene_label.as_deref(),
                speaker_tag: speaker_tag.as_deref(),
                block_kind: Some(bk),
            },
            &rules,
            &[],
        );
        let qa_json = serde_json::to_string(&qa.issues)?;

        tx.execute(
            "INSERT INTO checkpoints (kind, label, run_id, created_at)
             VALUES ('entries', ?1, ?2, ?3)",
            params![
                if mark_approved {
                    "Утверждена реплика"
                } else {
                    "Реплика принята в черновик"
                },
                run_id,
                now
            ],
        )?;
        let cp_id = tx.last_insert_rowid();

        tx.execute(
            "INSERT INTO checkpoint_deltas (checkpoint_id, entry_id, before_text, after_text, before_status, after_status)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![
                cp_id,
                entry_id,
                before_text,
                final_text,
                before_status,
                after_status.as_str()
            ],
        )?;

        tx.execute(
            "UPDATE entries
             SET current_text = ?1, rev = ?2, review_status = ?3,
                 qa_status = ?4, qa_json = ?5, updated_at = ?6
             WHERE id = ?7",
            params![
                final_text,
                old_rev + 1,
                after_status.as_str(),
                qa.status.as_str(),
                qa_json,
                now,
                entry_id
            ],
        )?;
        tx.execute(
            "UPDATE staged_edits SET state = 'accepted' WHERE id = ?1",
            [staged_id],
        )?;
        tx.execute(
            "UPDATE staged_edits SET state = 'superseded'
             WHERE entry_id = ?1 AND id != ?2 AND state = 'pending'",
            params![entry_id, staged_id],
        )?;
        tx.execute(
            "UPDATE files SET dirty_export = 1, updated_at = ?1 WHERE id = ?2",
            params![now, file_id],
        )?;

        if !orig.trim().is_empty() && !final_text.trim().is_empty() && qa.status != QaStatus::Error
        {
            let norm = normalize_tm_key(&orig);
            if !norm.is_empty() {
                tx.execute(
                    "INSERT INTO tm_entries (normalized_orig, original_text, translated_text, hits, updated_at)
                     VALUES (?1, ?2, ?3, 1, ?4)
                     ON CONFLICT(normalized_orig) DO UPDATE SET
                        translated_text = excluded.translated_text,
                        hits = tm_entries.hits + 1,
                        updated_at = excluded.updated_at",
                    params![norm, orig, final_text, now],
                )?;
            }
        }

        tx.commit()?;
        Ok(MergeReport {
            checkpoint_id: Some(cp_id),
            accepted_count: 1,
            ..Default::default()
        })
    }

    /// Массовый мердж одним чекпоинтом. Статус `approved` ставит только при `mark_approved`,
    /// то есть по явному решению человека, иначе строки остаются черновиками.
    /// Пропускает:
    /// - конфликты (`base_rev < entries.rev`);
    /// - строки с >1 конкурирующим `pending`-кандидатом;
    /// - при `clean_only = true` — любые строки с `qa_status != 'ok'`.
    pub fn accept_scope(
        &mut self,
        scope: &MergeScope,
        clean_only: bool,
        mark_approved: bool,
    ) -> Result<MergeReport> {
        let after_status = if mark_approved {
            ReviewStatus::Approved
        } else {
            ReviewStatus::Draft
        };
        let glossary: Vec<GlossaryTerm> = self
            .load_glossary_entries()?
            .iter()
            .map(GlossaryTerm::from)
            .collect();
        let rules: Vec<QaSuppressionRule> = self
            .list_qa_rules()?
            .iter()
            .map(QaSuppressionRule::from)
            .collect();
        let now = now_ts();
        let tx = self.conn.transaction()?;

        #[derive(Debug)]
        struct Candidate {
            staged_id: i64,
            entry_id: i64,
            file_id: i64,
            order_index: i64,
            run_id: Option<i64>,
            base_rev: i64,
            entry_rev: i64,
            proposed_text: String,
            staged_qa_status: String,
            orig: String,
            before_text: String,
            before_status: String,
            block_kind_s: String,
            pending_count: i64,
            scene_label: Option<String>,
            speaker_tag: Option<String>,
            file_rel_path: String,
        }

        let map_candidate = |r: &rusqlite::Row<'_>| -> rusqlite::Result<Candidate> {
            Ok(Candidate {
                staged_id: r.get(0)?,
                entry_id: r.get(1)?,
                file_id: r.get(2)?,
                order_index: r.get(3)?,
                run_id: r.get(4)?,
                base_rev: r.get(5)?,
                entry_rev: r.get(6)?,
                proposed_text: r.get(7)?,
                staged_qa_status: r.get(8)?,
                orig: r.get(9)?,
                before_text: r.get(10)?,
                before_status: r.get(11)?,
                block_kind_s: r.get(12)?,
                pending_count: r.get(13)?,
                scene_label: r.get(14)?,
                speaker_tag: r.get(15)?,
                file_rel_path: r.get(16)?,
            })
        };

        let candidates: Vec<Candidate> = match scope {
            MergeScope::All => {
                let mut stmt = tx.prepare(
                    "SELECT s.id, s.entry_id, e.file_id, e.order_index, s.run_id, s.base_rev, e.rev,
                            s.proposed_text, s.qa_status, e.original_text, e.current_text,
                            e.review_status, e.block_kind,
                            (SELECT COUNT(*) FROM staged_edits s2 WHERE s2.entry_id = s.entry_id AND s2.state = 'pending'),
                            e.scene_label, e.speaker_tag, f.rel_tl_path
                     FROM staged_edits s
                     JOIN entries e ON e.id = s.entry_id
                     JOIN files f ON f.id = e.file_id
                     WHERE s.state = 'pending'
                     ORDER BY e.file_id, e.order_index, s.id",
                )?;
                let rows = stmt
                    .query_map([], map_candidate)?
                    .collect::<std::result::Result<Vec<_>, _>>()?;
                rows
            }
            MergeScope::File { file_id } => {
                let mut stmt = tx.prepare(
                    "SELECT s.id, s.entry_id, e.file_id, e.order_index, s.run_id, s.base_rev, e.rev,
                            s.proposed_text, s.qa_status, e.original_text, e.current_text,
                            e.review_status, e.block_kind,
                            (SELECT COUNT(*) FROM staged_edits s2 WHERE s2.entry_id = s.entry_id AND s2.state = 'pending'),
                            e.scene_label, e.speaker_tag, f.rel_tl_path
                     FROM staged_edits s
                     JOIN entries e ON e.id = s.entry_id
                     JOIN files f ON f.id = e.file_id
                     WHERE s.state = 'pending' AND e.file_id = ?1
                     ORDER BY e.order_index, s.id",
                )?;
                let rows = stmt
                    .query_map([file_id], map_candidate)?
                    .collect::<std::result::Result<Vec<_>, _>>()?;
                rows
            }
            MergeScope::Scene {
                file_id,
                scene_label,
            } => {
                let mut stmt = tx.prepare(
                    "SELECT s.id, s.entry_id, e.file_id, e.order_index, s.run_id, s.base_rev, e.rev,
                            s.proposed_text, s.qa_status, e.original_text, e.current_text,
                            e.review_status, e.block_kind,
                            (SELECT COUNT(*) FROM staged_edits s2 WHERE s2.entry_id = s.entry_id AND s2.state = 'pending'),
                            e.scene_label, e.speaker_tag, f.rel_tl_path
                     FROM staged_edits s
                     JOIN entries e ON e.id = s.entry_id
                     JOIN files f ON f.id = e.file_id
                     WHERE s.state = 'pending' AND e.file_id = ?1 AND e.scene_label IS ?2
                     ORDER BY e.order_index, s.id",
                )?;
                let rows = stmt
                    .query_map(params![file_id, scene_label], map_candidate)?
                    .collect::<std::result::Result<Vec<_>, _>>()?;
                rows
            }
            MergeScope::StagedIds { staged_ids } => {
                let unique: Vec<i64> = staged_ids
                    .iter()
                    .copied()
                    .collect::<BTreeSet<_>>()
                    .into_iter()
                    .collect();
                let mut rows = Vec::new();
                for chunk in unique.chunks(500) {
                    let placeholders = (1..=chunk.len())
                        .map(|i| format!("?{i}"))
                        .collect::<Vec<_>>()
                        .join(",");
                    let sql = format!(
                        "SELECT s.id, s.entry_id, e.file_id, e.order_index, s.run_id, s.base_rev, e.rev,
                                s.proposed_text, s.qa_status, e.original_text, e.current_text,
                                e.review_status, e.block_kind,
                                (SELECT COUNT(*) FROM staged_edits s2 WHERE s2.entry_id = s.entry_id AND s2.state = 'pending'),
                                e.scene_label, e.speaker_tag, f.rel_tl_path
                         FROM staged_edits s
                         JOIN entries e ON e.id = s.entry_id
                         JOIN files f ON f.id = e.file_id
                         WHERE s.state = 'pending' AND s.id IN ({placeholders})"
                    );
                    let mut stmt = tx.prepare(&sql)?;
                    let chunk_rows = stmt
                        .query_map(rusqlite::params_from_iter(chunk.iter()), map_candidate)?
                        .collect::<std::result::Result<Vec<_>, _>>()?;
                    rows.extend(chunk_rows);
                }
                rows.sort_by_key(|c| (c.file_id, c.order_index, c.staged_id));
                rows
            }
        };

        let mut report = MergeReport::default();
        let mut seen_competing = BTreeSet::new();
        let mut to_apply: Vec<&Candidate> = Vec::new();

        for c in &candidates {
            if c.pending_count > 1 {
                if seen_competing.insert(c.entry_id) {
                    report.skipped_competing += 1;
                }
                continue;
            }
            if c.base_rev < c.entry_rev {
                report.skipped_conflicts += 1;
                continue;
            }
            if clean_only && c.staged_qa_status != "ok" {
                report.skipped_qa += 1;
                continue;
            }
            to_apply.push(c);
        }

        if to_apply.is_empty() {
            tx.commit()?;
            return Ok(report);
        }

        let action = match (mark_approved, clean_only) {
            (true, _) => "Утверждено",
            (false, true) => "Принято без замечаний",
            (false, false) => "Принято в черновики",
        };
        let label = match scope {
            MergeScope::All => format!("{action}: весь проект"),
            MergeScope::File { file_id } => {
                let path: String = tx.query_row(
                    "SELECT rel_tl_path FROM files WHERE id = ?1",
                    [file_id],
                    |r| r.get(0),
                )?;
                format!("{action}: {path}")
            }
            MergeScope::Scene { scene_label, .. } => match scene_label {
                Some(name) => format!("{action}: метка {name}"),
                None => format!("{action}: реплики вне меток"),
            },
            MergeScope::StagedIds { .. } => action.to_string(),
        };
        let first_run_id = to_apply.first().and_then(|c| c.run_id);
        tx.execute(
            "INSERT INTO checkpoints (kind, label, run_id, created_at) VALUES ('entries', ?1, ?2, ?3)",
            params![label, first_run_id, now],
        )?;
        let cp_id = tx.last_insert_rowid();
        let mut dirty_files = BTreeSet::new();

        for c in &to_apply {
            let bk = BlockKind::parse(&c.block_kind_s);
            let qa = lint_entry_with_rules(
                &QaInput {
                    original_text: &c.orig,
                    translated_text: &c.proposed_text,
                    block_kind: bk,
                    glossary: &glossary,
                    allow_empty: false,
                },
                &QaRuleContext {
                    file_rel_path: Some(&c.file_rel_path),
                    scene_label: c.scene_label.as_deref(),
                    speaker_tag: c.speaker_tag.as_deref(),
                    block_kind: Some(bk),
                },
                &rules,
                &[],
            );
            let qa_json = serde_json::to_string(&qa.issues)?;

            tx.execute(
                "INSERT INTO checkpoint_deltas (checkpoint_id, entry_id, before_text, after_text, before_status, after_status)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![
                    cp_id,
                    c.entry_id,
                    c.before_text,
                    c.proposed_text,
                    c.before_status,
                    after_status.as_str()
                ],
            )?;
            tx.execute(
                "UPDATE entries
                 SET current_text = ?1, rev = ?2, review_status = ?3,
                     qa_status = ?4, qa_json = ?5, updated_at = ?6
                 WHERE id = ?7",
                params![
                    c.proposed_text,
                    c.entry_rev + 1,
                    after_status.as_str(),
                    qa.status.as_str(),
                    qa_json,
                    now,
                    c.entry_id
                ],
            )?;
            tx.execute(
                "UPDATE staged_edits SET state = 'accepted' WHERE id = ?1",
                [c.staged_id],
            )?;
            dirty_files.insert(c.file_id);

            if !c.orig.trim().is_empty()
                && !c.proposed_text.trim().is_empty()
                && qa.status != QaStatus::Error
            {
                let norm = normalize_tm_key(&c.orig);
                if !norm.is_empty() {
                    tx.execute(
                        "INSERT INTO tm_entries (normalized_orig, original_text, translated_text, hits, updated_at)
                         VALUES (?1, ?2, ?3, 1, ?4)
                         ON CONFLICT(normalized_orig) DO UPDATE SET
                            translated_text = excluded.translated_text,
                            hits = tm_entries.hits + 1,
                            updated_at = excluded.updated_at",
                        params![norm, c.orig, c.proposed_text, now],
                    )?;
                }
            }
        }

        for fid in dirty_files {
            tx.execute(
                "UPDATE files SET dirty_export = 1, updated_at = ?1 WHERE id = ?2",
                params![now, fid],
            )?;
        }

        tx.commit()?;
        report.checkpoint_id = Some(cp_id);
        report.accepted_count = to_apply.len();
        Ok(report)
    }

    /// Отклоняет `pending` предложения без изменения `entries`.
    pub fn reject_scope(&mut self, target: &RejectTarget) -> Result<usize> {
        let changed = match target {
            RejectTarget::StagedId { staged_id } => self.conn.execute(
                "UPDATE staged_edits SET state = 'rejected' WHERE id = ?1 AND state = 'pending'",
                [staged_id],
            )?,
            RejectTarget::StagedIds { staged_ids } => {
                let unique: Vec<i64> = staged_ids
                    .iter()
                    .copied()
                    .collect::<BTreeSet<_>>()
                    .into_iter()
                    .collect();
                if unique.is_empty() {
                    0
                } else {
                    let tx = self.conn.transaction()?;
                    let mut total = 0usize;
                    for chunk in unique.chunks(500) {
                        let placeholders = (1..=chunk.len())
                            .map(|i| format!("?{i}"))
                            .collect::<Vec<_>>()
                            .join(",");
                        let sql = format!(
                            "UPDATE staged_edits SET state = 'rejected' WHERE state = 'pending' AND id IN ({placeholders})"
                        );
                        total += tx.execute(&sql, rusqlite::params_from_iter(chunk.iter()))?;
                    }
                    tx.commit()?;
                    total
                }
            }
            RejectTarget::Entry { entry_id } => self.conn.execute(
                "UPDATE staged_edits SET state = 'rejected' WHERE entry_id = ?1 AND state = 'pending'",
                [entry_id],
            )?,
            RejectTarget::File { file_id } => self.conn.execute(
                "UPDATE staged_edits SET state = 'rejected'
                 WHERE state = 'pending' AND entry_id IN (SELECT id FROM entries WHERE file_id = ?1)",
                [file_id],
            )?,
            RejectTarget::Scene {
                file_id,
                scene_label,
            } => self.conn.execute(
                "UPDATE staged_edits SET state = 'rejected'
                 WHERE state = 'pending' AND entry_id IN (
                    SELECT id FROM entries WHERE file_id = ?1 AND scene_label IS ?2
                 )",
                params![file_id, scene_label],
            )?,
            RejectTarget::All => self.conn.execute(
                "UPDATE staged_edits SET state = 'rejected' WHERE state = 'pending'",
                [],
            )?,
        };
        Ok(changed)
    }

    /// Помечает строки как литературно вычитанные человеком (`approved`).
    pub fn approve_entries(&mut self, entry_ids: &[i64]) -> Result<usize> {
        if entry_ids.is_empty() {
            return Ok(0);
        }
        let now = now_ts();
        let tx = self.conn.transaction()?;
        let mut updated = 0usize;
        for &eid in entry_ids {
            let n = tx.execute(
                "UPDATE entries SET review_status = 'approved', updated_at = ?1
                 WHERE id = ?2 AND trim(current_text) != ''",
                params![now, eid],
            )?;
            updated += n;
        }
        tx.commit()?;
        Ok(updated)
    }

    /// Откатывает чекпоинт (либо `entries` через `checkpoint_deltas`, либо `bible` через `bible_revisions`).
    /// Для чекпоинтов `entries` сначала проверяет, что ни одна строка не получила более свежих
    /// изменений текста или статуса; при конфликте возвращает `ProjectError::RollbackConflict`,
    /// не изменяя ни строки, ни TM, ни сам чекпоинт. При нормальном откате синхронизирует `tm_entries`.
    pub fn rollback_checkpoint(&mut self, checkpoint_id: i64) -> Result<usize> {
        let glossary: Vec<GlossaryTerm> = self
            .load_glossary_entries()?
            .iter()
            .map(GlossaryTerm::from)
            .collect();
        let rules: Vec<QaSuppressionRule> = self
            .list_qa_rules()?
            .iter()
            .map(QaSuppressionRule::from)
            .collect();
        let now = now_ts();
        let tx = self.conn.transaction()?;

        let kind: String = tx
            .query_row(
                "SELECT kind FROM checkpoints WHERE id = ?1",
                [checkpoint_id],
                |r| r.get(0),
            )
            .optional()?
            .ok_or_else(|| ProjectError::NotFound(format!("checkpoint {checkpoint_id}")))?;

        let mut restored = 0usize;

        if kind == "entries" {
            struct EntryDelta {
                entry_id: i64,
                before_text: String,
                after_text: String,
                before_status: String,
                after_status: String,
            }
            struct CurrentRow {
                file_id: i64,
                rel_tl_path: String,
                order_index: i64,
                tl_id: Option<String>,
                orig: String,
                current_text: String,
                review_status: String,
                block_kind_s: String,
                scene_label: Option<String>,
                speaker_tag: Option<String>,
                old_rev: i64,
            }

            let deltas: Vec<EntryDelta> = {
                let mut stmt = tx.prepare(
                    "SELECT entry_id, before_text, after_text, before_status, after_status
                     FROM checkpoint_deltas WHERE checkpoint_id = ?1 ORDER BY entry_id ASC",
                )?;
                let rows = stmt
                    .query_map([checkpoint_id], |r| {
                        Ok(EntryDelta {
                            entry_id: r.get(0)?,
                            before_text: r.get(1)?,
                            after_text: r.get(2)?,
                            before_status: r.get(3)?,
                            after_status: r.get(4)?,
                        })
                    })?
                    .collect::<std::result::Result<Vec<_>, _>>()?;
                rows
            };

            let mut resolved_rows: Vec<(EntryDelta, CurrentRow)> = Vec::with_capacity(deltas.len());
            let mut conflicts: Vec<RollbackConflictEntry> = Vec::new();

            for delta in deltas {
                let current_opt: Option<CurrentRow> = tx
                    .query_row(
                        "SELECT e.file_id, f.rel_tl_path, e.order_index, e.tl_id, e.original_text,
                                e.current_text, e.review_status, e.block_kind, e.scene_label,
                                e.speaker_tag, e.rev
                         FROM entries e
                         JOIN files f ON f.id = e.file_id
                         WHERE e.id = ?1",
                        [delta.entry_id],
                        |r| {
                            Ok(CurrentRow {
                                file_id: r.get(0)?,
                                rel_tl_path: r.get(1)?,
                                order_index: r.get(2)?,
                                tl_id: r.get(3)?,
                                orig: r.get(4)?,
                                current_text: r.get(5)?,
                                review_status: r.get(6)?,
                                block_kind_s: r.get(7)?,
                                scene_label: r.get(8)?,
                                speaker_tag: r.get(9)?,
                                old_rev: r.get(10)?,
                            })
                        },
                    )
                    .optional()?;

                let Some(cur) = current_opt else {
                    conflicts.push(RollbackConflictEntry {
                        entry_id: delta.entry_id,
                        file_id: 0,
                        rel_tl_path: "<удалена>".to_string(),
                        order_index: 0,
                        tl_id: None,
                        expected_text: delta.after_text,
                        current_text: String::new(),
                        expected_status: delta.after_status,
                        current_status: "<missing>".to_string(),
                    });
                    continue;
                };

                if cur.current_text != delta.after_text || cur.review_status != delta.after_status {
                    conflicts.push(RollbackConflictEntry {
                        entry_id: delta.entry_id,
                        file_id: cur.file_id,
                        rel_tl_path: cur.rel_tl_path,
                        order_index: cur.order_index,
                        tl_id: cur.tl_id,
                        expected_text: delta.after_text,
                        current_text: cur.current_text,
                        expected_status: delta.after_status,
                        current_status: cur.review_status,
                    });
                    continue;
                }

                resolved_rows.push((delta, cur));
            }

            if !conflicts.is_empty() {
                return Err(ProjectError::RollbackConflict {
                    checkpoint_id,
                    conflicts,
                });
            }

            let mut dirty_files = BTreeSet::new();
            let mut affected_tm_norms = HashSet::new();

            for (delta, cur) in resolved_rows {
                let status = ReviewStatus::parse(&delta.before_status);
                let bk = BlockKind::parse(&cur.block_kind_s);
                let qa = lint_entry_with_rules(
                    &QaInput {
                        original_text: &cur.orig,
                        translated_text: &delta.before_text,
                        block_kind: bk,
                        glossary: &glossary,
                        allow_empty: status == ReviewStatus::Untranslated,
                    },
                    &QaRuleContext {
                        file_rel_path: Some(&cur.rel_tl_path),
                        scene_label: cur.scene_label.as_deref(),
                        speaker_tag: cur.speaker_tag.as_deref(),
                        block_kind: Some(bk),
                    },
                    &rules,
                    &[],
                );
                let qa_json = serde_json::to_string(&qa.issues)?;

                tx.execute(
                    "UPDATE entries
                     SET current_text = ?1, rev = ?2, review_status = ?3,
                         qa_status = ?4, qa_json = ?5, updated_at = ?6
                     WHERE id = ?7",
                    params![
                        delta.before_text,
                        cur.old_rev + 1,
                        status.as_str(),
                        qa.status.as_str(),
                        qa_json,
                        now,
                        delta.entry_id
                    ],
                )?;
                // Отменено решение, а не работа агента: принятое предложение снова ждёт решения.
                tx.execute(
                    "UPDATE staged_edits SET state = 'pending', base_rev = ?1
                     WHERE id = (SELECT MAX(id) FROM staged_edits
                                 WHERE entry_id = ?2 AND state = 'accepted' AND proposed_text = ?3)",
                    params![cur.old_rev + 1, delta.entry_id, delta.after_text],
                )?;
                dirty_files.insert(cur.file_id);
                let norm = normalize_tm_key(&cur.orig);
                if !norm.is_empty() {
                    affected_tm_norms.insert(norm);
                }
                restored += 1;
            }

            for fid in dirty_files {
                tx.execute(
                    "UPDATE files SET dirty_export = 1, updated_at = ?1 WHERE id = ?2",
                    params![now, fid],
                )?;
            }

            sync_tm_keys_tx(&tx, &affected_tm_norms, now)?;
        } else if kind == "bible" {
            let revs: Vec<(String, String, Option<String>)> = {
                let mut stmt = tx.prepare(
                    "SELECT section, item_key, before_json
                     FROM bible_revisions WHERE checkpoint_id = ?1 ORDER BY id DESC",
                )?;
                let rows = stmt
                    .query_map([checkpoint_id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
                    .collect::<std::result::Result<Vec<_>, _>>()?;
                rows
            };

            let mut touched_glossary_or_qa = false;
            for (section, item_key, before_json) in revs {
                match section.as_str() {
                    "rules" => {
                        let prev: String = before_json
                            .as_deref()
                            .and_then(|j| serde_json::from_str(j).ok())
                            .unwrap_or_default();
                        tx.execute(
                            "INSERT INTO project_meta (key, value) VALUES ('style_rules_md', ?1)
                             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                            [prev],
                        )?;
                        restored += 1;
                    }
                    "character" => {
                        if let Some(ref bj) = before_json {
                            let card: CharacterCard = serde_json::from_str(bj)?;
                            let addr_json = serde_json::to_string(&card.addressing)?;
                            tx.execute(
                                "INSERT INTO characters (tag, original_name, translated_name, gender, speech_style, addressing_json, notes)
                                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
                                 ON CONFLICT(tag) DO UPDATE SET
                                    original_name = excluded.original_name,
                                    translated_name = excluded.translated_name,
                                    gender = excluded.gender,
                                    speech_style = excluded.speech_style,
                                    addressing_json = excluded.addressing_json,
                                    notes = excluded.notes",
                                params![
                                    card.tag,
                                    card.original_name,
                                    card.translated_name,
                                    card.gender,
                                    card.speech_style,
                                    addr_json,
                                    card.notes
                                ],
                            )?;
                        } else {
                            tx.execute("DELETE FROM characters WHERE tag = ?1", [&item_key])?;
                        }
                        restored += 1;
                    }
                    "glossary" => {
                        if let Some(ref bj) = before_json {
                            let g: GlossaryEntry = serde_json::from_str(bj)?;
                            let fjson = serde_json::to_string(&g.forbidden)?;
                            tx.execute(
                                "INSERT INTO glossary (source_term, target_term, case_sensitive, forbidden_json, notes)
                                 VALUES (?1, ?2, ?3, ?4, ?5)
                                 ON CONFLICT(source_term) DO UPDATE SET
                                    target_term = excluded.target_term,
                                    case_sensitive = excluded.case_sensitive,
                                    forbidden_json = excluded.forbidden_json,
                                    notes = excluded.notes",
                                params![
                                    g.source_term,
                                    g.target_term,
                                    i64::from(g.case_sensitive),
                                    fjson,
                                    g.notes
                                ],
                            )?;
                        } else {
                            tx.execute("DELETE FROM glossary WHERE source_term = ?1", [&item_key])?;
                        }
                        touched_glossary_or_qa = true;
                        restored += 1;
                    }
                    "qa_rule" => {
                        if let Some(ref bj) = before_json {
                            let r: QaSuppressionRuleRow = serde_json::from_str(bj)?;
                            tx.execute(
                                "INSERT INTO qa_suppression_rules (
                                    id, qa_code, scope, scope_value, pattern_type, pattern_value,
                                    reason, enabled, created_by, run_id, created_at
                                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)
                                 ON CONFLICT(id) DO UPDATE SET
                                    qa_code = excluded.qa_code,
                                    scope = excluded.scope,
                                    scope_value = excluded.scope_value,
                                    pattern_type = excluded.pattern_type,
                                    pattern_value = excluded.pattern_value,
                                    reason = excluded.reason,
                                    enabled = excluded.enabled",
                                params![
                                    r.id,
                                    r.qa_code,
                                    r.scope,
                                    r.scope_value,
                                    r.pattern_type,
                                    r.pattern_value,
                                    r.reason,
                                    i64::from(r.enabled),
                                    r.created_by,
                                    r.run_id,
                                    r.created_at
                                ],
                            )?;
                        } else if let Ok(rule_id) = item_key.parse::<i64>() {
                            tx.execute(
                                "DELETE FROM qa_suppression_rules WHERE id = ?1",
                                [rule_id],
                            )?;
                        }
                        touched_glossary_or_qa = true;
                        restored += 1;
                    }
                    _ => {}
                }
            }
            if touched_glossary_or_qa {
                crate::bible::recompute_all_qa_tx(&tx)?;
            }
        }

        tx.execute("DELETE FROM checkpoints WHERE id = ?1", [checkpoint_id])?;
        tx.commit()?;
        Ok(restored)
    }

    pub fn list_checkpoints(&self, limit: usize) -> Result<Vec<CheckpointRow>> {
        let mut stmt = self.conn.prepare(
            "SELECT c.id, c.kind, c.label, c.run_id, c.created_at,
                    CASE WHEN c.kind = 'bible'
                         THEN (SELECT COUNT(*) FROM bible_revisions b WHERE b.checkpoint_id = c.id)
                         ELSE (SELECT COUNT(*) FROM checkpoint_deltas d WHERE d.checkpoint_id = c.id)
                    END AS items_count
             FROM checkpoints c
             ORDER BY c.id DESC
             LIMIT ?1",
        )?;
        let rows = stmt
            .query_map([limit as i64], |r| {
                Ok(CheckpointRow {
                    id: r.get(0)?,
                    kind: r.get(1)?,
                    label: r.get(2)?,
                    run_id: r.get(3)?,
                    created_at: r.get(4)?,
                    items_count: r.get::<_, i64>(5)? as usize,
                })
            })?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        Ok(rows)
    }
}
