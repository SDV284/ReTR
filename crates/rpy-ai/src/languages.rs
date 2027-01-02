//! Статическая таблица языков перевода (без сетевых запросов).

/// Код, английское и русское название. Та же таблица есть в `frontend/src/utils/languages.ts`,
/// их совпадение проверяет тест интерфейса.
pub const LANGUAGES: &[(&str, &str, &str)] = &[
    ("af", "Afrikaans", "Африкаанс"),
    ("sq", "Albanian", "Албанский"),
    ("am", "Amharic", "Амхарский"),
    ("ar", "Arabic", "Арабский"),
    ("hy", "Armenian", "Армянский"),
    ("az", "Azerbaijani", "Азербайджанский"),
    ("eu", "Basque", "Баскский"),
    ("be", "Belarusian", "Белорусский"),
    ("bn", "Bengali", "Бенгальский"),
    ("bs", "Bosnian", "Боснийский"),
    ("bg", "Bulgarian", "Болгарский"),
    ("ca", "Catalan", "Каталанский"),
    ("ceb", "Cebuano", "Себуанский"),
    ("zh-CN", "Chinese (Simplified)", "Китайский (упрощённый)"),
    ("zh-TW", "Chinese (Traditional)", "Китайский (традиционный)"),
    ("co", "Corsican", "Корсиканский"),
    ("hr", "Croatian", "Хорватский"),
    ("cs", "Czech", "Чешский"),
    ("da", "Danish", "Датский"),
    ("nl", "Dutch", "Нидерландский"),
    ("en", "English", "Английский"),
    ("eo", "Esperanto", "Эсперанто"),
    ("et", "Estonian", "Эстонский"),
    ("fi", "Finnish", "Финский"),
    ("fr", "French", "Французский"),
    ("fy", "Frisian", "Фризский"),
    ("gl", "Galician", "Галисийский"),
    ("ka", "Georgian", "Грузинский"),
    ("de", "German", "Немецкий"),
    ("el", "Greek", "Греческий"),
    ("gu", "Gujarati", "Гуджарати"),
    ("ht", "Haitian Creole", "Гаитянский креольский"),
    ("ha", "Hausa", "Хауса"),
    ("haw", "Hawaiian", "Гавайский"),
    ("iw", "Hebrew", "Иврит"),
    ("hi", "Hindi", "Хинди"),
    ("hmn", "Hmong", "Хмонг"),
    ("hu", "Hungarian", "Венгерский"),
    ("is", "Icelandic", "Исландский"),
    ("ig", "Igbo", "Игбо"),
    ("id", "Indonesian", "Индонезийский"),
    ("ga", "Irish", "Ирландский"),
    ("it", "Italian", "Итальянский"),
    ("ja", "Japanese", "Японский"),
    ("jw", "Javanese", "Яванский"),
    ("kn", "Kannada", "Каннада"),
    ("kk", "Kazakh", "Казахский"),
    ("km", "Khmer", "Кхмерский"),
    ("rw", "Kinyarwanda", "Киньяруанда"),
    ("ko", "Korean", "Корейский"),
    ("ku", "Kurdish", "Курдский"),
    ("ky", "Kyrgyz", "Киргизский"),
    ("lo", "Lao", "Лаосский"),
    ("la", "Latin", "Латинский"),
    ("lv", "Latvian", "Латышский"),
    ("lt", "Lithuanian", "Литовский"),
    ("lb", "Luxembourgish", "Люксембургский"),
    ("mk", "Macedonian", "Македонский"),
    ("mg", "Malagasy", "Малагасийский"),
    ("ms", "Malay", "Малайский"),
    ("ml", "Malayalam", "Малаялам"),
    ("mt", "Maltese", "Мальтийский"),
    ("mi", "Maori", "Маори"),
    ("mr", "Marathi", "Маратхи"),
    ("mn", "Mongolian", "Монгольский"),
    ("my", "Myanmar (Burmese)", "Бирманский"),
    ("ne", "Nepali", "Непальский"),
    ("no", "Norwegian", "Норвежский"),
    ("ny", "Nyanja (Chichewa)", "Ньянджа"),
    ("or", "Odia (Oriya)", "Ория"),
    ("ps", "Pashto", "Пушту"),
    ("fa", "Persian", "Персидский"),
    ("pl", "Polish", "Польский"),
    ("pt", "Portuguese", "Португальский"),
    ("pa", "Punjabi", "Панджаби"),
    ("ro", "Romanian", "Румынский"),
    ("ru", "Russian", "Русский"),
    ("sm", "Samoan", "Самоанский"),
    ("gd", "Scots Gaelic", "Шотландский (гэльский)"),
    ("sr", "Serbian", "Сербский"),
    ("st", "Sesotho", "Сесото"),
    ("sn", "Shona", "Шона"),
    ("sd", "Sindhi", "Синдхи"),
    ("si", "Sinhala (Sinhalese)", "Сингальский"),
    ("sk", "Slovak", "Словацкий"),
    ("sl", "Slovenian", "Словенский"),
    ("so", "Somali", "Сомалийский"),
    ("es", "Spanish", "Испанский"),
    ("su", "Sundanese", "Сунданский"),
    ("sw", "Swahili", "Суахили"),
    ("sv", "Swedish", "Шведский"),
    ("tl", "Tagalog (Filipino)", "Тагальский (филиппинский)"),
    ("tg", "Tajik", "Таджикский"),
    ("ta", "Tamil", "Тамильский"),
    ("tt", "Tatar", "Татарский"),
    ("te", "Telugu", "Телугу"),
    ("th", "Thai", "Тайский"),
    ("tr", "Turkish", "Турецкий"),
    ("tk", "Turkmen", "Туркменский"),
    ("uk", "Ukrainian", "Украинский"),
    ("ur", "Urdu", "Урду"),
    ("ug", "Uyghur", "Уйгурский"),
    ("uz", "Uzbek", "Узбекский"),
    ("vi", "Vietnamese", "Вьетнамский"),
    ("cy", "Welsh", "Валлийский"),
    ("xh", "Xhosa", "Коса"),
    ("yi", "Yiddish", "Идиш"),
    ("yo", "Yoruba", "Йоруба"),
    ("zu", "Zulu", "Зулу"),
];

type Row = (&'static str, &'static str, &'static str);

/// Имя папки в `game/tl/`: английское название, как принято в играх на Ren'Py.
pub fn folder_name(code: &str, name_en: &str) -> String {
    match code {
        "zh-CN" => "schinese".into(),
        "zh-TW" => "tchinese".into(),
        "my" => "burmese".into(),
        "ny" => "chichewa".into(),
        _ => name_en
            .split(" (")
            .next()
            .unwrap_or(name_en)
            .to_lowercase()
            .replace(' ', "_"),
    }
}

pub fn by_code(code: &str) -> Option<&'static Row> {
    LANGUAGES
        .iter()
        .find(|(c, _, _)| c.eq_ignore_ascii_case(code))
}

/// Язык папки `game/tl/<folder>`. Авторы называют их и словом, и кодом: `russian`, `ru`, `pt_br`.
pub fn by_folder(folder: &str) -> Option<&'static Row> {
    let name = folder.trim().to_lowercase().replace('-', "_");
    LANGUAGES
        .iter()
        .find(|(code, en, _)| folder_name(code, en) == name)
        .or_else(|| {
            LANGUAGES
                .iter()
                .find(|(code, _, _)| code.to_lowercase().replace('-', "_") == name)
        })
}

/// Примет ли Ren'Py такое имя в `translate <имя> …`. Сам он допускает и буквы вне ASCII,
/// но в именах папок они ненадёжны. `None` означает язык оригинала.
pub fn is_valid_folder(name: &str) -> bool {
    let mut chars = name.chars();
    chars
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
        && name.len() <= 64
        && !name.eq_ignore_ascii_case("none")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_language_has_its_own_valid_folder() {
        let mut seen = std::collections::HashSet::new();
        for (code, en, _) in LANGUAGES {
            let folder = folder_name(code, en);
            assert!(is_valid_folder(&folder), "{folder}");
            assert_eq!(by_folder(&folder).map(|l| l.0), Some(*code), "{folder}");
            assert!(seen.insert(folder));
        }
        assert!(seen.contains("russian") && seen.contains("haitian_creole"));
    }

    #[test]
    fn folders_named_by_code_are_recognised() {
        assert_eq!(by_folder("RU").map(|l| l.1), Some("Russian"));
        assert_eq!(by_folder("zh_cn").map(|l| l.0), Some("zh-CN"));
        assert_eq!(by_folder("pirate"), None);
    }

    #[test]
    fn rejects_names_that_break_the_game() {
        for bad in ["zh-CN", "2x", "", "рус", "a b", "../x", "None"] {
            assert!(!is_valid_folder(bad), "{bad}");
        }
    }
}
