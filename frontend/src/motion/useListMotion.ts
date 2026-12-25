import type { Virtualizer } from "@tanstack/react-virtual";
import { type RefObject, useLayoutEffect, useRef } from "react";
import type { EntryRow } from "../api/types";
import { type EntryState, entryState } from "../components/editor/entryActions";
import { animate, motionOn } from "./motion";

interface Placed {
  top: number;
  size: number;
  state: EntryState;
}

interface Seen {
  scope: string;
  entries: EntryRow[];
  selected: number | null;
  rows: Map<number, Placed>;
}

/** Как реплика сменила состояние: от этого зависит, что проиграть. */
type Change = "approve" | "settle" | "write";

const CHANGE_MS = 700;

/**
 * Движение списка реплик. Строки переезжают на новые места, выбранная раскрывается,
 * её рамка едет следом, а решение видно на оси: штриховка смыкается в сплошной квадрат.
 * Прокрутку и подгрузку строк список переживает без анимаций.
 */
export function useListMotion(
  listRef: RefObject<HTMLDivElement>,
  virtualizer: Virtualizer<HTMLDivElement, Element>,
  entries: EntryRow[],
  selected: number | null,
  scope: string,
): void {
  const seen = useRef<Seen | null>(null);
  const moving = useRef(new Map<number, Animation>());
  const changes = useRef(new Map<number, { change: Change; at: number; delay: number }>());
  const busy = useRef(false);
  const lastStep = useRef(0);

  useLayoutEffect(() => {
    const list = listRef.current;
    const was = seen.current;
    const items = virtualizer.getVirtualItems();
    const element = (key: number) =>
      (virtualizer.elementsCache.get(key) as HTMLElement | undefined) ?? null;

    const remember = () => {
      const rows = new Map<number, Placed>();
      for (const it of items) {
        const entry = entries[it.index];
        if (entry) rows.set(entry.id, { top: it.start, size: it.size, state: entryState(entry) });
      }
      seen.current = { scope, entries, selected, rows };
    };
    if (!list || !motionOn()) {
      if (list) remember();
      return;
    }

    if (was && was.scope !== scope) {
      items
        .filter((it) => it.end > list.scrollTop)
        .slice(0, 14)
        .forEach((it, i) =>
          animate(
            element(entries[it.index].id),
            { opacity: [0, 1], translate: ["0 6px", "0 0"] },
            140,
            { delay: i * 12 },
          ),
        );
      changes.current.clear();
      remember();
      return;
    }

    const now = performance.now();
    if (was && was.entries !== entries) {
      let n = 0;
      for (const it of items) {
        const entry = entries[it.index];
        const before = was.rows.get(entry.id)?.state;
        const after = entryState(entry);
        if (!before || before === after) continue;
        const change: Change | null =
          after === "approved"
            ? "approve"
            : before === "staged"
              ? "settle"
              : after === "staged"
                ? "write"
                : null;
        if (change) changes.current.set(entry.id, { change, at: now, delay: n++ * 55 });
      }
    }
    // Строку могли перерисовать на полпути (выбранная стала обычной): продолжаем с того же места.
    for (const [id, c] of changes.current) {
      if (now - c.at > CHANGE_MS + c.delay) changes.current.delete(id);
      else mark(element(id)?.querySelector(".line[data-entry-id]"), c.change, c.delay - (now - c.at));
    }

    const moved = was && (was.selected !== selected || was.entries !== entries);
    if (moved && !busy.current) {
      busy.current = true;
      const scroll = list.scrollTop;
      const from = new Map<number, Placed>();
      for (const [id, row] of was.rows) {
        const el = moving.current.get(id)?.playState === "running" ? element(id) : null;
        const shift = el ? Number.parseFloat(getComputedStyle(el).translate.split(" ")[1] ?? "0") : 0;
        from.set(id, { ...row, top: row.top - scroll + (shift || 0) });
      }
      const changed = changes.current.size > 0;
      const T = changed ? 230 : now - lastStep.current < 160 ? 110 : 170;
      lastStep.current = now;
      // Размеры меряем сразу: следующий кадр рисуется уже с настоящими местами строк.
      for (const id of [was.selected, selected]) {
        const el = id === null ? null : element(id);
        const index = el ? Number(el.dataset.index) : -1;
        if (el && entries[index]?.id === id) virtualizer.resizeItem(index, el.offsetHeight);
      }
      const prevSelected = was.selected;
      // К микрозадаче React уже дорисовал повторный проход, а кадр ещё не показан.
      queueMicrotask(() => {
        busy.current = false;
        if (listRef.current === list) play(list, from, prevSelected, T);
      });
    }
    remember();

    function play(
      list: HTMLElement,
      from: Map<number, Placed>,
      prevSelected: number | null,
      T: number,
    ) {
      const scroll = list.scrollTop;
      const height = list.clientHeight;
      const current = seen.current;
      if (!current) return;
      for (const [id, row] of current.rows) {
        const old = from.get(id);
        const el = element(id);
        if (!old || !el) continue;
        const top = row.top - scroll;
        const dy = old.top - top;
        const visible =
          (top < height && top + row.size > 0) || (old.top < height && old.top + old.size > 0);
        if (!visible || Math.abs(dy) < 1 || Math.abs(dy) > 900) continue;
        moving.current.get(id)?.cancel();
        const a = animate(el, { translate: [`0 ${dy}px`, "0 0"] }, T);
        if (a) moving.current.set(id, a);
      }
      for (const [id, a] of moving.current) {
        if (a.playState !== "running" && a.playState !== "paused") moving.current.delete(id);
      }
      if (current.selected === null || current.selected === prevSelected) return;

      const old = from.get(current.selected);
      const line = element(current.selected)?.querySelector<HTMLElement>(".line.is-selected");
      if (!line || !old) return;
      const grow = Math.max(0, line.offsetHeight - (old.size - line.offsetTop));
      animate(line, { clipPath: [`inset(0 0 ${grow}px 0)`, "inset(0)"] }, T);
      line
        .querySelectorAll(".line-actions")
        .forEach((el) => animate(el, { opacity: [0, 1] }, 140, { delay: T * 0.45 }));

      const left = prevSelected === null ? undefined : from.get(prevSelected);
      const row = current.rows.get(current.selected);
      const inner = list.firstElementChild;
      if (!left || !row || !inner) return;
      const prevLine =
        prevSelected === null
          ? null
          : element(prevSelected)?.querySelector<HTMLElement>(".line[data-entry-id]");
      const inset = prevLine?.offsetTop ?? 0;
      slideFrame(inner, line, {
        from: { top: left.top + scroll + inset, height: left.size - inset },
        to: { top: row.top + line.offsetTop, height: line.offsetHeight },
        T: T + 30,
      });
    }
  });
}

function mark(line: Element | null | undefined, change: Change, delay: number): void {
  if (!(line instanceof HTMLElement) || line.dataset.change === change) return;
  line.dataset.change = change;
  line.style.setProperty("--change-delay", `${delay}ms`);
  window.setTimeout(() => {
    delete line.dataset.change;
    line.style.removeProperty("--change-delay");
  }, CHANGE_MS + Math.max(0, delay));
}

/** Угловые скобки одни на весь список: они едут, а не гаснут и загораются. */
function slideFrame(
  inner: Element,
  line: HTMLElement,
  move: {
    from: { top: number; height: number };
    to: { top: number; height: number };
    T: number;
  },
): void {
  inner.querySelectorAll(".frame-ghost").forEach((el) => el.remove());
  const ghost = document.createElement("div");
  ghost.className = "frame-ghost bracket";
  ghost.setAttribute("aria-hidden", "true");
  Object.assign(ghost.style, {
    left: `${line.offsetLeft}px`,
    width: `${line.offsetWidth}px`,
    top: `${move.to.top}px`,
    height: `${move.to.height}px`,
  });
  inner.append(ghost);
  line.style.setProperty("--c", "transparent");
  const a = animate(
    ghost,
    {
      top: [`${move.from.top}px`, `${move.to.top}px`],
      height: [`${move.from.height}px`, `${move.to.height}px`],
    },
    move.T,
  );
  const drop = () => {
    ghost.remove();
    line.style.removeProperty("--c");
  };
  if (a) a.onfinish = a.oncancel = drop;
  else drop();
}
