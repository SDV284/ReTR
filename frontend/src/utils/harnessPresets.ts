import type {
  DriverKind,
  HarnessAuthStatus,
  HarnessDetectedInfo,
  HarnessKind,
  HarnessPresetInfo,
  HarnessProfile,
} from "../api/types";

export interface StaticHarnessPreset {
  kind: HarnessKind;
  driver_kind: DriverKind;
  default_name: string;
  default_binary: string;
  install_hint: string;
  login_mode: "oauth" | "interactive";
  desc: string;
  experimental?: boolean;
}

export const HARNESS_STATIC_PRESETS: ReadonlyArray<StaticHarnessPreset> = [
  {
    kind: "antigravity",
    driver_kind: "acp",
    default_name: "Antigravity (agy)",
    default_binary: "agy",
    install_hint: "Установите Antigravity CLI (`agy`) и добавьте в PATH",
    login_mode: "oauth",
    desc: "Gemini 4 / Claude через ACP и локальный MCP",
  },
  {
    kind: "codex",
    driver_kind: "codex",
    default_name: "OpenAI Codex",
    default_binary: "codex",
    install_hint: "npm i -g @openai/codex",
    login_mode: "oauth",
    desc: "Модели OpenAI по подписке ChatGPT / Codex CLI",
  },
  {
    kind: "claude_code",
    driver_kind: "claude_code",
    default_name: "Claude Code",
    default_binary: "claude",
    install_hint: "npm i -g @anthropic-ai/claude-code",
    login_mode: "oauth",
    desc: "Claude Sonnet / Opus по подписке Claude Pro/Max",
  },
  {
    kind: "opencode",
    driver_kind: "acp",
    default_name: "OpenCode (ACP)",
    default_binary: "opencode",
    install_hint: "Установите OpenCode CLI (`opencode`) и добавьте в PATH",
    login_mode: "interactive",
    desc: "OpenCode 2 · выбор провайдера и модели через ACP",
  },
  {
    kind: "pi",
    driver_kind: "pi_rpc",
    default_name: "pi (Coding Agent)",
    default_binary: "pi",
    install_hint: "npm i -g @earendil-works/pi-coding-agent",
    login_mode: "interactive",
    desc: "Лёгкий мульти-провайдерный CLI-агент",
    experimental: true,
  },
];

export const HARNESS_PRIMARY_PRESETS: ReadonlyArray<StaticHarnessPreset> =
  HARNESS_STATIC_PRESETS.filter((p) => !p.experimental);

export const HARNESS_EXPERIMENTAL_PRESETS: ReadonlyArray<StaticHarnessPreset> =
  HARNESS_STATIC_PRESETS.filter((p) => Boolean(p.experimental));

export function isExperimentalHarnessKind(kind: HarnessKind): boolean {
  return Boolean(HARNESS_STATIC_PRESETS.find((p) => p.kind === kind)?.experimental);
}

export function presetForKind(
  kind: HarnessKind,
  detectedPresets?: HarnessPresetInfo[],
): StaticHarnessPreset & { installed?: boolean; version?: string | null; binary_path?: string | null } {
  const base =
    HARNESS_STATIC_PRESETS.find((p) => p.kind === kind) ?? HARNESS_STATIC_PRESETS[0];
  const live = detectedPresets?.find((p) => p.kind === kind);
  return {
    ...base,
    installed: live?.installed,
    version: live?.version ?? null,
    binary_path: live?.binary_path ?? null,
  };
}

export function inferHarnessKind(h: Pick<HarnessDetectedInfo, "id" | "kind" | "driver_kind">): HarnessKind {
  if (h.kind) return h.kind;
  const low = h.id.toLowerCase();
  if (low.startsWith("antigravity") || low.startsWith("agy")) return "antigravity";
  if (low.startsWith("opencode")) return "opencode";
  if (low.startsWith("claude")) return "claude_code";
  if (low.startsWith("codex")) return "codex";
  if (low === "pi" || low.startsWith("pi-")) return "pi";
  switch (h.driver_kind) {
    case "claude_code":
      return "claude_code";
    case "codex":
      return "codex";
    case "pi_rpc":
      return "pi";
    default:
      return "opencode";
  }
}

export function makeNewHarnessProfile(
  kind: HarnessKind,
  existing: HarnessDetectedInfo[],
  customName?: string,
): HarnessProfile {
  const preset = presetForKind(kind);
  const sameKindCount = existing.filter((h) => inferHarnessKind(h) === kind).length;
  const baseId = sameKindCount === 0 && !existing.some((h) => h.id === kind)
    ? kind
    : `${kind}-${Date.now().toString(36).slice(-4)}${sameKindCount + 1}`;
  const defaultName =
    customName?.trim() ||
    (sameKindCount === 0 ? preset.default_name : `${preset.default_name} #${sameKindCount + 1}`);
  return {
    id: baseId,
    name: defaultName,
    kind,
    driver_kind: preset.driver_kind,
    binary_override: null,
    default_model: "",
    reasoning: "auto",
    extra_args: [],
    strict_isolation: true,
  };
}

/** OpenCode работает и без аккаунта: с бесплатными моделями Zen и локальными серверами. */
export function worksWithoutLogin(h: Pick<HarnessDetectedInfo, "id" | "kind" | "driver_kind">): boolean {
  return inferHarnessKind(h) === "opencode";
}

export function authStatusBadge(
  status?: HarnessAuthStatus,
  loginOptional = false,
): {
  label: string;
  cls: "ok" | "warn" | "err" | "";
} {
  if (loginOptional && status === "unauthenticated") {
    return { label: "Без входа", cls: "" };
  }
  switch (status) {
    case "authenticated":
      return { label: "✓ Авторизован", cls: "ok" };
    case "unauthenticated":
      return { label: "⚠ Требуется вход", cls: "warn" };
    case "not_installed":
      return { label: "✕ Не установлен", cls: "err" };
    default:
      return { label: "Статус не проверен", cls: "" };
  }
}
