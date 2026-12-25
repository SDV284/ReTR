import { getCurrentWindow } from "@tauri-apps/api/window";
import { countDirtyManualDrafts, isStartScreenVisible, useRetrStore } from "../../store/retr";
import { useUpdateStore } from "../../updates";
import { Wordmark } from "../brand/Wordmark";
import {
  IconBook,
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
  const bibleDrawerOpen = useRetrStore((s) => s.bibleDrawerOpen);
  const project = useRetrStore((s) => s.project);
  const atStart = useRetrStore(isStartScreenVisible);
  const selectedEntryId = useRetrStore((s) => s.selectedEntryId);
  const entries = useRetrStore((s) => s.entries);
  const drafts = useRetrStore((s) => s.drafts);
  const pendingDraftSavesCount = useRetrStore((s) => s.pendingDraftSavesCount);

  const setUiMode = useRetrStore((s) => s.setUiMode);
  const openStartScreen = useRetrStore((s) => s.openStartScreen);
  const returnToWork = useRetrStore((s) => s.returnToWork);
  const enterWithoutProject = useRetrStore((s) => s.enterWithoutProject);
  const toggleSidebarCollapsed = useRetrStore((s) => s.toggleSidebarCollapsed);
  const setBibleDrawerOpen = useRetrStore((s) => s.setBibleDrawerOpen);
  const setSettingsOpen = useRetrStore((s) => s.setSettingsOpen);
  const toolsHidden = useRetrStore((s) => s.toolsHidden);
  const toggleTools = useRetrStore((s) => s.toggleTools);
  const exportTl = useRetrStore((s) => s.exportTl);

  const availableUpdate = useUpdateStore((s) => s.available);

  const dirtyCount = project?.overview.dirty_files_count ?? 0;
  const unsavedDraftsCount = countDirtyManualDrafts({ drafts, entries });
  const hasUnsyncedWork = dirtyCount > 0 || unsavedDraftsCount > 0 || pendingDraftSavesCount > 0;

  const handleOpenBible = () => {
    const speaker =
      uiMode === "workbench" && selectedEntryId !== null
        ? (entries.find((e) => e.id === selectedEntryId)?.speaker_tag ?? null)
        : null;
    setBibleDrawerOpen(!bibleDrawerOpen, speaker);
  };

  const screen = atStart ? "home" : uiMode;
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
              title={sidebarCollapsed ? "Раскрыть левую панель" : "Свернуть левую панель"}
              aria-label={sidebarCollapsed ? "Раскрыть левую панель" : "Свернуть левую панель"}
              data-testid="sidebar-collapse-btn"
            >
              <IconPanelLeft size={16} />
            </button>
            <span className="tb-wordmark" data-tauri-drag-region data-testid="titlebar-wordmark">
              <Wordmark />
            </span>
            {project && sidebarCollapsed && (
              <span
                className="tb-collapsed-proj"
                title={project.game_root}
                data-tauri-drag-region
              >
                {project.name}
              </span>
            )}
          </>
        )}
      </div>

      <nav className="tb-screens" aria-label="Экраны">
        <button
          type="button"
          className="tb-screen"
          aria-current={screen === "home" ? "page" : undefined}
          onClick={openStartScreen}
          data-testid="mode-tab-home"
        >
          Главная
        </button>
        <button
          type="button"
          className="tb-screen"
          aria-current={screen === "agent" ? "page" : undefined}
          onClick={() => openWork("agent")}
          data-testid="mode-tab-agent"
        >
          Агент
        </button>
        <button
          type="button"
          className="tb-screen"
          aria-current={screen === "workbench" ? "page" : undefined}
          disabled={!project}
          title={project ? undefined : "Сначала откройте игру"}
          onClick={() => openWork("workbench")}
          data-testid="mode-tab-workbench"
        >
          Редактор
        </button>
      </nav>

      <div className="tb-right" data-tauri-drag-region>
        {!atStart && project && (
          <>
            {uiMode === "workbench" && (
              <button
                type="button"
                className={`tb-tool-btn ${bibleDrawerOpen ? "active" : ""}`}
                onClick={handleOpenBible}
                title="Библия перевода (Ctrl+B)"
                aria-label="Библия перевода"
                data-testid="titlebar-bible-btn"
              >
                <IconBook size={16} />
                <span className="tb-tool-label is-minor">Библия</span>
              </button>
            )}

            <button
              type="button"
              className={`tb-tool-btn ${hasUnsyncedWork ? "has-dirty" : ""}`}
              onClick={() => void exportTl(false)}
              title="Записать перевод в папку игры (Ctrl+S)"
              aria-label={
                dirtyCount > 0 ? `Записать в игру, файлов: ${dirtyCount}` : "Записать в игру"
              }
              data-testid="titlebar-sync-btn"
            >
              <IconExport size={16} />
              <span className="tb-tool-label">Записать в игру</span>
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
            title={`Вышла версия ${availableUpdate.version}, посмотреть изменения`}
            aria-label={`Доступно обновление ${availableUpdate.version}`}
            data-testid="titlebar-update-badge"
          >
            <IconUpdate size={16} />
            <span className="tb-tool-label is-minor">{availableUpdate.version}</span>
          </button>
        )}

        {!atStart && project && uiMode === "agent" && (
          <button
            type="button"
            className="tb-tool-btn"
            onClick={toggleTools}
            aria-pressed={toolsHidden}
            title={toolsHidden ? "Показать инструменты" : "Скрыть инструменты"}
            aria-label={toolsHidden ? "Показать инструменты" : "Скрыть инструменты"}
            data-testid="tools-toggle-btn"
          >
            <IconPanelRight size={16} />
          </button>
        )}

        <div className="win-controls">
          <button
            type="button"
            className="win-btn"
            title="Свернуть"
            aria-label="Свернуть"
            onClick={() => safeWindowCall((w) => w.minimize())}
          >
            <IconMinimize size={12} />
          </button>
          <button
            type="button"
            className="win-btn"
            title="Развернуть"
            aria-label="Развернуть"
            onClick={() => safeWindowCall((w) => w.toggleMaximize())}
          >
            <IconMaximize size={12} />
          </button>
          <button
            type="button"
            className="win-btn close"
            title="Закрыть"
            aria-label="Закрыть"
            onClick={() => safeWindowCall((w) => w.close())}
          >
            <IconClose size={12} />
          </button>
        </div>
      </div>
    </header>
  );
}
