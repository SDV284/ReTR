import { beforeEach, describe, expect, it, vi } from "vitest";
import { act, fireEvent, render, screen, waitFor } from "@testing-library/react";
import type { ApiEndpointInfo, Settings } from "../../api/types";
import { AboutSection } from "./AboutSection";
import { AgentSection } from "./AgentSection";
import { CliLogin } from "./CliLogin";
import { Connections } from "./Connections";
import { useRetrStore } from "../../store/retr";
import { useSettingsStore } from "../../store/settings";
import { useUiStore } from "../../store/ui";

const mocks = vi.hoisted(() => ({
  retrEndpointUpsert: vi.fn(),
  retrEndpointKeyDelete: vi.fn(),
  settingsSet: vi.fn(),
  retrOpenInExplorer: vi.fn(),
  retrHarnessAuthSubmitInput: vi.fn(),
  retrHarnessSetActive: vi.fn(),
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
  auto_export_on_merge: false,
  context_lines: 15,
  request_delay_ms: 1000,
  batch_delay_ms: 100,
  allow_empty_strings: true,
  theme: "carbon",
  logo_variant: "auto",
  ui_language: "ru",
  agent_max_tool_turns: 200,
  auto_compact_enabled: true,
  auto_compact_threshold_pct: 80,
  check_updates_on_start: false,
  crash_reports: false,
  recent_projects: [],
  window: { w: 1200, h: 800, maximized: false },
} as Settings;

const sampleEndpoint: ApiEndpointInfo = {
  id: "cloud-1",
  name: "Cloud API",
  protocol: "open_ai_compat",
  base_url: "https://api.example.com/v1",
  default_model: "gpt-4o-mini",
  reasoning: "auto",
  max_concurrency: 2,
  request_delay_ms: 150,
  context_limit: 64000,
  key_present: true,
  masked_tail: "…1234",
};

beforeEach(() => {
  vi.clearAllMocks();
  mocks.retrEndpointUpsert.mockImplementation(async (ep) => ({
    endpoints: [{ ...ep, key_present: false, masked_tail: null }],
    active_endpoint_id: ep.id,
  }));
  mocks.retrEndpointKeyDelete.mockResolvedValue({
    endpoints: [{ ...sampleEndpoint, key_present: false, masked_tail: null }],
    active_endpoint_id: sampleEndpoint.id,
  });
  mocks.settingsSet.mockImplementation(async (patch) => ({
    settings: { ...baseSettings, ...patch },
  }));
  mocks.retrOpenInExplorer.mockResolvedValue(undefined);
  useSettingsStore.setState({ settings: baseSettings, loading: false });
  useUiStore.setState({ toasts: [], confirmState: null });
  useRetrStore.setState({
    endpoints: [sampleEndpoint],
    activeEndpointId: sampleEndpoint.id,
    activeHarnessId: null,
    endpointModels: {},
    endpointModelLimits: {},
    endpointModelsLoading: {},
    endpointModelsError: {},
  });
});

describe("Home sections", () => {
  it("accepts non-1024-multiple positive context limits and rejects invalid ones without disabling form validation", async () => {
    render(<Connections />);
    fireEvent.click(screen.getByTestId("endpoint-menu-cloud-1"));
    fireEvent.click(screen.getByTestId("endpoint-menu-cloud-1-edit"));

    const form = screen
      .getByTestId("endpoint-context-limit-input")
      .closest("form") as HTMLFormElement;
    expect(form.noValidate).toBe(false);

    const ctxInput = screen.getByTestId("endpoint-context-limit-input");
    fireEvent.change(ctxInput, { target: { value: "-5" } });
    fireEvent.submit(form);
    expect(await screen.findByTestId("endpoint-context-limit-error")).toBeInTheDocument();
    expect(mocks.retrEndpointUpsert).not.toHaveBeenCalled();

    fireEvent.change(ctxInput, { target: { value: "200000" } });
    fireEvent.submit(form);
    await waitFor(() =>
      expect(mocks.retrEndpointUpsert).toHaveBeenCalledWith(
        expect.objectContaining({ id: "cloud-1", context_limit: 200000 }),
        null,
      ),
    );
  });

  it("deletes saved API key after confirmation while keeping the endpoint", async () => {
    const confirmSpy = vi
      .spyOn(useUiStore.getState(), "confirm")
      .mockResolvedValue("delete");
    render(<Connections />);

    fireEvent.click(screen.getByTestId("endpoint-menu-cloud-1"));
    fireEvent.click(screen.getByTestId("endpoint-menu-cloud-1-delete-key"));
    await waitFor(() => expect(mocks.retrEndpointKeyDelete).toHaveBeenCalledWith("cloud-1"));
    expect(confirmSpy).toHaveBeenCalled();
    expect(useRetrStore.getState().endpoints).toHaveLength(1);
    expect(useRetrStore.getState().endpoints[0].key_present).toBe(false);
    confirmSpy.mockRestore();
  });

  it("clamps agent_max_tool_turns into 0..1000 and ignores non-numeric input", async () => {
    render(<AgentSection settings={baseSettings} />);
    const input = screen.getByTestId("agent-max-turns-input") as HTMLInputElement;

    fireEvent.change(input, { target: { value: "abc" } });
    fireEvent.blur(input);
    expect(input.value).toBe("200");
    expect(mocks.settingsSet).not.toHaveBeenCalled();

    fireEvent.change(input, { target: { value: "5000" } });
    fireEvent.blur(input);
    await waitFor(() =>
      expect(mocks.settingsSet).toHaveBeenCalledWith({ agent_max_tool_turns: 1000 }),
    );
    expect(input.value).toBe("1000");

    fireEvent.change(input, { target: { value: "-10" } });
    fireEvent.blur(input);
    await waitFor(() => expect(mocks.settingsSet).toHaveBeenCalledWith({ agent_max_tool_turns: 0 }));
    expect(input.value).toBe("0");
  });

  it("renders log/config paths and sidecar status in AboutSection", async () => {
    render(
      <AboutSection
        settings={baseSettings}
        about={{
          name: "ReTR",
          version: "1.0.0-beta.2",
          log_dir: "C:/Users/test/AppData/Local/ReTR/logs",
          config_dir: "C:/Users/test/AppData/Roaming/ReTR",
          unrpyc_available: true,
        }}
      />,
    );
    expect(screen.getByTestId("about-sidecar-status")).toHaveTextContent("работает");
    expect(screen.getByTestId("about-log-dir")).toHaveTextContent("C:/Users/test/AppData/Local/ReTR/logs");
    expect(screen.getByTestId("about-config-dir")).toHaveTextContent("C:/Users/test/AppData/Roaming/ReTR");

    fireEvent.click(screen.getByRole("button", { name: "Открыть папку: Журнал" }));
    await waitFor(() =>
      expect(mocks.retrOpenInExplorer).toHaveBeenCalledWith(
        "C:/Users/test/AppData/Local/ReTR/logs",
      ),
    );
  });
});

describe("Claude Code login", () => {
  const claude = {
    id: "claude",
    name: "Claude Code",
    kind: "claude_code",
    driver_kind: "claude_code",
    installed: true,
    auth_status: "unauthenticated",
    default_model: "",
    reasoning: "auto",
  };
  const emit = (state: string, extra: object = {}) =>
    act(() =>
      useRetrStore.getState().handleHarnessAuthEvent({
        harness_id: "claude",
        state,
        message: "Вход",
        url: null,
        needs_input: false,
        auth: null,
        ...extra,
      } as never),
    );

  it("shows the code field, sends the pasted code and closes after a successful login", async () => {
    mocks.retrHarnessAuthSubmitInput.mockResolvedValue(undefined);
    mocks.retrHarnessSetActive.mockResolvedValue({
      harnesses: [{ ...claude, auth_status: "authenticated" }],
      presets: [],
      active_harness_id: "claude",
    });
    useRetrStore.setState({
      harnessAuthState: {},
      harnesses: [claude],
      endpoints: [],
      activeEndpointId: null,
      fetchHarnessModels: vi.fn(),
      loadHarnessQuotas: vi.fn(),
    } as never);
    const onClose = vi.fn();
    render(<CliLogin harness={claude} onClose={onClose} />);

    emit("running");
    expect(screen.queryByTestId("harness-auth-code-input-claude")).toBeNull();
    emit("awaiting_input", { url: "https://claude.ai/oauth/authorize?x", needs_input: true });
    fireEvent.change(screen.getByTestId("harness-auth-code-input-claude"), {
      target: { value: " abc#xyz " },
    });
    fireEvent.click(screen.getByTestId("harness-auth-code-submit-claude"));
    await waitFor(() =>
      expect(mocks.retrHarnessAuthSubmitInput).toHaveBeenCalledWith("claude", "abc#xyz"),
    );
    await waitFor(() => expect(screen.queryByTestId("harness-auth-code-input-claude")).toBeNull());

    // Других подключений нет, поэтому после входа это выбирается само.
    emit("done", { auth: { status: "authenticated", account: "user" } });
    await waitFor(() => expect(onClose).toHaveBeenCalled());
    expect(mocks.retrHarnessSetActive).toHaveBeenCalledWith("claude");
  });

  it("explains a failed login and keeps an existing choice", async () => {
    useRetrStore.setState({ harnessAuthState: {}, harnesses: [claude] } as never);
    const onClose = vi.fn();
    render(<CliLogin harness={claude} onClose={onClose} />);
    emit("running");
    emit("error", { message: "Код не подошёл" });
    expect(screen.getByRole("alert")).toHaveTextContent("Код не подошёл");
    expect(onClose).not.toHaveBeenCalled();
    emit("done", { auth: { status: "authenticated", account: "user" } });
    expect(mocks.retrHarnessSetActive).not.toHaveBeenCalled();
  });
});
