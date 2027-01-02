import { type RefObject, useLayoutEffect, useRef } from "react";
import { skipIntro } from "./intro";
import { animate, motionOn } from "./motion";

export type Screen = "home" | "agent" | "workbench";

const ORDER: Record<Screen, number> = { home: 0, agent: 1, workbench: 2 };

interface Seen {
  screen: Screen;
  center: string;
  panel: number;
  rail: number;
  logo: DOMRect | null;
}

/**
 * Переходы между экранами: содержимое приходит с той стороны, где лежит экран,
 * боковые панели выезжают от краёв, а логотип перелетает одним предметом.
 */
export function useScreenMotion(
  shell: RefObject<HTMLElement>,
  screen: Screen,
  center: string,
  tools: string,
): void {
  const seen = useRef<Seen | null>(null);

  useLayoutEffect(() => {
    const root = shell.current;
    if (!root) return;
    const all = (selector: string) => Array.from(root.querySelectorAll<HTMLElement>(selector));
    const logo = root.querySelector<SVGElement>(
      screen === "home" ? ".home-logo svg" : ".tb-wordmark svg",
    );
    const panel = root.querySelector<HTMLElement>(".tool-panel");
    const rail = root.querySelector<HTMLElement>(".tool-rail");
    const main = root.querySelector<HTMLElement>(".retr-workspace > main");
    const was = seen.current;
    const now: Seen = {
      screen,
      center,
      panel: panel?.offsetWidth ?? 0,
      rail: rail?.offsetWidth ?? 0,
      logo: logo?.getBoundingClientRect() ?? null,
    };
    seen.current = now;
    if (screen !== "home") skipIntro();

    // Окно могли растянуть: логотип должен стартовать с настоящего места.
    const onResize = () => {
      now.logo = logo?.getBoundingClientRect() ?? null;
    };
    window.addEventListener("resize", onResize);
    const cleanup = () => window.removeEventListener("resize", onResize);
    if (!was || !motionOn()) return cleanup;

    const enter = (els: Iterable<Element | null>, from: string, ms: number, delay = 0) => {
      for (const el of els) animate(el, { opacity: [0, 1], transform: [from, "none"] }, ms, { delay });
    };

    if (was.screen !== screen) {
      const side = ORDER[screen] > ORDER[was.screen] ? 16 : -16;
      const home = screen === "home" || was.screen === "home";
      if (home && logo && was.logo) fly(logo, was.logo);
      if (screen === "home") {
        enter(all(".home-tagline, .home-nav, .home-section"), `translateX(${side}px)`, 200, 70);
        return cleanup;
      }
      enter(main?.children ?? [], `translateX(${side}px)`, 200, home ? 70 : 0);
      if (home) {
        enter(all(".projects"), "translateX(-22px)", 240);
        enter([panel, rail], "translateX(22px)", 240);
      } else {
        all('.project-open [role="group"] > *')
          .slice(0, 16)
          .forEach((el, i) => enter([el], "translateX(-8px)", 150, i * 16));
      }
      return cleanup;
    }

    if (was.center !== center) {
      enter(main?.children ?? [], center === "main" ? "translateY(8px)" : "translateX(18px)", 190);
    }
    const grown = now.panel + now.rail - was.panel - was.rail;
    if (grown > 0) {
      // Панель выезжает из-под столбика кнопок; с открытием игры появляется и он, тогда вместе.
      const edge = was.rail === 0 ? rail : (panel ?? rail);
      animate(edge, { marginRight: [`${-grown}px`, "0px"] }, 200);
    } else if (grown < 0) {
      animate(main, { marginRight: [`${-grown}px`, "0px"] }, 200);
    }
    return cleanup;
  }, [shell, screen, center, tools]);
}

/** Копия логотипа летит поверх окна, настоящий ждёт её на месте. */
function fly(logo: SVGElement, from: DOMRect): void {
  const to = logo.getBoundingClientRect();
  if (!from.width || !to.width) return;
  const ghost = logo.cloneNode(true) as SVGElement;
  ghost.setAttribute("aria-hidden", "true");
  ghost.classList.add("logo-ghost");
  Object.assign(ghost.style, {
    left: `${to.left}px`,
    top: `${to.top}px`,
    width: `${to.width}px`,
    height: `${to.height}px`,
  });
  document.body.append(ghost);
  const ms = 340;
  animate(logo, { opacity: [0, 0] }, ms);
  const flight = animate(
    ghost,
    {
      transform: [
        `translate(${from.left - to.left}px, ${from.top - to.top}px) scale(${from.width / to.width})`,
        "none",
      ],
    },
    ms,
  );
  const drop = () => ghost.remove();
  if (flight) flight.onfinish = flight.oncancel = drop;
  else drop();
}
