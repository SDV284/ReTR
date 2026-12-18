import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { pickProjectFolder } from "../../api/dialogs";
import { makeSessionStorageKey, useRetrStore } from "../../store/retr";
import { useUiStore } from "../../store/ui";
import { computeWordDiff, renderRenpyTokens } from "../../utils/tokens";
import {
  IconArrowRight,
  IconArrowUpRight,
  IconBook,
  IconCheck,
  IconChevronLeft,
  IconChevronRight,
  IconFile,
  IconFolder,
  IconSend,
  IconSettings,
  IconSparkles,
} from "../common/Icons";
import {
  AgentTimeline,
  groupStreamBlocks,
  parseMessageTimeline,
} from "./AgentTimelineBlocks";
import { ContextQuotaPopover } from "./ContextQuotaPopover";
import { MarkdownMessage } from "./MarkdownMessage";
import { ModelPickerPopover } from "./ModelPickerPopover";
import { type PendingRewindAction, RewindStagedDialog } from "./RewindStagedDialog";
import {
  filterSlashCommands,
  type SlashCommandDef,
  SlashCommandMenu,
} from "./SlashCommandMenu";

function pluralRu(n: number, one: string, few: string, many: string): string {
  const mod10 = n % 10;
  const mod100 = n % 100;
  if (mod10 === 1 && mod100 !== 11) return `${n} ${one}`;
  if (mod10 >= 2 && mod10 <= 4 && (mod100 < 12 || mod100 > 14)) return `${n} ${few}`;
  return `${n} ${many}`;
}

export function AgentView() {
  const project = useRetrStore((s) => s.project);
  const preparing = useRetrStore((s) => s.preparing);
  const preparePrompt = useRetrStore((s) => s.preparePrompt);
  const sessions = useRetrStore((s) => s.sessions);
  const activeSessionId = useRetrStore((s) => s.activeSessionId);
  const messages = useRetrStore((s) => s.messages);
  const messagesSessionId = useRetrStore((s) => s.messagesSessionId);
  const messagesLoading = useRetrStore((s) => s.messagesLoading);
  const stagedPreview = useRetrStore((s) => s.stagedPreview);
  const streamingBySession = useRetrStore((s) => s.streamingBySession);
  const lastErrorBySession = useRetrStore((s) => s.lastErrorBySession);
  const compactingSessionId = useRetrStore((s) => s.compactingSessionId);
  const composerDrafts = useRetrStore((s) => s.composerDrafts);
  const composerAttachments = useRetrStore((s) => s.composerAttachments);

  const dismissPreparePrompt = useRetrStore((s) => s.dismissPreparePrompt);
  const inspectFolderForOpen = useRetrStore((s) => s.inspectFolderForOpen);
  const setSettingsOpen = useRetrStore((s) => s.setSettingsOpen);
  const prepareProject = useRetrStore((s) => s.prepareProject);
  const cancelPrepare = useRetrStore((s) => s.cancelPrepare);
  const selectSession = useRetrStore((s) => s.selectSession);
  const openProjectStagedReview = useRetrStore((s) => s.openProjectStagedReview);
  const openProjectQaReview = useRetrStore((s) => s.openProjectQaReview);
  const loadStagedPreview = useRetrStore((s) => s.loadStagedPreview);
  const setComposerDraft = useRetrStore((s) => s.setComposerDraft);
  const setComposerAttachment = useRetrStore((s) => s.setComposerAttachment);
  const setFeedScroll = useRetrStore((s) => s.setFeedScroll);
  const runQuickCommand = useRetrStore((s) => s.runQuickCommand);
  const retryLastPrompt = useRetrStore((s) => s.retryLastPrompt);
  const clearSessionError = useRetrStore((s) => s.clearSessionError);
  const previewMessageRewind = useRetrStore((s) => s.previewMessageRewind);
  const deleteChatMessage = useRetrStore((s) => s.deleteChatMessage);
  const editChatMessage = useRetrStore((s) => s.editChatMessage);
  const cancelAgentTurn = useRetrStore((s) => s.cancelAgentTurn);
  const buildBibleWithAgent = useRetrStore((s) => s.buildBibleWithAgent);

  const [promptLang, setPromptLang] = useState(preparePrompt?.recommended_lang || "russian");
  useEffect(() => {
    if (preparePrompt) setPromptLang(preparePrompt.recommended_lang || "russian");
  }, [preparePrompt]);

  const sessionKey = useMemo(
    () => makeSessionStorageKey(project, activeSessionId),
    [project, activeSessionId],
  );
  const [fallbackDraft, setFallbackDraft] = useState("");
  const composerText = sessionKey ? (composerDrafts[sessionKey] ?? "") : fallbackDraft;

  const setComposerText = useCallback(
    (next: string) => {
      if (sessionKey) setComposerDraft(sessionKey, next);
      else setFallbackDraft(next);
    },
    [sessionKey, setComposerDraft],
  );

  const storedAttach = sessionKey ? composerAttachments[sessionKey] : undefined;
  const effectiveAttachment =
    storedAttach && !storedAttach.dismissed ? storedAttach.attachment : null;
  const effectiveAttachLabel =
    storedAttach && !storedAttach.dismissed ? storedAttach.label : null;

  const [slashIdx, setSlashIdx] = useState(0);
  const [slashDismissed, setSlashDismissed] = useState(false);
  const [sampleIdx, setSampleIdx] = useState(0);
  const [editingMessageId, setEditingMessageId] = useState<number | null>(null);
  const [editingMessageText, setEditingMessageText] = useState("");
  const [pendingRewind, setPendingRewind] = useState<PendingRewindAction | null>(null);

  const feedRef = useRef<HTMLDivElement>(null);
  const feedEndRef = useRef<HTMLDivElement>(null);
  const textareaRef = useRef<HTMLTextAreaElement>(null);
  const restoredSessionKeyRef = useRef<string | null>(null);
  const suppressScrollSaveRef = useRef(false);
  const prevMsgStateRef = useRef<{ sessionKey: string | null; count: number }>({
    sessionKey: null,
    count: 0,
  });

  const isHistoryLoaded =
    activeSessionId !== null && messagesSessionId === activeSessionId && !messagesLoading;
  const sessionMessages = isHistoryLoaded ? messages : [];

  const ov = project?.overview;
  const activeSession = sessions.find((s) => s.id === activeSessionId) ?? null;
  const isMainSession = activeSession === null || activeSession.kind === "main";
  const parentSession =
    activeSession?.parent_session_id !== null && activeSession?.parent_session_id !== undefined
      ? (sessions.find((s) => s.id === activeSession.parent_session_id) ?? null)
      : null;
  const fallbackMainSession =
    !parentSession && activeSession && activeSession.kind !== "main"
      ? (sessions.find((s) => s.kind === "main") ?? null)
      : null;
  const backTargetSession = parentSession ?? fallbackMainSession;
  const liveStream =
    activeSessionId !== null ? (streamingBySession[activeSessionId] ?? null) : null;
  const isStreaming = Boolean(liveStream);
  const isCompacting = activeSessionId !== null && compactingSessionId === activeSessionId;
  const lastError =
    activeSessionId !== null ? (lastErrorBySession[activeSessionId] ?? null) : null;
  const lastMsg = sessionMessages[sessionMessages.length - 1] ?? null;
  const hasUserMessage = sessionMessages.some((m) => m.role === "user" && m.id > 0);
  const canRetryLast = Boolean(
    project &&
      isMainSession &&
      activeSessionId !== null &&
      !isStreaming &&
      hasUserMessage &&
      (Boolean(lastError) || lastMsg?.role === "user"),
  );

  const rawSlashItems = useMemo(() => filterSlashCommands(composerText), [composerText]);
  const slashItems = slashDismissed ? [] : rawSlashItems;
  const safeSlashIdx = slashItems.length > 0 ? Math.min(slashIdx, slashItems.length - 1) : 0;

  // Reset slash dismiss and editing when switching sessions
  useEffect(() => {
    setSlashDismissed(false);
    setSlashIdx(0);
    setEditingMessageId(null);
  }, [sessionKey]);

  // Reset scroll-restore markers BEFORE restoring so already-loaded history stays restored
  useLayoutEffect(() => {
    restoredSessionKeyRef.current = null;
    prevMsgStateRef.current = { sessionKey: null, count: 0 };
  }, [sessionKey]);

  // Restore saved scroll position ONLY AFTER the target session's history has loaded
  useLayoutEffect(() => {
    const el = feedRef.current;
    if (!el || !sessionKey || !isHistoryLoaded) return;
    if (restoredSessionKeyRef.current === sessionKey) return;
    restoredSessionKeyRef.current = sessionKey;
    prevMsgStateRef.current = { sessionKey, count: sessionMessages.length };

    const saved = useRetrStore.getState().feedScrollByKey[sessionKey];
    suppressScrollSaveRef.current = true;
    if (typeof saved === "number") {
      el.scrollTop = saved;
    } else if (sessionMessages.length > 0) {
      el.scrollTop = el.scrollHeight;
    } else {
      el.scrollTop = 0;
    }
    queueMicrotask(() => {
      suppressScrollSaveRef.current = false;
    });
  }, [sessionKey, isHistoryLoaded, sessionMessages.length]);

  // Auto-scroll to bottom ONLY when new messages arrive in the already-restored session or while streaming
  const liveStreamText = liveStream?.text ?? "";
  const liveStreamBlockCount = liveStream?.blocks.length ?? 0;
  useEffect(() => {
    if (!sessionKey || !isHistoryLoaded) return;
    if (restoredSessionKeyRef.current !== sessionKey) return;
    const prev = prevMsgStateRef.current;
    if (prev.sessionKey !== sessionKey) {
      prevMsgStateRef.current = { sessionKey, count: sessionMessages.length };
      return;
    }
    if (sessionMessages.length > prev.count || isStreaming) {
      feedEndRef.current?.scrollIntoView?.({ block: "end" });
    }
    prevMsgStateRef.current = { sessionKey, count: sessionMessages.length };
  }, [
    sessionKey,
    isHistoryLoaded,
    sessionMessages.length,
    isStreaming,
    liveStreamText,
    liveStreamBlockCount,
  ]);

  // Keep staged preview fresh when pending_staged_count changes
  const pendingStagedCount = ov?.pending_staged_count ?? 0;
  useEffect(() => {
    if (project && pendingStagedCount > 0 && stagedPreview.length === 0) {
      void loadStagedPreview();
    }
  }, [project, pendingStagedCount, stagedPreview.length, loadStagedPreview]);

  const fileNameById = useMemo(() => {
    const map = new Map<number, string>();
    for (const f of project?.files ?? []) map.set(f.id, f.rel_tl_path);
    return map;
  }, [project?.files]);

  const applySlashCommand = async (cmd: SlashCommandDef) => {
    setSlashDismissed(false);
    if (cmd.needsArg) {
      setComposerText(cmd.command);
      setSlashIdx(0);
      textareaRef.current?.focus();
      return;
    }
    setComposerText("");
    setSlashIdx(0);
    await runQuickCommand(cmd.command);
  };

  const handleSend = async () => {
    const rawDraft = composerText;
    const text = rawDraft.trim();
    if (!text) {
      if (canRetryLast) {
        await retryLastPrompt(activeSessionId);
      }
      return;
    }
    const targetSessionKey = sessionKey;
    const sentStoredAttach = targetSessionKey
      ? useRetrStore.getState().composerAttachments[targetSessionKey]
      : undefined;
    const attachments = effectiveAttachment ? [effectiveAttachment] : [];
    const ok = await runQuickCommand(text, attachments);
    if (!ok) return;

    // Очищаем черновик и вложение только после фактической постановки в очередь
    // и только если пользователь не успел ввести новый текст или сменить вложение.
    let clearedDraft = false;
    if (targetSessionKey) {
      const latestState = useRetrStore.getState();
      if (latestState.composerDrafts[targetSessionKey] === rawDraft) {
        setComposerDraft(targetSessionKey, "");
        clearedDraft = true;
      }
      if (
        effectiveAttachment &&
        sentStoredAttach &&
        !sentStoredAttach.dismissed &&
        latestState.composerAttachments[targetSessionKey] === sentStoredAttach
      ) {
        setComposerAttachment(targetSessionKey, null);
      }
    } else {
      setFallbackDraft((prev) => {
        if (prev === rawDraft) {
          clearedDraft = true;
          return "";
        }
        return prev;
      });
    }
    if (clearedDraft) {
      setSlashIdx(0);
      setSlashDismissed(false);
    }
  };

  const requestDeleteMessage = async (messageId: number) => {
    if (activeSessionId === null || messageId <= 0) return;
    const preview = await previewMessageRewind(activeSessionId, messageId, "delete");
    if (!preview) return;
    if (preview.pending_staged_count > 0) {
      setPendingRewind({
        mode: "delete",
        sessionId: activeSessionId,
        messageId,
        preview,
      });
      return;
    }
    const choice = await useUiStore.getState().confirm({
      title: "Удалить сообщение из истории?",
      message: `Будет удалено сообщений: ${preview.deleted_messages_count} (выбранное и все последующие в этом чате).`,
      buttons: [
        { id: "delete", label: "Удалить", variant: "danger" },
        { id: "cancel", label: "Отмена" },
      ],
    });
    if (choice === "delete") {
      await deleteChatMessage(activeSessionId, messageId, false);
    }
  };

  const requestCommitEdit = async (messageId: number) => {
    if (activeSessionId === null || messageId <= 0) return;
    const trimmed = editingMessageText.trim();
    if (!trimmed) return;
    const preview = await previewMessageRewind(activeSessionId, messageId, "edit");
    if (!preview) return;
    if (preview.pending_staged_count > 0) {
      setPendingRewind({
        mode: "edit",
        sessionId: activeSessionId,
        messageId,
        newContent: trimmed,
        preview,
      });
      return;
    }
    setEditingMessageId(null);
    await editChatMessage(activeSessionId, messageId, trimmed, false);
  };

  const confirmPendingRewind = async (discardStaged: boolean) => {
    const act = pendingRewind;
    setPendingRewind(null);
    if (!act) return;
    if (act.mode === "delete") {
      await deleteChatMessage(act.sessionId, act.messageId, discardStaged);
    } else if (act.newContent) {
      setEditingMessageId(null);
      await editChatMessage(act.sessionId, act.messageId, act.newContent, discardStaged);
    }
  };

  const isEmptyChat = Boolean(
    project &&
      isMainSession &&
      (activeSessionId === null || isHistoryLoaded) &&
      sessionMessages.length === 0 &&
      !liveStream &&
      !preparing &&
      !preparePrompt &&
      !lastError &&
      pendingStagedCount === 0,
  );

  const prepPct =
    preparing && preparing.total > 0
      ? Math.min(100, Math.round((preparing.done / preparing.total) * 100))
      : 0;

  const previewRows = useMemo(
    () => stagedPreview.filter((e) => e.pending_staged.length > 0),
    [stagedPreview],
  );
  const safeSampleIdx = previewRows.length > 0 ? sampleIdx % previewRows.length : 0;
  const sampleRow = previewRows[safeSampleIdx] ?? null;
  const sampleCand = sampleRow?.pending_staged[0] ?? null;
  const sampleDiff = sampleRow && sampleCand
    ? computeWordDiff(sampleRow.current_text, sampleCand.proposed_text)
    : [];

  return (
    <main className="agent-main" data-testid="agent-view">
      {/* Slim breadcrumb ONLY when viewing a child subagent or batch worker transcript */}
      {project && activeSession && activeSession.kind !== "main" && (
        <div className="agent-child-strip" data-testid="agent-child-strip">
          <div className="agent-breadcrumb">
            {backTargetSession && (
              <button
                type="button"
                className="m3-btn ghost sm"
                onClick={() => void selectSession(backTargetSession.id)}
                data-testid="agent-child-back-btn"
              >
                ← {backTargetSession.title}
              </button>
            )}
            <span className="badge staged">
              {activeSession.kind === "batch_worker" ? "Воркер" : "Субагент"}
            </span>
            <strong className="agent-top-title">{activeSession.title}</strong>
          </div>
          {(activeSession.status === "running" || isStreaming) && (
            <button
              type="button"
              className="m3-btn danger sm"
              onClick={() => void cancelAgentTurn(activeSession.id)}
              data-testid="agent-child-stop-btn"
            >
              Остановить
            </button>
          )}
        </div>
      )}

      {/* Main Scrollable Feed */}
      <div
        ref={feedRef}
        className="agent-feed"
        data-testid={isEmptyChat ? "agent-empty-stage" : "agent-active-feed"}
        onScroll={(e) => {
          if (!sessionKey || !isHistoryLoaded) return;
          if (restoredSessionKeyRef.current !== sessionKey || suppressScrollSaveRef.current) return;
          setFeedScroll(sessionKey, e.currentTarget.scrollTop);
        }}
      >
        <div className="agent-flow">
          {preparing && (
            <div className="agent-card">
              <div className="agent-card-head">
                <div className="agent-card-title">
                  <span className="status-dot busy" />
                  <span>Подготовка проекта ({preparing.targetLang})…</span>
                </div>
                <div style={{ display: "flex", alignItems: "center", gap: 8 }}>
                  <span className="hud-mono">{prepPct}%</span>
                  <button
                    type="button"
                    className="m3-btn danger sm"
                    onClick={() => void cancelPrepare()}
                    data-testid="prepare-cancel-btn"
                  >
                    Отменить
                  </button>
                </div>
              </div>
              <div className="bargraph">
                <i style={{ width: `${prepPct}%` }} />
              </div>
              {preparing.message && <div className="hud-muted">{preparing.message}</div>}
            </div>
          )}

          {preparePrompt && (
            <div className="agent-card">
              <div className="agent-card-head">
                <div className="agent-card-title">
                  <IconFolder size={15} />
                  <span>В проекте пока нет папки game/tl/</span>
                </div>
                <button
                  type="button"
                  className="m3-btn ghost sm"
                  onClick={dismissPreparePrompt}
                >
                  Отмена
                </button>
              </div>
              <div className="hud-muted">
                Папка: <span className="hud-mono">{preparePrompt.game_root}</span>. ReTR безопасно
                распакует <code>.rpa</code> в изолированный кэш <code>.retr/cache/</code>,
                декомпилирует <code>.rpyc</code> и сгенерирует чистый <code>game/tl/</code>.
              </div>
              <div style={{ display: "flex", gap: 8, alignItems: "center", flexWrap: "wrap" }}>
                <input
                  className="m3-input"
                  style={{ width: 150 }}
                  value={promptLang}
                  onChange={(e) => setPromptLang(e.target.value)}
                  placeholder="russian"
                  aria-label="Целевой язык tl"
                />
                <button
                  type="button"
                  className="m3-btn primary sm"
                  onClick={() =>
                    void prepareProject(preparePrompt.game_root, promptLang.trim() || "russian")
                  }
                >
                  Подготовить и сгенерировать tl/{promptLang.trim() || "russian"}
                </button>
              </div>
            </div>
          )}

          {!project && !preparing && !preparePrompt && (
            <div className="agent-empty-welcome" data-testid="agent-no-project-stage">
              <span className="agent-empty-kicker">Без проекта</span>
              <h2 className="agent-empty-title">Откройте проект Ren’Py</h2>
              <p className="agent-empty-note">
                Выберите игру из списка слева или откройте папку проекта. Отправка сообщений агенту,
                Библия перевода и синхронизация станут доступны после открытия проекта.
              </p>
              <div className="agent-starter-list">
                <button
                  type="button"
                  className="agent-starter-row"
                  onClick={() => {
                    void (async () => {
                      const folder = await pickProjectFolder();
                      if (folder) await inspectFolderForOpen(folder);
                    })();
                  }}
                  data-testid="agent-no-project-open-btn"
                >
                  <IconFolder size={15} className="starter-lead-ic" />
                  <span>Открыть папку игры</span>
                  <IconArrowUpRight size={14} className="starter-tail-ic" />
                </button>
                <button
                  type="button"
                  className="agent-starter-row"
                  onClick={() => setSettingsOpen(true)}
                  data-testid="agent-no-project-settings-btn"
                >
                  <IconSettings size={15} className="starter-lead-ic" />
                  <span>Открыть настройки</span>
                  <IconArrowUpRight size={14} className="starter-tail-ic" />
                </button>
              </div>
            </div>
          )}

          {isEmptyChat && project && (
            <div className="agent-empty-welcome">
              <span className="agent-empty-kicker">
                {project.name} / {project.target_lang}
              </span>
              <h2 className="agent-empty-title">С чего начнём?</h2>
              <div className="agent-starter-list">
                <button
                  type="button"
                  className="agent-starter-row"
                  onClick={() => {
                    setComposerText("Покажи список сцен и переведи первую непереведённую сцену.");
                    textareaRef.current?.focus();
                  }}
                >
                  <IconSparkles size={15} className="starter-lead-ic" />
                  <span>Перевести первую сцену</span>
                  <IconArrowUpRight size={14} className="starter-tail-ic" />
                </button>
                <button
                  type="button"
                  className="agent-starter-row"
                  onClick={() => {
                    setComposerText("Сверь имена персонажей и обращения на «ты/вы» по Библии.");
                    textareaRef.current?.focus();
                  }}
                >
                  <IconCheck size={15} className="starter-lead-ic" />
                  <span>Сверить имена и обращения</span>
                  <IconArrowUpRight size={14} className="starter-tail-ic" />
                </button>
                <button
                  type="button"
                  className="agent-starter-row"
                  disabled={isStreaming}
                  onClick={() => void buildBibleWithAgent()}
                >
                  <IconBook size={15} className="starter-lead-ic" />
                  <span>Собрать Библию перевода</span>
                  <IconArrowUpRight size={14} className="starter-tail-ic" />
                </button>
                <button
                  type="button"
                  className="agent-starter-row"
                  onClick={() => void openProjectQaReview()}
                >
                  <IconFile size={15} className="starter-lead-ic" />
                  <span>Проверить замечания QA</span>
                  <IconArrowUpRight size={14} className="starter-tail-ic" />
                </button>
              </div>
            </div>
          )}

          {/* Persistent Session Messages */}
          {sessionMessages.map((msg) => {
            if (msg.role === "compaction") {
              return (
                <div
                  key={msg.id}
                  className="compaction-divider"
                  data-testid="compaction-divider"
                >
                  <details>
                    <summary>Контекст сжат · показать сводку</summary>
                    <div className="compaction-summary-body">
                      <MarkdownMessage content={msg.content} compact />
                    </div>
                  </details>
                </div>
              );
            }

            if (msg.role === "user") {
              const isEditing = editingMessageId === msg.id;
              return (
                <div key={msg.id} className="msg-user-wrap">
                  {isEditing ? (
                    <div className="msg-edit-box" data-testid={`msg-edit-box-${msg.id}`}>
                      <textarea
                        className="composer-input"
                        rows={3}
                        value={editingMessageText}
                        autoFocus
                        onChange={(e) => setEditingMessageText(e.target.value)}
                        onKeyDown={(e) => {
                          if (e.key === "Enter" && !e.shiftKey) {
                            e.preventDefault();
                            void requestCommitEdit(msg.id);
                          } else if (e.key === "Escape") {
                            setEditingMessageId(null);
                          }
                        }}
                      />
                      <div style={{ display: "flex", gap: 6, justifyContent: "flex-end" }}>
                        <button
                          type="button"
                          className="m3-btn ghost sm"
                          onClick={() => setEditingMessageId(null)}
                        >
                          Отмена
                        </button>
                        <button
                          type="button"
                          className="m3-btn primary sm"
                          disabled={!editingMessageText.trim()}
                          onClick={() => void requestCommitEdit(msg.id)}
                          data-testid={`msg-edit-save-${msg.id}`}
                        >
                          Сохранить и отправить ↵
                        </button>
                      </div>
                    </div>
                  ) : (
                    <>
                      <div className="msg-user" style={{ whiteSpace: "pre-wrap" }}>
                        {msg.content}
                      </div>
                      {isMainSession && !isStreaming && msg.id > 0 && (
                        <div className="msg-user-actions">
                          <button
                            type="button"
                            className="msg-action-btn"
                            title="Редактировать сообщение (последующие сообщения будут заменены)"
                            onClick={() => {
                              setEditingMessageId(msg.id);
                              setEditingMessageText(msg.content);
                            }}
                            data-testid={`msg-edit-btn-${msg.id}`}
                          >
                            ✎ Изменить
                          </button>
                          <button
                            type="button"
                            className="msg-action-btn danger"
                            title="Удалить сообщение и последующий чат"
                            onClick={() => void requestDeleteMessage(msg.id)}
                            data-testid={`msg-delete-btn-${msg.id}`}
                          >
                            Удалить
                          </button>
                        </div>
                      )}
                    </>
                  )}
                </div>
              );
            }

            const parsed = parseMessageTimeline(msg.content, msg.tool_calls_json);
            return (
              <div key={msg.id} className="msg-agent">
                <AgentTimeline
                  segments={parsed.segments}
                  durationMs={parsed.durationMs}
                  createdAt={msg.created_at}
                  model={parsed.model}
                  copyText={parsed.copyText}
                />
              </div>
            );
          })}

          {liveStream && (
            <div className="msg-agent" data-testid="agent-live-stream">
              <AgentTimeline
                segments={groupStreamBlocks(liveStream.blocks)}
                isStreaming
                streamingFallback="Агент работает…"
              />
            </div>
          )}

          {isCompacting && (
            <div className="compaction-divider">
              <span>Сжимаю контекст сессии…</span>
            </div>
          )}

          {lastError && activeSessionId !== null && (
            <div className="agent-errbox" data-testid="agent-error-bar">
              <div className="agent-errbox-head">
                <strong className="err-title">Ошибка подключения</strong>
                <button
                  type="button"
                  className="ctx-chip-x"
                  title="Скрыть ошибку"
                  aria-label="Скрыть ошибку"
                  onClick={() => clearSessionError(activeSessionId)}
                >
                  ×
                </button>
              </div>
              <p className="agent-errbox-msg" title={lastError}>
                {lastError}
              </p>
              {canRetryLast && (
                <button
                  type="button"
                  className="m3-btn ghost sm"
                  onClick={() => void retryLastPrompt(activeSessionId)}
                >
                  Повторить ↻
                </button>
              )}
            </div>
          )}

          {/* Single live staged summary card with example preview & review jump */}
          {project && ov && pendingStagedCount > 0 && isMainSession && !isStreaming && (
            <div className="staged-result-card" data-testid="agent-staged-card">
              {sampleRow && sampleCand && (
                <>
                  <div className="staged-result-head">
                    <div className="staged-result-loc">
                      <IconFile size={13} />
                      <code>
                        {fileNameById.get(sampleRow.file_id) ?? `#${sampleRow.file_id}`} / #
                        {sampleRow.order_index + 1}
                      </code>
                      {sampleRow.speaker_tag && <strong>{sampleRow.speaker_tag}</strong>}
                    </div>
                    {previewRows.length > 1 && (
                      <div
                        className="staged-result-pager"
                        title={`Загружено примеров: ${previewRows.length}`}
                      >
                        <button
                          type="button"
                          className="icon-btn"
                          aria-label="Предыдущий пример"
                          onClick={() =>
                            setSampleIdx((i) => (i - 1 + previewRows.length) % previewRows.length)
                          }
                        >
                          <IconChevronLeft size={12} />
                        </button>
                        <code data-testid="staged-preview-counter">
                          {safeSampleIdx + 1} / {previewRows.length}
                        </code>
                        <button
                          type="button"
                          className="icon-btn"
                          aria-label="Следующий пример"
                          onClick={() => setSampleIdx((i) => (i + 1) % previewRows.length)}
                        >
                          <IconChevronRight size={12} />
                        </button>
                      </div>
                    )}
                  </div>
                  <div className="staged-result-diff">
                    {sampleDiff.map((ch, idx) =>
                      ch.kind === "del" ? (
                        <del key={idx}>{ch.text}</del>
                      ) : ch.kind === "add" ? (
                        <ins key={idx}>{renderRenpyTokens(ch.text)}</ins>
                      ) : (
                        <span key={idx}>{renderRenpyTokens(ch.text)}</span>
                      ),
                    )}
                  </div>
                </>
              )}
              <div className="staged-result-summary">
                <span className="staged-result-total" data-testid="staged-total-count">
                  {pluralRu(pendingStagedCount, "предложение", "предложения", "предложений")} · весь
                  проект
                  {previewRows.length > 0 && previewRows.length < pendingStagedCount
                    ? ` (примеров: ${previewRows.length})`
                    : ""}
                </span>
                <button
                  type="button"
                  className="m3-btn primary sm"
                  onClick={() => void openProjectStagedReview()}
                  data-testid="agent-review-staged-btn"
                >
                  <span>Проверить</span>
                  <IconArrowRight size={13} />
                </button>
              </div>
            </div>
          )}

          <div ref={feedEndRef} />
        </div>
      </div>

      {/* Pinned Bottom Studio V2 Composer */}
      <div className="composer-wrap" data-testid="agent-bottom-composer">
        <div className="composer-inner">
          <div className="composer" style={{ position: "relative" }}>
            <SlashCommandMenu
              items={slashItems}
              selectedIndex={safeSlashIdx}
              onHover={setSlashIdx}
              onSelect={(cmd) => void applySlashCommand(cmd)}
            />

            {effectiveAttachLabel && sessionKey && (
              <div className="ctx-chip-row">
                <span
                  className="ctx-chip"
                  title="Прикреплённый контекст для агента"
                  data-testid="agent-ctx-chip"
                >
                  <span>{effectiveAttachLabel}</span>
                  <button
                    type="button"
                    className="ctx-chip-x"
                    onClick={() =>
                      setComposerAttachment(sessionKey, {
                        attachment: null,
                        label: null,
                        dismissed: true,
                      })
                    }
                    aria-label="Убрать контекст"
                    data-testid="agent-ctx-chip-remove"
                  >
                    ×
                  </button>
                </span>
              </div>
            )}

            <textarea
              ref={textareaRef}
              className="composer-input"
              rows={2}
              aria-label="Задание агенту"
              placeholder={
                !project
                  ? "Откройте проект, чтобы начать работу с агентом…"
                  : canRetryLast
                    ? "Нажмите «Повторить ↻» (или Enter), либо введите новое сообщение…"
                    : "Задача для агента или / для команд"
              }
              value={composerText}
              disabled={!project || !isMainSession}
              onChange={(e) => {
                setComposerText(e.target.value);
                setSlashIdx(0);
                setSlashDismissed(false);
              }}
              onKeyDown={(e) => {
                if (slashItems.length > 0) {
                  if (e.key === "ArrowDown") {
                    e.preventDefault();
                    setSlashIdx((i) => (i + 1) % slashItems.length);
                    return;
                  }
                  if (e.key === "ArrowUp") {
                    e.preventDefault();
                    setSlashIdx((i) => (i - 1 + slashItems.length) % slashItems.length);
                    return;
                  }
                  if (e.key === "Tab" || (e.key === "Enter" && !e.shiftKey)) {
                    e.preventDefault();
                    void applySlashCommand(slashItems[safeSlashIdx]);
                    return;
                  }
                  if (e.key === "Escape") {
                    e.preventDefault();
                    // Escape закрывает меню, оставляя набранный текст нетронутым
                    setSlashDismissed(true);
                    return;
                  }
                }
                if (e.key === "Enter" && !e.shiftKey) {
                  e.preventDefault();
                  void handleSend();
                }
              }}
              data-testid="agent-composer-input"
            />
            <div className="composer-bar">
              <div className="driver-pills">
                <ModelPickerPopover
                  preferredPlacement="top"
                  testIdPrefix="agent-model-picker"
                />
              </div>

              <div className="composer-right-controls">
                <ContextQuotaPopover testIdPrefix="composer-context" />

                {isStreaming ? (
                  <button
                    type="button"
                    className="composer-send-btn stop"
                    title="Остановить генерацию"
                    aria-label="Остановить"
                    onClick={() => void cancelAgentTurn(activeSessionId)}
                    data-testid="stop-prompt-btn"
                  >
                    ■
                  </button>
                ) : !composerText.trim() && canRetryLast ? (
                  <button
                    type="button"
                    className="m3-btn primary sm"
                    onClick={() => void retryLastPrompt(activeSessionId)}
                    data-testid="retry-last-btn"
                  >
                    Повторить ↻
                  </button>
                ) : (
                  <button
                    type="button"
                    className="composer-send-btn"
                    disabled={!project || !isMainSession || !composerText.trim()}
                    title="Отправить (Enter)"
                    aria-label="Отправить"
                    onClick={() => void handleSend()}
                    data-testid="send-prompt-btn"
                  >
                    <IconSend size={14} />
                  </button>
                )}
              </div>
            </div>
          </div>
        </div>
      </div>

      <RewindStagedDialog
        pending={pendingRewind}
        onConfirm={(discard) => void confirmPendingRewind(discard)}
        onCancel={() => setPendingRewind(null)}
      />
    </main>
  );
}
