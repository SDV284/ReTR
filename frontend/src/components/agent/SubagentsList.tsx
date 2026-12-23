import { useMemo, useState } from "react";
import type { ChatSessionRow } from "../../api/types";
import { type SessionStreamState, useRetrStore } from "../../store/retr";
import { useModelLabel } from "./useModelLabel";
import { IconBranch, IconChevronDown, IconChevronRight } from "../common/Icons";

export function isSubagentRunning(
  session: Pick<ChatSessionRow, "id" | "status">,
  streamingBySession: Record<number, SessionStreamState>,
): boolean {
  return session.status === "running" || Boolean(streamingBySession[session.id]);
}

export function getSubagentStatusMeta(
  session: Pick<ChatSessionRow, "status">,
  running: boolean,
): { label: string; tone: "running" | "done" | "cancelled" | "error" } {
  if (running) {
    return { label: "Работает", tone: "running" };
  }
  const st = (session.status ?? "").toLowerCase();
  if (st === "cancelled" || st === "canceled") {
    return { label: "Остановлен", tone: "cancelled" };
  }
  if (st === "failed" || st === "error") {
    return { label: "Ошибка", tone: "error" };
  }
  return { label: "Завершён", tone: "done" };
}

export function partitionSubagents(
  sessions: ReadonlyArray<ChatSessionRow>,
  streamingBySession: Record<number, SessionStreamState>,
): {
  all: ChatSessionRow[];
  running: ChatSessionRow[];
  finished: ChatSessionRow[];
} {
  const all = sessions.filter((s) => s.kind === "subagent");
  const running: ChatSessionRow[] = [];
  const finished: ChatSessionRow[] = [];
  for (const s of all) {
    if (isSubagentRunning(s, streamingBySession)) {
      running.push(s);
    } else {
      finished.push(s);
    }
  }
  const byRecency = (a: ChatSessionRow, b: ChatSessionRow) =>
    b.updated_at - a.updated_at || b.id - a.id;
  running.sort(byRecency);
  finished.sort(byRecency);
  return { all, running, finished };
}

function resolveParentLabel(
  session: ChatSessionRow,
  sessionById: Map<number, ChatSessionRow>,
): string {
  if (session.parent_session_id === null) {
    return "Без родительского чата";
  }
  const parent = sessionById.get(session.parent_session_id);
  if (!parent) {
    return "Родительский чат недоступен";
  }
  return parent.title;
}

interface SubagentsListProps {
  onSelectSubagent: (sessionId: number) => void;
  testIdPrefix?: string;
}

export function SubagentsList({
  onSelectSubagent,
  testIdPrefix = "subagents",
}: SubagentsListProps) {
  const sessions = useRetrStore((s) => s.sessions);
  const activeSessionId = useRetrStore((s) => s.activeSessionId);
  const streamingBySession = useRetrStore((s) => s.streamingBySession);
  const cancelAgentTurn = useRetrStore((s) => s.cancelAgentTurn);

  const modelLabel = useModelLabel();

  const [historyCollapsed, setHistoryCollapsed] = useState(false);

  const sessionById = useMemo(() => {
    const map = new Map<number, ChatSessionRow>();
    for (const s of sessions) map.set(s.id, s);
    return map;
  }, [sessions]);

  const { all, running, finished } = useMemo(
    () => partitionSubagents(sessions, streamingBySession),
    [sessions, streamingBySession],
  );

  if (all.length === 0) {
    return (
      <div className="subagents-empty" data-testid={`${testIdPrefix}-empty`}>
        <div className="subagents-empty-title">Субагентов пока нет</div>
        <p className="subagents-empty-desc">
          Здесь появятся фоновые и параллельные подзадачи, когда агент запустит субагента в текущем
          проекте и языке. Воркеры батч-перевода отображаются отдельно в группе батча.
        </p>
      </div>
    );
  }

  const renderRow = (s: ChatSessionRow) => {
    const isRunning = isSubagentRunning(s, streamingBySession);
    const status = getSubagentStatusMeta(s, isRunning);
    const parentLabel = resolveParentLabel(s, sessionById);
    const actualModel = s.model?.trim() ? s.model.trim() : null;
    const isSelected = activeSessionId === s.id;

    return (
      <div
        key={s.id}
        className={`subagent-row ${isSelected ? "selected" : ""} tone-${status.tone}`}
        data-testid={`${testIdPrefix}-row-${s.id}`}
      >
        <button
          type="button"
          className="subagent-row-open"
          onClick={() => onSelectSubagent(s.id)}
          aria-current={isSelected ? "true" : undefined}
          data-testid={`${testIdPrefix}-open-${s.id}`}
        >
          <span className="subagent-row-top">
            <span className="subagent-row-title" title={s.title}>
              <IconBranch size={12} className="subagent-row-ic" />
              <span>{s.title}</span>
            </span>
            <span
              className={`subagent-status tone-${status.tone}`}
              data-testid={`${testIdPrefix}-status-${s.id}`}
            >
              {isRunning && <i className="sb-pulse" aria-hidden="true" />}
              <span>{status.label}</span>
            </span>
          </span>
          <span className="subagent-row-meta">
            <span className="subagent-meta-parent" title={`Родительский чат: ${parentLabel}`}>
              {parentLabel}
            </span>
            {actualModel && (
              <>
                <span className="subagent-meta-sep" aria-hidden="true">
                  ·
                </span>
                <span className="subagent-meta-model" title={`Модель: ${actualModel}`}>
                  {modelLabel(actualModel, s.profile_id)}
                </span>
              </>
            )}
          </span>
        </button>

        {isRunning && (
          <button
            type="button"
            className="subagent-stop-btn"
            onClick={() => void cancelAgentTurn(s.id)}
            title={`Остановить субагента «${s.title}»`}
            aria-label={`Остановить субагента ${s.title}`}
            data-testid={`${testIdPrefix}-stop-${s.id}`}
          >
            Стоп
          </button>
        )}
      </div>
    );
  };

  return (
    <div className="subagents-list" data-testid={`${testIdPrefix}-list`}>
      {running.length > 0 && (
        <section className="subagents-group" aria-label="Работающие субагенты">
          <div className="subagents-group-head">
            <span>Работают</span>
            <span className="subagents-group-count">{running.length}</span>
          </div>
          <div className="subagents-group-rows">{running.map(renderRow)}</div>
        </section>
      )}

      {finished.length > 0 && (
        <section className="subagents-group" aria-label="История субагентов">
          <button
            type="button"
            className="subagents-group-toggle"
            aria-expanded={!historyCollapsed}
            onClick={() => setHistoryCollapsed((v) => !v)}
            data-testid={`${testIdPrefix}-history-toggle`}
          >
            {historyCollapsed ? <IconChevronRight size={12} /> : <IconChevronDown size={12} />}
            <span>История</span>
            <span className="subagents-group-count">{finished.length}</span>
          </button>
          {!historyCollapsed && (
            <div className="subagents-group-rows" data-testid={`${testIdPrefix}-history-rows`}>
              {finished.map(renderRow)}
            </div>
          )}
        </section>
      )}
    </div>
  );
}
