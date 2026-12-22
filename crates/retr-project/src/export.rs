//! Lossless-синхронизация `entries` обратно в `game/tl/<lang>/*.rpy` через `rpy-core`
//! с проверкой `disk_sha256` (RETR_ARCH §4.1, §6.2) и честным отчётом о несопоставленных репликах.

use std::collections::HashMap;
use std::path::Path;

use rpy_core::{apply_edit, Document, Mode, ParseOptions};
use rusqlite::{params, OptionalExtension};

use crate::error::{ProjectError, Result};
use crate::model::{
    ExportFailReason, ExportFailedFile, ExportFileReport, ExportReport, ExportSkipReason,
    ExportSkippedEntry,
};
use crate::{now_ts, sha256_bytes, ProjectDb};

fn atomic_write(path: &Path, content: &[u8]) -> Result<()> {
    static TMP_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

    if let Ok(meta) = std::fs::symlink_metadata(path) {
        if meta.file_type().is_symlink() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                format!("отказ записи в symlink: {}", path.display()),
            )
            .into());
        }
    }
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    let fname = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("export.rpy");
    let seq = TMP_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let tmp = parent.join(format!(".{fname}.retr_tmp_{}_{seq}", std::process::id()));

    let written = write_synced(&tmp, content).and_then(|()| replace_file(&tmp, path));
    if written.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    Ok(written?)
}

fn write_synced(tmp: &Path, content: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    let mut f = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(tmp)?;
    f.write_all(content)?;
    f.sync_all()
}

/// Заменяет файл целиком. Если он ненадолго занят (антивирус, запущенная игра), повторяет попытку,
/// но никогда не пишет поверх: сбой посреди такой записи оставил бы обрезанный перевод.
fn replace_file(tmp: &Path, path: &Path) -> std::io::Result<()> {
    const ATTEMPTS: u32 = 5;
    for attempt in 1..ATTEMPTS {
        if std::fs::rename(tmp, path).is_ok() {
            return Ok(());
        }
        std::thread::sleep(std::time::Duration::from_millis(40 * u64::from(attempt)));
    }
    std::fs::rename(tmp, path)
}

struct DbExportEntry {
    id: i64,
    order_index: i64,
    tl_id: Option<String>,
    original_text: String,
    current_text: String,
    rev: i64,
    missing_on_disk: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum MatchOutcome {
    Matched(usize),
    Skipped(ExportSkipReason),
}

/// Сопоставляет строки БД с файлом: сначала живые, затем помеченные `missing_on_disk` —
/// последним достаются только незанятые места, чтобы они не мешали живым.
fn match_all_entries(
    entries: &[DbExportEntry],
    doc: &Document,
    file_unchanged: bool,
) -> Vec<MatchOutcome> {
    let mut outcomes = vec![MatchOutcome::Skipped(ExportSkipReason::NotFound); entries.len()];
    let mut claimed = vec![false; doc.items.len()];
    for missing_pass in [false, true] {
        let indices: Vec<usize> = (0..entries.len())
            .filter(|&i| entries[i].missing_on_disk == missing_pass)
            .collect();
        if indices.is_empty() {
            continue;
        }
        let subset: Vec<&DbExportEntry> = indices.iter().map(|&i| &entries[i]).collect();
        let matched = match_entries_to_doc(&subset, doc, &claimed, file_unchanged);
        for (idx, outcome) in indices.into_iter().zip(matched) {
            if let MatchOutcome::Matched(d_idx) = outcome {
                claimed[d_idx] = true;
            }
            outcomes[idx] = outcome;
        }
    }
    outcomes
}

fn match_entries_to_doc(
    entries: &[&DbExportEntry],
    doc: &Document,
    claimed: &[bool],
    file_unchanged: bool,
) -> Vec<MatchOutcome> {
    let mut outcomes = vec![MatchOutcome::Skipped(ExportSkipReason::NotFound); entries.len()];

    let mut disk_by_tl_id: HashMap<&str, Vec<usize>> = HashMap::new();
    let mut disk_strings_by_orig: HashMap<&str, Vec<usize>> = HashMap::new();

    for (idx, item) in doc.items.iter().enumerate() {
        if claimed[idx] {
            continue;
        }
        match item.context.translate_id.as_deref() {
            Some("strings") | None => {
                let orig = item
                    .original
                    .as_ref()
                    .map(|o| o.text.as_str())
                    .unwrap_or("");
                disk_strings_by_orig.entry(orig).or_default().push(idx);
            }
            Some(tid) => {
                disk_by_tl_id.entry(tid).or_default().push(idx);
            }
        }
    }

    let mut db_by_tl_id: HashMap<&str, Vec<usize>> = HashMap::new();
    let mut db_strings_by_orig: HashMap<&str, Vec<usize>> = HashMap::new();
    for (entry_idx, entry) in entries.iter().enumerate() {
        if let Some(tid) = entry.tl_id.as_deref() {
            db_by_tl_id.entry(tid).or_default().push(entry_idx);
        } else {
            db_strings_by_orig
                .entry(entry.original_text.as_str())
                .or_default()
                .push(entry_idx);
        }
    }

    // 1. Сопоставление блоков с `tl_id`.
    for (tid, db_indices) in db_by_tl_id {
        let Some(disk_indices) = disk_by_tl_id.get(tid) else {
            for entry_idx in db_indices {
                outcomes[entry_idx] = MatchOutcome::Skipped(ExportSkipReason::NotFound);
            }
            continue;
        };

        if db_indices.len() == 1 && disk_indices.len() == 1 {
            outcomes[db_indices[0]] = MatchOutcome::Matched(disk_indices[0]);
            continue;
        }

        // Многострочный блок с одним tl_id: если длины совпадают и оригиналы выровнены 1:1 — сопоставляем по порядку.
        let exact_order_match = db_indices.len() == disk_indices.len()
            && db_indices
                .iter()
                .zip(disk_indices.iter())
                .all(|(&e_idx, &d_idx)| {
                    let disk_orig = doc.items[d_idx]
                        .original
                        .as_ref()
                        .map(|o| o.text.as_str())
                        .unwrap_or("");
                    entries[e_idx].original_text == disk_orig
                });
        if exact_order_match {
            for (&e_idx, &d_idx) in db_indices.iter().zip(disk_indices.iter()) {
                outcomes[e_idx] = MatchOutcome::Matched(d_idx);
            }
            continue;
        }

        // При несовпадении числа элементов (дубликат блока или вставка строки в блок)
        // пробуем однозначное сопоставление по (tl_id, original_text).
        let mut db_sub: HashMap<&str, Vec<usize>> = HashMap::new();
        for &e_idx in &db_indices {
            db_sub
                .entry(entries[e_idx].original_text.as_str())
                .or_default()
                .push(e_idx);
        }
        let mut disk_sub: HashMap<&str, Vec<usize>> = HashMap::new();
        for &d_idx in disk_indices {
            let disk_orig = doc.items[d_idx]
                .original
                .as_ref()
                .map(|o| o.text.as_str())
                .unwrap_or("");
            disk_sub.entry(disk_orig).or_default().push(d_idx);
        }

        for (orig, sub_db) in db_sub {
            match disk_sub.get(orig) {
                None => {
                    for e_idx in sub_db {
                        outcomes[e_idx] = MatchOutcome::Skipped(ExportSkipReason::NotFound);
                    }
                }
                Some(sub_disk) if sub_db.len() == sub_disk.len() => {
                    for (&e_idx, &d_idx) in sub_db.iter().zip(sub_disk.iter()) {
                        outcomes[e_idx] = MatchOutcome::Matched(d_idx);
                    }
                }
                Some(_) => {
                    // Неоднозначное совпадение (например, дубликат блока с тем же tl_id на диске).
                    for e_idx in sub_db {
                        outcomes[e_idx] = MatchOutcome::Skipped(ExportSkipReason::Ambiguous);
                    }
                }
            }
        }
    }

    // 2. Сопоставление `translate <lang> strings:` (`tl_id IS NULL`).
    for (orig, db_indices) in db_strings_by_orig {
        let Some(disk_indices) = disk_strings_by_orig.get(orig) else {
            for e_idx in db_indices {
                outcomes[e_idx] = MatchOutcome::Skipped(ExportSkipReason::NotFound);
            }
            continue;
        };

        if db_indices.len() == disk_indices.len() {
            for (&e_idx, &d_idx) in db_indices.iter().zip(disk_indices.iter()) {
                outcomes[e_idx] = MatchOutcome::Matched(d_idx);
            }
            continue;
        }

        if file_unchanged {
            for &e_idx in &db_indices {
                let pos = entries[e_idx].order_index as usize;
                let exact = doc.items.get(pos).is_some_and(|it| {
                    !claimed[pos]
                        && matches!(it.context.translate_id.as_deref(), Some("strings") | None)
                        && it.original.as_ref().map(|o| o.text.as_str()).unwrap_or("") == orig
                });
                outcomes[e_idx] = if exact {
                    MatchOutcome::Matched(pos)
                } else {
                    MatchOutcome::Skipped(ExportSkipReason::Ambiguous)
                };
            }
            continue;
        }

        for e_idx in db_indices {
            outcomes[e_idx] = MatchOutcome::Skipped(ExportSkipReason::Ambiguous);
        }
    }

    outcomes
}

impl ProjectDb {
    /// Проверяет целостность файлов на диске (`disk_sha256` tripwire, RETR_ARCH §6.2).
    /// Возвращает список относительных путей, изменённых вне ReTR.
    pub fn check_external_modifications(&self, tl_dir: &Path) -> Result<Vec<String>> {
        let mut stmt = self
            .conn
            .prepare("SELECT rel_tl_path, disk_sha256 FROM files ORDER BY rel_tl_path")?;
        let rows: Vec<(String, String)> = stmt
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<std::result::Result<_, _>>()?;
        let mut modified = Vec::new();
        for (rel, expected) in rows {
            let full = tl_dir.join(&rel);
            match std::fs::read(&full) {
                Ok(bytes) => {
                    if sha256_bytes(&bytes) != expected {
                        modified.push(rel);
                    }
                }
                // Исчезновение файла уже учтено при импорте.
                Err(_) if expected.is_empty() => {}
                Err(_) => modified.push(rel),
            }
        }
        Ok(modified)
    }

    /// Синхронизирует один файл из БД обратно на диск (`tl_dir/<rel_tl_path>`)
    /// строго через lossless-движок `rpy-core` (нетронутые строки, комментарии, BOM, EOL сохраняются 1:1).
    /// Возвращает подробный отчёт, включая все несопоставленные/неоднозначные правки.
    /// Если хотя бы одна правка не сопоставлена, файл остаётся `dirty_export = 1`.
    /// Строка, которой нет в файле, сообщается один раз и помечается `missing_on_disk`:
    /// дальше она не держит файл несинхронизированным.
    pub fn export_file_report(
        &mut self,
        tl_dir: &Path,
        file_id: i64,
        force_overwrite_external: bool,
    ) -> Result<ExportFileReport> {
        let (rel_tl_path, expected_sha): (String, String) = self
            .conn
            .query_row(
                "SELECT rel_tl_path, disk_sha256 FROM files WHERE id = ?1",
                [file_id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?
            .ok_or_else(|| ProjectError::NotFound(format!("file {file_id}")))?;

        let full_path = tl_dir.join(&rel_tl_path);
        let disk_bytes = std::fs::read(&full_path)?;
        let actual_sha = sha256_bytes(&disk_bytes);
        let file_unchanged = actual_sha == expected_sha;
        if !file_unchanged && !force_overwrite_external {
            return Err(ProjectError::ExternalFileModified {
                rel_tl_path,
                expected_sha256: expected_sha,
                actual_sha256: actual_sha,
            });
        }

        let Ok(raw_text) = std::str::from_utf8(&disk_bytes) else {
            return Err(ProjectError::InvalidEncoding { rel_tl_path });
        };
        let mut doc = Document::from_text(
            raw_text,
            Mode::Translate,
            ParseOptions {
                allow_empty_strings: true,
            },
        );

        let entries: Vec<DbExportEntry> = {
            let mut stmt = self.conn.prepare(
                "SELECT id, order_index, tl_id, original_text, current_text, rev,
                        missing_on_disk
                 FROM entries WHERE file_id = ?1 ORDER BY order_index ASC",
            )?;
            let rows = stmt
                .query_map([file_id], |r| {
                    Ok(DbExportEntry {
                        id: r.get(0)?,
                        order_index: r.get(1)?,
                        tl_id: r.get(2)?,
                        original_text: r.get(3)?,
                        current_text: r.get(4)?,
                        rev: r.get(5)?,
                        missing_on_disk: r.get::<_, i64>(6)? != 0,
                    })
                })?
                .collect::<std::result::Result<Vec<_>, _>>()?;
            rows
        };

        let outcomes = match_all_entries(&entries, &doc, file_unchanged);
        let matched_count = outcomes
            .iter()
            .filter(|o| matches!(o, MatchOutcome::Matched(_)))
            .count();
        let has_unknown_items = matched_count < doc.items.len();

        let mut written = 0usize;
        let mut skipped_entries = Vec::new();
        let mut missing_changes: Vec<(i64, bool)> = Vec::new();
        for (entry, outcome) in entries.iter().zip(outcomes) {
            match outcome {
                MatchOutcome::Matched(idx) => {
                    if entry.missing_on_disk {
                        missing_changes.push((entry.id, false));
                    }
                    if let Some(item) = doc.items.get(idx) {
                        let item_id = item.id;
                        if item.text != entry.current_text {
                            apply_edit(&mut doc, item_id, &entry.current_text)?;
                            written += 1;
                        }
                    }
                }
                // Об этой строке уже сообщили, и в файле её по-прежнему нет.
                MatchOutcome::Skipped(ExportSkipReason::NotFound) if entry.missing_on_disk => {}
                MatchOutcome::Skipped(reason) => {
                    if reason == ExportSkipReason::NotFound {
                        missing_changes.push((entry.id, true));
                    }
                    // Любая отредактированная (rev > 1) или непустая переведённая строка
                    // не может быть молча пропущена — фиксируем её и держим файл dirty.
                    if entry.rev > 1 || !entry.current_text.is_empty() {
                        skipped_entries.push(ExportSkippedEntry {
                            file_id,
                            rel_tl_path: rel_tl_path.clone(),
                            entry_id: entry.id,
                            order_index: entry.order_index,
                            tl_id: entry.tl_id.clone(),
                            original_text: entry.original_text.clone(),
                            current_text: entry.current_text.clone(),
                            reason,
                        });
                    }
                }
            }
        }

        let out_text = doc.to_text();
        let out_bytes = out_text.as_bytes();
        let new_sha = sha256_bytes(out_bytes);
        if out_bytes != disk_bytes.as_slice() {
            atomic_write(&full_path, out_bytes)?;
        }

        // Хэш фиксируем всегда: иначе собственная запись ReTR выглядела бы внешним изменением.
        // При пропущенных правках файл остаётся dirty до повторного Sync.
        let synced = skipped_entries.is_empty();
        let tx = self.conn.transaction()?;
        for (entry_id, missing) in missing_changes {
            tx.execute(
                "UPDATE entries SET missing_on_disk = ?1 WHERE id = ?2",
                params![i64::from(missing), entry_id],
            )?;
        }
        tx.execute(
            "UPDATE files SET disk_sha256 = ?1, dirty_export = ?2, updated_at = ?3 WHERE id = ?4",
            params![new_sha, i64::from(!synced), now_ts(), file_id],
        )?;
        tx.commit()?;

        // Снаружи добавили строки, которых нет в БД. Хэш уже новый, поэтому обычный импорт
        // их не заметил бы. При неразрешённых пропусках ждём: импорт затёр бы правки.
        let entries_added = if synced && has_unknown_items {
            self.reindex_synced_file(&rel_tl_path, out_bytes)?
        } else {
            0
        };

        Ok(ExportFileReport {
            entries_written: written,
            entries_added,
            synced,
            skipped_entries,
        })
    }

    /// Синхронизирует один файл из БД обратно на диск и возвращает число записанных строк.
    pub fn export_file(
        &mut self,
        tl_dir: &Path,
        file_id: i64,
        force_overwrite_external: bool,
    ) -> Result<usize> {
        let rep = self.export_file_report(tl_dir, file_id, force_overwrite_external)?;
        Ok(rep.entries_written)
    }

    /// Экспортирует все dirty-файлы проекта в `tl_dir`. Файл с внешними изменениями, чужой
    /// кодировкой или ошибкой записи попадает в `failed_files` и не мешает остальным.
    pub fn export_dirty_files(
        &mut self,
        tl_dir: &Path,
        force_overwrite_external: bool,
    ) -> Result<ExportReport> {
        let files: Vec<(i64, String)> = {
            let mut stmt = self.conn.prepare(
                "SELECT id, rel_tl_path FROM files
                 WHERE dirty_export != 0 AND disk_sha256 != '' ORDER BY id ASC",
            )?;
            let rows = stmt
                .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
                .collect::<std::result::Result<Vec<_>, _>>()?;
            rows
        };

        let mut report = ExportReport::default();
        for (fid, rel_tl_path) in files {
            let file_rep = match self.export_file_report(tl_dir, fid, force_overwrite_external) {
                Ok(rep) => rep,
                Err(err) => {
                    let reason = match &err {
                        ProjectError::ExternalFileModified { .. } => {
                            ExportFailReason::ExternalModified
                        }
                        ProjectError::InvalidEncoding { .. } => ExportFailReason::InvalidEncoding,
                        ProjectError::Io(_) | ProjectError::Core(_) => ExportFailReason::Other,
                        // Сбой самой БД касается всего проекта, а не одного файла.
                        _ => return Err(err),
                    };
                    report.failed_files.push(ExportFailedFile {
                        rel_tl_path,
                        reason,
                        message: err.to_string(),
                    });
                    continue;
                }
            };
            if file_rep.synced {
                report.files_exported += 1;
            }
            report.entries_written += file_rep.entries_written;
            report.entries_added += file_rep.entries_added;
            report.skipped_entries.extend(file_rep.skipped_entries);
        }
        Ok(report)
    }
}
