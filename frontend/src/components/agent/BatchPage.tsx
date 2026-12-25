import { useMemo, useState } from "react";
import type { BatchJobSummary, BatchMode, ChatSessionRow } from "../../api/types";
import { useRetrStore } from "../../store/retr";
import { formatPlural } from "../../utils/format";
import { IconCheck, IconChevronDown, IconClose } from "../common/Icons";
import { ErrorStrip, ProgressBar, Row, Segmented, SwitchRow, WorkBar } from "../common/parts";
import { ModelPickerPopover } from "./ModelPickerPopover";
import { isActiveBatch } from "./ProjectsSidebar";
import { lines } from "./workSteps";

const parts = (n: number) => formatPlural(n, "ru", "часть", "части", "частей");

/** Пакетный перевод открывается в центре «Агента» вместо чата. */
export function BatchPage() {
  const project = useRetrStore((s) => s.project);
  const jobs = useRetrStore((s) => s.batchJobs);
  const setOpen = useRetrStore((s) => s.setBatchOpen);
  if (!project) return null;
  const active = jobs.find(isActiveBatch);

  return (
    <main
      className="chat batch"
      aria-label="Пакетный перевод"
      data-testid="batch-page"
      onKeyDown={(e) => {
        if (e.key === "Escape" && !e.defaultPrevented) setOpen(false);
      }}
    >
      <header className="chat-head">
        <h1>Пакетный перевод</h1>
        <small>{project.name}</small>
        <button
          type="button"
          className="tool"
          onClick={() => setOpen(false)}
          title="Закрыть"
          aria-label="Закрыть пакетный перевод"
        >
          <IconClose size={16} />
        </button>
      </header>
      {active ? <RunningBatch job={active} /> : <BatchForm />}
    </main>
  );
}

function RunningBatch({ job }: { job: BatchJobSummary }) {
  const sessions = useRetrStore((s) => s.sessions);
  const pause = useRetrStore((s) => s.pauseBatch);
  const resume = useRetrStore((s) => s.resumeBatch);
  const cancel = useRetrStore((s) => s.cancelBatch);
  const workers = sessions.filter((s) => s.batch_job_id === job.id && s.kind === "batch_worker");
  const running = job.status === "running";
  const pct = job.total_chunks > 0 ? (job.done_chunks / job.total_chunks) * 100 : 0;

  return (
    <>
      <div className="batch-body">
        <section className="batch-total bracket">
          <div>
            <b>{job.done_chunks}</b>
            <span>из {parts(job.total_chunks)}</span>
            {job.failed_chunks > 0 && (
              <span className="is-warning">с ошибкой: {job.failed_chunks}</span>
            )}
          </div>
          {running ? (
            <WorkBar percent={pct} label="Пакетный перевод" />
          ) : (
            <span className="workbar">
              <i className="is-paused" style={{ width: `${pct}%` }} />
            </span>
          )}
        </section>
        {workers.map((w) => (
          <WorkerRow key={w.id} session={w} />
        ))}
      </div>
      <footer className="batch-foot bracket">
        <span>
          {running
            ? "Идёт в фоне, можно работать дальше."
            : job.status === "rate_limited"
              ? "Лимит подписки исчерпан. Продолжите, когда он обновится."
              : "На паузе. Готовое сохранено."}
        </span>
        <button type="button" className="btn is-quiet" onClick={() => void cancel(job.id)}>
          Отменить
        </button>
        {running ? (
          <button type="button" className="btn" onClick={() => void pause(job.id)}>
            Пауза
          </button>
        ) : (
          <button type="button" className="btn is-primary" onClick={() => void resume(job.id)}>
            Продолжить
          </button>
        )}
      </footer>
    </>
  );
}

function WorkerRow({ session }: { session: ChatSessionRow }) {
  const selectSession = useRetrStore((s) => s.selectSession);
  const live = useRetrStore((s) => Boolean(s.streamingBySession[session.id]));
  const running = live || session.status === "running";
  const failed = session.status === "failed";
  return (
    <div className="batch-file" data-testid={`batch-worker-${session.id}`}>
      <i
        className={`state-mark ${running ? "is-running" : session.status === "completed" ? "is-approved" : ""}`}
      />
      <span title={session.title}>{session.title}</span>
      <small className={failed ? "is-warning" : ""}>
        {running
          ? "переводится"
          : failed
            ? "ошибка"
            : session.status === "completed"
              ? "готово"
              : "ждёт"}
      </small>
      <button type="button" className="btn" onClick={() => void selectSession(session.id)}>
        Открыть чат
      </button>
    </div>
  );
}

const MODES = [
  { id: "auto", label: "Авто" },
  { id: "pipeline", label: "Пачками" },
  { id: "autonomous_agent", label: "Агент на файл" },
] as const;

const PARALLEL = ["Авто", "1", "2", "3", "4"].map((label, i) => ({ id: String(i), label }));

function BatchForm() {
  const files = useRetrStore((s) => s.project?.files ?? []);
  const jobs = useRetrStore((s) => s.batchJobs);
  const startBatch = useRetrStore((s) => s.startBatch);
  const resumeBatch = useRetrStore((s) => s.resumeBatch);
  const harness = useRetrStore((s) =>
    s.activeHarnessId ? s.harnesses.find((h) => h.id === s.activeHarnessId) : undefined,
  );

  const pending = useMemo(() => files.filter((f) => f.untranslated_count > 0), [files]);
  const ready = files.length - pending.length;
  // Помним снятые отметки: новые файлы проекта попадают в перевод сами.
  const [skipped, setSkipped] = useState<ReadonlySet<number>>(new Set());
  const [advanced, setAdvanced] = useState(false);
  const [mode, setMode] = useState<BatchMode>("auto");
  const [chunkSize, setChunkSize] = useState(70);
  const [parallel, setParallel] = useState("0");
  const [prefillTm, setPrefillTm] = useState(true);
  const [starting, setStarting] = useState(false);

  const picked = pending.filter((f) => !skipped.has(f.id));
  const total = picked.reduce((n, f) => n + f.untranslated_count, 0);
  const allPicked = picked.length === pending.length;
  const failed = jobs.find((j) => j.status === "failed" && j.done_chunks < j.total_chunks);
  const subscription =
    harness && ["claude_code", "codex", "antigravity"].includes(harness.kind ?? harness.id);

  const toggle = (id: number) =>
    setSkipped((prev) => {
      const next = new Set(prev);
      if (!next.delete(id)) next.add(id);
      return next;
    });

  return (
    <>
      <div className="batch-body">
        {failed && (
          <div data-testid="batch-failed-retry-banner">
            <ErrorStrip
              title="Прошлый перевод не закончен"
              detail={`Готово ${failed.done_chunks} из ${parts(failed.total_chunks)}. Готовое сохранено.`}
            >
              <button
                type="button"
                className="btn"
                onClick={() => void resumeBatch(failed.id)}
                data-testid="batch-failed-retry-btn"
              >
                Закончить
              </button>
            </ErrorStrip>
          </div>
        )}
        {pending.length === 0 ? (
          <p className="batch-empty">Во всех файлах уже есть перевод.</p>
        ) : (
          <div className="batch-table">
            <button
              type="button"
              className="batch-pick is-head"
              role="checkbox"
              aria-checked={allPicked}
              aria-label="Все файлы"
              onClick={() => setSkipped(allPicked ? new Set(pending.map((f) => f.id)) : new Set())}
            >
              <i className="check">{allPicked && <IconCheck size={11} />}</i>
              <span>Файл</span>
              <span />
              <small>Без перевода</small>
            </button>
            {pending.map((f) => {
              const on = !skipped.has(f.id);
              return (
                <button
                  key={f.id}
                  type="button"
                  className="batch-pick"
                  role="checkbox"
                  aria-checked={on}
                  aria-label={`${f.rel_tl_path}, без перевода ${f.untranslated_count}`}
                  onClick={() => toggle(f.id)}
                  data-testid={`batch-file-${f.id}`}
                >
                  <i className="check">{on && <IconCheck size={11} />}</i>
                  <span title={f.rel_tl_path}>{f.rel_tl_path}</span>
                  <ProgressBar progress={f.progress} />
                  <small>{f.untranslated_count}</small>
                </button>
              );
            })}
            {ready > 0 && (
              <p className="batch-ready">
                Уже переведено: {formatPlural(ready, "ru", "файл", "файла", "файлов")}
              </p>
            )}
          </div>
        )}
        <button
          type="button"
          className="more-toggle"
          aria-expanded={advanced}
          onClick={() => setAdvanced((v) => !v)}
          data-testid="batch-advanced"
        >
          Дополнительно
          <IconChevronDown size={12} />
        </button>
        {advanced && (
          <div>
            <Row title="Как переводить" hint={modeHint(mode, Boolean(harness))}>
              <Segmented
                label="Как переводить"
                options={MODES}
                value={mode}
                onChange={setMode}
                testId={(id) => `batch-mode-${id}`}
              />
            </Row>
            {mode !== "autonomous_agent" && (
              <Row title="Реплик в одной пачке" hint="От 15 до 150">
                <input
                  type="number"
                  className="input is-number"
                  aria-label="Реплик в одной пачке"
                  min={15}
                  max={150}
                  step={5}
                  value={chunkSize}
                  onChange={(e) => setChunkSize(Number(e.target.value))}
                  onBlur={() => setChunkSize((n) => Math.max(15, Math.min(150, n || 70)))}
                />
              </Row>
            )}
            <Row title="Файлов одновременно">
              <Segmented
                label="Файлов одновременно"
                options={PARALLEL}
                value={parallel}
                onChange={setParallel}
              />
            </Row>
            <SwitchRow
              title="Сначала подставить из памяти переводов"
              hint="Полные совпадения не тратят запросы к модели"
              checked={prefillTm}
              onChange={setPrefillTm}
            />
          </div>
        )}
      </div>
      <footer className="batch-foot bracket">
        <span>
          <strong>{lines(total)}</strong>
          <small className={subscription && total > 300 ? "is-warning" : ""}>
            {subscription && total > 300
              ? "Может исчерпать лимит подписки, надёжнее ключ API"
              : "Переводы придут как предложения"}
          </small>
        </span>
        <ModelPickerPopover preferredPlacement="top" testIdPrefix="batch-model-picker" />
        <button
          type="button"
          className="btn is-primary"
          disabled={total === 0 || starting}
          onClick={async () => {
            setStarting(true);
            await startBatch({
              file_ids: allPicked ? [] : picked.map((f) => f.id),
              mode,
              chunk_size: Math.max(15, Math.min(150, chunkSize || 70)),
              concurrency: Number(parallel),
              prefill_tm: prefillTm,
            });
            setStarting(false);
          }}
          data-testid="batch-launch-submit-btn"
        >
          Начать перевод
        </button>
      </footer>
    </>
  );
}

function modeHint(mode: BatchMode, cli: boolean): string {
  if (mode === "pipeline") return "Реплики уходят пачками, каждая сразу проверяется";
  if (mode === "autonomous_agent") return "Каждый файл ведёт свой агент со всеми инструментами";
  return cli ? "Для программы: агент на файл" : "Для API: пачками";
}
