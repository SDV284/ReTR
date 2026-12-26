import type { EntryRow, LineProgress } from "../../api/types";
import { entryState } from "./entryActions";

/** Пока пустых больше, файл только начат: выделять их нет смысла, цветным стал бы весь список. */
const RARE_SHARE = 0.2;

export function gapsAreRare(p: LineProgress | undefined): boolean {
  if (!p || p.untranslated === 0) return false;
  return p.untranslated / (p.staged + p.untranslated + p.draft + p.approved) < RARE_SHARE;
}

export const isGap = (e: EntryRow | undefined) => e !== undefined && entryState(e) === "empty";

/** Следующая пустая реплика после выбранной. После последней снова первая. */
export function nextGap(entries: EntryRow[], selectedId: number | null): EntryRow | undefined {
  const at = entries.findIndex((e) => e.id === selectedId);
  return entries.slice(at + 1).find(isGap) ?? entries.find(isGap);
}

export interface GapMark {
  index: number;
  count: number;
  top: number;
  height: number;
}

const MARK = 3;
/** Ближе этого отметки сливаются в одну: по отдельности в них не попасть. */
const APART = 4;

/** Отметки пропусков на полосе высотой `rail`. Высота реплик разная, поэтому считаем по их месту. */
export function gapMarks(
  gaps: number[],
  place: (index: number) => { start: number; end: number } | undefined,
  total: number,
  rail: number,
): GapMark[] {
  const marks: GapMark[] = [];
  if (total <= 0 || rail <= 0) return marks;
  for (const index of gaps) {
    const at = place(index);
    if (!at) continue;
    const top = Math.min(Math.round((at.start / total) * rail), rail - MARK);
    const bottom = Math.max(top + MARK, Math.round((at.end / total) * rail));
    const last = marks[marks.length - 1];
    if (last && top - (last.top + last.height) < APART) {
      last.height = Math.max(last.height, bottom - last.top);
      last.count += 1;
    } else {
      marks.push({ index, count: 1, top, height: bottom - top });
    }
  }
  return marks;
}
