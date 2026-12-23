import { useEffect, useRef, useState } from "react";
import type { HarnessDetectedInfo, HarnessKind } from "../../api/types";
import { useRetrStore } from "../../store/retr";
import { useSettingsStore } from "../../store/settings";
import {
  authStatusBadge,
  HARNESS_PRIMARY_PRESETS,
  inferHarnessKind,
  makeNewHarnessProfile,
  presetForKind,
  worksWithoutLogin,
} from "../../utils/harnessPresets";
import { Wordmark } from "../brand/Wordmark";
import { HarnessAuthBox } from "../common/HarnessAuthBox";
import { IconCheck, IconClose, IconPlus, IconSync, IconTrash } from "../common/Icons";
import { useDialogKeys } from "../common/useDialogKeys";
import { confirmRemoval } from "../settings/controls";

type Step = 1 | 2;

export function OnboardingWizard() {
  const open = useRetrStore((s) => s.onboardingOpen);
  if (!open) return null;
  return <CliWizardDialog />;
}

function CliWizardDialog() {
  const closeOnboardingWizard = useRetrStore((s) => s.closeOnboardingWizard);
  const harnesses = useRetrStore((s) => s.harnesses);
  const harnessPresets = useRetrStore((s) => s.harnessPresets);
  const activeHarnessId = useRetrStore((s) => s.activeHarnessId);
  const activeEndpointId = useRetrStore((s) => s.activeEndpointId);
  const harnessesLoading = useRetrStore((s) => s.harnessesLoading);
  const harnessAuthState = useRetrStore((s) => s.harnessAuthState);
  const loadHarnesses = useRetrStore((s) => s.loadHarnesses);
  const upsertHarness = useRetrStore((s) => s.upsertHarness);
  const deleteHarness = useRetrStore((s) => s.deleteHarness);
  const setActiveHarness = useRetrStore((s) => s.setActiveHarness);
  const loginHarness = useRetrStore((s) => s.loginHarness);
  const cancelHarnessLogin = useRetrStore((s) => s.cancelHarnessLogin);
  const checkHarnessAuth = useRetrStore((s) => s.checkHarnessAuth);

  const setPatch = useSettingsStore((s) => s.setPatch);

  const [step, setStep] = useState<Step>(1);
  const [nameDrafts, setNameDrafts] = useState<Record<string, string>>(() =>
    Object.fromEntries(harnesses.map((h) => [h.id, h.name])),
  );

  const dialogRef = useRef<HTMLElement>(null);
  const bodyRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    void loadHarnesses();
  }, [loadHarnesses]);

  useEffect(() => {
    setNameDrafts((prev) => {
      const next: Record<string, string> = {};
      for (const h of harnesses) {
        next[h.id] = prev[h.id] !== undefined ? prev[h.id] : h.name;
      }
      return next;
    });
  }, [harnesses]);

  useEffect(() => {
    if (bodyRef.current) bodyRef.current.scrollTop = 0;
  }, [step]);

  const handleAddPreset = (kind: HarnessKind) => {
    const profile = makeNewHarnessProfile(kind, harnesses);
    void upsertHarness(profile, { silent: true });
  };

  const commitNameIfChanged = async (h: HarnessDetectedInfo) => {
    const nextName = (nameDrafts[h.id] ?? h.name).trim();
    if (!nextName || nextName === h.name) return;
    await upsertHarness(
      {
        id: h.id,
        name: nextName,
        kind: inferHarnessKind(h),
        driver_kind: h.driver_kind,
        binary_override: h.binary_override,
        default_model: h.default_model,
        reasoning: h.reasoning,
        extra_args: h.extra_args,
        strict_isolation: h.strict_isolation,
      },
      { silent: true },
    );
  };

  const handleClose = () => {
    closeOnboardingWizard();
  };

  const handleFinish = async (openApiSettings = false) => {
    for (const h of harnesses) {
      await commitNameIfChanged(h);
    }
    const hasExplicitSource = Boolean(activeHarnessId || activeEndpointId);
    if (!openApiSettings && !hasExplicitSource) {
      const firstReady =
        harnesses.find((h) => h.installed && h.auth_status === "authenticated") ??
        harnesses.find((h) => h.installed && worksWithoutLogin(h));
      if (firstReady) {
        await setActiveHarness(firstReady.id);
      }
    }
    if (!(await setPatch({ onboarding_completed: true }))) return;
    closeOnboardingWizard({ openApiSettings });
  };

  const handleSkip = async () => {
    if (!(await setPatch({ onboarding_completed: true }))) return;
    closeOnboardingWizard();
  };

  useDialogKeys(dialogRef, handleClose, true);

  return (
    <div
      className="settings-backdrop wizard-backdrop"
      data-testid="onboarding-wizard"
      onMouseDown={(e) => {
        if (e.target === e.currentTarget) handleClose();
      }}
    >
      <section
        ref={dialogRef}
        className="wizard-modal"
        role="dialog"
        aria-modal="true"
        aria-label="Подключение CLI"
      >
        <header className="wizard-head">
          <Wordmark />
          <span className="settings-divider" aria-hidden="true" />
          <h2 className="wizard-title">Подключение CLI</h2>
          <button
            type="button"
            className="icon-btn wizard-close"
            onClick={handleClose}
            aria-label="Закрыть мастер подключения CLI"
            data-testid="wizard-close-btn"
          >
            <IconClose size={17} />
          </button>
        </header>

        <div className="wizard-tabs" role="tablist" aria-label="Шаги подключения CLI">
          <button
            type="button"
            role="tab"
            aria-selected={step === 1}
            className="wizard-tab"
            onClick={() => setStep(1)}
            data-testid="wizard-tab-programs"
          >
            <span className="wizard-tab-num">01</span>
            <span>Программы</span>
          </button>
          <button
            type="button"
            role="tab"
            aria-selected={step === 2}
            className="wizard-tab"
            onClick={() => setStep(2)}
            data-testid="wizard-tab-accounts"
          >
            <span className="wizard-tab-num">02</span>
            <span>Аккаунты</span>
            <span className="wizard-tab-count">{harnesses.length}</span>
          </button>
        </div>

        <div className="wizard-body" ref={bodyRef}>
          {step === 1 && (
            <div className="wizard-stage">
              <div className="wizard-stage-bar">
                <span className="hud-muted">
                  Добавьте нужные CLI-программы. Можно создать несколько изолированных профилей.
                </span>
                <button
                  type="button"
                  className="m3-btn ghost sm"
                  disabled={harnessesLoading}
                  onClick={() => void loadHarnesses()}
                  data-testid="wizard-scan-btn"
                >
                  <IconSync size={13} />
                  {harnessesLoading ? "Поиск…" : "Найти на ПК"}
                </button>
              </div>

              <div className="wizard-list">
                {HARNESS_PRIMARY_PRESETS.map((p) => {
                  const live = presetForKind(p.kind, harnessPresets);
                  const count = harnesses.filter((h) => inferHarnessKind(h) === p.kind).length;
                  const statusLabel = live.installed
                    ? live.version
                      ? `Установлен · v${live.version}`
                      : "Установлен"
                    : "Не найден на ПК";

                  return (
                    <div
                      key={p.kind}
                      className={`wizard-row ${count > 0 ? "has-profiles" : ""} ${live.installed ? "" : "missing"}`}
                      data-testid={`onboarding-preset-${p.kind}`}
                    >
                      <div className="wizard-row-main">
                        <div className="wizard-row-info">
                          <div className="wizard-row-head">
                            <strong className="wizard-row-name">{p.default_name}</strong>
                            <span className={`badge ${live.installed ? "ok" : "err"}`}>
                              {statusLabel}
                            </span>
                            {count > 0 && (
                              <span className="wizard-count-note">
                                {count === 1 ? "1 профиль" : `${count} профилей`}
                              </span>
                            )}
                          </div>
                          <div className="wizard-row-desc">{p.desc}</div>
                          {!live.installed && (
                            <div className="wizard-install-hint">
                              Установка: <code>{p.install_hint}</code>
                            </div>
                          )}
                        </div>
                        <div className="wizard-row-actions">
                          <button
                            type="button"
                            className="m3-btn tonal sm"
                            onClick={() => handleAddPreset(p.kind)}
                            data-testid={`onboarding-add-${p.kind}`}
                          >
                            <IconPlus size={12} /> {count > 0 ? "Ещё профиль" : "Добавить"}
                          </button>
                        </div>
                      </div>
                    </div>
                  );
                })}
              </div>

              <div className="wizard-profiles-section">
                <div className="wizard-profiles-head">
                  <span className="set-section-title">
                    Добавленные профили ({harnesses.length})
                  </span>
                  <button
                    type="button"
                    className="wizard-link-btn"
                    onClick={() => void handleFinish(true)}
                    data-testid="onboarding-api-instead-btn"
                  >
                    Подключить по API-ключу →
                  </button>
                </div>

                {harnesses.length === 0 ? (
                  <div className="wizard-empty-note">
                    Профили ещё не добавлены — выберите программу выше или работайте без CLI.
                  </div>
                ) : (
                  <div className="wizard-profile-list">
                    {harnesses.map((h) => (
                      <div
                        key={h.id}
                        className={`wizard-profile-chip ${h.installed ? "" : "unavailable"}`}
                        data-testid={`onboarding-added-${h.id}`}
                      >
                        <span className="wizard-profile-chip-name" title={h.name}>
                          {h.name}
                        </span>
                        {!h.installed && <span className="badge err">Нет CLI</span>}
                        <button
                          type="button"
                          className="icon-btn remove-source"
                          title={`Удалить ${h.name}`}
                          aria-label={`Удалить ${h.name}`}
                          onClick={async () => {
                            if (await confirmRemoval(h.name, "cli")) {
                              await deleteHarness(h.id, true);
                            }
                          }}
                        >
                          <IconTrash size={12} />
                        </button>
                      </div>
                    ))}
                  </div>
                )}
              </div>
            </div>
          )}

          {step === 2 && (
            <div className="wizard-stage">
              {harnesses.length === 0 ? (
                <div className="wizard-empty-box" data-testid="wizard-empty-accounts">
                  <strong>Профили CLI не выбраны</strong>
                  <p className="hud-muted">
                    Вернитесь на шаг «01 Программы», чтобы добавить Antigravity, Codex, Claude Code
                    или OpenCode, либо перейдите к настройке API-ключа.
                  </p>
                  <div className="wizard-empty-actions">
                    <button
                      type="button"
                      className="m3-btn tonal sm"
                      onClick={() => setStep(1)}
                    >
                      ← К программам
                    </button>
                    <button
                      type="button"
                      className="m3-btn ghost sm"
                      onClick={() => void handleFinish(true)}
                    >
                      Настроить API →
                    </button>
                  </div>
                </div>
              ) : (
                <div className="wizard-list">
                  {harnesses.map((h) => {
                    const kind = inferHarnessKind(h);
                    const authUi = harnessAuthState[h.id];
                    const badge = h.installed
                      ? authStatusBadge(h.auth_status, worksWithoutLogin(h))
                      : { label: "✕ Не установлен", cls: "err" as const };
                    const isActive = activeHarnessId === h.id;

                    return (
                      <div
                        key={h.id}
                        className={`wizard-account-row ${isActive ? "chosen" : ""} ${h.installed ? "" : "unavailable"}`}
                        data-testid={`onboarding-account-card-${h.id}`}
                      >
                        <div className="wizard-acc-top">
                          <input
                            className="m3-input wizard-name-input"
                            value={nameDrafts[h.id] ?? h.name}
                            onChange={(e) =>
                              setNameDrafts((prev) => ({ ...prev, [h.id]: e.target.value }))
                            }
                            onBlur={() => void commitNameIfChanged(h)}
                            aria-label={`Название подключения ${h.id}`}
                            data-testid={`onboarding-name-${h.id}`}
                          />
                          <div className="wizard-acc-badges">
                            <span
                              className={`badge ${badge.cls}`}
                              data-testid={`onboarding-auth-badge-${h.id}`}
                            >
                              {badge.label}
                            </span>
                            {(h.installed || isActive) && (
                              <button
                                type="button"
                                className="choose-source"
                                aria-pressed={isActive}
                                disabled={!h.installed && !isActive}
                                onClick={() => void setActiveHarness(isActive ? null : h.id)}
                                title={isActive ? "Снять как основной" : "Сделать основным"}
                                data-testid={`onboarding-activate-${h.id}`}
                              >
                                {isActive ? (
                                  <>
                                    <IconCheck size={12} /> Основной
                                  </>
                                ) : (
                                  "Сделать основным"
                                )}
                              </button>
                            )}
                            <button
                              type="button"
                              className="icon-btn remove-source"
                              title={`Удалить ${h.name}`}
                              aria-label={`Удалить ${h.name}`}
                              onClick={async () => {
                                if (await confirmRemoval(h.name, "cli")) {
                                  await deleteHarness(h.id, true);
                                }
                              }}
                              data-testid={`onboarding-delete-${h.id}`}
                            >
                              <IconTrash size={13} />
                            </button>
                          </div>
                        </div>

                        {h.installed ? (
                          <div className="wizard-acc-controls">
                            <div className="wizard-acc-info">
                              <span
                                className="wizard-acc-primary"
                                title={h.auth_account ?? undefined}
                              >
                                {h.auth_status === "authenticated"
                                  ? (h.auth_account ?? "Аккаунт подключён")
                                  : "Аккаунт не подключён"}
                              </span>
                              <span className="wizard-acc-detail">
                                {h.auth_detail
                                  ? h.auth_detail
                                  : "Изолированный профиль ReTR"}
                              </span>
                            </div>

                            <div className="wizard-acc-actions">
                              {authUi?.running ? (
                                <button
                                  type="button"
                                  className="m3-btn danger sm"
                                  onClick={() => void cancelHarnessLogin(h.id)}
                                  data-testid={`onboarding-cancel-login-${h.id}`}
                                >
                                  Отменить вход
                                </button>
                              ) : (
                                <button
                                  type="button"
                                  className={`m3-btn ${h.auth_status === "authenticated" ? "ghost" : "tonal"} sm`}
                                  onClick={() => void loginHarness(h.id)}
                                  data-testid={`onboarding-login-${h.id}`}
                                >
                                  {h.auth_status === "authenticated"
                                    ? "Сменить аккаунт"
                                    : "Войти в аккаунт"}
                                </button>
                              )}
                              <button
                                type="button"
                                className="m3-btn ghost sm"
                                onClick={() => void checkHarnessAuth(h.id)}
                                title="Проверить авторизацию"
                                aria-label={`Проверить авторизацию ${h.name}`}
                                data-testid={`onboarding-check-auth-${h.id}`}
                              >
                                <IconSync size={12} />
                                Проверить
                              </button>
                            </div>
                          </div>
                        ) : (
                          <div className="wizard-install-hint">
                            Программа не найдена на ПК. Установка:{" "}
                            <code>{h.install_hint || presetForKind(kind).install_hint}</code>.
                            Профиль сохранится и станет доступен после установки.
                          </div>
                        )}

                        <HarnessAuthBox harnessId={h.id} authUi={authUi} />
                      </div>
                    );
                  })}
                </div>
              )}
            </div>
          )}
        </div>

        <footer className="wizard-footer">
          <button
            type="button"
            className="m3-btn ghost sm"
            onClick={() => void handleSkip()}
            data-testid="onboarding-skip-btn"
          >
            Работать без CLI
          </button>
          <div className="wizard-footer-nav">
            {step === 2 && (
              <button
                type="button"
                className="m3-btn ghost sm"
                onClick={() => setStep(1)}
                data-testid="onboarding-back-btn"
              >
                ← Программы
              </button>
            )}
            {step === 1 ? (
              <button
                type="button"
                className="m3-btn primary sm"
                onClick={() => setStep(2)}
                data-testid="onboarding-next-btn"
              >
                {harnesses.length > 0 ? "К аккаунтам →" : "Далее →"}
              </button>
            ) : (
              <button
                type="button"
                className="m3-btn primary sm"
                onClick={() => void handleFinish(false)}
                data-testid="onboarding-finish-btn"
              >
                Готово
              </button>
            )}
          </div>
        </footer>
      </section>
    </div>
  );
}
