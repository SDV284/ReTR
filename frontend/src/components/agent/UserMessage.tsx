import { useState } from "react";
import { t } from "../../i18n";
import type { ChatMessageRow, MessageRewindPreview } from "../../api/types";
import { useRetrStore } from "../../store/retr";
import { Segmented } from "../common/parts";

type RewindMode = "edit" | "delete";

interface Rewind {
  mode: RewindMode;
  text: string;
  preview: MessageRewindPreview;
}

/** Сообщение пользователя. Изменение и удаление раскрываются на месте и сразу показывают последствия. */
export function UserMessage({
  message,
  editable,
  inserted = false,
}: {
  message: ChatMessageRow;
  editable: boolean;
  /** Агент прочитал его посреди работы: стоит между двумя частями журнала. */
  inserted?: boolean;
}) {
  const previewRewind = useRetrStore((s) => s.previewMessageRewind);
  const deleteMessage = useRetrStore((s) => s.deleteChatMessage);
  const editMessage = useRetrStore((s) => s.editChatMessage);
  const [rewind, setRewind] = useState<Rewind | null>(null);
  const [proposals, setProposals] = useState<"keep" | "discard">("keep");
  const [busy, setBusy] = useState(false);
  // Прочитанное сообщение приходит из карточки над полем ввода, а в старом чате уже стоит на месте.
  const [fresh] = useState(() => inserted && Date.now() / 1000 - message.created_at < 3);

  const start = async (mode: RewindMode) => {
    const preview = await previewRewind(message.session_id, message.id, mode);
    if (!preview) return;
    setProposals("keep");
    setRewind({ mode, text: message.content, preview });
  };

  if (!rewind) {
    return (
      <div
        className={`user-msg ${inserted ? "is-inserted" : ""} ${message.id < 0 || fresh ? "is-sent" : ""}`}
      >
        <p>{message.content}</p>
        {editable && message.id > 0 && (
          <div className="user-msg-actions">
            <button
              type="button"
              onClick={() => void start("edit")}
              data-testid={`msg-edit-btn-${message.id}`}
            >
              {t("Изменить")}
            </button>
            <button
              type="button"
              onClick={() => void start("delete")}
              data-testid={`msg-delete-btn-${message.id}`}
            >
              {t("Удалить")}
            </button>
          </div>
        )}
      </div>
    );
  }

  const { mode, text, preview } = rewind;
  const edit = mode === "edit";
  // При изменении само сообщение остаётся, стираются только следующие.
  const after = Math.max(0, preview.deleted_messages_count - 1);
  const apply = async () => {
    if (busy || (edit && !text.trim())) return;
    setBusy(true);
    const discard = preview.pending_staged_count > 0 && proposals === "discard";
    const ok = edit
      ? await editMessage(message.session_id, message.id, text.trim(), discard)
      : await deleteMessage(message.session_id, message.id, discard);
    setBusy(false);
    if (ok) setRewind(null);
  };

  return (
    <section
      className="rewind bracket"
      aria-label={edit ? t("Изменить сообщение") : t("Удалить сообщение")}
      data-testid={`msg-edit-box-${message.id}`}
      onKeyDown={(e) => {
        if (e.key === "Escape") {
          e.stopPropagation();
          setRewind(null);
        }
      }}
    >
      {edit ? (
        <textarea
          autoFocus
          aria-label={t("Сообщение")}
          rows={2}
          value={text}
          onChange={(e) => setRewind({ ...rewind, text: e.target.value })}
          onKeyDown={(e) => {
            if (e.key === "Enter" && !e.shiftKey) {
              e.preventDefault();
              void apply();
            }
          }}
        />
      ) : (
        <strong>{t("Удалить сообщение?")}</strong>
      )}
      <p>
        {edit && t("Агент начнёт отсюда заново. ")}
        {after > 0 && t("Дальше в чате сотрётся сообщений: {after}.", { after })}
        {!edit && after === 0 && t("После него в чате ничего нет.")}
      </p>
      {preview.pending_staged_count > 0 && (
        <div className="rewind-proposals">
          <span>
            {t("Предложения после него:")} {preview.pending_staged_count}
          </span>
          <Segmented
            label={t("Предложения агента")}
            options={[
              { id: "keep", label: t("Оставить") },
              { id: "discard", label: t("Отменить") },
            ]}
            value={proposals}
            onChange={setProposals}
            testId={(id) => `rewind-${id}-staged-btn`}
          />
        </div>
      )}
      <div className="btn-row is-end">
        <button type="button" className="btn is-quiet" onClick={() => setRewind(null)}>
          {edit ? t("Не менять") : t("Не удалять")}
        </button>
        <button
          type="button"
          className={`btn ${edit ? "is-primary" : "is-danger"}`}
          disabled={busy || (edit && !text.trim())}
          onClick={() => void apply()}
          data-testid={`msg-${edit ? "edit-save" : "delete-confirm"}-${message.id}`}
        >
          {edit ? t("Отправить заново") : t("Удалить")}
        </button>
      </div>
    </section>
  );
}
