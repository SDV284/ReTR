import { useEffect, useState } from "react";
import { t } from "../../i18n";
import { tb } from "../../i18n/backend";
import type { EntryRow, StepInfo, StepRow } from "../../api/types";
import { api } from "../../api/ipc";
import { useRetrStore } from "../../store/retr";
import { speakerLabel } from "../../utils/speaker";
import { renderRenpyTokens } from "../../utils/tokens";
import { lines, stepFacts, type ToolStep } from "./workSteps";

/** Что внутри шага: факты таблицей и сами реплики. Нажатие на реплику открывает её в «Редакторе». */
export function StepDetails({ step }: { step: ToolStep }) {
  const info = step.info ?? {};
  return (
    <div className="step-details">
      <dl>
        {stepFacts(step).map(([name, value]) => (
          <div key={name}>
            <dt>{name}</dt>
            <dd className={name === t("Инструмент") ? "is-mono" : ""}>{value}</dd>
          </div>
        ))}
      </dl>
      {info.rows && info.rows.length > 0 && <Rows rows={info.rows} />}
      {step.name === "read_scene" && step.ok && info.file_id !== undefined && (
        <ReadRows info={info} />
      )}
    </div>
  );
}

function toRow(e: EntryRow): StepRow {
  return {
    entry_id: e.id,
    file_id: e.file_id,
    n: e.order_index + 1,
    speaker: e.speaker_tag ?? undefined,
    original: e.original_text,
    text: e.current_text,
  };
}

/** Больше в раскрытом шаге не показываем: остальное удобнее смотреть в «Редакторе». */
const MAX_ROWS = 200;

/** Прочитанные реплики в сообщении не хранятся: берём их из проекта, когда шаг раскрыли. */
function ReadRows({ info }: { info: StepInfo }) {
  const [rows, setRows] = useState<StepRow[] | null>(null);
  const { file_id, label, from = 1, to = 0 } = info;
  useEffect(() => {
    let alive = true;
    void api
      .retrQueryEntries({
        file_id,
        scene_label: label ?? null,
        only_staged: false,
        only_conflicts: false,
        only_qa_issues: false,
        only_bookmarked: false,
        exclude_missing: true,
        offset: from - 1,
        limit: Math.min(MAX_ROWS, Math.max(0, to - from + 1)),
      })
      .then((list) => alive && setRows(list.map(toRow)))
      .catch(() => alive && setRows([]));
    return () => {
      alive = false;
    };
  }, [file_id, label, from, to]);
  if (!rows || rows.length === 0) return null;
  const rest = to - from + 1 - rows.length;
  return (
    <>
      <Rows rows={rows} />
      {rest > 0 && (
        <p className="is-dim">
          {t("и ещё")} {lines(rest)}
        </p>
      )}
    </>
  );
}

function Rows({ rows }: { rows: StepRow[] }) {
  const jump = useRetrStore((s) => s.jumpToEntry);
  const characters = useRetrStore((s) => s.bible?.characters);
  return (
    <div className="step-rows">
      {rows.map((r, i) => (
        <button
          key={`${r.entry_id}-${i}`}
          type="button"
          title={t("Открыть реплику")}
          disabled={r.file_id === undefined}
          onClick={() => r.file_id !== undefined && void jump(r.file_id, r.entry_id, "all")}
        >
          <small>
            {r.speaker
              ? speakerLabel({ speaker_tag: r.speaker, block_kind: "dialogue" }, characters)
              : r.n}
          </small>
          <span>
            {r.original && (
              <span className={r.text ? "is-dim" : ""}>{renderRenpyTokens(r.original)}</span>
            )}
            {r.text && <span>{renderRenpyTokens(r.text)}</span>}
            {(r.note || r.stale) && (
              <span className="is-warning">
                {r.stale
                  ? t("Реплику изменили, пока агент работал")
                  : renderRenpyTokens(tb(r.note ?? ""))}
              </span>
            )}
          </span>
        </button>
      ))}
    </div>
  );
}
