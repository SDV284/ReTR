/** Инструмент в панели справа от чата «Агента». */
export type AgentTool = "bible" | "map" | "subagents" | "issues";
/** Инструмент в панели справа от таблицы «Редактора». */
export type EditorTool = "bible" | "chat" | "issues" | "history";

export const AGENT_TOOLS: ReadonlyArray<AgentTool> = ["bible", "map", "subagents", "issues"];
export const EDITOR_TOOLS: ReadonlyArray<EditorTool> = ["bible", "chat", "issues", "history"];

export interface Panels {
  /** Левая панель с проектами свёрнута. */
  sidebarCollapsed: boolean;
  /** Открытая панель «Агента», `null` — закрыта. */
  agentTool: AgentTool | null;
  editorTool: EditorTool | null;
  /** Какую панель вернёт кнопка в верхней строке. */
  lastAgentTool: AgentTool;
  lastEditorTool: EditorTool;
}

const KEY = "retr.panels";

/** Панели, какими их оставили в прошлый раз. При первом запуске левая раскрыта, правая закрыта. */
export function loadPanels(): Panels {
  let saved: Partial<Record<keyof Panels, unknown>> = {};
  try {
    saved = JSON.parse(localStorage.getItem(KEY) ?? "{}") ?? {};
  } catch {
    // Хранилище недоступно или испорчено: берём вид первого запуска.
  }
  const agent = (v: unknown) => AGENT_TOOLS.find((id) => id === v) ?? null;
  const editor = (v: unknown) => EDITOR_TOOLS.find((id) => id === v) ?? null;
  return {
    sidebarCollapsed: saved.sidebarCollapsed === true,
    agentTool: agent(saved.agentTool),
    editorTool: editor(saved.editorTool),
    lastAgentTool: agent(saved.lastAgentTool) ?? "bible",
    lastEditorTool: editor(saved.lastEditorTool) ?? "bible",
  };
}

export function savePanels(s: Panels): void {
  const { sidebarCollapsed, agentTool, editorTool, lastAgentTool, lastEditorTool } = s;
  try {
    localStorage.setItem(
      KEY,
      JSON.stringify({ sidebarCollapsed, agentTool, editorTool, lastAgentTool, lastEditorTool }),
    );
  } catch {
    // Не запомнится, но работе это не мешает.
  }
}
