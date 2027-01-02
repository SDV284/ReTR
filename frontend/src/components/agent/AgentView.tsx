import { useEffect } from "react";
import { t } from "../../i18n";
import { pickProjectFolder } from "../../api/dialogs";
import type { ChatSessionRow } from "../../api/types";
import { chatTitle, useRetrStore } from "../../store/retr";
import {
  IconAlert,
  IconArrowLeft,
  IconArrowRight,
  IconBook,
  IconChat,
  IconLines,
} from "../common/Icons";
import { AgentComposer, COMPOSER_ID } from "./AgentComposer";
import { ChatFeed, useChat } from "./ChatFeed";
import { DecisionCard } from "./DecisionCard";
import { useModelLabel } from "./useModelLabel";

export function AgentView() {
  const hasProject = useRetrStore((s) => s.project !== null);
  const stagedCount = useRetrStore((s) => s.project?.overview.pending_staged_count ?? 0);
  const previewEmpty = useRetrStore((s) => s.stagedPreview.length === 0);
  const loadStagedPreview = useRetrStore((s) => s.loadStagedPreview);
  const chat = useChat();
  const { session, isMain } = chat;

  useEffect(() => {
    if (stagedCount > 0 && previewEmpty) void loadStagedPreview();
  }, [stagedCount, previewEmpty, loadStagedPreview]);

  return (
    <main className="chat" data-testid="agent-view">
      {!hasProject ? (
        <NoProject />
      ) : (
        <>
          {session && !isMain ? (
            <ChildHead session={session} running={session.status === "running" || chat.streaming} />
          ) : (
            <header className="chat-head">
              <h1 key={`${chat.sessionKey}-${session?.title}`}>
                {session ? chatTitle(session.title) : t("Новый чат")}
              </h1>
            </header>
          )}
          <ChatFeed
            chat={chat}
            testId={chat.isEmpty ? "agent-empty-stage" : "agent-active-feed"}
            empty={<Starters sessionKey={chat.sessionKey} />}
            after={<DecisionCard />}
          />
          {session?.finished_at ? (
            <FinishedNote sessionId={session.id} />
          ) : isMain ? (
            <AgentComposer canRetry={chat.canRetry} />
          ) : (
            <ReadOnlyNote kind={session?.kind} />
          )}
        </>
      )}
    </main>
  );
}

/** Завершённый чат читают, а чтобы писать дальше, возобновляют. */
export function FinishedNote({ sessionId }: { sessionId: number }) {
  const resumeSession = useRetrStore((s) => s.resumeSession);
  return (
    <div className="done-note" data-testid="chat-finished-note">
      <span>{t("Чат завершён")}</span>
      <button type="button" className="btn" onClick={() => void resumeSession(sessionId)}>
        {t("Возобновить")}
      </button>
    </div>
  );
}

export function ReadOnlyNote({ kind }: { kind?: string }) {
  return (
    <p className="chat-readonly">
      {kind === "batch_worker"
        ? t("Это ход пакетного перевода. Писать можно в основном чате.")
        : t("Это отчёт субагента. Писать можно в основном чате.")}
    </p>
  );
}

export function ChildHead({ session, running }: { session: ChatSessionRow; running: boolean }) {
  const sessions = useRetrStore((s) => s.sessions);
  const selectSession = useRetrStore((s) => s.selectSession);
  const cancelAgentTurn = useRetrStore((s) => s.cancelAgentTurn);
  const modelLabel = useModelLabel();
  const back =
    sessions.find((s) => s.id === session.parent_session_id) ??
    sessions.find((s) => s.kind === "main");
  const kind = session.kind === "batch_worker" ? t("пакетный перевод") : t("субагент");

  return (
    <header className="chat-head is-child" data-testid="agent-child-strip">
      {back && (
        <button
          type="button"
          className="tool"
          onClick={() => void selectSession(back.id)}
          title={t("Назад в чат «{title}»", { title: chatTitle(back.title) })}
          aria-label={t("Назад в чат «{title}»", { title: chatTitle(back.title) })}
          data-testid="agent-child-back-btn"
        >
          <IconArrowLeft size={16} />
        </button>
      )}
      <h1 title={chatTitle(session.title)}>{chatTitle(session.title)}</h1>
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
          {t("Остановить")}
        </button>
      )}
    </header>
  );
}

function NoProject() {
  const inspectFolderForOpen = useRetrStore((s) => s.inspectFolderForOpen);
  return (
    <section className="no-project bracket" data-testid="agent-no-project-stage">
      <h1>{t("Проект не открыт")}</h1>
      <p>{t("Агент начнёт работу, когда вы откроете игру.")}</p>
      <button
        type="button"
        className="btn is-primary is-large"
        onClick={async () => {
          const folder = await pickProjectFolder();
          if (folder) await inspectFolderForOpen(folder);
        }}
        data-testid="agent-no-project-open-btn"
      >
        {t("Выбрать папку")}
      </button>
    </section>
  );
}

function Starters({ sessionKey }: { sessionKey: string | null }) {
  const setDraft = useRetrStore((s) => s.setComposerDraft);
  const buildBible = useRetrStore((s) => s.buildBibleWithAgent);
  const setAgentTool = useRetrStore((s) => s.setAgentTool);
  const issues = useRetrStore(
    (s) => (s.project?.overview.qa_error_count ?? 0) + (s.project?.overview.qa_warning_count ?? 0),
  );
  // Текст попадает в поле ввода: его можно дополнить до отправки.
  const fill = (text: string) => {
    if (sessionKey) setDraft(sessionKey, text);
    document.getElementById(COMPOSER_ID)?.focus();
  };
  const items = [
    {
      icon: <IconLines size={18} />,
      label: t("Перевести первую метку без перевода"),
      run: () => fill(t("Найди первую метку без перевода и переведи её.")),
    },
    {
      icon: <IconChat size={18} />,
      label: t("Сверить имена и обращения"),
      run: () => fill(t("Сверь имена персонажей и обращения на «ты» и «вы» с Библией.")),
    },
    {
      icon: <IconBook size={18} />,
      label: t("Собрать Библию"),
      run: () => void buildBible(),
    },
    ...(issues > 0
      ? [
          {
            icon: <IconAlert size={18} />,
            label: t("Разобрать замечания"),
            run: () => setAgentTool("issues"),
          },
        ]
      : []),
  ];
  return (
    <section className="starters">
      <h2>{t("С чего начнём?")}</h2>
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
