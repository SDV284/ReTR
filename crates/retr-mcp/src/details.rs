//! Подробности шага агента для чата: файл, метка, реплики, предложенные переводы, замечания.

use serde_json::{json, Value};

use crate::answer::prune;
use crate::service::McpService;

/// Больше строк в раскрытом шаге не показываем, поэтому и не храним.
const MAX_ROWS: usize = 40;

impl McpService {
    /// Факты о вызове. Слова для них подбирает интерфейс.
    pub fn describe(&self, name: &str, args: &Value, res: &Result<Value, String>) -> Value {
        let out = match res {
            Ok(v) => v,
            Err(reason) => return json!({ "reason": reason }),
        };
        // Инструмент ответил, но работу не начал: например, батч недоступен в этом чате.
        if out["ok"] == false {
            return prune(json!({ "reason": out["message"] }));
        }
        let place = |file: Option<i64>, label: &Value| {
            let path = file.and_then(|id| self.file_path(id));
            json!({ "file": path, "file_id": file, "label": label })
        };
        let mut info = place(args["file_id"].as_i64(), &args["scene_label"]);
        let extra = match name {
            "project_overview" => json!({
                "files": out["overview"]["files_count"],
                "lines": out["overview"]["total_entries"],
            }),
            "list_scenes" => json!({ "labels": out["total"] }),
            "read_scene" => {
                let from = args["offset"].as_u64().unwrap_or(0);
                let count = out["count"].as_u64().unwrap_or(0);
                json!({ "from": from + 1, "to": from + count, "count": count, "total": out["total"] })
            }
            "search_entries" => json!({
                "query": args["query"],
                "field": args["field"],
                "speaker": args["speaker"],
                "count": out["count"],
                "rows": out["matches"].as_array().map(|m| m.iter().take(MAX_ROWS).map(|x| prune(json!({
                    "entry_id": x["entry_id"],
                    "file_id": x["file_id"],
                    "speaker": x["speaker"],
                    "original": x["original"],
                    "text": x["current"],
                }))).collect::<Vec<_>>()),
            }),
            "get_bible" => json!({
                "section": args["section"],
                "characters": names(&out["characters"], "translated_name"),
                "terms": names(&out["glossary"], "source_term"),
                "rules": out["style_rules_md"].as_str().map(str::len),
            }),
            "update_bible_rules" => json!({ "text": args["rules_md"] }),
            "upsert_character" => json!({
                "tag": args["tag"],
                "name": args["translated_name"],
                "text": args["speech_style"],
            }),
            "upsert_glossary_term" => {
                json!({ "name": args["source_term"], "text": args["target_term"] })
            }
            "stage_edits" => self.describe_edits(args, out),
            "run_qa" => json!({
                "count": out["count"],
                "rows": out["issues"].as_array().map(|list| list.iter().take(MAX_ROWS).map(|x| prune(json!({
                    "entry_id": x["entry_id"],
                    "file_id": x["file_id"],
                    "note": x["issues"][0]["message"],
                }))).collect::<Vec<_>>()),
            }),
            "resolve_qa_issue" => json!({
                "code": args["qa_code"],
                "text": args["reason"],
                "rows": args["entry_id"].as_i64().and_then(|id| self.entry_row(id)).map(|r| vec![r]),
            }),
            "upsert_qa_rule" => json!({ "code": args["qa_code"], "text": args["reason"] }),
            "start_batch_translate" => json!({ "parts": out["total_chunks"] }),
            "spawn_subagent" => json!({
                "name": args["title"],
                "text": args["task"],
                "model": out["model"],
                "session_id": out["session_id"],
            }),
            "subagent_status" => json!({
                "name": out["title"],
                "status": out["status"],
                "count": out["count"],
                "session_id": out["session_id"],
                "text": out["last_reply"].as_str().map(|s| s.chars().take(600).collect::<String>()),
            }),
            "cancel_subagent" => {
                json!({ "session_id": out["session_id"], "status": out["status"] })
            }
            _ => json!({}),
        };
        if let (Some(a), Value::Object(b)) = (info.as_object_mut(), extra) {
            a.extend(b);
        }
        prune(info)
    }

    fn describe_edits(&self, args: &Value, out: &Value) -> Value {
        let edits = args["edits"].as_array().cloned().unwrap_or_default();
        let problems = out["problems"].as_array().cloned().unwrap_or_default();
        let rows: Vec<Value> = edits
            .iter()
            .take(MAX_ROWS)
            .filter_map(|e| {
                let id = e["entry_id"].as_i64()?;
                let mut row = self.entry_row(id)?;
                row["text"] = e["proposed_text"].clone();
                if let Some(p) = problems.iter().find(|p| p["entry_id"] == id) {
                    row["stale"] = p["is_stale"].clone();
                    row["note"] = p["issues"][0]["message"].clone();
                }
                Some(prune(row))
            })
            .collect();
        // Обычно все правки из одного файла: тогда его видно в строке шага.
        let file = rows.first().map(|r| r["file_id"].clone());
        let same = file.is_some() && rows.iter().all(|r| Some(&r["file_id"]) == file.as_ref());
        json!({
            "file": file.filter(|_| same).and_then(|f| f.as_i64()).and_then(|id| self.file_path(id)),
            "count": out["staged"],
            "errors": out["error_count"],
            "stale": out["stale_count"],
            "rows": rows,
        })
    }

    fn file_path(&self, id: i64) -> Option<String> {
        self.with_db(|db| {
            let files = db.list_files().map_err(|e| e.to_string())?;
            Ok(files
                .into_iter()
                .find(|f| f.id == id)
                .map(|f| f.rel_tl_path))
        })
        .ok()
        .flatten()
    }

    fn entry_row(&self, id: i64) -> Option<Value> {
        self.with_db(|db| db.get_entry(id).map_err(|e| e.to_string()))
            .ok()
            .map(|e| {
                json!({
                    "entry_id": e.id,
                    "file_id": e.file_id,
                    "n": e.order_index + 1,
                    "speaker": e.speaker_tag,
                    "original": e.original_text,
                })
            })
    }
}

fn names(list: &Value, key: &str) -> Value {
    let Some(items) = list.as_array() else {
        return Value::Null;
    };
    json!(items
        .iter()
        .take(MAX_ROWS)
        .map(|x| x[key].clone())
        .collect::<Vec<_>>())
}
