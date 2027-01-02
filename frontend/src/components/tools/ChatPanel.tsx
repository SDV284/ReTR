import { t } from "../../i18n";
import { chatTitle, useRetrStore } from "../../store/retr";
import { AgentComposer } from "../agent/AgentComposer";
import { FinishedNote, ReadOnlyNote } from "../agent/AgentView";
import { ChatFeed, useChat } from "../agent/ChatFeed";
import { IconPlus } from "../common/Icons";

/** Тот же чат, что в «Агенте», рядом с репликами. */
export function ChatPanel() {
  const chat = useChat();
  const sessions = useRetrStore((s) => s.sessions);
  // Завершённые и их субагенты не мешают в списке, но открытый чат в нём есть всегда.
  const finished = new Set(sessions.filter((s) => s.finished_at).map((s) => s.id));
  const shown = sessions.filter(
    (s) =>
      s.id === chat.sessionId ||
      !(finished.has(s.id) || (s.parent_session_id !== null && finished.has(s.parent_session_id))),
  );
  const selectSession = useRetrStore((s) => s.selectSession);
  const createSession = useRetrStore((s) => s.createSession);
  const entry = useRetrStore((s) => s.entries.find((e) => e.id === s.selectedEntryId) ?? null);

  return (
    <div className="chat is-panel" data-testid="workbench-chat-tab">
      <div className="chat-choice">
        <select
          aria-label={t("Чат")}
          value={chat.sessionId ?? ""}
          onChange={(e) => void selectSession(Number(e.target.value))}
        >
          {shown.map((s) => (
            <option key={s.id} value={s.id}>
              {s.kind === "main" ? chatTitle(s.title) : `· ${s.title}`}
            </option>
          ))}
        </select>
        <button
          type="button"
          className="tool"
          onClick={() => void createSession()}
          title={t("Новый чат")}
          aria-label={t("Новый чат")}
        >
          <IconPlus size={14} />
        </button>
      </div>
      <ChatFeed
        chat={chat}
        testId="wb-chat-scroll"
        compact
        empty={
          <p className="tool-note">
            {t("Спросите о выбранной реплике или попросите её изменить.")}
          </p>
        }
      />
      {chat.session?.finished_at ? (
        <FinishedNote sessionId={chat.session.id} />
      ) : chat.isMain ? (
        <AgentComposer canRetry={chat.canRetry} entry={entry} compact />
      ) : (
        <ReadOnlyNote kind={chat.session?.kind} />
      )}
    </div>
  );
}
