import { type FormEvent, useEffect, useRef, useState } from "react";
import { openUrl } from "@tauri-apps/plugin-opener";
import { t } from "../../i18n";
import { tb } from "../../i18n/backend";
import type { HarnessDetectedInfo } from "../../api/types";
import { useRetrStore } from "../../store/retr";
import { useUiStore } from "../../store/ui";

/** Вход в аккаунт программы: запуск, ссылка в браузер и поле для кода. */
export function CliLogin({
  harness: h,
  onClose,
}: {
  harness: Pick<HarnessDetectedInfo, "id" | "name">;
  onClose: () => void;
}) {
  const auth = useRetrStore((s) => s.harnessAuthState[h.id]);
  const loginHarness = useRetrStore((s) => s.loginHarness);
  const cancelHarnessLogin = useRetrStore((s) => s.cancelHarnessLogin);
  const submitInput = useRetrStore((s) => s.submitHarnessAuthInput);
  const [code, setCode] = useState("");
  const [submitting, setSubmitting] = useState(false);
  const running = Boolean(auth?.running);
  const waitsForBrowser = running && Boolean(auth?.url || auth?.needsInput);

  // Панель закрывается сама, когда начатый в ней вход удался.
  const loginDone = useRetrStore(
    (s) => s.harnesses.find((x) => x.id === h.id)?.auth_status === "authenticated",
  );
  const wasRunning = useRef(running);
  useEffect(() => {
    if (wasRunning.current && !running && loginDone && !auth?.error) onClose();
    wasRunning.current = running;
  }, [running, loginDone, auth?.error, onClose]);

  const openPage = async (url: string) => {
    try {
      await openUrl(url);
    } catch {
      window.open(url, "_blank", "noopener,noreferrer");
    }
  };
  const copyLink = async (url: string) => {
    try {
      await navigator.clipboard.writeText(url);
      useUiStore.getState().pushToast("info", t("Ссылка скопирована"));
    } catch {
      useUiStore.getState().pushToast("warning", t("Не удалось скопировать ссылку"));
    }
  };
  const submit = async (e: FormEvent) => {
    e.preventDefault();
    if (!code.trim() || submitting) return;
    setSubmitting(true);
    try {
      if (await submitInput(h.id, code.trim())) setCode("");
    } finally {
      setSubmitting(false);
    }
  };

  return (
    <section
      className="connection-panel bracket"
      aria-label={t("Вход в {name}", { name: h.name })}
      data-testid={`harness-auth-log-${h.id}`}
    >
      <h3>
        {waitsForBrowser
          ? t("Подтвердите вход в браузере")
          : running
            ? t("Вход в аккаунт")
            : t("Войдите в {name}", { name: h.name })}
      </h3>
      <p>
        {waitsForBrowser
          ? t("Если браузер показал код или ссылку, вставьте их ниже.")
          : t("ReTR хранит этот вход отдельно, ваша обычная программа не изменится.")}
      </p>
      {auth?.error && (
        <p className="is-warning" role="alert">
          {tb(auth.error)}
        </p>
      )}
      {running && auth?.url && (
        <div className="btn-row">
          <button
            type="button"
            className="btn"
            onClick={() => void openPage(auth.url!)}
            data-testid={`harness-auth-open-url-${h.id}`}
          >
            {t("Открыть страницу входа")}
          </button>
          <button type="button" className="btn is-quiet" onClick={() => void copyLink(auth.url!)}>
            {t("Скопировать ссылку")}
          </button>
        </div>
      )}
      {running && auth?.needsInput && (
        <form
          className="code-form"
          onSubmit={(e) => void submit(e)}
          data-testid={`harness-auth-code-form-${h.id}`}
        >
          <label className="field">
            {t("Код или ссылка из браузера")}
            <input
              value={code}
              onChange={(e) => setCode(e.target.value)}
              autoComplete="off"
              spellCheck={false}
              autoFocus
              data-testid={`harness-auth-code-input-${h.id}`}
            />
          </label>
          <button
            type="submit"
            className="btn is-primary"
            disabled={!code.trim() || submitting}
            data-testid={`harness-auth-code-submit-${h.id}`}
          >
            {t("Подтвердить")}
          </button>
        </form>
      )}
      {running ? (
        <div className="panel-foot">
          <span className="work-note" role="status">
            <i className="state-mark is-running" />
            {waitsForBrowser
              ? t("Жду вход")
              : auth?.message
                ? tb(auth.message)
                : t("Запускаю вход")}
          </span>
          <button
            type="button"
            className="btn is-quiet"
            onClick={() => void cancelHarnessLogin(h.id)}
            data-testid={`harness-login-cancel-${h.id}`}
          >
            {t("Отменить вход")}
          </button>
        </div>
      ) : (
        <div className="btn-row">
          <button
            type="button"
            className="btn is-primary"
            onClick={() => void loginHarness(h.id)}
            data-testid={`harness-login-btn-${h.id}`}
          >
            {auth?.error ? t("Войти снова") : t("Войти")}
          </button>
          <button type="button" className="btn is-quiet" onClick={onClose}>
            {t("Позже")}
          </button>
        </div>
      )}
    </section>
  );
}
