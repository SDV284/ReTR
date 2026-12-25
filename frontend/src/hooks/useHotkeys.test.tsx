import { beforeEach, describe, expect, it, vi } from "vitest";
import { render } from "@testing-library/react";
import { useRetrStore } from "../store/retr";
import { useHotkeys } from "./useHotkeys";

vi.mock("../api/ipc", () => ({
  IpcError: class IpcError extends Error {
    readonly code: string;
    constructor(code: string, message: string) {
      super(message);
      this.name = "IpcError";
      this.code = code;
    }
  },
  api: {
    retrExportTl: vi.fn(),
    retrGetBible: vi.fn(async () => ({
      style_rules_md: "",
      write_policy: "checkpoint",
      characters: [],
      glossary: [],
    })),
  },
}));

import { api } from "../api/ipc";

function Harness() {
  useHotkeys();
  return null;
}

function pressKey(init: KeyboardEventInit): void {
  window.dispatchEvent(new KeyboardEvent("keydown", { bubbles: true, cancelable: true, ...init }));
}

describe("useHotkeys (layout-independent via e.code)", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    useRetrStore.setState({
      uiMode: "agent",
      startScreenMode: "auto",
      bibleDrawerOpen: false,
      settingsOpen: false,
      project: {
        game_root: "/game",
        name: "Demo",
        target_lang: "russian",
        available_langs: ["russian"],
        has_game_dir: true,
        needs_prepare: false,
        overview: {
          source_lang: "english",
          target_lang: "russian",
          files_count: 1,
          dirty_files_count: 1,
          total_entries: 1,
          untranslated_count: 0,
          draft_count: 1,
          ai_reviewed_count: 0,
          approved_count: 0,
          pending_staged_count: 0,
          conflict_staged_count: 0,
          qa_warning_count: 0,
          qa_error_count: 0,
          characters_count: 0,
          glossary_count: 0,
          progress: { staged: 0, untranslated: 0, draft: 1, approved: 0 },
        },
        files: [],
        checkpoints: [],
        external_modified: [],
      },
    });
  });

  it("Ctrl+Shift+E toggles Agent <-> Workbench (EN and RU layouts)", () => {
    render(<Harness />);
    pressKey({ ctrlKey: true, shiftKey: true, code: "KeyE", key: "E" });
    expect(useRetrStore.getState().uiMode).toBe("workbench");
    // Русская раскладка: физическая KeyE отправляет key="У"
    pressKey({ ctrlKey: true, shiftKey: true, code: "KeyE", key: "У" });
    expect(useRetrStore.getState().uiMode).toBe("agent");
  });

  it("Ctrl+S exports dirty files to game/tl/ even in Russian layout", async () => {
    vi.mocked(api.retrExportTl).mockResolvedValue({
      report: { files_exported: 1, entries_written: 1 },
      overview: useRetrStore.getState().project!.overview,
      files: [],
      external_modified: [],
    });
    render(<Harness />);
    pressKey({ ctrlKey: true, code: "KeyS", key: "ы" });
    await vi.waitFor(() => expect(api.retrExportTl).toHaveBeenCalledWith(false));
  });

  it("Ctrl+, opens the last settings section and goes back, Ctrl+B toggles the Bible in RU layout", () => {
    useRetrStore.setState({ settingsTab: "agent" });
    render(<Harness />);
    pressKey({ ctrlKey: true, code: "Comma", key: "б" });
    expect(useRetrStore.getState()).toMatchObject({ settingsOpen: true, settingsTab: "agent" });
    pressKey({ ctrlKey: true, code: "Comma", key: "б" });
    expect(useRetrStore.getState().settingsOpen).toBe(false);
    // В «Агенте» Библия живёт в панели справа, в «Редакторе» пока открывается целиком.
    useRetrStore.setState({ uiMode: "agent", agentTool: null });
    pressKey({ ctrlKey: true, code: "KeyB", key: "и" });
    expect(useRetrStore.getState().agentTool).toBe("bible");
    pressKey({ ctrlKey: true, code: "KeyB", key: "и" });
    expect(useRetrStore.getState().agentTool).toBeNull();
    useRetrStore.setState({ uiMode: "workbench" });
    pressKey({ ctrlKey: true, code: "KeyB", key: "и" });
    expect(useRetrStore.getState().bibleDrawerOpen).toBe(true);
  });

  it("Ctrl+L toggles the Workbench right chat panel in RU layout", () => {
    useRetrStore.setState({ uiMode: "workbench", inspectorOpen: true, rightPanelTab: "chat" });
    render(<Harness />);
    pressKey({ ctrlKey: true, code: "KeyL", key: "д" });
    expect(useRetrStore.getState().inspectorOpen).toBe(false);
    pressKey({ ctrlKey: true, code: "KeyL", key: "д" });
    expect(useRetrStore.getState().inspectorOpen).toBe(true);
    expect(useRetrStore.getState().rightPanelTab).toBe("chat");
  });

  it("Ctrl+K toggles inline edit bar for selected Workbench entry in RU layout", () => {
    useRetrStore.setState({
      uiMode: "workbench",
      selectedEntryId: 42,
      inlineEditEntryId: null,
    });
    render(<Harness />);
    pressKey({ ctrlKey: true, code: "KeyK", key: "л" });
    expect(useRetrStore.getState().inlineEditEntryId).toBe(42);
    pressKey({ ctrlKey: true, code: "KeyK", key: "л" });
    expect(useRetrStore.getState().inlineEditEntryId).toBeNull();
  });

  it("blocks editor and workspace hotkeys on Start screen while keeping Ctrl+,", () => {
    useRetrStore.setState({
      uiMode: "workbench",
      startScreenMode: "open",
      selectedEntryId: 42,
      inlineEditEntryId: null,
      inspectorOpen: true,
      rightPanelTab: "chat",
    });
    render(<Harness />);
    pressKey({ ctrlKey: true, code: "KeyS", key: "s" });
    pressKey({ ctrlKey: true, code: "KeyB", key: "b" });
    pressKey({ ctrlKey: true, code: "KeyL", key: "l" });
    pressKey({ ctrlKey: true, code: "KeyK", key: "k" });

    expect(useRetrStore.getState().uiMode).toBe("workbench");
    expect(api.retrExportTl).not.toHaveBeenCalled();
    expect(useRetrStore.getState().bibleDrawerOpen).toBe(false);
    expect(useRetrStore.getState().inspectorOpen).toBe(true);
    expect(useRetrStore.getState().inlineEditEntryId).toBeNull();

    pressKey({ ctrlKey: true, code: "Comma", key: "," });
    expect(useRetrStore.getState().settingsOpen).toBe(true);

    // Ctrl+Shift+E с «Главной» возвращает на последний экран
    pressKey({ ctrlKey: true, shiftKey: true, code: "KeyE", key: "E" });
    expect(useRetrStore.getState()).toMatchObject({
      settingsOpen: false,
      startScreenMode: "closed",
      uiMode: "workbench",
    });
  });

  it("does not enter Workbench via Ctrl+Shift+E when working without a project", () => {
    useRetrStore.setState({
      uiMode: "agent",
      startScreenMode: "closed",
      project: null,
    });
    render(<Harness />);
    pressKey({ ctrlKey: true, shiftKey: true, code: "KeyE", key: "E" });
    expect(useRetrStore.getState().uiMode).toBe("agent");
  });
});
