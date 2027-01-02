import { type FormEvent, useId, useRef, useState } from "react";
import { type Msg, msg, t } from "../../i18n";
import type { ApiEndpoint, ApiEndpointInfo, ApiProtocol } from "../../api/types";
import { useRetrStore } from "../../store/retr";
import {
  buildModelOptions,
  ENDPOINT_PRESETS,
  isLocalEndpointUrl,
} from "../../utils/endpointModels";
import { localizeProbeError } from "../../utils/errors";
import { IconChevronDown } from "../common/Icons";
import { Segmented } from "../common/parts";

const OTHER = "other";
const PROTOCOLS: ReadonlyArray<{ id: ApiProtocol; label: string | Msg }> = [
  { id: "open_ai_compat", label: msg("OpenAI-совместимый") },
  { id: "gemini_native", label: "Google Gemini" },
  { id: "anthropic", label: "Anthropic Messages" },
];

type Probe =
  | { state: "idle" | "loading" }
  | { state: "ok"; models: string[] }
  | { state: "error"; message: string };

function slugId(name: string, taken: (id: string) => boolean): string {
  const slug =
    name
      .toLowerCase()
      .replace(/[^a-z0-9]+/g, "-")
      .replace(/^-|-$/g, "") || `ep-${Date.now()}`;
  return taken(slug) ? `${slug}-${Date.now() % 1000}` : slug;
}

/** Новое подключение по адресу сервера (облачное или локальное) либо правка сохранённого. */
export function ApiForm({
  local,
  editing,
  onClose,
}: {
  local: boolean;
  editing?: ApiEndpointInfo;
  onClose: () => void;
}) {
  const endpoints = useRetrStore((s) => s.endpoints);
  const cachedModels = useRetrStore((s) => (editing ? s.endpointModels[editing.id] : undefined));
  const upsertEndpoint = useRetrStore((s) => s.upsertEndpoint);
  const probeEndpointModels = useRetrStore((s) => s.probeEndpointModels);

  const presets = ENDPOINT_PRESETS.filter((p) => isLocalEndpointUrl(p.base_url) === local);
  const [service, setService] = useState(presets[0].label);
  const [name, setName] = useState(editing?.name ?? "");
  const [protocol, setProtocol] = useState<ApiProtocol>(editing?.protocol ?? presets[0].protocol);
  const [url, setUrl] = useState(editing?.base_url ?? presets[0].base_url);
  const [key, setKey] = useState("");
  const [model, setModel] = useState(editing?.default_model ?? "");
  const [manualModel, setManualModel] = useState(false);
  const [contextText, setContextText] = useState(
    editing?.context_limit ? String(editing.context_limit) : "",
  );
  const [contextError, setContextError] = useState(false);
  const [more, setMore] = useState(Boolean(editing));
  const [probe, setProbe] = useState<Probe>(
    cachedModels?.length ? { state: "ok", models: cachedModels } : { state: "idle" },
  );
  const [saving, setSaving] = useState(false);
  const probeSeq = useRef(0);
  const modelId = useId();

  const isOther = service === OTHER;
  const serviceName = isOther ? t("Свой сервер") : service;
  const resetProbe = () => {
    probeSeq.current++;
    setProbe({ state: "idle" });
  };
  const pickService = (id: string) => {
    const preset = presets.find((p) => p.label === id);
    setService(id);
    setProtocol(preset?.protocol ?? "open_ai_compat");
    setUrl(preset?.base_url ?? "");
    setModel("");
    resetProbe();
  };

  const check = async () => {
    const seq = ++probeSeq.current;
    setProbe({ state: "loading" });
    const res = await probeEndpointModels({
      protocol,
      baseUrl: url.trim(),
      apiKey: key.trim() || null,
      endpointId: editing?.id ?? null,
    });
    if (seq !== probeSeq.current) return;
    if (res.error) {
      setProbe({ state: "error", message: res.error });
      return;
    }
    setProbe({ state: "ok", models: res.models });
    setManualModel(false);
    const preset = presets.find((p) => p.label === service)?.default_model;
    if (!model.trim()) {
      setModel(preset && res.models.includes(preset) ? preset : (res.models[0] ?? ""));
    }
  };

  const save = async () => {
    const text = contextText.trim();
    const limit = text === "" ? null : Number(text);
    if (limit !== null && (!Number.isInteger(limit) || limit <= 0)) {
      setContextError(true);
      setMore(true);
      return;
    }
    const finalName = name.trim() || serviceName;
    const loaded = probe.state === "ok" ? probe.models : [];
    const presetModel = presets.find((p) => p.label === service)?.default_model;
    const payload: ApiEndpoint = {
      id: editing?.id ?? slugId(finalName, (id) => endpoints.some((e) => e.id === id)),
      name: finalName,
      protocol,
      base_url: url.trim(),
      default_model:
        model.trim() || (loaded[0] ?? presetModel ?? buildModelOptions(protocol, loaded)[0]),
      reasoning: editing?.reasoning ?? "auto",
      max_concurrency: editing?.max_concurrency ?? 2,
      request_delay_ms: editing?.request_delay_ms ?? 150,
      context_limit: limit,
    };
    setSaving(true);
    const ok = await upsertEndpoint(payload, key.trim() || null);
    setSaving(false);
    if (ok) onClose();
  };

  // Новое подключение сначала проверяем: так сразу видны ошибка в ключе и список моделей.
  const readyToSave = Boolean(editing) || probe.state === "ok";
  const submit = (e: FormEvent) => {
    e.preventDefault();
    void (readyToSave ? save() : check());
  };

  const showUrl = local || isOther || more;
  const showModel = Boolean(editing) || probe.state === "ok" || probe.state === "error";
  const modelOptions = buildModelOptions(
    protocol,
    probe.state === "ok" ? probe.models : undefined,
    model,
  );
  const urlField = (
    <label className="field">
      {t("Адрес сервера")}
      <input
        value={url}
        onChange={(e) => {
          setUrl(e.target.value);
          resetProbe();
        }}
        placeholder={local ? "http://127.0.0.1:8080/v1" : "https://example.com/v1"}
        spellCheck={false}
        required
      />
    </label>
  );
  const keyField = (
    <label className="field">
      {local ? t("Ключ, если нужен") : t("Ключ API")}
      <input
        type="password"
        value={key}
        onChange={(e) => {
          setKey(e.target.value);
          resetProbe();
        }}
        placeholder={
          editing?.key_present ? t("Сохранён, введите новый для замены") : t("Хранится в системе")
        }
        autoComplete="off"
        required={!local && !isOther && !editing}
      />
    </label>
  );

  return (
    <form
      className="connection-panel bracket"
      onSubmit={submit}
      aria-label={editing ? t("Изменить {name}", { name: editing.name }) : t("Новое подключение")}
      data-testid={editing ? `endpoint-form-${editing.id}` : "new-endpoint-form"}
    >
      {!editing && (
        <Segmented
          label={t("Сервис")}
          options={[
            ...presets.map((p) => ({ id: p.label, label: p.label })),
            { id: OTHER, label: t("Другой") },
          ]}
          value={service}
          onChange={pickService}
        />
      )}
      {showUrl && !(more && !local && !isOther) && urlField}
      {!local && keyField}

      {showModel && (
        <div className="field">
          <label htmlFor={modelId}>{t("Модель")}</label>
          <span className="field-line">
            {manualModel ? (
              <input
                id={modelId}
                value={model}
                onChange={(e) => setModel(e.target.value)}
                placeholder={t("ID модели")}
                spellCheck={false}
              />
            ) : (
              <select
                id={modelId}
                value={model || modelOptions[0]}
                onChange={(e) => setModel(e.target.value)}
                data-testid="form-model-select"
              >
                {modelOptions.map((m) => (
                  <option key={m}>{m}</option>
                ))}
              </select>
            )}
            <button
              type="button"
              className="btn is-quiet"
              onClick={() => setManualModel((v) => !v)}
            >
              {manualModel ? t("Из списка") : t("Вписать")}
            </button>
          </span>
        </div>
      )}

      <button
        type="button"
        className="more-toggle"
        aria-expanded={more}
        onClick={() => setMore((v) => !v)}
      >
        {t("Дополнительно")}
        <IconChevronDown size={13} />
      </button>
      {more && (
        <>
          {!local && !isOther && urlField}
          <div className="field-pair">
            <label className="field">
              {t("Название")}
              <input
                value={name}
                onChange={(e) => setName(e.target.value)}
                placeholder={serviceName}
              />
            </label>
            <label className="field">
              {t("Окно контекста, токенов")}
              <input
                value={contextText}
                onChange={(e) => {
                  setContextText(e.target.value);
                  setContextError(false);
                }}
                inputMode="numeric"
                placeholder={t("Определить автоматически")}
                aria-invalid={contextError}
                data-testid="endpoint-context-limit-input"
              />
              {contextError && (
                <span
                  className="is-warning"
                  role="alert"
                  data-testid="endpoint-context-limit-error"
                >
                  {t("Введите целое число больше нуля, например 64000.")}
                </span>
              )}
            </label>
          </div>
          <div className="field-pair">
            <label className="field">
              {t("Протокол")}
              <select
                value={protocol}
                onChange={(e) => {
                  setProtocol(e.target.value as ApiProtocol);
                  resetProbe();
                }}
              >
                {PROTOCOLS.map((p) => (
                  <option key={p.id} value={p.id}>
                    {t(p.label)}
                  </option>
                ))}
              </select>
            </label>
            {local && keyField}
          </div>
        </>
      )}

      <div className="panel-foot">
        <span className="work-note" role="status">
          {probe.state === "loading" && (
            <>
              <i className="state-mark is-running" />

              {t("Проверяю")}
            </>
          )}
          {probe.state === "ok" && (
            <>
              <i className="state-mark is-approved" />
              {t("Связь есть, моделей:")} {probe.models.length}
            </>
          )}
          {probe.state === "error" && (
            <span className="is-warning" title={probe.message} data-testid="endpoint-probe-error">
              {localizeProbeError(probe.message)}
            </span>
          )}
        </span>
        <span className="btn-row">
          <button type="button" className="btn is-quiet" onClick={onClose}>
            {t("Отмена")}
          </button>
          {editing ? (
            <button
              type="button"
              className="btn"
              disabled={probe.state === "loading" || !url.trim()}
              onClick={() => void check()}
              data-testid="probe-models-btn"
            >
              {t("Проверить связь")}
            </button>
          ) : (
            probe.state === "error" && (
              <button
                type="button"
                className="btn"
                disabled={saving || !url.trim()}
                onClick={() => void save()}
                data-testid="save-unchecked-btn"
              >
                {t("Добавить без проверки")}
              </button>
            )
          )}
          <button
            type="submit"
            className="btn is-primary"
            disabled={saving || probe.state === "loading"}
            data-testid={readyToSave ? "endpoint-save-btn" : "probe-models-btn"}
          >
            {editing ? t("Сохранить") : readyToSave ? t("Добавить") : t("Проверить связь")}
          </button>
        </span>
      </div>
    </form>
  );
}
