//! Управление QA-резолвами (`qa_resolutions`) и проектными правилами подавления
//! (`qa_suppression_rules`) с защитным инвариантом для агентов.

use std::collections::HashMap;

use retr_qa::{
    lint_entry_with_rules, BlockKind, GlossaryTerm, QaCode, QaInput, QaReport, QaRuleContext,
    QaSuppressionRule,
};
use rusqlite::{params, OptionalExtension};

use crate::error::{ProjectError, Result};
use crate::model::{
    QaAction, QaResolutionRow, QaSuppressionRuleInput, QaSuppressionRuleRow, ReviewStatus,
};
use crate::{now_ts, ProjectDb};

impl ProjectDb {
    /// Загружает все проектные правила подавления QA.
    pub fn list_qa_rules(&self) -> Result<Vec<QaSuppressionRuleRow>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, qa_code, scope, scope_value, pattern_type, pattern_value,
                    reason, enabled, created_by, run_id, created_at
             FROM qa_suppression_rules
             ORDER BY id DESC",
        )?;
        let rows = stmt
            .query_map([], |r| {
                Ok(QaSuppressionRuleRow {
                    id: r.get(0)?,
                    qa_code: r.get(1)?,
                    scope: r.get(2)?,
                    scope_value: r.get(3)?,
                    pattern_type: r.get(4)?,
                    pattern_value: r.get(5)?,
                    reason: r.get(6)?,
                    enabled: r.get::<_, i64>(7)? != 0,
                    created_by: r.get(8)?,
                    run_id: r.get(9)?,
                    created_at: r.get(10)?,
                })
            })?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    /// Загружает точечные резолвы QA (опционально для конкретной строки).
    pub fn list_qa_resolutions(&self, entry_id: Option<i64>) -> Result<Vec<QaResolutionRow>> {
        let map_row = |r: &rusqlite::Row<'_>| {
            let act_s: String = r.get(3)?;
            Ok(QaResolutionRow {
                id: r.get(0)?,
                entry_id: r.get(1)?,
                qa_code: r.get(2)?,
                action: QaAction::parse(&act_s),
                entry_rev: r.get(4)?,
                reason: r.get(5)?,
                created_by: r.get(6)?,
                run_id: r.get(7)?,
                created_at: r.get(8)?,
            })
        };
        if let Some(eid) = entry_id {
            let mut stmt = self.conn.prepare(
                "SELECT id, entry_id, qa_code, action, entry_rev, reason, created_by, run_id, created_at
                 FROM qa_resolutions WHERE entry_id = ?1 ORDER BY id DESC",
            )?;
            let rows = stmt
                .query_map([eid], map_row)?
                .collect::<std::result::Result<Vec<_>, _>>()?;
            Ok(rows)
        } else {
            let mut stmt = self.conn.prepare(
                "SELECT id, entry_id, qa_code, action, entry_rev, reason, created_by, run_id, created_at
                 FROM qa_resolutions ORDER BY id DESC",
            )?;
            let rows = stmt
                .query_map([], map_row)?
                .collect::<std::result::Result<Vec<_>, _>>()?;
            Ok(rows)
        }
    }

    /// Возвращает актуальные `(qa_code, action)` резолвы для конкретной `(entry_id, current_rev)`.
    pub(crate) fn load_active_resolutions_for_entry(
        &self,
        entry_id: i64,
        current_rev: i64,
    ) -> Result<Vec<(String, String)>> {
        let mut stmt = self.conn.prepare(
            "SELECT qa_code, action FROM qa_resolutions
             WHERE entry_id = ?1 AND entry_rev = ?2",
        )?;
        let rows = stmt
            .query_map(params![entry_id, current_rev], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
            })?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    /// Карта всех активных резолвов (где `qa_resolutions.entry_rev = entries.rev`) для пакетного `recompute_all_qa`.
    pub(crate) fn load_all_active_resolutions_conn(
        conn: &rusqlite::Connection,
    ) -> Result<HashMap<i64, Vec<(String, String)>>> {
        let mut stmt = conn.prepare(
            "SELECT r.entry_id, r.qa_code, r.action
             FROM qa_resolutions r
             JOIN entries e ON e.id = r.entry_id
             WHERE r.entry_rev = e.rev",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
            ))
        })?;
        let mut map: HashMap<i64, Vec<(String, String)>> = HashMap::new();
        for row in rows {
            let (eid, code, act) = row?;
            map.entry(eid).or_default().push((code, act));
        }
        Ok(map)
    }

    /// Точечный резолв / игнорирование QA-находки для конкретной строки.
    ///
    /// Предохранитель:
    /// - Если `by_agent == true` и `qa_code` является критической ошибкой (`Error`),
    ///   действие принудительно понижается до `needs_human_review`, не скрывая ошибку.
    /// - Резолв привязывается к текущему `entries.rev` — после правки текста QA перепроверит строку.
    pub fn resolve_qa_issue(
        &mut self,
        entry_id: i64,
        qa_code: &str,
        action: QaAction,
        reason: &str,
        by_agent: bool,
        run_id: Option<i64>,
    ) -> Result<QaResolutionRow> {
        let code_norm = qa_code.trim().to_ascii_uppercase();
        let parsed_code = QaCode::parse(&code_norm).ok_or_else(|| {
            ProjectError::InvalidArgument(format!("неизвестный код QA: `{qa_code}`"))
        })?;
        if reason.trim().is_empty() {
            return Err(ProjectError::InvalidArgument(
                "reason обязателен при резолве/игнорировании QA".to_string(),
            ));
        }

        // Предохранитель: агент не может молча подавлять критические Error-правила.
        let effective_action = if by_agent && parsed_code.is_error() {
            QaAction::NeedsHumanReview
        } else {
            action
        };

        let (entry_rev,): (i64,) = self
            .conn
            .query_row("SELECT rev FROM entries WHERE id = ?1", [entry_id], |r| {
                Ok((r.get(0)?,))
            })
            .optional()?
            .ok_or_else(|| ProjectError::NotFound(format!("entry {entry_id}")))?;

        let now = now_ts();
        let created_by = if by_agent { "agent" } else { "human" };
        self.conn.execute(
            "INSERT INTO qa_resolutions (
                entry_id, qa_code, action, entry_rev, reason, created_by, run_id, created_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
             ON CONFLICT(entry_id, qa_code) DO UPDATE SET
                action = excluded.action,
                entry_rev = excluded.entry_rev,
                reason = excluded.reason,
                created_by = excluded.created_by,
                run_id = excluded.run_id,
                created_at = excluded.created_at",
            params![
                entry_id,
                code_norm,
                effective_action.as_str(),
                entry_rev,
                reason.trim(),
                created_by,
                run_id,
                now
            ],
        )?;

        self.recompute_entry_qa(entry_id)?;

        let row = self.conn.query_row(
            "SELECT id, entry_id, qa_code, action, entry_rev, reason, created_by, run_id, created_at
             FROM qa_resolutions WHERE entry_id = ?1 AND qa_code = ?2",
            params![entry_id, code_norm],
            |r| {
                let act_s: String = r.get(3)?;
                Ok(QaResolutionRow {
                    id: r.get(0)?,
                    entry_id: r.get(1)?,
                    qa_code: r.get(2)?,
                    action: QaAction::parse(&act_s),
                    entry_rev: r.get(4)?,
                    reason: r.get(5)?,
                    created_by: r.get(6)?,
                    run_id: r.get(7)?,
                    created_at: r.get(8)?,
                })
            },
        )?;
        Ok(row)
    }

    /// Снимает точечный резолв QA со строки и пересчитывает её QA.
    pub fn clear_qa_resolution(&mut self, entry_id: i64, qa_code: &str) -> Result<bool> {
        let code_norm = qa_code.trim().to_ascii_uppercase();
        let n = self.conn.execute(
            "DELETE FROM qa_resolutions WHERE entry_id = ?1 AND qa_code = ?2",
            params![entry_id, code_norm],
        )?;
        if n > 0 {
            self.recompute_entry_qa(entry_id)?;
        }
        Ok(n > 0)
    }

    /// Пересчитывает QA одной строки с учётом глоссария, проектных правил и актуальных `qa_resolutions`.
    pub fn recompute_entry_qa(&mut self, entry_id: i64) -> Result<QaReport> {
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

        let (orig, cur, kind_s, status_s, rev, scene_label, speaker_tag, file_rel_path): (
            String,
            String,
            String,
            String,
            i64,
            Option<String>,
            Option<String>,
            String,
        ) = self
            .conn
            .query_row(
                "SELECT e.original_text, e.current_text, e.block_kind, e.review_status,
                        e.rev, e.scene_label, e.speaker_tag, f.rel_tl_path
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
                    ))
                },
            )
            .optional()?
            .ok_or_else(|| ProjectError::NotFound(format!("entry {entry_id}")))?;

        let resolved = self.load_active_resolutions_for_entry(entry_id, rev)?;
        let bk = BlockKind::parse(&kind_s);
        let qa = lint_entry_with_rules(
            &QaInput {
                original_text: &orig,
                translated_text: &cur,
                block_kind: bk,
                glossary: &glossary,
                allow_empty: ReviewStatus::parse(&status_s) == ReviewStatus::Untranslated,
            },
            &QaRuleContext {
                file_rel_path: Some(&file_rel_path),
                scene_label: scene_label.as_deref(),
                speaker_tag: speaker_tag.as_deref(),
                block_kind: Some(bk),
            },
            &rules,
            &resolved,
        );
        let qa_json = serde_json::to_string(&qa.issues)?;
        self.conn.execute(
            "UPDATE entries SET qa_status = ?1, qa_json = ?2 WHERE id = ?3",
            params![qa.status.as_str(), qa_json, entry_id],
        )?;
        Ok(qa)
    }

    /// Создаёт или обновляет проектное правило подавления Warning-QA с записью чекпоинта.
    ///
    /// Предохранители:
    /// - Учитывает `bible_write_policy` для агента.
    /// - Запрещает создавать правила подавления для критических `Error`-кодов (`QA_VAR_MISMATCH`, `QA_TAG_MISMATCH`, `QA_ESCAPE_BROKEN`, `QA_EMPTY`).
    pub fn upsert_qa_rule(
        &mut self,
        input: &QaSuppressionRuleInput,
        by_agent: bool,
        run_id: Option<i64>,
    ) -> Result<(QaSuppressionRuleRow, i64)> {
        if by_agent && self.bible_write_policy()? == crate::model::BibleWritePolicy::ReadOnly {
            return Err(ProjectError::BibleReadOnly);
        }
        let code_norm = if input.qa_code.trim() == "*" {
            "*".to_string()
        } else {
            let norm = input.qa_code.trim().to_ascii_uppercase();
            let parsed = QaCode::parse(&norm).ok_or_else(|| {
                ProjectError::InvalidArgument(format!("неизвестный код QA: `{}`", input.qa_code))
            })?;
            if parsed.is_error() {
                return Err(ProjectError::InvalidArgument(format!(
                    "правила подавления разрешены только для Warning-кодов (код `{norm}` является Error)"
                )));
            }
            norm
        };

        if input.reason.trim().is_empty() {
            return Err(ProjectError::InvalidArgument(
                "reason обязателен для правила QA".to_string(),
            ));
        }

        let valid_scopes = ["project", "file", "scene", "speaker", "block_kind"];
        if !valid_scopes.contains(&input.scope.as_str()) {
            return Err(ProjectError::InvalidArgument(format!(
                "недопустимый scope правила QA: `{}`",
                input.scope
            )));
        }
        let valid_patterns = [
            "exact_orig",
            "contains_orig",
            "regex_orig",
            "glossary_term",
            "length_ratio",
            "always",
        ];
        if !valid_patterns.contains(&input.pattern_type.as_str()) {
            return Err(ProjectError::InvalidArgument(format!(
                "недопустимый pattern_type правила QA: `{}`",
                input.pattern_type
            )));
        }
        if input.pattern_type == "regex_orig" {
            regex::Regex::new(&input.pattern_value).map_err(|e| {
                ProjectError::InvalidArgument(format!("некорректный regex правила QA: {e}"))
            })?;
        }
        if input.pattern_type == "length_ratio" {
            let v: f64 = input.pattern_value.trim().parse().map_err(|_| {
                ProjectError::InvalidArgument("length_ratio должен быть числом (напр. 3.0)".into())
            })?;
            if !(1.0..=20.0).contains(&v) {
                return Err(ProjectError::InvalidArgument(
                    "length_ratio должен быть в диапазоне 1.0..20.0".into(),
                ));
            }
        }

        let now = now_ts();
        let created_by = if by_agent { "agent" } else { "human" };
        let tx = self.conn.transaction()?;

        let before: Option<QaSuppressionRuleRow> = if let Some(id) = input.id {
            tx.query_row(
                "SELECT id, qa_code, scope, scope_value, pattern_type, pattern_value,
                        reason, enabled, created_by, run_id, created_at
                 FROM qa_suppression_rules WHERE id = ?1",
                [id],
                |r| {
                    Ok(QaSuppressionRuleRow {
                        id: r.get(0)?,
                        qa_code: r.get(1)?,
                        scope: r.get(2)?,
                        scope_value: r.get(3)?,
                        pattern_type: r.get(4)?,
                        pattern_value: r.get(5)?,
                        reason: r.get(6)?,
                        enabled: r.get::<_, i64>(7)? != 0,
                        created_by: r.get(8)?,
                        run_id: r.get(9)?,
                        created_at: r.get(10)?,
                    })
                },
            )
            .optional()?
        } else {
            None
        };

        let rule_id = if let Some(ref b) = before {
            tx.execute(
                "UPDATE qa_suppression_rules
                 SET qa_code = ?1, scope = ?2, scope_value = ?3, pattern_type = ?4,
                     pattern_value = ?5, reason = ?6, enabled = ?7
                 WHERE id = ?8",
                params![
                    code_norm,
                    input.scope,
                    input.scope_value,
                    input.pattern_type,
                    input.pattern_value,
                    input.reason.trim(),
                    i64::from(input.enabled),
                    b.id
                ],
            )?;
            b.id
        } else {
            tx.execute(
                "INSERT INTO qa_suppression_rules (
                    qa_code, scope, scope_value, pattern_type, pattern_value,
                    reason, enabled, created_by, run_id, created_at
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
                params![
                    code_norm,
                    input.scope,
                    input.scope_value,
                    input.pattern_type,
                    input.pattern_value,
                    input.reason.trim(),
                    i64::from(input.enabled),
                    created_by,
                    run_id,
                    now
                ],
            )?;
            tx.last_insert_rowid()
        };

        let after = QaSuppressionRuleRow {
            id: rule_id,
            qa_code: code_norm.clone(),
            scope: input.scope.clone(),
            scope_value: input.scope_value.clone(),
            pattern_type: input.pattern_type.clone(),
            pattern_value: input.pattern_value.clone(),
            reason: input.reason.trim().to_string(),
            enabled: input.enabled,
            created_by: before
                .as_ref()
                .map_or_else(|| created_by.to_string(), |b| b.created_by.clone()),
            run_id: before.as_ref().map_or(run_id, |b| b.run_id),
            created_at: before.as_ref().map_or(now, |b| b.created_at),
        };

        let label = format!(
            "{}правило QA `{code_norm}`",
            if by_agent { "Agent: " } else { "" }
        );
        let cp_id = crate::bible::get_or_create_bible_checkpoint(&tx, run_id, &label, now)?;
        let before_json = before.as_ref().map(serde_json::to_string).transpose()?;
        let after_json = Some(serde_json::to_string(&after)?);
        tx.execute(
            "INSERT INTO bible_revisions (checkpoint_id, section, item_key, before_json, after_json, created_at)
             VALUES (?1, 'qa_rule', ?2, ?3, ?4, ?5)",
            params![cp_id, rule_id.to_string(), before_json, after_json, now],
        )?;
        crate::bible::refresh_grouped_bible_checkpoint_label(&tx, cp_id, by_agent)?;
        tx.commit()?;

        let _ = self.recompute_all_qa()?;
        Ok((after, cp_id))
    }

    /// Удаляет проектное правило QA с записью чекпоинта для отката и пересчитывает QA.
    pub fn delete_qa_rule(
        &mut self,
        rule_id: i64,
        by_agent: bool,
        run_id: Option<i64>,
    ) -> Result<i64> {
        if by_agent && self.bible_write_policy()? == crate::model::BibleWritePolicy::ReadOnly {
            return Err(ProjectError::BibleReadOnly);
        }
        let now = now_ts();
        let tx = self.conn.transaction()?;
        let before: QaSuppressionRuleRow = tx
            .query_row(
                "SELECT id, qa_code, scope, scope_value, pattern_type, pattern_value,
                        reason, enabled, created_by, run_id, created_at
                 FROM qa_suppression_rules WHERE id = ?1",
                [rule_id],
                |r| {
                    Ok(QaSuppressionRuleRow {
                        id: r.get(0)?,
                        qa_code: r.get(1)?,
                        scope: r.get(2)?,
                        scope_value: r.get(3)?,
                        pattern_type: r.get(4)?,
                        pattern_value: r.get(5)?,
                        reason: r.get(6)?,
                        enabled: r.get::<_, i64>(7)? != 0,
                        created_by: r.get(8)?,
                        run_id: r.get(9)?,
                        created_at: r.get(10)?,
                    })
                },
            )
            .optional()?
            .ok_or_else(|| ProjectError::NotFound(format!("qa_rule #{rule_id}")))?;

        tx.execute("DELETE FROM qa_suppression_rules WHERE id = ?1", [rule_id])?;
        let label = format!(
            "{}удалено правило QA `{}`",
            if by_agent { "Agent: " } else { "" },
            before.qa_code
        );
        let cp_id = crate::bible::get_or_create_bible_checkpoint(&tx, run_id, &label, now)?;
        let before_json = Some(serde_json::to_string(&before)?);
        tx.execute(
            "INSERT INTO bible_revisions (checkpoint_id, section, item_key, before_json, after_json, created_at)
             VALUES (?1, 'qa_rule', ?2, ?3, NULL, ?4)",
            params![cp_id, rule_id.to_string(), before_json, now],
        )?;
        crate::bible::refresh_grouped_bible_checkpoint_label(&tx, cp_id, by_agent)?;
        tx.commit()?;

        let _ = self.recompute_all_qa()?;
        Ok(cp_id)
    }
}
