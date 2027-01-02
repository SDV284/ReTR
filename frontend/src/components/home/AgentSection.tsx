import { useEffect, useState } from "react";
import { type Msg, msg, t } from "../../i18n";
import type { Settings, HarnessModelInfo, ModelSlot, ReasoningMode } from "../../api/types";
import { useRetrStore } from "../../store/retr";
import { useSettingsStore } from "../../store/settings";
import { useUiStore } from "../../store/ui";
import { buildModelOptions } from "../../utils/endpointModels";
import { useModelLabel } from "../agent/useModelLabel";
import { Row, SwitchRow } from "../common/parts";

const REASONING_LABELS: Record<ReasoningMode, Msg> = {
  auto: msg("Авто"),
  off: msg("Выкл"),
  minimal: msg("Минимальный"),
  low: msg("Низкий"),
  medium: msg("Средний"),
  high: msg("Высокий"),
  xhigh: msg("Очень высокий (xhigh)"),
  max: msg("Максимум (max)"),
  ultra: msg("Ультра (ultra)"),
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

interface SlotDef {
  key: "subagent_fast_slot" | "subagent_strong_slot" | "session_title_slot";
  title: Msg;
  desc: Msg;
  /** Подпись, если подключение не выбрано. По умолчанию «Как в чате». */
  auto?: Msg;
}

const SUBAGENT_SLOTS: ReadonlyArray<SlotDef> = [
  {
    key: "subagent_fast_slot",
    title: msg("Быстрая модель"),
    desc: msg("Простые задачи и пакетный перевод"),
  },
  {
    key: "subagent_strong_slot",
    title: msg("Сильная модель"),
    desc: msg("Сложные места, Библия и вычитка"),
  },
];

const TITLE_SLOT: SlotDef = {
  key: "session_title_slot",
  title: msg("Модель для названий"),
  desc: msg("По умолчанию самая лёгкая модель подключения, в котором идёт чат"),
  auto: msg("Авто"),
};

export function AgentSection({ settings }: { settings: Settings }) {
  const endpoints = useRetrStore((s) => s.endpoints);
  const endpointModels = useRetrStore((s) => s.endpointModels);
  const harnesses = useRetrStore((s) => s.harnesses);
  const modelLabel = useModelLabel();
  const harnessModels = useRetrStore((s) => s.harnessModels);
  const harnessModelsLoading = useRetrStore((s) => s.harnessModelsLoading);
  const ensureHarnessModels = useRetrStore((s) => s.ensureHarnessModels);
  const setPatch = useSettingsStore((s) => s.setPatch);

  const [maxTurnsDraft, setMaxTurnsDraft] = useState(String(settings.agent_max_tool_turns ?? 200));
  const [compactPctDraft, setCompactPctDraft] = useState(settings.auto_compact_threshold_pct ?? 80);
  useEffect(() => {
    const slotHarnessIds = [
      settings.subagent_fast_slot?.harness_id,
      settings.subagent_strong_slot?.harness_id,
      settings.session_title_slot?.harness_id,
    ].filter((id): id is string => Boolean(id));
    for (const hid of new Set(slotHarnessIds)) {
      void ensureHarnessModels(hid).then((error) => {
        if (error) useUiStore.getState().pushToast("error", error);
      });
    }
  }, [settings, harnesses, ensureHarnessModels]);

  const commitMaxTurns = () => {
    const current = settings.agent_max_tool_turns ?? 200;
    const raw = maxTurnsDraft.trim();
    const parsed = Number(raw);
    if (raw === "" || !Number.isFinite(parsed)) {
      setMaxTurnsDraft(String(current));
      return;
    }
    const n = Math.min(1000, Math.max(0, Math.trunc(parsed)));
    setMaxTurnsDraft(String(n));
    if (n !== current) void setPatch({ agent_max_tool_turns: n });
  };
  const autoCompact = settings.auto_compact_enabled ?? true;

  const slotRow = (slotDef: SlotDef) => {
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

    const hModels: HarnessModelInfo[] = slotHarness ? (harnessModels[slotHarness.id] ?? []) : [];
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
            label: REASONING_LABELS[r.value] ? t(REASONING_LABELS[r.value]) : r.value,
            modelIdOverride: r.model_id_override,
          }))
        : ALL_SLOT_REASONING_MODES.map((m) => ({
            value: m,
            label: t(REASONING_LABELS[m]),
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
      <div key={slotDef.key} className="model-slot" data-testid={`settings-${slotDef.key}`}>
        <span className="row-text">
          {t(slotDef.title)}
          <small>{t(slotDef.desc)}</small>
        </span>
        <div className="model-slot-fields">
          <select
            className="input"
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
            aria-label={t("{title} — провайдер", { title: t(slotDef.title) })}
            data-testid={`${slotDef.key}-provider-select`}
          >
            <option value="">{t(slotDef.auto ?? msg("Как в чате"))}</option>
            {endpoints.length > 0 && (
              <optgroup label={t("API и серверы")}>
                {endpoints.map((ep) => (
                  <option key={ep.id} value={`ep:${ep.id}`}>
                    {ep.name}
                  </option>
                ))}
              </optgroup>
            )}
            {harnesses.length > 0 && (
              <optgroup label={t("Программы")}>
                {harnesses.map((h) => (
                  <option key={h.id} value={`harness:${h.id}`}>
                    {h.name}
                    {h.installed ? "" : t(", не найдена")}
                  </option>
                ))}
              </optgroup>
            )}
          </select>

          {slotHarness ? (
            <select
              className="input"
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
              aria-label={t("{title} — модель", { title: t(slotDef.title) })}
              data-testid={`${slotDef.key}-model-select`}
            >
              <option value="">
                {hModelsLoading && hModels.length === 0
                  ? t("Загружаю модели")
                  : slotHarness.default_model
                    ? t("По умолчанию ({modelLabel})", {
                        modelLabel: modelLabel(slotHarness.default_model, slotHarness.id),
                      })
                    : t("Как в программе")}
              </option>
              {slot.model && !matchedHarnessModel && slot.model !== slotHarness.default_model && (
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
              className="input"
              disabled={!slotEp}
              value={slot.model ?? slotEp?.default_model ?? ""}
              onChange={(e) => updateSlot({ model: e.target.value || null })}
              aria-label={t("{title} — модель", { title: t(slotDef.title) })}
              data-testid={`${slotDef.key}-model-select`}
            >
              {!slotEp ? (
                <option value="">{slotDef.auto ? t("Самая лёгкая") : t("Модель чата")}</option>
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
            className="input"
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
            aria-label={t("{title} — уровень рассуждений", { title: t(slotDef.title) })}
            data-testid={`${slotDef.key}-reasoning-select`}
          >
            <option value="">{t("Рассуждения: по умолчанию")}</option>
            {slotReasoningOptions.map((opt) => (
              <option key={opt.value} value={opt.value}>
                {opt.label}
              </option>
            ))}
          </select>
        </div>
      </div>
    );
  };

  return (
    <>
      <h1>{t("Поведение агента")}</h1>
      <p className="home-intro">
        {t("Ограничения, контекст, модели для субагентов и названия чатов.")}
      </p>
      <Row title={t("Шагов за один ход")} hint={t("0 снимает ограничение")}>
        <input
          className="input"
          type="number"
          min={0}
          max={1000}
          style={{ width: 84 }}
          aria-label={t("Шагов за один ход")}
          value={maxTurnsDraft}
          onChange={(e) => setMaxTurnsDraft(e.target.value)}
          onBlur={commitMaxTurns}
          data-testid="agent-max-turns-input"
        />
      </Row>
      <SwitchRow
        title={t("Сжимать контекст автоматически")}
        hint={t("Только между ходами")}
        checked={autoCompact}
        onChange={(v) => void setPatch({ auto_compact_enabled: v })}
      />
      <Row
        title={t("Порог сжатия")}
        hint={t("Доля от окна контекста модели")}
        disabled={!autoCompact}
      >
        <input
          type="range"
          min={50}
          max={95}
          step={5}
          aria-label={t("Порог сжатия")}
          value={compactPctDraft}
          disabled={!autoCompact}
          onChange={(e) => {
            const v = Number(e.target.value);
            setCompactPctDraft(v);
            void setPatch({ auto_compact_threshold_pct: v });
          }}
          data-testid="auto-compact-threshold-slider"
        />
        <span className="range-value">{compactPctDraft}%</span>
      </Row>

      <h2>{t("Субагенты")}</h2>
      {SUBAGENT_SLOTS.map(slotRow)}

      <SwitchRow
        title={t("Агент может выбирать другие подключения")}
        hint={t("Иначе субагенты работают только с моделями, выбранными выше")}
        checked={settings.subagent_allow_model_override ?? false}
        onChange={(v) => void setPatch({ subagent_allow_model_override: v })}
        testId="subagent-allow-override-checkbox"
      />

      <h2>{t("Названия чатов")}</h2>
      <SwitchRow
        title={t("Придумывать названия")}
        hint={t("По первому сообщению. Чаты, которые вы назвали сами, не меняются")}
        checked={settings.session_titles ?? true}
        onChange={(v) => void setPatch({ session_titles: v })}
        testId="session-titles-switch"
      />
      {(settings.session_titles ?? true) && slotRow(TITLE_SLOT)}
    </>
  );
}
