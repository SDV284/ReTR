/** Движение интерфейса. Всё, что двигает скрипт, спрашивает здесь, можно ли двигаться. */

import { type RefObject, useLayoutEffect, useRef } from "react";

export const EASE = "cubic-bezier(.2, .8, .2, 1)";

/** Анимации выключают настройка «Анимации» и системное «меньше движения». */
export function motionOn(): boolean {
  return (
    document.documentElement.dataset.motion === "on" &&
    typeof document.body.animate === "function" &&
    !window.matchMedia("(prefers-reduced-motion: reduce)").matches
  );
}

/** Вызывать только после `motionOn()`. */
export function animate(
  el: Element | null | undefined,
  keyframes: PropertyIndexedKeyframes,
  duration: number,
  options: KeyframeAnimationOptions = {},
): Animation | undefined {
  return el?.animate(keyframes, { duration, easing: EASE, fill: "backwards", ...options });
}

/**
 * Черта выбранной вкладки переезжает со старого места на новое.
 * Черта рисуется псевдоэлементом выбранной кнопки, `deps` меняются вместе с выбором.
 */
export function useSlidingMark(
  root: RefObject<HTMLElement>,
  selected: string,
  value: unknown,
  { axis = "x", pseudo = "::after" }: { axis?: "x" | "y"; pseudo?: "::before" | "::after" } = {},
): void {
  const last = useRef<Element | null>(null);
  useLayoutEffect(() => {
    const now = root.current?.querySelector(selected) ?? null;
    const was = last.current;
    last.current = now;
    if (!now || !was || was === now || !was.isConnected || !motionOn()) return;
    const a = was.getBoundingClientRect();
    const b = now.getBoundingClientRect();
    if (!a.width || !b.width) return;
    const from =
      axis === "x"
        ? `translateX(${a.left - b.left}px) scaleX(${a.width / b.width})`
        : `translateY(${a.top - b.top}px)`;
    animate(now, { transform: [from, "none"], transformOrigin: ["0 0", "0 0"] }, 200, {
      pseudoElement: pseudo,
    });
  }, [root, selected, value, axis, pseudo]);
}

/** Соседи плавно занимают место, когда список меняется. Элементы узнаются по `data-flip`. */
export function useFlip(root: RefObject<HTMLElement>, duration = 180): void {
  const last = useRef(new Map<string, number>());
  useLayoutEffect(() => {
    const now = new Map<string, number>();
    const move = motionOn();
    root.current?.querySelectorAll<HTMLElement>("[data-flip]").forEach((el) => {
      const key = el.dataset.flip ?? "";
      const top = el.offsetTop;
      const was = last.current.get(key);
      now.set(key, top);
      if (move && was !== undefined && was !== top) {
        animate(el, { translate: [`0 ${was - top}px`, "0 0"] }, duration);
      }
    });
    last.current = now;
  });
}
