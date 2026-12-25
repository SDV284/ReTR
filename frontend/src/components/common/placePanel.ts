export interface PanelPlace {
  left: number;
  width: number;
  maxHeight: number;
  top?: number;
  bottom?: number;
}

const EDGE = 12;
const GAP = 6;

/**
 * Место для панели рядом с `box`. Закреплён край, который ближе к `box`, поэтому панель растёт
 * от него, когда в неё догружаются модели или лимиты, и никогда не налезает на само поле.
 */
export function placePanel(
  box: { left: number; right: number; top: number; bottom: number },
  want: { width: number; maxHeight: number; align: "left" | "right"; prefer?: "top" | "bottom" },
): PanelPlace {
  const vw = window.innerWidth || 1200;
  const vh = window.innerHeight || 800;
  const width = Math.min(want.width, vw - 2 * EDGE);
  const start = want.align === "right" ? box.right - width : box.left;
  const left = Math.max(EDGE, Math.min(start, vw - width - EDGE));

  const above = box.top - GAP - EDGE;
  const below = vh - box.bottom - GAP - EDGE;
  const [first, second] = want.prefer === "bottom" ? [below, above] : [above, below];
  const useFirst = first >= want.maxHeight || first >= second;
  const upwards = (want.prefer !== "bottom") === useFirst;
  return upwards
    ? { left, width, maxHeight: Math.min(want.maxHeight, above), bottom: vh - box.top + GAP }
    : { left, width, maxHeight: Math.min(want.maxHeight, below), top: box.bottom + GAP };
}
