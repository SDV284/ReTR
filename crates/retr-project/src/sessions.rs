//! Персистентные мульти-сессии чата (`chat_sessions`), полные транскрипты субагентов
//! (`chat_messages`) и очередь `batch_jobs` / `batch_chunks`.

use rusqlite::{params, OptionalExtension};

use crate::error::{ProjectError, Result};
use crate::model::{
    BatchChunkRow, BatchJobSummary, ChatMessageRow, ChatSessionRow, CliSessionRow,
    MessageRewindPreview, MessageRewindResult,
};
use crate::{now_ts, ProjectDb};

fn map_session(r: &rusqlite::Row<'_>) -> rusqlite::Result<ChatSessionRow> {
    Ok(ChatSessionRow {
        id: r.get(0)?,
        title: r.get(1)?,
        kind: r.get(2)?,
        parent_session_id: r.get(3)?,
        batch_job_id: r.get(4)?,
        batch_chunk_id: r.get(5)?,
        driver_kind: r.get(6)?,
        profile_id: r.get(7)?,
        model: r.get(8)?,
        status: r.get(9)?,
        tokens_in: r.get(10)?,
        tokens_out: r.get(11)?,
        context_used: r.get(12)?,
        context_limit: r.get(13)?,
        cache_read_tokens: r.get(14)?,
        compacted_summary: r.get(15)?,
        compacted_until_msg_id: r.get(16)?,
        created_at: r.get(17)?,
        updated_at: r.get(18)?,
        finished_at: r.get(19)?,
    })
}

impl ProjectDb {
    /// Создаёт новую сессию чата (`main`, `subagent` или `batch_worker`).
    #[allow(clippy::too_many_arguments)]
    pub fn create_chat_session(
        &self,
        title: &str,
        kind: &str,
        parent_session_id: Option<i64>,
        batch_job_id: Option<i64>,
        batch_chunk_id: Option<i64>,
        driver_kind: Option<&str>,
        profile_id: Option<&str>,
        model: Option<&str>,
    ) -> Result<ChatSessionRow> {
        let now = now_ts();
        let clean_title = if title.trim().is_empty() {
            "Новая сессия"
        } else {
            title.trim()
        };
        self.conn.execute(
            "INSERT INTO chat_sessions (
                title, kind, parent_session_id, batch_job_id, batch_chunk_id,
                driver_kind, profile_id, model, status, created_at, updated_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, 'idle', ?9, ?9)",
            params![
                clean_title,
                kind,
                parent_session_id,
                batch_job_id,
                batch_chunk_id,
                driver_kind,
                profile_id,
                model,
                now
            ],
        )?;
        let id = self.conn.last_insert_rowid();
        self.get_chat_session(id)
    }

    pub fn get_chat_session(&self, session_id: i64) -> Result<ChatSessionRow> {
        self.conn
            .query_row(
                "SELECT id, title, kind, parent_session_id, batch_job_id, batch_chunk_id,
                        driver_kind, profile_id, model, status,
                        tokens_in, tokens_out, context_used, context_limit,
                        cache_read_tokens, compacted_summary, compacted_until_msg_id,
                        created_at, updated_at, finished_at
                 FROM chat_sessions WHERE id = ?1",
                [session_id],
                map_session,
            )
            .optional()?
            .ok_or_else(|| ProjectError::NotFound(format!("chat_session #{session_id}")))
    }

    /// Список всех сессий проекта (основные + дочерние субагенты/воркеры).
    pub fn list_chat_sessions(&self) -> Result<Vec<ChatSessionRow>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, title, kind, parent_session_id, batch_job_id, batch_chunk_id,
                    driver_kind, profile_id, model, status,
                    tokens_in, tokens_out, context_used, context_limit,
                    cache_read_tokens, compacted_summary, compacted_until_msg_id,
                    created_at, updated_at, finished_at
             FROM chat_sessions
             ORDER BY updated_at DESC, id DESC",
        )?;
        let rows = stmt
            .query_map([], map_session)?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    pub fn rename_chat_session(&self, session_id: i64, title: &str) -> Result<ChatSessionRow> {
        let trimmed = title.trim();
        if trimmed.is_empty() {
            return Err(ProjectError::InvalidArgument(
                "название сессии не может быть пустым".to_string(),
            ));
        }
        let now = now_ts();
        let n = self.conn.execute(
            "UPDATE chat_sessions SET title = ?1, updated_at = ?2 WHERE id = ?3",
            params![trimmed, now, session_id],
        )?;
        if n == 0 {
            return Err(ProjectError::NotFound(format!(
                "chat_session #{session_id}"
            )));
        }
        self.get_chat_session(session_id)
    }

    /// Завершает чат или возобновляет его. Время последнего сообщения не меняется.
    pub fn set_chat_session_finished(
        &self,
        session_id: i64,
        finished: bool,
    ) -> Result<ChatSessionRow> {
        let at = finished.then(now_ts);
        self.conn.execute(
            "UPDATE chat_sessions SET finished_at = ?1 WHERE id = ?2",
            params![at, session_id],
        )?;
        self.get_chat_session(session_id)
    }

    pub fn delete_chat_session(&self, session_id: i64) -> Result<bool> {
        let n = self
            .conn
            .execute("DELETE FROM chat_sessions WHERE id = ?1", [session_id])?;
        Ok(n > 0)
    }

    /// Обновляет метаданные драйвера, которым ведётся чат.
    pub fn set_chat_session_driver_meta(
        &self,
        session_id: i64,
        driver_kind: &str,
        profile_id: Option<&str>,
        model: Option<&str>,
    ) -> Result<()> {
        let now = now_ts();
        self.conn.execute(
            "UPDATE chat_sessions
             SET driver_kind = ?1,
                 profile_id = COALESCE(?2, profile_id),
                 model = COALESCE(?3, model),
                 updated_at = ?4
             WHERE id = ?5",
            params![driver_kind, profile_id, model, now, session_id],
        )?;
        Ok(())
    }

    /// Сессия CLI, в которой этот чат вёлся через подключение `profile_id`.
    pub fn get_cli_session(
        &self,
        session_id: i64,
        profile_id: &str,
    ) -> Result<Option<CliSessionRow>> {
        Ok(self
            .list_cli_sessions(session_id)?
            .into_iter()
            .find(|s| s.profile_id == profile_id))
    }

    /// Сессии всех CLI, через которые вёлся этот чат.
    pub fn list_cli_sessions(&self, session_id: i64) -> Result<Vec<CliSessionRow>> {
        let mut stmt = self.conn.prepare(
            "SELECT session_id, profile_id, external_session_id, synced_msg_id
             FROM chat_cli_sessions WHERE session_id = ?1 ORDER BY profile_id",
        )?;
        let rows = stmt
            .query_map([session_id], |r| {
                Ok(CliSessionRow {
                    session_id: r.get(0)?,
                    profile_id: r.get(1)?,
                    external_session_id: r.get(2)?,
                    synced_msg_id: r.get(3)?,
                })
            })?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    pub fn set_cli_session(&self, row: &CliSessionRow) -> Result<()> {
        self.conn.execute(
            "INSERT INTO chat_cli_sessions
                 (session_id, profile_id, external_session_id, synced_msg_id)
             VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(session_id, profile_id) DO UPDATE SET
                 external_session_id = excluded.external_session_id,
                 synced_msg_id = excluded.synced_msg_id",
            params![
                row.session_id,
                row.profile_id,
                row.external_session_id,
                row.synced_msg_id
            ],
        )?;
        Ok(())
    }

    pub fn delete_cli_session(&self, session_id: i64, profile_id: &str) -> Result<()> {
        self.conn.execute(
            "DELETE FROM chat_cli_sessions WHERE session_id = ?1 AND profile_id = ?2",
            params![session_id, profile_id],
        )?;
        Ok(())
    }

    /// Чат вместе с субагентами и воркерами, которые удалятся с ним.
    pub fn chat_session_tree(&self, session_id: i64) -> Result<Vec<i64>> {
        let mut stmt = self.conn.prepare(
            "WITH RECURSIVE tree(id) AS (
                 SELECT id FROM chat_sessions WHERE id = ?1
                 UNION
                 SELECT s.id FROM chat_sessions s JOIN tree t ON s.parent_session_id = t.id
             )
             SELECT id FROM tree",
        )?;
        let ids = stmt
            .query_map([session_id], |r| r.get(0))?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        Ok(ids)
    }

    /// Обновляет статус и счётчики токенов/контекста сессии.
    pub fn update_chat_session_telemetry(
        &self,
        session_id: i64,
        status: &str,
        add_tokens_in: i64,
        add_tokens_out: i64,
        context_used: Option<i64>,
        context_limit: Option<i64>,
    ) -> Result<()> {
        let now = now_ts();
        self.conn.execute(
            "UPDATE chat_sessions
             SET status = ?1,
                 tokens_in = tokens_in + ?2,
                 tokens_out = tokens_out + ?3,
                 context_used = COALESCE(?4, context_used),
                 context_limit = COALESCE(?5, context_limit),
                 updated_at = ?6
             WHERE id = ?7",
            params![
                status,
                add_tokens_in,
                add_tokens_out,
                context_used,
                context_limit,
                now,
                session_id
            ],
        )?;
        Ok(())
    }

    /// Прибавляет счётчик cache-read токенов (KV-кэш провайдера) для телеметрии сессии.
    pub fn add_session_cache_read_tokens(&self, session_id: i64, cache_read: i64) -> Result<()> {
        if cache_read <= 0 {
            return Ok(());
        }
        self.conn.execute(
            "UPDATE chat_sessions SET cache_read_tokens = cache_read_tokens + ?1 WHERE id = ?2",
            params![cache_read, session_id],
        )?;
        Ok(())
    }

    /// Фиксирует суммаризацию контекста сессии (`/compact` или авто-компакция):
    /// сохраняет `compacted_summary` + `compacted_until_msg_id`, не удаляя видимую историю в UI,
    /// и добавляет визуальный маркер `role = 'compaction'`.
    pub fn record_session_compaction(
        &self,
        session_id: i64,
        summary: &str,
        until_msg_id: i64,
        estimated_summary_tokens: i64,
    ) -> Result<ChatSessionRow> {
        let now = now_ts();
        self.conn.execute(
            "UPDATE chat_sessions
             SET compacted_summary = ?1,
                 compacted_until_msg_id = ?2,
                 context_used = ?3,
                 updated_at = ?4
             WHERE id = ?5",
            params![
                summary,
                until_msg_id,
                estimated_summary_tokens,
                now,
                session_id
            ],
        )?;
        self.append_chat_message(session_id, None, "compaction", summary, None, None)?;
        self.get_chat_session(session_id)
    }

    /// Сбрасывает сохранённую суммаризацию, если откат/удаление затронуло сообщения раньше границы сжатия.
    fn maybe_clear_compaction_after_rewind(
        &self,
        session_id: i64,
        rewind_msg_id: i64,
    ) -> Result<()> {
        self.conn.execute(
            "UPDATE chat_sessions
             SET compacted_summary = NULL, compacted_until_msg_id = NULL
             WHERE id = ?1 AND compacted_until_msg_id IS NOT NULL AND compacted_until_msg_id >= ?2",
            params![session_id, rewind_msg_id],
        )?;
        Ok(())
    }

    /// Добавляет сообщение в историю сессии (`chat_messages`) и обновляет `chat_sessions.updated_at`.
    pub fn append_chat_message(
        &self,
        session_id: i64,
        run_id: Option<i64>,
        role: &str,
        content: &str,
        tool_calls_json: Option<&str>,
        attachments_json: Option<&str>,
    ) -> Result<ChatMessageRow> {
        let now = now_ts();
        self.conn.execute(
            "INSERT INTO chat_messages (
                session_id, run_id, role, content, tool_calls_json, attachments_json, created_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![
                session_id,
                run_id,
                role,
                content,
                tool_calls_json,
                attachments_json,
                now
            ],
        )?;
        let id = self.conn.last_insert_rowid();
        self.conn.execute(
            "UPDATE chat_sessions SET updated_at = ?1 WHERE id = ?2",
            params![now, session_id],
        )?;
        Ok(ChatMessageRow {
            id,
            session_id,
            run_id,
            role: role.to_string(),
            content: content.to_string(),
            tool_calls_json: tool_calls_json.map(ToString::to_string),
            attachments_json: attachments_json.map(ToString::to_string),
            created_at: now,
        })
    }

    /// Возвращает все сообщения указанной сессии (или чата субагента) по порядку.
    pub fn list_chat_messages(&self, session_id: i64) -> Result<Vec<ChatMessageRow>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, session_id, run_id, role, content, tool_calls_json, attachments_json, created_at
             FROM chat_messages
             WHERE session_id = ?1
             ORDER BY id ASC",
        )?;
        let rows = stmt
            .query_map([session_id], |r| {
                Ok(ChatMessageRow {
                    id: r.get(0)?,
                    session_id: r.get(1)?,
                    run_id: r.get(2)?,
                    role: r.get(3)?,
                    content: r.get(4)?,
                    tool_calls_json: r.get(5)?,
                    attachments_json: r.get(6)?,
                    created_at: r.get(7)?,
                })
            })?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    pub fn get_chat_message(&self, message_id: i64) -> Result<ChatMessageRow> {
        self.conn
            .query_row(
                "SELECT id, session_id, run_id, role, content, tool_calls_json, attachments_json, created_at
                 FROM chat_messages
                 WHERE id = ?1",
                [message_id],
                |r| {
                    Ok(ChatMessageRow {
                        id: r.get(0)?,
                        session_id: r.get(1)?,
                        run_id: r.get(2)?,
                        role: r.get(3)?,
                        content: r.get(4)?,
                        tool_calls_json: r.get(5)?,
                        attachments_json: r.get(6)?,
                        created_at: r.get(7)?,
                    })
                },
            )
            .optional()?
            .ok_or_else(|| ProjectError::NotFound(format!("chat_message #{message_id}")))
    }

    /// Обновляет `run_id` существующего сообщения пользователя при повторе / переотправке.
    pub fn update_chat_message_run_id(&self, message_id: i64, run_id: i64) -> Result<()> {
        self.conn.execute(
            "UPDATE chat_messages SET run_id = ?1 WHERE id = ?2",
            params![run_id, message_id],
        )?;
        Ok(())
    }

    /// Собирает уникальные `run_id` из всех сообщений сессии, начиная с `message_id` (включительно).
    fn affected_run_ids_from(&self, session_id: i64, message_id: i64) -> Result<Vec<i64>> {
        let mut stmt = self.conn.prepare(
            "SELECT DISTINCT run_id
             FROM chat_messages
             WHERE session_id = ?1 AND id >= ?2 AND run_id IS NOT NULL
             ORDER BY run_id ASC",
        )?;
        let ids = stmt
            .query_map(params![session_id, message_id], |r| r.get::<_, i64>(0))?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        Ok(ids)
    }

    fn count_pending_staged_for_runs(&self, run_ids: &[i64]) -> Result<usize> {
        let mut total = 0usize;
        for &rid in run_ids {
            let n: i64 = self.conn.query_row(
                "SELECT COUNT(*) FROM staged_edits WHERE state = 'pending' AND run_id = ?1",
                [rid],
                |r| r.get(0),
            )?;
            total += n as usize;
        }
        Ok(total)
    }

    /// Предпросмотр последствий редактирования (`include_self = false`) или удаления (`include_self = true`)
    /// сообщения пользователя: сколько будущих сообщений будет стёрто и сколько непринятых `staged_edits`
    /// было создано после (и в результате) этого сообщения.
    pub fn preview_message_rewind(
        &self,
        session_id: i64,
        message_id: i64,
        include_self: bool,
    ) -> Result<MessageRewindPreview> {
        let msg = self.get_chat_message(message_id)?;
        if msg.session_id != session_id {
            return Err(ProjectError::InvalidArgument(format!(
                "сообщение #{message_id} не принадлежит сессии #{session_id}"
            )));
        }
        let cmp = if include_self { ">=" } else { ">" };
        let deleted_messages_count: i64 = self.conn.query_row(
            &format!("SELECT COUNT(*) FROM chat_messages WHERE session_id = ?1 AND id {cmp} ?2"),
            params![session_id, message_id],
            |r| r.get(0),
        )?;
        let affected_run_ids = self.affected_run_ids_from(session_id, message_id)?;
        let pending_staged_count = self.count_pending_staged_for_runs(&affected_run_ids)?;
        Ok(MessageRewindPreview {
            deleted_messages_count: deleted_messages_count as usize,
            pending_staged_count,
            affected_run_ids,
        })
    }

    /// Удаляет сообщение пользователя и весь последующий чат в сессии (`id >= message_id`).
    /// При `discard_staged = true` переводит непринятые `staged_edits` затронутых запусков в `rejected`.
    pub fn delete_chat_message_from(
        &mut self,
        session_id: i64,
        message_id: i64,
        discard_staged: bool,
    ) -> Result<MessageRewindResult> {
        let msg = self.get_chat_message(message_id)?;
        if msg.session_id != session_id {
            return Err(ProjectError::InvalidArgument(format!(
                "сообщение #{message_id} не принадлежит сессии #{session_id}"
            )));
        }
        let affected_run_ids = self.affected_run_ids_from(session_id, message_id)?;
        let now = now_ts();
        let tx = self.conn.transaction()?;
        let deleted_messages = tx.execute(
            "DELETE FROM chat_messages WHERE session_id = ?1 AND id >= ?2",
            params![session_id, message_id],
        )?;
        let mut discarded_staged = 0usize;
        if discard_staged {
            for rid in &affected_run_ids {
                discarded_staged += tx.execute(
                    "UPDATE staged_edits SET state = 'rejected'
                     WHERE state = 'pending' AND run_id = ?1",
                    [rid],
                )?;
            }
        }
        // CLI помнит и удалённые сообщения: следующий ход начнёт новую сессию с историей из чата.
        tx.execute(
            "DELETE FROM chat_cli_sessions WHERE session_id = ?1",
            [session_id],
        )?;
        tx.execute(
            "UPDATE chat_sessions SET status = 'idle', updated_at = ?1 WHERE id = ?2",
            params![now, session_id],
        )?;
        tx.commit()?;
        let _ = self.maybe_clear_compaction_after_rewind(session_id, message_id);

        let messages = self.list_chat_messages(session_id)?;
        let overview = self.overview()?;
        Ok(MessageRewindResult {
            deleted_messages,
            discarded_staged,
            messages,
            overview,
        })
    }

    /// Редактирует текст сообщения пользователя, стирает весь последующий чат (`id > message_id`)
    /// и при `discard_staged = true` отменяет непринятые `staged_edits`, созданные после этого сообщения.
    pub fn edit_chat_message_and_rewind(
        &mut self,
        session_id: i64,
        message_id: i64,
        new_content: &str,
        discard_staged: bool,
    ) -> Result<MessageRewindResult> {
        let trimmed = new_content.trim();
        if trimmed.is_empty() {
            return Err(ProjectError::InvalidArgument(
                "текст сообщения не может быть пустым".to_string(),
            ));
        }
        let msg = self.get_chat_message(message_id)?;
        if msg.session_id != session_id {
            return Err(ProjectError::InvalidArgument(format!(
                "сообщение #{message_id} не принадлежит сессии #{session_id}"
            )));
        }
        if msg.role != "user" {
            return Err(ProjectError::InvalidArgument(
                "редактировать можно только сообщения пользователя".to_string(),
            ));
        }
        let affected_run_ids = self.affected_run_ids_from(session_id, message_id)?;
        let now = now_ts();
        let tx = self.conn.transaction()?;
        tx.execute(
            "UPDATE chat_messages SET content = ?1 WHERE id = ?2",
            params![trimmed, message_id],
        )?;
        let deleted_messages = tx.execute(
            "DELETE FROM chat_messages WHERE session_id = ?1 AND id > ?2",
            params![session_id, message_id],
        )?;
        let mut discarded_staged = 0usize;
        if discard_staged {
            for rid in &affected_run_ids {
                discarded_staged += tx.execute(
                    "UPDATE staged_edits SET state = 'rejected'
                     WHERE state = 'pending' AND run_id = ?1",
                    [rid],
                )?;
            }
        }
        // CLI помнит и удалённые сообщения: следующий ход начнёт новую сессию с историей из чата.
        tx.execute(
            "DELETE FROM chat_cli_sessions WHERE session_id = ?1",
            [session_id],
        )?;
        tx.execute(
            "UPDATE chat_sessions SET status = 'idle', updated_at = ?1 WHERE id = ?2",
            params![now, session_id],
        )?;
        tx.commit()?;
        let _ = self.maybe_clear_compaction_after_rewind(session_id, message_id);

        let messages = self.list_chat_messages(session_id)?;
        let overview = self.overview()?;
        Ok(MessageRewindResult {
            deleted_messages,
            discarded_staged,
            messages,
            overview,
        })
    }

    // ── Batch Jobs & Chunks ─────────────────────────────

    /// Создаёт задачу массового перевода `batch_jobs` вместе с упорядоченными `batch_chunks`.
    pub fn create_batch_job(
        &mut self,
        driver_kind: &str,
        profile_id: Option<&str>,
        model: Option<&str>,
        config_json: &str,
        chunks: &[(i64, Option<String>, Vec<i64>)],
    ) -> Result<BatchJobSummary> {
        let now = now_ts();
        let tx = self.conn.transaction()?;
        tx.execute(
            "INSERT INTO batch_jobs (driver_kind, profile_id, model, status, config_json, created_at, updated_at)
             VALUES (?1, ?2, ?3, 'running', ?4, ?5, ?5)",
            params![driver_kind, profile_id, model, config_json, now],
        )?;
        let job_id = tx.last_insert_rowid();
        for (file_id, scene_label, entry_ids) in chunks {
            let ids_json = serde_json::to_string(entry_ids)?;
            tx.execute(
                "INSERT INTO batch_chunks (job_id, file_id, scene_label, entry_ids_json, status, attempts, updated_at)
                 VALUES (?1, ?2, ?3, ?4, 'pending', 0, ?5)",
                params![job_id, file_id, scene_label, ids_json, now],
            )?;
        }
        tx.commit()?;
        self.get_batch_job(job_id)
    }

    pub fn get_batch_job(&self, job_id: i64) -> Result<BatchJobSummary> {
        self.conn
            .query_row(
                "SELECT j.id, j.driver_kind, j.profile_id, j.model, j.status, j.config_json,
                        j.created_at, j.updated_at,
                        (SELECT COUNT(*) FROM batch_chunks c WHERE c.job_id = j.id),
                        (SELECT COUNT(*) FROM batch_chunks c WHERE c.job_id = j.id AND c.status = 'done'),
                        (SELECT COUNT(*) FROM batch_chunks c WHERE c.job_id = j.id AND c.status IN ('running', 'qa_retry')),
                        (SELECT COUNT(*) FROM batch_chunks c WHERE c.job_id = j.id AND c.status = 'failed')
                 FROM batch_jobs j WHERE j.id = ?1",
                [job_id],
                |r| {
                    Ok(BatchJobSummary {
                        id: r.get(0)?,
                        driver_kind: r.get(1)?,
                        profile_id: r.get(2)?,
                        model: r.get(3)?,
                        status: r.get(4)?,
                        config_json: r.get(5)?,
                        created_at: r.get(6)?,
                        updated_at: r.get(7)?,
                        total_chunks: r.get::<_, i64>(8)? as usize,
                        done_chunks: r.get::<_, i64>(9)? as usize,
                        running_chunks: r.get::<_, i64>(10)? as usize,
                        failed_chunks: r.get::<_, i64>(11)? as usize,
                    })
                },
            )
            .optional()?
            .ok_or_else(|| ProjectError::NotFound(format!("batch_job #{job_id}")))
    }

    pub fn list_batch_jobs(&self, limit: usize) -> Result<Vec<BatchJobSummary>> {
        let mut stmt = self.conn.prepare(
            "SELECT j.id, j.driver_kind, j.profile_id, j.model, j.status, j.config_json,
                    j.created_at, j.updated_at,
                    (SELECT COUNT(*) FROM batch_chunks c WHERE c.job_id = j.id),
                    (SELECT COUNT(*) FROM batch_chunks c WHERE c.job_id = j.id AND c.status = 'done'),
                    (SELECT COUNT(*) FROM batch_chunks c WHERE c.job_id = j.id AND c.status IN ('running', 'qa_retry')),
                    (SELECT COUNT(*) FROM batch_chunks c WHERE c.job_id = j.id AND c.status = 'failed')
             FROM batch_jobs j
             ORDER BY j.id DESC
             LIMIT ?1",
        )?;
        let rows = stmt
            .query_map([limit as i64], |r| {
                Ok(BatchJobSummary {
                    id: r.get(0)?,
                    driver_kind: r.get(1)?,
                    profile_id: r.get(2)?,
                    model: r.get(3)?,
                    status: r.get(4)?,
                    config_json: r.get(5)?,
                    created_at: r.get(6)?,
                    updated_at: r.get(7)?,
                    total_chunks: r.get::<_, i64>(8)? as usize,
                    done_chunks: r.get::<_, i64>(9)? as usize,
                    running_chunks: r.get::<_, i64>(10)? as usize,
                    failed_chunks: r.get::<_, i64>(11)? as usize,
                })
            })?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    /// Includes previous attempts and the independent turns of autonomous workers.
    pub fn batch_run_ids(&self, job_id: i64) -> Result<std::collections::BTreeSet<i64>> {
        let mut stmt = self.conn.prepare(
            "SELECT DISTINCT m.run_id FROM chat_messages m
             JOIN chat_sessions s ON s.id = m.session_id
             WHERE s.batch_job_id = ?1 AND m.run_id IS NOT NULL",
        )?;
        let ids = stmt
            .query_map([job_id], |row| row.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        Ok(ids)
    }

    pub fn list_batch_chunks(&self, job_id: i64) -> Result<Vec<BatchChunkRow>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, job_id, file_id, scene_label, entry_ids_json, status, attempts, last_error, updated_at
             FROM batch_chunks WHERE job_id = ?1 ORDER BY id ASC",
        )?;
        let rows = stmt
            .query_map([job_id], |r| {
                let ids_json: String = r.get(4)?;
                let entry_ids: Vec<i64> = serde_json::from_str(&ids_json).unwrap_or_default();
                Ok(BatchChunkRow {
                    id: r.get(0)?,
                    job_id: r.get(1)?,
                    file_id: r.get(2)?,
                    scene_label: r.get(3)?,
                    entry_ids,
                    status: r.get(5)?,
                    attempts: r.get(6)?,
                    last_error: r.get(7)?,
                    updated_at: r.get(8)?,
                })
            })?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    pub fn update_batch_job_status(&self, job_id: i64, status: &str) -> Result<()> {
        let now = now_ts();
        self.conn.execute(
            "UPDATE batch_jobs SET status = ?1, updated_at = ?2 WHERE id = ?3",
            params![status, now, job_id],
        )?;
        Ok(())
    }

    pub fn update_batch_chunk(
        &self,
        chunk_id: i64,
        status: &str,
        attempts: i64,
        last_error: Option<&str>,
    ) -> Result<()> {
        let now = now_ts();
        self.conn.execute(
            "UPDATE batch_chunks
             SET status = ?1, attempts = ?2, last_error = ?3, updated_at = ?4
             WHERE id = ?5",
            params![status, attempts, last_error, now, chunk_id],
        )?;
        Ok(())
    }

    /// Переводит зависшие после аварийного завершения/перезапуска задачи `batch_jobs`
    /// со статусом `running` (для которых нет живого воркера в `active_job_ids`)
    /// в статус `paused`, а их незавершённые чанки (`running`/`qa_retry`) — обратно в `pending`,
    /// чтобы пользователь мог возобновить батч без потери уже сохранённых строк.
    pub fn recover_interrupted_batches(
        &self,
        active_job_ids: &std::collections::HashSet<i64>,
    ) -> Result<usize> {
        let mut stmt = self
            .conn
            .prepare("SELECT id FROM batch_jobs WHERE status = 'running'")?;
        let running_ids: Vec<i64> = stmt
            .query_map([], |r| r.get(0))?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        let now = now_ts();
        let mut recovered = 0usize;
        for job_id in running_ids {
            if active_job_ids.contains(&job_id) {
                continue;
            }
            self.conn.execute(
                "UPDATE batch_jobs SET status = 'paused', updated_at = ?1 WHERE id = ?2",
                params![now, job_id],
            )?;
            self.conn.execute(
                "UPDATE batch_chunks
                 SET status = 'pending', updated_at = ?1
                 WHERE job_id = ?2 AND status IN ('running', 'qa_retry')",
                params![now, job_id],
            )?;
            self.conn.execute(
                "UPDATE chat_sessions
                 SET status = 'cancelled', updated_at = ?1
                 WHERE batch_job_id = ?2 AND kind = 'batch_worker' AND status = 'running'",
                params![now, job_id],
            )?;
            recovered += 1;
        }
        Ok(recovered)
    }
}
