import { useId, useRef, useState } from "react";
import type { ApiEndpoint, ApiEndpointInfo, ApiProtocol, ReasoningMode } from "../../api/types";
import { useRetrStore } from "../../store/retr";
import {
  buildModelOptions,
  ENDPOINT_PRESETS,
  isLocalEndpointUrl,
  protocolShortLabel,
} from "../../utils/endpointModels";
import { IconCheck, IconTrash } from "../common/Icons";
import { localizeProbeError } from "../../utils/errors";
import i18n from "../../i18n";
import { SettingIcon, confirmDeleteApiKey, confirmRemoval } from "./controls";
function fmtCtx(limit: number | undefined | null): string | null {
  if (!limit || limit <= 0) return null;
  if (limit >= 1_000_000) return `${(limit / 1_000_000).toFixed(limit % 1_000_000 === 0 ? 0 : 1)}M`;
  return `${Math.round(limit / 1000)}k`;
}

export function ApiConnections({ manage, local }: { manage: boolean; local: boolean }) {
  const endpoints = useRetrStore((s) => s.endpoints);
  const activeEndpointId = useRetrStore((s) => s.activeEndpointId);
  const endpointModels = useRetrStore((s) => s.endpointModels);
  const endpointModelLimits = useRetrStore((s) => s.endpointModelLimits);
  const endpointModelsLoading = useRetrStore((s) => s.endpointModelsLoading);
  const endpointModelsError = useRetrStore((s) => s.endpointModelsError);
  const upsertEndpoint = useRetrStore((s) => s.upsertEndpoint);
  const deleteEndpoint = useRetrStore((s) => s.deleteEndpoint);
  const deleteEndpointKey = useRetrStore((s) => s.deleteEndpointKey);
  const setActiveEndpoint = useRetrStore((s) => s.setActiveEndpoint);
  const fetchEndpointModels = useRetrStore((s) => s.fetchEndpointModels);
  const probeEndpointModels = useRetrStore((s) => s.probeEndpointModels);
  const setEndpointDefaultModel = useRetrStore((s) => s.setEndpointDefaultModel);
  const activeHarnessId = useRetrStore((s) => s.activeHarnessId);
  const [epFormOpen, setEpFormOpen] = useState(false);
  const [editingId, setEditingId] = useState<string | null>(null);
  const [editingHasKey, setEditingHasKey] = useState(false);
  const [epName, setEpName] = useState("");
  const [epProtocol, setEpProtocol] = useState<ApiProtocol>("gemini_native");
  const [epUrl, setEpUrl] = useState("");
  const [epModel, setEpModel] = useState("");
  const [epReasoning, setEpReasoning] = useState<ReasoningMode>("auto");
  const [epKey, setEpKey] = useState("");
  const [epCtxOverride, setEpCtxOverride] = useState("");
  const [customModelMode, setCustomModelMode] = useState(false);
  const [probeModels, setProbeModels] = useState<string[]>([]);
  const [probeLoading, setProbeLoading] = useState(false);
  const [probeError, setProbeError] = useState<string | null>(null);
  const [probeCount, setProbeCount] = useState<number | null>(null);
  const [ctxError, setCtxError] = useState<string | null>(null);

  // Expanded searchable model picker per saved endpoint card
  const [expandedModelsEpId, setExpandedModelsEpId] = useState<string | null>(null);
  const [modelSearch, setModelSearch] = useState("");

  const formRef = useRef<HTMLFormElement>(null);
  const modelId = useId();
  const generation = useRef(0);
  function resetProbe() {
    generation.current++;
    setProbeLoading(false);
    setProbeModels([]);
    setProbeError(null);
    setProbeCount(null);
  }
  const resetFormState = () => {
    setEditingId(null);
    setEpKey("");
    resetProbe();
    setEditingHasKey(false);
    setCustomModelMode(false);
    setEpReasoning("auto");
    setEpCtxOverride("");
    setCtxError(null);
  };

  const applyPreset = (p: (typeof ENDPOINT_PRESETS)[number]) => {
    resetFormState();
    setEpName(p.label);
    setEpProtocol(p.protocol);
    setEpUrl(p.base_url);
    setEpModel(p.default_model);
    setEpFormOpen(true);
    requestAnimationFrame(() => formRef.current?.querySelector("input")?.focus());
  };

  const openEditEndpoint = (ep: ApiEndpointInfo) => {
    resetFormState();
    setEditingId(ep.id);
    setEditingHasKey(ep.key_present);
    setEpName(ep.name);
    setEpProtocol(ep.protocol);
    setEpUrl(ep.base_url);
    setEpModel(ep.default_model);
    setEpReasoning(ep.reasoning ?? "auto");
    setEpCtxOverride(ep.context_limit ? String(ep.context_limit) : "");
    const cached = endpointModels[ep.id] ?? [];
    setProbeModels(cached);
    if (cached.length > 0) setProbeCount(cached.length);
    setEpFormOpen(true);
    requestAnimationFrame(() => formRef.current?.querySelector("input")?.focus());
  };

  const handleProbeFormModels = async () => {
    const ticket = ++generation.current;
    setProbeLoading(true);
    setProbeError(null);
    const res = await probeEndpointModels({
      protocol: epProtocol,
      baseUrl: epUrl.trim(),
      apiKey: epKey.trim() || null,
      endpointId: editingId,
    });
    if (ticket !== generation.current) return;
    setProbeLoading(false);
    if (res.error) {
      setProbeError(res.error);
      return;
    }
    setProbeModels(res.models);
    setProbeCount(res.models.length);
    if (
      res.models.length > 0 &&
      (!epModel.trim() || epModel === "default" || epModel === "local-model")
    ) {
      setEpModel(res.models[0]);
    }
    setCustomModelMode(false);
  };

  const handleSaveEndpoint = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!epName.trim() || !epUrl.trim()) return;
    const slug =
      epName
        .trim()
        .toLowerCase()
        .replace(/[^a-z0-9]+/g, "-")
        .replace(/^-|-$/g, "") || `ep-${Date.now()}`;
    const id =
      editingId ?? (endpoints.some((x) => x.id === slug) ? `${slug}-${Date.now() % 1000}` : slug);
    const fallbackModel = buildModelOptions(epProtocol, probeModels, epModel)[0] ?? "default";
    const ctxRaw = epCtxOverride.trim();
    let contextLimit: number | null = null;
    if (ctxRaw !== "") {
      const parsedCtx = Number(ctxRaw);
      if (!Number.isFinite(parsedCtx) || !Number.isInteger(parsedCtx) || parsedCtx <= 0) {
        setCtxError(
          i18n.language === "ru"
            ? "Окно контекста должно быть положительным целым числом (например, 64000)."
            : "Context window must be a positive integer (e.g. 64000).",
        );
        return;
      }
      contextLimit = parsedCtx;
    }
    setCtxError(null);
    const original = endpoints.find((e) => e.id === editingId);
    const payload: ApiEndpoint = {
      id,
      name: epName.trim(),
      protocol: epProtocol,
      base_url: epUrl.trim(),
      default_model: epModel.trim() || fallbackModel,
      reasoning: epReasoning,
      max_concurrency: original?.max_concurrency ?? 2,
      request_delay_ms: original?.request_delay_ms ?? 150,
      context_limit: contextLimit,
    };
    const ok = await upsertEndpoint(payload, epKey.trim() || null);
    if (ok) {
      setEpFormOpen(false);
      setEpKey("");
      resetFormState();
    }
  };

  const handleCardModelsClick = async (ep: ApiEndpointInfo) => {
    setModelSearch("");
    if (expandedModelsEpId === ep.id) {
      setExpandedModelsEpId(null);
      return;
    }
    setExpandedModelsEpId(ep.id);
    await fetchEndpointModels(ep.id);
  };

  const formModelOptions = buildModelOptions(epProtocol, probeModels, epModel);

  const inGroup = (url: string) => isLocalEndpointUrl(url) === local;
  return (
    <>
      {manage && (
        <div className="preset-band">
          <div className="set-section-title">
            {local ? "Добавить локальный сервер" : "Добавить API"}
          </div>
          <div className="chip-row">
            {ENDPOINT_PRESETS.filter((p) => inGroup(p.base_url)).map((p) => (
              <button
                type="button"
                className="filter-chip"
                key={p.label}
                onClick={() => applyPreset(p)}
              >
                <SettingIcon name={isLocalEndpointUrl(p.base_url) ? "local" : "key"} />
                {p.label}
              </button>
            ))}
          </div>
        </div>
      )}
      {epFormOpen && (
        <form
          ref={formRef}
          className="connection-form"
          onSubmit={(e) => void handleSaveEndpoint(e)}
        >
          <div className="hud-row">
            <strong>{editingId ? "Изменить подключение" : "Новое подключение"}</strong>
            <span className="hud-muted">{protocolShortLabel(epProtocol)}</span>
          </div>
          <div className="form-grid-2">
            <label>
              Название
              <input
                className="m3-input"
                placeholder="Название (напр. Google Gemini)"
                value={epName}
                onChange={(e) => setEpName(e.target.value)}
                required
              />
            </label>
            <label>
              Протокол
              <select
                className="m3-select"
                value={epProtocol}
                onChange={(e) => {
                  const nextProto = e.target.value as ApiProtocol;
                  setEpProtocol(nextProto);
                  resetProbe();

                  const matched = ENDPOINT_PRESETS.find((p) => p.protocol === nextProto);
                  if (matched && !editingId) {
                    setEpUrl(matched.base_url);
                    setEpModel(matched.default_model);
                  }
                }}
              >
                <option value="gemini_native">Google Gemini Native</option>
                <option value="open_ai_compat">OpenAI-compatible</option>
                <option value="anthropic">Anthropic Messages</option>
              </select>
            </label>
          </div>
          <label>
            Адрес сервера
            <input
              className="m3-input"
              placeholder="Base URL (напр. https://generativelanguage.googleapis.com/v1beta)"
              value={epUrl}
              onChange={(e) => {
                setEpUrl(e.target.value);
                resetProbe();
              }}
              required
            />
          </label>
          <div className="form-grid-2">
            <label>
              API-ключ
              <input
                className="m3-input"
                type="password"
                placeholder={
                  editingHasKey
                    ? "Ключ сохранён (введите новый для замены)"
                    : isLocalEndpointUrl(epUrl)
                      ? "Оставьте пустым, если ключ не нужен"
                      : "Введите ключ сервиса"
                }
                value={epKey}
                autoComplete="off"
                onChange={(e) => {
                  setEpKey(e.target.value);
                  resetProbe();
                }}
              />
            </label>
            <label>
              Окно контекста, токенов
              <input
                className="m3-input"
                type="text"
                inputMode="numeric"
                placeholder="Окно контекста (авто из API)"
                title="Оставьте пустым для автоматического определения из API (удобно задать вручную для Ollama/LM Studio)"
                value={epCtxOverride}
                onChange={(e) => {
                  setEpCtxOverride(e.target.value);
                  setCtxError(null);
                }}
                aria-invalid={Boolean(ctxError)}
                data-testid="endpoint-context-limit-input"
              />
              {ctxError && (
                <span className="ep-status-err" role="alert" data-testid="endpoint-context-limit-error">
                  {ctxError}
                </span>
              )}
            </label>
          </div>
          <label htmlFor={modelId}>Модель по умолчанию</label>
          <div className="ep-model-row">
            {customModelMode ? (
              <input
                className="m3-input"
                style={{ flex: 1, minWidth: 0 }}
                id={modelId}
                placeholder="ID модели (напр. gemini-2.5-flash)"
                value={epModel}
                onChange={(e) => setEpModel(e.target.value)}
              />
            ) : (
              <select
                className="m3-select"
                style={{ flex: 1, minWidth: 0 }}
                value={epModel || formModelOptions[0] || ""}
                onChange={(e) => setEpModel(e.target.value)}
                id={modelId}
                data-testid="form-model-select"
              >
                {formModelOptions.map((m) => (
                  <option key={m} value={m}>
                    {m}
                  </option>
                ))}
              </select>
            )}
            <button
              type="button"
              className="m3-btn tonal sm"
              disabled={probeLoading || !epUrl.trim()}
              onClick={() => void handleProbeFormModels()}
              title="Загрузить актуальный список моделей с API"
              data-testid="probe-models-btn"
            >
              {probeLoading ? "Загрузка…" : "Загрузить модели"}
            </button>
            <button
              type="button"
              className="m3-btn ghost sm"
              onClick={() => setCustomModelMode((v) => !v)}
            >
              {customModelMode ? "Список" : "Вручную"}
            </button>
          </div>

          {probeError && (
            <div className="ep-status-err" title={probeError} data-testid="endpoint-probe-error">
              {localizeProbeError(probeError, i18n.language === "ru" ? "ru" : "en")}
            </div>
          )}
          {!probeError && probeCount !== null && (
            <div className="ep-status-ok">
              ✓ Загружено моделей с API: {probeCount}. Выберите нужную в списке выше.
            </div>
          )}

          <div style={{ display: "flex", gap: 8, justifyContent: "flex-end" }}>
            <button
              type="button"
              className="m3-btn ghost sm"
              onClick={() => {
                setEpFormOpen(false);
                resetFormState();
              }}
            >
              Отмена
            </button>
            <button type="submit" className="m3-btn primary sm">
              {editingId ? "Сохранить изменения" : "Сохранить подключение"}
            </button>
          </div>
        </form>
      )}

      {endpoints
        .filter((ep) => inGroup(ep.base_url))
        .map((ep) => {
          const isActive = !activeHarnessId && ep.id === (activeEndpointId ?? endpoints[0]?.id);
          const loaded = endpointModels[ep.id] ?? [];
          const limits = endpointModelLimits[ep.id] ?? {};
          const isLoading = Boolean(endpointModelsLoading[ep.id]);
          const loadErr = endpointModelsError[ep.id] ?? null;
          const options = buildModelOptions(ep.protocol, loaded, ep.default_model);
          const panelOpen = expandedModelsEpId === ep.id;
          const filteredList = (loaded.length > 0 ? loaded : options).filter((m) =>
            !modelSearch.trim() ? true : m.toLowerCase().includes(modelSearch.trim().toLowerCase()),
          );
          const ctxLabel = fmtCtx(ep.context_limit ?? limits[ep.default_model]);

          return (
            <div
              key={ep.id}
              className={`connection ${isActive ? "chosen" : ""}`}
              data-testid={`endpoint-card-${ep.id}`}
            >
              <div className="connection-main">
                <span className="source-icon">
                  <SettingIcon name={isLocalEndpointUrl(ep.base_url) ? "local" : "key"} />
                </span>
                <div className="source-name">
                  <strong title={ep.name}>{ep.name}</strong>
                  <span title={ep.base_url}>
                    {isLocalEndpointUrl(ep.base_url) ? "Локально" : protocolShortLabel(ep.protocol)}{" "}
                    · {ep.default_model}
                    {ctxLabel && " · " + ctxLabel}
                  </span>
                </div>
                <div className="source-actions">
                  <button
                    className="choose-source"
                    type="button"
                    aria-pressed={isActive}
                    onClick={() => void setActiveEndpoint(ep.id)}
                  >
                    {isActive ? (
                      <>
                        <IconCheck />
                        Выбрано
                      </>
                    ) : (
                      "Выбрать"
                    )}
                  </button>
                  <button
                    type="button"
                    className="m3-btn sm ghost"
                    onClick={() => void handleCardModelsClick(ep)}
                    aria-expanded={panelOpen}
                    data-testid={`endpoint-models-btn-${ep.id}`}
                  >
                    {isLoading ? "Загрузка…" : "Модели"}
                  </button>
                  {ep.key_present && (
                    <button
                      type="button"
                      className="m3-btn sm ghost"
                      data-testid={`endpoint-delete-key-${ep.id}`}
                      title="Удалить сохранённый API-ключ (подключение останется)"
                      onClick={async () => {
                        if (await confirmDeleteApiKey(ep.name)) {
                          await deleteEndpointKey(ep.id);
                        }
                      }}
                    >
                      Удалить ключ
                    </button>
                  )}
                  <button
                    type="button"
                    className="icon-btn"
                    aria-label={`Изменить ${ep.name}`}
                    title="Изменить"
                    onClick={() => openEditEndpoint(ep)}
                  >
                    <SettingIcon name="edit" />
                  </button>
                  <button
                    type="button"
                    className="icon-btn remove-source"
                    aria-label={`Удалить ${ep.name}`}
                    title="Удалить"
                    onClick={async () => {
                      if (await confirmRemoval(ep.name, "api")) {
                        if (editingId === ep.id) {
                          setEpFormOpen(false);
                          resetFormState();
                        }
                        await deleteEndpoint(ep.id);
                      }
                    }}
                  >
                    <IconTrash />
                  </button>
                </div>
              </div>
              {manage && (
                <div className="source-detail">
                  <div className="ep-model-row">
                    <select
                      className="m3-select"
                      style={{ flex: 1, minWidth: 0 }}
                      value={ep.default_model}
                      onChange={(e) => void setEndpointDefaultModel(ep.id, e.target.value)}
                      aria-label={`Модель для ${ep.name}`}
                      data-testid={`endpoint-model-select-${ep.id}`}
                    >
                      {options.map((m) => {
                        const ml = fmtCtx(limits[m]);
                        return (
                          <option key={m} value={m}>
                            {ml ? `${m} (${ml})` : m}
                          </option>
                        );
                      })}
                    </select>
                  </div>
                  <div className="hud-row">
                    <span
                      className="hud-mono"
                      style={{ overflow: "hidden", textOverflow: "ellipsis" }}
                    >
                      {ep.base_url}
                    </span>
                    <span className={`badge ${ep.key_present ? "ok" : "warn"}`}>
                      {ep.key_present ? `Ключ ${ep.masked_tail ?? "сохранён"}` : "Без ключа"}
                    </span>
                  </div>
                </div>
              )}
              {loadErr && (
                <div
                  className="ep-status-err"
                  data-testid={`endpoint-models-err-${ep.id}`}
                  title={loadErr}
                >
                  {localizeProbeError(loadErr, i18n.language === "ru" ? "ru" : "en")}
                </div>
              )}

              {panelOpen && (
                <div className="ep-models-panel" data-testid={`endpoint-models-panel-${ep.id}`}>
                  <div className="ep-model-row">
                    <input
                      className="m3-input"
                      style={{ flex: 1, minWidth: 0 }}
                      aria-label="Поиск модели API"
                      placeholder="Поиск модели… (напр. flash, pro, gemma)"
                      value={modelSearch}
                      onChange={(e) => setModelSearch(e.target.value)}
                    />
                    <button
                      type="button"
                      className="m3-btn ghost sm"
                      disabled={isLoading}
                      onClick={() => void fetchEndpointModels(ep.id)}
                      title="Обновить список с сервера"
                    >
                      ↻
                    </button>
                  </div>
                  {isLoading ? (
                    <div className="hud-muted">Запрашиваю список моделей у API…</div>
                  ) : filteredList.length === 0 ? (
                    <div className="hud-muted">
                      {loaded.length === 0
                        ? "Не удалось получить модели. Проверьте API-ключ и URL."
                        : "Ничего не найдено по фильтру."}
                    </div>
                  ) : (
                    <div className="ep-models-list">
                      {filteredList.slice(0, 80).map((m) => {
                        const selected = m === ep.default_model;
                        const ml = fmtCtx(limits[m]);
                        return (
                          <button
                            key={m}
                            type="button"
                            className={`ep-model-item ${selected ? "active" : ""}`}
                            onClick={() => {
                              void setEndpointDefaultModel(ep.id, m);
                              setExpandedModelsEpId(null);
                            }}
                          >
                            <span className="hud-mono">{m}</span>
                            <span style={{ display: "inline-flex", gap: 6, alignItems: "center" }}>
                              {ml && <span className="hud-muted">{ml}</span>}
                              {selected && <span className="badge ok">✓</span>}
                            </span>
                          </button>
                        );
                      })}
                    </div>
                  )}
                </div>
              )}
            </div>
          );
        })}
    </>
  );
}
