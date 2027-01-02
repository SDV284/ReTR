import { afterAll, beforeEach, describe, expect, it, vi } from "vitest";
import { useRetrStore } from "./retr";
import { loadPanels } from "./panels";

const s = () => useRetrStore.getState();

describe("side panels", () => {
  beforeEach(() => {
    // В новых Node встроенный localStorage перекрывает тот, что даёт jsdom, и он пустой.
    const kept = new Map<string, string>();
    vi.stubGlobal("localStorage", {
      getItem: (key: string) => kept.get(key) ?? null,
      setItem: (key: string, value: string) => void kept.set(key, value),
    });
    useRetrStore.setState({ uiMode: "agent", bibleDrawerOpen: false, ...loadPanels() });
  });

  afterAll(() => void vi.unstubAllGlobals());

  it("the left is open and the right is closed on the very first launch and with damaged storage", () => {
    expect(loadPanels()).toMatchObject({
      sidebarCollapsed: false,
      agentTool: null,
      editorTool: null,
    });
    for (const bad of [
      "{",
      "null",
      '{"agentTool":"chat","lastEditorTool":5,"sidebarCollapsed":"no"}',
    ]) {
      localStorage.setItem("retr.panels", bad);
      expect(loadPanels()).toEqual({
        sidebarCollapsed: false,
        agentTool: null,
        editorTool: null,
        lastAgentTool: "bible",
        lastEditorTool: "bible",
      });
    }
  });

  it("comes back after a restart the way it was left", () => {
    s().toggleSidebarCollapsed();
    s().setAgentTool("map");
    s().setEditorTool("chat");
    s().setEditorTool(null);
    expect(loadPanels()).toEqual({
      sidebarCollapsed: true,
      agentTool: "map",
      editorTool: null,
      lastAgentTool: "map",
      lastEditorTool: "chat",
    });
  });

  it("the title bar button closes the panel and brings back the last one on each screen", () => {
    s().setAgentTool("map");
    s().toggleToolPanel();
    expect(s().agentTool).toBeNull();
    s().toggleToolPanel();
    expect(s().agentTool).toBe("map");

    useRetrStore.setState({ uiMode: "workbench" });
    s().toggleToolPanel();
    expect(s()).toMatchObject({ agentTool: "map", editorTool: "bible" });
  });

  it("leaves the full-screen Bible before showing the panel, and only if allowed", async () => {
    const leaveBible = s().leaveBible;
    const leave = vi.fn().mockResolvedValue(false);
    useRetrStore.setState({ bibleDrawerOpen: true, leaveBible: leave });
    s().toggleToolPanel();
    await Promise.resolve();
    expect(s().agentTool).toBeNull();
    leave.mockResolvedValue(true);
    s().toggleToolPanel();
    await vi.waitFor(() => expect(s().agentTool).toBe("bible"));
    useRetrStore.setState({ leaveBible });
  });
});
