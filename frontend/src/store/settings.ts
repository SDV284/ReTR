import { flushSync } from "react-dom";
import { create } from "zustand";
import { api, IpcError } from "../api/ipc";
import type { Settings } from "../api/types";
import { applyAppIcon } from "../components/brand/RetrLogo";
import { applyUiLanguage } from "../i18n";
import { motionOn } from "../motion/motion";
import { applyTheme, resolveTheme } from "../theme";
import { useUiStore } from "./ui";

interface SettingsState {
  settings: Settings | null;
  loading: boolean;
  load: () => Promise<void>;
  setPatch: (patch: Partial<Settings>) => Promise<boolean>;
}

function applyDensity(density: string | undefined): void {
  document.documentElement.dataset.density = density === "compact" ? "compact" : "comfortable";
}

/** Новая палитра проходит по окну наискосок. */
function wipe(change: () => unknown): void {
  if (!motionOn() || typeof document.startViewTransition !== "function") {
    change();
    return;
  }
  const transition = document.startViewTransition(() => void change());
  transition.ready
    .then(() =>
      document.documentElement.animate(
        { clipPath: ["polygon(0 0, 0 0, 0 0)", "polygon(0 0, 200% 0, 0 200%)"] },
        {
          duration: 460,
          easing: "cubic-bezier(.4, 0, .3, 1)",
          pseudoElement: "::view-transition-new(root)",
        },
      ),
    )
    // Окно свёрнуто или переход прервали: палитра всё равно уже сменилась.
    .catch(() => {});
}

export const useSettingsStore = create<SettingsState>()((set, get) => ({
  settings: null,
  loading: false,

  load: async () => {
    set({ loading: true });
    try {
      const res = await api.settingsGet();
      set({ settings: res.settings });
      applyUiLanguage(res.settings.ui_language);
      applyTheme(res.settings.theme, (resolved) => {
        applyAppIcon(get().settings?.logo_variant ?? res.settings.logo_variant, resolved);
      });
      applyDensity(res.settings.ui_density);
      document.documentElement.dataset.motion = res.settings.ui_animations === false ? "off" : "on";
    } catch (e) {
      document.documentElement.dataset.motion ??= "on";
      const msg = e instanceof IpcError ? e.message : String(e);
      useUiStore.getState().pushToast("error", msg);
    } finally {
      set({ loading: false });
    }
  },

  setPatch: async (patch) => {
    try {
      const res = await api.settingsSet(patch);
      const remember = () => set({ settings: res.settings });
      if (patch.theme !== undefined) {
        wipe(() => {
          // Новый вид снимается сразу после этого вызова: выбранная карточка должна быть уже новой.
          flushSync(remember);
          applyTheme(res.settings.theme, (resolved) => {
            applyAppIcon(get().settings?.logo_variant ?? res.settings.logo_variant, resolved);
          });
        });
      } else {
        remember();
      }
      if (patch.theme === undefined && patch.logo_variant !== undefined) {
        applyAppIcon(res.settings.logo_variant, resolveTheme(res.settings.theme));
      }
      if (patch.ui_density !== undefined) {
        applyDensity(res.settings.ui_density);
      }
      if (patch.ui_animations !== undefined) {
        document.documentElement.dataset.motion =
          res.settings.ui_animations === false ? "off" : "on";
      }
      if (patch.ui_language !== undefined) {
        applyUiLanguage(res.settings.ui_language);
      }
      return true;
    } catch (e) {
      const msg = e instanceof IpcError ? e.message : String(e);
      useUiStore.getState().pushToast("error", msg);
      return false;
    }
  },
}));

export function settingsRef(): Settings | null {
  return useSettingsStore.getState().settings;
}
