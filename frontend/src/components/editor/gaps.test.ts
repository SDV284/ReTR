import { describe, expect, it } from "vitest";
import type { EntryRow } from "../../api/types";
import { gapMarks, gapsAreRare, nextGap } from "./gaps";

const row = (id: number, review_status: EntryRow["review_status"]) =>
  ({ id, review_status, pending_staged: [], missing_on_disk: false }) as unknown as EntryRow;

describe("gaps", () => {
  it("are marked only when most lines are done", () => {
    const p = { staged: 0, untranslated: 2, draft: 6315, approved: 0 };
    expect(gapsAreRare(p)).toBe(true);
    expect(gapsAreRare({ ...p, untranslated: 0 })).toBe(false);
    expect(gapsAreRare({ ...p, draft: 3 })).toBe(false);
    expect(gapsAreRare(undefined)).toBe(false);
  });

  it("are visited one after another and in a circle", () => {
    const rows = [row(1, "draft"), row(2, "untranslated"), row(3, "draft"), row(4, "untranslated")];
    expect(nextGap(rows, 1)?.id).toBe(2);
    expect(nextGap(rows, 2)?.id).toBe(4);
    expect(nextGap(rows, 4)?.id).toBe(2);
    expect(nextGap([row(1, "draft")], 1)).toBeUndefined();
  });

  it("stand where the lines are and merge when they are close", () => {
    const place = (i: number) => ({ start: i * 40, end: i * 40 + 40 });
    const marks = gapMarks([0, 500, 501, 999], place, 40_000, 600);
    expect(marks.map((m) => [m.index, m.count, m.top])).toEqual([
      [0, 1, 0],
      [500, 2, 300],
      [999, 1, 597],
    ]);
    expect(marks.every((m) => m.height >= 3 && m.top + m.height <= 600)).toBe(true);
  });
});
