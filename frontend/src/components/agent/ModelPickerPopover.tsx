import {
  useCallback,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
} from "react";
import { createPortal } from "react-dom";
import type {
  ApiProtocol,
  DriverKind,
  HarnessDetectedInfo,
  HarnessModelInfo,
  ReasoningMode,
} from "../../api/types";
import { useRetrStore } from "../../store/retr";
import { buildModelOptions, protocolShortLabel } from "../../utils/endpointModels";
import { worksWithoutLogin } from "../../utils/harnessPresets";

export interface ModelPickerPopoverProps {
  compact?: boolean;
  preferredPlacement?: "top" | "bottom";
  testIdPrefix?: string;
}

interface ReasoningMeta {
  value: ReasoningMode;
  label: string;
  shortLabel: string;
  desc: string;
}

const REASONING_META: Record<ReasoningMode, ReasoningMeta> = {
  auto: { value: "auto", label: "Авто", shortLabel: "Авто", desc: "По умолчанию модели" },
  off: { value: "off", label: "Выкл", shortLabel: "Выкл", desc: "Без размышлений, быстро" },
  minimal: { value: "minimal", label: "Минимальный", shortLabel: "Мин.", desc: "Минимальное обдумывание" },
  low: { value: "low", label: "Низкий", shortLabel: "Низк.", desc: "Короткое обдумывание" },
  medium: { value: "medium", label: "Средний", shortLabel: "Сред.", desc: "Баланс качества и скорости" },
  high: { value: "high", label: "Высокий", shortLabel: "Высок.", desc: "Глубокий анализ и правки" },
  xhigh: { value: "xhigh", label: "Очень высокий", shortLabel: "XHigh", desc: "Максимальная глубина анализа" },
  max: { value: "max", label: "Максимум", shortLabel: "Max", desc: "Предельный бюджет размышлений" },
  ultra: { value: "ultra", label: "Ультра", shortLabel: "Ultra", desc: "Глубокий анализ с делегированием" },
};

interface DisplayReasoningOption {
  value: ReasoningMode;
  label: string;
  desc: string;
  isDefault?: boolean;
  modelIdOverride?: string | null;
}

export function reasoningLabel(mode: ReasoningMode): string {
  return REASONING_META[mode]?.label ?? mode;
}

export function reasoningShortLabel(mode: ReasoningMode): string {
  return REASONING_META[mode]?.shortLabel ?? "Авто";
}

function protocolReasoningModes(protocol: ApiProtocol): ReasoningMode[] {
  switch (protocol) {
    case "gemini_native":
      return ["auto", "off", "minimal", "low", "medium", "high"];
    case "anthropic":
      return ["auto", "off", "low", "medium", "high", "xhigh", "max"];
    case "open_ai_compat":
      return ["auto", "off", "minimal", "low", "medium", "high", "xhigh"];
  }
}

function defaultDriverReasoningModes(kind: DriverKind): ReasoningMode[] {
  switch (kind) {
    case "claude_code":
      return ["auto", "low", "medium", "high", "xhigh", "max"];
    case "codex":
      return ["auto", "low", "medium", "high", "xhigh", "max", "ultra"];
    case "pi_rpc":
      return ["auto", "off", "minimal", "low", "medium", "high", "xhigh", "max"];
    case "acp":
      return ["auto", "low", "medium", "high", "xhigh"];
    default:
      return ["auto", "off", "low", "medium", "high"];
  }
}

function protocolReasoningHint(protocol: ApiProtocol): string {
  switch (protocol) {
    case "gemini_native":
      return "Gemini: thinkingConfig";
    case "anthropic":
      return "Anthropic: thinking.budget";
    case "open_ai_compat":
      return "OpenAI: reasoning_effort";
  }
}

function harnessReasoningHint(harness: HarnessDetectedInfo, usesVariantId: boolean): string {
  if (harness.kind === "antigravity" || harness.id === "antigravity" || usesVariantId) {
    return "Вариант модели (ID)";
  }
  switch (harness.driver_kind) {
    case "claude_code":
      return "Claude CLI: --effort";
    case "codex":
      return "Codex: reasoning_effort";
    case "pi_rpc":
      return "pi CLI: --thinking";
    case "acp":
      return "OpenCode ACP · уровень рассуждения";
    default:
      return "CLI default";
  }
}

function formatHarnessVersion(h: HarnessDetectedInfo): string {
  if (!h.installed) return "нет";
  if (!h.version) return "CLI";
  const match = h.version.match(/v?(\d+\.\d+(?:\.\d+)*)/i);
  return match ? `v${match[1]}` : "CLI";
}

function fmtCtx(limit: number | undefined | null): string | null {
  if (!limit || limit <= 0) return null;
  if (limit >= 1_000_000) return `${(limit / 1_000_000).toFixed(limit % 1_000_000 === 0 ? 0 : 1)}M`;
  return `${Math.round(limit / 1000)}k`;
}

function findMatchingHarnessModel(
  models: HarnessModelInfo[],
  modelId: string,
): { model: HarnessModelInfo; matchedReasoning: ReasoningMode | null } | null {
  if (!modelId) return null;
  for (const m of models) {
    if (m.id === modelId) {
      return { model: m, matchedReasoning: null };
    }
    const variant = m.reasoning_levels?.find((r) => r.model_id_override === modelId);
    if (variant) {
      return { model: m, matchedReasoning: variant.value };
    }
  }
  return null;
}

export function ModelPickerPopover({
  compact = false,
  preferredPlacement = "top",
  testIdPrefix = "agent-model-picker",
}: ModelPickerPopoverProps) {
  const endpoints = useRetrStore((s) => s.endpoints);
  const activeEndpointId = useRetrStore((s) => s.activeEndpointId);
  const endpointModels = useRetrStore((s) => s.endpointModels);
  const endpointModelLimits = useRetrStore((s) => s.endpointModelLimits);
  const endpointModelsLoading = useRetrStore((s) => s.endpointModelsLoading);
  const endpointModelsError = useRetrStore((s) => s.endpointModelsError);

  const harnesses = useRetrStore((s) => s.harnesses);
  const activeHarnessId = useRetrStore((s) => s.activeHarnessId);
  const harnessModels = useRetrStore((s) => s.harnessModels);
  const harnessModelsLoading = useRetrStore((s) => s.harnessModelsLoading);
  const harnessModelsError = useRetrStore((s) => s.harnessModelsError);

  const sessions = useRetrStore((s) => s.sessions);
  const activeSessionId = useRetrStore((s) => s.activeSessionId);

  const selectedModel = useRetrStore((s) => s.selectedModel);
  const selectedReasoning = useRetrStore((s) => s.selectedReasoning);

  const setActiveEndpoint = useRetrStore((s) => s.setActiveEndpoint);
  const setActiveHarness = useRetrStore((s) => s.setActiveHarness);
  const setSelectedModel = useRetrStore((s) => s.setSelectedModel);
  const setEndpointDefaultModel = useRetrStore((s) => s.setEndpointDefaultModel);
  const setHarnessDefaultModel = useRetrStore((s) => s.setHarnessDefaultModel);
  const setHarnessModelAndReasoning = useRetrStore((s) => s.setHarnessModelAndReasoning);
  const setSelectedReasoning = useRetrStore((s) => s.setSelectedReasoning);
  const fetchEndpointModels = useRetrStore((s) => s.fetchEndpointModels);
  const fetchHarnessModels = useRetrStore((s) => s.fetchHarnessModels);
  const setSettingsOpen = useRetrStore((s) => s.setSettingsOpen);

  const [open, setOpen] = useState(false);
  const [search, setSearch] = useState("");
  const [coords, setCoords] = useState<{
    top: number;
    left: number;
    width: number;
    maxHeight: number;
  } | null>(null);

  const triggerRef = useRef<HTMLButtonElement>(null);
  const panelRef = useRef<HTMLDivElement>(null);
  const trackRef = useRef<HTMLDivElement>(null);

  // Состояние перетаскивания ползунка привязано к конкретной модели (modelKey)
  const [dragState, setDragState] = useState<{ modelKey: string; index: number } | null>(null);
  const dragRef = useRef<{ modelKey: string; index: number } | null>(null);
  const didPointerCommitRef = useRef(false);

  const activeSession = useMemo(
    () => (activeSessionId !== null ? (sessions.find((s) => s.id === activeSessionId) ?? null) : null),
    [sessions, activeSessionId],
  );
  const isChildSession = Boolean(activeSession && activeSession.kind !== "main");

  const activeHarness = useMemo(
    () => (activeHarnessId ? (harnesses.find((h) => h.id === activeHarnessId) ?? null) : null),
    [harnesses, activeHarnessId],
  );
  const activeEp = useMemo(
    () =>
      activeHarness
        ? null
        : (endpoints.find((e) => e.id === activeEndpointId) ?? endpoints[0] ?? null),
    [activeHarness, endpoints, activeEndpointId],
  );
  const hasAnyHarnessInstalled = useMemo(() => harnesses.some((h) => h.installed), [harnesses]);

  const currentModel = activeHarness
    ? selectedModel || activeHarness.default_model || ""
    : selectedModel || activeEp?.default_model || "";
  const currentReasoning: ReasoningMode =
    selectedReasoning ?? activeHarness?.reasoning ?? activeEp?.reasoning ?? "auto";

  const harnessModelList: HarnessModelInfo[] = useMemo(() => {
    if (!activeHarness) return [];
    const base = harnessModels[activeHarness.id] ?? [];
    const out = [...base];
    const ensurePresent = (candidate: string | undefined) => {
      const t = candidate?.trim();
      if (!t) return;
      if (findMatchingHarnessModel(out, t)) return;
      out.push({ id: t });
    };
    ensurePresent(currentModel);
    ensurePresent(activeHarness.default_model);
    return out;
  }, [activeHarness, harnessModels, currentModel]);

  const matchedHarness = useMemo(
    () => (activeHarness ? findMatchingHarnessModel(harnessModelList, currentModel) : null),
    [activeHarness, harnessModelList, currentModel],
  );

  const effectiveReasoning: ReasoningMode =
    matchedHarness?.matchedReasoning ?? currentReasoning;

  const endpointModelList = useMemo(() => {
    if (activeHarness || !activeEp) return [];
    return buildModelOptions(
      activeEp.protocol,
      endpointModels[activeEp.id],
      currentModel,
      activeEp.default_model,
    );
  }, [activeHarness, activeEp, endpointModels, currentModel]);

  const filteredHarnessModels = useMemo(() => {
    const q = search.trim().toLowerCase();
    if (!q) return harnessModelList;
    return harnessModelList.filter(
      (m) =>
        m.id.toLowerCase().includes(q) ||
        (m.display_name?.toLowerCase().includes(q) ?? false) ||
        (m.reasoning_levels?.some((r) => r.model_id_override?.toLowerCase().includes(q)) ?? false),
    );
  }, [harnessModelList, search]);

  const filteredEndpointModels = useMemo(() => {
    const q = search.trim().toLowerCase();
    if (!q) return endpointModelList;
    return endpointModelList.filter((m) => m.toLowerCase().includes(q));
  }, [endpointModelList, search]);

  const { reasoningSupported, reasoningOptions, usesVariantId } = useMemo<{
    reasoningSupported: boolean;
    reasoningOptions: DisplayReasoningOption[];
    usesVariantId: boolean;
  }>(() => {
    if (activeHarness) {
      const m = matchedHarness?.model ?? null;
      if (m?.supports_reasoning === false || (activeHarness.kind === "opencode" && !m?.reasoning_levels?.length)) {
        return {
          reasoningSupported: false,
          reasoningOptions: [] as DisplayReasoningOption[],
          usesVariantId: false,
        };
      }
      if (m?.reasoning_levels && m.reasoning_levels.length > 0) {
        const hasOverrides = m.reasoning_levels.some((r) => Boolean(r.model_id_override));
        const opts: DisplayReasoningOption[] = m.reasoning_levels.map((lvl) => {
          const meta = REASONING_META[lvl.value] ?? REASONING_META.medium;
          return {
            value: lvl.value,
            label: meta.label,
            desc: lvl.description?.trim() || meta.desc,
            isDefault: m.default_reasoning === lvl.value,
            modelIdOverride: lvl.model_id_override ?? null,
          };
        });
        return {
          reasoningSupported: true,
          reasoningOptions: opts,
          usesVariantId: hasOverrides,
        };
      }
      const fallbackModes = defaultDriverReasoningModes(activeHarness.driver_kind);
      return {
        reasoningSupported: true,
        reasoningOptions: fallbackModes.map((v) => ({
          value: v,
          label: REASONING_META[v].label,
          desc: REASONING_META[v].desc,
        })),
        usesVariantId: false,
      };
    }
    const modes = activeEp
      ? protocolReasoningModes(activeEp.protocol)
      : (["auto", "off", "low", "medium", "high"] as ReasoningMode[]);
    return {
      reasoningSupported: true,
      reasoningOptions: modes.map((v) => ({
        value: v,
        label: REASONING_META[v].label,
        desc: REASONING_META[v].desc,
      })),
      usesVariantId: false,
    };
  }, [activeHarness, matchedHarness, activeEp]);

  // Уникальный ключ текущей модели и её набора рассуждений — защищает от переноса индекса и drag между моделями
  const modelKey = useMemo(() => {
    const srcKey = activeHarness ? `h:${activeHarness.id}` : `e:${activeEp?.id ?? ""}`;
    const baseModel = activeHarness ? (matchedHarness?.model.id ?? currentModel) : currentModel;
    const optsSig = reasoningOptions
      .map((o) => `${o.value}:${o.modelIdOverride ?? ""}`)
      .join(",");
    return `${srcKey}|${baseModel}|${optsSig}`;
  }, [activeHarness, activeEp, matchedHarness, currentModel, reasoningOptions]);

  const modelKeyRef = useRef(modelKey);
  modelKeyRef.current = modelKey;
  const reasoningOptionsRef = useRef(reasoningOptions);
  reasoningOptionsRef.current = reasoningOptions;

  // При смене модели немедленно сбрасываем любое незавершённое перетаскивание
  useEffect(() => {
    dragRef.current = null;
    setDragState(null);
  }, [modelKey]);

  const committedReasoningIdx = useMemo(() => {
    if (!reasoningSupported || reasoningOptions.length === 0) return -1;
    const exact = reasoningOptions.findIndex((o) => o.value === effectiveReasoning);
    if (exact >= 0) return exact;
    const defIdx = reasoningOptions.findIndex((o) => o.isDefault);
    return defIdx >= 0 ? defIdx : 0;
  }, [reasoningSupported, reasoningOptions, effectiveReasoning]);

  const activeReasoningIdx =
    dragState && dragState.modelKey === modelKey
      ? Math.max(0, Math.min(reasoningOptions.length - 1, dragState.index))
      : committedReasoningIdx;

  const activeReasoningOpt =
    activeReasoningIdx >= 0 ? (reasoningOptions[activeReasoningIdx] ?? null) : null;

  const handleSelectReasoning = useCallback(
    (opt: DisplayReasoningOption) => {
      if (activeHarness && opt.modelIdOverride) {
        void setHarnessModelAndReasoning(activeHarness.id, opt.modelIdOverride, opt.value);
        return;
      }
      void setSelectedReasoning(opt.value);
    },
    [activeHarness, setHarnessModelAndReasoning, setSelectedReasoning],
  );
  const handleSelectReasoningRef = useRef(handleSelectReasoning);
  handleSelectReasoningRef.current = handleSelectReasoning;

  const updatePosition = useCallback(() => {
    const btn = triggerRef.current;
    if (!btn) return;
    const rect = btn.getBoundingClientRect();
    const vw = window.innerWidth || 1200;
    const vh = window.innerHeight || 800;
    const panelW = Math.min(500, Math.max(300, vw - 24));
    const maxHeight = Math.min(300, Math.max(200, vh - 32));
    const measuredH = panelRef.current?.offsetHeight;
    const panelH = measuredH && measuredH > 0 ? Math.min(measuredH, maxHeight) : maxHeight;

    let left = rect.left;
    if (left + panelW > vw - 12) {
      left = vw - panelW - 12;
    }
    if (left < 12) {
      left = 12;
    }

    const spaceAbove = rect.top - 12;
    const spaceBelow = vh - rect.bottom - 12;
    let top: number;
    if (preferredPlacement === "bottom") {
      if (spaceBelow >= panelH || spaceBelow >= spaceAbove) {
        top = Math.min(vh - panelH - 12, rect.bottom + 6);
      } else {
        top = Math.max(12, rect.top - panelH - 6);
      }
    } else if (spaceAbove >= panelH || spaceAbove >= spaceBelow) {
      top = Math.max(12, rect.top - panelH - 6);
    } else {
      top = Math.min(vh - panelH - 12, rect.bottom + 6);
    }

    setCoords({ top, left, width: panelW, maxHeight });
  }, [preferredPlacement]);

  const visibleCount = activeHarness ? filteredHarnessModels.length : filteredEndpointModels.length;

  useLayoutEffect(() => {
    if (!open) return;
    updatePosition();
  }, [
    open,
    updatePosition,
    reasoningSupported,
    reasoningOptions.length,
    visibleCount,
    search,
    activeHarness?.id,
    activeEp?.id,
  ]);

  useEffect(() => {
    if (!open || !activeHarness) return;
    if (
      activeHarness.installed &&
      activeHarness.supports_model_listing &&
      !(harnessModels[activeHarness.id]?.length) &&
      !harnessModelsLoading[activeHarness.id] &&
      !harnessModelsError[activeHarness.id]
    ) {
      void fetchHarnessModels(activeHarness.id, { silent: true });
    }
  }, [
    open,
    activeHarness,
    harnessModels,
    harnessModelsLoading,
    harnessModelsError,
    fetchHarnessModels,
  ]);

  useEffect(() => {
    if (!open) return;
    const onResizeOrScroll = () => updatePosition();
    const onMouseDown = (e: MouseEvent) => {
      const target = e.target as Node;
      if (triggerRef.current?.contains(target) || panelRef.current?.contains(target)) {
        return;
      }
      setOpen(false);
    };
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        e.stopPropagation();
        setOpen(false);
      }
    };
    window.addEventListener("resize", onResizeOrScroll);
    window.addEventListener("scroll", onResizeOrScroll, true);
    document.addEventListener("mousedown", onMouseDown);
    window.addEventListener("keydown", onKeyDown);
    return () => {
      window.removeEventListener("resize", onResizeOrScroll);
      window.removeEventListener("scroll", onResizeOrScroll, true);
      document.removeEventListener("mousedown", onMouseDown);
      window.removeEventListener("keydown", onKeyDown);
    };
  }, [open, updatePosition]);

  // Управление перетаскиванием ползунка рассуждений (pointer + mouse fallback)
  const indexFromClientX = useCallback((clientX: number, count: number): number => {
    const track = trackRef.current;
    if (!track || count <= 1) return 0;
    const rect = track.getBoundingClientRect();
    if (rect.width <= 0) return 0;
    const ratio = Math.max(0, Math.min(1, (clientX - rect.left) / rect.width));
    return Math.round(ratio * (count - 1));
  }, []);

  const beginSliderDrag = useCallback(
    (initialIdx: number) => {
      didPointerCommitRef.current = false;
      const startedModelKey = modelKeyRef.current;
      const clamped = Math.max(0, Math.min(reasoningOptionsRef.current.length - 1, initialIdx));
      const state = { modelKey: startedModelKey, index: clamped };
      dragRef.current = state;
      setDragState(state);

      let finished = false;
      const cleanup = () => {
        window.removeEventListener("pointermove", onMove);
        window.removeEventListener("pointerup", onUp);
        window.removeEventListener("pointercancel", onCancel);
        window.removeEventListener("mousemove", onMove);
        window.removeEventListener("mouseup", onUp);
      };

      const onMove = (ev: MouseEvent | PointerEvent) => {
        if (finished || !dragRef.current) return;
        if (dragRef.current.modelKey !== modelKeyRef.current) {
          onCancel();
          return;
        }
        const nextIdx = indexFromClientX(ev.clientX, reasoningOptionsRef.current.length);
        if (dragRef.current.index !== nextIdx) {
          const nextState = { modelKey: startedModelKey, index: nextIdx };
          dragRef.current = nextState;
          setDragState(nextState);
        }
      };

      const onCancel = () => {
        if (finished) return;
        finished = true;
        cleanup();
        dragRef.current = null;
        setDragState(null);
      };

      const onUp = () => {
        if (finished) return;
        finished = true;
        cleanup();
        const cur = dragRef.current;
        dragRef.current = null;
        setDragState(null);
        // Не применяем незавершённое перетаскивание, если модель успела смениться
        if (!cur || cur.modelKey !== modelKeyRef.current) return;
        const opt = reasoningOptionsRef.current[cur.index];
        if (!opt) return;
        didPointerCommitRef.current = true;
        window.setTimeout(() => {
          didPointerCommitRef.current = false;
        }, 0);
        handleSelectReasoningRef.current(opt);
      };

      window.addEventListener("pointermove", onMove);
      window.addEventListener("pointerup", onUp);
      window.addEventListener("pointercancel", onCancel);
      window.addEventListener("mousemove", onMove);
      window.addEventListener("mouseup", onUp);
    },
    [indexFromClientX],
  );

  const handleSelectRawModel = (model: string) => {
    const trimmed = model.trim();
    if (activeHarness) {
      setSelectedModel(trimmed);
      void setHarnessDefaultModel(activeHarness.id, trimmed);
      return;
    }
    if (!activeEp || !trimmed) return;
    setSelectedModel(trimmed);
    void setEndpointDefaultModel(activeEp.id, trimmed);
  };

  const handleSelectHarnessModel = (m: HarnessModelInfo) => {
    if (!activeHarness || m.disabled) return;
    const levels = m.reasoning_levels ?? [];
    if (m.supports_reasoning === false) {
      void setHarnessModelAndReasoning(activeHarness.id, m.id, "auto");
      return;
    }
    if (levels.length > 0) {
      const preferred =
        levels.find((r) => r.value === effectiveReasoning) ??
        levels.find((r) => r.value === m.default_reasoning) ??
        levels[0];
      const concreteId = preferred.model_id_override ?? m.id;
      void setHarnessModelAndReasoning(activeHarness.id, concreteId, preferred.value);
      return;
    }
    setSelectedModel(m.id);
    void setHarnessDefaultModel(activeHarness.id, m.id);
  };

  if (!activeHarness && !activeEp && !hasAnyHarnessInstalled) {
    return (
      <button
        type="button"
        className="drv-chip"
        style={compact ? { fontSize: 10.5 } : undefined}
        onClick={() => setSettingsOpen(true, "connections")}
        data-testid={`${testIdPrefix}-setup-btn`}
      >
        + Подключить ИИ
      </button>
    );
  }

  const isLoading = activeHarness
    ? Boolean(harnessModelsLoading[activeHarness.id])
    : activeEp
      ? Boolean(endpointModelsLoading[activeEp.id])
      : false;
  const modelsErr = activeHarness
    ? (harnessModelsError[activeHarness.id] ?? null)
    : activeEp
      ? (endpointModelsError[activeEp.id] ?? null)
      : null;
  const limitsMap = activeEp ? (endpointModelLimits[activeEp.id] ?? {}) : {};
  const trimmedSearch = search.trim();
  const hasExactMatch =
    trimmedSearch.length > 0 &&
    (activeHarness
      ? harnessModelList.some(
          (m) =>
            m.id.toLowerCase() === trimmedSearch.toLowerCase() ||
            (m.reasoning_levels?.some(
              (r) => r.model_id_override?.toLowerCase() === trimmedSearch.toLowerCase(),
            ) ?? false),
        )
      : endpointModelList.some((m) => m.toLowerCase() === trimmedSearch.toLowerCase()));

  const triggerSourceName = activeHarness
    ? activeHarness.name
    : activeEp
      ? activeEp.name
      : "Внешний CLI";
  const triggerModelName = activeHarness
    ? matchedHarness
      ? matchedHarness.model.display_name || matchedHarness.model.id
      : currentModel || "По умолчанию CLI"
    : activeEp
      ? currentModel || "Выбрать модель"
      : "Выбрать harness";

  const displayedReasoning: ReasoningMode = activeReasoningOpt?.value ?? effectiveReasoning;
  const triggerReasonLabel = reasoningSupported ? reasoningShortLabel(displayedReasoning) : "—";
  const reasoningHintText = activeHarness
    ? harnessReasoningHint(activeHarness, usesVariantId)
    : activeEp
      ? protocolReasoningHint(activeEp.protocol)
      : "";

  if (isChildSession && activeSession) {
    const childProfileId = activeSession.profile_id ?? "";
    const matchedH = childProfileId
      ? (harnesses.find((h) => h.id === childProfileId) ?? null)
      : null;
    const matchedEp = childProfileId
      ? (endpoints.find((e) => e.id === childProfileId) ?? null)
      : null;
    const childIsCli =
      Boolean(matchedH) ||
      (Boolean(activeSession.driver_kind) && activeSession.driver_kind !== "builtin_api");
    const childSourceName =
      matchedH?.name ??
      matchedEp?.name ??
      (childProfileId ||
        (activeSession.driver_kind && activeSession.driver_kind !== "builtin_api"
          ? activeSession.driver_kind
          : "API"));
    const childRawModel = activeSession.model?.trim() || "";
    const childModelList = matchedH ? (harnessModels[matchedH.id] ?? []) : [];
    const childMatchedModel = childRawModel
      ? findMatchingHarnessModel(childModelList, childRawModel)
      : null;
    const childModelDisplay = childMatchedModel
      ? childMatchedModel.model.display_name || childMatchedModel.model.id
      : childRawModel || "По умолчанию";
    const childKindBadge = activeSession.kind === "batch_worker" ? "Воркер" : "Субагент";

    return (
      <button
        type="button"
        disabled
        className={`model-picker-trigger subagent-readonly ${compact ? "compact" : ""}`}
        aria-label={`Модель сессии: ${childSourceName} · ${childModelDisplay}`}
        title={`${childKindBadge}: ${childSourceName} · ${childRawModel || childModelDisplay}`}
        data-testid={`${testIdPrefix}-subagent-display`}
      >
        <span className="mp-trig-badge">{childIsCli ? "CLI" : childKindBadge}</span>
        {!compact && <span className="mp-trig-ep">{childSourceName}</span>}
        {!compact && <span className="mp-trig-sep">·</span>}
        <span className="mp-trig-model">{childModelDisplay}</span>
      </button>
    );
  }

  const sliderPct =
    reasoningOptions.length > 1 && activeReasoningIdx >= 0
      ? (activeReasoningIdx / (reasoningOptions.length - 1)) * 100
      : 0;

  return (
    <>
      <button
        ref={triggerRef}
        type="button"
        className={`model-picker-trigger ${compact ? "compact" : ""} ${open ? "open" : ""}`}
        aria-haspopup="dialog"
        aria-expanded={open}
        aria-label="Выбрать источник, модель и уровень рассуждений"
        title={`${triggerSourceName} · ${currentModel || triggerModelName}${reasoningSupported ? ` · Рассуждения: ${triggerReasonLabel}` : ""}`}
        onClick={() => {
          setOpen((v) => !v);
          setSearch("");
        }}
        data-testid={`${testIdPrefix}-trigger`}
      >
        {activeHarness && <span className="mp-trig-badge">CLI</span>}
        {!compact && <span className="mp-trig-ep">{triggerSourceName}</span>}
        {!compact && <span className="mp-trig-sep">·</span>}
        <span className="mp-trig-model">{triggerModelName}</span>
        {reasoningSupported && (
          <span
            className={`mp-trig-reason ${displayedReasoning !== "auto" ? "custom" : ""}`}
            data-testid={`${testIdPrefix}-reasoning-badge`}
          >
            {triggerReasonLabel}
          </span>
        )}
        <span className="mp-trig-caret" aria-hidden="true">
          {open ? "▴" : "▾"}
        </span>
      </button>

      {open &&
        createPortal(
          <div
            ref={panelRef}
            className="model-picker-popover"
            role="dialog"
            aria-label="Выбор подключения, модели и уровня рассуждений"
            data-testid={`${testIdPrefix}-popover`}
            style={{
              top: coords?.top ?? 120,
              left: coords?.left ?? 24,
              width: coords?.width ?? 500,
              maxHeight: coords?.maxHeight ?? 300,
            }}
          >
            {/* Две независимые прокручиваемые колонки: Подключения + Модели */}
            <div className="mp-columns">
              {/* Left column: API Endpoints + External CLI Harnesses (~170px) */}
              <div className="mp-col mp-col-endpoints">
                <div className="mp-col-head">
                  <span>Подключения</span>
                  <button
                    type="button"
                    className="mp-icon-btn"
                    title="Настроить подключения"
                    aria-label="Настроить подключения"
                    onClick={() => {
                      setOpen(false);
                      setSettingsOpen(true, "connections");
                    }}
                  >
                    ⚙
                  </button>
                </div>
                <div className="mp-col-list" role="listbox" aria-label="Подключения">
                  <div className="mp-group-title">API и серверы</div>
                  {endpoints.length === 0 ? (
                    <div className="mp-group-empty">Не настроены</div>
                  ) : (
                    endpoints.map((ep) => {
                      const isActive = !activeHarness && ep.id === activeEp?.id;
                      return (
                        <button
                          key={ep.id}
                          type="button"
                          role="option"
                          aria-selected={isActive}
                          className={`mp-item ${isActive ? "active" : ""}`}
                          onClick={() => {
                            setSearch("");
                            void setActiveEndpoint(ep.id);
                          }}
                          data-testid={`mp-endpoint-${ep.id}`}
                        >
                          <span className="mp-item-main">
                            <span className={`mp-dot ${isActive ? "on" : ""}`} />
                            <span className="mp-item-title">{ep.name}</span>
                          </span>
                          <span className="mp-item-meta">{protocolShortLabel(ep.protocol)}</span>
                        </button>
                      );
                    })
                  )}

                  {harnesses.length > 0 && (
                    <>
                      <div className="mp-group-title" style={{ marginTop: 4 }}>
                        Программы CLI
                      </div>
                      {harnesses.map((h) => {
                        const isActive = activeHarness?.id === h.id;
                        const dotClass = isActive ? "on" : h.installed ? "installed" : "";
                        const unauth =
                          h.installed &&
                          h.auth_status === "unauthenticated" &&
                          !worksWithoutLogin(h);
                        return (
                          <button
                            key={h.id}
                            type="button"
                            role="option"
                            aria-selected={isActive}
                            disabled={!h.installed}
                            className={`mp-item ${isActive ? "active" : ""} ${h.installed ? "" : "disabled"}`}
                            title={
                              !h.installed
                                ? `${h.name}: CLI не установлен на ПК (${h.install_hint ?? "укажите путь в Настройках"})`
                                : unauth
                                  ? `${h.name}: требуется вход в аккаунт (Настройки → Подключения → Программы CLI)`
                                  : `${h.name} (${h.binary_path ?? "PATH"})${h.strict_isolation ? " · строгая изоляция" : ""}`
                            }
                            onClick={() => {
                              if (!h.installed) return;
                              setSearch("");
                              void setActiveHarness(h.id);
                            }}
                            data-testid={`mp-harness-${h.id}`}
                          >
                            <span className="mp-item-main">
                              <span className={`mp-dot ${dotClass}`} />
                              <span className="mp-item-title">{h.name}</span>
                            </span>
                            <span className="mp-item-meta">
                              {!h.installed ? "нет CLI" : unauth ? "⚠ вход" : formatHarnessVersion(h)}
                            </span>
                          </button>
                        );
                      })}
                    </>
                  )}
                </div>
                <button
                  type="button"
                  className="mp-footer-btn"
                  onClick={() => {
                    setOpen(false);
                    setSettingsOpen(true, "connections");
                  }}
                >
                  + Настроить
                </button>
              </div>

              {/* Right column: Search + Models list with context window */}
              <div className="mp-col mp-col-models">
                <div className="mp-col-head">
                  <span>
                    Модели <span className="mp-count">({visibleCount})</span>
                  </span>
                  {activeHarness ? (
                    activeHarness.supports_model_listing && activeHarness.installed ? (
                      <button
                        type="button"
                        className="mp-icon-btn"
                        disabled={isLoading}
                        title="Запросить список моделей у CLI"
                        aria-label="Обновить список моделей"
                        onClick={() => void fetchHarnessModels(activeHarness.id)}
                        data-testid="mp-refresh-models-btn"
                      >
                        {isLoading ? "…" : "↻"}
                      </button>
                    ) : null
                  ) : activeEp ? (
                    <button
                      type="button"
                      className="mp-icon-btn"
                      disabled={isLoading}
                      title="Обновить список моделей с API"
                      aria-label="Обновить список моделей"
                      onClick={() => void fetchEndpointModels(activeEp.id)}
                      data-testid="mp-refresh-models-btn"
                    >
                      {isLoading ? "…" : "↻"}
                    </button>
                  ) : null}
                </div>

                <div className="mp-search-wrap">
                  <input
                    type="text"
                    className="mp-search-input"
                    placeholder="Поиск или ID модели…"
                    aria-label="Поиск или ID модели"
                    value={search}
                    onChange={(e) => setSearch(e.target.value)}
                    onKeyDown={(e) => {
                      if (e.key === "Enter" && trimmedSearch) {
                        e.preventDefault();
                        if (activeHarness) {
                          const firstEnabled = filteredHarnessModels.find((m) => !m.disabled);
                          if (firstEnabled) {
                            handleSelectHarnessModel(firstEnabled);
                          } else {
                            handleSelectRawModel(trimmedSearch);
                          }
                        } else {
                          handleSelectRawModel(filteredEndpointModels[0] ?? trimmedSearch);
                        }
                      }
                    }}
                    data-testid="mp-model-search"
                  />
                </div>

                {activeHarness && !activeHarness.installed && (
                  <div className="mp-err-hint">
                    CLI не найден в PATH — укажите путь в Настройках ⚙
                  </div>
                )}
                {modelsErr && (
                  <div className="mp-err-hint" title={modelsErr}>
                    {modelsErr}
                  </div>
                )}

                <div className="mp-col-list" role="listbox" aria-label="Список моделей">
                  {activeHarness && !trimmedSearch && (
                    <button
                      type="button"
                      role="option"
                      aria-selected={!currentModel}
                      className={`mp-item ${!currentModel ? "active" : ""}`}
                      onClick={() => handleSelectRawModel("")}
                      data-testid="mp-model-cli-default"
                    >
                      <span className="mp-item-title">По умолчанию CLI</span>
                      <span className="mp-item-right">
                        {!currentModel && <span className="mp-check">✓</span>}
                      </span>
                    </button>
                  )}
                  {trimmedSearch && !hasExactMatch && (
                    <button
                      type="button"
                      className="mp-item mp-item-custom"
                      onClick={() => handleSelectRawModel(trimmedSearch)}
                      data-testid="mp-model-custom"
                    >
                      <span className="mp-item-title">Использовать «{trimmedSearch}»</span>
                      <span className="mp-item-meta">своя</span>
                    </button>
                  )}

                  {activeHarness
                    ? filteredHarnessModels.map((m) => {
                        const isSelected = matchedHarness?.model.id === m.id;
                        const ctxLabel = fmtCtx(m.context_limit);
                        const isDisabled = Boolean(m.disabled);
                        const label = m.display_name || m.id;
                        const titleText = isDisabled
                          ? `${m.id} — недоступно на текущем тарифе${m.badge ? ` (${m.badge})` : ""}`
                          : m.display_name
                            ? `${m.display_name} (${m.id})`
                            : m.id;
                        return (
                          <button
                            key={m.id}
                            type="button"
                            role="option"
                            aria-selected={isSelected}
                            aria-disabled={isDisabled}
                            disabled={isDisabled}
                            title={titleText}
                            className={`mp-item ${isSelected ? "active" : ""} ${isDisabled ? "disabled" : ""}`}
                            onClick={() => handleSelectHarnessModel(m)}
                            data-testid={`mp-model-${m.id}`}
                          >
                            <span
                              className={`mp-item-title ${m.display_name ? "" : "mp-mono"}`}
                            >
                              {label}
                            </span>
                            <span className="mp-item-right">
                              {m.badge && (
                                <span className={`mp-plan-tag ${isDisabled ? "locked" : ""}`}>
                                  {m.badge}
                                </span>
                              )}
                              {ctxLabel && <span className="mp-ctx-tag">{ctxLabel}</span>}
                              {isSelected && <span className="mp-check">✓</span>}
                            </span>
                          </button>
                        );
                      })
                    : filteredEndpointModels.map((m) => {
                        const isSelected = m === currentModel;
                        const ctxLabel = fmtCtx(limitsMap[m]);
                        return (
                          <button
                            key={m}
                            type="button"
                            role="option"
                            aria-selected={isSelected}
                            className={`mp-item ${isSelected ? "active" : ""}`}
                            onClick={() => handleSelectRawModel(m)}
                            data-testid={`mp-model-${m}`}
                          >
                            <span className="mp-item-title mp-mono">{m}</span>
                            <span className="mp-item-right">
                              {ctxLabel && <span className="mp-ctx-tag">{ctxLabel}</span>}
                              {isSelected && <span className="mp-check">✓</span>}
                            </span>
                          </button>
                        );
                      })}

                  {visibleCount === 0 && !trimmedSearch && !activeHarness && (
                    <div className="mp-empty">
                      {activeEp
                        ? "Нажмите ↻, чтобы загрузить модели с API"
                        : "Выберите подключение слева"}
                    </div>
                  )}
                  {visibleCount === 0 && trimmedSearch && (
                    <div className="mp-empty">Нет совпадений в каталоге</div>
                  )}
                </div>
              </div>
            </div>

            {/* Нижняя фиксированная строка «Рассуждения» с дискретным ползунком */}
            {reasoningSupported && reasoningOptions.length > 0 && activeReasoningOpt && (
              <div
                className="mp-reasoning-bar"
                data-testid="mp-reasoning-bar"
                title={
                  activeReasoningOpt.desc
                    ? `${activeReasoningOpt.label}: ${activeReasoningOpt.desc}${reasoningHintText ? ` (${reasoningHintText})` : ""}`
                    : reasoningHintText
                }
              >
                <span className="mp-reasoning-label">Рассуждения</span>

                {reasoningOptions.length > 1 ? (
                  <div
                    ref={trackRef}
                    className="mp-slider"
                    role="slider"
                    tabIndex={0}
                    aria-label="Уровень рассуждений"
                    aria-valuemin={0}
                    aria-valuemax={reasoningOptions.length - 1}
                    aria-valuenow={activeReasoningIdx}
                    aria-valuetext={`${activeReasoningOpt.label}${activeReasoningOpt.isDefault ? " (по умолчанию)" : ""}`}
                    data-testid="mp-reasoning-slider"
                    onPointerDown={(e) => {
                      if (e.button !== 0) return;
                      // Если клик пришёл по конкретному делению — оно само передаст точный индекс
                      if ((e.target as HTMLElement).closest("[data-tick-idx]")) return;
                      e.preventDefault();
                      e.currentTarget.focus();
                      const idx = indexFromClientX(e.clientX, reasoningOptions.length);
                      beginSliderDrag(idx);
                    }}
                    onKeyDown={(e) => {
                      let nextIdx: number | null = null;
                      if (e.key === "ArrowLeft" || e.key === "ArrowDown") {
                        nextIdx = Math.max(0, activeReasoningIdx - 1);
                      } else if (e.key === "ArrowRight" || e.key === "ArrowUp") {
                        nextIdx = Math.min(reasoningOptions.length - 1, activeReasoningIdx + 1);
                      } else if (e.key === "Home") {
                        nextIdx = 0;
                      } else if (e.key === "End") {
                        nextIdx = reasoningOptions.length - 1;
                      }
                      if (nextIdx !== null) {
                        e.preventDefault();
                        const opt = reasoningOptions[nextIdx];
                        if (opt) handleSelectReasoning(opt);
                      }
                    }}
                  >
                    <div className="mp-slider-rail">
                      <div className="mp-slider-fill" style={{ width: `${sliderPct}%` }} />
                    </div>
                    <div className="mp-slider-ticks">
                      {reasoningOptions.map((opt, idx) => {
                        const isCur = idx === activeReasoningIdx;
                        const isPassed = idx <= activeReasoningIdx;
                        const pct = (idx / (reasoningOptions.length - 1)) * 100;
                        return (
                          <button
                            key={opt.value}
                            type="button"
                            tabIndex={-1}
                            data-tick-idx={idx}
                            aria-label={`Рассуждения: ${opt.label}`}
                            aria-pressed={isCur}
                            title={`${opt.label}${opt.isDefault ? " (по умолчанию)" : ""} — ${opt.desc}`}
                            className={`mp-slider-tick ${isPassed ? "passed" : ""} ${isCur ? "active" : ""} ${opt.isDefault ? "is-default" : ""}`}
                            style={{ left: `${pct}%` }}
                            data-testid={`mp-reasoning-${opt.value}`}
                            onPointerDown={(e) => {
                              if (e.button !== 0) return;
                              e.preventDefault();
                              trackRef.current?.focus();
                              beginSliderDrag(idx);
                            }}
                            onClick={(e) => {
                              e.stopPropagation();
                              if (didPointerCommitRef.current) {
                                didPointerCommitRef.current = false;
                                return;
                              }
                              handleSelectReasoning(opt);
                            }}
                          />
                        );
                      })}
                    </div>
                    <div
                      className="mp-slider-thumb"
                      style={{ left: `${sliderPct}%` }}
                      aria-hidden="true"
                    />
                  </div>
                ) : (
                  <div className="mp-slider-spacer" />
                )}

                <span
                  className="mp-reasoning-value"
                  data-testid="mp-reasoning-value"
                  title={activeReasoningOpt.desc}
                >
                  {activeReasoningOpt.label}
                  {activeReasoningOpt.isDefault && reasoningOptions.length > 1 ? (
                    <span className="mp-default-dot" title="По умолчанию модели" />
                  ) : null}
                </span>
              </div>
            )}
          </div>,
          document.body,
        )}
    </>
  );
}
