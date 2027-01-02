/** Зеркало IPC-типов Rust. Формат проводов — snake_case. */

export type ModeMethod = "auto" | "manual";

export type ReasoningMode =
  "auto" | "off" | "minimal" | "low" | "medium" | "high" | "xhigh" | "max" | "ultra";

export interface WindowSettings {
  w: number;
  h: number;
  maximized: boolean;
}

export type LogoVariant = "carbon" | "index" | "obsidian";
export type LogoVariantSetting = LogoVariant | "auto";
export type UpdateChannel = "release" | "nightly";

export interface RecentProjectEntry {
  game_root: string;
  name: string;
  target_lang: string;
  last_opened_at: number;
}

export interface ModelSlot {
  harness_id?: string | null;
  endpoint_id?: string | null;
  model?: string | null;
  reasoning?: ReasoningMode | null;
}

export interface Settings {
  schema_version: number;
  mode_selection_method: ModeMethod | null;
  default_tl_language: string;
  default_provider: string | null;
  default_model: string;
  default_reasoning: ReasoningMode;
  openai_base_url: string | null;
  auto_export_on_merge: boolean;
  context_lines: number;
  request_delay_ms: number;
  batch_delay_ms: number;
  allow_empty_strings: boolean;
  theme: string;
  ui_animations?: boolean;
  ui_density?: string;
  /** `axis`: оригинал прижат к оси, `left`: по левому краю. */
  editor_original?: string;
  /** Где ось при оригинале по левому краю: `left` или `middle`. */
  editor_axis?: string;
  logo_variant: string;
  ui_language: string;
  agent_max_tool_turns?: number;
  auto_compact_enabled?: boolean;
  auto_compact_threshold_pct?: number;
  subagent_fast_slot?: ModelSlot;
  subagent_strong_slot?: ModelSlot;
  subagent_allow_model_override?: boolean;
  session_titles?: boolean;
  session_title_slot?: ModelSlot;
  check_updates_on_start: boolean;
  update_channel?: UpdateChannel | null;
  skipped_update_version?: string | null;
  crash_reports: boolean;
  recent_projects: RecentProjectEntry[];
  window: WindowSettings;
}

export interface AboutOk {
  name: string;
  version: string;
  log_dir: string | null;
  config_dir: string | null;
  unrpyc_available: boolean;
  default_update_channel?: UpdateChannel;
}

export interface AvailableUpdatePayload {
  version: string;
  current_version: string;
  channel: UpdateChannel;
  date: string | null;
  body: string | null;
}

export interface UpdateCheckResult {
  channel: UpdateChannel;
  current_version: string;
  available: AvailableUpdatePayload | null;
}

export type UpdateProgressPayload =
  | { event: "Started"; data: { contentLength?: number | null } }
  | { event: "Progress"; data: { chunkLength: number } }
  | { event: "Finished" };

export interface SettingsOk {
  settings: Settings;
}

export interface AppErrorPayload {
  code: string;
  message: string;
}

export interface ExitRequestedPayload {
  dirty_files: number;
  active_jobs: number;
  unsaved_drafts?: number;
  pending_saves?: number;
}

export interface JobProgressPayload {
  job_id: number;
  done: number;
  total: number;
  message: string | null;
}

export interface JobFinishedPayload {
  job_id: number;
  cancelled: boolean;
  report: TlPrepReport | { error: string; code?: string } | null;
}

// --- ReTR Project DB (SQLite WAL + FTS5) & QA ---

export type BlockKind = "dialogue" | "narration" | "string" | "choice";
export type ReviewStatus = "untranslated" | "draft" | "ai_reviewed" | "approved";
export type QaStatus = "ok" | "warning" | "error";
export type QaSeverity = "warning" | "error";
export type BibleWritePolicy = "checkpoint" | "read_only";

export interface QaIssue {
  code: string;
  severity: QaSeverity;
  message: string;
}

export interface EntryContext {
  source_file: string | null;
  line: number | null;
  scene_label: string | null;
  block_kind: string | null;
  speaker_tag: string | null;
  speaker_attrs: string[];
  stage_directions: string[];
}

/** Непересекающиеся состояния строк: сумма равна `total_entries`. */
export interface LineProgress {
  staged: number;
  untranslated: number;
  draft: number;
  approved: number;
}

export interface ProjectOverview {
  /** Код языка оригинала. Пусто: его определяет модель. */
  source_lang: string;
  target_lang: string;
  files_count: number;
  dirty_files_count: number;
  total_entries: number;
  untranslated_count: number;
  draft_count: number;
  ai_reviewed_count: number;
  approved_count: number;
  pending_staged_count: number;
  conflict_staged_count: number;
  qa_warning_count: number;
  qa_error_count: number;
  characters_count: number;
  glossary_count: number;
  progress: LineProgress;
}

export interface FileSummary {
  id: number;
  rel_tl_path: string;
  source_rpy_path: string | null;
  disk_sha256: string;
  dirty_export: boolean;
  total_entries: number;
  untranslated_count: number;
  pending_staged_count: number;
  qa_issue_count: number;
  progress: LineProgress;
}

export interface SceneSummary {
  file_id: number;
  rel_tl_path: string;
  scene_label: string | null;
  total_entries: number;
  untranslated_count: number;
  pending_staged_count: number;
  qa_issue_count: number;
  progress: LineProgress;
}

export interface StagedEditRow {
  id: number;
  entry_id: number;
  run_id: number | null;
  base_rev: number;
  is_stale: boolean;
  proposed_text: string;
  reason: string | null;
  qa_status: QaStatus;
  qa_issues: QaIssue[];
  state: string;
  created_at: number;
}

export interface EntryRow {
  id: number;
  file_id: number;
  order_index: number;
  tl_id: string | null;
  block_kind: BlockKind;
  scene_label: string | null;
  speaker_tag: string | null;
  original_text: string;
  current_text: string;
  rev: number;
  context: EntryContext | null;
  review_status: ReviewStatus;
  qa_status: QaStatus;
  qa_issues: QaIssue[];
  bookmarked: boolean;
  /** Блока больше нет в tl/*.rpy: перевод хранится в базе, но на диск не пишется. */
  missing_on_disk?: boolean;
  updated_at: number;
  pending_staged: StagedEditRow[];
}

/** Реплика внутри шага агента. */
export interface StepRow {
  entry_id: number;
  file_id?: number;
  n?: number;
  speaker?: string;
  original?: string;
  text?: string;
  note?: string;
  stale?: boolean;
}

/** Факты о шаге агента, см. `McpService::describe`. Нули и пустые значения не приходят. */
export interface StepInfo {
  file?: string;
  file_id?: number;
  label?: string;
  from?: number;
  to?: number;
  count?: number;
  total?: number;
  files?: number;
  lines?: number;
  labels?: number;
  parts?: number;
  errors?: number;
  stale?: number;
  query?: string;
  speaker?: string;
  section?: string;
  characters?: string[];
  terms?: string[];
  rules?: number;
  code?: string;
  name?: string;
  tag?: string;
  text?: string;
  model?: string;
  status?: string;
  session_id?: number;
  rows?: StepRow[];
  reason?: string;
  denied?: boolean;
}

export interface EntryFilter {
  file_id?: number | null;
  scene_label?: string | null;
  scene_label_is_null?: boolean;
  speaker_tag?: string | null;
  review_status?: ReviewStatus | null;
  only_staged: boolean;
  only_conflicts: boolean;
  only_qa_issues: boolean;
  only_bookmarked: boolean;
  exclude_missing?: boolean;
  offset?: number | null;
  limit?: number | null;
}

export interface StageEditInput {
  entry_id: number;
  proposed_text: string;
  expected_rev?: number | null;
  reason?: string | null;
}

export interface StageEditOutcome {
  staged_id: number;
  entry_id: number;
  base_rev: number;
  current_rev: number;
  is_stale: boolean;
  superseded_previous: number;
  qa_status: QaStatus;
  qa_issues: QaIssue[];
}

export interface StageEditsReport {
  outcomes: StageEditOutcome[];
  error_count: number;
  warning_count: number;
  stale_count: number;
}

export type MergeScope =
  | { kind: "all" }
  | { kind: "file"; file_id: number }
  | { kind: "scene"; file_id: number; scene_label: string | null }
  | { kind: "staged_ids"; staged_ids: number[] };

export type RejectTarget =
  | { kind: "staged_id"; staged_id: number }
  | { kind: "staged_ids"; staged_ids: number[] }
  | { kind: "entry"; entry_id: number }
  | { kind: "scene"; file_id: number; scene_label: string | null }
  | { kind: "file"; file_id: number }
  | { kind: "all" };

export interface MergeReport {
  checkpoint_id: number | null;
  accepted_count: number;
  skipped_conflicts: number;
  skipped_competing: number;
  skipped_qa: number;
}

export interface CheckpointRow {
  id: number;
  kind: "entries" | "bible" | string;
  label: string;
  run_id: number | null;
  items_count: number;
  created_at: number;
}

export interface CharacterCard {
  tag: string;
  original_name: string;
  translated_name: string;
  gender: string | null;
  speech_style: string | null;
  addressing: Record<string, string>;
  notes: string | null;
}

export interface GlossaryTermInput {
  source_term: string;
  target_term: string;
  case_sensitive: boolean;
  forbidden: string[];
  notes: string | null;
}

export interface GlossaryEntry {
  id: number;
  source_term: string;
  target_term: string;
  case_sensitive: boolean;
  forbidden: string[];
  notes: string | null;
}

export interface BibleSnapshot {
  style_rules_md: string;
  write_policy: BibleWritePolicy;
  characters: CharacterCard[];
  glossary: GlossaryEntry[];
}

export interface CharacterSaveItem {
  previous_tag: string | null;
  card: CharacterCard;
}

export interface GlossarySaveItem {
  previous_source_term: string | null;
  term: GlossaryTermInput;
}

export interface BibleSaveBatch {
  characters: CharacterSaveItem[];
  glossary: GlossarySaveItem[];
  style_rules_md: string | null;
}

export interface TmMatch {
  original_text: string;
  translated_text: string;
  hits: number;
}

export interface ImportReport {
  files_scanned: number;
  files_updated: number;
  entries_inserted: number;
  entries_updated: number;
  characters_seeded: number;
  conflicts?: string[];
  encoding_errors?: string[];
  entries_missing?: number;
}

export interface TlPrepReport {
  rpa_processed: number;
  rpa_skipped: number;
  rpa_errors: number;
  rpyc_processed: number;
  rpyc_skipped: number;
  rpyc_errors: number;
  dialogues_added: number;
  strings_added: number;
  import_report: ImportReport;
  overview: ProjectOverview;
  errors: string[];
  duration_ms: number;
}

export type ExportSkipReason = "not_found" | "ambiguous";

export interface ExportSkippedEntry {
  file_id: number;
  rel_tl_path: string;
  entry_id: number;
  order_index: number;
  tl_id: string | null;
  original_text: string;
  current_text: string;
  reason: ExportSkipReason;
}

export type ExportFailReason = "external_modified" | "invalid_encoding" | "other";

export interface ExportFailedFile {
  rel_tl_path: string;
  reason: ExportFailReason;
  message: string;
}

export interface ExportReport {
  files_exported: number;
  entries_written: number;
  /** Строки, добавленные в файлы вне ReTR и впервые попавшие в базу при этом Sync. */
  entries_added?: number;
  skipped_entries?: ExportSkippedEntry[];
  failed_files?: ExportFailedFile[];
}

export interface RetrProjectState {
  game_root: string;
  name: string;
  target_lang: string;
  available_langs: string[];
  has_game_dir: boolean;
  needs_prepare: boolean;
  overview: ProjectOverview;
  files: FileSummary[];
  checkpoints: CheckpointRow[];
  external_modified: string[];
  import_encoding_errors?: string[];
}

export interface RecentProjectSummary {
  game_root: string;
  name: string;
  target_lang: string;
  last_opened_at: number;
  exists: boolean;
  overview: ProjectOverview | null;
}

export interface DetectedLanguages {
  game_root: string;
  name: string;
  has_game_dir: boolean;
  has_db: boolean;
  languages: string[];
  recommended_lang: string;
  source_lang?: string | null;
}

/** Готовность одного из переводов игры. `null`: ReTR его ещё не открывал. */
export interface LanguageProgress {
  lang: string;
  progress: LineProgress | null;
}

export interface PrepareJobStarted {
  job_id: number;
  game_root: string;
  target_lang: string;
}

export interface UpdateEntryResult {
  entry: EntryRow;
  overview: ProjectOverview;
}

export interface MergeActionResult {
  report: MergeReport;
  overview: ProjectOverview;
  files: FileSummary[];
  checkpoints: CheckpointRow[];
  auto_exported: boolean;
}

export interface RollbackResult {
  restored_count: number;
  overview: ProjectOverview;
  files: FileSummary[];
  checkpoints: CheckpointRow[];
}

export interface BibleMutationResult {
  checkpoint_id: number;
  bible: BibleSnapshot;
  overview: ProjectOverview;
  checkpoints: CheckpointRow[];
}

export interface ExportTlResult {
  report: ExportReport;
  overview: ProjectOverview;
  files: FileSummary[];
  external_modified: string[];
}

// --- Stage 3: Unified API Endpoints, QA Suppression Rules, Multi-Sessions, Agent & Batch ---

export type ApiProtocol = "open_ai_compat" | "gemini_native" | "anthropic";

export interface ApiEndpoint {
  id: string;
  name: string;
  protocol: ApiProtocol;
  base_url: string;
  default_model: string;
  reasoning: ReasoningMode;
  max_concurrency: number;
  request_delay_ms: number;
  context_limit?: number | null;
}

export interface ModelInfo {
  id: string;
  context_limit?: number | null;
}

export interface ApiEndpointInfo extends ApiEndpoint {
  key_present: boolean;
  masked_tail: string | null;
}

export interface EndpointsListOk {
  endpoints: ApiEndpointInfo[];
  active_endpoint_id: string | null;
}

// --- Stage 4A: External CLI/ACP Harnesses ---

export type DriverKind = "builtin_api" | "acp" | "claude_code" | "codex" | "pi_rpc";

export type HarnessKind = "antigravity" | "opencode" | "claude_code" | "codex" | "pi";

export type HarnessAuthStatus = "not_installed" | "authenticated" | "unauthenticated" | "unknown";

export interface HarnessAuthInfo {
  status: HarnessAuthStatus;
  account?: string | null;
  detail?: string | null;
}

export interface HarnessPresetInfo {
  kind: HarnessKind;
  driver_kind: DriverKind;
  default_name: string;
  default_binary: string;
  install_hint: string;
  login_mode: string;
  installed: boolean;
  binary_path: string | null;
  version: string | null;
}

export interface HarnessAuthEvent {
  harness_id: string;
  state: "running" | "output" | "awaiting_input" | "done" | "error" | string;
  message?: string | null;
  url?: string | null;
  needs_input?: boolean;
  auth?: HarnessAuthInfo | null;
}

export interface HarnessProfile {
  id: string;
  name: string;
  kind?: HarnessKind | null;
  driver_kind: DriverKind;
  binary_override?: string | null;
  default_model: string;
  reasoning: ReasoningMode;
  extra_args: string[];
  strict_isolation: boolean;
}

export interface HarnessDetectedInfo {
  id: string;
  name: string;
  kind?: HarnessKind;
  driver_kind: DriverKind;
  installed: boolean;
  binary_path: string | null;
  version: string | null;
  version_warning?: string | null;
  auth_status?: HarnessAuthStatus;
  auth_account?: string | null;
  auth_detail?: string | null;
  install_hint?: string;
  login_mode?: string;
  profile_dir?: string;
  default_model: string;
  reasoning: ReasoningMode;
  extra_args: string[];
  strict_isolation: boolean;
  binary_override: string | null;
  supports_model_listing: boolean;
}

export interface HarnessReasoningOption {
  value: ReasoningMode;
  description?: string | null;
  model_id_override?: string | null;
}

export interface HarnessModelInfo {
  id: string;
  display_name?: string | null;
  context_limit?: number | null;
  disabled?: boolean;
  badge?: string | null;
  supports_reasoning?: boolean | null;
  reasoning_levels?: HarnessReasoningOption[];
  default_reasoning?: ReasoningMode | null;
}

export interface HarnessesListOk {
  harnesses: HarnessDetectedInfo[];
  presets?: HarnessPresetInfo[];
  active_harness_id: string | null;
}

export interface QuotaWindow {
  label: string;
  used_percent?: number | null;
  resets_at?: number | null;
  detail?: string | null;
}

export interface HarnessQuotaInfo {
  harness_id: string;
  harness_name: string;
  plan?: string | null;
  windows: QuotaWindow[];
  note?: string | null;
  updated_at?: number | null;
}

export type QaAction = "ignore" | "resolved" | "needs_human_review";

export interface QaResolutionRow {
  id: number;
  entry_id: number;
  qa_code: string;
  action: QaAction;
  entry_rev: number;
  reason: string;
  created_by: string;
  run_id: number | null;
  created_at: number;
}

export interface QaSuppressionRuleInput {
  id?: number | null;
  qa_code: string;
  scope: "project" | "file" | "scene" | "speaker" | "block_kind" | string;
  scope_value?: string | null;
  pattern_type:
    | "exact_orig"
    | "contains_orig"
    | "regex_orig"
    | "glossary_term"
    | "length_ratio"
    | "always"
    | string;
  pattern_value: string;
  reason: string;
  enabled: boolean;
}

export interface QaSuppressionRuleRow {
  id: number;
  qa_code: string;
  scope: string;
  scope_value: string | null;
  pattern_type: string;
  pattern_value: string;
  reason: string;
  enabled: boolean;
  created_by: string;
  run_id: number | null;
  created_at: number;
}

export interface QaRuleMutationResult {
  rule: QaSuppressionRuleRow | null;
  checkpoint_id: number;
  rules: QaSuppressionRuleRow[];
  overview: ProjectOverview;
  checkpoints: CheckpointRow[];
}

export interface QaResolveResult {
  resolution: QaResolutionRow;
  entry: EntryRow;
  overview: ProjectOverview;
}

export interface ChatSessionRow {
  id: number;
  title: string;
  kind: "main" | "subagent" | "batch_worker" | string;
  parent_session_id: number | null;
  batch_job_id: number | null;
  batch_chunk_id: number | null;
  driver_kind: string | null;
  profile_id: string | null;
  model: string | null;
  status: string;
  tokens_in: number;
  tokens_out: number;
  context_used: number;
  context_limit: number;
  cache_read_tokens?: number;
  compacted_summary?: string | null;
  compacted_until_msg_id?: number | null;
  created_at: number;
  updated_at: number;
  /** Чат завершён: скрыт из списка, но его можно возобновить. */
  finished_at?: number | null;
}

export interface ChatMessageRow {
  id: number;
  session_id: number;
  run_id: number | null;
  role: "user" | "assistant" | "tool" | "system" | string;
  content: string;
  tool_calls_json: string | null;
  attachments_json: string | null;
  created_at: number;
}

export interface EntryAttachment {
  entry_id: number;
  file_id?: number | null;
  scene_label?: string | null;
}

export type BatchMode = "auto" | "pipeline" | "autonomous_agent";

export interface BatchConfig {
  file_ids: number[];
  scene_labels: string[];
  only_untranslated: boolean;
  chunk_size: number;
  max_qa_retries: number;
  mode?: BatchMode;
  concurrency?: number;
  prefill_tm?: boolean;
}

export interface BatchJobSummary {
  id: number;
  driver_kind: string;
  profile_id: string | null;
  model: string | null;
  status: string;
  config_json: string;
  total_chunks: number;
  done_chunks: number;
  running_chunks: number;
  failed_chunks: number;
  created_at: number;
  updated_at: number;
}

export interface InlineEditResult {
  report: StageEditsReport;
  overview: ProjectOverview;
}

export interface MessageRewindPreview {
  deleted_messages_count: number;
  pending_staged_count: number;
  affected_run_ids: number[];
}

export interface MessageRewindResult {
  deleted_messages: number;
  discarded_staged: number;
  messages: ChatMessageRow[];
  overview: ProjectOverview;
}

export type AgentEvent = {
  game_root?: string;
  target_lang?: string;
} & (
  | { type: "text_delta"; session_id: number; delta: string }
  | { type: "reasoning_delta"; session_id: number; delta: string }
  | {
      type: "tool_call_start";
      session_id: number;
      call_id: string;
      name: string;
      arguments: unknown;
    }
  | {
      type: "tool_call_result";
      session_id: number;
      call_id: string;
      name: string;
      ok: boolean;
      summary: string;
      info?: StepInfo;
      ms?: number;
    }
  | { type: "title_suggested"; session_id: number; title: string }
  | { type: "messages_read"; session_id: number; ids: string[]; messages: ChatMessageRow[] }
  | {
      type: "usage_update";
      session_id: number;
      tokens_in: number;
      tokens_out: number;
      context_used: number;
      context_limit?: number;
      cache_read_tokens?: number;
    }
  | { type: "compacted"; session_id: number; summary: string }
  | {
      type: "subagent_created";
      parent_session_id: number | null;
      child_session_id: number;
      title: string;
    }
  | {
      type: "subagent_cancelled";
      session_id: number;
      title: string;
    }
  | {
      type: "batch_progress";
      job_id: number;
      status: string;
      done_chunks: number;
      total_chunks: number;
      failed_chunks: number;
      current_label: string | null;
    }
  | { type: "done"; session_id: number; run_id: number; final_text: string; duration_ms?: number }
  | { type: "error"; session_id: number; code: string; message: string }
);
