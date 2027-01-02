import { create } from "zustand";
import { plural, t } from "../i18n";
import { tb } from "../i18n/backend";
import { api, IpcError } from "../api/ipc";
import { setActiveProjectKeyForIpc } from "../api/projectScope";
import type {
  AgentEvent,
  ApiEndpoint,
  ApiEndpointInfo,
  ApiProtocol,
  BatchConfig,
  BatchJobSummary,
  BibleSaveBatch,
  BibleSnapshot,
  BibleWritePolicy,
  CharacterCard,
  ChatMessageRow,
  ChatSessionRow,
  DetectedLanguages,
  EntryAttachment,
  EntryFilter,
  EntryRow,
  ExportFailedFile,
  ExportSkippedEntry,
  GlossaryTermInput,
  HarnessAuthEvent,
  HarnessAuthInfo,
  HarnessDetectedInfo,
  HarnessModelInfo,
  HarnessPresetInfo,
  HarnessProfile,
  HarnessQuotaInfo,
  JobFinishedPayload,
  JobProgressPayload,
  MergeScope,
  MessageRewindPreview,
  QaAction,
  QaSuppressionRuleInput,
  QaSuppressionRuleRow,
  ReasoningMode,
  RecentProjectSummary,
  RejectTarget,
  RetrProjectState,
  ReviewStatus,
  SceneSummary,
  StageEditInput,
  TlPrepReport,
  TmMatch,
  StepInfo,
} from "../api/types";
import { useUiStore } from "./ui";
import { settingsRef } from "./settings";
import { type AgentTool, type EditorTool, loadPanels, type Panels, savePanels } from "./panels";
import { sameLanguage, usualTarget } from "../utils/languages";
import { canAutoFetchModels } from "../utils/endpointModels";

export type ExportTlOutcome =
  | { status: "ok"; filesExported: number; entriesWritten: number }
  | { status: "draft_error"; message: string }
  | { status: "conflict"; message: string }
  | { status: "skipped"; message: string; skippedEntries: ExportSkippedEntry[] }
  | { status: "error"; message: string };

export type UiMode = "agent" | "workbench";
export type StartScreenMode = "auto" | "open" | "closed";
export type SettingsTab = "connections" | "project" | "agent" | "appearance" | "about";
export type { AgentTool, EditorTool } from "./panels";

export type FilterPreset =
  "all" | "untranslated" | "draft" | "approved" | "staged" | "conflicts" | "qa" | "bookmarked";

export interface PreparingState {
  jobId: number;
  gameRoot: string;
  targetLang: string;
  done: number;
  total: number;
  message: string | null;
  /** Ключ проекта, открытого в момент старта подготовки (для детекта переключения). */
  baselineProjectKey: string | null;
  /** Счётчик открытий проекта в момент старта подготовки (ловит сценарий A → C → A). */
  baselineOpenSeq: number;
  /** Обновление запущено во время работы: после него возвращаемся на тот же экран. */
  returnToWork?: boolean;
}

/** Почему игра не открылась или не подготовилась: показывается полосой на «Главной». */
export interface HomeError {
  title: string;
  detail: string;
  retry?: { gameRoot: string; targetLang: string };
}

export interface ActivityItem {
  id: string;
  role: "user" | "system";
  text: string;
  tools?: string[];
  timestamp: number;
}

export interface StreamToolState {
  id: string;
  name: string;
  ok?: boolean;
  summary?: string;
}

export type StreamBlock =
  | { type: "reasoning"; text: string; ms?: number }
  | { type: "text"; text: string }
  | {
      type: "tool";
      id: string;
      name: string;
      ok?: boolean;
      summary?: string;
      /** С чем вызван, пока ответа ещё нет. */
      args?: unknown;
      info?: StepInfo;
      ms?: number;
    };

export interface SessionStreamState {
  text: string;
  tools: StreamToolState[];
  blocks: StreamBlock[];
  /** Когда начался ход, мс. */
  startedAt?: number;
}

/** Сообщение, отправленное, пока агент работает: ждёт над полем ввода, пока он его не прочитает. */
export interface QueuedMessage {
  id: string;
  text: string;
  attachments: EntryAttachment[];
  /** Очередь хода его приняла: агент увидит его между шагами. */
  accepted: boolean;
  /** Ход закончился, сообщение начинает следующий. */
  sending?: boolean;
}

let queuedSeq = 0;

/**
 * Только что отправленные сообщения, которых ещё нет в загруженном списке: их запись в базу
 * могла не успеть к чтению.
 */
function withSent(loaded: ChatMessageRow[], shown: ChatMessageRow[]): ChatMessageRow[] {
  const known = Math.max(0, ...shown.map((m) => m.id));
  const sent = shown.filter(
    (m) =>
      m.id < 0 && !loaded.some((l) => l.id > known && l.role === "user" && l.content === m.content),
  );
  return sent.length > 0 ? [...loaded, ...sent] : loaded;
}

/** Под этим названием чат ждёт, пока ему придумают своё (см. `titles.rs`). */
/** Так пустой чат называется в базе. Показывать через `chatTitle`. */
const NEW_CHAT = "Новый чат";

/** Последний чат, который ещё не завершили. */
function openChat(sessions: ChatSessionRow[]): ChatSessionRow | undefined {
  return sessions.find((s) => s.kind === "main" && !s.finished_at);
}

/** Название чата для показа: пока своего нет, стандартное на языке окна. */
export function chatTitle(title: string): string {
  return [NEW_CHAT, "Новая сессия", "Основная сессия"].includes(title) ? t("Новый чат") : title;
}

/** Сколько список моделей CLI считается свежим. */
const MODELS_FRESH_MS = 10 * 60_000;
/** Пауза перед новым запросом, если программа не ответила. */
const MODELS_RETRY_MS = 30_000;

function newStream(): SessionStreamState {
  return { text: "", tools: [], blocks: [], startedAt: Date.now() };
}

export interface EntriesScopeSnapshot {
  projectKey: string;
  fileId: number | null;
  sceneLabel: string | null | undefined;
  filterPreset: FilterPreset;
  searchQuery: string;
}

export function makeProjectKey(
  project: Pick<RetrProjectState, "game_root" | "target_lang"> | null,
): string | null {
  if (!project) return null;
  return `${normalizeGameRoot(project.game_root)}::${project.target_lang.trim().toLowerCase()}`;
}

function normalizeGameRoot(path: string): string {
  return path.trim().replace(/\\/g, "/").replace(/\/+$/, "").toLowerCase();
}

export function isSameOpenProject(
  project: Pick<RetrProjectState, "game_root" | "target_lang"> | null,
  gameRoot: string,
  targetLang?: string | null,
): boolean {
  if (!project) return false;
  if (normalizeGameRoot(project.game_root) !== normalizeGameRoot(gameRoot)) return false;
  if (!targetLang || !targetLang.trim()) return false;
  return project.target_lang.trim().toLowerCase() === targetLang.trim().toLowerCase();
}

/** «Главная» открыта: раздел «Начало» или один из разделов настроек (`settingsOpen`). */
export function isStartScreenVisible(
  state: Pick<RetrState, "startScreenMode" | "project" | "settingsOpen">,
): boolean {
  if (state.settingsOpen || state.startScreenMode === "open") return true;
  if (state.startScreenMode === "closed") return false;
  return !state.project;
}

export function hasOpenModalDialog(): boolean {
  return typeof document !== "undefined" && document.querySelector('[aria-modal="true"]') !== null;
}

/** Открытая Библия спрашивает про несохранённое, прежде чем её закроют. */
let bibleGuard: (() => Promise<boolean>) | null = null;
let leavingBible = false;

export function setBibleGuard(guard: (() => Promise<boolean>) | null): void {
  bibleGuard = guard;
}

export function sameEntriesScope(
  a: EntriesScopeSnapshot | null,
  b: EntriesScopeSnapshot | null,
): boolean {
  if (!a || !b) return false;
  return (
    a.projectKey === b.projectKey &&
    a.fileId === b.fileId &&
    a.sceneLabel === b.sceneLabel &&
    a.filterPreset === b.filterPreset &&
    a.searchQuery === b.searchQuery
  );
}

export interface SessionComposerAttachment {
  attachment: EntryAttachment | null;
  label: string | null;
  dismissed: boolean;
}

export function formatEntryContextLabel(
  entry: Pick<EntryRow, "order_index" | "file_id">,
  files?: ReadonlyArray<{ id: number; rel_tl_path: string }> | null,
): string {
  const file = files?.find((f) => f.id === entry.file_id)?.rel_tl_path;
  return t("{rest}реплика {order_index}", {
    rest: file ? `${file}, ` : "",
    order_index: entry.order_index + 1,
  });
}

export function entryToAttachment(
  entry: Pick<EntryRow, "id" | "file_id" | "scene_label">,
): EntryAttachment {
  return {
    entry_id: entry.id,
    file_id: entry.file_id,
    scene_label: entry.scene_label,
  };
}

let entriesReqSeq = 0;
let batchRefreshTimer: ReturnType<typeof setTimeout> | undefined;
let messagesReqSeq = 0;
let openProjectReqSeq = 0;
const inFlightDraftCommits = new Map<string, Promise<boolean>>();
let lastSyncedUnsavedDrafts = -1;
let lastSyncedPendingSaves = -1;

export function countDirtyManualDrafts(state: Pick<RetrState, "drafts" | "entries">): number {
  const entryMap = new Map(state.entries.map((e) => [e.id, e]));
  let count = 0;
  for (const [idStr, text] of Object.entries(state.drafts)) {
    const id = Number(idStr);
    if (!Number.isFinite(id)) continue;
    const row = entryMap.get(id);
    if (!row || row.current_text !== text) {
      count += 1;
    }
  }
  return count;
}

function syncBackendUnsavedState(
  state: Pick<RetrState, "drafts" | "entries" | "pendingDraftSavesCount" | "bibleDirty">,
): void {
  const unsavedDrafts = countDirtyManualDrafts(state) + (state.bibleDirty ? 1 : 0);
  const pendingSaves = state.pendingDraftSavesCount;
  if (unsavedDrafts === lastSyncedUnsavedDrafts && pendingSaves === lastSyncedPendingSaves) {
    return;
  }
  lastSyncedUnsavedDrafts = unsavedDrafts;
  lastSyncedPendingSaves = pendingSaves;
  if (typeof api.appSetUnsavedState === "function") {
    void api.appSetUnsavedState(unsavedDrafts, pendingSaves).catch(() => {});
  }
}

function formatSkippedEntriesSummary(skipped: ExportSkippedEntry[]): string {
  const preview = skipped
    .slice(0, 3)
    .map(
      (item) =>
        `${item.rel_tl_path} #${item.order_index + 1}${item.tl_id ? ` (${item.tl_id})` : ""} (${
          item.reason === "ambiguous" ? t("неоднозначное совпадение") : t("не найдено в файле")
        })`,
    )
    .join("; ");
  const more = skipped.length > 3 ? t(" и ещё {skipped}", { skipped: skipped.length - 3 }) : "";
  return t("Не записано реплик: {skipped} ({preview}{more}). Их перевод сохранён в проекте.", {
    skipped: skipped.length,
    preview,
    more,
  });
}

function previewPaths(paths: string[]): string {
  const more = paths.length > 3 ? t(" и ещё {paths}", { paths: paths.length - 3 }) : "";
  return `${paths.slice(0, 3).join(", ")}${more}`;
}

function formatFailedFilesSummary(failed: ExportFailedFile[]): string {
  const parts: string[] = [];
  const pathsOf = (reason: ExportFailedFile["reason"]) =>
    failed.filter((f) => f.reason === reason).map((f) => f.rel_tl_path);
  const external = pathsOf("external_modified");
  if (external.length > 0)
    parts.push(t("изменены вне ReTR: {previewPaths}", { previewPaths: previewPaths(external) }));
  const encoding = pathsOf("invalid_encoding");
  if (encoding.length > 0)
    parts.push(t("не в UTF-8: {previewPaths}", { previewPaths: previewPaths(encoding) }));
  const other = failed.filter((f) => f.reason === "other");
  if (other.length > 0) {
    parts.push(
      t("ошибка записи: {previewPaths}", {
        previewPaths: previewPaths(other.map((f) => `${f.rel_tl_path} (${tb(f.message)})`)),
      }),
    );
  }
  return t("Не записано файлов: {failed} ({join}).", {
    failed: failed.length,
    join: parts.join("; "),
  });
}

function formatEncodingErrors(paths: string[]): string {
  return t(
    "Файлы не в UTF-8 пропущены при импорте ({paths}): {previewPaths}. Пересохраните их в UTF-8 и нажмите «Обновить из игры».",
    { paths: paths.length, previewPaths: previewPaths(paths) },
  );
}

function errMsg(e: unknown): string {
  return e instanceof IpcError ? e.message : String(e);
}

function buildEntryFilter(
  fileId: number | null,
  sceneLabel: string | null | undefined,
  preset: FilterPreset,
): EntryFilter {
  return {
    file_id: fileId,
    scene_label: typeof sceneLabel === "string" ? sceneLabel : null,
    scene_label_is_null: sceneLabel === null,
    speaker_tag: null,
    review_status:
      preset === "untranslated"
        ? "untranslated"
        : preset === "draft"
          ? "draft"
          : preset === "approved"
            ? "approved"
            : null,
    only_staged: preset === "staged",
    only_conflicts: preset === "conflicts",
    only_qa_issues: preset === "qa",
    only_bookmarked: preset === "bookmarked",
    // Счётчики не учитывают исчезнувшие с диска строки, поэтому рабочие фильтры их тоже скрывают.
    exclude_missing: ["untranslated", "draft", "approved", "qa"].includes(preset),
    offset: null,
    limit: null,
  };
}

let activitySeq = 1;
function mkActivity(role: "user" | "system", text: string, tools?: string[]): ActivityItem {
  return {
    id: `act-${activitySeq++}`,
    role,
    text,
    tools,
    timestamp: Date.now(),
  };
}

export function makeSessionStorageKey(
  project: Pick<RetrProjectState, "game_root" | "target_lang"> | null,
  sessionId: number | null,
): string | null {
  if (!project || sessionId === null) return null;
  return `${project.game_root.toLowerCase()}::${project.target_lang.toLowerCase()}::${sessionId}`;
}

interface RetrState extends Panels {
  uiMode: UiMode;
  startScreenMode: StartScreenMode;
  /** В центре «Агента» вместо чата открыт пакетный перевод. */
  batchOpen: boolean;
  bibleDrawerOpen: boolean;
  bibleInitialSpeaker: string | null;
  /** В открытой Библии есть несохранённые изменения. */
  bibleDirty: boolean;
  /** Чат, в котором агент собирает Библию. */
  bibleBuildSessionId: number | null;
  settingsOpen: boolean;
  settingsTab: SettingsTab;
  homeError: HomeError | null;

  /** Черновики поля ввода, прикрепление контекста и прокрутка на уровне проекта, языка и сессии. */
  composerDrafts: Record<string, string>;
  composerAttachments: Record<string, SessionComposerAttachment>;
  feedScrollByKey: Record<string, number>;

  recentProjects: RecentProjectSummary[];
  project: RetrProjectState | null;
  scenes: SceneSummary[];
  selectedFileId: number | null;
  selectedSceneLabel: string | null | undefined;
  filterPreset: FilterPreset;
  searchQuery: string;

  entries: EntryRow[];
  loadedEntriesScope: EntriesScopeSnapshot | null;
  entriesError: string | null;
  stagedPreview: EntryRow[];
  qaEntries: EntryRow[];
  entriesLoading: boolean;
  bulkActionBusy: boolean;
  selectedEntryId: number | null;
  tmMatch: TmMatch | null;

  /** Черновики активного редактирования по `entry_id` — не теряются при скролле таблицы! */
  drafts: Record<number, string>;
  /** Число выполняющихся асинхронных сохранений черновиков в БД (R6). */
  pendingDraftSavesCount: number;
  /** Пропущенные (несопоставленные/неоднозначные) реплики последнего экспорта (R2). */
  lastExportSkipped: ExportSkippedEntry[];
  /** Выбранный индекс кандидата `pending_staged` по `entry_id` (1/N). */
  candidateIndex: Record<number, number>;

  bible: BibleSnapshot | null;
  preparing: PreparingState | null;
  /** Вопрос о языках на «Главной». `adding`: ещё один перевод для открытой игры. */
  preparePrompt: (DetectedLanguages & { adding?: boolean }) | null;
  activityFeed: ActivityItem[];

  // Stage 3: Endpoints, Multi-Sessions, Streaming, QA Rules, Batch, Ctrl+K
  endpoints: ApiEndpointInfo[];
  activeEndpointId: string | null;
  endpointModels: Record<string, string[]>;
  endpointModelLimits: Record<string, Record<string, number>>;
  endpointModelsLoading: Record<string, boolean>;
  endpointModelsError: Record<string, string | null>;
  // Stage 4A: External CLI/ACP Harnesses (multi-account isolated instances)
  harnesses: HarnessDetectedInfo[];
  harnessPresets: HarnessPresetInfo[];
  activeHarnessId: string | null;
  harnessesLoading: boolean;
  harnessModels: Record<string, HarnessModelInfo[]>;
  harnessModelsLoading: Record<string, boolean>;
  harnessModelsError: Record<string, string | null>;
  /** Когда программу последний раз спрашивали о моделях, мс. */
  harnessModelsAskedAt: Record<string, number>;
  harnessQuotas: HarnessQuotaInfo[];
  harnessQuotasLoading: boolean;
  harnessAuthState: Record<
    string,
    {
      running: boolean;
      message?: string | null;
      url?: string | null;
      needsInput?: boolean;
      error?: string | null;
    }
  >;
  selectedModel: string;
  selectedReasoning: ReasoningMode;
  compactingSessionId: number | null;
  sessions: ChatSessionRow[];
  activeSessionId: number | null;
  messages: ChatMessageRow[];
  messagesSessionId: number | null;
  messagesLoading: boolean;
  streamingBySession: Record<number, SessionStreamState>;
  queuedBySession: Record<number, QueuedMessage[]>;
  lastErrorBySession: Record<number, string | null>;
  qaRules: QaSuppressionRuleRow[];
  batchJobs: BatchJobSummary[];
  inlineEditEntryId: number | null;
  inlineEditBusy: boolean;

  setUiMode: (mode: UiMode) => void;
  toggleUiMode: () => void;
  openStartScreen: () => void;
  returnToWork: () => void;
  enterWithoutProject: () => void;
  setSidebarCollapsed: (collapsed: boolean) => void;
  toggleSidebarCollapsed: () => void;
  setAgentTool: (tool: AgentTool | null) => void;
  setEditorTool: (tool: EditorTool | null) => void;
  /** Закрывает панель текущего экрана или возвращает ту, что была открыта последней. */
  toggleToolPanel: () => void;
  setBatchOpen: (open: boolean) => void;
  setBibleDrawerOpen: (open: boolean, speakerTag?: string | null) => void;
  /** Закрыть Библию, предложив сохранить правки. `false`, если остались в ней. */
  leaveBible: () => Promise<boolean>;
  setBibleDirty: (dirty: boolean) => void;
  /** Без `tab` остаётся последний открытый раздел. */
  setSettingsOpen: (open: boolean, tab?: SettingsTab) => void;
  clearHomeError: () => void;
  setComposerDraft: (key: string, text: string) => void;
  setComposerAttachment: (key: string, value: SessionComposerAttachment | null) => void;
  attachEntryToActiveSession: (entry: EntryRow) => void;
  setFeedScroll: (key: string, scrollTop: number) => void;
  openProjectStagedReview: () => Promise<void>;
  openProjectQaReview: () => Promise<void>;

  loadRecentProjects: () => Promise<void>;
  removeRecentProject: (gameRoot: string) => Promise<void>;
  inspectFolderForOpen: (gameRoot: string) => Promise<void>;
  dismissPreparePrompt: () => void;
  /** Открывает на «Главной» выбор ещё одного языка для текущей игры. */
  addLanguage: () => Promise<void>;
  /** Отвечает на `preparePrompt`: готовит новый перевод или открывает тот, что уже есть. */
  startTranslation: (targetLang: string, sourceLang: string) => Promise<void>;
  /** Язык оригинала открытой игры. Пустая строка: определит модель. */
  setSourceLang: (code: string) => Promise<void>;
  openProject: (gameRoot: string, targetLang?: string | null) => Promise<boolean>;
  prepareProject: (
    gameRoot: string,
    targetLang?: string | null,
    force?: boolean,
  ) => Promise<boolean>;
  /** Перечитывает открытый проект: новые строки игры и внешние изменения в `game/tl/`. */
  refreshFromGame: () => Promise<boolean>;
  cancelPrepare: () => Promise<void>;
  refreshProjectState: () => Promise<void>;

  selectFile: (fileId: number | null, sceneLabel?: string | null) => Promise<void>;
  setFilterPreset: (preset: FilterPreset) => Promise<void>;
  setSearchQuery: (query: string) => Promise<void>;
  resetWorkbenchFilters: () => Promise<void>;
  reloadEntries: () => Promise<void>;
  loadScenes: () => Promise<void>;
  loadQaEntries: () => Promise<void>;
  loadStagedPreview: () => Promise<void>;

  selectEntry: (entryId: number | null) => Promise<void>;
  jumpToEntry: (fileId: number, entryId: number, preset?: FilterPreset) => Promise<void>;

  setDraft: (entryId: number, text: string) => void;
  clearDraft: (entryId: number) => void;
  commitDraft: (entryId: number, reviewStatus?: ReviewStatus | null) => Promise<boolean>;
  flushAllDrafts: () => Promise<boolean>;
  cycleCandidate: (entryId: number, total: number, step?: number) => void;

  toggleBookmark: (entryId: number, bookmarked: boolean) => Promise<void>;
  setReviewStatus: (entryId: number, status: ReviewStatus) => Promise<boolean>;
  approveEntries: (entryIds: number[]) => Promise<void>;

  stageEdits: (
    edits: StageEditInput[],
    meta?: { driverKind?: string; model?: string; summary?: string },
  ) => Promise<boolean>;
  acceptSingle: (
    stagedId: number,
    overrideText?: string | null,
    markApproved?: boolean,
  ) => Promise<boolean>;
  acceptScope: (scope: MergeScope, cleanOnly: boolean, approve?: boolean) => Promise<boolean>;
  rejectScope: (target: RejectTarget) => Promise<boolean>;
  acceptVisibleEntries: (entryRows: EntryRow[], cleanOnly: boolean) => Promise<boolean>;
  rejectVisibleEntries: (entryRows: EntryRow[]) => Promise<boolean>;
  rollbackCheckpoint: (checkpointId: number) => Promise<boolean>;

  loadBible: () => Promise<void>;
  updateStyleRules: (rulesMd: string) => Promise<boolean>;
  setBibleWritePolicy: (policy: BibleWritePolicy) => Promise<boolean>;
  upsertCharacter: (card: CharacterCard) => Promise<boolean>;
  deleteCharacter: (tag: string) => Promise<boolean>;
  upsertGlossaryTerm: (term: GlossaryTermInput) => Promise<boolean>;
  deleteGlossaryTerm: (sourceTerm: string) => Promise<boolean>;
  saveBibleBatch: (batch: BibleSaveBatch) => Promise<boolean>;

  recomputeQa: () => Promise<void>;
  exportTlDetailed: (forceOverwriteExternal?: boolean) => Promise<ExportTlOutcome>;
  exportTl: (forceOverwriteExternal?: boolean) => Promise<boolean>;
  clearLastExportSkipped: () => void;
  openInExplorer: (path?: string | null) => Promise<void>;

  runQuickCommand: (input: string, attachments?: EntryAttachment[]) => Promise<boolean>;
  handleJobProgress: (payload: JobProgressPayload) => void;
  handleJobFinished: (payload: JobFinishedPayload) => void;

  // Stage 3 actions
  loadEndpoints: () => Promise<void>;
  upsertEndpoint: (endpoint: ApiEndpoint, apiKey?: string | null) => Promise<boolean>;
  deleteEndpoint: (id: string) => Promise<void>;
  setActiveEndpoint: (id: string | null) => Promise<void>;
  setEndpointKey: (id: string, key: string) => Promise<boolean>;
  deleteEndpointKey: (id: string) => Promise<void>;
  fetchEndpointModels: (id: string, opts?: { silent?: boolean }) => Promise<string[]>;
  probeEndpointModels: (params: {
    protocol: ApiProtocol;
    baseUrl: string;
    apiKey?: string | null;
    endpointId?: string | null;
  }) => Promise<{ models: string[]; error: string | null }>;
  setEndpointDefaultModel: (id: string, model: string) => Promise<boolean>;
  setEndpointReasoning: (id: string, reasoning: ReasoningMode) => Promise<boolean>;
  // Stage 4A actions: External CLI/ACP Harnesses
  loadHarnesses: () => Promise<void>;
  setActiveHarness: (id: string | null) => Promise<void>;
  upsertHarness: (profile: HarnessProfile, opts?: { silent?: boolean }) => Promise<boolean>;
  deleteHarness: (id: string, wipeProfileData?: boolean) => Promise<boolean>;
  checkHarnessAuth: (id: string) => Promise<HarnessAuthInfo | null>;
  loginHarness: (id: string, provider?: string | null) => Promise<void>;
  submitHarnessAuthInput: (id: string, input: string) => Promise<boolean>;
  cancelHarnessLogin: (id: string) => Promise<void>;
  logoutHarness: (id: string) => Promise<void>;
  handleHarnessAuthEvent: (ev: HarnessAuthEvent) => void;
  fetchHarnessModels: (id: string, opts?: { silent?: boolean }) => Promise<HarnessModelInfo[]>;
  /** Обновляет список в фоне, если он устарел. Возвращает ошибку, если программа не ответила. */
  ensureHarnessModels: (id: string) => Promise<string | null>;
  loadHarnessQuotas: () => Promise<void>;
  setHarnessDefaultModel: (id: string, model: string) => Promise<boolean>;
  setHarnessReasoning: (id: string, reasoning: ReasoningMode) => Promise<boolean>;
  setHarnessModelAndReasoning: (
    id: string,
    model: string,
    reasoning: ReasoningMode,
  ) => Promise<boolean>;
  setSelectedModel: (model: string) => void;
  setSelectedReasoning: (reasoning: ReasoningMode) => Promise<void>;

  loadSessions: () => Promise<void>;
  createSession: (title?: string) => Promise<ChatSessionRow | null>;
  selectSession: (sessionId: number) => Promise<void>;
  renameSession: (sessionId: number, title: string) => Promise<boolean>;
  /** Прячет чат в завершённые. Вернуть его можно сразу из сообщения или из списка. */
  finishSession: (sessionId: number) => Promise<void>;
  resumeSession: (sessionId: number) => Promise<boolean>;
  /** Удаляет чат насовсем, сначала спросив. */
  askDeleteSession: (sessionId: number) => Promise<void>;
  deleteSession: (sessionId: number) => Promise<void>;

  sendAgentPrompt: (
    prompt: string,
    attachments?: EntryAttachment[],
    sessionId?: number,
  ) => Promise<boolean>;
  /** Сообщение работающему агенту: он прочитает его, не останавливаясь. */
  queueMessage: (sessionId: number, text: string, attachments?: EntryAttachment[]) => Promise<void>;
  /** `false`, если агент сообщение уже получил. */
  unqueueMessage: (sessionId: number, id: string) => Promise<boolean>;
  /** Отправляет ждущие сообщения сейчас, прерывая работу, если она идёт. */
  sendQueued: (sessionId: number) => Promise<void>;
  retryLastPrompt: (sessionId?: number | null) => Promise<void>;
  compactSession: (sessionId?: number | null) => Promise<boolean>;
  clearSessionError: (sessionId: number) => void;
  previewMessageRewind: (
    sessionId: number,
    messageId: number,
    mode: "edit" | "delete",
  ) => Promise<MessageRewindPreview | null>;
  deleteChatMessage: (
    sessionId: number,
    messageId: number,
    discardStaged: boolean,
  ) => Promise<boolean>;
  editChatMessage: (
    sessionId: number,
    messageId: number,
    newContent: string,
    discardStaged: boolean,
  ) => Promise<boolean>;
  cancelAgentTurn: (sessionId?: number | null) => Promise<void>;
  buildBibleWithAgent: () => Promise<void>;

  setInlineEditEntryId: (entryId: number | null) => void;
  runInlineEdit: (entryIds: number[], instruction: string) => Promise<boolean>;

  loadBatchJobs: () => Promise<void>;
  startBatch: (config?: Partial<BatchConfig>) => Promise<boolean>;
  pauseBatch: (jobId: number) => Promise<void>;
  resumeBatch: (jobId: number) => Promise<void>;
  cancelBatch: (jobId: number) => Promise<void>;

  loadQaRules: () => Promise<void>;
  resolveQaIssue: (
    entryId: number,
    qaCode: string,
    action: QaAction,
    reason: string,
  ) => Promise<boolean>;
  upsertQaRule: (rule: QaSuppressionRuleInput) => Promise<boolean>;
  deleteQaRule: (ruleId: number) => Promise<boolean>;

  handleAgentEvent: (event: AgentEvent) => void;
}

export const useRetrStore = create<RetrState>()((set, get) => ({
  uiMode: "agent",
  startScreenMode: "auto",
  ...loadPanels(),
  batchOpen: false,
  bibleDrawerOpen: false,
  bibleInitialSpeaker: null,
  bibleDirty: false,
  bibleBuildSessionId: null,
  settingsOpen: false,
  settingsTab: "connections",
  homeError: null,

  composerDrafts: {},
  composerAttachments: {},
  feedScrollByKey: {},

  recentProjects: [],
  project: null,
  scenes: [],
  selectedFileId: null,
  selectedSceneLabel: undefined,
  filterPreset: "all",
  searchQuery: "",

  entries: [],
  loadedEntriesScope: null,
  entriesError: null,
  stagedPreview: [],
  qaEntries: [],
  entriesLoading: false,
  bulkActionBusy: false,
  selectedEntryId: null,
  tmMatch: null,

  drafts: {},
  pendingDraftSavesCount: 0,
  lastExportSkipped: [],
  candidateIndex: {},

  bible: null,
  preparing: null,
  preparePrompt: null,
  activityFeed: [],

  endpoints: [],
  activeEndpointId: null,
  endpointModels: {},
  endpointModelLimits: {},
  endpointModelsLoading: {},
  endpointModelsError: {},
  harnesses: [],
  harnessPresets: [],
  activeHarnessId: null,
  harnessesLoading: false,
  harnessModels: {},
  harnessModelsLoading: {},
  harnessModelsError: {},
  harnessModelsAskedAt: {},
  harnessQuotas: [],
  harnessQuotasLoading: false,
  harnessAuthState: {},
  selectedModel: "",
  selectedReasoning: "auto",
  compactingSessionId: null,
  sessions: [],
  activeSessionId: null,
  messages: [],
  messagesSessionId: null,
  messagesLoading: false,
  streamingBySession: {},
  queuedBySession: {},
  lastErrorBySession: {},
  qaRules: [],
  batchJobs: [],
  inlineEditEntryId: null,
  inlineEditBusy: false,

  setUiMode: (mode) => {
    if (mode === "workbench" && !get().project) {
      return;
    }
    if (get().bibleDrawerOpen && !isStartScreenVisible(get())) {
      void get()
        .leaveBible()
        .then((left) => left && get().setUiMode(mode));
      return;
    }
    set({
      uiMode: mode,
    });
    const cur = get();
    const projKey = makeProjectKey(cur.project);
    if (mode === "workbench" && cur.project && projKey) {
      const targetScope: EntriesScopeSnapshot = {
        projectKey: projKey,
        fileId: cur.selectedFileId,
        sceneLabel: cur.selectedSceneLabel,
        filterPreset: cur.filterPreset,
        searchQuery: cur.searchQuery.trim(),
      };
      if (!sameEntriesScope(cur.loadedEntriesScope, targetScope) && !cur.entriesLoading) {
        void cur.reloadEntries();
      }
      if (!cur.bible) {
        void cur.loadBible();
      }
    }
  },

  toggleUiMode: () => {
    if (!get().project) return;
    const next: UiMode = get().uiMode === "agent" ? "workbench" : "agent";
    get().setUiMode(next);
  },

  openStartScreen: () => {
    if (hasOpenModalDialog()) return;
    set({ startScreenMode: "open", settingsOpen: false });
  },

  returnToWork: () => {
    set({ startScreenMode: "closed", settingsOpen: false });
  },

  enterWithoutProject: () => {
    set({
      uiMode: "agent",
      startScreenMode: "closed",
      settingsOpen: false,
      batchOpen: false,
    });
  },

  setSidebarCollapsed: (collapsed) => {
    set({ sidebarCollapsed: collapsed });
    savePanels(get());
  },
  toggleSidebarCollapsed: () => get().setSidebarCollapsed(!get().sidebarCollapsed),
  setAgentTool: (tool) => {
    set(tool ? { agentTool: tool, lastAgentTool: tool } : { agentTool: null });
    savePanels(get());
  },
  setEditorTool: (tool) => {
    set(tool ? { editorTool: tool, lastEditorTool: tool } : { editorTool: null });
    savePanels(get());
  },
  toggleToolPanel: () => {
    const open = () => {
      const s = get();
      if (s.uiMode === "agent") s.setAgentTool(s.lastAgentTool);
      else s.setEditorTool(s.lastEditorTool);
    };
    const s = get();
    // Развёрнутая Библия занимает место панели: сначала выходим из неё.
    if (s.bibleDrawerOpen) void s.leaveBible().then((left) => left && open());
    else if (s.uiMode === "agent" ? s.agentTool : s.editorTool)
      (s.uiMode === "agent" ? s.setAgentTool : s.setEditorTool)(null);
    else open();
  },
  setBatchOpen: (open) => {
    const show = () => set(open ? { batchOpen: true, uiMode: "agent" } : { batchOpen: false });
    if (!open || !get().bibleDrawerOpen) show();
    else
      void get()
        .leaveBible()
        .then((left) => left && show());
  },

  setBibleDrawerOpen: (open, speakerTag = null) => {
    set({
      bibleDrawerOpen: open,
      bibleInitialSpeaker: open ? speakerTag : null,
    });
    if (open && get().project) {
      void get().loadBible();
    }
  },

  leaveBible: async () => {
    if (!get().bibleDrawerOpen) return true;
    if (leavingBible) return false;
    leavingBible = true;
    try {
      if (bibleGuard && !(await bibleGuard())) return false;
      get().setBibleDrawerOpen(false);
      return true;
    } finally {
      leavingBible = false;
    }
  },

  setBibleDirty: (dirty) => {
    if (get().bibleDirty === dirty) return;
    set({ bibleDirty: dirty });
    syncBackendUnsavedState(get());
  },

  setComposerDraft: (key, text) =>
    set((s) => {
      if (s.composerDrafts[key] === text) return s;
      const next = { ...s.composerDrafts };
      if (text === "") delete next[key];
      else next[key] = text;
      return { composerDrafts: next };
    }),

  setComposerAttachment: (key, value) =>
    set((s) => {
      const next = { ...s.composerAttachments };
      if (value === null) delete next[key];
      else next[key] = value;
      return { composerAttachments: next };
    }),

  attachEntryToActiveSession: (entry) => {
    const key = makeSessionStorageKey(get().project, get().activeSessionId);
    if (!key) return;
    get().setComposerAttachment(key, {
      attachment: entryToAttachment(entry),
      label: formatEntryContextLabel(entry, get().project?.files),
      dismissed: false,
    });
  },

  setFeedScroll: (key, scrollTop) =>
    set((s) => ({
      feedScrollByKey: { ...s.feedScrollByKey, [key]: scrollTop },
    })),

  openProjectStagedReview: async () => {
    set({
      uiMode: "workbench",
      selectedFileId: null,
      selectedSceneLabel: undefined,
      searchQuery: "",
      filterPreset: "staged",
      selectedEntryId: null,
    });
    await get().reloadEntries();
  },

  openProjectQaReview: async () => {
    set({
      uiMode: "workbench",
      selectedFileId: null,
      selectedSceneLabel: undefined,
      searchQuery: "",
      filterPreset: "qa",
      selectedEntryId: null,
    });
    await get().reloadEntries();
  },

  setSettingsOpen: (open, tab) =>
    set((s) => ({
      settingsOpen: open,
      settingsTab: tab ?? s.settingsTab,
    })),
  clearHomeError: () => set({ homeError: null }),

  loadRecentProjects: async () => {
    try {
      const list = await api.retrListRecentProjects();
      set({ recentProjects: list });
    } catch (e) {
      useUiStore.getState().pushToast("error", errMsg(e));
    }
  },

  removeRecentProject: async (gameRoot) => {
    try {
      await api.retrRemoveRecentProject(gameRoot);
      await get().loadRecentProjects();
    } catch (e) {
      useUiStore.getState().pushToast("error", errMsg(e));
    }
  },

  inspectFolderForOpen: async (gameRoot) => {
    const showHome = { startScreenMode: "open", settingsOpen: false } as const;
    set({ homeError: null, preparePrompt: null });
    try {
      const detected = await api.retrDetectLanguages(gameRoot);
      const usual = usualTarget(settingsRef()?.default_tl_language);
      const mine = detected.languages.find((l) => sameLanguage(l, usual));
      if (detected.has_db || mine) {
        await get().openProject(gameRoot, detected.has_db ? detected.recommended_lang : mine);
      } else if (!detected.has_game_dir) {
        set({
          ...showHome,
          homeError: {
            title: t("Это не игра на Ren’Py"),
            detail: t("В папке {gameRoot} нет папки game.", { gameRoot }),
          },
        });
      } else {
        // Перевода на язык пользователя ещё нет: спрашиваем и готовим его на «Главной».
        set({ ...showHome, preparePrompt: detected });
      }
    } catch (e) {
      set({ ...showHome, homeError: { title: t("Папка не открылась"), detail: errMsg(e) } });
    }
  },

  dismissPreparePrompt: () => {
    const adding = get().preparePrompt?.adding;
    set({ preparePrompt: null });
    if (adding) get().returnToWork();
  },

  addLanguage: async () => {
    const project = get().project;
    if (!project || (get().bibleDrawerOpen && !(await get().leaveBible()))) return;
    try {
      const detected = await api.retrDetectLanguages(project.game_root);
      set({
        homeError: null,
        startScreenMode: "open",
        settingsOpen: false,
        preparePrompt: { ...detected, adding: true },
      });
    } catch (e) {
      useUiStore.getState().pushToast("error", errMsg(e));
    }
  },

  startTranslation: async (targetLang, sourceLang) => {
    const prompt = get().preparePrompt;
    if (!prompt) return;
    try {
      if (sourceLang !== (prompt.source_lang ?? "")) {
        await api.retrSetSourceLang(prompt.game_root, sourceLang || null);
      }
    } catch (e) {
      useUiStore.getState().pushToast("error", errMsg(e));
      return;
    }
    const existing = prompt.languages.find((l) => l.toLowerCase() === targetLang.toLowerCase());
    if (existing) await get().openProject(prompt.game_root, existing);
    else await get().prepareProject(prompt.game_root, targetLang);
  },

  setSourceLang: async (code) => {
    const project = get().project;
    if (!project) return;
    try {
      await api.retrSetSourceLang(project.game_root, code || null);
      set((s) =>
        s.project && s.project.game_root === project.game_root
          ? { project: { ...s.project, overview: { ...s.project.overview, source_lang: code } } }
          : {},
      );
    } catch (e) {
      useUiStore.getState().pushToast("error", errMsg(e));
    }
  },

  openProject: async (gameRoot, targetLang) => {
    if (isSameOpenProject(get().project, gameRoot, targetLang)) {
      get().returnToWork();
      return true;
    }
    if (get().bibleDrawerOpen && !(await get().leaveBible())) return false;
    // Перед переключением проекта/языка фиксируем несохранённые черновики и ждём активные записи
    // в текущий проект, чтобы данные не потерялись и не попали в чужую БД (R1).
    if (get().project && (countDirtyManualDrafts(get()) > 0 || get().pendingDraftSavesCount > 0)) {
      const flushed = await get().flushAllDrafts();
      if (!flushed) {
        useUiStore
          .getState()
          .pushToast(
            "warning",
            t(
              "Не удалось сохранить черновики текущего проекта — переключение отменено, чтобы не потерять правки.",
            ),
          );
        return false;
      }
    }
    const reqSeq = ++openProjectReqSeq;
    try {
      const state = await api.retrOpenProject(gameRoot, targetLang);
      if (reqSeq !== openProjectReqSeq) {
        return false;
      }
      const nextProjKey = makeProjectKey(state);
      setActiveProjectKeyForIpc(nextProjKey);
      const firstFileId = state.files[0]?.id ?? null;
      entriesReqSeq += 1;
      messagesReqSeq += 1;
      set({
        project: state,
        startScreenMode: "closed",
        settingsOpen: false,
        homeError: null,
        batchOpen: false,
        preparePrompt: null,
        selectedFileId: firstFileId,
        selectedSceneLabel: undefined,
        filterPreset: "all",
        searchQuery: "",
        scenes: [],
        entries: [],
        loadedEntriesScope: null,
        entriesError: null,
        stagedPreview: [],
        qaEntries: [],
        qaRules: [],
        bible: null,
        bibleBuildSessionId: null,
        inlineEditEntryId: null,
        lastExportSkipped: [],
        sessions: [],
        activeSessionId: null,
        messages: [],
        messagesSessionId: null,
        messagesLoading: false,
        streamingBySession: {},
        queuedBySession: {},
        lastErrorBySession: {},
        compactingSessionId: null,
        batchJobs: [],
        drafts: {},
        candidateIndex: {},
        selectedEntryId: null,
        tmMatch: null,
        activityFeed: [
          mkActivity(
            "system",
            t(
              "Открыт проект «{name}» (tl/{target_lang}): {files_count} файлов, {total_entries} строк.",
              {
                name: state.name,
                target_lang: state.target_lang,
                files_count: state.overview.files_count,
                total_entries: state.overview.total_entries,
              },
            ),
            ["project_overview"],
          ),
        ],
      });
      syncBackendUnsavedState(get());
      const badEncoding = state.import_encoding_errors ?? [];
      if (badEncoding.length > 0) {
        useUiStore.getState().pushToast("error", formatEncodingErrors(badEncoding));
      }
      await Promise.all([
        get().loadRecentProjects(),
        get().loadBible(),
        get().loadStagedPreview(),
        get().loadSessions(),
        get().loadQaRules(),
        get().loadBatchJobs(),
        api.retrListScenes(null).then((scenes) => {
          if (makeProjectKey(get().project) === nextProjKey) {
            set({ scenes });
          }
        }),
      ]);
      if (makeProjectKey(get().project) !== nextProjKey) {
        return false;
      }
      await get().reloadEntries();
      return true;
    } catch (e) {
      if (e instanceof IpcError && e.code === "E_CANCELLED") {
        return false;
      }
      useUiStore.getState().pushToast("error", errMsg(e));
      return false;
    }
  },

  prepareProject: async (gameRoot, targetLang, force = false) => {
    const baselineProjectKey = makeProjectKey(get().project);
    const baselineOpenSeq = openProjectReqSeq;
    try {
      const started = await api.retrPrepareProject(gameRoot, targetLang, force);
      set({
        preparePrompt: null,
        homeError: null,
        startScreenMode: "open",
        settingsOpen: false,
        preparing: {
          jobId: started.job_id,
          gameRoot: started.game_root,
          targetLang: started.target_lang,
          done: 0,
          total: 0,
          message: null,
          baselineProjectKey,
          baselineOpenSeq,
        },
      });
      return true;
    } catch (e) {
      useUiStore.getState().pushToast("error", errMsg(e));
      return false;
    }
  },

  refreshFromGame: async () => {
    const project = get().project;
    const projKey = makeProjectKey(project);
    if (!project || !projKey || get().preparing) return false;
    const { sessions, batchJobs, streamingBySession } = get();
    if (
      Object.keys(streamingBySession).length > 0 ||
      sessions.some((s) => s.status === "running") ||
      batchJobs.some((j) => j.status === "running")
    ) {
      useUiStore
        .getState()
        .pushToast("warning", t("Дождитесь окончания работы агента и повторите обновление."));
      return false;
    }
    // Сначала записываем свои правки: иначе файл с новыми строками игры станет конфликтом.
    if (
      project.overview.dirty_files_count > 0 ||
      countDirtyManualDrafts(get()) > 0 ||
      get().pendingDraftSavesCount > 0
    ) {
      const outcome = await get().exportTlDetailed(false);
      if (outcome.status === "draft_error" || makeProjectKey(get().project) !== projKey) {
        return false;
      }
    }
    const returnToWork = !isStartScreenVisible(get());
    const started = await get().prepareProject(project.game_root, project.target_lang);
    if (started && returnToWork) {
      set((s) => (s.preparing ? { preparing: { ...s.preparing, returnToWork } } : {}));
    }
    return started;
  },

  cancelPrepare: async () => {
    const cur = get().preparing;
    if (!cur) return;
    try {
      const cancelled = await api.retrCancelJob(cur.jobId);
      if (!cancelled) {
        useUiStore.getState().pushToast("warning", t("Задача подготовки уже завершена"));
      } else {
        set((s) => (s.preparing ? { preparing: { ...s.preparing, message: t("Отмена…") } } : {}));
      }
    } catch (e) {
      useUiStore.getState().pushToast("error", errMsg(e));
    }
  },

  refreshProjectState: async () => {
    const prevKey = makeProjectKey(get().project);
    try {
      const state = await api.retrProjectState();
      if (!state) return;
      const stateKey = makeProjectKey(state);
      const currentKey = makeProjectKey(get().project);
      if (prevKey && currentKey && currentKey !== prevKey) {
        return;
      }
      if (currentKey && stateKey && currentKey !== stateKey) {
        return;
      }
      setActiveProjectKeyForIpc(stateKey);
      set({ project: state });
      const scenes = await api.retrListScenes(null);
      if (makeProjectKey(get().project) !== stateKey) return;
      set({ scenes });
      await Promise.all([
        get().loadRecentProjects(),
        get().loadStagedPreview(),
        get().loadSessions(),
        get().loadQaRules(),
        get().loadBatchJobs(),
      ]);
    } catch (e) {
      useUiStore.getState().pushToast("error", errMsg(e));
    }
  },

  selectFile: async (fileId, sceneLabel) => {
    if (get().bibleDrawerOpen && !(await get().leaveBible())) return;
    set({
      selectedFileId: fileId,
      selectedSceneLabel: sceneLabel,
      searchQuery: "",
    });
    await get().reloadEntries();
  },

  setFilterPreset: async (preset) => {
    set({ filterPreset: preset, searchQuery: "" });
    await get().reloadEntries();
  },

  setSearchQuery: async (query) => {
    set({ searchQuery: query });
    await get().reloadEntries();
  },

  resetWorkbenchFilters: async () => {
    set({
      selectedFileId: null,
      selectedSceneLabel: undefined,
      filterPreset: "all",
      searchQuery: "",
    });
    await get().reloadEntries();
  },

  reloadEntries: async () => {
    const { project, selectedFileId, selectedSceneLabel, filterPreset, searchQuery } = get();
    const reqId = ++entriesReqSeq;
    const projectKey = makeProjectKey(project);
    if (!project || !projectKey) {
      set({
        entries: [],
        loadedEntriesScope: null,
        entriesLoading: false,
        entriesError: null,
      });
      return;
    }
    const targetScope: EntriesScopeSnapshot = {
      projectKey,
      fileId: selectedFileId,
      sceneLabel: selectedSceneLabel,
      filterPreset,
      searchQuery: searchQuery.trim(),
    };
    const scopeChanged = !sameEntriesScope(get().loadedEntriesScope, targetScope);
    set({
      entriesLoading: true,
      entriesError: null,
      ...(scopeChanged ? { entries: [], loadedEntriesScope: null } : {}),
    });
    try {
      const q = targetScope.searchQuery;
      const rows = q
        ? await api.retrSearchEntries(q, 300)
        : await api.retrQueryEntries(
            buildEntryFilter(targetScope.fileId, targetScope.sceneLabel, targetScope.filterPreset),
          );
      if (reqId !== entriesReqSeq) return;
      const latest = get();
      const latestKey = makeProjectKey(latest.project);
      if (
        !latestKey ||
        !sameEntriesScope(targetScope, {
          projectKey: latestKey,
          fileId: latest.selectedFileId,
          sceneLabel: latest.selectedSceneLabel,
          filterPreset: latest.filterPreset,
          searchQuery: latest.searchQuery.trim(),
        })
      ) {
        return;
      }
      // Реплика с предложением считается «ждущей» и в остальные состояния не входит.
      const byStatus = ["untranslated", "draft", "approved"].includes(targetScope.filterPreset);
      set({
        entries: byStatus && !q ? rows.filter((e) => e.pending_staged.length === 0) : rows,
        loadedEntriesScope: targetScope,
        entriesLoading: false,
        entriesError: null,
      });
    } catch (e) {
      if (reqId !== entriesReqSeq) return;
      const msg = errMsg(e);
      set({
        entries: [],
        loadedEntriesScope: null,
        entriesLoading: false,
        entriesError: msg,
      });
      useUiStore.getState().pushToast("error", msg);
    }
  },

  loadScenes: async () => {
    const projKey = makeProjectKey(get().project);
    if (!projKey) return;
    try {
      const scenes = await api.retrListScenes(null);
      if (makeProjectKey(get().project) === projKey) set({ scenes });
    } catch {
      // Карта останется с прежними числами до следующего обновления.
    }
  },

  loadQaEntries: async () => {
    const projKey = makeProjectKey(get().project);
    if (!projKey) return;
    try {
      const rows = await api.retrQueryEntries({
        file_id: null,
        scene_label: null,
        speaker_tag: null,
        review_status: null,
        only_staged: false,
        only_conflicts: false,
        only_qa_issues: true,
        only_bookmarked: false,
        offset: null,
        limit: 500,
      });
      if (makeProjectKey(get().project) !== projKey) return;
      set({ qaEntries: rows });
    } catch (e) {
      useUiStore.getState().pushToast("error", errMsg(e));
    }
  },

  loadStagedPreview: async () => {
    const projKey = makeProjectKey(get().project);
    if (!projKey) {
      set({ stagedPreview: [] });
      return;
    }
    try {
      const rows = await api.retrQueryEntries({
        file_id: null,
        scene_label: null,
        speaker_tag: null,
        review_status: null,
        only_staged: true,
        only_conflicts: false,
        only_qa_issues: false,
        only_bookmarked: false,
        offset: null,
        limit: 6,
      });
      if (makeProjectKey(get().project) !== projKey) return;
      set({ stagedPreview: rows });
    } catch {
      if (makeProjectKey(get().project) === projKey) {
        set({ stagedPreview: [] });
      }
    }
  },

  selectEntry: async (entryId) => {
    const projKey = makeProjectKey(get().project);
    set({ selectedEntryId: entryId, tmMatch: null });
    if (entryId === null) return;
    const row = get().entries.find((e) => e.id === entryId);
    if (!row || !row.original_text.trim()) return;
    try {
      const tm = await api.retrFindTmExact(row.original_text);
      if (get().selectedEntryId === entryId && makeProjectKey(get().project) === projKey) {
        set({ tmMatch: tm });
      }
    } catch {
      // ignore TM lookup failure
    }
  },

  jumpToEntry: async (fileId, entryId, preset = "all") => {
    set({
      uiMode: "workbench",
      selectedFileId: fileId,
      selectedSceneLabel: undefined,
      filterPreset: preset,
      searchQuery: "",
      selectedEntryId: entryId,
    });
    await get().reloadEntries();
    await get().selectEntry(entryId);
  },

  setDraft: (entryId, text) => {
    set((s) => ({
      drafts: { ...s.drafts, [entryId]: text },
    }));
    syncBackendUnsavedState(get());
  },

  clearDraft: (entryId) => {
    set((s) => {
      if (!(entryId in s.drafts)) return s;
      const next = { ...s.drafts };
      delete next[entryId];
      return { drafts: next };
    });
    syncBackendUnsavedState(get());
  },

  commitDraft: async (entryId, reviewStatus) => {
    const projKey = makeProjectKey(get().project);
    if (!projKey) return false;
    const flightKey = `${projKey}::${entryId}`;

    // Если уже идёт асинхронное сохранение этой реплики — дожидаемся его завершения,
    // чтобы не потерять более свежий ввод и не плодить гонки записи (R6).
    const existingFlight = inFlightDraftCommits.get(flightKey);
    if (existingFlight) {
      const prevOk = await existingFlight;
      if (makeProjectKey(get().project) !== projKey) return false;
      const afterDraft = get().drafts[entryId];
      const afterEntry = get().entries.find((e) => e.id === entryId);
      if (afterDraft === undefined) return prevOk;
      if (afterEntry && afterDraft === afterEntry.current_text && !reviewStatus) {
        get().clearDraft(entryId);
        return prevOk;
      }
    }

    const draft = get().drafts[entryId];
    const current = get().entries.find((e) => e.id === entryId);
    if (draft === undefined) return true;
    if (current && draft === current.current_text && !reviewStatus) {
      get().clearDraft(entryId);
      return true;
    }

    let runPromise: Promise<boolean> | null = null;
    runPromise = (async (): Promise<boolean> => {
      set((s) => ({ pendingDraftSavesCount: s.pendingDraftSavesCount + 1 }));
      syncBackendUnsavedState(get());
      try {
        const res = await api.retrUpdateEntry(entryId, draft, reviewStatus ?? null);
        if (makeProjectKey(get().project) !== projKey) {
          return false;
        }
        set((s) => {
          const nextDrafts = { ...s.drafts };
          // Удаляем черновик только если пользователь не успел ввести новый текст во время записи!
          if (nextDrafts[entryId] === draft) {
            delete nextDrafts[entryId];
          }
          return {
            drafts: nextDrafts,
            entries: s.entries.map((e) => (e.id === entryId ? res.entry : e)),
            project: s.project ? { ...s.project, overview: res.overview } : null,
          };
        });
        syncBackendUnsavedState(get());
        await get().refreshProjectState();
        return true;
      } catch (e) {
        useUiStore.getState().pushToast("error", errMsg(e));
        return false;
      } finally {
        if (runPromise && inFlightDraftCommits.get(flightKey) === runPromise) {
          inFlightDraftCommits.delete(flightKey);
        }
        set((s) => ({ pendingDraftSavesCount: Math.max(0, s.pendingDraftSavesCount - 1) }));
        syncBackendUnsavedState(get());
      }
    })();

    inFlightDraftCommits.set(flightKey, runPromise);
    return runPromise;
  },

  flushAllDrafts: async () => {
    const projKey = makeProjectKey(get().project);
    if (!projKey) return true;

    for (let pass = 0; pass < 8; pass += 1) {
      // 1. Сначала дожидаемся всех уже запущенных асинхронных записей текущего проекта.
      const prefix = `${projKey}::`;
      const activePromises: Array<Promise<boolean>> = [];
      for (const [k, p] of inFlightDraftCommits.entries()) {
        if (k.startsWith(prefix)) {
          activePromises.push(p);
        }
      }
      if (activePromises.length > 0) {
        const results = await Promise.all(activePromises);
        if (makeProjectKey(get().project) !== projKey) return false;
        if (results.some((ok) => !ok)) return false;
      }

      // 2. Затем фиксируем все оставшиеся черновики в редакторе.
      const pendingIds = Object.keys(get().drafts)
        .map((id) => Number(id))
        .filter((id) => Number.isFinite(id));
      if (pendingIds.length === 0) {
        return true;
      }
      for (const id of pendingIds) {
        const ok = await get().commitDraft(id);
        if (!ok || makeProjectKey(get().project) !== projKey) return false;
      }
    }

    return countDirtyManualDrafts(get()) === 0;
  },

  cycleCandidate: (entryId, total, step = 1) => {
    if (total <= 1) return;
    set((s) => ({
      candidateIndex: {
        ...s.candidateIndex,
        [entryId]: ((s.candidateIndex[entryId] ?? 0) + step + total) % total,
      },
    }));
  },

  toggleBookmark: async (entryId, bookmarked) => {
    const projKey = makeProjectKey(get().project);
    if (!projKey) return;
    try {
      const updated = await api.retrSetBookmarked(entryId, bookmarked);
      if (makeProjectKey(get().project) !== projKey) return;
      set((s) => ({
        entries: s.entries.map((e) => (e.id === entryId ? updated : e)),
      }));
    } catch (e) {
      useUiStore.getState().pushToast("error", errMsg(e));
    }
  },

  setReviewStatus: async (entryId, status) => {
    const projKey = makeProjectKey(get().project);
    if (!projKey) return false;
    try {
      const res = await api.retrSetReviewStatus(entryId, status);
      if (makeProjectKey(get().project) !== projKey) return false;
      set((s) => ({
        entries: s.entries.map((e) => (e.id === entryId ? res.entry : e)),
        project: s.project ? { ...s.project, overview: res.overview } : null,
      }));
      return true;
    } catch (e) {
      useUiStore.getState().pushToast("error", errMsg(e));
      return false;
    }
  },

  approveEntries: async (entryIds) => {
    const projKey = makeProjectKey(get().project);
    if (!projKey || entryIds.length === 0) return;
    try {
      const overview = await api.retrApproveEntries(entryIds);
      if (makeProjectKey(get().project) !== projKey) return;
      set((s) => ({
        project: s.project ? { ...s.project, overview } : null,
      }));
      await get().reloadEntries();
      useUiStore
        .getState()
        .pushToast("info", t("Утверждено строк: {entryIds}", { entryIds: entryIds.length }));
    } catch (e) {
      useUiStore.getState().pushToast("error", errMsg(e));
    }
  },

  stageEdits: async (edits, meta) => {
    const projKey = makeProjectKey(get().project);
    if (!projKey) return false;
    try {
      const rep = await api.retrStageEdits(edits, meta);
      if (makeProjectKey(get().project) !== projKey) return false;
      await Promise.all([get().refreshProjectState(), get().reloadEntries()]);
      set((s) => ({
        activityFeed: [
          ...s.activityFeed,
          mkActivity(
            "system",
            t(
              "Добавлено предложений в буфер (staged): {outcomes} (QA ошибок: {error_count}, предупреждений: {warning_count}).",
              {
                outcomes: rep.outcomes.length,
                error_count: rep.error_count,
                warning_count: rep.warning_count,
              },
            ),
            ["stage_edits", "run_qa"],
          ),
        ],
      }));
      return true;
    } catch (e) {
      useUiStore.getState().pushToast("error", errMsg(e));
      return false;
    }
  },

  acceptSingle: async (stagedId, overrideText, markApproved = false) => {
    const projKey = makeProjectKey(get().project);
    if (!projKey) return false;
    try {
      const res = await api.retrAcceptSingle(stagedId, overrideText ?? null, markApproved);
      if (makeProjectKey(get().project) !== projKey) return false;
      set((s) => ({
        project: s.project
          ? {
              ...s.project,
              overview: res.overview,
              files: res.files,
              checkpoints: res.checkpoints,
            }
          : null,
      }));
      await Promise.all([
        get().reloadEntries(),
        get().loadStagedPreview(),
        get().loadRecentProjects(),
      ]);
      const checkpointId = res.report.checkpoint_id;
      useUiStore
        .getState()
        .pushToast("info", markApproved ? t("Реплика утверждена") : t("Сохранено в черновик"), {
          label: t("Отменить"),
          brief: true,
          run: () => {
            if (checkpointId !== null) void get().rollbackCheckpoint(checkpointId);
          },
        });
      return true;
    } catch (e) {
      useUiStore.getState().pushToast("error", errMsg(e));
      return false;
    }
  },

  acceptScope: async (scope, cleanOnly, approve = false) => {
    const projKey = makeProjectKey(get().project);
    if (!projKey || get().bulkActionBusy) return false;
    set({ bulkActionBusy: true });
    try {
      // Сначала сохраняем любые незафиксированные ручные черновики, чтобы их rev вырос в БД
      // и устаревшие staged-кандидаты гарантированно пропустились как конфликты.
      const flushed = await get().flushAllDrafts();
      if (!flushed || makeProjectKey(get().project) !== projKey) return false;
      const res = await api.retrAcceptScope(scope, cleanOnly, approve);
      if (makeProjectKey(get().project) !== projKey) return false;
      set((s) => ({
        project: s.project
          ? {
              ...s.project,
              overview: res.overview,
              files: res.files,
              checkpoints: res.checkpoints,
            }
          : null,
        activityFeed: [
          ...s.activityFeed,
          mkActivity(
            "system",
            t(
              "{rest}: принято {accepted_count}, пропущено конфликтов {skipped_conflicts}, конкурирующих {skipped_competing}, QA {skipped_qa}.",
              {
                rest: approve ? t("Утверждение") : t("Приём в черновики"),
                accepted_count: res.report.accepted_count,
                skipped_conflicts: res.report.skipped_conflicts,
                skipped_competing: res.report.skipped_competing,
                skipped_qa: res.report.skipped_qa,
              },
            ),
            ["accept_scope"],
          ),
        ],
      }));
      await Promise.all([
        get().reloadEntries(),
        get().loadStagedPreview(),
        get().loadRecentProjects(),
      ]);
      const skippedTotal =
        res.report.skipped_conflicts + res.report.skipped_competing + res.report.skipped_qa;
      const done = `${approve ? t("Утверждено") : t("Принято в черновики")}: ${res.report.accepted_count}`;
      const checkpointId = res.report.checkpoint_id;
      useUiStore.getState().pushToast(
        res.report.accepted_count > 0 ? "info" : "warning",
        skippedTotal > 0 ? t("{done}, пропущено: {skippedTotal}", { done, skippedTotal }) : done,
        checkpointId !== null
          ? {
              label: t("Отменить"),
              brief: true,
              run: () => void get().rollbackCheckpoint(checkpointId),
            }
          : undefined,
      );
      return true;
    } catch (e) {
      useUiStore.getState().pushToast("error", errMsg(e));
      return false;
    } finally {
      set({ bulkActionBusy: false });
    }
  },

  rejectScope: async (target) => {
    const projKey = makeProjectKey(get().project);
    if (!projKey) return false;
    const isBulk = target.kind !== "staged_id";
    if (isBulk && get().bulkActionBusy) return false;
    if (isBulk) set({ bulkActionBusy: true });
    try {
      const count = await api.retrRejectScope(target);
      if (makeProjectKey(get().project) !== projKey) return false;
      await Promise.all([get().refreshProjectState(), get().reloadEntries()]);
      useUiStore.getState().pushToast("info", t("Отклонено предложений: {count}", { count }));
      return true;
    } catch (e) {
      useUiStore.getState().pushToast("error", errMsg(e));
      return false;
    } finally {
      if (isBulk) set({ bulkActionBusy: false });
    }
  },

  acceptVisibleEntries: async (entryRows, cleanOnly) => {
    const stagedIds = Array.from(
      new Set(entryRows.flatMap((row) => row.pending_staged.map((c) => c.id))),
    );
    if (stagedIds.length === 0) return false;
    return get().acceptScope({ kind: "staged_ids", staged_ids: stagedIds }, cleanOnly);
  },

  rejectVisibleEntries: async (entryRows) => {
    const stagedIds = Array.from(
      new Set(entryRows.flatMap((row) => row.pending_staged.map((c) => c.id))),
    );
    if (stagedIds.length === 0) return false;
    return get().rejectScope({ kind: "staged_ids", staged_ids: stagedIds });
  },

  rollbackCheckpoint: async (checkpointId) => {
    const projKey = makeProjectKey(get().project);
    if (!projKey) return false;
    // Сначала фиксируем незафиксированные черновики в редакторе, чтобы откат
    // гарантированно увидел более свежую ручную правку и отказал без её потери (R3).
    const flushed = await get().flushAllDrafts();
    if (!flushed) return false;
    if (makeProjectKey(get().project) !== projKey) return false;
    try {
      const res = await api.retrRollbackCheckpoint(checkpointId);
      if (makeProjectKey(get().project) !== projKey) return false;
      set((s) => ({
        project: s.project
          ? {
              ...s.project,
              overview: res.overview,
              files: res.files,
              checkpoints: res.checkpoints,
            }
          : null,
        activityFeed: [
          ...s.activityFeed,
          mkActivity(
            "system",
            t("Откачен чекпоинт #{checkpointId}: восстановлено записей {restored_count}.", {
              checkpointId,
              restored_count: res.restored_count,
            }),
            ["rollback_checkpoint"],
          ),
        ],
      }));
      await Promise.all([
        get().reloadEntries(),
        get().loadBible(),
        get().loadStagedPreview(),
        get().loadRecentProjects(),
      ]);
      const selId = get().selectedEntryId;
      if (selId !== null && makeProjectKey(get().project) === projKey) {
        await get().selectEntry(selId);
      }
      useUiStore.getState().pushToast(
        "info",
        t("Чекпоинт откачен (восстановлено: {restored_count})", {
          restored_count: res.restored_count,
        }),
      );
      return true;
    } catch (e) {
      if (e instanceof IpcError && e.code === "E_CONFLICT") {
        useUiStore.getState().pushToast("warning", e.message);
        await useUiStore.getState().confirm({
          title: t("Откат остановлен: есть более свежие правки"),
          message: e.message,
          buttons: [{ id: "keep", label: t("Сохранить текущую редакцию"), variant: "primary" }],
        });
      } else {
        useUiStore.getState().pushToast("error", errMsg(e));
      }
      return false;
    }
  },

  loadBible: async () => {
    const projKey = makeProjectKey(get().project);
    if (!projKey) return;
    try {
      const bible = await api.retrGetBible();
      if (makeProjectKey(get().project) !== projKey) return;
      set({ bible });
    } catch (e) {
      useUiStore.getState().pushToast("error", errMsg(e));
    }
  },

  updateStyleRules: async (rulesMd) => {
    try {
      const res = await api.retrUpdateStyleRules(rulesMd);
      set((s) => ({
        bible: res.bible,
        project: s.project
          ? { ...s.project, overview: res.overview, checkpoints: res.checkpoints }
          : null,
      }));
      useUiStore.getState().pushToast("info", t("Правила стиля сохранены (создан чекпоинт)"));
      return true;
    } catch (e) {
      useUiStore.getState().pushToast("error", errMsg(e));
      return false;
    }
  },

  setBibleWritePolicy: async (policy) => {
    try {
      const bible = await api.retrSetBibleWritePolicy(policy);
      set({ bible });
      return true;
    } catch (e) {
      useUiStore.getState().pushToast("error", errMsg(e));
      return false;
    }
  },

  upsertCharacter: async (card) => {
    try {
      const res = await api.retrUpsertCharacter(card);
      set((s) => ({
        bible: res.bible,
        project: s.project
          ? { ...s.project, overview: res.overview, checkpoints: res.checkpoints }
          : null,
      }));
      useUiStore.getState().pushToast("info", t("Персонаж {tag} сохранён", { tag: card.tag }));
      return true;
    } catch (e) {
      useUiStore.getState().pushToast("error", errMsg(e));
      return false;
    }
  },

  deleteCharacter: async (tag) => {
    try {
      const res = await api.retrDeleteCharacter(tag);
      set((s) => ({
        bible: res.bible,
        project: s.project
          ? { ...s.project, overview: res.overview, checkpoints: res.checkpoints }
          : null,
      }));
      useUiStore.getState().pushToast("info", t("Персонаж {tag} удалён (можно откатить)", { tag }));
      return true;
    } catch (e) {
      useUiStore.getState().pushToast("error", errMsg(e));
      return false;
    }
  },

  upsertGlossaryTerm: async (term) => {
    try {
      const res = await api.retrUpsertGlossaryTerm(term);
      set((s) => ({
        bible: res.bible,
        project: s.project
          ? { ...s.project, overview: res.overview, checkpoints: res.checkpoints }
          : null,
      }));
      await get().reloadEntries();
      useUiStore
        .getState()
        .pushToast(
          "info",
          t("Термин «{source_term}» сохранён, QA пересчитан", { source_term: term.source_term }),
        );
      return true;
    } catch (e) {
      useUiStore.getState().pushToast("error", errMsg(e));
      return false;
    }
  },

  deleteGlossaryTerm: async (sourceTerm) => {
    try {
      const res = await api.retrDeleteGlossaryTerm(sourceTerm);
      set((s) => ({
        bible: res.bible,
        project: s.project
          ? { ...s.project, overview: res.overview, checkpoints: res.checkpoints }
          : null,
      }));
      await get().reloadEntries();
      useUiStore.getState().pushToast("info", t("Термин «{sourceTerm}» удалён", { sourceTerm }));
      return true;
    } catch (e) {
      useUiStore.getState().pushToast("error", errMsg(e));
      return false;
    }
  },

  saveBibleBatch: async (batch) => {
    try {
      const res = await api.retrSaveBibleBatch(batch);
      set((s) => ({
        bible: res.bible,
        project: s.project
          ? { ...s.project, overview: res.overview, checkpoints: res.checkpoints }
          : null,
      }));
      if (batch.glossary.length > 0) {
        void get().reloadEntries();
      }
      useUiStore
        .getState()
        .pushToast(
          "info",
          batch.glossary.length > 0
            ? t("Библия сохранена, QA пересчитан")
            : t("Изменения Библии сохранены"),
        );
      return true;
    } catch (e) {
      useUiStore.getState().pushToast("error", errMsg(e));
      return false;
    }
  },

  recomputeQa: async () => {
    try {
      const overview = await api.retrRecomputeQa();
      set((s) => ({
        project: s.project ? { ...s.project, overview } : null,
      }));
      await Promise.all([get().reloadEntries(), get().loadQaEntries()]);
      useUiStore.getState().pushToast(
        "info",
        t("QA пересчитан: {qa_error_count} ошибок, {qa_warning_count} предупреждений", {
          qa_error_count: overview.qa_error_count,
          qa_warning_count: overview.qa_warning_count,
        }),
      );
    } catch (e) {
      useUiStore.getState().pushToast("error", errMsg(e));
    }
  },

  clearLastExportSkipped: () => set({ lastExportSkipped: [] }),

  exportTlDetailed: async (forceOverwriteExternal = false): Promise<ExportTlOutcome> => {
    const projKey = makeProjectKey(get().project);
    if (!projKey) {
      return { status: "error", message: t("Сначала откройте проект.") };
    }
    const flushed = await get().flushAllDrafts();
    if (!flushed) {
      return {
        status: "draft_error",
        message: t(
          "Не удалось сохранить несохранённые правки в базу данных. Ввод сохранён в редакторе.",
        ),
      };
    }
    if (makeProjectKey(get().project) !== projKey) {
      return { status: "error", message: t("Во время записи открыли другой проект.") };
    }
    try {
      const res = await api.retrExportTl(forceOverwriteExternal);
      if (makeProjectKey(get().project) !== projKey) {
        return { status: "error", message: t("Во время записи открыли другой проект.") };
      }
      const skipped = res.report.skipped_entries ?? [];
      const failed = res.report.failed_files ?? [];
      const added = res.report.entries_added ?? 0;
      if (added > 0) {
        useUiStore
          .getState()
          .pushToast("info", t("Из файлов игры добавлены новые строки: {added}.", { added }));
        void get().refreshProjectState();
        void get().reloadEntries();
      }
      const problems = [
        failed.length > 0 ? formatFailedFilesSummary(failed) : "",
        skipped.length > 0 ? formatSkippedEntriesSummary(skipped) : "",
      ]
        .filter(Boolean)
        .join(" ");
      set((s) => ({
        lastExportSkipped: skipped,
        project: s.project
          ? {
              ...s.project,
              overview: res.overview,
              files: res.files,
              external_modified: res.external_modified,
            }
          : null,
        activityFeed: [
          ...s.activityFeed,
          mkActivity(
            "system",
            problems
              ? t("{problems} Записано строк: {entries_written}.", {
                  problems,
                  entries_written: res.report.entries_written,
                })
              : t(
                  "Синхронизация в game/tl/ завершена: обновлено файлов {files_exported}, записано строк {entries_written}.",
                  {
                    files_exported: res.report.files_exported,
                    entries_written: res.report.entries_written,
                  },
                ),
            ["export_tl"],
          ),
        ],
      }));
      if (failed.some((f) => f.reason === "external_modified")) {
        const msg = t("{problems} Проверьте внешние изменения или подтвердите перезапись.", {
          problems,
        });
        useUiStore.getState().pushToast("warning", msg);
        return { status: "conflict", message: msg };
      }
      if (failed.length > 0) {
        useUiStore.getState().pushToast("error", problems);
        return { status: "error", message: problems };
      }
      if (skipped.length > 0) {
        useUiStore.getState().pushToast("warning", problems);
        return { status: "skipped", message: problems, skippedEntries: skipped };
      }
      if (countDirtyManualDrafts(get()) > 0 || get().pendingDraftSavesCount > 0) {
        const msg = t("Во время записи появились новые правки. Запишите в игру ещё раз.");
        useUiStore.getState().pushToast("warning", msg);
        return { status: "draft_error", message: msg };
      }
      useUiStore.getState().pushToast(
        "info",
        t("Записано в игру: {files}, {lines}", {
          files: plural(res.report.files_exported, "файл|файла|файлов"),
          lines: plural(res.report.entries_written, "строка|строки|строк"),
        }),
      );
      return {
        status: "ok",
        filesExported: res.report.files_exported,
        entriesWritten: res.report.entries_written,
      };
    } catch (e) {
      if (e instanceof IpcError && e.code === "E_CONFLICT") {
        await get().refreshProjectState();
        const msg = t("{message}. Проверьте внешние изменения или подтвердите перезапись.", {
          message: e.message,
        });
        useUiStore.getState().pushToast("warning", msg);
        return { status: "conflict", message: msg };
      }
      const msg = errMsg(e);
      useUiStore.getState().pushToast("error", msg);
      return { status: "error", message: msg };
    }
  },

  exportTl: async (forceOverwriteExternal = false) => {
    const outcome = await get().exportTlDetailed(forceOverwriteExternal);
    return outcome.status === "ok";
  },

  openInExplorer: async (path) => {
    try {
      await api.retrOpenInExplorer(path ?? null);
    } catch (e) {
      useUiStore.getState().pushToast("error", errMsg(e));
    }
  },

  runQuickCommand: async (raw, attachments) => {
    const trimmed = raw.trim();
    if (!trimmed) return false;
    set((s) => ({
      activityFeed: [...s.activityFeed, mkActivity("user", trimmed)],
    }));

    const lower = trimmed.toLowerCase();
    if (lower === "/qa" || lower === "/lint") {
      await get().recomputeQa();
      const ov = get().project?.overview;
      if (ov) {
        set((s) => ({
          activityFeed: [
            ...s.activityFeed,
            mkActivity(
              "system",
              t(
                "QA-проверка завершена: {qa_error_count} ошибок, {qa_warning_count} предупреждений.",
                { qa_error_count: ov.qa_error_count, qa_warning_count: ov.qa_warning_count },
              ),
              ["run_qa"],
            ),
          ],
        }));
      }
      return true;
    }
    if (lower === "/sync" || lower === "/export") {
      await get().exportTl(false);
      return true;
    }
    if (lower === "/bible") {
      get().setBibleDrawerOpen(true);
      set((s) => ({
        activityFeed: [
          ...s.activityFeed,
          mkActivity("system", t("Открыл Библию перевода."), ["get_bible"]),
        ],
      }));
      return true;
    }
    if (lower === "/compact") {
      return get().compactSession();
    }
    if (lower === "/batch") {
      get().setBatchOpen(true);
      return true;
    }
    if (lower === "/workbench") {
      set({ uiMode: "workbench" });
      return true;
    }
    if (lower.startsWith("/search ")) {
      const q = trimmed.slice(8).trim();
      set({ uiMode: "workbench", searchQuery: q });
      await get().reloadEntries();
      return true;
    }

    const sid = get().activeSessionId;
    if (sid !== null && (get().streamingBySession[sid] || get().queuedBySession[sid]?.length)) {
      const idle = !get().streamingBySession[sid];
      await get().queueMessage(sid, trimmed, attachments);
      // Агент стоит, а над полем остались неотправленные: уходят все вместе.
      if (idle) await get().sendQueued(sid);
      return true;
    }
    return get().sendAgentPrompt(trimmed, attachments);
  },

  handleJobProgress: (payload) => {
    const cur = get().preparing;
    if (!cur || cur.jobId !== payload.job_id) return;
    set({
      preparing: {
        ...cur,
        done: payload.done,
        total: payload.total,
        message: payload.message,
      },
    });
  },

  handleJobFinished: (payload) => {
    const cur = get().preparing;
    if (!cur || cur.jobId !== payload.job_id) return;
    set({ preparing: null });
    const projectName = cur.gameRoot.split(/[\\/]/).filter(Boolean).pop() ?? cur.gameRoot;
    const wasOnHome = isStartScreenVisible(get());
    // Если пользователь сам перешёл в другой раздел «Главной», не уводим его оттуда.
    if (cur.returnToWork && !get().settingsOpen) get().returnToWork();

    const targetKey = makeProjectKey({
      game_root: cur.gameRoot,
      target_lang: cur.targetLang,
    });
    // Проект уже открыт: openProject для него ничего не делает, поэтому обновляем данные на месте.
    // Нужно и после отмены или ошибки — часть файлов могла измениться.
    const refreshOpenProject = async () => {
      await get().refreshProjectState();
      await Promise.all([get().loadBible(), get().loadQaEntries(), get().reloadEntries()]);
    };
    const targetIsOpen = makeProjectKey(get().project) === targetKey;

    if (payload.cancelled) {
      if (targetIsOpen) void refreshOpenProject();
      useUiStore.getState().pushToast("warning", t("Подготовка проекта отменена"));
      return;
    }
    const rep = payload.report;
    if (rep && "error" in rep) {
      if (targetIsOpen) void refreshOpenProject();
      if (wasOnHome && !cur.returnToWork) {
        set({
          homeError: {
            title: t("Не удалось подготовить {projectName}", { projectName }),
            detail: tb(rep.error),
            retry: { gameRoot: cur.gameRoot, targetLang: cur.targetLang },
          },
        });
      } else {
        useUiStore.getState().pushToast("error", tb(rep.error));
      }
      return;
    }
    const tlRep = rep as TlPrepReport | null;
    if (tlRep?.import_report?.conflicts && tlRep.import_report.conflicts.length > 0) {
      useUiStore.getState().pushToast(
        "warning",
        t(
          "При импорте обнаружены конфликты с локальными правками ({conflicts}): {join}. Локальные изменения сохранены.",
          {
            conflicts: tlRep.import_report.conflicts.length,
            join: tlRep.import_report.conflicts.slice(0, 3).join(", "),
          },
        ),
      );
    }
    const encodingErrors = tlRep?.import_report?.encoding_errors ?? [];
    if (encodingErrors.length > 0) {
      useUiStore.getState().pushToast("error", formatEncodingErrors(encodingErrors));
    }
    const missingCount = tlRep?.import_report?.entries_missing ?? 0;
    if (missingCount > 0) {
      useUiStore
        .getState()
        .pushToast(
          "warning",
          t(
            "Строк больше нет в файлах игры: {missingCount}. Их переводы сохранены в базе и отмечены «нет на диске».",
            { missingCount },
          ),
        );
    }
    const pushActivity = (text: string, tools: string[]) => {
      set((s) => ({
        activityFeed: [...s.activityFeed, mkActivity("system", text, tools)],
      }));
    };

    let errorSummary: string | null = null;
    if (tlRep) {
      const errorCount = (tlRep.rpyc_errors ?? 0) + (tlRep.rpa_errors ?? 0);
      const details = tlRep.errors ?? [];
      if (errorCount > 0 || details.length > 0) {
        const firstDetails = details.slice(0, 3).map(tb).join("; ");
        errorSummary =
          t("Подготовка проекта «{projectName}» завершена с ошибками: ", { projectName }) +
          t("RPA ошибок {rpa_errors}, RPYC ошибок {rpyc_errors}", {
            rpa_errors: tlRep.rpa_errors ?? 0,
            rpyc_errors: tlRep.rpyc_errors ?? 0,
          }) +
          (firstDetails ? t(". Детали: {firstDetails}", { firstDetails }) : ".");
        useUiStore.getState().pushToast("error", errorSummary);
      }
    }

    // Не переключаем пользователя, если во время фоновой подготовки он уже открыл другой проект/язык
    // (включая сценарий A → C → A, который отслеживается через openProjectReqSeq).
    const currentKey = makeProjectKey(get().project);
    const userSwitched =
      openProjectReqSeq !== cur.baselineOpenSeq || currentKey !== cur.baselineProjectKey;
    const busyElsewhere = !wasOnHome && get().project !== null;
    if ((userSwitched || busyElsewhere) && currentKey !== targetKey) {
      useUiStore.getState().pushToast(
        "info",
        t("Проект «{projectName}» (tl/{targetLang}) подготовлен.", {
          projectName,
          targetLang: cur.targetLang,
        }),
        {
          label: t("Открыть"),
          run: () => void get().openProject(cur.gameRoot, cur.targetLang),
        },
      );
      if (errorSummary) {
        pushActivity(errorSummary, ["retr-unrpyc --generate-tl", "import_tl_dir"]);
      }
      pushActivity(
        t("Проект «{projectName}» (tl/{targetLang}) подготовлен в фоне.", {
          projectName,
          targetLang: cur.targetLang,
        }),
        ["import_tl_dir"],
      );
      void get().loadRecentProjects();
      return;
    }
    const added = tlRep?.import_report.entries_inserted ?? 0;
    if (targetIsOpen && !errorSummary) {
      useUiStore
        .getState()
        .pushToast(
          "info",
          added > 0
            ? t("Проект обновлён из файлов игры. Новых строк: {added}.", { added })
            : t("Проект обновлён из файлов игры."),
        );
    }
    void (
      targetIsOpen
        ? refreshOpenProject().then(() => true)
        : get().openProject(cur.gameRoot, cur.targetLang)
    ).then((opened) => {
      if (!opened) return;
      if (errorSummary) {
        pushActivity(errorSummary, ["retr-unrpyc --generate-tl", "import_tl_dir"]);
      }
      if (tlRep) {
        pushActivity(
          t(
            "Конвейер tl завершён за {seconds} с: RPA {rpa_processed}, RPYC {rpyc_processed}, добавлено диалогов {dialogues_added}, строк {strings_added}, персонажей {characters_seeded}.",
            {
              seconds: (tlRep.duration_ms / 1000).toFixed(1),
              rpa_processed: tlRep.rpa_processed,
              rpyc_processed: tlRep.rpyc_processed,
              dialogues_added: tlRep.dialogues_added,
              strings_added: tlRep.strings_added,
              characters_seeded: tlRep.import_report.characters_seeded,
            },
          ),
          ["extract_rpa", "retr-unrpyc --generate-tl", "import_tl_dir"],
        );
      }
    });
  },

  // ── Stage 3: API Endpoints, Multi-Sessions, Streaming Agent, Batch & QA Rules ──

  loadEndpoints: async () => {
    try {
      const res = await api.retrEndpointsList();
      const activeEp =
        res.endpoints.find((e) => e.id === res.active_endpoint_id) ?? res.endpoints[0];
      set((s) => ({
        endpoints: res.endpoints,
        activeEndpointId: res.active_endpoint_id,
        selectedModel: s.activeHarnessId
          ? s.selectedModel
          : s.selectedModel || activeEp?.default_model || "",
        selectedReasoning: s.activeHarnessId
          ? s.selectedReasoning
          : (activeEp?.reasoning ?? s.selectedReasoning),
      }));
      if (
        !get().activeHarnessId &&
        activeEp &&
        canAutoFetchModels(activeEp) &&
        !get().endpointModels[activeEp.id]?.length &&
        !get().endpointModelsLoading[activeEp.id]
      ) {
        void get().fetchEndpointModels(activeEp.id, { silent: true });
      }
    } catch {
      // ignore on early boot / mocks
    }
  },

  upsertEndpoint: async (endpoint, apiKey) => {
    try {
      const res = await api.retrEndpointUpsert(endpoint, apiKey ?? null);
      set((s) => ({
        endpoints: res.endpoints,
        activeEndpointId: res.active_endpoint_id,
        ...(!s.activeHarnessId && res.active_endpoint_id === endpoint.id
          ? { selectedModel: endpoint.default_model, selectedReasoning: endpoint.reasoning }
          : {}),
      }));
      useUiStore
        .getState()
        .pushToast("info", t("API Endpoint «{name}» сохранён", { name: endpoint.name }));
      const saved = res.endpoints.find((e) => e.id === endpoint.id);
      if (saved && canAutoFetchModels(saved)) {
        void get().fetchEndpointModels(saved.id, { silent: true });
      }
      return true;
    } catch (e) {
      useUiStore.getState().pushToast("error", errMsg(e));
      return false;
    }
  },

  deleteEndpoint: async (id) => {
    try {
      const res = await api.retrEndpointDelete(id);
      const next = res.endpoints.find((ep) => ep.id === res.active_endpoint_id);
      set((s) => ({
        endpoints: res.endpoints,
        activeEndpointId: res.active_endpoint_id,
        ...(!s.activeHarnessId && s.activeEndpointId === id
          ? {
              selectedModel: next?.default_model ?? "",
              selectedReasoning: next?.reasoning ?? "auto",
            }
          : {}),
      }));
      useUiStore.getState().pushToast("info", t("API Endpoint удалён"));
    } catch (e) {
      useUiStore.getState().pushToast("error", errMsg(e));
    }
  },

  setActiveEndpoint: async (id) => {
    try {
      const res = await api.retrEndpointSetActive(id);
      const ep = res.endpoints.find((e) => e.id === res.active_endpoint_id);
      set({
        endpoints: res.endpoints,
        activeEndpointId: res.active_endpoint_id,
        activeHarnessId: id ? null : get().activeHarnessId,
        selectedModel: ep?.default_model ?? "",
        selectedReasoning: ep?.reasoning ?? "auto",
      });
      if (
        ep &&
        canAutoFetchModels(ep) &&
        !get().endpointModels[ep.id]?.length &&
        !get().endpointModelsLoading[ep.id]
      ) {
        void get().fetchEndpointModels(ep.id, { silent: true });
      }
    } catch (e) {
      useUiStore.getState().pushToast("error", errMsg(e));
    }
  },

  setEndpointKey: async (id, key) => {
    try {
      const res = await api.retrEndpointKeySet(id, key);
      set({ endpoints: res.endpoints, activeEndpointId: res.active_endpoint_id });
      useUiStore.getState().pushToast("info", t("API-ключ сохранён в связке ключей ОС"));
      void get().fetchEndpointModels(id, { silent: true });
      return true;
    } catch (e) {
      useUiStore.getState().pushToast("error", errMsg(e));
      return false;
    }
  },

  deleteEndpointKey: async (id) => {
    try {
      const res = await api.retrEndpointKeyDelete(id);
      set({ endpoints: res.endpoints, activeEndpointId: res.active_endpoint_id });
      useUiStore.getState().pushToast("info", t("API-ключ удалён"));
    } catch (e) {
      useUiStore.getState().pushToast("error", errMsg(e));
    }
  },

  fetchEndpointModels: async (id, opts) => {
    const silent = opts?.silent === true;
    set((s) => ({
      endpointModelsLoading: { ...s.endpointModelsLoading, [id]: true },
      endpointModelsError: { ...s.endpointModelsError, [id]: null },
    }));
    try {
      let models: string[];
      const limits: Record<string, number> = {};
      if (typeof api.retrEndpointListModelsInfo === "function") {
        const infos = await api.retrEndpointListModelsInfo(id);
        if (Array.isArray(infos)) {
          models = infos.map((m) => m.id);
          for (const m of infos) {
            if (typeof m.context_limit === "number" && m.context_limit > 0) {
              limits[m.id] = m.context_limit;
            }
          }
        } else {
          models = await api.retrEndpointListModels(id);
        }
      } else {
        models = await api.retrEndpointListModels(id);
      }
      set((s) => ({
        endpointModels: { ...s.endpointModels, [id]: models },
        endpointModelLimits: {
          ...s.endpointModelLimits,
          [id]: { ...(s.endpointModelLimits[id] ?? {}), ...limits },
        },
        endpointModelsLoading: { ...s.endpointModelsLoading, [id]: false },
        endpointModelsError: { ...s.endpointModelsError, [id]: null },
      }));
      if (!silent) {
        useUiStore
          .getState()
          .pushToast("info", t("Загружено моделей: {models}", { models: models.length }));
      }
      return models;
    } catch (e) {
      const msg = errMsg(e);
      set((s) => ({
        endpointModelsLoading: { ...s.endpointModelsLoading, [id]: false },
        endpointModelsError: { ...s.endpointModelsError, [id]: msg },
      }));
      if (!silent) {
        useUiStore.getState().pushToast("error", msg);
      }
      return [];
    }
  },

  probeEndpointModels: async (params) => {
    try {
      // A probe can refer to an unsaved URL. Only fetchEndpointModels updates the saved profile.
      const models = await api.retrEndpointProbeModels(params);
      return { models, error: null };
    } catch (e) {
      return { models: [], error: errMsg(e) };
    }
  },

  setEndpointDefaultModel: async (id, model) => {
    const trimmed = model.trim();
    if (!trimmed) return false;
    const ep = get().endpoints.find((e) => e.id === id);
    if (!ep) return false;
    const payload: ApiEndpoint = {
      id: ep.id,
      name: ep.name,
      protocol: ep.protocol,
      base_url: ep.base_url,
      default_model: trimmed,
      reasoning: ep.reasoning,
      max_concurrency: ep.max_concurrency,
      request_delay_ms: ep.request_delay_ms,
      context_limit: ep.context_limit ?? null,
    };
    try {
      const res = await api.retrEndpointUpsert(payload, null);
      set((s) => ({
        endpoints: res.endpoints,
        activeEndpointId: res.active_endpoint_id,
        selectedModel: !s.activeHarnessId && s.activeEndpointId === id ? trimmed : s.selectedModel,
      }));
      return true;
    } catch (e) {
      useUiStore.getState().pushToast("error", errMsg(e));
      return false;
    }
  },

  setEndpointReasoning: async (id, reasoning) => {
    const ep = get().endpoints.find((e) => e.id === id);
    if (!ep) return false;
    set((s) => ({
      selectedReasoning:
        !s.activeHarnessId && (s.activeEndpointId === id || !s.activeEndpointId)
          ? reasoning
          : s.selectedReasoning,
      endpoints: s.endpoints.map((item) => (item.id === id ? { ...item, reasoning } : item)),
    }));
    const payload: ApiEndpoint = {
      id: ep.id,
      name: ep.name,
      protocol: ep.protocol,
      base_url: ep.base_url,
      default_model: ep.default_model,
      reasoning,
      max_concurrency: ep.max_concurrency,
      request_delay_ms: ep.request_delay_ms,
      context_limit: ep.context_limit ?? null,
    };
    try {
      const res = await api.retrEndpointUpsert(payload, null);
      set({
        endpoints: res.endpoints,
        activeEndpointId: res.active_endpoint_id,
      });
      return true;
    } catch (e) {
      useUiStore.getState().pushToast("error", errMsg(e));
      return false;
    }
  },

  // ── Stage 4A: External CLI/ACP Harnesses ─────────────────────────────────

  loadHarnesses: async () => {
    if (typeof api.retrHarnessesDetect !== "function") return;
    set({ harnessesLoading: true });
    // Списки с прошлого раза видны сразу, пока программы ищутся и отвечают.
    void api
      .retrHarnessSavedModels()
      .then((saved) => set((s) => ({ harnessModels: { ...saved, ...s.harnessModels } })))
      .catch(() => undefined);
    try {
      const res = await api.retrHarnessesDetect();
      const activeH = res.harnesses.find((h) => h.id === res.active_harness_id) ?? null;
      set((s) => ({
        harnesses: res.harnesses,
        harnessPresets: res.presets?.length ? res.presets : s.harnessPresets,
        activeHarnessId: res.active_harness_id,
        harnessesLoading: false,
        selectedModel: activeH ? activeH.default_model : s.selectedModel,
        selectedReasoning: activeH ? activeH.reasoning : s.selectedReasoning,
      }));
      if (activeH) void get().ensureHarnessModels(activeH.id);
    } catch {
      set({ harnessesLoading: false });
    }
  },

  setActiveHarness: async (id) => {
    const prev = get().harnesses.find((h) => h.id === id) ?? null;
    if (id !== null && prev && !prev.installed) {
      useUiStore
        .getState()
        .pushToast(
          "error",
          t(
            "CLI для «{name}» не установлен на ПК — установите программу или укажите путь к бинарнику в Настройках.",
            { name: prev.name },
          ),
        );
      return;
    }
    try {
      const res = await api.retrHarnessSetActive(id);
      const activeH = res.harnesses.find((h) => h.id === res.active_harness_id) ?? null;
      // Инвариант: выбор CLI снимает активность API Endpoint без лишнего IPC-запроса.
      const nextEndpointId = id !== null ? null : get().activeEndpointId;
      const source =
        activeH ?? get().endpoints.find((e) => e.id === nextEndpointId) ?? get().endpoints[0];
      set((s) => ({
        harnesses: res.harnesses,
        harnessPresets: res.presets?.length ? res.presets : s.harnessPresets,
        activeHarnessId: res.active_harness_id,
        activeEndpointId: nextEndpointId,
        selectedModel: source?.default_model ?? "",
        selectedReasoning: source?.reasoning ?? "auto",
      }));
      if (activeH) void get().ensureHarnessModels(activeH.id);
    } catch (e) {
      useUiStore.getState().pushToast("error", errMsg(e));
    }
  },

  upsertHarness: async (profile, opts) => {
    const prevHarnesses = get().harnesses;
    const prevPresets = get().harnessPresets;
    const kind = profile.kind ?? undefined;
    const preset = kind ? prevPresets.find((p) => p.kind === kind) : undefined;
    const exists = prevHarnesses.some((h) => h.id === profile.id);

    // Оптимистичное мгновенное обновление UI (без задержки ожидания IPC!)
    set((s) => {
      const nextList = exists
        ? s.harnesses.map((h) =>
            h.id === profile.id
              ? {
                  ...h,
                  name: profile.name,
                  kind: profile.kind ?? h.kind,
                  driver_kind: profile.driver_kind,
                  binary_override: profile.binary_override ?? null,
                  default_model: profile.default_model,
                  reasoning: profile.reasoning,
                  extra_args: profile.extra_args,
                  strict_isolation: profile.strict_isolation,
                }
              : h,
          )
        : [
            ...s.harnesses,
            {
              id: profile.id,
              name: profile.name,
              kind,
              driver_kind: profile.driver_kind,
              installed: preset?.installed ?? false,
              binary_path: preset?.binary_path ?? null,
              version: preset?.version ?? null,
              auth_status: preset?.installed
                ? ("unauthenticated" as const)
                : ("not_installed" as const),
              auth_account: null,
              auth_detail: preset?.installed
                ? t("Изолированный профиль — нажмите «Войти»")
                : (preset?.install_hint ?? null),
              install_hint: preset?.install_hint,
              login_mode: preset?.login_mode,
              default_model: profile.default_model,
              reasoning: profile.reasoning,
              extra_args: profile.extra_args,
              strict_isolation: profile.strict_isolation,
              binary_override: profile.binary_override ?? null,
              supports_model_listing: true,
            },
          ];
      return {
        harnesses: nextList,
        selectedModel: s.activeHarnessId === profile.id ? profile.default_model : s.selectedModel,
        selectedReasoning:
          s.activeHarnessId === profile.id ? profile.reasoning : s.selectedReasoning,
      };
    });

    try {
      const res = await api.retrHarnessUpsert(profile);
      set((s) => ({
        harnesses: res.harnesses,
        harnessPresets: res.presets?.length ? res.presets : s.harnessPresets,
        activeHarnessId: res.active_harness_id,
        selectedModel: s.activeHarnessId === profile.id ? profile.default_model : s.selectedModel,
        selectedReasoning:
          s.activeHarnessId === profile.id ? profile.reasoning : s.selectedReasoning,
      }));
      if (!opts?.silent) {
        useUiStore
          .getState()
          .pushToast("info", t("Подключение «{name}» сохранено", { name: profile.name }));
      }
      return true;
    } catch (e) {
      set({ harnesses: prevHarnesses });
      useUiStore.getState().pushToast("error", errMsg(e));
      return false;
    }
  },

  deleteHarness: async (id, wipeProfileData = true) => {
    const prevHarnesses = get().harnesses;
    const prevActive = get().activeHarnessId;
    const target = prevHarnesses.find((h) => h.id === id);

    // Оптимистичное мгновенное удаление из списка (0ms задержки)
    set((s) => {
      const nextModels = { ...s.harnessModels };
      delete nextModels[id];
      const nextAuth = { ...s.harnessAuthState };
      delete nextAuth[id];
      const nextAskedAt = { ...s.harnessModelsAskedAt };
      delete nextAskedAt[id];
      return {
        harnesses: s.harnesses.filter((h) => h.id !== id),
        activeHarnessId: s.activeHarnessId === id ? null : s.activeHarnessId,
        harnessModels: nextModels,
        harnessModelsAskedAt: nextAskedAt,
        harnessAuthState: nextAuth,
        harnessQuotas: s.harnessQuotas.filter((q) => q.harness_id !== id),
      };
    });

    try {
      const res = await api.retrHarnessDelete(id, wipeProfileData);
      set((s) => {
        const activeH = res.harnesses.find((h) => h.id === res.active_harness_id) ?? null;
        const activeEp =
          s.endpoints.find((e) => e.id === s.activeEndpointId) ?? s.endpoints[0] ?? null;
        return {
          harnesses: res.harnesses,
          harnessPresets: res.presets?.length ? res.presets : s.harnessPresets,
          activeHarnessId: res.active_harness_id,
          selectedModel: activeH
            ? activeH.default_model
            : prevActive === id
              ? (activeEp?.default_model ?? "")
              : s.selectedModel,
          selectedReasoning: activeH
            ? activeH.reasoning
            : prevActive === id
              ? (activeEp?.reasoning ?? "auto")
              : s.selectedReasoning,
        };
      });
      useUiStore
        .getState()
        .pushToast("info", t("Подключение «{name}» удалено", { name: target?.name ?? id }));
      return true;
    } catch (e) {
      set({ harnesses: prevHarnesses, activeHarnessId: prevActive });
      useUiStore.getState().pushToast("error", errMsg(e));
      return false;
    }
  },

  checkHarnessAuth: async (id) => {
    if (typeof api.retrHarnessAuthCheck !== "function") return null;
    try {
      const auth = await api.retrHarnessAuthCheck(id);
      set((s) => ({
        harnesses: s.harnesses.map((h) =>
          h.id === id
            ? {
                ...h,
                auth_status: auth.status,
                auth_account: auth.account ?? null,
                auth_detail: auth.detail ?? null,
              }
            : h,
        ),
      }));
      if (auth.status === "authenticated") {
        void get().fetchHarnessModels(id, { silent: true });
        void get().loadHarnessQuotas();
      }
      return auth;
    } catch (e) {
      useUiStore.getState().pushToast("error", errMsg(e));
      return null;
    }
  },

  loginHarness: async (id, provider) => {
    set((s) => ({
      harnessAuthState: {
        ...s.harnessAuthState,
        [id]: {
          running: true,
          message: t("Запуск входа…"),
          url: null,
          needsInput: false,
          error: null,
        },
      },
    }));
    try {
      await api.retrHarnessAuthLogin(id, provider);
    } catch (e) {
      const msg = errMsg(e);
      set((s) => ({
        harnessAuthState: {
          ...s.harnessAuthState,
          [id]: { running: false, message: null, url: null, needsInput: false, error: msg },
        },
      }));
      useUiStore.getState().pushToast("error", msg);
    }
  },

  submitHarnessAuthInput: async (id, input) => {
    const trimmed = input.trim();
    if (!trimmed) return false;
    try {
      await api.retrHarnessAuthSubmitInput(id, trimmed);
      set((s) => {
        const prev = s.harnessAuthState[id];
        return {
          harnessAuthState: {
            ...s.harnessAuthState,
            [id]: {
              running: true,
              message: t("Проверяю код авторизации…"),
              url: prev?.url ?? null,
              needsInput: false,
              error: null,
            },
          },
        };
      });
      return true;
    } catch (e) {
      const msg = errMsg(e);
      useUiStore.getState().pushToast("error", msg);
      return false;
    }
  },

  cancelHarnessLogin: async (id) => {
    try {
      await api.retrHarnessAuthCancel(id);
    } catch {
      /* noop */
    }
    set((s) => ({
      harnessAuthState: {
        ...s.harnessAuthState,
        [id]: {
          running: false,
          message: t("Вход отменён"),
          url: null,
          needsInput: false,
          error: null,
        },
      },
    }));
  },

  logoutHarness: async (id) => {
    try {
      const auth = await api.retrHarnessAuthLogout(id);
      set((s) => ({
        harnesses: s.harnesses.map((h) =>
          h.id === id
            ? {
                ...h,
                auth_status: auth.status,
                auth_account: auth.account ?? null,
                auth_detail: auth.detail ?? null,
              }
            : h,
        ),
        harnessAuthState: {
          ...s.harnessAuthState,
          [id]: {
            running: false,
            message: t("Выполнен выход из аккаунта"),
            url: null,
            error: null,
          },
        },
        harnessQuotas: s.harnessQuotas.filter((q) => q.harness_id !== id),
      }));
      useUiStore.getState().pushToast("info", t("Выход из изолированного профиля выполнен"));
    } catch (e) {
      useUiStore.getState().pushToast("error", errMsg(e));
    }
  },

  handleHarnessAuthEvent: (ev) => {
    const id = ev.harness_id;
    if (ev.state === "running" || ev.state === "output" || ev.state === "awaiting_input") {
      set((s) => {
        const prev = s.harnessAuthState[id];
        return {
          harnessAuthState: {
            ...s.harnessAuthState,
            [id]: {
              running: true,
              message: ev.message ?? prev?.message ?? null,
              url: ev.url ?? prev?.url ?? null,
              needsInput:
                ev.state === "awaiting_input" || ev.needs_input === true
                  ? true
                  : (prev?.needsInput ?? false),
              error: null,
            },
          },
        };
      });
      return;
    }

    if (ev.state === "done") {
      const auth = ev.auth;
      set((s) => ({
        harnessAuthState: {
          ...s.harnessAuthState,
          [id]: {
            running: false,
            message:
              auth?.status === "authenticated"
                ? t("Авторизован{rest}", { rest: auth.account ? `: ${auth.account}` : "" })
                : ev.message
                  ? tb(ev.message)
                  : t("Завершено"),
            url: null,
            needsInput: false,
            error: null,
          },
        },
        harnesses: auth
          ? s.harnesses.map((h) =>
              h.id === id
                ? {
                    ...h,
                    auth_status: auth.status,
                    auth_account: auth.account ?? null,
                    auth_detail: auth.detail ?? null,
                  }
                : h,
            )
          : s.harnesses,
      }));
      if (auth?.status === "authenticated") {
        useUiStore.getState().pushToast("info", t("Вход в аккаунт выполнен"));
        // Других подключений нет: сразу выбираем это.
        if (!get().activeHarnessId && get().endpoints.length === 0) {
          void get().setActiveHarness(id);
        }
        void get().fetchHarnessModels(id, { silent: true });
        void get().loadHarnessQuotas();
      }
      return;
    }

    if (ev.state === "error") {
      set((s) => ({
        harnessAuthState: {
          ...s.harnessAuthState,
          [id]: {
            running: false,
            message: null,
            url: null,
            error: ev.message ?? t("Ошибка входа"),
          },
        },
      }));
    }
  },

  fetchHarnessModels: async (id, opts) => {
    const silent = opts?.silent === true;
    set((s) => ({
      harnessModelsLoading: { ...s.harnessModelsLoading, [id]: true },
      harnessModelsError: { ...s.harnessModelsError, [id]: null },
      harnessModelsAskedAt: { ...s.harnessModelsAskedAt, [id]: Date.now() },
    }));
    try {
      const models = await api.retrHarnessListModels(id);
      set((s) => ({
        harnessModels: { ...s.harnessModels, [id]: models },
        harnessModelsLoading: { ...s.harnessModelsLoading, [id]: false },
        harnessModelsError: { ...s.harnessModelsError, [id]: null },
      }));
      if (!silent) {
        useUiStore
          .getState()
          .pushToast("info", t("Загружено моделей CLI: {models}", { models: models.length }));
      }
      return models;
    } catch (e) {
      const msg = errMsg(e);
      set((s) => ({
        harnessModelsLoading: { ...s.harnessModelsLoading, [id]: false },
        harnessModelsError: { ...s.harnessModelsError, [id]: msg },
      }));
      if (!silent) {
        useUiStore.getState().pushToast("error", msg);
      }
      return [];
    }
  },

  ensureHarnessModels: async (id) => {
    const s = get();
    const h = s.harnesses.find((x) => x.id === id);
    if (!h?.installed || !h.supports_model_listing || s.harnessModelsLoading[id]) return null;
    // Пустой список и ошибка тоже ответ: без паузы открытое окно спрашивало бы программу по кругу.
    const pause = s.harnessModelsError[id] ? MODELS_RETRY_MS : MODELS_FRESH_MS;
    if (Date.now() - (s.harnessModelsAskedAt[id] ?? 0) < pause) return null;
    await get().fetchHarnessModels(id, { silent: true });
    return get().harnessModelsError[id] ?? null;
  },

  loadHarnessQuotas: async () => {
    set({ harnessQuotasLoading: true });
    try {
      const quotas = await api.retrHarnessQuotas();
      set({ harnessQuotas: quotas, harnessQuotasLoading: false });
    } catch {
      set({ harnessQuotasLoading: false });
    }
  },

  setHarnessDefaultModel: async (id, model) => {
    const trimmed = model.trim();
    const h = get().harnesses.find((x) => x.id === id);
    if (!h) return false;
    set((s) => ({
      selectedModel: s.activeHarnessId === id ? trimmed : s.selectedModel,
      harnesses: s.harnesses.map((x) => (x.id === id ? { ...x, default_model: trimmed } : x)),
    }));
    return get().upsertHarness(
      {
        id: h.id,
        name: h.name,
        kind: h.kind ?? null,
        driver_kind: h.driver_kind,
        binary_override: h.binary_override,
        default_model: trimmed,
        reasoning: h.reasoning,
        extra_args: h.extra_args,
        strict_isolation: h.strict_isolation,
      },
      { silent: true },
    );
  },

  setHarnessReasoning: async (id, reasoning) => {
    const h = get().harnesses.find((x) => x.id === id);
    if (!h) return false;
    set((s) => ({
      selectedReasoning: s.activeHarnessId === id ? reasoning : s.selectedReasoning,
      harnesses: s.harnesses.map((x) => (x.id === id ? { ...x, reasoning } : x)),
    }));
    return get().upsertHarness(
      {
        id: h.id,
        name: h.name,
        kind: h.kind ?? null,
        driver_kind: h.driver_kind,
        binary_override: h.binary_override,
        default_model: h.default_model,
        reasoning,
        extra_args: h.extra_args,
        strict_isolation: h.strict_isolation,
      },
      { silent: true },
    );
  },

  setHarnessModelAndReasoning: async (id, model, reasoning) => {
    const trimmed = model.trim();
    const h = get().harnesses.find((x) => x.id === id);
    if (!h) return false;
    set((s) => ({
      selectedModel: s.activeHarnessId === id ? trimmed : s.selectedModel,
      selectedReasoning: s.activeHarnessId === id ? reasoning : s.selectedReasoning,
      harnesses: s.harnesses.map((x) =>
        x.id === id ? { ...x, default_model: trimmed, reasoning } : x,
      ),
    }));
    return get().upsertHarness(
      {
        id: h.id,
        name: h.name,
        kind: h.kind ?? null,
        driver_kind: h.driver_kind,
        binary_override: h.binary_override,
        default_model: trimmed,
        reasoning,
        extra_args: h.extra_args,
        strict_isolation: h.strict_isolation,
      },
      { silent: true },
    );
  },

  setSelectedModel: (model) => set({ selectedModel: model }),

  setSelectedReasoning: async (reasoning) => {
    set({ selectedReasoning: reasoning });
    const harnessId = get().activeHarnessId;
    if (harnessId) {
      await get().setHarnessReasoning(harnessId, reasoning);
      return;
    }
    const activeId = get().activeEndpointId ?? get().endpoints[0]?.id ?? null;
    if (activeId) {
      await get().setEndpointReasoning(activeId, reasoning);
    }
  },

  loadSessions: async () => {
    const projKey = makeProjectKey(get().project);
    if (!projKey) {
      messagesReqSeq += 1;
      set({
        sessions: [],
        activeSessionId: null,
        messages: [],
        messagesSessionId: null,
        messagesLoading: false,
      });
      return;
    }
    try {
      let sessions = await api.retrListSessions();
      if (makeProjectKey(get().project) !== projKey) return;
      if (sessions.length === 0) {
        const activeH = get().harnesses.find((h) => h.id === get().activeHarnessId) ?? null;
        const created = await api.retrCreateSession(NEW_CHAT, {
          driverKind: activeH ? activeH.driver_kind : "builtin_api",
          profileId: activeH ? activeH.id : get().activeEndpointId,
          model: get().selectedModel || null,
        });
        if (makeProjectKey(get().project) !== projKey) return;
        sessions = [created];
      }
      const curId = get().activeSessionId;
      const validCur = sessions.some((s) => s.id === curId);
      const nextActive = validCur ? curId : (openChat(sessions)?.id ?? sessions[0]?.id ?? null);
      const sessionChanged = nextActive !== get().messagesSessionId;
      set({
        sessions,
        activeSessionId: nextActive,
        ...(nextActive === null
          ? { messages: [], messagesSessionId: null, messagesLoading: false }
          : sessionChanged
            ? { messages: [], messagesSessionId: null, messagesLoading: true }
            : { messagesLoading: true }),
      });
      if (nextActive !== null) {
        const reqId = ++messagesReqSeq;
        const msgs = await api.retrListMessages(nextActive);
        if (
          reqId !== messagesReqSeq ||
          get().activeSessionId !== nextActive ||
          makeProjectKey(get().project) !== projKey
        ) {
          return;
        }
        set((s) => ({
          messages:
            s.messagesSessionId === nextActive && s.streamingBySession[nextActive]
              ? withSent(msgs, s.messages)
              : msgs,
          messagesSessionId: nextActive,
          messagesLoading: false,
        }));
      }
    } catch {
      set({ messagesLoading: false });
      // ignore if project not open or mock omits retrListSessions
    }
  },

  createSession: async (title) => {
    const projKey = makeProjectKey(get().project);
    if (!projKey) return null;
    try {
      const activeH = get().harnesses.find((h) => h.id === get().activeHarnessId) ?? null;
      const row = await api.retrCreateSession(title?.trim() || NEW_CHAT, {
        driverKind: activeH ? activeH.driver_kind : "builtin_api",
        profileId: activeH ? activeH.id : get().activeEndpointId,
        model: get().selectedModel || null,
      });
      if (makeProjectKey(get().project) !== projKey) return null;
      messagesReqSeq += 1;
      set((s) => ({
        sessions: [row, ...s.sessions],
        activeSessionId: row.id,
        messages: [],
        messagesSessionId: row.id,
        messagesLoading: false,
      }));
      return row;
    } catch (e) {
      useUiStore.getState().pushToast("error", errMsg(e));
      return null;
    }
  },

  selectSession: async (sessionId) => {
    if (get().bibleDrawerOpen && !(await get().leaveBible())) return;
    const projKey = makeProjectKey(get().project);
    const reqId = ++messagesReqSeq;
    const sessionChanged = get().messagesSessionId !== sessionId;
    set({
      activeSessionId: sessionId,
      batchOpen: false,
      messagesLoading: true,
      ...(sessionChanged ? { messages: [], messagesSessionId: null } : {}),
    });
    try {
      const msgs = await api.retrListMessages(sessionId);
      if (
        reqId !== messagesReqSeq ||
        get().activeSessionId !== sessionId ||
        makeProjectKey(get().project) !== projKey
      ) {
        return;
      }
      set({ messages: msgs, messagesSessionId: sessionId, messagesLoading: false });
    } catch (e) {
      if (reqId !== messagesReqSeq) return;
      set({ messagesLoading: false });
      useUiStore.getState().pushToast("error", errMsg(e));
    }
  },

  renameSession: async (sessionId, title) => {
    const trimmed = title.trim();
    if (!trimmed) return false;
    try {
      const updated = await api.retrRenameSession(sessionId, trimmed);
      set((s) => ({
        sessions: s.sessions.map((sess) => (sess.id === sessionId ? updated : sess)),
      }));
      return true;
    } catch (e) {
      useUiStore.getState().pushToast("error", errMsg(e));
      return false;
    }
  },

  finishSession: async (sessionId) => {
    const projKey = makeProjectKey(get().project);
    try {
      const done = await api.retrFinishSession(sessionId, true);
      if (makeProjectKey(get().project) !== projKey) return;
      const active = get().activeSessionId;
      const wasOpen = get().sessions.some(
        (s) => s.id === active && (s.id === sessionId || s.parent_session_id === sessionId),
      );
      set((s) => ({ sessions: s.sessions.map((x) => (x.id === sessionId ? done : x)) }));
      useUiStore.getState().pushToast("info", t("Чат завершён"), {
        label: t("Вернуть"),
        brief: true,
        run: () => {
          if (makeProjectKey(get().project) !== projKey) return;
          void get()
            .resumeSession(sessionId)
            .then((ok) => {
              if (ok && wasOpen) void get().selectSession(sessionId);
            });
        },
      });
      if (!wasOpen) return;
      const next = openChat(get().sessions);
      if (next) await get().selectSession(next.id);
      else await get().createSession();
    } catch (e) {
      useUiStore.getState().pushToast("error", errMsg(e));
    }
  },

  resumeSession: async (sessionId) => {
    const projKey = makeProjectKey(get().project);
    try {
      const row = await api.retrFinishSession(sessionId, false);
      if (makeProjectKey(get().project) !== projKey) return false;
      set((s) => ({ sessions: s.sessions.map((x) => (x.id === sessionId ? row : x)) }));
      return true;
    } catch (e) {
      useUiStore.getState().pushToast("error", errMsg(e));
      return false;
    }
  },

  askDeleteSession: async (sessionId) => {
    const session = get().sessions.find((s) => s.id === sessionId);
    if (!session) return;
    const projKey = makeProjectKey(get().project);
    const running = session.status === "running" || Boolean(get().streamingBySession[sessionId]);
    const messages = await api.retrListMessages(sessionId).catch(() => null);
    if (makeProjectKey(get().project) !== projKey) return;
    const details: Array<[string, string]> = [];
    if (messages) details.push([t("Сообщений"), String(messages.length)]);
    if (running) details.push([t("Агент работает"), t("остановится")]);
    const choice = await useUiStore.getState().confirm({
      title: t("Удалить «{title}»?", { title: chatTitle(session.title) }),
      message: t("Вернуть чат будет нельзя. Переводы и предложения из него останутся."),
      details,
      buttons: [
        { id: "cancel", label: t("Отмена") },
        ...(running || session.finished_at ? [] : [{ id: "finish", label: t("Завершить") }]),
        { id: "delete", label: t("Удалить"), variant: "danger" as const },
      ],
    });
    if (makeProjectKey(get().project) !== projKey) return;
    if (choice === "finish") await get().finishSession(sessionId);
    if (choice === "delete") await get().deleteSession(sessionId);
  },

  deleteSession: async (sessionId) => {
    const projKey = makeProjectKey(get().project);
    try {
      await api.retrDeleteSession(sessionId);
      if (makeProjectKey(get().project) !== projKey) return;
      const next = get().sessions.filter(
        (s) => s.id !== sessionId && s.parent_session_id !== sessionId,
      );
      // Номер удалённого чата может достаться новому.
      set((s) => ({ queuedBySession: { ...s.queuedBySession, [sessionId]: [] } }));
      const active =
        get().activeSessionId === sessionId ? (openChat(next)?.id ?? null) : get().activeSessionId;
      const reqId = ++messagesReqSeq;
      if (active !== null) {
        const sessionChanged = get().messagesSessionId !== active;
        set({
          sessions: next,
          activeSessionId: active,
          messagesLoading: true,
          ...(sessionChanged ? { messages: [], messagesSessionId: null } : {}),
        });
        const msgs = await api.retrListMessages(active);
        if (
          reqId !== messagesReqSeq ||
          get().activeSessionId !== active ||
          makeProjectKey(get().project) !== projKey
        ) {
          return;
        }
        set({ messages: msgs, messagesSessionId: active, messagesLoading: false });
      } else {
        set({
          sessions: next,
          activeSessionId: null,
          messages: [],
          messagesSessionId: null,
          messagesLoading: false,
        });
        await get().createSession();
      }
    } catch (e) {
      useUiStore.getState().pushToast("error", errMsg(e));
    }
  },

  queueMessage: async (sessionId, text, attachments = []) => {
    const id = `${Date.now()}-${++queuedSeq}`;
    const change = (update: (list: QueuedMessage[]) => QueuedMessage[]) =>
      set((s) => ({
        queuedBySession: {
          ...s.queuedBySession,
          [sessionId]: update(s.queuedBySession[sessionId] ?? []),
        },
      }));
    change((list) => [...list, { id, text, attachments, accepted: false }]);
    if (!get().streamingBySession[sessionId]) return;
    try {
      const accepted = await api.retrAgentQueue(sessionId, id, text, attachments);
      change((list) => list.map((m) => (m.id === id ? { ...m, accepted } : m)));
      // Ход закончился, пока сообщение шло, и его `done` карточки ещё не видел.
      const left = get().queuedBySession[sessionId]?.some((m) => m.id === id);
      if (!accepted && left && !get().streamingBySession[sessionId]) {
        await get().sendQueued(sessionId);
      }
    } catch (e) {
      useUiStore.getState().pushToast("error", errMsg(e));
    }
  },

  unqueueMessage: async (sessionId, id) => {
    if (get().streamingBySession[sessionId]) {
      const card = get().queuedBySession[sessionId]?.find((m) => m.id === id);
      // Если очередь хода сообщения не приняла, забирать его не у кого.
      if (card?.accepted && !(await api.retrAgentUnqueue(sessionId, id).catch(() => false))) {
        return false;
      }
    }
    set((s) => ({
      queuedBySession: {
        ...s.queuedBySession,
        [sessionId]: (s.queuedBySession[sessionId] ?? []).filter((m) => m.id !== id),
      },
    }));
    return true;
  },

  sendQueued: async (sessionId) => {
    const ready: QueuedMessage[] = [];
    for (const m of get().queuedBySession[sessionId] ?? []) {
      if (await get().unqueueMessage(sessionId, m.id)) ready.push(m);
    }
    if (ready.length === 0) return;
    const sent = await get().sendAgentPrompt(
      ready.map((m) => m.text).join("\n\n"),
      ready.flatMap((m) => m.attachments),
      sessionId,
    );
    if (sent) return;
    set((s) => ({
      queuedBySession: {
        ...s.queuedBySession,
        [sessionId]: [
          ...ready.map((m) => ({ ...m, accepted: false, sending: false })),
          ...(s.queuedBySession[sessionId] ?? []),
        ],
      },
    }));
  },

  sendAgentPrompt: async (prompt, attachments = [], target) => {
    const trimmed = prompt.trim();
    if (!trimmed || !get().project) return false;
    const activeHarnessId = get().activeHarnessId;
    const activeHarness = activeHarnessId
      ? (get().harnesses.find((h) => h.id === activeHarnessId) ?? null)
      : null;

    if (!activeHarnessId && get().endpoints.length === 0) {
      useUiStore.getState().pushToast("warning", t("Выберите источник в разделе «Подключения»."));
      get().setSettingsOpen(true, "connections");
      return false;
    }
    if (activeHarness && !activeHarness.installed) {
      useUiStore.getState().pushToast(
        "warning",
        t("CLI «{name}» не найден в PATH. Установите его или укажите путь в Настройках.", {
          name: activeHarness.name,
        }),
      );
      get().setSettingsOpen(true, "connections");
      return false;
    }
    let sessionId = target ?? get().activeSessionId;
    if (sessionId === null) {
      const created = await get().createSession();
      sessionId = created?.id ?? null;
    }
    if (sessionId === null) return false;
    // Новое сообщение возобновляет завершённый чат.
    if (get().sessions.find((s) => s.id === sessionId)?.finished_at) {
      if (!(await get().resumeSession(sessionId))) return false;
    }

    // Оптимистично добавляем user-сообщение и запускаем стриминг
    const optimistic: ChatMessageRow = {
      id: -Date.now(),
      session_id: sessionId,
      run_id: null,
      role: "user",
      content: trimmed,
      tool_calls_json: null,
      attachments_json: attachments.length > 0 ? JSON.stringify(attachments) : null,
      created_at: Math.floor(Date.now() / 1000),
    };
    set((s) => ({
      messages: s.activeSessionId === sessionId ? [...s.messages, optimistic] : s.messages,
      messagesSessionId: s.activeSessionId === sessionId ? sessionId : s.messagesSessionId,
      lastErrorBySession: { ...s.lastErrorBySession, [sessionId]: null },
      streamingBySession: {
        ...s.streamingBySession,
        [sessionId]: newStream(),
      },
    }));

    const activeId = activeHarnessId
      ? null
      : (get().activeEndpointId ?? get().endpoints[0]?.id ?? null);
    const activeEp = activeId ? get().endpoints.find((e) => e.id === activeId) : null;
    const chosenModel = activeHarnessId
      ? (get().selectedModel || activeHarness?.default_model || "").trim()
      : get().selectedModel || activeEp?.default_model || "";
    const matchedHarnessModel = activeHarnessId
      ? (get().harnessModels[activeHarnessId] ?? []).find(
          (m) =>
            m.id === chosenModel ||
            (m.reasoning_levels?.some((r) => r.model_id_override === chosenModel) ?? false),
        )
      : null;
    const resolvedLimit = activeHarnessId
      ? (matchedHarnessModel?.context_limit ?? null)
      : (activeEp?.context_limit ??
        (activeId ? (get().endpointModelLimits[activeId]?.[chosenModel] ?? null) : null));

    try {
      await api.retrAgentSend(sessionId, trimmed, {
        endpointId: activeId,
        harnessId: activeHarnessId,
        model: chosenModel || null,
        attachments,
        contextLimit: resolvedLimit,
        reasoning: get().selectedReasoning,
      });
      return true;
    } catch (e) {
      const msg = errMsg(e);
      set((s) => {
        const next = { ...s.streamingBySession };
        delete next[sessionId];
        return {
          messages: s.messages.filter((m) => m.id !== optimistic.id),
          streamingBySession: next,
          lastErrorBySession: { ...s.lastErrorBySession, [sessionId]: msg },
        };
      });
      useUiStore.getState().pushToast("error", msg);
      return false;
    }
  },

  retryLastPrompt: async (sessionId) => {
    const sid = sessionId ?? get().activeSessionId;
    if (sid === null || !get().project) return;
    const activeHarnessId = get().activeHarnessId;
    const activeHarness = activeHarnessId
      ? (get().harnesses.find((h) => h.id === activeHarnessId) ?? null)
      : null;

    if (!activeHarnessId && get().endpoints.length === 0) {
      useUiStore.getState().pushToast("warning", t("Выберите источник в разделе «Подключения»."));
      get().setSettingsOpen(true, "connections");
      return;
    }
    set((s) => ({
      lastErrorBySession: { ...s.lastErrorBySession, [sid]: null },
      streamingBySession: {
        ...s.streamingBySession,
        [sid]: newStream(),
      },
    }));
    const activeId = activeHarnessId
      ? null
      : (get().activeEndpointId ?? get().endpoints[0]?.id ?? null);
    const activeEp = activeId ? get().endpoints.find((e) => e.id === activeId) : null;
    const chosenModel = activeHarnessId
      ? (get().selectedModel || activeHarness?.default_model || "").trim()
      : get().selectedModel || activeEp?.default_model || "";
    const matchedHarnessModel = activeHarnessId
      ? (get().harnessModels[activeHarnessId] ?? []).find(
          (m) =>
            m.id === chosenModel ||
            (m.reasoning_levels?.some((r) => r.model_id_override === chosenModel) ?? false),
        )
      : null;
    const resolvedLimit = activeHarnessId
      ? (matchedHarnessModel?.context_limit ?? null)
      : (activeEp?.context_limit ??
        (activeId ? (get().endpointModelLimits[activeId]?.[chosenModel] ?? null) : null));
    try {
      await api.retrAgentRetry(sid, {
        endpointId: activeId,
        harnessId: activeHarnessId,
        model: chosenModel || null,
        contextLimit: resolvedLimit,
        reasoning: get().selectedReasoning,
      });
    } catch (e) {
      const msg = errMsg(e);
      set((s) => {
        const next = { ...s.streamingBySession };
        delete next[sid];
        return {
          streamingBySession: next,
          lastErrorBySession: { ...s.lastErrorBySession, [sid]: msg },
        };
      });
      useUiStore.getState().pushToast("error", msg);
    }
  },

  compactSession: async (sessionId) => {
    const sid = sessionId ?? get().activeSessionId;
    if (sid === null || !get().project) return false;
    if (get().endpoints.length === 0) {
      useUiStore.getState().pushToast("warning", t("Сначала настройте API Endpoint в Настройках."));
      return false;
    }
    set({ compactingSessionId: sid });
    try {
      await api.retrAgentCompactSession(sid, {
        endpointId: get().activeEndpointId,
        model: get().selectedModel || null,
      });
      set({ compactingSessionId: null });
      await get().loadSessions();
      useUiStore
        .getState()
        .pushToast("info", t("Контекст сессии сжат — история сохранена в ленте."));
      return true;
    } catch (e) {
      set({ compactingSessionId: null });
      useUiStore.getState().pushToast("error", errMsg(e));
      return false;
    }
  },

  clearSessionError: (sessionId) =>
    set((s) => ({
      lastErrorBySession: { ...s.lastErrorBySession, [sessionId]: null },
    })),

  previewMessageRewind: async (sessionId, messageId, mode) => {
    try {
      return await api.retrPreviewMessageRewind(sessionId, messageId, mode);
    } catch (e) {
      useUiStore.getState().pushToast("error", errMsg(e));
      return null;
    }
  },

  deleteChatMessage: async (sessionId, messageId, discardStaged) => {
    try {
      const res = await api.retrDeleteChatMessage(sessionId, messageId, discardStaged);
      set((s) => {
        const nextStream = { ...s.streamingBySession };
        delete nextStream[sessionId];
        return {
          messages: s.activeSessionId === sessionId ? res.messages : s.messages,
          messagesSessionId: s.activeSessionId === sessionId ? sessionId : s.messagesSessionId,
          streamingBySession: nextStream,
          lastErrorBySession: { ...s.lastErrorBySession, [sessionId]: null },
          project: s.project ? { ...s.project, overview: res.overview } : null,
        };
      });
      if (res.discarded_staged > 0) {
        await Promise.all([
          get().loadStagedPreview(),
          get().reloadEntries(),
          get().refreshProjectState(),
        ]);
      }
      return true;
    } catch (e) {
      useUiStore.getState().pushToast("error", errMsg(e));
      return false;
    }
  },

  editChatMessage: async (sessionId, messageId, newContent, discardStaged) => {
    const trimmed = newContent.trim();
    if (!trimmed) return false;
    const activeHarnessId = get().activeHarnessId;
    const canResend = Boolean(activeHarnessId) || get().endpoints.length > 0;
    try {
      const res = await api.retrEditChatMessage(sessionId, messageId, trimmed, discardStaged, {
        resend: canResend,
        endpointId: activeHarnessId ? null : get().activeEndpointId,
        harnessId: activeHarnessId,
        model: get().selectedModel || null,
        reasoning: get().selectedReasoning,
      });
      set((s) => ({
        messages: s.activeSessionId === sessionId ? res.messages : s.messages,
        messagesSessionId: s.activeSessionId === sessionId ? sessionId : s.messagesSessionId,
        lastErrorBySession: { ...s.lastErrorBySession, [sessionId]: null },
        streamingBySession: canResend
          ? { ...s.streamingBySession, [sessionId]: newStream() }
          : s.streamingBySession,
        project: s.project ? { ...s.project, overview: res.overview } : null,
      }));
      if (res.discarded_staged > 0) {
        await Promise.all([
          get().loadStagedPreview(),
          get().reloadEntries(),
          get().refreshProjectState(),
        ]);
      }
      if (!canResend) {
        useUiStore
          .getState()
          .pushToast(
            "warning",
            t("Сообщение обновлено. Настройте API Endpoint, чтобы отправить его."),
          );
      }
      return true;
    } catch (e) {
      const msg = errMsg(e);
      set((s) => {
        const next = { ...s.streamingBySession };
        delete next[sessionId];
        return {
          streamingBySession: next,
          lastErrorBySession: { ...s.lastErrorBySession, [sessionId]: msg },
        };
      });
      useUiStore.getState().pushToast("error", msg);
      return false;
    }
  },

  cancelAgentTurn: async (sessionId) => {
    const sid = sessionId ?? get().activeSessionId;
    if (sid === null) return;
    try {
      await api.retrAgentCancel(sid);
      set((s) => {
        const next = { ...s.streamingBySession };
        delete next[sid];
        return {
          streamingBySession: next,
          sessions: s.sessions.map((sess) => {
            if (sess.id !== sid) return sess;
            if (sess.kind === "subagent") return { ...sess, status: "cancelled" };
            if (sess.status === "running") return { ...sess, status: "idle" };
            return sess;
          }),
        };
      });
      await get().loadSessions();
    } catch (e) {
      useUiStore.getState().pushToast("error", errMsg(e));
    }
  },

  buildBibleWithAgent: async () => {
    if (!get().project) return;
    const activeHarnessId = get().activeHarnessId;
    if (!activeHarnessId && get().endpoints.length === 0) {
      useUiStore
        .getState()
        .pushToast("warning", t("Сначала выберите источник в разделе «Подключения»."));
      get().setSettingsOpen(true, "connections");
      return;
    }
    const created = await get().createSession(t("Сборка Библии"));
    if (!created) return;
    set((s) => ({
      bibleBuildSessionId: created.id,
      streamingBySession: {
        ...s.streamingBySession,
        [created.id]: newStream(),
      },
    }));
    try {
      await api.retrAgentBuildBible(created.id, {
        endpointId: activeHarnessId ? null : get().activeEndpointId,
        harnessId: activeHarnessId,
        model: get().selectedModel || null,
        reasoning: get().selectedReasoning,
      });
    } catch (e) {
      set((s) => {
        const next = { ...s.streamingBySession };
        delete next[created.id];
        return { streamingBySession: next, bibleBuildSessionId: null };
      });
      useUiStore.getState().pushToast("error", errMsg(e));
    }
  },

  setInlineEditEntryId: (entryId) => set({ inlineEditEntryId: entryId }),

  runInlineEdit: async (entryIds, instruction) => {
    const projKey = makeProjectKey(get().project);
    if (!projKey || entryIds.length === 0 || !instruction.trim()) return false;
    if (get().activeHarnessId) {
      // У программ нет отдельного запроса на одну реплику: просим в чате, перевод придёт предложением.
      const sessionId = get().activeSessionId;
      if (sessionId !== null && get().streamingBySession[sessionId]) {
        useUiStore
          .getState()
          .pushToast(
            "warning",
            t("Агент сейчас занят в этом чате. Дождитесь ответа или начните новый."),
          );
        return false;
      }
      const rows = get().entries.filter((e) => entryIds.includes(e.id));
      set({ inlineEditEntryId: null });
      get().setEditorTool("chat");
      return get().sendAgentPrompt(instruction.trim(), rows.map(entryToAttachment));
    }
    if (get().endpoints.length === 0) {
      useUiStore.getState().pushToast("warning", t("Сначала подключите ИИ."));
      get().setSettingsOpen(true, "connections");
      return false;
    }
    set({ inlineEditBusy: true });
    try {
      const res = await api.retrAgentInlineEdit(entryIds, instruction.trim(), {
        endpointId: get().activeEndpointId,
        model: get().selectedModel || null,
        reasoning: get().selectedReasoning,
      });
      if (makeProjectKey(get().project) !== projKey) {
        set({ inlineEditBusy: false });
        return true;
      }
      set((s) => ({
        inlineEditBusy: false,
        inlineEditEntryId: null,
        project: s.project ? { ...s.project, overview: res.overview } : null,
      }));
      await Promise.all([get().reloadEntries(), get().refreshProjectState()]);
      if (res.report.outcomes.length === 0) {
        useUiStore.getState().pushToast("info", t("Агент оставил реплику без изменений"));
      }
      return true;
    } catch (e) {
      set({ inlineEditBusy: false });
      useUiStore.getState().pushToast("error", errMsg(e));
      return false;
    }
  },

  loadBatchJobs: async () => {
    const projKey = makeProjectKey(get().project);
    if (!projKey) {
      set({ batchJobs: [] });
      return;
    }
    try {
      const jobs = await api.retrBatchList();
      if (makeProjectKey(get().project) !== projKey) return;
      set({ batchJobs: jobs });
    } catch {
      // ignore in mocks
    }
  },

  startBatch: async (config) => {
    if (!get().project) return false;
    const activeHarnessId = get().activeHarnessId;
    if (!activeHarnessId && get().endpoints.length === 0) {
      useUiStore
        .getState()
        .pushToast("warning", t("Сначала выберите, чем переводить, в разделе «Подключения»."));
      get().setSettingsOpen(true, "connections");
      return false;
    }
    const fullCfg: BatchConfig = {
      file_ids: config?.file_ids ?? [],
      scene_labels: config?.scene_labels ?? [],
      only_untranslated: config?.only_untranslated ?? true,
      chunk_size: config?.chunk_size ?? 70,
      max_qa_retries: config?.max_qa_retries ?? 2,
      mode: config?.mode ?? "auto",
      concurrency: config?.concurrency ?? 0,
      prefill_tm: config?.prefill_tm ?? true,
    };
    try {
      const job = await api.retrBatchStart(fullCfg, {
        endpointId: activeHarnessId ? null : get().activeEndpointId,
        harnessId: activeHarnessId,
        model: get().selectedModel || null,
        parentSessionId: get().activeSessionId,
        reasoning: get().selectedReasoning,
      });
      set((s) => ({ batchJobs: [job, ...s.batchJobs] }));
      return true;
    } catch (e) {
      useUiStore.getState().pushToast("error", errMsg(e));
      return false;
    }
  },

  pauseBatch: async (jobId) => {
    try {
      const updated = await api.retrBatchPause(jobId);
      set((s) => ({
        batchJobs: s.batchJobs.map((j) => (j.id === jobId ? updated : j)),
      }));
    } catch (e) {
      useUiStore.getState().pushToast("error", errMsg(e));
    }
  },

  resumeBatch: async (jobId) => {
    try {
      const activeHarnessId = get().activeHarnessId;
      const updated = await api.retrBatchResume(jobId, {
        endpointId: activeHarnessId ? null : get().activeEndpointId,
        harnessId: activeHarnessId,
        model: get().selectedModel || null,
        parentSessionId: get().activeSessionId,
        reasoning: get().selectedReasoning,
      });
      set((s) => ({
        batchJobs: s.batchJobs.map((j) => (j.id === jobId ? updated : j)),
      }));
    } catch (e) {
      useUiStore.getState().pushToast("error", errMsg(e));
    }
  },

  cancelBatch: async (jobId) => {
    try {
      const updated = await api.retrBatchCancel(jobId);
      set((s) => ({
        batchJobs: s.batchJobs.map((j) => (j.id === jobId ? updated : j)),
      }));
    } catch (e) {
      useUiStore.getState().pushToast("error", errMsg(e));
    }
  },

  loadQaRules: async () => {
    const projKey = makeProjectKey(get().project);
    if (!projKey) {
      set({ qaRules: [] });
      return;
    }
    try {
      const rules = await api.retrListQaRules();
      if (makeProjectKey(get().project) !== projKey) return;
      set({ qaRules: rules });
    } catch {
      // ignore in mocks
    }
  },

  resolveQaIssue: async (entryId, qaCode, action, reason) => {
    try {
      const res = await api.retrResolveQaIssue(entryId, qaCode, action, reason);
      set((s) => ({
        entries: s.entries.map((e) => (e.id === entryId ? res.entry : e)),
        project: s.project ? { ...s.project, overview: res.overview } : null,
      }));
      await get().loadQaEntries();
      useUiStore.getState().pushToast("info", `QA ${qaCode}: ${action}`);
      return true;
    } catch (e) {
      useUiStore.getState().pushToast("error", errMsg(e));
      return false;
    }
  },

  upsertQaRule: async (rule) => {
    try {
      const res = await api.retrUpsertQaRule(rule);
      set((s) => ({
        qaRules: res.rules,
        project: s.project
          ? { ...s.project, overview: res.overview, checkpoints: res.checkpoints }
          : null,
      }));
      await Promise.all([get().reloadEntries(), get().loadQaEntries()]);
      useUiStore
        .getState()
        .pushToast("info", t("Правило QA «{qa_code}» сохранено", { qa_code: rule.qa_code }));
      return true;
    } catch (e) {
      useUiStore.getState().pushToast("error", errMsg(e));
      return false;
    }
  },

  deleteQaRule: async (ruleId) => {
    try {
      const res = await api.retrDeleteQaRule(ruleId);
      set((s) => ({
        qaRules: res.rules,
        project: s.project
          ? { ...s.project, overview: res.overview, checkpoints: res.checkpoints }
          : null,
      }));
      await Promise.all([get().reloadEntries(), get().loadQaEntries()]);
      useUiStore
        .getState()
        .pushToast("info", t("Правило QA удалено (можно откатить в чекпоинтах)"));
      return true;
    } catch (e) {
      useUiStore.getState().pushToast("error", errMsg(e));
      return false;
    }
  },

  handleAgentEvent: (ev) => {
    // Изоляция фоновых событий агента/батча по паре (game_root, target_lang) (R1):
    // события от другого проекта или другого языка не затрагивают текущее UI-состояние.
    if (ev.game_root && ev.target_lang) {
      const evKey = makeProjectKey({ game_root: ev.game_root, target_lang: ev.target_lang });
      const activeKey = makeProjectKey(get().project);
      if (!activeKey || evKey !== activeKey) {
        return;
      }
    }
    switch (ev.type) {
      case "text_delta":
        set((s) => {
          const cur = s.streamingBySession[ev.session_id] ?? newStream();
          const blocks = [...cur.blocks];
          const last = blocks[blocks.length - 1];
          if (last && last.type === "text") {
            blocks[blocks.length - 1] = { type: "text", text: last.text + ev.delta };
          } else {
            blocks.push({ type: "text", text: ev.delta });
          }
          return {
            streamingBySession: {
              ...s.streamingBySession,
              [ev.session_id]: { ...cur, text: cur.text + ev.delta, blocks },
            },
          };
        });
        break;
      case "reasoning_delta":
        set((s) => {
          const cur = s.streamingBySession[ev.session_id] ?? newStream();
          const blocks = [...cur.blocks];
          const last = blocks[blocks.length - 1];
          if (last && last.type === "reasoning") {
            blocks[blocks.length - 1] = { type: "reasoning", text: last.text + ev.delta };
          } else {
            blocks.push({ type: "reasoning", text: ev.delta });
          }
          return {
            streamingBySession: {
              ...s.streamingBySession,
              [ev.session_id]: { ...cur, blocks },
            },
          };
        });
        break;
      case "tool_call_start":
        set((s) => {
          const cur = s.streamingBySession[ev.session_id] ?? newStream();
          return {
            streamingBySession: {
              ...s.streamingBySession,
              [ev.session_id]: {
                ...cur,
                tools: [...cur.tools, { id: ev.call_id, name: ev.name }],
                blocks: [
                  ...cur.blocks,
                  { type: "tool", id: ev.call_id, name: ev.name, args: ev.arguments },
                ],
              },
            },
          };
        });
        break;
      case "tool_call_result":
        set((s) => {
          const cur = s.streamingBySession[ev.session_id] ?? newStream();
          const { call_id: id, name, ok, summary, info, ms } = ev;
          // Программа могла вызвать инструмент внутри своей обёртки: тогда меняется и имя шага,
          // а остальные шаги из неё приходят сразу готовыми.
          const known = cur.blocks.some((b) => b.type === "tool" && b.id === id);
          const step = { id, name, ok, summary, info, ms };
          return {
            streamingBySession: {
              ...s.streamingBySession,
              [ev.session_id]: {
                ...cur,
                tools: cur.tools.map((t) => (t.id === id ? { ...t, ok, summary } : t)),
                blocks: known
                  ? cur.blocks.map((b) =>
                      b.type === "tool" && b.id === id ? { ...b, ...step } : b,
                    )
                  : [...cur.blocks, { type: "tool", ...step }],
              },
            },
          };
        });
        break;
      case "messages_read":
        set((s) => {
          const sid = ev.session_id;
          const shown = s.messagesSessionId === sid;
          return {
            messages: shown
              ? [
                  ...s.messages.filter((m) => !ev.messages.some((r) => r.id === m.id)),
                  ...ev.messages,
                ]
              : s.messages,
            queuedBySession: {
              ...s.queuedBySession,
              [sid]: (s.queuedBySession[sid] ?? []).filter((m) => !ev.ids.includes(m.id)),
            },
            // Дальше пишется новый ответ. Остановленный ход заново не начинаем.
            streamingBySession: s.streamingBySession[sid]
              ? { ...s.streamingBySession, [sid]: newStream() }
              : s.streamingBySession,
          };
        });
        break;
      case "title_suggested":
        set((s) => ({
          sessions: s.sessions.map((sess) =>
            sess.id === ev.session_id ? { ...sess, title: ev.title } : sess,
          ),
        }));
        break;
      case "usage_update":
        set((s) => ({
          sessions: s.sessions.map((sess) =>
            sess.id === ev.session_id
              ? {
                  ...sess,
                  tokens_in: ev.tokens_in,
                  tokens_out: ev.tokens_out,
                  context_used: ev.context_used,
                  context_limit:
                    ev.context_limit && ev.context_limit > 0
                      ? ev.context_limit
                      : sess.context_limit,
                  cache_read_tokens:
                    ev.cache_read_tokens !== undefined
                      ? ev.cache_read_tokens
                      : sess.cache_read_tokens,
                }
              : sess,
          ),
        }));
        break;
      case "compacted":
        void get().loadSessions();
        useUiStore.getState().pushToast("info", t("Контекст сессии автоматически сжат."));
        break;
      case "subagent_created":
        void get().loadSessions();
        break;
      case "subagent_cancelled":
        set((s) => {
          const next = { ...s.streamingBySession };
          delete next[ev.session_id];
          return {
            streamingBySession: next,
            sessions: s.sessions.map((sess) =>
              sess.id === ev.session_id ? { ...sess, status: "cancelled" } : sess,
            ),
          };
        });
        useUiStore
          .getState()
          .pushToast("info", t("Субагент «{title}» остановлен", { title: ev.title }));
        void get().loadSessions();
        break;
      case "batch_progress": {
        // Counters arrive in the event. Do not scan the disk and transfer the entire
        // project on each chunk. Always refresh the final state, even after failure.
        const known = get().batchJobs.some((j) => j.id === ev.job_id);
        set((s) => ({
          batchJobs: s.batchJobs.map((j) =>
            j.id === ev.job_id
              ? {
                  ...j,
                  status: ev.status,
                  done_chunks: ev.done_chunks,
                  total_chunks: ev.total_chunks,
                  failed_chunks: ev.failed_chunks,
                }
              : j,
          ),
        }));
        if (ev.status !== "running") {
          clearTimeout(batchRefreshTimer);
          batchRefreshTimer = undefined;
          void get().refreshProjectState();
          void get().reloadEntries();
          void get().loadSessions();
          if (ev.status === "failed") {
            useUiStore
              .getState()
              .pushToast("warning", t("Пакетный перевод закончен не полностью"), {
                label: t("Открыть"),
                run: () => {
                  get().setBatchOpen(true);
                  get().returnToWork();
                },
              });
          }
        } else if (batchRefreshTimer === undefined) {
          const key = makeProjectKey(get().project);
          if (!known) void get().loadBatchJobs();
          batchRefreshTimer = setTimeout(() => {
            batchRefreshTimer = undefined;
            const st = get();
            if (!key || key !== makeProjectKey(st.project)) return;
            void st.loadStagedPreview();
            if (
              st.uiMode === "workbench" &&
              st.selectedFileId !== null &&
              !st.searchQuery.trim() &&
              !st.entriesLoading &&
              st.entries.length <= 2000 &&
              !countDirtyManualDrafts(st) &&
              !st.pendingDraftSavesCount
            ) {
              void st.reloadEntries();
            }
          }, 1500);
        }
        break;
      }
      case "done": {
        const finishedSess = get().sessions.find((sess) => sess.id === ev.session_id);
        set((s) => {
          const next = { ...s.streamingBySession };
          delete next[ev.session_id];
          return {
            streamingBySession: next,
            lastErrorBySession: { ...s.lastErrorBySession, [ev.session_id]: null },
            sessions: s.sessions.map((sess) =>
              sess.id === ev.session_id
                ? { ...sess, status: sess.kind === "subagent" ? "completed" : "idle" }
                : sess,
            ),
          };
        });
        if (
          finishedSess &&
          finishedSess.kind === "subagent" &&
          get().activeSessionId !== ev.session_id
        ) {
          useUiStore
            .getState()
            .pushToast(
              "info",
              t("Субагент «{title}» завершил работу", { title: finishedSess.title }),
            );
        }
        if (finishedSess?.kind === "batch_worker") {
          if (get().activeSessionId === ev.session_id) void get().loadSessions();
          break;
        }
        if (get().queuedBySession[ev.session_id]?.length) {
          // Агент закончил раньше, чем прочитал: сообщение начинает следующий ход.
          const sid = ev.session_id;
          set((s) => ({
            queuedBySession: {
              ...s.queuedBySession,
              [sid]: s.queuedBySession[sid].map((m) => ({ ...m, sending: true })),
            },
          }));
          // Сначала готовый ответ, чтобы он встал над новым сообщением.
          void get()
            .loadSessions()
            .then(() => get().sendQueued(sid));
        }
        void get().refreshProjectState();
        void get().reloadEntries();
        void get().loadBible();
        if (get().activeHarnessId) {
          void get().loadHarnessQuotas();
        }
        break;
      }
      case "error":
        set((s) => {
          const next = { ...s.streamingBySession };
          delete next[ev.session_id];
          return {
            streamingBySession: next,
            lastErrorBySession: { ...s.lastErrorBySession, [ev.session_id]: ev.message },
            sessions: s.sessions.map((sess) =>
              sess.id === ev.session_id && sess.kind === "subagent"
                ? { ...sess, status: "failed" }
                : sess,
            ),
          };
        });
        // В открытом чате ошибка и так стоит под последним сообщением.
        if (
          get().uiMode !== "agent" ||
          get().batchOpen ||
          get().bibleDrawerOpen ||
          isStartScreenVisible(get()) ||
          get().activeSessionId !== ev.session_id
        ) {
          useUiStore.getState().pushToast("error", tb(ev.message));
        }
        // Упавший или отменённый агент мог успеть изменить файлы: обновляем баннер внешних правок.
        if (get().sessions.find((sess) => sess.id === ev.session_id)?.kind === "batch_worker") {
          void get().loadSessions();
        } else {
          void get().refreshProjectState();
        }
        break;
    }
  },
}));
