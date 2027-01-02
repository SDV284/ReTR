import { t, uiLanguage } from "../../i18n";
import type { AboutOk, Settings, UpdateChannel } from "../../api/types";
import { useRetrStore } from "../../store/retr";
import { useSettingsStore } from "../../store/settings";
import {
  checkForUpdatesInteractive,
  installAvailableUpdate,
  resolveUpdateChannel,
  setUpdateChannel,
  skipAvailableUpdate,
  updateChannelLabel,
  useUpdateStore,
} from "../../updates";
import { MarkdownMessage } from "../agent/MarkdownMessage";
import { Row, SwitchRow, WorkBar } from "../common/parts";

export function AboutSection({ settings, about }: { settings: Settings; about: AboutOk | null }) {
  const openInExplorer = useRetrStore((s) => s.openInExplorer);
  const setPatch = useSettingsStore((s) => s.setPatch);
  const checking = useUpdateStore((s) => s.checking);
  const available = useUpdateStore((s) => s.available);
  const channel = resolveUpdateChannel(
    settings.update_channel,
    about?.version,
    about?.default_update_channel,
  );
  const folders = [
    { title: t("Настройки"), path: about?.config_dir, testId: "about-config-dir" },
    { title: t("Журнал"), path: about?.log_dir, testId: "about-log-dir" },
  ];

  return (
    <>
      <h1>ReTR {about?.version}</h1>
      <p className="home-intro">{t("Среда перевода визуальных новелл на Ren’Py.")}</p>
      {available && <UpdateCard />}
      <Row
        title={t("Обновления")}
        hint={about?.version ? t("У вас {version}", { version: about.version }) : undefined}
      >
        <button
          type="button"
          className="btn"
          disabled={checking}
          onClick={() => void checkForUpdatesInteractive()}
          data-testid="settings-check-updates-btn"
        >
          {checking ? t("Проверяю") : t("Проверить")}
        </button>
      </Row>
      <SwitchRow
        title={t("Проверять при запуске")}
        checked={settings.check_updates_on_start}
        onChange={(v) => void setPatch({ check_updates_on_start: v })}
        testId="settings-check-updates-toggle"
      />
      <Row
        title={t("Канал")}
        hint={
          channel === "nightly"
            ? t("Nightly: свежие ночные сборки, возможны ошибки")
            : t("Release: проверенные выпуски")
        }
      >
        <select
          className="input"
          aria-label={t("Канал обновлений")}
          value={channel}
          onChange={(e) => void setUpdateChannel(e.target.value as UpdateChannel)}
          data-testid="settings-update-channel-select"
        >
          <option value="nightly">Nightly</option>
          <option value="release">Release</option>
        </select>
      </Row>
      {settings.skipped_update_version && (
        <div data-testid="settings-skipped-update-row">
          <Row title={t("Пропущенная версия")} hint={settings.skipped_update_version}>
            <button
              type="button"
              className="btn is-quiet"
              onClick={() => void setPatch({ skipped_update_version: null })}
              data-testid="settings-reset-skipped-update-btn"
            >
              {t("Снова предлагать")}
            </button>
          </Row>
        </div>
      )}

      <h2>{t("Файлы программы")}</h2>
      <Row title={t("Распаковка файлов игры")}>
        <span
          className={about && !about.unrpyc_available ? "is-warning" : ""}
          data-testid="about-sidecar-status"
        >
          {!about ? "" : about.unrpyc_available ? t("работает") : t("компонент не найден")}
        </span>
      </Row>
      {folders.map(({ title, path, testId }) => (
        <Row key={testId} title={title} hint={<span data-testid={testId}>{path ?? "—"}</span>}>
          {path && (
            <button
              type="button"
              className="btn is-quiet"
              aria-label={t("Открыть папку: {title}", { title })}
              onClick={() => void openInExplorer(path)}
            >
              {t("Открыть папку")}
            </button>
          )}
        </Row>
      ))}
    </>
  );
}

const megabytes = (bytes: number) =>
  (bytes / (1024 * 1024)).toLocaleString(uiLanguage(), { maximumFractionDigits: 1 });

/** Найденное обновление: что нового, установка и её ход. */
function UpdateCard() {
  const available = useUpdateStore((s) => s.available);
  const phase = useUpdateStore((s) => s.phase);
  const done = useUpdateStore((s) => s.downloadedBytes);
  const total = useUpdateStore((s) => s.totalBytes);
  const error = useUpdateStore((s) => s.error);
  const agentWorks = useRetrStore(
    (s) =>
      Object.keys(s.streamingBySession).length > 0 ||
      s.batchJobs.some((j) => j.status === "running"),
  );
  if (!available) return null;

  const { version, channel, date, body } = available;
  const busy = phase === "downloading" || phase === "installing";
  const percent =
    phase === "installing"
      ? 100
      : total && total > 0
        ? Math.min(100, Math.round((done / total) * 100))
        : null;
  const released = date ? new Date(date) : null;

  return (
    <section className="home-card bracket" aria-label={t("Обновление")} data-testid="update-card">
      <h2>
        {phase === "error"
          ? t("Обновление не установилось")
          : phase === "downloading"
            ? t("Скачиваю {version}", { version })
            : phase === "installing"
              ? t("Устанавливаю, ReTR перезапустится")
              : t("Вышла {version}", { version })}
      </h2>
      <small data-testid="update-channel-badge">
        {updateChannelLabel(channel)}
        {released && !Number.isNaN(released.getTime())
          ? `, ${released.toLocaleDateString(uiLanguage(), { day: "numeric", month: "long" })}`
          : ""}
      </small>
      {phase === "error" && error && (
        <p className="is-warning" data-testid="update-error">
          {error}
        </p>
      )}
      {!busy && body?.trim() && (
        <div className="update-notes" data-testid="update-changelog">
          <MarkdownMessage content={body.trim()} compact />
        </div>
      )}
      {busy ? (
        <div data-testid="update-progress">
          <WorkBar percent={percent} label={t("Установка обновления")} />
          {phase === "downloading" && (
            <small>
              {megabytes(done)}
              {total ? t(" из {megabytes}", { megabytes: megabytes(total) }) : ""} {t("МБ")}
            </small>
          )}
        </div>
      ) : (
        <>
          {agentWorks && (
            <p className="is-warning" data-testid="update-running-jobs-warn">
              {t("Сейчас идёт работа. Перезапуск её остановит.")}
            </p>
          )}
          <div className="btn-row">
            <button
              type="button"
              className="btn is-primary"
              onClick={() => void installAvailableUpdate()}
              data-testid="update-install-btn"
            >
              {phase === "error" ? t("Повторить") : t("Установить и перезапустить")}
            </button>
            <button
              type="button"
              className="btn is-quiet"
              onClick={() => void skipAvailableUpdate()}
              data-testid="update-skip-btn"
            >
              {t("Пропустить версию")}
            </button>
          </div>
        </>
      )}
    </section>
  );
}
