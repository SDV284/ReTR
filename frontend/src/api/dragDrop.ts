/** Перетаскивание папки игры в окно. */

import { isTauri } from "@tauri-apps/api/core";
import { getCurrentWebview } from "@tauri-apps/api/webview";

export interface FolderDragHandlers {
  onEnter: () => void;
  onLeave: () => void;
  onDrop: (path: string) => void;
}

/** Подписывается на перетаскивание файлов. Возвращает функцию отписки. */
export function listenFolderDrag(handlers: FolderDragHandlers): () => void {
  if (!isTauri()) return () => {};
  let active = true;
  let off: (() => void) | null = null;
  void getCurrentWebview()
    .onDragDropEvent(({ payload }) => {
      if (!active) return;
      if (payload.type === "enter") handlers.onEnter();
      else if (payload.type === "leave") handlers.onLeave();
      else if (payload.type === "drop") {
        const [path] = payload.paths;
        if (path) handlers.onDrop(path);
        else handlers.onLeave();
      }
    })
    .then((unlisten) => {
      if (active) off = unlisten;
      else unlisten();
    });
  return () => {
    active = false;
    off?.();
  };
}
