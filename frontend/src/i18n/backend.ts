/**
 * Сообщения бэкенда. Rust пишет их по-русски: в ошибки, замечания проверки, подписи истории.
 * Часть уже лежит в базах проектов, поэтому переводим при показе, по шаблонам из
 * `backend.en.json`: `{}` в ключе — любое значение, в переводе — оно же по порядку или по номеру.
 * Что ключи совпадают с кодом Rust и ничего не забыто, проверяет `i18n.test.ts`.
 */

import { uiLanguage } from ".";
import catalog from "./backend.en.json";

const CYRILLIC = /[А-Яа-яЁё]/;
const MAX_DEPTH = 5;

interface Pattern {
  regex: RegExp;
  text: string;
}

const letters = (key: string) => key.replace(/[^А-Яа-яЁёA-Za-z]/g, "").length;

let patterns: Pattern[] | null = null;

function allPatterns(): Pattern[] {
  patterns ??= Object.entries(catalog as Record<string, string>)
    .filter(([key]) => key.includes("{}"))
    // Сначала самые точные: «{}: метка {}» не должна опередить более длинный шаблон.
    .sort(([a], [b]) => letters(b) - letters(a))
    .map(([key, text]) => {
      // «{}ч» подошло бы к любому слову на «ч», поэтому у коротких шаблонов значение — число.
      const value = letters(key) < 3 ? "([\\d.,]+)" : "([\\s\\S]*?)";
      const source = key
        .split("{}")
        .map((part) => part.replace(/[.*+?^${}()|[\]\\]/g, "\\$&"))
        .join(value);
      return { regex: new RegExp(`^${source}$`), text };
    });
  return patterns;
}

const exact = catalog as Record<string, string>;
const cache = new Map<string, string>();

function fill(text: string, values: string[]): string {
  let next = 0;
  return text.replace(/\{(\d*)\}/g, (_, index: string) => {
    const at = index ? Number(index) - 1 : next++;
    return values[at] ?? "";
  });
}

function translate(text: string, depth: number): string {
  if (depth > MAX_DEPTH || !CYRILLIC.test(text)) return text;
  const bare = text.trim();
  if (Object.prototype.hasOwnProperty.call(exact, bare))
    return text.replace(bare, () => exact[bare]);
  for (const { regex, text: pattern } of allPatterns()) {
    const found = bare.match(regex);
    if (found)
      return text.replace(bare, () =>
        fill(
          pattern,
          found.slice(1).map((v) => translate(v, depth + 1)),
        ),
      );
  }
  // Ошибка внутри ошибки («AI provider error: …») и перечисления через запятую.
  const colon = text.indexOf(": ");
  if (colon > 0) {
    const inner = translate(text.slice(colon + 2), depth + 1);
    if (inner !== text.slice(colon + 2)) {
      return `${translate(text.slice(0, colon), depth + 1)}: ${inner}`;
    }
  }
  for (const [separator, joint] of [
    ["\n", "\n"],
    ["; ", "; "],
    [", ", ", "],
    [" и ", " and "],
    [" ", " "],
  ]) {
    // По пробелам делим только короткие подписи вроде «2 перс.».
    if (separator === " " && text.length > 20) break;
    const parts = text.split(separator);
    if (parts.length < 2) continue;
    const done = parts.map((part) => translate(part, depth + 1));
    if (done.some((part, i) => part !== parts[i])) return done.join(joint);
  }
  return text;
}

/** Сообщение бэкенда на языке окна. Незнакомый текст остаётся как есть. */
export function tb(text: string): string {
  if (uiLanguage() === "ru" || !CYRILLIC.test(text)) return text;
  const known = cache.get(text);
  if (known !== undefined) return known;
  const done = translate(text, 0);
  if (cache.size > 2000) cache.clear();
  cache.set(text, done);
  return done;
}

/** Ответ агента: переводим только строки, которые добавил сам ReTR. */
export function tbNotices(markdown: string): string {
  if (uiLanguage() === "ru") return markdown;
  return markdown.replace(/^(> |⚡ |⚠ |\[Остановлено ).*$/gm, (line) => tb(line));
}
