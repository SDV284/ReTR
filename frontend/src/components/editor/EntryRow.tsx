import { memo, useMemo, useState } from "react";
import type { EntryRow as Entry, QaIssue } from "../../api/types";
import { useRetrStore } from "../../store/retr";
import { computeWordDiff, renderRenpyTokens } from "../../utils/tokens";
import { IconChevronLeft, IconChevronRight, IconClose } from "../common/Icons";
import { ActionMenu } from "../common/parts";
import {
  approveEntry,
  currentCandidate,
  type EntryState,
  entryState,
  keepAsDraft,
} from "./entryActions";

const MARKS: Record<EntryState, string> = {
  missing: "is-missing",
  staged: "is-staged",
  empty: "",
  draft: "is-draft",
  approved: "is-approved",
};

interface Props {
  entry: Entry;
  speaker: string;
  /** Имя в оригинале, когда `speaker` уже переведён. */
  speakerOriginal: string;
  /** Ремарки сцены перед этой репликой, если они сменились. */
  directions: string[] | null;
}

export const EntryRow = memo(function EntryRow({
  entry,
  speaker,
  speakerOriginal,
  directions,
  selected,
}: Props & { selected: boolean }) {
  return (
    <>
      {directions && (
        <div className="line is-direction">
          <span />
          <code>{directions[0]}</code>
          <span className="line-axis">
            <i className="axis-notch" />
          </span>
          <code>{directions.slice(1).join(", ")}</code>
        </div>
      )}
      {selected ? (
        <SelectedLine entry={entry} speaker={speaker} speakerOriginal={speakerOriginal} />
      ) : (
        <Line entry={entry} speaker={speaker} speakerOriginal={speakerOriginal} />
      )}
    </>
  );
});

type LineProps = Omit<Props, "directions">;

function Speaker({ entry, speaker, speakerOriginal, full }: LineProps & { full?: boolean }) {
  const name = speakerOriginal ? `${speaker} (${speakerOriginal})` : speaker;
  const tag = entry.speaker_tag;
  return (
    <span className="line-who" title={tag && tag !== speaker ? `${name}, тег ${tag}` : name}>
      <span className="who-name">{speaker}</span>
      {full && speakerOriginal && <small>{speakerOriginal}</small>}
      {entry.bookmarked && <i className="bookmark" role="img" aria-label="Закладка" />}
    </span>
  );
}

function Line({ entry, ...who }: LineProps) {
  const draft = useRetrStore((s) => s.drafts[entry.id]);
  const candIndex = useRetrStore((s) => s.candidateIndex[entry.id] ?? 0);
  const state = entryState(entry);
  const cand = currentCandidate(entry, candIndex);
  const unsaved = draft !== undefined && draft !== entry.current_text;
  const text = unsaved ? draft : state === "staged" && cand ? cand.proposed_text : entry.current_text;
  const issue = (cand && state === "staged" ? cand.qa_issues : entry.qa_issues)[0];

  return (
    <div className={`line is-${state}`} data-entry-id={entry.id}>
      <Speaker entry={entry} {...who} />
      <div className="line-original">{renderRenpyTokens(entry.original_text)}</div>
      <span className="line-axis">
        <i className={`state-mark ${MARKS[state]}`} />
      </span>
      <div className="line-text">
        {text ? renderRenpyTokens(text) : <span className="is-dim">Нет перевода</span>}
        {unsaved ? (
          <small className="is-warning">не сохранено</small>
        ) : entry.pending_staged.length > 1 ? (
          <small>вариантов: {entry.pending_staged.length}</small>
        ) : cand?.is_stale ? (
          <small className="is-warning">устарело</small>
        ) : (
          issue && <small className="is-warning">{renderRenpyTokens(issue.message)}</small>
        )}
      </div>
    </div>
  );
}

function SelectedLine({ entry, ...who }: LineProps) {
  const draft = useRetrStore((s) => s.drafts[entry.id]);
  const candIndex = useRetrStore((s) => s.candidateIndex[entry.id] ?? 0);
  const tm = useRetrStore((s) => s.tmMatch);
  const askOpen = useRetrStore((s) => s.inlineEditEntryId === entry.id);
  const setAskOpen = useRetrStore((s) => s.setInlineEditEntryId);
  const askBusy = useRetrStore((s) => s.inlineEditBusy);
  const askAi = useRetrStore((s) => s.runInlineEdit);
  const setDraft = useRetrStore((s) => s.setDraft);
  const clearDraft = useRetrStore((s) => s.clearDraft);
  const commitDraft = useRetrStore((s) => s.commitDraft);
  const cycleCandidate = useRetrStore((s) => s.cycleCandidate);
  const rejectScope = useRetrStore((s) => s.rejectScope);
  const setReviewStatus = useRetrStore((s) => s.setReviewStatus);
  const toggleBookmark = useRetrStore((s) => s.toggleBookmark);
  const attachEntry = useRetrStore((s) => s.attachEntryToActiveSession);
  const setEditorTool = useRetrStore((s) => s.setEditorTool);

  const state = entryState(entry);
  const cand = currentCandidate(entry, candIndex);
  const unsaved = draft !== undefined && draft !== entry.current_text;
  // Набранное человеком важнее: предложение ждёт, пока правку не сохранят или не отменят.
  const showProposal = state === "staged" && cand !== null && !unsaved;
  const editable = unsaved || state === "empty" || state === "draft";
  const text = draft ?? entry.current_text;
  const diff = useMemo(
    () => (cand ? computeWordDiff(entry.current_text, cand.proposed_text) : []),
    [entry.current_text, cand],
  );
  const total = entry.pending_staged.length;

  return (
    <div className={`line is-${state} is-selected bracket`} data-entry-id={entry.id}>
      <Speaker entry={entry} {...who} full />
      <div className="line-original">{renderRenpyTokens(entry.original_text)}</div>
      <span className="line-axis">
        <i className={`state-mark ${MARKS[state]}`} />
      </span>
      <div className="line-text">
        {showProposal && cand && (
          <>
            {total > 1 && (
              <div className="variants">
                <button
                  type="button"
                  className="tool"
                  aria-label="Предыдущий вариант"
                  onClick={() => cycleCandidate(entry.id, total, -1)}
                >
                  <IconChevronLeft size={13} />
                </button>
                Вариант {(candIndex % total) + 1} из {total}
                <button
                  type="button"
                  className="tool"
                  aria-label="Следующий вариант"
                  onClick={() => cycleCandidate(entry.id, total)}
                >
                  <IconChevronRight size={13} />
                </button>
              </div>
            )}
            <div data-testid={`staged-diff-${entry.id}`}>
              {diff.map((ch, i) =>
                ch.kind === "del" ? (
                  <del key={i}>{renderRenpyTokens(ch.text)}</del>
                ) : ch.kind === "add" ? (
                  <ins key={i}>{renderRenpyTokens(ch.text)}</ins>
                ) : (
                  <span key={i}>{renderRenpyTokens(ch.text)}</span>
                ),
              )}
            </div>
            {cand.reason && <p>{cand.reason}</p>}
            {cand.is_stale && (
              <p className="is-warning" data-testid={`staged-stale-${entry.id}`}>
                Вы изменили текст уже после этого предложения.
              </p>
            )}
            <Issues entry={entry} issues={cand.qa_issues} />
          </>
        )}
        {editable && (
          <textarea
            aria-label={`Перевод реплики #${entry.order_index + 1}`}
            placeholder="Введите перевод"
            rows={Math.min(8, Math.max(2, Math.ceil(text.length / 34)))}
            value={text}
            onChange={(e) => setDraft(entry.id, e.target.value)}
            onBlur={() => {
              if (useRetrStore.getState().drafts[entry.id] !== undefined) void commitDraft(entry.id);
            }}
          />
        )}
        {!showProposal && !editable && renderRenpyTokens(entry.current_text)}
        {unsaved && state === "staged" && (
          <p className="is-warning" data-testid={`staged-stale-${entry.id}`}>
            Есть предложение агента. Сохраните или отмените свою правку, чтобы его увидеть.
          </p>
        )}
        {state === "missing" && (
          <p>Этой строки больше нет в игре. Перевод сохранён и вернётся вместе с ней.</p>
        )}
        {!showProposal && state !== "missing" && <Issues entry={entry} issues={entry.qa_issues} own />}
        {state === "empty" && !text && tm && (
          <div className="from-memory">
            <span>
              <small>Так переводили раньше</small>
              {renderRenpyTokens(tm.translated_text)}
            </span>
            <button
              type="button"
              className="btn"
              onClick={() => {
                setDraft(entry.id, tm.translated_text);
                void commitDraft(entry.id);
              }}
            >
              Взять
            </button>
          </div>
        )}
      </div>

      <div className="line-actions is-left">
        <ActionMenu
          label="Ещё действия"
          testId={`entry-menu-${entry.id}`}
          items={[
            {
              id: "chat",
              label: "Обсудить в чате",
              run: () => {
                attachEntry(entry);
                setEditorTool("chat");
              },
            },
            {
              id: "bookmark",
              label: entry.bookmarked ? "Снять закладку" : "Поставить закладку",
              run: () => void toggleBookmark(entry.id, !entry.bookmarked),
            },
            {
              id: "copy",
              label: "Скопировать оригинал",
              run: () => void navigator.clipboard?.writeText(entry.original_text),
            },
          ]}
        />
        {state !== "missing" && (
          <button
            type="button"
            className="btn is-quiet"
            title="Ctrl+K"
            aria-expanded={askOpen}
            onClick={() => setAskOpen(askOpen ? null : entry.id)}
          >
            Править с ИИ
          </button>
        )}
        {showProposal && cand && (
          <button
            type="button"
            className="btn is-quiet"
            onClick={() => void rejectScope({ kind: "staged_id", staged_id: cand.id })}
          >
            Отклонить
          </button>
        )}
        {unsaved && (
          <button
            type="button"
            className="btn is-quiet"
            title="Esc"
            onMouseDown={(e) => e.preventDefault()}
            onClick={() => clearDraft(entry.id)}
          >
            Отменить правку
          </button>
        )}
      </div>
      <div className="line-actions">
        {state === "missing" ? null : state === "approved" && !unsaved ? (
          <button
            type="button"
            className="btn"
            onClick={() => void setReviewStatus(entry.id, "draft")}
          >
            Вернуть в черновик
          </button>
        ) : showProposal || text.trim() ? (
          <>
            <button
              type="button"
              className="btn is-primary"
              title="Ctrl+Shift+Enter"
              onMouseDown={(e) => e.preventDefault()}
              onClick={() => void approveEntry(entry)}
            >
              Утвердить
            </button>
            {(showProposal || unsaved) && (
              <button
                type="button"
                className="btn"
                title="Ctrl+Enter"
                onMouseDown={(e) => e.preventDefault()}
                onClick={() => void keepAsDraft(entry)}
              >
                В черновик
              </button>
            )}
          </>
        ) : (
          <button
            type="button"
            className="btn is-primary"
            disabled={askBusy}
            onClick={() => void askAi([entry.id], "Переведи эту реплику.")}
          >
            {askBusy ? "Перевожу" : "Перевести с ИИ"}
          </button>
        )}
      </div>
      {askOpen && <AskAi entryId={entry.id} />}
    </div>
  );
}

/** Замечания к реплике. Предупреждение к сохранённому тексту можно снять на месте. */
function Issues({ entry, issues, own }: { entry: Entry; issues: QaIssue[]; own?: boolean }) {
  const resolve = useRetrStore((s) => s.resolveQaIssue);
  return issues.map((q, i) => (
    <p key={`${q.code}-${i}`} className="is-warning">
      {renderRenpyTokens(q.message)}
      {own && q.severity === "warning" && (
        <button
          type="button"
          onClick={() => void resolve(entry.id, q.code, "resolved", "Проверено вручную")}
        >
          Всё верно
        </button>
      )}
    </p>
  ));
}

const QUICK_ASKS = ["Короче", "Мягче", "Разговорнее"];

function AskAi({ entryId }: { entryId: number }) {
  const busy = useRetrStore((s) => s.inlineEditBusy);
  const run = useRetrStore((s) => s.runInlineEdit);
  const close = useRetrStore((s) => s.setInlineEditEntryId);
  const [text, setText] = useState("");
  const ask = (what: string) => {
    setText(what);
    if (what.trim()) void run([entryId], what);
  };

  if (busy) {
    return (
      <div className="ask-ai" data-testid={`inline-ctrlk-${entryId}`}>
        <p className="work-note">
          <i className="state-mark is-running" />
          Правлю: {text}
        </p>
      </div>
    );
  }
  return (
    <div className="ask-ai" data-testid={`inline-ctrlk-${entryId}`}>
      <div>
        <input
          autoFocus
          aria-label="Что изменить"
          placeholder="Что изменить в этой реплике"
          value={text}
          onChange={(e) => setText(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === "Enter") ask(text);
            if (e.key === "Escape") close(null);
            e.stopPropagation();
          }}
        />
        <button type="button" className="btn" disabled={!text.trim()} onClick={() => ask(text)}>
          Править
        </button>
        <button type="button" className="tool" onClick={() => close(null)} aria-label="Закрыть">
          <IconClose size={14} />
        </button>
      </div>
      <div>
        {QUICK_ASKS.map((q) => (
          <button key={q} type="button" className="btn is-quiet" onClick={() => ask(q)}>
            {q}
          </button>
        ))}
      </div>
    </div>
  );
}
