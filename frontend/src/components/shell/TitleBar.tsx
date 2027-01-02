import { getCurrentWindow } from "@tauri-apps/api/window";
import { useRef } from "react";
import { t } from "../../i18n";
import { useSlidingMark } from "../../motion/motion";
import { countDirtyManualDrafts, isStartScreenVisible, useRetrStore } from "../../store/retr";
import { useUpdateStore } from "../../updates";
import { Wordmark } from "../brand/Wordmark";
import {
  IconClose,
  IconMaximize,
  IconMinimize,
  IconPanelLeft,
  IconPanelRight,
  IconExport,
  IconUpdate,
} from "../common/Icons";

function safeWindowCall(fn: (win: ReturnType<typeof getCurrentWindow>) => Promise<unknown>): void {
  try {
    const win = getCurrentWindow();
    void fn(win);
  } catch {
    // В jsdom / браузерном превью Tauri Window API недоступен.
  }
}

export function TitleBar() {
  const uiMode = useRetrStore((s) => s.uiMode);
  const sidebarCollapsed = useRetrStore((s) => s.sidebarCollapsed);
  const project = useRetrStore((s) => s.project);
  const atStart = useRetrStore(isStartScreenVisible);
  const entries = useRetrStore((s) => s.entries);
  const drafts = useRetrStore((s) => s.drafts);
  const pendingDraftSavesCount = useRetrStore((s) => s.pendingDraftSavesCount);

  const setUiMode = useRetrStore((s) => s.setUiMode);
  const openStartScreen = useRetrStore((s) => s.openStartScreen);
  const returnToWork = useRetrStore((s) => s.returnToWork);
  const enterWithoutProject = useRetrStore((s) => s.enterWithoutProject);
  const toggleSidebarCollapsed = useRetrStore((s) => s.toggleSidebarCollapsed);
  const setSettingsOpen = useRetrStore((s) => s.setSettingsOpen);
  const panelOpen = useRetrStore(
    (s) => !s.bibleDrawerOpen && (s.uiMode === "agent" ? s.agentTool : s.editorTool) !== null,
  );
  const toggleToolPanel = useRetrStore((s) => s.toggleToolPanel);
  const exportTl = useRetrStore((s) => s.exportTl);

  const availableUpdate = useUpdateStore((s) => s.available);

  const dirtyCount = project?.overview.dirty_files_count ?? 0;
  const unsavedDraftsCount = countDirtyManualDrafts({ drafts, entries });
  const hasUnsyncedWork = dirtyCount > 0 || unsavedDraftsCount > 0 || pendingDraftSavesCount > 0;

  const screen = atStart ? "home" : uiMode;
  const tabs = useRef<HTMLElement>(null);
  useSlidingMark(tabs, "[aria-current]", screen);
  const openWork = (mode: "agent" | "workbench") => {
    if (mode === "agent" && !project) {
      enterWithoutProject();
      return;
    }
    setUiMode(mode);
    returnToWork();
  };

  return (
    <header className="titlebar" data-tauri-drag-region>
      <div className="tb-left" data-tauri-drag-region>
        {!atStart && (
          <>
            <button
              type="button"
              className="tb-tool-btn"
              onClick={toggleSidebarCollapsed}
              aria-pressed={sidebarCollapsed}
              title={sidebarCollapsed ? t("Раскрыть левую панель") : t("Свернуть левую панель")}
              aria-label={
                sidebarCollapsed ? t("Раскрыть левую панель") : t("Свернуть левую панель")
              }
              data-testid="sidebar-collapse-btn"
            >
              <IconPanelLeft size={16} />
            </button>
            <span className="tb-wordmark" data-tauri-drag-region data-testid="titlebar-wordmark">
              <Wordmark />
            </span>
            {project && sidebarCollapsed && (
              <span className="tb-collapsed-proj" title={project.game_root} data-tauri-drag-region>
                {project.name}
              </span>
            )}
          </>
        )}
      </div>

      <nav ref={tabs} className="tb-screens" aria-label={t("Экраны")}>
        <button
          type="button"
          className="tb-screen"
          aria-current={screen === "home" ? "page" : undefined}
          onClick={openStartScreen}
          data-testid="mode-tab-home"
        >
          {t("Главная")}
        </button>
        <button
          type="button"
          className="tb-screen"
          aria-current={screen === "agent" ? "page" : undefined}
          onClick={() => openWork("agent")}
          data-testid="mode-tab-agent"
        >
          {t("Агент")}
        </button>
        <button
          type="button"
          className="tb-screen"
          aria-current={screen === "workbench" ? "page" : undefined}
          disabled={!project}
          title={project ? undefined : t("Сначала откройте игру")}
          onClick={() => openWork("workbench")}
          data-testid="mode-tab-workbench"
        >
          {t("Редактор")}
        </button>
      </nav>

      <div className="tb-right" data-tauri-drag-region>
        {!atStart && project && (
          <>
            <button
              type="button"
              className={`tb-tool-btn ${hasUnsyncedWork ? "has-dirty" : ""}`}
              onClick={() => void exportTl(false)}
              title={t("Записать перевод в папку игры (Ctrl+S)")}
              aria-label={
                dirtyCount > 0
                  ? t("Записать в игру, файлов: {dirtyCount}", { dirtyCount })
                  : t("Записать в игру")
              }
              data-testid="titlebar-sync-btn"
            >
              <IconExport size={16} />
              <span className="tb-tool-label">{t("Записать в игру")}</span>
              {dirtyCount > 0 && (
                <strong className="tb-sync-count" data-testid="titlebar-sync-count">
                  {dirtyCount}
                </strong>
              )}
            </button>
          </>
        )}

        {availableUpdate && (
          <button
            type="button"
            className="tb-tool-btn update"
            onClick={() => setSettingsOpen(true, "about")}
            title={t("Вышла версия {version}, посмотреть изменения", {
              version: availableUpdate.version,
            })}
            aria-label={t("Доступно обновление {version}", { version: availableUpdate.version })}
            data-testid="titlebar-update-badge"
          >
            <IconUpdate size={16} />
            <span className="tb-tool-label is-minor">{availableUpdate.version}</span>
          </button>
        )}

        {!atStart && project && (
          <button
            type="button"
            className="tb-tool-btn"
            onClick={toggleToolPanel}
            aria-pressed={!panelOpen}
            title={panelOpen ? t("Свернуть правую панель") : t("Раскрыть правую панель")}
            aria-label={panelOpen ? t("Свернуть правую панель") : t("Раскрыть правую панель")}
            data-testid="tool-panel-toggle"
          >
            <IconPanelRight size={16} />
          </button>
        )}

        <div className="win-controls">
          <button
            type="button"
            className="win-btn"
            title={t("Свернуть")}
            aria-label={t("Свернуть")}
            onClick={() => safeWindowCall((w) => w.minimize())}
          >
            <IconMinimize size={12} />
          </button>
          <button
            type="button"
            className="win-btn"
            title={t("Развернуть")}
            aria-label={t("Развернуть")}
            onClick={() => safeWindowCall((w) => w.toggleMaximize())}
          >
            <IconMaximize size={12} />
          </button>
          <button
            type="button"
            className="win-btn close"
            title={t("Закрыть")}
            aria-label={t("Закрыть")}
            onClick={() => safeWindowCall((w) => w.close())}
          >
            <IconClose size={12} />
          </button>
        </div>
      </div>
    </header>
  );
}
