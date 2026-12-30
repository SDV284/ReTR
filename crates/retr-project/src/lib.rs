//! Проектная БД ReTR на SQLite WAL + FTS5.
//!
//! Обеспечивает:
//! - хранение текущего слоя (`entries` с `rev`) и предложенных правок (`staged_edits` с
//!   поддержкой нескольких кандидатов и детекта `stale`-конфликтов);
//! - Библию перевода (`style_rules_md`, `characters`, `glossary`) с версионированием и откатами;
//! - чекпоинты (`checkpoints` + `checkpoint_deltas` + `bible_revisions`);
//! - Translation Memory (`tm_entries`);
//! - импорт `game/tl/<lang>/*.rpy` + `.retr/cache/context.json` и lossless `export_tl`.

pub mod bible;
pub mod db_path;
pub mod error;
pub mod export;
pub mod import;
pub mod merge;
pub mod model;
pub mod qa_rules;
pub mod schema;
pub mod sessions;

use std::collections::HashMap;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use retr_qa::{BlockKind, QaIssue, QaStatus};
use rusqlite::{params, Connection, OptionalExtension};
use sha2::{Digest, Sha256};

pub use db_path::{
    detect_saved_target_lang, ensure_lang_db_path, find_existing_db_path_for_lang,
    has_any_project_db, last_lang_marker_path, legacy_project_db_path, normalize_lang_slug,
    peek_db_target_lang, project_db_path_for_lang, read_last_lang, write_last_lang,
};
pub use error::{ProjectError, Result};
pub use model::*;

pub(crate) fn now_ts() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

pub(crate) fn sha256_bytes(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    hex::encode(hasher.finalize())
}

pub(crate) fn normalize_tm_key(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Основная точка доступа к `.retr/project.db`.
pub struct ProjectDb {
    pub(crate) conn: Connection,
}

impl ProjectDb {
    /// Открывает (или создаёт) файл `.retr/project.db` и применяет миграции.
    pub fn open(db_path: &Path) -> Result<Self> {
        if let Some(parent) = db_path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let conn = Connection::open(db_path)?;
        schema::configure_and_migrate(&conn)?;
        Ok(Self { conn })
    }

    /// In-memory БД для unit-тестов.
    pub fn open_in_memory() -> Result<Self> {
        let conn = Connection::open_in_memory()?;
        schema::configure_and_migrate(&conn)?;
        Ok(Self { conn })
    }

    pub fn set_meta(&self, key: &str, value: &str) -> Result<()> {
        self.conn.execute(
            "INSERT INTO project_meta (key, value) VALUES (?1, ?2)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![key, value],
        )?;
        Ok(())
    }

    pub fn get_meta(&self, key: &str) -> Result<Option<String>> {
        let v = self
            .conn
            .query_row(
                "SELECT value FROM project_meta WHERE key = ?1",
                [key],
                |r| r.get(0),
            )
            .optional()?;
        Ok(v)
    }

    /// Сколько строк сохранено в БД, хотя на диске их блоков нет.
    pub fn missing_entries_count(&self) -> Result<usize> {
        let count: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM entries WHERE missing_on_disk != 0",
            [],
            |r| r.get(0),
        )?;
        Ok(count as usize)
    }

    /// Прогресс строк по парам `(файл, метка)`. Сводки по файлу и проекту складываются из него.
    fn line_progress(
        &self,
        file_id: Option<i64>,
    ) -> Result<HashMap<(i64, Option<String>), LineProgress>> {
        let mut stmt = self.conn.prepare(
            "SELECT e.file_id, e.scene_label,
                    SUM(p.entry_id IS NOT NULL),
                    SUM(p.entry_id IS NULL AND e.review_status = 'untranslated'),
                    SUM(p.entry_id IS NULL AND e.review_status NOT IN ('untranslated', 'approved')),
                    SUM(p.entry_id IS NULL AND e.review_status = 'approved')
             FROM entries e
             LEFT JOIN (SELECT DISTINCT entry_id FROM staged_edits WHERE state = 'pending') p
                    ON p.entry_id = e.id
             WHERE e.missing_on_disk = 0 AND (?1 IS NULL OR e.file_id = ?1)
             GROUP BY e.file_id, e.scene_label",
        )?;
        let rows = stmt
            .query_map([file_id], |r| {
                Ok((
                    (r.get(0)?, r.get(1)?),
                    LineProgress {
                        staged: r.get::<_, i64>(2)? as usize,
                        untranslated: r.get::<_, i64>(3)? as usize,
                        draft: r.get::<_, i64>(4)? as usize,
                        approved: r.get::<_, i64>(5)? as usize,
                    },
                ))
            })?
            .collect::<std::result::Result<HashMap<_, _>, _>>()?;
        Ok(rows)
    }

    /// Сводная статистика проекта (инструмент `project_overview`).
    pub fn overview(&self) -> Result<ProjectOverview> {
        let source_lang = self
            .get_meta("source_lang")?
            .unwrap_or_else(|| "english".to_string());
        let target_lang = self
            .get_meta("target_lang")?
            .unwrap_or_else(|| "russian".to_string());

        let (files_count, dirty_files_count): (i64, i64) = self.conn.query_row(
            "SELECT COUNT(*), COALESCE(SUM(CASE WHEN dirty_export != 0 AND disk_sha256 != '' THEN 1 ELSE 0 END), 0) FROM files",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;

        let (
            total_entries,
            untranslated_count,
            draft_count,
            ai_reviewed_count,
            approved_count,
            qa_warning_count,
            qa_error_count,
        ): (i64, i64, i64, i64, i64, i64, i64) = self.conn.query_row(
            "SELECT COUNT(*),
                    COALESCE(SUM(CASE WHEN review_status = 'untranslated' THEN 1 ELSE 0 END), 0),
                    COALESCE(SUM(CASE WHEN review_status = 'draft' THEN 1 ELSE 0 END), 0),
                    COALESCE(SUM(CASE WHEN review_status = 'ai_reviewed' THEN 1 ELSE 0 END), 0),
                    COALESCE(SUM(CASE WHEN review_status = 'approved' THEN 1 ELSE 0 END), 0),
                    COALESCE(SUM(CASE WHEN qa_status = 'warning' THEN 1 ELSE 0 END), 0),
                    COALESCE(SUM(CASE WHEN qa_status = 'error' THEN 1 ELSE 0 END), 0)
             FROM entries
             WHERE missing_on_disk = 0",
            [],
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
        )?;

        let (pending_staged_count, conflict_staged_count): (i64, i64) = self.conn.query_row(
            "SELECT COUNT(*),
                    COALESCE(SUM(CASE WHEN s.base_rev < e.rev THEN 1 ELSE 0 END), 0)
             FROM staged_edits s
             JOIN entries e ON e.id = s.entry_id
             WHERE s.state = 'pending'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;

        let characters_count: i64 =
            self.conn
                .query_row("SELECT COUNT(*) FROM characters", [], |r| r.get(0))?;
        let glossary_count: i64 =
            self.conn
                .query_row("SELECT COUNT(*) FROM glossary", [], |r| r.get(0))?;
        let mut progress = LineProgress::default();
        for part in self.line_progress(None)?.into_values() {
            progress += part;
        }

        Ok(ProjectOverview {
            source_lang,
            target_lang,
            files_count: files_count as usize,
            dirty_files_count: dirty_files_count as usize,
            total_entries: total_entries as usize,
            untranslated_count: untranslated_count as usize,
            draft_count: draft_count as usize,
            ai_reviewed_count: ai_reviewed_count as usize,
            approved_count: approved_count as usize,
            pending_staged_count: pending_staged_count as usize,
            conflict_staged_count: conflict_staged_count as usize,
            qa_warning_count: qa_warning_count as usize,
            qa_error_count: qa_error_count as usize,
            characters_count: characters_count as usize,
            glossary_count: glossary_count as usize,
            progress,
        })
    }

    /// Список файлов проекта со счётчиками `+N` (staged) и `⚠ K` (QA).
    pub fn list_files(&self) -> Result<Vec<FileSummary>> {
        let mut progress: HashMap<i64, LineProgress> = HashMap::new();
        for ((file_id, _), part) in self.line_progress(None)? {
            *progress.entry(file_id).or_default() += part;
        }
        let mut stmt = self.conn.prepare(
            "SELECT f.id, f.rel_tl_path, f.source_rpy_path, f.disk_sha256,
                    (f.dirty_export != 0 AND f.disk_sha256 != ''),
                    (SELECT COUNT(*) FROM entries e WHERE e.file_id = f.id AND e.missing_on_disk = 0) AS total,
                    (SELECT COUNT(*) FROM entries e WHERE e.file_id = f.id AND e.missing_on_disk = 0 AND e.review_status = 'untranslated') AS untran,
                    (SELECT COUNT(DISTINCT s.entry_id) FROM staged_edits s
                        JOIN entries e ON e.id = s.entry_id
                        WHERE e.file_id = f.id AND s.state = 'pending') AS staged,
                    (SELECT COUNT(*) FROM entries e WHERE e.file_id = f.id AND e.missing_on_disk = 0 AND e.qa_status != 'ok') AS qa_issues
             FROM files f
             ORDER BY f.rel_tl_path ASC",
        )?;
        let rows = stmt
            .query_map([], |r| {
                let id = r.get(0)?;
                Ok(FileSummary {
                    id,
                    rel_tl_path: r.get(1)?,
                    source_rpy_path: r.get(2)?,
                    disk_sha256: r.get(3)?,
                    dirty_export: r.get::<_, i64>(4)? != 0,
                    total_entries: r.get::<_, i64>(5)? as usize,
                    untranslated_count: r.get::<_, i64>(6)? as usize,
                    pending_staged_count: r.get::<_, i64>(7)? as usize,
                    qa_issue_count: r.get::<_, i64>(8)? as usize,
                    progress: progress.get(&id).copied().unwrap_or_default(),
                })
            })?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    /// Сколько реплик у каждого говорящего (по тегу Ren'Py).
    pub fn speaker_counts(&self) -> Result<HashMap<String, usize>> {
        let mut stmt = self.conn.prepare(
            "SELECT speaker_tag, COUNT(*) FROM entries
             WHERE speaker_tag IS NOT NULL AND missing_on_disk = 0
             GROUP BY speaker_tag",
        )?;
        let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get::<_, i64>(1)? as usize)))?;
        Ok(rows.collect::<std::result::Result<_, _>>()?)
    }

    /// Список сцен (`label`) с опциональным фильтром по файлу.
    pub fn list_scenes(&self, file_id: Option<i64>) -> Result<Vec<SceneSummary>> {
        let progress = self.line_progress(file_id)?;
        let sql = if file_id.is_some() {
            "SELECT e.file_id, f.rel_tl_path, e.scene_label,
                    SUM(CASE WHEN e.missing_on_disk = 0 THEN 1 ELSE 0 END) AS total,
                    SUM(CASE WHEN e.review_status = 'untranslated' AND e.missing_on_disk = 0 THEN 1 ELSE 0 END) AS untran,
                    (SELECT COUNT(DISTINCT s.entry_id) FROM staged_edits s
                        JOIN entries e2 ON e2.id = s.entry_id
                        WHERE e2.file_id = e.file_id AND e2.scene_label IS e.scene_label AND s.state = 'pending') AS staged,
                    SUM(CASE WHEN e.qa_status != 'ok' AND e.missing_on_disk = 0 THEN 1 ELSE 0 END) AS qa_issues
             FROM entries e
             JOIN files f ON f.id = e.file_id
             WHERE e.file_id = ?1
             GROUP BY e.file_id, e.scene_label
             ORDER BY MIN(e.order_index) ASC"
        } else {
            "SELECT e.file_id, f.rel_tl_path, e.scene_label,
                    SUM(CASE WHEN e.missing_on_disk = 0 THEN 1 ELSE 0 END) AS total,
                    SUM(CASE WHEN e.review_status = 'untranslated' AND e.missing_on_disk = 0 THEN 1 ELSE 0 END) AS untran,
                    (SELECT COUNT(DISTINCT s.entry_id) FROM staged_edits s
                        JOIN entries e2 ON e2.id = s.entry_id
                        WHERE e2.file_id = e.file_id AND e2.scene_label IS e.scene_label AND s.state = 'pending') AS staged,
                    SUM(CASE WHEN e.qa_status != 'ok' AND e.missing_on_disk = 0 THEN 1 ELSE 0 END) AS qa_issues
             FROM entries e
             JOIN files f ON f.id = e.file_id
             GROUP BY e.file_id, e.scene_label
             ORDER BY f.rel_tl_path ASC, MIN(e.order_index) ASC"
        };
        let mut stmt = self.conn.prepare(sql)?;
        let map_row = |r: &rusqlite::Row<'_>| {
            let key = (r.get(0)?, r.get(2)?);
            let progress = progress.get(&key).copied().unwrap_or_default();
            let (file_id, scene_label) = key;
            Ok(SceneSummary {
                file_id,
                rel_tl_path: r.get(1)?,
                scene_label,
                total_entries: r.get::<_, i64>(3)? as usize,
                untranslated_count: r.get::<_, i64>(4)? as usize,
                pending_staged_count: r.get::<_, i64>(5)? as usize,
                qa_issue_count: r.get::<_, i64>(6)? as usize,
                progress,
            })
        };
        let rows = if let Some(fid) = file_id {
            stmt.query_map([fid], map_row)?
                .collect::<std::result::Result<Vec<_>, _>>()?
        } else {
            stmt.query_map([], map_row)?
                .collect::<std::result::Result<Vec<_>, _>>()?
        };
        Ok(rows)
    }

    fn attach_pending_staged(&self, entries: &mut [EntryRow]) -> Result<()> {
        if entries.is_empty() {
            return Ok(());
        }
        let mut by_id: HashMap<i64, usize> = HashMap::with_capacity(entries.len());
        let mut placeholders = Vec::with_capacity(entries.len());
        for (i, e) in entries.iter().enumerate() {
            by_id.insert(e.id, i);
            placeholders.push(e.id.to_string());
        }
        let sql = format!(
            "SELECT id, entry_id, run_id, base_rev, proposed_text, reason, qa_status, qa_json, state, created_at
             FROM staged_edits
             WHERE state = 'pending' AND entry_id IN ({})
             ORDER BY id ASC",
            placeholders.join(",")
        );
        let mut stmt = self.conn.prepare(&sql)?;
        let rows = stmt.query_map([], |r| {
            let qa_s: String = r.get(6)?;
            let qa_json: String = r.get(7)?;
            let qa_status = match qa_s.as_str() {
                "error" => QaStatus::Error,
                "warning" => QaStatus::Warning,
                _ => QaStatus::Ok,
            };
            let qa_issues: Vec<QaIssue> = serde_json::from_str(&qa_json).unwrap_or_default();
            Ok(StagedEditRow {
                id: r.get(0)?,
                entry_id: r.get(1)?,
                run_id: r.get(2)?,
                base_rev: r.get(3)?,
                is_stale: false,
                proposed_text: r.get(4)?,
                reason: r.get(5)?,
                qa_status,
                qa_issues,
                state: r.get(8)?,
                created_at: r.get(9)?,
            })
        })?;
        for row in rows {
            let mut st = row?;
            if let Some(&idx) = by_id.get(&st.entry_id) {
                st.is_stale = st.base_rev < entries[idx].rev;
                entries[idx].pending_staged.push(st);
            }
        }
        Ok(())
    }

    /// Выборка строк с фильтрами + вложенными `pending_staged` кандидатами.
    pub fn query_entries(&self, filter: &EntryFilter) -> Result<Vec<EntryRow>> {
        let mut clauses: Vec<String> = Vec::new();
        let mut values: Vec<rusqlite::types::Value> = Vec::new();

        if let Some(fid) = filter.file_id {
            values.push(fid.into());
            clauses.push(format!("e.file_id = ?{}", values.len()));
        }
        if filter.scene_label_is_null {
            clauses.push("e.scene_label IS NULL".to_string());
        } else if let Some(ref sc) = filter.scene_label {
            values.push(sc.clone().into());
            clauses.push(format!("e.scene_label = ?{}", values.len()));
        }
        if let Some(ref sp) = filter.speaker_tag {
            values.push(sp.clone().into());
            clauses.push(format!("e.speaker_tag = ?{}", values.len()));
        }
        if let Some(rs) = filter.review_status {
            values.push(rs.as_str().to_string().into());
            clauses.push(format!("e.review_status = ?{}", values.len()));
        }
        if filter.only_staged {
            clauses.push(
                "EXISTS (SELECT 1 FROM staged_edits s WHERE s.entry_id = e.id AND s.state = 'pending')"
                    .to_string(),
            );
        }
        if filter.only_conflicts {
            clauses.push(
                "EXISTS (SELECT 1 FROM staged_edits s WHERE s.entry_id = e.id AND s.state = 'pending' AND s.base_rev < e.rev)"
                    .to_string(),
            );
        }
        if filter.only_qa_issues {
            clauses.push("e.qa_status != 'ok'".to_string());
        }
        if filter.only_bookmarked {
            clauses.push("e.bookmarked != 0".to_string());
        }
        if filter.exclude_missing {
            clauses.push("e.missing_on_disk = 0".to_string());
        }

        let where_sql = if clauses.is_empty() {
            String::new()
        } else {
            format!("WHERE {}", clauses.join(" AND "))
        };
        let limit_sql = match (filter.limit, filter.offset) {
            (Some(lim), Some(off)) => format!("LIMIT {lim} OFFSET {off}"),
            (Some(lim), None) => format!("LIMIT {lim}"),
            (None, Some(off)) => format!("LIMIT -1 OFFSET {off}"),
            (None, None) => String::new(),
        };

        let sql = format!(
            "SELECT e.id, e.file_id, e.order_index, e.tl_id, e.block_kind, e.scene_label,
                    e.speaker_tag, e.original_text, e.current_text, e.rev, e.context_json,
                    e.review_status, e.qa_status, e.qa_json, e.bookmarked, e.updated_at,
                    e.missing_on_disk
             FROM entries e
             {where_sql}
             ORDER BY e.file_id ASC, e.order_index ASC
             {limit_sql}"
        );

        let mut stmt = self.conn.prepare(&sql)?;
        let mut entries = stmt
            .query_map(rusqlite::params_from_iter(values.iter()), map_entry_row)?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        self.attach_pending_staged(&mut entries)?;
        Ok(entries)
    }

    /// Полнотекстовый поиск через FTS5 (`entries_fts`).
    pub fn search_entries_fts(&self, query: &str, limit: usize) -> Result<Vec<EntryRow>> {
        let q = query.trim();
        if q.is_empty() {
            return Ok(Vec::new());
        }
        // Безопасно экранируем фразу для FTS5 MATCH, чтобы знаки препинания не ломали синтаксис.
        let safe_q = format!("\"{}\"", q.replace('"', "\"\""));
        let mut stmt = self.conn.prepare(
            "SELECT e.id, e.file_id, e.order_index, e.tl_id, e.block_kind, e.scene_label,
                    e.speaker_tag, e.original_text, e.current_text, e.rev, e.context_json,
                    e.review_status, e.qa_status, e.qa_json, e.bookmarked, e.updated_at,
                    e.missing_on_disk
             FROM entries_fts f
             JOIN entries e ON e.id = f.rowid
             WHERE entries_fts MATCH ?1
             ORDER BY bm25(entries_fts)
             LIMIT ?2",
        )?;
        let mut entries = stmt
            .query_map(params![safe_q, limit as i64], map_entry_row)?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        self.attach_pending_staged(&mut entries)?;
        Ok(entries)
    }

    pub fn set_bookmarked(&self, entry_id: i64, bookmarked: bool) -> Result<()> {
        let n = self.conn.execute(
            "UPDATE entries SET bookmarked = ?1 WHERE id = ?2",
            params![i64::from(bookmarked), entry_id],
        )?;
        if n == 0 {
            return Err(ProjectError::NotFound(format!("entry {entry_id}")));
        }
        Ok(())
    }

    /// Возвращает одну строку по `id` вместе с её `pending_staged` кандидатами.
    pub fn get_entry(&self, entry_id: i64) -> Result<EntryRow> {
        let mut entry = self
            .conn
            .query_row(
                "SELECT e.id, e.file_id, e.order_index, e.tl_id, e.block_kind, e.scene_label,
                        e.speaker_tag, e.original_text, e.current_text, e.rev, e.context_json,
                        e.review_status, e.qa_status, e.qa_json, e.bookmarked, e.updated_at,
                    e.missing_on_disk
                 FROM entries e
                 WHERE e.id = ?1",
                [entry_id],
                map_entry_row,
            )
            .optional()?
            .ok_or_else(|| ProjectError::NotFound(format!("entry {entry_id}")))?;
        self.attach_pending_staged(std::slice::from_mut(&mut entry))?;
        Ok(entry)
    }

    /// Явно меняет `review_status` строки без правки текста (например, переключение `draft` ↔ `approved`).
    pub fn set_entry_review_status(&mut self, entry_id: i64, status: ReviewStatus) -> Result<()> {
        let now = now_ts();
        let n = self.conn.execute(
            "UPDATE entries SET review_status = ?1, updated_at = ?2 WHERE id = ?3",
            params![status.as_str(), now, entry_id],
        )?;
        if n == 0 {
            return Err(ProjectError::NotFound(format!("entry {entry_id}")));
        }
        Ok(())
    }

    /// Поиск точного совпадения в Translation Memory (`tm_entries`).
    pub fn find_tm_exact(&self, original_text: &str) -> Result<Option<TmMatch>> {
        let norm = normalize_tm_key(original_text);
        if norm.is_empty() {
            return Ok(None);
        }
        let row = self
            .conn
            .query_row(
                "SELECT original_text, translated_text, hits FROM tm_entries WHERE normalized_orig = ?1",
                [norm],
                |r| {
                    Ok(TmMatch {
                        original_text: r.get(0)?,
                        translated_text: r.get(1)?,
                        hits: r.get(2)?,
                    })
                },
            )
            .optional()?;
        Ok(row)
    }

    /// Регистрирует запуск агента/батча в `agent_runs`.
    pub fn start_agent_run(
        &self,
        driver_kind: &str,
        model: Option<&str>,
        summary: Option<&str>,
    ) -> Result<i64> {
        let now = now_ts();
        self.conn.execute(
            "INSERT INTO agent_runs (driver_kind, model, summary, status, started_at)
             VALUES (?1, ?2, ?3, 'running', ?4)",
            params![driver_kind, model, summary, now],
        )?;
        Ok(self.conn.last_insert_rowid())
    }

    pub fn finish_agent_run(
        &self,
        run_id: i64,
        status: &str,
        tokens_in: i64,
        tokens_out: i64,
    ) -> Result<()> {
        let now = now_ts();
        self.conn.execute(
            "UPDATE agent_runs
             SET status = ?1, tokens_in = ?2, tokens_out = ?3, finished_at = ?4
             WHERE id = ?5",
            params![status, tokens_in, tokens_out, now, run_id],
        )?;
        Ok(())
    }
}

fn map_entry_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<EntryRow> {
    let block_kind_s: String = r.get(4)?;
    let ctx_json: Option<String> = r.get(10)?;
    let review_s: String = r.get(11)?;
    let qa_s: String = r.get(12)?;
    let qa_json: String = r.get(13)?;

    let context: Option<EntryContext> = ctx_json
        .as_deref()
        .and_then(|j| serde_json::from_str(j).ok());
    let qa_status = match qa_s.as_str() {
        "error" => QaStatus::Error,
        "warning" => QaStatus::Warning,
        _ => QaStatus::Ok,
    };
    let qa_issues: Vec<QaIssue> = serde_json::from_str(&qa_json).unwrap_or_default();

    Ok(EntryRow {
        id: r.get(0)?,
        file_id: r.get(1)?,
        order_index: r.get(2)?,
        tl_id: r.get(3)?,
        block_kind: BlockKind::parse(&block_kind_s),
        scene_label: r.get(5)?,
        speaker_tag: r.get(6)?,
        original_text: r.get(7)?,
        current_text: r.get(8)?,
        rev: r.get(9)?,
        context,
        review_status: ReviewStatus::parse(&review_s),
        qa_status,
        qa_issues,
        bookmarked: r.get::<_, i64>(14)? != 0,
        updated_at: r.get(15)?,
        missing_on_disk: r.get::<_, i64>(16)? != 0,
        pending_staged: Vec::new(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;
    use std::path::PathBuf;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "retr-project-{name}-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    const SAMPLE_TL: &str = r#"# Generated by ReTR

# script.rpy:10
translate russian start_11111111:

    # s "Good morning, [player]!"
    s ""

# script.rpy:12
translate russian start_22222222:

    # "The sun rises over the Literature Club."
    ""

translate russian strings:

    # script.rpy:20
    old "Start Game"
    new ""
"#;

    const SAMPLE_CONTEXT: &str = r#"{
  "version": 1,
  "lang": "russian",
  "characters": [
    {"tag": "s", "original_name": "Sayori", "source_file": "definitions.rpy"}
  ],
  "entries": {
    "start_11111111": {
      "source_file": "script.rpy",
      "line": 10,
      "scene_label": "start",
      "block_kind": "dialogue",
      "speaker_tag": "s",
      "speaker_attrs": ["happ"],
      "stage_directions": ["scene bg club_day", "show sayori happ"]
    },
    "start_22222222": {
      "source_file": "script.rpy",
      "line": 12,
      "scene_label": "start",
      "block_kind": "narration",
      "speaker_tag": null,
      "speaker_attrs": [],
      "stage_directions": ["scene bg club_day"]
    }
  },
  "strings": {
    "Start Game": {
      "source_file": "script.rpy",
      "line": 20,
      "scene_label": "screen:main_menu",
      "block_kind": "string",
      "stage_directions": []
    }
  }
}"#;

    #[test]
    fn full_stage_merge_rollback_export_roundtrip() {
        let dir = temp_dir("full-cycle");
        let tl_dir = dir.join("game/tl/russian");
        std::fs::create_dir_all(&tl_dir).unwrap();
        let tl_file = tl_dir.join("script.rpy");
        std::fs::write(&tl_file, SAMPLE_TL).unwrap();
        let ctx_file = dir.join(".retr/cache/context.json");
        std::fs::create_dir_all(ctx_file.parent().unwrap()).unwrap();
        std::fs::write(&ctx_file, SAMPLE_CONTEXT).unwrap();

        let mut db = ProjectDb::open(&dir.join(".retr/project.db")).unwrap();
        let imp = db.import_tl_dir(&tl_dir, Some(&ctx_file)).unwrap();
        assert_eq!(imp.files_scanned, 1);
        assert_eq!(imp.entries_inserted, 3);
        assert_eq!(imp.characters_seeded, 1);

        // Проверяем импорт контекста и персонажей.
        let entries = db.query_entries(&EntryFilter::default()).unwrap();
        assert_eq!(entries.len(), 3);
        assert_eq!(entries[0].scene_label.as_deref(), Some("start"));
        assert_eq!(
            entries[0].context.as_ref().unwrap().stage_directions,
            vec!["scene bg club_day", "show sayori happ"]
        );

        // Проверяем FTS5 поиск.
        let fts = db.search_entries_fts("Literature", 10).unwrap();
        assert_eq!(fts.len(), 1);
        assert_eq!(fts[0].id, entries[1].id);

        // Запускаем агента (run1): 1 чистая правка + 1 правка с QA Error (потерян [player]) + 1 чистая UI.
        let run1 = db
            .start_agent_run("builtin_api", Some("test-model"), Some("translate start"))
            .unwrap();
        let st1 = db
            .stage_edits(
                Some(run1),
                &[
                    StageEditInput {
                        entry_id: entries[0].id,
                        proposed_text: "Доброе утро!".to_string(), // потерян [player] -> QA Error!
                        expected_rev: Some(entries[0].rev),
                        reason: Some("first try".to_string()),
                    },
                    StageEditInput {
                        entry_id: entries[1].id,
                        proposed_text: "Солнце встаёт над Литературным клубом.".to_string(),
                        expected_rev: Some(entries[1].rev),
                        reason: None,
                    },
                    StageEditInput {
                        entry_id: entries[2].id,
                        proposed_text: "Начать игру".to_string(),
                        expected_rev: Some(entries[2].rev),
                        reason: None,
                    },
                ],
            )
            .unwrap();
        assert_eq!(st1.error_count, 1);
        assert_eq!(st1.stale_count, 0);

        // Инвариант: ретрай в рамках того же run_id заменяет (superseded) старую попытку!
        let st_retry = db
            .stage_edits(
                Some(run1),
                &[StageEditInput {
                    entry_id: entries[0].id,
                    proposed_text: "Доброе утро, [player]!".to_string(),
                    expected_rev: Some(entries[0].rev),
                    reason: Some("fixed var".to_string()),
                }],
            )
            .unwrap();
        assert_eq!(st_retry.error_count, 0);
        assert_eq!(st_retry.outcomes[0].superseded_previous, 1);

        // Другой запуск (run2) предлагает конкурирующий вариант для entries[2] -> 2 pending-кандидата!
        let run2 = db
            .start_agent_run("claude_code", Some("sonnet"), Some("alt ui"))
            .unwrap();
        db.stage_edits(
            Some(run2),
            &[StageEditInput {
                entry_id: entries[2].id,
                proposed_text: "Играть".to_string(),
                expected_rev: Some(entries[2].rev),
                reason: Some("shorter".to_string()),
            }],
        )
        .unwrap();

        // Пользователь вручную правит entries[1] пока staged_edit ещё pending -> entries[1] staged становится stale!
        db.update_entry_text(entries[1].id, "Ручной черновик.", None)
            .unwrap();

        // Accept Clean -> Draft:
        // - entries[0]: чистая и без конфликтов -> ПРИНИМАЕТСЯ в draft (НЕ approved!)
        // - entries[1]: stale (base_rev < rev) -> ПРОПУСКАЕТСЯ как конфликт
        // - entries[2]: 2 конкурирующих кандидата -> ПРОПУСКАЕТСЯ как competing
        let merge = db.accept_scope(&MergeScope::All, true, false).unwrap();
        assert_eq!(merge.accepted_count, 1);
        assert_eq!(merge.skipped_conflicts, 1);
        assert_eq!(merge.skipped_competing, 1);
        let cp_id = merge.checkpoint_id.unwrap();

        let after_merge = db.query_entries(&EntryFilter::default()).unwrap();
        assert_eq!(after_merge[0].current_text, "Доброе утро, [player]!");
        assert_eq!(after_merge[0].review_status, ReviewStatus::Draft);
        assert_eq!(after_merge[1].current_text, "Ручной черновик.");

        // Экспорт в tl/ (lossless) и проверка файла на диске.
        let exp = db.export_dirty_files(&tl_dir, false).unwrap();
        assert_eq!(exp.files_exported, 1);
        assert_eq!(exp.entries_written, 2);
        let disk = std::fs::read_to_string(&tl_file).unwrap();
        assert!(disk.contains("s \"Доброе утро, [player]!\""));
        assert!(disk.contains("\"Ручной черновик.\""));
        assert!(disk.contains("# s \"Good morning, [player]!\""));
        assert!(disk.contains("new \"\"")); // entries[2] не трогали

        // Tripwire внешней модификации файла.
        std::fs::write(&tl_file, format!("{disk}\n# external edit\n")).unwrap();
        let ext = db.check_external_modifications(&tl_dir).unwrap();
        assert_eq!(ext, vec!["script.rpy"]);

        // До отката TM содержит принятый перевод.
        let tm_before = db
            .find_tm_exact("Good morning, [player]!")
            .unwrap()
            .unwrap();
        assert_eq!(tm_before.translated_text, "Доброе утро, [player]!");

        // Откат чекпоинта восстанавливает entries[0] в исходное untranslated состояние
        // и синхронно очищает устаревшую запись в TM!
        let rolled = db.rollback_checkpoint(cp_id).unwrap();
        assert_eq!(rolled, 1);
        let after_rb = db.query_entries(&EntryFilter::default()).unwrap();
        assert_eq!(after_rb[0].current_text, "");
        assert_eq!(after_rb[0].review_status, ReviewStatus::Untranslated);
        assert!(db
            .find_tm_exact("Good morning, [player]!")
            .unwrap()
            .is_none());

        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn bible_versioning_rollback_and_read_only_policy() {
        let mut db = ProjectDb::open_in_memory().unwrap();

        let cp1 = db
            .update_style_rules("Используйте букву ё.", true, None)
            .unwrap();
        let cp2 = db
            .upsert_character(
                &CharacterCard {
                    tag: "s".to_string(),
                    original_name: "Sayori".to_string(),
                    translated_name: "Сайори".to_string(),
                    gender: Some("f".to_string()),
                    speech_style: Some("жизнерадостная".to_string()),
                    addressing: BTreeMap::from([("mc".to_string(), "ты".to_string())]),
                    notes: None,
                },
                true,
                None,
            )
            .unwrap();
        let cp3 = db
            .upsert_glossary_term(
                &GlossaryTermInput {
                    source_term: "Literature Club".to_string(),
                    target_term: "Литературный клуб".to_string(),
                    case_sensitive: false,
                    forbidden: vec!["Клуб литературы".to_string()],
                    notes: None,
                },
                true,
                None,
            )
            .unwrap();

        let bible = db.get_bible().unwrap();
        assert_eq!(bible.style_rules_md, "Используйте букву ё.");
        assert_eq!(bible.characters.len(), 1);
        assert_eq!(bible.glossary.len(), 1);

        // Включаем read_only: агент получает BibleReadOnly, человек по-прежнему может править.
        db.set_bible_write_policy(BibleWritePolicy::ReadOnly)
            .unwrap();
        assert!(matches!(
            db.update_style_rules("hacked", true, None),
            Err(ProjectError::BibleReadOnly)
        ));
        assert!(db
            .update_style_rules("Правило человека", false, None)
            .is_ok());

        // Откатываем чекпоинты Библии.
        db.rollback_checkpoint(cp3).unwrap();
        db.rollback_checkpoint(cp2).unwrap();
        db.rollback_checkpoint(cp1).unwrap();
        let after = db.get_bible().unwrap();
        assert!(after.characters.is_empty());
        assert!(after.glossary.is_empty());
    }

    #[test]
    fn qa_resolutions_suppression_rules_and_agent_guardrail() {
        let dir = temp_dir("qa-rules");
        let tl_dir = dir.join("game/tl/russian");
        std::fs::create_dir_all(&tl_dir).unwrap();
        std::fs::write(tl_dir.join("script.rpy"), SAMPLE_TL).unwrap();

        let mut db = ProjectDb::open(&dir.join(".retr/project.db")).unwrap();
        db.import_tl_dir(&tl_dir, None).unwrap();
        let entries = db.query_entries(&EntryFilter::default()).unwrap();
        let e0 = entries[0].id; // Good morning, [player]!
        let e2 = entries[2].id; // Start Game (string)

        // 1. Warning QA_LENGTH_OVERFLOW на UI-строке.
        db.update_entry_text(
            e2,
            "Начать новую приключенческую визуальную новеллу прямо сейчас",
            None,
        )
        .unwrap();
        assert_eq!(db.get_entry(e2).unwrap().qa_status, QaStatus::Warning);

        // Агент создаёт правило length_ratio=8.0 -> предупреждение исчезает!
        let (rule, cp_rule) = db
            .upsert_qa_rule(
                &QaSuppressionRuleInput {
                    id: None,
                    qa_code: "QA_LENGTH_OVERFLOW".into(),
                    scope: "block_kind".into(),
                    scope_value: Some("string".into()),
                    pattern_type: "length_ratio".into(),
                    pattern_value: "8.0".into(),
                    reason: "Широкие кнопки в главном меню".into(),
                    enabled: true,
                },
                true,
                None,
            )
            .unwrap();
        assert_eq!(rule.created_by, "agent");
        assert_eq!(db.get_entry(e2).unwrap().qa_status, QaStatus::Ok);

        // Откат чекпоинта правила возвращает предупреждение обратно!
        db.rollback_checkpoint(cp_rule).unwrap();
        db.recompute_all_qa().unwrap();
        assert_eq!(db.get_entry(e2).unwrap().qa_status, QaStatus::Warning);

        // 2. Предохранитель: агент НЕ может молча подавить Error (QA_VAR_MISMATCH) ни правилом, ни resolve!
        db.update_entry_text(e0, "Доброе утро!", None).unwrap();
        assert_eq!(db.get_entry(e0).unwrap().qa_status, QaStatus::Error);

        assert!(db
            .upsert_qa_rule(
                &QaSuppressionRuleInput {
                    id: None,
                    qa_code: "QA_VAR_MISMATCH".into(),
                    scope: "project".into(),
                    scope_value: None,
                    pattern_type: "always".into(),
                    pattern_value: String::new(),
                    reason: "cheat".into(),
                    enabled: true,
                },
                true,
                None,
            )
            .is_err());

        let res_agent = db
            .resolve_qa_issue(
                e0,
                "QA_VAR_MISMATCH",
                QaAction::Ignore,
                "skip var",
                true,
                None,
            )
            .unwrap();
        assert_eq!(res_agent.action, QaAction::NeedsHumanReview);
        assert_eq!(db.get_entry(e0).unwrap().qa_status, QaStatus::Error);

        // Человек может принудительно проигнорировать, но при следующем редактировании (rev++) QA снова сработает!
        let res_human = db
            .resolve_qa_issue(
                e0,
                "QA_VAR_MISMATCH",
                QaAction::Ignore,
                "намеренно",
                false,
                None,
            )
            .unwrap();
        assert_eq!(res_human.action, QaAction::Ignore);
        assert_eq!(db.get_entry(e0).unwrap().qa_status, QaStatus::Ok);

        db.update_entry_text(e0, "Доброе утро!!", None).unwrap();
        assert_eq!(db.get_entry(e0).unwrap().qa_status, QaStatus::Error);

        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn multi_sessions_subagents_and_batch_jobs_persist() {
        let db = ProjectDb::open_in_memory().unwrap();
        let main1 = db
            .create_chat_session(
                "Акт 1",
                "main",
                None,
                None,
                None,
                Some("builtin_api"),
                None,
                Some("gpt-4o"),
            )
            .unwrap();
        let main2 = db
            .create_chat_session(
                "Сборка Библии",
                "main",
                None,
                None,
                None,
                Some("builtin_api"),
                None,
                None,
            )
            .unwrap();
        let sub = db
            .create_chat_session(
                "Чанк 1/4 · sleepover",
                "batch_worker",
                Some(main1.id),
                None,
                None,
                Some("builtin_api"),
                None,
                Some("gpt-4o"),
            )
            .unwrap();

        db.append_chat_message(sub.id, None, "user", "Translate chunk 1", None, None)
            .unwrap();
        db.append_chat_message(
            sub.id,
            None,
            "assistant",
            "Done 25 lines",
            Some("[\"stage_edits\"]"),
            None,
        )
        .unwrap();

        let sessions = db.list_chat_sessions().unwrap();
        assert_eq!(sessions.len(), 3);
        assert_eq!(sub.parent_session_id, Some(main1.id));
        let msgs = db.list_chat_messages(sub.id).unwrap();
        assert_eq!(msgs.len(), 2);
        assert_eq!(msgs[1].role, "assistant");

        // Удаление родительской сессии каскадно удаляет дочерних субагентов.
        db.delete_chat_session(main1.id).unwrap();
        let remaining = db.list_chat_sessions().unwrap();
        assert_eq!(remaining.len(), 1);
        assert_eq!(remaining[0].id, main2.id);
    }

    #[test]
    fn cli_sessions_move_to_their_own_table_once() {
        let dir = std::env::temp_dir().join(format!("retr_cli_sessions_{}", std::process::id()));
        std::fs::remove_dir_all(&dir).ok();
        let path = dir.join("project.db");
        let (chat, last) = {
            let db = ProjectDb::open(&path).unwrap();
            let chat = db
                .create_chat_session("t", "main", None, None, None, None, Some("codex"), None)
                .unwrap()
                .id;
            let msg = db.append_chat_message(chat, None, "user", "x", None, None);
            // Так номер сессии хранили прошлые версии.
            db.conn
                .execute("UPDATE chat_sessions SET external_session_id = 'old'", [])
                .unwrap();
            (chat, msg.unwrap().id)
        };
        let db = ProjectDb::open(&path).unwrap();
        let moved = db.get_cli_session(chat, "codex").unwrap().unwrap();
        assert_eq!(
            (moved.external_session_id.as_str(), moved.synced_msg_id),
            ("old", last)
        );
        assert!(db.get_cli_session(chat, "claude").unwrap().is_none());

        db.delete_cli_session(chat, "codex").unwrap();
        drop(db);
        let db = ProjectDb::open(&path).unwrap();
        assert!(db.list_cli_sessions(chat).unwrap().is_empty());
        drop(db);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn deleting_a_chat_covers_its_subagents() {
        let db = ProjectDb::open_in_memory().unwrap();
        let chat = |parent| {
            db.create_chat_session("t", "main", parent, None, None, None, None, None)
                .unwrap()
                .id
        };
        let root = chat(None);
        let child = chat(Some(root));
        let grandchild = chat(Some(child));
        let other = chat(None);
        for id in [grandchild, other] {
            db.set_cli_session(&CliSessionRow {
                session_id: id,
                profile_id: "codex".into(),
                external_session_id: format!("s-{id}"),
                synced_msg_id: 0,
            })
            .unwrap();
        }
        let mut tree = db.chat_session_tree(root).unwrap();
        tree.sort_unstable();
        assert_eq!(tree, [root, child, grandchild]);
        assert!(db.delete_chat_session(root).unwrap());
        assert!(db.list_cli_sessions(grandchild).unwrap().is_empty());
        assert_eq!(db.list_cli_sessions(other).unwrap().len(), 1);
    }

    #[test]
    fn edit_and_delete_chat_messages_handle_pending_staged_edits_selectively() {
        let dir = temp_dir("chat-rewind");
        let tl_dir = dir.join("game/tl/russian");
        std::fs::create_dir_all(&tl_dir).unwrap();
        std::fs::write(tl_dir.join("script.rpy"), SAMPLE_TL).unwrap();

        let mut db = ProjectDb::open(&dir.join(".retr/project.db")).unwrap();
        db.import_tl_dir(&tl_dir, None).unwrap();
        let entries = db.query_entries(&EntryFilter::default()).unwrap();
        let e0 = entries[0].id;
        let e1 = entries[1].id;
        let e2 = entries[2].id;

        let sess = db
            .create_chat_session("Сцена 1", "main", None, None, None, None, None, None)
            .unwrap();

        // Turn 1: stages edit on e0
        let run1 = db.start_agent_run("builtin_api", Some("m"), None).unwrap();
        let u1 = db
            .append_chat_message(sess.id, Some(run1), "user", "Переведи первую", None, None)
            .unwrap();
        db.append_chat_message(sess.id, Some(run1), "assistant", "Готово 1", None, None)
            .unwrap();
        db.stage_edits(
            Some(run1),
            &[StageEditInput {
                entry_id: e0,
                proposed_text: "Доброе утро, [player]!".into(),
                expected_rev: None,
                reason: None,
            }],
        )
        .unwrap();

        // Turn 2: stages edit on e1 (unaccepted)
        let run2 = db.start_agent_run("builtin_api", Some("m"), None).unwrap();
        let u2 = db
            .append_chat_message(sess.id, Some(run2), "user", "Переведи вторую", None, None)
            .unwrap();
        db.append_chat_message(sess.id, Some(run2), "assistant", "Готово 2", None, None)
            .unwrap();
        db.stage_edits(
            Some(run2),
            &[StageEditInput {
                entry_id: e1,
                proposed_text: "Пошли в клуб!".into(),
                expected_rev: None,
                reason: None,
            }],
        )
        .unwrap();

        // Turn 3: stages edit on e2 (unaccepted)
        let run3 = db.start_agent_run("builtin_api", Some("m"), None).unwrap();
        db.append_chat_message(sess.id, Some(run3), "user", "Переведи третью", None, None)
            .unwrap();
        db.append_chat_message(sess.id, Some(run3), "assistant", "Готово 3", None, None)
            .unwrap();
        db.stage_edits(
            Some(run3),
            &[StageEditInput {
                entry_id: e2,
                proposed_text: "Начать игру".into(),
                expected_rev: None,
                reason: None,
            }],
        )
        .unwrap();

        assert_eq!(db.overview().unwrap().pending_staged_count, 3);

        // Preview editing u2: 3 future messages (a2, u3, a3) & 2 pending staged edits (run2 + run3; NOT run1!)
        let prev = db.preview_message_rewind(sess.id, u2.id, false).unwrap();
        assert_eq!(prev.deleted_messages_count, 3);
        assert_eq!(prev.pending_staged_count, 2);
        assert_eq!(prev.affected_run_ids, vec![run2, run3]);

        // Edit u2 keeping staged edits (discard_staged = false)
        let kept = db
            .edit_chat_message_and_rewind(sess.id, u2.id, "Переведи вторую мягче", false)
            .unwrap();
        assert_eq!(kept.deleted_messages, 3);
        assert_eq!(kept.discarded_staged, 0);
        assert_eq!(kept.messages.len(), 3); // u1, a1, u2(edited)
        assert_eq!(kept.messages[2].content, "Переведи вторую мягче");
        assert_eq!(kept.overview.pending_staged_count, 3);

        // Now delete u2 discarding staged edits (discard_staged = true): only run2's pending staged edit is rejected; run1 stays!
        let del = db.delete_chat_message_from(sess.id, u2.id, true).unwrap();
        assert_eq!(del.deleted_messages, 1);
        assert_eq!(del.discarded_staged, 1);
        assert_eq!(del.messages.len(), 2); // u1, a1
        assert_eq!(del.messages[0].id, u1.id);
        assert_eq!(del.overview.pending_staged_count, 2); // run1 + run3 (already unlinked after previous edit)

        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn agent_bible_mutations_in_same_run_group_into_single_rollbackable_checkpoint() {
        let dir = temp_dir("grouped-cp");
        let mut db = ProjectDb::open(&dir.join(".retr/project.db")).unwrap();
        let run_id = db.start_agent_run("builtin_api", Some("m"), None).unwrap();

        let cp1 = db
            .update_style_rules("Стиль: литературный", true, Some(run_id))
            .unwrap();
        let cp2 = db
            .upsert_character(
                &CharacterCard {
                    tag: "s".into(),
                    original_name: "Sayori".into(),
                    translated_name: "Сайори".into(),
                    gender: Some("female".into()),
                    speech_style: None,
                    addressing: Default::default(),
                    notes: None,
                },
                true,
                Some(run_id),
            )
            .unwrap();
        let cp3 = db
            .upsert_glossary_term(
                &GlossaryTermInput {
                    source_term: "Literature Club".into(),
                    target_term: "Литературный клуб".into(),
                    case_sensitive: false,
                    forbidden: vec![],
                    notes: None,
                },
                true,
                Some(run_id),
            )
            .unwrap();

        // Все 3 вызова в рамках одного хода агента сгруппированы в ОДИН чекпоинт!
        assert_eq!(cp1, cp2);
        assert_eq!(cp2, cp3);
        let cps = db.list_checkpoints(10).unwrap();
        assert_eq!(cps.len(), 1);
        assert_eq!(cps[0].items_count, 3);
        assert!(cps[0].label.contains("3 изм."));

        // Откат одного группового чекпоинта откатывает все 3 изменения целиком.
        db.rollback_checkpoint(cp1).unwrap();
        let bible = db.get_bible().unwrap();
        assert!(bible.style_rules_md.is_empty());
        assert!(bible.characters.is_empty());
        assert!(bible.glossary.is_empty());

        std::fs::remove_dir_all(&dir).ok();
    }
}
