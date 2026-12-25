//! Короткие ответы инструментов: внешние программы обрезают большие ответы или складывают их
//! в файл, и модель перестаёт видеть реплики.

use serde_json::Value;

/// Обычный предел ответа: такой Claude Code и Codex отдают модели целиком.
pub const DEFAULT_MAX_BYTES: usize = 30_000;

/// Убирает из объекта поля, которые ничего не сообщают: `null`, пустые строки и списки, нули.
pub fn prune(mut v: Value) -> Value {
    if let Some(obj) = v.as_object_mut() {
        obj.retain(|_, x| match x {
            Value::Null => false,
            Value::String(s) => !s.is_empty(),
            Value::Array(a) => !a.is_empty(),
            Value::Object(o) => !o.is_empty(),
            Value::Number(n) => n.as_i64() != Some(0),
            Value::Bool(_) => true,
        });
    }
    v
}

pub fn size(v: &Value) -> usize {
    v.to_string().len()
}

/// Часть списка, которая помещается в `budget`, и место, с которого читать дальше.
/// Хотя бы один элемент есть всегда, иначе чтение не сдвинется.
pub fn page(items: Vec<Value>, offset: usize, budget: usize) -> (Vec<Value>, Option<usize>) {
    let total = items.len();
    let mut used = 0;
    let mut out = Vec::new();
    for item in items.into_iter().skip(offset) {
        used += size(&item) + 1;
        if used > budget && !out.is_empty() {
            break;
        }
        out.push(item);
    }
    let next = offset + out.len();
    (out, (next < total).then_some(next))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn pages_cover_the_whole_list_and_never_stall() {
        let items: Vec<Value> = (0..25)
            .map(|i| json!({ "i": i, "t": "x".repeat(40) }))
            .collect();
        let (mut offset, mut seen) = (0, 0);
        loop {
            let (part, next) = page(items.clone(), offset, 200);
            assert!(!part.is_empty() && part.iter().map(size).sum::<usize>() <= 200);
            seen += part.len();
            match next {
                Some(n) => offset = n,
                None => break,
            }
        }
        assert_eq!(seen, 25);
        // Элемент больше предела всё равно отдаётся.
        assert_eq!(page(items, 0, 1).0.len(), 1);
    }

    #[test]
    fn prune_keeps_only_meaningful_fields() {
        let v = prune(json!({ "a": null, "b": "", "c": [], "d": 0, "e": false, "f": 3 }));
        assert_eq!(v, json!({ "e": false, "f": 3 }));
    }
}
