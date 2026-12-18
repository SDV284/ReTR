import { beforeEach, describe, expect, it, vi } from "vitest";
import type { Settings, UpdateProgressPayload } from "./api/types";
import { useSettingsStore } from "./store/settings";
import { useUiStore } from "./store/ui";
import {
  checkForUpdatesInteractive,
  checkForUpdatesOnStart,
  installAvailableUpdate,
  resolveUpdateChannel,
  setUpdateChannel,
  useUpdateStore,
} from "./updates";

const mocks = vi.hoisted(() => ({
  isTauri: vi.fn(() => true),
  relaunch: vi.fn(async () => {}),
  appCheckUpdate: vi.fn(),
  appInstallUpdate: vi.fn(),
  settingsSet: vi.fn(),
  progressHandler: null as ((payload: UpdateProgressPayload) => void) | null,
}));

vi.mock("@tauri-apps/api/core", () => ({
  isTauri: mocks.isTauri,
}));

vi.mock("@tauri-apps/plugin-process", () => ({
  relaunch: mocks.relaunch,
}));

vi.mock("./api/ipc", () => ({
  api: {
    appCheckUpdate: mocks.appCheckUpdate,
    appInstallUpdate: mocks.appInstallUpdate,
    settingsSet: mocks.settingsSet,
  },
}));

vi.mock("./api/events", () => ({
  onUpdateProgress: vi.fn(async (cb: (payload: UpdateProgressPayload) => void) => {
    mocks.progressHandler = cb;
    return () => {
      mocks.progressHandler = null;
    };
  }),
}));

const baseSettings = {
  schema_version: 4,
  mode_selection_method: "auto",
  default_source_language: "en",
  default_target_language: "ru",
  default_tl_language: "russian",
  default_provider: null,
  default_model: "",
  default_reasoning: "auto",
  openai_base_url: null,
  use_detected_target_lang: true,
  auto_prepare_project: true,
  auto_export_on_merge: false,
  context_lines: 15,
  request_delay_ms: 1000,
  batch_delay_ms: 100,
  allow_empty_strings: true,
  theme: "carbon",
  logo_variant: "auto",
  ui_language: "ru",
  check_updates_on_start: true,
  update_channel: null,
  skipped_update_version: null,
  crash_reports: false,
  recent_projects: [],
  window: { w: 1200, h: 800, maximized: false },
} as Settings;

beforeEach(() => {
  vi.clearAllMocks();
  mocks.isTauri.mockReturnValue(true);
  mocks.progressHandler = null;
  mocks.settingsSet.mockImplementation(async (patch: Partial<Settings>) => ({
    settings: { ...useSettingsStore.getState().settings, ...patch },
  }));
  useSettingsStore.setState({ settings: { ...baseSettings }, loading: false });
  useUiStore.setState({ toasts: [], confirmState: null });
  useUpdateStore.getState().reset();
});

describe("dual-channel updates", () => {
  it("resolves default update channel from build version unless explicitly configured", () => {
    expect(resolveUpdateChannel(null, "1.0.0")).toBe("release");
    expect(resolveUpdateChannel(null, "1.0.0-beta.2")).toBe("nightly");
    expect(resolveUpdateChannel(null, "1.0.0-nightly.20261218.1")).toBe("nightly");
    expect(resolveUpdateChannel("release", "1.0.0-nightly.20261218.1")).toBe("release");
    expect(resolveUpdateChannel("nightly", "1.0.0")).toBe("nightly");
    expect(resolveUpdateChannel(undefined, null, "nightly")).toBe("nightly");
  });

  it("checks nightly channel on start and respects skipped_update_version", async () => {
    useSettingsStore.setState({
      settings: { ...baseSettings, update_channel: "nightly" },
      loading: false,
    });
    mocks.appCheckUpdate.mockResolvedValue({
      channel: "nightly",
      current_version: "1.0.0-beta.2",
      available: {
        version: "1.0.0-nightly.20261218.1",
        current_version: "1.0.0-beta.2",
        channel: "nightly",
        date: "2026-12-18T00:00:00Z",
        body: "Nightly build notes",
      },
    });

    await checkForUpdatesOnStart();
    expect(mocks.appCheckUpdate).toHaveBeenCalledWith("nightly");
    expect(useUpdateStore.getState().available).toMatchObject({
      version: "1.0.0-nightly.20261218.1",
      channel: "nightly",
    });
    expect(useUpdateStore.getState().modalOpen).toBe(false);

    useUpdateStore.getState().reset();
    useSettingsStore.setState({
      settings: {
        ...baseSettings,
        update_channel: "nightly",
        skipped_update_version: "1.0.0-nightly.20261218.1",
      },
      loading: false,
    });
    await checkForUpdatesOnStart();
    expect(useUpdateStore.getState().available).toBeNull();
  });

  it("switches channel, resets cached update, and streams install progress", async () => {
    mocks.appCheckUpdate.mockResolvedValue({
      channel: "nightly",
      current_version: "1.0.0-beta.2",
      available: {
        version: "1.0.0-nightly.20261218.1",
        current_version: "1.0.0-beta.2",
        channel: "nightly",
        date: "2026-12-18T00:00:00Z",
        body: "Nightly changes",
      },
    });

    await checkForUpdatesInteractive("nightly");
    expect(useUpdateStore.getState().modalOpen).toBe(true);
    expect(useUpdateStore.getState().available?.channel).toBe("nightly");

    mocks.appInstallUpdate.mockImplementation(async () => {
      mocks.progressHandler?.({ event: "Started", data: { contentLength: 1000 } });
      mocks.progressHandler?.({ event: "Progress", data: { chunkLength: 400 } });
      mocks.progressHandler?.({ event: "Finished" });
    });

    await installAvailableUpdate();
    expect(mocks.appInstallUpdate).toHaveBeenCalledTimes(1);
    expect(mocks.relaunch).toHaveBeenCalledTimes(1);
    expect(useUpdateStore.getState().downloadedBytes).toBe(400);
    expect(useUpdateStore.getState().totalBytes).toBe(1000);
    expect(useUpdateStore.getState().phase).toBe("installing");

    await setUpdateChannel("release");
    expect(mocks.settingsSet).toHaveBeenCalledWith({ update_channel: "release" });
    expect(useUpdateStore.getState().available).toBeNull();
  });
});
