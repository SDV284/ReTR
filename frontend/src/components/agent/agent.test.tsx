import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import type { ChatMessageRow, EntryRow, ProjectOverview, SceneSummary } from "../../api/types";
import { useRetrStore } from "../../store/retr";
import { useUiStore } from "../../store/ui";
import { IssuesPanel } from "../tools/IssuesPanel";
import { MapPanel } from "../tools/MapPanel";
import { AgentTimeline, groupStreamBlocks } from "./AgentTimelineBlocks";
import { DecisionCard } from "./DecisionCard";
import { UserMessage } from "./UserMessage";

const entry = (id: number, over: Partial<EntryRow> = {}): EntryRow => ({
  id,
  file_id: 1,
  order_index: id - 1,
  tl_id: null,
  block_kind: "dialogue",
  scene_label: "rooftop",
  speaker_tag: "m",
  original_text: `Line ${id}`,
  current_text: "",
  rev: 1,
  context: null,
  review_status: "untranslated",
  qa_status: "ok",
  qa_issues: [],
  bookmarked: false,
  updated_at: 0,
  pending_staged: [
    {
      id: 100 + id,
      entry_id: id,
      run_id: 1,
      base_rev: 1,
      is_stale: false,
      proposed_text: `Реплика ${id}`,
      reason: null,
      qa_status: "ok",
      qa_issues: [],
      state: "pending",
      created_at: 0,
    },
  ],
  ...over,
});

const progress = { staged: 5, untranslated: 2, draft: 1, approved: 2 };

function openProject(over: Partial<ProjectOverview> = {}) {
  useRetrStore.setState({
    project: {
      game_root: "C:/g",
      name: "G",
      target_lang: "russian",
      available_langs: [],
      has_game_dir: true,
      needs_prepare: false,
      files: [
        {
          id: 1,
          rel_tl_path: "script.rpy",
          source_rpy_path: null,
          disk_sha256: "x",
          dirty_export: false,
          total_entries: 10,
          untranslated_count: 2,
          pending_staged_count: 5,
          qa_issue_count: 1,
          progress,
        },
      ],
      checkpoints: [],
      external_modified: [],
      overview: { progress, pending_staged_count: 5, ...over } as ProjectOverview,
    },
    bulkActionBusy: false,
    stagedPreview: [entry(1), entry(2)],
  });
}

beforeEach(() => {
  useUiStore.setState({ toasts: [] });
  openProject();
});

describe("DecisionCard", () => {
  it("approves in one go only the replies that are on the screen", () => {
    const acceptScope = vi.fn().mockResolvedValue(true);
    useRetrStore.setState({ acceptScope });
    render(<DecisionCard />);
    expect(screen.getByTestId("staged-total-count")).toHaveTextContent("5 реплик ждут решения");
    const all = screen.getByTestId("agent-approve-all-btn");
    expect(all).toHaveTextContent("Утвердить эти 2");
    fireEvent.click(all);
    expect(acceptScope).toHaveBeenCalledWith(
      { kind: "staged_ids", staged_ids: [101, 102] },
      true,
      true,
    );
    expect(screen.getByText("Ещё 3 реплики")).toBeInTheDocument();
  });

  it("shows doubts on collapsed replies and leaves them out of the bulk approval", () => {
    const acceptScope = vi.fn().mockResolvedValue(true);
    const staged = (id: number, over: Partial<EntryRow["pending_staged"][number]>) =>
      entry(id, { pending_staged: [{ ...entry(id).pending_staged[0], ...over }] });
    const broken = staged(2, {
      qa_status: "error",
      qa_issues: [
        { code: "QA_VAR_MISMATCH", severity: "error", message: "Несовпадение интерполяций" },
      ],
    });
    const doubtful = staged(3, {
      qa_status: "warning",
      qa_issues: [
        { code: "QA_GLOSSARY_MISS", severity: "warning", message: "Нет термина `клуб`" },
      ],
    });
    const stale = staged(4, { is_stale: true });
    const variants = entry(5, {
      pending_staged: [entry(5).pending_staged[0], { ...entry(5).pending_staged[0], id: 205 }],
    });
    useRetrStore.setState({
      acceptScope,
      stagedPreview: [entry(1), broken, doubtful, stale, variants],
    });
    render(<DecisionCard />);
    expect(screen.getByText("Ошибка: несовпадение интерполяций")).toBeInTheDocument();
    expect(screen.getByText("Нет термина «клуб»")).toBeInTheDocument();
    expect(screen.getByText("устарело")).toBeInTheDocument();
    expect(screen.getByText("вариантов: 2")).toBeInTheDocument();

    const button = screen.getByTestId("agent-approve-all-btn");
    expect(button).toHaveTextContent("Утвердить без замечаний, 1");
    fireEvent.click(button);
    expect(acceptScope).toHaveBeenCalledWith({ kind: "staged_ids", staged_ids: [101] }, true, true);
  });

  it("has no bulk approval when every reply needs a look", () => {
    const stale = entry(1);
    stale.pending_staged[0].is_stale = true;
    useRetrStore.setState({ stagedPreview: [stale] });
    render(<DecisionCard />);
    expect(screen.queryByTestId("agent-approve-all-btn")).toBeNull();
    expect(screen.getByRole("button", { name: "Утвердить" })).toBeEnabled();
  });

  it("approves an edited reply and rejects another one", async () => {
    const acceptSingle = vi.fn().mockResolvedValue(true);
    const rejectScope = vi.fn().mockResolvedValue(true);
    useRetrStore.setState({ acceptSingle, rejectScope });
    render(<DecisionCard />);
    fireEvent.click(screen.getByRole("button", { name: "Изменить" }));
    fireEvent.change(screen.getByLabelText("Перевод"), { target: { value: "Своё" } });
    fireEvent.click(screen.getByRole("button", { name: "Утвердить" }));
    await waitFor(() => expect(acceptSingle).toHaveBeenCalledWith(101, "Своё", true));

    fireEvent.click(screen.getByText("Реплика 2"));
    fireEvent.click(screen.getByRole("button", { name: "Отклонить" }));
    await waitFor(() =>
      expect(rejectScope).toHaveBeenCalledWith({ kind: "staged_id", staged_id: 102 }),
    );
  });
});

describe("UserMessage", () => {
  it("shows what a deletion erases and keeps the proposals unless asked", async () => {
    const deleteChatMessage = vi.fn().mockResolvedValue(true);
    useRetrStore.setState({
      deleteChatMessage,
      previewMessageRewind: vi.fn().mockResolvedValue({
        deleted_messages_count: 4,
        pending_staged_count: 3,
        affected_run_ids: [],
      }),
    });
    const message = { id: 7, session_id: 1, role: "user", content: "Привет" } as ChatMessageRow;
    render(<UserMessage message={message} editable />);
    fireEvent.click(screen.getByTestId("msg-delete-btn-7"));
    const box = await screen.findByTestId("msg-edit-box-7");
    expect(box).toHaveTextContent("сотрётся сообщений: 3");
    expect(box).toHaveTextContent("Предложения после него: 3");
    fireEvent.click(screen.getByTestId("msg-delete-confirm-7"));
    await waitFor(() => expect(deleteChatMessage).toHaveBeenCalledWith(1, 7, false));
  });
});

describe("MapPanel", () => {
  it("marks every label by what needs attention and opens it in the editor", async () => {
    const scene = (label: string | null, p: Partial<typeof progress>, qa = 0) =>
      ({
        file_id: 1,
        rel_tl_path: "script.rpy",
        scene_label: label,
        qa_issue_count: qa,
        progress: { staged: 0, untranslated: 0, draft: 0, approved: 0, ...p },
      }) as SceneSummary;
    const selectFile = vi.fn().mockResolvedValue(undefined);
    useRetrStore.setState({
      loadScenes: vi.fn().mockResolvedValue(undefined),
      setUiMode: vi.fn(),
      selectFile,
      scenes: [
        scene("rooftop", { staged: 1, untranslated: 4 }, 2),
        scene("start", { untranslated: 1, approved: 9 }),
        scene("end", { draft: 1, approved: 3 }),
        scene(null, { approved: 2 }),
      ],
    });
    render(<MapPanel />);
    const mark = (name: RegExp) =>
      screen.getByRole("button", { name }).querySelector("i")?.className ?? "";
    expect(mark(/^rooftop: ждут решения 1/)).toContain("is-staged");
    expect(mark(/^start/)).toContain("is-empty");
    expect(mark(/^end/)).toContain("is-draft");
    expect(mark(/^Вне меток/)).toContain("is-approved");
    fireEvent.click(screen.getByRole("button", { name: /^Вне меток/ }));
    await waitFor(() => expect(selectFile).toHaveBeenCalledWith(1, null));
  });
});

describe("IssuesPanel", () => {
  it("lets a warning be muted for the file, but an error only be opened", () => {
    const upsertQaRule = vi.fn().mockResolvedValue(true);
    const issue = (code: string, severity: "warning" | "error", message: string) => ({
      code,
      severity,
      message,
    });
    useRetrStore.setState({
      loadQaEntries: vi.fn().mockResolvedValue(undefined),
      loadQaRules: vi.fn().mockResolvedValue(undefined),
      upsertQaRule,
      qaRules: [],
      qaEntries: [
        entry(1, { qa_issues: [issue("QA_LENGTH_OVERFLOW", "warning", "Слишком длинно")] }),
        entry(2, { qa_issues: [issue("QA_TAG_MISMATCH", "error", "Потерян тег")] }),
      ],
    });
    render(<IssuesPanel />);
    fireEvent.click(screen.getByText("Потерян тег"));
    expect(screen.getByRole("button", { name: "Открыть реплику" })).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "Всё верно" })).toBeNull();
    fireEvent.click(screen.getByText("Слишком длинно"));
    fireEvent.click(screen.getByRole("button", { name: "В этом файле" }));
    expect(upsertQaRule).toHaveBeenCalledWith(
      expect.objectContaining({
        qa_code: "QA_LENGTH_OVERFLOW",
        scope: "file",
        scope_value: "script.rpy",
        pattern_type: "always",
      }),
    );
  });
});

describe("work log", () => {
  it("opens a step and goes to a proposed reply", () => {
    const jumpToEntry = vi.fn();
    useRetrStore.setState({ jumpToEntry });
    const blocks = groupStreamBlocks([
      { type: "reasoning", text: "Думаю", ms: 12_400 },
      {
        type: "tool",
        id: "a",
        name: "stage_edits",
        ok: true,
        summary: "ok",
        ms: 900,
        info: {
          file: "script.rpy",
          count: 1,
          rows: [{ entry_id: 5, file_id: 1, n: 5, original: "Again.", text: "Опять." }],
        },
      },
      { type: "text", text: "Готово." },
    ]);
    render(<AgentTimeline segments={blocks} durationMs={13_300} />);
    fireEvent.click(screen.getByTestId("agent-steps-summary"));
    expect(screen.getByTestId("agent-reasoning-block")).toHaveTextContent("12 с");
    const step = screen.getByRole("button", { name: /Предложил перевод/ });
    expect(step).toHaveTextContent("1 реплика, script.rpy");
    expect(step).toHaveTextContent("0,9 с");
    fireEvent.click(step);
    fireEvent.click(screen.getByRole("button", { name: /Опять/ }));
    expect(jumpToEntry).toHaveBeenCalledWith(1, 5, "all");
  });
});
