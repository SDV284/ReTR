import { useRef, useState } from "react";
import type { DriverKind, HarnessKind, HarnessDetectedInfo } from "../../api/types";
import { useRetrStore } from "../../store/retr";
import {
  authStatusBadge,
  HARNESS_EXPERIMENTAL_PRESETS,
  HARNESS_PRIMARY_PRESETS,
  inferHarnessKind,
  isExperimentalHarnessKind,
  makeNewHarnessProfile,
  presetForKind,
  worksWithoutLogin,
} from "../../utils/harnessPresets";
import { useModelLabel } from "../agent/useModelLabel";
import { HarnessAuthBox } from "../common/HarnessAuthBox";
import { IconTrash, IconSync, IconCheck } from "../common/Icons";
import { SettingIcon, confirmRemoval } from "./controls";
function driverKindLabel(kind: DriverKind): string {
  switch (kind) {
    case "acp":
      return "ACP";
    case "claude_code":
      return "Claude CLI";
    case "codex":
      return "Codex CLI";
    case "pi_rpc":
      return "pi CLI";
    default:
      return "API";
  }
}

export function CliConnections({ manage }: { manage: boolean }) {
  const harnesses = useRetrStore((s) => s.harnesses);
  const harnessPresets = useRetrStore((s) => s.harnessPresets);
  const activeHarnessId = useRetrStore((s) => s.activeHarnessId);
  const harnessesLoading = useRetrStore((s) => s.harnessesLoading);
  const harnessModels = useRetrStore((s) => s.harnessModels);
  const harnessModelsLoading = useRetrStore((s) => s.harnessModelsLoading);
  const harnessModelsError = useRetrStore((s) => s.harnessModelsError);
  const harnessAuthState = useRetrStore((s) => s.harnessAuthState);
  const loadHarnesses = useRetrStore((s) => s.loadHarnesses);
  const openWizard = () => {
    useRetrStore.getState().openOnboardingWizard({
      settingsOpen: true,
      settingsTab: "connections",
      connectionsFilter: "harnesses",
    });
  };
  const setActiveHarness = useRetrStore((s) => s.setActiveHarness);
  const upsertHarness = useRetrStore((s) => s.upsertHarness);
  const deleteHarness = useRetrStore((s) => s.deleteHarness);
  const checkHarnessAuth = useRetrStore((s) => s.checkHarnessAuth);
  const loginHarness = useRetrStore((s) => s.loginHarness);
  const modelLabel = useModelLabel();
  const cancelHarnessLogin = useRetrStore((s) => s.cancelHarnessLogin);
  const logoutHarness = useRetrStore((s) => s.logoutHarness);
  const fetchHarnessModels = useRetrStore((s) => s.fetchHarnessModels);
  const setHarnessDefaultModel = useRetrStore((s) => s.setHarnessDefaultModel);

  const [newHarnessOpen, setNewHarnessOpen] = useState(false);
  const [newHarnessKind, setNewHarnessKind] = useState<HarnessKind>("codex");
  const [newHarnessName, setNewHarnessName] = useState("");
  const [newHarnessBinary, setNewHarnessBinary] = useState("");
  const [editingHarnessId, setEditingHarnessId] = useState<string | null>(null);
  const [hNameDraft, setHNameDraft] = useState("");
  const [hBinaryDraft, setHBinaryDraft] = useState("");
  const [hModelDraft, setHModelDraft] = useState("");
  const [hExtraArgsDraft, setHExtraArgsDraft] = useState("");
  const [hStrictDraft, setHStrictDraft] = useState(true);
  const [expandedModelsHarnessId, setExpandedModelsHarnessId] = useState<string | null>(null);
  const [harnessModelSearch, setHarnessModelSearch] = useState("");

  const formRef = useRef<HTMLFormElement>(null);
  const openNewHarnessForm = (kind: HarnessKind) => {
    const draft = makeNewHarnessProfile(kind, harnesses);
    setNewHarnessKind(kind);
    setNewHarnessName(draft.name);
    setNewHarnessBinary("");
    setNewHarnessOpen(true);
    requestAnimationFrame(() => formRef.current?.querySelector("input")?.focus());
  };

  const handleCreateHarness = async (e: React.FormEvent) => {
    e.preventDefault();
    const profile = makeNewHarnessProfile(newHarnessKind, harnesses, newHarnessName);
    profile.binary_override = newHarnessBinary.trim() || null;
    const ok = await upsertHarness(profile);
    if (ok) {
      setNewHarnessOpen(false);
      setNewHarnessName("");
      setNewHarnessBinary("");
    }
  };

  const openEditHarness = (h: HarnessDetectedInfo) => {
    if (editingHarnessId === h.id) {
      setEditingHarnessId(null);
      return;
    }
    setEditingHarnessId(h.id);
    setHNameDraft(h.name);
    setHBinaryDraft(h.binary_override ?? "");
    setHModelDraft(h.default_model ?? "");
    setHExtraArgsDraft(h.extra_args.join(" "));
    setHStrictDraft(h.strict_isolation);
  };

  const handleSaveHarness = async (h: HarnessDetectedInfo, e: React.FormEvent) => {
    e.preventDefault();
    const extraArgs = hExtraArgsDraft
      .trim()
      .split(/\s+/)
      .filter((s) => s.length > 0);
    const ok = await upsertHarness({
      id: h.id,
      name: hNameDraft.trim() || h.name,
      kind: inferHarnessKind(h),
      driver_kind: h.driver_kind,
      binary_override: hBinaryDraft.trim() || null,
      default_model: hModelDraft.trim(),
      reasoning: h.reasoning,
      extra_args: extraArgs,
      strict_isolation: hStrictDraft,
    });
    if (ok) {
      setEditingHarnessId(null);
    }
  };

  const handleHarnessModelsClick = async (h: HarnessDetectedInfo) => {
    setHarnessModelSearch("");
    if (expandedModelsHarnessId === h.id) {
      setExpandedModelsHarnessId(null);
      return;
    }
    setExpandedModelsHarnessId(h.id);
    await fetchHarnessModels(h.id);
  };

  const primaryHarnesses = harnesses.filter((h) => !isExperimentalHarnessKind(inferHarnessKind(h)));
  const experimentalHarnesses = harnesses.filter((h) =>
    isExperimentalHarnessKind(inferHarnessKind(h)),
  );
  const renderHarnessCard = (h: HarnessDetectedInfo) => {
    const isActive = activeHarnessId === h.id;
    const isEditing = editingHarnessId === h.id;
    const panelOpen = expandedModelsHarnessId === h.id;
    const loaded = harnessModels[h.id] ?? [];
    const isLoadingModels = Boolean(harnessModelsLoading[h.id]);
    const loadErr = harnessModelsError[h.id] ?? null;
    const authUi = harnessAuthState[h.id];
    const authBadge = h.installed
      ? authStatusBadge(h.auth_status, worksWithoutLogin(h))
      : { label: "✕ Не установлен", cls: "err" as const };
    const isExp = isExperimentalHarnessKind(inferHarnessKind(h));
    const filteredModels = loaded.filter((m) => {
      const q = harnessModelSearch.trim().toLowerCase();
      if (!q) return true;
      return m.id.toLowerCase().includes(q) || (m.display_name?.toLowerCase().includes(q) ?? false);
    });

    return (
      <div
        key={h.id}
        className={`connection ${isActive ? "chosen" : ""} ${h.installed ? "" : "unavailable"}`}
        data-testid={`harness-card-${h.id}`}
      >
        <div className="connection-main">
          <span className="source-icon">
            <SettingIcon name="terminal" />
          </span>
          <div className="source-name">
            <strong title={h.name}>{h.name}</strong>
            <span>
              {driverKindLabel(h.driver_kind)} · {h.default_model ? modelLabel(h.default_model, h.id) : "Модель CLI"}
              {isExp ? " · Экспериментальный" : ""}
            </span>
          </div>
          <div className="source-actions">
            <button
              type="button"
              className="choose-source"
              disabled={!h.installed && !isActive}
              aria-pressed={isActive}
              onClick={() => void setActiveHarness(isActive ? null : h.id)}
              data-testid={`harness-activate-${h.id}`}
              title={isActive ? "Снять выбор" : undefined}
            >
              {isActive ? (
                <>
                  <IconCheck />
                  Выбрано
                </>
              ) : h.installed ? (
                "Выбрать"
              ) : (
                "Недоступно"
              )}
            </button>
            {h.installed && h.supports_model_listing && (
              <button
                type="button"
                className="m3-btn ghost sm"
                disabled={isLoadingModels}
                aria-expanded={panelOpen}
                onClick={() => void handleHarnessModelsClick(h)}
                data-testid={`harness-models-btn-${h.id}`}
              >
                {isLoadingModels ? "Загрузка…" : "Модели"}
              </button>
            )}
            <button
              type="button"
              aria-expanded={isEditing}
              className="icon-btn"
              title="Настроить"
              aria-label={`Настроить ${h.name}`}
              onClick={() => openEditHarness(h)}
              data-testid={`harness-edit-btn-${h.id}`}
            >
              <SettingIcon name="edit" />
            </button>
            <button
              type="button"
              className="icon-btn remove-source"
              title="Удалить профиль"
              aria-label={`Удалить ${h.name}`}
              onClick={async () => {
                if (await confirmRemoval(h.name, "cli")) await deleteHarness(h.id, true);
              }}
              data-testid={`harness-delete-btn-${h.id}`}
            >
              <IconTrash />
            </button>
          </div>
        </div>
        <div className="connection-auth">
          <span className={`badge ${authBadge.cls}`} data-testid={`harness-auth-badge-${h.id}`}>
            {authBadge.label}
          </span>
          {!manage && h.installed && h.auth_status === "authenticated" && (
            <span className="hud-muted">{h.auth_account}</span>
          )}
          {!manage &&
            !isEditing &&
            h.installed &&
            h.auth_status !== "authenticated" &&
            !authUi?.running && (
              <button
                className="m3-btn tonal sm"
                type="button"
                onClick={() => void loginHarness(h.id)}
              >
                Войти
              </button>
            )}
        </div>
        {(manage || isEditing || authUi?.running) && (
          <>
            {h.installed ? (
              <div className="harness-auth-row">
                <div className="harness-account-info" data-testid={`harness-account-info-${h.id}`}>
                  <span className="harness-account-primary">
                    {h.auth_status === "authenticated"
                      ? (h.auth_account ?? "Аккаунт подключён")
                      : "Аккаунт не подключён"}
                  </span>
                  <span className="harness-account-detail">
                    {h.auth_detail ? h.auth_detail : "Изолированное хранилище профиля ReTR"}
                  </span>
                </div>
                <div
                  style={{ display: "inline-flex", gap: 5, alignItems: "center", flexShrink: 0 }}
                >
                  {authUi?.running ? (
                    <button
                      type="button"
                      className="m3-btn danger sm"
                      onClick={() => void cancelHarnessLogin(h.id)}
                      data-testid={`harness-login-cancel-${h.id}`}
                    >
                      Отменить вход
                    </button>
                  ) : (
                    <button
                      type="button"
                      className={`m3-btn ${h.auth_status === "authenticated" ? "ghost" : "tonal"} sm`}
                      onClick={() => void loginHarness(h.id)}
                      data-testid={`harness-login-btn-${h.id}`}
                    >
                      {h.auth_status === "authenticated" ? "Сменить аккаунт" : "Войти в аккаунт"}
                    </button>
                  )}
                  {h.auth_status === "authenticated" && !authUi?.running && (
                    <button
                      type="button"
                      className="m3-btn ghost sm"
                      onClick={() => void logoutHarness(h.id)}
                      data-testid={`harness-logout-btn-${h.id}`}
                    >
                      Выйти
                    </button>
                  )}
                  <button
                    type="button"
                    className="m3-btn ghost sm"
                    title="Проверить статус авторизации"
                    onClick={() => void checkHarnessAuth(h.id)}
                    data-testid={`harness-auth-check-${h.id}`}
                  >
                    ↻
                  </button>
                </div>
              </div>
            ) : (
              <div className="harness-unavail-note">
                CLI-программа не найдена на ПК.{" "}
                {h.install_hint || presetForKind(inferHarnessKind(h)).install_hint} — или укажите
                путь к бинарнику через «Настроить».
              </div>
            )}
          </>
        )}
        <HarnessAuthBox harnessId={h.id} authUi={authUi} />
        {(manage || isEditing) && (
          <div className="harness-path-row">
            <span
              className="hud-mono"
              style={{ overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap" }}
              title={h.binary_path ?? "Не найден в PATH"}
            >
              {h.version && `v${h.version} · `}
              {h.binary_path ?? "Не найден в PATH"}
            </span>
            <div style={{ display: "inline-flex", gap: 6, alignItems: "center", flexShrink: 0 }}>
              <span title={h.default_model || undefined}>
                {h.default_model ? modelLabel(h.default_model, h.id) : "модель: по умолчанию"}
              </span>
              <span
                className={`badge ${h.strict_isolation ? "ok" : "warn"}`}
                title={
                  h.strict_isolation
                    ? "Строгая 4-слойная изоляция включена"
                    : "Строгая изоляция ослаблена (экспериментальный режим)"
                }
              >
                {h.strict_isolation ? "Изоляция: Строгая" : "Изоляция: Свободная"}
              </span>
            </div>
          </div>
        )}

        {loadErr && (
          <div className="ep-status-err" data-testid={`harness-models-err-${h.id}`}>
            {loadErr}
          </div>
        )}

        {panelOpen && (
          <div className="ep-models-panel" data-testid={`harness-models-panel-${h.id}`}>
            <div className="ep-model-row">
              <input
                className="m3-input"
                style={{ flex: 1, minWidth: 0 }}
                aria-label="Поиск модели CLI"
                placeholder="Поиск модели CLI…"
                value={harnessModelSearch}
                onChange={(e) => setHarnessModelSearch(e.target.value)}
              />
              <button
                type="button"
                className="m3-btn ghost sm"
                disabled={isLoadingModels}
                onClick={() => void fetchHarnessModels(h.id)}
                title="Повторить запрос списка моделей"
              >
                ↻
              </button>
            </div>
            {isLoadingModels ? (
              <div className="hud-muted">Запрашиваю список моделей у CLI…</div>
            ) : filteredModels.length === 0 ? (
              <div className="hud-muted">
                {loaded.length === 0
                  ? "CLI не вернул список моделей (выполните вход в аккаунт выше)."
                  : "Ничего не найдено по фильтру."}
              </div>
            ) : (
              <div className="ep-models-list">
                {filteredModels.slice(0, 80).map((m) => {
                  const selected =
                    m.id === h.default_model ||
                    (m.reasoning_levels?.some((r) => r.model_id_override === h.default_model) ??
                      false);
                  const isDisabled = Boolean(m.disabled);
                  const pickModelId =
                    m.reasoning_levels?.find(
                      (r) => r.value === m.default_reasoning && r.model_id_override,
                    )?.model_id_override ??
                    m.reasoning_levels?.find((r) => r.model_id_override)?.model_id_override ??
                    m.id;
                  return (
                    <button
                      key={m.id}
                      type="button"
                      disabled={isDisabled}
                      title={
                        isDisabled
                          ? `${m.id} — недоступно на текущем тарифе${m.badge ? ` (${m.badge})` : ""}`
                          : m.id
                      }
                      className={`ep-model-item ${selected ? "active" : ""} ${isDisabled ? "disabled" : ""}`}
                      onClick={() => {
                        if (isDisabled) return;
                        void setHarnessDefaultModel(h.id, pickModelId);
                        setExpandedModelsHarnessId(null);
                      }}
                    >
                      <span className={m.display_name ? "" : "hud-mono"}>
                        {m.display_name || m.id}
                      </span>
                      <span
                        style={{
                          display: "inline-flex",
                          alignItems: "center",
                          gap: 5,
                        }}
                      >
                        {m.badge && (
                          <span className={`mp-plan-tag ${isDisabled ? "locked" : ""}`}>
                            {m.badge}
                          </span>
                        )}
                        {selected && <span className="badge ok">✓</span>}
                      </span>
                    </button>
                  );
                })}
                {filteredModels.length > 80 && (
                  <div className="hud-muted" style={{ padding: "4px 6px" }}>
                    Показано 80 из {filteredModels.length} — уточните поиск выше
                  </div>
                )}
              </div>
            )}
          </div>
        )}

        {isEditing && (
          <form
            className="harness-config-form"
            onSubmit={(e) => void handleSaveHarness(h, e)}
            data-testid={`harness-form-${h.id}`}
          >
            <label className="harness-field">
              <span>Название подключения</span>
              <input
                className="m3-input"
                placeholder="Например: Codex — основной"
                value={hNameDraft}
                onChange={(e) => setHNameDraft(e.target.value)}
                required
                data-testid={`harness-name-input-${h.id}`}
              />
            </label>
            <div className="form-grid-2">
              <label className="harness-field">
                <span>Путь к бинарнику (необязательно)</span>
                <input
                  className="m3-input"
                  placeholder="Авто из PATH"
                  value={hBinaryDraft}
                  onChange={(e) => setHBinaryDraft(e.target.value)}
                />
              </label>
              <label className="harness-field">
                <span>Модель по умолчанию</span>
                <input
                  className="m3-input"
                  placeholder="Пусто = по умолчанию CLI"
                  value={hModelDraft}
                  onChange={(e) => setHModelDraft(e.target.value)}
                />
              </label>
            </div>
            <label className="harness-field">
              <span>Дополнительные аргументы CLI (через пробел)</span>
              <input
                className="m3-input"
                placeholder="Например: --max-turns 25"
                value={hExtraArgsDraft}
                onChange={(e) => setHExtraArgsDraft(e.target.value)}
              />
            </label>
            <label className="set-row">
              <div>
                <div>Строгая 4-слойная изоляция (рекомендуется)</div>
                <div className="hud-muted">
                  Отключает встроенные файловые/shell-инструменты CLI, запускает в изолированном{" "}
                  <code>.retr/sandbox/</code> и проверяет целостность <code>game/tl/</code> после
                  хода.
                </div>
              </div>
              <input
                type="checkbox"
                checked={hStrictDraft}
                onChange={(e) => setHStrictDraft(e.target.checked)}
                data-testid={`harness-strict-${h.id}`}
              />
            </label>
            <div style={{ display: "flex", gap: 8, justifyContent: "flex-end" }}>
              <button
                type="button"
                className="m3-btn ghost sm"
                onClick={() => setEditingHarnessId(null)}
              >
                Отмена
              </button>
              <button type="submit" className="m3-btn primary sm">
                Сохранить подключение
              </button>
            </div>
          </form>
        )}
      </div>
    );
  };

  return (
    <>
      {manage && (
        <div className="preset-band">
          <div className="hud-row">
            <div className="set-section-title">Добавить программу</div>
            <button
              type="button"
              className="m3-btn ghost sm"
              data-testid="harnesses-redetect-btn"
              disabled={harnessesLoading}
              onClick={() => void loadHarnesses()}
            >
              <IconSync />
              {harnessesLoading ? "Поиск…" : "Найти на ПК"}
            </button>
          </div>
          <div className="chip-row">
            <button
              type="button"
              className="m3-btn primary sm"
              data-testid="open-cli-wizard"
              onClick={openWizard}
            >
              Мастер подключения
            </button>
            {HARNESS_PRIMARY_PRESETS.map((p) => {
              const live = presetForKind(p.kind, harnessPresets);
              return (
                <button
                  key={p.kind}
                  type="button"
                  className="filter-chip"
                  onClick={() => openNewHarnessForm(p.kind)}
                  title={
                    live.installed
                      ? `${p.default_name}: найден (${live.version ?? "CLI"}) — нажмите, чтобы добавить подключение`
                      : `${p.default_name}: CLI не найден на ПК (можно добавить сейчас и установить позже)`
                  }
                  data-testid={`add-harness-preset-${p.kind}`}
                >
                  <SettingIcon name="terminal" />
                  {p.default_name}
                  {live.installed ? " ✓" : ""}
                </button>
              );
            })}
          </div>
        </div>
      )}
      {newHarnessOpen && (
        <form
          className="connection-form"
          ref={formRef}
          onSubmit={(e) => void handleCreateHarness(e)}
          data-testid="new-harness-form"
        >
          <div className="hud-row">
            <strong>Новое подключение CLI</strong>
            <span className="hud-muted">Изолированный профиль ReTR</span>
          </div>
          <div className="form-grid-2">
            <label className="harness-field">
              <span>Провайдер</span>
              <select
                className="m3-select"
                value={newHarnessKind}
                onChange={(e) => {
                  const k = e.target.value as HarnessKind;
                  setNewHarnessKind(k);
                  setNewHarnessName(makeNewHarnessProfile(k, harnesses).name);
                }}
                data-testid="new-harness-kind-select"
              >
                <optgroup label="Основные">
                  {HARNESS_PRIMARY_PRESETS.map((p) => {
                    const live = presetForKind(p.kind, harnessPresets);
                    return (
                      <option key={p.kind} value={p.kind}>
                        {p.default_name}
                        {live.installed ? " (установлен)" : " (не найден на ПК)"}
                      </option>
                    );
                  })}
                </optgroup>
                <optgroup label="Экспериментальные">
                  {HARNESS_EXPERIMENTAL_PRESETS.map((p) => {
                    const live = presetForKind(p.kind, harnessPresets);
                    return (
                      <option key={p.kind} value={p.kind}>
                        {p.default_name}
                        {live.installed ? " (установлен)" : " (не найден на ПК)"}
                      </option>
                    );
                  })}
                </optgroup>
              </select>
            </label>
            <label className="harness-field">
              <span>Название подключения</span>
              <input
                className="m3-input"
                placeholder="Напр. Codex — личный"
                value={newHarnessName}
                onChange={(e) => setNewHarnessName(e.target.value)}
                required
                data-testid="new-harness-name-input"
              />
            </label>
          </div>
          <label className="harness-field">
            <span>Путь к бинарнику (необязательно — по умолчанию из PATH)</span>
            <input
              className="m3-input"
              placeholder={presetForKind(newHarnessKind).default_binary}
              value={newHarnessBinary}
              onChange={(e) => setNewHarnessBinary(e.target.value)}
            />
          </label>
          <div className="hud-muted" style={{ fontSize: 11 }}>
            Для каждого подключения ReTR создаёт отдельную изолированную папку профиля — вход/выход
            и сессии перевода никак не затрагивают работу CLI вне программы.
          </div>
          <div style={{ display: "flex", gap: 8, justifyContent: "flex-end" }}>
            <button
              type="button"
              className="m3-btn ghost sm"
              onClick={() => setNewHarnessOpen(false)}
            >
              Отмена
            </button>
            <button
              type="submit"
              className="m3-btn primary sm"
              data-testid="new-harness-submit-btn"
            >
              Добавить подключение
            </button>
          </div>
        </form>
      )}

      {primaryHarnesses.map(renderHarnessCard)}
      {(manage || experimentalHarnesses.length > 0) && (
        <div className="set-experimental-block" data-testid="harnesses-experimental-section">
          {manage && (
            <>
              <div className="set-section-title">Экспериментальные</div>
              <div className="chip-row">
                {HARNESS_EXPERIMENTAL_PRESETS.map((p) => {
                  const live = presetForKind(p.kind, harnessPresets);
                  return (
                    <button
                      key={p.kind}
                      type="button"
                      className="filter-chip"
                      onClick={() => openNewHarnessForm(p.kind)}
                      title={
                        live.installed
                          ? `${p.default_name}: найден (${live.version ?? "CLI"}) — экспериментальная поддержка`
                          : `${p.default_name}: CLI не найден на ПК (экспериментальная поддержка)`
                      }
                      data-testid={`add-harness-preset-${p.kind}`}
                    >
                      <SettingIcon name="terminal" />
                      {p.default_name}
                      {live.installed ? " ✓" : ""}
                    </button>
                  );
                })}
              </div>
            </>
          )}
          {experimentalHarnesses.map(renderHarnessCard)}
        </div>
      )}
    </>
  );
}
