import { type ReactNode, useMemo, useRef } from "react";
import { useSlidingMark } from "../../motion/motion";
import { type AgentTool, type EditorTool, useRetrStore } from "../../store/retr";
import { partitionSubagents, SubagentsList } from "../agent/SubagentsList";
import {
  IconAlert,
  IconBook,
  IconChat,
  IconClose,
  IconExpand,
  IconHistory,
  IconMap,
  IconSubagents,
} from "../common/Icons";
import { BiblePanel } from "./BiblePanel";
import { ChatPanel } from "./ChatPanel";
import { HistoryPanel } from "./HistoryPanel";
import { IssuesPanel } from "./IssuesPanel";
import { MapPanel } from "./MapPanel";

type ToolId = AgentTool | EditorTool;

const TOOLS: Record<ToolId, { label: string; icon: ReactNode; panel: () => ReactNode }> = {
  bible: { label: "Библия", icon: <IconBook size={18} />, panel: () => <BiblePanel /> },
  map: { label: "Карта", icon: <IconMap size={18} />, panel: () => <MapPanel /> },
  subagents: {
    label: "Субагенты",
    icon: <IconSubagents size={18} />,
    panel: () => <SubagentsPanel />,
  },
  chat: { label: "Чат", icon: <IconChat size={18} />, panel: () => <ChatPanel /> },
  issues: { label: "Замечания", icon: <IconAlert size={18} />, panel: () => <IssuesPanel /> },
  history: { label: "История", icon: <IconHistory size={18} />, panel: () => <HistoryPanel /> },
};

const AGENT_TOOLS: ReadonlyArray<AgentTool> = ["bible", "map", "subagents", "issues"];
const EDITOR_TOOLS: ReadonlyArray<EditorTool> = ["bible", "chat", "issues", "history"];

function SubagentsPanel() {
  const selectSession = useRetrStore((s) => s.selectSession);
  return (
    <SubagentsList
      testIdPrefix="agent-subagents"
      onSelectSubagent={(id) => void selectSession(id)}
    />
  );
}

export function AgentTools() {
  const tool = useRetrStore((s) => s.agentTool);
  const setTool = useRetrStore((s) => s.setAgentTool);
  return <ToolPanel tools={AGENT_TOOLS} tool={tool} onChange={setTool} />;
}

export function EditorTools() {
  const tool = useRetrStore((s) => s.editorTool);
  const setTool = useRetrStore((s) => s.setEditorTool);
  return <ToolPanel tools={EDITOR_TOOLS} tool={tool} onChange={setTool} />;
}

/** Инструменты справа: столбик кнопок и открытая панель. */
function ToolPanel<T extends ToolId>({
  tools,
  tool,
  onChange,
}: {
  tools: ReadonlyArray<T>;
  tool: T | null;
  onChange: (tool: T | null) => void;
}) {
  const openBible = useRetrStore((s) => s.setBibleDrawerOpen);
  const sessions = useRetrStore((s) => s.sessions);
  const streams = useRetrStore((s) => s.streamingBySession);
  const issues = useRetrStore(
    (s) =>
      (s.project?.overview.qa_error_count ?? 0) + (s.project?.overview.qa_warning_count ?? 0),
  );
  const running = useMemo(
    () => partitionSubagents(sessions, streams).running.length,
    [sessions, streams],
  );
  const bibleOpen = useRetrStore((s) => s.bibleDrawerOpen);
  const leaveBible = useRetrStore((s) => s.leaveBible);
  // Развёрнутая Библия занимает центр, панель на это время уходит.
  const shown = bibleOpen ? null : tool;
  const marked = bibleOpen ? "bible" : tool;
  const current = shown && TOOLS[shown];
  const rail = useRef<HTMLElement>(null);
  useSlidingMark(rail, '[aria-expanded="true"]', marked, { axis: "y", pseudo: "::before" });
  const press = async (id: T) => {
    if (!bibleOpen) return onChange(tool === id ? null : id);
    if (await leaveBible()) onChange(id);
  };

  return (
    <>
      {current && (
        <aside
          className={`tool-panel is-${shown}`}
          aria-label={current.label}
          data-testid={`panel-${shown}`}
        >
          <header>
            <h2>{current.label}</h2>
            {shown === "bible" && (
              <button
                type="button"
                className="tool"
                onClick={() => openBible(true)}
                title="Развернуть и править"
                aria-label="Развернуть и править Библию"
                data-testid="bible-expand-btn"
              >
                <IconExpand size={16} />
              </button>
            )}
            <button
              type="button"
              className="tool"
              onClick={() => onChange(null)}
              title="Закрыть"
              aria-label="Закрыть панель"
              data-testid="tool-panel-close"
            >
              <IconClose size={14} />
            </button>
          </header>
          <div className="tool-body" key={shown}>{current.panel()}</div>
        </aside>
      )}
      <nav ref={rail} className="tool-rail" aria-label="Инструменты">
        {tools.map((id) => (
          <button
            key={id}
            type="button"
            aria-expanded={marked === id}
            onClick={() => void press(id)}
            data-testid={`tool-${id}`}
          >
            {TOOLS[id].icon}
            {TOOLS[id].label}
            {id === "issues" && issues > 0 && <b>{issues > 99 ? "99+" : issues}</b>}
            {id === "subagents" && running > 0 && (
              <i
                className="is-running"
                role="img"
                aria-label={`Работают: ${running}`}
                data-testid="subagents-running"
              />
            )}
          </button>
        ))}
      </nav>
    </>
  );
}
