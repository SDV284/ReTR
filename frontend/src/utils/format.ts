export type PluralLang = "ru" | "en";

export function pluralRu(n: number, one: string, few: string, many: string): string {
  const abs = Math.abs(n) % 100;
  const last = abs % 10;
  if (abs > 10 && abs < 20) return many;
  if (last > 1 && last < 5) return few;
  if (last === 1) return one;
  return many;
}

export function pluralEn(n: number, one: string, many: string): string {
  return Math.abs(n) === 1 ? one : many;
}

export function formatPlural(
  n: number,
  lang: PluralLang,
  one: string,
  few: string,
  many: string,
): string {
  const word = lang === "ru" ? pluralRu(n, one, few, many) : pluralEn(n, one, many);
  return `${n} ${word}`;
}

export function formatSyncDone(files: number, entries: number, lang: PluralLang): string {
  if (lang === "ru") {
    const f = formatPlural(files, "ru", "файл", "файла", "файлов");
    const e = formatPlural(entries, "ru", "строка", "строки", "строк");
    return `Sync завершён: ${f}, ${e}`;
  }
  const f = formatPlural(files, "en", "file", "files", "files");
  const e = formatPlural(entries, "en", "string", "strings", "strings");
  return `Sync complete: ${f}, ${e}`;
}
