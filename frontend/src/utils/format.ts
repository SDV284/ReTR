import { t, uiLanguage } from "../i18n";
import { languageOf } from "./languages";

/** «russian» → «RU» для подписей рядом с процентом перевода. */
export function shortLangCode(lang: string | null | undefined): string {
  const raw = (lang ?? "").trim();
  if (!raw) return "—";
  return (languageOf(raw)?.code.split("-")[0] ?? raw.slice(0, 3)).toUpperCase();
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

/** Коротко для списка чатов: «14:20», «вчера», «27 дек.». */
export function formatWhen(seconds: number, now = new Date()): string {
  const date = new Date(seconds * 1000);
  if (date.toDateString() === now.toDateString()) {
    return date.toLocaleTimeString(uiLanguage(), { hour: "numeric", minute: "2-digit" });
  }
  if (date >= new Date(now.getFullYear(), now.getMonth(), now.getDate() - 1)) return t("вчера");
  // Год нужен, только когда прошло больше полугода: зимой «27 дек.» понятно и без него.
  const old = now.getTime() - date.getTime() > 183 * 86_400_000;
  return date.toLocaleDateString(uiLanguage(), {
    day: "numeric",
    month: "short",
    year: old ? "numeric" : undefined,
  });
}
