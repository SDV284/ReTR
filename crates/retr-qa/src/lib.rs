//! Детерминированный QA-линтер для Ren'Py-переводов.
//!
//! Синхронно проверяет пары `(original_text, translated_text)` за миллисекунды:
//! - `QA_VAR_MISMATCH` (Error): расхождение мультимножества `[var]` / `[var!t]`.
//! - `QA_TAG_MISMATCH` (Error): сломанные или потерянные Ren'Py-теги `{i}`, `{color=...}`, `{w}`, ...
//! - `QA_ESCAPE_BROKEN` (Error): `\r`, незакрытый `\`, лишние кавычки вокруг всей строки.
//! - `QA_EMPTY` (Error): пустой перевод при непустом оригинале.
//! - `QA_LLM_ARTIFACT` (Warning): мета-текст модели (`Перевод:`, `` ``` ``, `Here is the translation`).
//! - `QA_UNTRANSLATED` (Warning): перевод совпадает с оригиналом.
//! - `QA_GLOSSARY_MISS` (Warning): пропущен термин из глоссария или использована запрещённая калька.
//! - `QA_LENGTH_OVERFLOW` (Warning): для `string`-блоков перевод длиннее 2.2x оригинала.

pub mod checks;
pub mod tags;

use regex::Regex;
use serde::{Deserialize, Serialize};

/// Серьёзность находки QA.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QaSeverity {
    Warning,
    Error,
}

/// Агрегированный технический статус строки (`entries.qa_status` / `staged_edits.qa_status`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QaStatus {
    Ok,
    Warning,
    Error,
}

impl QaStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            QaStatus::Ok => "ok",
            QaStatus::Warning => "warning",
            QaStatus::Error => "error",
        }
    }

    pub fn from_issues(issues: &[QaIssue]) -> Self {
        let mut status = QaStatus::Ok;
        for issue in issues {
            match issue.severity {
                QaSeverity::Error => return QaStatus::Error,
                QaSeverity::Warning => status = QaStatus::Warning,
            }
        }
        status
    }
}

/// Тип блока перевода (`entries.block_kind`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BlockKind {
    Dialogue,
    Narration,
    String,
    Choice,
}

impl BlockKind {
    pub fn as_str(self) -> &'static str {
        match self {
            BlockKind::Dialogue => "dialogue",
            BlockKind::Narration => "narration",
            BlockKind::String => "string",
            BlockKind::Choice => "choice",
        }
    }

    pub fn parse(s: &str) -> Self {
        match s {
            "dialogue" => BlockKind::Dialogue,
            "narration" => BlockKind::Narration,
            "choice" => BlockKind::Choice,
            _ => BlockKind::String,
        }
    }
}

/// Стабильные коды правил QA.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum QaCode {
    QaVarMismatch,
    QaTagMismatch,
    QaEscapeBroken,
    QaEmpty,
    QaLlmArtifact,
    QaUntranslated,
    QaGlossaryMiss,
    QaLengthOverflow,
}

impl QaCode {
    pub fn as_str(self) -> &'static str {
        match self {
            QaCode::QaVarMismatch => "QA_VAR_MISMATCH",
            QaCode::QaTagMismatch => "QA_TAG_MISMATCH",
            QaCode::QaEscapeBroken => "QA_ESCAPE_BROKEN",
            QaCode::QaEmpty => "QA_EMPTY",
            QaCode::QaLlmArtifact => "QA_LLM_ARTIFACT",
            QaCode::QaUntranslated => "QA_UNTRANSLATED",
            QaCode::QaGlossaryMiss => "QA_GLOSSARY_MISS",
            QaCode::QaLengthOverflow => "QA_LENGTH_OVERFLOW",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_uppercase().as_str() {
            "QA_VAR_MISMATCH" => Some(QaCode::QaVarMismatch),
            "QA_TAG_MISMATCH" => Some(QaCode::QaTagMismatch),
            "QA_ESCAPE_BROKEN" => Some(QaCode::QaEscapeBroken),
            "QA_EMPTY" => Some(QaCode::QaEmpty),
            "QA_LLM_ARTIFACT" => Some(QaCode::QaLlmArtifact),
            "QA_UNTRANSLATED" => Some(QaCode::QaUntranslated),
            "QA_GLOSSARY_MISS" => Some(QaCode::QaGlossaryMiss),
            "QA_LENGTH_OVERFLOW" => Some(QaCode::QaLengthOverflow),
            _ => None,
        }
    }

    /// Критические ошибки, способные сломать Ren'Py.
    pub fn is_error(self) -> bool {
        matches!(
            self,
            QaCode::QaVarMismatch
                | QaCode::QaTagMismatch
                | QaCode::QaEscapeBroken
                | QaCode::QaEmpty
        )
    }
}

/// Правило подавления Warning-QA.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct QaSuppressionRule {
    pub qa_code: String,
    pub scope: String,
    pub scope_value: Option<String>,
    pub pattern_type: String,
    pub pattern_value: String,
    pub enabled: bool,
}

/// Контекст строки для сопоставления с правилами `QaSuppressionRule`.
#[derive(Clone, Debug, Default)]
pub struct QaRuleContext<'a> {
    pub file_rel_path: Option<&'a str>,
    pub scene_label: Option<&'a str>,
    pub speaker_tag: Option<&'a str>,
    pub block_kind: Option<BlockKind>,
}

/// Отдельная находка QA-линтера.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct QaIssue {
    pub code: QaCode,
    pub severity: QaSeverity,
    pub message: String,
}

/// Термин глоссария для проверки `QA_GLOSSARY_MISS`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GlossaryTerm {
    pub source_term: String,
    pub target_term: String,
    #[serde(default)]
    pub case_sensitive: bool,
    #[serde(default)]
    pub forbidden: Vec<String>,
}

/// Входные данные для проверки одной строки перевода.
#[derive(Clone, Debug)]
pub struct QaInput<'a> {
    pub original_text: &'a str,
    pub translated_text: &'a str,
    pub block_kind: BlockKind,
    pub glossary: &'a [GlossaryTerm],
    /// Разрешить пустой перевод (например, при первичном импорте ещё не переведённых строк).
    pub allow_empty: bool,
}

/// Результат проверки одной строки.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct QaReport {
    pub status: QaStatus,
    pub issues: Vec<QaIssue>,
}

/// Прогоняет все детерминированные правила над одной строкой.
pub fn lint_entry(input: &QaInput<'_>) -> QaReport {
    let mut issues = Vec::new();

    // 1. QA_EMPTY
    if checks::check_empty(
        input.original_text,
        input.translated_text,
        input.allow_empty,
        &mut issues,
    ) {
        // Для пустой строки остальные проверки (var/tag/glossary/untranslated) бессмысленны и шумят.
        return QaReport {
            status: QaStatus::from_issues(&issues),
            issues,
        };
    }

    // 2. QA_ESCAPE_BROKEN
    checks::check_escapes(input.original_text, input.translated_text, &mut issues);

    // 3. QA_VAR_MISMATCH
    checks::check_vars(input.original_text, input.translated_text, &mut issues);

    // 4. QA_TAG_MISMATCH
    checks::check_tags(input.original_text, input.translated_text, &mut issues);

    // 5. QA_LLM_ARTIFACT
    checks::check_llm_artifacts(input.original_text, input.translated_text, &mut issues);

    // 6. QA_UNTRANSLATED
    checks::check_untranslated(
        input.original_text,
        input.translated_text,
        input.glossary,
        &mut issues,
    );

    // 7. QA_GLOSSARY_MISS
    checks::check_glossary(
        input.original_text,
        input.translated_text,
        input.glossary,
        &mut issues,
    );

    // 8. QA_LENGTH_OVERFLOW
    checks::check_length_overflow(
        input.original_text,
        input.translated_text,
        input.block_kind,
        &mut issues,
    );

    QaReport {
        status: QaStatus::from_issues(&issues),
        issues,
    }
}

fn rule_scope_matches(rule: &QaSuppressionRule, ctx: &QaRuleContext<'_>) -> bool {
    let want = rule.scope_value.as_deref().unwrap_or("").trim();
    match rule.scope.as_str() {
        "project" => true,
        "file" => ctx
            .file_rel_path
            .is_some_and(|f| f.eq_ignore_ascii_case(want)),
        "scene" => ctx
            .scene_label
            .is_some_and(|s| s.eq_ignore_ascii_case(want)),
        "speaker" => ctx
            .speaker_tag
            .is_some_and(|s| s.eq_ignore_ascii_case(want)),
        "block_kind" => ctx
            .block_kind
            .is_some_and(|b| b.as_str().eq_ignore_ascii_case(want)),
        _ => false,
    }
}

fn rule_pattern_matches(
    rule: &QaSuppressionRule,
    issue: &QaIssue,
    original_text: &str,
    translated_text: &str,
) -> bool {
    let orig_plain = tags::strip_markup(original_text);
    let orig_t = orig_plain.trim();
    let pat = rule.pattern_value.trim();

    match rule.pattern_type.as_str() {
        "exact_orig" => orig_t.eq_ignore_ascii_case(pat) || original_text.trim() == pat,
        "contains_orig" => !pat.is_empty() && orig_t.to_lowercase().contains(&pat.to_lowercase()),
        "regex_orig" => Regex::new(pat)
            .map(|re| re.is_match(original_text) || re.is_match(orig_t))
            .unwrap_or(false),
        "glossary_term" => {
            issue.code == QaCode::QaGlossaryMiss
                && !pat.is_empty()
                && issue.message.to_lowercase().contains(&pat.to_lowercase())
        }
        "length_ratio" => {
            if issue.code != QaCode::QaLengthOverflow {
                return false;
            }
            let Ok(max_ratio) = pat.parse::<f64>() else {
                return false;
            };
            let orig_len = orig_t.chars().count();
            let trans_len = tags::strip_markup(translated_text).trim().chars().count();
            orig_len == 0 || (trans_len as f64) <= (orig_len as f64) * max_ratio
        }
        "always" => true,
        _ => false,
    }
}

/// Применяет проектные правила подавления (`Warning` only) и точечные резолвы к результату `lint_entry`.
///
/// `resolved_codes` содержит пары `(qa_code, action)` из `qa_resolutions` для актуальной `rev`:
/// - `ignore` / `resolved` скрывают соответствующую находку;
/// - `needs_human_review` НЕ скрывает `Error` (сохраняет видимость до подтверждения человеком).
pub fn apply_rules_and_resolutions(
    report: QaReport,
    original_text: &str,
    translated_text: &str,
    ctx: &QaRuleContext<'_>,
    rules: &[QaSuppressionRule],
    resolved_codes: &[(String, String)],
) -> QaReport {
    if report.issues.is_empty() {
        return report;
    }

    let mut remaining = Vec::with_capacity(report.issues.len());
    for issue in report.issues {
        let code_str = issue.code.as_str();

        // 1. Точечный резолв / игнор для конкретной строки.
        let is_resolved = resolved_codes.iter().any(|(c, act)| {
            c.eq_ignore_ascii_case(code_str) && matches!(act.as_str(), "ignore" | "resolved")
        });
        if is_resolved {
            continue;
        }

        // 2. Проектные правила подавления действуют ТОЛЬКО на Warning (Error нельзя молча подавить правилом).
        if issue.severity == QaSeverity::Warning {
            let suppressed = rules.iter().any(|r| {
                r.enabled
                    && (r.qa_code == "*" || r.qa_code.eq_ignore_ascii_case(code_str))
                    && rule_scope_matches(r, ctx)
                    && rule_pattern_matches(r, &issue, original_text, translated_text)
            });
            if suppressed {
                continue;
            }
        }

        remaining.push(issue);
    }

    QaReport {
        status: QaStatus::from_issues(&remaining),
        issues: remaining,
    }
}

/// Полная проверка с учётом проектных правил исключений и точечных резолвов.
pub fn lint_entry_with_rules(
    input: &QaInput<'_>,
    ctx: &QaRuleContext<'_>,
    rules: &[QaSuppressionRule],
    resolved_codes: &[(String, String)],
) -> QaReport {
    let raw = lint_entry(input);
    apply_rules_and_resolutions(
        raw,
        input.original_text,
        input.translated_text,
        ctx,
        rules,
        resolved_codes,
    )
}
