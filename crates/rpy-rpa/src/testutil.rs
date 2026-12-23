//! Генератор синтетических RPA2/RPA3-архивов для тестов.
//!
//! Не используется в рантайме приложения; доступен всем крейтам workspace для
//! интеграционных тестов. Собирает валидный архив: заголовок, данные, zlib-индекс.
//! Формат индекса RPA3 повторяет реальные архивы Ren'Py 7: значения — списки
//! сегментов `[(offset^key, length^key, prefix), ...]` (EMPTY_LIST/APPEND).

use flate2::write::ZlibEncoder;
use flate2::Compression;
use std::io::Write;

use crate::header::RpaVersion;

/// Один файл будущего архива.
pub struct SynthFile<'a> {
    /// Внутренний путь в архиве (например `game/script.rpy`).
    pub path: &'a str,
    /// Полное содержимое файла.
    pub content: &'a [u8],
    /// Сколько первых байт положить в `prefix` (только RPA3). 0 — без prefix.
    pub prefix_len: usize,
    /// Только RPA3: если > 0 — файл разбивается на два сегмента по этой позиции
    /// (многосегментные записи, как в реальных архивах Ren'Py 7+).
    pub split_at: usize,
}

/// Записывает целое минимальным pickle-opcode'ом.
fn write_int(out: &mut Vec<u8>, v: i64) {
    if (0..=0xFF).contains(&v) {
        out.push(0x4B); // BININT1
        out.push(v as u8);
    } else if (0..=0xFFFF).contains(&v) {
        out.push(0x4D); // BININT2
        out.extend_from_slice(&(v as u16).to_le_bytes());
    } else if v >= i32::MIN as i64 && v <= i32::MAX as i64 {
        out.push(0x4A); // BININT
        out.extend_from_slice(&(v as i32).to_le_bytes());
    } else {
        out.push(0x8A); // LONG1
        let bytes = v.to_le_bytes();
        // минимальное число байт со знаком
        let mut n = 8usize;
        while n > 1 {
            let top = bytes[n - 1];
            let sign_ok = if v < 0 { top == 0xFF } else { top == 0x00 };
            let prev_sign = ((bytes[n - 2] & 0x80) != 0) == (v < 0);
            if sign_ok && prev_sign {
                n -= 1;
            } else {
                break;
            }
        }
        out.push(n as u8);
        out.extend_from_slice(&bytes[..n]);
    }
}

fn write_str(out: &mut Vec<u8>, s: &str) {
    let b = s.as_bytes();
    if b.len() <= 0xFF {
        out.push(0x8C); // SHORT_BINUNICODE
        out.push(b.len() as u8);
    } else {
        out.push(0x58); // BINUNICODE (opcode 'X', u32 LE длина)
        out.extend_from_slice(&(b.len() as u32).to_le_bytes());
    }
    out.extend_from_slice(b);
}

fn write_bytes(out: &mut Vec<u8>, b: &[u8]) {
    if b.len() <= 0xFF {
        out.push(0x43); // SHORT_BINBYTES
        out.push(b.len() as u8);
    } else {
        out.push(0x42); // BINBYTES
        out.extend_from_slice(&(b.len() as u32).to_le_bytes());
    }
    out.extend_from_slice(b);
}

/// Сегмент одного файла: prefix (в индекс) + данные (в тело архива).
struct SynthSegment {
    prefix: Vec<u8>,
    data: Vec<u8>,
}

/// Раскладывает файл на сегменты (RPA2 — один без prefix; RPA3 — с prefix и
/// опциональным разбиением надвое через `split_at`).
fn file_segments(f: &SynthFile<'_>, version: RpaVersion) -> Vec<SynthSegment> {
    if version != RpaVersion::Rpa3 {
        return vec![SynthSegment {
            prefix: Vec::new(),
            data: f.content.to_vec(),
        }];
    }
    let split_at = if f.split_at > 0 && f.split_at < f.content.len() {
        f.split_at
    } else {
        0
    };
    if split_at == 0 {
        let p = f.prefix_len.min(f.content.len());
        vec![SynthSegment {
            prefix: f.content[..p].to_vec(),
            data: f.content[p..].to_vec(),
        }]
    } else {
        let (a, b) = f.content.split_at(split_at);
        let p = f.prefix_len.min(a.len());
        vec![
            SynthSegment {
                prefix: a[..p].to_vec(),
                data: a[p..].to_vec(),
            },
            SynthSegment {
                prefix: Vec::new(),
                data: b.to_vec(),
            },
        ]
    }
}

/// Собирает pickle-индекс. RPA2: `{path: (offset, length)}`; RPA3 — как в реальных
/// архивах Ren'Py 7: `{path: [(offset^key, length^key, prefix), ...]}`
/// (EMPTY_LIST + TUPLE3 + APPEND на каждый сегмент).
fn build_index_pickle(
    files: &[SynthFile<'_>],
    segments: &[Vec<(u64, u64, Vec<u8>)>],
    version: RpaVersion,
    key: u32,
) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(&[0x80, 0x02]); // PROTO 2
    out.push(0x7D); // EMPTY_DICT
    out.push(0x28); // MARK
    for (i, f) in files.iter().enumerate() {
        write_str(&mut out, f.path);
        if version == RpaVersion::Rpa3 {
            out.push(0x5D); // EMPTY_LIST
            for (offset, length, prefix) in &segments[i] {
                write_int(&mut out, (*offset ^ u64::from(key)) as i64);
                write_int(&mut out, (*length ^ u64::from(key)) as i64);
                write_bytes(&mut out, prefix);
                out.push(0x87); // TUPLE3
                out.push(0x61); // APPEND
            }
        } else {
            let (offset, length, _) = segments[i][0];
            write_int(&mut out, offset as i64);
            write_int(&mut out, length as i64);
            out.push(0x86); // TUPLE2
        }
    }
    out.push(0x75); // SETITEMS
    out.push(0x2E); // STOP
    out
}

/// Создаёт байты валидного RPA-архива.
///
/// - `version`: [`RpaVersion::Rpa2`] или [`RpaVersion::Rpa3`].
/// - `key`: ключ обфускации (для Rpa2 игнорируется).
pub fn build_archive(files: &[SynthFile<'_>], version: RpaVersion, key: u32) -> Vec<u8> {
    let header_len: u64 = match version {
        RpaVersion::Rpa2 => 8 + 16 + 1,         // "RPA-2.0 " + %016x + "\n"
        RpaVersion::Rpa3 => 8 + 16 + 1 + 8 + 1, // "RPA-3.0 " + %016x + " " + %08x + "\n"
    };

    // Раскладка данных сегментов сразу после заголовка.
    let mut segments: Vec<Vec<(u64, u64, Vec<u8>)>> = Vec::with_capacity(files.len());
    let mut data_blob = Vec::new();
    let mut cursor = header_len;
    for f in files {
        let mut file_segs = Vec::new();
        for seg in file_segments(f, version) {
            let offset = cursor;
            let length = seg.data.len() as u64;
            data_blob.extend_from_slice(&seg.data);
            cursor += length;
            file_segs.push((offset, length, seg.prefix));
        }
        segments.push(file_segs);
    }

    let index_offset = cursor;
    let pickled = build_index_pickle(files, &segments, version, key);
    let mut encoder = ZlibEncoder::new(Vec::new(), Compression::default());
    encoder.write_all(&pickled).expect("zlib write");
    let compressed = encoder.finish().expect("zlib finish");

    let mut out = Vec::new();
    let header_line = match version {
        RpaVersion::Rpa2 => format!("RPA-2.0 {index_offset:016x}\n"),
        RpaVersion::Rpa3 => format!("RPA-3.0 {index_offset:016x} {key:08x}\n"),
    };
    debug_assert_eq!(header_line.len() as u64, header_len);
    out.extend_from_slice(header_line.as_bytes());
    out.extend_from_slice(&data_blob);
    out.extend_from_slice(&compressed);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::extract;
    use std::fs;

    fn temp_dir(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "rpy-rpa-{name}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn rpa2_roundtrip() {
        let a = b"label start:\n    \"hello\"\n".to_vec();
        let b = vec![0u8, 255, 1, 2, 3, 255, 0];
        let files = vec![
            SynthFile {
                path: "game/script.rpy",
                content: &a,
                prefix_len: 0,
                split_at: 0,
            },
            SynthFile {
                path: "game/data.bin",
                content: &b,
                prefix_len: 0,
                split_at: 0,
            },
        ];
        let bytes = build_archive(&files, RpaVersion::Rpa2, 0);

        let dir = temp_dir("rpa2");
        let archive = dir.join("archive.rpa");
        fs::write(&archive, &bytes).unwrap();

        let report = extract::extract_archive(&archive, false).unwrap();
        assert!(report.is_ok(), "ошибки: {:?}", report.errors);
        assert_eq!(report.extracted, 2);
        assert_eq!(fs::read(dir.join("game/script.rpy")).unwrap(), a);
        assert_eq!(fs::read(dir.join("game/data.bin")).unwrap(), b);
        assert!(extract::is_extracted(&archive));
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn rpa3_roundtrip_with_key_and_prefix() {
        let key: u32 = 0xDEAD_BEEF;
        let a = b"define e = Character(\"Eileen\")\n".to_vec();
        let b = vec![42u8; 300]; // длиннее prefix
        let files = vec![
            SynthFile {
                path: "game/script.rpy",
                content: &a,
                prefix_len: 5,
                split_at: 0,
            },
            SynthFile {
                path: "game/big.bin",
                content: &b,
                prefix_len: 100,
                split_at: 0,
            },
        ];
        let bytes = build_archive(&files, RpaVersion::Rpa3, key);

        let dir = temp_dir("rpa3");
        let archive = dir.join("main.rpa");
        fs::write(&archive, &bytes).unwrap();

        let report = extract::extract_archive(&archive, false).unwrap();
        assert!(report.is_ok(), "ошибки: {:?}", report.errors);
        assert_eq!(report.extracted, 2);
        assert_eq!(fs::read(dir.join("game/script.rpy")).unwrap(), a);
        assert_eq!(fs::read(dir.join("game/big.bin")).unwrap(), b);
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn rpa3_multisegment_roundtrip() {
        let key: u32 = 0x4242_4242;
        let content = b"label start:\n    \"first part\"\n    \"second part\"\n".to_vec();
        let files = vec![SynthFile {
            path: "game/split.rpy",
            content: &content,
            prefix_len: 4,
            split_at: 20,
        }];
        let bytes = build_archive(&files, RpaVersion::Rpa3, key);

        let dir = temp_dir("rpa3-multi");
        let archive = dir.join("multi.rpa");
        fs::write(&archive, &bytes).unwrap();

        let report = extract::extract_archive(&archive, false).unwrap();
        assert!(report.is_ok(), "ошибки: {:?}", report.errors);
        assert_eq!(report.extracted, 1);
        assert_eq!(fs::read(dir.join("game/split.rpy")).unwrap(), content);
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn marker_skips_and_force_overwrites() {
        let content = b"\"text\"\n".to_vec();
        let files = vec![SynthFile {
            path: "s.rpy",
            content: &content,
            prefix_len: 0,
            split_at: 0,
        }];
        let bytes = build_archive(&files, RpaVersion::Rpa2, 0);

        let dir = temp_dir("marker");
        let archive = dir.join("a.rpa");
        fs::write(&archive, &bytes).unwrap();

        let r1 = extract::extract_archive(&archive, false).unwrap();
        assert_eq!(r1.extracted, 1);

        // Второй раз без force — маркер найден.
        let r2 = extract::extract_archive(&archive, false).unwrap();
        assert!(r2.already_extracted);
        assert_eq!(r2.extracted, 0);

        // С force — переизвлекаем (файл существует, но перезаписывается).
        let r3 = extract::extract_archive(&archive, true).unwrap();
        assert!(!r3.already_extracted);
        assert_eq!(r3.extracted, 1);
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn skips_existing_files_without_force() {
        let content = b"\"x\"\n".to_vec();
        let files = vec![SynthFile {
            path: "s.rpy",
            content: &content,
            prefix_len: 0,
            split_at: 0,
        }];
        let bytes = build_archive(&files, RpaVersion::Rpa2, 0);

        let dir = temp_dir("skip-existing");
        let archive = dir.join("a.rpa");
        fs::write(&archive, &bytes).unwrap();
        // Заранее создаём целевой файл и убираем маркер.
        fs::write(dir.join("s.rpy"), b"pre-existing").unwrap();

        let r = extract::extract_archive(&archive, false).unwrap();
        assert_eq!(r.skipped, 1);
        assert_eq!(r.extracted, 0);
        assert_eq!(fs::read(dir.join("s.rpy")).unwrap(), b"pre-existing");
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn rejects_bad_magic() {
        let dir = temp_dir("bad-magic");
        let archive = dir.join("x.rpa");
        fs::write(&archive, b"NOT-AN-RPA 0000000000000000\n").unwrap();
        let err = extract::extract_archive(&archive, false).unwrap_err();
        assert!(matches!(err, crate::RpaError::NotAnArchive(_)));
        fs::remove_dir_all(&dir).ok();
    }
}
