import { type ReactNode, useMemo } from "react";
import { type AgentTool, useRetrStore } from "../../store/retr";
import { partitionSubagents, SubagentsList } from "../agent/SubagentsList";
import { IconAlert, IconBook, IconClose, IconExpand, IconMap, IconSubagents } from "../common/Icons";
import { BiblePanel } from "./BiblePanel";
import { IssuesPanel } from "./IssuesPanel";
import { MapPanel } from "./MapPanel";

const TOOLS: ReadonlyArray<{
  id: AgentTool;
  label: string;
  icon: ReactNode;
  panel: () => JSX.Element | null;
}> = [
  { id: "bible", label: "Библия", icon: <IconBook size={18} />, panel: BiblePanel },
  { id: "map", label: "Карта", icon: <IconMap size={18} />, panel: MapPanel },
  { id: "subagents", label: "Субагенты", icon: <IconSubagents size={18} />, panel: SubagentsPanel },
  { id: "issues", label: "Замечания", icon: <IconAlert size={18} />, panel: IssuesPanel },
];

function SubagentsPanel() {
  const selectSession = useRetrStore((s) => s.selectSession);
  return (
    <SubagentsList
      testIdPrefix="agent-subagents"
      onSelectSubagent={(id) => void selectSession(id)}
    />
  );
}

/** Инструменты справа от чата: столбик кнопок и открытая панель. */
export function AgentTools() {
  const tool = useRetrStore((s) => s.agentTool);
  const setTool = useRetrStore((s) => s.setAgentTool);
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
  const current = TOOLS.find((t) => t.id === tool);

  return (
    <>
      {current && (
        <aside className="tool-panel" aria-label={current.label} data-testid={`panel-${current.id}`}>
          <header>
            <h2>{current.label}</h2>
            {current.id === "bible" && (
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
              onClick={() => setTool(null)}
              title="Закрыть"
              aria-label="Закрыть панель"
              data-testid="tool-panel-close"
            >
              <IconClose size={14} />
            </button>
          </header>
          <div className="tool-body">
            <current.panel />
          </div>
        </aside>
      )}
      <nav className="tool-rail" aria-label="Инструменты">
        {TOOLS.map((t) => (
          <button
            key={t.id}
            type="button"
            aria-expanded={tool === t.id}
            onClick={() => setTool(tool === t.id ? null : t.id)}
            data-testid={`tool-${t.id}`}
          >
            {t.icon}
            {t.label}
            {t.id === "issues" && issues > 0 && <b>{issues > 99 ? "99+" : issues}</b>}
            {t.id === "subagents" && running > 0 && (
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
