import { useEffect, useMemo, useState } from "react";
import { type Msg, msg, quoted, t } from "../../i18n";
import { tb } from "../../i18n/backend";
import type { EntryRow, QaIssue, QaSuppressionRuleRow } from "../../api/types";
import { useRetrStore } from "../../store/retr";
import { renderRenpyTokens } from "../../utils/tokens";

/** Список больше не читается целиком, остальное удобнее разбирать в «Редакторе». */
const SHOWN = 100;

const CHECK_NAMES: Record<string, Msg> = {
  QA_LENGTH_OVERFLOW: msg("Длина строки"),
  QA_GLOSSARY_MISS: msg("Термин из глоссария"),
  QA_UNTRANSLATED: msg("Текст не переведён"),
  QA_LLM_ARTIFACT: msg("Лишний текст от модели"),
  "*": msg("Все предупреждения"),
};

export function IssuesPanel() {
  const files = useRetrStore((s) => s.project?.files);
  const entries = useRetrStore((s) => s.qaEntries);
  const rules = useRetrStore((s) => s.qaRules);
  const loadQaEntries = useRetrStore((s) => s.loadQaEntries);
  const loadQaRules = useRetrStore((s) => s.loadQaRules);
  const recompute = useRetrStore((s) => s.recomputeQa);
  const deleteRule = useRetrStore((s) => s.deleteQaRule);
  const openReview = useRetrStore((s) => s.openProjectQaReview);
  const [openKey, setOpenKey] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  useEffect(() => {
    void loadQaEntries();
    void loadQaRules();
  }, [loadQaEntries, loadQaRules]);

  const fileNames = useMemo(
    () => new Map((files ?? []).map((f) => [f.id, f.rel_tl_path])),
    [files],
  );
  const items = useMemo(
    () => entries.flatMap((row) => row.qa_issues.map((issue) => ({ row, issue }))),
    [entries],
  );

  return (
    <>
      {items.length === 0 && <p className="tool-note">{t("Замечаний нет.")}</p>}
      {items.slice(0, SHOWN).map(({ row, issue }) => {
        const key = `${row.id}-${issue.code}`;
        return (
          <IssueItem
            key={key}
            row={row}
            issue={issue}
            file={fileNames.get(row.file_id) ?? ""}
            open={openKey === key}
            onToggle={() => setOpenKey((k) => (k === key ? null : key))}
          />
        );
      })}
      <div className="btn-row">
        <button
          type="button"
          className="btn"
          disabled={busy}
          onClick={async () => {
            setBusy(true);
            await recompute();
            await loadQaEntries();
            setBusy(false);
          }}
          data-testid="issues-recompute"
        >
          {busy ? t("Проверяю") : t("Проверить заново")}
        </button>
        {items.length > SHOWN && (
          <button type="button" className="btn is-quiet" onClick={() => void openReview()}>
            {t("Все в Редакторе")}
          </button>
        )}
      </div>
      {rules.length > 0 && (
        <section className="muted-checks">
          <h3>{t("Не проверяется")}</h3>
          {rules.map((r) => (
            <div key={r.id}>
              <span title={r.reason}>{ruleText(r)}</span>
              <button type="button" onClick={() => void deleteRule(r.id)}>
                {t("Включить")}
              </button>
            </div>
          ))}
        </section>
      )}
    </>
  );
}

function ruleText(r: QaSuppressionRuleRow): string {
  const where =
    r.scope === "project" ? t("весь проект") : (r.scope_value ?? "").trim() || t("весь проект");
  const what = r.pattern_type === "always" ? "" : `, ${quoted(r.pattern_value)}`;
  return `${CHECK_NAMES[r.qa_code] ? t(CHECK_NAMES[r.qa_code]) : r.qa_code}${what}, ${where}`;
}

function IssueItem({
  row,
  issue,
  file,
  open,
  onToggle,
}: {
  row: EntryRow;
  issue: QaIssue;
  file: string;
  open: boolean;
  onToggle: () => void;
}) {
  const resolve = useRetrStore((s) => s.resolveQaIssue);
  const addRule = useRetrStore((s) => s.upsertQaRule);
  const jump = useRetrStore((s) => s.jumpToEntry);
  const mute = (scope: "file" | "project") =>
    void addRule({
      qa_code: issue.code,
      scope,
      scope_value: scope === "file" ? file : null,
      pattern_type: "always",
      pattern_value: "",
      reason: t("Отключено в разборе замечаний"),
      enabled: true,
    });

  return (
    <section className={`issue ${open ? "is-open" : ""}`}>
      <button type="button" aria-expanded={open} onClick={onToggle}>
        <small>
          {row.scene_label ?? file}, {row.order_index + 1}
        </small>
        <span className={issue.severity === "error" ? "is-warning" : ""}>{tb(issue.message)}</span>
      </button>
      {open && (
        <div>
          <p>{renderRenpyTokens(row.current_text || row.original_text)}</p>
          <button
            type="button"
            className="btn"
            onClick={() => void jump(row.file_id, row.id, "all")}
          >
            {t("Открыть реплику")}
          </button>
          {/* Ошибки ломают игру, поэтому их только исправляют. */}
          {issue.severity === "warning" && (
            <>
              <button
                type="button"
                className="btn is-quiet"
                onClick={() => void resolve(row.id, issue.code, "resolved", t("Проверено вручную"))}
              >
                {t("Всё верно")}
              </button>
              <small>{t("Больше не проверять")}</small>
              <div className="btn-row">
                <button type="button" className="btn is-quiet" onClick={() => mute("file")}>
                  {t("В этом файле")}
                </button>
                <button type="button" className="btn is-quiet" onClick={() => mute("project")}>
                  {t("Во всём проекте")}
                </button>
              </div>
            </>
          )}
        </div>
      )}
    </section>
  );
}
