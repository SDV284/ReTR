import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import type { EntryAttachment, EntryRow } from "../../api/types";
import {
  entryToAttachment,
  formatEntryContextLabel,
  makeSessionStorageKey,
  useRetrStore,
} from "../../store/retr";
import { useUiStore } from "../../store/ui";
import {
  AgentTimeline,
  groupStreamBlocks,
  parseMessageTimeline,
} from "../agent/AgentTimelineBlocks";
import { ContextQuotaPopover } from "../agent/ContextQuotaPopover";
import { MarkdownMessage } from "../agent/MarkdownMessage";
import { ModelPickerPopover } from "../agent/ModelPickerPopover";
import { type PendingRewindAction, RewindStagedDialog } from "../agent/RewindStagedDialog";
import {
  filterSlashCommands,
  type SlashCommandDef,
  SlashCommandMenu,
} from "../agent/SlashCommandMenu";
import { partitionSubagents, SubagentsList } from "../agent/SubagentsList";
import { IconBook, IconClose, IconPlus } from "../common/Icons";

interface WorkbenchRightPanelProps {
  selectedEntry: EntryRow | null;
}

const MIN_WIDTH = 236;
const MAX_WIDTH = 500;

/**
 * Сворачиваемая правая панель Workbench:
 * вкладки «Чат» (мульти-сессии, живой стриминг, контекстный чип `@файл #строка`, компактный ModelPicker + ContextQuota)
 * и «Инспектор» (карточка персонажа из Библии, контекст сцены, AST-ремарки, TM и QA).
 */
export function WorkbenchRightPanel({ selectedEntry }: WorkbenchRightPanelProps) {
  const project = useRetrStore((s) => s.project);
  const bible = useRetrStore((s) => s.bible);
  const selectedFileId = useRetrStore((s) => s.selectedFileId);
  const selectedSceneLabel = useRetrStore((s) => s.selectedSceneLabel);
  const rightPanelTab = useRetrStore((s) => s.rightPanelTab);
  const sessions = useRetrStore((s) => s.sessions);
  const activeSessionId = useRetrStore((s) => s.activeSessionId);
  const messages = useRetrStore((s) => s.messages);
  const messagesSessionId = useRetrStore((s) => s.messagesSessionId);
  const messagesLoading = useRetrStore((s) => s.messagesLoading);
  const streamingBySession = useRetrStore((s) => s.streamingBySession);
  const lastErrorBySession = useRetrStore((s) => s.lastErrorBySession);
  const tmMatch = useRetrStore((s) => s.tmMatch);
  const composerDrafts = useRetrStore((s) => s.composerDrafts);
  const composerAttachments = useRetrStore((s) => s.composerAttachments);

  const setInspectorOpen = useRetrStore((s) => s.setInspectorOpen);
  const setRightPanelTab = useRetrStore((s) => s.setRightPanelTab);
  const setBibleDrawerOpen = useRetrStore((s) => s.setBibleDrawerOpen);
  const setComposerDraft = useRetrStore((s) => s.setComposerDraft);
  const setComposerAttachment = useRetrStore((s) => s.setComposerAttachment);
  const setFeedScroll = useRetrStore((s) => s.setFeedScroll);
  const selectSession = useRetrStore((s) => s.selectSession);
  const createSession = useRetrStore((s) => s.createSession);
  const renameSession = useRetrStore((s) => s.renameSession);
  const sendAgentPrompt = useRetrStore((s) => s.sendAgentPrompt);
  const retryLastPrompt = useRetrStore((s) => s.retryLastPrompt);
  const clearSessionError = useRetrStore((s) => s.clearSessionError);
  const previewMessageRewind = useRetrStore((s) => s.previewMessageRewind);
  const deleteChatMessage = useRetrStore((s) => s.deleteChatMessage);
  const editChatMessage = useRetrStore((s) => s.editChatMessage);
  const runQuickCommand = useRetrStore((s) => s.runQuickCommand);
  const cancelAgentTurn = useRetrStore((s) => s.cancelAgentTurn);
  const setDraft = useRetrStore((s) => s.setDraft);
  const commitDraft = useRetrStore((s) => s.commitDraft);

  const sessionKey = useMemo(
    () => makeSessionStorageKey(project, activeSessionId),
    [project, activeSessionId],
  );
  const [fallbackDraft, setFallbackDraft] = useState("");
  const composerText = sessionKey ? (composerDrafts[sessionKey] ?? "") : fallbackDraft;
  const storedAttach = sessionKey ? composerAttachments[sessionKey] : undefined;
  const fallbackEntryLabel = useMemo(
    () => (selectedEntry ? formatEntryContextLabel(selectedEntry, project?.files) : null),
    [selectedEntry, project?.files],
  );
  const effectiveAttachment: EntryAttachment | null = storedAttach
    ? storedAttach.dismissed
      ? null
      : storedAttach.attachment
    : selectedEntry
      ? entryToAttachment(selectedEntry)
      : null;
  const effectiveAttachLabel: string | null = storedAttach
    ? storedAttach.dismissed
      ? null
      : storedAttach.label
    : fallbackEntryLabel;

  const setComposerText = useCallback(
    (next: string) => {
      if (sessionKey) {
        // Фиксируем текущую реплику за сессией при начале набора черновика, чтобы переключение чатов сохраняло её
        if (next.trim() !== "" && !useRetrStore.getState().composerAttachments[sessionKey] && selectedEntry) {
          setComposerAttachment(sessionKey, {
            attachment: entryToAttachment(selectedEntry),
            label: formatEntryContextLabel(selectedEntry, project?.files),
            dismissed: false,
          });
        }
        setComposerDraft(sessionKey, next);
      } else {
        setFallbackDraft(next);
      }
    },
    [sessionKey, selectedEntry, project?.files, setComposerAttachment, setComposerDraft],
  );

  const [width, setWidth] = useState(332);
  const [slashIdx, setSlashIdx] = useState(0);
  const [slashDismissed, setSlashDismissed] = useState(false);
  const [renamingSession, setRenamingSession] = useState(false);
  const [renameDraft, setRenameDraft] = useState("");
  const [editingMessageId, setEditingMessageId] = useState<number | null>(null);
  const [editingMessageText, setEditingMessageText] = useState("");
  const [pendingRewind, setPendingRewind] = useState<PendingRewindAction | null>(null);
  const feedRef = useRef<HTMLDivElement>(null);
  const feedEndRef = useRef<HTMLDivElement>(null);
  const restoredScrollRef = useRef<string | null>(null);
  const suppressScrollSaveRef = useRef(false);
  const prevMsgStateRef = useRef<{ sessionKey: string | null; count: number }>({
    sessionKey: null,
    count: 0,
  });

  const isHistoryLoaded =
    activeSessionId !== null && messagesSessionId === activeSessionId && !messagesLoading;
  const sessionMessages = isHistoryLoaded ? messages : [];

  const liveStream =
    activeSessionId !== null ? (streamingBySession[activeSessionId] ?? null) : null;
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
  const { running: runningSubagents } = useMemo(
    () => partitionSubagents(sessions, streamingBySession),
    [sessions, streamingBySession],
  );
  const runningSubagentsCount = runningSubagents.length;
  const lastError =
    activeSessionId !== null ? (lastErrorBySession[activeSessionId] ?? null) : null;
  const lastMsg = sessionMessages[sessionMessages.length - 1] ?? null;
  const hasUserMessage = sessionMessages.some((m) => m.role === "user" && m.id > 0);
  const canRetryLast = Boolean(
    project &&
      isMainSession &&
      activeSessionId !== null &&
      !liveStream &&
      hasUserMessage &&
      (Boolean(lastError) || lastMsg?.role === "user"),
  );

  useEffect(() => {
    setSlashDismissed(false);
    setSlashIdx(0);
  }, [sessionKey, rightPanelTab]);

  // Сбрасываем маркер восстановления ДО layout-эффекта восстановления,
  // чтобы уже загруженная история при возврате на вкладку «Чат» не блокировала onScroll.
  useLayoutEffect(() => {
    restoredScrollRef.current = null;
    prevMsgStateRef.current = { sessionKey: null, count: 0 };
  }, [sessionKey, rightPanelTab]);

  useLayoutEffect(() => {
    const el = feedRef.current;
    if (rightPanelTab !== "chat" || !el || !sessionKey || !isHistoryLoaded) return;
    if (restoredScrollRef.current === sessionKey) return;
    restoredScrollRef.current = sessionKey;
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
  }, [sessionKey, isHistoryLoaded, sessionMessages.length, rightPanelTab]);

  const liveStreamText = liveStream?.text ?? "";
  useEffect(() => {
    if (rightPanelTab !== "chat" || !sessionKey || !isHistoryLoaded) return;
    if (restoredScrollRef.current !== sessionKey) return;
    const prev = prevMsgStateRef.current;
    if (prev.sessionKey !== sessionKey) {
      prevMsgStateRef.current = { sessionKey, count: sessionMessages.length };
      return;
    }
    if (sessionMessages.length > prev.count || Boolean(liveStream)) {
      feedEndRef.current?.scrollIntoView?.({ block: "end" });
    }
    prevMsgStateRef.current = { sessionKey, count: sessionMessages.length };
  }, [sessionKey, isHistoryLoaded, sessionMessages.length, liveStream, liveStreamText, rightPanelTab]);

  const activeFileName = useMemo(() => {
    if (!project) return null;
    const fid = selectedEntry?.file_id ?? selectedFileId;
    if (fid === null) return null;
    return project.files.find((f) => f.id === fid)?.rel_tl_path ?? null;
  }, [project, selectedEntry?.file_id, selectedFileId]);

  const contextFallbackLabel = useMemo(() => {
    if (fallbackEntryLabel) return fallbackEntryLabel;
    if (selectedSceneLabel) {
      return `@${selectedSceneLabel}`;
    }
    if (activeFileName) {
      return `@${activeFileName}`;
    }
    return null;
  }, [fallbackEntryLabel, selectedSceneLabel, activeFileName]);

  const matchedCharacter = useMemo(() => {
    if (!selectedEntry?.speaker_tag || !bible) return null;
    const needle = selectedEntry.speaker_tag.trim().toLowerCase();
    return (
      bible.characters.find(
        (c) =>
          c.tag.toLowerCase() === needle ||
          c.original_name.toLowerCase() === needle ||
          c.translated_name.toLowerCase() === needle,
      ) ?? null
    );
  }, [selectedEntry?.speaker_tag, bible]);

  const handleResizeStart = (e: React.MouseEvent) => {
    e.preventDefault();
    const startX = e.clientX;
    const startW = width;
    const maxW = Math.min(MAX_WIDTH, Math.max(MIN_WIDTH, Math.floor(window.innerWidth * 0.42)));
    const onMove = (ev: MouseEvent) => {
      const next = Math.min(maxW, Math.max(MIN_WIDTH, startW + (startX - ev.clientX)));
      setWidth(next);
    };
    const onUp = () => {
      window.removeEventListener("mousemove", onMove);
      window.removeEventListener("mouseup", onUp);
    };
    window.addEventListener("mousemove", onMove);
    window.addEventListener("mouseup", onUp);
  };

  const rawSlashItems = useMemo(() => filterSlashCommands(composerText), [composerText]);
  const slashItems = slashDismissed ? [] : rawSlashItems;
  const safeSlashIdx = slashItems.length > 0 ? Math.min(slashIdx, slashItems.length - 1) : 0;

  const applySlashCommand = async (cmd: SlashCommandDef) => {
    setSlashDismissed(false);
    if (cmd.needsArg) {
      setComposerText(cmd.command);
      setSlashIdx(0);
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
    const attachments: EntryAttachment[] = effectiveAttachment ? [effectiveAttachment] : [];
    const ok = text.startsWith("/")
      ? await runQuickCommand(text, attachments)
      : await sendAgentPrompt(text, attachments);
    if (!ok) return;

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
      setSlashDismissed(false);
      setSlashIdx(0);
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
      message: `Будет удалено сообщений: ${preview.deleted_messages_count} (выбранное и все последующие).`,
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

  return (
    <aside
      className="wb-right-panel"
      style={{ ["--wb-right-w" as string]: `${width}px` }}
      aria-label="Чат и инспектор Workbench"
      data-testid="workbench-right-panel"
    >
      <div
        className="wb-resize-handle"
        onMouseDown={handleResizeStart}
        title="Потяните, чтобы изменить ширину панели"
      />

      {/* Header with Chat / Subagents / Inspector switcher */}
      <div className="wb-side-head">
        <div
          className="m3-segmented wb-right-tabs"
          role="tablist"
          aria-label="Вкладки правой панели Workbench"
        >
          <button
            type="button"
            role="tab"
            aria-selected={rightPanelTab === "chat"}
            className={rightPanelTab === "chat" ? "active" : ""}
            onClick={() => setRightPanelTab("chat")}
            data-testid="wb-tab-chat"
          >
            Чат
          </button>
          <button
            type="button"
            role="tab"
            aria-selected={rightPanelTab === "subagents"}
            className={rightPanelTab === "subagents" ? "active" : ""}
            onClick={() => setRightPanelTab("subagents")}
            data-testid="wb-tab-subagents"
          >
            <span>Субагенты</span>
            {runningSubagentsCount > 0 && (
              <span
                className="wb-tab-count"
                aria-label={`Работающих: ${runningSubagentsCount}`}
                data-testid="wb-subagents-tab-count"
              >
                {runningSubagentsCount}
              </span>
            )}
          </button>
          <button
            type="button"
            role="tab"
            aria-selected={rightPanelTab === "inspector"}
            className={rightPanelTab === "inspector" ? "active" : ""}
            onClick={() => setRightPanelTab("inspector")}
            data-testid="wb-tab-inspector"
          >
            Инспектор
          </button>
        </div>

        <button
          type="button"
          className="icon-btn"
          onClick={() => setInspectorOpen(false)}
          title="Скрыть панель (Ctrl+L)"
          aria-label="Скрыть правую панель"
        >
          <IconClose size={12} />
        </button>
      </div>

      {/* Tab 1: Compact Agent Chat */}
      {rightPanelTab === "chat" && (
        <div className="wb-chat-wrap" data-testid="workbench-chat-tab">
          {sessions.length > 0 && (
            <div className="wb-chat-staged-bar">
              {renamingSession && activeSession ? (
                <input
                  className="m3-input"
                  style={{ flex: 1, minWidth: 0, padding: "2px 6px", fontSize: 11 }}
                  value={renameDraft}
                  autoFocus
                  onChange={(e) => setRenameDraft(e.target.value)}
                  onBlur={() => {
                    const next = renameDraft.trim();
                    setRenamingSession(false);
                    if (next) void renameSession(activeSession.id, next);
                  }}
                  onKeyDown={(e) => {
                    if (e.key === "Enter") {
                      e.preventDefault();
                      const next = renameDraft.trim();
                      setRenamingSession(false);
                      if (next) void renameSession(activeSession.id, next);
                    } else if (e.key === "Escape") {
                      setRenamingSession(false);
                    }
                  }}
                />
              ) : (
                <>
                  <select
                    className="m3-select"
                    style={{ flex: 1, minWidth: 0, padding: "2px 6px", fontSize: 11 }}
                    value={activeSessionId ?? sessions[0].id}
                    onChange={(e) => void selectSession(Number(e.target.value))}
                  >
                    {sessions.map((s) => (
                      <option key={s.id} value={s.id}>
                        {s.kind === "main" ? s.title : `↳ ${s.title}`}
                      </option>
                    ))}
                  </select>
                  {activeSession && activeSession.kind === "main" && (
                    <button
                      type="button"
                      className="icon-btn"
                      title="Переименовать сессию"
                      onClick={() => {
                        setRenameDraft(activeSession.title);
                        setRenamingSession(true);
                      }}
                    >
                      ✎
                    </button>
                  )}
                </>
              )}
              <button
                type="button"
                className="icon-btn"
                title="Новая сессия чата"
                onClick={() => void createSession()}
              >
                <IconPlus size={12} />
              </button>
            </div>
          )}

          {activeSession && activeSession.kind !== "main" && (
            <div className="wb-child-strip" data-testid="wb-child-strip">
              <div className="wb-child-strip-main">
                {backTargetSession && (
                  <button
                    type="button"
                    className="m3-btn ghost sm"
                    onClick={() => void selectSession(backTargetSession.id)}
                    data-testid="wb-child-back-btn"
                  >
                    ← {backTargetSession.title}
                  </button>
                )}
                <span className="badge staged">
                  {activeSession.kind === "batch_worker" ? "Воркер" : "Субагент"}
                </span>
              </div>
              {(activeSession.status === "running" || Boolean(liveStream)) && (
                <button
                  type="button"
                  className="m3-btn danger sm"
                  onClick={() => void cancelAgentTurn(activeSession.id)}
                  data-testid="wb-child-stop-btn"
                >
                  Стоп
                </button>
              )}
            </div>
          )}

          <div
            ref={feedRef}
            className="wb-chat-scroll"
            data-testid="wb-chat-scroll"
            onScroll={(e) => {
              if (!sessionKey || !isHistoryLoaded) return;
              if (restoredScrollRef.current !== sessionKey || suppressScrollSaveRef.current) return;
              setFeedScroll(sessionKey, e.currentTarget.scrollTop);
            }}
          >
            {sessionMessages.length === 0 && !liveStream ? (
              <div className="hud-muted" style={{ padding: "6px 2px", lineHeight: 1.5 }}>
                Чат синхронизирован с Agent. Выберите реплику слева, чтобы прикрепить её как
                контекст, или нажмите <code>Ctrl+K</code> для точечной правки.
              </div>
            ) : (
              sessionMessages.map((msg) => {
                if (msg.role === "compaction") {
                  return (
                    <div key={msg.id} className="compaction-divider">
                      <details>
                        <summary>Контекст сжат</summary>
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
                        <div className="msg-edit-box">
                          <textarea
                            className="composer-input compact"
                            rows={2}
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
                          <div style={{ display: "flex", gap: 4, justifyContent: "flex-end" }}>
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
                            >
                              ↵
                            </button>
                          </div>
                        </div>
                      ) : (
                        <>
                          <div className="msg-user compact" style={{ whiteSpace: "pre-wrap" }}>
                            {msg.content}
                          </div>
                          {isMainSession && !liveStream && msg.id > 0 && (
                            <div className="msg-user-actions">
                              <button
                                type="button"
                                className="msg-action-btn"
                                title="Редактировать"
                                onClick={() => {
                                  setEditingMessageId(msg.id);
                                  setEditingMessageText(msg.content);
                                }}
                              >
                                ✎
                              </button>
                              <button
                                type="button"
                                className="msg-action-btn danger"
                                title="Удалить"
                                onClick={() => void requestDeleteMessage(msg.id)}
                              >
                                ×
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
                  <div key={msg.id} className="msg-agent compact">
                    <AgentTimeline
                      segments={parsed.segments}
                      compact
                      durationMs={parsed.durationMs}
                      createdAt={msg.created_at}
                      model={parsed.model}
                      copyText={parsed.copyText}
                    />
                  </div>
                );
              })
            )}

            {liveStream && (
              <div className="msg-agent compact">
                <AgentTimeline
                  segments={groupStreamBlocks(liveStream.blocks)}
                  compact
                  isStreaming
                  startedAt={liveStream.startedAt}
                />
              </div>
            )}
            <div ref={feedEndRef} />
          </div>

          <div className="wb-chat-composer-wrap">
            {lastError && activeSessionId !== null && (
              <div className="chat-error-bar" style={{ padding: "4px 7px", fontSize: 10.5 }}>
                <span className="chat-error-text" title={lastError}>
                  {lastError}
                </span>
                <button
                  type="button"
                  className="ctx-chip-x"
                  onClick={() => clearSessionError(activeSessionId)}
                  title="Скрыть"
                >
                  ×
                </button>
              </div>
            )}
            <div className="composer compact" style={{ position: "relative" }}>
              <SlashCommandMenu
                items={slashItems}
                selectedIndex={safeSlashIdx}
                onHover={setSlashIdx}
                onSelect={(cmd) => void applySlashCommand(cmd)}
              />
              {(effectiveAttachLabel || (selectedEntry && contextFallbackLabel)) && (
                <div className="ctx-chip-row">
                  {effectiveAttachLabel ? (
                    <span
                      className="ctx-chip"
                      title="Прикреплённый контекст для агента"
                      data-testid="wb-ctx-chip"
                    >
                      <span>{effectiveAttachLabel}</span>
                      <button
                        type="button"
                        className="ctx-chip-x"
                        onClick={() => {
                          if (sessionKey) {
                            setComposerAttachment(sessionKey, {
                              attachment: null,
                              label: null,
                              dismissed: true,
                            });
                          }
                        }}
                        aria-label="Убрать контекст"
                        data-testid="wb-ctx-chip-remove"
                      >
                        ×
                      </button>
                    </span>
                  ) : selectedEntry && contextFallbackLabel ? (
                    <button
                      type="button"
                      className="ctx-chip muted"
                      onClick={() => {
                        if (sessionKey) {
                          setComposerAttachment(sessionKey, {
                            attachment: entryToAttachment(selectedEntry),
                            label: contextFallbackLabel,
                            dismissed: false,
                          });
                        }
                      }}
                      data-testid="wb-ctx-chip-reattach"
                    >
                      + {contextFallbackLabel}
                    </button>
                  ) : null}
                </div>
              )}

              <textarea
                className="composer-input compact"
                rows={2}
                placeholder={
                  isMainSession
                    ? "Спросить агента или / для команд…"
                    : "Просмотр истории субагента (только чтение)"
                }
                value={composerText}
                disabled={!isMainSession}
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
                      setSlashDismissed(true);
                      return;
                    }
                  }
                  if (e.key === "Enter" && !e.shiftKey) {
                    e.preventDefault();
                    void handleSend();
                  }
                }}
              />

              <div className="composer-bar">
                <div className="driver-pills">
                  <ModelPickerPopover
                    compact
                    preferredPlacement="top"
                    testIdPrefix="workbench-model-picker"
                  />
                </div>

                <div className="composer-right-controls">
                  <ContextQuotaPopover compact testIdPrefix="workbench-context" />

                  {liveStream ? (
                    <button
                      type="button"
                      className="m3-btn danger sm"
                      onClick={() => void cancelAgentTurn(activeSessionId)}
                    >
                      Стоп
                    </button>
                  ) : !composerText.trim() && canRetryLast ? (
                    <button
                      type="button"
                      className="m3-btn primary sm"
                      title="Повторить последнее сообщение"
                      onClick={() => void retryLastPrompt(activeSessionId)}
                    >
                      ↻
                    </button>
                  ) : (
                    <button
                      type="button"
                      className="m3-btn primary sm"
                      disabled={!isMainSession || !composerText.trim()}
                      onClick={() => void handleSend()}
                    >
                      ↵
                    </button>
                  )}
                </div>
              </div>
            </div>
          </div>

          <RewindStagedDialog
            pending={pendingRewind}
            onConfirm={(discard) => void confirmPendingRewind(discard)}
            onCancel={() => setPendingRewind(null)}
          />
        </div>
      )}

      {/* Tab 2: Subagents List */}
      {rightPanelTab === "subagents" && (
        <div className="wb-subagents-wrap" data-testid="workbench-subagents-tab">
          <SubagentsList
            testIdPrefix="wb-subagents"
            onSelectSubagent={(sid) => {
              void selectSession(sid);
              setRightPanelTab("chat");
            }}
          />
        </div>
      )}

      {/* Tab 3: Bible Speaker + Context + TM + QA Inspector */}
      {rightPanelTab === "inspector" && (
        <div className="insp-body" data-testid="workbench-inspector-tab">
          {!selectedEntry ? (
            <div className="hud-muted">
              Выберите строку в таблице, чтобы увидеть карточку говорящего, контекст, TM и QA.
            </div>
          ) : (
            <>
              {/* Character card from Translation Bible */}
              <div className="insp-card" data-testid="inspector-character-card">
                <div className="hud-row">
                  <span className="sb-title">Персонаж</span>
                  <button
                    type="button"
                    className="m3-btn ghost sm"
                    style={{ padding: "1px 6px", fontSize: 10.5 }}
                    onClick={() => setBibleDrawerOpen(true, selectedEntry.speaker_tag)}
                    data-testid="inspector-open-bible-btn"
                  >
                    <IconBook size={11} /> Библия
                  </button>
                </div>
                {matchedCharacter ? (
                  <>
                    <div className="insp-char-name">
                      <strong>{matchedCharacter.translated_name}</strong>
                      <span className="hud-muted">
                        ({matchedCharacter.original_name} · {matchedCharacter.tag})
                      </span>
                    </div>
                    {matchedCharacter.speech_style ? (
                      <div className="insp-char-style">{matchedCharacter.speech_style}</div>
                    ) : (
                      <div className="hud-muted">Манера речи не указана</div>
                    )}
                    {Object.keys(matchedCharacter.addressing).length > 0 && (
                      <div className="insp-char-addr">
                        {Object.entries(matchedCharacter.addressing).map(([k, v]) => (
                          <div key={k} className="hud-muted">
                            <code>{k}</code> → {v}
                          </div>
                        ))}
                      </div>
                    )}
                  </>
                ) : (
                  <div className="hud-muted">
                    {selectedEntry.speaker_tag
                      ? `Говорящий «${selectedEntry.speaker_tag}» — нет карточки в Библии`
                      : "Повествование / интерфейс"}
                  </div>
                )}
              </div>

              <div className="insp-card">
                <span className="sb-title">Контекст</span>
                <div className="hud-row">
                  <span className="hud-muted">Сцена</span>
                  <span className="hud-mono">{selectedEntry.scene_label ?? "—"}</span>
                </div>
                {selectedEntry.context?.source_file && (
                  <div className="hud-row">
                    <span className="hud-muted">Источник</span>
                    <span className="hud-mono">
                      {selectedEntry.context.source_file}
                      {selectedEntry.context.line ? `:${selectedEntry.context.line}` : ""}
                    </span>
                  </div>
                )}
                <div className="hud-row">
                  <span className="hud-muted">ID / rev</span>
                  <span className="hud-mono">
                    #{selectedEntry.id} · r{selectedEntry.rev}
                  </span>
                </div>
                {selectedEntry.tl_id && (
                  <div className="hud-row">
                    <span className="hud-muted">tl_id</span>
                    <span className="hud-mono">{selectedEntry.tl_id}</span>
                  </div>
                )}
              </div>

              {selectedEntry.context && selectedEntry.context.stage_directions.length > 0 && (
                <div className="insp-card">
                  <span className="sb-title">Ремарки сцены (AST)</span>
                  {selectedEntry.context.stage_directions.map((d, i) => (
                    <div key={i} className="hud-mono">
                      {d}
                    </div>
                  ))}
                </div>
              )}

              <div className="insp-card">
                <span className="sb-title">Память переводов</span>
                {tmMatch ? (
                  <>
                    <div>{tmMatch.translated_text}</div>
                    <div className="hud-row">
                      <span className="hud-muted">Использований: {tmMatch.hits}</span>
                      <button
                        type="button"
                        className="m3-btn tonal sm"
                        onClick={() => {
                          setDraft(selectedEntry.id, tmMatch.translated_text);
                          void commitDraft(selectedEntry.id);
                        }}
                      >
                        Применить
                      </button>
                    </div>
                  </>
                ) : (
                  <span className="hud-muted">Точных совпадений в TM нет</span>
                )}
              </div>

              <div className="insp-card" data-testid="inspector-qa-card">
                <span className="sb-title">QA</span>
                {selectedEntry.qa_issues.length === 0 ? (
                  <span className="hud-muted">Нет замечаний</span>
                ) : (
                  <div style={{ display: "flex", flexDirection: "column", gap: 6 }}>
                    {selectedEntry.qa_issues.map((iss, idx) => (
                      <div key={idx} className="insp-qa-row">
                        <span className={`badge ${iss.severity === "error" ? "err" : "warn"}`}>
                          {iss.code}
                        </span>
                        <span>{iss.message}</span>
                      </div>
                    ))}
                  </div>
                )}
              </div>
            </>
          )}
        </div>
      )}
    </aside>
  );
}
