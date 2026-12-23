import { useEffect, useState } from "react";
import type { Settings, HarnessModelInfo, ModelSlot, ReasoningMode } from "../../api/types";
import { useRetrStore } from "../../store/retr";
import { useSettingsStore } from "../../store/settings";
import { buildModelOptions } from "../../utils/endpointModels";
import { useModelLabel } from "../agent/useModelLabel";

const REASONING_LABELS: Record<ReasoningMode, string> = {
  auto: "Авто",
  off: "Выкл",
  minimal: "Минимальный",
  low: "Низкий",
  medium: "Средний",
  high: "Высокий",
  xhigh: "Очень высокий (xhigh)",
  max: "Максимум (max)",
  ultra: "Ультра (ultra)",
};

const ALL_SLOT_REASONING_MODES: ReadonlyArray<ReasoningMode> = [
  "auto",
  "off",
  "minimal",
  "low",
  "medium",
  "high",
  "xhigh",
  "max",
  "ultra",
];

function matchHarnessSlotModel(
  models: HarnessModelInfo[],
  modelId: string | null | undefined,
): { model: HarnessModelInfo; variantReasoning: ReasoningMode | null } | null {
  if (!modelId) return null;
  for (const m of models) {
    if (m.id === modelId) return { model: m, variantReasoning: null };
    const hit = m.reasoning_levels?.find((r) => r.model_id_override === modelId);
    if (hit) return { model: m, variantReasoning: hit.value };
  }
  return null;
}

export function AgentSettings({ settings }: { settings: Settings }) {
  const endpoints = useRetrStore((s) => s.endpoints);
  const endpointModels = useRetrStore((s) => s.endpointModels);
  const harnesses = useRetrStore((s) => s.harnesses);
  const modelLabel = useModelLabel();
  const harnessModels = useRetrStore((s) => s.harnessModels);
  const harnessModelsLoading = useRetrStore((s) => s.harnessModelsLoading);
  const fetchHarnessModels = useRetrStore((s) => s.fetchHarnessModels);
  const setPatch = useSettingsStore((s) => s.setPatch);

  const [maxTurnsDraft, setMaxTurnsDraft] = useState(String(settings.agent_max_tool_turns ?? 200));
  const [compactPctDraft, setCompactPctDraft] = useState(settings.auto_compact_threshold_pct ?? 80);
  useEffect(() => {
    const slotHarnessIds = [
      settings.subagent_fast_slot?.harness_id,
      settings.subagent_strong_slot?.harness_id,
    ].filter((id): id is string => Boolean(id));
    for (const hid of slotHarnessIds) {
      const h = harnesses.find((x) => x.id === hid);
      if (
        h?.installed &&
        h.supports_model_listing &&
        !harnessModels[hid] &&
        !harnessModelsLoading[hid]
      ) {
        void fetchHarnessModels(hid);
      }
    }
  }, [settings, harnesses, harnessModels, harnessModelsLoading, fetchHarnessModels]);

  return (
    <section className="set-section">
      <div className="set-section-title">Лимиты</div>
      <div className="set-row">
        <div>
          <div>Максимум шагов инструментов за ход</div>
          <div className="hud-muted">
            По умолчанию 200 (0 = без лимита). Детектор зацикливания работает всегда.
          </div>
        </div>
        <div style={{ display: "flex", gap: 6, alignItems: "center" }}>
          <input
            className="m3-input"
            type="number"
            min={0}
            max={1000}
            style={{ width: 92 }}
            aria-label="Максимум шагов за ход"
            value={maxTurnsDraft}
            onChange={(e) => setMaxTurnsDraft(e.target.value)}
            onBlur={() => {
              const current = settings.agent_max_tool_turns ?? 200;
              const raw = maxTurnsDraft.trim();
              const parsed = Number(raw);
              if (raw === "" || !Number.isFinite(parsed)) {
                setMaxTurnsDraft(String(current));
                return;
              }
              const n = Math.min(1000, Math.max(0, Math.trunc(parsed)));
              setMaxTurnsDraft(String(n));
              if (n !== current) {
                void setPatch({ agent_max_tool_turns: n });
              }
            }}
            data-testid="agent-max-turns-input"
          />
          <button
            type="button"
            className="m3-btn ghost sm"
            onClick={() => {
              setMaxTurnsDraft("0");
              void setPatch({ agent_max_tool_turns: 0 });
            }}
          >
            Без лимита
          </button>
        </div>
      </div>

      <div className="set-section-title" style={{ marginTop: 10 }}>
        Контекст
      </div>
      <label className="set-row">
        <div>
          <div>Автоматическое сжатие контекста</div>
          <div className="hud-muted">
            Срабатывает строго между ходами — никогда не ломает KV-кэш внутри цикла.
          </div>
        </div>
        <input
          type="checkbox"
          checked={settings.auto_compact_enabled ?? true}
          onChange={(e) => void setPatch({ auto_compact_enabled: e.target.checked })}
        />
      </label>

      <div className="set-row">
        <div>
          <div>Порог авто-суммаризации</div>
          <div className="hud-muted">
            Доля от реального окна контекста выбранной модели ({compactPctDraft}%).
          </div>
        </div>
        <div style={{ display: "flex", alignItems: "center", gap: 8 }}>
          <input
            type="range"
            min={50}
            max={95}
            step={5}
            aria-label="Порог сжатия"
            value={compactPctDraft}
            disabled={!(settings.auto_compact_enabled ?? true)}
            onChange={(e) => {
              const v = Number(e.target.value);
              setCompactPctDraft(v);
              void setPatch({ auto_compact_threshold_pct: v });
            }}
            data-testid="auto-compact-threshold-slider"
          />
          <span className="hud-mono" style={{ minWidth: 36, textAlign: "right" }}>
            {compactPctDraft}%
          </span>
        </div>
      </div>

      <div className="set-section-title" style={{ marginTop: 10 }}>
        Модели для субагентов
      </div>
      {(
        [
          {
            key: "subagent_fast_slot" as const,
            title: "Быстрая модель (profile: fast)",
            desc: "Используется для рутинных субагентов и фонового батч-перевода.",
          },
          {
            key: "subagent_strong_slot" as const,
            title: "Сильная модель (profile: strong)",
            desc: "Используется для сложных сцен, аудита Библии и QA-вычитки.",
          },
        ] as const
      ).map((slotDef) => {
        const slot: ModelSlot = settings[slotDef.key] ?? {};
        const slotHarness = slot.harness_id
          ? (harnesses.find((h) => h.id === slot.harness_id) ?? null)
          : null;
        const slotEp =
          !slotHarness && slot.endpoint_id
            ? (endpoints.find((e) => e.id === slot.endpoint_id) ?? null)
            : null;
        const providerValue = slotHarness
          ? `harness:${slotHarness.id}`
          : slotEp
            ? `ep:${slotEp.id}`
            : "";

        const slotApiModels = slotEp
          ? buildModelOptions(
              slotEp.protocol,
              endpointModels[slotEp.id],
              slot.model ?? "",
              slotEp.default_model,
            )
          : [];

        const hModels: HarnessModelInfo[] = slotHarness
          ? (harnessModels[slotHarness.id] ?? [])
          : [];
        const hModelsLoading = slotHarness ? Boolean(harnessModelsLoading[slotHarness.id]) : false;
        const matchedHarnessModel = slotHarness
          ? matchHarnessSlotModel(hModels, slot.model || slotHarness.default_model)
          : null;
        const activeHarnessModelValue = matchedHarnessModel
          ? matchedHarnessModel.model.id
          : (slot.model ?? "");
        const harnessHasVariantIds = Boolean(
          matchedHarnessModel?.model.reasoning_levels?.some((r) => r.model_id_override),
        );
        const slotReasoningOptions: ReadonlyArray<{
          value: ReasoningMode;
          label: string;
          modelIdOverride?: string | null;
        }> =
          slotHarness && matchedHarnessModel?.model.reasoning_levels?.length
            ? matchedHarnessModel.model.reasoning_levels.map((r) => ({
                value: r.value,
                label: REASONING_LABELS[r.value] || r.value,
                modelIdOverride: r.model_id_override,
              }))
            : ALL_SLOT_REASONING_MODES.map((m) => ({
                value: m,
                label: REASONING_LABELS[m],
              }));
        const effectiveReasoningValue: string = harnessHasVariantIds
          ? (matchedHarnessModel?.variantReasoning ?? slot.reasoning ?? "")
          : (slot.reasoning ?? "");

        const updateSlot = (patch: Partial<ModelSlot>) => {
          const next: ModelSlot = {
            harness_id: slot.harness_id ?? null,
            endpoint_id: slot.endpoint_id ?? null,
            model: slot.model ?? null,
            reasoning: slot.reasoning ?? null,
            ...patch,
          };
          void setPatch({ [slotDef.key]: next });
        };
        return (
          <div key={slotDef.key} className="slot-card" data-testid={`settings-${slotDef.key}`}>
            <div className="slot-card-head">
              <strong>{slotDef.title}</strong>
              <span className="hud-muted">{slotDef.desc}</span>
            </div>
            <div className="slot-grid">
              <select
                className="m3-select"
                value={providerValue}
                onChange={(e) => {
                  const raw = e.target.value;
                  if (!raw) {
                    updateSlot({
                      harness_id: null,
                      endpoint_id: null,
                      model: null,
                      reasoning: null,
                    });
                    return;
                  }
                  if (raw.startsWith("harness:")) {
                    const hid = raw.slice("harness:".length);
                    const nextH = harnesses.find((x) => x.id === hid) ?? null;
                    if (
                      nextH?.installed &&
                      nextH.supports_model_listing &&
                      !harnessModels[hid] &&
                      !harnessModelsLoading[hid]
                    ) {
                      void fetchHarnessModels(hid);
                    }
                    updateSlot({
                      harness_id: hid,
                      endpoint_id: null,
                      model: nextH?.default_model || null,
                      reasoning: null,
                    });
                    return;
                  }
                  if (raw.startsWith("ep:")) {
                    const eid = raw.slice("ep:".length);
                    const nextEp = endpoints.find((x) => x.id === eid) ?? null;
                    updateSlot({
                      harness_id: null,
                      endpoint_id: eid,
                      model: nextEp ? nextEp.default_model : null,
                      reasoning: null,
                    });
                  }
                }}
                aria-label={`${slotDef.title} — провайдер`}
                data-testid={`${slotDef.key}-provider-select`}
              >
                <option value="">Как в основном чате</option>
                {endpoints.length > 0 && (
                  <optgroup label="API и серверы">
                    {endpoints.map((ep) => (
                      <option key={ep.id} value={`ep:${ep.id}`}>
                        {ep.name}
                      </option>
                    ))}
                  </optgroup>
                )}
                {harnesses.length > 0 && (
                  <optgroup label="Внешние CLI Harness'ы">
                    {harnesses.map((h) => (
                      <option key={h.id} value={`harness:${h.id}`}>
                        {h.name}
                        {h.installed ? " · CLI" : " · не найден"}
                      </option>
                    ))}
                  </optgroup>
                )}
              </select>

              {slotHarness ? (
                <select
                  className="m3-select"
                  value={activeHarnessModelValue}
                  onChange={(e) => {
                    const pickedId = e.target.value || null;
                    if (!pickedId) {
                      updateSlot({ model: null });
                      return;
                    }
                    const picked = hModels.find((m) => m.id === pickedId);
                    const defLvl = picked?.reasoning_levels?.find(
                      (r) => r.value === picked.default_reasoning,
                    );
                    const resolvedId = defLvl?.model_id_override || pickedId;
                    updateSlot({ model: resolvedId });
                  }}
                  aria-label={`${slotDef.title} — модель`}
                  data-testid={`${slotDef.key}-model-select`}
                >
                  <option value="">
                    {hModelsLoading
                      ? "Загрузка моделей CLI…"
                      : slotHarness.default_model
                        ? `По умолчанию (${modelLabel(slotHarness.default_model, slotHarness.id)})`
                        : "По умолчанию CLI"}
                  </option>
                  {slot.model &&
                    !matchedHarnessModel &&
                    slot.model !== slotHarness.default_model && (
                      <option value={slot.model}>{slot.model}</option>
                    )}
                  {hModels.map((m) => (
                    <option key={m.id} value={m.id} disabled={Boolean(m.disabled)}>
                      {m.display_name || m.id}
                      {m.badge ? ` (${m.badge})` : ""}
                    </option>
                  ))}
                </select>
              ) : (
                <select
                  className="m3-select"
                  disabled={!slotEp}
                  value={slot.model ?? slotEp?.default_model ?? ""}
                  onChange={(e) => updateSlot({ model: e.target.value || null })}
                  aria-label={`${slotDef.title} — модель`}
                  data-testid={`${slotDef.key}-model-select`}
                >
                  {!slotEp ? (
                    <option value="">— наследовать модель —</option>
                  ) : (
                    slotApiModels.map((m) => (
                      <option key={m} value={m}>
                        {m}
                      </option>
                    ))
                  )}
                </select>
              )}

              <select
                className="m3-select"
                disabled={Boolean(
                  slotHarness &&
                  matchedHarnessModel &&
                  matchedHarnessModel.model.supports_reasoning === false,
                )}
                value={effectiveReasoningValue}
                onChange={(e) => {
                  const val = (e.target.value || null) as ReasoningMode | null;
                  if (val && harnessHasVariantIds && matchedHarnessModel) {
                    const opt = matchedHarnessModel.model.reasoning_levels?.find(
                      (r) => r.value === val,
                    );
                    if (opt?.model_id_override) {
                      updateSlot({
                        model: opt.model_id_override,
                        reasoning: val,
                      });
                      return;
                    }
                  }
                  updateSlot({ reasoning: val });
                }}
                aria-label={`${slotDef.title} — уровень размышлений`}
                data-testid={`${slotDef.key}-reasoning-select`}
              >
                <option value="">Размышл.: по профилю</option>
                {slotReasoningOptions.map((opt) => (
                  <option key={opt.value} value={opt.value}>
                    {opt.label}
                  </option>
                ))}
              </select>
            </div>
          </div>
        );
      })}

      <label className="set-row">
        <div>
          <div>Разрешить агенту выбирать модель из других эндпоинтов и CLI harness&apos;ов</div>
          <div className="hud-muted">
            По умолчанию выключено, чтобы агент не мог случайно запускать дорогие модели или другие
            подписки в обход профилей выше.
          </div>
        </div>
        <input
          type="checkbox"
          checked={settings.subagent_allow_model_override ?? false}
          onChange={(e) => void setPatch({ subagent_allow_model_override: e.target.checked })}
          data-testid="subagent-allow-override-checkbox"
        />
      </label>

      <div className="bible-card">
        <strong>Защита Prompt Cache (KV-кэша)</strong>
        <div className="hud-muted" style={{ lineHeight: 1.5 }}>
          Системный промпт статичен, порядок MCP-инструментов детерминирован, а ответы инструментов
          внутри хода не переписываются на лету. Правила стиля Библии передаются внутри{" "}
          <code>read_scene</code>, а сжатие истории происходит только в момент <code>/compact</code>{" "}
          или при достижении порога выше.
        </div>
      </div>
    </section>
  );
}
