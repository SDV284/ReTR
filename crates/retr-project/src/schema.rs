//! Схема `.retr/project.db` (SQLite WAL + FTS5).

use rusqlite::Connection;

use crate::error::Result;

pub const SCHEMA_VERSION: &str = "6";

const SCHEMA_SQL: &str = r#"
CREATE TABLE IF NOT EXISTS project_meta (
    key   TEXT PRIMARY KEY,
    value TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS files (
    id              INTEGER PRIMARY KEY,
    rel_tl_path     TEXT NOT NULL UNIQUE,
    source_rpy_path TEXT,
    disk_sha256     TEXT NOT NULL,
    dirty_export    INTEGER NOT NULL DEFAULT 0,
    updated_at      INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS entries (
    id              INTEGER PRIMARY KEY,
    file_id         INTEGER NOT NULL REFERENCES files(id) ON DELETE CASCADE,
    order_index     INTEGER NOT NULL,
    tl_id           TEXT,
    block_kind      TEXT NOT NULL,
    scene_label     TEXT,
    speaker_tag     TEXT,
    original_text   TEXT NOT NULL,
    current_text    TEXT NOT NULL,
    rev             INTEGER NOT NULL DEFAULT 1,
    context_json    TEXT,
    review_status   TEXT NOT NULL DEFAULT 'untranslated',
    qa_status       TEXT NOT NULL DEFAULT 'ok',
    qa_json         TEXT NOT NULL DEFAULT '[]',
    bookmarked      INTEGER NOT NULL DEFAULT 0,
    missing_on_disk INTEGER NOT NULL DEFAULT 0,
    updated_at      INTEGER NOT NULL,
    UNIQUE(file_id, tl_id, order_index)
);

CREATE INDEX IF NOT EXISTS idx_entries_file_order ON entries(file_id, order_index);
CREATE INDEX IF NOT EXISTS idx_entries_scene ON entries(file_id, scene_label);
CREATE INDEX IF NOT EXISTS idx_entries_tl_id ON entries(file_id, tl_id);
CREATE INDEX IF NOT EXISTS idx_entries_review_qa ON entries(review_status, qa_status);

CREATE VIRTUAL TABLE IF NOT EXISTS entries_fts USING fts5(
    original_text,
    current_text,
    content='entries',
    content_rowid='id',
    tokenize='unicode61'
);

CREATE TRIGGER IF NOT EXISTS entries_ai AFTER INSERT ON entries BEGIN
    INSERT INTO entries_fts(rowid, original_text, current_text)
    VALUES (new.id, new.original_text, new.current_text);
END;

CREATE TRIGGER IF NOT EXISTS entries_ad AFTER DELETE ON entries BEGIN
    INSERT INTO entries_fts(entries_fts, rowid, original_text, current_text)
    VALUES ('delete', old.id, old.original_text, old.current_text);
END;

CREATE TRIGGER IF NOT EXISTS entries_au AFTER UPDATE OF original_text, current_text ON entries BEGIN
    INSERT INTO entries_fts(entries_fts, rowid, original_text, current_text)
    VALUES ('delete', old.id, old.original_text, old.current_text);
    INSERT INTO entries_fts(rowid, original_text, current_text)
    VALUES (new.id, new.original_text, new.current_text);
END;

CREATE TABLE IF NOT EXISTS agent_runs (
    id              INTEGER PRIMARY KEY,
    driver_kind     TEXT NOT NULL,
    model           TEXT,
    summary         TEXT,
    status          TEXT NOT NULL,
    tokens_in       INTEGER DEFAULT 0,
    tokens_out      INTEGER DEFAULT 0,
    started_at      INTEGER NOT NULL,
    finished_at     INTEGER
);

CREATE TABLE IF NOT EXISTS staged_edits (
    id              INTEGER PRIMARY KEY,
    entry_id        INTEGER NOT NULL REFERENCES entries(id) ON DELETE CASCADE,
    run_id          INTEGER REFERENCES agent_runs(id) ON DELETE SET NULL,
    base_rev        INTEGER NOT NULL,
    proposed_text   TEXT NOT NULL,
    reason          TEXT,
    qa_status       TEXT NOT NULL DEFAULT 'ok',
    qa_json         TEXT NOT NULL DEFAULT '[]',
    state           TEXT NOT NULL DEFAULT 'pending',
    created_at      INTEGER NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_staged_entry_pending ON staged_edits(entry_id, state);
CREATE INDEX IF NOT EXISTS idx_staged_run_entry ON staged_edits(run_id, entry_id, state);

CREATE TABLE IF NOT EXISTS batch_jobs (
    id              INTEGER PRIMARY KEY,
    driver_kind     TEXT NOT NULL,
    profile_id      TEXT,
    model           TEXT,
    status          TEXT NOT NULL,
    config_json     TEXT NOT NULL,
    created_at      INTEGER NOT NULL,
    updated_at      INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS batch_chunks (
    id              INTEGER PRIMARY KEY,
    job_id          INTEGER NOT NULL REFERENCES batch_jobs(id) ON DELETE CASCADE,
    file_id         INTEGER NOT NULL REFERENCES files(id) ON DELETE CASCADE,
    scene_label     TEXT,
    entry_ids_json  TEXT NOT NULL,
    status          TEXT NOT NULL DEFAULT 'pending',
    attempts        INTEGER NOT NULL DEFAULT 0,
    last_error      TEXT,
    updated_at      INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS characters (
    tag             TEXT PRIMARY KEY,
    original_name   TEXT NOT NULL,
    translated_name TEXT NOT NULL,
    gender          TEXT,
    speech_style    TEXT,
    addressing_json TEXT NOT NULL DEFAULT '{}',
    notes           TEXT
);

CREATE TABLE IF NOT EXISTS glossary (
    id                 INTEGER PRIMARY KEY,
    source_term        TEXT NOT NULL UNIQUE,
    target_term        TEXT NOT NULL,
    case_sensitive     INTEGER NOT NULL DEFAULT 0,
    forbidden_json     TEXT NOT NULL DEFAULT '[]',
    notes              TEXT
);

CREATE TABLE IF NOT EXISTS checkpoints (
    id              INTEGER PRIMARY KEY,
    kind            TEXT NOT NULL DEFAULT 'entries',
    label           TEXT NOT NULL,
    run_id          INTEGER REFERENCES agent_runs(id) ON DELETE SET NULL,
    created_at      INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS checkpoint_deltas (
    checkpoint_id   INTEGER NOT NULL REFERENCES checkpoints(id) ON DELETE CASCADE,
    entry_id        INTEGER NOT NULL REFERENCES entries(id) ON DELETE CASCADE,
    before_text     TEXT NOT NULL,
    after_text      TEXT NOT NULL,
    before_status   TEXT NOT NULL,
    after_status    TEXT NOT NULL,
    PRIMARY KEY (checkpoint_id, entry_id)
);

CREATE TABLE IF NOT EXISTS bible_revisions (
    id              INTEGER PRIMARY KEY,
    checkpoint_id   INTEGER NOT NULL REFERENCES checkpoints(id) ON DELETE CASCADE,
    section         TEXT NOT NULL,
    item_key        TEXT NOT NULL,
    before_json     TEXT,
    after_json      TEXT,
    created_at      INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS tm_entries (
    normalized_orig TEXT PRIMARY KEY,
    original_text   TEXT NOT NULL,
    translated_text TEXT NOT NULL,
    hits            INTEGER NOT NULL DEFAULT 1,
    updated_at      INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS qa_resolutions (
    id              INTEGER PRIMARY KEY,
    entry_id        INTEGER NOT NULL REFERENCES entries(id) ON DELETE CASCADE,
    qa_code         TEXT NOT NULL,
    action          TEXT NOT NULL,
    entry_rev       INTEGER NOT NULL,
    reason          TEXT NOT NULL,
    created_by      TEXT NOT NULL,
    run_id          INTEGER REFERENCES agent_runs(id) ON DELETE SET NULL,
    created_at      INTEGER NOT NULL,
    UNIQUE(entry_id, qa_code)
);
CREATE INDEX IF NOT EXISTS idx_qa_resolutions_entry ON qa_resolutions(entry_id);

CREATE TABLE IF NOT EXISTS qa_suppression_rules (
    id              INTEGER PRIMARY KEY,
    qa_code         TEXT NOT NULL,
    scope           TEXT NOT NULL,
    scope_value     TEXT,
    pattern_type    TEXT NOT NULL,
    pattern_value   TEXT NOT NULL,
    reason          TEXT NOT NULL,
    enabled         INTEGER NOT NULL DEFAULT 1,
    created_by      TEXT NOT NULL,
    run_id          INTEGER REFERENCES agent_runs(id) ON DELETE SET NULL,
    created_at      INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS chat_sessions (
    id                  INTEGER PRIMARY KEY,
    title               TEXT NOT NULL,
    kind                TEXT NOT NULL DEFAULT 'main',
    parent_session_id   INTEGER REFERENCES chat_sessions(id) ON DELETE CASCADE,
    batch_job_id        INTEGER REFERENCES batch_jobs(id) ON DELETE SET NULL,
    batch_chunk_id      INTEGER REFERENCES batch_chunks(id) ON DELETE SET NULL,
    driver_kind         TEXT,
    profile_id          TEXT,
    model               TEXT,
    external_session_id TEXT,
    status              TEXT NOT NULL DEFAULT 'idle',
    tokens_in           INTEGER NOT NULL DEFAULT 0,
    tokens_out          INTEGER NOT NULL DEFAULT 0,
    context_used        INTEGER NOT NULL DEFAULT 0,
    context_limit       INTEGER NOT NULL DEFAULT 0,
    cache_read_tokens   INTEGER NOT NULL DEFAULT 0,
    compacted_summary   TEXT,
    compacted_until_msg_id INTEGER,
    created_at          INTEGER NOT NULL,
    updated_at          INTEGER NOT NULL,
    finished_at         INTEGER
);
CREATE INDEX IF NOT EXISTS idx_chat_sessions_parent ON chat_sessions(parent_session_id);

CREATE TABLE IF NOT EXISTS chat_messages (
    id               INTEGER PRIMARY KEY,
    session_id       INTEGER NOT NULL REFERENCES chat_sessions(id) ON DELETE CASCADE,
    run_id           INTEGER REFERENCES agent_runs(id) ON DELETE SET NULL,
    role             TEXT NOT NULL,
    content          TEXT NOT NULL DEFAULT '',
    tool_calls_json  TEXT,
    attachments_json TEXT,
    created_at       INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_chat_messages_session ON chat_messages(session_id, id);

-- Сессии внешних CLI. Главная история лежит в `chat_messages`, а сессия CLI служит кэшем:
-- `synced_msg_id` показывает, до какого сообщения чата она дочитала.
CREATE TABLE IF NOT EXISTS chat_cli_sessions (
    session_id          INTEGER NOT NULL REFERENCES chat_sessions(id) ON DELETE CASCADE,
    profile_id          TEXT NOT NULL,
    external_session_id TEXT NOT NULL,
    synced_msg_id       INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (session_id, profile_id)
);
"#;

pub fn configure_and_migrate(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "PRAGMA journal_mode = WAL;
         PRAGMA foreign_keys = ON;
         PRAGMA synchronous = NORMAL;
         PRAGMA busy_timeout = 5000;",
    )?;
    conn.execute_batch(SCHEMA_SQL)?;
    // Миграция v1 -> v2: колонка `session_id` в `agent_runs` (безопасно для существующих БД).
    let has_session_col: bool = {
        let mut stmt = conn.prepare("PRAGMA table_info(agent_runs)")?;
        let cols: Vec<String> = stmt
            .query_map([], |r| r.get::<_, String>(1))?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        cols.iter().any(|c| c == "session_id")
    };
    if !has_session_col {
        conn.execute(
            "ALTER TABLE agent_runs ADD COLUMN session_id INTEGER REFERENCES chat_sessions(id) ON DELETE SET NULL",
            [],
        )?;
    }
    // Миграция v2 -> v3: поля кэша и суммаризации контекста в `chat_sessions`.
    let session_cols: Vec<String> = {
        let mut stmt = conn.prepare("PRAGMA table_info(chat_sessions)")?;
        let rows = stmt
            .query_map([], |r| r.get::<_, String>(1))?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        rows
    };
    if !session_cols.iter().any(|c| c == "cache_read_tokens") {
        conn.execute(
            "ALTER TABLE chat_sessions ADD COLUMN cache_read_tokens INTEGER NOT NULL DEFAULT 0",
            [],
        )?;
    }
    if !session_cols.iter().any(|c| c == "compacted_summary") {
        conn.execute(
            "ALTER TABLE chat_sessions ADD COLUMN compacted_summary TEXT",
            [],
        )?;
    }
    if !session_cols.iter().any(|c| c == "compacted_until_msg_id") {
        conn.execute(
            "ALTER TABLE chat_sessions ADD COLUMN compacted_until_msg_id INTEGER",
            [],
        )?;
    }
    // Миграция v3 -> v4: признак строки, блок которой исчез из `tl/*.rpy`.
    let has_missing_col: bool = {
        let mut stmt = conn.prepare("PRAGMA table_info(entries)")?;
        let cols: Vec<String> = stmt
            .query_map([], |r| r.get::<_, String>(1))?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        cols.iter().any(|c| c == "missing_on_disk")
    };
    if !has_missing_col {
        conn.execute(
            "ALTER TABLE entries ADD COLUMN missing_on_disk INTEGER NOT NULL DEFAULT 0",
            [],
        )?;
    }
    // Миграция v4 -> v5: номер сессии CLI переезжает из `chat_sessions` в `chat_cli_sessions`.
    // Старую колонку очищаем, чтобы удалённая запись не вернулась при следующем открытии.
    conn.execute_batch(
        "INSERT OR IGNORE INTO chat_cli_sessions
             (session_id, profile_id, external_session_id, synced_msg_id)
         SELECT s.id, s.profile_id, s.external_session_id,
                COALESCE((SELECT MAX(m.id) FROM chat_messages m WHERE m.session_id = s.id), 0)
         FROM chat_sessions s
         WHERE s.external_session_id IS NOT NULL AND s.profile_id IS NOT NULL;
         UPDATE chat_sessions SET external_session_id = NULL
         WHERE external_session_id IS NOT NULL;",
    )?;
    // Миграция v5 -> v6: завершённые чаты.
    if !session_cols.iter().any(|c| c == "finished_at") {
        conn.execute(
            "ALTER TABLE chat_sessions ADD COLUMN finished_at INTEGER",
            [],
        )?;
    }
    conn.execute(
        "INSERT INTO project_meta (key, value) VALUES ('schema_version', ?1)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        [SCHEMA_VERSION],
    )?;
    conn.execute(
        "INSERT OR IGNORE INTO project_meta (key, value) VALUES ('bible_write_policy', 'checkpoint')",
        [],
    )?;
    conn.execute(
        "INSERT OR IGNORE INTO project_meta (key, value) VALUES ('style_rules_md', '')",
        [],
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn older_project_gets_finished_chats_without_losing_any() {
        let conn = Connection::open_in_memory().unwrap();
        configure_and_migrate(&conn).unwrap();
        conn.execute_batch(
            "ALTER TABLE chat_sessions DROP COLUMN finished_at;
             INSERT INTO chat_sessions (title, created_at, updated_at) VALUES ('chat', 1, 1);",
        )
        .unwrap();
        configure_and_migrate(&conn).unwrap();
        let open: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM chat_sessions WHERE finished_at IS NULL",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(open, 1);
    }
}
