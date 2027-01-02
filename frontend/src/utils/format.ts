import { t, uiLanguage } from "../i18n";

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
  if (diff === 0) return t("сегодня");
  if (diff === 1) return t("вчера");
  return date.toLocaleDateString(uiLanguage(), {
    day: "numeric",
    month: "long",
    year: date.getFullYear() === now.getFullYear() ? undefined : "numeric",
  });
}
