/** Tauri updater: двухканальная проверка (`release` | `nightly`), значок в шапке и ход скачивания. */

import { isTauri } from "@tauri-apps/api/core";
import { relaunch } from "@tauri-apps/plugin-process";
import type { DownloadEvent } from "@tauri-apps/plugin-updater";
import { create } from "zustand";

import { t } from "./i18n";
import { onUpdateProgress } from "./api/events";
import { api } from "./api/ipc";
import type { AvailableUpdatePayload, UpdateChannel } from "./api/types";
import { settingsRef, useSettingsStore } from "./store/settings";
import { useUiStore } from "./store/ui";

export type UpdateDownloadPhase = "idle" | "downloading" | "installing" | "error";

export interface AvailableUpdateInfo {
  version: string;
  currentVersion: string;
  channel: UpdateChannel;
  body: string | null;
  date: string | null;
}

export interface UpdateHandle {
  version: string;
  currentVersion: string;
  channel?: UpdateChannel;
  body?: string;
  date?: string;
  downloadAndInstall: (onEvent?: (event: DownloadEvent) => void) => Promise<void>;
}

/** Определяет эффективный канал обновлений: явная настройка либо автовыбор по версии сборки. */
export function resolveUpdateChannel(
  configured: UpdateChannel | null | undefined,
  version?: string | null,
  fallback?: UpdateChannel | null,
): UpdateChannel {
  if (configured === "release" || configured === "nightly") return configured;
  if (fallback === "release" || fallback === "nightly") return fallback;
  if (version && version.includes("-")) return "nightly";
  return "release";
}

export function updateChannelLabel(channel: UpdateChannel): string {
  return channel === "nightly" ? "Nightly" : "Release";
}

interface UpdateStoreState {
  checking: boolean;
  available: AvailableUpdateInfo | null;
  phase: UpdateDownloadPhase;
  downloadedBytes: number;
  totalBytes: number | null;
  error: string | null;

  reset: () => void;
}

let pendingUpdateHandle: UpdateHandle | null = null;

export const useUpdateStore = create<UpdateStoreState>()((set) => ({
  checking: false,
  available: null,
  phase: "idle",
  downloadedBytes: 0,
  totalBytes: null,
  error: null,

  reset: () => {
    pendingUpdateHandle = null;
    set({
      checking: false,
      available: null,
      phase: "idle",
      downloadedBytes: 0,
      totalBytes: null,
      error: null,
    });
  },
}));

/** Вспомогательный setter для тестов (установка найденного обновления с mock-хендлом). */
export function setPendingUpdateForTest(handle: UpdateHandle | null): void {
  pendingUpdateHandle = handle;
  if (!handle) {
    useUpdateStore.getState().reset();
    return;
  }
  useUpdateStore.setState({
    checking: false,
    available: {
      version: handle.version,
      currentVersion: handle.currentVersion,
      channel: handle.channel ?? (handle.version.includes("-") ? "nightly" : "release"),
      body: handle.body ?? null,
      date: handle.date ?? null,
    },
    phase: "idle",
    downloadedBytes: 0,
    totalBytes: null,
    error: null,
  });
}

function toAvailableInfo(update: AvailableUpdatePayload): AvailableUpdateInfo {
  return {
    version: update.version,
    currentVersion: update.current_version,
    channel: update.channel,
    body: update.body ?? null,
    date: update.date ?? null,
  };
}

function createBackendUpdateHandle(update: AvailableUpdatePayload): UpdateHandle {
  return {
    version: update.version,
    currentVersion: update.current_version,
    channel: update.channel,
    body: update.body ?? undefined,
    date: update.date ?? undefined,
    downloadAndInstall: async (onEvent) => {
      let unlisten: (() => void) | null = null;
      if (onEvent && typeof onUpdateProgress === "function") {
        unlisten = await onUpdateProgress((payload) => {
          if (payload.event === "Started") {
            onEvent({
              event: "Started",
              data: { contentLength: payload.data.contentLength ?? undefined },
            });
          } else if (payload.event === "Progress") {
            onEvent({ event: "Progress", data: { chunkLength: payload.data.chunkLength } });
          } else {
            onEvent({ event: "Finished" });
          }
        }).catch(() => null);
      }
      try {
        await api.appInstallUpdate();
      } finally {
        unlisten?.();
      }
    },
  };
}

/**
 * Тихая проверка при старте (по настройке `check_updates_on_start`).
 * Только показывает значок обновления в шапке,
 * если пользователь не пропустил эту версию (`skipped_update_version`).
 */
export async function checkForUpdatesOnStart(): Promise<void> {
  if (!isTauri()) return;
  try {
    const channel = settingsRef()?.update_channel ?? null;
    const result = await api.appCheckUpdate(channel);
    const update = result.available;
    if (!update) return;
    const skipped = settingsRef()?.skipped_update_version?.trim();
    if (skipped && skipped === update.version) {
      return;
    }
    pendingUpdateHandle = createBackendUpdateHandle(update);
    useUpdateStore.setState({
      available: toAvailableInfo(update),
      phase: "idle",
      downloadedBytes: 0,
      totalBytes: null,
      error: null,
    });
  } catch (e) {
    // Фоновая проверка: ошибки (нет сети/релиза) только логируем.
    console.warn("update check failed:", e);
  }
}

/** Проверка по кнопке: найденная версия появляется в разделе «О приложении». */
export async function checkForUpdatesInteractive(channelOverride?: UpdateChannel): Promise<void> {
  const ui = useUiStore.getState();
  if (!isTauri()) {
    ui.pushToast(
      "info",
      t("Не удалось проверить обновления: {error}", { error: "not running in Tauri" }),
    );
    return;
  }
  useUpdateStore.setState({ checking: true, error: null });
  try {
    const channel = channelOverride ?? settingsRef()?.update_channel ?? null;
    const result = await api.appCheckUpdate(channel);
    const update = result.available;
    if (!update) {
      pendingUpdateHandle = null;
      useUpdateStore.setState({ checking: false, available: null });
      ui.pushToast(
        "info",
        t("Установлена последняя версия: {version} ({channel})", {
          version: result.current_version,
          channel: updateChannelLabel(result.channel),
        }),
      );
      return;
    }
    pendingUpdateHandle = createBackendUpdateHandle(update);
    useUpdateStore.setState({
      checking: false,
      available: toAvailableInfo(update),
      phase: "idle",
      downloadedBytes: 0,
      totalBytes: null,
      error: null,
    });
  } catch (e) {
    useUpdateStore.setState({ checking: false });
    ui.pushToast(
      "error",
      t("Не удалось проверить обновления: {error}", {
        error: e instanceof Error ? e.message : String(e),
      }),
    );
  }
}

/** Меняет канал обновлений (`release` | `nightly`) и сбрасывает кэшированное уведомление от прежнего канала. */
export async function setUpdateChannel(channel: UpdateChannel): Promise<void> {
  await useSettingsStore.getState().setPatch({ update_channel: channel });
  pendingUpdateHandle = null;
  useUpdateStore.getState().reset();
}

/** Пропускает текущую доступную версию (`skipped_update_version`) и скрывает её. */
export async function skipAvailableUpdate(): Promise<void> {
  const avail = useUpdateStore.getState().available;
  if (!avail) return;
  const ver = avail.version;
  await useSettingsStore.getState().setPatch({ skipped_update_version: ver });
  pendingUpdateHandle = null;
  useUpdateStore.setState({
    available: null,
    phase: "idle",
    downloadedBytes: 0,
    totalBytes: null,
    error: null,
  });
  useUiStore.getState().pushToast("info", t("Версия v{ver} пропущена", { ver }));
}

/** Скачивает и устанавливает доступное обновление с живым прогрессом (`Started` / `Progress` / `Finished`). */
export async function installAvailableUpdate(): Promise<void> {
  const handle = pendingUpdateHandle;
  if (!handle) {
    useUpdateStore.setState({
      phase: "error",
      error: t("Нет активного дескриптора обновления — повторите проверку."),
    });
    return;
  }
  useUpdateStore.setState({
    phase: "downloading",
    downloadedBytes: 0,
    totalBytes: null,
    error: null,
  });
  try {
    await handle.downloadAndInstall((event: DownloadEvent) => {
      if (event.event === "Started") {
        useUpdateStore.setState({
          phase: "downloading",
          downloadedBytes: 0,
          totalBytes: event.data.contentLength ?? null,
        });
      } else if (event.event === "Progress") {
        useUpdateStore.setState((s) => ({
          downloadedBytes: s.downloadedBytes + event.data.chunkLength,
        }));
      } else if (event.event === "Finished") {
        useUpdateStore.setState({ phase: "installing" });
      }
    });
    useUpdateStore.setState({ phase: "installing" });
    await relaunch();
  } catch (e) {
    const msg = e instanceof Error ? e.message : String(e);
    useUpdateStore.setState({ phase: "error", error: msg });
    useUiStore.getState().pushToast("error", t("Не удалось установить обновление: {msg}", { msg }));
  }
}
