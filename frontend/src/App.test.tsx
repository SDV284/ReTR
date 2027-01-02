import { beforeEach, describe, expect, it, vi } from "vitest";
import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import App from "./App";
import { onExitRequested } from "./api/events";
import { IpcError } from "./api/ipc";
import type { RetrProjectState, Settings } from "./api/types";
import { useRetrStore } from "./store/retr";
import { useSettingsStore } from "./store/settings";
import { useUiStore } from "./store/ui";
import { setPendingUpdateForTest, useUpdateStore } from "./updates";

const defaultSettings: Settings = {
  schema_version: 4,
  mode_selection_method: "auto",
  default_tl_language: "russian",
  default_provider: null,
  default_model: "",
  default_reasoning: "auto",
  openai_base_url: null,
  auto_export_on_merge: false,
  context_lines: 15,
  request_delay_ms: 1000,
  batch_delay_ms: 100,
  allow_empty_strings: true,
  theme: "graphite",
  logo_variant: "d6",
  ui_language: "ru",
  check_updates_on_start: false,
  crash_reports: false,
  recent_projects: [],
  window: { w: 1240, h: 820, maximized: false },
};

const sampleProject: RetrProjectState = {
  game_root: "C:/games/DDU-dev",
  name: "DDU-dev",
  target_lang: "Russian",
  available_langs: ["Russian"],
  has_game_dir: true,
  needs_prepare: false,
  overview: {
    source_lang: "english",
    target_lang: "Russian",
    files_count: 1,
    dirty_files_count: 1,
    total_entries: 10,
    untranslated_count: 4,
    draft_count: 5,
    ai_reviewed_count: 0,
    approved_count: 1,
    pending_staged_count: 2,
    conflict_staged_count: 0,
    qa_warning_count: 1,
    qa_error_count: 0,
    characters_count: 3,
    glossary_count: 1,
    progress: { staged: 2, untranslated: 2, draft: 5, approved: 1 },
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
      pending_staged_count: 2,
      qa_issue_count: 1,
      progress: { staged: 2, untranslated: 2, draft: 6, approved: 0 },
    },
  ],
  checkpoints: [],
  external_modified: [],
};

const apiMocks = vi.hoisted(() => ({
  settingsGet: vi.fn(),
  settingsSet: vi.fn(),
  retrListRecentProjects: vi.fn(),
  retrProjectState: vi.fn(),
  retrListScenes: vi.fn(),
  retrSpeakerCounts: vi.fn(),
  retrQueryEntries: vi.fn(),
  retrSearchEntries: vi.fn(),
  retrFindTmExact: vi.fn(),
  retrUpdateEntry: vi.fn(),
  retrAcceptSingle: vi.fn(),
  retrAcceptScope: vi.fn(),
  retrRejectScope: vi.fn(),
  retrGetBible: vi.fn(),
  retrUpsertCharacter: vi.fn(),
  retrDeleteCharacter: vi.fn(),
  retrUpsertGlossaryTerm: vi.fn(),
  retrDeleteGlossaryTerm: vi.fn(),
  retrUpdateStyleRules: vi.fn(),
  retrSaveBibleBatch: vi.fn(),
  retrEndpointsList: vi.fn(),
  retrEndpointUpsert: vi.fn(),
  retrEndpointSetActive: vi.fn(),
  retrEndpointKeyDelete: vi.fn(),
  retrPrepareProject: vi.fn(),
  retrCancelJob: vi.fn(),
  retrAgentCancel: vi.fn(),
  retrEndpointListModels: vi.fn(),
  retrEndpointProbeModels: vi.fn(),
  retrHarnessesDetect: vi.fn(),
  retrHarnessUpsert: vi.fn(),
  retrHarnessDelete: vi.fn(),
  retrHarnessSetActive: vi.fn(),
  retrHarnessListModels: vi.fn(),
  retrHarnessSavedModels: vi.fn(),
  retrHarnessQuotas: vi.fn(),
  retrHarnessAuthCheck: vi.fn(),
  retrHarnessAuthLogin: vi.fn(),
  retrHarnessAuthCancel: vi.fn(),
  retrHarnessAuthLogout: vi.fn(),
  retrListSessions: vi.fn(),
  retrCreateSession: vi.fn(),
  retrRenameSession: vi.fn(),
  retrListMessages: vi.fn(),
  retrPreviewMessageRewind: vi.fn(),
  retrDeleteChatMessage: vi.fn(),
  retrEditChatMessage: vi.fn(),
  retrAgentSend: vi.fn(),
  retrAgentRetry: vi.fn(),
  retrAgentBuildBible: vi.fn(),
  retrExportTl: vi.fn(),
  retrListQaRules: vi.fn(),
  retrBatchList: vi.fn(),
  retrBatchStart: vi.fn(),
  retrBatchResume: vi.fn(),
  appAbout: vi.fn(),
  appExit: vi.fn(),
  appSetUnsavedState: vi.fn(),
  appSetWindowIcon: vi.fn(),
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
  onAgentEvent: vi.fn(async () => () => undefined),
  onHarnessAuthEvent: vi.fn(async () => () => undefined),
}));

vi.mock("./api/dialogs", () => ({
  pickProjectFolder: vi.fn(async () => null),
}));

/** Настройки живут на «Главной»: вкладка, затем раздел. */
function openSettings(): void {
  fireEvent.click(screen.getByTestId("mode-tab-home"));
  fireEvent.click(screen.getByTestId("settings-tab-connections"));
}

beforeEach(() => {
  vi.clearAllMocks();
  let liveSettings = { ...defaultSettings };
  apiMocks.settingsGet.mockImplementation(async () => ({ settings: liveSettings }));
  apiMocks.settingsSet.mockImplementation(async (patch: Partial<Settings>) => {
    liveSettings = { ...liveSettings, ...patch };
    return { settings: liveSettings };
  });
  apiMocks.retrListRecentProjects.mockResolvedValue([
    {
      game_root: sampleProject.game_root,
      name: sampleProject.name,
      target_lang: sampleProject.target_lang,
      last_opened_at: 1000,
      exists: true,
      overview: sampleProject.overview,
    },
  ]);
  apiMocks.retrProjectState.mockResolvedValue(sampleProject);
  apiMocks.appSetUnsavedState.mockResolvedValue({});
  apiMocks.retrListScenes.mockResolvedValue([]);
  apiMocks.retrSpeakerCounts.mockResolvedValue({});
  apiMocks.retrQueryEntries.mockResolvedValue([]);
  apiMocks.retrSearchEntries.mockResolvedValue([]);
  apiMocks.retrFindTmExact.mockResolvedValue(null);
  apiMocks.retrUpdateEntry.mockResolvedValue({
    entry: null,
    overview: sampleProject.overview,
  });
  apiMocks.retrAcceptSingle.mockResolvedValue({
    overview: sampleProject.overview,
    files: sampleProject.files,
    checkpoints: [],
  });
  apiMocks.retrAcceptScope.mockResolvedValue({
    report: { accepted_count: 1, skipped_conflicts: 0, skipped_competing: 0, skipped_qa: 0 },
    overview: sampleProject.overview,
    files: sampleProject.files,
    checkpoints: [],
  });
  apiMocks.retrRejectScope.mockResolvedValue(1);
  apiMocks.retrGetBible.mockResolvedValue({
    style_rules_md: "",
    write_policy: "checkpoint",
    characters: [],
    glossary: [],
  });
  apiMocks.retrUpsertCharacter.mockImplementation(async (card) => ({
    bible: {
      style_rules_md: "",
      write_policy: "checkpoint",
      characters: [card],
      glossary: [],
    },
    overview: sampleProject.overview,
    checkpoints: [],
  }));
  apiMocks.retrDeleteCharacter.mockResolvedValue({
    bible: { style_rules_md: "", write_policy: "checkpoint", characters: [], glossary: [] },
    overview: sampleProject.overview,
    checkpoints: [],
  });
  apiMocks.retrUpsertGlossaryTerm.mockResolvedValue({
    bible: { style_rules_md: "", write_policy: "checkpoint", characters: [], glossary: [] },
    overview: sampleProject.overview,
    checkpoints: [],
  });
  apiMocks.retrDeleteGlossaryTerm.mockResolvedValue({
    bible: { style_rules_md: "", write_policy: "checkpoint", characters: [], glossary: [] },
    overview: sampleProject.overview,
    checkpoints: [],
  });
  apiMocks.retrUpdateStyleRules.mockResolvedValue({
    bible: { style_rules_md: "", write_policy: "checkpoint", characters: [], glossary: [] },
    overview: sampleProject.overview,
    checkpoints: [],
  });
  apiMocks.retrSaveBibleBatch.mockImplementation(async (batch) => {
    const cur = useRetrStore.getState().bible ?? {
      style_rules_md: "",
      write_policy: "checkpoint" as const,
      characters: [],
      glossary: [],
    };
    const nextCharTags = new Set(batch.characters.map((x: { card: { tag: string } }) => x.card.tag));
    const removedCharTags = new Set(
      batch.characters
        .map((x: { previous_tag: string | null }) => x.previous_tag)
        .filter((t: string | null): t is string => t !== null && t.length > 0 && !nextCharTags.has(t)),
    );
    const charMap = new Map(
      cur.characters.filter((c) => !removedCharTags.has(c.tag)).map((c) => [c.tag, c]),
    );
    for (const item of batch.characters) {
      charMap.set(item.card.tag, item.card);
    }

    const nextGlossKeys = new Set(
      batch.glossary.map((x: { term: { source_term: string } }) => x.term.source_term),
    );
    const removedGlossKeys = new Set(
      batch.glossary
        .map((x: { previous_source_term: string | null }) => x.previous_source_term)
        .filter((k: string | null): k is string => k !== null && k.length > 0 && !nextGlossKeys.has(k)),
    );
    const glossMap = new Map(
      cur.glossary
        .filter((g) => !removedGlossKeys.has(g.source_term))
        .map((g) => [g.source_term, g]),
    );
    let nextId = 100;
    for (const item of batch.glossary) {
      const existing = glossMap.get(item.term.source_term);
      glossMap.set(item.term.source_term, {
        id: existing?.id ?? nextId++,
        ...item.term,
      });
    }

    return {
      checkpoint_id: 1,
      bible: {
        style_rules_md: batch.style_rules_md ?? cur.style_rules_md,
        write_policy: cur.write_policy,
        characters: Array.from(charMap.values()),
        glossary: Array.from(glossMap.values()),
      },
      overview: sampleProject.overview,
      checkpoints: [],
    };
  });
  apiMocks.retrEndpointsList.mockResolvedValue({
    endpoints: [],
    active_endpoint_id: null,
  });
  apiMocks.retrEndpointUpsert.mockResolvedValue({
    endpoints: [],
    active_endpoint_id: null,
  });
  apiMocks.retrEndpointSetActive.mockResolvedValue({
    endpoints: [],
    active_endpoint_id: null,
  });
  apiMocks.retrEndpointListModels.mockResolvedValue([]);
  apiMocks.retrEndpointProbeModels.mockResolvedValue([]);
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
  apiMocks.retrHarnessSavedModels.mockResolvedValue({});
  apiMocks.retrHarnessQuotas.mockResolvedValue([]);
  apiMocks.retrHarnessAuthCheck.mockResolvedValue({ status: "unauthenticated" });
  apiMocks.retrHarnessAuthLogin.mockResolvedValue(undefined);
  apiMocks.retrHarnessAuthCancel.mockResolvedValue(true);
  apiMocks.retrHarnessAuthLogout.mockResolvedValue({ status: "unauthenticated" });
  apiMocks.retrAgentSend.mockResolvedValue(undefined);
  apiMocks.retrListSessions.mockResolvedValue([
    {
      id: 1,
      title: "Основная сессия",
      kind: "main",
      parent_session_id: null,
      batch_job_id: null,
      batch_chunk_id: null,
      driver_kind: "builtin_api",
      profile_id: null,
      model: "gpt-4o-mini",
      status: "idle",
      tokens_in: 0,
      tokens_out: 0,
      context_used: 0,
      context_limit: 128000,
      created_at: 1000,
      updated_at: 1000,
    },
  ]);
  apiMocks.retrCreateSession.mockResolvedValue({
    id: 2,
    title: "Сессия #2",
    kind: "main",
    parent_session_id: null,
    batch_job_id: null,
    batch_chunk_id: null,
    driver_kind: "builtin_api",
    profile_id: null,
    model: "gpt-4o-mini",
    status: "idle",
    tokens_in: 0,
    tokens_out: 0,
    context_used: 0,
    context_limit: 128000,
    created_at: 1001,
    updated_at: 1001,
  });
  apiMocks.retrListMessages.mockResolvedValue([]);
  apiMocks.retrRenameSession.mockImplementation(async (id: number, title: string) => ({
    id,
    title,
    kind: "main",
    parent_session_id: null,
    batch_job_id: null,
    batch_chunk_id: null,
    driver_kind: "builtin_api",
    profile_id: null,
    model: "gpt-4o-mini",
    status: "idle",
    tokens_in: 0,
    tokens_out: 0,
    context_used: 0,
    context_limit: 128000,
    created_at: 1000,
    updated_at: 1002,
  }));
  apiMocks.retrPreviewMessageRewind.mockResolvedValue({
    deleted_messages_count: 1,
    pending_staged_count: 0,
    affected_run_ids: [],
  });
  apiMocks.retrDeleteChatMessage.mockResolvedValue({
    deleted_messages: 1,
    discarded_staged: 0,
    messages: [],
    overview: sampleProject.overview,
  });
  apiMocks.retrEditChatMessage.mockResolvedValue({
    deleted_messages: 1,
    discarded_staged: 0,
    messages: [],
    overview: sampleProject.overview,
  });
  apiMocks.retrAgentRetry.mockResolvedValue(undefined);
  apiMocks.retrListQaRules.mockResolvedValue([]);
  apiMocks.retrBatchList.mockResolvedValue([]);
  apiMocks.appAbout.mockResolvedValue({
    name: "ReTR",
    version: "0.99.0",
    log_dir: null,
    config_dir: null,
    unrpyc_available: true,
  });
  apiMocks.appSetWindowIcon.mockResolvedValue(undefined);

  useSettingsStore.setState({ settings: null, loading: false });
  useUpdateStore.getState().reset();
  useRetrStore.setState({
    uiMode: "agent",
    startScreenMode: "auto",
    sidebarCollapsed: false,
    agentTool: "bible",
    toolsHidden: false,
    batchOpen: false,
    bibleDrawerOpen: false,
    bibleInitialSpeaker: null,
    settingsOpen: false,
    settingsTab: "connections",
    homeError: null,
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
    editorTool: "chat",
    bible: null,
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
    activeHarnessId: null,
    harnessesLoading: false,
    harnessModels: {},
    harnessModelsLoading: {},
    harnessModelsError: {},
    harnessModelsAskedAt: {},
    harnessQuotas: [],
    harnessQuotasLoading: false,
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

describe("ReTR", () => {
  it("opens appearance from Start, applies both themes and motion without scanning CLI again", async () => {
    apiMocks.retrProjectState.mockResolvedValue(null);
    apiMocks.settingsGet.mockResolvedValue({ settings: { ...defaultSettings, theme: "light" } });
    render(<App />);
    await waitFor(() => expect(document.documentElement.dataset.theme).toBe("index"));
    const start = screen.getByTestId("start-page");
    expect(start).toHaveTextContent("DDU-dev");
    fireEvent.click(within(start).getByRole("button", { name: /Интерфейс/ }));
    const scans = apiMocks.retrHarnessesDetect.mock.calls.length;
    const tab = screen.getByTestId("settings-tab-appearance");
    expect(tab).toHaveAttribute("aria-current", "page");
    fireEvent.click(screen.getByTestId("theme-opt-carbon"));
    await waitFor(() => expect(document.documentElement.dataset.theme).toBe("carbon"));
    fireEvent.click(screen.getByTestId("settings-motion"));
    await waitFor(() => expect(document.documentElement.dataset.motion).toBe("off"));
    expect(apiMocks.settingsSet).toHaveBeenCalledWith({ ui_animations: false });
    expect(apiMocks.retrHarnessesDetect).toHaveBeenCalledTimes(scans);
    // «Начало» возвращает к списку проектов.
    fireEvent.click(screen.getByTestId("settings-tab-start"));
    expect(screen.getByRole("heading", { name: "Начало" })).toBeInTheDocument();
  });

  it("adds a checked connection and forgets a typed key when the section closes", async () => {
    render(<App />);
    await waitFor(() => expect(useSettingsStore.getState().settings).not.toBeNull());
    openSettings();
    // Подключений нет: форма ключа API раскрыта сразу.
    fireEvent.change(screen.getByLabelText("Ключ API"), { target: { value: "dummy-value" } });
    fireEvent.click(screen.getByTestId("new-connection-local"));
    fireEvent.click(screen.getByRole("button", { name: "Ollama" }));
    expect(screen.getByLabelText("Адрес сервера")).toHaveValue("http://127.0.0.1:11434/v1");
    fireEvent.click(screen.getByTestId("new-connection-api"));
    expect(screen.queryByDisplayValue("dummy-value")).toBeNull();

    fireEvent.change(screen.getByLabelText("Ключ API"), { target: { value: "dummy-value" } });
    fireEvent.click(screen.getByTestId("settings-tab-agent"));
    fireEvent.click(screen.getByTestId("settings-tab-connections"));
    expect(screen.queryByDisplayValue("dummy-value")).toBeNull();

    // Сначала проверка, потом «Добавить» с моделью из ответа сервера.
    apiMocks.retrEndpointProbeModels.mockResolvedValueOnce(["gemini-2.5-pro"]);
    fireEvent.change(screen.getByLabelText("Ключ API"), { target: { value: "real-key" } });
    fireEvent.click(screen.getByTestId("probe-models-btn"));
    fireEvent.click(await screen.findByTestId("endpoint-save-btn"));
    await waitFor(() =>
      expect(apiMocks.retrEndpointUpsert).toHaveBeenCalledWith(
        expect.objectContaining({
          name: "Google Gemini",
          protocol: "gemini_native",
          default_model: "gemini-2.5-pro",
        }),
        "real-key",
      ),
    );
  });

  it("offers to add a connection without a check only after the check fails", async () => {
    render(<App />);
    await waitFor(() => expect(useSettingsStore.getState().settings).not.toBeNull());
    openSettings();
    fireEvent.click(screen.getByTestId("new-connection-local"));
    expect(screen.queryByTestId("save-unchecked-btn")).toBeNull();
    apiMocks.retrEndpointProbeModels.mockRejectedValueOnce(new Error("connection refused"));
    fireEvent.click(screen.getByTestId("probe-models-btn"));
    expect(await screen.findByTestId("endpoint-probe-error")).toHaveTextContent(
      "Не удалось подключиться к серверу",
    );
    expect(apiMocks.retrEndpointUpsert).not.toHaveBeenCalled();
    fireEvent.click(screen.getByTestId("save-unchecked-btn"));
    await waitFor(() =>
      expect(apiMocks.retrEndpointUpsert).toHaveBeenCalledWith(
        expect.objectContaining({ name: "LM Studio", default_model: "local-model" }),
        null,
      ),
    );
  });

  it("keeps the active CLI model when editing an inactive API connection", async () => {
    const ep = {
      id: "test", name: "Test API", protocol: "open_ai_compat", base_url: "https://example.org",
      default_model: "api-model", reasoning: "auto", key_present: false, max_concurrency: 4,
      request_delay_ms: 800,
    };
    const response = { endpoints: [ep], active_endpoint_id: ep.id };
    apiMocks.retrEndpointsList.mockResolvedValue(response);
    apiMocks.retrEndpointUpsert.mockResolvedValue(response);
    apiMocks.retrHarnessesDetect.mockResolvedValue({
      harnesses: [{
        id: "cli", name: "Codex", kind: "codex", driver_kind: "codex", installed: true,
        default_model: "cli-model", reasoning: "high", auth_status: "authenticated",
      }],
      active_harness_id: "cli",
    });
    render(<App />);
    await waitFor(() => expect(useRetrStore.getState().selectedModel).toBe("cli-model"));
    openSettings();
    expect(screen.getByTestId("harness-activate-cli")).toHaveAttribute("aria-pressed", "true");
    expect(screen.getByTestId("endpoint-activate-test")).toHaveAttribute("aria-pressed", "false");
    fireEvent.click(screen.getByTestId("endpoint-menu-test"));
    fireEvent.click(screen.getByTestId("endpoint-menu-test-edit"));
    fireEvent.click(screen.getByTestId("endpoint-save-btn"));
    await waitFor(() => expect(screen.queryByTestId("endpoint-form-test")).toBeNull());
    expect(apiMocks.retrEndpointUpsert).toHaveBeenCalledWith(
      expect.objectContaining({ max_concurrency: 4, request_delay_ms: 800 }), null,
    );
    expect(useRetrStore.getState()).toMatchObject({
      activeHarnessId: "cli", selectedModel: "cli-model", selectedReasoning: "high",
    });
  });

  it("maps existing Graphite settings to Carbon, shows single Wordmark and switches Agent/Workbench in TitleBar", async () => {
    const { container } = render(<App />);

    await waitFor(() => expect(screen.getByTestId("agent-staged-card")).toBeInTheDocument());
    expect(document.documentElement.dataset.theme).toBe("carbon");
    // TitleBar uses a single Wordmark (not RetrLogo) and no legacy HUD toggle
    expect(container.querySelector("header .retr-wordmark")).not.toBeNull();
    expect(container.querySelector("header [data-logo-variant]")).toBeNull();
    expect(screen.queryByTestId("hud-toggle-btn")).toBeNull();

    // Collapse left sidebar -> narrow column of projects and the project name in TitleBar
    fireEvent.click(screen.getByTestId("sidebar-collapse-btn"));
    expect(screen.getByTestId("projects-sidebar")).toHaveClass("is-mini");
    expect(container.querySelector(".tb-collapsed-proj")?.textContent).toBe("DDU-dev");
    fireEvent.click(screen.getByTestId("sidebar-collapse-btn"));
    expect(screen.getByTestId("projects-sidebar")).not.toHaveClass("is-mini");

    // Switch Agent -> Workbench directly via shared TitleBar tabs
    fireEvent.click(screen.getByTestId("mode-tab-workbench"));
    await waitFor(() => expect(screen.getByTestId("workbench-view")).toBeInTheDocument());
    expect(screen.getByTestId("workbench-chat-tab")).toBeInTheDocument();

    // Another tool replaces the chat
    fireEvent.click(screen.getByTestId("tool-history"));
    expect(screen.getByTestId("panel-history")).toBeInTheDocument();
  });

  it("lets the user pick Carbon/Index/Obsidian app icon, reset to theme, density, and theme Obsidian in tabbed Settings", async () => {
    render(<App />);
    await waitFor(() => expect(useSettingsStore.getState().settings).not.toBeNull());

    openSettings();
    fireEvent.click(screen.getByTestId("settings-tab-appearance"));

    // Legacy d6 means "follow the theme"
    const icon = screen.getByTestId("logo-select");
    expect(icon).toHaveValue("auto");

    // Manual pick Index icon -> stays Index even after switching theme to Obsidian
    fireEvent.change(icon, { target: { value: "index" } });
    await waitFor(() => expect(icon).toHaveValue("index"));
    expect(apiMocks.settingsSet).toHaveBeenCalledWith({ logo_variant: "index" });
    expect(apiMocks.appSetWindowIcon).toHaveBeenCalledWith("index");

    fireEvent.click(screen.getByTestId("theme-opt-obsidian"));
    await waitFor(() => expect(document.documentElement.dataset.theme).toBe("obsidian"));
    expect(icon).toHaveValue("index");
    expect(document.documentElement.dataset.appIcon).toBe("index");

    // Back to "По цветовой схеме" -> follows Obsidian
    fireEvent.change(icon, { target: { value: "auto" } });
    await waitFor(() => expect(document.documentElement.dataset.appIcon).toBe("obsidian"));
    expect(apiMocks.settingsSet).toHaveBeenCalledWith({ logo_variant: "auto" });

    fireEvent.click(screen.getByTestId("density-opt-compact"));
    await waitFor(() => expect(document.documentElement.dataset.density).toBe("compact"));
  });

  it("supports creating a new agent session from ProjectsSidebar", async () => {
    render(<App />);
    await waitFor(() => expect(screen.getByTestId("new-session-btn")).toBeInTheDocument());

    fireEvent.click(screen.getByTestId("new-session-btn"));
    await waitFor(() => expect(apiMocks.retrCreateSession).toHaveBeenCalledTimes(1));
  });

  it("loads and displays Google Gemini models in unified 3-column model/reasoning picker and SettingsDrawer", async () => {
    const geminiEp = {
      id: "google-gemini",
      name: "Google Gemini",
      protocol: "gemini_native" as const,
      base_url: "https://generativelanguage.googleapis.com/v1beta",
      default_model: "gemini-2.5-flash",
      reasoning: "auto" as const,
      max_concurrency: 2,
      request_delay_ms: 150,
      key_present: true,
      masked_tail: "...1234",
    };
    const orEp = {
      id: "openrouter",
      name: "OpenRouter",
      protocol: "open_ai_compat" as const,
      base_url: "https://openrouter.ai/api/v1",
      default_model: "google/gemma-4-31b",
      reasoning: "medium" as const,
      max_concurrency: 2,
      request_delay_ms: 150,
      key_present: true,
      masked_tail: "...9999",
    };
    apiMocks.retrEndpointsList.mockResolvedValue({
      endpoints: [geminiEp, orEp],
      active_endpoint_id: "google-gemini",
    });
    apiMocks.retrEndpointSetActive.mockImplementation(async (id: string | null) => ({
      endpoints: [geminiEp, orEp],
      active_endpoint_id: id,
    }));
    apiMocks.retrEndpointListModels.mockResolvedValue([
      "gemini-2.5-pro",
      "gemini-2.5-flash",
      "gemini-2.0-flash",
    ]);
    apiMocks.retrEndpointUpsert.mockImplementation(async (ep) => ({
      endpoints: [
        ep.id === geminiEp.id ? { ...geminiEp, ...ep } : geminiEp,
        ep.id === orEp.id ? { ...orEp, ...ep } : orEp,
      ],
      active_endpoint_id: ep.id,
    }));

    render(<App />);
    // Bottom composer is always pinned cleanly in Studio V2
    await waitFor(() => expect(screen.getByTestId("agent-bottom-composer")).toBeInTheDocument());

    // Open compact 2-column model/connection popover with bottom reasoning slider
    const trigger = screen.getByTestId("agent-model-picker-trigger");
    fireEvent.click(trigger);
    await waitFor(() =>
      expect(screen.getByTestId("agent-model-picker-popover")).toBeInTheDocument(),
    );

    // Left: endpoints, Right: searchable live models, Bottom: discrete reasoning slider
    expect(screen.getByTestId("mp-endpoint-google-gemini")).toBeInTheDocument();
    expect(screen.getByTestId("mp-endpoint-openrouter")).toBeInTheDocument();
    await waitFor(() => expect(screen.getByTestId("mp-model-gemini-2.5-pro")).toBeInTheDocument());
    expect(screen.getByTestId("mp-reasoning-slider")).toBeInTheDocument();

    // Select model + reasoning level "high"
    fireEvent.click(screen.getByTestId("mp-model-gemini-2.5-pro"));
    fireEvent.click(screen.getByTestId("mp-reasoning-high"));
    await waitFor(() =>
      expect(screen.getByTestId("agent-model-picker-reasoning-badge").textContent).toBe("Много"),
    );
    expect(apiMocks.retrEndpointUpsert).toHaveBeenCalledWith(
      expect.objectContaining({ id: "google-gemini", reasoning: "high" }),
      null,
    );

    // Home -> connection menu -> searchable models panel
    openSettings();
    await waitFor(() =>
      expect(screen.getByTestId("endpoint-menu-google-gemini")).toBeInTheDocument(),
    );
    fireEvent.click(screen.getByTestId("endpoint-menu-google-gemini"));
    fireEvent.click(screen.getByTestId("endpoint-menu-google-gemini-models"));
    await waitFor(() =>
      expect(screen.getByTestId("endpoint-models-panel-google-gemini")).toBeInTheDocument(),
    );
    expect(screen.getByRole("button", { name: /gemini-2\.5-pro/i })).toBeInTheDocument();
  });

  it("supports session rename, retry-on-error button, and edit message staged-edits confirmation popup", async () => {
    const ep = {
      id: "or",
      name: "OpenRouter",
      protocol: "open_ai_compat" as const,
      base_url: "https://openrouter.ai/api/v1",
      default_model: "google/gemma-4-31b",
      reasoning: "auto",
      max_concurrency: 2,
      request_delay_ms: 100,
      key_present: true,
      masked_tail: "...9999",
    };
    apiMocks.retrEndpointsList.mockResolvedValue({
      endpoints: [ep],
      active_endpoint_id: "or",
    });
    apiMocks.retrListMessages.mockResolvedValue([
      {
        id: 10,
        session_id: 1,
        run_id: 5,
        role: "user",
        content: "Переведи интерфейс",
        tool_calls_json: null,
        attachments_json: null,
        created_at: 1000,
      },
    ]);

    render(<App />);
    await waitFor(() => expect(screen.getByTestId("session-rename-1")).toBeInTheDocument());

    // 1. Rename session inline
    fireEvent.click(screen.getByTestId("session-rename-1"));
    const renameInput = screen.getByTestId("rename-session-input-1") as HTMLInputElement;
    fireEvent.change(renameInput, { target: { value: "Перевод UI" } });
    fireEvent.keyDown(renameInput, { key: "Enter" });
    await waitFor(() => expect(apiMocks.retrRenameSession).toHaveBeenCalledWith(1, "Перевод UI"));

    // 2. Simulate provider error -> the error strip offers "Повторить" and calls retrAgentRetry
    useRetrStore.getState().handleAgentEvent({
      type: "error",
      session_id: 1,
      code: "E_RATE_LIMIT",
      message: "High demand on Google API",
    });
    await waitFor(() => expect(screen.getByTestId("retry-last-btn")).toBeInTheDocument());
    expect(screen.getByTestId("retry-last-btn")).not.toBeDisabled();
    fireEvent.click(screen.getByTestId("retry-last-btn"));
    await waitFor(() => expect(apiMocks.retrAgentRetry).toHaveBeenCalledTimes(1));

    // Clear streaming state so user message action buttons are visible
    useRetrStore.setState({ streamingBySession: {} });
    await waitFor(() => expect(screen.getByTestId("msg-edit-btn-10")).toBeInTheDocument());

    // 3. Edit user message when unaccepted staged edits exist -> the same place asks keep vs discard
    apiMocks.retrPreviewMessageRewind.mockResolvedValue({
      deleted_messages_count: 1,
      pending_staged_count: 2,
      affected_run_ids: [5],
    });
    fireEvent.click(screen.getByTestId("msg-edit-btn-10"));
    const editBox = await screen.findByTestId("msg-edit-box-10");
    expect(editBox).toHaveTextContent("Предложения после него: 2");
    const textarea = editBox.querySelector("textarea")!;
    fireEvent.change(textarea, { target: { value: "Переведи интерфейс аккуратнее" } });
    fireEvent.click(screen.getByTestId("rewind-discard-staged-btn"));
    fireEvent.click(screen.getByTestId("msg-edit-save-10"));
    await waitFor(() =>
      expect(apiMocks.retrEditChatMessage).toHaveBeenCalledWith(
        1,
        10,
        "Переведи интерфейс аккуратнее",
        true,
        expect.objectContaining({ resend: true }),
      ),
    );
  });

  it("renders collapsible reasoning/tool steps, final Markdown+HTML reply, copy button, duration, and '/' menu", async () => {
    const writeText = vi.fn().mockResolvedValue(undefined);
    Object.defineProperty(navigator, "clipboard", {
      value: { writeText },
      configurable: true,
    });

    apiMocks.retrListMessages.mockResolvedValue([
      {
        id: 20,
        session_id: 1,
        run_id: 8,
        role: "assistant",
        content: "Сначала читаю сцену.\nГотово!",
        tool_calls_json: JSON.stringify({
          version: 2,
          duration_ms: 2400,
          model: "google/gemma-4-31b",
          blocks: [
            { type: "reasoning", text: "Проверяю контекст сцены и глоссарий..." },
            { type: "text", text: "**Шаг 1**: читаю сцену <script>alert(1)</script>" },
            { type: "tool", id: "t1", name: "read_scene", ok: true, summary: "20 строк" },
            { type: "text", text: "<details open><summary>Итог</summary>Готово!</details>" },
          ],
        }),
        attachments_json: null,
        created_at: 1733680000,
      },
    ]);

    const { container } = render(<App />);
    await waitFor(() => expect(screen.getByTestId("agent-steps-collapse")).toBeInTheDocument());

    // Active chat pins composer to the bottom below agent-active-feed
    expect(screen.getByTestId("agent-active-feed")).toBeInTheDocument();
    expect(screen.getByTestId("agent-bottom-composer")).toBeInTheDocument();
    expect(screen.queryByTestId("agent-empty-stage")).toBeNull();

    // Intermediate reasoning + tool + intermediate text are grouped inside collapsible row
    const summary = screen.getByTestId("agent-steps-summary");
    expect(summary).toHaveAttribute("aria-expanded", "false");
    expect(summary.textContent).toContain("прочитал 20 реплик");
    expect(screen.queryByTestId("agent-reasoning-block")).toBeNull();
    fireEvent.click(summary);
    expect(screen.getByTestId("agent-reasoning-block").textContent).toContain(
      "Проверяю контекст сцены",
    );
    expect(screen.getByText("Прочитал реплики")).toBeInTheDocument();

    // Final reply Markdown & safe <details> rendered, <script> stripped
    expect(container.querySelector("strong")).toBeInTheDocument();
    expect(container.querySelector(".agent-text details summary")?.textContent).toBe("Итог");
    expect(container.querySelector("script")).toBeNull();

    // Reply footer shows duration & copy button copies final reply
    expect(screen.getByTestId("msg-duration").textContent).toContain("2 с");
    fireEvent.click(screen.getByTestId("msg-copy-btn"));
    await waitFor(() =>
      expect(writeText).toHaveBeenCalledWith(
        "<details open><summary>Итог</summary>Готово!</details>",
      ),
    );

    // Typing "/" opens slash-command autocomplete popup
    const composer = screen.getByTestId("agent-composer-input");
    fireEvent.change(composer, { target: { value: "/" } });
    expect(screen.getByTestId("slash-command-menu")).toBeInTheDocument();
    expect(screen.getByTestId("slash-opt-compact")).toBeInTheDocument();
    expect(screen.getByTestId("slash-opt-qa")).toBeInTheDocument();
  });

  it("auto-detects external CLI harnesses in 3-column picker and SettingsDrawer, routes prompts via harnessId", async () => {
    let harnesses = [
      {
        id: "claude_code",
        name: "Claude Code",
        driver_kind: "claude_code" as const,
        installed: true,
        binary_path: "C:/Users/dev/.local/bin/claude.exe",
        version: "2.1.339",
        default_model: "sonnet",
        reasoning: "auto" as const,
        extra_args: [],
        strict_isolation: true,
        binary_override: null,
        supports_model_listing: true,
      },
      {
        id: "opencode",
        name: "OpenCode",
        driver_kind: "acp" as const,
        installed: true,
        binary_path: "C:/scoop/shims/opencode.exe",
        version: "2.3.2",
        default_model: "",
        reasoning: "auto" as const,
        extra_args: [],
        strict_isolation: true,
        binary_override: null,
        supports_model_listing: true,
      },
    ];
    let activeHarnessId: string | null = null;

    apiMocks.retrHarnessesDetect.mockImplementation(async () => ({
      harnesses,
      active_harness_id: activeHarnessId,
    }));
    apiMocks.retrHarnessSetActive.mockImplementation(async (id: string | null) => {
      activeHarnessId = id;
      return { harnesses, active_harness_id: activeHarnessId };
    });
    apiMocks.retrHarnessUpsert.mockImplementation(async (profile) => {
      harnesses = harnesses.map((h) =>
        h.id === profile.id
          ? {
              ...h,
              default_model: profile.default_model,
              reasoning: profile.reasoning,
              strict_isolation: profile.strict_isolation,
              extra_args: profile.extra_args,
              binary_override: profile.binary_override ?? null,
            }
          : h,
      );
      return { harnesses, active_harness_id: activeHarnessId };
    });
    apiMocks.retrHarnessListModels.mockResolvedValue([
      {
        id: "claude-sonnet-5-5",
        display_name: "Sonnet 5.5",
        context_limit: 1_000_000,
        disabled: false,
        supports_reasoning: true,
        reasoning_levels: [
          { value: "low" },
          { value: "medium" },
          { value: "high" },
          { value: "xhigh" },
          { value: "max" },
        ],
        default_reasoning: "medium",
      },
      {
        id: "claude-opus-5-5",
        display_name: "Opus 5.5",
        context_limit: 1_000_000,
        disabled: true,
        badge: "Pro",
        supports_reasoning: true,
        reasoning_levels: [{ value: "low" }, { value: "high" }],
        default_reasoning: "high",
      },
    ]);

    render(<App />);

    // Even with 0 API endpoints, installed external harnesses reveal the 3-column model picker trigger
    await waitFor(() =>
      expect(screen.getByTestId("agent-model-picker-trigger")).toBeInTheDocument(),
    );

    // Open picker and activate Claude Code harness
    fireEvent.click(screen.getByTestId("agent-model-picker-trigger"));
    expect(screen.getByTestId("mp-harness-claude_code")).toBeInTheDocument();
    expect(screen.getByTestId("mp-harness-opencode")).toBeInTheDocument();

    fireEvent.click(screen.getByTestId("mp-harness-claude_code"));
    await waitFor(() =>
      expect(apiMocks.retrHarnessSetActive).toHaveBeenCalledWith("claude_code"),
    );

    // Structured models render: enabled Sonnet 5.5 + dimmed disabled Opus 5.5 with Pro badge
    await waitFor(() =>
      expect(screen.getByTestId("mp-model-claude-sonnet-5-5")).toBeInTheDocument(),
    );
    const disabledOpus = screen.getByTestId("mp-model-claude-opus-5-5") as HTMLButtonElement;
    expect(disabledOpus.disabled).toBe(true);
    expect(disabledOpus.textContent).toContain("Pro");

    // Select Sonnet 5.5 and verify dynamic per-model reasoning levels (no "off", has "xhigh" & "max")
    fireEvent.click(screen.getByTestId("mp-model-claude-sonnet-5-5"));
    await waitFor(() =>
      expect(screen.getByTestId("mp-reasoning-max")).toBeInTheDocument(),
    );
    expect(screen.queryByTestId("mp-reasoning-off")).not.toBeInTheDocument();
    fireEvent.click(screen.getByTestId("mp-reasoning-xhigh"));

    // Trigger now displays Sonnet 5.5 and its level
    await waitFor(() =>
      expect(screen.getByTestId("agent-model-picker-trigger").textContent).toContain("Sonnet 5.5"),
    );
    expect(screen.getByTestId("agent-model-picker-reasoning-badge").textContent).toBe("Очень много");

    // Sending a prompt routes via harnessId (not endpointId) with selected model & reasoning
    const composer = screen.getByTestId("agent-composer-input");
    fireEvent.change(composer, { target: { value: "Проверь сцену intro" } });
    fireEvent.keyDown(composer, { key: "Enter", shiftKey: false });
    await waitFor(() => expect(apiMocks.retrAgentSend).toHaveBeenCalled());
    expect(apiMocks.retrAgentSend.mock.calls[0]?.[2]).toMatchObject({
      endpointId: null,
      harnessId: "claude_code",
      model: "claude-sonnet-5-5",
      reasoning: "xhigh",
    });

    // Open Settings -> External Harnesses tab, toggle strict isolation and save
    openSettings();
    await waitFor(() => expect(screen.getByTestId("harness-card-claude_code")).toBeInTheDocument());
    expect(screen.getByTestId("harness-card-opencode")).toBeInTheDocument();

    fireEvent.click(screen.getByTestId("harness-menu-claude_code"));
    fireEvent.click(screen.getByTestId("harness-menu-claude_code-edit"));
    const strictSwitch = screen.getByTestId("harness-strict-claude_code");
    expect(strictSwitch).toHaveAttribute("aria-checked", "true");
    fireEvent.click(strictSwitch);
    fireEvent.submit(screen.getByTestId("harness-form-claude_code"));

    await waitFor(() => expect(apiMocks.retrHarnessUpsert).toHaveBeenCalled());
    const savedProfile = apiMocks.retrHarnessUpsert.mock.calls.at(-1)?.[0];
    expect(savedProfile?.strict_isolation).toBe(false);
  });

  it("opens batch translation in place of the chat, starts it and lists its files", async () => {
    apiMocks.retrEndpointsList.mockResolvedValue({
      endpoints: [
        {
          id: "ep1",
          name: "OpenAI",
          protocol: "open_ai_compat",
          base_url: "https://api.openai.com/v1",
          default_model: "gpt-4o-mini",
          reasoning: "auto",
          max_concurrency: 2,
          request_delay_ms: 0,
          key_present: true,
          masked_tail: "...1234",
        },
      ],
      active_endpoint_id: "ep1",
    });
    apiMocks.retrListSessions.mockResolvedValue([
      {
        id: 1,
        title: "Основная сессия",
        kind: "main",
        parent_session_id: null,
        batch_job_id: null,
        batch_chunk_id: null,
        driver_kind: "builtin_api",
        profile_id: "ep1",
        model: "gpt-4o-mini",
        status: "idle",
        tokens_in: 0,
        tokens_out: 0,
        context_used: 0,
        context_limit: 128000,
        created_at: 1,
        updated_at: 1,
      },
      {
        id: 20,
        title: "day1.rpy",
        kind: "batch_worker",
        parent_session_id: 1,
        batch_job_id: 7,
        batch_chunk_id: 100,
        driver_kind: "builtin_api",
        profile_id: "ep1",
        model: "gpt-4o-mini",
        status: "running",
        tokens_in: 120,
        tokens_out: 40,
        context_used: 160,
        context_limit: 128000,
        created_at: 2,
        updated_at: 2,
      },
    ]);
    apiMocks.retrBatchStart.mockResolvedValue({
      id: 7,
      driver_kind: "builtin_api",
      profile_id: "ep1",
      model: "gpt-4o-mini",
      status: "running",
      config_json: JSON.stringify({ mode: "autonomous_agent", chunk_size: 70, prefill_tm: true }),
      total_chunks: 3,
      done_chunks: 1,
      running_chunks: 1,
      failed_chunks: 0,
      created_at: 2,
      updated_at: 2,
    });

    render(<App />);

    await waitFor(() => expect(screen.getByTestId("batch-menu-btn")).toBeInTheDocument());
    fireEvent.click(screen.getByTestId("batch-menu-btn"));
    expect(screen.getByTestId("batch-page")).toBeInTheDocument();
    expect(screen.queryByTestId("agent-view")).toBeNull();

    fireEvent.click(screen.getByTestId("batch-advanced"));
    fireEvent.click(screen.getByTestId("batch-mode-autonomous_agent"));
    fireEvent.click(screen.getByTestId("batch-launch-submit-btn"));

    await waitFor(() => expect(apiMocks.retrBatchStart).toHaveBeenCalled());
    expect(apiMocks.retrBatchStart.mock.calls[0]?.[0]).toMatchObject({
      mode: "autonomous_agent",
      chunk_size: 70,
      prefill_tm: true,
    });

    // The page switches to progress with a row per file, the sidebar shows the share done
    await waitFor(() => expect(screen.getByTestId("batch-worker-20")).toBeInTheDocument());
    expect(screen.getByTestId("batch-worker-20")).toHaveTextContent("day1.rpy");
    expect(screen.getByTestId("batch-menu-btn")).toHaveTextContent("33%");
  });

  it("Composer context/quota popover adapts context window to active harness model and shows account quotas", async () => {
    apiMocks.retrHarnessesDetect.mockResolvedValue({
      harnesses: [
        {
          id: "codex",
          name: "OpenAI Codex",
          driver_kind: "codex",
          installed: true,
          binary_path: "C:/scoop/shims/codex.exe",
          version: "0.174.0",
          default_model: "gpt-6.2-sol",
          reasoning: "low",
          extra_args: [],
          strict_isolation: true,
          binary_override: null,
          supports_model_listing: true,
        },
      ],
      active_harness_id: "codex",
    });
    apiMocks.retrHarnessListModels.mockResolvedValue([
      {
        id: "gpt-6.2-sol",
        display_name: "GPT-6.2-Sol",
        context_limit: 500_000,
        disabled: false,
        supports_reasoning: true,
        reasoning_levels: [{ value: "low" }, { value: "high" }],
        default_reasoning: "low",
      },
    ]);
    apiMocks.retrHarnessQuotas.mockResolvedValue([
      {
        harness_id: "codex",
        harness_name: "OpenAI Codex",
        plan: "Plus",
        windows: [
          { label: "5ч лимит", used_percent: 3, resets_at: Math.floor(Date.now() / 1000) + 7200 },
          { label: "7д лимит", used_percent: 12, resets_at: Math.floor(Date.now() / 1000) + 86400 },
        ],
      },
    ]);

    render(<App />);
    await waitFor(() => expect(screen.getByTestId("composer-context-trigger")).toBeInTheDocument());
    fireEvent.click(screen.getByTestId("composer-context-trigger"));

    await waitFor(() =>
      expect(screen.getByTestId("composer-context-quota-codex")).toBeInTheDocument(),
    );
    expect(screen.getByTestId("composer-context-value").textContent).toContain("500 тыс.");
    expect(screen.getByTestId("composer-context-quotas-section").textContent).toContain("Plus");
    expect(screen.getByTestId("composer-context-quota-codex").textContent).toContain("5 часов");
    expect(screen.getByTestId("composer-context-quota-codex").textContent).toContain("3%");
  });

  describe("CLI model list", () => {
    const pi = {
      id: "pi",
      name: "pi",
      kind: "pi",
      driver_kind: "pi_rpc",
      installed: true,
      binary_path: "C:/npm/pi.cmd",
      version: "1.8.0",
      default_model: "local/deep",
      reasoning: "auto",
      extra_args: [],
      strict_isolation: true,
      binary_override: null,
      supports_model_listing: true,
    };
    const later = () => act(() => new Promise<void>((done) => setTimeout(done, 200)));

    it("asks a CLI without models once, not in a loop", async () => {
      apiMocks.retrHarnessesDetect.mockResolvedValue({ harnesses: [pi], active_harness_id: "pi" });
      render(<App />);
      fireEvent.click(await screen.findByTestId("agent-model-picker-trigger"));
      await screen.findByTestId("mp-model-search");
      await later();
      expect(apiMocks.retrHarnessListModels).toHaveBeenCalledTimes(1);
    });

    it("asks a failing CLI of a subagent slot once and reports the error", async () => {
      apiMocks.retrHarnessesDetect.mockResolvedValue({ harnesses: [pi], active_harness_id: null });
      apiMocks.retrHarnessListModels.mockRejectedValue(new Error("pi не ответил"));
      render(<App />);
      await waitFor(() => expect(screen.getByTestId("batch-menu-btn")).toBeInTheDocument());
      openSettings();
      fireEvent.click(await screen.findByTestId("settings-tab-agent"));
      fireEvent.change(await screen.findByTestId("subagent_strong_slot-provider-select"), {
        target: { value: "harness:pi" },
      });
      expect(await screen.findByText(/pi не ответил/)).toBeInTheDocument();
      await later();
      expect(apiMocks.retrHarnessListModels).toHaveBeenCalledTimes(1);
    });

    it("shows the saved list while the CLI is still answering, then the new one", async () => {
      let answer: (models: { id: string; display_name: string }[]) => void = () => undefined;
      apiMocks.retrHarnessesDetect.mockResolvedValue({ harnesses: [pi], active_harness_id: "pi" });
      apiMocks.retrHarnessSavedModels.mockResolvedValue({
        pi: [{ id: "local/deep", display_name: "local/Deep" }],
      });
      apiMocks.retrHarnessListModels.mockReturnValue(new Promise((done) => (answer = done)));
      render(<App />);
      const trigger = await screen.findByTestId("agent-model-picker-trigger");
      await waitFor(() => expect(trigger.textContent).toContain("local/Deep"));
      expect(apiMocks.retrHarnessListModels).toHaveBeenCalledTimes(1);
      await act(async () => answer([{ id: "local/deep", display_name: "local/Deep 2" }]));
      expect(trigger.textContent).toContain("local/Deep 2");
    });
  });

  it("allows routing subagent fast/strong slots to external CLI harnesses or API endpoints in SettingsDrawer", async () => {
    apiMocks.retrHarnessesDetect.mockResolvedValue({
      harnesses: [
        {
          id: "codex",
          name: "OpenAI Codex",
          driver_kind: "codex",
          installed: true,
          binary_path: "C:/scoop/shims/codex.exe",
          version: "0.174.0",
          default_model: "gpt-6.2-sol",
          reasoning: "low",
          extra_args: [],
          strict_isolation: true,
          binary_override: null,
          supports_model_listing: true,
        },
      ],
      active_harness_id: null,
    });
    apiMocks.retrHarnessListModels.mockResolvedValue([
      {
        id: "gpt-6.2-sol",
        display_name: "GPT-6.2-Sol",
        context_limit: 500_000,
        disabled: false,
        supports_reasoning: true,
        reasoning_levels: [{ value: "low" }, { value: "high" }],
        default_reasoning: "low",
      },
    ]);

    render(<App />);
    await waitFor(() => expect(screen.getByTestId("batch-menu-btn")).toBeInTheDocument());
    openSettings();
    await waitFor(() => expect(screen.getByTestId("settings-tab-agent")).toBeInTheDocument());
    fireEvent.click(screen.getByTestId("settings-tab-agent"));

    await waitFor(() =>
      expect(screen.getByTestId("subagent_strong_slot-provider-select")).toBeInTheDocument(),
    );
    fireEvent.change(screen.getByTestId("subagent_strong_slot-provider-select"), {
      target: { value: "harness:codex" },
    });

    await waitFor(() => expect(apiMocks.settingsSet).toHaveBeenCalled());
    const lastPatch = apiMocks.settingsSet.mock.calls.at(-1)?.[0] as Record<string, unknown>;
    expect(lastPatch.subagent_strong_slot).toMatchObject({
      harness_id: "codex",
      endpoint_id: null,
      model: "gpt-6.2-sol",
    });
  });

  it("supports custom-named harness CRUD, unavailable uninstalled cards, and account login", async () => {
    const installedCodex = {
      id: "codex-work",
      name: "Codex Рабочий",
      kind: "codex" as const,
      driver_kind: "codex" as const,
      installed: true,
      binary_path: "C:/scoop/shims/codex.exe",
      version: "0.174.0",
      auth_status: "unauthenticated" as const,
      default_model: "",
      reasoning: "auto" as const,
      extra_args: [],
      strict_isolation: true,
      binary_override: null,
      supports_model_listing: true,
    };
    const missingClaude = {
      id: "claude-missing",
      name: "Claude Личный",
      kind: "claude_code" as const,
      driver_kind: "claude_code" as const,
      installed: false,
      binary_path: null,
      version: null,
      auth_status: "not_installed" as const,
      default_model: "",
      reasoning: "auto" as const,
      extra_args: [],
      strict_isolation: true,
      binary_override: null,
      supports_model_listing: true,
    };

    apiMocks.retrHarnessesDetect.mockResolvedValue({
      harnesses: [installedCodex, missingClaude],
      presets: [],
      active_harness_id: null,
    });
    apiMocks.retrHarnessUpsert.mockImplementation(async (profile) => ({
      harnesses: [
        installedCodex,
        missingClaude,
        {
          ...installedCodex,
          id: profile.id,
          name: profile.name,
          kind: profile.kind ?? "codex",
        },
      ],
      presets: [],
      active_harness_id: null,
    }));
    apiMocks.retrHarnessDelete.mockResolvedValue({
      harnesses: [installedCodex],
      presets: [],
      active_harness_id: null,
    });

    render(<App />);
    await waitFor(() => expect(useSettingsStore.getState().settings).not.toBeNull());
    openSettings();

    // Uninstalled harness remains visible as unavailable & activate button is disabled
    await waitFor(() => expect(screen.getByTestId("harness-card-claude-missing")).toBeInTheDocument());
    expect(screen.getByTestId("harness-card-claude-missing").className).toContain("unavailable");
    expect(screen.getByTestId("harness-activate-claude-missing")).toBeDisabled();

    // Add a new custom-named connection
    fireEvent.click(screen.getByTestId("new-connection-cli"));
    fireEvent.click(screen.getByTestId("add-harness-preset-codex"));
    await waitFor(() => expect(apiMocks.retrHarnessUpsert).toHaveBeenCalled());
    const added = apiMocks.retrHarnessUpsert.mock.calls[0]?.[0];
    expect(added).toMatchObject({ name: "OpenAI Codex #2", kind: "codex" });

    // The new connection asks to sign in right away, then it can be renamed
    await waitFor(() =>
      expect(screen.getByTestId(`harness-auth-log-${added.id}`)).toBeInTheDocument(),
    );
    fireEvent.click(screen.getByTestId(`harness-menu-${added.id}`));
    fireEvent.click(screen.getByTestId(`harness-menu-${added.id}-edit`));
    fireEvent.change(screen.getByTestId(`harness-name-input-${added.id}`), {
      target: { value: "Codex Запасной" },
    });
    fireEvent.submit(screen.getByTestId(`harness-form-${added.id}`));
    await waitFor(() =>
      expect(apiMocks.retrHarnessUpsert.mock.calls.at(-1)?.[0]).toMatchObject({
        id: added.id,
        name: "Codex Запасной",
      }),
    );

    // Choosing a connection without an account opens the login instead of selecting it
    fireEvent.click(screen.getByTestId("harness-activate-codex-work"));
    expect(apiMocks.retrHarnessSetActive).not.toHaveBeenCalled();
    fireEvent.click(screen.getByTestId("harness-login-btn-codex-work"));
    await waitFor(() => expect(apiMocks.retrHarnessAuthLogin).toHaveBeenCalledWith("codex-work", undefined));

    // Removal always requires a separate decision, even with the CLI missing.
    const askToDelete = () => {
      fireEvent.click(screen.getByTestId("harness-menu-claude-missing"));
      fireEvent.click(screen.getByTestId("harness-menu-claude-missing-delete"));
    };
    askToDelete();
    expect(apiMocks.retrHarnessDelete).not.toHaveBeenCalled();
    fireEvent.keyDown(window, { key: "Escape" });
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    expect(screen.getByTestId("harness-card-claude-missing")).toBeInTheDocument();
    expect(apiMocks.retrHarnessDelete).not.toHaveBeenCalled();
    askToDelete();
    fireEvent.click(screen.getByRole("button", { name: "Удалить" }));
    await waitFor(() => expect(apiMocks.retrHarnessDelete).toHaveBeenCalledWith("claude-missing", true));
  });

  it("first run offers found programs, connects one and leads to its login", async () => {
    apiMocks.retrProjectState.mockResolvedValue(null);
    apiMocks.retrListRecentProjects.mockResolvedValue([]);
    const presets = [
      { kind: "claude_code", installed: true, version: "2.1.0", binary_path: "C:/bin/claude.exe" },
      { kind: "codex", installed: false, version: null, binary_path: null },
    ];
    apiMocks.retrHarnessesDetect.mockResolvedValue({
      harnesses: [],
      presets,
      active_harness_id: null,
    });
    apiMocks.retrHarnessUpsert.mockImplementation(async (profile) => ({
      harnesses: [{ ...profile, installed: true, auth_status: "unauthenticated" }],
      presets,
      active_harness_id: null,
    }));

    render(<App />);
    expect(screen.getByTestId("home-open-folder")).toBeInTheDocument();
    fireEvent.click(await screen.findByTestId("first-connect-claude_code"));
    expect(screen.queryByTestId("first-connect-codex")).toBeNull();

    await waitFor(() =>
      expect(screen.getByTestId("settings-tab-connections")).toHaveAttribute("aria-current", "page"),
    );
    fireEvent.click(await screen.findByTestId("harness-login-btn-claude_code"));
    await waitFor(() =>
      expect(apiMocks.retrHarnessAuthLogin).toHaveBeenCalledWith("claude_code", undefined),
    );
    expect(apiMocks.retrHarnessSetActive).not.toHaveBeenCalled();
  });

  it("displays the subagent's actual model and hides the composer", async () => {
    apiMocks.retrHarnessesDetect.mockResolvedValue({
      harnesses: [
        {
          id: "codex-work",
          name: "Codex Рабочий",
          kind: "codex",
          driver_kind: "codex",
          installed: true,
          binary_path: "C:/scoop/shims/codex.exe",
          version: "0.174.0",
          auth_status: "authenticated",
          default_model: "gpt-6.2-sol",
          reasoning: "low",
          extra_args: [],
          strict_isolation: true,
          binary_override: null,
          supports_model_listing: true,
        },
      ],
      presets: [],
      active_harness_id: null,
    });
    apiMocks.retrListSessions.mockResolvedValue([
      {
        id: 1,
        title: "Основная сессия",
        kind: "main",
        parent_session_id: null,
        batch_job_id: null,
        batch_chunk_id: null,
        driver_kind: "builtin_api",
        profile_id: "ep1",
        model: "gemini-2.5-flash",
        status: "idle",
        tokens_in: 0,
        tokens_out: 0,
        context_used: 0,
        context_limit: 128000,
        created_at: 1000,
        updated_at: 1000,
      },
      {
        id: 42,
        title: "Вычитка сцены 1",
        kind: "subagent",
        parent_session_id: 1,
        batch_job_id: null,
        batch_chunk_id: null,
        driver_kind: "codex",
        profile_id: "codex-work",
        model: "gpt-6.2-sol",
        status: "running",
        tokens_in: 0,
        tokens_out: 0,
        context_used: 0,
        context_limit: 500000,
        created_at: 1001,
        updated_at: 1001,
      },
    ]);

    render(<App />);
    await waitFor(() => expect(screen.getByText(/Вычитка сцены 1/)).toBeInTheDocument());
    fireEvent.click(screen.getByText(/Вычитка сцены 1/));

    // Писать субагенту нельзя, поэтому вместо поля ввода его модель и пояснение.
    await waitFor(() => expect(screen.getByTestId("agent-child-model")).toBeInTheDocument());
    expect(screen.getByTestId("agent-child-model")).toHaveTextContent("gpt-6.2-sol");
    expect(screen.queryByTestId("agent-bottom-composer")).toBeNull();
  });

  it("renders ConfirmDialog from useUiStore.confirm() and resolves user choice", async () => {
    render(<App />);
    const pending = useUiStore.getState().confirm({
      title: "Доступно обновление",
      message: "Установить ReTR v1.0.0?",
      buttons: [
        { id: "install", label: "Установить", variant: "primary" },
        { id: "later", label: "Позже" },
      ],
    });
    await waitFor(() => expect(screen.getByText("Доступно обновление")).toBeInTheDocument());
    fireEvent.click(screen.getByRole("button", { name: "Установить" }));
    await expect(pending).resolves.toBe("install");
    await waitFor(() =>
      expect(screen.queryByText("Доступно обновление")).not.toBeInTheDocument(),
    );
  });

  it("lists every program with an install hint and marks pi as experimental", async () => {
    apiMocks.retrHarnessesDetect.mockResolvedValue({
      harnesses: [],
      presets: [{ kind: "pi", installed: true, version: "1.0.0", binary_path: "C:/bin/pi.exe" }],
      active_harness_id: null,
    });
    render(<App />);
    await waitFor(() => expect(useSettingsStore.getState().settings).not.toBeNull());
    openSettings();
    fireEvent.click(screen.getByTestId("new-connection-cli"));
    for (const kind of ["antigravity", "codex", "claude_code", "opencode", "pi"]) {
      expect(screen.getByTestId(`add-harness-preset-${kind}`)).toBeEnabled();
    }
    const programs = screen.getByTestId("cli-programs");
    expect(programs).toHaveTextContent("npm i -g @openai/codex");
    await waitFor(() =>
      expect(programs).toHaveTextContent("Экспериментально. Найдена на этом компьютере"),
    );
  });

  it("asks for the language of a new game, shows progress and offers a retry on failure", async () => {
    apiMocks.retrProjectState.mockResolvedValue(null);
    apiMocks.retrPrepareProject.mockResolvedValue({
      job_id: 9,
      game_root: "D:/vn/SunsetBay",
      target_lang: "ukrainian",
    });
    render(<App />);
    await screen.findByTestId("start-page");
    act(() =>
      useRetrStore.setState({
        preparePrompt: {
          game_root: "D:/vn/SunsetBay",
          name: "SunsetBay",
          has_game_dir: true,
          has_db: false,
          languages: [],
          recommended_lang: "russian",
        },
      }),
    );
    fireEvent.click(screen.getByTestId("prepare-target"));
    const search = screen.getByTestId("lang-search");
    fireEvent.change(search, { target: { value: "украин" } });
    fireEvent.keyDown(search, { key: "Enter" });
    expect(screen.getByTestId("prepare-prompt")).toHaveTextContent("game/tl/ukrainian");
    fireEvent.submit(screen.getByTestId("prepare-prompt"));
    await waitFor(() =>
      expect(apiMocks.retrPrepareProject).toHaveBeenCalledWith(
        "D:/vn/SunsetBay",
        "ukrainian",
        false,
      ),
    );
    act(() =>
      useRetrStore
        .getState()
        .handleJobProgress({ job_id: 9, done: 1, total: 4, message: "a.rpyc" } as never),
    );
    expect(screen.getByTestId("preparing-card")).toHaveTextContent("25%");
    act(() =>
      useRetrStore
        .getState()
        .handleJobFinished({ job_id: 9, cancelled: false, report: { error: "bad.rpyc" } } as never),
    );
    expect(screen.getByRole("alert")).toHaveTextContent("Не удалось подготовить SunsetBay");
    fireEvent.click(screen.getByRole("button", { name: "Повторить" }));
    await waitFor(() => expect(apiMocks.retrPrepareProject).toHaveBeenCalledTimes(2));
  });

  it("shows only active harness quota in composer context popover and all accounts in Connections", async () => {
    apiMocks.retrHarnessesDetect.mockResolvedValue({
      harnesses: [
        {
          id: "codex",
          name: "OpenAI Codex",
          kind: "codex",
          driver_kind: "codex",
          installed: true,
          binary_path: "C:/scoop/shims/codex.exe",
          version: "0.174.0",
          default_model: "gpt-6.2-sol",
          reasoning: "low",
          extra_args: [],
          strict_isolation: true,
          binary_override: null,
          supports_model_listing: true,
        },
        {
          id: "claude_code",
          name: "Claude Code",
          kind: "claude_code",
          driver_kind: "claude_code",
          installed: true,
          binary_path: "C:/Users/dev/.local/bin/claude.exe",
          version: "2.1.0",
          default_model: "sonnet",
          reasoning: "auto",
          extra_args: [],
          strict_isolation: true,
          binary_override: null,
          supports_model_listing: true,
        },
      ],
      presets: [],
      active_harness_id: "codex",
    });
    apiMocks.retrHarnessQuotas.mockResolvedValue([
      {
        harness_id: "codex",
        harness_name: "OpenAI Codex",
        plan: "Plus",
        windows: [{ label: "5ч лимит", used_percent: 15, resets_at: null }],
      },
      {
        harness_id: "claude_code",
        harness_name: "Claude Code",
        plan: "Max",
        windows: [{ label: "5ч лимит", used_percent: 42, resets_at: null }],
      },
    ]);

    render(<App />);
    await waitFor(() => expect(screen.getByTestId("composer-context-trigger")).toBeInTheDocument());
    fireEvent.click(screen.getByTestId("composer-context-trigger"));

    // Composer popover shows ONLY the active harness (codex), NOT claude_code
    await waitFor(() =>
      expect(screen.getByTestId("composer-context-quota-codex")).toBeInTheDocument(),
    );
    expect(screen.queryByTestId("composer-context-quota-claude_code")).toBeNull();

    // «Все» ведёт в «Подключения», где лимиты стоят у каждой программы
    fireEvent.click(screen.getByTestId("composer-context-quotas-all-btn"));
    await waitFor(() => expect(screen.getByTestId("connection-quota-codex")).toBeInTheDocument());
    expect(screen.getByTestId("connection-quota-claude_code")).toHaveTextContent("42%");
  });

  it("shows non-intrusive update badge in TitleBar, changelog + skip + toggle in Settings", async () => {
    render(<App />);
    await waitFor(() => expect(useSettingsStore.getState().settings).not.toBeNull());

    // Simulate quiet background update found on start (modal stays closed, badge appears)
    setPendingUpdateForTest(
      {
        version: "1.0.0",
        currentVersion: "0.99.0",
        body: "- Новый MCP-инструмент cancel_subagent\n- Живые лимиты Codex",
        date: "2026-12-10T10:00:00Z",
        downloadAndInstall: vi.fn(async (onEvent) => {
          onEvent?.({ event: "Started", data: { contentLength: 1000 } });
          onEvent?.({ event: "Progress", data: { chunkLength: 500 } });
          onEvent?.({ event: "Finished" });
        }),
      });

    const badge = await screen.findByTestId("titlebar-update-badge");
    expect(badge.textContent).toContain("1.0.0");
    expect(screen.queryByTestId("update-card")).toBeNull();

    // Click badge -> opens the About section with the changelog and the channel
    fireEvent.click(badge);
    await waitFor(() => expect(screen.getByTestId("update-card")).toBeInTheDocument());
    expect(screen.getByTestId("update-changelog").textContent).toContain("cancel_subagent");
    expect(screen.getByTestId("update-channel-badge").textContent).toContain("Release");

    // Click "Пропустить эту версию" -> saves skipped_update_version and hides badge & modal
    fireEvent.click(screen.getByTestId("update-skip-btn"));
    await waitFor(() =>
      expect(apiMocks.settingsSet).toHaveBeenCalledWith({ skipped_update_version: "1.0.0" }),
    );
    await waitFor(() => expect(screen.queryByTestId("update-card")).toBeNull());
    expect(screen.queryByTestId("titlebar-update-badge")).toBeNull();

    // Updates are grouped with the installed version.
    openSettings();
    fireEvent.click(screen.getByTestId("settings-tab-about"));
    const toggle = await screen.findByTestId("settings-check-updates-toggle");
    expect(toggle).toHaveAttribute("aria-checked", "false");
    fireEvent.click(toggle);
    await waitFor(() =>
      expect(apiMocks.settingsSet).toHaveBeenCalledWith({ check_updates_on_start: true }),
    );
    const channelSelect = (await screen.findByTestId(
      "settings-update-channel-select",
    )) as HTMLSelectElement;
    fireEvent.change(channelSelect, { target: { value: "nightly" } });
    await waitFor(() =>
      expect(apiMocks.settingsSet).toHaveBeenCalledWith({ update_channel: "nightly" }),
    );
  });

  it("handles discrete reasoning slider: keyboard, modelIdOverride, no-reasoning model, single option, and no index bleed", async () => {
    let activeHarness = {
      id: "antigravity",
      name: "Antigravity",
      kind: "antigravity" as const,
      driver_kind: "acp" as const,
      installed: true,
      binary_path: "C:/bin/agy.exe",
      version: "2.0.0",
      default_model: "gemini-3-low",
      reasoning: "low" as const,
      extra_args: [],
      strict_isolation: true,
      binary_override: null,
      supports_model_listing: true,
    };
    apiMocks.retrHarnessesDetect.mockImplementation(async () => ({
      harnesses: [activeHarness],
      presets: [],
      active_harness_id: "antigravity",
    }));
    apiMocks.retrHarnessUpsert.mockImplementation(async (profile) => {
      activeHarness = {
        ...activeHarness,
        default_model: profile.default_model,
        reasoning: profile.reasoning,
      };
      return { harnesses: [activeHarness], presets: [], active_harness_id: "antigravity" };
    });
    apiMocks.retrHarnessListModels.mockResolvedValue([
      {
        id: "gemini-3-pro",
        display_name: "Gemini 3 Pro",
        context_limit: 1_000_000,
        supports_reasoning: true,
        default_reasoning: "low",
        reasoning_levels: [
          { value: "low", model_id_override: "gemini-3-low", description: "Быстрый вариант" },
          { value: "high", model_id_override: "gemini-3-high", description: "Глубокий вариант" },
        ],
      },
      {
        id: "fast-no-think",
        display_name: "Fast Plain",
        context_limit: 128_000,
        supports_reasoning: false,
      },
      {
        id: "single-think",
        display_name: "Single Think",
        context_limit: 200_000,
        supports_reasoning: true,
        default_reasoning: "high",
        reasoning_levels: [{ value: "high", model_id_override: "single-high" }],
      },
    ]);

    render(<App />);
    await waitFor(() =>
      expect(screen.getByTestId("agent-model-picker-trigger")).toBeInTheDocument(),
    );
    fireEvent.click(screen.getByTestId("agent-model-picker-trigger"));
    await waitFor(() => expect(screen.getByTestId("mp-model-gemini-3-pro")).toBeInTheDocument());

    // 1. Model with skipped levels (low, high) and modelIdOverride: keyboard End moves to high & commits override ID
    const slider = screen.getByTestId("mp-reasoning-slider");
    expect(slider).toHaveAttribute("aria-valuemin", "0");
    expect(slider).toHaveAttribute("aria-valuemax", "1");
    expect(slider).toHaveAttribute("aria-valuetext", "Мало (по умолчанию)");
    fireEvent.keyDown(slider, { key: "End" });
    await waitFor(() =>
      expect(apiMocks.retrHarnessUpsert).toHaveBeenCalledWith(
        expect.objectContaining({
          id: "antigravity",
          default_model: "gemini-3-high",
          reasoning: "high",
        }),
      ),
    );
    expect(screen.getByTestId("mp-reasoning-value").textContent).toContain("Много");

    // 2. Switching to model without reasoning hides the reasoning row completely
    fireEvent.click(screen.getByTestId("mp-model-fast-no-think"));
    await waitFor(() => expect(screen.queryByTestId("mp-reasoning-bar")).toBeNull());

    // 3. Switching to model with single reasoning option keeps the row label without a slider
    fireEvent.click(screen.getByTestId("mp-model-single-think"));
    await waitFor(() => expect(screen.getByTestId("mp-reasoning-bar")).toBeInTheDocument());
    expect(screen.queryByTestId("mp-reasoning-slider")).toBeNull();
    expect(screen.getByTestId("mp-reasoning-value").textContent).toContain("Много");
  });

  it("preserves slash input on Escape, executes /bi -> Bible, and persists drafts per session", async () => {
    apiMocks.retrListSessions.mockResolvedValue([
      {
        id: 1,
        title: "Чат 1",
        kind: "main",
        parent_session_id: null,
        batch_job_id: null,
        batch_chunk_id: null,
        driver_kind: "builtin_api",
        profile_id: null,
        model: "gpt-4o-mini",
        status: "idle",
        tokens_in: 0,
        tokens_out: 0,
        context_used: 0,
        context_limit: null,
        created_at: 1000,
        updated_at: 1000,
      },
      {
        id: 2,
        title: "Чат 2",
        kind: "main",
        parent_session_id: null,
        batch_job_id: null,
        batch_chunk_id: null,
        driver_kind: "builtin_api",
        profile_id: null,
        model: "gpt-4o-mini",
        status: "idle",
        tokens_in: 0,
        tokens_out: 0,
        context_used: 0,
        context_limit: null,
        created_at: 1001,
        updated_at: 1001,
      },
    ]);

    render(<App />);
    await waitFor(() => expect(screen.getByTestId("agent-composer-input")).toBeInTheDocument());

    // Unknown context limit shows em-dash "—" instead of a fake percentage
    expect(screen.getByTestId("composer-context-pct").textContent).toBe("—");

    // Persist draft across session switch
    const composer = screen.getByTestId("agent-composer-input") as HTMLTextAreaElement;
    fireEvent.change(composer, { target: { value: "Черновик для чата 1" } });
    expect(composer.value).toBe("Черновик для чата 1");

    fireEvent.click(screen.getByTestId("sidebar-session-2"));
    await waitFor(() => expect(composer.value).toBe(""));
    fireEvent.click(screen.getByTestId("sidebar-session-1"));
    await waitFor(() => expect(composer.value).toBe("Черновик для чата 1"));

    // Slash menu: /bi -> Escape keeps "/bi", typing again reopens, Enter opens the full-size Bible
    fireEvent.change(composer, { target: { value: "/bi" } });
    expect(screen.getByTestId("slash-command-menu")).toBeInTheDocument();
    expect(screen.getByTestId("slash-opt-bible")).toBeInTheDocument();

    fireEvent.keyDown(composer, { key: "Escape" });
    expect(screen.queryByTestId("slash-command-menu")).toBeNull();
    expect(composer.value).toBe("/bi");

    fireEvent.change(composer, { target: { value: "/bib" } });
    expect(screen.getByTestId("slash-command-menu")).toBeInTheDocument();
    fireEvent.keyDown(composer, { key: "Enter" });
    await waitFor(() => expect(screen.getByTestId("bible-editor")).toBeInTheDocument());
  });

  it("opens full-size Bible on selected speaker, preserves draft across tabs, guards unsaved close, and reflects update in Inspector", async () => {
    const miraCard = {
      tag: "mira",
      original_name: "Mira",
      translated_name: "Мира",
      gender: "f",
      speech_style: "Говорит коротко.",
      addressing: { ren: "на «ты»" },
      notes: null,
    };
    apiMocks.retrGetBible.mockResolvedValue({
      style_rules_md: "Использовать «ёлочки».",
      write_policy: "checkpoint",
      characters: [miraCard],
      glossary: [],
    });
    apiMocks.retrQueryEntries.mockResolvedValue([
      {
        id: 101,
        file_id: 1,
        order_index: 0,
        block_kind: "dialogue",
        tl_id: "mira_01",
        speaker_tag: "mira",
        scene_label: "station",
        original_text: "You came back.",
        current_text: "Ты вернулся.",
        review_status: "draft",
        qa_status: "ok",
        qa_issues: [],
        bookmarked: false,
        rev: 1,
        pending_staged: [],
        context: { source_file: "script.rpy", line: 43, stage_directions: [] },
      },
    ]);

    render(<App />);
    await waitFor(() => expect(screen.getByTestId("mode-tab-workbench")).toBeInTheDocument());
    fireEvent.click(screen.getByTestId("mode-tab-workbench"));
    await waitFor(() => expect(screen.getByTestId("workbench-view")).toBeInTheDocument());

    // Wait for entries to load on Workbench switch, select Mira's entry & open Bible from TitleBar
    await waitFor(() => expect(useRetrStore.getState().entries.length).toBeGreaterThan(0));
    await useRetrStore.getState().selectEntry(101);
    fireEvent.click(screen.getByTestId("tool-bible"));
    fireEvent.click(await screen.findByRole("button", { name: "Изменить" }));
    await waitFor(() => expect(screen.getByTestId("bible-editor")).toBeInTheDocument());
    const styleField = screen.getByTestId("bible-char-style") as HTMLTextAreaElement;
    expect(styleField.value).toBe("Говорит коротко.");

    // Edit speech style, switch to Glossary tab and back -> draft is preserved
    fireEvent.change(styleField, { target: { value: "Говорит коротко и с иронией." } });
    fireEvent.click(screen.getByTestId("bible-tab-glossary"));
    expect(screen.queryByTestId("bible-char-style")).toBeNull();
    fireEvent.click(screen.getByTestId("bible-tab-characters"));
    expect((screen.getByTestId("bible-char-style") as HTMLTextAreaElement).value).toBe(
      "Говорит коротко и с иронией.",
    );

    // Attempt to close while dirty -> triggers confirmation dialog instead of losing edits
    fireEvent.click(screen.getByTestId("bible-close-btn"));
    await waitFor(() =>
      expect(screen.getByText("Сохранить изменения в Библии?")).toBeInTheDocument(),
    );
    fireEvent.click(screen.getByRole("button", { name: "Остаться" }));
    expect(screen.getByTestId("bible-editor")).toBeInTheDocument();

    // Save changes -> commits character atomically via retrSaveBibleBatch and updates Workbench Inspector
    fireEvent.click(screen.getByTestId("bible-save-btn"));
    await waitFor(() =>
      expect(apiMocks.retrSaveBibleBatch).toHaveBeenCalledWith(
        expect.objectContaining({
          characters: [
            expect.objectContaining({
              previous_tag: "mira",
              card: expect.objectContaining({
                tag: "mira",
                speech_style: "Говорит коротко и с иронией.",
              }),
            }),
          ],
        }),
      ),
    );
    fireEvent.click(screen.getByTestId("bible-close-btn"));
    await waitFor(() => expect(screen.queryByTestId("bible-editor")).toBeNull());

    expect(screen.getByTestId("panel-bible")).toHaveTextContent("Говорит коротко и с иронией.");
  });

  it("scopes Workbench bulk actions to visible search results (R5) and resets filters on Agent Review", async () => {
    const stagedRow = {
      id: 201,
      file_id: 1,
      order_index: 2,
      block_kind: "dialogue" as const,
      tl_id: "line_201",
      speaker_tag: "ren",
      scene_label: "station",
      original_text: "I let it go.",
      current_text: "Я его отпустил.",
      review_status: "draft" as const,
      qa_status: "ok" as const,
      qa_issues: [],
      bookmarked: false,
      rev: 1,
      pending_staged: [
        {
          id: 901,
          entry_id: 201,
          proposed_text: "Я его пропустил.",
          reason: "Точнее по контексту",
          base_rev: 1,
          is_stale: false,
          qa_status: "ok" as const,
          qa_issues: [],
          driver_kind: "builtin_api",
          model: "gpt-4o-mini",
          created_at: 1000,
        },
      ],
      context: null,
    };
    apiMocks.retrQueryEntries.mockResolvedValue([stagedRow]);
    apiMocks.retrSearchEntries.mockResolvedValue([stagedRow]);

    render(<App />);
    // Live staged summary card in Agent shows review button & total project count (no reject-all X)
    await waitFor(() => expect(screen.getByTestId("agent-review-staged-btn")).toBeInTheDocument());
    expect(screen.getByTestId("staged-total-count").textContent).toContain("2 реплики ждут решения");

    // Pre-set a file & search query, then click "Проверить" -> resets file, scene, search and switches to Workbench staged
    useRetrStore.setState({ selectedFileId: 1, selectedSceneLabel: "intro", searchQuery: "old" });
    fireEvent.click(screen.getByTestId("agent-review-staged-btn"));
    await waitFor(() => expect(screen.getByTestId("workbench-view")).toBeInTheDocument());
    expect(useRetrStore.getState()).toMatchObject({
      selectedFileId: null,
      selectedSceneLabel: undefined,
      searchQuery: "",
      filterPreset: "staged",
    });

    // Search narrows bulk actions strictly to visible staged_ids via retrAcceptScope (NEVER retrAcceptSingle)
    await useRetrStore.getState().setSearchQuery("let it go");
    await waitFor(() => expect(screen.getByTestId("wb-accept-all-btn")).toBeInTheDocument());
    expect(screen.getByTestId("editor-scope")).toHaveTextContent("Поиск по проекту");
    // Замечаний нет, поэтому второй кнопки «Только без замечаний» тоже нет
    expect(screen.queryByTestId("wb-accept-clean-btn")).toBeNull();
    fireEvent.click(screen.getByTestId("wb-accept-all-btn"));
    await waitFor(() =>
      expect(apiMocks.retrAcceptScope).toHaveBeenCalledWith(
        { kind: "staged_ids", staged_ids: [901] },
        false,
        false,
      ),
    );
    expect(apiMocks.retrAcceptSingle).not.toHaveBeenCalled();
  });

  it("Review #1: bulk accept/reject protects manual edits, competing candidates, QA warnings, and prevents double-apply across all views", async () => {
    const mixedRows = [
      {
        id: 301,
        file_id: 1,
        order_index: 0,
        block_kind: "dialogue" as const,
        tl_id: "l_stale",
        speaker_tag: "mira",
        scene_label: "s1",
        original_text: "Manual line",
        current_text: "Ручная правка",
        review_status: "draft" as const,
        qa_status: "ok" as const,
        qa_issues: [],
        bookmarked: false,
        rev: 2,
        updated_at: 1000,
        pending_staged: [
          {
            id: 701,
            entry_id: 301,
            run_id: 1,
            base_rev: 1,
            is_stale: true,
            proposed_text: "Старое предложение",
            reason: null,
            qa_status: "ok" as const,
            qa_issues: [],
            state: "pending",
            created_at: 1000,
          },
        ],
        context: null,
      },
      {
        id: 302,
        file_id: 1,
        order_index: 1,
        block_kind: "dialogue" as const,
        tl_id: "l_comp",
        speaker_tag: "ren",
        scene_label: "s1",
        original_text: "Competing line",
        current_text: "",
        review_status: "untranslated" as const,
        qa_status: "ok" as const,
        qa_issues: [],
        bookmarked: false,
        rev: 1,
        updated_at: 1000,
        pending_staged: [
          {
            id: 702,
            entry_id: 302,
            run_id: 1,
            base_rev: 1,
            is_stale: false,
            proposed_text: "Вариант 1",
            reason: null,
            qa_status: "ok" as const,
            qa_issues: [],
            state: "pending",
            created_at: 1000,
          },
          {
            id: 703,
            entry_id: 302,
            run_id: 2,
            base_rev: 1,
            is_stale: false,
            proposed_text: "Вариант 2",
            reason: null,
            qa_status: "ok" as const,
            qa_issues: [],
            state: "pending",
            created_at: 1001,
          },
        ],
        context: null,
      },
      {
        id: 303,
        file_id: 1,
        order_index: 2,
        block_kind: "string" as const,
        tl_id: null,
        speaker_tag: null,
        scene_label: null,
        original_text: "Save",
        current_text: "",
        review_status: "untranslated" as const,
        qa_status: "ok" as const,
        qa_issues: [],
        bookmarked: false,
        rev: 1,
        updated_at: 1000,
        pending_staged: [
          {
            id: 704,
            entry_id: 303,
            run_id: 1,
            base_rev: 1,
            is_stale: false,
            proposed_text: "Очень длинная кнопка сохранения",
            reason: null,
            qa_status: "warning" as const,
            qa_issues: [{ code: "QA_LENGTH_OVERFLOW", severity: "warning" as const, message: "Длинно" }],
            state: "pending",
            created_at: 1000,
          },
        ],
        context: null,
      },
      {
        id: 304,
        file_id: 1,
        order_index: 3,
        block_kind: "dialogue" as const,
        tl_id: "l_clean",
        speaker_tag: "mira",
        scene_label: "s1",
        original_text: "Clean line",
        current_text: "",
        review_status: "untranslated" as const,
        qa_status: "ok" as const,
        qa_issues: [],
        bookmarked: false,
        rev: 1,
        updated_at: 1000,
        pending_staged: [
          {
            id: 705,
            entry_id: 304,
            run_id: 1,
            base_rev: 1,
            is_stale: false,
            proposed_text: "Чистый перевод",
            reason: null,
            qa_status: "ok" as const,
            qa_issues: [],
            state: "pending",
            created_at: 1000,
          },
        ],
        context: null,
      },
    ];
    apiMocks.retrProjectState.mockResolvedValue({
      ...sampleProject,
      overview: { ...sampleProject.overview, pending_staged_count: 5, conflict_staged_count: 1 },
    });
    apiMocks.retrQueryEntries.mockImplementation(async (filter) =>
      filter?.only_conflicts ? [mixedRows[0]] : mixedRows,
    );
    apiMocks.retrSearchEntries.mockResolvedValue(mixedRows);

    render(<App />);
    await waitFor(() => expect(screen.getByTestId("mode-tab-workbench")).toBeInTheDocument());
    fireEvent.click(screen.getByTestId("mode-tab-workbench"));
    await waitFor(() => expect(screen.getByTestId("wb-accept-clean-btn")).toBeInTheDocument());

    // 1. Normal view: Clean = 1 (QA OK only, excludes warning/stale/competing), All = 2 (excludes stale & competing)
    expect(screen.getByTestId("wb-accept-clean-btn")).toHaveTextContent("Только без замечаний, 1");
    expect(screen.getByTestId("wb-accept-all-btn")).toHaveTextContent("Принять все, 2");

    // 2. Conflicts filter: nothing can be accepted in bulk (0 eligible!)
    fireEvent.click(screen.getByTestId("wb-filter-more"));
    fireEvent.click(screen.getByTestId("wb-filter-more-conflicts"));
    await waitFor(() => expect(screen.getByTestId("wb-accept-all-btn")).toHaveTextContent("Принять все, 0"));
    expect(screen.getByTestId("wb-accept-all-btn")).toBeDisabled();

    // 3. Search view: same counts, and double-click fires ONLY ONE retrAcceptScope (never retrAcceptSingle)
    let resolveAccept!: (v: unknown) => void;
    apiMocks.retrAcceptScope.mockImplementationOnce(
      () => new Promise((resolve) => { resolveAccept = resolve; }),
    );
    await useRetrStore.getState().setSearchQuery("line");
    await waitFor(() => expect(screen.getByTestId("wb-accept-all-btn")).toHaveTextContent("Принять все, 2"));
    expect(screen.getByTestId("wb-accept-clean-btn")).toHaveTextContent("Только без замечаний, 1");

    const acceptAllBtn = screen.getByTestId("wb-accept-all-btn");
    fireEvent.click(acceptAllBtn);
    fireEvent.click(acceptAllBtn);
    await waitFor(() => expect(apiMocks.retrAcceptScope).toHaveBeenCalledTimes(1));
    expect(apiMocks.retrAcceptScope).toHaveBeenCalledWith(
      { kind: "staged_ids", staged_ids: [701, 702, 703, 704, 705] },
      false,
        false,
    );
    expect(apiMocks.retrAcceptSingle).not.toHaveBeenCalled();

    resolveAccept({
      report: { accepted_count: 2, skipped_conflicts: 1, skipped_competing: 1, skipped_qa: 0 },
      overview: sampleProject.overview,
      files: sampleProject.files,
      checkpoints: [],
    });
    await waitFor(() => expect(useRetrStore.getState().bulkActionBusy).toBe(false));

    // 4. Reject sends ONLY the exact confirmed staged_ids snapshot
    fireEvent.click(screen.getByTestId("wb-bulk-menu"));
    fireEvent.click(screen.getByTestId("wb-bulk-menu-reject"));
    await waitFor(() => expect(screen.getByText("Отклонить предложения?")).toBeInTheDocument());
    fireEvent.click(
      within(screen.getByRole("dialog")).getByRole("button", { name: "Отклонить" }),
    );
    await waitFor(() =>
      expect(apiMocks.retrRejectScope).toHaveBeenCalledWith({
        kind: "staged_ids",
        staged_ids: [701, 702, 703, 704, 705],
      }),
    );
  });

  it("Review #2: Workbench keeps scope & rows atomic on slow load, out-of-order responses, errors, unnamed scenes, and removes right-panel duplicate", async () => {
    const twoFilesProject: RetrProjectState = {
      ...sampleProject,
      files: [
        { ...sampleProject.files[0], id: 1, rel_tl_path: "fileA.rpy", pending_staged_count: 1 },
        { ...sampleProject.files[0], id: 2, rel_tl_path: "fileB.rpy", pending_staged_count: 1 },
      ],
    };
    const rowA = {
      id: 401,
      file_id: 1,
      order_index: 0,
      block_kind: "dialogue" as const,
      tl_id: "a1",
      speaker_tag: "mira",
      scene_label: "intro",
      original_text: "From A",
      current_text: "",
      review_status: "untranslated" as const,
      qa_status: "ok" as const,
      qa_issues: [],
      bookmarked: false,
      rev: 1,
      updated_at: 1000,
      pending_staged: [
        {
          id: 801,
          entry_id: 401,
          run_id: 1,
          base_rev: 1,
          is_stale: false,
          proposed_text: "Из A",
          reason: null,
          qa_status: "ok" as const,
          qa_issues: [],
          state: "pending",
          created_at: 1000,
        },
      ],
      context: null,
    };
    const rowB = {
      ...rowA,
      id: 402,
      file_id: 2,
      tl_id: "b1",
      original_text: "From B",
      pending_staged: [{ ...rowA.pending_staged[0], id: 802, entry_id: 402, proposed_text: "Из B" }],
    };

    apiMocks.retrProjectState.mockResolvedValue(twoFilesProject);
    apiMocks.retrListScenes.mockResolvedValue([
      { file_id: 1, rel_tl_path: "fileA.rpy", scene_label: "intro", total_entries: 1, untranslated_count: 1, pending_staged_count: 1, qa_issue_count: 0, progress: { staged: 1, untranslated: 0, draft: 0, approved: 0 } },
      { file_id: 1, rel_tl_path: "fileA.rpy", scene_label: null, total_entries: 1, untranslated_count: 1, pending_staged_count: 0, qa_issue_count: 0, progress: { staged: 0, untranslated: 1, draft: 0, approved: 0 } },
    ]);

    let resolveSlowA!: (rows: unknown[]) => void;
    let resolveB!: (rows: unknown[]) => void;
    let slowAUsed = false;
    apiMocks.retrQueryEntries.mockImplementation(async (filter) => {
      if (filter?.file_id === 1 && !slowAUsed && !filter.scene_label_is_null) {
        slowAUsed = true;
        return new Promise((resolve) => { resolveSlowA = resolve; });
      }
      if (filter?.file_id === 2) {
        return new Promise((resolve) => { resolveB = resolve; });
      }
      if (filter?.scene_label_is_null) {
        return [{ ...rowA, id: 403, scene_label: null, original_text: "Unnamed string", pending_staged: [] }];
      }
      return [rowA];
    });

    render(<App />);
    await waitFor(() => expect(screen.getByTestId("mode-tab-workbench")).toBeInTheDocument());
    fireEvent.click(screen.getByTestId("mode-tab-workbench"));
    await waitFor(() => expect(screen.getByTestId("workbench-view")).toBeInTheDocument());

    // Select File A (slow), then immediately switch to File B (faster)
    fireEvent.click(screen.getByTestId("wb-file-1"));
    await waitFor(() => expect(screen.getByTestId("wb-loading-state")).toBeInTheDocument());
    expect(screen.queryByTestId("wb-bulk-bar")).toBeNull();

    fireEvent.click(screen.getByTestId("wb-file-2"));
    await waitFor(() => expect(resolveB).toBeDefined());
    resolveB([rowB]);
    await waitFor(() => expect(screen.getByTestId("wb-bulk-scope")).toHaveTextContent("1 ждёт решения"));

    // Late out-of-order response for File A resolves AFTER File B -> MUST be ignored!
    resolveSlowA?.([rowA]);
    await new Promise((r) => setTimeout(r, 20));
    expect(useRetrStore.getState().entries.map((e) => e.id)).toEqual([402]);
    expect(screen.getByTestId("editor-scope")).toHaveTextContent("fileB.rpy");
    expect(screen.getByTestId("wb-bulk-scope")).toHaveTextContent("1 ждёт решения");

    // Switching back to File A with an error clears File B's stale rows and disables bulk actions
    apiMocks.retrQueryEntries.mockRejectedValueOnce(new Error("DB busy"));
    fireEvent.click(screen.getByTestId("wb-file-1"));
    await waitFor(() => expect(screen.getByTestId("wb-error-state")).toBeInTheDocument());
    expect(useRetrStore.getState().entries).toEqual([]);
    expect(screen.queryByTestId("wb-bulk-bar")).toBeNull();

    // Unnamed scene passes scene_label_is_null: true
    fireEvent.click(screen.getByTestId("wb-scene-1-__global__"));
    await waitFor(() =>
      expect(apiMocks.retrQueryEntries).toHaveBeenCalledWith(
        expect.objectContaining({
          file_id: 1,
          scene_label: null,
          scene_label_is_null: true,
        }),
      ),
    );
  });

  it("Review #3: Bible blocks key collisions before write, saves swaps/renames atomically, allows clean retry after failure, and preserves edits/selection during in-flight swap", async () => {
    let liveChars = [
      {
        tag: "mira",
        original_name: "Mira",
        translated_name: "Мира",
        gender: "f",
        speech_style: "Коротко",
        addressing: {},
        notes: null,
      },
      {
        tag: "ren",
        original_name: "Ren",
        translated_name: "Рен",
        gender: "m",
        speech_style: "Спокойно",
        addressing: {},
        notes: null,
      },
    ];
    let liveGlossary = [
      {
        id: 1,
        source_term: "Station",
        target_term: "Станция",
        case_sensitive: false,
        forbidden: [],
        notes: null,
      },
      {
        id: 2,
        source_term: "Ticket",
        target_term: "Билет",
        case_sensitive: false,
        forbidden: [],
        notes: null,
      },
    ];

    const applyBatch = (batch: {
      characters: Array<{ previous_tag: string | null; card: (typeof liveChars)[number] }>;
      glossary: Array<{
        previous_source_term: string | null;
        term: Omit<(typeof liveGlossary)[number], "id">;
      }>;
      style_rules_md: string | null;
    }) => {
      const nextTags = new Set(batch.characters.map((x) => x.card.tag));
      const freedTags = new Set(
        batch.characters
          .map((x) => x.previous_tag)
          .filter((t): t is string => t !== null && t.length > 0 && !nextTags.has(t)),
      );
      const charMap = new Map(
        liveChars.filter((c) => !freedTags.has(c.tag)).map((c) => [c.tag, c]),
      );
      for (const item of batch.characters) charMap.set(item.card.tag, item.card);
      liveChars = Array.from(charMap.values());

      const nextSources = new Set(batch.glossary.map((x) => x.term.source_term));
      const freedSources = new Set(
        batch.glossary
          .map((x) => x.previous_source_term)
          .filter((s): s is string => s !== null && s.length > 0 && !nextSources.has(s)),
      );
      const glossMap = new Map(
        liveGlossary.filter((g) => !freedSources.has(g.source_term)).map((g) => [g.source_term, g]),
      );
      let idSeq = 50;
      for (const item of batch.glossary) {
        const prev = glossMap.get(item.term.source_term);
        glossMap.set(item.term.source_term, { id: prev?.id ?? idSeq++, ...item.term });
      }
      liveGlossary = Array.from(glossMap.values());
      return {
        checkpoint_id: 10,
        bible: {
          style_rules_md: batch.style_rules_md ?? "",
          write_policy: "checkpoint" as const,
          characters: liveChars,
          glossary: liveGlossary,
        },
        overview: sampleProject.overview,
        checkpoints: [],
      };
    };

    apiMocks.retrGetBible.mockImplementation(async () => ({
      style_rules_md: "",
      write_policy: "checkpoint",
      characters: liveChars,
      glossary: liveGlossary,
    }));
    apiMocks.retrSaveBibleBatch.mockImplementation(async (batch) => applyBatch(batch));

    render(<App />);
    await waitFor(() => expect(screen.getByTestId("bible-expand-btn")).toBeInTheDocument());
    fireEvent.click(screen.getByTestId("bible-expand-btn"));
    await waitFor(() => expect(screen.getByTestId("bible-editor")).toBeInTheDocument());

    // 1. Occupied key collision: rename mira -> ren while ren still uses ren -> blocked BEFORE any IPC write
    fireEvent.change(screen.getByTestId("bible-char-tag"), { target: { value: "ren" } });
    fireEvent.click(screen.getByTestId("bible-save-btn"));
    await waitFor(() => expect(screen.getByTestId("bible-field-error")).toBeInTheDocument());
    expect(screen.getByTestId("bible-char-tag")).toHaveAttribute("aria-invalid", "true");
    expect((screen.getByTestId("bible-char-tag") as HTMLInputElement).value).toBe("ren");
    expect(apiMocks.retrSaveBibleBatch).not.toHaveBeenCalled();

    // 2. Atomic key swap (mira -> ren AND ren -> mira) sent in ONE retrSaveBibleBatch call
    fireEvent.click(screen.getByRole("option", { name: /Рен/ }));
    fireEvent.change(screen.getByTestId("bible-char-tag"), { target: { value: "mira" } });
    fireEvent.click(screen.getByTestId("bible-save-btn"));
    await waitFor(() => expect(apiMocks.retrSaveBibleBatch).toHaveBeenCalledTimes(1));
    expect(apiMocks.retrUpsertCharacter).not.toHaveBeenCalled();
    expect(apiMocks.retrDeleteCharacter).not.toHaveBeenCalled();
    expect(liveChars.find((c) => c.tag === "ren")?.translated_name).toBe("Мира");
    expect(liveChars.find((c) => c.tag === "mira")?.translated_name).toBe("Рен");
    // Selection stays bound to Рен, whose key is now "mira"
    expect((screen.getByTestId("bible-char-tag") as HTMLInputElement).value).toBe("mira");

    // 3. Two new cards with duplicate key -> blocked BEFORE write, drafts preserved
    apiMocks.retrSaveBibleBatch.mockClear();
    fireEvent.click(screen.getByTestId("bible-add-char-btn"));
    fireEvent.change(screen.getByTestId("bible-char-tag"), { target: { value: "kai" } });
    fireEvent.click(screen.getByTestId("bible-add-char-btn"));
    fireEvent.change(screen.getByTestId("bible-char-tag"), { target: { value: "kai" } });
    fireEvent.click(screen.getByTestId("bible-save-btn"));
    await waitFor(() => expect(screen.getByTestId("bible-field-error")).toBeInTheDocument());
    expect(apiMocks.retrSaveBibleBatch).not.toHaveBeenCalled();
    fireEvent.click(screen.getByTestId("bible-delete-char-btn"));
    fireEvent.click(screen.getByTestId("bible-char-item-kai"));
    fireEvent.click(screen.getByTestId("bible-delete-char-btn"));

    // 4. Glossary source_term collision -> blocked BEFORE write
    fireEvent.click(screen.getByTestId("bible-tab-glossary"));
    fireEvent.change(screen.getByTestId("bible-term-source"), { target: { value: "Ticket" } });
    fireEvent.click(screen.getByTestId("bible-save-btn"));
    await waitFor(() => expect(screen.getByTestId("bible-field-error")).toBeInTheDocument());
    expect(screen.getByTestId("bible-term-source")).toHaveAttribute("aria-invalid", "true");
    expect(apiMocks.retrSaveBibleBatch).not.toHaveBeenCalled();
    fireEvent.change(screen.getByTestId("bible-term-source"), { target: { value: "Station" } });

    // 5. Atomic failure during rename (mira -> mira_new) keeps modal open AND retries cleanly WITHOUT manually reverting the tag!
    fireEvent.click(screen.getByTestId("bible-tab-characters"));
    fireEvent.click(screen.getByTestId("bible-char-item-mira"));
    fireEvent.change(screen.getByTestId("bible-char-tag"), { target: { value: "mira_new" } });
    apiMocks.retrSaveBibleBatch.mockRejectedValueOnce(new Error("SQLite abort on delete"));
    fireEvent.click(screen.getByTestId("bible-close-btn"));
    await waitFor(() => expect(screen.getByText("Сохранить изменения в Библии?")).toBeInTheDocument());
    fireEvent.click(screen.getByRole("button", { name: "Сохранить и закрыть" }));
    await waitFor(() => expect(apiMocks.retrSaveBibleBatch).toHaveBeenCalledTimes(1));
    // Modal stays open, DB untouched, draft still shows mira_new
    expect(screen.getByTestId("bible-editor")).toBeInTheDocument();
    expect(liveChars.some((c) => c.tag === "mira")).toBe(true);
    expect(liveChars.some((c) => c.tag === "mira_new")).toBe(false);
    expect((screen.getByTestId("bible-char-tag") as HTMLInputElement).value).toBe("mira_new");

    // Immediate retry of the EXACT SAME form (without manually changing the key) succeeds!
    fireEvent.click(screen.getByTestId("bible-save-btn"));
    await waitFor(() => expect(apiMocks.retrSaveBibleBatch).toHaveBeenCalledTimes(2));
    await waitFor(() => expect(liveChars.some((c) => c.tag === "mira_new")).toBe(true));
    expect(liveChars.some((c) => c.tag === "mira")).toBe(false);
    expect((screen.getByTestId("bible-char-tag") as HTMLInputElement).value).toBe("mira_new");

    // 6. Typing edits during an in-flight key swap (mira_new <-> ren) preserves newer edits AND selection under the new key!
    fireEvent.change(screen.getByTestId("bible-char-tag"), { target: { value: "ren" } });
    fireEvent.click(screen.getByRole("option", { name: /Мира/ }));
    fireEvent.change(screen.getByTestId("bible-char-tag"), { target: { value: "mira_new" } });
    fireEvent.change(screen.getByTestId("bible-char-style"), { target: { value: "Версия 1" } });

    let resolveSlowSwap!: (v: unknown) => void;
    apiMocks.retrSaveBibleBatch.mockImplementationOnce(
      (batch) =>
        new Promise((resolve) => {
          resolveSlowSwap = () => resolve(applyBatch(batch));
        }),
    );
    fireEvent.click(screen.getByTestId("bible-save-btn"));
    await waitFor(() => expect(resolveSlowSwap).toBeDefined());
    // User keeps editing the currently selected card (originally key "ren", being renamed to "mira_new") while save is in-flight!
    fireEvent.change(screen.getByTestId("bible-char-style"), { target: { value: "Версия 2" } });
    resolveSlowSwap(undefined);
    await waitFor(() => expect(screen.getByTestId("bible-save-btn")).not.toBeDisabled());
    // Selection followed the card to its new persisted key "mira_new" and preserved "Версия 2"!
    expect((screen.getByTestId("bible-char-tag") as HTMLInputElement).value).toBe("mira_new");
    expect((screen.getByTestId("bible-char-style") as HTMLTextAreaElement).value).toBe("Версия 2");
  });

  it("Review #4: preserves per-session attachment across chats/modes, restores scroll after history loads, ignores stale history, and keeps draft on blocked send", async () => {
    const entryA = {
      id: 501,
      file_id: 1,
      order_index: 0,
      block_kind: "dialogue" as const,
      tl_id: "eA",
      speaker_tag: "mira",
      scene_label: "s1",
      original_text: "Line A",
      current_text: "Реплика A",
      review_status: "draft" as const,
      qa_status: "ok" as const,
      qa_issues: [],
      bookmarked: false,
      rev: 1,
      updated_at: 1000,
      pending_staged: [],
      context: null,
    };
    const entryB = {
      ...entryA,
      id: 502,
      order_index: 1,
      tl_id: "eB",
      speaker_tag: "ren",
      original_text: "Line B",
      current_text: "Реплика B",
    };

    const longMsgs = Array.from({ length: 12 }, (_, i) => ({
      id: i + 1,
      session_id: 1,
      run_id: null,
      role: i % 2 === 0 ? "user" : "assistant",
      content: `Сообщение ${i + 1} в длинном чате`,
      tool_calls_json: null,
      attachments_json: null,
      created_at: 1000 + i,
    }));
    const shortMsgs = [
      {
        id: 101,
        session_id: 2,
        run_id: null,
        role: "user",
        content: "Короткий чат",
        tool_calls_json: null,
        attachments_json: null,
        created_at: 2000,
      },
    ];

    apiMocks.retrListSessions.mockResolvedValue([
      {
        id: 1,
        title: "Чат 1",
        kind: "main",
        parent_session_id: null,
        batch_job_id: null,
        batch_chunk_id: null,
        driver_kind: "builtin_api",
        profile_id: null,
        model: "gpt-4o-mini",
        status: "idle",
        tokens_in: 0,
        tokens_out: 0,
        context_used: 0,
        context_limit: 128000,
        created_at: 1000,
        updated_at: 1000,
      },
      {
        id: 2,
        title: "Чат 2",
        kind: "main",
        parent_session_id: null,
        batch_job_id: null,
        batch_chunk_id: null,
        driver_kind: "builtin_api",
        profile_id: null,
        model: "gpt-4o-mini",
        status: "idle",
        tokens_in: 0,
        tokens_out: 0,
        context_used: 0,
        context_limit: 128000,
        created_at: 1001,
        updated_at: 1001,
      },
    ]);
    apiMocks.retrQueryEntries.mockResolvedValue([entryA, entryB]);
    apiMocks.retrListMessages.mockImplementation(async (sid: number) =>
      sid === 1 ? longMsgs : shortMsgs,
    );

    render(<App />);
    await waitFor(() => expect(screen.getByTestId("agent-active-feed")).toBeInTheDocument());

    // 1. Blocked send (no connection configured) MUST preserve composer draft text
    const agentComposer = screen.getByTestId("agent-composer-input") as HTMLTextAreaElement;
    fireEvent.change(agentComposer, { target: { value: "Несохранённый запрос" } });
    fireEvent.click(screen.getByTestId("send-prompt-btn"));
    await waitFor(() => expect(useRetrStore.getState().settingsOpen).toBe(true));
    expect(agentComposer.value).toBe("Несохранённый запрос");
    useRetrStore.setState({
      settingsOpen: false,
      endpoints: [
        {
          id: "ep1",
          name: "Local",
          protocol: "open_ai_compat",
          base_url: "http://localhost:8000/v1",
          default_model: "gpt-4o-mini",
          reasoning: "auto",
          max_concurrency: 2,
          request_delay_ms: 0,
          key_present: true,
          masked_tail: "1234",
        },
      ],
      activeEndpointId: "ep1",
    });

    // 2. Scroll to middle of long Chat 1, switch to short Chat 2, return to Chat 1 with delayed + out-of-order responses
    const feed = screen.getByTestId("agent-active-feed");
    Object.defineProperty(feed, "scrollHeight", { value: 1200, configurable: true });
    feed.scrollTop = 340;
    fireEvent.scroll(feed);
    expect(useRetrStore.getState().feedScrollByKey["c:/games/ddu-dev::russian::1"]).toBe(340);

    let resolveLateChat2!: (rows: unknown[]) => void;
    let resolveChat1!: (rows: unknown[]) => void;
    apiMocks.retrListMessages.mockImplementationOnce(
      () => new Promise((resolve) => { resolveLateChat2 = resolve; }),
    );
    fireEvent.click(screen.getByTestId("sidebar-session-2"));

    apiMocks.retrListMessages.mockImplementationOnce(
      () => new Promise((resolve) => { resolveChat1 = resolve; }),
    );
    fireEvent.click(screen.getByTestId("sidebar-session-1"));

    // Late Chat 2 response arrives while Chat 1 is active -> MUST be ignored!
    resolveLateChat2(shortMsgs);
    await new Promise((r) => setTimeout(r, 10));
    expect(useRetrStore.getState().messagesSessionId).toBeNull();

    // Chat 1 history resolves -> restores scrollTop = 340 instead of jumping to bottom!
    resolveChat1(longMsgs);
    await waitFor(() => expect(useRetrStore.getState().messagesSessionId).toBe(1));
    await waitFor(() => expect(screen.getByTestId("agent-active-feed").scrollTop).toBe(340));

    // Restore default mock
    apiMocks.retrListMessages.mockImplementation(async (sid: number) =>
      sid === 1 ? longMsgs : shortMsgs,
    );

    // 3. Per-session attachment across chats & modes (Workbench -> Agent)
    fireEvent.click(screen.getByTestId("mode-tab-workbench"));
    await waitFor(() => expect(screen.getByTestId("workbench-view")).toBeInTheDocument());
    await waitFor(() => expect(useRetrStore.getState().entries).toHaveLength(2));

    // Chat 1: select entry A, draft text
    await useRetrStore.getState().selectEntry(501);
    await waitFor(() => expect(screen.getByTestId("agent-ctx-chip")).toHaveTextContent("script.rpy, реплика 1"));

    // Switch to Chat 2, select entry B
    await useRetrStore.getState().selectSession(2);
    await useRetrStore.getState().selectEntry(502);
    await waitFor(() => expect(screen.getByTestId("agent-ctx-chip")).toHaveTextContent("script.rpy, реплика 2"));

    // Return to Chat 1 in Workbench -> STILL shows entry A (NOT entry B!)
    await useRetrStore.getState().selectSession(1);
    await waitFor(() => expect(screen.getByTestId("agent-ctx-chip")).toHaveTextContent("script.rpy, реплика 1"));

    // Switch to Agent mode -> STILL shows entry A and sends attachment A!
    fireEvent.click(screen.getByTestId("mode-tab-agent"));
    await waitFor(() => expect(screen.getByTestId("agent-ctx-chip")).toHaveTextContent("script.rpy, реплика 1"));
    fireEvent.click(screen.getByTestId("send-prompt-btn"));
    await waitFor(() =>
      expect(apiMocks.retrAgentSend).toHaveBeenCalledWith(
        1,
        "Несохранённый запрос",
        expect.objectContaining({
          attachments: [{ entry_id: 501, file_id: 1, scene_label: "s1" }],
        }),
      ),
    );

    // 4. Dismissed attachment stays dismissed across chat & mode switches
    fireEvent.click(screen.getByTestId("mode-tab-workbench"));
    await waitFor(() => expect(screen.getByTestId("workbench-view")).toBeInTheDocument());
    await useRetrStore.getState().selectEntry(501);
    await waitFor(() => expect(screen.getByTestId("agent-ctx-chip-remove")).toBeInTheDocument());
    fireEvent.click(screen.getByTestId("agent-ctx-chip-remove"));
    expect(screen.queryByTestId("agent-ctx-chip")).toBeNull();

    await useRetrStore.getState().selectSession(2);
    await useRetrStore.getState().selectEntry(502);
    await useRetrStore.getState().selectSession(1);
    expect(screen.queryByTestId("agent-ctx-chip")).toBeNull();
    fireEvent.click(screen.getByTestId("mode-tab-agent"));
    await waitFor(() => expect(screen.getByTestId("agent-view")).toBeInTheDocument());
    expect(screen.queryByTestId("agent-ctx-chip")).toBeNull();
  });

  it("Review #4b: saves scroll after returning to already-loaded feed (Agent <-> Workbench, Chat <-> Inspector) and keeps newer attachment when earlier send resolves", async () => {
    const entryA = {
      id: 601,
      file_id: 1,
      order_index: 0,
      block_kind: "dialogue" as const,
      tl_id: "eA2",
      speaker_tag: "mira",
      scene_label: "s1",
      original_text: "Line A",
      current_text: "Реплика A",
      review_status: "draft" as const,
      qa_status: "ok" as const,
      qa_issues: [],
      bookmarked: false,
      rev: 1,
      updated_at: 1000,
      pending_staged: [],
      context: null,
    };
    const entryB = {
      ...entryA,
      id: 602,
      order_index: 1,
      tl_id: "eB2",
      speaker_tag: "ren",
      original_text: "Line B",
      current_text: "Реплика B",
    };
    const longMsgs = Array.from({ length: 10 }, (_, i) => ({
      id: i + 1,
      session_id: 1,
      run_id: null,
      role: i % 2 === 0 ? "user" : "assistant",
      content: `Сообщение ${i + 1}`,
      tool_calls_json: null,
      attachments_json: null,
      created_at: 1000 + i,
    }));

    apiMocks.retrEndpointsList.mockResolvedValue({
      endpoints: [
        {
          id: "ep1",
          name: "Local",
          protocol: "open_ai_compat",
          base_url: "http://localhost:8000/v1",
          default_model: "gpt-4o-mini",
          reasoning: "auto",
          max_concurrency: 2,
          request_delay_ms: 0,
          key_present: true,
          masked_tail: "1234",
        },
      ],
      active_endpoint_id: "ep1",
    });
    apiMocks.retrListSessions.mockResolvedValue([
      {
        id: 1,
        title: "Чат 1",
        kind: "main",
        parent_session_id: null,
        batch_job_id: null,
        batch_chunk_id: null,
        driver_kind: "builtin_api",
        profile_id: "ep1",
        model: "gpt-4o-mini",
        status: "idle",
        tokens_in: 0,
        tokens_out: 0,
        context_used: 0,
        context_limit: 128000,
        created_at: 1000,
        updated_at: 1000,
      },
    ]);
    apiMocks.retrListMessages.mockResolvedValue(longMsgs);
    apiMocks.retrQueryEntries.mockResolvedValue([entryA, entryB]);

    const storageKey = "c:/games/ddu-dev::russian::1";

    render(<App />);
    await waitFor(() => expect(screen.getByTestId("agent-active-feed")).toBeInTheDocument());
    await waitFor(() => expect(useRetrStore.getState().messagesSessionId).toBe(1));

    // 1. Agent -> Workbench -> Agent WITHOUT reloading history: scroll after return MUST be saved and restored!
    const feed1 = screen.getByTestId("agent-active-feed");
    feed1.scrollTop = 260;
    fireEvent.scroll(feed1);
    expect(useRetrStore.getState().feedScrollByKey[storageKey]).toBe(260);

    fireEvent.click(screen.getByTestId("mode-tab-workbench"));
    await waitFor(() => expect(screen.getByTestId("workbench-view")).toBeInTheDocument());
    fireEvent.click(screen.getByTestId("mode-tab-agent"));
    await waitFor(() => expect(screen.getByTestId("agent-active-feed").scrollTop).toBe(260));
    await Promise.resolve();

    // Scroll to a NEW position after returning to already-loaded Agent feed
    const feed2 = screen.getByTestId("agent-active-feed");
    feed2.scrollTop = 510;
    fireEvent.scroll(feed2);
    expect(useRetrStore.getState().feedScrollByKey[storageKey]).toBe(510);

    // Next mode switch restores 510!
    fireEvent.click(screen.getByTestId("mode-tab-workbench"));
    await waitFor(() => expect(screen.getByTestId("wb-chat-scroll").scrollTop).toBe(510));
    await Promise.resolve();

    // 2. Workbench Chat -> Inspector -> Chat WITHOUT reloading history: scroll after return MUST be saved and restored!
    fireEvent.click(screen.getByTestId("tool-history"));
    expect(screen.queryByTestId("wb-chat-scroll")).toBeNull();
    fireEvent.click(screen.getByTestId("tool-chat"));
    await waitFor(() => expect(screen.getByTestId("wb-chat-scroll").scrollTop).toBe(510));
    await Promise.resolve();

    const wbFeed = screen.getByTestId("wb-chat-scroll");
    wbFeed.scrollTop = 375;
    fireEvent.scroll(wbFeed);
    expect(useRetrStore.getState().feedScrollByKey[storageKey]).toBe(375);

    fireEvent.click(screen.getByTestId("tool-history"));
    expect(screen.queryByTestId("wb-chat-scroll")).toBeNull();
    fireEvent.click(screen.getByTestId("tool-chat"));
    await waitFor(() => expect(screen.getByTestId("wb-chat-scroll").scrollTop).toBe(375));

    // 3. Workbench chat: send with A, select B + type new text BEFORE send A resolves -> B & new text stay intact!
    await waitFor(() => expect(useRetrStore.getState().entries).toHaveLength(2));
    await useRetrStore.getState().selectEntry(601);
    await waitFor(() => expect(screen.getByTestId("agent-ctx-chip")).toHaveTextContent("script.rpy, реплика 1"));

    let resolveWbSendA!: () => void;
    apiMocks.retrAgentSend.mockImplementationOnce(
      () => new Promise<void>((resolve) => { resolveWbSendA = resolve; }),
    );
    const wbTextarea = screen.getByTestId("agent-composer-input") as HTMLTextAreaElement;
    fireEvent.change(wbTextarea, { target: { value: "Запрос по A" } });
    fireEvent.keyDown(wbTextarea, { key: "Enter", shiftKey: false });
    await waitFor(() => expect(resolveWbSendA).toBeDefined());

    // While send A is still pending, user switches attachment to B and writes a new draft
    await useRetrStore.getState().selectEntry(602);
    fireEvent.change(wbTextarea, { target: { value: "Новый текст про B" } });
    await waitFor(() => expect(screen.getByTestId("agent-ctx-chip")).toHaveTextContent("script.rpy, реплика 2"));

    // Resolve old send A -> B and "Новый текст про B" MUST NOT be cleared!
    resolveWbSendA();
    await waitFor(() => expect(apiMocks.retrAgentSend).toHaveBeenCalledTimes(1));
    await new Promise((r) => setTimeout(r, 10));
    expect(screen.getByTestId("agent-ctx-chip")).toHaveTextContent("script.rpy, реплика 2");
    expect(wbTextarea.value).toBe("Новый текст про B");

    // 4. Agent chat: send with A, change attachment to B + type new text BEFORE send A resolves -> B & new text stay intact!
    useRetrStore.setState({ streamingBySession: {} });
    // Выбор реплики в «Редакторе» сам по себе чат «Агента» не трогает, только явное «Обсудить в чате»
    await useRetrStore.getState().selectEntry(601);
    useRetrStore.getState().setComposerAttachment("c:/games/ddu-dev::russian::1", null);
    fireEvent.click(screen.getByTestId("mode-tab-agent"));
    await screen.findByTestId("agent-view");
    useRetrStore.getState().attachEntryToActiveSession(entryA);
    await waitFor(() => expect(screen.getByTestId("agent-ctx-chip")).toHaveTextContent("script.rpy, реплика 1"));

    let resolveAgentSendA!: () => void;
    apiMocks.retrAgentSend.mockImplementationOnce(
      () => new Promise<void>((resolve) => { resolveAgentSendA = resolve; }),
    );
    const agentComposer = screen.getByTestId("agent-composer-input") as HTMLTextAreaElement;
    fireEvent.change(agentComposer, { target: { value: "Agent запрос A" } });
    fireEvent.click(screen.getByTestId("send-prompt-btn"));
    await waitFor(() => expect(resolveAgentSendA).toBeDefined());

    // While Agent send A is still pending, session attachment changes to B and user types a new draft
    useRetrStore.getState().attachEntryToActiveSession(entryB);
    fireEvent.change(agentComposer, { target: { value: "Agent новый текст B" } });
    await waitFor(() => expect(screen.getByTestId("agent-ctx-chip")).toHaveTextContent("script.rpy, реплика 2"));

    // Resolve old send A -> B and "Agent новый текст B" MUST NOT be cleared!
    resolveAgentSendA();
    await waitFor(() => expect(apiMocks.retrAgentSend).toHaveBeenCalledTimes(2));
    await new Promise((r) => setTimeout(r, 10));
    expect(screen.getByTestId("agent-ctx-chip")).toHaveTextContent("script.rpy, реплика 2");
    expect(agentComposer.value).toBe("Agent новый текст B");
  });

  it("Review #5: CLI models without model_id_override never synthesize Auto; handles [high], [low, high], explicit [auto, low, high], and override models", async () => {
    let activeHarness = {
      id: "codex-cli",
      name: "Codex CLI",
      kind: "codex" as const,
      driver_kind: "codex" as const,
      installed: true,
      binary_path: "C:/bin/codex.exe",
      version: "1.0.0",
      default_model: "only-high",
      reasoning: "auto" as const,
      extra_args: [],
      strict_isolation: true,
      binary_override: null,
      supports_model_listing: true,
    };
    apiMocks.retrHarnessesDetect.mockImplementation(async () => ({
      harnesses: [activeHarness],
      presets: [],
      active_harness_id: "codex-cli",
    }));
    apiMocks.retrHarnessUpsert.mockImplementation(async (profile) => {
      activeHarness = {
        ...activeHarness,
        default_model: profile.default_model,
        reasoning: profile.reasoning,
      };
      return { harnesses: [activeHarness], presets: [], active_harness_id: "codex-cli" };
    });
    apiMocks.retrHarnessListModels.mockResolvedValue([
      {
        id: "only-high",
        display_name: "Only High",
        supports_reasoning: true,
        default_reasoning: "high",
        reasoning_levels: [{ value: "high" }],
      },
      {
        id: "low-high",
        display_name: "Low High",
        supports_reasoning: true,
        default_reasoning: "low",
        reasoning_levels: [{ value: "low" }, { value: "high" }],
      },
      {
        id: "explicit-auto",
        display_name: "Explicit Auto",
        supports_reasoning: true,
        default_reasoning: "auto",
        reasoning_levels: [{ value: "auto" }, { value: "low" }, { value: "high" }],
      },
      {
        id: "override-model",
        display_name: "Override Model",
        supports_reasoning: true,
        default_reasoning: "low",
        reasoning_levels: [
          { value: "low", model_id_override: "override-low" },
          { value: "high", model_id_override: "override-high" },
        ],
      },
    ]);

    render(<App />);
    await waitFor(() =>
      expect(screen.getByTestId("agent-model-picker-trigger")).toBeInTheDocument(),
    );
    fireEvent.click(screen.getByTestId("agent-model-picker-trigger"));
    await waitFor(() => expect(screen.getByTestId("mp-model-only-high")).toBeInTheDocument());

    // 1. Single [high] without model_id_override: NO slider, NO Auto, shows "Много" & trigger "Много"
    expect(screen.getByTestId("mp-reasoning-bar")).toBeInTheDocument();
    expect(screen.queryByTestId("mp-reasoning-slider")).toBeNull();
    expect(screen.queryByTestId("mp-reasoning-auto")).toBeNull();
    expect(screen.getByTestId("mp-reasoning-value")).toHaveTextContent("Много");
    expect(screen.getByTestId("agent-model-picker-reasoning-badge")).toHaveTextContent("Много");

    // 2. [low, high] without model_id_override: 2-tick slider, NO Auto; selecting model & levels keeps labels matching actual setting
    fireEvent.click(screen.getByTestId("mp-model-low-high"));
    await waitFor(() =>
      expect(apiMocks.retrHarnessUpsert).toHaveBeenCalledWith(
        expect.objectContaining({ default_model: "low-high", reasoning: "low" }),
      ),
    );
    const slider = screen.getByTestId("mp-reasoning-slider");
    expect(slider).toHaveAttribute("aria-valuemin", "0");
    expect(slider).toHaveAttribute("aria-valuemax", "1");
    expect(screen.queryByTestId("mp-reasoning-auto")).toBeNull();
    expect(screen.getByTestId("mp-reasoning-value")).toHaveTextContent("Мало");
    expect(screen.getByTestId("agent-model-picker-reasoning-badge")).toHaveTextContent("Мало");

    fireEvent.click(screen.getByTestId("mp-reasoning-high"));
    await waitFor(() =>
      expect(apiMocks.retrHarnessUpsert).toHaveBeenCalledWith(
        expect.objectContaining({ default_model: "low-high", reasoning: "high" }),
      ),
    );
    expect(screen.getByTestId("mp-reasoning-value")).toHaveTextContent("Много");
    expect(screen.getByTestId("agent-model-picker-reasoning-badge")).toHaveTextContent("Много");

    // 3. Explicit [auto, low, high]: Auto IS shown and selectable
    fireEvent.click(screen.getByTestId("mp-model-explicit-auto"));
    await waitFor(() => expect(screen.getByTestId("mp-reasoning-auto")).toBeInTheDocument());
    expect(screen.getByTestId("mp-reasoning-slider")).toHaveAttribute("aria-valuemax", "2");
    fireEvent.click(screen.getByTestId("mp-reasoning-auto"));
    await waitFor(() =>
      expect(apiMocks.retrHarnessUpsert).toHaveBeenCalledWith(
        expect.objectContaining({ default_model: "explicit-auto", reasoning: "auto" }),
      ),
    );
    expect(screen.getByTestId("mp-reasoning-value")).toHaveTextContent("Авто");
    expect(screen.getByTestId("agent-model-picker-reasoning-badge")).toHaveTextContent("Авто");

    // 4. Separate IDs (model_id_override): switches concrete model ID and reasoning together
    fireEvent.click(screen.getByTestId("mp-model-override-model"));
    await waitFor(() =>
      expect(apiMocks.retrHarnessUpsert).toHaveBeenCalledWith(
        expect.objectContaining({ default_model: "override-low", reasoning: "low" }),
      ),
    );
    fireEvent.click(screen.getByTestId("mp-reasoning-high"));
    await waitFor(() =>
      expect(apiMocks.retrHarnessUpsert).toHaveBeenCalledWith(
        expect.objectContaining({ default_model: "override-high", reasoning: "high" }),
      ),
    );
    expect(screen.getByTestId("mp-reasoning-value")).toHaveTextContent("Много");
  });

  it("R6: exit guard stays open on Sync conflict/skipped/draft error and exits only on explicit user action", async () => {
    let exitCb: ((payload: { dirty_files: number; active_jobs: number; unsaved_drafts?: number; pending_saves?: number }) => void) | null = null;
    vi.mocked(onExitRequested).mockImplementationOnce(async (cb) => {
      exitCb = cb;
      return () => undefined;
    });
    apiMocks.appExit.mockResolvedValue({});
    apiMocks.appSetUnsavedState.mockResolvedValue({});

    render(<App />);
    await waitFor(() => expect(exitCb).not.toBeNull());

    // 1. Sync conflict (E_CONFLICT) -> must NOT close, user clicks "Остаться"
    apiMocks.retrExportTl.mockRejectedValueOnce(new IpcError("E_CONFLICT", "Файл изменён на диске"));
    exitCb!({ dirty_files: 1, active_jobs: 0 });
    await waitFor(() => expect(screen.getByText("Выйти из ReTR?")).toBeInTheDocument());
    fireEvent.click(screen.getByText("Записать и выйти"));
    await waitFor(() => expect(screen.getByText("Файлы игры изменились не в ReTR")).toBeInTheDocument());
    expect(apiMocks.appExit).not.toHaveBeenCalled();
    fireEvent.click(screen.getByText("Остаться"));
    await waitFor(() => expect(screen.queryByText("Файлы игры изменились не в ReTR")).toBeNull());
    expect(apiMocks.appExit).not.toHaveBeenCalled();

    // 2. Sync skipped entries -> must NOT close, offers "Остаться и проверить" or "Выйти без записи"
    apiMocks.retrExportTl.mockResolvedValueOnce({
      report: {
        files_exported: 0,
        entries_written: 0,
        skipped_entries: [
          {
            file_id: 1,
            rel_tl_path: "script.rpy",
            entry_id: 101,
            order_index: 0,
            tl_id: "start_1",
            reason: "unmatched",
          },
        ],
      },
      overview: sampleProject.overview,
      files: sampleProject.files,
      external_modified: [],
    });
    exitCb!({ dirty_files: 1, active_jobs: 0 });
    await waitFor(() => expect(screen.getByText("Выйти из ReTR?")).toBeInTheDocument());
    fireEvent.click(screen.getByText("Записать и выйти"));
    await waitFor(() => expect(screen.getByText("Не все реплики записаны на диск")).toBeInTheDocument());
    expect(apiMocks.appExit).not.toHaveBeenCalled();
    fireEvent.click(screen.getByText("Выйти без записи"));
    await waitFor(() => expect(apiMocks.appExit).toHaveBeenCalledTimes(1));
  });

  it("R6: Bible auto-build waits for save and keeps editor open if user adds another edit while saving", async () => {
    let resolveSave!: (v: unknown) => void;
    apiMocks.retrSaveBibleBatch.mockImplementationOnce(
      () =>
        new Promise((res) => {
          resolveSave = res;
        }),
    );
    apiMocks.retrAgentBuildBible.mockResolvedValue(undefined);
    apiMocks.retrGetBible.mockResolvedValue({
      style_rules_md: "Исходное правило",
      write_policy: "checkpoint",
      characters: [],
      glossary: [],
    });

    render(<App />);
    await waitFor(() => expect(screen.getByTestId("mode-tab-workbench")).toBeInTheDocument());
    useRetrStore.getState().setBibleDrawerOpen(true);
    await waitFor(() => expect(screen.getByTestId("bible-editor")).toBeInTheDocument());

    // Переходим на вкладку «Стиль» и вносим первую правку
    fireEvent.click(screen.getByTestId("bible-tab-rules"));
    const textarea = screen.getByTestId("bible-rules-textarea") as HTMLTextAreaElement;
    fireEvent.change(textarea, { target: { value: "Первая правка" } });

    // Нажимаем «Собрать с ИИ» -> «Сохранить и запустить»
    fireEvent.click(screen.getByTestId("bible-autobuild-btn"));
    await waitFor(() => expect(screen.getByText("Запустить автосборку Библии?")).toBeInTheDocument());
    fireEvent.click(screen.getByText("Сохранить и запустить"));
    await waitFor(() => expect(apiMocks.retrSaveBibleBatch).toHaveBeenCalledTimes(1));

    // Пока сохранение в полёте, пользователь вводит ещё одну правку
    fireEvent.change(textarea, { target: { value: "Первая правка + дописано во время ожидания" } });

    resolveSave({
      checkpoint_id: 7,
      bible: {
        style_rules_md: "Первая правка",
        write_policy: "checkpoint",
        characters: [],
        glossary: [],
      },
      overview: sampleProject.overview,
      checkpoints: [],
    });

    await new Promise((r) => setTimeout(r, 30));
    // Редактор остался открыт, автосборка не запущена, новая правка сохранена в поле
    expect(apiMocks.retrAgentBuildBible).not.toHaveBeenCalled();
    expect(useRetrStore.getState().bibleDrawerOpen).toBe(true);
    expect(textarea.value).toBe("Первая правка + дописано во время ожидания");
  });

  it("Bible page asks before leaving, saves with Ctrl+S and edits addressing and gender", async () => {
    const card = (tag: string, name: string, over = {}) => ({
      tag,
      original_name: tag,
      translated_name: name,
      gender: null as string | null,
      speech_style: null,
      addressing: {} as Record<string, string>,
      notes: null,
      ...over,
    });
    const characters = [
      card("mira", "Мира", { gender: "female", addressing: { Рен: "на «ты»" } }),
      card("ren", "Рен"),
    ];
    const bible = {
      style_rules_md: "",
      write_policy: "checkpoint" as const,
      characters,
      glossary: [],
    };
    apiMocks.retrGetBible.mockResolvedValue(bible);
    apiMocks.retrSaveBibleBatch.mockImplementation(async (batch) => ({
      checkpoint_id: 1,
      bible: {
        ...bible,
        characters: characters.map(
          (c) =>
            batch.characters.find((x: { previous_tag: string }) => x.previous_tag === c.tag)
              ?.card ?? c,
        ),
      },
      overview: sampleProject.overview,
      checkpoints: [],
    }));
    const [first] = await apiMocks.retrListSessions();
    apiMocks.retrListSessions.mockResolvedValue([first, { ...first, id: 2, title: "Второй" }]);

    render(<App />);
    fireEvent.click(await screen.findByTestId("bible-expand-btn"));
    await screen.findByTestId("bible-editor");
    const pressed = (name: string, within_: HTMLElement) =>
      within(within_).getByRole("button", { name }).getAttribute("aria-pressed");

    // «female» от агента показывается как «она», а собеседник по имени узнаётся
    expect(screen.getByTestId("bible-char-gender-f")).toHaveAttribute("aria-pressed", "true");
    const ren = screen.getByTestId("bible-addr-Рен");
    expect(pressed("ты", ren)).toBe("true");
    expect(screen.queryByTestId("bible-save-btn")).toBeNull();
    fireEvent.click(within(ren).getByRole("button", { name: "вы" }));
    const player = screen.getByTestId("bible-addr-[player]");
    fireEvent.change(within(player).getByRole("textbox"), { target: { value: "командир" } });

    // Уход в другой чат сначала спрашивает
    fireEvent.click(screen.getByTestId("sidebar-session-2"));
    fireEvent.click(await screen.findByRole("button", { name: "Остаться" }));
    expect(screen.getByTestId("bible-editor")).toBeInTheDocument();
    expect(useRetrStore.getState().bibleDirty).toBe(true);

    // Ctrl+S записывает Библию, а не перевод в игру
    fireEvent.keyDown(document.body, { ctrlKey: true, code: "KeyS", key: "s" });
    await waitFor(() => expect(apiMocks.retrSaveBibleBatch).toHaveBeenCalledTimes(1));
    expect(apiMocks.retrSaveBibleBatch.mock.calls[0][0].characters[0].card.addressing).toEqual({
      Рен: "на «вы»",
      "[player]": "командир",
    });
    expect(apiMocks.retrExportTl).not.toHaveBeenCalled();
    await waitFor(() => expect(screen.queryByTestId("bible-save-btn")).toBeNull());

    // Без правок уходит сразу; другая кнопка справа тоже закрывает Библию
    fireEvent.click(screen.getByTestId("sidebar-session-2"));
    await waitFor(() => expect(screen.queryByTestId("bible-editor")).toBeNull());
    expect(useRetrStore.getState().activeSessionId).toBe(2);
    act(() => useRetrStore.getState().setBibleDrawerOpen(true));
    await screen.findByTestId("bible-editor");
    fireEvent.click(screen.getByTestId("tool-map"));
    await waitFor(() => expect(screen.queryByTestId("bible-editor")).toBeNull());
    expect(screen.getByTestId("panel-map")).toBeInTheDocument();
  });

  it("R4: BatchModal exposes retry for partial failed batch and invokes retrBatchResume", async () => {
    const failedJob = {
      id: 12,
      driver_kind: "builtin_api",
      profile_id: "ep1",
      model: "gpt-4o",
      status: "failed",
      config_json: "{}",
      created_at: 100,
      updated_at: 200,
      total_chunks: 4,
      done_chunks: 2,
      running_chunks: 0,
      failed_chunks: 2,
    };
    apiMocks.retrBatchList.mockResolvedValue([failedJob]);
    apiMocks.retrBatchResume.mockResolvedValue({ ...failedJob, status: "running" });

    render(<App />);
    await waitFor(() => expect(screen.getByTestId("batch-menu-btn")).toBeInTheDocument());
    useRetrStore.setState({ batchJobs: [failedJob] });

    fireEvent.click(screen.getByTestId("batch-menu-btn"));
    await waitFor(() => expect(screen.getByTestId("batch-failed-retry-banner")).toBeInTheDocument());
    fireEvent.click(screen.getByTestId("batch-failed-retry-btn"));
    await waitFor(() => expect(apiMocks.retrBatchResume).toHaveBeenCalledWith(12, expect.anything()));
  });

  it("R7: background reloadEntries preserves mounted draft textarea and user input", async () => {
    const row = {
      id: 501,
      file_id: 1,
      order_index: 0,
      tl_id: "start_1",
      block_kind: "dialogue" as const,
      scene_label: "start",
      speaker_tag: "s",
      original_text: "Hello!",
      current_text: "Привет!",
      rev: 1,
      context: null,
      review_status: "draft" as const,
      qa_status: "ok" as const,
      qa_issues: [],
      bookmarked: false,
      updated_at: 1,
      pending_staged: [],
    };
    let resolveReload!: (v: unknown) => void;
    let mainQueryCount = 0;
    apiMocks.retrQueryEntries.mockImplementation((filter?: { only_staged?: boolean }) => {
      if (filter?.only_staged) return Promise.resolve([]);
      mainQueryCount += 1;
      if (mainQueryCount === 1) return Promise.resolve([row]);
      return new Promise((res) => {
        resolveReload = res;
      });
    });

    const rectSpy = vi.spyOn(HTMLElement.prototype, "getBoundingClientRect").mockReturnValue({
      width: 900,
      height: 600,
      top: 0,
      left: 0,
      bottom: 600,
      right: 900,
      x: 0,
      y: 0,
      toJSON: () => ({}),
    } as DOMRect);
    const origOffsetH = Object.getOwnPropertyDescriptor(HTMLElement.prototype, "offsetHeight");
    const origClientH = Object.getOwnPropertyDescriptor(HTMLElement.prototype, "clientHeight");
    Object.defineProperty(HTMLElement.prototype, "offsetHeight", { configurable: true, value: 600 });
    Object.defineProperty(HTMLElement.prototype, "clientHeight", { configurable: true, value: 600 });

    try {
      render(<App />);
      await waitFor(() => expect(screen.getByTestId("mode-tab-workbench")).toBeInTheDocument());
      fireEvent.click(screen.getByTestId("mode-tab-workbench"));
      await waitFor(() => expect(screen.getByText("Привет!")).toBeInTheDocument());

      // Открываем редактирование строки и вводим несохранённый текст
      fireEvent.click(screen.getByText("Привет!"));
      const ta = screen.getByLabelText("Перевод реплики #1") as HTMLTextAreaElement;
      fireEvent.change(ta, { target: { value: "Незавершённый ввод" } });

      // Запускаем фоновый reloadEntries для той же области (как при завершении батча)
      const reloadPromise = useRetrStore.getState().reloadEntries();
      expect(screen.queryByTestId("wb-loading-state")).toBeNull();
      expect(screen.getByLabelText("Перевод реплики #1")).toBe(ta);
      expect(ta.value).toBe("Незавершённый ввод");

      resolveReload?.([row]);
      await reloadPromise;
      expect(screen.getByLabelText("Перевод реплики #1")).toBe(ta);
      expect(ta.value).toBe("Незавершённый ввод");
    } finally {
      rectSpy.mockRestore();
      if (origOffsetH) Object.defineProperty(HTMLElement.prototype, "offsetHeight", origOffsetH);
      if (origClientH) Object.defineProperty(HTMLElement.prototype, "clientHeight", origClientH);
    }
  });

  it("closes the Bible and the batch page on Escape and preserves the entry draft", async () => {
    const entry = {
      id: 101,
      file_id: 1,
      order_index: 0,
      block_kind: "dialogue" as const,
      tl_id: "line_101",
      speaker_tag: "mira",
      scene_label: "station",
      original_text: "Hello",
      current_text: "Привет!",
      review_status: "draft" as const,
      qa_status: "ok" as const,
      qa_issues: [],
      bookmarked: false,
      rev: 1,
      pending_staged: [],
      context: null,
    };
    apiMocks.retrQueryEntries.mockResolvedValue([entry]);
    apiMocks.retrUpdateEntry.mockImplementation(async (_id: number, newText: string) => ({
      entry: { ...entry, current_text: newText, rev: 2 },
      overview: sampleProject.overview,
    }));
    const rectSpy = vi.spyOn(HTMLElement.prototype, "getBoundingClientRect").mockReturnValue({
      width: 800,
      height: 600,
      top: 0,
      left: 0,
      bottom: 600,
      right: 800,
      x: 0,
      y: 0,
      toJSON: () => ({}),
    } as DOMRect);
    const origOffsetH = Object.getOwnPropertyDescriptor(HTMLElement.prototype, "offsetHeight");
    const origClientH = Object.getOwnPropertyDescriptor(HTMLElement.prototype, "clientHeight");
    Object.defineProperty(HTMLElement.prototype, "offsetHeight", { configurable: true, value: 600 });
    Object.defineProperty(HTMLElement.prototype, "clientHeight", { configurable: true, value: 600 });
    try {
      const { container } = render(<App />);
      await waitFor(() => expect(screen.getByTestId("mode-tab-workbench")).toBeInTheDocument());
      fireEvent.click(screen.getByTestId("mode-tab-workbench"));
      await waitFor(() => expect(screen.getByText("Привет!")).toBeInTheDocument());
      fireEvent.click(screen.getByText("Привет!"));
      const ta = screen.getByLabelText("Перевод реплики #1") as HTMLTextAreaElement;
      fireEvent.change(ta, { target: { value: "Пойдём! (черновик)" } });

      act(() => useRetrStore.getState().setBibleDrawerOpen(true));
      await waitFor(() => expect(screen.getByTestId("bible-editor")).toBeInTheDocument());
      // Библия занимает центр, а не висит окном поверх программы
      const body = container.querySelector(".retr-body") as HTMLElement | null;
      expect(body?.inert).not.toBe(true);
      expect(screen.queryByTestId("workbench-view")).toBeNull();

      fireEvent.keyDown(document.body, { key: "Escape" });
      await waitFor(() => expect(screen.queryByTestId("bible-editor")).toBeNull());
      const st = useRetrStore.getState();
      expect(
        st.drafts[101] === "Пойдём! (черновик)" ||
          st.entries.find((e) => e.id === 101)?.current_text === "Пойдём! (черновик)",
      ).toBe(true);

      act(() => useRetrStore.getState().setBatchOpen(true));
      fireEvent.keyDown(screen.getByTestId("batch-page"), { key: "Escape" });
      expect(useRetrStore.getState().batchOpen).toBe(false);
    } finally {
      rectSpy.mockRestore();
      if (origOffsetH) Object.defineProperty(HTMLElement.prototype, "offsetHeight", origOffsetH);
      if (origClientH) Object.defineProperty(HTMLElement.prototype, "clientHeight", origClientH);
    }
  });
});
