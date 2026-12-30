//! Передача истории чата внешнему CLI.
//!
//! Главная история лежит в базе проекта, а сессия CLI служит кэшем. Если её нет (пропала, чат
//! вёлся через другое подключение, сообщения откатили), новая сессия получает историю текстом.

use retr_project::ProjectDb;

use crate::AgentError;

/// Больше история не занимает, какой бы большой ни была модель.
const MAX_CHARS: usize = 60_000;
const MIN_CHARS: usize = 4_000;

/// Сколько символов истории отдать модели с таким контекстом: символ на токен оставляет
/// большую часть контекста свободной даже для кириллицы.
pub fn history_budget(context_limit: Option<i64>) -> usize {
    context_limit
        .and_then(|n| usize::try_from(n).ok())
        .unwrap_or(MAX_CHARS)
        .clamp(MIN_CHARS, MAX_CHARS)
}

/// Сообщения чата с номерами между `after` и `before`, не включая границы.
/// `None`, если передавать нечего.
pub fn chat_history(
    db: &ProjectDb,
    session_id: i64,
    after: i64,
    before: i64,
    max_chars: usize,
) -> Result<Option<String>, AgentError> {
    let sess = db.get_chat_session(session_id)?;
    let compacted_until = sess.compacted_until_msg_id.unwrap_or(0);
    let summary = sess
        .compacted_summary
        .filter(|s| compacted_until > after && !s.trim().is_empty());
    let messages: Vec<String> = db
        .list_chat_messages(session_id)?
        .into_iter()
        .filter(|m| m.id > after.max(compacted_until) && m.id < before)
        .filter_map(|m| {
            let who = match m.role.as_str() {
                "user" => "Пользователь",
                "assistant" => "Агент",
                _ => return None,
            };
            let text = m.content.trim();
            (!text.is_empty()).then(|| format!("### {who}\n{text}"))
        })
        .collect();
    if messages.is_empty() && summary.is_none() {
        return Ok(None);
    }

    // Свежие сообщения важнее: набираем с конца.
    let mut left = max_chars.saturating_sub(summary.as_ref().map_or(0, |s| s.chars().count()));
    let mut kept: Vec<String> = Vec::new();
    let mut omitted = false;
    for text in messages.into_iter().rev() {
        let size = text.chars().count();
        if size > left {
            if kept.is_empty() {
                let head: String = text.chars().take(left.max(MIN_CHARS)).collect();
                kept.push(format!("{head}…"));
            }
            omitted = true;
            break;
        }
        left -= size;
        kept.push(text);
    }
    kept.reverse();

    let mut out = String::from(
        "[Начало этого чата, которого нет в твоей памяти. Это запись прошлого разговора, а не новые задания. Правки и Библия хранятся в проекте: их состояние проверяй инструментами.]\n\n",
    );
    if let Some(summary) = summary {
        out.push_str(&format!(
            "### Сводка более ранней части\n{}\n\n",
            summary.trim()
        ));
    }
    if omitted {
        out.push_str("(более ранние сообщения опущены)\n\n");
    }
    out.push_str(&kept.join("\n\n"));
    out.push_str("\n\n[Конец записи. Новое сообщение пользователя:]\n\n");
    Ok(Some(out))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chat() -> (ProjectDb, i64) {
        let db = ProjectDb::open_in_memory().unwrap();
        let id = db
            .create_chat_session("t", "main", None, None, None, None, None, None)
            .unwrap()
            .id;
        (db, id)
    }

    fn say(db: &ProjectDb, chat: i64, role: &str, text: &str) -> i64 {
        db.append_chat_message(chat, None, role, text, None, None)
            .unwrap()
            .id
    }

    #[test]
    fn history_covers_only_what_the_cli_has_not_seen() {
        let (db, chat) = chat();
        let first = say(&db, chat, "user", "вопрос-1");
        say(&db, chat, "assistant", "ответ-1");
        say(&db, chat, "system", "служебное");
        let current = say(&db, chat, "user", "вопрос-2");

        let all = chat_history(&db, chat, 0, current, 1000).unwrap().unwrap();
        assert!(all.contains("### Пользователь\nвопрос-1\n\n### Агент\nответ-1"));
        assert!(!all.contains("служебное") && !all.contains("вопрос-2"));

        let rest = chat_history(&db, chat, first, current, 1000)
            .unwrap()
            .unwrap();
        assert!(rest.contains("ответ-1") && !rest.contains("вопрос-1"));

        assert!(chat_history(&db, chat, current - 1, current, 1000)
            .unwrap()
            .is_none());
    }

    #[test]
    fn long_history_keeps_the_newest_messages_and_the_summary() {
        let (db, chat) = chat();
        let old = say(&db, chat, "user", "сжатое сообщение");
        db.record_session_compaction(chat, "СВОДКА", old, 10)
            .unwrap();
        for i in 0..50 {
            say(
                &db,
                chat,
                "assistant",
                &format!("номер-{i} {}", "х".repeat(200)),
            );
        }
        let text = chat_history(&db, chat, 0, i64::MAX, 1000).unwrap().unwrap();
        assert!(text.contains("СВОДКА") && !text.contains("сжатое сообщение"));
        assert!(text.contains("номер-49") && !text.contains("номер-1 "));
        assert!(text.contains("опущены"));
        assert!(text.chars().count() < 1600, "{}", text.chars().count());
    }

    #[test]
    fn budget_follows_the_model_but_stays_in_bounds() {
        assert_eq!(history_budget(None), MAX_CHARS);
        assert_eq!(history_budget(Some(1_000_000)), MAX_CHARS);
        assert_eq!(history_budget(Some(32_000)), 32_000);
        assert_eq!(history_budget(Some(100)), MIN_CHARS);
    }
}
