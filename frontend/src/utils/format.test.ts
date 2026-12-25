import { describe, expect, it } from "vitest";
import { localizeProbeError } from "./errors";
import { formatSyncDone } from "./format";

describe("sync pluralization", () => {
  it("uses correct Russian plural forms", () => {
    expect(formatSyncDone(1, 1, "ru")).toBe("Записано в игру: 1 файл, 1 строка");
    expect(formatSyncDone(2, 3, "ru")).toBe("Записано в игру: 2 файла, 3 строки");
    expect(formatSyncDone(5, 11, "ru")).toBe("Записано в игру: 5 файлов, 11 строк");
    expect(formatSyncDone(21, 22, "ru")).toBe("Записано в игру: 21 файл, 22 строки");
  });

  it("uses correct English plural forms", () => {
    expect(formatSyncDone(1, 1, "en")).toBe("Written to the game: 1 file, 1 string");
    expect(formatSyncDone(2, 5, "en")).toBe("Written to the game: 2 files, 5 strings");
  });
});

describe("probe error localization", () => {
  it("turns raw transport/URL errors into actionable localized messages", () => {
    expect(localizeProbeError("builder error: relative URL without a base", "ru")).toContain(
      "Некорректный адрес",
    );
    expect(
      localizeProbeError("error sending request for url (http://127.0.0.1:1/v1)", "en"),
    ).toContain("Could not connect");
    expect(localizeProbeError("request timed out", "ru")).toContain("не ответил вовремя");
    expect(localizeProbeError("HTTP 401 (empty response)", "en")).toContain("rejected the API key");
  });
});
