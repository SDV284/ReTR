import { beforeEach, describe, expect, it, vi } from "vitest";
import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import type { ApiEndpointInfo, Settings } from "../../api/types";
import { ApiConnections } from "./ApiConnections";
import { AgentSettings } from "./AgentSettings";
import { AboutSettings } from "./ProjectSettings";
import { useRetrStore } from "../../store/retr";
import { useSettingsStore } from "../../store/settings";
import { useUiStore } from "../../store/ui";

const mocks = vi.hoisted(() => ({
  retrEndpointUpsert: vi.fn(),
  retrEndpointKeyDelete: vi.fn(),
  settingsSet: vi.fn(),
  retrOpenInExplorer: vi.fn(),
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

describe("Settings fixes", () => {
  it("accepts non-1024-multiple positive context limits and rejects invalid ones without disabling form validation", async () => {
    render(<ApiConnections manage={true} local={false} />);
    fireEvent.click(screen.getByLabelText("Изменить Cloud API"));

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
    render(<ApiConnections manage={true} local={false} />);

    fireEvent.click(screen.getByTestId("endpoint-delete-key-cloud-1"));
    await waitFor(() => expect(mocks.retrEndpointKeyDelete).toHaveBeenCalledWith("cloud-1"));
    expect(confirmSpy).toHaveBeenCalled();
    expect(useRetrStore.getState().endpoints).toHaveLength(1);
    expect(useRetrStore.getState().endpoints[0].key_present).toBe(false);
    confirmSpy.mockRestore();
  });

  it("clamps agent_max_tool_turns into 0..1000 and ignores non-numeric input", async () => {
    render(<AgentSettings settings={baseSettings} />);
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

  it("renders log/config paths and sidecar status in AboutSettings", async () => {
    render(
      <AboutSettings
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
    expect(screen.getByTestId("about-sidecar-status")).toHaveTextContent(
      "Sidecar декомпилятора доступен",
    );
    expect(screen.getByTestId("about-log-dir")).toHaveTextContent("C:/Users/test/AppData/Local/ReTR/logs");
    expect(screen.getByTestId("about-config-dir")).toHaveTextContent("C:/Users/test/AppData/Roaming/ReTR");

    const openButtons = screen.getAllByRole("button", { name: "Открыть" });
    fireEvent.click(openButtons[0]);
    await waitFor(() =>
      expect(mocks.retrOpenInExplorer).toHaveBeenCalledWith(
        "C:/Users/test/AppData/Local/ReTR/logs",
      ),
    );
  });
});
