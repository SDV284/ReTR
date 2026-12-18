import { useEffect } from "react";
import { useRetrStore } from "../../store/retr";
import {
  installAvailableUpdate,
  skipAvailableUpdate,
  updateChannelLabel,
  useUpdateStore,
} from "../../updates";
import { IconClose } from "./Icons";

function fmtBytes(bytes: number): string {
  if (bytes >= 1024 * 1024) {
    return `${(bytes / (1024 * 1024)).toFixed(1)} МБ`;
  }
  if (bytes >= 1024) {
    return `${Math.round(bytes / 1024)} КБ`;
  }
  return `${bytes} Б`;
}

/** Модальное окно обновления ReTR с Changelog, «Пропустить эту версию» и прогресс-баром скачивания. */
export function UpdateModal() {
  const available = useUpdateStore((s) => s.available);
  const modalOpen = useUpdateStore((s) => s.modalOpen);
  const phase = useUpdateStore((s) => s.phase);
  const downloadedBytes = useUpdateStore((s) => s.downloadedBytes);
  const totalBytes = useUpdateStore((s) => s.totalBytes);
  const error = useUpdateStore((s) => s.error);
  const setModalOpen = useUpdateStore((s) => s.setModalOpen);

  const streamingBySession = useRetrStore((s) => s.streamingBySession);
  const batchJobs = useRetrStore((s) => s.batchJobs);

  const busy = phase === "downloading" || phase === "installing";

  useEffect(() => {
    if (!modalOpen || busy) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") setModalOpen(false);
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [modalOpen, busy, setModalOpen]);

  if (!modalOpen || !available) return null;

  const hasRunningJobs =
    Object.keys(streamingBySession).length > 0 ||
    batchJobs.some((j) => j.status === "running");

  const pct =
    phase === "installing"
      ? 100
      : totalBytes && totalBytes > 0
        ? Math.min(100, Math.round((downloadedBytes / totalBytes) * 100))
        : null;

  return (
    <div
      className="modal-backdrop"
      data-testid="update-modal"
      onMouseDown={(e) => {
        if (!busy && e.target === e.currentTarget) setModalOpen(false);
      }}
    >
      <div
        className="modal-card"
        style={{ width: "min(520px, 100%)", maxHeight: "82vh" }}
        role="dialog"
        aria-modal="true"
        aria-label={`Доступно обновление v${available.version}`}
      >
        <div className="hud-row">
          <div style={{ display: "flex", flexDirection: "column", gap: 2 }}>
            <div style={{ display: "flex", alignItems: "center", gap: 8, flexWrap: "wrap" }}>
              <strong className="modal-head">Доступно обновление ReTR v{available.version}</strong>
              <span
                className={`badge ${available.channel === "nightly" ? "warn" : "ok"}`}
                data-testid="update-channel-badge"
              >
                {updateChannelLabel(available.channel)}
              </span>
            </div>
            <span className="hud-muted">
              Текущая версия: v{available.currentVersion}
              {available.date ? ` · ${available.date.slice(0, 10)}` : ""}
            </span>
          </div>
          {!busy && (
            <button
              type="button"
              className="icon-btn"
              onClick={() => setModalOpen(false)}
              aria-label="Закрыть"
            >
              <IconClose size={14} />
            </button>
          )}
        </div>

        {hasRunningJobs && (
          <div className="modal-highlight" data-testid="update-running-jobs-warn">
            Сейчас выполняются активные задачи агента или батча — перезапуск остановит их.
          </div>
        )}

        <div
          style={{
            background: "var(--s-low)",
            border: "1px solid var(--outline-var)",
            borderRadius: "var(--r-chip)",
            padding: "10px 12px",
            maxHeight: 240,
            overflowY: "auto",
            fontSize: 12,
            lineHeight: 1.5,
            whiteSpace: "pre-wrap",
            color: "var(--text-var)",
          }}
          data-testid="update-changelog"
        >
          {available.body?.trim() ? available.body.trim() : "Описание изменений не указано."}
        </div>

        {(phase === "downloading" || phase === "installing") && (
          <div
            style={{ display: "flex", flexDirection: "column", gap: 6 }}
            data-testid="update-progress"
          >
            <div className="hud-row">
              <span className="hud-muted">
                {phase === "installing" ? "Установка и перезапуск…" : "Загрузка обновления…"}
              </span>
              <span className="hud-mono">
                {phase === "installing"
                  ? "100%"
                  : totalBytes && totalBytes > 0
                    ? `${fmtBytes(downloadedBytes)} / ${fmtBytes(totalBytes)} (${pct}%)`
                    : fmtBytes(downloadedBytes)}
              </span>
            </div>
            <div className="mini-bar">
              <span style={{ width: `${pct ?? 30}%` }} />
            </div>
          </div>
        )}

        {phase === "error" && error && (
          <div className="hud-muted" style={{ color: "var(--error)" }} data-testid="update-error">
            Ошибка установки: {error}
          </div>
        )}

        <div className="modal-actions" style={{ justifyContent: "space-between" }}>
          <button
            type="button"
            className="m3-btn ghost sm"
            disabled={busy}
            onClick={() => void skipAvailableUpdate()}
            data-testid="update-skip-btn"
          >
            Пропустить эту версию
          </button>
          <div style={{ display: "flex", gap: 8 }}>
            <button
              type="button"
              className="m3-btn ghost sm"
              disabled={busy}
              onClick={() => setModalOpen(false)}
              data-testid="update-later-btn"
            >
              Позже
            </button>
            <button
              type="button"
              className="m3-btn primary sm"
              disabled={busy}
              onClick={() => void installAvailableUpdate()}
              data-testid="update-install-btn"
            >
              {busy
                ? phase === "installing"
                  ? "Установка…"
                  : "Загрузка…"
                : "Установить и перезапустить"}
            </button>
          </div>
        </div>
      </div>
    </div>
  );
}
