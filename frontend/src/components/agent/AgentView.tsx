import { useEffect, useLayoutEffect, useMemo, useRef } from "react";
import { pickProjectFolder } from "../../api/dialogs";
import type { ChatSessionRow } from "../../api/types";
import { makeSessionStorageKey, useRetrStore } from "../../store/retr";
import {
  IconAlert,
  IconArrowLeft,
  IconArrowRight,
  IconBook,
  IconChat,
  IconLines,
} from "../common/Icons";
import { ErrorStrip } from "../common/parts";
import { AgentComposer, COMPOSER_ID } from "./AgentComposer";
import { AgentTimeline, groupStreamBlocks, parseMessageTimeline } from "./AgentTimelineBlocks";
import { DecisionCard } from "./DecisionCard";
import { MarkdownMessage } from "./MarkdownMessage";
import { useModelLabel } from "./useModelLabel";
import { UserMessage } from "./UserMessage";

export function AgentView() {
  const project = useRetrStore((s) => s.project);
  const sessions = useRetrStore((s) => s.sessions);
  const activeSessionId = useRetrStore((s) => s.activeSessionId);
  const messages = useRetrStore((s) => s.messages);
  const historyLoaded = useRetrStore(
    (s) =>
      s.activeSessionId !== null &&
      s.messagesSessionId === s.activeSessionId &&
      !s.messagesLoading,
  );
  const liveStream = useRetrStore((s) =>
    s.activeSessionId === null ? null : (s.streamingBySession[s.activeSessionId] ?? null),
  );
  const lastError = useRetrStore((s) =>
    s.activeSessionId === null ? null : (s.lastErrorBySession[s.activeSessionId] ?? null),
  );
  const compacting = useRetrStore(
    (s) => s.activeSessionId !== null && s.compactingSessionId === s.activeSessionId,
  );
  const stagedCount = useRetrStore((s) => s.project?.overview.pending_staged_count ?? 0);
  const previewEmpty = useRetrStore((s) => s.stagedPreview.length === 0);
  const loadStagedPreview = useRetrStore((s) => s.loadStagedPreview);
  const setFeedScroll = useRetrStore((s) => s.setFeedScroll);
  const retryLastPrompt = useRetrStore((s) => s.retryLastPrompt);
  const clearSessionError = useRetrStore((s) => s.clearSessionError);

  const sessionKey = useMemo(
    () => makeSessionStorageKey(project, activeSessionId),
    [project, activeSessionId],
  );
  const shown = historyLoaded ? messages : [];
  const session = sessions.find((s) => s.id === activeSessionId) ?? null;
  const isMain = session === null || session.kind === "main";
  const streaming = liveStream !== null;
  const lastMsg = shown[shown.length - 1];
  const canRetry =
    project !== null &&
    isMain &&
    activeSessionId !== null &&
    !streaming &&
    shown.some((m) => m.role === "user" && m.id > 0) &&
    (Boolean(lastError) || lastMsg?.role === "user");
  const isEmpty =
    project !== null &&
    isMain &&
    (activeSessionId === null || historyLoaded) &&
    shown.length === 0 &&
    !streaming &&
    !lastError;

  useEffect(() => {
    if (stagedCount > 0 && previewEmpty) void loadStagedPreview();
  }, [stagedCount, previewEmpty, loadStagedPreview]);

  const { feedRef, onScroll } = useFeedScroll({
    sessionKey,
    ready: historyLoaded,
    count: shown.length,
    streaming,
    streamSize: (liveStream?.text.length ?? 0) + (liveStream?.blocks.length ?? 0),
    save: setFeedScroll,
  });

  if (!project) {
    return (
      <main className="chat" data-testid="agent-view">
        <NoProject />
      </main>
    );
  }

  return (
    <main className="chat" data-testid="agent-view">
      {session && !isMain ? (
        <ChildHead session={session} running={session.status === "running" || streaming} />
      ) : (
        <header className="chat-head">
          <h1>{session?.title ?? "Новый чат"}</h1>
        </header>
      )}
      <div
        ref={feedRef}
        className="chat-feed"
        data-testid={isEmpty ? "agent-empty-stage" : "agent-active-feed"}
        onScroll={onScroll}
      >
        <div className="chat-column">
          {isEmpty && <Starters sessionKey={sessionKey} />}
          {shown.map((msg) => {
            if (msg.role === "compaction") {
              return (
                <details key={msg.id} className="compaction" data-testid="compaction-divider">
                  <summary>Контекст сжат, показать сводку</summary>
                  <MarkdownMessage content={msg.content} compact />
                </details>
              );
            }
            if (msg.role === "user") {
              return <UserMessage key={msg.id} message={msg} editable={isMain && !streaming} />;
            }
            const parsed = parseMessageTimeline(msg.content, msg.tool_calls_json);
            return (
              <AgentTimeline
                key={msg.id}
                segments={parsed.segments}
                durationMs={parsed.durationMs}
                createdAt={msg.created_at}
                model={parsed.model}
                copyText={parsed.copyText}
                logKey={`${sessionKey}::${msg.id}`}
              />
            );
          })}
          {liveStream && (
            <div data-testid="agent-live-stream">
              <AgentTimeline
                segments={groupStreamBlocks(liveStream.blocks)}
                isStreaming
                startedAt={liveStream.startedAt}
                logKey={`${sessionKey}::live`}
              />
            </div>
          )}
          {compacting && (
            <p className="work-note">
              <i className="state-mark is-running" />
              Сжимаю контекст
            </p>
          )}
          {!streaming && (lastError || canRetry) && activeSessionId !== null && (
            <div data-testid="agent-error-bar">
              <ErrorStrip
                title={lastError ? "Агент не ответил" : "Ответа на последнее сообщение нет"}
                detail={lastError ?? undefined}
                onClose={lastError ? () => clearSessionError(activeSessionId) : undefined}
              >
                {canRetry && (
                  <button
                    type="button"
                    className="btn"
                    onClick={() => void retryLastPrompt(activeSessionId)}
                    data-testid="retry-last-btn"
                  >
                    Повторить
                  </button>
                )}
              </ErrorStrip>
            </div>
          )}
          {isMain && !streaming && <DecisionCard />}
        </div>
      </div>
      {isMain ? (
        <AgentComposer canRetry={canRetry} />
      ) : (
        <p className="chat-readonly">
          {session?.kind === "batch_worker"
            ? "Это ход пакетного перевода. Писать можно в основном чате."
            : "Это отчёт субагента. Писать можно в основном чате."}
        </p>
      )}
    </main>
  );
}

/** Прокрутка своя у каждого чата: вернувшись, продолжаем с того же места. */
function useFeedScroll({
  sessionKey,
  ready,
  count,
  streaming,
  streamSize,
  save,
}: {
  sessionKey: string | null;
  ready: boolean;
  count: number;
  streaming: boolean;
  streamSize: number;
  save: (key: string, top: number) => void;
}) {
  const feedRef = useRef<HTMLDivElement>(null);
  const restoredKey = useRef<string | null>(null);
  const restoring = useRef(false);
  const prevCount = useRef(0);
  /** Следим за концом, пока человек сам не прокрутил выше. */
  const atEnd = useRef(true);

  useLayoutEffect(() => {
    const el = feedRef.current;
    if (!el || !sessionKey || !ready) {
      if (!ready) restoredKey.current = null;
      return;
    }
    if (restoredKey.current !== sessionKey) {
      restoredKey.current = sessionKey;
      const saved = useRetrStore.getState().feedScrollByKey[sessionKey];
      restoring.current = true;
      el.scrollTop = typeof saved === "number" ? saved : count > 0 ? el.scrollHeight : 0;
      atEnd.current = el.scrollHeight - el.scrollTop - el.clientHeight < 90;
      queueMicrotask(() => {
        restoring.current = false;
      });
    } else if (count > prevCount.current || (streaming && atEnd.current)) {
      el.scrollTop = el.scrollHeight;
      atEnd.current = true;
    }
    prevCount.current = count;
  }, [sessionKey, ready, count, streaming, streamSize]);

  const onScroll = (e: React.UIEvent<HTMLDivElement>) => {
    if (!sessionKey || restoredKey.current !== sessionKey || restoring.current) return;
    const el = e.currentTarget;
    atEnd.current = el.scrollHeight - el.scrollTop - el.clientHeight < 90;
    save(sessionKey, el.scrollTop);
  };
  return { feedRef, onScroll };
}

function ChildHead({ session, running }: { session: ChatSessionRow; running: boolean }) {
  const sessions = useRetrStore((s) => s.sessions);
  const selectSession = useRetrStore((s) => s.selectSession);
  const cancelAgentTurn = useRetrStore((s) => s.cancelAgentTurn);
  const modelLabel = useModelLabel();
  const back =
    sessions.find((s) => s.id === session.parent_session_id) ??
    sessions.find((s) => s.kind === "main");
  const kind = session.kind === "batch_worker" ? "пакетный перевод" : "субагент";

  return (
    <header className="chat-head is-child" data-testid="agent-child-strip">
      {back && (
        <button
          type="button"
          className="tool"
          onClick={() => void selectSession(back.id)}
          title={`Назад в чат «${back.title}»`}
          aria-label={`Назад в чат «${back.title}»`}
          data-testid="agent-child-back-btn"
        >
          <IconArrowLeft size={16} />
        </button>
      )}
      <h1 title={session.title}>{session.title}</h1>
      <small data-testid="agent-child-model">
        {kind}
        {session.model ? `, ${modelLabel(session.model, session.profile_id)}` : ""}
      </small>
      {running && (
        <button
          type="button"
          className="btn"
          onClick={() => void cancelAgentTurn(session.id)}
          data-testid="agent-child-stop-btn"
        >
          Остановить
        </button>
      )}
    </header>
  );
}

function NoProject() {
  const inspectFolderForOpen = useRetrStore((s) => s.inspectFolderForOpen);
  return (
    <section className="no-project bracket" data-testid="agent-no-project-stage">
      <h1>Проект не открыт</h1>
      <p>Агент начнёт работу, когда вы откроете игру.</p>
      <button
        type="button"
        className="btn is-primary is-large"
        onClick={async () => {
          const folder = await pickProjectFolder();
          if (folder) await inspectFolderForOpen(folder);
        }}
        data-testid="agent-no-project-open-btn"
      >
        Выбрать папку
      </button>
    </section>
  );
}

function Starters({ sessionKey }: { sessionKey: string | null }) {
  const setDraft = useRetrStore((s) => s.setComposerDraft);
  const buildBible = useRetrStore((s) => s.buildBibleWithAgent);
  const setAgentTool = useRetrStore((s) => s.setAgentTool);
  const issues = useRetrStore(
    (s) =>
      (s.project?.overview.qa_error_count ?? 0) + (s.project?.overview.qa_warning_count ?? 0),
  );
  // Текст попадает в поле ввода: его можно дополнить до отправки.
  const fill = (text: string) => {
    if (sessionKey) setDraft(sessionKey, text);
    document.getElementById(COMPOSER_ID)?.focus();
  };
  const items = [
    {
      icon: <IconLines size={18} />,
      label: "Перевести первую метку без перевода",
      run: () => fill("Найди первую метку без перевода и переведи её."),
    },
    {
      icon: <IconChat size={18} />,
      label: "Сверить имена и обращения",
      run: () => fill("Сверь имена персонажей и обращения на «ты» и «вы» с Библией."),
    },
    {
      icon: <IconBook size={18} />,
      label: "Собрать Библию",
      run: () => void buildBible(),
    },
    ...(issues > 0
      ? [
          {
            icon: <IconAlert size={18} />,
            label: "Разобрать замечания",
            run: () => setAgentTool("issues"),
          },
        ]
      : []),
  ];
  return (
    <section className="starters">
      <h2>С чего начнём?</h2>
      {items.map((item) => (
        <button key={item.label} type="button" onClick={item.run}>
          {item.icon}
          <span>{item.label}</span>
          <IconArrowRight size={15} />
        </button>
      ))}
    </section>
  );
}
