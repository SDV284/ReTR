import { animate, motionOn } from "./motion";

let played = false;

/** Программа открылась не на «Главной»: заставка уже не к месту. */
export function skipIntro(): void {
  played = true;
}

/** Запуск программы: логотип чертится линиями и заливается, за ним встаёт остальное. */
export function playIntro(home: HTMLElement | null): void {
  if (played || !home) return;
  played = true;
  if (!motionOn()) return;
  const all = (selector: string) => Array.from(home.querySelectorAll<HTMLElement>(selector));

  const paths = Array.from(home.querySelectorAll<SVGPathElement>(".home-logo svg path"));
  const leg = paths.pop();
  paths.forEach((path, i) => {
    path.setAttribute("pathLength", "1");
    Object.assign(path.style, { stroke: "currentColor", strokeWidth: "0.9", strokeDasharray: "1" });
    animate(path, { strokeDashoffset: [1, 0] }, 560, {
      delay: 60 + i * 55,
      easing: "cubic-bezier(.5, 0, .3, 1)",
    });
    const fill = animate(path, { fillOpacity: [0, 1] }, 260, {
      delay: 470 + i * 50,
      easing: "ease-out",
    });
    if (fill) {
      fill.onfinish = () => {
        path.removeAttribute("style");
        path.removeAttribute("pathLength");
      };
    }
  });
  animate(leg, { opacity: [0, 1], transform: ["translate(-24px, -26px)", "none"] }, 260, {
    delay: 760,
  });
  animate(home.querySelector(".home-logo"), { opacity: [0, 1] }, 500, { pseudoElement: "::before" });
  all(".home-logo > i").forEach((el, i) =>
    animate(el, { transform: ["scale(0)", "none"] }, 260, { delay: i * 40 }),
  );
  animate(home.querySelector(".home-tagline"), { opacity: [0, 1] }, 300, { delay: 560 });
  all(".home-nav button").forEach((el, i) =>
    animate(el, { clipPath: ["inset(0 100% 0 0)", "inset(0)"] }, 300, { delay: 380 + i * 45 }),
  );
  all(".home-section > :not(.recents), .recents > *").forEach((el, i) =>
    animate(el, { opacity: [0, 1], transform: ["translateY(10px)", "none"] }, 240, {
      delay: 420 + i * 50,
    }),
  );
  all(".recent .pbar").forEach((el, i) =>
    animate(el, { clipPath: ["inset(0 100% 0 0)", "inset(0)"] }, 420, { delay: 700 + i * 60 }),
  );

  // Ждать заставку не нужно: любое действие сразу показывает готовый экран.
  const finish = () => {
    window.removeEventListener("pointerdown", finish, true);
    window.removeEventListener("keydown", finish, true);
    for (const a of home.getAnimations({ subtree: true })) {
      if (a.effect?.getComputedTiming().iterations !== Infinity) a.finish();
    }
  };
  window.addEventListener("pointerdown", finish, true);
  window.addEventListener("keydown", finish, true);
  window.setTimeout(() => {
    window.removeEventListener("pointerdown", finish, true);
    window.removeEventListener("keydown", finish, true);
  }, 1600);
}
