//! Возобновляемый `BatchEngine` v2:
//! - Вместо создания одноразового чата на каждые 35 строк работает пулом долгоживущих воркеров
//!   (**1 воркер = 1 файл**, до `concurrency` файлов параллельно).
//! - **Бесплатный TM pre-fill:** перед вызовом LLM проставляет 100%-совпадения из памяти переводов
//!   (прошедшие QA без `Error`) прямо в `staged_edits`.
//! - **Два режима (`BatchMode`):**
//!   1. `Pipeline` (по умолчанию для API Endpoints): мульти-ходовая история на файл со статичным
//!      `System` + Библия в `messages[0]` (горячий KV-кэш!), пачками по ~70 строк, таргетированными
//!      QA-ретраями прямо в том же диалоге и мягким сбросом окна с переносом хвоста (учитывая `pending_staged`).
//!   2. `AutonomousAgent` (по умолчанию для внешних CLI/ACP Harness'ов и опционально для API):
//!      1 долгоживущий агент на файл целиком через ReTR MCP (`read_scene` → `stage_edits` → QA fix)
//!      с реконсиляцией чанков и авто-продолжением длинных файлов.
//! - При `RateLimit` или `cancel` сохраняет прогресс в SQLite `batch_chunks` и возобновляется
//!   ровно с незавершённых чанков (переиспользуя существующую файловую сессию воркера).

use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::sync::Arc;
use std::time::Duration;

use retr_mcp::McpService;
use retr_project::{
    BatchChunkRow, BatchJobSummary, BibleSnapshot, EntryFilter, EntryRow, ProjectDb, ReviewStatus,
    StageEditInput, TmMatch,
};
use retr_qa::{lint_entry, QaInput, QaStatus};
use rpy_ai::{AiError, ApiEndpoint, EndpointClient, LlmMessage, Reasoning};
use serde::{Deserialize, Serialize};
use tokio::sync::{mpsc, Semaphore};
use tokio::task::JoinSet;
use tokio_util::sync::CancellationToken;

use crate::builtin_driver::{fallback_context_limit, AgentRunConfig, BuiltinApiDriver};
use crate::harness::runner::classify_harness_error_code;
use crate::harness::{resolve_harness_model_context_limit, ExternalHarnessRunner, HarnessProfile};
use crate::prompts::{
    build_autonomous_file_agent_prompt, build_pipeline_batch_user_prompt,
    build_pipeline_file_system_prompt, build_pipeline_qa_retry_prompt, extract_json_array,
};
use crate::{AgentError, AgentEvent};

/// Режим работы долгоживущих файловых воркеров `BatchEngine`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BatchMode {
    /// Автовыбор: `Pipeline` для API Endpoints, `AutonomousAgent` для внешних CLI/ACP Harness'ов.
    #[default]
    Auto,
    /// Потоковый конвейер с горячим KV-кэшем (1 мульти-ходовый диалог на файл, пачки 60–100 строк).
    Pipeline,
    /// Автономный агент на файл целиком (1 сессия на файл через ReTR MCP).
    AutonomousAgent,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct BatchConfig {
    #[serde(default)]
    pub file_ids: Vec<i64>,
    #[serde(default)]
    pub scene_labels: Vec<String>,
    #[serde(default = "default_true")]
    pub only_untranslated: bool,
    #[serde(default = "default_chunk_size")]
    pub chunk_size: usize,
    #[serde(default = "default_retries")]
    pub max_qa_retries: u8,
    #[serde(default)]
    pub mode: BatchMode,
    /// Параллельных файловых воркеров (`0` = авто: `endpoint.max_concurrency` для API, `1` для CLI).
    #[serde(default)]
    pub concurrency: usize,
    /// Заполнять 100%-совпадения из Translation Memory бесплатно перед запуском LLM.
    #[serde(default = "default_true")]
    pub prefill_tm: bool,
}

fn default_true() -> bool {
    true
}
fn default_chunk_size() -> usize {
    70
}
fn default_retries() -> u8 {
    2
}

impl Default for BatchConfig {
    fn default() -> Self {
        Self {
            file_ids: Vec::new(),
            scene_labels: Vec::new(),
            only_untranslated: true,
            chunk_size: default_chunk_size(),
            max_qa_retries: default_retries(),
            mode: BatchMode::Auto,
            concurrency: 0,
            prefill_tm: true,
        }
    }
}

/// Запланированный чанк батча: `(file_id, scene_label, entry_ids)`.
pub type PlannedChunk = (i64, Option<String>, Vec<i64>);

/// Строит упорядоченный план чанков `(file_id, scene_label, entry_ids)` строго в границах `label`.
pub fn plan_batch_chunks(
    db: &ProjectDb,
    cfg: &BatchConfig,
) -> Result<Vec<PlannedChunk>, AgentError> {
    let chunk_size = cfg.chunk_size.clamp(10, 150);
    let mut all_entries = db.query_entries(&EntryFilter {
        review_status: if cfg.only_untranslated {
            Some(ReviewStatus::Untranslated)
        } else {
            None
        },
        exclude_missing: true,
        ..Default::default()
    })?;

    if !cfg.file_ids.is_empty() {
        let allowed: BTreeSet<i64> = cfg.file_ids.iter().copied().collect();
        all_entries.retain(|e| allowed.contains(&e.file_id));
    }
    if !cfg.scene_labels.is_empty() {
        let allowed: BTreeSet<&str> = cfg.scene_labels.iter().map(String::as_str).collect();
        all_entries.retain(|e| {
            e.scene_label
                .as_deref()
                .is_some_and(|l| allowed.contains(l))
        });
    }

    let mut chunks: Vec<PlannedChunk> = Vec::new();
    let mut cur_key: Option<(i64, Option<String>)> = None;
    let mut cur_ids: Vec<i64> = Vec::new();

    for e in all_entries {
        let key = (e.file_id, e.scene_label.clone());
        let same_group = cur_key.as_ref() == Some(&key);
        if (!same_group || cur_ids.len() >= chunk_size) && !cur_ids.is_empty() {
            let (fid, sc) = cur_key.take().unwrap();
            chunks.push((fid, sc, std::mem::take(&mut cur_ids)));
        }
        cur_key = Some(key);
        cur_ids.push(e.id);
    }
    if let Some((fid, sc)) = cur_key {
        if !cur_ids.is_empty() {
            chunks.push((fid, sc, cur_ids));
        }
    }

    Ok(chunks)
}

struct FileChunkGroup {
    file_id: i64,
    file_label: String,
    chunks: Vec<BatchChunkRow>,
}

fn group_chunks_by_file(db: &ProjectDb, chunks: Vec<BatchChunkRow>) -> Vec<FileChunkGroup> {
    let file_names: HashMap<i64, String> = db
        .list_files()
        .unwrap_or_default()
        .into_iter()
        .map(|f| (f.id, f.rel_tl_path))
        .collect();

    let mut groups: Vec<FileChunkGroup> = Vec::new();
    let mut index_by_file: HashMap<i64, usize> = HashMap::new();

    for ch in chunks {
        if let Some(&idx) = index_by_file.get(&ch.file_id) {
            groups[idx].chunks.push(ch);
        } else {
            let label = file_names
                .get(&ch.file_id)
                .cloned()
                .unwrap_or_else(|| format!("file #{}", ch.file_id));
            let idx = groups.len();
            index_by_file.insert(ch.file_id, idx);
            groups.push(FileChunkGroup {
                file_id: ch.file_id,
                file_label: label,
                chunks: vec![ch],
            });
        }
    }
    groups
}

/// Находит существующую файловую сессию воркера (при Resume) или создаёт одну сессию на весь файл.
#[allow(clippy::too_many_arguments)]
fn find_or_create_file_worker_session(
    db: &ProjectDb,
    job_id: i64,
    first_chunk_id: i64,
    file_label: &str,
    parent_session_id: Option<i64>,
    driver_kind: &str,
    profile_id: Option<&str>,
    model_name: Option<&str>,
    context_limit: Option<i64>,
) -> Result<(i64, bool), AgentError> {
    let existing = db.list_chat_sessions()?.into_iter().find(|s| {
        s.kind == "batch_worker"
            && s.batch_job_id == Some(job_id)
            && s.batch_chunk_id == Some(first_chunk_id)
    });
    if let Some(sess) = existing {
        db.update_chat_session_telemetry(sess.id, "running", 0, 0, None, context_limit)?;
        return Ok((sess.id, false));
    }

    let short_name = Path::new(file_label)
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or(file_label);
    let child = db.create_chat_session(
        short_name,
        "batch_worker",
        parent_session_id,
        Some(job_id),
        Some(first_chunk_id),
        Some(driver_kind),
        profile_id,
        model_name,
    )?;
    db.update_chat_session_telemetry(child.id, "running", 0, 0, None, context_limit)?;
    Ok((child.id, true))
}

fn effective_entry_translation(entry: &EntryRow) -> Option<&str> {
    if let Some(staged) = entry
        .pending_staged
        .last()
        .map(|s| s.proposed_text.trim())
        .filter(|s| !s.is_empty())
    {
        return Some(staged);
    }
    let cur = entry.current_text.trim();
    if !cur.is_empty() {
        return Some(cur);
    }
    None
}

/// Бесплатный TM pre-fill: проставляет 100%-совпадения из памяти переводов в `staged_edits`
/// до запуска LLM (только чистые совпадения без `QaStatus::Error`).
/// Возвращает `(число заполненных строк, множество заполненных entry_id)`.
fn prefill_exact_tm_for_file(
    db: &mut ProjectDb,
    job_id: i64,
    run_id: i64,
    chunks: &[BatchChunkRow],
    only_untranslated: bool,
) -> Result<(usize, BTreeSet<i64>), AgentError> {
    let mut staged_inputs: Vec<StageEditInput> = Vec::new();
    let mut filled_ids: BTreeSet<i64> = BTreeSet::new();
    let previous = db.batch_run_ids(job_id)?;

    for ch in chunks {
        if ch.status == "done" {
            continue;
        }
        for &eid in &ch.entry_ids {
            if filled_ids.contains(&eid) {
                continue;
            }
            let Ok(row) = db.get_entry(eid) else {
                continue;
            };
            if covered_by_job(&row, &previous, only_untranslated) {
                continue;
            }
            if let Ok(Some(tm)) = db.find_tm_exact(&row.original_text) {
                let proposed = tm.translated_text.trim();
                if proposed.is_empty() {
                    continue;
                }
                let qa = lint_entry(&QaInput {
                    original_text: &row.original_text,
                    translated_text: proposed,
                    block_kind: row.block_kind,
                    glossary: &[],
                    allow_empty: false,
                });
                if qa.status != QaStatus::Error {
                    filled_ids.insert(eid);
                    staged_inputs.push(StageEditInput {
                        entry_id: eid,
                        proposed_text: proposed.to_string(),
                        expected_rev: Some(row.rev),
                        reason: Some(format!("TM exact match (batch #{job_id})")),
                    });
                }
            }
        }
    }

    if staged_inputs.is_empty() {
        return Ok((0, filled_ids));
    }

    db.stage_edits(Some(run_id), &staged_inputs)?;
    Ok((staged_inputs.len(), filled_ids))
}

/// Собирает все `EntryRow` файла по незавершённым чанкам (для построения статичной Библии файла).
fn load_file_entries_for_bible(db: &ProjectDb, chunks: &[BatchChunkRow]) -> Vec<EntryRow> {
    let mut rows = Vec::new();
    for ch in chunks {
        if ch.status == "done" {
            continue;
        }
        for &eid in &ch.entry_ids {
            if let Ok(r) = db.get_entry(eid) {
                rows.push(r);
            }
        }
    }
    rows
}

fn estimate_messages_tokens(msgs: &[LlmMessage]) -> i64 {
    let chars: usize = msgs
        .iter()
        .map(|m| match m {
            LlmMessage::System { content }
            | LlmMessage::User { content }
            | LlmMessage::Assistant { content, .. }
            | LlmMessage::ToolResult { content, .. } => content.chars().count(),
        })
        .sum();
    (chars / 3) as i64
}

pub struct BatchEngine;

async fn collect_workers(mut workers: JoinSet<Result<(), AgentError>>) -> bool {
    let mut failed = false;
    while let Some(result) = workers.join_next().await {
        if !matches!(result, Ok(Ok(()))) {
            tracing::warn!(?result, "Batch worker failed");
            failed = true;
        }
    }
    failed
}

fn finish_batch(
    db: &ProjectDb,
    job_id: i64,
    failed: bool,
    limited: bool,
    cancelled: bool,
) -> Result<&'static str, AgentError> {
    let summary = db.get_batch_job(job_id)?;
    let status = if summary.status == "cancelled" {
        "cancelled"
    } else if limited {
        "rate_limited"
    } else if cancelled || summary.status == "paused" {
        "paused"
    } else if failed || summary.done_chunks != summary.total_chunks {
        for ch in db.list_batch_chunks(job_id)? {
            if ch.status != "done" && ch.status != "failed" {
                db.update_batch_chunk(
                    ch.id,
                    "failed",
                    ch.attempts,
                    Some("Чанк не завершён воркером"),
                )?;
            }
        }
        "failed"
    } else {
        "completed"
    };
    db.update_batch_job_status(job_id, status)?;
    Ok(status)
}

impl BatchEngine {
    /// Создаёт `batch_jobs` + `batch_chunks` в SQLite и возвращает сводку (готово к запуску `run_job`).
    pub fn create_job(
        db: &mut ProjectDb,
        driver_kind: &str,
        profile_id: Option<&str>,
        model: Option<&str>,
        cfg: &BatchConfig,
    ) -> Result<BatchJobSummary, AgentError> {
        let chunks = plan_batch_chunks(db, cfg)?;
        if chunks.is_empty() {
            return Err(AgentError::Other(
                "нет подходящих строк для батч-перевода".into(),
            ));
        }
        let cfg_json = serde_json::to_string(cfg).unwrap_or_else(|_| "{}".into());
        let summary = db.create_batch_job(driver_kind, profile_id, model, &cfg_json, &chunks)?;
        Ok(summary)
    }

    /// Выполняет или возобновляет задачу `job_id` через API Endpoint:
    /// пул параллельных долгоживущих файловых воркеров (`Pipeline` с KV-кэшем или `AutonomousAgent`).
    #[allow(clippy::too_many_arguments)]
    pub async fn run_job(
        db_path: &Path,
        job_id: i64,
        parent_session_id: Option<i64>,
        endpoint: ApiEndpoint,
        api_key: Option<String>,
        model_override: Option<String>,
        events_tx: mpsc::Sender<AgentEvent>,
        cancel: CancellationToken,
    ) -> Result<BatchJobSummary, AgentError> {
        let model_name = model_override
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(&endpoint.default_model)
            .to_string();

        let (cfg, target_lang, file_groups, total_chunks) = {
            let db = ProjectDb::open(db_path)?;
            let job = db.get_batch_job(job_id)?;
            db.update_batch_job_status(job_id, "running")?;
            let cfg: BatchConfig = serde_json::from_str(&job.config_json).unwrap_or_default();
            let lang = db
                .get_meta("target_lang")?
                .unwrap_or_else(|| "russian".to_string());
            let chunks = db.list_batch_chunks(job_id)?;
            let total = chunks.len();
            let groups = group_chunks_by_file(&db, chunks);
            (cfg, lang, groups, total)
        };

        let effective_mode = match cfg.mode {
            BatchMode::Auto | BatchMode::Pipeline => BatchMode::Pipeline,
            BatchMode::AutonomousAgent => BatchMode::AutonomousAgent,
        };
        let concurrency = if cfg.concurrency > 0 {
            cfg.concurrency.clamp(1, 6)
        } else {
            usize::from(endpoint.max_concurrency).clamp(1, 6)
        };
        let context_limit = endpoint
            .context_limit
            .unwrap_or_else(|| fallback_context_limit(&model_name, endpoint.protocol));

        let run_id = {
            let db = ProjectDb::open(db_path)?;
            db.start_agent_run(
                "batch",
                Some(&model_name),
                Some(&format!(
                    "Batch #{job_id} ({} files / {total_chunks} chunks, {:?})",
                    file_groups.len(),
                    effective_mode
                )),
            )?
        };

        let sem = Arc::new(Semaphore::new(concurrency));
        let worker_cancel = cancel.child_token();
        let rate_limited = Arc::new(AtomicBool::new(false));
        let total_in = Arc::new(AtomicI64::new(0));
        let total_out = Arc::new(AtomicI64::new(0));

        let mut join_set = JoinSet::new();
        for group in file_groups {
            if group.chunks.iter().all(|c| c.status == "done") {
                continue;
            }
            let permit_sem = sem.clone();
            let db_path_buf: PathBuf = db_path.to_path_buf();
            let ep = endpoint.clone();
            let key = api_key.clone();
            let model = model_name.clone();
            let lang = target_lang.clone();
            let cfg_c = cfg.clone();
            let tx = events_tx.clone();
            let cancel_c = worker_cancel.clone();
            let rl_flag = rate_limited.clone();
            let in_acc = total_in.clone();
            let out_acc = total_out.clone();

            join_set.spawn(async move {
                let Ok(_permit) = permit_sem.acquire_owned().await else {
                    return Ok::<(), AgentError>(());
                };
                if cancel_c.is_cancelled() || rl_flag.load(Ordering::SeqCst) {
                    return Ok::<(), AgentError>(());
                }
                match effective_mode {
                    BatchMode::Pipeline | BatchMode::Auto => {
                        run_api_pipeline_file_worker(
                            &db_path_buf,
                            job_id,
                            run_id,
                            parent_session_id,
                            group,
                            ep,
                            key,
                            model,
                            lang,
                            cfg_c,
                            context_limit,
                            tx,
                            cancel_c,
                            rl_flag,
                            in_acc,
                            out_acc,
                        )
                        .await
                    }
                    BatchMode::AutonomousAgent => {
                        run_api_autonomous_file_worker(
                            &db_path_buf,
                            job_id,
                            run_id,
                            parent_session_id,
                            group,
                            ep,
                            key,
                            model,
                            lang,
                            cfg_c,
                            context_limit,
                            tx,
                            cancel_c,
                            rl_flag,
                        )
                        .await
                    }
                }
            });
        }

        let final_summary = {
            let failed = collect_workers(join_set).await;
            let db = ProjectDb::open(db_path)?;
            let final_status = finish_batch(
                &db,
                job_id,
                failed,
                rate_limited.load(Ordering::SeqCst),
                cancel.is_cancelled(),
            )?;
            db.finish_agent_run(
                run_id,
                final_status,
                total_in.load(Ordering::SeqCst),
                total_out.load(Ordering::SeqCst),
            )?;
            db.get_batch_job(job_id)?
        };

        let _ = events_tx
            .send(AgentEvent::BatchProgress {
                job_id,
                status: final_summary.status.clone(),
                done_chunks: final_summary.done_chunks,
                total_chunks: final_summary.total_chunks,
                failed_chunks: final_summary.failed_chunks,
                current_label: None,
            })
            .await;

        Ok(final_summary)
    }

    /// Выполняет или возобновляет задачу `job_id` через внешний CLI/ACP harness:
    /// по умолчанию `BatchMode::AutonomousAgent` (1 долгоживущий CLI-процесс на целый файл поверх MCP),
    /// либо `BatchMode::Pipeline` (мульти-ходовая сессия на файл с переиспользованием `external_session_id`).
    #[allow(clippy::too_many_arguments)]
    pub async fn run_job_with_harness(
        db_path: &Path,
        job_id: i64,
        parent_session_id: Option<i64>,
        profile: HarnessProfile,
        model_override: Option<String>,
        reasoning: Reasoning,
        events_tx: mpsc::Sender<AgentEvent>,
        cancel: CancellationToken,
    ) -> Result<BatchJobSummary, AgentError> {
        let model_name = model_override
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(profile.default_model.trim())
            .to_string();

        let (cfg, target_lang, file_groups, total_chunks) = {
            let db = ProjectDb::open(db_path)?;
            let job = db.get_batch_job(job_id)?;
            db.update_batch_job_status(job_id, "running")?;
            let cfg: BatchConfig = serde_json::from_str(&job.config_json).unwrap_or_default();
            let lang = db
                .get_meta("target_lang")?
                .unwrap_or_else(|| "russian".to_string());
            let chunks = db.list_batch_chunks(job_id)?;
            let total = chunks.len();
            let groups = group_chunks_by_file(&db, chunks);
            (cfg, lang, groups, total)
        };

        let effective_mode = match cfg.mode {
            BatchMode::Auto | BatchMode::AutonomousAgent => BatchMode::AutonomousAgent,
            BatchMode::Pipeline => BatchMode::Pipeline,
        };
        // Для CLI-подписок по умолчанию безопасная параллельность = 1, пользователь может поднять в настройках батча.
        let concurrency = if cfg.concurrency > 0 {
            cfg.concurrency.clamp(1, 4)
        } else {
            1
        };

        let display_model = if model_name.is_empty() {
            profile.name.clone()
        } else {
            format!("{}:{}", profile.id, model_name)
        };
        let run_id = {
            let db = ProjectDb::open(db_path)?;
            db.start_agent_run(
                profile.driver_kind.as_str(),
                Some(&display_model),
                Some(&format!(
                    "Batch #{job_id} ({} files / {total_chunks} chunks, {:?})",
                    file_groups.len(),
                    effective_mode
                )),
            )?
        };

        let mcp = Arc::new(McpService::from_db_path(db_path.to_path_buf()));
        let sem = Arc::new(Semaphore::new(concurrency));
        let worker_cancel = cancel.child_token();
        let rate_limited = Arc::new(AtomicBool::new(false));
        let total_in = Arc::new(AtomicI64::new(0));
        let total_out = Arc::new(AtomicI64::new(0));

        let mut join_set = JoinSet::new();
        for group in file_groups {
            if group.chunks.iter().all(|c| c.status == "done") {
                continue;
            }
            let permit_sem = sem.clone();
            let db_path_buf = db_path.to_path_buf();
            let mcp_c = mcp.clone();
            let prof = profile.clone();
            let model = model_name.clone();
            let disp_model = display_model.clone();
            let lang = target_lang.clone();
            let cfg_c = cfg.clone();
            let tx = events_tx.clone();
            let cancel_c = worker_cancel.clone();
            let rl_flag = rate_limited.clone();
            let in_acc = total_in.clone();
            let out_acc = total_out.clone();

            join_set.spawn(async move {
                let Ok(_permit) = permit_sem.acquire_owned().await else {
                    return Ok::<(), AgentError>(());
                };
                if cancel_c.is_cancelled() || rl_flag.load(Ordering::SeqCst) {
                    return Ok::<(), AgentError>(());
                }
                match effective_mode {
                    BatchMode::AutonomousAgent | BatchMode::Auto => {
                        run_harness_autonomous_file_worker(
                            &db_path_buf,
                            job_id,
                            run_id,
                            parent_session_id,
                            group,
                            mcp_c,
                            prof,
                            model,
                            disp_model,
                            reasoning,
                            lang,
                            cfg_c,
                            tx,
                            cancel_c,
                            rl_flag,
                            in_acc,
                            out_acc,
                        )
                        .await
                    }
                    BatchMode::Pipeline => {
                        run_harness_pipeline_file_worker(
                            &db_path_buf,
                            job_id,
                            run_id,
                            parent_session_id,
                            group,
                            mcp_c,
                            prof,
                            model,
                            disp_model,
                            reasoning,
                            lang,
                            cfg_c,
                            tx,
                            cancel_c,
                            rl_flag,
                            in_acc,
                            out_acc,
                        )
                        .await
                    }
                }
            });
        }

        let final_summary = {
            let failed = collect_workers(join_set).await;
            let db = ProjectDb::open(db_path)?;
            let final_status = finish_batch(
                &db,
                job_id,
                failed,
                rate_limited.load(Ordering::SeqCst),
                cancel.is_cancelled(),
            )?;
            db.finish_agent_run(
                run_id,
                final_status,
                total_in.load(Ordering::SeqCst),
                total_out.load(Ordering::SeqCst),
            )?;
            db.get_batch_job(job_id)?
        };

        let _ = events_tx
            .send(AgentEvent::BatchProgress {
                job_id,
                status: final_summary.status.clone(),
                done_chunks: final_summary.done_chunks,
                total_chunks: final_summary.total_chunks,
                failed_chunks: final_summary.failed_chunks,
                current_label: None,
            })
            .await;

        Ok(final_summary)
    }
}

/// Воркер API в режиме `BatchMode::Pipeline` (горячий KV-кэш: 1 мульти-ходовая история на файл).
#[allow(clippy::too_many_arguments)]
async fn run_api_pipeline_file_worker(
    db_path: &Path,
    job_id: i64,
    run_id: i64,
    parent_session_id: Option<i64>,
    group: FileChunkGroup,
    endpoint: ApiEndpoint,
    api_key: Option<String>,
    model_name: String,
    target_lang: String,
    cfg: BatchConfig,
    context_limit: i64,
    events_tx: mpsc::Sender<AgentEvent>,
    cancel: CancellationToken,
    rate_limited: Arc<AtomicBool>,
    total_in: Arc<AtomicI64>,
    total_out: Arc<AtomicI64>,
) -> Result<(), AgentError> {
    let first_chunk_id = group.chunks[0].id;
    let file_label = group.file_label.clone();

    let (worker_session_id, created_new, file_bible, tm_filled_count, tm_filled_ids) = {
        let mut db = ProjectDb::open(db_path)?;
        let (sid, is_new) = find_or_create_file_worker_session(
            &db,
            job_id,
            first_chunk_id,
            &file_label,
            parent_session_id,
            "builtin_api",
            Some(&endpoint.id),
            Some(&model_name),
            Some(context_limit),
        )?;
        let (tm_count, tm_ids) = if cfg.prefill_tm {
            prefill_exact_tm_for_file(
                &mut db,
                job_id,
                run_id,
                &group.chunks,
                cfg.only_untranslated,
            )?
        } else {
            (0, BTreeSet::new())
        };
        let all_file_rows = load_file_entries_for_bible(&db, &group.chunks);
        let bible = filter_bible_for_entries(&db.get_bible()?, &all_file_rows);
        if tm_count > 0 {
            let _ = db.append_chat_message(
                sid,
                Some(run_id),
                "system",
                &format!(
                    "⚡ TM pre-fill: {tm_count} точных совпадений в `{file_label}` заполнено бесплатно из памяти переводов."
                ),
                None,
                None,
            );
        }
        (sid, is_new, bible, tm_count, tm_ids)
    };
    let _ = tm_filled_count;

    if created_new {
        let _ = events_tx
            .send(AgentEvent::SubagentCreated {
                parent_session_id,
                child_session_id: worker_session_id,
                title: file_label.clone(),
            })
            .await;
    }

    let system_prompt = build_pipeline_file_system_prompt(&target_lang, &file_label, &file_bible);
    let mut history: Vec<LlmMessage> = vec![LlmMessage::System {
        content: system_prompt.clone(),
    }];
    let mut need_sliding_seed = true;
    let mut last_ctx_used: i64 = 0;

    let client = EndpointClient::new(endpoint.clone(), api_key);
    let req_delay = Duration::from_millis(endpoint.request_delay_ms);
    let mut any_failed = false;
    let mut aborted_rl_or_cancel = false;

    for (chunk_idx, chunk) in group.chunks.iter().enumerate() {
        if chunk.status == "done" {
            continue;
        }
        if cancel.is_cancelled() || rate_limited.load(Ordering::SeqCst) {
            aborted_rl_or_cancel = true;
            break;
        }

        let (entries, prev_window, tm_hints) = {
            let db = ProjectDb::open(db_path)?;
            db.update_batch_chunk(chunk.id, "running", chunk.attempts + 1, None)?;
            let previous = db.batch_run_ids(job_id)?;
            let mut rows = Vec::with_capacity(chunk.entry_ids.len());
            for &eid in &chunk.entry_ids {
                if tm_filled_ids.contains(&eid) {
                    continue;
                }
                let r = db.get_entry(eid)?;
                if !covered_by_job(&r, &previous, cfg.only_untranslated) {
                    rows.push(r);
                }
            }
            let prev = if need_sliding_seed {
                load_sliding_window(&db, chunk.file_id, rows.first(), 12)?
            } else {
                Vec::new()
            };
            let mut tms: Vec<(i64, TmMatch)> = Vec::new();
            if !cfg.prefill_tm {
                for r in &rows {
                    if let Ok(Some(tm)) = db.find_tm_exact(&r.original_text) {
                        tms.push((r.id, tm));
                    }
                }
            }
            (rows, prev, tms)
        };

        let progress_label = format!(
            "{} · {}/{} ({})",
            Path::new(&file_label)
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or(&file_label),
            chunk_idx + 1,
            group.chunks.len(),
            chunk.scene_label.as_deref().unwrap_or("global")
        );

        // Если весь чанк уже был закрыт TM pre-fill или ранее переведён — мгновенно отмечаем `done`!
        if entries.is_empty() {
            let summary = {
                let db = ProjectDb::open(db_path)?;
                db.update_batch_chunk(chunk.id, "done", chunk.attempts + 1, None)?;
                db.get_batch_job(job_id)?
            };
            let _ = events_tx
                .send(AgentEvent::BatchProgress {
                    job_id,
                    status: summary.status.clone(),
                    done_chunks: summary.done_chunks,
                    total_chunks: summary.total_chunks,
                    failed_chunks: summary.failed_chunks,
                    current_label: Some(progress_label),
                })
                .await;
            continue;
        }

        // Мягкий сброс истории при приближении к 55% контекстного окна или >24 сообщений,
        // сохраняя статичный `System` (горячий KV-кэш) и подгружая свежий хвост из 12 переведённых строк.
        let est_tokens = last_ctx_used.max(estimate_messages_tokens(&history));
        if history.len() > 24 || (context_limit > 0 && est_tokens * 100 >= context_limit * 55) {
            history.truncate(1);
            need_sliding_seed = true;
            last_ctx_used = estimate_messages_tokens(&history);
        }

        let effective_prev = if need_sliding_seed && prev_window.is_empty() {
            let db = ProjectDb::open(db_path)?;
            load_sliding_window(&db, chunk.file_id, entries.first(), 12)?
        } else {
            prev_window
        };

        let mut active_entries = entries.clone();
        let mut qa_feedback: Vec<(i64, String, String)> = Vec::new();
        let mut chunk_ok = false;
        let mut last_err_msg: Option<String> = None;

        for attempt in 0..=cfg.max_qa_retries {
            if cancel.is_cancelled() || rate_limited.load(Ordering::SeqCst) {
                aborted_rl_or_cancel = true;
                break;
            }
            if !req_delay.is_zero() && (chunk_idx > 0 || attempt > 0) {
                tokio::select! {
                    _ = cancel.cancelled() => {
                        aborted_rl_or_cancel = true;
                        break;
                    }
                    _ = tokio::time::sleep(req_delay) => {}
                }
            }

            let user_turn = if attempt == 0 || qa_feedback.is_empty() {
                build_pipeline_batch_user_prompt(
                    chunk.scene_label.as_deref(),
                    &active_entries,
                    if need_sliding_seed {
                        &effective_prev
                    } else {
                        &[]
                    },
                    &tm_hints,
                )
            } else {
                build_pipeline_qa_retry_prompt(&active_entries, &qa_feedback)
            };

            {
                let db = ProjectDb::open(db_path)?;
                db.append_chat_message(
                    worker_session_id,
                    Some(run_id),
                    "user",
                    &user_turn,
                    None,
                    None,
                )?;
            }
            history.push(LlmMessage::User { content: user_turn });

            let tx_delta = events_tx.clone();
            let tx_reason = events_tx.clone();
            let sid = worker_session_id;
            let resp_res = tokio::select! {
                _ = cancel.cancelled() => {
                    aborted_rl_or_cancel = true;
                    break;
                }
                r = client.chat_stream_with_reasoning(
                    Some(&model_name),
                    &history,
                    &[],
                    move |delta| {
                        let _ = tx_delta.try_send(AgentEvent::TextDelta {
                            session_id: sid,
                            delta: delta.to_string(),
                        });
                    },
                    move |r_delta| {
                        let _ = tx_reason.try_send(AgentEvent::ReasoningDelta {
                            session_id: sid,
                            delta: r_delta.to_string(),
                        });
                    },
                ) => r,
            };

            let resp = match resp_res {
                Ok(r) => r,
                Err(AiError::RateLimit(msg, _)) => {
                    rate_limited.store(true, Ordering::SeqCst);
                    cancel.cancel();
                    aborted_rl_or_cancel = true;
                    last_err_msg = Some(msg);
                    history.pop();
                    break;
                }
                Err(e) => {
                    last_err_msg = Some(e.to_string());
                    history.pop();
                    break;
                }
            };

            need_sliding_seed = false;
            total_in.fetch_add(resp.usage.input_tokens, Ordering::SeqCst);
            total_out.fetch_add(resp.usage.output_tokens, Ordering::SeqCst);
            last_ctx_used = resp.usage.input_tokens + resp.usage.output_tokens;

            history.push(LlmMessage::Assistant {
                content: resp.text.clone(),
                tool_calls: Vec::new(),
            });

            {
                let db = ProjectDb::open(db_path)?;
                db.append_chat_message(
                    worker_session_id,
                    Some(run_id),
                    "assistant",
                    &resp.text,
                    None,
                    None,
                )?;
                db.update_chat_session_telemetry(
                    worker_session_id,
                    "running",
                    resp.usage.input_tokens,
                    resp.usage.output_tokens,
                    Some(last_ctx_used),
                    Some(context_limit),
                )?;
                let _ = db
                    .add_session_cache_read_tokens(worker_session_id, resp.usage.cache_read_tokens);
            }

            qa_feedback = {
                let mut db = ProjectDb::open(db_path)?;
                stage_pipeline_reply(
                    &mut db,
                    run_id,
                    &active_entries,
                    &resp.text,
                    &format!("batch #{job_id}"),
                )?
            };
            if qa_feedback.is_empty() {
                chunk_ok = true;
                break;
            }
            let missing: BTreeSet<_> = qa_feedback.iter().map(|(id, _, _)| *id).collect();
            last_err_msg = Some(format!(
                "Не переведены или не прошли QA: {}. ID: {:?}",
                missing.len(),
                missing
            ));
            if attempt < cfg.max_qa_retries {
                let db = ProjectDb::open(db_path)?;
                db.update_batch_chunk(
                    chunk.id,
                    "qa_retry",
                    chunk.attempts + 1 + i64::from(attempt),
                    last_err_msg.as_deref(),
                )?;
                active_entries.retain(|e| missing.contains(&e.id));
            }
        }

        let summary = {
            let db = ProjectDb::open(db_path)?;
            if aborted_rl_or_cancel {
                db.update_batch_chunk(
                    chunk.id,
                    "pending",
                    chunk.attempts + 1,
                    last_err_msg.as_deref(),
                )?;
            } else if chunk_ok {
                db.update_batch_chunk(chunk.id, "done", chunk.attempts + 1, None)?;
            } else {
                any_failed = true;
                db.update_batch_chunk(
                    chunk.id,
                    "failed",
                    chunk.attempts + 1,
                    last_err_msg.as_deref(),
                )?;
            }
            db.get_batch_job(job_id)?
        };

        let _ = events_tx
            .send(AgentEvent::BatchProgress {
                job_id,
                status: summary.status.clone(),
                done_chunks: summary.done_chunks,
                total_chunks: summary.total_chunks,
                failed_chunks: summary.failed_chunks,
                current_label: Some(progress_label),
            })
            .await;

        if aborted_rl_or_cancel {
            break;
        }
    }

    let worker_status = if aborted_rl_or_cancel {
        "cancelled"
    } else if any_failed {
        "failed"
    } else {
        "completed"
    };
    {
        let db = ProjectDb::open(db_path)?;
        db.update_chat_session_telemetry(worker_session_id, worker_status, 0, 0, None, None)?;
    }
    let _ = events_tx
        .send(AgentEvent::Done {
            session_id: worker_session_id,
            run_id,
            final_text: String::new(),
            duration_ms: 0,
        })
        .await;
    Ok(())
}

fn covered_by_job(row: &EntryRow, runs: &BTreeSet<i64>, only_untranslated: bool) -> bool {
    (only_untranslated && !row.current_text.trim().is_empty())
        || row.pending_staged.iter().any(|s| {
            s.run_id.is_some_and(|id| runs.contains(&id))
                && !s.is_stale
                && s.qa_status != QaStatus::Error
                && !s.proposed_text.trim().is_empty()
        })
}

/// Validate the response against this attempt and verify what was actually staged.
/// MCP tools may have written some or all rows before the model returned its text.
fn stage_pipeline_reply(
    db: &mut ProjectDb,
    run_id: i64,
    active: &[EntryRow],
    text: &str,
    reason: &str,
) -> Result<Vec<(i64, String, String)>, AgentError> {
    let mut translations = HashMap::new();
    let mut duplicates = BTreeSet::new();
    let expected: BTreeSet<_> = active.iter().map(|e| e.id).collect();
    if let Ok(items) = extract_json_array(text) {
        for item in items {
            let Some(id) = item.get("id").and_then(|v| v.as_i64()) else {
                continue;
            };
            if !expected.contains(&id) {
                // An out-of-scope ID is never a write instruction.
                continue;
            }
            let value = item
                .get("text")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            if translations.insert(id, value).is_some() {
                duplicates.insert(id);
            }
        }
    }
    let edits: Vec<_> = active
        .iter()
        .filter_map(|e| {
            let text = translations.remove(&e.id)?;
            if duplicates.contains(&e.id) || text.trim().is_empty() {
                return None;
            }
            Some(StageEditInput {
                entry_id: e.id,
                proposed_text: text,
                expected_rev: Some(e.rev),
                reason: Some(reason.to_owned()),
            })
        })
        .collect();
    if !edits.is_empty() {
        db.stage_edits(Some(run_id), &edits)?;
    }
    let mut retry = Vec::new();
    for e in active {
        let row = db.get_entry(e.id)?;
        let staged = row.pending_staged.iter().find(|s| s.run_id == Some(run_id));
        let problem = match staged {
            Some(s) if s.is_stale || row.rev != e.rev => {
                "Строка изменилась во время перевода".to_string()
            }
            Some(s) if s.qa_status == QaStatus::Error => s
                .qa_issues
                .iter()
                .map(|i| format!("{}: {}", i.code.as_str(), i.message))
                .collect::<Vec<_>>()
                .join("; "),
            Some(s) if !s.proposed_text.trim().is_empty() => continue,
            _ if duplicates.contains(&e.id) => "Дубль ID. Верните один вариант.".to_string(),
            _ => "Перевод отсутствует. Верните непустой текст для этого ID.".to_string(),
        };
        retry.push((
            e.id,
            staged.map(|s| s.proposed_text.clone()).unwrap_or_default(),
            problem,
        ));
    }
    Ok(retry)
}

struct ReconcileReport {
    scene_counts: Vec<(Option<String>, usize)>,
    total_remaining: usize,
}

/// Проверяет, какие чанки файла уже покрыты переводами (`pending_staged` или `current_text`),
/// обновляет их статус на `done` и возвращает сводку оставшихся сцен и строк.
fn reconcile_file_chunks(
    db: &ProjectDb,
    chunks: &[BatchChunkRow],
    only_untranslated: bool,
    job_id: i64,
    run_id: i64,
) -> Result<ReconcileReport, AgentError> {
    let mut runs = db.batch_run_ids(job_id)?;
    runs.insert(run_id);
    let mut scene_counts: Vec<(Option<String>, usize)> = Vec::new();
    let mut total_remaining = 0usize;

    for ch in chunks {
        if ch.status == "done" {
            continue;
        }
        let mut remaining_in_chunk = 0usize;
        for &eid in &ch.entry_ids {
            if !covered_by_job(&db.get_entry(eid)?, &runs, only_untranslated) {
                remaining_in_chunk += 1;
            }
        }
        if remaining_in_chunk == 0 {
            db.update_batch_chunk(ch.id, "done", ch.attempts + 1, None)?;
        } else {
            total_remaining += remaining_in_chunk;
            if let Some(slot) = scene_counts
                .iter_mut()
                .find(|(sc, _)| *sc == ch.scene_label)
            {
                slot.1 += remaining_in_chunk;
            } else {
                scene_counts.push((ch.scene_label.clone(), remaining_in_chunk));
            }
        }
    }

    Ok(ReconcileReport {
        scene_counts,
        total_remaining,
    })
}

/// Воркер API в режиме `BatchMode::AutonomousAgent` (1 автономный агент на целый файл через MCP).
#[allow(clippy::too_many_arguments)]
async fn run_api_autonomous_file_worker(
    db_path: &Path,
    job_id: i64,
    run_id: i64,
    parent_session_id: Option<i64>,
    group: FileChunkGroup,
    endpoint: ApiEndpoint,
    api_key: Option<String>,
    model_name: String,
    target_lang: String,
    cfg: BatchConfig,
    context_limit: i64,
    events_tx: mpsc::Sender<AgentEvent>,
    cancel: CancellationToken,
    rate_limited: Arc<AtomicBool>,
) -> Result<(), AgentError> {
    const MAX_CONTINUATIONS: usize = 6;
    let first_chunk_id = group.chunks[0].id;
    let file_label = group.file_label.clone();

    let (worker_session_id, created_new, tm_filled) = {
        let mut db = ProjectDb::open(db_path)?;
        let (sid, is_new) = find_or_create_file_worker_session(
            &db,
            job_id,
            first_chunk_id,
            &file_label,
            parent_session_id,
            "builtin_api",
            Some(&endpoint.id),
            Some(&model_name),
            Some(context_limit),
        )?;
        let (tm_count, _) = if cfg.prefill_tm {
            prefill_exact_tm_for_file(
                &mut db,
                job_id,
                run_id,
                &group.chunks,
                cfg.only_untranslated,
            )?
        } else {
            (0, BTreeSet::new())
        };
        if tm_count > 0 {
            let _ = db.append_chat_message(
                sid,
                Some(run_id),
                "system",
                &format!(
                    "⚡ TM pre-fill: {tm_count} точных совпадений в `{file_label}` заполнено бесплатно из памяти переводов."
                ),
                None,
                None,
            );
        }
        (sid, is_new, tm_count)
    };

    if created_new {
        let _ = events_tx
            .send(AgentEvent::SubagentCreated {
                parent_session_id,
                child_session_id: worker_session_id,
                title: file_label.clone(),
            })
            .await;
    }

    let mcp = Arc::new(McpService::from_db_path(db_path.to_path_buf()));
    let mut prev_remaining = usize::MAX;
    let mut failed = false;
    let mut aborted = false;
    let mut last_err: Option<String> = None;

    for cont in 0..MAX_CONTINUATIONS {
        if cancel.is_cancelled() || rate_limited.load(Ordering::SeqCst) {
            aborted = true;
            break;
        }
        let (scene_summary, remaining, summary) = {
            let db = ProjectDb::open(db_path)?;
            let fresh_chunks: Vec<BatchChunkRow> = db
                .list_batch_chunks(job_id)?
                .into_iter()
                .filter(|c| c.file_id == group.file_id)
                .collect();
            let rep =
                reconcile_file_chunks(&db, &fresh_chunks, cfg.only_untranslated, job_id, run_id)?;
            let sum = db.get_batch_job(job_id)?;
            (rep.scene_counts, rep.total_remaining, sum)
        };
        let _ = events_tx
            .send(AgentEvent::BatchProgress {
                job_id,
                status: summary.status.clone(),
                done_chunks: summary.done_chunks,
                total_chunks: summary.total_chunks,
                failed_chunks: summary.failed_chunks,
                current_label: Some(file_label.clone()),
            })
            .await;

        if remaining == 0 {
            break;
        }
        if cont > 0 && remaining >= prev_remaining {
            // Агент не продвинулся за прошлый ход — выходим, чтобы не зациклиться.
            break;
        }
        prev_remaining = remaining;

        let prompt = build_autonomous_file_agent_prompt(
            &target_lang,
            group.file_id,
            &file_label,
            &scene_summary,
            remaining,
            tm_filled,
            cont > 0,
        );
        let run_cfg = AgentRunConfig {
            max_tool_turns: 80,
            context_limit: Some(context_limit),
            auto_compact_enabled: true,
            auto_compact_threshold_pct: 75,
        };
        let res = BuiltinApiDriver::run_chat_turn_with_config(
            db_path,
            mcp.clone(),
            endpoint.clone(),
            api_key.clone(),
            Some(model_name.clone()),
            worker_session_id,
            prompt,
            Vec::new(),
            None,
            run_cfg,
            crate::inbox::Inbox::default(),
            events_tx.clone(),
            cancel.clone(),
        )
        .await;

        match res {
            Ok(_) => {}
            Err(AgentError::Cancelled) => {
                aborted = true;
                break;
            }
            Err(AgentError::Ai(AiError::RateLimit(..))) => {
                rate_limited.store(true, Ordering::SeqCst);
                cancel.cancel();
                aborted = true;
                break;
            }
            Err(e) => {
                failed = true;
                last_err = Some(e.to_string());
                break;
            }
        }
    }

    // Финальная реконсиляция чанков файла
    let final_summary = {
        let db = ProjectDb::open(db_path)?;
        let fresh_chunks: Vec<BatchChunkRow> = db
            .list_batch_chunks(job_id)?
            .into_iter()
            .filter(|c| c.file_id == group.file_id)
            .collect();
        let rep = reconcile_file_chunks(&db, &fresh_chunks, cfg.only_untranslated, job_id, run_id)?;
        if !aborted && rep.total_remaining > 0 {
            failed = true;
            let err_msg = last_err
                .as_deref()
                .unwrap_or("Агент не перевёл все строки файла");
            for ch in db.list_batch_chunks(job_id)? {
                if ch.file_id == group.file_id && ch.status != "done" {
                    let _ = db.update_batch_chunk(ch.id, "failed", ch.attempts + 1, Some(err_msg));
                }
            }
        }
        let status = if aborted {
            "cancelled"
        } else if failed {
            "failed"
        } else {
            "completed"
        };
        db.update_chat_session_telemetry(worker_session_id, status, 0, 0, None, None)?;
        db.get_batch_job(job_id)?
    };
    let _ = events_tx
        .send(AgentEvent::BatchProgress {
            job_id,
            status: final_summary.status.clone(),
            done_chunks: final_summary.done_chunks,
            total_chunks: final_summary.total_chunks,
            failed_chunks: final_summary.failed_chunks,
            current_label: Some(file_label),
        })
        .await;
    Ok(())
}

/// Воркер внешнего CLI/ACP harness в режиме `BatchMode::AutonomousAgent`:
/// 1 долгоживущий CLI-процесс на целый файл через ReTR MCP (вместо рестарта каждые 35 строк!).
#[allow(clippy::too_many_arguments)]
async fn run_harness_autonomous_file_worker(
    db_path: &Path,
    job_id: i64,
    run_id: i64,
    parent_session_id: Option<i64>,
    group: FileChunkGroup,
    mcp: Arc<McpService>,
    profile: HarnessProfile,
    model_name: String,
    display_model: String,
    reasoning: Reasoning,
    target_lang: String,
    cfg: BatchConfig,
    events_tx: mpsc::Sender<AgentEvent>,
    cancel: CancellationToken,
    rate_limited: Arc<AtomicBool>,
    total_in: Arc<AtomicI64>,
    total_out: Arc<AtomicI64>,
) -> Result<(), AgentError> {
    const MAX_CONTINUATIONS: usize = 6;
    let first_chunk_id = group.chunks[0].id;
    let file_label = group.file_label.clone();

    let (worker_session_id, created_new, tm_filled, mut active_ext_sid) = {
        let mut db = ProjectDb::open(db_path)?;
        let ctx_lim = resolve_harness_model_context_limit(&profile, &model_name);
        let (sid, is_new) = find_or_create_file_worker_session(
            &db,
            job_id,
            first_chunk_id,
            &file_label,
            parent_session_id,
            profile.driver_kind.as_str(),
            Some(&profile.id),
            Some(&display_model),
            ctx_lim,
        )?;
        let ext_sid = db
            .get_cli_session(sid, &profile.id)?
            .map(|s| s.external_session_id);
        let (tm_count, _) = if cfg.prefill_tm {
            prefill_exact_tm_for_file(
                &mut db,
                job_id,
                run_id,
                &group.chunks,
                cfg.only_untranslated,
            )?
        } else {
            (0, BTreeSet::new())
        };
        if tm_count > 0 {
            let _ = db.append_chat_message(
                sid,
                Some(run_id),
                "system",
                &format!(
                    "⚡ TM pre-fill: {tm_count} точных совпадений в `{file_label}` заполнено бесплатно из памяти переводов."
                ),
                None,
                None,
            );
        }
        (sid, is_new, tm_count, ext_sid)
    };

    if created_new {
        let _ = events_tx
            .send(AgentEvent::SubagentCreated {
                parent_session_id,
                child_session_id: worker_session_id,
                title: file_label.clone(),
            })
            .await;
    }

    let mut prev_remaining = usize::MAX;
    let mut failed = false;
    let mut aborted = false;
    let mut last_err: Option<String> = None;

    for cont in 0..MAX_CONTINUATIONS {
        if cancel.is_cancelled() || rate_limited.load(Ordering::SeqCst) {
            aborted = true;
            break;
        }
        let (scene_summary, remaining, summary) = {
            let db = ProjectDb::open(db_path)?;
            let fresh_chunks: Vec<BatchChunkRow> = db
                .list_batch_chunks(job_id)?
                .into_iter()
                .filter(|c| c.file_id == group.file_id)
                .collect();
            let rep =
                reconcile_file_chunks(&db, &fresh_chunks, cfg.only_untranslated, job_id, run_id)?;
            let sum = db.get_batch_job(job_id)?;
            (rep.scene_counts, rep.total_remaining, sum)
        };
        let _ = events_tx
            .send(AgentEvent::BatchProgress {
                job_id,
                status: summary.status.clone(),
                done_chunks: summary.done_chunks,
                total_chunks: summary.total_chunks,
                failed_chunks: summary.failed_chunks,
                current_label: Some(file_label.clone()),
            })
            .await;

        if remaining == 0 {
            break;
        }
        if cont > 0 && remaining >= prev_remaining {
            break;
        }
        prev_remaining = remaining;

        let prompt = build_autonomous_file_agent_prompt(
            &target_lang,
            group.file_id,
            &file_label,
            &scene_summary,
            remaining,
            tm_filled,
            cont > 0,
        );
        {
            let db = ProjectDb::open(db_path)?;
            db.append_chat_message(worker_session_id, Some(run_id), "user", &prompt, None, None)?;
        }

        let res = ExternalHarnessRunner::run_single_prompt(
            db_path,
            mcp.clone(),
            &profile,
            if model_name.is_empty() {
                None
            } else {
                Some(model_name.as_str())
            },
            reasoning,
            worker_session_id,
            Some(run_id),
            active_ext_sid.as_deref(),
            &prompt,
            &events_tx,
            cancel.clone(),
        )
        .await;

        match res {
            Ok(out) => {
                if out.external_session_id.is_some() {
                    active_ext_sid = out.external_session_id.clone();
                }
                total_in.fetch_add(out.tokens_in, Ordering::SeqCst);
                total_out.fetch_add(out.tokens_out, Ordering::SeqCst);
                let db = ProjectDb::open(db_path)?;
                let tools_json = serde_json::to_string(&serde_json::json!({
                    "version": 2,
                    "duration_ms": out.duration_ms,
                    "model": display_model,
                    "blocks": out.timeline_blocks,
                }))
                .ok();
                db.append_chat_message(
                    worker_session_id,
                    Some(run_id),
                    "assistant",
                    &out.final_text,
                    tools_json.as_deref(),
                    None,
                )?;
                db.update_chat_session_telemetry(
                    worker_session_id,
                    "running",
                    out.tokens_in,
                    out.tokens_out,
                    out.context_used
                        .or((out.tokens_in > 0).then_some(out.tokens_in + out.tokens_out)),
                    None,
                )?;
                let _ = db.add_session_cache_read_tokens(worker_session_id, out.cache_read_tokens);
            }
            Err(AgentError::Cancelled) => {
                aborted = true;
                break;
            }
            Err(e) => {
                let msg = e.to_string();
                if classify_harness_error_code(&msg) == "E_RATE_LIMIT" {
                    rate_limited.store(true, Ordering::SeqCst);
                    cancel.cancel();
                    aborted = true;
                } else {
                    failed = true;
                }
                last_err = Some(msg);
                break;
            }
        }
    }

    let final_summary = {
        let db = ProjectDb::open(db_path)?;
        let fresh_chunks: Vec<BatchChunkRow> = db
            .list_batch_chunks(job_id)?
            .into_iter()
            .filter(|c| c.file_id == group.file_id)
            .collect();
        let rep = reconcile_file_chunks(&db, &fresh_chunks, cfg.only_untranslated, job_id, run_id)?;
        if !aborted && rep.total_remaining > 0 {
            failed = true;
            for ch in db.list_batch_chunks(job_id)? {
                if ch.file_id == group.file_id && ch.status != "done" {
                    let _ = db.update_batch_chunk(
                        ch.id,
                        "failed",
                        ch.attempts + 1,
                        last_err.as_deref(),
                    );
                }
            }
        }
        let status = if aborted {
            "cancelled"
        } else if failed {
            "failed"
        } else {
            "completed"
        };
        db.update_chat_session_telemetry(worker_session_id, status, 0, 0, None, None)?;
        db.get_batch_job(job_id)?
    };
    let _ = events_tx
        .send(AgentEvent::BatchProgress {
            job_id,
            status: final_summary.status.clone(),
            done_chunks: final_summary.done_chunks,
            total_chunks: final_summary.total_chunks,
            failed_chunks: final_summary.failed_chunks,
            current_label: Some(file_label),
        })
        .await;
    let _ = events_tx
        .send(AgentEvent::Done {
            session_id: worker_session_id,
            run_id,
            final_text: String::new(),
            duration_ms: 0,
        })
        .await;
    Ok(())
}

/// Воркер внешнего CLI/ACP harness в явном режиме `BatchMode::Pipeline`:
/// 1 файловая сессия воркера с переиспользованием `external_session_id` на протяжении файла.
#[allow(clippy::too_many_arguments)]
async fn run_harness_pipeline_file_worker(
    db_path: &Path,
    job_id: i64,
    run_id: i64,
    parent_session_id: Option<i64>,
    group: FileChunkGroup,
    mcp: Arc<McpService>,
    profile: HarnessProfile,
    model_name: String,
    display_model: String,
    reasoning: Reasoning,
    target_lang: String,
    cfg: BatchConfig,
    events_tx: mpsc::Sender<AgentEvent>,
    cancel: CancellationToken,
    rate_limited: Arc<AtomicBool>,
    total_in: Arc<AtomicI64>,
    total_out: Arc<AtomicI64>,
) -> Result<(), AgentError> {
    let first_chunk_id = group.chunks[0].id;
    let file_label = group.file_label.clone();

    let (worker_session_id, created_new, file_bible, tm_filled_ids, mut active_ext_sid) = {
        let mut db = ProjectDb::open(db_path)?;
        let ctx_lim = resolve_harness_model_context_limit(&profile, &model_name);
        let (sid, is_new) = find_or_create_file_worker_session(
            &db,
            job_id,
            first_chunk_id,
            &file_label,
            parent_session_id,
            profile.driver_kind.as_str(),
            Some(&profile.id),
            Some(&display_model),
            ctx_lim,
        )?;
        let ext_sid = db
            .get_cli_session(sid, &profile.id)?
            .map(|s| s.external_session_id);
        let (tm_count, tm_ids) = if cfg.prefill_tm {
            prefill_exact_tm_for_file(
                &mut db,
                job_id,
                run_id,
                &group.chunks,
                cfg.only_untranslated,
            )?
        } else {
            (0, BTreeSet::new())
        };
        let all_file_rows = load_file_entries_for_bible(&db, &group.chunks);
        let bible = filter_bible_for_entries(&db.get_bible()?, &all_file_rows);
        if tm_count > 0 {
            let _ = db.append_chat_message(
                sid,
                Some(run_id),
                "system",
                &format!(
                    "⚡ TM pre-fill: {tm_count} точных совпадений в `{file_label}` заполнено бесплатно из памяти переводов."
                ),
                None,
                None,
            );
        }
        (sid, is_new, bible, tm_ids, ext_sid)
    };

    if created_new {
        let _ = events_tx
            .send(AgentEvent::SubagentCreated {
                parent_session_id,
                child_session_id: worker_session_id,
                title: file_label.clone(),
            })
            .await;
    }

    let file_intro = build_pipeline_file_system_prompt(&target_lang, &file_label, &file_bible);
    let mut sent_intro = active_ext_sid.is_some();
    let mut any_failed = false;
    let mut aborted = false;

    for (chunk_idx, chunk) in group.chunks.iter().enumerate() {
        if chunk.status == "done" {
            continue;
        }
        if cancel.is_cancelled() || rate_limited.load(Ordering::SeqCst) {
            aborted = true;
            break;
        }

        let (entries, prev_window) = {
            let db = ProjectDb::open(db_path)?;
            db.update_batch_chunk(chunk.id, "running", chunk.attempts + 1, None)?;
            let previous = db.batch_run_ids(job_id)?;
            let mut rows = Vec::with_capacity(chunk.entry_ids.len());
            for &eid in &chunk.entry_ids {
                if tm_filled_ids.contains(&eid) {
                    continue;
                }
                let r = db.get_entry(eid)?;
                if !covered_by_job(&r, &previous, cfg.only_untranslated) {
                    rows.push(r);
                }
            }
            let prev = if !sent_intro {
                load_sliding_window(&db, chunk.file_id, rows.first(), 10)?
            } else {
                Vec::new()
            };
            (rows, prev)
        };

        let progress_label = format!(
            "{} · {}/{}",
            Path::new(&file_label)
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or(&file_label),
            chunk_idx + 1,
            group.chunks.len()
        );

        if entries.is_empty() {
            let summary = {
                let db = ProjectDb::open(db_path)?;
                db.update_batch_chunk(chunk.id, "done", chunk.attempts + 1, None)?;
                db.get_batch_job(job_id)?
            };
            let _ = events_tx
                .send(AgentEvent::BatchProgress {
                    job_id,
                    status: summary.status.clone(),
                    done_chunks: summary.done_chunks,
                    total_chunks: summary.total_chunks,
                    failed_chunks: summary.failed_chunks,
                    current_label: Some(progress_label),
                })
                .await;
            continue;
        }

        let mut active_entries = entries.clone();
        let mut qa_feedback: Vec<(i64, String, String)> = Vec::new();
        let mut chunk_ok = false;
        let mut last_err_msg: Option<String> = None;

        for attempt in 0..=cfg.max_qa_retries {
            if cancel.is_cancelled() || rate_limited.load(Ordering::SeqCst) {
                aborted = true;
                break;
            }
            let body = if attempt == 0 || qa_feedback.is_empty() {
                build_pipeline_batch_user_prompt(
                    chunk.scene_label.as_deref(),
                    &active_entries,
                    &prev_window,
                    &[],
                )
            } else {
                build_pipeline_qa_retry_prompt(&active_entries, &qa_feedback)
            };
            // Если прошлая сессия CLI не найдётся, новой нужно и вступление.
            let fresh_prompt = format!("{file_intro}\n{body}");
            let prompt = if sent_intro { &body } else { &fresh_prompt };
            {
                let db = ProjectDb::open(db_path)?;
                db.append_chat_message(
                    worker_session_id,
                    Some(run_id),
                    "user",
                    prompt,
                    None,
                    None,
                )?;
            }

            let out = match ExternalHarnessRunner::run_worker_prompt(
                db_path,
                mcp.clone(),
                &profile,
                if model_name.is_empty() {
                    None
                } else {
                    Some(model_name.as_str())
                },
                reasoning,
                worker_session_id,
                Some(run_id),
                active_ext_sid.as_deref(),
                prompt,
                &fresh_prompt,
                &events_tx,
                cancel.clone(),
            )
            .await
            {
                Ok(o) => o,
                Err(AgentError::Cancelled) => {
                    aborted = true;
                    break;
                }
                Err(e) => {
                    let msg = e.to_string();
                    if classify_harness_error_code(&msg) == "E_RATE_LIMIT" {
                        rate_limited.store(true, Ordering::SeqCst);
                        cancel.cancel();
                        aborted = true;
                    }
                    last_err_msg = Some(msg);
                    break;
                }
            };

            sent_intro = true;
            if out.external_session_id.is_some() {
                active_ext_sid = out.external_session_id.clone();
            }
            total_in.fetch_add(out.tokens_in, Ordering::SeqCst);
            total_out.fetch_add(out.tokens_out, Ordering::SeqCst);

            {
                let db = ProjectDb::open(db_path)?;
                db.append_chat_message(
                    worker_session_id,
                    Some(run_id),
                    "assistant",
                    &out.final_text,
                    None,
                    None,
                )?;
            }

            qa_feedback = {
                let mut db = ProjectDb::open(db_path)?;
                stage_pipeline_reply(
                    &mut db,
                    run_id,
                    &active_entries,
                    &out.final_text,
                    &format!("batch #{job_id} ({})", profile.id),
                )?
            };
            if qa_feedback.is_empty() {
                chunk_ok = true;
                break;
            }
            let missing: BTreeSet<_> = qa_feedback.iter().map(|(id, _, _)| *id).collect();
            last_err_msg = Some(format!(
                "Не переведены или не прошли QA: {}. ID: {:?}",
                missing.len(),
                missing
            ));
            if attempt < cfg.max_qa_retries {
                let db = ProjectDb::open(db_path)?;
                db.update_batch_chunk(
                    chunk.id,
                    "qa_retry",
                    chunk.attempts + 1 + i64::from(attempt),
                    last_err_msg.as_deref(),
                )?;
                active_entries.retain(|e| missing.contains(&e.id));
            }
        }

        let summary = {
            let db = ProjectDb::open(db_path)?;
            if aborted {
                db.update_batch_chunk(
                    chunk.id,
                    "pending",
                    chunk.attempts + 1,
                    last_err_msg.as_deref(),
                )?;
            } else if chunk_ok {
                db.update_batch_chunk(chunk.id, "done", chunk.attempts + 1, None)?;
            } else {
                any_failed = true;
                db.update_batch_chunk(
                    chunk.id,
                    "failed",
                    chunk.attempts + 1,
                    last_err_msg.as_deref(),
                )?;
            }
            db.get_batch_job(job_id)?
        };
        let _ = events_tx
            .send(AgentEvent::BatchProgress {
                job_id,
                status: summary.status.clone(),
                done_chunks: summary.done_chunks,
                total_chunks: summary.total_chunks,
                failed_chunks: summary.failed_chunks,
                current_label: Some(progress_label),
            })
            .await;
        if aborted {
            break;
        }
    }

    let status = if aborted {
        "cancelled"
    } else if any_failed {
        "failed"
    } else {
        "completed"
    };
    {
        let db = ProjectDb::open(db_path)?;
        db.update_chat_session_telemetry(worker_session_id, status, 0, 0, None, None)?;
    }
    let _ = events_tx
        .send(AgentEvent::Done {
            session_id: worker_session_id,
            run_id,
            final_text: String::new(),
            duration_ms: 0,
        })
        .await;
    Ok(())
}

fn filter_bible_for_entries(bible: &BibleSnapshot, entries: &[EntryRow]) -> BibleSnapshot {
    let speakers: BTreeSet<&str> = entries
        .iter()
        .filter_map(|e| e.speaker_tag.as_deref())
        .collect();
    let combined_lower = entries
        .iter()
        .map(|e| e.original_text.to_lowercase())
        .collect::<Vec<_>>()
        .join("\n");

    BibleSnapshot {
        style_rules_md: bible.style_rules_md.clone(),
        write_policy: bible.write_policy.clone(),
        characters: bible
            .characters
            .iter()
            .filter(|c| speakers.contains(c.tag.as_str()))
            .cloned()
            .collect(),
        glossary: bible
            .glossary
            .iter()
            .filter(|g| combined_lower.contains(&g.source_term.to_lowercase()))
            .cloned()
            .collect(),
    }
}

/// Загружает скользящее окно последних `count` переведённых строк файла перед `first_entry`,
/// учитывая как принятый `current_text`, так и свежие непринятые `pending_staged`!
fn load_sliding_window(
    db: &ProjectDb,
    file_id: i64,
    first_entry: Option<&EntryRow>,
    count: usize,
) -> Result<Vec<(Option<String>, String, String)>, AgentError> {
    let Some(first) = first_entry else {
        return Ok(Vec::new());
    };
    let file_entries = db.query_entries(&EntryFilter {
        file_id: Some(file_id),
        ..Default::default()
    })?;
    let prev: Vec<(Option<String>, String, String)> = file_entries
        .into_iter()
        .filter(|e| e.order_index < first.order_index)
        .filter_map(|e| {
            let tr = effective_entry_translation(&e)?.to_string();
            Some((e.speaker_tag, e.original_text, tr))
        })
        .rev()
        .take(count)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect();
    Ok(prev)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::builtin_driver::BuiltinApiDriver;
    use retr_mcp::McpService;
    use rpy_ai::{ApiProtocol, Reasoning};
    use std::sync::atomic::{AtomicUsize, Ordering as AtomicOrdering};
    use std::sync::{Arc, Mutex};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    #[tokio::test]
    async fn partial_pipeline_fails_then_resumes_only_missing_rows() {
        let dir = std::env::temp_dir().join(format!(
            "retr-partial-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let tl = dir.join("tl/russian");
        std::fs::create_dir_all(&tl).unwrap();
        std::fs::write(tl.join("script.rpy"),
            "translate russian start_1:\n    # s \"One\"\n    s \"\"\n\ntranslate russian start_2:\n    # s \"Two\"\n    s \"\"\n").unwrap();
        let path = dir.join("project.db");
        let mut db = ProjectDb::open(&path).unwrap();
        db.import_tl_dir(&tl, None).unwrap();
        let rows = db.query_entries(&EntryFilter::default()).unwrap();
        let (a, b) = (rows[0].id, rows[1].id);
        let run = db.start_agent_run("test", None, None).unwrap();
        for answer in [
            "[]".into(),
            format!(
                r#"[{{"id":{a},"text":"A"}},{{"id":{a},"text":"B"}},{{"id":999,"text":"unknown"}},{{"id":{b},"text":"  "}}]"#
            ),
        ] {
            assert_eq!(
                stage_pipeline_reply(&mut db, run, &rows, &answer, "test")
                    .unwrap()
                    .len(),
                2
            );
        }
        // Only the first row was staged by a tool. An empty textual reply does not complete the second.
        db.stage_edits(
            Some(run),
            &[StageEditInput {
                entry_id: a,
                proposed_text: "Первый".into(),
                expected_rev: Some(rows[0].rev),
                reason: None,
            }],
        )
        .unwrap();
        let missing = stage_pipeline_reply(&mut db, run, &rows, "tool response", "test").unwrap();
        assert_eq!(missing.len(), 1);
        assert_eq!(missing[0].0, b);
        db.reject_scope(&retr_project::RejectTarget::Entry { entry_id: a })
            .unwrap();
        let cfg = BatchConfig {
            max_qa_retries: 0,
            prefill_tm: false,
            ..Default::default()
        };
        let job = BatchEngine::create_job(&mut db, "builtin_api", Some("mock"), Some("test"), &cfg)
            .unwrap();
        let reply = |id, text| {
            let content = serde_json::json!([{"id":id,"text":text}]).to_string();
            format!(
                "data: {}\n\ndata: [DONE]\n\n",
                serde_json::json!({"choices":[{"delta":{"content":content}}]})
            )
        };
        let (url, _) = spawn_scripted_openai_server(vec![reply(a, "Один"), reply(b, "Два")]).await;
        let ep = ApiEndpoint {
            id: "mock".into(),
            name: "Mock".into(),
            protocol: ApiProtocol::OpenAiCompat,
            base_url: url,
            default_model: "test".into(),
            reasoning: Reasoning::Auto,
            max_concurrency: 1,
            request_delay_ms: 0,
            context_limit: None,
        };
        let (tx, _rx) = mpsc::channel(64);
        let first = BatchEngine::run_job(
            &path,
            job.id,
            None,
            ep.clone(),
            None,
            None,
            tx.clone(),
            CancellationToken::new(),
        )
        .await
        .unwrap();
        assert_eq!(
            (&*first.status, first.failed_chunks, first.done_chunks),
            ("failed", 1, 0)
        );
        let id = db.get_entry(a).unwrap().pending_staged[0].id;
        let second = BatchEngine::run_job(
            &path,
            job.id,
            None,
            ep,
            None,
            None,
            tx,
            CancellationToken::new(),
        )
        .await
        .unwrap();
        assert_eq!((&*second.status, second.done_chunks), ("completed", 1));
        let first_row = db.get_entry(a).unwrap();
        assert_eq!(first_row.pending_staged.len(), 1);
        assert_eq!(first_row.pending_staged[0].id, id);
        drop(db);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[tokio::test]
    async fn worker_failure_is_not_discarded() {
        let mut workers = JoinSet::new();
        workers.spawn(async { Err(AgentError::Other("worker".into())) });
        assert!(collect_workers(workers).await);
    }

    #[tokio::test]
    async fn autonomous_agent_partial_failure_resumes_and_ignores_unrelated_staged_edits() {
        let dir = std::env::temp_dir().join(format!(
            "retr-auto-partial-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let tl = dir.join("game/tl/russian");
        std::fs::create_dir_all(&tl).unwrap();
        std::fs::write(
            tl.join("script.rpy"),
            "translate russian ch1_1:\n    # s \"One\"\n    s \"\"\n\ntranslate russian ch1_2:\n    # s \"Two\"\n    s \"\"\n",
        )
        .unwrap();
        let db_path = dir.join(".retr/project.db");
        let (a, b, job_id) = {
            let mut db = ProjectDb::open(&db_path).unwrap();
            db.import_tl_dir(&tl, None).unwrap();
            let rows = db.query_entries(&EntryFilter::default()).unwrap();
            let (a, b) = (rows[0].id, rows[1].id);
            // Несвязанный более ранний run поставил staged-правку для b — батч не должен считать её своей.
            let unrelated_run = db.start_agent_run("chat", None, None).unwrap();
            db.stage_edits(
                Some(unrelated_run),
                &[StageEditInput {
                    entry_id: b,
                    proposed_text: "Старое несвязанное предложение".into(),
                    expected_rev: Some(rows[1].rev),
                    reason: None,
                }],
            )
            .unwrap();
            let job = BatchEngine::create_job(
                &mut db,
                "builtin_api",
                Some("mock"),
                Some("test-m"),
                &BatchConfig {
                    mode: BatchMode::AutonomousAgent,
                    prefill_tm: false,
                    ..Default::default()
                },
            )
            .unwrap();
            (a, b, job.id)
        };

        // Запуск 1: ход 1 ставит только `a`, ход 2 завершает текст, продолжение (cont=1) ничего не меняет -> failed!
        let stage_a = serde_json::json!({
            "edits": [{ "entry_id": a, "proposed_text": "Один" }]
        })
        .to_string();
        let r1_tool = format!(
            "data: {{\"choices\":[{{\"delta\":{{\"tool_calls\":[{{\"index\":0,\"id\":\"t1\",\"function\":{{\"name\":\"stage_edits\",\"arguments\":{}}}}}]}}}}]}}\n\ndata: [DONE]\n\n",
            serde_json::to_string(&stage_a).unwrap()
        );
        let r1_done = "data: {\"choices\":[{\"delta\":{\"content\":\"Переведена строка a.\"}}]}\n\ndata: [DONE]\n\n".to_string();
        let r1_cont_noop = "data: {\"choices\":[{\"delta\":{\"content\":\"Больше нечего переводить.\"}}]}\n\ndata: [DONE]\n\n".to_string();

        // Запуск 2 (resume): ставит оставшуюся `b` и завершается -> completed!
        let stage_b = serde_json::json!({
            "edits": [{ "entry_id": b, "proposed_text": "Два" }]
        })
        .to_string();
        let r2_tool = format!(
            "data: {{\"choices\":[{{\"delta\":{{\"tool_calls\":[{{\"index\":0,\"id\":\"t2\",\"function\":{{\"name\":\"stage_edits\",\"arguments\":{}}}}}]}}}}]}}\n\ndata: [DONE]\n\n",
            serde_json::to_string(&stage_b).unwrap()
        );
        let r2_done = "data: {\"choices\":[{\"delta\":{\"content\":\"Переведена строка b.\"}}]}\n\ndata: [DONE]\n\n".to_string();

        let (url, _) =
            spawn_scripted_openai_server(vec![r1_tool, r1_done, r1_cont_noop, r2_tool, r2_done])
                .await;
        let ep = ApiEndpoint {
            id: "mock".into(),
            name: "Mock".into(),
            protocol: ApiProtocol::OpenAiCompat,
            base_url: url,
            default_model: "test-m".into(),
            reasoning: Reasoning::Auto,
            max_concurrency: 1,
            request_delay_ms: 0,
            context_limit: Some(128_000),
        };
        let (tx, _rx) = mpsc::channel(64);

        let first = BatchEngine::run_job(
            &db_path,
            job_id,
            None,
            ep.clone(),
            None,
            None,
            tx.clone(),
            CancellationToken::new(),
        )
        .await
        .unwrap();
        assert_eq!(first.status, "failed");
        assert_eq!(first.done_chunks, 0);
        assert_eq!(first.failed_chunks, 1);

        let staged_a_id = ProjectDb::open(&db_path)
            .unwrap()
            .get_entry(a)
            .unwrap()
            .pending_staged[0]
            .id;

        let second = BatchEngine::run_job(
            &db_path,
            job_id,
            None,
            ep,
            None,
            None,
            tx,
            CancellationToken::new(),
        )
        .await
        .unwrap();
        assert_eq!(second.status, "completed");
        assert_eq!(second.done_chunks, 1);
        assert_eq!(second.failed_chunks, 0);

        let db = ProjectDb::open(&db_path).unwrap();
        let row_a = db.get_entry(a).unwrap();
        assert_eq!(row_a.pending_staged.len(), 1);
        assert_eq!(row_a.pending_staged[0].id, staged_a_id);
        let row_b = db.get_entry(b).unwrap();
        assert!(row_b
            .pending_staged
            .iter()
            .any(|s| s.proposed_text == "Два"));

        drop(db);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn finish_batch_preserves_cancelled_rate_limited_and_paused_statuses() {
        let dir = std::env::temp_dir().join(format!(
            "retr-finish-status-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let tl = dir.join("tl/russian");
        std::fs::create_dir_all(&tl).unwrap();
        std::fs::write(
            tl.join("script.rpy"),
            "translate russian s_1:\n    # s \"Hi\"\n    s \"\"\n",
        )
        .unwrap();
        let mut db = ProjectDb::open(&dir.join("project.db")).unwrap();
        db.import_tl_dir(&tl, None).unwrap();
        let job = BatchEngine::create_job(
            &mut db,
            "builtin_api",
            Some("mock"),
            Some("m"),
            &BatchConfig::default(),
        )
        .unwrap();

        assert_eq!(
            finish_batch(&db, job.id, false, true, false).unwrap(),
            "rate_limited"
        );
        assert_eq!(db.get_batch_job(job.id).unwrap().status, "rate_limited");

        db.update_batch_job_status(job.id, "running").unwrap();
        assert_eq!(
            finish_batch(&db, job.id, false, false, true).unwrap(),
            "paused"
        );
        assert_eq!(db.get_batch_job(job.id).unwrap().status, "paused");

        db.update_batch_job_status(job.id, "cancelled").unwrap();
        assert_eq!(
            finish_batch(&db, job.id, true, false, true).unwrap(),
            "cancelled"
        );
        assert_eq!(db.get_batch_job(job.id).unwrap().status, "cancelled");

        drop(db);
        std::fs::remove_dir_all(&dir).ok();
    }

    async fn spawn_scripted_openai_server(
        responses: Vec<String>,
    ) -> (String, Arc<Mutex<Vec<String>>>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let idx = Arc::new(AtomicUsize::new(0));
        let resps = Arc::new(responses);
        let captured = Arc::new(Mutex::new(Vec::new()));
        let captured_clone = captured.clone();
        tokio::spawn(async move {
            while let Ok((mut sock, _)) = listener.accept().await {
                let mut raw = Vec::with_capacity(16384);
                let mut tmp = [0u8; 8192];
                let mut expected_total: Option<usize> = None;
                loop {
                    let n = match sock.read(&mut tmp).await {
                        Ok(0) | Err(_) => break,
                        Ok(n) => n,
                    };
                    raw.extend_from_slice(&tmp[..n]);
                    if expected_total.is_none() {
                        if let Some(hdr_end) = raw.windows(4).position(|w| w == b"\r\n\r\n") {
                            let hdr_text = String::from_utf8_lossy(&raw[..hdr_end]);
                            let content_len = hdr_text
                                .lines()
                                .find_map(|l| {
                                    let (k, v) = l.split_once(':')?;
                                    k.trim()
                                        .eq_ignore_ascii_case("content-length")
                                        .then(|| v.trim().parse::<usize>().ok())
                                        .flatten()
                                })
                                .unwrap_or(0);
                            expected_total = Some(hdr_end + 4 + content_len);
                        }
                    }
                    if let Some(total) = expected_total {
                        if raw.len() >= total {
                            break;
                        }
                    }
                }
                let req_str = String::from_utf8_lossy(&raw).to_string();
                captured_clone.lock().unwrap().push(req_str);
                let i = idx.fetch_add(1, AtomicOrdering::SeqCst);
                let body = resps.get(i).cloned().unwrap_or_else(|| {
                    "data: {\"choices\":[{\"delta\":{\"content\":\"done\"}}]}\n\ndata: [DONE]\n\n"
                        .to_string()
                });
                let http = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    body.len(),
                    body
                );
                let _ = sock.write_all(http.as_bytes()).await;
                let _ = sock.shutdown().await;
            }
        });
        (format!("http://127.0.0.1:{}", addr.port()), captured)
    }

    #[tokio::test]
    async fn batch_engine_auto_retries_qa_error_and_logs_worker_transcript() {
        let dir = std::env::temp_dir().join(format!("retr-batch-e2e-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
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
        let db_path = dir.join(".retr/project.db");
        let (entry_id, job_id, parent_id) = {
            let mut db = ProjectDb::open(&db_path).unwrap();
            db.import_tl_dir(&tl_dir, None).unwrap();
            let entries = db.query_entries(&EntryFilter::default()).unwrap();
            let parent = db
                .create_chat_session(
                    "Main",
                    "main",
                    None,
                    None,
                    None,
                    Some("builtin_api"),
                    None,
                    None,
                )
                .unwrap();
            let job = BatchEngine::create_job(
                &mut db,
                "builtin_api",
                Some("mock"),
                Some("test-m"),
                &BatchConfig::default(),
            )
            .unwrap();
            (entries[0].id, job.id, parent.id)
        };

        let attempt1 = format!(
            "data: {{\"choices\":[{{\"delta\":{{\"content\":\"[{{\\\"id\\\":{entry_id},\\\"text\\\":\\\"Доброе утро!\\\"}}]\"}}}}]}}\n\ndata: [DONE]\n\n"
        );
        let attempt2 = format!(
            "data: {{\"choices\":[{{\"delta\":{{\"content\":\"[{{\\\"id\\\":{entry_id},\\\"text\\\":\\\"Доброе утро, [player]!\\\"}}]\"}}}}]}}\n\ndata: [DONE]\n\n"
        );
        let (url, _) = spawn_scripted_openai_server(vec![attempt1, attempt2]).await;

        let ep = ApiEndpoint {
            id: "mock".into(),
            name: "Mock".into(),
            protocol: ApiProtocol::OpenAiCompat,
            base_url: url,
            default_model: "test-m".into(),
            reasoning: Reasoning::Auto,
            max_concurrency: 1,
            request_delay_ms: 0,
            context_limit: None,
        };
        let (tx, _rx) = mpsc::channel(32);
        let summary = BatchEngine::run_job(
            &db_path,
            job_id,
            Some(parent_id),
            ep,
            None,
            None,
            tx,
            CancellationToken::new(),
        )
        .await
        .unwrap();

        assert_eq!(summary.status, "completed");
        assert_eq!(summary.done_chunks, 1);

        let db = ProjectDb::open(&db_path).unwrap();
        let row = db.get_entry(entry_id).unwrap();
        assert_eq!(row.pending_staged.len(), 1);
        assert_eq!(
            row.pending_staged[0].proposed_text,
            "Доброе утро, [player]!"
        );
        assert_eq!(row.pending_staged[0].qa_status, QaStatus::Ok);

        let sessions = db.list_chat_sessions().unwrap();
        let workers: Vec<_> = sessions
            .iter()
            .filter(|s| s.kind == "batch_worker")
            .collect();
        assert_eq!(workers.len(), 1);
        assert_eq!(workers[0].title, "script.rpy");
        assert_eq!(workers[0].parent_session_id, Some(parent_id));
        assert_eq!(db.list_chat_messages(workers[0].id).unwrap().len(), 4);

        std::fs::remove_dir_all(&dir).ok();
    }

    #[tokio::test]
    async fn pipeline_reuses_single_file_worker_with_kv_cache_and_tm_prefill() {
        let dir = std::env::temp_dir().join(format!("retr-batch-v2-kv-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let tl_dir = dir.join("game/tl/russian");
        std::fs::create_dir_all(&tl_dir).unwrap();
        // 3 строки в двух сценах одного файла + 1 уже переведённая строка для TM exact match
        std::fs::write(
            tl_dir.join("day1.rpy"),
            r#"translate russian tm_seed_00000001:
    # s "Save Game"
    s "Сохранить игру"

translate russian scene_a_a1b2c3d4:
    # s "Save Game"
    s ""

translate russian scene_a_b2c3d4e5:
    # s "Welcome home!"
    s ""

translate russian scene_b_c3d4e5f6:
    # s "Ready to go?"
    s ""
"#,
        )
        .unwrap();
        let db_path = dir.join(".retr/project.db");
        let (e_tm, e_a2, e_b1, job_id) = {
            let mut db = ProjectDb::open(&db_path).unwrap();
            db.import_tl_dir(&tl_dir, None).unwrap();
            let all = db.query_entries(&EntryFilter::default()).unwrap();
            // Обновляем первую строку как approved, чтобы TM exact её находил
            db.update_entry_text(all[0].id, "Сохранить игру", Some(ReviewStatus::Approved))
                .unwrap();
            let job = BatchEngine::create_job(
                &mut db,
                "builtin_api",
                Some("mock"),
                Some("test-m"),
                &BatchConfig {
                    mode: BatchMode::Pipeline,
                    prefill_tm: true,
                    ..Default::default()
                },
            )
            .unwrap();
            (all[1].id, all[2].id, all[3].id, job.id)
        };

        // Должно быть ровно 2 LLM-запроса (scene_a без TM-строки + scene_b), и в 2-м запросе должна быть история 1-го!
        let r1 = format!(
            "data: {{\"choices\":[{{\"delta\":{{\"content\":\"[{{\\\"id\\\":{e_a2},\\\"text\\\":\\\"Добро пожаловать домой!\\\"}}]\"}}}}]}}\n\ndata: [DONE]\n\n"
        );
        let r2 = format!(
            "data: {{\"choices\":[{{\"delta\":{{\"content\":\"[{{\\\"id\\\":{e_b1},\\\"text\\\":\\\"Готов идти?\\\"}}]\"}}}}]}}\n\ndata: [DONE]\n\n"
        );
        let (url, captured) = spawn_scripted_openai_server(vec![r1, r2]).await;

        let ep = ApiEndpoint {
            id: "mock".into(),
            name: "Mock".into(),
            protocol: ApiProtocol::OpenAiCompat,
            base_url: url,
            default_model: "test-m".into(),
            reasoning: Reasoning::Auto,
            max_concurrency: 2,
            request_delay_ms: 0,
            context_limit: Some(128_000),
        };
        let (tx, _rx) = mpsc::channel(64);
        let summary = BatchEngine::run_job(
            &db_path,
            job_id,
            None,
            ep,
            None,
            None,
            tx,
            CancellationToken::new(),
        )
        .await
        .unwrap();

        assert_eq!(summary.status, "completed");
        assert_eq!(summary.done_chunks, 2);

        // Проверяем: ровно 1 воркер-сессия на файл `day1.rpy` (а не 2 по числу чанков!)
        let db = ProjectDb::open(&db_path).unwrap();
        let workers: Vec<_> = db
            .list_chat_sessions()
            .unwrap()
            .into_iter()
            .filter(|s| s.kind == "batch_worker")
            .collect();
        assert_eq!(workers.len(), 1);
        assert_eq!(workers[0].title, "day1.rpy");

        // TM-строка заполнена бесплатно, без отправки в LLM
        let row_tm = db.get_entry(e_tm).unwrap();
        assert_eq!(row_tm.pending_staged[0].proposed_text, "Сохранить игру");
        assert!(row_tm.pending_staged[0]
            .reason
            .as_deref()
            .unwrap_or("")
            .contains("TM exact"));

        // Проверяем мульти-ходовой KV-кэш: 2-й запрос содержит ответ 1-го хода в истории!
        let reqs = captured.lock().unwrap();
        assert_eq!(reqs.len(), 2);
        assert!(reqs[1].contains("Добро пожаловать домой!"));
        assert!(!reqs[0].contains(&format!("id={e_tm}")));

        std::fs::remove_dir_all(&dir).ok();
    }

    #[tokio::test]
    async fn autonomous_agent_mode_translates_file_via_mcp_and_reconciles_chunks() {
        let dir = std::env::temp_dir().join(format!("retr-batch-v2-agent-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let tl_dir = dir.join("game/tl/russian");
        std::fs::create_dir_all(&tl_dir).unwrap();
        std::fs::write(
            tl_dir.join("chapter1.rpy"),
            "translate russian ch1_1:\n    # s \"Let's go!\"\n    s \"\"\n",
        )
        .unwrap();
        let db_path = dir.join(".retr/project.db");
        let (entry_id, job_id) = {
            let mut db = ProjectDb::open(&db_path).unwrap();
            db.import_tl_dir(&tl_dir, None).unwrap();
            let entries = db.query_entries(&EntryFilter::default()).unwrap();
            let job = BatchEngine::create_job(
                &mut db,
                "builtin_api",
                Some("mock"),
                Some("test-m"),
                &BatchConfig {
                    mode: BatchMode::AutonomousAgent,
                    prefill_tm: false,
                    ..Default::default()
                },
            )
            .unwrap();
            (entries[0].id, job.id)
        };

        // Ход 1: автономный агент вызывает `stage_edits`. Ход 2: отчитывается о завершении файла.
        let stage_args = serde_json::json!({
            "edits": [{ "entry_id": entry_id, "proposed_text": "Пошли!" }]
        })
        .to_string();
        let step1 = format!(
            "data: {{\"choices\":[{{\"delta\":{{\"tool_calls\":[{{\"index\":0,\"id\":\"t1\",\"function\":{{\"name\":\"stage_edits\",\"arguments\":{}}}}}]}}}}]}}\n\ndata: [DONE]\n\n",
            serde_json::to_string(&stage_args).unwrap()
        );
        let step2 = "data: {\"choices\":[{\"delta\":{\"content\":\"Файл chapter1.rpy полностью переведён.\"}}]}\n\ndata: [DONE]\n\n".to_string();
        let (url, _) = spawn_scripted_openai_server(vec![step1, step2]).await;

        let ep = ApiEndpoint {
            id: "mock".into(),
            name: "Mock".into(),
            protocol: ApiProtocol::OpenAiCompat,
            base_url: url,
            default_model: "test-m".into(),
            reasoning: Reasoning::Auto,
            max_concurrency: 1,
            request_delay_ms: 0,
            context_limit: Some(128_000),
        };
        let (tx, _rx) = mpsc::channel(32);
        let summary = BatchEngine::run_job(
            &db_path,
            job_id,
            None,
            ep,
            None,
            None,
            tx,
            CancellationToken::new(),
        )
        .await
        .unwrap();

        assert_eq!(summary.status, "completed");
        assert_eq!(summary.done_chunks, 1);

        let db = ProjectDb::open(&db_path).unwrap();
        let row = db.get_entry(entry_id).unwrap();
        assert_eq!(row.pending_staged[0].proposed_text, "Пошли!");

        std::fs::remove_dir_all(&dir).ok();
    }

    #[tokio::test]
    async fn builtin_driver_runs_mcp_tool_loop_and_persists_chat() {
        let dir = std::env::temp_dir().join(format!("retr-agent-chat-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let tl_dir = dir.join("game/tl/russian");
        std::fs::create_dir_all(&tl_dir).unwrap();
        std::fs::write(
            tl_dir.join("script.rpy"),
            "translate russian start_1:\n    # s \"Hello\"\n    s \"\"\n",
        )
        .unwrap();
        let db_path = dir.join(".retr/project.db");
        let session_id = {
            let mut db = ProjectDb::open(&db_path).unwrap();
            db.import_tl_dir(&tl_dir, None).unwrap();
            db.create_chat_session(
                "Chat",
                "main",
                None,
                None,
                None,
                Some("builtin_api"),
                None,
                None,
            )
            .unwrap()
            .id
        };

        let step1 = "data: {\"choices\":[{\"delta\":{\"tool_calls\":[{\"index\":0,\"id\":\"c1\",\"function\":{\"name\":\"project_overview\",\"arguments\":\"{}\"}}]}}]}\n\ndata: [DONE]\n\n".to_string();
        let step2 = "data: {\"choices\":[{\"delta\":{\"content\":\"В проекте 1 строка.\"}}],\"usage\":{\"prompt_tokens\":40,\"completion_tokens\":10}}\n\ndata: [DONE]\n\n".to_string();
        let (url, _) = spawn_scripted_openai_server(vec![step1, step2]).await;

        let ep = ApiEndpoint {
            id: "mock".into(),
            name: "Mock".into(),
            protocol: ApiProtocol::OpenAiCompat,
            base_url: url,
            default_model: "test-m".into(),
            reasoning: Reasoning::Auto,
            max_concurrency: 1,
            request_delay_ms: 0,
            context_limit: None,
        };
        let mcp = Arc::new(McpService::from_db_path(db_path.clone()));
        let (tx, _rx) = mpsc::channel(32);

        let reply = BuiltinApiDriver::run_chat_turn(
            &db_path,
            mcp,
            ep,
            None,
            None,
            session_id,
            "Сколько строк в проекте?".into(),
            Vec::new(),
            tx,
            CancellationToken::new(),
        )
        .await
        .unwrap();

        assert_eq!(reply, "В проекте 1 строка.");
        let db = ProjectDb::open(&db_path).unwrap();
        let msgs = db.list_chat_messages(session_id).unwrap();
        assert_eq!(msgs.len(), 2);
        assert_eq!(msgs[1].content, "В проекте 1 строка.");
        assert!(msgs[1]
            .tool_calls_json
            .as_deref()
            .unwrap()
            .contains("project_overview"));

        std::fs::remove_dir_all(&dir).ok();
    }

    #[tokio::test]
    async fn builtin_driver_reads_messages_between_steps() {
        let dir = std::env::temp_dir().join(format!("retr-agent-inbox-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let db_path = dir.join("project.db");
        let db = ProjectDb::open(&db_path).unwrap();
        let chat = db
            .create_chat_session("t", "main", None, None, None, None, None, None)
            .unwrap()
            .id;
        let call = |id: &str| {
            format!("data: {{\"choices\":[{{\"delta\":{{\"tool_calls\":[{{\"index\":0,\"id\":\"{id}\",\"function\":{{\"name\":\"get_bible\",\"arguments\":\"{{}}\"}}}}]}}}}]}}\n\ndata: [DONE]\n\n")
        };
        let end = "data: {\"choices\":[{\"delta\":{\"content\":\"Учёл.\"}}]}\n\ndata: [DONE]\n\n";
        let (url, bodies) = spawn_scripted_openai_server(vec![call("c1"), end.to_string()]).await;
        let ep = ApiEndpoint {
            id: "mock".into(),
            name: "Mock".into(),
            protocol: ApiProtocol::OpenAiCompat,
            base_url: url,
            default_model: "test-m".into(),
            reasoning: Reasoning::Auto,
            max_concurrency: 1,
            request_delay_ms: 0,
            context_limit: None,
        };
        let inbox = crate::inbox::Inbox::open(crate::inbox::Delivery::Step);
        inbox.push(crate::inbox::QueuedMessage {
            id: "card".into(),
            text: "УТОЧНЕНИЕ".into(),
            attachments: Vec::new(),
        });
        let (tx, mut rx) = mpsc::channel(64);
        let reply = BuiltinApiDriver::run_chat_turn_with_config(
            &db_path,
            Arc::new(McpService::from_db_path(db_path.clone())),
            ep,
            None,
            None,
            chat,
            "ЗАДАНИЕ".into(),
            Vec::new(),
            None,
            AgentRunConfig::default(),
            inbox,
            tx,
            CancellationToken::new(),
        )
        .await
        .unwrap();
        assert_eq!(reply, "Учёл.");
        {
            let bodies = bodies.lock().unwrap();
            assert!(!bodies[0].contains("УТОЧНЕНИЕ") && bodies[1].contains("УТОЧНЕНИЕ"));
        }

        let rows = db.list_chat_messages(chat).unwrap();
        let roles: Vec<_> = rows.iter().map(|m| m.role.as_str()).collect();
        assert_eq!(roles, ["user", "assistant", "user", "assistant"]);
        assert!(rows[1]
            .tool_calls_json
            .as_ref()
            .unwrap()
            .contains("get_bible"));
        assert!(!rows[3]
            .tool_calls_json
            .as_ref()
            .unwrap()
            .contains("get_bible"));

        let mut read = None;
        while let Some(ev) = rx.recv().await {
            if let AgentEvent::MessagesRead { ids, messages, .. } = ev {
                read = Some((ids, messages));
            }
        }
        let (ids, messages) = read.unwrap();
        assert_eq!(ids, ["card"]);
        assert_eq!(messages, rows[1..3]);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[tokio::test]
    async fn builtin_driver_rejects_empty_sse_response_without_saving_assistant_bubble() {
        let dir = std::env::temp_dir().join(format!("retr-agent-empty-sse-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let tl_dir = dir.join("game/tl/russian");
        std::fs::create_dir_all(&tl_dir).unwrap();
        std::fs::write(
            tl_dir.join("script.rpy"),
            "translate russian start_1:\n    # s \"Hello\"\n    s \"\"\n",
        )
        .unwrap();
        let db_path = dir.join(".retr/project.db");
        let session_id = {
            let mut db = ProjectDb::open(&db_path).unwrap();
            db.import_tl_dir(&tl_dir, None).unwrap();
            db.create_chat_session(
                "Chat",
                "main",
                None,
                None,
                None,
                Some("builtin_api"),
                None,
                None,
            )
            .unwrap()
            .id
        };

        let empty_sse =
            "data: {\"choices\":[{\"delta\":{\"content\":\"\"}}]}\n\ndata: [DONE]\n\n".to_string();
        let (url, _) = spawn_scripted_openai_server(vec![empty_sse]).await;
        let ep = ApiEndpoint {
            id: "mock".into(),
            name: "Mock".into(),
            protocol: ApiProtocol::OpenAiCompat,
            base_url: url,
            default_model: "test-m".into(),
            reasoning: Reasoning::Auto,
            max_concurrency: 1,
            request_delay_ms: 0,
            context_limit: None,
        };
        let mcp = Arc::new(McpService::from_db_path(db_path.clone()));
        let (tx, mut rx) = mpsc::channel(32);
        let res = BuiltinApiDriver::run_chat_turn(
            &db_path,
            mcp,
            ep,
            None,
            None,
            session_id,
            "Привет".into(),
            Vec::new(),
            tx,
            CancellationToken::new(),
        )
        .await;
        assert!(res.is_err(), "empty SSE must be treated as an error");
        let mut saw_blocked = false;
        while let Ok(ev) = rx.try_recv() {
            if let AgentEvent::Error { code, .. } = ev {
                if code == "E_BLOCKED" {
                    saw_blocked = true;
                }
            }
        }
        assert!(saw_blocked, "empty response error must use E_BLOCKED");

        let db = ProjectDb::open(&db_path).unwrap();
        let msgs = db.list_chat_messages(session_id).unwrap();
        assert_eq!(msgs.len(), 1, "empty assistant bubble must not be saved");
        assert_eq!(msgs[0].role, "user");

        std::fs::remove_dir_all(&dir).ok();
    }
}
