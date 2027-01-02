import { useMemo, useRef, useState } from "react";
import { plural, quoted, t } from "../../i18n";
import { tb } from "../../i18n/backend";
import type { EntryRow, QaIssue } from "../../api/types";
import { motionOn, useFlip } from "../../motion/motion";
import { useRetrStore } from "../../store/retr";
import { speakerLabel } from "../../utils/speaker";
import { computeWordDiff, renderRenpyTokens } from "../../utils/tokens";
import { lines } from "./workSteps";

/** Штриховка смыкается раньше, чем строка уходит: видно, что решение принято. */
const closing = () => new Promise((r) => window.setTimeout(r, 200));

/** Общая кнопка берёт только такие реплики: остальные человек утверждает по одной. */
const isClean = (row: EntryRow) => {
  const [cand, ...others] = row.pending_staged;
  return (
    others.length === 0 && !cand.is_stale && cand.qa_status === "ok" && cand.qa_issues.length === 0
  );
};

function issueText(issue: QaIssue) {
  const text = tb(issue.message).replace(/`([^`]+)`/g, (_, code: string) => quoted(code));
  return issue.severity === "error"
    ? t("Ошибка: {message}", { message: text[0].toLowerCase() + text.slice(1) })
    : text;
}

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
  const clean = rows.filter(isClean);
  const hidden = Math.max(0, total - rows.length);
  const [closingAll, setClosingAll] = useState(false);
  const card = useRef<HTMLElement>(null);
  useFlip(card);

  if (total === 0) return null;

  // Одним нажатием утверждаем только то, что видно на экране и не вызывает вопросов.
  const approveClean = async () => {
    const staged_ids = clean.map((r) => r.pending_staged[0].id);
    setClosingAll(true);
    if (motionOn()) await closing();
    await acceptScope({ kind: "staged_ids", staged_ids }, true, true);
    setClosingAll(false);
  };

  return (
    <section ref={card} className="decision" data-testid="agent-staged-card">
      <header>
        <strong data-testid="staged-total-count">
          {plural(total, "реплика ждёт решения|реплики ждут решения|реплик ждут решения")}
        </strong>
        {clean.length > 0 && (
          <button
            type="button"
            className="btn is-quiet"
            disabled={busy || closingAll}
            onClick={() => void approveClean()}
            data-testid="agent-approve-all-btn"
          >
            {clean.length < rows.length
              ? t("Утвердить без замечаний, {clean}", { clean: clean.length })
              : hidden > 0
                ? t("Утвердить эти {rows}", { rows: rows.length })
                : t("Утвердить все")}
          </button>
        )}
        <button
          type="button"
          className="btn is-quiet"
          onClick={() => void openReview()}
          data-testid="agent-review-staged-btn"
        >
          {t("В Редактор")}
        </button>
      </header>
      {rows.map((row) =>
        row === selected ? (
          <SelectedRow
            key={row.id}
            row={row}
            speaker={speakerLabel(row, characters)}
            busy={busy || closingAll}
            closed={closingAll && isClean(row)}
          />
        ) : (
          <button
            key={row.id}
            type="button"
            className="decision-row"
            data-flip={row.id}
            onClick={() => setSelectedId(row.id)}
          >
            <i
              className={`state-mark is-staged ${closingAll && isClean(row) ? "is-closing" : ""}`}
            />
            <span className="decision-who">{speakerLabel(row, characters)}</span>
            <span>
              {renderRenpyTokens(row.pending_staged[0].proposed_text)}
              <RowNote row={row} />
            </span>
          </button>
        ),
      )}
      {hidden > 0 && (
        <button type="button" className="decision-more" onClick={() => void openReview()}>
          {t("Ещё")} {lines(hidden)}
        </button>
      )}
    </section>
  );
}

/** Почему свёрнутую реплику стоит открыть. */
function RowNote({ row }: { row: EntryRow }) {
  const [cand, ...others] = row.pending_staged;
  if (others.length > 0)
    return (
      <small>
        {t("вариантов:")} {others.length + 1}
      </small>
    );
  if (cand.is_stale) return <small className="is-warning">{t("устарело")}</small>;
  return cand.qa_issues.map((q, i) => (
    <small key={`${q.code}-${i}`} className="is-warning">
      {renderRenpyTokens(issueText(q))}
    </small>
  ));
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
            {t("Вариант")} {Math.min(variant, count - 1) + 1} {t("из")} {count}
            {t(", показать другой")}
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
            aria-label={t("Перевод")}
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
          <p className="is-warning">{t("Реплика изменилась после этого предложения.")}</p>
        )}
        {cand.qa_issues.map((q, i) => (
          <p key={`${q.code}-${i}`} className="is-warning">
            {renderRenpyTokens(issueText(q))}
          </p>
        ))}
        <div className="btn-row">
          <button
            type="button"
            className="btn is-primary"
            disabled={busy || saving || draft?.trim() === ""}
            onClick={approve}
          >
            {t("Утвердить")}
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
                {t("Отклонить")}
              </button>
              <button
                type="button"
                className="btn is-quiet"
                onClick={() => setDraft(cand.proposed_text)}
              >
                {t("Изменить")}
              </button>
            </>
          ) : (
            <button type="button" className="btn is-quiet" onClick={() => setDraft(null)}>
              {t("Отмена")}
            </button>
          )}
        </div>
      </div>
    </div>
  );
}
