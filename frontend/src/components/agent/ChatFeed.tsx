import { type ReactNode, useLayoutEffect, useMemo, useRef } from "react";
import { t } from "../../i18n";
import { tb } from "../../i18n/backend";
import type { ChatMessageRow } from "../../api/types";
import { animate, motionOn } from "../../motion/motion";
import { makeSessionStorageKey, useRetrStore } from "../../store/retr";
import { ErrorStrip } from "../common/parts";
import { AgentTimeline, groupStreamBlocks, parseMessageTimeline } from "./AgentTimelineBlocks";
import { MarkdownMessage } from "./MarkdownMessage";
import { UserMessage } from "./UserMessage";

const NO_MESSAGES: ChatMessageRow[] = [];

/** Открытый чат: общий для «Агента» и панели «Редактора». */
export function useChat() {
  const project = useRetrStore((s) => s.project);
  const sessions = useRetrStore((s) => s.sessions);
  const activeSessionId = useRetrStore((s) => s.activeSessionId);
  const loaded = useRetrStore(
    (s) =>
      s.activeSessionId !== null && s.messagesSessionId === s.activeSessionId && !s.messagesLoading,
  );
  const allMessages = useRetrStore((s) => s.messages);
  const liveStream = useRetrStore((s) =>
    s.activeSessionId === null ? null : (s.streamingBySession[s.activeSessionId] ?? null),
  );
  const lastError = useRetrStore((s) =>
    s.activeSessionId === null ? null : (s.lastErrorBySession[s.activeSessionId] ?? null),
  );
  const sessionKey = useMemo(
    () => makeSessionStorageKey(project, activeSessionId),
    [project, activeSessionId],
  );

  const messages = loaded ? allMessages : NO_MESSAGES;
  const session = sessions.find((s) => s.id === activeSessionId) ?? null;
  const isMain = session === null || session.kind === "main";
  const streaming = liveStream !== null;
  return {
    sessionKey,
    session,
    sessionId: activeSessionId,
    isMain,
    loaded,
    messages,
    liveStream,
    lastError,
    streaming,
    canRetry:
      project !== null &&
      isMain &&
      activeSessionId !== null &&
      !streaming &&
      messages.some((m) => m.role === "user" && m.id > 0) &&
      (Boolean(lastError) || messages[messages.length - 1]?.role === "user"),
    isEmpty:
      project !== null &&
      isMain &&
      (activeSessionId === null || loaded) &&
      messages.length === 0 &&
      !streaming &&
      !lastError,
  };
}

export type Chat = ReturnType<typeof useChat>;

/** Сообщение прочитано посреди работы: перед ним ответ, который продолжается после него. */
function readDuringTurn(messages: ChatMessageRow[], at: number): boolean {
  let i = at - 1;
  while (messages[i]?.role === "user") i--;
  return messages[i]?.tool_calls_json?.includes('"continues":true') ?? false;
}

/** Лента чата. `empty` показывается в новом чате, `after` под последним ответом. */
export function ChatFeed({
  chat,
  testId,
  empty,
  after,
  compact = false,
}: {
  chat: Chat;
  testId: string;
  empty?: ReactNode;
  after?: ReactNode;
  compact?: boolean;
}) {
  const { sessionKey, sessionId, isMain, messages, liveStream, lastError, streaming } = chat;
  const compacting = useRetrStore((s) => sessionId !== null && s.compactingSessionId === sessionId);
  const retryLastPrompt = useRetrStore((s) => s.retryLastPrompt);
  const clearSessionError = useRetrStore((s) => s.clearSessionError);

  const { feedRef, onScroll } = useFeedScroll(chat);

  // Другой чат приходит снизу, когда его сообщения уже прочитаны.
  const shownKey = useRef(sessionKey);
  useLayoutEffect(() => {
    if (shownKey.current === sessionKey || !(chat.loaded || sessionId === null)) return;
    shownKey.current = sessionKey;
    if (!motionOn()) return;
    animate(
      feedRef.current?.firstElementChild,
      { opacity: [0, 1], transform: ["translateY(10px)", "none"] },
      190,
    );
  }, [sessionKey, sessionId, chat.loaded, feedRef]);

  return (
    <div ref={feedRef} className="chat-feed" data-testid={testId} onScroll={onScroll}>
      <div className="chat-column">
        {chat.isEmpty && empty}
        {messages.map((msg, i) => {
          if (msg.role === "compaction") {
            return (
              <details key={msg.id} className="compaction" data-testid="compaction-divider">
                <summary>{t("Контекст сжат, показать сводку")}</summary>
                <MarkdownMessage content={msg.content} compact />
              </details>
            );
          }
          if (msg.role === "user") {
            return (
              <UserMessage
                key={msg.id}
                message={msg}
                editable={isMain && !streaming}
                inserted={readDuringTurn(messages, i)}
              />
            );
          }
          const parsed = parseMessageTimeline(msg.content, msg.tool_calls_json);
          return (
            <AgentTimeline
              key={msg.id}
              compact={compact}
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
              compact={compact}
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

            {t("Сжимаю контекст")}
          </p>
        )}
        {!streaming && (lastError || chat.canRetry) && sessionId !== null && (
          <div data-testid="agent-error-bar">
            <ErrorStrip
              title={lastError ? t("Агент не ответил") : t("Ответа на последнее сообщение нет")}
              detail={lastError ? tb(lastError) : undefined}
              onClose={lastError ? () => clearSessionError(sessionId) : undefined}
            >
              {chat.canRetry && (
                <button
                  type="button"
                  className="btn"
                  onClick={() => void retryLastPrompt(sessionId)}
                  data-testid="retry-last-btn"
                >
                  {t("Повторить")}
                </button>
              )}
            </ErrorStrip>
          </div>
        )}
        {isMain && !streaming && after}
      </div>
    </div>
  );
}

/** Прокрутка своя у каждого чата: вернувшись, продолжаем с того же места. */
function useFeedScroll({ sessionKey, loaded, messages, streaming, liveStream }: Chat) {
  const save = useRetrStore((s) => s.setFeedScroll);
  const count = messages.length;
  const streamSize = (liveStream?.text.length ?? 0) + (liveStream?.blocks.length ?? 0);
  const feedRef = useRef<HTMLDivElement>(null);
  const restoredKey = useRef<string | null>(null);
  const restoring = useRef(false);
  const prevCount = useRef(0);
  /** Следим за концом, пока человек сам не прокрутил выше. */
  const atEnd = useRef(true);

  useLayoutEffect(() => {
    const el = feedRef.current;
    if (!el || !sessionKey || !loaded) {
      if (!loaded) restoredKey.current = null;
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
  }, [sessionKey, loaded, count, streaming, streamSize]);

  const onScroll = (e: React.UIEvent<HTMLDivElement>) => {
    if (!sessionKey || restoredKey.current !== sessionKey || restoring.current) return;
    const el = e.currentTarget;
    atEnd.current = el.scrollHeight - el.scrollTop - el.clientHeight < 90;
    save(sessionKey, el.scrollTop);
  };
  return { feedRef, onScroll };
}
