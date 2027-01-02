import { afterEach, describe, expect, it } from "vitest";
import { applyUiLanguage } from "../i18n";
import { localizeProbeError } from "./errors";

describe("probe error localization", () => {
  afterEach(() => applyUiLanguage("ru"));

  it("turns raw transport/URL errors into actionable localized messages", () => {
    expect(localizeProbeError("builder error: relative URL without a base")).toContain(
      "Некорректный адрес",
    );
    expect(localizeProbeError("request timed out")).toContain("не ответил вовремя");
    applyUiLanguage("en");
    expect(localizeProbeError("error sending request for url (http://127.0.0.1:1/v1)")).toContain(
      "Could not connect",
    );
    expect(localizeProbeError("HTTP 401 (empty response)")).toContain("rejected the API key");
  });
});
