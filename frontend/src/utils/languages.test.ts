import { readFileSync } from "node:fs";
import { join } from "node:path";
import { afterEach, describe, expect, it } from "vitest";
import { applyUiLanguage } from "../i18n";
import { formatWhen, shortLangCode } from "./format";
import { folderTitle, isValidFolder, LANGUAGES, sameLanguage, usualTarget } from "./languages";

afterEach(() => applyUiLanguage("ru"));

describe("languages", () => {
  it("matches the table the backend uses", () => {
    const rust = readFileSync(join(process.cwd(), "../crates/rpy-ai/src/languages.rs"), "utf8");
    const rows = [...rust.matchAll(/^\s+\("([^"]+)", "([^"]+)", "([^"]+)"\),/gm)];
    expect(LANGUAGES.map((l) => [l.code, l.en, l.ru])).toEqual(rows.map((m) => m.slice(1, 4)));
  });

  it("gives every language its own folder that Ren'Py accepts", () => {
    expect(new Set(LANGUAGES.map((l) => l.folder)).size).toBe(LANGUAGES.length);
    expect(LANGUAGES.filter((l) => !isValidFolder(l.folder))).toEqual([]);
    for (const bad of ["zh-CN", "2x", "", "рус", "../x", "None"]) {
      expect(isValidFolder(bad), bad).toBe(false);
    }
  });

  it("recognises folders named by a word or a code", () => {
    expect([folderTitle("russian"), folderTitle("RU"), folderTitle("pirate")]).toEqual([
      "Русский",
      "Русский",
      "pirate",
    ]);
    expect(sameLanguage("ru", "Russian")).toBe(true);
    expect(sameLanguage("pirate", "parrot")).toBe(false);
    expect(["estonian", "spanish", "german", "schinese", "pirate"].map(shortLangCode)).toEqual([
      "ET",
      "ES",
      "DE",
      "ZH",
      "PIR",
    ]);
  });

  it("suggests Russian only in the Russian interface", () => {
    expect([usualTarget(""), usualTarget("german")]).toEqual(["russian", "german"]);
    applyUiLanguage("en");
    expect(usualTarget("")).toBe("");
    expect(folderTitle("schinese")).toBe("Chinese (Simplified)");
  });
});

describe("chat time", () => {
  it("stays short enough to fit next to the buttons", () => {
    const now = new Date(2027, 0, 2, 15, 0);
    const at = (...args: [number, number, number, number, number]) =>
      formatWhen(new Date(...args).getTime() / 1000, now);
    expect(at(2027, 0, 2, 14, 20)).toBe("14:20");
    expect(at(2027, 0, 1, 21, 5)).toBe("вчера");
    expect(at(2026, 11, 27, 10, 0)).toBe("27 дек.");
    expect(at(2026, 2, 5, 10, 0)).toContain("2026");
    applyUiLanguage("en");
    expect(at(2026, 11, 27, 10, 0)).toBe("Dec 27");
  });
});
