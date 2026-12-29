//! Реализация 8 детерминированных правил QA.

use std::collections::BTreeMap;
use std::sync::LazyLock;

use regex::Regex;

use crate::tags::{scan_interpolations, scan_tags, strip_markup, TagToken};
use crate::{BlockKind, GlossaryTerm, QaCode, QaIssue, QaSeverity};

static RE_LLM_META: LazyLock<Vec<(&'static str, Regex)>> = LazyLock::new(|| {
    vec![
        ("code fence", Regex::new(r"```").expect("static regex")),
        (
            "prefix Перевод:",
            Regex::new(r"(?i)^\s*(?:вот\s+)?перевод\s*:").expect("static regex"),
        ),
        (
            "prefix Translation:",
            Regex::new(r"(?i)^\s*(?:here(?:'s|\s+is)\s+(?:the\s+)?)?translation\s*:")
                .expect("static regex"),
        ),
        (
            "prefix Translated text:",
            Regex::new(r"(?i)^\s*translated(?:\s+text)?\s*:").expect("static regex"),
        ),
        (
            "XML translation tag",
            Regex::new(r"(?i)</?translation>").expect("static regex"),
        ),
        (
            "translator note",
            Regex::new(r"(?i)(?:^|\n)\s*(?:note|примечание)\s*:").expect("static regex"),
        ),
    ]
});

/// `QA_EMPTY` — пустой перевод при непустом оригинале.
/// Возвращает `true`, если перевод пустой (дальнейшие проверки стоит пропустить).
pub fn check_empty(
    original: &str,
    translated: &str,
    allow_empty: bool,
    issues: &mut Vec<QaIssue>,
) -> bool {
    if original.trim().is_empty() {
        return translated.trim().is_empty();
    }
    if translated.trim().is_empty() {
        if !allow_empty {
            issues.push(QaIssue {
                code: QaCode::QaEmpty,
                severity: QaSeverity::Error,
                message: "Пустой перевод при непустом оригинале".to_string(),
            });
        }
        return true;
    }
    false
}

/// `QA_ESCAPE_BROKEN` — `\r`, одиночный завершающий `\`, лишние ASCII-кавычки вокруг всей строки.
pub fn check_escapes(original: &str, translated: &str, issues: &mut Vec<QaIssue>) {
    if translated.contains('\r') {
        issues.push(QaIssue {
            code: QaCode::QaEscapeBroken,
            severity: QaSeverity::Error,
            message: "Неэкранированный символ возврата каретки (\\r) в переводе".to_string(),
        });
    }

    // Нечётное количество обратных слешей на конце строки сломает закрывающую кавычку.
    let trailing_bs = translated.chars().rev().take_while(|&c| c == '\\').count();
    if trailing_bs % 2 == 1 {
        issues.push(QaIssue {
            code: QaCode::QaEscapeBroken,
            severity: QaSeverity::Error,
            message: "Незакрытый обратный слеш `\\` в конце строки".to_string(),
        });
    }

    // Лишние кавычки вокруг всей строки, которых не было в оригинале.
    let orig_t = original.trim();
    let trans_t = translated.trim();
    let orig_wrapped = orig_t.len() >= 2 && orig_t.starts_with('"') && orig_t.ends_with('"');
    let trans_wrapped = trans_t.len() >= 2 && trans_t.starts_with('"') && trans_t.ends_with('"');
    if trans_wrapped && !orig_wrapped {
        issues.push(QaIssue {
            code: QaCode::QaEscapeBroken,
            severity: QaSeverity::Error,
            message: "Лишние кавычки `\"...\"` вокруг всей строки перевода".to_string(),
        });
    }

    // Проверка сохранности экранированных `\%` если они были в оригинале.
    let orig_pct = original.matches("\\%").count();
    let trans_pct = translated.matches("\\%").count();
    if orig_pct > 0 && trans_pct < orig_pct && translated.contains('%') {
        issues.push(QaIssue {
            code: QaCode::QaEscapeBroken,
            severity: QaSeverity::Error,
            message: format!(
                "Потеряно экранирование `\\%` (в оригинале {orig_pct}, в переводе {trans_pct})"
            ),
        });
    }
}

/// `QA_VAR_MISMATCH` — сравнение мультимножества `[var]` / `[var!t]`.
pub fn check_vars(original: &str, translated: &str, issues: &mut Vec<QaIssue>) {
    let orig = scan_interpolations(original);
    let trans = scan_interpolations(translated);

    if trans.unclosed > 0 {
        issues.push(QaIssue {
            code: QaCode::QaVarMismatch,
            severity: QaSeverity::Error,
            message: format!(
                "Незакрытая квадратная скобка интерполяции `[` ({})",
                trans.unclosed
            ),
        });
        return;
    }

    if orig.counts != trans.counts {
        let mut missing = Vec::new();
        let mut extra = Vec::new();
        for (k, &oc) in &orig.counts {
            let tc = trans.counts.get(k).copied().unwrap_or(0);
            if tc < oc {
                missing.push(k.as_str());
            }
        }
        for (k, &tc) in &trans.counts {
            let oc = orig.counts.get(k).copied().unwrap_or(0);
            if tc > oc {
                extra.push(k.as_str());
            }
        }
        let mut parts = Vec::new();
        if !missing.is_empty() {
            parts.push(format!("потеряны: {}", missing.join(", ")));
        }
        if !extra.is_empty() {
            parts.push(format!("лишние: {}", extra.join(", ")));
        }
        issues.push(QaIssue {
            code: QaCode::QaVarMismatch,
            severity: QaSeverity::Error,
            message: format!("Несовпадение интерполяций [var] ({})", parts.join("; ")),
        });
    }
}

fn tag_signature_counts(tokens: &[TagToken]) -> BTreeMap<String, usize> {
    let mut map = BTreeMap::new();
    for tok in tokens {
        match tok {
            TagToken::Open { raw, .. } | TagToken::Void { raw, .. } => {
                *map.entry(raw.clone()).or_insert(0) += 1;
            }
            TagToken::Close { .. } => {}
        }
    }
    map
}

/// `QA_TAG_MISMATCH` — баланс и сохранность Ren'Py-тегов `{...}`.
pub fn check_tags(original: &str, translated: &str, issues: &mut Vec<QaIssue>) {
    let orig = scan_tags(original);
    let trans = scan_tags(translated);

    if !trans.broken_braces.is_empty() {
        issues.push(QaIssue {
            code: QaCode::QaTagMismatch,
            severity: QaSeverity::Error,
            message: format!("Сломанный тег Ren'Py: {}", trans.broken_braces.join("; ")),
        });
        return;
    }

    if !trans.mismatched_closes.is_empty() {
        issues.push(QaIssue {
            code: QaCode::QaTagMismatch,
            severity: QaSeverity::Error,
            message: format!(
                "Нарушен баланс тегов: {}",
                trans.mismatched_closes.join("; ")
            ),
        });
    }

    // Незакрытые парные теги считаем ошибкой, только если их не было незакрытыми в оригинале.
    let mut orig_unclosed: BTreeMap<&str, usize> = BTreeMap::new();
    for t in &orig.unclosed_tags {
        *orig_unclosed.entry(t.as_str()).or_insert(0) += 1;
    }
    let mut extra_unclosed = Vec::new();
    for t in &trans.unclosed_tags {
        if let Some(c) = orig_unclosed.get_mut(t.as_str()) {
            if *c > 0 {
                *c -= 1;
                continue;
            }
        }
        extra_unclosed.push(format!("{{{t}}}"));
    }
    if !extra_unclosed.is_empty() {
        issues.push(QaIssue {
            code: QaCode::QaTagMismatch,
            severity: QaSeverity::Error,
            message: format!("Незакрытые теги: {}", extra_unclosed.join(", ")),
        });
    }

    let orig_sigs = tag_signature_counts(&orig.tokens);
    let trans_sigs = tag_signature_counts(&trans.tokens);
    if orig_sigs != trans_sigs {
        let mut missing = Vec::new();
        let mut extra = Vec::new();
        for (k, &oc) in &orig_sigs {
            let tc = trans_sigs.get(k).copied().unwrap_or(0);
            if tc < oc {
                missing.push(k.as_str());
            }
        }
        for (k, &tc) in &trans_sigs {
            let oc = orig_sigs.get(k).copied().unwrap_or(0);
            if tc > oc {
                extra.push(k.as_str());
            }
        }
        let mut parts = Vec::new();
        if !missing.is_empty() {
            parts.push(format!("потеряны: {}", missing.join(", ")));
        }
        if !extra.is_empty() {
            parts.push(format!("лишние: {}", extra.join(", ")));
        }
        issues.push(QaIssue {
            code: QaCode::QaTagMismatch,
            severity: QaSeverity::Error,
            message: format!("Несовпадение тегов Ren'Py ({})", parts.join("; ")),
        });
    }
}

/// `QA_LLM_ARTIFACT` — мета-текст модели.
pub fn check_llm_artifacts(original: &str, translated: &str, issues: &mut Vec<QaIssue>) {
    for (label, re) in RE_LLM_META.iter() {
        if re.is_match(translated) && !re.is_match(original) {
            issues.push(QaIssue {
                code: QaCode::QaLlmArtifact,
                severity: QaSeverity::Warning,
                message: format!("Обнаружен артефакт ответа LLM ({label})"),
            });
            return;
        }
    }
}

/// `QA_UNTRANSLATED` — перевод совпадает с оригиналом.
pub fn check_untranslated(
    original: &str,
    translated: &str,
    glossary: &[GlossaryTerm],
    issues: &mut Vec<QaIssue>,
) {
    let orig_t = original.trim();
    let trans_t = translated.trim();
    if orig_t != trans_t {
        return;
    }

    let plain = strip_markup(orig_t);
    let plain_t = plain.trim();
    // Пропускаем пунктуацию, междометия (`...`, `?!`, `—`) и слишком короткие токены (`OK`, `...`).
    let alpha_chars: usize = plain_t.chars().filter(|c| c.is_alphabetic()).count();
    let word_count = plain_t
        .split_whitespace()
        .filter(|w| w.chars().any(|c| c.is_alphabetic()))
        .count();

    if alpha_chars < 4 && word_count < 2 {
        return;
    }

    // Если строка целиком совпадает с термином глоссария, у которого source == target, не шумим.
    if glossary.iter().any(|g| {
        g.source_term.eq_ignore_ascii_case(plain_t) && g.target_term.eq_ignore_ascii_case(plain_t)
    }) {
        return;
    }

    issues.push(QaIssue {
        code: QaCode::QaUntranslated,
        severity: QaSeverity::Warning,
        message: "Перевод полностью совпадает с оригиналом".to_string(),
    });
}

fn contains_term(haystack: &str, needle: &str, case_sensitive: bool) -> bool {
    if needle.is_empty() {
        return false;
    }
    let (h, n) = if case_sensitive {
        (haystack.to_string(), needle.to_string())
    } else {
        (haystack.to_lowercase(), needle.to_lowercase())
    };
    let mut start = 0;
    while let Some(pos) = h[start..].find(&n) {
        let abs_start = start + pos;
        let abs_end = abs_start + n.len();
        let left_ok = !h[..abs_start]
            .chars()
            .next_back()
            .is_some_and(char::is_alphanumeric);
        let right_ok = !h[abs_end..]
            .chars()
            .next()
            .is_some_and(char::is_alphanumeric);
        if left_ok && right_ok {
            return true;
        }
        start = abs_start + n.chars().next().map_or(1, char::len_utf8);
    }
    false
}

fn is_cyrillic(c: char) -> bool {
    ('\u{0400}'..='\u{04FF}').contains(&c)
}

fn is_cyrillic_vowel(c: char) -> bool {
    "аеёиоуыэюяіїєў".contains(c.to_lowercase().next().unwrap_or(c))
}

/// Похоже ли на падежное окончание: «у», «ой», «ого», «ами», но не «ты» или «ин».
fn is_case_ending(tail: &[char]) -> bool {
    let soft = |c: char| is_cyrillic_vowel(c) || matches!(c, 'ь' | 'й' | 'Ь' | 'Й');
    tail.len() <= 3
        && tail.first().map_or(true, |&c| soft(c))
        && tail.iter().all(|&c| soft(c) || "мхвгМХВГ".contains(c))
}

/// Может ли `word` быть формой кириллического слова `term`.
/// Словаря нет, поэтому «друг» и «друзья» останутся разными словами.
fn is_word_form(word: &[char], term: &[char]) -> bool {
    if word == term {
        return true;
    }
    let len = term.len();
    // Длинным словам хватает общего начала без двух последних букв.
    if len >= 6 {
        return word.starts_with(&term[..len - 2]);
    }
    // «Клуб» и «клубный». У слов из трёх букв так совпало бы и «кот» с «который».
    if len >= 4 && word.starts_with(term) {
        return true;
    }

    let fits =
        |stem: &[char]| stem.len() >= 2 && word.strip_prefix(stem).is_some_and(is_case_ending);
    let Some(&last) = term.last() else {
        return false;
    };
    let soft_end = matches!(last, 'ь' | 'й' | 'Ь' | 'Й');
    // «Лена» и «Лену», «герой» и «героя»; слово на согласную окончание не теряет: «Рим» и «Рима».
    let base = if soft_end || is_cyrillic_vowel(last) {
        &term[..len - 1]
    } else {
        term
    };
    if fits(base) {
        return true;
    }
    // Прилагательные: «белый» и «белого».
    if len >= 4 && is_case_ending(&term[len - 2..]) && fits(&term[..len - 2]) {
        return true;
    }
    // Беглая гласная: «день» и «дней», «Павел» и «Павла». «О» в коротких словах не трогаем,
    // иначе «кот» совпал бы с «кто».
    if let [head @ .., vowel, consonant] = base {
        let fleeting = matches!(vowel, 'е' | 'Е') || (len >= 4 && matches!(vowel, 'о' | 'О'));
        if fleeting && !is_cyrillic_vowel(*consonant) {
            let mut stem = head.to_vec();
            stem.push(*consonant);
            return fits(&stem);
        }
    }
    false
}

/// Проверка присутствия целевого термина в переводе с учётом падежных форм кириллических слов
/// (например «Литературный клуб» ↔ «Литературном клубе», «Лена» ↔ «Лену»).
fn contains_target_term(translated: &str, target: &str, case_sensitive: bool) -> bool {
    if target.is_empty() {
        return true;
    }
    if contains_term(translated, target, case_sensitive) {
        return true;
    }
    let normalize = |s: &str| {
        let s = s.replace('ё', "е").replace('Ё', "Е");
        if case_sensitive {
            s
        } else {
            s.to_lowercase()
        }
    };
    let split = |s: &str| -> Vec<Vec<char>> {
        s.split(|c: char| !c.is_alphanumeric())
            .filter(|w| !w.is_empty())
            .map(|w| w.chars().collect())
            .collect()
    };
    let hay = normalize(translated);
    let hay_words = split(&hay);
    normalize(target).split_whitespace().all(|w| {
        let parts = split(w);
        if !parts.is_empty() && w.chars().all(|c| is_cyrillic(c) || c == '-') {
            parts
                .iter()
                .all(|part| hay_words.iter().any(|word| is_word_form(word, part)))
        } else {
            // В японском и китайском между словами нет пробелов, поэтому ищем просто подстроку.
            hay.contains(w)
        }
    })
}

/// `QA_GLOSSARY_MISS` — проверка терминов и запрещённых калек.
pub fn check_glossary(
    original: &str,
    translated: &str,
    glossary: &[GlossaryTerm],
    issues: &mut Vec<QaIssue>,
) {
    if glossary.is_empty() {
        return;
    }
    let orig_plain = strip_markup(original);
    let trans_plain = strip_markup(translated);

    for term in glossary {
        if !contains_term(&orig_plain, &term.source_term, term.case_sensitive) {
            continue;
        }
        for bad in &term.forbidden {
            if !bad.is_empty() && contains_term(&trans_plain, bad, false) {
                issues.push(QaIssue {
                    code: QaCode::QaGlossaryMiss,
                    severity: QaSeverity::Warning,
                    message: format!(
                        "Использован запрещённый вариант `{bad}` для термина `{}` (ожидается `{}`)",
                        term.source_term, term.target_term
                    ),
                });
                break;
            }
        }
        if !term.target_term.is_empty()
            && !contains_target_term(&trans_plain, &term.target_term, term.case_sensitive)
        {
            issues.push(QaIssue {
                code: QaCode::QaGlossaryMiss,
                severity: QaSeverity::Warning,
                message: format!(
                    "В переводе отсутствует термин глоссария `{}` для `{}`",
                    term.target_term, term.source_term
                ),
            });
        }
    }
}

/// `QA_LENGTH_OVERFLOW` — для `string`-блоков длина перевода > 2.2x оригинала.
pub fn check_length_overflow(
    original: &str,
    translated: &str,
    block_kind: BlockKind,
    issues: &mut Vec<QaIssue>,
) {
    if block_kind != BlockKind::String {
        return;
    }
    let orig_len = strip_markup(original).trim().chars().count();
    let trans_len = strip_markup(translated).trim().chars().count();
    if orig_len >= 4 && (trans_len as f64) > (orig_len as f64) * 2.2 {
        issues.push(QaIssue {
            code: QaCode::QaLengthOverflow,
            severity: QaSeverity::Warning,
            message: format!(
                "UI-строка значительно длиннее оригинала ({trans_len} симв. против {orig_len}, > 2.2x)"
            ),
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{lint_entry, QaInput, QaStatus};

    fn run(orig: &str, trans: &str) -> crate::QaReport {
        lint_entry(&QaInput {
            original_text: orig,
            translated_text: trans,
            block_kind: BlockKind::Dialogue,
            glossary: &[],
            allow_empty: false,
        })
    }

    #[test]
    fn clean_translation_is_ok() {
        let rep = run(
            "Hello, [player]! {i}Welcome{/i} to the club.{w}",
            "Привет, [player]! {i}Добро пожаловать{/i} в клуб.{w}",
        );
        assert_eq!(rep.status, QaStatus::Ok);
        assert!(rep.issues.is_empty());
    }

    #[test]
    fn detects_var_mismatch_and_ignores_escaped_brackets() {
        let rep = run("Hi [player] [[literal]]!", "Привет [name] [[литерал]]!");
        assert_eq!(rep.status, QaStatus::Error);
        assert!(rep.issues.iter().any(|i| i.code == QaCode::QaVarMismatch));

        let ok = run(
            "Literal [[box]] and \\[x\\]",
            "Буквально [[бокс]] и \\[x\\]",
        );
        assert_eq!(ok.status, QaStatus::Ok);
    }

    #[test]
    fn detects_tag_mismatch_and_ignores_disambiguation() {
        let broken = run("{i}Wait...{/i}", "{i}Подожди...{/b}");
        assert_eq!(broken.status, QaStatus::Error);
        assert!(broken
            .issues
            .iter()
            .any(|i| i.code == QaCode::QaTagMismatch));

        let unclosed = run("{color=#f00}Red{/color}", "{color=#f00}Красный");
        assert_eq!(unclosed.status, QaStatus::Error);
        assert!(unclosed
            .issues
            .iter()
            .any(|i| i.code == QaCode::QaTagMismatch));

        // `{#...}` disambiguation tag in original strings is intentionally omitted in translations.
        let disambig = lint_entry(&QaInput {
            original_text: "New{#save_slot}",
            translated_text: "Новый",
            block_kind: BlockKind::String,
            glossary: &[],
            allow_empty: false,
        });
        assert_eq!(disambig.status, QaStatus::Ok);
    }

    #[test]
    fn detects_escape_broken() {
        let quoted = run("Good morning!", "\"Доброе утро!\"");
        assert_eq!(quoted.status, QaStatus::Error);
        assert!(quoted
            .issues
            .iter()
            .any(|i| i.code == QaCode::QaEscapeBroken));

        let cr = run("Line", "Строка\r");
        assert_eq!(cr.status, QaStatus::Error);
        assert!(cr.issues.iter().any(|i| i.code == QaCode::QaEscapeBroken));

        let trailing_bs = run("Path", "Путь\\");
        assert_eq!(trailing_bs.status, QaStatus::Error);
        assert!(trailing_bs
            .issues
            .iter()
            .any(|i| i.code == QaCode::QaEscapeBroken));
    }

    #[test]
    fn detects_empty_unless_allowed() {
        let err = run("Hello", "   ");
        assert_eq!(err.status, QaStatus::Error);
        assert_eq!(err.issues[0].code, QaCode::QaEmpty);

        let allowed = lint_entry(&QaInput {
            original_text: "Hello",
            translated_text: "",
            block_kind: BlockKind::Dialogue,
            glossary: &[],
            allow_empty: true,
        });
        assert_eq!(allowed.status, QaStatus::Ok);
    }

    #[test]
    fn detects_llm_artifact() {
        let rep = run("Good morning!", "Перевод: Доброе утро!");
        assert_eq!(rep.status, QaStatus::Warning);
        assert!(rep.issues.iter().any(|i| i.code == QaCode::QaLlmArtifact));

        let fence = run("Hello", "```\nПривет\n```");
        assert!(fence.issues.iter().any(|i| i.code == QaCode::QaLlmArtifact));
    }

    #[test]
    fn detects_untranslated_but_skips_ellipsis() {
        let rep = run("Good morning, everyone!", "Good morning, everyone!");
        assert_eq!(rep.status, QaStatus::Warning);
        assert!(rep.issues.iter().any(|i| i.code == QaCode::QaUntranslated));

        let dots = run("...?!", "...?!");
        assert_eq!(dots.status, QaStatus::Ok);
    }

    #[test]
    fn detects_glossary_miss_and_russian_inflection() {
        let glossary = vec![GlossaryTerm {
            source_term: "Literature Club".to_string(),
            target_term: "Литературный клуб".to_string(),
            case_sensitive: false,
            forbidden: vec!["Клуб литературы".to_string()],
        }];

        // Падежная форма «в Литературном клубе» должна засчитываться.
        let ok = lint_entry(&QaInput {
            original_text: "Welcome to the Literature Club!",
            translated_text: "Добро пожаловать в Литературном клубе!",
            block_kind: BlockKind::Dialogue,
            glossary: &glossary,
            allow_empty: false,
        });
        assert_eq!(ok.status, QaStatus::Ok, "issues: {:?}", ok.issues);

        // Запрещённая калька ловится.
        let bad = lint_entry(&QaInput {
            original_text: "Welcome to the Literature Club!",
            translated_text: "Добро пожаловать в Клуб литературы!",
            block_kind: BlockKind::Dialogue,
            glossary: &glossary,
            allow_empty: false,
        });
        assert_eq!(bad.status, QaStatus::Warning);
        assert!(bad.issues.iter().any(|i| i.code == QaCode::QaGlossaryMiss));
    }

    #[test]
    fn target_term_accepts_word_forms_but_not_lookalikes() {
        let found = |term: &str, text: &str| super::contains_target_term(text, term, false);
        for (term, text) in [
            ("Лена", "Я видел Лену."),
            ("Аня", "Мы с Аней."),
            ("школа", "Мы в школе."),
            ("клуб", "Нам нужны клубы."),
            ("клуб", "Клубная комната."),
            ("Рим", "Мы в Риме."),
            ("герой", "Нет героя."),
            ("белый", "Белого цвета."),
            ("день", "Много дней."),
            ("Павел", "Нет Павла."),
            ("Пётр", "Вижу Петра."),
            ("Станция", "Мы на станции."),
            ("девочка", "Много девочек."),
            ("Литературный клуб", "В Литературном клубе."),
            ("Нацуки-тян", "Позови Нацуки-тян!"),
            ("文学部", "ようこそ文学部へ"),
            ("Club", "Zwei Clubs."),
        ] {
            assert!(found(term, text), "{term} / {text}");
        }
        for (term, text) in [
            ("Рим", "Это примерно так."),
            ("Лена", "Красные ленты."),
            ("кот", "Кто здесь?"),
            ("кот", "Тот, который ушёл."),
            ("клуб", "Мы в кружке."),
            ("???", "Привет."),
        ] {
            assert!(!found(term, text), "{term} / {text}");
        }
    }

    #[test]
    fn case_sensitive_target_term_accepts_word_forms_in_the_same_case() {
        let found = |term: &str, text: &str| super::contains_target_term(text, term, true);
        assert!(found("Станция", "Мы на Станции."));
        assert!(found("КЛУБ", "Дверь КЛУБА."));
        assert!(!found("Станция", "Мы на станции."));
        assert!(!found("Клуб", "Мы в клубе."));
    }

    #[test]
    fn detects_length_overflow_only_for_strings() {
        let ui = lint_entry(&QaInput {
            original_text: "Save",
            translated_text: "Сохранить текущую игру сейчас",
            block_kind: BlockKind::String,
            glossary: &[],
            allow_empty: false,
        });
        assert_eq!(ui.status, QaStatus::Warning);
        assert!(ui.issues.iter().any(|i| i.code == QaCode::QaLengthOverflow));

        let dlg = run("Save", "Сохранить текущую игру сейчас");
        assert!(!dlg
            .issues
            .iter()
            .any(|i| i.code == QaCode::QaLengthOverflow));
    }
}
