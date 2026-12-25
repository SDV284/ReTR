import { beforeEach, describe, expect, it, vi } from "vitest";
import { fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import App from "./App";
import type {
  AgentEvent,
  ChatSessionRow,
  EntryRow,
  HarnessDetectedInfo,
  RetrProjectState,
  Settings,
} from "./api/types";
import { useRetrStore } from "./store/retr";
import { useSettingsStore } from "./store/settings";
import { useUiStore } from "./store/ui";
import { useUpdateStore } from "./updates";

const baseSettings: Settings = {
  schema_version: 4,
  mode_selection_method: "auto",
  default_source_language: "en",
  default_target_language: "ru",
  default_tl_language: "russian",
  default_provider: null,
  default_model: "",
  default_reasoning: "auto",
  openai_base_url: null,
  use_detected_target_lang: true,
  auto_export_on_merge: false,
  context_lines: 15,
  request_delay_ms: 1000,
  batch_delay_ms: 100,
  allow_empty_strings: true,
  theme: "carbon",
  logo_variant: "auto",
  ui_language: "ru",
  check_updates_on_start: false,
  crash_reports: false,
  recent_projects: [],
  window: { w: 1240, h: 820, maximized: false },
};

const projectAlpha: RetrProjectState = {
  game_root: "C:/games/AlphaVN",
  name: "AlphaVN",
  target_lang: "russian",
  available_langs: ["russian", "spanish"],
  has_game_dir: true,
  needs_prepare: false,
  overview: {
    source_lang: "english",
    target_lang: "russian",
    files_count: 1,
    dirty_files_count: 1,
    total_entries: 10,
    untranslated_count: 4,
    draft_count: 5,
    ai_reviewed_count: 0,
    approved_count: 1,
    pending_staged_count: 0,
    conflict_staged_count: 0,
    qa_warning_count: 0,
    qa_error_count: 0,
    characters_count: 1,
    glossary_count: 0,
    progress: { staged: 0, untranslated: 4, draft: 5, approved: 1 },
  },
  files: [
    {
      id: 1,
      rel_tl_path: "script.rpy",
      source_rpy_path: "script.rpy",
      disk_sha256: "abc",
      dirty_export: true,
      total_entries: 10,
      untranslated_count: 4,
      pending_staged_count: 0,
      qa_issue_count: 0,
      progress: { staged: 0, untranslated: 4, draft: 6, approved: 0 },
    },
  ],
  checkpoints: [],
  external_modified: [],
};

const projectBeta: RetrProjectState = {
  ...projectAlpha,
  game_root: "C:/games/BetaVN",
  name: "BetaVN",
  target_lang: "english",
};

const sampleEntries: EntryRow[] = [
  {
    id: 101,
    file_id: 1,
    order_index: 0,
    tl_id: "scene1_a",
    block_kind: "dialogue",
    scene_label: "start",
    speaker_tag: "hero",
    original_text: "Good morning!",
    current_text: "Доброе утро!",
    rev: 1,
    context: null,
    review_status: "draft",
    qa_status: "ok",
    qa_issues: [],
    bookmarked: false,
    updated_at: 1000,
    pending_staged: [],
  },
];

function mkSession(overrides: Partial<ChatSessionRow> & { id: number; title: string }): ChatSessionRow {
  return {
    kind: "main",
    parent_session_id: null,
    batch_job_id: null,
    batch_chunk_id: null,
    driver_kind: "builtin_api",
    profile_id: "ep1",
    model: "gpt-5.4-mini",
    external_session_id: null,
    status: "idle",
    tokens_in: 0,
    tokens_out: 0,
    context_used: 0,
    context_limit: 128000,
    created_at: 1000,
    updated_at: 1000,
    ...overrides,
  };
}

const dialogMocks = vi.hoisted(() => ({
  pickProjectFolder: vi.fn<() => Promise<string | null>>(async () => null),
}));

const eventRef = vi.hoisted(() => ({
  onAgent: null as ((ev: AgentEvent) => void) | null,
}));

const apiMocks = vi.hoisted(() => ({
  appAbout: vi.fn(),
  appSetWindowIcon: vi.fn(),
  settingsGet: vi.fn(),
  settingsSet: vi.fn(),
  retrListRecentProjects: vi.fn(),
  retrRemoveRecentProject: vi.fn(),
  retrDetectLanguages: vi.fn(),
  retrOpenProject: vi.fn(),
  retrProjectState: vi.fn(),
  retrListScenes: vi.fn(),
  retrQueryEntries: vi.fn(),
  retrSearchEntries: vi.fn(),
  retrFindTmExact: vi.fn(),
  retrGetBible: vi.fn(),
  retrEndpointsList: vi.fn(),
  retrHarnessesDetect: vi.fn(),
  retrHarnessUpsert: vi.fn(),
  retrHarnessDelete: vi.fn(),
  retrHarnessSetActive: vi.fn(),
  retrHarnessListModels: vi.fn(),
  retrHarnessQuotas: vi.fn(),
  retrHarnessAuthCheck: vi.fn(),
  retrHarnessAuthLogin: vi.fn(),
  retrHarnessAuthCancel: vi.fn(),
  retrHarnessAuthLogout: vi.fn(),
  retrListSessions: vi.fn(),
  retrCreateSession: vi.fn(),
  retrListMessages: vi.fn(),
  retrAgentCancel: vi.fn(),
  retrListQaRules: vi.fn(),
  retrBatchList: vi.fn(),
  retrExportTl: vi.fn(),
}));

vi.mock("./api/ipc", () => ({
  IpcError: class IpcError extends Error {
    readonly code: string;
    constructor(code: string, message: string) {
      super(message);
      this.name = "IpcError";
      this.code = code;
    }
  },
  api: apiMocks,
}));

vi.mock("./api/events", () => ({
  onExitRequested: vi.fn(async () => () => undefined),
  onJobProgress: vi.fn(async () => () => undefined),
  onJobFinished: vi.fn(async () => () => undefined),
  onAgentEvent: vi.fn(async (cb: (ev: AgentEvent) => void) => {
    eventRef.onAgent = cb;
    return () => {
      eventRef.onAgent = null;
    };
  }),
  onHarnessAuthEvent: vi.fn(async () => () => undefined),
}));

vi.mock("./api/dialogs", () => dialogMocks);

beforeEach(() => {
  vi.clearAllMocks();
  for (const fn of Object.values(apiMocks)) fn.mockReset();
  dialogMocks.pickProjectFolder.mockReset();
  eventRef.onAgent = null;
  document.documentElement.dataset.theme = "";
  document.documentElement.dataset.appIcon = "";

  let liveSettings = { ...baseSettings };
  apiMocks.settingsGet.mockImplementation(async () => ({ settings: liveSettings }));
  apiMocks.settingsSet.mockImplementation(async (patch: Partial<Settings>) => {
    liveSettings = { ...liveSettings, ...patch };
    return { settings: liveSettings };
  });
  apiMocks.appAbout.mockResolvedValue({
    name: "ReTR",
    version: "1.0.0-beta.1",
    log_dir: null,
    config_dir: null,
    unrpyc_available: true,
  });
  apiMocks.appSetWindowIcon.mockResolvedValue(undefined);
  apiMocks.retrListRecentProjects.mockResolvedValue([
    {
      game_root: projectAlpha.game_root,
      name: projectAlpha.name,
      target_lang: projectAlpha.target_lang,
      last_opened_at: 2000,
      exists: true,
      overview: projectAlpha.overview,
    },
    {
      game_root: projectBeta.game_root,
      name: projectBeta.name,
      target_lang: projectBeta.target_lang,
      last_opened_at: 1500,
      exists: true,
      overview: projectBeta.overview,
    },
  ]);
  apiMocks.retrRemoveRecentProject.mockResolvedValue([]);
  apiMocks.retrDetectLanguages.mockResolvedValue({
    game_root: projectBeta.game_root,
    name: projectBeta.name,
    has_game_dir: true,
    has_db: true,
    languages: [projectBeta.target_lang],
    recommended_lang: projectBeta.target_lang,
  });
  apiMocks.retrOpenProject.mockResolvedValue(projectBeta);
  apiMocks.retrProjectState.mockResolvedValue(projectAlpha);
  apiMocks.retrListScenes.mockResolvedValue([]);
  apiMocks.retrQueryEntries.mockResolvedValue(sampleEntries);
  apiMocks.retrSearchEntries.mockResolvedValue([]);
  apiMocks.retrFindTmExact.mockResolvedValue(null);
  apiMocks.retrGetBible.mockResolvedValue({
    style_rules_md: "",
    write_policy: "checkpoint",
    characters: [],
    glossary: [],
  });
  apiMocks.retrEndpointsList.mockResolvedValue({ endpoints: [], active_endpoint_id: null });
  apiMocks.retrHarnessesDetect.mockResolvedValue({
    harnesses: [],
    presets: [],
    active_harness_id: null,
  });
  apiMocks.retrHarnessUpsert.mockResolvedValue({
    harnesses: [],
    presets: [],
    active_harness_id: null,
  });
  apiMocks.retrHarnessDelete.mockResolvedValue({
    harnesses: [],
    presets: [],
    active_harness_id: null,
  });
  apiMocks.retrHarnessSetActive.mockResolvedValue({
    harnesses: [],
    presets: [],
    active_harness_id: null,
  });
  apiMocks.retrHarnessListModels.mockResolvedValue([]);
  apiMocks.retrHarnessQuotas.mockResolvedValue([]);
  apiMocks.retrHarnessAuthCheck.mockResolvedValue({ status: "unauthenticated" });
  apiMocks.retrHarnessAuthLogin.mockResolvedValue(undefined);
  apiMocks.retrHarnessAuthCancel.mockResolvedValue(true);
  apiMocks.retrHarnessAuthLogout.mockResolvedValue({ status: "unauthenticated" });
  apiMocks.retrListSessions.mockResolvedValue([mkSession({ id: 1, title: "Основная сессия" })]);
  apiMocks.retrCreateSession.mockResolvedValue(mkSession({ id: 2, title: "Сессия #2" }));
  apiMocks.retrListMessages.mockResolvedValue([]);
  apiMocks.retrAgentCancel.mockResolvedValue(true);
  apiMocks.retrListQaRules.mockResolvedValue([]);
  apiMocks.retrBatchList.mockResolvedValue([]);
  apiMocks.retrExportTl.mockResolvedValue({
    report: { files_exported: 1, entries_written: 1 },
    overview: projectAlpha.overview,
    files: projectAlpha.files,
    external_modified: [],
  });
  dialogMocks.pickProjectFolder.mockResolvedValue(null);

  useSettingsStore.setState({ settings: null, loading: false });
  useUpdateStore.getState().reset();
  useUiStore.setState({ toasts: [] });
  useRetrStore.setState({
    uiMode: "agent",
    startScreenMode: "auto",
    sidebarCollapsed: false,
    subagentsPanelOpen: false,
    batchModalOpen: false,
    quotasModalOpen: false,
    bibleDrawerOpen: false,
    bibleInitialSpeaker: null,
    settingsOpen: false,
    settingsTab: "connections",
    settingsConnectionsFilter: "all",
    onboardingOpen: false,
    onboardingReturnTarget: null,
    preparing: null,
    preparePrompt: null,
    project: null,
    recentProjects: [],
    scenes: [],
    selectedFileId: null,
    selectedSceneLabel: undefined,
    filterPreset: "all",
    searchQuery: "",
    entries: [],
    loadedEntriesScope: null,
    entriesError: null,
    entriesLoading: false,
    bulkActionBusy: false,
    selectedEntryId: null,
    inspectorOpen: true,
    rightPanelTab: "chat",
    stagedPreview: [],
    drafts: {},
    composerDrafts: {},
    composerAttachments: {},
    feedScrollByKey: {},
    activityFeed: [],
    endpoints: [],
    activeEndpointId: null,
    endpointModels: {},
    endpointModelsLoading: {},
    endpointModelsError: {},
    harnesses: [],
    harnessPresets: [],
    activeHarnessId: null,
    harnessesLoading: false,
    harnessModels: {},
    harnessModelsLoading: {},
    harnessModelsError: {},
    harnessQuotas: [],
    harnessQuotasLoading: false,
    harnessAuthState: {},
    selectedModel: "",
    selectedReasoning: "auto",
    sessions: [],
    activeSessionId: null,
    messages: [],
    messagesSessionId: null,
    messagesLoading: false,
    streamingBySession: {},
    lastErrorBySession: {},
    qaRules: [],
    batchJobs: [],
    inlineEditEntryId: null,
  });
});

describe("Studio 03: Start navigation, Subagents, CLI Wizard, and App Icon", () => {
  it("opens Start via Wordmark without reopening DB, preserves Workbench & chat state, and ignores duplicate recent open", async () => {
    render(<App />);
    await waitFor(() => expect(screen.getByTestId("agent-view")).toBeInTheDocument());

    // Logo is not a button: screens are switched only by the tabs
    expect(screen.getByTestId("titlebar-wordmark").closest("button")).toBeNull();
    expect(screen.getByTestId("mode-tab-agent")).toHaveAttribute("aria-current", "page");

    // Prepare rich working state in Workbench + composer draft + attachment + manual edit draft
    fireEvent.click(screen.getByTestId("mode-tab-workbench"));
    await waitFor(() => expect(screen.getByTestId("workbench-view")).toBeInTheDocument());
    useRetrStore.setState({
      selectedEntryId: 101,
      drafts: { 101: "Ручная правка в работе" },
      filterPreset: "draft",
      sidebarCollapsed: true,
      composerDrafts: { "c:/games/alphavn::russian::1": "Неотправленный промпт" },
      composerAttachments: {
        "c:/games/alphavn::russian::1": {
          attachment: { entry_id: 101, file_id: 1, scene_label: "start" },
          label: "@script.rpy #1 · hero",
          dismissed: false,
        },
      },
      streamingBySession: { 1: { text: "Живой ответ...", tools: [], blocks: [{ type: "text", text: "Живой ответ..." }] } },
    });

    // Home tab -> Start overlay opens, all three tabs stay in place, hidden workspace is inert
    fireEvent.click(screen.getByTestId("mode-tab-home"));
    const startPage = await screen.findByTestId("start-page");
    expect(screen.queryByTestId("titlebar-wordmark")).toBeNull();
    expect(screen.getByTestId("mode-tab-home")).toHaveAttribute("aria-current", "page");
    expect(screen.getByTestId("mode-tab-workbench")).toBeEnabled();
    expect(screen.getByTestId("mode-tab-workbench")).not.toHaveAttribute("aria-current");

    const hiddenWorkspace = screen.getByTestId("retr-workspace");
    expect(hiddenWorkspace).toHaveAttribute("aria-hidden", "true");
    expect(hiddenWorkspace).toHaveAttribute("inert", "");

    // Editor hotkeys must not fire on Start screen
    fireEvent.keyDown(window, { ctrlKey: true, code: "KeyS" });
    fireEvent.keyDown(window, { ctrlKey: true, code: "KeyB" });
    fireEvent.keyDown(window, { ctrlKey: true, shiftKey: true, code: "KeyE" });
    expect(apiMocks.retrExportTl).not.toHaveBeenCalled();
    expect(useRetrStore.getState().bibleDrawerOpen).toBe(false);
    expect(useRetrStore.getState().uiMode).toBe("workbench");

    // Start shows "Вернуться к работе" with project name, lang, and mode
    const returnBtn = within(startPage).getByTestId("start-return-btn");
    expect(returnBtn).toHaveTextContent("Вернуться к работе");
    expect(returnBtn).toHaveTextContent("AlphaVN");
    expect(returnBtn).toHaveTextContent("tl/russian");
    expect(returnBtn).toHaveTextContent("Workbench");

    // Clicking the SAME project+lang in Recents returns without calling retrOpenProject
    fireEvent.click(within(startPage).getByTitle(projectAlpha.game_root));
    await waitFor(() => expect(screen.queryByTestId("start-page")).toBeNull());
    expect(apiMocks.retrOpenProject).not.toHaveBeenCalled();

    // All state + active stream preserved
    const st = useRetrStore.getState();
    expect(st.uiMode).toBe("workbench");
    expect(st.selectedEntryId).toBe(101);
    expect(st.drafts[101]).toBe("Ручная правка в работе");
    expect(st.filterPreset).toBe("draft");
    expect(st.sidebarCollapsed).toBe(true);
    expect(st.composerDrafts["c:/games/alphavn::russian::1"]).toBe("Неотправленный промпт");
    expect(st.composerAttachments["c:/games/alphavn::russian::1"]?.label).toBe("@script.rpy #1 · hero");
    expect(st.streamingBySession[1]?.text).toBe("Живой ответ...");

    // The editor tab leads straight back from Home
    fireEvent.click(screen.getByTestId("mode-tab-home"));
    await screen.findByTestId("start-page");
    fireEvent.click(screen.getByTestId("mode-tab-workbench"));
    await waitFor(() => expect(screen.queryByTestId("start-page")).toBeNull());
    expect(screen.getByTestId("workbench-view")).toBeInTheDocument();
    expect(useRetrStore.getState().selectedEntryId).toBe(101);

    // Home again and use "Вернуться к работе"
    fireEvent.click(screen.getByTestId("mode-tab-home"));
    await screen.findByTestId("start-return-btn");
    fireEvent.click(screen.getByTestId("start-return-btn"));
    await waitFor(() => expect(screen.queryByTestId("start-page")).toBeNull());
    expect(apiMocks.retrOpenProject).not.toHaveBeenCalled();
  });

  it("allows entering Agent without a project and stays on current screen on cancel or open error", async () => {
    apiMocks.retrProjectState.mockResolvedValue(null);
    render(<App />);
    const startPage = await screen.findByTestId("start-page");

    // Cancel folder dialog on Start -> stays on Start
    dialogMocks.pickProjectFolder.mockResolvedValueOnce(null);
    fireEvent.click(within(startPage).getByRole("button", { name: /Открыть игру/ }));
    await waitFor(() => expect(dialogMocks.pickProjectFolder).toHaveBeenCalledTimes(1));
    expect(screen.getByTestId("start-page")).toBeInTheDocument();

    // Error opening recent project on Start -> stays on Start
    apiMocks.retrOpenProject.mockRejectedValueOnce(new Error("DB unreadable"));
    fireEvent.click(within(startPage).getByTitle(projectBeta.game_root));
    await waitFor(() => expect(apiMocks.retrOpenProject).toHaveBeenCalledTimes(1));
    expect(screen.getByTestId("start-page")).toBeInTheDocument();

    // Enter without project -> opens Agent with projects sidebar, settings, no auto-opened project
    expect(screen.getByTestId("mode-tab-workbench")).toBeDisabled();
    fireEvent.click(screen.getByTestId("mode-tab-agent"));
    await waitFor(() => expect(screen.queryByTestId("start-page")).toBeNull());
    expect(screen.getByTestId("projects-sidebar")).toBeInTheDocument();
    expect(screen.getByTestId("agent-no-project-stage")).toBeInTheDocument();
    expect(useRetrStore.getState().project).toBeNull();
    expect(screen.getByTestId("agent-composer-input")).toBeDisabled();
    expect(screen.queryByTestId("titlebar-bible-btn")).toBeNull();
    expect(screen.queryByTestId("titlebar-sync-btn")).toBeNull();
    expect(screen.getByTestId("mode-tab-workbench")).toBeDisabled();

    // Error opening from project-less Agent -> stays in project-less Agent
    apiMocks.retrOpenProject.mockRejectedValueOnce(new Error("Access denied"));
    fireEvent.click(screen.getByRole("button", { name: "BetaVN" }));
    await waitFor(() => expect(apiMocks.retrOpenProject).toHaveBeenCalledTimes(2));
    expect(screen.getByTestId("agent-no-project-stage")).toBeInTheDocument();

    // Successful open transitions to working on BetaVN
    apiMocks.retrOpenProject.mockResolvedValueOnce(projectBeta);
    fireEvent.click(screen.getByRole("button", { name: "BetaVN" }));
    await waitFor(() => expect(useRetrStore.getState().project?.name).toBe("BetaVN"));
    expect(screen.queryByTestId("agent-no-project-stage")).toBeNull();
    expect(screen.getByTestId("titlebar-bible-btn")).toBeInTheDocument();
  });

  it("manages all subagent sessions (nested, orphan, excluding batch_worker) in Agent panel and Workbench tab", async () => {
    const subSessions: ChatSessionRow[] = [
      mkSession({ id: 1, title: "Основной чат", kind: "main" }),
      mkSession({
        id: 10,
        title: "Проверка терминов",
        kind: "subagent",
        parent_session_id: 1,
        model: "claude-sonnet-4",
        status: "running",
        updated_at: 3000,
      }),
      mkSession({
        id: 11,
        title: "Вложенная сверка имён",
        kind: "subagent",
        parent_session_id: 10,
        model: "gemini-2.5-flash",
        status: "completed",
        updated_at: 2500,
      }),
      mkSession({
        id: 12,
        title: "Осиротевший субагент",
        kind: "subagent",
        parent_session_id: 999,
        model: null,
        status: "failed",
        updated_at: 2000,
      }),
      mkSession({
        id: 20,
        title: "Воркер файла script.rpy",
        kind: "batch_worker",
        parent_session_id: 1,
        batch_job_id: 5,
        status: "running",
        updated_at: 3100,
      }),
    ];
    apiMocks.retrListSessions.mockResolvedValue(subSessions);
    apiMocks.retrListMessages.mockImplementation(async (sid: number) => [
      {
        id: sid * 10,
        session_id: sid,
        run_id: null,
        role: "assistant",
        content: `История сессии #${sid}`,
        tool_calls_json: null,
        attachments_json: null,
        created_at: 1000,
      },
    ]);

    render(<App />);
    await waitFor(() => expect(screen.getByTestId("sidebar-subagents-btn")).toBeInTheDocument());

    // Collapse the project node in tree -> "Субагенты" row remains visible with running count = 1 (batch_worker excluded!)
    fireEvent.click(screen.getByRole("button", { name: "AlphaVN" }));
    expect(screen.getByTestId("sidebar-subagents-btn")).toBeInTheDocument();
    expect(screen.getByTestId("sidebar-subagents-count")).toHaveTextContent("1");

    // Opening panel preserves active chat (id=1)
    const subBtn = screen.getByTestId("sidebar-subagents-btn");
    subBtn.focus();
    fireEvent.click(subBtn);
    const panel = screen.getByTestId("agent-subagents-panel");
    expect(useRetrStore.getState().activeSessionId).toBe(1);

    // Running first, then finished (nested & orphan included, batch_worker excluded)
    expect(within(panel).getByTestId("agent-subagents-row-10")).toBeInTheDocument();
    expect(within(panel).getByTestId("agent-subagents-row-11")).toBeInTheDocument();
    expect(within(panel).getByTestId("agent-subagents-row-12")).toBeInTheDocument();
    expect(within(panel).queryByTestId("agent-subagents-row-20")).toBeNull();

    // Parent labels, actual model when present, and text statuses readable without color
    expect(within(panel).getByTestId("agent-subagents-row-10")).toHaveTextContent("Основной чат");
    expect(within(panel).getByTestId("agent-subagents-row-10")).toHaveTextContent("claude-sonnet-4");
    expect(within(panel).getByTestId("agent-subagents-status-10")).toHaveTextContent("Работает");
    expect(within(panel).getByTestId("agent-subagents-row-11")).toHaveTextContent("Проверка терминов");
    expect(within(panel).getByTestId("agent-subagents-status-11")).toHaveTextContent("Завершён");
    expect(within(panel).getByTestId("agent-subagents-row-12")).toHaveTextContent(
      "Родительский чат недоступен",
    );
    expect(within(panel).getByTestId("agent-subagents-status-12")).toHaveTextContent("Ошибка");

    // Collapsible history toggle hides and restores finished subagents
    fireEvent.click(within(panel).getByTestId("agent-subagents-history-toggle"));
    expect(within(panel).queryByTestId("agent-subagents-history-rows")).toBeNull();
    fireEvent.click(within(panel).getByTestId("agent-subagents-history-toggle"));
    expect(within(panel).getByTestId("agent-subagents-history-rows")).toBeInTheDocument();

    // Stop button exists ONLY for running subagent and does NOT open its history
    expect(within(panel).queryByTestId("agent-subagents-stop-11")).toBeNull();
    fireEvent.click(within(panel).getByTestId("agent-subagents-stop-10"));
    await waitFor(() => expect(apiMocks.retrAgentCancel).toHaveBeenCalledWith(10));
    expect(useRetrStore.getState().activeSessionId).toBe(1);

    // Event updates status & counter live
    apiMocks.retrListSessions.mockResolvedValue(
      subSessions.map((s) => (s.id === 10 ? { ...s, status: "cancelled" } : s)),
    );
    eventRef.onAgent?.({ type: "subagent_cancelled", session_id: 10, title: "Проверка терминов" });
    await waitFor(() => expect(screen.getByTestId("sidebar-subagents-count")).toHaveTextContent("0"));
    expect(within(panel).getByTestId("agent-subagents-status-10")).toHaveTextContent("Остановлен");

    // Selecting orphan subagent opens its history and provides path back to main chat
    fireEvent.click(within(panel).getByTestId("agent-subagents-open-12"));
    await waitFor(() => expect(screen.getByText("История сессии #12")).toBeInTheDocument());
    expect(screen.getByTestId("agent-child-back-btn")).toHaveTextContent("Основной чат");

    // Escape closes Agent subagents panel and returns focus to trigger
    fireEvent.keyDown(window, { key: "Escape" });
    await waitFor(() => expect(screen.queryByTestId("agent-subagents-panel")).toBeNull());
    await waitFor(() => expect(screen.getByTestId("sidebar-subagents-btn")).toHaveFocus());

    // Switch to Workbench -> Subagents tab shares the same list and opens history in Workbench Chat tab
    fireEvent.click(screen.getByTestId("mode-tab-workbench"));
    await waitFor(() => expect(screen.getByTestId("workbench-view")).toBeInTheDocument());
    fireEvent.click(screen.getByTestId("wb-tab-subagents"));
    const wbSubTab = screen.getByTestId("workbench-subagents-tab");
    expect(within(wbSubTab).getByTestId("wb-subagents-row-11")).toBeInTheDocument();
    expect(within(wbSubTab).queryByTestId("wb-subagents-row-20")).toBeNull();

    // Selecting a subagent in Workbench opens its history in Workbench Chat with back-to-parent strip
    fireEvent.click(within(wbSubTab).getByTestId("wb-subagents-open-11"));
    await waitFor(() => expect(screen.getByTestId("workbench-chat-tab")).toBeInTheDocument());
    expect(screen.getByTestId("wb-child-strip")).toBeInTheDocument();
    expect(screen.getByTestId("wb-child-back-btn")).toHaveTextContent("Проверка терминов");

    // Switching projects clears foreign subagents state
    apiMocks.retrListSessions.mockResolvedValue([mkSession({ id: 50, title: "Чат Beta" })]);
    await useRetrStore.getState().openProject(projectBeta.game_root, projectBeta.target_lang);
    await waitFor(() => expect(useRetrStore.getState().project?.name).toBe("BetaVN"));
    expect(useRetrStore.getState().sessions.some((s) => s.id === 10)).toBe(false);
    expect(useRetrStore.getState().subagentsPanelOpen).toBe(false);
  });

  it("renders flat Settings-style CLI wizard, supports both steps, Escape/Tab, long names, and returns to origin", async () => {
    const longName = "Codex — Очень Длинное Название Подключения Для Проверки Переполнения";
    let harnessesState: HarnessDetectedInfo[] = [
      {
        id: "codex-1",
        name: longName,
        kind: "codex",
        driver_kind: "codex",
        installed: true,
        binary_path: "C:/bin/codex.exe",
        version: "0.90.0",
        auth_status: "unauthenticated",
        default_model: "",
        reasoning: "auto",
        extra_args: [],
        strict_isolation: true,
        binary_override: null,
        supports_model_listing: true,
      },
      {
        id: "claude-missing",
        name: "Claude Code",
        kind: "claude_code",
        driver_kind: "claude_code",
        installed: false,
        binary_path: null,
        version: null,
        auth_status: "not_installed",
        install_hint: "npm i -g @anthropic-ai/claude-code",
        default_model: "",
        reasoning: "auto",
        extra_args: [],
        strict_isolation: true,
        binary_override: null,
        supports_model_listing: false,
      },
    ];
    apiMocks.retrHarnessesDetect.mockImplementation(async () => ({
      harnesses: harnessesState,
      presets: [
        {
          kind: "antigravity",
          driver_kind: "acp",
          default_name: "Antigravity (agy)",
          default_binary: "agy",
          install_hint: "Install agy",
          login_mode: "oauth",
          installed: false,
          binary_path: null,
          version: null,
        },
        {
          kind: "codex",
          driver_kind: "codex",
          default_name: "OpenAI Codex",
          default_binary: "codex",
          install_hint: "npm i -g @openai/codex",
          login_mode: "oauth",
          installed: true,
          binary_path: "C:/bin/codex.exe",
          version: "0.90.0",
        },
      ],
      active_harness_id: null,
    }));
    apiMocks.retrHarnessUpsert.mockImplementation(async (profile) => {
      const exists = harnessesState.some((h) => h.id === profile.id);
      harnessesState = exists
        ? harnessesState.map((h) => (h.id === profile.id ? { ...h, name: profile.name } : h))
        : [
            ...harnessesState,
            {
              id: profile.id,
              name: profile.name,
              kind: profile.kind,
              driver_kind: profile.driver_kind,
              installed: profile.kind === "codex",
              binary_path: profile.kind === "codex" ? "C:/bin/codex.exe" : null,
              version: profile.kind === "codex" ? "0.90.0" : null,
              auth_status: profile.kind === "codex" ? "unauthenticated" : "not_installed",
              default_model: "",
              reasoning: "auto",
              extra_args: [],
              strict_isolation: true,
              binary_override: null,
              supports_model_listing: true,
            },
          ];
      return { harnesses: harnessesState, presets: [], active_harness_id: null };
    });

    render(<App />);
    await waitFor(() => expect(useSettingsStore.getState().settings).not.toBeNull());

    // Open wizard from Settings -> О приложении
    fireEvent.click(screen.getByTestId("settings-toggle-btn"));
    fireEvent.click(screen.getByTestId("settings-tab-about"));
    fireEvent.click(screen.getByTestId("about-open-cli-wizard"));

    const wizard = await screen.findByTestId("onboarding-wizard");
    expect(within(wizard).getByRole("heading", { name: "Подключение CLI" })).toBeInTheDocument();
    expect(within(wizard).queryByText(/Добро пожаловать/)).toBeNull();
    expect(within(wizard).getByTestId("wizard-tab-programs")).toHaveAttribute("aria-selected", "true");

    // Step 1 shows install hint next to unavailable provider and adds a second Codex profile
    expect(within(wizard).getByTestId("onboarding-preset-antigravity")).toHaveTextContent(
      "Установка:",
    );
    fireEvent.click(within(wizard).getByTestId("onboarding-add-codex"));
    await waitFor(() => expect(apiMocks.retrHarnessUpsert).toHaveBeenCalledTimes(1));

    // Step 2: rename, auth check, login/cancel, unavailable note
    fireEvent.click(within(wizard).getByTestId("wizard-tab-accounts"));
    expect(within(wizard).getByTestId("onboarding-name-codex-1")).toHaveValue(longName);
    fireEvent.change(within(wizard).getByTestId("onboarding-name-codex-1"), {
      target: { value: "Codex Личный" },
    });
    fireEvent.blur(within(wizard).getByTestId("onboarding-name-codex-1"));
    await waitFor(() =>
      expect(apiMocks.retrHarnessUpsert).toHaveBeenCalledWith(
        expect.objectContaining({ id: "codex-1", name: "Codex Личный" }),
      ),
    );

    fireEvent.click(within(wizard).getByTestId("onboarding-check-auth-codex-1"));
    expect(apiMocks.retrHarnessAuthCheck).toHaveBeenCalledWith("codex-1");

    expect(within(wizard).getByTestId("onboarding-account-card-claude-missing")).toHaveTextContent(
      "npm i -g @anthropic-ai/claude-code",
    );

    // Escape closes wizard and returns to Settings -> О приложении!
    fireEvent.keyDown(window, { key: "Escape" });
    await waitFor(() => expect(screen.queryByTestId("onboarding-wizard")).toBeNull());
    expect(screen.getByTestId("settings-drawer")).toBeInTheDocument();
    expect(screen.getByTestId("settings-tab-about")).toHaveAttribute("aria-current", "page");

    // Reopening starts cleanly on Step 1 again
    fireEvent.click(screen.getByTestId("about-open-cli-wizard"));
    const reopened = await screen.findByTestId("onboarding-wizard");
    expect(within(reopened).getByTestId("wizard-tab-programs")).toHaveAttribute(
      "aria-selected",
      "true",
    );

    // Clicking "Подключить по API-ключу" opens Settings -> Connections -> API
    fireEvent.click(within(reopened).getByTestId("onboarding-api-instead-btn"));
    await waitFor(() => expect(screen.queryByTestId("onboarding-wizard")).toBeNull());
    expect(screen.getByTestId("settings-drawer")).toBeInTheDocument();
    expect(screen.getByTestId("settings-tab-endpoints")).toHaveAttribute("aria-pressed", "true");
  });

  it("resolves legacy D1-D6 and system theme for app icon and preserves explicit icon across theme changes", async () => {
    const matchMediaListeners: Array<() => void> = [];
    let isLight = true;
    const origMatchMedia = window.matchMedia;
    window.matchMedia = vi.fn().mockImplementation(() => ({
      get matches() {
        return isLight;
      },
      media: "(prefers-color-scheme: light)",
      addEventListener: (_: string, cb: () => void) => matchMediaListeners.push(cb),
      removeEventListener: vi.fn(),
    })) as unknown as typeof window.matchMedia;

    try {
      apiMocks.settingsGet.mockResolvedValue({
        settings: { ...baseSettings, theme: "system", logo_variant: "d4" },
      });

      render(<App />);
      // System light + legacy d4 -> resolves to Index
      await waitFor(() => expect(document.documentElement.dataset.theme).toBe("index"));
      expect(document.documentElement.dataset.appIcon).toBe("index");
      expect(apiMocks.appSetWindowIcon).toHaveBeenCalledWith("index");

      // OS switches to dark -> resolves to Carbon
      isLight = false;
      for (const cb of matchMediaListeners) cb();
      expect(document.documentElement.dataset.theme).toBe("carbon");
      expect(document.documentElement.dataset.appIcon).toBe("carbon");
      expect(apiMocks.appSetWindowIcon).toHaveBeenCalledWith("carbon");

      // Appearance has exactly 3 icon swatches + separate "По теме" reset
      fireEvent.click(screen.getByTestId("settings-toggle-btn"));
      fireEvent.click(screen.getByTestId("settings-tab-appearance"));
      const logoButtons = document.querySelectorAll(".logo-picker-grid .logo-opt");
      expect(logoButtons.length).toBe(3);

      // Manual Obsidian choice survives switching theme to Index
      fireEvent.click(screen.getByTestId("logo-opt-obsidian"));
      await waitFor(() => expect(document.documentElement.dataset.appIcon).toBe("obsidian"));
      fireEvent.click(screen.getByTestId("theme-opt-index"));
      await waitFor(() => expect(document.documentElement.dataset.theme).toBe("index"));
      expect(document.documentElement.dataset.appIcon).toBe("obsidian");
    } finally {
      window.matchMedia = origMatchMedia;
    }
  });

  it("closes narrow Agent subagents overlay when opening history and preserves full source/model title", async () => {
    const longCliName = "Codex CLI — Очень Длинное Название Подключения Для Проверки Сжатия";
    const longModelId = "claude-sonnet-4-5-20250929-extended-thinking-enterprise-edition";

    apiMocks.retrHarnessesDetect.mockResolvedValue({
      harnesses: [
        {
          id: "codex-long",
          name: longCliName,
          kind: "codex",
          driver_kind: "codex",
          installed: true,
          binary_path: "C:/bin/codex.exe",
          version: "0.90.0",
          auth_status: "authenticated",
          default_model: longModelId,
          reasoning: "high",
          extra_args: [],
          strict_isolation: true,
          binary_override: null,
          supports_model_listing: true,
        },
      ],
      presets: [],
      active_harness_id: "codex-long",
    });
    apiMocks.retrListSessions.mockResolvedValue([
      mkSession({ id: 1, title: "Основной чат", kind: "main" }),
      mkSession({
        id: 14,
        title: "Сверка стиля сцены",
        kind: "subagent",
        parent_session_id: 1,
        model: longModelId,
        status: "completed",
        updated_at: 3000,
      }),
    ]);
    apiMocks.retrListMessages.mockImplementation(async (sid: number) => [
      {
        id: sid * 10,
        session_id: sid,
        run_id: null,
        role: "assistant",
        content: `История узкого оверлея #${sid}`,
        tool_calls_json: null,
        attachments_json: null,
        created_at: 1000,
      },
    ]);

    const origInnerWidth = window.innerWidth;
    const origMatchMedia = window.matchMedia;
    Object.defineProperty(window, "innerWidth", { configurable: true, writable: true, value: 920 });
    window.matchMedia = vi.fn().mockImplementation((q: string) => ({
      matches: q.includes("max-width: 1020px"),
      media: q,
      addEventListener: vi.fn(),
      removeEventListener: vi.fn(),
    })) as unknown as typeof window.matchMedia;

    try {
      render(<App />);
      await waitFor(() => expect(screen.getByTestId("agent-model-picker-trigger")).toBeInTheDocument());

      // Full source name & model ID are preserved in title in Agent
      const agentTrigger = screen.getByTestId("agent-model-picker-trigger");
      expect(agentTrigger.getAttribute("title")).toContain(longCliName);
      expect(agentTrigger.getAttribute("title")).toContain(longModelId);

      // Open narrow overlay and click subagent -> opens history AND closes overlay so history is readable
      fireEvent.click(screen.getByTestId("sidebar-subagents-btn"));
      const panel = await screen.findByTestId("agent-subagents-panel");
      fireEvent.click(within(panel).getByTestId("agent-subagents-open-14"));

      await waitFor(() => expect(screen.getByText("История узкого оверлея #14")).toBeInTheDocument());
      await waitFor(() => expect(screen.queryByTestId("agent-subagents-panel")).toBeNull());

      // Workbench compact trigger also preserves full source name & model ID in title
      fireEvent.click(screen.getByTestId("agent-child-back-btn"));
      await waitFor(() => expect(useRetrStore.getState().activeSessionId).toBe(1));
      fireEvent.click(screen.getByTestId("mode-tab-workbench"));
      const wbTrigger = await screen.findByTestId("workbench-model-picker-trigger");
      expect(wbTrigger.getAttribute("title")).toContain(longCliName);
      expect(wbTrigger.getAttribute("title")).toContain(longModelId);
    } finally {
      Object.defineProperty(window, "innerWidth", {
        configurable: true,
        writable: true,
        value: origInnerWidth,
      });
      window.matchMedia = origMatchMedia;
    }
  });
});
