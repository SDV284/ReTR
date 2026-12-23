//! Библия перевода (правила стиля, персонажи, глоссарий) с версионированием и откатом
//! (`bible_revisions` + `checkpoints`).

use std::collections::{BTreeMap, BTreeSet, HashMap};

use retr_qa::{
    lint_entry_with_rules, BlockKind, GlossaryTerm, QaInput, QaRuleContext, QaSuppressionRule,
};
use rusqlite::{params, OptionalExtension, Transaction};

use crate::error::{ProjectError, Result};
use crate::model::{
    BibleSaveBatch, BibleSnapshot, BibleWritePolicy, CharacterCard, GlossaryEntry,
    GlossaryTermInput, QaSuppressionRuleRow, ReviewStatus,
};
use crate::{now_ts, ProjectDb};

/// Находит существующий чекпоинт Библии для текущего хода агента (`run_id`) или создаёт новый.
/// Благодаря этому один ход агента, добавляющий 10 персонажей и 15 терминов, создаёт **1**
/// осмысленный групповой чекпоинт вместо 25 мелких записей, а откат всё равно возвращает всё
/// целиком в обратном порядке.
pub(crate) fn get_or_create_bible_checkpoint(
    tx: &Transaction<'_>,
    run_id: Option<i64>,
    single_label: &str,
    now: i64,
) -> Result<i64> {
    if let Some(rid) = run_id {
        if let Some(existing) = tx
            .query_row(
                "SELECT id FROM checkpoints WHERE kind = 'bible' AND run_id = ?1 ORDER BY id DESC LIMIT 1",
                [rid],
                |r| r.get::<_, i64>(0),
            )
            .optional()?
        {
            return Ok(existing);
        }
    }
    tx.execute(
        "INSERT INTO checkpoints (kind, label, run_id, created_at) VALUES ('bible', ?1, ?2, ?3)",
        params![single_label, run_id, now],
    )?;
    Ok(tx.last_insert_rowid())
}

/// Обновляет понятный заголовок группового чекпоинта, когда в него попало >1 изменения за ход.
pub(crate) fn refresh_grouped_bible_checkpoint_label(
    tx: &Transaction<'_>,
    cp_id: i64,
    by_agent: bool,
) -> Result<()> {
    let mut stmt = tx.prepare(
        "SELECT section, COUNT(*) FROM bible_revisions WHERE checkpoint_id = ?1 GROUP BY section",
    )?;
    let counts: Vec<(String, i64)> = stmt
        .query_map([cp_id], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<std::result::Result<Vec<_>, _>>()?;
    let total: i64 = counts.iter().map(|(_, c)| *c).sum();
    if total <= 1 {
        return Ok(());
    }
    let mut parts = Vec::new();
    for (sec, cnt) in &counts {
        let name = match sec.as_str() {
            "rules" => "правила",
            "character" => "перс.",
            "glossary" => "терм.",
            "qa_rule" => "QA-прав.",
            other => other,
        };
        parts.push(format!("{cnt} {name}"));
    }
    let prefix = if by_agent {
        "Ход агента: "
    } else {
        ""
    };
    let label = format!("{prefix}Библия ({total} изм.: {})", parts.join(", "));
    tx.execute(
        "UPDATE checkpoints SET label = ?1 WHERE id = ?2",
        params![label, cp_id],
    )?;
    Ok(())
}

fn load_character_in_tx(tx: &Transaction<'_>, tag: &str) -> Result<Option<CharacterCard>> {
    let row = tx
        .query_row(
            "SELECT tag, original_name, translated_name, gender, speech_style, addressing_json, notes
             FROM characters WHERE tag = ?1",
            [tag],
            |r| {
                let addr_json: String = r.get(5)?;
                let addressing = serde_json::from_str(&addr_json).unwrap_or_default();
                Ok(CharacterCard {
                    tag: r.get(0)?,
                    original_name: r.get(1)?,
                    translated_name: r.get(2)?,
                    gender: r.get(3)?,
                    speech_style: r.get(4)?,
                    addressing,
                    notes: r.get(6)?,
                })
            },
        )
        .optional()?;
    Ok(row)
}

fn load_glossary_in_tx(tx: &Transaction<'_>, source_term: &str) -> Result<Option<GlossaryEntry>> {
    let row = tx
        .query_row(
            "SELECT id, source_term, target_term, case_sensitive, forbidden_json, notes
             FROM glossary WHERE source_term = ?1",
            [source_term],
            |r| {
                let fjson: String = r.get(4)?;
                Ok(GlossaryEntry {
                    id: r.get(0)?,
                    source_term: r.get(1)?,
                    target_term: r.get(2)?,
                    case_sensitive: r.get::<_, i64>(3)? != 0,
                    forbidden: serde_json::from_str(&fjson).unwrap_or_default(),
                    notes: r.get(5)?,
                })
            },
        )
        .optional()?;
    Ok(row)
}

pub(crate) fn recompute_all_qa_tx(tx: &Transaction<'_>) -> Result<usize> {
    let glossary: Vec<GlossaryTerm> = {
        let mut stmt = tx.prepare(
            "SELECT id, source_term, target_term, case_sensitive, forbidden_json, notes
             FROM glossary ORDER BY source_term COLLATE NOCASE ASC",
        )?;
        let rows = stmt
            .query_map([], |r| {
                let fjson: String = r.get(4)?;
                Ok(GlossaryEntry {
                    id: r.get(0)?,
                    source_term: r.get(1)?,
                    target_term: r.get(2)?,
                    case_sensitive: r.get::<_, i64>(3)? != 0,
                    forbidden: serde_json::from_str(&fjson).unwrap_or_default(),
                    notes: r.get(5)?,
                })
            })?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        rows.iter().map(GlossaryTerm::from).collect()
    };

    let rules: Vec<QaSuppressionRule> = {
        let mut stmt = tx.prepare(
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
        rows.iter().map(QaSuppressionRule::from).collect()
    };

    let resolutions: HashMap<i64, Vec<(String, String)>> =
        ProjectDb::load_all_active_resolutions_conn(tx)?;

    let mut count = 0usize;

    {
        struct EntryQaRow {
            id: i64,
            orig: String,
            cur: String,
            kind_s: String,
            status_s: String,
            scene_label: Option<String>,
            speaker_tag: Option<String>,
            file_rel_path: String,
        }
        let mut select = tx.prepare(
            "SELECT e.id, e.original_text, e.current_text, e.block_kind, e.review_status,
                    e.scene_label, e.speaker_tag, f.rel_tl_path
             FROM entries e
             JOIN files f ON f.id = e.file_id",
        )?;
        let rows: Vec<EntryQaRow> = select
            .query_map([], |r| {
                Ok(EntryQaRow {
                    id: r.get(0)?,
                    orig: r.get(1)?,
                    cur: r.get(2)?,
                    kind_s: r.get(3)?,
                    status_s: r.get(4)?,
                    scene_label: r.get(5)?,
                    speaker_tag: r.get(6)?,
                    file_rel_path: r.get(7)?,
                })
            })?
            .collect::<std::result::Result<_, _>>()?;
        drop(select);

        let mut upd =
            tx.prepare("UPDATE entries SET qa_status = ?1, qa_json = ?2 WHERE id = ?3")?;
        for row in rows {
            let bk = BlockKind::parse(&row.kind_s);
            let resolved = resolutions.get(&row.id).map(Vec::as_slice).unwrap_or(&[]);
            let qa = lint_entry_with_rules(
                &QaInput {
                    original_text: &row.orig,
                    translated_text: &row.cur,
                    block_kind: bk,
                    glossary: &glossary,
                    allow_empty: ReviewStatus::parse(&row.status_s) == ReviewStatus::Untranslated,
                },
                &QaRuleContext {
                    file_rel_path: Some(&row.file_rel_path),
                    scene_label: row.scene_label.as_deref(),
                    speaker_tag: row.speaker_tag.as_deref(),
                    block_kind: Some(bk),
                },
                &rules,
                resolved,
            );
            let qa_json = serde_json::to_string(&qa.issues)?;
            upd.execute(params![qa.status.as_str(), qa_json, row.id])?;
            count += 1;
        }
    }

    {
        struct StagedQaRow {
            sid: i64,
            orig: String,
            prop: String,
            kind_s: String,
            scene_label: Option<String>,
            speaker_tag: Option<String>,
            file_rel_path: String,
        }
        let mut select = tx.prepare(
            "SELECT s.id, e.original_text, s.proposed_text, e.block_kind,
                    e.scene_label, e.speaker_tag, f.rel_tl_path
             FROM staged_edits s
             JOIN entries e ON e.id = s.entry_id
             JOIN files f ON f.id = e.file_id
             WHERE s.state = 'pending'",
        )?;
        let rows: Vec<StagedQaRow> = select
            .query_map([], |r| {
                Ok(StagedQaRow {
                    sid: r.get(0)?,
                    orig: r.get(1)?,
                    prop: r.get(2)?,
                    kind_s: r.get(3)?,
                    scene_label: r.get(4)?,
                    speaker_tag: r.get(5)?,
                    file_rel_path: r.get(6)?,
                })
            })?
            .collect::<std::result::Result<_, _>>()?;
        drop(select);

        let mut upd =
            tx.prepare("UPDATE staged_edits SET qa_status = ?1, qa_json = ?2 WHERE id = ?3")?;
        for row in rows {
            let bk = BlockKind::parse(&row.kind_s);
            let qa = lint_entry_with_rules(
                &QaInput {
                    original_text: &row.orig,
                    translated_text: &row.prop,
                    block_kind: bk,
                    glossary: &glossary,
                    allow_empty: false,
                },
                &QaRuleContext {
                    file_rel_path: Some(&row.file_rel_path),
                    scene_label: row.scene_label.as_deref(),
                    speaker_tag: row.speaker_tag.as_deref(),
                    block_kind: Some(bk),
                },
                &rules,
                &[],
            );
            let qa_json = serde_json::to_string(&qa.issues)?;
            upd.execute(params![qa.status.as_str(), qa_json, row.sid])?;
            count += 1;
        }
    }

    Ok(count)
}

impl ProjectDb {
    pub fn bible_write_policy(&self) -> Result<BibleWritePolicy> {
        let val: Option<String> = self
            .conn
            .query_row(
                "SELECT value FROM project_meta WHERE key = 'bible_write_policy'",
                [],
                |r| r.get(0),
            )
            .optional()?;
        Ok(BibleWritePolicy::parse(
            val.as_deref().unwrap_or("checkpoint"),
        ))
    }

    pub fn set_bible_write_policy(&self, policy: BibleWritePolicy) -> Result<()> {
        self.conn.execute(
            "INSERT INTO project_meta (key, value) VALUES ('bible_write_policy', ?1)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            [policy.as_str()],
        )?;
        Ok(())
    }

    fn ensure_bible_writable(&self, by_agent: bool) -> Result<()> {
        if by_agent && self.bible_write_policy()? == BibleWritePolicy::ReadOnly {
            return Err(ProjectError::BibleReadOnly);
        }
        Ok(())
    }

    pub fn load_glossary_entries(&self) -> Result<Vec<GlossaryEntry>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, source_term, target_term, case_sensitive, forbidden_json, notes
             FROM glossary ORDER BY source_term COLLATE NOCASE ASC",
        )?;
        let rows = stmt.query_map([], |r| {
            let forbidden_json: String = r.get(4)?;
            let forbidden: Vec<String> = serde_json::from_str(&forbidden_json).unwrap_or_default();
            Ok(GlossaryEntry {
                id: r.get(0)?,
                source_term: r.get(1)?,
                target_term: r.get(2)?,
                case_sensitive: r.get::<_, i64>(3)? != 0,
                forbidden,
                notes: r.get(5)?,
            })
        })?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    pub fn load_characters(&self) -> Result<Vec<CharacterCard>> {
        let mut stmt = self.conn.prepare(
            "SELECT tag, original_name, translated_name, gender, speech_style, addressing_json, notes
             FROM characters ORDER BY tag COLLATE NOCASE ASC",
        )?;
        let rows = stmt.query_map([], |r| {
            let addr_json: String = r.get(5)?;
            let addressing: BTreeMap<String, String> =
                serde_json::from_str(&addr_json).unwrap_or_default();
            Ok(CharacterCard {
                tag: r.get(0)?,
                original_name: r.get(1)?,
                translated_name: r.get(2)?,
                gender: r.get(3)?,
                speech_style: r.get(4)?,
                addressing,
                notes: r.get(6)?,
            })
        })?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    pub fn get_bible(&self) -> Result<BibleSnapshot> {
        let style_rules_md: String = self
            .conn
            .query_row(
                "SELECT value FROM project_meta WHERE key = 'style_rules_md'",
                [],
                |r| r.get(0),
            )
            .optional()?
            .unwrap_or_default();
        let policy = self.bible_write_policy()?;
        Ok(BibleSnapshot {
            style_rules_md,
            write_policy: policy.as_str().to_string(),
            characters: self.load_characters()?,
            glossary: self.load_glossary_entries()?,
        })
    }

    /// Обновляет правила стиля с записью ревизии в `bible_revisions` + `checkpoints`.
    pub fn update_style_rules(
        &mut self,
        rules_md: &str,
        by_agent: bool,
        run_id: Option<i64>,
    ) -> Result<i64> {
        self.ensure_bible_writable(by_agent)?;
        let now = now_ts();
        let tx = self.conn.transaction()?;
        let before: Option<String> = tx
            .query_row(
                "SELECT value FROM project_meta WHERE key = 'style_rules_md'",
                [],
                |r| r.get(0),
            )
            .optional()?;

        tx.execute(
            "INSERT INTO project_meta (key, value) VALUES ('style_rules_md', ?1)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            [rules_md],
        )?;

        let label = if by_agent {
            "Agent: обновлены правила стиля".to_string()
        } else {
            "Обновлены правила стиля".to_string()
        };
        let cp_id = get_or_create_bible_checkpoint(&tx, run_id, &label, now)?;
        let before_json = before.map(|b| serde_json::to_string(&b)).transpose()?;
        let after_json = Some(serde_json::to_string(&rules_md)?);
        tx.execute(
            "INSERT INTO bible_revisions (checkpoint_id, section, item_key, before_json, after_json, created_at)
             VALUES (?1, 'rules', 'style_rules_md', ?2, ?3, ?4)",
            params![cp_id, before_json, after_json, now],
        )?;
        refresh_grouped_bible_checkpoint_label(&tx, cp_id, by_agent)?;
        tx.commit()?;
        Ok(cp_id)
    }

    /// Создаёт или обновляет карточку персонажа с записью чекпоинта.
    pub fn upsert_character(
        &mut self,
        card: &CharacterCard,
        by_agent: bool,
        run_id: Option<i64>,
    ) -> Result<i64> {
        self.ensure_bible_writable(by_agent)?;
        if card.tag.trim().is_empty() {
            return Err(ProjectError::InvalidArgument(
                "tag персонажа не может быть пустым".to_string(),
            ));
        }
        let now = now_ts();
        let tx = self.conn.transaction()?;

        let before: Option<CharacterCard> = tx
            .query_row(
                "SELECT tag, original_name, translated_name, gender, speech_style, addressing_json, notes
                 FROM characters WHERE tag = ?1",
                [&card.tag],
                |r| {
                    let addr_json: String = r.get(5)?;
                    let addressing = serde_json::from_str(&addr_json).unwrap_or_default();
                    Ok(CharacterCard {
                        tag: r.get(0)?,
                        original_name: r.get(1)?,
                        translated_name: r.get(2)?,
                        gender: r.get(3)?,
                        speech_style: r.get(4)?,
                        addressing,
                        notes: r.get(6)?,
                    })
                },
            )
            .optional()?;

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

        let label = format!(
            "{}персонаж `{}`",
            if by_agent { "Agent: " } else { "" },
            card.tag
        );
        let cp_id = get_or_create_bible_checkpoint(&tx, run_id, &label, now)?;
        let before_json = before.as_ref().map(serde_json::to_string).transpose()?;
        let after_json = Some(serde_json::to_string(card)?);
        tx.execute(
            "INSERT INTO bible_revisions (checkpoint_id, section, item_key, before_json, after_json, created_at)
             VALUES (?1, 'character', ?2, ?3, ?4, ?5)",
            params![cp_id, card.tag, before_json, after_json, now],
        )?;
        refresh_grouped_bible_checkpoint_label(&tx, cp_id, by_agent)?;
        tx.commit()?;
        Ok(cp_id)
    }

    /// Создаёт или обновляет термин глоссария с записью чекпоинта.
    pub fn upsert_glossary_term(
        &mut self,
        term: &GlossaryTermInput,
        by_agent: bool,
        run_id: Option<i64>,
    ) -> Result<i64> {
        self.ensure_bible_writable(by_agent)?;
        if term.source_term.trim().is_empty() {
            return Err(ProjectError::InvalidArgument(
                "source_term не может быть пустым".to_string(),
            ));
        }
        let now = now_ts();
        let tx = self.conn.transaction()?;

        let before: Option<GlossaryEntry> = tx
            .query_row(
                "SELECT id, source_term, target_term, case_sensitive, forbidden_json, notes
                 FROM glossary WHERE source_term = ?1",
                [&term.source_term],
                |r| {
                    let fjson: String = r.get(4)?;
                    Ok(GlossaryEntry {
                        id: r.get(0)?,
                        source_term: r.get(1)?,
                        target_term: r.get(2)?,
                        case_sensitive: r.get::<_, i64>(3)? != 0,
                        forbidden: serde_json::from_str(&fjson).unwrap_or_default(),
                        notes: r.get(5)?,
                    })
                },
            )
            .optional()?;

        let forbidden_json = serde_json::to_string(&term.forbidden)?;
        tx.execute(
            "INSERT INTO glossary (source_term, target_term, case_sensitive, forbidden_json, notes)
             VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT(source_term) DO UPDATE SET
                target_term = excluded.target_term,
                case_sensitive = excluded.case_sensitive,
                forbidden_json = excluded.forbidden_json,
                notes = excluded.notes",
            params![
                term.source_term,
                term.target_term,
                i64::from(term.case_sensitive),
                forbidden_json,
                term.notes
            ],
        )?;

        let after = GlossaryEntry {
            id: before.as_ref().map_or(0, |b| b.id),
            source_term: term.source_term.clone(),
            target_term: term.target_term.clone(),
            case_sensitive: term.case_sensitive,
            forbidden: term.forbidden.clone(),
            notes: term.notes.clone(),
        };

        let label = format!(
            "{}глоссарий `{}`",
            if by_agent { "Agent: " } else { "" },
            term.source_term
        );
        let cp_id = get_or_create_bible_checkpoint(&tx, run_id, &label, now)?;
        let before_json = before.as_ref().map(serde_json::to_string).transpose()?;
        let after_json = Some(serde_json::to_string(&after)?);
        tx.execute(
            "INSERT INTO bible_revisions (checkpoint_id, section, item_key, before_json, after_json, created_at)
             VALUES (?1, 'glossary', ?2, ?3, ?4, ?5)",
            params![cp_id, term.source_term, before_json, after_json, now],
        )?;
        refresh_grouped_bible_checkpoint_label(&tx, cp_id, by_agent)?;
        tx.commit()?;
        Ok(cp_id)
    }

    /// Удаляет карточку персонажа с записью чекпоинта для отката.
    pub fn delete_character(
        &mut self,
        tag: &str,
        by_agent: bool,
        run_id: Option<i64>,
    ) -> Result<i64> {
        self.ensure_bible_writable(by_agent)?;
        let now = now_ts();
        let tx = self.conn.transaction()?;
        let before: CharacterCard = tx
            .query_row(
                "SELECT tag, original_name, translated_name, gender, speech_style, addressing_json, notes
                 FROM characters WHERE tag = ?1",
                [tag],
                |r| {
                    let addr_json: String = r.get(5)?;
                    let addressing = serde_json::from_str(&addr_json).unwrap_or_default();
                    Ok(CharacterCard {
                        tag: r.get(0)?,
                        original_name: r.get(1)?,
                        translated_name: r.get(2)?,
                        gender: r.get(3)?,
                        speech_style: r.get(4)?,
                        addressing,
                        notes: r.get(6)?,
                    })
                },
            )
            .optional()?
            .ok_or_else(|| ProjectError::NotFound(format!("character `{tag}`")))?;

        tx.execute("DELETE FROM characters WHERE tag = ?1", [tag])?;
        let label = format!(
            "{}удалён персонаж `{tag}`",
            if by_agent { "Agent: " } else { "" }
        );
        let cp_id = get_or_create_bible_checkpoint(&tx, run_id, &label, now)?;
        let before_json = Some(serde_json::to_string(&before)?);
        tx.execute(
            "INSERT INTO bible_revisions (checkpoint_id, section, item_key, before_json, after_json, created_at)
             VALUES (?1, 'character', ?2, ?3, NULL, ?4)",
            params![cp_id, tag, before_json, now],
        )?;
        refresh_grouped_bible_checkpoint_label(&tx, cp_id, by_agent)?;
        tx.commit()?;
        Ok(cp_id)
    }

    /// Удаляет термин глоссария с записью чекпоинта для отката.
    pub fn delete_glossary_term(
        &mut self,
        source_term: &str,
        by_agent: bool,
        run_id: Option<i64>,
    ) -> Result<i64> {
        self.ensure_bible_writable(by_agent)?;
        let now = now_ts();
        let tx = self.conn.transaction()?;
        let before: GlossaryEntry = tx
            .query_row(
                "SELECT id, source_term, target_term, case_sensitive, forbidden_json, notes
                 FROM glossary WHERE source_term = ?1",
                [source_term],
                |r| {
                    let fjson: String = r.get(4)?;
                    Ok(GlossaryEntry {
                        id: r.get(0)?,
                        source_term: r.get(1)?,
                        target_term: r.get(2)?,
                        case_sensitive: r.get::<_, i64>(3)? != 0,
                        forbidden: serde_json::from_str(&fjson).unwrap_or_default(),
                        notes: r.get(5)?,
                    })
                },
            )
            .optional()?
            .ok_or_else(|| ProjectError::NotFound(format!("glossary `{source_term}`")))?;

        tx.execute("DELETE FROM glossary WHERE source_term = ?1", [source_term])?;
        let label = format!(
            "{}удалён термин `{source_term}`",
            if by_agent { "Agent: " } else { "" }
        );
        let cp_id = get_or_create_bible_checkpoint(&tx, run_id, &label, now)?;
        let before_json = Some(serde_json::to_string(&before)?);
        tx.execute(
            "INSERT INTO bible_revisions (checkpoint_id, section, item_key, before_json, after_json, created_at)
             VALUES (?1, 'glossary', ?2, ?3, NULL, ?4)",
            params![cp_id, source_term, before_json, now],
        )?;
        refresh_grouped_bible_checkpoint_label(&tx, cp_id, by_agent)?;
        tx.commit()?;
        Ok(cp_id)
    }

    /// Атомарно сохраняет пакет изменений Библии (персонажи, глоссарий, правила стиля)
    /// в одной транзакции SQLite с проверкой занятых ключей до перезаписи, одним согласованным
    /// чекпоинтом (`checkpoints` + `bible_revisions`) и пересчётом QA при изменении глоссария.
    pub fn save_bible_batch(
        &mut self,
        batch: &BibleSaveBatch,
        by_agent: bool,
        run_id: Option<i64>,
    ) -> Result<Option<i64>> {
        self.ensure_bible_writable(by_agent)?;
        if batch.characters.is_empty()
            && batch.glossary.is_empty()
            && batch.style_rules_md.is_none()
        {
            return Ok(None);
        }

        // 1. Валидация входного пакета до открытия/записи в БД
        let mut norm_chars: Vec<(Option<String>, CharacterCard)> =
            Vec::with_capacity(batch.characters.len());
        let mut seen_new_tags = BTreeSet::new();
        let mut seen_prev_tags = BTreeSet::new();

        for item in &batch.characters {
            let new_tag = item.card.tag.trim().to_string();
            if new_tag.is_empty() {
                return Err(ProjectError::InvalidArgument(
                    "tag персонажа не может быть пустым".to_string(),
                ));
            }
            let prev_tag = match item.previous_tag.as_deref() {
                Some(raw) => {
                    let trimmed = raw.trim();
                    if trimmed.is_empty() {
                        return Err(ProjectError::InvalidArgument(
                            "previous_tag персонажа не может быть пустым".to_string(),
                        ));
                    }
                    Some(trimmed.to_string())
                }
                None => None,
            };
            if !seen_new_tags.insert(new_tag.clone()) {
                return Err(ProjectError::Conflict(format!(
                    "тег персонажа `{new_tag}` дублируется в пакете сохранения"
                )));
            }
            if let Some(ref prev) = prev_tag {
                if !seen_prev_tags.insert(prev.clone()) {
                    return Err(ProjectError::Conflict(format!(
                        "исходный тег персонажа `{prev}` указан более одного раза"
                    )));
                }
            }
            let mut card = item.card.clone();
            card.tag = new_tag;
            norm_chars.push((prev_tag, card));
        }

        let mut norm_glossary: Vec<(Option<String>, GlossaryTermInput)> =
            Vec::with_capacity(batch.glossary.len());
        let mut seen_new_sources = BTreeSet::new();
        let mut seen_prev_sources = BTreeSet::new();

        for item in &batch.glossary {
            let new_src = item.term.source_term.trim().to_string();
            if new_src.is_empty() {
                return Err(ProjectError::InvalidArgument(
                    "source_term не может быть пустым".to_string(),
                ));
            }
            let prev_src = match item.previous_source_term.as_deref() {
                Some(raw) => {
                    let trimmed = raw.trim();
                    if trimmed.is_empty() {
                        return Err(ProjectError::InvalidArgument(
                            "previous_source_term не может быть пустым".to_string(),
                        ));
                    }
                    Some(trimmed.to_string())
                }
                None => None,
            };
            if !seen_new_sources.insert(new_src.clone()) {
                return Err(ProjectError::Conflict(format!(
                    "термин глоссария `{new_src}` дублируется в пакете сохранения"
                )));
            }
            if let Some(ref prev) = prev_src {
                if !seen_prev_sources.insert(prev.clone()) {
                    return Err(ProjectError::Conflict(format!(
                        "исходный термин глоссария `{prev}` указан более одного раза"
                    )));
                }
            }
            let mut term = item.term.clone();
            term.source_term = new_src;
            norm_glossary.push((prev_src, term));
        }

        let now = now_ts();
        let tx = self.conn.transaction()?;

        // 2. Снимаем текущее состояние БД по всем затронутым ключам ДО любых записей
        let all_char_keys: BTreeSet<String> = seen_prev_tags
            .iter()
            .chain(seen_new_tags.iter())
            .cloned()
            .collect();
        let mut before_chars: BTreeMap<String, Option<CharacterCard>> = BTreeMap::new();
        for key in &all_char_keys {
            before_chars.insert(key.clone(), load_character_in_tx(&tx, key)?);
        }

        let all_glossary_keys: BTreeSet<String> = seen_prev_sources
            .iter()
            .chain(seen_new_sources.iter())
            .cloned()
            .collect();
        let mut before_glossary: BTreeMap<String, Option<GlossaryEntry>> = BTreeMap::new();
        for key in &all_glossary_keys {
            before_glossary.insert(key.clone(), load_glossary_in_tx(&tx, key)?);
        }

        let before_rules: Option<String> = if batch.style_rules_md.is_some() {
            tx.query_row(
                "SELECT value FROM project_meta WHERE key = 'style_rules_md'",
                [],
                |r| r.get(0),
            )
            .optional()?
        } else {
            None
        };

        // 3. Проверка занятых ключей и существования переименовываемых записей ДО перезаписи
        for (prev_tag, card) in &norm_chars {
            if let Some(prev) = prev_tag {
                if prev != &card.tag && before_chars.get(prev).and_then(|o| o.as_ref()).is_none() {
                    return Err(ProjectError::NotFound(format!("character `{prev}`")));
                }
            }
            let target_exists = before_chars
                .get(&card.tag)
                .and_then(|o| o.as_ref())
                .is_some();
            if target_exists && !seen_prev_tags.contains(&card.tag) {
                return Err(ProjectError::Conflict(format!(
                    "тег персонажа `{}` уже занят",
                    card.tag
                )));
            }
        }

        for (prev_src, term) in &norm_glossary {
            if let Some(prev) = prev_src {
                if prev != &term.source_term
                    && before_glossary.get(prev).and_then(|o| o.as_ref()).is_none()
                {
                    return Err(ProjectError::NotFound(format!("glossary `{prev}`")));
                }
            }
            let target_exists = before_glossary
                .get(&term.source_term)
                .and_then(|o| o.as_ref())
                .is_some();
            if target_exists && !seen_prev_sources.contains(&term.source_term) {
                return Err(ProjectError::Conflict(format!(
                    "термин глоссария `{}` уже занят",
                    term.source_term
                )));
            }
        }

        // 4. Применение всех изменений в одной транзакции
        let mut after_chars: BTreeMap<String, CharacterCard> = BTreeMap::new();
        for (_, card) in &norm_chars {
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
            after_chars.insert(card.tag.clone(), card.clone());
        }
        for prev in &seen_prev_tags {
            if !seen_new_tags.contains(prev) {
                tx.execute("DELETE FROM characters WHERE tag = ?1", [prev])?;
            }
        }

        let mut after_glossary: BTreeMap<String, GlossaryEntry> = BTreeMap::new();
        for (_, term) in &norm_glossary {
            let forbidden_json = serde_json::to_string(&term.forbidden)?;
            tx.execute(
                "INSERT INTO glossary (source_term, target_term, case_sensitive, forbidden_json, notes)
                 VALUES (?1, ?2, ?3, ?4, ?5)
                 ON CONFLICT(source_term) DO UPDATE SET
                    target_term = excluded.target_term,
                    case_sensitive = excluded.case_sensitive,
                    forbidden_json = excluded.forbidden_json,
                    notes = excluded.notes",
                params![
                    term.source_term,
                    term.target_term,
                    i64::from(term.case_sensitive),
                    forbidden_json,
                    term.notes
                ],
            )?;
            let persisted = load_glossary_in_tx(&tx, &term.source_term)?.unwrap_or(GlossaryEntry {
                id: before_glossary
                    .get(&term.source_term)
                    .and_then(|o| o.as_ref())
                    .map_or(0, |b| b.id),
                source_term: term.source_term.clone(),
                target_term: term.target_term.clone(),
                case_sensitive: term.case_sensitive,
                forbidden: term.forbidden.clone(),
                notes: term.notes.clone(),
            });
            after_glossary.insert(term.source_term.clone(), persisted);
        }
        for prev in &seen_prev_sources {
            if !seen_new_sources.contains(prev) {
                tx.execute("DELETE FROM glossary WHERE source_term = ?1", [prev])?;
            }
        }

        if let Some(ref rules_md) = batch.style_rules_md {
            tx.execute(
                "INSERT INTO project_meta (key, value) VALUES ('style_rules_md', ?1)
                 ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                [rules_md],
            )?;
        }

        // 5. Единый чекпоинт и согласованные ревизии для полного отката
        let prefix = if by_agent { "Agent: " } else { "" };
        let single_label = if all_char_keys.len() == 1
            && all_glossary_keys.is_empty()
            && batch.style_rules_md.is_none()
        {
            let tag = all_char_keys.iter().next().unwrap();
            format!("{prefix}персонаж `{tag}`")
        } else if all_glossary_keys.len() == 1
            && all_char_keys.is_empty()
            && batch.style_rules_md.is_none()
        {
            let src = all_glossary_keys.iter().next().unwrap();
            format!("{prefix}глоссарий `{src}`")
        } else if batch.style_rules_md.is_some()
            && all_char_keys.is_empty()
            && all_glossary_keys.is_empty()
        {
            if by_agent {
                "Agent: обновлены правила стиля".to_string()
            } else {
                "Обновлены правила стиля".to_string()
            }
        } else {
            format!("{prefix}обновлена Библия")
        };

        let cp_id = get_or_create_bible_checkpoint(&tx, run_id, &single_label, now)?;

        for key in &all_char_keys {
            let before_json = before_chars
                .get(key)
                .and_then(|o| o.as_ref())
                .map(serde_json::to_string)
                .transpose()?;
            let after_json = after_chars
                .get(key)
                .map(serde_json::to_string)
                .transpose()?;
            tx.execute(
                "INSERT INTO bible_revisions (checkpoint_id, section, item_key, before_json, after_json, created_at)
                 VALUES (?1, 'character', ?2, ?3, ?4, ?5)",
                params![cp_id, key, before_json, after_json, now],
            )?;
        }

        for key in &all_glossary_keys {
            let before_json = before_glossary
                .get(key)
                .and_then(|o| o.as_ref())
                .map(serde_json::to_string)
                .transpose()?;
            let after_json = after_glossary
                .get(key)
                .map(serde_json::to_string)
                .transpose()?;
            tx.execute(
                "INSERT INTO bible_revisions (checkpoint_id, section, item_key, before_json, after_json, created_at)
                 VALUES (?1, 'glossary', ?2, ?3, ?4, ?5)",
                params![cp_id, key, before_json, after_json, now],
            )?;
        }

        if let Some(ref rules_md) = batch.style_rules_md {
            let before_json = before_rules
                .as_ref()
                .map(serde_json::to_string)
                .transpose()?;
            let after_json = Some(serde_json::to_string(rules_md)?);
            tx.execute(
                "INSERT INTO bible_revisions (checkpoint_id, section, item_key, before_json, after_json, created_at)
                 VALUES (?1, 'rules', 'style_rules_md', ?2, ?3, ?4)",
                params![cp_id, before_json, after_json, now],
            )?;
        }

        refresh_grouped_bible_checkpoint_label(&tx, cp_id, by_agent)?;

        // 6. Пересчёт QA внутри той же транзакции при изменении глоссария
        if !norm_glossary.is_empty() {
            recompute_all_qa_tx(&tx)?;
        }

        tx.commit()?;
        Ok(Some(cp_id))
    }

    /// Пересчитывает QA по всем `entries` и всем `pending` `staged_edits`
    /// (с учётом глоссария, проектных правил `qa_suppression_rules` и актуальных `qa_resolutions`).
    pub fn recompute_all_qa(&mut self) -> Result<usize> {
        let tx = self.conn.transaction()?;
        let count = recompute_all_qa_tx(&tx)?;
        tx.commit()?;
        Ok(count)
    }
}

#[cfg(test)]
mod tests {
    use std::time::{SystemTime, UNIX_EPOCH};

    use super::*;
    use crate::model::{CharacterSaveItem, EntryFilter, GlossarySaveItem};
    use retr_qa::QaStatus;

    fn temp_db_dir(name: &str) -> std::path::PathBuf {
        let ts = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "retr-bible-test-{name}-{}-{ts}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn count_bible_revisions(db: &ProjectDb) -> i64 {
        db.conn
            .query_row("SELECT COUNT(*) FROM bible_revisions", [], |r| r.get(0))
            .unwrap()
    }

    fn mk_char(tag: &str, orig: &str, tr: &str) -> CharacterCard {
        CharacterCard {
            tag: tag.to_string(),
            original_name: orig.to_string(),
            translated_name: tr.to_string(),
            gender: None,
            speech_style: Some(format!("Стиль {tr}")),
            addressing: BTreeMap::new(),
            notes: None,
        }
    }

    fn mk_term(src: &str, tr: &str) -> GlossaryTermInput {
        GlossaryTermInput {
            source_term: src.to_string(),
            target_term: tr.to_string(),
            case_sensitive: false,
            forbidden: vec![],
            notes: None,
        }
    }

    #[test]
    fn save_bible_batch_character_swap_rolls_back_on_second_write_error_and_retries() {
        let dir = temp_db_dir("char-swap-fault");
        let db_path = dir.join("project.db");
        let mut db = ProjectDb::open(&db_path).unwrap();

        let mira = mk_char("mira", "Mira", "Мира");
        let ren = mk_char("ren", "Ren", "Рен");
        db.upsert_character(&mira, false, None).unwrap();
        db.upsert_character(&ren, false, None).unwrap();

        let cp_before = db.list_checkpoints(20).unwrap().len();
        let rev_before = count_bible_revisions(&db);

        // Инжектируем реальный SQLite-сбой на второй записи обмена (обновление строки 'mira' после 'ren').
        db.conn
            .execute_batch(
                "CREATE TRIGGER fail_second_char_swap
                 BEFORE UPDATE ON characters
                 WHEN NEW.tag = 'mira'
                 BEGIN
                     SELECT RAISE(ABORT, 'injected second write failure');
                 END;",
            )
            .unwrap();

        let swap_batch = BibleSaveBatch {
            characters: vec![
                CharacterSaveItem {
                    previous_tag: Some("mira".into()),
                    card: mk_char("ren", "Mira", "Мира"),
                },
                CharacterSaveItem {
                    previous_tag: Some("ren".into()),
                    card: mk_char("mira", "Ren", "Рен"),
                },
            ],
            glossary: vec![],
            style_rules_md: None,
        };

        let err = db.save_bible_batch(&swap_batch, false, None).unwrap_err();
        assert!(matches!(err, ProjectError::Sqlite(_)));

        // Заново открываем БД с диска и проверяем неизменность обеих карточек и истории.
        {
            let fresh = ProjectDb::open(&db_path).unwrap();
            let bible = fresh.get_bible().unwrap();
            assert_eq!(bible.characters.len(), 2);
            assert_eq!(
                bible
                    .characters
                    .iter()
                    .find(|c| c.tag == "mira")
                    .unwrap()
                    .translated_name,
                "Мира"
            );
            assert_eq!(
                bible
                    .characters
                    .iter()
                    .find(|c| c.tag == "ren")
                    .unwrap()
                    .translated_name,
                "Рен"
            );
            assert_eq!(fresh.list_checkpoints(20).unwrap().len(), cp_before);
            assert_eq!(count_bible_revisions(&fresh), rev_before);
        }

        // Убираем сбой и повторяем тот же самый черновик без ручного исправления ключей.
        db.conn
            .execute_batch("DROP TRIGGER fail_second_char_swap;")
            .unwrap();
        let cp_id = db
            .save_bible_batch(&swap_batch, false, None)
            .unwrap()
            .expect("expected checkpoint id");

        let after = db.get_bible().unwrap();
        assert_eq!(after.characters.len(), 2);
        assert_eq!(
            after
                .characters
                .iter()
                .find(|c| c.tag == "ren")
                .unwrap()
                .translated_name,
            "Мира"
        );
        assert_eq!(
            after
                .characters
                .iter()
                .find(|c| c.tag == "mira")
                .unwrap()
                .translated_name,
            "Рен"
        );
        assert_eq!(db.list_checkpoints(20).unwrap().len(), cp_before + 1);

        // Откат единого чекпоинта возвращает обе карточки в исходное состояние.
        db.rollback_checkpoint(cp_id).unwrap();
        let rolled = db.get_bible().unwrap();
        assert_eq!(rolled.characters.len(), 2);
        assert_eq!(
            rolled
                .characters
                .iter()
                .find(|c| c.tag == "mira")
                .unwrap()
                .translated_name,
            "Мира"
        );
        assert_eq!(
            rolled
                .characters
                .iter()
                .find(|c| c.tag == "ren")
                .unwrap()
                .translated_name,
            "Рен"
        );

        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn save_bible_batch_character_rename_rolls_back_on_delete_error_and_retries() {
        let dir = temp_db_dir("char-rename-del-fault");
        let db_path = dir.join("project.db");
        let mut db = ProjectDb::open(&db_path).unwrap();

        db.upsert_character(&mk_char("mira", "Mira", "Мира"), false, None)
            .unwrap();
        let cp_before = db.list_checkpoints(20).unwrap().len();
        let rev_before = count_bible_revisions(&db);

        db.conn
            .execute_batch(
                "CREATE TRIGGER fail_char_old_delete
                 BEFORE DELETE ON characters
                 WHEN OLD.tag = 'mira'
                 BEGIN
                     SELECT RAISE(ABORT, 'injected delete failure');
                 END;",
            )
            .unwrap();

        let rename_batch = BibleSaveBatch {
            characters: vec![CharacterSaveItem {
                previous_tag: Some("mira".into()),
                card: mk_char("mira_new", "Mira", "Мира"),
            }],
            glossary: vec![],
            style_rules_md: None,
        };

        let err = db.save_bible_batch(&rename_batch, false, None).unwrap_err();
        assert!(matches!(err, ProjectError::Sqlite(_)));

        // Проверяем БД заново: mira_new не остался, mira цел, история не изменилась.
        {
            let fresh = ProjectDb::open(&db_path).unwrap();
            let bible = fresh.get_bible().unwrap();
            assert_eq!(bible.characters.len(), 1);
            assert_eq!(bible.characters[0].tag, "mira");
            assert_eq!(fresh.list_checkpoints(20).unwrap().len(), cp_before);
            assert_eq!(count_bible_revisions(&fresh), rev_before);
        }

        // Повтор того же пакета без ручного возврата тега проходит успешно.
        db.conn
            .execute_batch("DROP TRIGGER fail_char_old_delete;")
            .unwrap();
        let cp_id = db
            .save_bible_batch(&rename_batch, false, None)
            .unwrap()
            .expect("expected checkpoint id");
        let after = db.get_bible().unwrap();
        assert_eq!(after.characters.len(), 1);
        assert_eq!(after.characters[0].tag, "mira_new");

        // Откат возвращает исходный тег mira и удаляет mira_new.
        db.rollback_checkpoint(cp_id).unwrap();
        let rolled = db.get_bible().unwrap();
        assert_eq!(rolled.characters.len(), 1);
        assert_eq!(rolled.characters[0].tag, "mira");

        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn save_bible_batch_glossary_swap_and_rename_faults_retry_qa_and_rollback() {
        let dir = temp_db_dir("glossary-fault");
        let tl_dir = dir.join("tl/russian");
        std::fs::create_dir_all(&tl_dir).unwrap();
        std::fs::write(
            tl_dir.join("script.rpy"),
            r#"translate russian s_0001:

    # m "Go to Station now."
    m "Иди на вокзал сейчас."
"#,
        )
        .unwrap();

        let db_path = dir.join("project.db");
        let mut db = ProjectDb::open(&db_path).unwrap();
        db.import_tl_dir(&tl_dir, None).unwrap();

        db.upsert_glossary_term(&mk_term("Station", "Станция"), false, None)
            .unwrap();
        db.upsert_glossary_term(&mk_term("Ticket", "Билет"), false, None)
            .unwrap();
        db.recompute_all_qa().unwrap();

        let entries_before = db.query_entries(&EntryFilter::default()).unwrap();
        assert_eq!(entries_before[0].qa_status, QaStatus::Warning); // "Станцию" != "Станция" (or exact check)
        let qa_before = entries_before[0].qa_status;

        // 1. Обмен ключами терминов со сбоем на второй записи (обновление 'Station').
        let cp_before = db.list_checkpoints(20).unwrap().len();
        let rev_before = count_bible_revisions(&db);
        db.conn
            .execute_batch(
                "CREATE TRIGGER fail_second_glossary_swap
                 BEFORE UPDATE ON glossary
                 WHEN NEW.source_term = 'Station'
                 BEGIN
                     SELECT RAISE(ABORT, 'injected glossary second write error');
                 END;",
            )
            .unwrap();

        let swap_batch = BibleSaveBatch {
            characters: vec![],
            glossary: vec![
                GlossarySaveItem {
                    previous_source_term: Some("Station".into()),
                    term: mk_term("Ticket", "Станция"),
                },
                GlossarySaveItem {
                    previous_source_term: Some("Ticket".into()),
                    term: mk_term("Station", "Билет"),
                },
            ],
            style_rules_md: None,
        };
        assert!(matches!(
            db.save_bible_batch(&swap_batch, false, None),
            Err(ProjectError::Sqlite(_))
        ));

        {
            let fresh = ProjectDb::open(&db_path).unwrap();
            let bible = fresh.get_bible().unwrap();
            assert_eq!(bible.glossary.len(), 2);
            assert_eq!(
                bible
                    .glossary
                    .iter()
                    .find(|g| g.source_term == "Station")
                    .unwrap()
                    .target_term,
                "Станция"
            );
            assert_eq!(
                bible
                    .glossary
                    .iter()
                    .find(|g| g.source_term == "Ticket")
                    .unwrap()
                    .target_term,
                "Билет"
            );
            assert_eq!(fresh.list_checkpoints(20).unwrap().len(), cp_before);
            assert_eq!(count_bible_revisions(&fresh), rev_before);
            assert_eq!(
                fresh.query_entries(&EntryFilter::default()).unwrap()[0].qa_status,
                qa_before
            );
        }

        // Убираем сбой, повторяем тот же обмен и откатываем.
        db.conn
            .execute_batch("DROP TRIGGER fail_second_glossary_swap;")
            .unwrap();
        let cp_swap = db
            .save_bible_batch(&swap_batch, false, None)
            .unwrap()
            .unwrap();
        let after_swap = db.get_bible().unwrap();
        assert_eq!(
            after_swap
                .glossary
                .iter()
                .find(|g| g.source_term == "Station")
                .unwrap()
                .target_term,
            "Билет"
        );
        assert_eq!(
            after_swap
                .glossary
                .iter()
                .find(|g| g.source_term == "Ticket")
                .unwrap()
                .target_term,
            "Станция"
        );
        db.rollback_checkpoint(cp_swap).unwrap();

        // 2. Переименование Station -> Terminal со сбоем на DELETE исходного ключа.
        let cp_before_ren = db.list_checkpoints(20).unwrap().len();
        let rev_before_ren = count_bible_revisions(&db);
        db.conn
            .execute_batch(
                "CREATE TRIGGER fail_glossary_old_delete
                 BEFORE DELETE ON glossary
                 WHEN OLD.source_term = 'Station'
                 BEGIN
                     SELECT RAISE(ABORT, 'injected glossary delete error');
                 END;",
            )
            .unwrap();

        let rename_batch = BibleSaveBatch {
            characters: vec![],
            glossary: vec![GlossarySaveItem {
                previous_source_term: Some("Station".into()),
                term: mk_term("Terminal", "Станция"),
            }],
            style_rules_md: None,
        };
        assert!(matches!(
            db.save_bible_batch(&rename_batch, false, None),
            Err(ProjectError::Sqlite(_))
        ));

        {
            let fresh = ProjectDb::open(&db_path).unwrap();
            let bible = fresh.get_bible().unwrap();
            assert_eq!(bible.glossary.len(), 2);
            assert!(bible.glossary.iter().any(|g| g.source_term == "Station"));
            assert!(!bible.glossary.iter().any(|g| g.source_term == "Terminal"));
            assert_eq!(fresh.list_checkpoints(20).unwrap().len(), cp_before_ren);
            assert_eq!(count_bible_revisions(&fresh), rev_before_ren);
        }

        // Повтор без ручного исправления: переименовывает и пересчитывает QA (warning исчезает).
        db.conn
            .execute_batch("DROP TRIGGER fail_glossary_old_delete;")
            .unwrap();
        let cp_ren = db
            .save_bible_batch(&rename_batch, false, None)
            .unwrap()
            .unwrap();
        let after_ren = db.get_bible().unwrap();
        assert_eq!(after_ren.glossary.len(), 2);
        assert!(after_ren
            .glossary
            .iter()
            .any(|g| g.source_term == "Terminal"));
        assert!(!after_ren
            .glossary
            .iter()
            .any(|g| g.source_term == "Station"));
        assert_eq!(
            db.query_entries(&EntryFilter::default()).unwrap()[0].qa_status,
            QaStatus::Ok
        );

        // Откат возвращает исходный термин Station и пересчитывает QA обратно.
        db.rollback_checkpoint(cp_ren).unwrap();
        let after_rb = db.get_bible().unwrap();
        assert!(after_rb.glossary.iter().any(|g| g.source_term == "Station"));
        assert!(!after_rb
            .glossary
            .iter()
            .any(|g| g.source_term == "Terminal"));
        assert_eq!(
            db.query_entries(&EntryFilter::default()).unwrap()[0].qa_status,
            QaStatus::Warning
        );

        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn save_bible_batch_chain_occupied_key_conflict_and_read_only_policy() {
        let mut db = ProjectDb::open_in_memory().unwrap();
        db.upsert_character(&mk_char("a", "Alpha", "Альфа"), false, None)
            .unwrap();
        db.upsert_character(&mk_char("b", "Beta", "Бета"), false, None)
            .unwrap();
        db.upsert_glossary_term(&mk_term("G1", "Т1"), false, None)
            .unwrap();
        db.upsert_glossary_term(&mk_term("G2", "Т2"), false, None)
            .unwrap();

        let cp_before = db.list_checkpoints(20).unwrap().len();

        // 1. Занятый ключ в БД без освобождения цели -> Conflict, БД и история не тронуты.
        let occupied_char = BibleSaveBatch {
            characters: vec![CharacterSaveItem {
                previous_tag: Some("a".into()),
                card: mk_char("b", "Alpha", "Альфа"),
            }],
            glossary: vec![],
            style_rules_md: None,
        };
        assert!(matches!(
            db.save_bible_batch(&occupied_char, false, None),
            Err(ProjectError::Conflict(_))
        ));
        let occupied_new_glossary = BibleSaveBatch {
            characters: vec![],
            glossary: vec![GlossarySaveItem {
                previous_source_term: None,
                term: mk_term("G2", "Другой"),
            }],
            style_rules_md: None,
        };
        assert!(matches!(
            db.save_bible_batch(&occupied_new_glossary, false, None),
            Err(ProjectError::Conflict(_))
        ));
        assert_eq!(db.list_checkpoints(20).unwrap().len(), cp_before);

        // 2. Цепочка переименований a -> b, b -> c и G1 -> G2, G2 -> G3 в одном чекпоинте.
        let chain_batch = BibleSaveBatch {
            characters: vec![
                CharacterSaveItem {
                    previous_tag: Some("a".into()),
                    card: mk_char("b", "Alpha", "Альфа"),
                },
                CharacterSaveItem {
                    previous_tag: Some("b".into()),
                    card: mk_char("c", "Beta", "Бета"),
                },
            ],
            glossary: vec![
                GlossarySaveItem {
                    previous_source_term: Some("G1".into()),
                    term: mk_term("G2", "Т1"),
                },
                GlossarySaveItem {
                    previous_source_term: Some("G2".into()),
                    term: mk_term("G3", "Т2"),
                },
            ],
            style_rules_md: Some("Новые правила".into()),
        };
        let cp_chain = db
            .save_bible_batch(&chain_batch, false, None)
            .unwrap()
            .unwrap();
        let after = db.get_bible().unwrap();
        assert_eq!(after.characters.len(), 2);
        assert!(after.characters.iter().all(|c| c.tag != "a"));
        assert_eq!(
            after
                .characters
                .iter()
                .find(|c| c.tag == "b")
                .unwrap()
                .translated_name,
            "Альфа"
        );
        assert_eq!(
            after
                .characters
                .iter()
                .find(|c| c.tag == "c")
                .unwrap()
                .translated_name,
            "Бета"
        );
        assert_eq!(after.glossary.len(), 2);
        assert!(after.glossary.iter().all(|g| g.source_term != "G1"));
        assert_eq!(
            after
                .glossary
                .iter()
                .find(|g| g.source_term == "G2")
                .unwrap()
                .target_term,
            "Т1"
        );
        assert_eq!(
            after
                .glossary
                .iter()
                .find(|g| g.source_term == "G3")
                .unwrap()
                .target_term,
            "Т2"
        );
        assert_eq!(after.style_rules_md, "Новые правила");

        // Откат возвращает всю цепочку и правила целиком.
        db.rollback_checkpoint(cp_chain).unwrap();
        let rolled = db.get_bible().unwrap();
        assert_eq!(
            rolled
                .characters
                .iter()
                .find(|c| c.tag == "a")
                .unwrap()
                .translated_name,
            "Альфа"
        );
        assert_eq!(
            rolled
                .characters
                .iter()
                .find(|c| c.tag == "b")
                .unwrap()
                .translated_name,
            "Бета"
        );
        assert!(rolled.characters.iter().all(|c| c.tag != "c"));
        assert_eq!(
            rolled
                .glossary
                .iter()
                .find(|g| g.source_term == "G1")
                .unwrap()
                .target_term,
            "Т1"
        );
        assert_eq!(
            rolled
                .glossary
                .iter()
                .find(|g| g.source_term == "G2")
                .unwrap()
                .target_term,
            "Т2"
        );
        assert!(rolled.glossary.iter().all(|g| g.source_term != "G3"));
        assert_eq!(rolled.style_rules_md, "");

        // 3. Политика read_only блокирует агента, но не человека.
        db.set_bible_write_policy(BibleWritePolicy::ReadOnly)
            .unwrap();
        assert!(matches!(
            db.save_bible_batch(&chain_batch, true, None),
            Err(ProjectError::BibleReadOnly)
        ));
        assert!(db.save_bible_batch(&chain_batch, false, None).is_ok());
    }
}
