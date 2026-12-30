//! Сообщения, которые пользователь отправил, пока агент работает.
//!
//! Они ждут в очереди хода до конца текущего шага, поэтому до этого момента их можно убрать.
//! Прочитанное сообщение делит ответ агента на две записи: что сделано до него и что после.

use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};

use retr_mcp::RunCell;
use retr_project::ProjectDb;
use serde::Serialize;
use serde_json::{json, Value};
use tokio::sync::mpsc;

use crate::harness::{HarnessKind, HarnessProfile};
use crate::prompts::attached_lines;
use crate::{AgentError, AgentEvent, EntryAttachment};

/// Когда агент увидит сообщение.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Delivery {
    /// Между шагами, ход продолжается.
    Step,
    /// Программа так не умеет: сообщение начнёт следующий ход.
    Turn,
}

impl Delivery {
    pub fn for_harness(profile: &HarnessProfile) -> Self {
        match profile.resolved_kind() {
            HarnessKind::ClaudeCode
            | HarnessKind::Pi
            | HarnessKind::Opencode
            | HarnessKind::Antigravity => Delivery::Step,
            HarnessKind::Codex => Delivery::Turn,
        }
    }
}

#[derive(Clone, Debug)]
pub struct QueuedMessage {
    /// Номер карточки в интерфейсе.
    pub id: String,
    pub text: String,
    pub attachments: Vec<EntryAttachment>,
}

#[derive(Default)]
struct State {
    delivery: Option<Delivery>,
    messages: Vec<QueuedMessage>,
}

/// Очередь одного хода. По умолчанию закрыта и ничего не принимает.
#[derive(Clone, Default)]
pub struct Inbox(Arc<Mutex<State>>);

impl Inbox {
    pub fn open(delivery: Delivery) -> Self {
        Self(Arc::new(Mutex::new(State {
            delivery: Some(delivery),
            messages: Vec::new(),
        })))
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// `None`, если ход уже заканчивается: сообщение осталось у отправителя.
    pub fn push(&self, message: QueuedMessage) -> Option<Delivery> {
        let mut state = self.lock();
        let delivery = state.delivery?;
        state.messages.push(message);
        Some(delivery)
    }

    /// `false`, если агент его уже получил.
    pub fn remove(&self, id: &str) -> bool {
        let mut state = self.lock();
        let before = state.messages.len();
        state.messages.retain(|m| m.id != id);
        state.messages.len() < before
    }

    /// Забирает сообщения, чтобы отдать их агенту между шагами.
    pub(crate) fn take_for_step(&self) -> Vec<QueuedMessage> {
        let mut state = self.lock();
        if state.delivery != Some(Delivery::Step) {
            return Vec::new();
        }
        std::mem::take(&mut state.messages)
    }

    /// Ход закончен. Непрочитанное остаётся карточками в интерфейсе, он и начнёт с них новый ход.
    pub(crate) fn close(&self) {
        *self.lock() = State::default();
    }
}

/// Сообщения одним текстом для модели.
pub(crate) fn prompt_text(db: &ProjectDb, messages: &[QueuedMessage]) -> String {
    messages
        .iter()
        .map(|m| format!("{}{}", m.text, attached_lines(db, &m.attachments)))
        .collect::<Vec<_>>()
        .join("\n\n")
}

/// Запись идущего хода в базу проекта.
pub(crate) struct TurnLog {
    pub db_path: PathBuf,
    pub session_id: i64,
    pub run: RunCell,
    pub driver: &'static str,
    pub run_model: String,
    /// Подпись модели под ответом.
    pub model_label: String,
}

impl TurnLog {
    /// Агент прочитал сообщения. Сделанное до них записывается отдельным ответом, а дальше идёт
    /// новый запуск, чтобы откат к сообщению не задел предложения, сделанные раньше.
    /// Возвращает номер последнего прочитанного сообщения.
    pub async fn messages_read(
        &self,
        messages: Vec<QueuedMessage>,
        text: &str,
        blocks: &[Value],
        duration_ms: u64,
        events_tx: &mpsc::Sender<AgentEvent>,
    ) -> Result<i64, AgentError> {
        let mut rows = Vec::new();
        {
            let db = ProjectDb::open(&self.db_path)?;
            if !blocks.is_empty() {
                let log = json!({
                    "version": 2,
                    "duration_ms": duration_ms,
                    "model": self.model_label,
                    "blocks": blocks,
                    "continues": true,
                });
                rows.push(db.append_chat_message(
                    self.session_id,
                    self.run.get(),
                    "assistant",
                    text,
                    Some(&log.to_string()),
                    None,
                )?);
            }
            if let Some(run) = self.run.get() {
                db.finish_agent_run(run, "completed", 0, 0)?;
            }
            let excerpt: String = messages
                .first()
                .map(|m| m.text.chars().take(80).collect())
                .unwrap_or_default();
            let run = db.start_agent_run(self.driver, Some(&self.run_model), Some(&excerpt))?;
            self.run.set(run);
            for m in &messages {
                let attachments = (!m.attachments.is_empty())
                    .then(|| serde_json::to_string(&m.attachments).unwrap_or_default());
                rows.push(db.append_chat_message(
                    self.session_id,
                    Some(run),
                    "user",
                    &m.text,
                    None,
                    attachments.as_deref(),
                )?);
            }
        }
        let last = rows.last().map_or(0, |r| r.id);
        let _ = events_tx
            .send(AgentEvent::MessagesRead {
                session_id: self.session_id,
                ids: messages.into_iter().map(|m| m.id).collect(),
                messages: rows,
            })
            .await;
        Ok(last)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn message(id: &str) -> QueuedMessage {
        QueuedMessage {
            id: id.into(),
            text: format!("текст-{id}"),
            attachments: Vec::new(),
        }
    }

    #[test]
    fn message_can_be_removed_until_the_agent_takes_it() {
        let inbox = Inbox::open(Delivery::Step);
        assert_eq!(inbox.push(message("a")), Some(Delivery::Step));
        inbox.push(message("b"));
        assert!(inbox.remove("a"));
        let taken = inbox.take_for_step();
        assert_eq!(taken.len(), 1);
        assert!(!inbox.remove("b"));

        inbox.close();
        assert_eq!(inbox.push(message("c")), None);
        assert_eq!(Inbox::default().push(message("d")), None);
    }

    #[test]
    fn programs_without_steps_leave_messages_for_the_next_turn() {
        let inbox = Inbox::open(Delivery::Turn);
        assert_eq!(inbox.push(message("a")), Some(Delivery::Turn));
        assert!(inbox.take_for_step().is_empty());
        assert!(inbox.remove("a"));
    }
}
