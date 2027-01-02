//! Типы данных проектной БД ReTR.

use std::collections::BTreeMap;

use retr_qa::{BlockKind, GlossaryTerm, QaIssue, QaStatus};
use serde::{Deserialize, Serialize};

/// Статус литературной вычитки (`entries.review_status`).
/// Строго отделён от технического `qa_status`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReviewStatus {
    Untranslated,
    Draft,
    AiReviewed,
    Approved,
}

impl ReviewStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            ReviewStatus::Untranslated => "untranslated",
            ReviewStatus::Draft => "draft",
            ReviewStatus::AiReviewed => "ai_reviewed",
            ReviewStatus::Approved => "approved",
        }
    }

    pub fn parse(s: &str) -> Self {
        match s {
            "draft" => ReviewStatus::Draft,
            "ai_reviewed" => ReviewStatus::AiReviewed,
            "approved" => ReviewStatus::Approved,
            _ => ReviewStatus::Untranslated,
        }
    }
}

/// Политика записи в Библию перевода для агентов.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BibleWritePolicy {
    Checkpoint,
    ReadOnly,
}

impl BibleWritePolicy {
    pub fn as_str(self) -> &'static str {
        match self {
            BibleWritePolicy::Checkpoint => "checkpoint",
            BibleWritePolicy::ReadOnly => "read_only",
        }
    }

    pub fn parse(s: &str) -> Self {
        match s {
            "read_only" => BibleWritePolicy::ReadOnly,
            _ => BibleWritePolicy::Checkpoint,
        }
    }
}

/// Контекст одной строки из `context.json` (ремарки Ren'Py).
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct EntryContext {
    #[serde(default)]
    pub source_file: Option<String>,
    #[serde(default)]
    pub line: Option<u32>,
    #[serde(default)]
    pub scene_label: Option<String>,
    #[serde(default)]
    pub block_kind: Option<String>,
    #[serde(default)]
    pub speaker_tag: Option<String>,
    #[serde(default)]
    pub speaker_attrs: Vec<String>,
    #[serde(default)]
    pub stage_directions: Vec<String>,
}

/// Персонаж из `context.json`.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ContextCharacter {
    pub tag: String,
    pub original_name: String,
    #[serde(default)]
    pub source_file: Option<String>,
}

/// Структура `.retr/cache/context.json`, создаваемого `retr-unrpyc --context-out`.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ContextFile {
    #[serde(default)]
    pub version: u32,
    #[serde(default)]
    pub lang: String,
    #[serde(default)]
    pub characters: Vec<ContextCharacter>,
    #[serde(default)]
    pub entries: BTreeMap<String, EntryContext>,
    #[serde(default)]
    pub strings: BTreeMap<String, EntryContext>,
}

/// Сводная статистика по проекту.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ProjectOverview {
    /// Код языка оригинала. Пусто: его определяет модель.
    pub source_lang: String,
    pub target_lang: String,
    pub files_count: usize,
    pub dirty_files_count: usize,
    pub total_entries: usize,
    pub untranslated_count: usize,
    pub draft_count: usize,
    pub ai_reviewed_count: usize,
    pub approved_count: usize,
    pub pending_staged_count: usize,
    pub conflict_staged_count: usize,
    pub qa_warning_count: usize,
    pub qa_error_count: usize,
    pub characters_count: usize,
    pub glossary_count: usize,
    pub progress: LineProgress,
}

/// Непересекающееся разбиение строк по состоянию, для полосок прогресса.
/// Строка с непринятым предложением считается только в `staged`, остальные по своему статусу.
/// Строк, которых больше нет на диске, здесь нет: сумма всегда равна `total_entries`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LineProgress {
    pub staged: usize,
    pub untranslated: usize,
    pub draft: usize,
    pub approved: usize,
}

impl std::ops::AddAssign for LineProgress {
    fn add_assign(&mut self, other: Self) {
        self.staged += other.staged;
        self.untranslated += other.untranslated;
        self.draft += other.draft;
        self.approved += other.approved;
    }
}

/// Сводка по одному файлу в `game/tl/<lang>/`.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct FileSummary {
    pub id: i64,
    pub rel_tl_path: String,
    pub source_rpy_path: Option<String>,
    pub disk_sha256: String,
    pub dirty_export: bool,
    pub total_entries: usize,
    pub untranslated_count: usize,
    pub pending_staged_count: usize,
    pub qa_issue_count: usize,
    pub progress: LineProgress,
}

/// Сводка по сцене (`label`) внутри файла.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SceneSummary {
    pub file_id: i64,
    pub rel_tl_path: String,
    pub scene_label: Option<String>,
    pub total_entries: usize,
    pub untranslated_count: usize,
    pub pending_staged_count: usize,
    pub qa_issue_count: usize,
    pub progress: LineProgress,
}

/// Предложенная правка из `staged_edits`.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct StagedEditRow {
    pub id: i64,
    pub entry_id: i64,
    pub run_id: Option<i64>,
    pub base_rev: i64,
    pub is_stale: bool,
    pub proposed_text: String,
    pub reason: Option<String>,
    pub qa_status: QaStatus,
    pub qa_issues: Vec<QaIssue>,
    pub state: String,
    pub created_at: i64,
}

/// Рабочая строка перевода (`entries`) + её активные `pending` кандидаты.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct EntryRow {
    pub id: i64,
    pub file_id: i64,
    pub order_index: i64,
    pub tl_id: Option<String>,
    pub block_kind: BlockKind,
    pub scene_label: Option<String>,
    pub speaker_tag: Option<String>,
    pub original_text: String,
    pub current_text: String,
    pub rev: i64,
    pub context: Option<EntryContext>,
    pub review_status: ReviewStatus,
    pub qa_status: QaStatus,
    pub qa_issues: Vec<QaIssue>,
    pub bookmarked: bool,
    /// Блока этой строки больше нет в `tl/*.rpy`: перевод хранится в БД, но на диск не пишется.
    #[serde(default)]
    pub missing_on_disk: bool,
    pub updated_at: i64,
    pub pending_staged: Vec<StagedEditRow>,
}

/// Входной элемент для `stage_edits`.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct StageEditInput {
    pub entry_id: i64,
    pub proposed_text: String,
    /// `entries.rev` на момент чтения (`last_read_rev` из MCP-сессии или явно переданный).
    /// Если `None`, берётся текущий `entries.rev` (без детекта гонки).
    pub expected_rev: Option<i64>,
    pub reason: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct StageEditOutcome {
    pub staged_id: i64,
    pub entry_id: i64,
    pub base_rev: i64,
    pub current_rev: i64,
    pub is_stale: bool,
    pub superseded_previous: usize,
    pub qa_status: QaStatus,
    pub qa_issues: Vec<QaIssue>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct StageEditsReport {
    pub outcomes: Vec<StageEditOutcome>,
    pub error_count: usize,
    pub warning_count: usize,
    pub stale_count: usize,
}

/// Область массового мерджа (`accept_scope`).
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum MergeScope {
    Scene {
        file_id: i64,
        scene_label: Option<String>,
    },
    File {
        file_id: i64,
    },
    StagedIds {
        staged_ids: Vec<i64>,
    },
    All,
}

/// Цель отклонения правок (`reject_scope`).
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum RejectTarget {
    StagedId {
        staged_id: i64,
    },
    StagedIds {
        staged_ids: Vec<i64>,
    },
    Entry {
        entry_id: i64,
    },
    Scene {
        file_id: i64,
        scene_label: Option<String>,
    },
    File {
        file_id: i64,
    },
    All,
}

/// Результат мерджа (`accept_single` / `accept_scope`).
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct MergeReport {
    pub checkpoint_id: Option<i64>,
    pub accepted_count: usize,
    pub skipped_conflicts: usize,
    pub skipped_competing: usize,
    pub skipped_qa: usize,
}

/// Карточка персонажа в Библии перевода.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CharacterCard {
    pub tag: String,
    pub original_name: String,
    pub translated_name: String,
    #[serde(default)]
    pub gender: Option<String>,
    #[serde(default)]
    pub speech_style: Option<String>,
    #[serde(default)]
    pub addressing: BTreeMap<String, String>,
    #[serde(default)]
    pub notes: Option<String>,
}

/// Входные данные для добавления/обновления термина глоссария.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GlossaryTermInput {
    pub source_term: String,
    pub target_term: String,
    #[serde(default)]
    pub case_sensitive: bool,
    #[serde(default)]
    pub forbidden: Vec<String>,
    #[serde(default)]
    pub notes: Option<String>,
}

/// Запись глоссария в БД.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GlossaryEntry {
    pub id: i64,
    pub source_term: String,
    pub target_term: String,
    pub case_sensitive: bool,
    pub forbidden: Vec<String>,
    pub notes: Option<String>,
}

impl From<&GlossaryEntry> for GlossaryTerm {
    fn from(g: &GlossaryEntry) -> Self {
        Self {
            source_term: g.source_term.clone(),
            target_term: g.target_term.clone(),
            case_sensitive: g.case_sensitive,
            forbidden: g.forbidden.clone(),
        }
    }
}

/// Полный снимок Библии перевода.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct BibleSnapshot {
    pub style_rules_md: String,
    pub write_policy: String,
    pub characters: Vec<CharacterCard>,
    pub glossary: Vec<GlossaryEntry>,
}

/// Операция создания, обновления или переименования карточки персонажа в пакетном сохранении Библии.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CharacterSaveItem {
    #[serde(default)]
    pub previous_tag: Option<String>,
    pub card: CharacterCard,
}

/// Операция создания, обновления или переименования термина глоссария в пакетном сохранении Библии.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GlossarySaveItem {
    #[serde(default)]
    pub previous_source_term: Option<String>,
    pub term: GlossaryTermInput,
}

/// Атомарный пакет изменений Библии (персонажи, глоссарий, правила стиля).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct BibleSaveBatch {
    #[serde(default)]
    pub characters: Vec<CharacterSaveItem>,
    #[serde(default)]
    pub glossary: Vec<GlossarySaveItem>,
    #[serde(default)]
    pub style_rules_md: Option<String>,
}

/// Чекпоинт в истории откатов.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CheckpointRow {
    pub id: i64,
    pub kind: String,
    pub label: String,
    pub run_id: Option<i64>,
    pub items_count: usize,
    pub created_at: i64,
}

/// Совпадение из Translation Memory.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TmMatch {
    pub original_text: String,
    pub translated_text: String,
    pub hits: i64,
}

/// Фильтр выборки строк.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct EntryFilter {
    pub file_id: Option<i64>,
    pub scene_label: Option<String>,
    #[serde(default)]
    pub scene_label_is_null: bool,
    pub speaker_tag: Option<String>,
    pub review_status: Option<ReviewStatus>,
    pub only_staged: bool,
    pub only_conflicts: bool,
    pub only_qa_issues: bool,
    pub only_bookmarked: bool,
    /// Скрыть строки, которых больше нет в файлах на диске.
    #[serde(default)]
    pub exclude_missing: bool,
    pub offset: Option<usize>,
    pub limit: Option<usize>,
}

/// Отчёт импорта `game/tl/<lang>/`.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ImportReport {
    pub files_scanned: usize,
    pub files_updated: usize,
    pub entries_inserted: usize,
    pub entries_updated: usize,
    pub characters_seeded: usize,
    /// Файлы, у которых одновременно есть несинхронизированные локальные правки в БД
    /// и внешние изменения на диске — импорт их пропустил, сохранив локальные правки.
    #[serde(default)]
    pub conflicts: Vec<String>,
    /// Файлы не в UTF-8: импорт их пропустил, чтобы не испортить содержимое.
    #[serde(default)]
    pub encoding_errors: Vec<String>,
    /// Сколько строк впервые помечено как исчезнувшие из файлов на диске.
    #[serde(default)]
    pub entries_missing: usize,
}

/// Причина пропуска реплики при экспорте в `game/tl/<lang>/*.rpy`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExportSkipReason {
    NotFound,
    Ambiguous,
}

/// Пропущенная (несопоставленная) реплика при экспорте файла.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExportSkippedEntry {
    pub file_id: i64,
    pub rel_tl_path: String,
    pub entry_id: i64,
    pub order_index: i64,
    pub tl_id: Option<String>,
    pub original_text: String,
    pub current_text: String,
    pub reason: ExportSkipReason,
}

/// Результат экспорта одного файла.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ExportFileReport {
    pub entries_written: usize,
    /// Строки, добавленные в файл вне ReTR и впервые попавшие в БД при этом Sync.
    #[serde(default)]
    pub entries_added: usize,
    pub synced: bool,
    #[serde(default)]
    pub skipped_entries: Vec<ExportSkippedEntry>,
}

/// Почему файл целиком не удалось синхронизировать.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExportFailReason {
    ExternalModified,
    InvalidEncoding,
    Other,
}

/// Файл, который не удалось синхронизировать (остальные файлы при этом записываются).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExportFailedFile {
    pub rel_tl_path: String,
    pub reason: ExportFailReason,
    pub message: String,
}

/// Отчёт экспорта в `game/tl/<lang>/`.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ExportReport {
    pub files_exported: usize,
    pub entries_written: usize,
    #[serde(default)]
    pub entries_added: usize,
    #[serde(default)]
    pub skipped_entries: Vec<ExportSkippedEntry>,
    #[serde(default)]
    pub failed_files: Vec<ExportFailedFile>,
}

impl ExportReport {
    /// Все файлы записаны полностью, без пропусков и ошибок.
    pub fn is_complete(&self) -> bool {
        self.skipped_entries.is_empty() && self.failed_files.is_empty()
    }
}

/// Описание конфликта при попытке откатить чекпоинт поверх более свежих правок.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RollbackConflictEntry {
    pub entry_id: i64,
    pub file_id: i64,
    pub rel_tl_path: String,
    pub order_index: i64,
    pub tl_id: Option<String>,
    pub expected_text: String,
    pub current_text: String,
    pub expected_status: String,
    pub current_status: String,
}

/// Действие резолва QA-находки.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QaAction {
    Ignore,
    Resolved,
    NeedsHumanReview,
}

impl QaAction {
    pub fn as_str(self) -> &'static str {
        match self {
            QaAction::Ignore => "ignore",
            QaAction::Resolved => "resolved",
            QaAction::NeedsHumanReview => "needs_human_review",
        }
    }

    pub fn parse(s: &str) -> Self {
        match s {
            "ignore" => QaAction::Ignore,
            "needs_human_review" => QaAction::NeedsHumanReview,
            _ => QaAction::Resolved,
        }
    }
}

/// Запись точечного резолва QA (`qa_resolutions`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct QaResolutionRow {
    pub id: i64,
    pub entry_id: i64,
    pub qa_code: String,
    pub action: QaAction,
    pub entry_rev: i64,
    pub reason: String,
    pub created_by: String,
    pub run_id: Option<i64>,
    pub created_at: i64,
}

/// Входные данные для добавления/обновления правила подавления QA (`qa_suppression_rules`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct QaSuppressionRuleInput {
    #[serde(default)]
    pub id: Option<i64>,
    pub qa_code: String,
    pub scope: String,
    #[serde(default)]
    pub scope_value: Option<String>,
    pub pattern_type: String,
    pub pattern_value: String,
    pub reason: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
}

fn default_true() -> bool {
    true
}

/// Сохранённое проектное правило подавления QA (`qa_suppression_rules`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct QaSuppressionRuleRow {
    pub id: i64,
    pub qa_code: String,
    pub scope: String,
    pub scope_value: Option<String>,
    pub pattern_type: String,
    pub pattern_value: String,
    pub reason: String,
    pub enabled: bool,
    pub created_by: String,
    pub run_id: Option<i64>,
    pub created_at: i64,
}

impl From<&QaSuppressionRuleRow> for retr_qa::QaSuppressionRule {
    fn from(r: &QaSuppressionRuleRow) -> Self {
        Self {
            qa_code: r.qa_code.clone(),
            scope: r.scope.clone(),
            scope_value: r.scope_value.clone(),
            pattern_type: r.pattern_type.clone(),
            pattern_value: r.pattern_value.clone(),
            enabled: r.enabled,
        }
    }
}

/// Сессия чата внутри проекта (`chat_sessions`: main / subagent / batch_worker).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatSessionRow {
    pub id: i64,
    pub title: String,
    pub kind: String,
    pub parent_session_id: Option<i64>,
    pub batch_job_id: Option<i64>,
    pub batch_chunk_id: Option<i64>,
    pub driver_kind: Option<String>,
    pub profile_id: Option<String>,
    pub model: Option<String>,
    pub status: String,
    pub tokens_in: i64,
    pub tokens_out: i64,
    pub context_used: i64,
    pub context_limit: i64,
    #[serde(default)]
    pub cache_read_tokens: i64,
    #[serde(default)]
    pub compacted_summary: Option<String>,
    #[serde(default)]
    pub compacted_until_msg_id: Option<i64>,
    pub created_at: i64,
    pub updated_at: i64,
    /// Когда чат завершили. Завершённый скрыт из списка, но его можно возобновить.
    #[serde(default)]
    pub finished_at: Option<i64>,
}

/// Сессия внешнего CLI, в которой ведётся чат (`chat_cli_sessions`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CliSessionRow {
    pub session_id: i64,
    pub profile_id: String,
    pub external_session_id: String,
    /// Последнее сообщение чата, которое эта сессия уже видела.
    pub synced_msg_id: i64,
}

/// Сообщение в истории сессии / чата субагента (`chat_messages`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatMessageRow {
    pub id: i64,
    pub session_id: i64,
    pub run_id: Option<i64>,
    pub role: String,
    pub content: String,
    pub tool_calls_json: Option<String>,
    pub attachments_json: Option<String>,
    pub created_at: i64,
}

/// Сводка по задаче батч-перевода (`batch_jobs` + счётчики `batch_chunks`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BatchJobSummary {
    pub id: i64,
    pub driver_kind: String,
    pub profile_id: Option<String>,
    pub model: Option<String>,
    pub status: String,
    pub config_json: String,
    pub total_chunks: usize,
    pub done_chunks: usize,
    pub running_chunks: usize,
    pub failed_chunks: usize,
    pub created_at: i64,
    pub updated_at: i64,
}

/// Один чанк батч-перевода (`batch_chunks`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BatchChunkRow {
    pub id: i64,
    pub job_id: i64,
    pub file_id: i64,
    pub scene_label: Option<String>,
    pub entry_ids: Vec<i64>,
    pub status: String,
    pub attempts: i64,
    pub last_error: Option<String>,
    pub updated_at: i64,
}

/// Предпросмотр отката чата при редактировании или удалении сообщения пользователя.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MessageRewindPreview {
    pub deleted_messages_count: usize,
    pub pending_staged_count: usize,
    pub affected_run_ids: Vec<i64>,
}

/// Результат отката чата при редактировании или удалении сообщения.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct MessageRewindResult {
    pub deleted_messages: usize,
    pub discarded_staged: usize,
    pub messages: Vec<ChatMessageRow>,
    pub overview: ProjectOverview,
}
