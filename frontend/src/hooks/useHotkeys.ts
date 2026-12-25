import { useEffect } from "react";
import { isStartScreenVisible, useRetrStore } from "../store/retr";

/** Глобальные горячие клавиши ReTR (используют `e.code` для работы в любой раскладке, в т.ч. RU). */
export function useHotkeys(): void {
  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      const ctrl = e.ctrlKey || e.metaKey;
      if (!ctrl) return;
      const code = e.code;
      const state = useRetrStore.getState();
      const dialogs = document.querySelectorAll('[aria-modal="true"]');
      if (dialogs.length) return;

      // Ctrl+, — последний раздел настроек на «Главной», повторно — назад
      if (!e.shiftKey && code === "Comma") {
        e.preventDefault();
        state.setSettingsOpen(!state.settingsOpen);
        return;
      }

      // На «Главной» клавиши рабочих экранов не действуют, кроме возврата к работе.
      if (isStartScreenVisible(state)) {
        if (e.shiftKey && code === "KeyE" && state.project) {
          e.preventDefault();
          state.returnToWork();
        }
        return;
      }

      // Ctrl+Shift+E — переключить Agent ↔ Workbench (требует открытого проекта)
      if (e.shiftKey && code === "KeyE") {
        if (state.project) {
          e.preventDefault();
          state.toggleUiMode();
        }
        return;
      }

      // Ctrl+S — Sync dirty-файлов в game/tl/
      if (!e.shiftKey && code === "KeyS") {
        if (state.project) {
          e.preventDefault();
          void state.exportTl(false);
        }
        return;
      }

      // Ctrl+B — Библия справа
      if (!e.shiftKey && code === "KeyB") {
        if (state.project) {
          e.preventDefault();
          const agent = state.uiMode === "agent";
          const current = agent ? state.agentTool : state.editorTool;
          // Развёрнутая Библия сворачивается обратно в панель.
          if (state.bibleDrawerOpen) {
            void state.leaveBible().then((left) => {
              if (!left) return;
              if (agent) state.setAgentTool("bible");
              else state.setEditorTool("bible");
            });
            return;
          }
          const next = current === "bible" && !state.toolsHidden ? null : "bible";
          if (agent) state.setAgentTool(next);
          else state.setEditorTool(next);
        }
        return;
      }

      // Ctrl+L — чат справа в «Редакторе»
      if (!e.shiftKey && code === "KeyL") {
        if (state.project && state.uiMode === "workbench") {
          e.preventDefault();
          const shown =
            state.editorTool === "chat" && !state.toolsHidden && !state.bibleDrawerOpen;
          const toggle = () => state.setEditorTool(shown ? null : "chat");
          if (state.bibleDrawerOpen) void state.leaveBible().then((left) => left && toggle());
          else toggle();
        }
        return;
      }

      // Ctrl+K — правка выбранной реплики с ИИ
      if (!e.shiftKey && code === "KeyK") {
        if (state.project && state.uiMode === "workbench" && !state.bibleDrawerOpen && state.selectedEntryId !== null) {
          e.preventDefault();
          state.setInlineEditEntryId(
            state.inlineEditEntryId === state.selectedEntryId ? null : state.selectedEntryId,
          );
        }
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, []);
}
