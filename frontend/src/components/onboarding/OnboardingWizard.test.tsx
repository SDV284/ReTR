import { beforeEach, describe, expect, it, vi } from "vitest";
import { act, fireEvent, render, screen, waitFor } from "@testing-library/react";
import type { HarnessDetectedInfo, Settings } from "../../api/types";
import { HarnessAuthBox } from "../common/HarnessAuthBox";
import { OnboardingWizard } from "./OnboardingWizard";
import { useRetrStore } from "../../store/retr";
import { useSettingsStore } from "../../store/settings";

const mocks = vi.hoisted(() => ({
  retrHarnessesDetect: vi.fn(),
  settingsSet: vi.fn(),
  retrHarnessAuthSubmitInput: vi.fn(),
}));

vi.mock("../../api/ipc", () => ({
  IpcError: class IpcError extends Error {
    readonly code: string;
    constructor(code: string, message: string) {
      super(message);
      this.name = "IpcError";
      this.code = code;
    }
  },
  api: mocks,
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
  check_updates_on_start: false,
  crash_reports: false,
  recent_projects: [],
  window: { w: 1200, h: 800, maximized: false },
} as Settings;

const readyHarness: HarnessDetectedInfo = {
  id: "opencode",
  name: "OpenCode",
  kind: "opencode",
  driver_kind: "acp",
  installed: true,
  binary_path: "opencode",
  version: "2.0.0",
  auth_status: "authenticated",
  auth_account: "user@example",
  auth_detail: null,
  install_hint: "",
  login_mode: "browser",
  profile_dir: "C:/profiles/opencode",
  default_model: "model-a",
  reasoning: "auto",
  extra_args: [],
  strict_isolation: true,
  binary_override: null,
  supports_model_listing: false,
};

beforeEach(() => {
  vi.clearAllMocks();
  mocks.retrHarnessesDetect.mockResolvedValue({
    harnesses: [readyHarness],
    presets: [],
    active_harness_id: null,
  });
  mocks.settingsSet.mockImplementation(async (patch) => ({
    settings: { ...baseSettings, ...patch },
  }));
  useSettingsStore.setState({ settings: baseSettings, loading: false });
});

describe("OnboardingWizard active source", () => {
  it("does not override an already active API Endpoint on finish", async () => {
    const setActiveHarness = vi.fn(async () => {});
    useRetrStore.setState({
      onboardingOpen: true,
      onboardingReturnTarget: null,
      harnesses: [readyHarness],
      harnessPresets: [],
      activeHarnessId: null,
      activeEndpointId: "mock-local",
      harnessesLoading: false,
      harnessAuthState: {},
      setActiveHarness,
    } as never);
    render(<OnboardingWizard />);
    fireEvent.click(screen.getByTestId("onboarding-next-btn"));
    fireEvent.click(screen.getByTestId("onboarding-finish-btn"));
    await waitFor(() => expect(mocks.settingsSet).toHaveBeenCalledWith({ onboarding_completed: true }));
    expect(setActiveHarness).not.toHaveBeenCalled();
  });

  it("selects the first authorized CLI when no source is active", async () => {
    const setActiveHarness = vi.fn(async () => {});
    useRetrStore.setState({
      onboardingOpen: true,
      onboardingReturnTarget: null,
      harnesses: [readyHarness],
      harnessPresets: [],
      activeHarnessId: null,
      activeEndpointId: null,
      harnessesLoading: false,
      harnessAuthState: {},
      setActiveHarness,
    } as never);
    render(<OnboardingWizard />);
    fireEvent.click(screen.getByTestId("onboarding-next-btn"));
    fireEvent.click(screen.getByTestId("onboarding-finish-btn"));
    await waitFor(() => expect(setActiveHarness).toHaveBeenCalledWith("opencode"));
    await waitFor(() => expect(mocks.settingsSet).toHaveBeenCalledWith({ onboarding_completed: true }));
  });
});

describe("Claude Code login", () => {
  it("shows the code field and sends the pasted code", async () => {
    mocks.retrHarnessAuthSubmitInput.mockResolvedValue(undefined);
    const url = "https://claude.ai/oauth/authorize?x";
    useRetrStore.setState({ harnessAuthState: {} } as never);
    const emit = (state: "running" | "awaiting_input", needsInput: boolean) =>
      useRetrStore.getState().handleHarnessAuthEvent({
        harness_id: "claude",
        state,
        message: "Вход",
        url: needsInput ? url : null,
        needs_input: needsInput,
        auth: null,
      });
    const Box = () => (
      <HarnessAuthBox
        harnessId="claude"
        authUi={useRetrStore((s) => s.harnessAuthState.claude)}
      />
    );
    render(<Box />);
    act(() => emit("running", false));
    expect(screen.queryByTestId("harness-auth-code-input-claude")).toBeNull();
    act(() => emit("awaiting_input", true));
    fireEvent.change(screen.getByTestId("harness-auth-code-input-claude"), {
      target: { value: " abc#xyz " },
    });
    fireEvent.click(screen.getByTestId("harness-auth-code-submit-claude"));
    await waitFor(() =>
      expect(mocks.retrHarnessAuthSubmitInput).toHaveBeenCalledWith("claude", "abc#xyz"),
    );
    await waitFor(() => expect(screen.queryByTestId("harness-auth-code-input-claude")).toBeNull());
  });
});
