import { api } from "../../api/ipc";
import type { LogoVariant } from "../../api/types";
import type { ResolvedTheme } from "../../theme";
import { WORDMARK_LAST_R_LEG_PATH, WORDMARK_LAST_R_MAIN_PATH } from "./Wordmark";

export interface LogoColorway {
  id: LogoVariant;
  label: string;
  bg: string;
  border: string;
  letter: string;
  leg: string;
}

export const DEFAULT_LOGO_VARIANT: LogoVariant = "carbon";

export const LOGO_VARIANTS: readonly LogoColorway[] = [
  {
    id: "carbon",
    label: "Carbon",
    bg: "#151618",
    border: "#43464f",
    letter: "#f5f5f3",
    leg: "#ff6026",
  },
  {
    id: "index",
    label: "Index",
    bg: "#f5f5f1",
    border: "#a6aab5",
    letter: "#12131c",
    leg: "#233ef1",
  },
  {
    id: "obsidian",
    label: "Obsidian",
    bg: "#12151a",
    border: "#3c485c",
    letter: "#c8cdd6",
    leg: "#7f9cc0",
  },
] as const;

/** Геометрия последней R из Wordmark (105×112), вписанная в 64×64 с полями ~14%. */
export const RETR_ICON_GLYPH_TRANSFORM =
  "translate(10.4375 9) scale(0.4107142857) translate(-316 -2)";

export function isExplicitLogoVariant(variant?: string | null): variant is LogoVariant {
  const norm = variant?.trim().toLowerCase();
  return norm === "carbon" || norm === "index" || norm === "obsidian";
}

export function resolveLogoVariant(
  logoVariant: string | null | undefined,
  resolvedTheme: ResolvedTheme,
): LogoVariant {
  if (isExplicitLogoVariant(logoVariant)) {
    return logoVariant.trim().toLowerCase() as LogoVariant;
  }
  return resolvedTheme;
}

export function resolveLogoColorway(
  variant?: string | null,
  fallbackTheme: ResolvedTheme = DEFAULT_LOGO_VARIANT,
): LogoColorway {
  const id = resolveLogoVariant(variant, fallbackTheme);
  return LOGO_VARIANTS.find((v) => v.id === id) ?? LOGO_VARIANTS[0];
}

export function buildRetrLogoSvg(variant: LogoVariant, size?: number): string {
  const c = resolveLogoColorway(variant);
  const dims = size ? ` width="${size}" height="${size}"` : "";
  return [
    `<svg xmlns="http://www.w3.org/2000/svg"${dims} viewBox="0 0 64 64">`,
    `  <rect x="1.5" y="1.5" width="61" height="61" rx="5.5" fill="${c.bg}" stroke="${c.border}" stroke-width="3"/>`,
    `  <g transform="${RETR_ICON_GLYPH_TRANSFORM}">`,
    `    <path d="${WORDMARK_LAST_R_MAIN_PATH}" fill="${c.letter}"/>`,
    `    <path d="${WORDMARK_LAST_R_LEG_PATH}" fill="${c.leg}"/>`,
    `  </g>`,
    `</svg>`,
  ].join("\n");
}

/** Применяет значок приложения к favicon и нативному окну Tauri. */
export function applyAppIcon(
  logoVariant: string | null | undefined,
  resolvedTheme: ResolvedTheme,
): LogoVariant {
  const effective = resolveLogoVariant(logoVariant, resolvedTheme);
  if (typeof document !== "undefined") {
    document.documentElement.dataset.appIcon = effective;
    const svg = buildRetrLogoSvg(effective);
    const href = `data:image/svg+xml,${encodeURIComponent(svg)}`;
    let link = document.querySelector<HTMLLinkElement>('link[rel="icon"]');
    if (!link && document.head) {
      link = document.createElement("link");
      link.rel = "icon";
      link.type = "image/svg+xml";
      document.head.appendChild(link);
    }
    if (link) {
      link.type = "image/svg+xml";
      link.href = href;
    }
  }
  if (typeof api.appSetWindowIcon === "function") {
    void api.appSetWindowIcon(effective).catch(() => {
      // В браузерном превью / jsdom нативное окно Tauri отсутствует.
    });
  }
  return effective;
}

interface RetrLogoProps {
  variant?: string | null;
  fallbackTheme?: ResolvedTheme;
  size?: number;
  className?: string;
}

/** Значок приложения ReTR на базе последней R из Wordmark (Carbon / Index / Obsidian). */
export function RetrLogo({
  variant,
  fallbackTheme = DEFAULT_LOGO_VARIANT,
  size = 24,
  className,
}: RetrLogoProps) {
  const c = resolveLogoColorway(variant, fallbackTheme);
  return (
    <svg
      width={size}
      height={size}
      viewBox="0 0 64 64"
      className={className}
      aria-hidden="true"
      data-logo-variant={c.id}
    >
      <rect
        x="1.5"
        y="1.5"
        width="61"
        height="61"
        rx="5.5"
        fill={c.bg}
        stroke={c.border}
        strokeWidth="3"
      />
      <g transform={RETR_ICON_GLYPH_TRANSFORM}>
        <path d={WORDMARK_LAST_R_MAIN_PATH} fill={c.letter} />
        <path d={WORDMARK_LAST_R_LEG_PATH} fill={c.leg} />
      </g>
    </svg>
  );
}
