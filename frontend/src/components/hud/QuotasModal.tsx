import { useEffect, useRef } from "react";
import type { HarnessQuotaInfo } from "../../api/types";
import { useRetrStore } from "../../store/retr";
import { IconClose } from "../common/Icons";
import { useDialogKeys } from "../common/useDialogKeys";

export function fmtResetCountdown(resetsAt: number | null | undefined): string | null {
  if (!resetsAt || resetsAt <= 0) return null;
  const diffSec = resetsAt - Math.floor(Date.now() / 1000);
  if (diffSec <= 60) return "скоро";
  const mins = Math.floor(diffSec / 60);
  if (mins < 60) return `через ${mins}м`;
  const hours = Math.floor(mins / 60);
  const remMins = mins % 60;
  if (hours < 24) return remMins > 0 ? `через ${hours}ч ${remMins}м` : `через ${hours}ч`;
  const days = Math.floor(hours / 24);
  const remHours = hours % 24;
  return remHours > 0 ? `через ${days}д ${remHours}ч` : `через ${days}д`;
}

export function quotaBarClass(pct: number): string {
  if (pct >= 90) return "err";
  if (pct >= 75) return "warn";
  return "";
}

export function QuotaItemCard({
  quota,
  isActive,
  testIdPrefix = "hud-quota",
}: {
  quota: HarnessQuotaInfo;
  isActive?: boolean;
  testIdPrefix?: string;
}) {
  return (
    <div className="hud-quota-item" data-testid={`${testIdPrefix}-${quota.harness_id}`}>
      <div className="hud-row">
        <span style={{ display: "inline-flex", alignItems: "center", gap: 6, minWidth: 0 }}>
          <span className="hud-quota-name">{quota.harness_name}</span>
          {isActive && <span className="badge ok">Активен</span>}
        </span>
        {quota.plan && <span className="badge ok">{quota.plan}</span>}
      </div>
      {quota.windows.map((w, idx) => {
        const pct =
          w.used_percent !== null && w.used_percent !== undefined
            ? Math.round(w.used_percent)
            : null;
        const resetStr = fmtResetCountdown(w.resets_at);
        return (
          <div key={`${quota.harness_id}-${idx}`} className="hud-quota-win">
            <div className="hud-row">
              <span className="hud-muted">{w.label}</span>
              <span
                className="hud-mono"
                title={pct !== null ? `Использовано ${pct}%` : undefined}
              >
                {pct !== null ? `${pct}% исп.` : (w.detail ?? "—")}
                {resetStr ? ` · ${resetStr}` : ""}
              </span>
            </div>
            {pct !== null && (
              <div className="mini-bar">
                <span
                  className={quotaBarClass(pct)}
                  style={{ width: `${Math.min(100, pct)}%` }}
                />
              </div>
            )}
          </div>
        );
      })}
      {quota.note && <div className="hud-muted">{quota.note}</div>}
    </div>
  );
}

/** Модальное окно со сводкой лимитов по всем подключённым CLI-аккаунтам. */
export function QuotasModal() {
  const open = useRetrStore((s) => s.quotasModalOpen);
  const setOpen = useRetrStore((s) => s.setQuotasModalOpen);
  const harnesses = useRetrStore((s) => s.harnesses);
  const activeHarnessId = useRetrStore((s) => s.activeHarnessId);
  const harnessQuotas = useRetrStore((s) => s.harnessQuotas);
  const harnessQuotasLoading = useRetrStore((s) => s.harnessQuotasLoading);
  const loadHarnessQuotas = useRetrStore((s) => s.loadHarnessQuotas);
  const cardRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    if (!open) return;
    void loadHarnessQuotas();
  }, [open, loadHarnessQuotas]);

  useDialogKeys(cardRef, () => setOpen(false), true, open);

  if (!open) return null;

  const quotaById = new Map(harnessQuotas.map((q) => [q.harness_id, q]));
  const installedWithoutQuota = harnesses.filter(
    (h) => h.installed && !quotaById.has(h.id),
  );

  return (
    <div
      className="modal-backdrop"
      data-testid="quotas-modal"
      onMouseDown={(e) => {
        if (e.target === e.currentTarget) setOpen(false);
      }}
    >
      <div
        ref={cardRef}
        className="modal-card"
        style={{ width: "min(520px, 100%)", maxHeight: "82vh" }}
        role="dialog"
        aria-modal="true"
        aria-label="Лимиты всех аккаунтов"
      >
        <div className="hud-row">
          <strong className="modal-head">Лимиты подключённых аккаунтов</strong>
          <div style={{ display: "inline-flex", alignItems: "center", gap: 6 }}>
            <button
              type="button"
              className="m3-btn ghost sm"
              disabled={harnessQuotasLoading}
              onClick={() => void loadHarnessQuotas()}
              data-testid="quotas-modal-refresh-btn"
            >
              {harnessQuotasLoading ? "Обновляю…" : "↻ Обновить"}
            </button>
            <button
              type="button"
              className="icon-btn"
              onClick={() => setOpen(false)}
              aria-label="Закрыть"
            >
              <IconClose size={14} />
            </button>
          </div>
        </div>

        <div
          style={{
            display: "flex",
            flexDirection: "column",
            gap: 10,
            overflowY: "auto",
            paddingRight: 2,
          }}
        >
          {harnessQuotas.length === 0 && installedWithoutQuota.length === 0 ? (
            <div className="hud-muted" style={{ lineHeight: 1.5 }}>
              {harnessQuotasLoading
                ? "Загружаю лимиты CLI…"
                : "Нет подключённых CLI-харнессов с доступной телеметрией лимитов."}
            </div>
          ) : (
            <div className="hud-quota-list">
              {harnessQuotas.map((q) => (
                <QuotaItemCard
                  key={q.harness_id}
                  quota={q}
                  isActive={q.harness_id === activeHarnessId}
                  testIdPrefix="modal-quota"
                />
              ))}
              {installedWithoutQuota.map((h) => (
                <div
                  key={h.id}
                  className="hud-quota-item"
                  data-testid={`modal-quota-empty-${h.id}`}
                >
                  <div className="hud-row">
                    <span style={{ display: "inline-flex", alignItems: "center", gap: 6 }}>
                      <span className="hud-quota-name">{h.name}</span>
                      {h.id === activeHarnessId && <span className="badge ok">Активен</span>}
                    </span>
                    <span className="badge">Нет данных</span>
                  </div>
                  <div className="hud-muted">
                    {h.kind === "opencode" || h.kind === "pi"
                      ? "Этот CLI не отдаёт телеметрию квот."
                      : h.auth_status === "authenticated"
                        ? "Лимиты появятся после обновления или первого хода в чате."
                        : "Войдите в аккаунт через Настройки → Подключения → Программы CLI."}
                  </div>
                </div>
              ))}
            </div>
          )}
        </div>

        <div className="modal-actions">
          <button
            type="button"
            className="m3-btn tonal sm"
            onClick={() => setOpen(false)}
          >
            Закрыть
          </button>
        </div>
      </div>
    </div>
  );
}
