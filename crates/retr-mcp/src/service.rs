//! In-process реализация 16 MCP-инструментов поверх `retr-project`.
//!
//! Гарантии:
//! - Абсолютные пути игры/БД никогда не попадают в ответы инструментов (нулевая утечка путей).
//! - `read_scene` и `search_entries` запоминают `last_read_rev` на `(session_key, entry_id)`,
//!   чтобы `stage_edits` детектировал `stale`-конфликты, даже если агент не передал `expected_rev`.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use regex::Regex;
use retr_project::{
    CharacterCard, EntryFilter, GlossaryTermInput, ProjectDb, QaAction, QaSuppressionRuleInput,
    StageEditInput,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct BatchTriggerRequest {
    #[serde(default)]
    pub file_ids: Vec<i64>,
    #[serde(default)]
    pub scene_labels: Vec<String>,
    #[serde(default = "default_true")]
    pub only_untranslated: bool,
    #[serde(default)]
    pub mode: Option<String>,
    #[serde(default)]
    pub chunk_size: Option<usize>,
    #[serde(default)]
    pub concurrency: Option<usize>,
    #[serde(default = "default_true")]
    pub prefill_tm: bool,
    #[serde(default)]
    pub profile: Option<String>,
    #[serde(default)]
    pub harness_id: Option<String>,
    #[serde(default)]
    pub endpoint_id: Option<String>,
    #[serde(default)]
    pub model: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SubagentTriggerRequest {
    pub title: String,
    pub task: String,
    #[serde(default = "default_true")]
    pub background: bool,
    #[serde(default)]
    pub profile: Option<String>,
    #[serde(default)]
    pub harness_id: Option<String>,
    #[serde(default)]
    pub endpoint_id: Option<String>,
    #[serde(default)]
    pub model: Option<String>,
}

fn default_true() -> bool {
    true
}

pub type BatchTriggerFn = Arc<dyn Fn(BatchTriggerRequest) -> Result<Value, String> + Send + Sync>;
pub type SubagentTriggerFn =
    Arc<dyn Fn(SubagentTriggerRequest) -> Result<Value, String> + Send + Sync>;
pub type SubagentCancelFn = Arc<dyn Fn(i64) -> Result<Value, String> + Send + Sync>;

enum DbBackend {
    Shared(Arc<Mutex<ProjectDb>>),
    FilePath(PathBuf),
}

/// Сервис исполнения 16 инструментов ReTR MCP.
pub struct McpService {
    backend: DbBackend,
    last_read_rev: Mutex<HashMap<(String, i64), i64>>,
    batch_trigger: Option<BatchTriggerFn>,
    subagent_trigger: Option<SubagentTriggerFn>,
    subagent_cancel: Option<SubagentCancelFn>,
}

/// Разбиение `progress` нужно только интерфейсу: модели хватает обычных счётчиков.
fn without_progress(summary: &impl serde::Serialize) -> Value {
    let mut value = json!(summary);
    if let Some(obj) = value.as_object_mut() {
        obj.remove("progress");
    }
    value
}

impl McpService {
    /// Для in-memory БД и unit-тестов.
    pub fn from_shared(db: Arc<Mutex<ProjectDb>>) -> Self {
        Self {
            backend: DbBackend::Shared(db),
            last_read_rev: Mutex::new(HashMap::new()),
            batch_trigger: None,
            subagent_trigger: None,
            subagent_cancel: None,
        }
    }

    /// Для реального `.retr/project.db` на диске (открывает WAL-соединение на вызов, не блокируя UI).
    pub fn from_db_path(db_path: PathBuf) -> Self {
        Self {
            backend: DbBackend::FilePath(db_path),
            last_read_rev: Mutex::new(HashMap::new()),
            batch_trigger: None,
            subagent_trigger: None,
            subagent_cancel: None,
        }
    }

    pub fn with_batch_trigger(mut self, trigger: BatchTriggerFn) -> Self {
        self.batch_trigger = Some(trigger);
        self
    }

    pub fn with_subagent_trigger(mut self, trigger: SubagentTriggerFn) -> Self {
        self.subagent_trigger = Some(trigger);
        self
    }

    pub fn with_subagent_cancel(mut self, cancel: SubagentCancelFn) -> Self {
        self.subagent_cancel = Some(cancel);
        self
    }

    fn with_db<T>(&self, f: impl FnOnce(&mut ProjectDb) -> Result<T, String>) -> Result<T, String> {
        match &self.backend {
            DbBackend::Shared(m) => {
                let mut guard = m.lock().unwrap_or_else(|e| e.into_inner());
                f(&mut guard)
            }
            DbBackend::FilePath(path) => {
                let mut db = ProjectDb::open(path).map_err(|e| e.to_string())?;
                f(&mut db)
            }
        }
    }

    fn remember_revs(&self, session_key: &str, pairs: &[(i64, i64)]) {
        let mut map = self.last_read_rev.lock().unwrap_or_else(|e| e.into_inner());
        for &(eid, rev) in pairs {
            map.insert((session_key.to_string(), eid), rev);
        }
    }

    fn lookup_rev(&self, session_key: &str, entry_id: i64) -> Option<i64> {
        let map = self.last_read_rev.lock().unwrap_or_else(|e| e.into_inner());
        map.get(&(session_key.to_string(), entry_id)).copied()
    }

    /// Единая точка вызова любого из 16 MCP-инструментов.
    pub fn call_tool(
        &self,
        session_key: &str,
        run_id: Option<i64>,
        name: &str,
        args: Value,
    ) -> Result<Value, String> {
        match name {
            "project_overview" => self.tool_project_overview(),
            "list_scenes" => self.tool_list_scenes(&args),
            "read_scene" => self.tool_read_scene(session_key, &args),
            "search_entries" => self.tool_search_entries(session_key, &args),
            "get_bible" => self.tool_get_bible(&args),
            "update_bible_rules" => self.tool_update_bible_rules(run_id, &args),
            "upsert_character" => self.tool_upsert_character(run_id, &args),
            "upsert_glossary_term" => self.tool_upsert_glossary_term(run_id, &args),
            "stage_edits" => self.tool_stage_edits(session_key, run_id, &args),
            "run_qa" => self.tool_run_qa(&args),
            "resolve_qa_issue" => self.tool_resolve_qa_issue(run_id, &args),
            "upsert_qa_rule" => self.tool_upsert_qa_rule(run_id, &args),
            "start_batch_translate" => self.tool_start_batch_translate(&args),
            "spawn_subagent" => self.tool_spawn_subagent(&args),
            "subagent_status" => self.tool_subagent_status(&args),
            "cancel_subagent" => self.tool_cancel_subagent(&args),
            other => Err(format!("unknown MCP tool: `{other}`")),
        }
    }

    fn tool_project_overview(&self) -> Result<Value, String> {
        self.with_db(|db| {
            let ov = db.overview().map_err(|e| e.to_string())?;
            let files: Vec<Value> = db
                .list_files()
                .map_err(|e| e.to_string())?
                .into_iter()
                .map(|f| {
                    json!({
                        "file_id": f.id,
                        "rel_tl_path": f.rel_tl_path,
                        "total_entries": f.total_entries,
                        "untranslated_count": f.untranslated_count,
                        "pending_staged_count": f.pending_staged_count,
                        "qa_issue_count": f.qa_issue_count,
                    })
                })
                .collect();
            Ok(json!({
                "overview": without_progress(&ov),
                "files": files,
            }))
        })
    }

    fn tool_list_scenes(&self, args: &Value) -> Result<Value, String> {
        let file_id = args.get("file_id").and_then(|v| v.as_i64());
        let only_untranslated = args
            .get("only_untranslated")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        let only_qa_issues = args
            .get("only_qa_issues")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);

        self.with_db(|db| {
            let mut scenes = db.list_scenes(file_id).map_err(|e| e.to_string())?;
            if only_untranslated {
                scenes.retain(|s| s.untranslated_count > 0);
            }
            if only_qa_issues {
                scenes.retain(|s| s.qa_issue_count > 0);
            }
            let scenes: Vec<Value> = scenes.iter().map(without_progress).collect();
            Ok(json!({ "scenes": scenes }))
        })
    }

    fn tool_read_scene(&self, session_key: &str, args: &Value) -> Result<Value, String> {
        let file_id = args
            .get("file_id")
            .and_then(|v| v.as_i64())
            .ok_or_else(|| "missing required argument `file_id`".to_string())?;
        let scene_label = args
            .get("scene_label")
            .and_then(|v| v.as_str())
            .map(ToString::to_string);
        let offset = args
            .get("offset")
            .and_then(|v| v.as_u64())
            .map(|v| v as usize);
        let limit = args
            .get("limit")
            .and_then(|v| v.as_u64())
            .unwrap_or(50)
            .clamp(1, 200) as usize;

        let (payload, revs) = self.with_db(|db| {
            let entries = db
                .query_entries(&EntryFilter {
                    file_id: Some(file_id),
                    scene_label: scene_label.clone(),
                    offset,
                    limit: Some(limit),
                    exclude_missing: true,
                    ..Default::default()
                })
                .map_err(|e| e.to_string())?;

            let bible = db.get_bible().map_err(|e| e.to_string())?;
            let mut speaker_tags = BTreeSet::new();
            let mut combined_orig = String::new();
            let mut revs = Vec::with_capacity(entries.len());

            let compact_entries: Vec<Value> = entries
                .iter()
                .map(|e| {
                    revs.push((e.id, e.rev));
                    if let Some(ref sp) = e.speaker_tag {
                        speaker_tags.insert(sp.clone());
                    }
                    combined_orig.push_str(&e.original_text);
                    combined_orig.push('\n');
                    let staged = e.pending_staged.first().map(|s| {
                        json!({
                            "staged_id": s.id,
                            "proposed_text": s.proposed_text,
                            "qa_status": s.qa_status,
                            "is_stale": s.is_stale,
                            "reason": s.reason,
                        })
                    });
                    json!({
                        "entry_id": e.id,
                        "rev": e.rev,
                        "order_index": e.order_index,
                        "block_kind": e.block_kind,
                        "scene_label": e.scene_label,
                        "speaker": e.speaker_tag,
                        "original": e.original_text,
                        "current": e.current_text,
                        "review_status": e.review_status,
                        "qa_status": e.qa_status,
                        "qa_issues": e.qa_issues,
                        "stage_directions": e.context.as_ref().map(|c| &c.stage_directions),
                        "speaker_attrs": e.context.as_ref().map(|c| &c.speaker_attrs),
                        "staged": staged,
                    })
                })
                .collect();

            let lower_orig = combined_orig.to_lowercase();
            let characters: Vec<_> = bible
                .characters
                .into_iter()
                .filter(|c| speaker_tags.contains(&c.tag))
                .collect();
            let glossary: Vec<_> = bible
                .glossary
                .into_iter()
                .filter(|g| lower_orig.contains(&g.source_term.to_lowercase()))
                .collect();

            let mut out = json!({
                "file_id": file_id,
                "scene_label": scene_label,
                "count": compact_entries.len(),
                "entries": compact_entries,
                "characters": characters,
                "relevant_glossary": glossary,
            });
            if !bible.style_rules_md.trim().is_empty() {
                out["style_rules_md"] = json!(bible.style_rules_md.trim());
            }

            Ok((out, revs))
        })?;

        self.remember_revs(session_key, &revs);
        Ok(payload)
    }

    fn tool_search_entries(&self, session_key: &str, args: &Value) -> Result<Value, String> {
        let query = args
            .get("query")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "missing required argument `query`".to_string())?;
        let field = args
            .get("field")
            .and_then(|v| v.as_str())
            .unwrap_or("original");
        let speaker = args.get("speaker").and_then(|v| v.as_str());
        let use_regex = args.get("regex").and_then(|v| v.as_bool()).unwrap_or(false);
        let limit = args
            .get("limit")
            .and_then(|v| v.as_u64())
            .unwrap_or(40)
            .clamp(1, 200) as usize;

        let compiled_re = if use_regex {
            Some(Regex::new(query).map_err(|e| format!("invalid regex: {e}"))?)
        } else {
            None
        };

        let (payload, revs) = self.with_db(|db| {
            let candidates = if !use_regex && field != "staged" && speaker.is_none() {
                db.search_entries_fts(query, limit * 2)
                    .map_err(|e| e.to_string())?
            } else {
                db.query_entries(&EntryFilter {
                    speaker_tag: speaker.map(ToString::to_string),
                    only_staged: field == "staged",
                    limit: Some(5000),
                    exclude_missing: true,
                    ..Default::default()
                })
                .map_err(|e| e.to_string())?
            };

            let q_lower = query.to_lowercase();
            let mut revs = Vec::new();
            let mut matches = Vec::new();
            for e in candidates {
                if e.missing_on_disk {
                    continue;
                }
                if let Some(sp) = speaker {
                    if e.speaker_tag.as_deref() != Some(sp) {
                        continue;
                    }
                }
                let matched = match field {
                    "current" => match_text(&e.current_text, &q_lower, compiled_re.as_ref()),
                    "staged" => e
                        .pending_staged
                        .iter()
                        .any(|s| match_text(&s.proposed_text, &q_lower, compiled_re.as_ref())),
                    _ => match_text(&e.original_text, &q_lower, compiled_re.as_ref()),
                };
                if matched {
                    revs.push((e.id, e.rev));
                    matches.push(json!({
                        "entry_id": e.id,
                        "file_id": e.file_id,
                        "rev": e.rev,
                        "scene_label": e.scene_label,
                        "speaker": e.speaker_tag,
                        "original": e.original_text,
                        "current": e.current_text,
                        "review_status": e.review_status,
                        "qa_status": e.qa_status,
                    }));
                    if matches.len() >= limit {
                        break;
                    }
                }
            }
            Ok((json!({ "count": matches.len(), "matches": matches }), revs))
        })?;

        self.remember_revs(session_key, &revs);
        Ok(payload)
    }

    fn tool_get_bible(&self, args: &Value) -> Result<Value, String> {
        let section = args
            .get("section")
            .and_then(|v| v.as_str())
            .unwrap_or("all");
        self.with_db(|db| {
            let bible = db.get_bible().map_err(|e| e.to_string())?;
            let qa_rules = db.list_qa_rules().map_err(|e| e.to_string())?;
            let out = match section {
                "rules" => json!({
                    "write_policy": bible.write_policy,
                    "style_rules_md": bible.style_rules_md,
                }),
                "characters" => json!({ "characters": bible.characters }),
                "glossary" => json!({ "glossary": bible.glossary }),
                "qa_rules" => json!({ "qa_rules": qa_rules }),
                _ => json!({
                    "write_policy": bible.write_policy,
                    "style_rules_md": bible.style_rules_md,
                    "characters": bible.characters,
                    "glossary": bible.glossary,
                    "qa_rules": qa_rules,
                }),
            };
            Ok(out)
        })
    }

    fn tool_update_bible_rules(&self, run_id: Option<i64>, args: &Value) -> Result<Value, String> {
        let rules_md = args
            .get("rules_md")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "missing required argument `rules_md`".to_string())?;
        self.with_db(|db| {
            let cp = db
                .update_style_rules(rules_md, true, run_id)
                .map_err(|e| e.to_string())?;
            Ok(json!({ "ok": true, "checkpoint_id": cp }))
        })
    }

    fn tool_upsert_character(&self, run_id: Option<i64>, args: &Value) -> Result<Value, String> {
        let tag = args
            .get("tag")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "missing required argument `tag`".to_string())?
            .to_string();
        let original_name = args
            .get("original_name")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "missing required argument `original_name`".to_string())?
            .to_string();
        let translated_name = args
            .get("translated_name")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "missing required argument `translated_name`".to_string())?
            .to_string();
        let gender = args
            .get("gender")
            .and_then(|v| v.as_str())
            .map(ToString::to_string);
        let speech_style = args
            .get("speech_style")
            .and_then(|v| v.as_str())
            .map(ToString::to_string);
        let notes = args
            .get("notes")
            .and_then(|v| v.as_str())
            .map(ToString::to_string);
        let addressing: BTreeMap<String, String> = args
            .get("addressing")
            .and_then(|v| match v {
                Value::Object(_) => serde_json::from_value(v.clone()).ok(),
                Value::String(s) => serde_json::from_str(s).ok(),
                _ => None,
            })
            .unwrap_or_default();

        let card = CharacterCard {
            tag,
            original_name,
            translated_name,
            gender,
            speech_style,
            addressing,
            notes,
        };
        self.with_db(|db| {
            let cp = db
                .upsert_character(&card, true, run_id)
                .map_err(|e| e.to_string())?;
            Ok(json!({ "ok": true, "checkpoint_id": cp, "tag": card.tag }))
        })
    }

    fn tool_upsert_glossary_term(
        &self,
        run_id: Option<i64>,
        args: &Value,
    ) -> Result<Value, String> {
        let source_term = args
            .get("source_term")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "missing required argument `source_term`".to_string())?
            .to_string();
        let target_term = args
            .get("target_term")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "missing required argument `target_term`".to_string())?
            .to_string();
        let case_sensitive = args
            .get("case_sensitive")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        let forbidden: Vec<String> = args
            .get("forbidden")
            .and_then(|v| serde_json::from_value(v.clone()).ok())
            .unwrap_or_default();
        let notes = args
            .get("notes")
            .and_then(|v| v.as_str())
            .map(ToString::to_string);

        let term = GlossaryTermInput {
            source_term: source_term.clone(),
            target_term,
            case_sensitive,
            forbidden,
            notes,
        };
        self.with_db(|db| {
            let cp = db
                .upsert_glossary_term(&term, true, run_id)
                .map_err(|e| e.to_string())?;
            let _ = db.recompute_all_qa();
            Ok(json!({ "ok": true, "checkpoint_id": cp, "source_term": source_term }))
        })
    }

    fn tool_stage_edits(
        &self,
        session_key: &str,
        run_id: Option<i64>,
        args: &Value,
    ) -> Result<Value, String> {
        let raw_edits = args
            .get("edits")
            .and_then(|v| v.as_array())
            .ok_or_else(|| "missing required array `edits`".to_string())?;
        let mut inputs = Vec::with_capacity(raw_edits.len());
        for item in raw_edits {
            let entry_id = item
                .get("entry_id")
                .and_then(|v| v.as_i64())
                .ok_or_else(|| "edit item missing `entry_id`".to_string())?;
            let proposed_text = item
                .get("proposed_text")
                .and_then(|v| v.as_str())
                .ok_or_else(|| "edit item missing `proposed_text`".to_string())?
                .to_string();
            let expected_rev = item
                .get("expected_rev")
                .and_then(|v| v.as_i64())
                .or_else(|| self.lookup_rev(session_key, entry_id));
            let reason = item
                .get("reason")
                .and_then(|v| v.as_str())
                .map(ToString::to_string);
            inputs.push(StageEditInput {
                entry_id,
                proposed_text,
                expected_rev,
                reason,
            });
        }
        self.with_db(|db| {
            let rep = db.stage_edits(run_id, &inputs).map_err(|e| e.to_string())?;
            serde_json::to_value(rep).map_err(|e| e.to_string())
        })
    }

    fn tool_run_qa(&self, args: &Value) -> Result<Value, String> {
        let file_id = args.get("file_id").and_then(|v| v.as_i64());
        let scene_label = args
            .get("scene_label")
            .and_then(|v| v.as_str())
            .map(ToString::to_string);
        let include_staged = args
            .get("include_staged")
            .and_then(|v| v.as_bool())
            .unwrap_or(true);

        self.with_db(|db| {
            let entries = db
                .query_entries(&EntryFilter {
                    file_id,
                    scene_label,
                    limit: Some(2000),
                    exclude_missing: true,
                    ..Default::default()
                })
                .map_err(|e| e.to_string())?;

            let mut issues = Vec::new();
            for e in entries {
                if !e.qa_issues.is_empty() {
                    issues.push(json!({
                        "entry_id": e.id,
                        "file_id": e.file_id,
                        "scene_label": e.scene_label,
                        "layer": "current",
                        "qa_status": e.qa_status,
                        "issues": e.qa_issues,
                    }));
                }
                if include_staged {
                    for s in e.pending_staged {
                        if !s.qa_issues.is_empty() {
                            issues.push(json!({
                                "entry_id": e.id,
                                "staged_id": s.id,
                                "file_id": e.file_id,
                                "scene_label": e.scene_label,
                                "layer": "staged",
                                "qa_status": s.qa_status,
                                "issues": s.qa_issues,
                            }));
                        }
                    }
                }
            }
            Ok(json!({ "count": issues.len(), "issues": issues }))
        })
    }

    fn tool_resolve_qa_issue(&self, run_id: Option<i64>, args: &Value) -> Result<Value, String> {
        let entry_id = args
            .get("entry_id")
            .and_then(|v| v.as_i64())
            .ok_or_else(|| "missing required argument `entry_id`".to_string())?;
        let qa_code = args
            .get("qa_code")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "missing required argument `qa_code`".to_string())?;
        let action_s = args
            .get("action")
            .and_then(|v| v.as_str())
            .unwrap_or("resolved");
        let reason = args
            .get("reason")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "missing required argument `reason`".to_string())?;

        self.with_db(|db| {
            let row = db
                .resolve_qa_issue(
                    entry_id,
                    qa_code,
                    QaAction::parse(action_s),
                    reason,
                    true,
                    run_id,
                )
                .map_err(|e| e.to_string())?;
            serde_json::to_value(row).map_err(|e| e.to_string())
        })
    }

    fn tool_upsert_qa_rule(&self, run_id: Option<i64>, args: &Value) -> Result<Value, String> {
        let input: QaSuppressionRuleInput = serde_json::from_value(args.clone())
            .map_err(|e| format!("invalid qa_rule args: {e}"))?;
        self.with_db(|db| {
            let (rule, cp_id) = db
                .upsert_qa_rule(&input, true, run_id)
                .map_err(|e| e.to_string())?;
            Ok(json!({
                "ok": true,
                "checkpoint_id": cp_id,
                "rule": rule,
            }))
        })
    }

    fn tool_start_batch_translate(&self, args: &Value) -> Result<Value, String> {
        let req: BatchTriggerRequest =
            serde_json::from_value(args.clone()).unwrap_or(BatchTriggerRequest {
                file_ids: Vec::new(),
                scene_labels: Vec::new(),
                only_untranslated: true,
                mode: None,
                chunk_size: None,
                concurrency: None,
                prefill_tm: true,
                profile: None,
                harness_id: None,
                endpoint_id: None,
                model: None,
            });
        if let Some(ref trigger) = self.batch_trigger {
            trigger(req)
        } else {
            Ok(json!({
                "ok": false,
                "message": "BatchEngine trigger is not attached in this MCP context"
            }))
        }
    }

    fn tool_spawn_subagent(&self, args: &Value) -> Result<Value, String> {
        let req: SubagentTriggerRequest = serde_json::from_value(args.clone())
            .map_err(|e| format!("invalid spawn_subagent args: {e}"))?;
        if req.title.trim().is_empty() || req.task.trim().is_empty() {
            return Err("spawn_subagent requires non-empty `title` and `task`".to_string());
        }
        if let Some(ref trigger) = self.subagent_trigger {
            trigger(req)
        } else {
            Ok(json!({
                "ok": false,
                "message": "Subagent spawning is not available in this context (nested subagents are disabled)"
            }))
        }
    }

    fn tool_subagent_status(&self, args: &Value) -> Result<Value, String> {
        let target_id = args.get("session_id").and_then(|v| v.as_i64());
        self.with_db(|db| {
            if let Some(sid) = target_id {
                let sess = db.get_chat_session(sid).map_err(|e| e.to_string())?;
                let msgs = db.list_chat_messages(sid).map_err(|e| e.to_string())?;
                let last_reply = msgs
                    .iter()
                    .rev()
                    .find(|m| m.role == "assistant")
                    .map(|m| m.content.clone());
                return Ok(json!({
                    "session_id": sess.id,
                    "title": sess.title,
                    "kind": sess.kind,
                    "status": sess.status,
                    "model": sess.model,
                    "tokens_in": sess.tokens_in,
                    "tokens_out": sess.tokens_out,
                    "last_reply": last_reply,
                }));
            }

            let sessions = db.list_chat_sessions().map_err(|e| e.to_string())?;
            let mut items = Vec::new();
            for s in sessions.into_iter().filter(|s| s.kind == "subagent") {
                let last_reply = db.list_chat_messages(s.id).ok().and_then(|msgs| {
                    msgs.into_iter()
                        .rev()
                        .find(|m| m.role == "assistant")
                        .map(|m| {
                            let preview: String = m.content.chars().take(240).collect();
                            preview
                        })
                });
                items.push(json!({
                    "session_id": s.id,
                    "parent_session_id": s.parent_session_id,
                    "title": s.title,
                    "status": s.status,
                    "model": s.model,
                    "last_reply_preview": last_reply,
                }));
            }
            Ok(json!({
                "count": items.len(),
                "subagents": items,
            }))
        })
    }

    fn tool_cancel_subagent(&self, args: &Value) -> Result<Value, String> {
        let session_id = args
            .get("session_id")
            .and_then(|v| v.as_i64())
            .ok_or_else(|| "missing required argument `session_id`".to_string())?;
        let sess = self.with_db(|db| db.get_chat_session(session_id).map_err(|e| e.to_string()))?;
        if sess.kind != "subagent" {
            return Err(format!(
                "cancel_subagent can only cancel sessions with kind=\"subagent\" (session #{session_id} has kind=\"{}\")",
                sess.kind
            ));
        }
        if let Some(ref cancel_fn) = self.subagent_cancel {
            cancel_fn(session_id)
        } else {
            Ok(json!({
                "ok": false,
                "session_id": session_id,
                "status": sess.status,
                "message": "Subagent cancellation is not available in this context"
            }))
        }
    }
}

fn match_text(text: &str, q_lower: &str, re: Option<&Regex>) -> bool {
    if let Some(r) = re {
        r.is_match(text)
    } else {
        text.to_lowercase().contains(q_lower)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mcp_service_reads_remembers_rev_detects_stale_and_enforces_guardrail() {
        let dir = std::env::temp_dir().join(format!("retr-mcp-svc-{}", std::process::id()));
        let tl_dir = dir.join("game/tl/russian");
        std::fs::create_dir_all(&tl_dir).unwrap();
        std::fs::write(
            tl_dir.join("script.rpy"),
            r#"translate russian start_1:
    # s "Good morning, [player]!"
    s ""
"#,
        )
        .unwrap();

        let mut db = ProjectDb::open(&dir.join(".retr/project.db")).unwrap();
        db.import_tl_dir(&tl_dir, None).unwrap();
        let shared = Arc::new(Mutex::new(db));
        let svc = McpService::from_shared(shared.clone());

        // 1. project_overview never leaks game_root path
        let ov = svc
            .call_tool("s1", None, "project_overview", json!({}))
            .unwrap();
        let ov_str = ov.to_string();
        assert!(!ov_str.contains(&dir.to_string_lossy().to_string()));
        let file_id = ov["files"][0]["file_id"].as_i64().unwrap();

        // 2. read_scene remembers rev=1
        let scene = svc
            .call_tool("s1", None, "read_scene", json!({ "file_id": file_id }))
            .unwrap();
        let entry_id = scene["entries"][0]["entry_id"].as_i64().unwrap();

        // User edits entry manually -> rev becomes 2
        shared
            .lock()
            .unwrap()
            .update_entry_text(entry_id, "Ручной перевод, [player]!", None)
            .unwrap();

        // 3. Agent calls stage_edits WITHOUT expected_rev -> McpService injects last_read_rev=1 -> stale!
        let staged = svc
            .call_tool(
                "s1",
                None,
                "stage_edits",
                json!({
                    "edits": [{ "entry_id": entry_id, "proposed_text": "Доброе утро, [player]!" }]
                }),
            )
            .unwrap();
        assert_eq!(staged["stale_count"], 1);

        // 4. Agent cannot suppress Error QA rule
        let err = svc.call_tool(
            "s1",
            None,
            "upsert_qa_rule",
            json!({
                "qa_code": "QA_VAR_MISMATCH",
                "scope": "project",
                "pattern_type": "always",
                "pattern_value": "",
                "reason": "cheat"
            }),
        );
        assert!(err.is_err());

        // 5. upsert_character accepts addressing both as JSON object and as JSON-encoded string (Gemini)
        let char_ok = svc
            .call_tool(
                "s1",
                None,
                "upsert_character",
                json!({
                    "tag": "s",
                    "original_name": "Sayori",
                    "translated_name": "Сайори",
                    "addressing": "{\"mc\":\"ты\"}"
                }),
            )
            .unwrap();
        assert_eq!(char_ok["ok"], true);
        let bible = shared.lock().unwrap().get_bible().unwrap();
        assert_eq!(
            bible.characters[0].addressing.get("mc").map(String::as_str),
            Some("ты")
        );

        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn all_13_mcp_tools_conform_to_strict_gemini_schema_contract() {
        const ALLOWED_GEMINI_SCHEMA_KEYS: &[&str] = &[
            "type",
            "format",
            "description",
            "nullable",
            "enum",
            "maxItems",
            "minItems",
            "properties",
            "required",
            "items",
        ];

        fn assert_valid_gemini_schema(path: &str, v: &Value) {
            let obj = v
                .as_object()
                .unwrap_or_else(|| panic!("{path}: schema must be a JSON object"));
            for key in obj.keys() {
                assert!(
                    ALLOWED_GEMINI_SCHEMA_KEYS.contains(&key.as_str()),
                    "{path}: forbidden Gemini Schema field `{key}`"
                );
            }
            if obj.get("type").and_then(|t| t.as_str()) == Some("object") {
                let props = obj
                    .get("properties")
                    .and_then(|p| p.as_object())
                    .unwrap_or_else(|| {
                        panic!("{path}: Gemini OBJECT schema must have non-empty `properties`")
                    });
                assert!(
                    !props.is_empty(),
                    "{path}: Gemini OBJECT schema `properties` must not be empty"
                );
                for (k, child) in props {
                    assert_valid_gemini_schema(&format!("{path}.properties.{k}"), child);
                }
            }
            if let Some(items) = obj.get("items") {
                assert_valid_gemini_schema(&format!("{path}.items"), items);
            }
        }

        let tools = crate::tool_definitions();
        assert_eq!(tools.len(), 16);
        let body = rpy_ai::endpoint::build_gemini_chat_body(
            &[rpy_ai::LlmMessage::User {
                content: "Собери Библию".into(),
            }],
            &tools,
        );
        let decls = body["tools"][0]["functionDeclarations"]
            .as_array()
            .expect("functionDeclarations array");
        assert_eq!(decls.len(), 16);
        for decl in decls {
            let name = decl["name"].as_str().unwrap();
            if let Some(params) = decl.get("parameters") {
                assert_valid_gemini_schema(&format!("tool[{name}].parameters"), params);
            }
        }
    }
}
