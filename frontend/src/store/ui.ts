import { create } from "zustand";

export interface Toast {
  id: number;
  kind: "info" | "warning" | "error";
  text: string;
  action?: ToastAction;
}

export interface ToastAction {
  label: string;
  /** Действие недолго нужно, например отмена: сообщение исчезнет само. */
  brief?: boolean;
  run: () => void;
}

export interface ConfirmButton {
  id: string;
  label: string;
  variant?: "primary" | "danger" | "default";
}

export interface ConfirmOptions {
  title: string;
  message: string;
  /** Подробности списком: название и значение. */
  details?: ReadonlyArray<readonly [string, string]>;
  buttons: ConfirmButton[];
}

interface ConfirmState extends ConfirmOptions {
  resolve: (id: string | null) => void;
}

interface UiState {
  toasts: Toast[];
  confirmState: ConfirmState | null;

  pushToast: (kind: Toast["kind"], text: string, action?: ToastAction) => void;
  dismissToast: (id: number) => void;
  confirm: (opts: ConfirmOptions) => Promise<string | null>;
  resolveConfirm: (id: string | null) => void;
}

let toastSeq = 0;
/** Больше на экране не помещается: самые старые уступают место новым. */
const MAX_TOASTS = 4;

export const useUiStore = create<UiState>()((set, get) => ({
  toasts: [],
  confirmState: null,

  pushToast: (kind, text, action) => {
    const id = ++toastSeq;
    set((s) => ({
      toasts: [...s.toasts.filter((t) => t.text !== text), { id, kind, text, action }].slice(
        -MAX_TOASTS,
      ),
    }));
    // Сообщения о проблемах и с важным действием остаются, пока их не закроют.
    if (kind === "info" && (!action || action.brief)) {
      setTimeout(() => get().dismissToast(id), action ? 10000 : 6000);
    }
  },
  dismissToast: (id) => set((s) => ({ toasts: s.toasts.filter((t) => t.id !== id) })),

  confirm: (opts) =>
    new Promise<string | null>((resolve) => {
      set({ confirmState: { ...opts, resolve } });
    }),
  resolveConfirm: (id) => {
    const st = get().confirmState;
    if (st) {
      st.resolve(id);
      set({ confirmState: null });
    }
  },
}));
