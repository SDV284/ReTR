/** Языки перевода и имена их папок в `game/tl/`. Таблица та же, что в `rpy-ai/src/languages.rs`. */

import { uiLanguage } from "../i18n";

export interface Language {
  code: string;
  en: string;
  ru: string;
  /** Имя папки, как принято в играх на Ren'Py. */
  folder: string;
}

const TABLE: ReadonlyArray<[code: string, en: string, ru: string]> = [
  ["af", "Afrikaans", "Африкаанс"],
  ["sq", "Albanian", "Албанский"],
  ["am", "Amharic", "Амхарский"],
  ["ar", "Arabic", "Арабский"],
  ["hy", "Armenian", "Армянский"],
  ["az", "Azerbaijani", "Азербайджанский"],
  ["eu", "Basque", "Баскский"],
  ["be", "Belarusian", "Белорусский"],
  ["bn", "Bengali", "Бенгальский"],
  ["bs", "Bosnian", "Боснийский"],
  ["bg", "Bulgarian", "Болгарский"],
  ["ca", "Catalan", "Каталанский"],
  ["ceb", "Cebuano", "Себуанский"],
  ["zh-CN", "Chinese (Simplified)", "Китайский (упрощённый)"],
  ["zh-TW", "Chinese (Traditional)", "Китайский (традиционный)"],
  ["co", "Corsican", "Корсиканский"],
  ["hr", "Croatian", "Хорватский"],
  ["cs", "Czech", "Чешский"],
  ["da", "Danish", "Датский"],
  ["nl", "Dutch", "Нидерландский"],
  ["en", "English", "Английский"],
  ["eo", "Esperanto", "Эсперанто"],
  ["et", "Estonian", "Эстонский"],
  ["fi", "Finnish", "Финский"],
  ["fr", "French", "Французский"],
  ["fy", "Frisian", "Фризский"],
  ["gl", "Galician", "Галисийский"],
  ["ka", "Georgian", "Грузинский"],
  ["de", "German", "Немецкий"],
  ["el", "Greek", "Греческий"],
  ["gu", "Gujarati", "Гуджарати"],
  ["ht", "Haitian Creole", "Гаитянский креольский"],
  ["ha", "Hausa", "Хауса"],
  ["haw", "Hawaiian", "Гавайский"],
  ["iw", "Hebrew", "Иврит"],
  ["hi", "Hindi", "Хинди"],
  ["hmn", "Hmong", "Хмонг"],
  ["hu", "Hungarian", "Венгерский"],
  ["is", "Icelandic", "Исландский"],
  ["ig", "Igbo", "Игбо"],
  ["id", "Indonesian", "Индонезийский"],
  ["ga", "Irish", "Ирландский"],
  ["it", "Italian", "Итальянский"],
  ["ja", "Japanese", "Японский"],
  ["jw", "Javanese", "Яванский"],
  ["kn", "Kannada", "Каннада"],
  ["kk", "Kazakh", "Казахский"],
  ["km", "Khmer", "Кхмерский"],
  ["rw", "Kinyarwanda", "Киньяруанда"],
  ["ko", "Korean", "Корейский"],
  ["ku", "Kurdish", "Курдский"],
  ["ky", "Kyrgyz", "Киргизский"],
  ["lo", "Lao", "Лаосский"],
  ["la", "Latin", "Латинский"],
  ["lv", "Latvian", "Латышский"],
  ["lt", "Lithuanian", "Литовский"],
  ["lb", "Luxembourgish", "Люксембургский"],
  ["mk", "Macedonian", "Македонский"],
  ["mg", "Malagasy", "Малагасийский"],
  ["ms", "Malay", "Малайский"],
  ["ml", "Malayalam", "Малаялам"],
  ["mt", "Maltese", "Мальтийский"],
  ["mi", "Maori", "Маори"],
  ["mr", "Marathi", "Маратхи"],
  ["mn", "Mongolian", "Монгольский"],
  ["my", "Myanmar (Burmese)", "Бирманский"],
  ["ne", "Nepali", "Непальский"],
  ["no", "Norwegian", "Норвежский"],
  ["ny", "Nyanja (Chichewa)", "Ньянджа"],
  ["or", "Odia (Oriya)", "Ория"],
  ["ps", "Pashto", "Пушту"],
  ["fa", "Persian", "Персидский"],
  ["pl", "Polish", "Польский"],
  ["pt", "Portuguese", "Португальский"],
  ["pa", "Punjabi", "Панджаби"],
  ["ro", "Romanian", "Румынский"],
  ["ru", "Russian", "Русский"],
  ["sm", "Samoan", "Самоанский"],
  ["gd", "Scots Gaelic", "Шотландский (гэльский)"],
  ["sr", "Serbian", "Сербский"],
  ["st", "Sesotho", "Сесото"],
  ["sn", "Shona", "Шона"],
  ["sd", "Sindhi", "Синдхи"],
  ["si", "Sinhala (Sinhalese)", "Сингальский"],
  ["sk", "Slovak", "Словацкий"],
  ["sl", "Slovenian", "Словенский"],
  ["so", "Somali", "Сомалийский"],
  ["es", "Spanish", "Испанский"],
  ["su", "Sundanese", "Сунданский"],
  ["sw", "Swahili", "Суахили"],
  ["sv", "Swedish", "Шведский"],
  ["tl", "Tagalog (Filipino)", "Тагальский (филиппинский)"],
  ["tg", "Tajik", "Таджикский"],
  ["ta", "Tamil", "Тамильский"],
  ["tt", "Tatar", "Татарский"],
  ["te", "Telugu", "Телугу"],
  ["th", "Thai", "Тайский"],
  ["tr", "Turkish", "Турецкий"],
  ["tk", "Turkmen", "Туркменский"],
  ["uk", "Ukrainian", "Украинский"],
  ["ur", "Urdu", "Урду"],
  ["ug", "Uyghur", "Уйгурский"],
  ["uz", "Uzbek", "Узбекский"],
  ["vi", "Vietnamese", "Вьетнамский"],
  ["cy", "Welsh", "Валлийский"],
  ["xh", "Xhosa", "Коса"],
  ["yi", "Yiddish", "Идиш"],
  ["yo", "Yoruba", "Йоруба"],
  ["zu", "Zulu", "Зулу"],
];

const FOLDERS: Record<string, string> = {
  "zh-CN": "schinese",
  "zh-TW": "tchinese",
  my: "burmese",
  ny: "chichewa",
};

export const LANGUAGES: ReadonlyArray<Language> = TABLE.map(([code, en, ru]) => ({
  code,
  en,
  ru,
  folder: FOLDERS[code] ?? en.split(" (")[0].toLowerCase().replace(/ /g, "_"),
}));

export function languageByCode(code: string | null | undefined): Language | undefined {
  return code ? LANGUAGES.find((l) => l.code === code) : undefined;
}

/** Язык папки. Авторы называют их и словом, и кодом: `russian`, `ru`, `pt_br`. */
export function languageOf(folder: string): Language | undefined {
  const name = folder.trim().toLowerCase().replace(/-/g, "_");
  return (
    LANGUAGES.find((l) => l.folder === name) ??
    LANGUAGES.find((l) => l.code.toLowerCase().replace("-", "_") === name)
  );
}

export function languageName(language: Language): string {
  return uiLanguage() === "ru" ? language.ru : language.en;
}

/** «russian» → «Русский». Незнакомое имя папки остаётся как есть. */
export function folderTitle(folder: string): string {
  const known = languageOf(folder);
  return known ? languageName(known) : folder;
}

export function sameLanguage(a: string, b: string): boolean {
  const code = languageOf(a)?.code;
  return (
    a.toLowerCase() === b.toLowerCase() || (code !== undefined && code === languageOf(b)?.code)
  );
}

/** Примет ли Ren'Py такое имя папки. То же правило проверяет бэкенд. */
export function isValidFolder(name: string): boolean {
  return /^[a-z_][a-z0-9_]{0,63}$/i.test(name) && name.toLowerCase() !== "none";
}

/** Язык, на который переводит пользователь. Пока он не выбрал, подсказываем русский по интерфейсу. */
export function usualTarget(setting: string | undefined): string {
  return setting || (uiLanguage() === "ru" ? "russian" : "");
}
