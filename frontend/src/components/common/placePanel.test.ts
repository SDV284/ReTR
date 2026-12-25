import { describe, expect, it } from "vitest";
import { resetText } from "./QuotaLimits";
import { placePanel } from "./placePanel";

describe("placePanel", () => {
  const vw = window.innerWidth;
  const vh = window.innerHeight;
  const box = { left: 100, right: 700, top: vh - 120, bottom: vh - 20 };

  it("grows upwards from the field and never covers it", () => {
    const place = placePanel(box, { width: 360, maxHeight: 400, align: "right" });
    expect(place).toEqual({ left: 340, width: 360, maxHeight: 400, bottom: 126 });
  });

  it("goes below only when there is more room and stays inside the window", () => {
    const top = { left: vw - 50, right: vw - 10, top: 30, bottom: 60 };
    const place = placePanel(top, { width: 300, maxHeight: 5000, align: "left" });
    expect(place.top).toBe(66);
    expect(place.bottom).toBeUndefined();
    expect(place.left + place.width).toBeLessThanOrEqual(vw - 12);
    expect(place.maxHeight).toBe(vh - 60 - 18);
  });
});

describe("resetText", () => {
  it("tells the time of a reset that is close", () => {
    const now = new Date(2026, 11, 25, 22, 58);
    const at = (...a: [number, number, number, number, number]) => new Date(...a).getTime() / 1000;
    expect(resetText(at(2026, 11, 25, 23, 40), now)).toBe("обновится в 23:40");
    expect(resetText(at(2026, 11, 26, 0, 40), now)).toBe("обновится завтра в 00:40");
    expect(resetText(at(2026, 11, 28, 10, 0), now)).toBe("обновится в понедельник");
  });
});
