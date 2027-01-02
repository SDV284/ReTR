import { useEffect, useRef } from "react";
import { plural, t, useUiLanguage } from "./i18n";
import {
  onAgentEvent,
  onExitRequested,
  onHarnessAuthEvent,
  onJobFinished,
  onJobProgress,
} from "./api/events";
import { api } from "./api/ipc";
import { AgentView } from "./components/agent/AgentView";
import { BatchPage } from "./components/agent/BatchPage";
import { ProjectsSidebar } from "./components/agent/ProjectsSidebar";
import { BiblePage } from "./components/bible/BiblePage";
import { ConfirmDialog } from "./components/common/ConfirmDialog";
import { Toasts } from "./components/common/Toasts";
import { EditorView } from "./components/editor/EditorView";
import { HomePage } from "./components/home/HomePage";
import { TitleBar } from "./components/shell/TitleBar";
import { AgentTools, EditorTools } from "./components/tools/ToolPanel";
import { useHotkeys } from "./hooks/useHotkeys";
import { useScreenMotion } from "./motion/useScreenMotion";
import {
  countDirtyManualDrafts,
  isStartScreenVisible,
  makeProjectKey,
  useRetrStore,
} from "./store/retr";
import { settingsRef, useSettingsStore } from "./store/settings";
import { useUiStore } from "./store/ui";
import { checkForUpdatesOnStart } from "./updates";

export default function App() {
  useHotkeys();
  // Перерисовывает всё окно при смене языка.
  useUiLanguage();

  const uiMode = useRetrStore((s) => s.uiMode);
  const project = useRetrStore((s) => s.project);
  const bibleOpen = useRetrStore((s) => s.bibleDrawerOpen);
  const batchOpen = useRetrStore((s) => s.batchOpen);
  const toolsHidden = useRetrStore((s) => s.toolsHidden);
  const atStart = useRetrStore(isStartScreenVisible);
  const hasWorkspace = useRetrStore((s) => Boolean(s.project) || s.startScreenMode === "closed");
  const tools = useRetrStore((s) =>
    s.toolsHidden || s.bibleDrawerOpen
      ? `none-${s.toolsHidden}`
      : `${s.uiMode === "agent" ? s.agentTool : s.editorTool}`,
  );
  const shellRef = useRef<HTMLDivElement>(null);
  useScreenMotion(
    shellRef,
    atStart ? "home" : uiMode,
    bibleOpen ? "bible" : batchOpen && uiMode === "agent" ? "batch" : "main",
    tools,
  );
  const workspaceRef = useRef<HTMLDivElement>(null);
  const exitDialogOpenRef = useRef(false);

  useEffect(() => {
    const el = workspaceRef.current as (HTMLDivElement & { inert?: boolean }) | null;
    if (!el) return;
    el.inert = atStart;
    if (atStart) {
      el.setAttribute("inert", "");
      if (document.activeElement instanceof HTMLElement && el.contains(document.activeElement)) {
        document.activeElement.blur();
      }
    } else {
      el.removeAttribute("inert");
    }
  }, [atStart, hasWorkspace]);

  useEffect(() => {
    void useSettingsStore
      .getState()
      .load()
      .then(() => {
        const s = settingsRef();
        if (s?.check_updates_on_start) void checkForUpdatesOnStart();
      });
    void useRetrStore.getState().loadEndpoints();
    void useRetrStore.getState().loadHarnesses();
    void useRetrStore.getState().loadRecentProjects();
    void useRetrStore.getState().refreshProjectState();

    let alive = true;
    const unlistens: Array<() => void> = [];
    const register = (p: Promise<() => void>) => {
      void p.then((off) => {
        if (alive) unlistens.push(off);
        else off();
      });
    };
    register(onJobProgress((payload) => useRetrStore.getState().handleJobProgress(payload)));
    register(onJobFinished((payload) => useRetrStore.getState().handleJobFinished(payload)));
    register(onAgentEvent((payload) => useRetrStore.getState().handleAgentEvent(payload)));
    if (typeof onHarnessAuthEvent === "function") {
      register(
        onHarnessAuthEvent((payload) => useRetrStore.getState().handleHarnessAuthEvent(payload)),
      );
    }
    if (typeof onExitRequested === "function") {
      register(
        onExitRequested((payload) => {
          if (exitDialogOpenRef.current) return;
          exitDialogOpenRef.current = true;
          void (async () => {
            try {
              const bibleDirty = useRetrStore.getState().bibleDirty;
              if (bibleDirty && !(await useRetrStore.getState().leaveBible())) return;
              const storeState = useRetrStore.getState();
              const dirty = Math.max(
                payload?.dirty_files ?? 0,
                storeState.project?.overview.dirty_files_count ?? 0,
              );
              const active = payload?.active_jobs ?? 0;
              const unsaved = Math.max(
                (payload?.unsaved_drafts ?? 0) - (bibleDirty ? 1 : 0),
                countDirtyManualDrafts(storeState),
              );
              const pendingSaves = Math.max(
                payload?.pending_saves ?? 0,
                storeState.pendingDraftSavesCount,
              );
              const needsSyncOrSave = dirty > 0 || unsaved > 0 || pendingSaves > 0;
              if (!needsSyncOrSave && active === 0) {
                await api.appExit();
                return;
              }
              const details: Array<[string, string]> = [];
              if (dirty > 0)
                details.push([t("Не записано в игру"), plural(dirty, "файл|файла|файлов")]);
              if (unsaved > 0)
                details.push([t("Не сохранено"), plural(unsaved, "правка|правки|правок")]);
              if (pendingSaves > 0)
                details.push([t("Ещё сохраняется"), plural(pendingSaves, "правка|правки|правок")]);
              if (active > 0)
                details.push([t("Идёт работа"), plural(active, "задача|задачи|задач")]);
              const buttons = needsSyncOrSave
                ? [
                    {
                      id: "sync_exit",
                      label: t("Записать и выйти"),
                      variant: "primary" as const,
                    },
                    {
                      id: "exit",
                      label: t("Выйти без записи"),
                      variant: "danger" as const,
                    },
                    { id: "cancel", label: t("Отмена") },
                  ]
                : [
                    { id: "exit", label: t("Остановить и выйти"), variant: "danger" as const },
                    { id: "cancel", label: t("Отмена") },
                  ];
              const choice = await useUiStore.getState().confirm({
                title: t("Выйти из ReTR?"),
                message: needsSyncOrSave
                  ? t("Переводы появятся в игре только после записи.{rest}", {
                      rest: active > 0 ? t(" Текущая работа остановится.") : "",
                    })
                  : t("Текущая работа остановится, готовое сохранится."),
                details,
                buttons,
              });
              if (choice === "exit") {
                await api.appExit();
                return;
              }
              if (choice !== "sync_exit") {
                return;
              }

              let forceOverwrite = false;
              while (true) {
                const outcome = await useRetrStore.getState().exportTlDetailed(forceOverwrite);
                if (outcome.status === "ok") {
                  await api.appExit();
                  return;
                }
                if (outcome.status === "conflict") {
                  const next = await useUiStore.getState().confirm({
                    title: t("Файлы игры изменились не в ReTR"),
                    message: t("{message} Выход отменён, ваши правки сохранены в базе данных.", {
                      message: outcome.message,
                    }),
                    buttons: [
                      {
                        id: "force_sync_exit",
                        label: t("Перезаписать и выйти"),
                        variant: "primary" as const,
                      },
                      {
                        id: "exit_without_sync",
                        label: t("Выйти без записи"),
                        variant: "danger" as const,
                      },
                      { id: "stay", label: t("Остаться") },
                    ],
                  });
                  if (next === "force_sync_exit") {
                    forceOverwrite = true;
                    continue;
                  }
                  if (next === "exit_without_sync") {
                    await api.appExit();
                  }
                  return;
                }
                if (outcome.status === "skipped") {
                  const next = await useUiStore.getState().confirm({
                    title: t("Не все реплики записаны на диск"),
                    message: t(
                      "{message} Выход отменён, чтобы вы могли проверить и разрешить пропуск.",
                      { message: outcome.message },
                    ),
                    buttons: [
                      { id: "stay", label: t("Остаться и проверить"), variant: "primary" as const },
                      {
                        id: "exit_without_sync",
                        label: t("Выйти без записи"),
                        variant: "danger" as const,
                      },
                    ],
                  });
                  if (next === "exit_without_sync") {
                    await api.appExit();
                  }
                  return;
                }
                const next = await useUiStore.getState().confirm({
                  title: t("Не удалось записать в игру"),
                  message: t("{message} Выход отменён, ввод сохранён.", {
                    message: outcome.message,
                  }),
                  buttons: [
                    { id: "retry", label: t("Повторить"), variant: "primary" as const },
                    {
                      id: "exit_without_sync",
                      label: t("Выйти без записи"),
                      variant: "danger" as const,
                    },
                    { id: "stay", label: t("Остаться") },
                  ],
                });
                if (next === "retry") {
                  continue;
                }
                if (next === "exit_without_sync") {
                  await api.appExit();
                }
                return;
              }
            } finally {
              exitDialogOpenRef.current = false;
            }
          })();
        }),
      );
    }

    return () => {
      alive = false;
      for (const off of unlistens) off();
    };
  }, []);

  return (
    <div className="retr-shell" ref={shellRef}>
      <TitleBar />
      <div className="retr-body">
        {hasWorkspace && (
          <div
            ref={workspaceRef}
            className={`retr-workspace ${atStart ? "is-hidden" : ""}`}
            aria-hidden={atStart || undefined}
            data-testid="retr-workspace"
          >
            <ProjectsSidebar />
            {project && uiMode === "workbench" ? (
              <>
                {bibleOpen ? <BiblePage key={makeProjectKey(project)} /> : <EditorView />}
                {!toolsHidden && <EditorTools />}
              </>
            ) : (
              <>
                {bibleOpen && project ? (
                  <BiblePage key={makeProjectKey(project)} />
                ) : batchOpen && project ? (
                  <BatchPage />
                ) : (
                  <AgentView />
                )}
                {project && !toolsHidden && <AgentTools />}
              </>
            )}
          </div>
        )}
        {atStart && <HomePage />}
      </div>
      <ConfirmDialog />
      <Toasts />
    </div>
  );
}
