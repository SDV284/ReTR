//! Контекстный парсер Ren'Py: стек контекстов по отступам и извлечение Item.
//! Порт legacy `parse_file_contextually` с исправлением дефектов
//! (NameError в define-ветке, пропуск `"text":` в menu, triple-quoted).

use std::collections::BTreeSet;

use regex::Captures;

use crate::lexer::{
    first_word, indent_len, is_comment_line, RENPY_KEYWORDS, RE_DEFINE_ASSIGN, RE_DEFINE_START,
    RE_DIALOGUE, RE_DIALOGUE_COMMENT_CONTENT, RE_IMAGE_START, RE_LABEL_START, RE_MENU_CHOICE,
    RE_MENU_START, RE_NARRATION, RE_NARRATION_COMMENT_CONTENT, RE_PAREN_BLOCK, RE_PYTHON_START,
    RE_QUOTED_DIALOGUE, RE_QUOTED_DIALOGUE_COMMENT_CONTENT, RE_SCREEN_BUTTON, RE_SCREEN_LABEL,
    RE_SCREEN_PROP, RE_SCREEN_START, RE_SCREEN_TEXT_STMT, RE_STYLE_START, RE_TRANSFORM_START,
    RE_TRANSLATE_COMMENT, RE_TRANSLATE_NEW, RE_TRANSLATE_OLD, RE_TRANSLATE_START,
    RE_VAR_ASSIGN_DOLLAR, RE_VAR_ASSIGN_PYTHON,
};
use crate::model::{
    ContextInfo, Item, ItemId, ItemKind, Mode, OriginalRef, OriginalVia, Span, VarKeyword,
};
use crate::reconstruct::unescape;

#[derive(Clone, Debug)]
pub struct ParseOptions {
    pub allow_empty_strings: bool,
}

impl ParseOptions {
    pub fn new() -> Self {
        Self::default()
    }
}

impl Default for ParseOptions {
    fn default() -> Self {
        Self {
            allow_empty_strings: true,
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) enum Ctx {
    Global,
    Label(String),
    Screen(String),
    Python,
    Translate { lang: String, id: String },
    TranslateStrings { lang: String },
    Menu,
    Image,
    Transform,
    Style,
    Define { name: String, keyword: VarKeyword },
}

#[derive(Clone, Debug)]
pub(crate) struct RawItem {
    pub kind: ItemKind,
    pub line_idx: usize,
    pub text: String,
    pub span: Span,
    pub char_tag: Option<String>,
    pub variable_name: Option<String>,
    pub var_keyword: Option<VarKeyword>,
    pub has_marker: bool,
    pub translate_block: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum OrigKind {
    Dialogue,
    Narration,
}

#[derive(Clone, Debug)]
struct PendingComment {
    line_idx: usize,
    kind: Option<OrigKind>,
    text: String,
}

#[derive(Clone, Debug)]
struct PendingOld {
    line_idx: usize,
    text: String,
}

fn span_of(line_idx: usize, caps: &Captures, group: usize, quoted: bool) -> Span {
    let m = caps.get(group).expect("string group matched");
    Span {
        line: line_idx,
        start: m.start(),
        end: m.end() + 1,
        quoted,
    }
}

fn text_of(caps: &Captures, group: usize) -> String {
    caps.get(group)
        .map(|m| unescape(m.as_str()))
        .unwrap_or_default()
}

fn ctx_info_from_stack(stack: &[(isize, Ctx)]) -> ContextInfo {
    let mut info = ContextInfo::default();
    for (_, ctx) in stack {
        match ctx {
            Ctx::Label(name) => info.label = Some(name.clone()),
            Ctx::Screen(name) => info.screen = Some(name.clone()),
            Ctx::Translate { lang, id } => {
                info.translate_lang = Some(lang.clone());
                info.translate_id = Some(id.clone());
            }
            Ctx::TranslateStrings { lang } => {
                info.translate_lang = Some(lang.clone());
                info.translate_id = Some("strings".to_string());
            }
            _ => {}
        }
    }
    info
}

/// Извлечение Item из строки в заданном контексте (порядок правил как в legacy).
pub(crate) fn extract_in_context(
    ctx: &Ctx,
    line: &str,
    lstripped: &str,
    line_idx: usize,
    has_marker: bool,
) -> Option<RawItem> {
    let translate_block = matches!(ctx, Ctx::Translate { .. } | Ctx::TranslateStrings { .. });
    let mk = |kind, caps: &Captures, group, quoted| RawItem {
        kind,
        line_idx,
        text: text_of(caps, group),
        span: span_of(line_idx, caps, group, quoted),
        char_tag: None,
        variable_name: None,
        var_keyword: None,
        has_marker,
        translate_block,
    };

    // Define-контекст: присваивание той же переменной (исправлен NameError legacy).
    if let Ctx::Define { name, keyword } = ctx {
        if let Some(c) = RE_VAR_ASSIGN_PYTHON.captures(line) {
            if c.get(2).is_some_and(|m| m.as_str() == name) {
                let mut item = mk(ItemKind::Variable, &c, 3, true);
                item.variable_name = Some(name.clone());
                item.var_keyword = Some(*keyword);
                return Some(item);
            }
        }
        return None;
    }

    // `$ var = "..."` в любом контексте (кроме python/skip, куда не попадают).
    if let Some(c) = RE_VAR_ASSIGN_DOLLAR.captures(line) {
        let mut item = mk(ItemKind::Variable, &c, 3, true);
        item.variable_name = Some(c[2].to_string());
        item.var_keyword = Some(VarKeyword::Dollar);
        return Some(item);
    }

    match ctx {
        Ctx::Screen(_) => {
            if let Some(c) = RE_SCREEN_PROP.captures(line) {
                let (group, quoted) = if c.get(4).is_some() {
                    (4, false)
                } else {
                    (5, true)
                };
                return Some(mk(ItemKind::ScreenTextProperty, &c, group, quoted));
            }
            if let Some(c) = RE_SCREEN_BUTTON.captures(line) {
                let (group, quoted) = if c.get(3).is_some() {
                    (3, false)
                } else {
                    (4, true)
                };
                return Some(mk(ItemKind::ScreenButton, &c, group, quoted));
            }
            if let Some(c) = RE_SCREEN_LABEL.captures(line) {
                let (group, quoted) = if c.get(3).is_some() {
                    (3, false)
                } else {
                    (4, true)
                };
                return Some(mk(ItemKind::ScreenLabel, &c, group, quoted));
            }
            if let Some(c) = RE_SCREEN_TEXT_STMT.captures(line) {
                let (group, quoted) = if c.get(3).is_some() {
                    (3, false)
                } else {
                    (4, true)
                };
                return Some(mk(ItemKind::ScreenTextStatement, &c, group, quoted));
            }
        }
        Ctx::TranslateStrings { .. } => {
            if let Some(c) = RE_TRANSLATE_NEW.captures(line) {
                return Some(mk(ItemKind::TranslateNew, &c, 2, true));
            }
        }
        Ctx::Menu => {
            if let Some(c) = RE_MENU_CHOICE.captures(line) {
                return Some(mk(ItemKind::Choice, &c, 2, true));
            }
        }
        Ctx::Global | Ctx::Label(_) | Ctx::Translate { .. } => {
            if let Some(c) = RE_DIALOGUE.captures(line) {
                let char_tag = c[2].to_string();
                if !RENPY_KEYWORDS.contains(char_tag.as_str()) {
                    let mut item = mk(ItemKind::Dialogue, &c, 5, true);
                    item.char_tag = Some(char_tag);
                    return Some(item);
                }
            }
            // Диалог с закавыченным именем говорящего (`"Monika" "..."`, `"???" "..."`).
            if let Some(c) = RE_QUOTED_DIALOGUE.captures(line) {
                let mut item = mk(ItemKind::Dialogue, &c, 3, true);
                item.char_tag = Some(text_of(&c, 2));
                return Some(item);
            }
            if let Some(c) = RE_NARRATION.captures(line) {
                let is_paren_block = RE_PAREN_BLOCK.is_match(lstripped);
                let is_style_property = matches!(ctx, Ctx::Global)
                    && lstripped
                        .split('"')
                        .next()
                        .is_some_and(|pre| RENPY_KEYWORDS.contains(pre.trim()));
                if !RENPY_KEYWORDS.contains(first_word(lstripped))
                    && !is_paren_block
                    && !is_style_property
                {
                    return Some(mk(ItemKind::Narration, &c, 2, true));
                }
            }
        }
        _ => {}
    }
    None
}

pub(crate) fn build_items(
    lines: &[String],
    multiline: &[bool],
    markers: &BTreeSet<usize>,
    mode: Mode,
    opts: &ParseOptions,
) -> (Vec<Item>, Option<String>, ItemId) {
    let mut items: Vec<Item> = Vec::new();
    let mut next_id: ItemId = 0;
    let mut detected_lang: Option<String> = None;

    let mut stack: Vec<(isize, Ctx)> = vec![(-1, Ctx::Global)];
    let mut pending_comment: Option<PendingComment> = None;
    let mut pending_old: Option<PendingOld> = None;

    for (idx, line) in lines.iter().enumerate() {
        if multiline[idx] {
            pending_comment = None;
            pending_old = None;
            continue;
        }
        if line.trim().is_empty() {
            continue;
        }

        let has_marker = markers.contains(&idx);
        let indent = indent_len(line) as isize;
        let lstripped = line.trim_start();

        while stack.len() > 1 && indent <= stack.last().expect("stack not empty").0 {
            stack.pop();
        }
        let cur_indent = stack.last().expect("stack not empty").0;
        let cur_ctx = stack.last().expect("stack not empty").1.clone();

        let in_translate = matches!(cur_ctx, Ctx::Translate { .. });
        let in_strings = matches!(cur_ctx, Ctx::TranslateStrings { .. });
        if !in_translate {
            pending_comment = None;
        }
        if !in_strings {
            pending_old = None;
        }

        if is_comment_line(lstripped) {
            if in_translate {
                if let Some(caps) = RE_TRANSLATE_COMMENT.captures(line) {
                    let content = caps.get(2).map(|m| m.as_str()).unwrap_or("");
                    let stripped_content = content.trim();
                    let mut kind = None;
                    let mut text = content.to_string();
                    if let Some(d) = RE_DIALOGUE_COMMENT_CONTENT.captures(stripped_content) {
                        kind = Some(OrigKind::Dialogue);
                        text = text_of(&d, 4);
                    } else if let Some(qd) =
                        RE_QUOTED_DIALOGUE_COMMENT_CONTENT.captures(stripped_content)
                    {
                        kind = Some(OrigKind::Dialogue);
                        text = text_of(&qd, 2);
                    } else if let Some(n) = RE_NARRATION_COMMENT_CONTENT.captures(stripped_content)
                    {
                        kind = Some(OrigKind::Narration);
                        text = text_of(&n, 1);
                    }
                    pending_comment = Some(PendingComment {
                        line_idx: idx,
                        kind,
                        text,
                    });
                    pending_old = None;
                }
            }
            continue;
        }

        // Заголовки блоков: push в стек контекстов.
        if indent > cur_indent {
            let in_screen = matches!(cur_ctx, Ctx::Screen(_));
            if RE_PYTHON_START.is_match(line) {
                stack.push((indent, Ctx::Python));
                continue;
            } else if let Some(c) = RE_SCREEN_START.captures(line) {
                stack.push((indent, Ctx::Screen(c[1].to_string())));
                continue;
            } else if let Some(c) = RE_TRANSLATE_START.captures(line) {
                let lang = c[1].to_string();
                let id = c[2].to_string();
                if detected_lang.is_none() {
                    detected_lang = Some(lang.clone());
                }
                if id.eq_ignore_ascii_case("strings") {
                    stack.push((indent, Ctx::TranslateStrings { lang }));
                } else {
                    stack.push((indent, Ctx::Translate { lang, id }));
                }
                continue;
            } else if !in_screen {
                if let Some(c) = RE_LABEL_START.captures(line) {
                    stack.push((indent, Ctx::Label(c[1].to_string())));
                    continue;
                }
            }
            if RE_MENU_START.is_match(line) {
                stack.push((indent, Ctx::Menu));
                continue;
            } else if RE_IMAGE_START.is_match(line) {
                stack.push((indent, Ctx::Image));
                continue;
            } else if RE_TRANSFORM_START.is_match(line) {
                stack.push((indent, Ctx::Transform));
                continue;
            } else if RE_STYLE_START.is_match(line) {
                stack.push((indent, Ctx::Style));
                continue;
            } else if let Some(c) = RE_DEFINE_START.captures(line) {
                let has_quote_after_eq = lstripped
                    .split_once('=')
                    .is_some_and(|(_, rhs)| rhs.contains('"'));
                if has_quote_after_eq {
                    let keyword = if c[1].eq_ignore_ascii_case("default") {
                        VarKeyword::Default
                    } else {
                        VarKeyword::Define
                    };
                    let name = c[2].to_string();
                    stack.push((indent, Ctx::Define { name, keyword }));
                    // Однострочное присваивание извлекается сразу.
                    if let Some(dc) = RE_DEFINE_ASSIGN.captures(line) {
                        let raw = RawItem {
                            kind: ItemKind::Variable,
                            line_idx: idx,
                            text: text_of(&dc, 3),
                            span: span_of(idx, &dc, 3, true),
                            char_tag: None,
                            variable_name: Some(dc[2].to_string()),
                            var_keyword: Some(keyword),
                            has_marker,
                            translate_block: false,
                        };
                        if let Some(item) = finalize(raw, mode, opts, &ctx_info_from_stack(&stack))
                        {
                            push_item(&mut items, &mut next_id, item);
                        }
                    }
                    continue;
                }
            }
        }

        if matches!(
            cur_ctx,
            Ctx::Python | Ctx::Image | Ctx::Transform | Ctx::Style
        ) {
            continue;
        }

        // `old "..."` в translate strings — источник OriginalRef, не Item.
        if in_strings {
            if let Some(c) = RE_TRANSLATE_OLD.captures(line) {
                pending_old = Some(PendingOld {
                    line_idx: idx,
                    text: text_of(&c, 2),
                });
                continue;
            }
        }

        let ctx_info = ctx_info_from_stack(&stack);
        let Some(raw) = extract_in_context(&cur_ctx, line, lstripped, idx, has_marker) else {
            continue;
        };

        // Пары old/new (translate strings).
        if in_strings {
            if raw.kind != ItemKind::TranslateNew {
                pending_old = None;
                continue;
            }
            if mode != Mode::Translate {
                continue;
            }
            let Some(old) = pending_old.take() else {
                continue;
            };
            let mut item = finalize(raw, mode, opts, &ctx_info);
            if let Some(it) = item.as_mut() {
                it.original = Some(OriginalRef {
                    line_idx: old.line_idx,
                    text: old.text,
                    via: OriginalVia::OldString,
                });
            }
            if let Some(it) = item {
                push_item(&mut items, &mut next_id, it);
            }
            continue;
        }

        // Пары комментарий-оригинал → перевод (translate).
        if in_translate {
            if mode != Mode::Translate {
                continue;
            }
            let base = match raw.kind {
                ItemKind::Dialogue => Some(OrigKind::Dialogue),
                ItemKind::Narration => Some(OrigKind::Narration),
                _ => None,
            };
            let Some(base_kind) = base else {
                pending_comment = None;
                continue;
            };
            match pending_comment.take() {
                Some(pc) if pc.kind == Some(base_kind) => {
                    let mut item = finalize(raw, mode, opts, &ctx_info);
                    if let Some(it) = item.as_mut() {
                        it.original = Some(OriginalRef {
                            line_idx: pc.line_idx,
                            text: pc.text,
                            via: OriginalVia::Comment,
                        });
                    }
                    if let Some(it) = item {
                        push_item(&mut items, &mut next_id, it);
                    }
                }
                _ => {}
            }
            continue;
        }

        // Direct-режим: вне translate-контекстов.
        if mode == Mode::Direct && !raw.translate_block {
            if let Some(item) = finalize(raw, mode, opts, &ctx_info) {
                push_item(&mut items, &mut next_id, item);
            }
        }
    }

    (items, detected_lang, next_id)
}

/// Применяет правило пустых строк и собирает Item.
fn finalize(
    raw: RawItem,
    _mode: Mode,
    opts: &ParseOptions,
    ctx_info: &ContextInfo,
) -> Option<Item> {
    let keep =
        !raw.text.trim().is_empty() || opts.allow_empty_strings || raw.kind == ItemKind::Variable;
    if !keep {
        return None;
    }
    Some(Item {
        id: 0,
        kind: raw.kind,
        line_idx: raw.line_idx,
        text: raw.text.clone(),
        initial_text: raw.text,
        span: raw.span,
        char_tag: raw.char_tag,
        variable_name: raw.variable_name,
        var_keyword: raw.var_keyword,
        context: ctx_info.clone(),
        original: None,
        has_marker: raw.has_marker,
        modified: false,
    })
}

fn push_item(items: &mut Vec<Item>, next_id: &mut ItemId, mut item: Item) {
    item.id = *next_id;
    *next_id += 1;
    items.push(item);
}
