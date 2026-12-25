//! Журнал вызовов одного хода. Внешние программы сообщают о шаге только «готово», а здесь видно,
//! что агент спросил, что получил и сколько это заняло.

use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Instant;

use serde_json::Value;

#[derive(Clone, Debug)]
pub struct CallRecord {
    pub name: String,
    pub args: Value,
    pub ok: bool,
    pub started: Instant,
    pub ms: u64,
    /// Подробности для интерфейса, см. `McpService::describe`.
    pub info: Value,
}

#[derive(Clone, Default)]
pub struct CallLog(Arc<Mutex<Vec<CallRecord>>>);

impl CallLog {
    fn lock(&self) -> MutexGuard<'_, Vec<CallRecord>> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn push(&self, record: CallRecord) {
        self.lock().push(record);
    }

    /// Забирает запись о вызове. Одинаковые инструменты часто работают одновременно,
    /// поэтому сначала ищем совпадение по аргументам.
    pub fn take(&self, name: &str, args: &Value) -> Option<CallRecord> {
        let mut list = self.lock();
        let at = list
            .iter()
            .position(|r| r.name == name && &r.args == args)
            .or_else(|| list.iter().position(|r| r.name == name))?;
        Some(list.remove(at))
    }

    /// Забирает вызовы, которые программа сделала внутри своего инструмента-обёртки.
    pub fn take_except(&self, awaited: &[&str]) -> Vec<CallRecord> {
        let mut list = self.lock();
        let (keep, out) = list
            .drain(..)
            .partition(|r| awaited.contains(&r.name.as_str()));
        *list = keep;
        out
    }
}
