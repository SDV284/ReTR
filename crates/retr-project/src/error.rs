use thiserror::Error;

use crate::model::RollbackConflictEntry;

fn format_rollback_conflicts(conflicts: &[RollbackConflictEntry]) -> String {
    let preview: Vec<String> = conflicts
        .iter()
        .take(3)
        .map(|c| {
            let mut reasons = Vec::new();
            if c.current_text != c.expected_text {
                reasons.push("текст");
            }
            if c.current_status != c.expected_status {
                reasons.push("статус");
            }
            if reasons.is_empty() {
                reasons.push("состояние");
            }
            let id_hint = c
                .tl_id
                .as_deref()
                .map(|id| format!(" ({id})"))
                .unwrap_or_default();
            format!(
                "{} #{}{} — изменены: {}",
                c.rel_tl_path,
                c.order_index + 1,
                id_hint,
                reasons.join(" и ")
            )
        })
        .collect();
    let suffix = if conflicts.len() > 3 {
        format!(" и ещё {}", conflicts.len() - 3)
    } else {
        String::new()
    };
    format!(
        "откат остановлен: обнаружены более свежие правки в {} строках ({}{}). Ваши изменения сохранены.",
        conflicts.len(),
        preview.join("; "),
        suffix
    )
}

#[derive(Debug, Error)]
pub enum ProjectError {
    #[error("ошибка SQLite: {0}")]
    Sqlite(#[from] rusqlite::Error),

    #[error("ошибка ввода-вывода: {0}")]
    Io(#[from] std::io::Error),

    #[error("ошибка JSON: {0}")]
    Json(#[from] serde_json::Error),

    #[error("ошибка rpy-core: {0}")]
    Core(#[from] rpy_core::Error),

    #[error("объект не найден: {0}")]
    NotFound(String),

    #[error("Библия перевода защищена от изменений агентом (bible_write_policy = read_only)")]
    BibleReadOnly,

    #[error("файл `{rel_tl_path}` был изменён вне ReTR (ожидался sha256 {expected_sha256}, на диске {actual_sha256})")]
    ExternalFileModified {
        rel_tl_path: String,
        expected_sha256: String,
        actual_sha256: String,
    },

    #[error("файл `{rel_tl_path}` не в кодировке UTF-8 — ReTR его не меняет. Пересохраните файл в UTF-8 и повторите импорт")]
    InvalidEncoding { rel_tl_path: String },

    #[error("{}", format_rollback_conflicts(.conflicts))]
    RollbackConflict {
        checkpoint_id: i64,
        conflicts: Vec<RollbackConflictEntry>,
    },

    #[error("некорректный аргумент: {0}")]
    InvalidArgument(String),

    #[error("конфликт данных: {0}")]
    Conflict(String),
}

pub type Result<T> = std::result::Result<T, ProjectError>;
