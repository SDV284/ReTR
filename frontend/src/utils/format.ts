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
    return `Записано в игру: ${f}, ${e}`;
  }
  const f = formatPlural(files, "en", "file", "files", "files");
  const e = formatPlural(entries, "en", "string", "strings", "strings");
  return `Written to the game: ${f}, ${e}`;
}

/** «russian» → «RU» для подписей рядом с процентом перевода. */
export function shortLangCode(lang: string | null | undefined): string {
  const raw = (lang ?? "").trim().toLowerCase();
  if (!raw) return "—";
  if (raw.startsWith("ru")) return "RU";
  if (raw.startsWith("en")) return "EN";
  if (raw.startsWith("es")) return "ES";
  if (raw.startsWith("de")) return "DE";
  if (raw.startsWith("fr")) return "FR";
  if (raw.startsWith("ja") || raw.startsWith("jp")) return "JA";
  if (raw.startsWith("zh") || raw.startsWith("cn")) return "ZH";
  if (raw.startsWith("ko")) return "KO";
  if (raw.startsWith("uk")) return "UK";
  if (raw.startsWith("pt")) return "PT";
  if (raw.startsWith("pl")) return "PL";
  return raw.slice(0, 3).toUpperCase();
}

/** Время в секундах → «сегодня», «вчера» или дата. */
export function formatDay(seconds: number, now = new Date()): string {
  const date = new Date(seconds * 1000);
  const day = (d: Date) => new Date(d.getFullYear(), d.getMonth(), d.getDate()).getTime();
  const diff = Math.round((day(now) - day(date)) / 86_400_000);
  if (diff === 0) return "сегодня";
  if (diff === 1) return "вчера";
  return date.toLocaleDateString("ru", {
    day: "numeric",
    month: "long",
    year: date.getFullYear() === now.getFullYear() ? undefined : "numeric",
  });
}
