import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { motionOn } from "./motion";

const root = document.documentElement;

describe("motionOn", () => {
  let reduced = false;

  beforeEach(() => {
    reduced = false;
    vi.stubGlobal("matchMedia", () => ({ matches: reduced }));
    HTMLElement.prototype.animate = vi.fn();
  });

  afterEach(() => {
    vi.unstubAllGlobals();
    delete (HTMLElement.prototype as Partial<HTMLElement>).animate;
    delete root.dataset.motion;
  });

  it("waits for the settings, then follows them", () => {
    expect(motionOn()).toBe(false);
    root.dataset.motion = "on";
    expect(motionOn()).toBe(true);
    root.dataset.motion = "off";
    expect(motionOn()).toBe(false);
  });

  it("respects the reduced motion request of the system", () => {
    root.dataset.motion = "on";
    reduced = true;
    expect(motionOn()).toBe(false);
  });
});
