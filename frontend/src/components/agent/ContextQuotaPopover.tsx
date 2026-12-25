import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { useRetrStore } from "../../store/retr";
import { QuotaLimits } from "../common/QuotaLimits";

/** 108 000 → «108 тыс.», 1 200 000 → «1,2 млн». */
function tokens(n: number): string {
  if (n >= 1_000_000) return `${(n / 1_000_000).toFixed(1).replace(/\.0$/, "").replace(".", ",")} млн`;
  return n >= 1000 ? `${Math.round(n / 1000)} тыс.` : String(n);
}

export interface ContextQuotaPopoverProps {
  compact?: boolean;
  testIdPrefix?: string;
}

/** Заполнение контекста чата в поле ввода, а по нажатию подробности и лимиты подписки. */
export function ContextQuotaPopover({
  compact = false,
  testIdPrefix = "composer-context",
}: ContextQuotaPopoverProps) {
  const sessions = useRetrStore((s) => s.sessions);
  const activeSessionId = useRetrStore((s) => s.activeSessionId);
  const endpoints = useRetrStore((s) => s.endpoints);
  const activeEndpointId = useRetrStore((s) => s.activeEndpointId);
  const endpointModelLimits = useRetrStore((s) => s.endpointModelLimits);
  const harnesses = useRetrStore((s) => s.harnesses);
  const activeHarnessId = useRetrStore((s) => s.activeHarnessId);
  const harnessModels = useRetrStore((s) => s.harnessModels);
  const harnessQuotas = useRetrStore((s) => s.harnessQuotas);
  const harnessQuotasLoading = useRetrStore((s) => s.harnessQuotasLoading);
  const selectedModel = useRetrStore((s) => s.selectedModel);
  const compactingSessionId = useRetrStore((s) => s.compactingSessionId);

  const compactSession = useRetrStore((s) => s.compactSession);
  const loadHarnessQuotas = useRetrStore((s) => s.loadHarnessQuotas);
  const fetchHarnessModels = useRetrStore((s) => s.fetchHarnessModels);
  const setSettingsOpen = useRetrStore((s) => s.setSettingsOpen);

  const [open, setOpen] = useState(false);
  const [coords, setCoords] = useState<{ top: number; left: number; width: number } | null>(null);
  const triggerRef = useRef<HTMLButtonElement>(null);
  const panelRef = useRef<HTMLDivElement>(null);
  const fetchedRef = useRef<Set<string>>(new Set());

  const activeHarness = useMemo(
    () => (activeHarnessId ? (harnesses.find((h) => h.id === activeHarnessId) ?? null) : null),
    [harnesses, activeHarnessId],
  );
  const activeEndpoint = useMemo(
    () =>
      activeHarness
        ? null
        : (endpoints.find((e) => e.id === activeEndpointId) ?? endpoints[0] ?? null),
    [activeHarness, endpoints, activeEndpointId],
  );
  const activeSess = useMemo(
    () => (activeSessionId !== null ? (sessions.find((s) => s.id === activeSessionId) ?? null) : null),
    [sessions, activeSessionId],
  );

  const currentModelId = activeHarness
    ? (selectedModel || activeHarness.default_model || "").trim()
    : (selectedModel || activeEndpoint?.default_model || "").trim();

  const matchedHarnessModel = useMemo(() => {
    if (!activeHarness) return null;
    const list = harnessModels[activeHarness.id] ?? [];
    return (
      list.find(
        (m) =>
          m.id === currentModelId ||
          (m.reasoning_levels?.some((r) => r.model_id_override === currentModelId) ?? false),
      ) ?? null
    );
  }, [activeHarness, harnessModels, currentModelId]);

  const selectedModelContextLimit: number | null = activeHarness
    ? (matchedHarnessModel?.context_limit ?? null)
    : activeEndpoint
      ? (activeEndpoint.context_limit ??
        endpointModelLimits[activeEndpoint.id]?.[currentModelId] ??
        null)
      : null;

  const ctxUsed = activeSess?.context_used ?? 0;
  const sessCtxLimit = activeSess?.context_limit && activeSess.context_limit > 0
    ? activeSess.context_limit
    : null;

  // При неизвестном лимите НЕ подставляем фиктивный 200k — показываем прочерк «—».
  const ctxLimit: number | null =
    selectedModelContextLimit && selectedModelContextLimit > 0
      ? selectedModelContextLimit
      : sessCtxLimit;

  const ctxPct: number | null =
    ctxLimit !== null && ctxLimit > 0
      ? Math.min(100, Math.round((ctxUsed / ctxLimit) * 100))
      : null;

  const updatePosition = useCallback(() => {
    const btn = triggerRef.current;
    if (!btn) return;
    const own = btn.getBoundingClientRect();
    // Над полем ввода, а не поверх него.
    const box = btn.closest(".ask")?.getBoundingClientRect();
    const rect = box ? { right: box.right, top: box.top, bottom: box.bottom } : own;
    const vw = window.innerWidth || 1200;
    const vh = window.innerHeight || 800;
    const panelW = Math.min(360, Math.max(250, vw - 24));
    const measuredH = panelRef.current?.offsetHeight ?? 280;
    const panelH = Math.min(measuredH || 280, vh - 32);

    let left = rect.right - panelW;
    if (left < 12) left = 12;
    if (left + panelW > vw - 12) left = vw - panelW - 12;

    const spaceAbove = rect.top - 12;
    const spaceBelow = vh - rect.bottom - 12;
    const top =
      spaceAbove >= panelH || spaceAbove >= spaceBelow
        ? Math.max(12, rect.top - panelH - 6)
        : Math.min(vh - panelH - 12, rect.bottom + 8);

    setCoords({ top, left, width: panelW });
  }, []);

  useLayoutEffect(() => {
    if (!open) return;
    updatePosition();
  }, [open, updatePosition, harnessQuotas.length, harnessQuotasLoading]);

  useEffect(() => {
    if (!open) {
      fetchedRef.current.clear();
      return;
    }
    void loadHarnessQuotas();
    if (
      activeHarness &&
      activeHarness.installed &&
      activeHarness.supports_model_listing &&
      harnessModels[activeHarness.id] === undefined &&
      !fetchedRef.current.has(activeHarness.id)
    ) {
      fetchedRef.current.add(activeHarness.id);
      void fetchHarnessModels(activeHarness.id, { silent: true });
    }
  }, [open, activeHarness, harnessModels, loadHarnessQuotas, fetchHarnessModels]);

  useEffect(() => {
    if (!open) return;
    const onResize = () => updatePosition();
    const onMouseDown = (e: MouseEvent) => {
      const target = e.target as Node;
      if (triggerRef.current?.contains(target) || panelRef.current?.contains(target)) return;
      setOpen(false);
    };
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        e.stopPropagation();
        setOpen(false);
      }
    };
    window.addEventListener("resize", onResize);
    window.addEventListener("scroll", onResize, true);
    document.addEventListener("mousedown", onMouseDown);
    window.addEventListener("keydown", onKeyDown);
    return () => {
      window.removeEventListener("resize", onResize);
      window.removeEventListener("scroll", onResize, true);
      document.removeEventListener("mousedown", onMouseDown);
      window.removeEventListener("keydown", onKeyDown);
    };
  }, [open, updatePosition]);

  const activeQuota = activeHarness
    ? harnessQuotas.find((q) => q.harness_id === activeHarness.id) ?? null
    : null;

  return (
    <>
      <button
        ref={triggerRef}
        type="button"
        className={`ctx-trigger ${ctxPct !== null && ctxPct >= 80 ? "is-high" : ""}`}
        aria-haspopup="dialog"
        aria-expanded={open}
        aria-label={ctxPct === null ? "Контекст чата" : `Контекст чата: ${ctxPct}%`}
        title="Контекст чата и лимиты подписки"
        onClick={() => setOpen((v) => !v)}
        data-testid={`${testIdPrefix}-trigger`}
      >
        {!compact && "контекст "}
        <span data-testid={`${testIdPrefix}-pct`}>{ctxPct !== null ? `${ctxPct}%` : "—"}</span>
      </button>

      {open &&
        createPortal(
          <div
            ref={panelRef}
            className="ctx-popover bracket"
            role="dialog"
            aria-label="Контекст чата и лимиты подписки"
            data-testid={`${testIdPrefix}-popover`}
            style={{ top: coords?.top ?? 120, left: coords?.left ?? 24, width: coords?.width ?? 360 }}
          >
            <div className="ctx-total">
              {ctxPct !== null && <b>{ctxPct}%</b>}
              <span data-testid={`${testIdPrefix}-value`}>
                {ctxLimit !== null
                  ? `${tokens(ctxUsed)} из ${tokens(ctxLimit)} токенов`
                  : `${tokens(ctxUsed)} токенов, размер контекста модели неизвестен`}
              </span>
            </div>
            {ctxPct !== null && (
              <span className="gauge is-large">
                <i className={ctxPct >= 80 ? "is-high" : ""} style={{ width: `${ctxPct}%` }} />
              </span>
            )}
            {activeHarness ? (
              <p>Программа сжимает контекст сама</p>
            ) : (
              activeSess && (
                <button
                  type="button"
                  className="btn"
                  disabled={compactingSessionId === activeSess.id || ctxUsed === 0}
                  onClick={() => void compactSession(activeSess.id)}
                  data-testid={`${testIdPrefix}-compact-btn`}
                >
                  {compactingSessionId === activeSess.id ? "Сжимаю" : "Сжать контекст"}
                </button>
              )
            )}

            {activeHarness && (
              <section data-testid={`${testIdPrefix}-quotas-section`}>
                <header>
                  <strong>
                    Лимиты {activeHarness.name}
                    {activeQuota?.plan ? `, ${activeQuota.plan}` : ""}
                  </strong>
                  <button
                    type="button"
                    className="btn is-quiet"
                    onClick={() => {
                      setOpen(false);
                      setSettingsOpen(true, "connections");
                    }}
                    data-testid={`${testIdPrefix}-quotas-all-btn`}
                  >
                    Все
                  </button>
                </header>
                {activeQuota ? (
                  <QuotaLimits
                    quota={activeQuota}
                    testId={`${testIdPrefix}-quota-${activeQuota.harness_id}`}
                  />
                ) : (
                  <p data-testid={`${testIdPrefix}-quota-empty`}>
                    {harnessQuotasLoading
                      ? "Узнаю лимиты"
                      : activeHarness.kind === "opencode" || activeHarness.kind === "pi"
                        ? "Эта программа не сообщает лимиты"
                        : "Появятся после входа или первого ответа"}
                  </p>
                )}
              </section>
            )}
          </div>,
          document.body,
        )}
    </>
  );
}
