//! rpy-core: lossless-парсер и модель редактирования скриптов Ren'Py (`.rpy`).
//!
//! Ключевые инварианты:
//! - roundtrip: `serialize(parse(file)) == file` без правок (EOL/BOM/маркеры);
//! - правка заменяет только span текста, суффикс строки не трогается;
//! - нераспознанные строки остаются uneditable («не уверен — не трогай»).

pub mod edit;
pub mod error;
pub mod lexer;
pub mod marker;
pub mod mode;
pub mod model;
pub mod parser;
pub mod reconstruct;
pub mod search;

pub use edit::{delete_line, insert_line, parse_single_line, ParsedLine};
pub use error::{Error, Result};
pub use mode::{detect_mode, detect_mode_text};
pub use model::{
    ContextInfo, DocId, Document, Eol, Item, ItemId, ItemKind, Mode, OriginalRef, OriginalVia,
    Span, VarKeyword,
};
pub use parser::ParseOptions;
pub use reconstruct::{
    apply_edit, escape, interpolations, revert_all, revert_item, unescape, EditOutcome,
};
pub use search::{find_next, replace_all, replace_one, SearchOptions};

impl Document {
    /// Разбор текста файла в Document (BOM/EOL/маркеры/multiline учитываются).
    pub fn from_text(text: &str, mode: Mode, opts: ParseOptions) -> Document {
        let mut t = text;
        let has_bom = t.starts_with('\u{feff}');
        if has_bom {
            t = &t['\u{feff}'.len_utf8()..];
        }
        let trailing_newline = t.ends_with('\n');
        let mut parts: Vec<&str> = t.split('\n').collect();
        if trailing_newline {
            parts.pop();
        }
        let mut lines: Vec<String> = Vec::with_capacity(parts.len());
        let mut line_eols: Vec<Eol> = Vec::with_capacity(parts.len());
        let mut crlf_count = 0usize;
        for (i, part) in parts.iter().enumerate() {
            let has_newline_after = trailing_newline || i + 1 < parts.len();
            if has_newline_after {
                if let Some(stripped) = part.strip_suffix('\r') {
                    lines.push(stripped.to_string());
                    line_eols.push(Eol::Crlf);
                    crlf_count += 1;
                } else {
                    lines.push((*part).to_string());
                    line_eols.push(Eol::Lf);
                }
            } else {
                lines.push((*part).to_string());
            }
        }
        let eol = if crlf_count > 0 { Eol::Crlf } else { Eol::Lf };

        let (clean, markers) = marker::strip_markers(&lines);
        let multiline = lexer::find_multiline_blocks(&clean);
        let (items, detected_lang, next_id) =
            parser::build_items(&clean, &multiline, &markers, mode, &opts);

        let mut doc = Document::new(mode);
        doc.lines = clean;
        doc.line_eols = line_eols;
        doc.eol = eol;
        doc.has_bom = has_bom;
        doc.trailing_newline = trailing_newline;
        doc.items = items;
        doc.markers = markers;
        doc.detected_lang = detected_lang;
        doc.allow_empty_strings = opts.allow_empty_strings;
        doc.set_next_item_id(next_id);
        doc
    }

    /// Сериализация обратно в текст (инжект маркеров, построчный EOL, BOM, финальный перевод).
    pub fn to_text(&self) -> String {
        let lines = marker::inject_markers(&self.lines, &self.markers);
        let mut s = String::new();
        if self.has_bom {
            s.push('\u{feff}');
        }
        for (i, line) in lines.iter().enumerate() {
            s.push_str(line);
            let is_last = i + 1 == lines.len();
            if !is_last || self.trailing_newline {
                let line_eol = self.line_eols.get(i).copied().unwrap_or(self.eol);
                s.push_str(line_eol.as_str());
            }
        }
        s
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn from_text_detects_eol_bom_trailing() {
        let doc = Document::from_text("a\r\nb\r\n", Mode::Direct, ParseOptions::default());
        assert_eq!(doc.eol, Eol::Crlf);
        assert!(doc.trailing_newline);
        assert!(!doc.has_bom);
        assert_eq!(doc.lines, vec!["a".to_string(), "b".to_string()]);
        assert_eq!(doc.to_text(), "a\r\nb\r\n");

        let doc = Document::from_text("\u{feff}x\ny", Mode::Direct, ParseOptions::default());
        assert!(doc.has_bom);
        assert!(!doc.trailing_newline);
        assert_eq!(doc.to_text(), "\u{feff}x\ny");
    }

    #[test]
    fn empty_text_roundtrip() {
        let doc = Document::from_text("", Mode::Direct, ParseOptions::default());
        assert_eq!(doc.to_text(), "");
    }

    #[test]
    fn mixed_lf_and_crlf_roundtrip_is_byte_identical() {
        let src = "label start:\n    e \"First\"\r\n    e \"Second\"\n    e \"Third\"\r\n";
        let mut doc = Document::from_text(src, Mode::Direct, ParseOptions::default());
        assert_eq!(doc.to_text(), src);

        // Правка одной строки не нормализует EOL остальных строк.
        let second_id = doc.items[1].id;
        apply_edit(&mut doc, second_id, "Вторая").unwrap();
        assert_eq!(
            doc.to_text(),
            "label start:\n    e \"First\"\r\n    e \"Вторая\"\n    e \"Third\"\r\n"
        );
    }
}
