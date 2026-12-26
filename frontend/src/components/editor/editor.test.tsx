import { act, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type {
  EntryRow,
  FileSummary,
  LineProgress,
  ProjectOverview,
  SceneSummary,
  StagedEditRow,
} from "../../api/types";
import { useRetrStore } from "../../store/retr";
import { useSettingsStore } from "../../store/settings";
import { EditorView } from "./EditorView";
import { LabelRuler } from "./LabelRuler";

const proposal = (id: number, text: string): StagedEditRow => ({
  id,
  entry_id: 0,
  run_id: 1,
  base_rev: 1,
  is_stale: false,
  proposed_text: text,
  reason: null,
  qa_status: "ok",
  qa_issues: [],
  state: "pending",
  created_at: 0,
});

const entry = (id: number, over: Partial<EntryRow> = {}): EntryRow => ({
  id,
  file_id: 1,
  order_index: id - 1,
  tl_id: null,
  block_kind: "dialogue",
  scene_label: "start",
  speaker_tag: null,
  original_text: `Line ${id}`,
  current_text: `Реплика ${id}`,
  rev: 1,
  context: null,
  review_status: "draft",
  qa_status: "ok",
  qa_issues: [],
  bookmarked: false,
  updated_at: 0,
  pending_staged: [],
  ...over,
});

const progress: LineProgress = { staged: 1, untranslated: 0, draft: 2, approved: 1 };
const file: FileSummary = {
  id: 1,
  rel_tl_path: "script.rpy",
  source_rpy_path: null,
  disk_sha256: "x",
  dirty_export: false,
  total_entries: 4,
  untranslated_count: 0,
  pending_staged_count: 1,
  qa_issue_count: 0,
  progress,
};

function openEditor(entries: EntryRow[]) {
  const scope = {
    projectKey: "c:/g::russian",
    fileId: 1,
    sceneLabel: undefined,
    filterPreset: "all" as const,
    searchQuery: "",
  };
  useRetrStore.setState({
    uiMode: "workbench",
    project: {
      game_root: "C:/g",
      name: "G",
      target_lang: "russian",
      available_langs: [],
      has_game_dir: true,
      needs_prepare: false,
      files: [file],
      checkpoints: [],
      external_modified: [],
      overview: { progress } as ProjectOverview,
    },
    selectedFileId: 1,
    selectedSceneLabel: undefined,
    filterPreset: "all",
    searchQuery: "",
    entries,
    loadedEntriesScope: scope,
    entriesLoading: false,
    entriesError: null,
    selectedEntryId: null,
    drafts: {},
    candidateIndex: {},
    inlineEditEntryId: null,
    lastExportSkipped: [],
    scenes: [],
    loadScenes: vi.fn().mockResolvedValue(undefined),
    selectEntry: async (id) => useRetrStore.setState({ selectedEntryId: id, tmMatch: null }),
  });
}

const selected = () => useRetrStore.getState().selectedEntryId;
const list = () => screen.getByRole("region", { name: "Реплики" });

beforeEach(() => {
  // В jsdom у элементов нет размеров, а список рисует только видимые строки.
  for (const prop of ["offsetHeight", "offsetWidth", "clientHeight"] as const) {
    vi.spyOn(HTMLElement.prototype, prop, "get").mockReturnValue(600);
  }
});
afterEach(() => vi.restoreAllMocks());

describe("EditorView", () => {
  it("selects the first reply and moves through the list from the keyboard", async () => {
    openEditor([entry(1), entry(2), entry(3)]);
    render(<EditorView />);
    await waitFor(() => expect(selected()).toBe(1));
    fireEvent.keyDown(list(), { key: "ArrowDown" });
    expect(selected()).toBe(2);
    fireEvent.keyDown(list(), { key: "Enter" });
    expect(screen.getByLabelText("Перевод реплики #2")).toHaveFocus();
  });

  it("approves typed text and goes to the next reply that needs a decision", async () => {
    const commitDraft = vi.fn(async (id: number) => {
      useRetrStore.setState((s) => ({
        drafts: {},
        entries: s.entries.map((e) => (e.id === id ? { ...e, review_status: "approved" } : e)),
      }));
      return true;
    });
    openEditor([entry(1), entry(2, { review_status: "approved" }), entry(3)]);
    useRetrStore.setState({ commitDraft });
    render(<EditorView />);
    const field = await screen.findByLabelText("Перевод реплики #1");
    fireEvent.change(field, { target: { value: "Своё" } });
    fireEvent.keyDown(field, { key: "Enter", ctrlKey: true, shiftKey: true });
    expect(commitDraft).toHaveBeenCalledWith(1, "approved");
    // Реплика 2 уже утверждена, поэтому сразу третья.
    await waitFor(() => expect(selected()).toBe(3));
  });

  it("saves typed text when another reply is selected and drops it on Escape", async () => {
    const commitDraft = vi.fn().mockResolvedValue(true);
    openEditor([entry(1), entry(2)]);
    useRetrStore.setState({ commitDraft });
    render(<EditorView />);
    const field = await screen.findByLabelText("Перевод реплики #1");
    fireEvent.change(field, { target: { value: "Черновик" } });
    fireEvent.click(screen.getByText("Реплика 2"));
    await waitFor(() => expect(commitDraft).toHaveBeenCalledWith(1));

    const second = await screen.findByLabelText("Перевод реплики #2");
    fireEvent.change(second, { target: { value: "Ошибка" } });
    fireEvent.keyDown(second, { key: "Escape" });
    expect(useRetrStore.getState().drafts[2]).toBeUndefined();
  });

  it("keeps the place in the list when a decided reply leaves it", async () => {
    openEditor([1, 2, 3].map((id) => entry(id, { pending_staged: [proposal(10 + id, "П")] })));
    render(<EditorView />);
    await waitFor(() => expect(selected()).toBe(1));
    act(() => useRetrStore.setState({ selectedEntryId: 2 }));
    act(() =>
      useRetrStore.setState((s) => ({ entries: s.entries.filter((e) => e.id !== 2) })),
    );
    await waitFor(() => expect(selected()).toBe(3));
  });

  it("shows empty lines of a nearly done file and leads from one to the next", async () => {
    const empty = { review_status: "untranslated", current_text: "" } as const;
    openEditor([entry(1), entry(2, empty), entry(3), entry(4, empty)]);
    useRetrStore.setState((s) => ({
      project: {
        ...s.project!,
        files: [{ ...file, progress: { staged: 0, untranslated: 2, draft: 98, approved: 0 } }],
      },
    }));
    const { container } = render(<EditorView />);
    await waitFor(() => expect(selected()).toBe(1));
    expect(container.querySelector(".list-wrap")).toHaveClass("is-rare");
    const next = screen.getByRole("button", { name: "К следующей пустой" });
    for (const id of [2, 4, 2]) {
      fireEvent.click(next);
      expect(selected()).toBe(id);
    }
    act(() => useRetrStore.setState((s) => ({ entries: s.entries.filter((e) => e.current_text) })));
    expect(screen.queryByRole("button", { name: "К следующей пустой" })).toBeNull();
  });

  it("lays the list out as chosen in the settings", async () => {
    openEditor([entry(1)]);
    const { container } = render(<EditorView />);
    await waitFor(() => expect(selected()).toBe(1));
    const wrap = container.querySelector(".list-wrap")!;
    const choose = (over: object) =>
      act(() => useSettingsStore.setState({ settings: over as never }));
    expect(wrap).not.toHaveClass("is-axis-left");
    choose({ editor_original: "left", editor_axis: "left" });
    expect(wrap).toHaveClass("is-axis-left");
    choose({ editor_original: "left", editor_axis: "middle" });
    expect(wrap).toHaveClass("is-left-text");
    choose({ editor_original: "axis", editor_axis: "left" });
    expect(wrap.className.trim()).toBe("list-wrap");
    choose(null as never);
  });

  it("shows the whole translated name and the original one", async () => {
    const card = { tag: "g1", original_name: "Guard 1", translated_name: "Охранник 1" };
    openEditor([entry(1, { speaker_tag: "g1" }), entry(2, { speaker_tag: "g1" })]);
    useRetrStore.setState({ bible: { characters: [card] } as never });
    render(<EditorView />);
    expect(await screen.findByText("Guard 1")).toBeVisible();
    const names = screen.getAllByTitle("Охранник 1 (Guard 1), тег g1");
    expect(names.map((n) => n.textContent)).toEqual(["Охранник 1Guard 1", "Охранник 1"]);
    useRetrStore.setState({ bible: null });
  });

  it("marks the decision on the axis only when animations are on", async () => {
    vi.stubGlobal("matchMedia", () => ({ matches: false }));
    const stub = { onfinish: null, oncancel: null, cancel: vi.fn(), playState: "finished" };
    HTMLElement.prototype.animate = vi.fn(() => stub as unknown as Animation);
    const row = (id: number) => document.querySelector(`[data-entry-id="${id}"]`);
    const decide = (id: number, review_status: "approved" | "draft") =>
      act(async () =>
        useRetrStore.setState((s) => ({
          entries: s.entries.map((e) =>
            e.id === id ? { ...e, review_status, pending_staged: [] } : e,
          ),
        })),
      );
    try {
      document.documentElement.dataset.motion = "on";
      openEditor([1, 2, 3].map((id) => entry(id, { pending_staged: [proposal(10 + id, "П")] })));
      render(<EditorView />);
      await waitFor(() => expect(selected()).toBe(1));
      expect(document.querySelector("[data-change]")).toBeNull();
      await decide(1, "approved");
      expect(row(1)).toHaveAttribute("data-change", "approve");
      // Выбрали следующую: строка перерисована обычной, а движение на ней продолжается.
      await act(async () => useRetrStore.setState({ selectedEntryId: 2 }));
      expect(row(1)).toHaveAttribute("data-change", "approve");
      await decide(2, "draft");
      expect(row(2)).toHaveAttribute("data-change", "settle");

      document.documentElement.dataset.motion = "off";
      await decide(3, "approved");
      expect(row(3)).not.toHaveAttribute("data-change");
    } finally {
      delete (HTMLElement.prototype as Partial<HTMLElement>).animate;
      delete document.documentElement.dataset.motion;
      vi.unstubAllGlobals();
    }
  });

  it("never hides typed text behind a proposal", async () => {
    openEditor([
      entry(1, {
        current_text: "",
        review_status: "untranslated",
        pending_staged: [proposal(11, "От агента"), proposal(12, "Иначе")],
      }),
    ]);
    render(<EditorView />);
    await waitFor(() => expect(screen.getByTestId("staged-diff-1")).toHaveTextContent("От агента"));
    fireEvent.click(screen.getByRole("button", { name: "Предыдущий вариант" }));
    expect(screen.getByTestId("staged-diff-1")).toHaveTextContent("Иначе");

    act(() => useRetrStore.setState({ drafts: { 1: "Набрано руками" } }));
    expect(screen.getByLabelText("Перевод реплики #1")).toHaveValue("Набрано руками");
    expect(screen.queryByTestId("staged-diff-1")).toBeNull();
    expect(screen.getByTestId("staged-stale-1")).toHaveTextContent("Есть предложение агента");
  });
});

describe("LabelRuler", () => {
  const scene = (label: string | null, total: number): SceneSummary => ({
    file_id: 1,
    rel_tl_path: "script.rpy",
    scene_label: label,
    total_entries: total,
    untranslated_count: 0,
    pending_staged_count: 0,
    qa_issue_count: 0,
    progress: { staged: 0, untranslated: 0, draft: 0, approved: total },
  });

  it("selects a label and returns to the whole file on the second click", () => {
    const selectFile = vi.fn(async (_file: number | null, label?: string | null) =>
      useRetrStore.setState({ selectedSceneLabel: label }),
    );
    openEditor([]);
    useRetrStore.setState({ selectFile, scenes: [scene("start", 10), scene(null, 6)] });
    render(<LabelRuler fileId={1} />);
    fireEvent.click(screen.getByRole("button", { name: /Вне меток/ }));
    expect(selectFile).toHaveBeenLastCalledWith(1, null);
    fireEvent.click(screen.getByRole("button", { name: /Вне меток/ }));
    expect(selectFile).toHaveBeenLastCalledWith(1, undefined);
  });

  it("offers a searchable list when the names would not fit", () => {
    const selectFile = vi.fn().mockResolvedValue(undefined);
    openEditor([]);
    useRetrStore.setState({
      selectFile,
      scenes: Array.from({ length: 20 }, (_, i) => scene(`scene_${i}`, 5)),
    });
    render(<LabelRuler fileId={1} />);
    fireEvent.click(screen.getByRole("button", { name: "Весь файл" }));
    fireEvent.change(screen.getByLabelText("Найти метку"), { target: { value: "_17" } });
    fireEvent.keyDown(screen.getByLabelText("Найти метку"), { key: "Enter" });
    expect(selectFile).toHaveBeenCalledWith(1, "scene_17");
  });

  it("shows a file without labels as one piece", () => {
    openEditor([]);
    useRetrStore.setState({ scenes: [scene(null, 4)] });
    render(<LabelRuler fileId={1} />);
    expect(screen.getByText("меток нет, 4 реплики")).toBeInTheDocument();
  });
});
