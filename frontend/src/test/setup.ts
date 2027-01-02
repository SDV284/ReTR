import "@testing-library/jest-dom/vitest";
import { cleanup } from "@testing-library/react";
import { afterEach } from "vitest";

import { applyUiLanguage } from "../i18n";

// Тесты читают русские надписи, а jsdom сообщает английскую систему.
applyUiLanguage("ru");

afterEach(() => {
  cleanup();
});
