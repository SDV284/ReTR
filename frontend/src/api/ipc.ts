/** Типизированные обёртки invoke. Аргументы — snake_case, как в Rust. */

import { invoke } from "@tauri-apps/api/core";
import { tb } from "../i18n/backend";
import { getActiveProjectKeyForIpc, setActiveProjectKeyForIpc } from "./projectScope";
export { setActiveProjectKeyForIpc };
import type {
  AboutOk,
  ApiEndpoint,
  ApiProtocol,
  BatchConfig,
  BatchJobSummary,
  BibleMutationResult,
  BibleSaveBatch,
  BibleSnapshot,
  BibleWritePolicy,
  CharacterCard,
  ChatMessageRow,
  ChatSessionRow,
  CheckpointRow,
  DetectedLanguages,
  EndpointsListOk,
  EntryAttachment,
  EntryFilter,
  EntryRow,
  ExportTlResult,
  GlossaryTermInput,
  HarnessAuthInfo,
  HarnessModelInfo,
  HarnessProfile,
  HarnessQuotaInfo,
  HarnessesListOk,
  InlineEditResult,
  LanguageProgress,
  LogoVariant,
  MergeActionResult,
  MergeScope,
  MessageRewindPreview,
  MessageRewindResult,
  ModelInfo,
  PrepareJobStarted,
  ProjectOverview,
  QaAction,
  QaResolveResult,
  QaRuleMutationResult,
  QaSuppressionRuleInput,
  QaSuppressionRuleRow,
  ReasoningMode,
  RecentProjectEntry,
  RecentProjectSummary,
  RejectTarget,
  RetrProjectState,
  ReviewStatus,
  RollbackResult,
  SceneSummary,
  Settings,
  SettingsOk,
  StageEditInput,
  StageEditsReport,
  TmMatch,
  UpdateChannel,
  UpdateCheckResult,
  UpdateEntryResult,
} from "./types";

/** Ошибка бэкенда: `{ code, message }` (стабильные коды). */
export class IpcError extends Error {
  readonly code: string;

  constructor(code: string, message: string) {
    super(message);
    this.name = "IpcError";
    this.code = code;
  }
}

async function call<T>(cmd: string, args?: Record<string, unknown>): Promise<T> {
  try {
    return await invoke<T>(cmd, args);
  } catch (e) {
    if (
      e !== null &&
      typeof e === "object" &&
      "code" in e &&
      "message" in e &&
      typeof (e as { code: unknown }).code === "string"
    ) {
      const err = e as { code: string; message: string };
      throw new IpcError(err.code, tb(err.message));
    }
    throw new IpcError("E_INTERNAL", tb(e instanceof Error ? e.message : String(e)));
  }
}

function callScoped<T>(cmd: string, args: Record<string, unknown>): Promise<T> {
  const key = getActiveProjectKeyForIpc();
  if (key) {
    return call<T>(cmd, { ...args, expected_project_key: key });
  }
  return call<T>(cmd, args);
}

export const api = {
  appAbout: () => call<AboutOk>("app_about"),
  appExit: () => call<void>("app_exit"),
  appSetUnsavedState: (unsavedDrafts: number, pendingSaves: number) =>
    call<void>("app_set_unsaved_state", {
      unsaved_drafts: unsavedDrafts,
      pending_saves: pendingSaves,
    }),
  appSetWindowIcon: (variant: LogoVariant) => call<void>("app_set_window_icon", { variant }),
  appCheckUpdate: (channel?: UpdateChannel | null) =>
    call<UpdateCheckResult>("app_check_update", { channel: channel ?? null }),
  appInstallUpdate: () => call<void>("app_install_update"),

  settingsGet: () => call<SettingsOk>("settings_get"),
  settingsSet: (patch: Partial<Settings>) => call<SettingsOk>("settings_set", { patch }),

  // --- ReTR Project DB, Review/Merge, Bible & QA ---
  retrListRecentProjects: () => call<RecentProjectSummary[]>("retr_list_recent_projects"),
  retrRemoveRecentProject: (gameRoot: string) =>
    call<RecentProjectEntry[]>("retr_remove_recent_project", { game_root: gameRoot }),
  retrDetectLanguages: (gameRoot: string) =>
    call<DetectedLanguages>("retr_detect_languages", { game_root: gameRoot }),
  retrLanguageProgress: (gameRoot: string) =>
    call<LanguageProgress[]>("retr_language_progress", { game_root: gameRoot }),
  /** `null`: язык оригинала определяет модель. */
  retrSetSourceLang: (gameRoot: string, code: string | null) =>
    call<void>("retr_set_source_lang", { game_root: gameRoot, code }),
  retrOpenProject: (gameRoot: string, targetLang?: string | null) =>
    call<RetrProjectState>("retr_open_project", {
      game_root: gameRoot,
      target_lang: targetLang ?? null,
    }),
  retrPrepareProject: (gameRoot: string, targetLang?: string | null, force = false) =>
    call<PrepareJobStarted>("retr_prepare_project", {
      game_root: gameRoot,
      target_lang: targetLang ?? null,
      force,
    }),
  retrCancelJob: (jobId: number) => call<boolean>("retr_cancel_job", { job_id: jobId }),
  retrProjectState: () => call<RetrProjectState | null>("retr_project_state"),
  retrListScenes: (fileId?: number | null) =>
    call<SceneSummary[]>("retr_list_scenes", { file_id: fileId ?? null }),
  retrSpeakerCounts: () => call<Record<string, number>>("retr_speaker_counts"),
  retrQueryEntries: (filter: EntryFilter) => call<EntryRow[]>("retr_query_entries", { filter }),
  retrSearchEntries: (query: string, limit = 200) =>
    call<EntryRow[]>("retr_search_entries", { query, limit }),
  retrUpdateEntry: (entryId: number, newText: string, reviewStatus?: ReviewStatus | null) =>
    callScoped<UpdateEntryResult>("retr_update_entry", {
      entry_id: entryId,
      new_text: newText,
      review_status: reviewStatus ?? null,
    }),
  retrSetBookmarked: (entryId: number, bookmarked: boolean) =>
    callScoped<EntryRow>("retr_set_bookmarked", { entry_id: entryId, bookmarked }),
  retrSetReviewStatus: (entryId: number, reviewStatus: ReviewStatus) =>
    callScoped<UpdateEntryResult>("retr_set_review_status", {
      entry_id: entryId,
      review_status: reviewStatus,
    }),
  retrApproveEntries: (entryIds: number[]) =>
    callScoped<ProjectOverview>("retr_approve_entries", { entry_ids: entryIds }),
  retrStageEdits: (
    edits: StageEditInput[],
    meta?: { driverKind?: string; model?: string; summary?: string },
  ) =>
    callScoped<StageEditsReport>("retr_stage_edits", {
      edits,
      driver_kind: meta?.driverKind ?? null,
      model: meta?.model ?? null,
      summary: meta?.summary ?? null,
    }),
  retrAcceptSingle: (stagedId: number, overrideText?: string | null, markApproved = false) =>
    callScoped<MergeActionResult>("retr_accept_single", {
      staged_id: stagedId,
      override_text: overrideText ?? null,
      mark_approved: markApproved,
    }),
  retrAcceptScope: (scope: MergeScope, cleanOnly: boolean, approve = false) =>
    callScoped<MergeActionResult>("retr_accept_scope", {
      scope,
      clean_only: cleanOnly,
      mark_approved: approve,
    }),
  retrRejectScope: (target: RejectTarget) => callScoped<number>("retr_reject_scope", { target }),
  retrListCheckpoints: (limit = 40) => call<CheckpointRow[]>("retr_list_checkpoints", { limit }),
  retrRollbackCheckpoint: (checkpointId: number) =>
    callScoped<RollbackResult>("retr_rollback_checkpoint", { checkpoint_id: checkpointId }),
  retrGetBible: () => call<BibleSnapshot>("retr_get_bible"),
  retrUpdateStyleRules: (rulesMd: string) =>
    callScoped<BibleMutationResult>("retr_update_style_rules", { rules_md: rulesMd }),
  retrSetBibleWritePolicy: (policy: BibleWritePolicy) =>
    callScoped<BibleSnapshot>("retr_set_bible_write_policy", { policy }),
  retrUpsertCharacter: (card: CharacterCard) =>
    callScoped<BibleMutationResult>("retr_upsert_character", { card }),
  retrDeleteCharacter: (tag: string) =>
    callScoped<BibleMutationResult>("retr_delete_character", { tag }),
  retrUpsertGlossaryTerm: (term: GlossaryTermInput) =>
    callScoped<BibleMutationResult>("retr_upsert_glossary_term", { term }),
  retrDeleteGlossaryTerm: (sourceTerm: string) =>
    callScoped<BibleMutationResult>("retr_delete_glossary_term", { source_term: sourceTerm }),
  retrSaveBibleBatch: (batch: BibleSaveBatch) =>
    callScoped<BibleMutationResult>("retr_save_bible_batch", { batch }),
  retrRecomputeQa: () => callScoped<ProjectOverview>("retr_recompute_qa", {}),
  retrExportTl: (forceOverwriteExternal = false) =>
    callScoped<ExportTlResult>("retr_export_tl", {
      force_overwrite_external: forceOverwriteExternal,
    }),
  retrFindTmExact: (originalText: string) =>
    call<TmMatch | null>("retr_find_tm_exact", { original_text: originalText }),
  retrOpenInExplorer: (path?: string | null) =>
    call<void>("retr_open_in_explorer", { path: path ?? null }),

  // --- Stage 3: Unified API Endpoints, QA Rules, Multi-Sessions, Agent & Batch ---
  retrEndpointsList: () => call<EndpointsListOk>("retr_endpoints_list"),
  retrEndpointUpsert: (endpoint: ApiEndpoint, apiKey?: string | null) =>
    call<EndpointsListOk>("retr_endpoint_upsert", { endpoint, api_key: apiKey ?? null }),
  retrEndpointDelete: (id: string) => call<EndpointsListOk>("retr_endpoint_delete", { id }),
  retrEndpointSetActive: (id: string | null) =>
    call<EndpointsListOk>("retr_endpoint_set_active", { id }),
  retrEndpointKeySet: (id: string, key: string) =>
    call<EndpointsListOk>("retr_endpoint_key_set", { id, key }),
  retrEndpointKeyDelete: (id: string) => call<EndpointsListOk>("retr_endpoint_key_delete", { id }),
  retrEndpointListModels: (id: string) => call<string[]>("retr_endpoint_list_models", { id }),
  retrEndpointListModelsInfo: (id: string) =>
    call<ModelInfo[]>("retr_endpoint_list_models_info", { id }),
  retrEndpointProbeModels: (params: {
    protocol: ApiProtocol;
    baseUrl: string;
    apiKey?: string | null;
    endpointId?: string | null;
  }) =>
    call<string[]>("retr_endpoint_probe_models", {
      protocol: params.protocol,
      base_url: params.baseUrl,
      api_key: params.apiKey ?? null,
      endpoint_id: params.endpointId ?? null,
    }),
  retrEndpointProbeModelsInfo: (params: {
    protocol: ApiProtocol;
    baseUrl: string;
    apiKey?: string | null;
    endpointId?: string | null;
  }) =>
    call<ModelInfo[]>("retr_endpoint_probe_models_info", {
      protocol: params.protocol,
      base_url: params.baseUrl,
      api_key: params.apiKey ?? null,
      endpoint_id: params.endpointId ?? null,
    }),

  // --- Stage 4A: External CLI/ACP Harnesses ---
  retrHarnessesDetect: () => call<HarnessesListOk>("retr_harnesses_detect"),
  retrHarnessUpsert: (profile: HarnessProfile) =>
    call<HarnessesListOk>("retr_harness_upsert", { profile }),
  retrHarnessDelete: (id: string, wipeProfileData = true) =>
    call<HarnessesListOk>("retr_harness_delete", { id, wipe_profile_data: wipeProfileData }),
  retrHarnessSetActive: (id: string | null) =>
    call<HarnessesListOk>("retr_harness_set_active", { id }),
  retrHarnessListModels: (id: string) =>
    call<HarnessModelInfo[]>("retr_harness_list_models", { id }),
  retrHarnessSavedModels: () =>
    call<Record<string, HarnessModelInfo[]>>("retr_harness_saved_models"),
  retrHarnessQuotas: () => call<HarnessQuotaInfo[]>("retr_harness_quotas"),
  retrHarnessAuthCheck: (id: string) => call<HarnessAuthInfo>("retr_harness_auth_check", { id }),
  retrHarnessAuthLogin: (id: string, provider?: string | null) =>
    call<void>("retr_harness_auth_login", { id, provider: provider ?? null }),
  retrHarnessAuthSubmitInput: (id: string, input: string) =>
    call<void>("retr_harness_auth_submit_input", { id, input }),
  retrHarnessAuthCancel: (id: string) => call<boolean>("retr_harness_auth_cancel", { id }),
  retrHarnessAuthLogout: (id: string) => call<HarnessAuthInfo>("retr_harness_auth_logout", { id }),

  retrResolveQaIssue: (entryId: number, qaCode: string, action: QaAction, reason: string) =>
    callScoped<QaResolveResult>("retr_resolve_qa_issue", {
      entry_id: entryId,
      qa_code: qaCode,
      action,
      reason,
    }),
  retrClearQaResolution: (entryId: number, qaCode: string) =>
    callScoped<EntryRow>("retr_clear_qa_resolution", { entry_id: entryId, qa_code: qaCode }),
  retrListQaRules: () => call<QaSuppressionRuleRow[]>("retr_list_qa_rules"),
  retrUpsertQaRule: (rule: QaSuppressionRuleInput) =>
    callScoped<QaRuleMutationResult>("retr_upsert_qa_rule", { rule }),
  retrDeleteQaRule: (ruleId: number) =>
    callScoped<QaRuleMutationResult>("retr_delete_qa_rule", { rule_id: ruleId }),

  retrListSessions: () => call<ChatSessionRow[]>("retr_list_sessions"),
  retrCreateSession: (
    title: string,
    opts?: { driverKind?: string; profileId?: string | null; model?: string | null },
  ) =>
    callScoped<ChatSessionRow>("retr_create_session", {
      title,
      driver_kind: opts?.driverKind ?? "builtin_api",
      profile_id: opts?.profileId ?? null,
      model: opts?.model ?? null,
    }),
  retrRenameSession: (sessionId: number, title: string) =>
    callScoped<ChatSessionRow>("retr_rename_session", { session_id: sessionId, title }),
  retrFinishSession: (sessionId: number, finished: boolean) =>
    callScoped<ChatSessionRow>("retr_finish_session", { session_id: sessionId, finished }),
  retrDeleteSession: (sessionId: number) =>
    callScoped<boolean>("retr_delete_session", { session_id: sessionId }),
  retrListMessages: (sessionId: number) =>
    call<ChatMessageRow[]>("retr_list_messages", { session_id: sessionId }),
  retrPreviewMessageRewind: (sessionId: number, messageId: number, mode: "edit" | "delete") =>
    call<MessageRewindPreview>("retr_preview_message_rewind", {
      session_id: sessionId,
      message_id: messageId,
      mode,
    }),
  retrDeleteChatMessage: (sessionId: number, messageId: number, discardStaged: boolean) =>
    callScoped<MessageRewindResult>("retr_delete_chat_message", {
      session_id: sessionId,
      message_id: messageId,
      discard_staged: discardStaged,
    }),
  retrEditChatMessage: (
    sessionId: number,
    messageId: number,
    newContent: string,
    discardStaged: boolean,
    opts?: {
      resend?: boolean;
      endpointId?: string | null;
      harnessId?: string | null;
      model?: string | null;
      reasoning?: ReasoningMode | null;
    },
  ) =>
    callScoped<MessageRewindResult>("retr_edit_chat_message", {
      session_id: sessionId,
      message_id: messageId,
      new_content: newContent,
      discard_staged: discardStaged,
      resend: opts?.resend ?? true,
      endpoint_id: opts?.endpointId ?? null,
      harness_id: opts?.harnessId ?? null,
      model: opts?.model ?? null,
      reasoning: opts?.reasoning ?? null,
    }),

  retrAgentSend: (
    sessionId: number,
    prompt: string,
    opts?: {
      endpointId?: string | null;
      harnessId?: string | null;
      model?: string | null;
      attachments?: EntryAttachment[];
      contextLimit?: number | null;
      reasoning?: ReasoningMode | null;
    },
  ) =>
    callScoped<void>("retr_agent_send", {
      session_id: sessionId,
      prompt,
      endpoint_id: opts?.endpointId ?? null,
      harness_id: opts?.harnessId ?? null,
      model: opts?.model ?? null,
      attachments: opts?.attachments ?? [],
      context_limit: opts?.contextLimit ?? null,
      reasoning: opts?.reasoning ?? null,
    }),
  retrAgentRetry: (
    sessionId: number,
    opts?: {
      endpointId?: string | null;
      harnessId?: string | null;
      model?: string | null;
      contextLimit?: number | null;
      reasoning?: ReasoningMode | null;
    },
  ) =>
    callScoped<void>("retr_agent_retry", {
      session_id: sessionId,
      endpoint_id: opts?.endpointId ?? null,
      harness_id: opts?.harnessId ?? null,
      model: opts?.model ?? null,
      context_limit: opts?.contextLimit ?? null,
      reasoning: opts?.reasoning ?? null,
    }),
  retrAgentCompactSession: (
    sessionId: number,
    opts?: { endpointId?: string | null; model?: string | null },
  ) =>
    callScoped<string>("retr_agent_compact_session", {
      session_id: sessionId,
      endpoint_id: opts?.endpointId ?? null,
      model: opts?.model ?? null,
    }),
  /** `step`: агент увидит между шагами, `turn`: после ответа, `null`: ход уже закончился. */
  retrAgentQueue: (
    sessionId: number,
    messageId: string,
    prompt: string,
    attachments: EntryAttachment[],
  ) =>
    callScoped<boolean>("retr_agent_queue", {
      session_id: sessionId,
      message_id: messageId,
      prompt,
      attachments,
    }),
  retrAgentUnqueue: (sessionId: number, messageId: string) =>
    callScoped<boolean>("retr_agent_unqueue", { session_id: sessionId, message_id: messageId }),
  retrAgentCancel: (sessionId: number) =>
    callScoped<boolean>("retr_agent_cancel", { session_id: sessionId }),
  retrAgentBuildBible: (
    sessionId: number,
    opts?: {
      endpointId?: string | null;
      harnessId?: string | null;
      model?: string | null;
      reasoning?: ReasoningMode | null;
    },
  ) =>
    callScoped<void>("retr_agent_build_bible", {
      session_id: sessionId,
      endpoint_id: opts?.endpointId ?? null,
      harness_id: opts?.harnessId ?? null,
      model: opts?.model ?? null,
      reasoning: opts?.reasoning ?? null,
    }),
  retrAgentInlineEdit: (
    entryIds: number[],
    instruction: string,
    opts?: { endpointId?: string | null; model?: string | null; reasoning?: ReasoningMode | null },
  ) =>
    callScoped<InlineEditResult>("retr_agent_inline_edit", {
      entry_ids: entryIds,
      instruction,
      endpoint_id: opts?.endpointId ?? null,
      model: opts?.model ?? null,
      reasoning: opts?.reasoning ?? null,
    }),

  retrBatchList: () => call<BatchJobSummary[]>("retr_batch_list"),
  retrBatchStart: (
    config: BatchConfig,
    opts?: {
      endpointId?: string | null;
      harnessId?: string | null;
      model?: string | null;
      parentSessionId?: number | null;
      reasoning?: ReasoningMode | null;
    },
  ) =>
    callScoped<BatchJobSummary>("retr_batch_start", {
      config,
      endpoint_id: opts?.endpointId ?? null,
      harness_id: opts?.harnessId ?? null,
      model: opts?.model ?? null,
      parent_session_id: opts?.parentSessionId ?? null,
      reasoning: opts?.reasoning ?? null,
    }),
  retrBatchPause: (jobId: number) =>
    callScoped<BatchJobSummary>("retr_batch_pause", { job_id: jobId }),
  retrBatchResume: (
    jobId: number,
    opts?: {
      endpointId?: string | null;
      harnessId?: string | null;
      model?: string | null;
      parentSessionId?: number | null;
      reasoning?: ReasoningMode | null;
    },
  ) =>
    callScoped<BatchJobSummary>("retr_batch_resume", {
      job_id: jobId,
      endpoint_id: opts?.endpointId ?? null,
      harness_id: opts?.harnessId ?? null,
      model: opts?.model ?? null,
      parent_session_id: opts?.parentSessionId ?? null,
      reasoning: opts?.reasoning ?? null,
    }),
  retrBatchCancel: (jobId: number) =>
    callScoped<BatchJobSummary>("retr_batch_cancel", { job_id: jobId }),
};
