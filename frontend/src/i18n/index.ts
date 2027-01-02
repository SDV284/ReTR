/**
 * Язык интерфейса. Русский текст пишется прямо в коде и служит ключом, переводы лежат
 * в `en.json`. Полноту словаря проверяет `i18n.test.ts`.
 *
 * - `t("Текст {name}", { name })` — надпись на текущем языке;
 * - `msg("Текст")` — текст в константе модуля: переводится позже, через `t(...)` при показе;
 * - `plural(n, "файл|файла|файлов")` — число со словом, `pluralWord` — только слово.
 */

import { useSyncExternalStore } from "react";
import en from "./en.json";

export type UiLanguage = "ru" | "en";

/** Ещё не переведённый текст. Показать его без `t()` не даст проверка типов. */
export type Msg = { readonly __msg: unique symbol };

type Params = Record<string, string | number>;

const CATALOGS: Record<UiLanguage, Record<string, string> | null> = { ru: null, en };

/** Разрешение "system": ru-локали ОС → ru, иначе en. */
export function resolveUiLanguage(pref: string | null | undefined): UiLanguage {
  if (pref === "ru" || pref === "en") return pref;
  const nav = typeof navigator !== "undefined" ? navigator.language : "en";
  return nav.toLowerCase().startsWith("ru") ? "ru" : "en";
}

let current: UiLanguage = resolveUiLanguage("system");
const listeners = new Set<() => void>();

export function uiLanguage(): UiLanguage {
  return current;
}

/** Применить настройку `ui_language` ("system" | "ru" | "en"). */
export function applyUiLanguage(pref: string | null | undefined): void {
  const next = resolveUiLanguage(pref);
  if (typeof document !== "undefined") document.documentElement.lang = next;
  if (next === current) return;
  current = next;
  listeners.forEach((notify) => notify());
}

/** Подписка на смену языка: нужна корню и компонентам под `memo`. */
export function useUiLanguage(): UiLanguage {
  return useSyncExternalStore(
    (notify) => {
      listeners.add(notify);
      return () => listeners.delete(notify);
    },
    uiLanguage,
    uiLanguage,
  );
}

export function msg(text: string): Msg {
  return text as unknown as Msg;
}

function lookup(key: string): string {
  return CATALOGS[current]?.[key] ?? key;
}

export function t(text: string | Msg, params?: Params): string {
  const found = lookup(text as string);
  if (!params) return found;
  return found.replace(/\{(\w+)\}/g, (whole, name: string) =>
    name in params ? String(params[name]) : whole,
  );
}

const FORM_INDEX: Record<UiLanguage, Partial<Record<Intl.LDMLPluralRule, number>>> = {
  ru: { one: 0, few: 1, many: 2 },
  en: { one: 0, other: 1 },
};

/** Слово в нужной форме: формы через `|`, в русском их три, в английском две. */
export function pluralWord(n: number, forms: string): string {
  const found = CATALOGS[current]?.[forms];
  const lang: UiLanguage = current !== "ru" && found === undefined ? "ru" : current;
  const list = (found ?? forms).split("|");
  const rule = new Intl.PluralRules(lang).select(Math.abs(n));
  return list[FORM_INDEX[lang][rule] ?? list.length - 1] ?? list[list.length - 1]!;
}

export function plural(n: number, forms: string): string {
  return `${n} ${pluralWord(n, forms)}`;
}

/** Кавычки по правилам языка: «так» или “так”. */
export function quoted(text: string): string {
  return current === "ru" ? `«${text}»` : `“${text}”`;
}

/** Число с дробной частью: «1,2» или «1.2». */
export function decimal(n: number, digits = 1): string {
  return n.toLocaleString(current, { maximumFractionDigits: digits });
}
