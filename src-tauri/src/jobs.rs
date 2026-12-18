//! Реестр длительных job'ов: JobId -> CancellationToken (ARCH §6.4).
//!
//! Отмена проверяется между элементарными шагами job'а; побочные эффекты уже
//! запущенных шагов не откатываются (как в legacy).

use std::collections::HashMap;

use serde::Serialize;
use tauri::{AppHandle, Emitter, Runtime};
use tokio_util::sync::CancellationToken;

pub type JobId = u64;

#[derive(Default)]
pub struct JobRegistry {
    next: JobId,
    jobs: HashMap<JobId, CancellationToken>,
}

impl JobRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    /// Регистрирует job и возвращает его id и токен отмены.
    pub fn start(&mut self) -> (JobId, CancellationToken) {
        let id = self.next;
        self.next += 1;
        let token = CancellationToken::new();
        self.jobs.insert(id, token.clone());
        (id, token)
    }

    pub fn cancel(&mut self, id: JobId) -> bool {
        match self.jobs.get(&id) {
            Some(token) => {
                token.cancel();
                true
            }
            None => false,
        }
    }

    /// Убирает job из реестра (после завершения/отмены).
    pub fn finish(&mut self, id: JobId) {
        self.jobs.remove(&id);
    }

    pub fn is_active(&self, id: JobId) -> bool {
        self.jobs.contains_key(&id)
    }

    /// Отменяет все активные фоновые job'ы (например, при подтверждённом выходе).
    pub fn cancel_all(&mut self) {
        for (_, token) in self.jobs.drain() {
            token.cancel();
        }
    }
}

/// Payload события `job://progress` (ARCH §5.6).
#[derive(Clone, Debug, Serialize)]
pub struct JobProgressPayload {
    pub job_id: JobId,
    pub done: usize,
    pub total: usize,
    pub message: Option<String>,
}

/// Payload события `job://finished`.
#[derive(Clone, Debug, Serialize)]
pub struct JobFinishedPayload {
    pub job_id: JobId,
    pub cancelled: bool,
    /// Отчёт job'а (для подготовки проекта — [`crate::prepare::PrepReport`]).
    pub report: Option<serde_json::Value>,
}

pub fn emit_progress<R: Runtime>(
    app: &AppHandle<R>,
    job_id: JobId,
    done: usize,
    total: usize,
    message: Option<String>,
) {
    let payload = JobProgressPayload {
        job_id,
        done,
        total,
        message,
    };
    if let Err(e) = app.emit("job://progress", payload) {
        tracing::warn!("failed to emit job://progress: {e}");
    }
}

pub fn emit_finished<R: Runtime>(
    app: &AppHandle<R>,
    job_id: JobId,
    cancelled: bool,
    report: Option<serde_json::Value>,
) {
    let payload = JobFinishedPayload {
        job_id,
        cancelled,
        report,
    };
    if let Err(e) = app.emit("job://finished", payload) {
        tracing::warn!("failed to emit job://finished: {e}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn start_assigns_monotonic_ids() {
        let mut reg = JobRegistry::new();
        let (a, _) = reg.start();
        let (b, _) = reg.start();
        assert_eq!(a, 0);
        assert_eq!(b, 1);
        assert!(reg.is_active(a));
        reg.finish(a);
        assert!(!reg.is_active(a));
    }

    #[test]
    fn cancel_cancels_token() {
        let mut reg = JobRegistry::new();
        let (id, token) = reg.start();
        assert!(!token.is_cancelled());
        assert!(reg.cancel(id));
        assert!(token.is_cancelled());
        assert!(!reg.cancel(999));
    }
}
