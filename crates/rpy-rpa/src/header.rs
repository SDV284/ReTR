//! Чтение заголовка и индекса RPA-2.0/RPA-3.0.
//!
//! Формат:
//! - Первая строка: `RPA-2.0 <16-hex offset>\n` или `RPA-3.0 <16-hex offset> <8-hex key>\n`.
//! - По смещению `offset` (от начала файла) лежит zlib-сжатый pickle-dict:
//!   RPA-2.0 — `{path: (offset, length)}`; RPA-3.x — как правило
//!   `{path: [(offset, length, prefix), ...]}` (список сегментов; одиночный tuple
//!   тоже принимается). Содержимое файла = конкатенация по сегментам:
//!   `prefix_i` + байты архива `[offset_i .. offset_i + length_i]`.
//! - В RPA-3.0 первые два поля каждой записи XOR'ются с `key`; `prefix` не XOR'ится.

use std::collections::HashMap;
use std::io::{BufRead, Read, Seek, SeekFrom};

use flate2::read::ZlibDecoder;

use crate::error::RpaError;
use crate::pickle_subset::{self, Value};

pub const MAGIC_RPA2: &[u8; 8] = b"RPA-2.0 ";
pub const MAGIC_RPA3: &[u8; 8] = b"RPA-3.0 ";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RpaVersion {
    Rpa2,
    /// RPA-3.0 (а также совместимые по заголовку 3.1/3.2/3.3 — см. модуль).
    Rpa3,
}

/// Одна запись индекса (после деобфускации): упорядоченные сегменты файла.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RpaEntry {
    pub segments: Vec<RpaSegment>,
}

/// Один сегмент данных файла в архиве.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RpaSegment {
    /// Абсолютное смещение данных в архиве (без prefix).
    pub offset: u64,
    /// Длина данных в архиве (без prefix).
    pub length: u64,
    /// Байты, хранимые прямо в индексе (RPA-3.x), предшествуют данным сегмента.
    pub prefix: Vec<u8>,
}

impl RpaEntry {
    /// Полный размер файла после склейки сегментов.
    pub fn total_len(&self) -> u64 {
        self.segments
            .iter()
            .map(|s| s.prefix.len() as u64 + s.length)
            .sum()
    }
}

/// Заголовок + индекс архива.
#[derive(Debug)]
pub struct RpaHeader {
    pub version: RpaVersion,
    /// 0 для RPA-2.0.
    pub key: u32,
    /// Смещение zlib-индекса от начала файла.
    pub index_offset: u64,
    /// path внутри архива -> запись.
    pub index: HashMap<String, RpaEntry>,
}

/// Читает первую строку заголовка и разбирает magic/offset/key.
fn parse_header_line(line: &[u8]) -> Result<(RpaVersion, u64, u32), RpaError> {
    let bad = || {
        RpaError::NotAnArchive(format!(
            "неверный заголовок: {:?}",
            String::from_utf8_lossy(&line[..line.len().min(24)])
        ))
    };
    if line.len() < 8 {
        return Err(bad());
    }
    let magic = &line[..8];
    // Совместимые варианты RPA-3.x читаются как 3.0. Отличие может быть в XOR'е
    // prefix (3.2/3.3) — при встрече в реальных играх расширить здесь.
    let version = if magic == MAGIC_RPA2 {
        RpaVersion::Rpa2
    } else if magic == MAGIC_RPA3
        || magic == b"RPA-3.1 "
        || magic == b"RPA-3.2 "
        || magic == b"RPA-3.3 "
    {
        RpaVersion::Rpa3
    } else {
        return Err(bad());
    };
    let rest = &line[8..];

    let rest = trim_ascii(rest);
    let mut parts = rest.split(|&b| b == b' ' || b == b'\t');
    let offset_part = parts.next().ok_or_else(bad)?;
    let offset = parse_hex(offset_part).ok_or_else(bad)?;
    let key = if version == RpaVersion::Rpa3 {
        let key_part = parts.next().ok_or_else(bad)?;
        parse_hex(key_part).ok_or_else(bad)? as u32
    } else {
        0
    };
    Ok((version, offset, key))
}

fn trim_ascii(mut s: &[u8]) -> &[u8] {
    while let [first, rest @ ..] = s {
        if first.is_ascii_whitespace() {
            s = rest;
        } else {
            break;
        }
    }
    while let [rest @ .., last] = s {
        if last.is_ascii_whitespace() {
            s = rest;
        } else {
            break;
        }
    }
    s
}

fn parse_hex(bytes: &[u8]) -> Option<u64> {
    if bytes.is_empty() {
        return None;
    }
    let mut v: u64 = 0;
    for &b in bytes {
        let d = (b as char).to_digit(16)?;
        v = v.checked_mul(16)?.checked_add(d as u64)?;
    }
    Some(v)
}

/// Разбирает одну запись `(offset, length[, prefix])`, применяя ключ.
fn segment_from_tuple(tuple: &[Value], path: &str, key: u32) -> Result<RpaSegment, RpaError> {
    if tuple.len() < 2 || tuple.len() > 3 {
        return Err(RpaError::Corrupt(format!(
            "запись {path:?}: ожидалось 2-3 поля, {}",
            tuple.len()
        )));
    }
    let offset = tuple[0]
        .as_int()
        .ok_or_else(|| RpaError::Corrupt(format!("запись {path:?}: offset не int")))?
        as u64;
    let length = tuple[1]
        .as_int()
        .ok_or_else(|| RpaError::Corrupt(format!("запись {path:?}: length не int")))?
        as u64;
    let prefix = if tuple.len() == 3 {
        tuple[2]
            .as_bytes()
            .ok_or_else(|| RpaError::Corrupt(format!("запись {path:?}: prefix не bytes")))?
            .to_vec()
    } else {
        Vec::new()
    };
    let (offset, length) = if key != 0 {
        (offset ^ key as u64, length ^ key as u64)
    } else {
        (offset, length)
    };
    Ok(RpaSegment {
        offset,
        length,
        prefix,
    })
}

/// Преобразует pickle-`Value` (dict) в индекс, применяя ключ к offset/length.
/// Значение записи — tuple (старый формат) либо список сегментов (RPA-3.x).
pub fn index_from_value(value: Value, key: u32) -> Result<HashMap<String, RpaEntry>, RpaError> {
    let Value::Dict(pairs) = value else {
        return Err(RpaError::Corrupt(
            "индекс RPA не является pickle-dict".into(),
        ));
    };
    let mut index = HashMap::with_capacity(pairs.len());
    for (k, v) in pairs {
        let path = k
            .as_key()
            .ok_or_else(|| RpaError::Corrupt("ключ индекса RPA не строка".into()))?;
        let segments = match v {
            Value::Tuple(tuple) => vec![segment_from_tuple(&tuple, &path, key)?],
            Value::List(items) => {
                if items.is_empty() {
                    return Err(RpaError::Corrupt(format!(
                        "запись {path:?}: пустой список сегментов"
                    )));
                }
                let mut out = Vec::with_capacity(items.len());
                for item in items {
                    let tuple = item.as_tuple().ok_or_else(|| {
                        RpaError::Corrupt(format!("запись {path:?}: сегмент не tuple"))
                    })?;
                    out.push(segment_from_tuple(tuple, &path, key)?);
                }
                out
            }
            _ => {
                return Err(RpaError::Corrupt(format!(
                    "запись {path:?}: не tuple и не список сегментов"
                )))
            }
        };
        index.insert(path, RpaEntry { segments });
    }
    Ok(index)
}

/// Читает заголовок и индекс из открытого архива (reader позиционируется сам).
pub fn read_header<R: Read + Seek>(reader: &mut R) -> Result<RpaHeader, RpaError> {
    let mut line = Vec::new();
    let mut buf_reader = std::io::BufReader::new(reader);
    buf_reader
        .read_until(b'\n', &mut line)
        .map_err(RpaError::Io)?;
    // read_until оставляет '\n'; для parse это не важно (trim_ascii).
    let (version, index_offset, key) = parse_header_line(&line)?;

    // Индекс — от index_offset до конца файла.
    buf_reader
        .seek(SeekFrom::Start(index_offset))
        .map_err(RpaError::Io)?;
    let mut compressed = Vec::new();
    buf_reader
        .read_to_end(&mut compressed)
        .map_err(RpaError::Io)?;

    let mut zlib = ZlibDecoder::new(&compressed[..]);
    let mut pickled = Vec::new();
    zlib.read_to_end(&mut pickled)
        .map_err(|e| RpaError::Corrupt(format!("zlib индекса: {e}")))?;

    let value = pickle_subset::loads(&pickled)?;
    let index = index_from_value(value, key)?;

    // Возвращаем владение reader'ом вызывающему (BufReader его не отдаёт наружу,
    // поэтому работаем через &mut и позиционируемся заново на начало данных).
    Ok(RpaHeader {
        version,
        key,
        index_offset,
        index,
    })
}

/// Читает заголовок+индекс, оставляя `reader` готовым к извлечению (позиция не важна —
/// [`crate::extract`] сам делает seek по абсолютным смещениям).
pub fn open_archive<R: Read + Seek>(reader: &mut R) -> Result<RpaHeader, RpaError> {
    read_header(reader)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_rpa2_header_line() {
        let line = b"RPA-2.0 0000000000000123\n";
        let (v, off, key) = parse_header_line(line).unwrap();
        assert_eq!(v, RpaVersion::Rpa2);
        assert_eq!(off, 0x123);
        assert_eq!(key, 0);
    }

    #[test]
    fn parses_rpa3_header_line() {
        let line = b"RPA-3.0 0000000000000abc deadbeef\n";
        let (v, off, key) = parse_header_line(line).unwrap();
        assert_eq!(v, RpaVersion::Rpa3);
        assert_eq!(off, 0xabc);
        assert_eq!(key, 0xdead_beef);
    }

    #[test]
    fn rejects_bad_magic() {
        let line = b"RPA-9.9 0000000000000000\n";
        assert!(parse_header_line(line).is_err());
    }

    #[test]
    fn index_deobfuscates_with_key() {
        let key: u32 = 0x1122_3344;
        let entry = Value::Tuple(vec![
            Value::Int((1000u64 ^ key as u64) as i64),
            Value::Int((50u64 ^ key as u64) as i64),
            Value::Bytes(b"pre".to_vec()),
        ]);
        let dict = Value::Dict(vec![(Value::Str("game/a.rpy".into()), entry)]);
        let index = index_from_value(dict, key).unwrap();
        let e = &index["game/a.rpy"];
        assert_eq!(e.segments.len(), 1);
        assert_eq!(e.segments[0].offset, 1000);
        assert_eq!(e.segments[0].length, 50);
        assert_eq!(e.segments[0].prefix, b"pre");
    }

    #[test]
    fn index_accepts_list_of_segments() {
        let key: u32 = 0x4242_4242;
        let seg1 = Value::Tuple(vec![
            Value::Int((100u64 ^ key as u64) as i64),
            Value::Int((5u64 ^ key as u64) as i64),
            Value::Bytes(b"abc".to_vec()),
        ]);
        let seg2 = Value::Tuple(vec![
            Value::Int((200u64 ^ key as u64) as i64),
            Value::Int((7u64 ^ key as u64) as i64),
            Value::Bytes(Vec::new()),
        ]);
        let dict = Value::Dict(vec![(
            Value::Str("game/b.rpy".into()),
            Value::List(vec![seg1, seg2]),
        )]);
        let index = index_from_value(dict, key).unwrap();
        let e = &index["game/b.rpy"];
        assert_eq!(e.segments.len(), 2);
        assert_eq!(e.segments[0].offset, 100);
        assert_eq!(e.segments[0].length, 5);
        assert_eq!(e.segments[0].prefix, b"abc");
        assert_eq!(e.segments[1].offset, 200);
        assert_eq!(e.segments[1].length, 7);
        assert_eq!(e.total_len(), 3 + 5 + 7);
    }
}
