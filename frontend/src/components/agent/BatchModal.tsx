import { useRef, useState } from "react";
import type { BatchMode } from "../../api/types";
import { useRetrStore } from "../../store/retr";
import { IconClose } from "../common/Icons";
import { useDialogKeys } from "../common/useDialogKeys";

export function BatchModal() {
  const open = useRetrStore((s) => s.batchModalOpen);
  const project = useRetrStore((s) => s.project);
  if (!open || !project) return null;
  return <BatchModalInner />;
}

function BatchModalInner() {
  const setOpen = useRetrStore((s) => s.setBatchModalOpen);
  const project = useRetrStore((s) => s.project)!;
  const selectedFileId = useRetrStore((s) => s.selectedFileId);
  const activeHarnessId = useRetrStore((s) => s.activeHarnessId);
  const harnesses = useRetrStore((s) => s.harnesses);
  const batchJobs = useRetrStore((s) => s.batchJobs);
  const sessions = useRetrStore((s) => s.sessions);

  const startBatch = useRetrStore((s) => s.startBatch);
  const pauseBatch = useRetrStore((s) => s.pauseBatch);
  const resumeBatch = useRetrStore((s) => s.resumeBatch);
  const cancelBatch = useRetrStore((s) => s.cancelBatch);
  const selectSession = useRetrStore((s) => s.selectSession);

  const [batchMode, setBatchMode] = useState<BatchMode>("auto");
  const [batchScope, setBatchScope] = useState<"project" | "file">("project");
  const [batchChunkSize, setBatchChunkSize] = useState(70);
  const [batchConcurrency, setBatchConcurrency] = useState(0);
  const [batchPrefillTm, setBatchPrefillTm] = useState(true);

  const dialogRef = useRef<HTMLDivElement>(null);
  useDialogKeys(dialogRef, () => setOpen(false));

  const ov = project.overview;
  const activeBatch = batchJobs.find((j) =>
    ["running", "paused", "rate_limited"].includes(j.status),
  );
  const failedBatch = !activeBatch
    ? batchJobs.find((j) => j.status === "failed" && j.done_chunks < j.total_chunks)
    : undefined;

  const activeWorkers = activeBatch
    ? sessions.filter((s) => s.kind === "batch_worker" && s.batch_job_id === activeBatch.id)
    : [];

  let activeModeBadge = "Конвейер";
  if (activeBatch) {
    activeModeBadge = activeBatch.driver_kind === "builtin_api" ? "Конвейер" : "Агент";
    try {
      const parsed = JSON.parse(activeBatch.config_json) as { mode?: BatchMode };
      if (parsed.mode === "pipeline") activeModeBadge = "Конвейер";
      else if (parsed.mode === "autonomous_agent") activeModeBadge = "Агент";
    } catch {
      // ignore
    }
  }

  const activeH = activeHarnessId
    ? (harnesses.find((h) => h.id === activeHarnessId) ?? null)
    : null;
  const activeHKind = activeH?.kind ?? activeHarnessId ?? "";
  const showSubscriptionWarn =
    Boolean(activeH) &&
    ["claude_code", "codex", "antigravity"].includes(activeHKind) &&
    ov.untranslated_count > 300;

  const batchPct =
    activeBatch && activeBatch.total_chunks > 0
      ? Math.round((activeBatch.done_chunks / activeBatch.total_chunks) * 100)
      : 0;

  return (
    <div
      className="modal-backdrop"
      onMouseDown={(e) => {
        if (e.target === e.currentTarget) setOpen(false);
      }}
    >
      <div
        ref={dialogRef}
        className="studio-dialog batch-dialog"
        role="dialog"
        aria-modal="true"
        aria-label="Пакетный перевод"
        data-testid="batch-launch-popover"
      >
        <div className="studio-dlg-head">
          <div className="studio-dlg-title-group">
            <strong>Пакетный перевод</strong>
            <span className="studio-dlg-sub">{project.name}</span>
          </div>
          <button
            type="button"
            className="icon-btn"
            onClick={() => setOpen(false)}
            aria-label="Закрыть окно"
          >
            <IconClose size={13} />
          </button>
        </div>

        <div className="studio-dlg-body">
          {activeBatch ? (
            <div className="batch-active-body">
              <div className="hud-row">
                <strong>
                  Батч #{activeBatch.id} ·{" "}
                  {activeBatch.status === "paused"
                    ? "Пауза"
                    : activeBatch.status === "rate_limited"
                      ? "Ожидание лимита"
                      : "Выполняется"}
                </strong>
                <span className="badge">{activeModeBadge}</span>
              </div>
              <div className="hud-muted">
                Обработано частей: {activeBatch.done_chunks} из {activeBatch.total_chunks}
                {activeBatch.failed_chunks > 0 ? ` · ошибок: ${activeBatch.failed_chunks}` : ""}
              </div>
              <div className="bargraph">
                <i style={{ width: `${batchPct}%` }} />
              </div>

              {activeWorkers.length > 0 && (
                <div className="batch-workers-list">
                  <div className="sb-title">Файловые воркеры</div>
                  {activeWorkers.map((w) => (
                    <button
                      key={w.id}
                      type="button"
                      className="batch-worker-row"
                      onClick={() => {
                        setOpen(false);
                        void selectSession(w.id);
                      }}
                    >
                      <span>{w.title}</span>
                      <span className="hud-mono">{w.status}</span>
                    </button>
                  ))}
                </div>
              )}
            </div>
          ) : (
            <div className="batch-form-body">
              {failedBatch && (
                <div className="batch-pop-warn" data-testid="batch-failed-retry-banner">
                  <div style={{ display: "flex", alignItems: "center", justifyContent: "space-between", gap: 8 }}>
                    <span>
                      Батч #{failedBatch.id} не завершён ({failedBatch.done_chunks}/{failedBatch.total_chunks}
                      {failedBatch.failed_chunks > 0 ? `, ошибок: ${failedBatch.failed_chunks}` : ""}).
                    </span>
                    <button
                      type="button"
                      className="m3-btn primary sm"
                      data-testid="batch-failed-retry-btn"
                      onClick={() => {
                        setOpen(false);
                        void resumeBatch(failedBatch.id);
                      }}
                    >
                      Повторить незавершённые
                    </button>
                  </div>
                </div>
              )}
              <div className="batch-pop-field">
                <span>Режим воркеров (1 воркер = 1 файл)</span>
                <div className="m3-segmented cols-3" role="radiogroup" aria-label="Режим батча">
                  {(
                    [
                      { id: "auto", label: "Авто" },
                      { id: "pipeline", label: "Конвейер" },
                      { id: "autonomous_agent", label: "Агент" },
                    ] as const
                  ).map((opt) => (
                    <button
                      key={opt.id}
                      type="button"
                      role="radio"
                      aria-checked={batchMode === opt.id}
                      className={batchMode === opt.id ? "active" : ""}
                      onClick={() => setBatchMode(opt.id)}
                      data-testid={`batch-mode-${opt.id}`}
                    >
                      {opt.label}
                    </button>
                  ))}
                </div>
                <div className="hud-muted" style={{ fontSize: 11 }}>
                  {batchMode === "pipeline"
                    ? "Горячий KV-кэш: 1 мульти-ходовая история на файл, пачки строк + QA."
                    : batchMode === "autonomous_agent"
                      ? "1 автономный агент на файл через ReTR MCP (без перезапуска на каждый чанк)."
                      : activeHarnessId
                        ? "Авто → Агент на файл (оптимально для внешнего CLI)."
                        : "Авто → Потоковый конвейер с KV-кэшем (оптимально для API)."}
                </div>
              </div>

              {selectedFileId !== null && (
                <label className="batch-pop-field">
                  <span>Область</span>
                  <select
                    className="m3-select"
                    value={batchScope}
                    onChange={(e) => setBatchScope(e.target.value as "project" | "file")}
                  >
                    <option value="project">Весь проект ({ov.untranslated_count} неперев.)</option>
                    <option value="file">
                      Только{" "}
                      {project.files.find((f) => f.id === selectedFileId)?.rel_tl_path ??
                        "выбранный файл"}
                    </option>
                  </select>
                </label>
              )}

              <div className="batch-pop-grid">
                {batchMode !== "autonomous_agent" && (
                  <label className="batch-pop-field">
                    <span>Пачка (строк)</span>
                    <input
                      type="number"
                      className="m3-input"
                      min={15}
                      max={150}
                      step={5}
                      value={batchChunkSize}
                      onChange={(e) =>
                        setBatchChunkSize(Math.max(15, Math.min(150, Number(e.target.value) || 70)))
                      }
                    />
                  </label>
                )}
                <label className="batch-pop-field">
                  <span>Параллельно файлов</span>
                  <select
                    className="m3-select"
                    value={batchConcurrency}
                    onChange={(e) => setBatchConcurrency(Number(e.target.value))}
                  >
                    <option value={0}>Авто</option>
                    <option value={1}>1 файл</option>
                    <option value={2}>2 файла</option>
                    <option value={3}>3 файла</option>
                    <option value={4}>4 файла</option>
                  </select>
                </label>
              </div>

              <label className="batch-pop-check">
                <input
                  type="checkbox"
                  checked={batchPrefillTm}
                  onChange={(e) => setBatchPrefillTm(e.target.checked)}
                />
                <span>Заполнить точные совпадения из памяти переводов (TM pre-fill)</span>
              </label>

              {showSubscriptionWarn && activeH && (
                <div className="batch-pop-warn">
                  Выбран подписочный CLI ({activeH.name}). Для массового перевода{" "}
                  {ov.untranslated_count} строк рекомендуем API Endpoint, чтобы избежать лимитов
                  подписки.
                </div>
              )}
            </div>
          )}
        </div>

        <div className="studio-dlg-foot">
          {activeBatch ? (
            <>
              <button
                type="button"
                className="m3-btn ghost sm"
                onClick={() => {
                  void cancelBatch(activeBatch.id);
                  setOpen(false);
                }}
              >
                Отменить задание
              </button>
              <div style={{ marginLeft: "auto", display: "flex", gap: 6 }}>
                {activeBatch.status === "running" ? (
                  <button
                    type="button"
                    className="m3-btn primary sm"
                    onClick={() => void pauseBatch(activeBatch.id)}
                  >
                    Пауза
                  </button>
                ) : (
                  <button
                    type="button"
                    className="m3-btn primary sm"
                    onClick={() => void resumeBatch(activeBatch.id)}
                  >
                    Продолжить
                  </button>
                )}
              </div>
            </>
          ) : (
            <>
              <button
                type="button"
                className="m3-btn ghost sm"
                style={{ marginLeft: "auto" }}
                onClick={() => setOpen(false)}
              >
                Отмена
              </button>
              <button
                type="button"
                className="m3-btn primary sm"
                data-testid="batch-launch-submit-btn"
                onClick={() => {
                  setOpen(false);
                  void startBatch({
                    file_ids:
                      batchScope === "file" && selectedFileId !== null ? [selectedFileId] : [],
                    mode: batchMode,
                    chunk_size: batchChunkSize,
                    concurrency: batchConcurrency,
                    prefill_tm: batchPrefillTm,
                  });
                }}
              >
                Запустить батч
              </button>
            </>
          )}
        </div>
      </div>
    </div>
  );
}
