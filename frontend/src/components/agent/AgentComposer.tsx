import { useEffect, useMemo, useRef, useState } from "react";
import { t } from "../../i18n";
import type { EntryRow } from "../../api/types";
import {
  entryToAttachment,
  formatEntryContextLabel,
  makeSessionStorageKey,
  type SessionComposerAttachment,
  useRetrStore,
} from "../../store/retr";
import { IconClose, IconSend } from "../common/Icons";
import { ContextQuotaPopover } from "./ContextQuotaPopover";
import { ModelPickerPopover } from "./ModelPickerPopover";
import { QueuedMessages } from "./QueuedMessages";
import { filterSlashCommands, type SlashCommandDef, SlashCommandMenu } from "./SlashCommandMenu";

export const COMPOSER_ID = "agent-ask";

/** Поле ввода чата: текст и вложение помнятся для каждого чата отдельно. */
export function AgentComposer({
  canRetry,
  entry = null,
  compact = false,
}: {
  canRetry: boolean;
  /** Выбранная в «Редакторе» реплика: уходит вместе с сообщением, если её не убрали. */
  entry?: EntryRow | null;
  compact?: boolean;
}) {
  const project = useRetrStore((s) => s.project);
  const activeSessionId = useRetrStore((s) => s.activeSessionId);
  const streaming = useRetrStore((s) =>
    s.activeSessionId === null ? false : Boolean(s.streamingBySession[s.activeSessionId]),
  );
  const runQuickCommand = useRetrStore((s) => s.runQuickCommand);
  const retryLastPrompt = useRetrStore((s) => s.retryLastPrompt);
  const cancelAgentTurn = useRetrStore((s) => s.cancelAgentTurn);
  const setDraft = useRetrStore((s) => s.setComposerDraft);
  const setAttachment = useRetrStore((s) => s.setComposerAttachment);

  const key = useMemo(
    () => makeSessionStorageKey(project, activeSessionId),
    [project, activeSessionId],
  );
  const storedDraft = useRetrStore((s) => (key ? (s.composerDrafts[key] ?? "") : ""));
  const storedAttach = useRetrStore((s) => (key ? s.composerAttachments[key] : undefined));
  // Пока чата нет, текст живёт здесь и не теряется.
  const [looseDraft, setLooseDraft] = useState("");
  const text = key ? storedDraft : looseDraft;
  const fromEntry = useMemo<SessionComposerAttachment | null>(
    () =>
      entry && {
        attachment: entryToAttachment(entry),
        label: formatEntryContextLabel(entry, project?.files),
        dismissed: false,
      },
    [entry, project?.files],
  );
  const attached = storedAttach ? (storedAttach.dismissed ? null : storedAttach) : fromEntry;
  const setText = (next: string) => {
    if (!key) {
      setLooseDraft(next);
      return;
    }
    // Начали писать о реплике: она остаётся за этим чатом, даже если выбрать другую.
    if (next.trim() && !storedAttach && fromEntry) setAttachment(key, fromEntry);
    setDraft(key, next);
  };

  // В «Редакторе» начатое сообщение переходит к реплике, которую выбрали следующей.
  const lastEntryId = useRef(entry?.id);
  useEffect(() => {
    if (!entry || lastEntryId.current === entry.id) return;
    lastEntryId.current = entry.id;
    if (key && fromEntry && !storedAttach?.dismissed && (storedAttach || text.trim())) {
      setAttachment(key, fromEntry);
    }
  }, [entry, key, fromEntry, storedAttach, text, setAttachment]);

  const [slashIdx, setSlashIdx] = useState(0);
  const [slashDismissed, setSlashDismissed] = useState(false);
  const field = useRef<HTMLTextAreaElement>(null);

  useEffect(() => {
    setSlashDismissed(false);
    setSlashIdx(0);
  }, [key]);

  const matches = useMemo(() => filterSlashCommands(text), [text]);
  const commands = slashDismissed ? [] : matches;
  const current = Math.min(slashIdx, Math.max(0, commands.length - 1));

  const applyCommand = async (cmd: SlashCommandDef) => {
    setSlashIdx(0);
    setSlashDismissed(false);
    if (cmd.needsArg) {
      setText(cmd.command);
      field.current?.focus();
      return;
    }
    setText("");
    await runQuickCommand(cmd.command);
  };

  const send = async () => {
    const raw = text;
    if (!raw.trim()) {
      if (canRetry) await retryLastPrompt(activeSessionId);
      return;
    }
    const sentAttach = attached;
    const ok = await runQuickCommand(
      raw.trim(),
      sentAttach?.attachment ? [sentAttach.attachment] : [],
    );
    if (!ok) return;
    // Чистим только отправленное: пока сообщение уходило, могли набрать новое.
    if (!key) {
      setLooseDraft((cur) => (cur === raw ? "" : cur));
      return;
    }
    const now = useRetrStore.getState();
    if (now.composerDrafts[key] === raw) {
      setDraft(key, "");
      setSlashIdx(0);
      setSlashDismissed(false);
    }
    if (sentAttach?.attachment && now.composerAttachments[key]?.label === sentAttach.label) {
      setAttachment(key, null);
    }
  };

  const onKeyDown = (e: React.KeyboardEvent) => {
    if (commands.length > 0) {
      const step = e.key === "ArrowDown" ? 1 : e.key === "ArrowUp" ? -1 : 0;
      if (step !== 0) {
        e.preventDefault();
        setSlashIdx((current + step + commands.length) % commands.length);
        return;
      }
      if (e.key === "Tab" || (e.key === "Enter" && !e.shiftKey)) {
        e.preventDefault();
        void applyCommand(commands[current]);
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
      void send();
    }
  };

  const hasText = Boolean(text.trim());

  return (
    <div className="ask-wrap" data-testid={compact ? "editor-composer" : "agent-bottom-composer"}>
      <QueuedMessages
        onReturn={(returned) => {
          if (!text.trim()) setText(returned);
          field.current?.focus();
        }}
      />
      <div className="ask">
        <SlashCommandMenu
          items={commands}
          selectedIndex={current}
          onHover={setSlashIdx}
          onSelect={(cmd) => void applyCommand(cmd)}
        />
        {attached?.label && key && (
          <span className="ask-chip" data-testid="agent-ctx-chip">
            <span title={attached.label}>{attached.label}</span>
            <button
              type="button"
              onClick={() => setAttachment(key, { attachment: null, label: null, dismissed: true })}
              aria-label={t("Убрать реплику из сообщения")}
              data-testid="agent-ctx-chip-remove"
            >
              <IconClose size={11} />
            </button>
          </span>
        )}
        <textarea
          ref={field}
          id={COMPOSER_ID}
          rows={2}
          aria-label={t("Сообщение агенту")}
          placeholder={
            !project
              ? t("Сначала откройте игру")
              : streaming
                ? t("Можно писать, агент не остановится")
                : entry
                  ? t("Спросить о реплике {order_index}", { order_index: entry.order_index + 1 })
                  : t("Что делаем дальше?")
          }
          value={text}
          disabled={!project}
          onChange={(e) => {
            setText(e.target.value);
            setSlashIdx(0);
            setSlashDismissed(false);
          }}
          onKeyDown={onKeyDown}
          data-testid="agent-composer-input"
        />
        <div className="ask-bar">
          <ModelPickerPopover
            preferredPlacement="top"
            testIdPrefix="agent-model-picker"
            compact={compact}
          />
          <span className="ask-gap" />
          <ContextQuotaPopover testIdPrefix="composer-context" compact={compact} />
          {streaming && hasText && (
            <button
              type="button"
              className="tool"
              onClick={() => void cancelAgentTurn(activeSessionId)}
              title={t("Остановить")}
              aria-label={t("Остановить")}
            >
              <i className="stop-mark" />
            </button>
          )}
          {streaming && !hasText ? (
            <button
              type="button"
              className="ask-send"
              title={t("Остановить")}
              aria-label={t("Остановить")}
              onClick={() => void cancelAgentTurn(activeSessionId)}
              data-testid="stop-prompt-btn"
            >
              <i className="stop-mark" />
            </button>
          ) : (
            <button
              type="button"
              className={`ask-send ${hasText ? "is-ready" : ""}`}
              disabled={!project || !hasText}
              title={t("Отправить (Enter)")}
              aria-label={t("Отправить")}
              onClick={() => void send()}
              data-testid="send-prompt-btn"
            >
              <IconSend size={16} />
            </button>
          )}
        </div>
      </div>
    </div>
  );
}
