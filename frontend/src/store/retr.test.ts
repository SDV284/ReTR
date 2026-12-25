import { beforeEach, describe, expect, it, vi } from "vitest";
import type {
  ChatSessionRow,
  EntryRow,
  ProjectOverview,
  RetrProjectState,
  TlPrepReport,
} from "../api/types";
import { useRetrStore } from "./retr";
import { useUiStore } from "./ui";

const mocks = vi.hoisted(() => ({
  retrOpenProject: vi.fn(),
  retrListRecentProjects: vi.fn(),
  retrProjectState: vi.fn(),
  retrListScenes: vi.fn(),
  retrQueryEntries: vi.fn(),
  retrSearchEntries: vi.fn(),
  retrUpdateEntry: vi.fn(),
  retrExportTl: vi.fn(),
  retrAcceptScope: vi.fn(),
  retrRollbackCheckpoint: vi.fn(),
  retrGetBible: vi.fn(),
  retrRecomputeQa: vi.fn(),
  retrListSessions: vi.fn(),
  retrCreateSession: vi.fn(),
  retrListMessages: vi.fn(),
  retrListQaRules: vi.fn(),
  retrResolveQaIssue: vi.fn(),
  retrUpsertQaRule: vi.fn(),
  retrBatchList: vi.fn(),
  retrPrepareProject: vi.fn(),
  retrCancelJob: vi.fn(),
  retrAgentCancel: vi.fn(),
  retrListStagedPreview: vi.fn(),
}));

vi.mock("../api/ipc", () => ({
  IpcError: class IpcError extends Error {
    readonly code: string;
    constructor(code: string, message: string) {
      super(message);
      this.name = "IpcError";
      this.code = code;
    }
  },
  api: mocks,
}));

const baseOverview: ProjectOverview = {
  source_lang: "english",
  target_lang: "russian",
  files_count: 1,
  dirty_files_count: 0,
  total_entries: 1,
  untranslated_count: 1,
  draft_count: 0,
  ai_reviewed_count: 0,
  approved_count: 0,
  pending_staged_count: 0,
  conflict_staged_count: 0,
  qa_warning_count: 0,
  qa_error_count: 0,
  characters_count: 1,
  glossary_count: 0,
  progress: { staged: 0, untranslated: 1, draft: 0, approved: 0 },
};

const sampleEntry: EntryRow = {
  id: 101,
  file_id: 1,
  order_index: 0,
  tl_id: "start_11111111",
  block_kind: "dialogue",
  scene_label: "start",
  speaker_tag: "s",
  original_text: "Good morning, [player]!",
  current_text: "",
  rev: 1,
  context: null,
  review_status: "untranslated",
  qa_status: "ok",
  qa_issues: [],
  bookmarked: false,
  updated_at: 0,
  pending_staged: [],
};

const sampleState: RetrProjectState = {
  game_root: "C:/games/TestMod",
  name: "TestMod",
  target_lang: "russian",
  available_langs: ["russian"],
  has_game_dir: true,
  needs_prepare: false,
  overview: baseOverview,
  files: [
    {
      id: 1,
      rel_tl_path: "script.rpy",
      source_rpy_path: "script.rpy",
      disk_sha256: "abc",
      dirty_export: false,
      total_entries: 1,
      untranslated_count: 1,
      pending_staged_count: 0,
      qa_issue_count: 0,
      progress: { staged: 0, untranslated: 1, draft: 0, approved: 0 },
    },
  ],
  checkpoints: [],
  external_modified: [],
};

beforeEach(() => {
  vi.clearAllMocks();
  mocks.retrOpenProject.mockResolvedValue(sampleState);
  mocks.retrProjectState.mockResolvedValue(sampleState);
  mocks.retrListRecentProjects.mockResolvedValue([]);
  mocks.retrListScenes.mockResolvedValue([]);
  mocks.retrQueryEntries.mockResolvedValue([sampleEntry]);
  mocks.retrGetBible.mockResolvedValue({
    style_rules_md: "",
    write_policy: "checkpoint",
    characters: [],
    glossary: [],
  });
  mocks.retrListSessions.mockResolvedValue([]);
  mocks.retrListMessages.mockResolvedValue([]);
  mocks.retrListQaRules.mockResolvedValue([]);
  mocks.retrBatchList.mockResolvedValue([]);
  mocks.retrPrepareProject.mockResolvedValue({
    job_id: 7,
    game_root: "C:/games/Beta",
    target_lang: "russian",
  });
  mocks.retrCancelJob.mockResolvedValue(true);
  mocks.retrAgentCancel.mockResolvedValue(true);
  useUiStore.setState({ toasts: [], confirmState: null });
  useRetrStore.setState({
    preparing: null,
    uiMode: "agent",
    project: null,
    selectedFileId: null,
    selectedSceneLabel: undefined,
    filterPreset: "all",
    searchQuery: "",
    entries: [],
    loadedEntriesScope: null,
    entriesError: null,
    entriesLoading: false,
    bulkActionBusy: false,
    drafts: {},
    candidateIndex: {},
    composerDrafts: {},
    composerAttachments: {},
    feedScrollByKey: {},
    activityFeed: [],
    sessions: [],
    activeSessionId: null,
    messages: [],
    messagesSessionId: null,
    messagesLoading: false,
    streamingBySession: {},
    qaRules: [],
    batchJobs: [],
  });
});

describe("useRetrStore", () => {
  it("waits for the newest edit before exporting", async () => {
    useRetrStore.setState({ project: sampleState, entries: [sampleEntry] });
    const st = useRetrStore.getState();
    let finish!: () => void;
    mocks.retrUpdateEntry.mockImplementationOnce(() => new Promise((resolve) => {
      finish = () => resolve({ entry: { ...sampleEntry, current_text: "first" }, overview: baseOverview });
    })).mockResolvedValueOnce({ entry: { ...sampleEntry, current_text: "second" }, overview: baseOverview });
    mocks.retrExportTl.mockResolvedValueOnce({ report: { files_exported: 1, entries_written: 1 },
      files: [], external_modified: [], overview: baseOverview });
    st.setDraft(101, "first");
    const save = st.commitDraft(101);
    st.setDraft(101, "second");
    const sync = st.exportTlDetailed(false);
    expect(mocks.retrExportTl).not.toHaveBeenCalled();
    finish();
    await save;
    expect((await sync).status).toBe("ok");
    expect(mocks.retrUpdateEntry).toHaveBeenLastCalledWith(101, "second", null);
    expect(mocks.retrExportTl).toHaveBeenCalledTimes(1);
  });

  it.each([
    ["external_modified", "conflict", "изменены вне ReTR: a.rpy"],
    ["invalid_encoding", "error", "не в UTF-8: a.rpy"],
    ["other", "error", "ошибка записи: a.rpy (нет доступа)"],
  ])("reports %s files from a partial sync as %s", async (reason, status, text) => {
    useRetrStore.setState({ project: sampleState, entries: [sampleEntry] });
    mocks.retrExportTl.mockResolvedValueOnce({
      report: {
        files_exported: 2,
        entries_written: 5,
        failed_files: [{ rel_tl_path: "a.rpy", reason, message: "нет доступа" }],
      },
      files: [],
      external_modified: [],
      overview: baseOverview,
    });
    const outcome = await useRetrStore.getState().exportTlDetailed(false);
    expect(outcome.status).toBe(status);
    expect(outcome).toHaveProperty("message", expect.stringContaining(text));
    const feed = useRetrStore.getState().activityFeed;
    expect(feed[feed.length - 1]?.text).toContain("Записано строк: 5");
  });

  it("preserves the draft and prevents export and language switch on save failure", async () => {
    useRetrStore.setState({ project: sampleState, entries: [sampleEntry] });
    const st = useRetrStore.getState();
    st.setDraft(101, "Не потерять");
    mocks.retrUpdateEntry.mockRejectedValue(new Error("disk full"));
    expect((await st.exportTlDetailed(false)).status).toBe("draft_error");
    expect(await st.openProject("C:/games/TestMod", "spanish")).toBe(false);
    expect(mocks.retrOpenProject).not.toHaveBeenCalled();
    expect(mocks.retrExportTl).not.toHaveBeenCalled();
    expect(useRetrStore.getState().drafts[101]).toBe("Не потерять");
  });

  it.each([250, 50000])("coalesces batch events without reloading %i rows on each chunk", async (count) => {
    vi.useFakeTimers();
    try {
      useRetrStore.setState({ project: sampleState, uiMode: "workbench",
        selectedFileId: count === 250 ? 1 : null, selectedEntryId: 101,
        entries: Array.from({length: count}, (_, i) => ({...sampleEntry, id: i + 101})),
        batchJobs: [{ id: 4, status: "running", config_json: "{}", driver_kind: "builtin_api",
          profile_id: null, model: null, created_at: 0, updated_at: 0, running_chunks: 1,
          total_chunks: 100, done_chunks: 0, failed_chunks: 0 }],
      });
      const st = useRetrStore.getState();
      const event = {type: "batch_progress" as const, status: "running", job_id: 4,
        total_chunks: 100, failed_chunks: 0, current_label: null};
      for (let i=0; i<100; i++) st.handleAgentEvent({...event, done_chunks: i});
      expect(useRetrStore.getState().batchJobs[0]?.done_chunks).toBe(99);
      expect(mocks.retrProjectState).not.toHaveBeenCalled();
      expect(mocks.retrQueryEntries).not.toHaveBeenCalled();
      await vi.advanceTimersByTimeAsync(1600);
      expect(mocks.retrQueryEntries).toHaveBeenCalledTimes(count === 250 ? 2 : 1);
      st.handleAgentEvent({...event, status: "completed", done_chunks: 100});
      await vi.advanceTimersByTimeAsync(1);
      expect(mocks.retrProjectState).toHaveBeenCalledTimes(1);
      expect(mocks.retrBatchList).toHaveBeenCalledTimes(1);
    } finally {
      vi.useRealTimers();
    }
  });
  it("opens project and preserves draft in Zustand store until committed", async () => {
    const ok = await useRetrStore.getState().openProject("C:/games/TestMod", "russian");
    expect(ok).toBe(true);
    expect(useRetrStore.getState().entries).toHaveLength(1);

    // Editing stores draft persistently (survives virtualized unmount/remount)
    useRetrStore.getState().setDraft(101, "Доброе утро, [player]!");
    expect(useRetrStore.getState().drafts[101]).toBe("Доброе утро, [player]!");

    const updatedEntry: EntryRow = {
      ...sampleEntry,
      current_text: "Доброе утро, [player]!",
      rev: 2,
      review_status: "draft",
    };
    mocks.retrUpdateEntry.mockResolvedValue({
      entry: updatedEntry,
      overview: { ...baseOverview, untranslated_count: 0, draft_count: 1, dirty_files_count: 1 },
    });

    const committed = await useRetrStore.getState().commitDraft(101);
    expect(committed).toBe(true);
    expect(useRetrStore.getState().drafts[101]).toBeUndefined();
    expect(useRetrStore.getState().entries[0].current_text).toBe("Доброе утро, [player]!");
  });

  it("cycles multiple staged candidates and runs local /qa quick command", async () => {
    await useRetrStore.getState().openProject("C:/games/TestMod", "russian");

    useRetrStore.getState().cycleCandidate(101, 3);
    expect(useRetrStore.getState().candidateIndex[101]).toBe(1);
    useRetrStore.getState().cycleCandidate(101, 3);
    expect(useRetrStore.getState().candidateIndex[101]).toBe(2);
    useRetrStore.getState().cycleCandidate(101, 3);
    expect(useRetrStore.getState().candidateIndex[101]).toBe(0);

    mocks.retrRecomputeQa.mockResolvedValue({ ...baseOverview, qa_warning_count: 2 });
    await useRetrStore.getState().runQuickCommand("/qa");
    expect(mocks.retrRecomputeQa).toHaveBeenCalledTimes(1);
    expect(useRetrStore.getState().project?.overview.qa_warning_count).toBe(2);
  });

  it("tracks streaming deltas, tool chips, and clears stream on done", async () => {
    await useRetrStore.getState().openProject("C:/games/TestMod", "russian");
    useRetrStore.getState().handleAgentEvent({
      type: "text_delta",
      session_id: 7,
      delta: "Привет",
    });
    useRetrStore.getState().handleAgentEvent({
      type: "tool_call_start",
      session_id: 7,
      call_id: "c1",
      name: "stage_edits",
      arguments: { edits: [] },
    });
    useRetrStore.getState().handleAgentEvent({
      type: "tool_call_result",
      session_id: 7,
      call_id: "c1",
      name: "stage_edits",
      ok: true,
      summary: "staged 3",
    });

    const stream = useRetrStore.getState().streamingBySession[7];
    expect(stream?.text).toBe("Привет");
    expect(stream?.tools).toEqual([
      { id: "c1", name: "stage_edits", ok: true, summary: "staged 3" },
    ]);

    useRetrStore.getState().handleAgentEvent({
      type: "done",
      session_id: 7,
      run_id: 1,
      final_text: "Готово",
    });
    expect(useRetrStore.getState().streamingBySession[7]).toBeUndefined();
  });

  it("creates sessions and resolves QA warnings / rules", async () => {
    await useRetrStore.getState().openProject("C:/games/TestMod", "russian");
    mocks.retrCreateSession.mockResolvedValue({
      id: 9,
      title: "Сцена 1",
      kind: "main",
      parent_session_id: null,
      batch_job_id: null,
      batch_chunk_id: null,
      driver_kind: "builtin_api",
      profile_id: null,
      model: null,
      external_session_id: null,
      status: "idle",
      tokens_in: 0,
      tokens_out: 0,
      context_used: 0,
      context_limit: 128000,
      created_at: 100,
      updated_at: 100,
    });
    const created = await useRetrStore.getState().createSession("Сцена 1");
    expect(created?.id).toBe(9);
    expect(useRetrStore.getState().activeSessionId).toBe(9);

    mocks.retrResolveQaIssue.mockResolvedValue({
      entry: { ...sampleEntry, qa_status: "ok", qa_issues: [] },
      overview: baseOverview,
    });
    const resolved = await useRetrStore
      .getState()
      .resolveQaIssue(101, "QA_UNTRANSLATED", "ignore", "Интернациональное слово");
    expect(resolved).toBe(true);
    expect(mocks.retrResolveQaIssue).toHaveBeenCalledWith(
      101,
      "QA_UNTRANSLATED",
      "ignore",
      "Интернациональное слово",
    );

    mocks.retrUpsertQaRule.mockResolvedValue({
      rule: null,
      checkpoint_id: 1,
      rules: [
        {
          id: 1,
          qa_code: "QA_UNTRANSLATED",
          scope: "project",
          scope_value: null,
          pattern_type: "regex_orig",
          pattern_value: "^OK$",
          reason: "Международное слово",
          created_by: "user",
          run_id: null,
          enabled: true,
          created_at: 200,
        },
      ],
      overview: baseOverview,
      checkpoints: [],
    });
    const okRule = await useRetrStore.getState().upsertQaRule({
      qa_code: "QA_UNTRANSLATED",
      scope: "project",
      scope_value: null,
      pattern_type: "regex_orig",
      pattern_value: "^OK$",
      reason: "Международное слово",
      enabled: true,
    });
    expect(okRule).toBe(true);
    expect(useRetrStore.getState().qaRules).toHaveLength(1);
  });

  it("prepares project B while A open and opens B with report activity", async () => {
    const projectB: RetrProjectState = {
      ...sampleState,
      game_root: "C:/games/Beta",
      name: "Beta",
    };
    useRetrStore.setState({ project: sampleState, entries: [sampleEntry] });
    mocks.retrOpenProject.mockResolvedValue(projectB);
    const report: TlPrepReport = {
      rpa_processed: 0,
      rpa_skipped: 0,
      rpa_errors: 0,
      rpyc_processed: 1,
      rpyc_skipped: 0,
      rpyc_errors: 0,
      dialogues_added: 1,
      strings_added: 1,
      import_report: {
        files_scanned: 1,
        files_updated: 1,
        entries_inserted: 1,
        entries_updated: 0,
        characters_seeded: 1,
      },
      overview: baseOverview,
      errors: [],
      duration_ms: 1000,
    };
    expect(await useRetrStore.getState().prepareProject("C:/games/Beta", "russian")).toBe(true);
    useRetrStore.getState().handleJobFinished({ job_id: 7, cancelled: false, report });
    await vi.waitFor(() => expect(useRetrStore.getState().project?.name).toBe("Beta"));
    expect(mocks.retrOpenProject).toHaveBeenCalledWith("C:/games/Beta", "russian");
    expect(
      useRetrStore.getState().activityFeed.some((a) => a.text.includes("Конвейер tl завершён")),
    ).toBe(true);
    expect(useUiStore.getState().toasts.some((t) => t.kind === "error")).toBe(false);
  });

  it("keeps active project when user switched A -> C -> A during preparation of B", async () => {
    const projectC: RetrProjectState = {
      ...sampleState,
      game_root: "C:/games/Gamma",
      name: "Gamma",
      target_lang: "spanish",
    };
    useRetrStore.setState({ project: sampleState, entries: [sampleEntry] });
    await useRetrStore.getState().prepareProject("C:/games/Beta", "russian");
    mocks.retrOpenProject.mockResolvedValueOnce(projectC).mockResolvedValueOnce(sampleState);
    await useRetrStore.getState().openProject("C:/games/Gamma", "spanish");
    await useRetrStore.getState().openProject(sampleState.game_root, sampleState.target_lang);
    mocks.retrOpenProject.mockClear();

    useRetrStore.getState().handleJobFinished({ job_id: 7, cancelled: false, report: null });
    await new Promise((r) => setTimeout(r, 10));
    expect(mocks.retrOpenProject).not.toHaveBeenCalled();
    expect(useRetrStore.getState().project?.name).toBe(sampleState.name);
    expect(useUiStore.getState().toasts.some((t) => t.kind === "info")).toBe(true);
  });

  it("surfaces preparation errors in toast and activity feed", async () => {
    useRetrStore.setState({ project: sampleState });
    mocks.retrOpenProject.mockResolvedValue(sampleState);
    await useRetrStore.getState().prepareProject("C:/games/Beta", "russian");
    const report: TlPrepReport = {
      rpa_processed: 0,
      rpa_skipped: 0,
      rpa_errors: 1,
      rpyc_processed: 0,
      rpyc_skipped: 0,
      rpyc_errors: 2,
      dialogues_added: 0,
      strings_added: 0,
      import_report: {
        files_scanned: 1,
        files_updated: 0,
        entries_inserted: 0,
        entries_updated: 0,
        characters_seeded: 0,
      },
      overview: baseOverview,
      errors: ["script.rpyc: bad header", "retr-unrpyc sidecar недоступен"],
      duration_ms: 500,
    };
    useRetrStore.getState().handleJobFinished({ job_id: 7, cancelled: false, report });
    await vi.waitFor(() => {
      const toasts = useUiStore.getState().toasts;
      expect(toasts.some((t) => t.kind === "error" && t.text.includes("RPYC ошибок 2"))).toBe(true);
    });
    await vi.waitFor(() =>
      expect(
        useRetrStore.getState().activityFeed.some((a) => a.text.includes("script.rpyc: bad header")),
      ).toBe(true),
    );
  });

  const importReport = {
    files_scanned: 1,
    files_updated: 1,
    entries_inserted: 3,
    entries_updated: 0,
    characters_seeded: 0,
  };
  const refreshReport = {
    rpa_processed: 0,
    rpa_skipped: 0,
    rpa_errors: 0,
    rpyc_processed: 1,
    rpyc_skipped: 0,
    rpyc_errors: 0,
    dialogues_added: 3,
    strings_added: 0,
    import_report: importReport,
    overview: baseOverview,
    errors: [],
    duration_ms: 1000,
  } as TlPrepReport;

  it("refreshes the open project in place and returns to Workbench", async () => {
    mocks.retrPrepareProject.mockResolvedValue({
      job_id: 7,
      game_root: sampleState.game_root,
      target_lang: sampleState.target_lang,
    });
    mocks.retrProjectState.mockResolvedValue({
      ...sampleState,
      external_modified: [],
      overview: { ...sampleState.overview, total_entries: 777 },
    });
    useRetrStore.setState({
      project: {
        ...sampleState,
        external_modified: ["a.rpy"],
        overview: { ...sampleState.overview, dirty_files_count: 0 },
      },
      uiMode: "workbench",
      drafts: {},
      sessions: [],
      batchJobs: [],
      streamingBySession: {},
    });

    expect(await useRetrStore.getState().refreshFromGame()).toBe(true);
    expect(mocks.retrExportTl).not.toHaveBeenCalled();
    expect(useRetrStore.getState().preparing?.returnToWorkbench).toBe(true);
    mocks.retrOpenProject.mockClear();
    useRetrStore
      .getState()
      .handleJobFinished({ job_id: 7, cancelled: false, report: refreshReport });

    await vi.waitFor(() =>
      expect(useRetrStore.getState().project?.overview.total_entries).toBe(777),
    );
    expect(useRetrStore.getState().project?.external_modified).toEqual([]);
    expect(useRetrStore.getState().uiMode).toBe("workbench");
    expect(mocks.retrOpenProject).not.toHaveBeenCalled();
    expect(useUiStore.getState().toasts.some((t) => t.text.includes("Новых строк: 3"))).toBe(true);
  });

  it("writes pending edits before refresh and refuses while an agent works", async () => {
    const dirty = {
      ...sampleState,
      overview: { ...sampleState.overview, dirty_files_count: 1 },
    };
    useRetrStore.setState({
      project: dirty,
      drafts: {},
      sessions: [],
      batchJobs: [],
      streamingBySession: { 1: { text: "", tools: [], blocks: [] } },
    });
    mocks.retrPrepareProject.mockClear();
    expect(await useRetrStore.getState().refreshFromGame()).toBe(false);
    expect(mocks.retrPrepareProject).not.toHaveBeenCalled();

    useRetrStore.setState({ streamingBySession: {} });
    mocks.retrExportTl.mockResolvedValueOnce({
      report: { files_exported: 1, entries_written: 1 },
      files: [],
      external_modified: [],
      overview: baseOverview,
    });
    expect(await useRetrStore.getState().refreshFromGame()).toBe(true);
    expect(mocks.retrExportTl.mock.invocationCallOrder.at(-1)!).toBeLessThan(
      mocks.retrPrepareProject.mock.invocationCallOrder.at(-1)!,
    );
  });

  it("cancels active preparation and reports cancellation toast", async () => {
    await useRetrStore.getState().prepareProject("C:/games/Beta", "russian");
    await useRetrStore.getState().cancelPrepare();
    expect(mocks.retrCancelJob).toHaveBeenCalledWith(7);
    expect(useRetrStore.getState().preparing?.message).toBe("Отмена…");
    useRetrStore.getState().handleJobFinished({ job_id: 7, cancelled: true, report: null });
    expect(useRetrStore.getState().preparing).toBeNull();
    expect(
      useUiStore.getState().toasts.some(
        (t) => t.kind === "warning" && t.text.includes("Подготовка проекта отменена"),
      ),
    ).toBe(true);
  });

  it("cancels subagent and updates session status to cancelled", async () => {
    const sub: ChatSessionRow = {
      id: 42,
      title: "Subagent",
      kind: "subagent",
      parent_session_id: 1,
      batch_job_id: null,
      batch_chunk_id: null,
      driver_kind: "builtin_api",
      profile_id: null,
      model: "m",
      external_session_id: null,
      status: "running",
      tokens_in: 0,
      tokens_out: 0,
      context_used: 0,
      context_limit: 1000,
      created_at: 0,
      updated_at: 0,
    };
    useRetrStore.setState({
      project: sampleState,
      sessions: [sub],
      streamingBySession: { 42: { text: "partial", tools: [], blocks: [] } },
    });
    mocks.retrListSessions.mockResolvedValue([{ ...sub, status: "cancelled" }]);
    await useRetrStore.getState().cancelAgentTurn(42);
    expect(mocks.retrAgentCancel).toHaveBeenCalledWith(42);
    expect(useRetrStore.getState().streamingBySession[42]).toBeUndefined();
    expect(useRetrStore.getState().sessions.find((s) => s.id === 42)?.status).toBe("cancelled");
  });

  it("ignores stale late response during concurrent openProject switch (R6)", async () => {
    const projectA: RetrProjectState = {
      ...sampleState,
      game_root: "C:/games/SlowA",
      name: "SlowA",
      target_lang: "russian",
    };
    const projectB: RetrProjectState = {
      ...sampleState,
      game_root: "C:/games/FastB",
      name: "FastB",
      target_lang: "spanish",
    };
    let resolveA!: (v: RetrProjectState) => void;
    mocks.retrOpenProject
      .mockImplementationOnce(
        () =>
          new Promise<RetrProjectState>((res) => {
            resolveA = res;
          }),
      )
      .mockResolvedValueOnce(projectB);

    const pA = useRetrStore.getState().openProject("C:/games/SlowA", "russian");
    const pB = useRetrStore.getState().openProject("C:/games/FastB", "spanish");

    expect(await pB).toBe(true);
    expect(useRetrStore.getState().project?.name).toBe("FastB");
    expect(useRetrStore.getState().project?.target_lang).toBe("spanish");

    // Поздний ответ SlowA приходит после FastB и должен быть проигнорирован
    resolveA(projectA);
    expect(await pA).toBe(false);
    expect(useRetrStore.getState().project?.name).toBe("FastB");
    expect(useRetrStore.getState().project?.target_lang).toBe("spanish");
  });
});
