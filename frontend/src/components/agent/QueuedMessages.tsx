import { type QueuedMessage, useRetrStore } from "../../store/retr";
import { IconClose } from "../common/Icons";

const NONE: QueuedMessage[] = [];

/** Почему сообщение ещё ждёт. */
function reason(
  queued: QueuedMessage[],
  streaming: boolean,
  failed: boolean,
  step?: string,
): string {
  if (!streaming) {
    const what = queued.length > 1 ? "сообщения не отправлены" : "сообщение не отправлено";
    return failed ? what[0].toUpperCase() + what.slice(1) : `Агент остановлен, ${what}`;
  }
  if (queued.some((m) => m.delivery === "turn")) return "Агент увидит, когда закончит отвечать";
  if (step === "spawn_subagent") return "Агент увидит, когда субагент закончит";
  return "Агент увидит на следующем шаге";
}

/** Сообщения, отправленные во время работы: стоят над полем ввода, пока агент их не прочитал. */
export function QueuedMessages({ onReturn }: { onReturn: (text: string) => void }) {
  const sessionId = useRetrStore((s) => s.activeSessionId);
  const queued = useRetrStore((s) =>
    sessionId === null ? NONE : (s.queuedBySession[sessionId] ?? NONE),
  );
  const streaming = useRetrStore(
    (s) => sessionId !== null && Boolean(s.streamingBySession[sessionId]),
  );
  const failed = useRetrStore(
    (s) => sessionId !== null && Boolean(s.lastErrorBySession[sessionId]),
  );
  const step = useRetrStore((s) => {
    if (sessionId === null) return undefined;
    const blocks = s.streamingBySession[sessionId]?.blocks ?? [];
    const running = blocks.filter((b) => b.type === "tool" && b.ok === undefined).pop();
    return running?.type === "tool" ? running.name : undefined;
  });
  const sendQueued = useRetrStore((s) => s.sendQueued);
  const unqueue = useRetrStore((s) => s.unqueueMessage);

  // Ход закончился сам, сообщение уже уходит следующим.
  const waiting = queued.filter((m) => !m.sending);
  if (sessionId === null || waiting.length === 0) return null;

  return (
    <div className="ask-queue" data-testid="agent-queue">
      {waiting.map((m, i) => {
        const last = i === waiting.length - 1;
        return (
          <div key={m.id} className="queued" data-testid="agent-queued">
            <i className="state-mark" />
            <div>
              <p>{m.text}</p>
              {last && <small>{reason(waiting, streaming, failed, step)}</small>}
            </div>
            <div className="queued-actions">
              {last && (
                <button
                  type="button"
                  className="btn is-quiet"
                  onClick={() => void sendQueued(sessionId)}
                  data-testid="agent-queue-send"
                >
                  {streaming ? "Прервать и отправить" : "Отправить"}
                </button>
              )}
              <button
                type="button"
                className="tool"
                onClick={async () => {
                  if (await unqueue(sessionId, m.id)) onReturn(m.text);
                }}
                title="Не отправлять, вернуть в поле"
                aria-label="Не отправлять"
              >
                <IconClose size={13} />
              </button>
            </div>
          </div>
        );
      })}
    </div>
  );
}
