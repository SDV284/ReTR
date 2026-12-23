import { describe, expect, it } from "vitest";
import type { HarnessModelInfo } from "../../api/types";
import { authStatusBadge, worksWithoutLogin } from "../../utils/harnessPresets";
import { modelLabel } from "./useModelLabel";

const agy: HarnessModelInfo[] = [
  {
    id: "gemini-4-neon",
    display_name: "Gemini Neon",
    reasoning_levels: [
      { value: "low", model_id_override: "gemini-4-neon-low" },
      { value: "high", model_id_override: "gemini-4-neon-high" },
    ],
  },
  { id: "gemini-pro-orchestrator", display_name: "Orchestrator (Carbon)" },
];

describe("modelLabel", () => {
  it("shows the name and level instead of the raw agy id", () => {
    const models = { "agy-1": agy };
    expect(modelLabel("gemini-4-neon-high", models, "agy-1")).toBe("Gemini Neon · Высокий");
    expect(modelLabel("gemini-pro-orchestrator", models, "agy-1")).toBe("Orchestrator (Carbon)");
    // Список второго профиля ещё не загружен — берём название из первого.
    expect(modelLabel("gemini-4-neon-low", models, "agy-2")).toBe("Gemini Neon · Низкий");
    expect(modelLabel("my-model", models, "agy-1")).toBe("my-model");
  });
});

describe("OpenCode without an account", () => {
  it("does not demand a login, other CLIs still do", () => {
    const opencode = { id: "oc", kind: "opencode", driver_kind: "acp" } as const;
    const claude = { id: "cc", kind: "claude_code", driver_kind: "claude_code" } as const;
    expect(authStatusBadge("unauthenticated", worksWithoutLogin(opencode)).label).toBe("Без входа");
    expect(authStatusBadge("unauthenticated", worksWithoutLogin(claude)).cls).toBe("warn");
    expect(authStatusBadge("authenticated", worksWithoutLogin(opencode)).cls).toBe("ok");
  });
});
