//! Реестр выполняющихся ходов агента.
//!
//! У одного чата старый и новый ход делят ключ `(db_scope_key, session_id)`, поэтому у каждого
//! хода есть свой номер: завершаясь, ход убирает только собственную запись. Новый ход того же
//! чата ждёт завершения предыдущего, чтобы тот не дописал в БД статус и сообщения поверх нового.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use retr_agent::inbox::Inbox;
use tokio_util::sync::CancellationToken;

use crate::lock;

pub type TurnKey = (PathBuf, i64);

/// Сколько новый ход ждёт завершения отменённого предыдущего, прежде чем начать без него.
pub const PREVIOUS_TURN_TIMEOUT: Duration = Duration::from_secs(10);

struct Turn {
    id: u64,
    cancel: CancellationToken,
    /// Срабатывает, когда ход полностью завершён.
    finished: CancellationToken,
    inbox: Inbox,
}

#[derive(Default)]
struct Inner {
    next_id: u64,
    turns: HashMap<TurnKey, Turn>,
}

#[derive(Clone, Default)]
pub struct ChatTurns(Arc<Mutex<Inner>>);

impl ChatTurns {
    /// Регистрирует ход и отменяет предыдущий незавершённый ход этого же чата.
    /// Запись живёт, пока жив возвращённый `TurnGuard`.
    #[must_use = "ход считается завершённым, как только TurnGuard уничтожен"]
    pub fn begin(&self, key: TurnKey, cancel: CancellationToken) -> TurnGuard {
        self.begin_chat(key, cancel, Inbox::default())
    }

    /// То же для хода, которому можно писать, пока он работает.
    #[must_use = "ход считается завершённым, как только TurnGuard уничтожен"]
    pub fn begin_chat(&self, key: TurnKey, cancel: CancellationToken, inbox: Inbox) -> TurnGuard {
        let mut inner = lock(&self.0);
        inner.next_id += 1;
        let id = inner.next_id;
        let finished = CancellationToken::new();
        let previous = inner.turns.insert(
            key.clone(),
            Turn {
                id,
                cancel,
                finished: finished.clone(),
                inbox,
            },
        );
        TurnGuard {
            turns: self.clone(),
            key,
            id,
            finished,
            previous: previous.map(|prev| {
                prev.cancel.cancel();
                prev.finished
            }),
        }
    }

    /// Отменяет текущий ход чата. `false`, если отменять нечего или ход уже останавливается.
    /// Запись остаётся до настоящего завершения: по ней следующий ход узнаёт, кого ждать.
    pub fn cancel(&self, key: &TurnKey) -> bool {
        match lock(&self.0).turns.get(key) {
            Some(turn) if !turn.cancel.is_cancelled() => {
                turn.cancel.cancel();
                true
            }
            _ => false,
        }
    }

    /// Сработает, когда текущий ход чата полностью завершится. `None`, если хода нет.
    pub fn finished(&self, key: &TurnKey) -> Option<CancellationToken> {
        lock(&self.0).turns.get(key).map(|t| t.finished.clone())
    }

    /// Очередь сообщений работающего хода. У остановленного её уже нет.
    pub fn inbox(&self, key: &TurnKey) -> Option<Inbox> {
        lock(&self.0)
            .turns
            .get(key)
            .filter(|turn| !turn.cancel.is_cancelled())
            .map(|turn| turn.inbox.clone())
    }

    pub fn cancel_all(&self) {
        for turn in lock(&self.0).turns.values() {
            turn.cancel.cancel();
        }
    }

    /// Число работающих ходов без тех, что уже останавливаются.
    pub fn active_count(&self) -> usize {
        lock(&self.0)
            .turns
            .values()
            .filter(|turn| !turn.cancel.is_cancelled())
            .count()
    }
}

/// Владение записью о ходе: при уничтожении (в том числе при панике) убирает её из реестра.
pub struct TurnGuard {
    turns: ChatTurns,
    key: TurnKey,
    id: u64,
    finished: CancellationToken,
    previous: Option<CancellationToken>,
}

impl TurnGuard {
    /// Ждёт завершения вытесненного хода, но не дольше `timeout`.
    pub async fn wait_previous(&mut self, timeout: Duration) {
        let Some(previous) = self.previous.take() else {
            return;
        };
        if tokio::time::timeout(timeout, previous.cancelled())
            .await
            .is_err()
        {
            tracing::warn!(
                session_id = self.key.1,
                "previous agent turn did not stop in time, starting the new one anyway"
            );
        }
    }
}

impl Drop for TurnGuard {
    fn drop(&mut self) {
        let mut inner = lock(&self.turns.0);
        if inner.turns.get(&self.key).is_some_and(|t| t.id == self.id) {
            inner.turns.remove(&self.key);
        }
        drop(inner);
        self.finished.cancel();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key() -> TurnKey {
        (PathBuf::from("c:/game/project.db"), 7)
    }

    #[test]
    fn finished_old_turn_keeps_the_new_one_cancellable() {
        let turns = ChatTurns::default();
        let (a, b) = (CancellationToken::new(), CancellationToken::new());
        let guard_a = turns.begin(key(), a.clone());
        let guard_b = turns.begin(key(), b.clone());
        assert!(a.is_cancelled());
        assert!(!b.is_cancelled());

        drop(guard_a);
        assert_eq!(turns.active_count(), 1);
        assert!(turns.cancel(&key()));
        assert!(b.is_cancelled());
        drop(guard_b);
        assert!(lock(&turns.0).turns.is_empty());
    }

    #[test]
    fn stopping_turn_is_not_active_and_is_stopped_once() {
        let turns = ChatTurns::default();
        let guard = turns.begin(key(), CancellationToken::new());
        assert!(turns.cancel(&key()));
        assert!(!turns.cancel(&key()));
        assert_eq!(turns.active_count(), 0);
        drop(guard);
        assert!(!turns.cancel(&key()));
    }

    #[test]
    fn only_a_working_turn_takes_messages() {
        use retr_agent::inbox::{Delivery, QueuedMessage};
        let message = || QueuedMessage {
            id: "a".into(),
            text: "x".into(),
            attachments: Vec::new(),
        };
        let turns = ChatTurns::default();
        assert!(turns.inbox(&key()).is_none());

        let guard = turns.begin_chat(key(), CancellationToken::new(), Inbox::open(Delivery::Step));
        let inbox = turns.inbox(&key()).unwrap();
        assert_eq!(inbox.push(message()), Some(Delivery::Step));
        turns.cancel(&key());
        assert!(turns.inbox(&key()).is_none());
        drop(guard);

        // Субагентам писать нельзя.
        let _guard = turns.begin(key(), CancellationToken::new());
        assert_eq!(turns.inbox(&key()).unwrap().push(message()), None);
    }

    #[tokio::test]
    async fn new_turn_waits_for_a_stopped_one_that_is_still_closing() {
        let turns = ChatTurns::default();
        let guard_a = turns.begin(key(), CancellationToken::new());
        turns.cancel(&key());
        let mut guard_b = turns.begin(key(), CancellationToken::new());

        let waiting = tokio::spawn(async move {
            guard_b.wait_previous(Duration::from_secs(30)).await;
            guard_b
        });
        tokio::time::sleep(Duration::from_millis(50)).await;
        assert!(!waiting.is_finished());
        drop(guard_a);
        let guard_b = tokio::time::timeout(Duration::from_secs(5), waiting)
            .await
            .expect("new turn must start once the old one is done")
            .unwrap();
        assert_eq!(turns.active_count(), 1);
        drop(guard_b);
    }

    #[tokio::test]
    async fn stuck_previous_turn_does_not_block_forever() {
        let turns = ChatTurns::default();
        let _stuck = turns.begin(key(), CancellationToken::new());
        let mut guard = turns.begin(key(), CancellationToken::new());
        tokio::time::timeout(
            Duration::from_secs(5),
            guard.wait_previous(Duration::from_millis(20)),
        )
        .await
        .expect("wait must be bounded");
    }
}
