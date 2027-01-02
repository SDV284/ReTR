import { useMemo } from "react";
import { t } from "../../i18n";
import type { ChatSessionRow } from "../../api/types";
import { chatTitle, type SessionStreamState, useRetrStore } from "../../store/retr";
import { useModelLabel } from "./useModelLabel";
import { WorkBar } from "../common/parts";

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
    return { label: t("Работает"), tone: "running" };
  }
  const st = (session.status ?? "").toLowerCase();
  if (st === "cancelled" || st === "canceled") {
    return { label: t("Остановлен"), tone: "cancelled" };
  }
  if (st === "failed" || st === "error") {
    return { label: t("Ошибка"), tone: "error" };
  }
  return { label: t("Готово"), tone: "done" };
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
    return t("Без чата");
  }
  const parent = sessionById.get(session.parent_session_id);
  if (!parent) {
    return t("Чат удалён");
  }
  return chatTitle(parent.title);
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
      <p className="tool-note" data-testid={`${testIdPrefix}-empty`}>
        {t("Агент ещё не запускал помощников в этом проекте.")}
      </p>
    );
  }

  const renderRow = (s: ChatSessionRow) => {
    const isRunning = isSubagentRunning(s, streamingBySession);
    const status = getSubagentStatusMeta(s, isRunning);
    const model = s.model?.trim();
    const isSelected = activeSessionId === s.id;
    return (
      <div
        key={s.id}
        className={`subagent ${isSelected ? "is-current" : ""} ${isRunning ? "is-running-now" : ""}`}
        data-testid={`${testIdPrefix}-row-${s.id}`}
      >
        <button
          type="button"
          onClick={() => onSelectSubagent(s.id)}
          aria-current={isSelected ? "true" : undefined}
          data-testid={`${testIdPrefix}-open-${s.id}`}
        >
          <strong title={s.title}>{s.title}</strong>
          <small title={model}>
            {resolveParentLabel(s, sessionById)}
            {model ? `, ${modelLabel(model, s.profile_id)}` : ""}
          </small>
          <small
            className={status.tone === "error" ? "is-warning" : ""}
            data-testid={`${testIdPrefix}-status-${s.id}`}
          >
            {status.label}
          </small>
          {isRunning && (
            <WorkBar percent={null} label={t("Работает: {title}", { title: s.title })} />
          )}
        </button>
        {isRunning && (
          <button
            type="button"
            className="btn"
            onClick={() => void cancelAgentTurn(s.id)}
            aria-label={t("Остановить субагента {title}", { title: s.title })}
            data-testid={`${testIdPrefix}-stop-${s.id}`}
          >
            {t("Остановить")}
          </button>
        )}
      </div>
    );
  };

  return (
    <div data-testid={`${testIdPrefix}-list`}>
      {running.map(renderRow)}
      {finished.map(renderRow)}
    </div>
  );
}
