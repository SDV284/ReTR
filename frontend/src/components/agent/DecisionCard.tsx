import { useMemo, useRef, useState } from "react";
import type { EntryRow } from "../../api/types";
import { motionOn, useFlip } from "../../motion/motion";
import { useRetrStore } from "../../store/retr";
import { pluralRu } from "../../utils/format";
import { speakerLabel } from "../../utils/speaker";
import { computeWordDiff, renderRenpyTokens } from "../../utils/tokens";
import { lines } from "./workSteps";

/** Штриховка смыкается раньше, чем строка уходит: видно, что решение принято. */
const closing = () => new Promise((r) => window.setTimeout(r, 200));

/** Предложения агента, которые ждут решения: первые прямо в чате, остальные в «Редакторе». */
export function DecisionCard() {
  const total = useRetrStore((s) => s.project?.overview.progress.staged ?? 0);
  const preview = useRetrStore((s) => s.stagedPreview);
  const characters = useRetrStore((s) => s.bible?.characters);
  const busy = useRetrStore((s) => s.bulkActionBusy);
  const acceptScope = useRetrStore((s) => s.acceptScope);
  const openReview = useRetrStore((s) => s.openProjectStagedReview);

  const rows = useMemo(() => preview.filter((e) => e.pending_staged.length > 0), [preview]);
  const [selectedId, setSelectedId] = useState<number | null>(null);
  const selected = rows.find((r) => r.id === selectedId) ?? rows[0] ?? null;
  const hidden = Math.max(0, total - rows.length);
  const [closingAll, setClosingAll] = useState(false);
  const card = useRef<HTMLElement>(null);
  useFlip(card);

  if (total === 0) return null;

  // Одним нажатием утверждаем только то, что видно на экране.
  const approveShown = async () => {
    const staged_ids = rows.flatMap((r) => r.pending_staged.map((c) => c.id));
    setClosingAll(true);
    if (motionOn()) await closing();
    await acceptScope({ kind: "staged_ids", staged_ids }, false, true);
    setClosingAll(false);
  };

  return (
    <section ref={card} className="decision" data-testid="agent-staged-card">
      <header>
        <strong data-testid="staged-total-count">
          {lines(total)} {pluralRu(total, "ждёт", "ждут", "ждут")} решения
        </strong>
        {rows.length > 0 && (
          <button
            type="button"
            className="btn is-quiet"
            disabled={busy || closingAll}
            onClick={() => void approveShown()}
            data-testid="agent-approve-all-btn"
          >
            {hidden > 0 ? `Утвердить эти ${rows.length}` : "Утвердить все"}
          </button>
        )}
        <button
          type="button"
          className="btn is-quiet"
          onClick={() => void openReview()}
          data-testid="agent-review-staged-btn"
        >
          В Редактор
        </button>
      </header>
      {rows.map((row) =>
        row === selected ? (
          <SelectedRow
            key={row.id}
            row={row}
            speaker={speakerLabel(row, characters)}
            busy={busy || closingAll}
            closed={closingAll}
          />
        ) : (
          <button
            key={row.id}
            type="button"
            className="decision-row"
            data-flip={row.id}
            onClick={() => setSelectedId(row.id)}
          >
            <i className={`state-mark is-staged ${closingAll ? "is-closing" : ""}`} />
            <span className="decision-who">{speakerLabel(row, characters)}</span>
            <span>{renderRenpyTokens(row.pending_staged[0].proposed_text)}</span>
          </button>
        ),
      )}
      {hidden > 0 && (
        <button type="button" className="decision-more" onClick={() => void openReview()}>
          Ещё {lines(hidden)}
        </button>
      )}
    </section>
  );
}

function SelectedRow({
  row,
  speaker,
  busy,
  closed,
}: {
  row: EntryRow;
  speaker: string;
  busy: boolean;
  closed: boolean;
}) {
  const acceptSingle = useRetrStore((s) => s.acceptSingle);
  const rejectScope = useRetrStore((s) => s.rejectScope);
  const [variant, setVariant] = useState(0);
  const [draft, setDraft] = useState<string | null>(null);
  const [saving, setSaving] = useState(false);
  const [approved, setApproved] = useState(false);

  const count = row.pending_staged.length;
  const cand = row.pending_staged[Math.min(variant, count - 1)];
  const diff = useMemo(
    () => computeWordDiff(row.current_text, cand.proposed_text),
    [row.current_text, cand.proposed_text],
  );

  const run = async (action: () => Promise<boolean>) => {
    setSaving(true);
    await action();
    setSaving(false);
  };
  const approve = () =>
    void run(async () => {
      setApproved(true);
      if (motionOn()) await closing();
      const ok = await acceptSingle(cand.id, draft?.trim() || null, true);
      setApproved(false);
      return ok;
    });

  return (
    <div className="decision-row is-selected" data-flip={row.id}>
      <i className={`state-mark is-staged ${approved || closed ? "is-closing" : ""}`} />
      <span className="decision-who">{speaker}</span>
      <div>
        {count > 1 && (
          <button
            type="button"
            className="decision-variant"
            onClick={() => {
              setVariant((v) => (v + 1) % count);
              setDraft(null);
            }}
          >
            Вариант {Math.min(variant, count - 1) + 1} из {count}, показать другой
          </button>
        )}
        {draft === null ? (
          <p className="decision-text">
            {diff.map((ch, i) =>
              ch.kind === "del" ? (
                <del key={i}>{renderRenpyTokens(ch.text)}</del>
              ) : ch.kind === "add" && row.current_text ? (
                <ins key={i}>{renderRenpyTokens(ch.text)}</ins>
              ) : (
                <span key={i}>{renderRenpyTokens(ch.text)}</span>
              ),
            )}
          </p>
        ) : (
          <textarea
            autoFocus
            aria-label="Перевод"
            rows={2}
            value={draft}
            onChange={(e) => setDraft(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === "Escape") setDraft(null);
              if (e.key === "Enter" && (e.ctrlKey || e.metaKey) && draft.trim()) approve();
            }}
          />
        )}
        <p className="decision-original">{renderRenpyTokens(row.original_text)}</p>
        {cand.is_stale && (
          <p className="is-warning">Реплика изменилась после этого предложения.</p>
        )}
        {cand.qa_issues.map((q) => (
          <p key={q.code} className="is-warning">
            {q.message}
          </p>
        ))}
        <div className="btn-row">
          <button
            type="button"
            className="btn is-primary"
            disabled={busy || saving || draft?.trim() === ""}
            onClick={approve}
          >
            Утвердить
          </button>
          {draft === null ? (
            <>
              <button
                type="button"
                className="btn"
                disabled={busy || saving}
                onClick={() =>
                  void run(() => rejectScope({ kind: "staged_id", staged_id: cand.id }))
                }
              >
                Отклонить
              </button>
              <button
                type="button"
                className="btn is-quiet"
                onClick={() => setDraft(cand.proposed_text)}
              >
                Изменить
              </button>
            </>
          ) : (
            <button type="button" className="btn is-quiet" onClick={() => setDraft(null)}>
              Отмена
            </button>
          )}
        </div>
      </div>
    </div>
  );
}
