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

      // Ctrl+B — открыть/закрыть Библию: в «Агенте» справа, в «Редакторе» пока целиком
      if (!e.shiftKey && code === "KeyB") {
        if (state.project) {
          e.preventDefault();
          if (state.uiMode === "agent") {
            const shown = state.agentTool === "bible" && !state.toolsHidden;
            state.setAgentTool(shown ? null : "bible");
          } else if (state.bibleDrawerOpen) {
            state.setBibleDrawerOpen(false);
          } else {
            const speaker =
              state.selectedEntryId !== null
                ? (state.entries.find((en) => en.id === state.selectedEntryId)?.speaker_tag ?? null)
                : null;
            state.setBibleDrawerOpen(true, speaker);
          }
        }
        return;
      }

      // Ctrl+L — показать/скрыть правую панель чата агента в Workbench (как в Cursor)
      if (!e.shiftKey && code === "KeyL") {
        if (state.project && state.uiMode === "workbench") {
          e.preventDefault();
          if (state.inspectorOpen && state.rightPanelTab === "chat") {
            state.setInspectorOpen(false);
          } else {
            state.setRightPanelTab("chat");
          }
        }
        return;
      }

      // Ctrl+K — inline правка выделенной строки в Workbench
      if (!e.shiftKey && code === "KeyK") {
        if (state.project && state.uiMode === "workbench" && state.selectedEntryId !== null) {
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
