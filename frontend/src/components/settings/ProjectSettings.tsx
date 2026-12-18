import { useState } from "react";
import type { AboutOk, Settings, UpdateChannel } from "../../api/types";
import { useSettingsStore } from "../../store/settings";
import { useRetrStore } from "../../store/retr";
import {
  checkForUpdatesInteractive,
  resolveUpdateChannel,
  setUpdateChannel,
  useUpdateStore,
} from "../../updates";
export function ProjectSettings({ settings }: { settings: Settings }) {
  const setPatch = useSettingsStore((s) => s.setPatch);

  const [tlLangDraft, setTlLangDraft] = useState(settings.default_tl_language);
  return (
    <section className="set-section">
      <div className="set-section-title">Проекты Ren’Py</div>
      <div className="set-row">
        <span>Язык по умолчанию в game/tl/</span>
        <input
          className="m3-input"
          style={{ width: 140 }}
          aria-label="Папка языка"
          value={tlLangDraft}
          onChange={(e) => setTlLangDraft(e.target.value)}
          onBlur={() => {
            const v = tlLangDraft.trim() || "russian";
            if (v !== settings.default_tl_language) {
              void setPatch({ default_tl_language: v });
            }
          }}
        />
      </div>
      <label className="set-row">
        <span>Автоподготовка проекта (.rpa / .rpyc → tl)</span>
        <input
          type="checkbox"
          checked={settings.auto_prepare_project}
          onChange={(e) => void setPatch({ auto_prepare_project: e.target.checked })}
        />
      </label>
      <label className="set-row">
        <span>Записывать принятые правки в game/tl/ автоматически</span>
        <input
          type="checkbox"
          checked={settings.auto_export_on_merge}
          onChange={(e) => void setPatch({ auto_export_on_merge: e.target.checked })}
        />
      </label>
    </section>
  );
}
export function AboutSettings({ settings, about }: { settings: Settings; about: AboutOk | null }) {
  const openOnboardingWizard = useRetrStore((s) => s.openOnboardingWizard);
  const openInExplorer = useRetrStore((s) => s.openInExplorer);
  const setPatch = useSettingsStore((s) => s.setPatch);
  const updateChecking = useUpdateStore((s) => s.checking);
  const availableUpdate = useUpdateStore((s) => s.available);
  const setUpdateModalOpen = useUpdateStore((s) => s.setModalOpen);
  const effectiveChannel = resolveUpdateChannel(
    settings.update_channel,
    about?.version,
    about?.default_update_channel,
  );
  const isPrereleaseBuild = Boolean(about?.version?.includes("-"));

  return (
    <section className="set-section">
      <div className="set-section-title" style={{ marginTop: 10 }}>
        Обновления
      </div>
      <label className="set-row">
        <span>Проверять обновления при запуске</span>
        <input
          type="checkbox"
          checked={settings.check_updates_on_start}
          onChange={(e) => void setPatch({ check_updates_on_start: e.target.checked })}
          data-testid="settings-check-updates-toggle"
        />
      </label>
      <label className="set-row">
        <span>Канал обновлений</span>
        <select
          className="m3-select"
          value={effectiveChannel}
          onChange={(e) => void setUpdateChannel(e.target.value as UpdateChannel)}
          data-testid="settings-update-channel-select"
        >
          <option value="release">Release (стабильный)</option>
          <option value="nightly">Nightly (сборки dev)</option>
        </select>
      </label>
      <div className="hud-muted" style={{ fontSize: 11, marginTop: -2, marginBottom: 6 }}>
        {effectiveChannel === "nightly"
          ? "Nightly — автоматические сборки из ветки dev с последними исправлениями (могут быть нестабильными)."
          : isPrereleaseBuild
            ? "Release — стабильные релизы из main. Переход со сборки Nightly/Beta произойдёт автоматически при выходе следующего стабильного релиза."
            : "Release — проверенные стабильные релизы из ветки main."}
      </div>
      {settings.skipped_update_version && (
        <div className="set-row" data-testid="settings-skipped-update-row">
          <span className="hud-muted">Пропущена версия: v{settings.skipped_update_version}</span>
          <button
            type="button"
            className="m3-btn ghost sm"
            onClick={() => void setPatch({ skipped_update_version: null })}
            data-testid="settings-reset-skipped-update-btn"
          >
            Сбросить
          </button>
        </div>
      )}
      <div className="bible-card">
        <div className="hud-row">
          <strong>
            {about?.name ?? "ReTR"}
            {about?.version ? ` v${about.version}` : ""}
          </strong>
          <span
            className={`badge ${about?.unrpyc_available ? "ok" : "warn"}`}
            data-testid="about-sidecar-status"
          >
            {about?.unrpyc_available
              ? "Sidecar декомпилятора доступен"
              : "Sidecar декомпилятора не найден"}
          </span>
        </div>
        <div className="hud-muted">Среда перевода визуальных новелл Ren’Py</div>
        <div className="about-paths" data-testid="about-paths">
          <div className="about-path-row">
            <span className="hud-muted">Папка логов</span>
            <code className="hud-mono" data-testid="about-log-dir">
              {about?.log_dir ?? "—"}
            </code>
            {about?.log_dir && (
              <button
                type="button"
                className="m3-btn ghost sm"
                onClick={() => void openInExplorer(about.log_dir)}
              >
                Открыть
              </button>
            )}
          </div>
          <div className="about-path-row">
            <span className="hud-muted">Папка настроек</span>
            <code className="hud-mono" data-testid="about-config-dir">
              {about?.config_dir ?? "—"}
            </code>
            {about?.config_dir && (
              <button
                type="button"
                className="m3-btn ghost sm"
                onClick={() => void openInExplorer(about.config_dir)}
              >
                Открыть
              </button>
            )}
          </div>
        </div>
        <div style={{ display: "flex", gap: 6, marginTop: 4, flexWrap: "wrap" }}>
          <button
            type="button"
            className="m3-btn tonal sm"
            disabled={updateChecking}
            onClick={() =>
              availableUpdate ? setUpdateModalOpen(true) : void checkForUpdatesInteractive()
            }
            data-testid="settings-check-updates-btn"
          >
            {updateChecking
              ? "Проверка…"
              : availableUpdate
                ? `↑ Установить v${availableUpdate.version}`
                : "Проверить обновления"}
          </button>

          <button
            type="button"
            className="m3-btn ghost sm"
            onClick={() =>
              openOnboardingWizard({
                settingsOpen: true,
                settingsTab: "about",
                connectionsFilter: "all",
              })
            }
            data-testid="about-open-cli-wizard"
          >
            Мастер подключения CLI
          </button>
        </div>
      </div>
    </section>
  );
}
