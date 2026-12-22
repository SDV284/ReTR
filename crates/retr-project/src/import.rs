//! Импорт `game/tl/<lang>/**/*.rpy` + `.retr/cache/context.json` в SQLite (RETR_ARCH §3.1, §4).

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use retr_qa::{
    lint_entry_with_rules, BlockKind, GlossaryTerm, QaInput, QaRuleContext, QaStatus,
    QaSuppressionRule,
};
use rpy_core::{Document, ItemKind, Mode, ParseOptions};
use rusqlite::{params, OptionalExtension};

use crate::error::Result;
use crate::model::{ContextFile, ImportReport, ReviewStatus};
use crate::{normalize_tm_key, now_ts, sha256_bytes, ProjectDb};

fn collect_tl_rpy_files(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(cur) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&cur) else {
            continue;
        };
        for entry in rd.flatten() {
            let path = entry.path();
            let is_dir = entry.file_type().map(|t| t.is_dir()).unwrap_or(false);
            if is_dir {
                let name = entry.file_name();
                if !name.to_string_lossy().starts_with('.') {
                    stack.push(path);
                }
            } else if path
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("rpy"))
            {
                let fname = path
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_default();
                if fname == "zz_retr_bootstrap.rpy" || fname == "zz_retr_dev.rpy" {
                    continue;
                }
                out.push(path);
            }
        }
    }
    out.sort();
    out
}

fn to_rel_posix(base: &Path, file: &Path) -> String {
    file.strip_prefix(base)
        .unwrap_or(file)
        .to_string_lossy()
        .replace('\\', "/")
}

fn infer_scene_label_from_tl_id(tl_id: &str) -> Option<String> {
    // Типичный формат Ren'Py: `<label>_<8hex>` или `<label>_<8hex>_<N>`.
    let parts: Vec<&str> = tl_id.split('_').collect();
    if parts.len() < 2 {
        return None;
    }
    let last = *parts.last()?;
    let hash_pos = if last.chars().all(|c| c.is_ascii_digit()) && parts.len() >= 3 {
        parts.len() - 2
    } else {
        parts.len() - 1
    };
    let candidate = parts[hash_pos];
    if candidate.len() == 8 && candidate.chars().all(|c| c.is_ascii_hexdigit()) && hash_pos > 0 {
        Some(parts[..hash_pos].join("_"))
    } else {
        None
    }
}

/// Общие для всех файлов данные одного импорта.
struct ImportShared<'a> {
    context: &'a ContextFile,
    glossary: &'a [GlossaryTerm],
    rules: &'a [QaSuppressionRule],
    now: i64,
    /// Разобрать файл заново, даже если его хэш совпадает с сохранённым.
    reindex_unchanged: bool,
}

#[derive(Debug)]
struct ExistingEntryRow {
    id: i64,
    order_index: i64,
    tl_id: Option<String>,
    original_text: String,
    current_text: String,
    review_status: String,
    rev: i64,
    missing_on_disk: bool,
}

/// Файл вернулся на диск, но его содержимое ещё не принято: не совпадает ни с одним хэшем.
const RETURNED_FILE_SHA: &str = "returned";

impl ProjectDb {
    /// Импортирует все `.rpy` из `tl_dir` и (если передан) связывает их с `context.json`.
    /// Безопасно идемпотентен:
    /// - если `disk_sha256` файла не изменился, не трогает локальные правки (`current_text`,
    ///   `review_status`, `rev`, `dirty_export`, `staged_edits`), при наличии `context.json`
    ///   дополняет только отсутствующие метаданные контекста;
    /// - если файл одновременно имеет несинхронизированные локальные правки (`dirty_export != 0`)
    ///   и внешние изменения на диске (`old_sha != disk_sha`), сохраняет локальные правки
    ///   и фиксирует путь в `report.conflicts`;
    /// - если на диске изменился чистый (`dirty_export = 0`) файл, обновляет его без потери
    ///   существующих статусов неизменённых строк (в том числе при сдвиге `order_index`);
    /// - строки, чьих блоков больше нет на диске, не удаляются, а помечаются `missing_on_disk`;
    ///   если блок вернулся пустым, восстанавливается сохранённый перевод;
    /// - если с диска исчез весь файл, так же помечаются все его строки;
    /// - файлы не в UTF-8 пропускаются и попадают в `report.encoding_errors`.
    pub fn import_tl_dir(
        &mut self,
        tl_dir: &Path,
        context_path: Option<&Path>,
    ) -> Result<ImportReport> {
        let mut report = ImportReport::default();
        let now = now_ts();

        let context: ContextFile = if let Some(cp) = context_path {
            if cp.is_file() {
                let raw = std::fs::read_to_string(cp)?;
                serde_json::from_str(&raw)?
            } else {
                ContextFile::default()
            }
        } else {
            ContextFile::default()
        };

        // Засеваем найденных персонажей из AST (`INSERT OR IGNORE`, не трогаем ручные правки).
        if !context.characters.is_empty() {
            let tx = self.conn.transaction()?;
            {
                let mut stmt = tx.prepare(
                    "INSERT OR IGNORE INTO characters (tag, original_name, translated_name)
                     VALUES (?1, ?2, '')",
                )?;
                for ch in &context.characters {
                    let changed = stmt.execute(params![ch.tag, ch.original_name])?;
                    if changed > 0 {
                        report.characters_seeded += 1;
                    }
                }
            }
            tx.commit()?;
        }

        let glossary = self.qa_glossary()?;
        let rules = self.qa_suppression_rules()?;
        let shared = ImportShared {
            context: &context,
            glossary: &glossary,
            rules: &rules,
            now,
            reindex_unchanged: false,
        };

        let rpy_files = collect_tl_rpy_files(tl_dir);
        report.files_scanned = rpy_files.len();

        for rpy_path in rpy_files {
            let bytes = std::fs::read(&rpy_path)?;
            let rel_tl = to_rel_posix(tl_dir, &rpy_path);
            self.import_file(&rel_tl, &bytes, &shared, &mut report)?;
        }
        self.mark_vanished_files(tl_dir, now, &mut report)?;

        Ok(report)
    }

    /// Файл целиком исчез с диска: строки и правки остаются в БД с пометкой `missing_on_disk`.
    /// Пустой `disk_sha256` означает «файла нет»: он не требует Sync и не считается внешним
    /// изменением, пока не вернётся.
    fn mark_vanished_files(
        &mut self,
        tl_dir: &Path,
        now: i64,
        report: &mut ImportReport,
    ) -> Result<()> {
        let known: Vec<(i64, String)> = {
            let mut stmt = self
                .conn
                .prepare("SELECT id, rel_tl_path FROM files WHERE disk_sha256 != ''")?;
            let rows = stmt
                .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
                .collect::<std::result::Result<_, _>>()?;
            rows
        };
        let tx = self.conn.transaction()?;
        for (file_id, rel_tl) in known {
            // Ошибка доступа — не повод считать файл удалённым.
            if !matches!(tl_dir.join(&rel_tl).try_exists(), Ok(false)) {
                continue;
            }
            report.entries_missing += tx.execute(
                "UPDATE entries SET missing_on_disk = 1 WHERE file_id = ?1 AND missing_on_disk = 0",
                [file_id],
            )?;
            tx.execute(
                "UPDATE files SET disk_sha256 = '', updated_at = ?1 WHERE id = ?2",
                params![now, file_id],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    /// Добавляет в БД строки, которые уже есть в только что записанном файле, но неизвестны ReTR
    /// (внешние добавления, пережившие принудительный Sync). Возвращает число новых строк.
    pub(crate) fn reindex_synced_file(&mut self, rel_tl: &str, bytes: &[u8]) -> Result<usize> {
        let glossary = self.qa_glossary()?;
        let rules = self.qa_suppression_rules()?;
        let mut report = ImportReport::default();
        self.import_file(
            rel_tl,
            bytes,
            &ImportShared {
                context: &ContextFile::default(),
                glossary: &glossary,
                rules: &rules,
                now: now_ts(),
                reindex_unchanged: true,
            },
            &mut report,
        )?;
        Ok(report.entries_inserted)
    }

    fn qa_glossary(&self) -> Result<Vec<GlossaryTerm>> {
        Ok(self
            .load_glossary_entries()?
            .iter()
            .map(GlossaryTerm::from)
            .collect())
    }

    fn qa_suppression_rules(&self) -> Result<Vec<QaSuppressionRule>> {
        Ok(self
            .list_qa_rules()?
            .iter()
            .map(QaSuppressionRule::from)
            .collect())
    }

    fn import_file(
        &mut self,
        rel_tl: &str,
        bytes: &[u8],
        shared: &ImportShared<'_>,
        report: &mut ImportReport,
    ) -> Result<()> {
        let ImportShared {
            context,
            glossary,
            rules,
            now,
            ..
        } = *shared;
        let disk_sha = sha256_bytes(bytes);
        let has_context_data = !context.entries.is_empty() || !context.strings.is_empty();
        let parse_opts = ParseOptions {
            allow_empty_strings: true,
        };

        // Замена битых байтов на U+FFFD испортила бы файл при следующем Sync.
        let Ok(raw_text) = std::str::from_utf8(bytes) else {
            report.encoding_errors.push(rel_tl.to_string());
            return Ok(());
        };

        let tx = self.conn.transaction()?;

        let existing_file: Option<(i64, String, i64)> = tx
            .query_row(
                "SELECT id, disk_sha256, dirty_export FROM files WHERE rel_tl_path = ?1",
                [rel_tl],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()?;

        if let Some((file_id, old_sha, dirty_export)) = existing_file {
            if old_sha == disk_sha && !shared.reindex_unchanged {
                // Файл на диске не изменился: не затираем локальные правки, статусы и dirty_export!
                // При наличии context.json безопасно дополняем только отсутствующий контекст.
                if has_context_data {
                    let existing_meta: Vec<(i64, Option<String>, String)> = {
                        let mut stmt = tx.prepare(
                            "SELECT id, tl_id, original_text FROM entries WHERE file_id = ?1",
                        )?;
                        let rows = stmt
                            .query_map([file_id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
                            .collect::<std::result::Result<Vec<_>, _>>()?;
                        rows
                    };
                    let mut updated_source_rpy: Option<String> = None;
                    for (entry_id, tl_id, original_text) in existing_meta {
                        let ctx_match = tl_id
                            .as_deref()
                            .and_then(|id| context.entries.get(id))
                            .or_else(|| {
                                if tl_id.is_none() {
                                    context.strings.get(&original_text)
                                } else {
                                    None
                                }
                            });
                        if let Some(ctx) = ctx_match {
                            if updated_source_rpy.is_none() {
                                if let Some(sf) = ctx.source_file.as_ref() {
                                    updated_source_rpy = Some(sf.clone());
                                }
                            }
                            let ctx_json = serde_json::to_string(ctx)?;
                            tx.execute(
                                "UPDATE entries
                                     SET scene_label = COALESCE(scene_label, ?1),
                                         speaker_tag = COALESCE(speaker_tag, ?2),
                                         context_json = COALESCE(context_json, ?3)
                                     WHERE id = ?4",
                                params![ctx.scene_label, ctx.speaker_tag, ctx_json, entry_id],
                            )?;
                        }
                    }
                    if let Some(sf) = updated_source_rpy {
                        tx.execute(
                            "UPDATE files SET source_rpy_path = ?1 WHERE id = ?2",
                            params![sf, file_id],
                        )?;
                    }
                    tx.commit()?;
                }
                return Ok(());
            }

            if dirty_export != 0 {
                // Одновременные несинхронизированные правки в БД и внешнее изменение на диске:
                // сохраняем локальные правки и возвращаем конфликт.
                report.conflicts.push(rel_tl.to_string());
                if old_sha.is_empty() {
                    // Исчезнувший файл вернулся: снова показываем незаписанные правки и конфликт.
                    tx.execute(
                        "UPDATE files SET disk_sha256 = ?1 WHERE id = ?2",
                        params![RETURNED_FILE_SHA, file_id],
                    )?;
                    tx.commit()?;
                }
                return Ok(());
            }

            // Чистый файл изменился на диске — обновляем хэш и синхронизируем строки.
            tx.execute(
                    "UPDATE files SET disk_sha256 = ?1, dirty_export = 0, updated_at = ?2 WHERE id = ?3",
                    params![disk_sha, now, file_id],
                )?;
            report.files_updated += 1;

            let doc = Document::from_text(raw_text, Mode::Translate, parse_opts.clone());

            let existing_rows: Vec<ExistingEntryRow> = {
                let mut stmt = tx.prepare(
                        "SELECT id, order_index, tl_id, original_text, current_text, review_status, rev,
                                missing_on_disk
                         FROM entries WHERE file_id = ?1 ORDER BY order_index ASC",
                    )?;
                let rows = stmt
                    .query_map([file_id], |r| {
                        Ok(ExistingEntryRow {
                            id: r.get(0)?,
                            order_index: r.get(1)?,
                            tl_id: r.get(2)?,
                            original_text: r.get(3)?,
                            current_text: r.get(4)?,
                            review_status: r.get(5)?,
                            rev: r.get(6)?,
                            missing_on_disk: r.get::<_, i64>(7)? != 0,
                        })
                    })?
                    .collect::<std::result::Result<Vec<_>, _>>()?;
                rows
            };

            // Индексируем существующие строки для устойчивого сопоставления при сдвиге блоков.
            let mut by_tl_id: HashMap<String, Vec<usize>> = HashMap::new();
            let mut by_str_orig: HashMap<String, Vec<usize>> = HashMap::new();
            for (idx, row) in existing_rows.iter().enumerate() {
                if let Some(ref tid) = row.tl_id {
                    by_tl_id.entry(tid.clone()).or_default().push(idx);
                } else {
                    by_str_orig
                        .entry(row.original_text.clone())
                        .or_default()
                        .push(idx);
                }
            }
            let mut used_existing = vec![false; existing_rows.len()];
            let mut tl_cursor: HashMap<String, usize> = HashMap::new();
            let mut str_cursor: HashMap<String, usize> = HashMap::new();

            let mut matched_existing: Vec<Option<usize>> = Vec::with_capacity(doc.items.len());
            for item in &doc.items {
                let tl_id = match item.context.translate_id.as_deref() {
                    Some("strings") | None => None,
                    Some(id) => Some(id.to_string()),
                };
                let original_text = item
                    .original
                    .as_ref()
                    .map(|o| o.text.clone())
                    .unwrap_or_default();

                let found = if let Some(ref tid) = tl_id {
                    let cursor = tl_cursor.entry(tid.clone()).or_insert(0);
                    let mut pick = None;
                    if let Some(list) = by_tl_id.get(tid) {
                        while *cursor < list.len() {
                            let idx = list[*cursor];
                            *cursor += 1;
                            if !used_existing[idx] {
                                used_existing[idx] = true;
                                pick = Some(idx);
                                break;
                            }
                        }
                    }
                    pick
                } else {
                    let cursor = str_cursor.entry(original_text.clone()).or_insert(0);
                    let mut pick = None;
                    if let Some(list) = by_str_orig.get(&original_text) {
                        while *cursor < list.len() {
                            let idx = list[*cursor];
                            *cursor += 1;
                            if !used_existing[idx] {
                                used_existing[idx] = true;
                                pick = Some(idx);
                                break;
                            }
                        }
                    }
                    pick
                };
                matched_existing.push(found);
            }

            // Смещаем order_index обновляемых строк во временный отрицательный диапазон,
            // чтобы исключить конфликт UNIQUE(file_id, tl_id, order_index) при сдвиге блоков.
            let needs_reindex = used_existing.iter().any(|used| !used)
                || matched_existing
                    .iter()
                    .enumerate()
                    .any(|(new_ord, opt)| match opt {
                        Some(ex_idx) => existing_rows[*ex_idx].order_index != new_ord as i64,
                        None => false,
                    });
            if needs_reindex {
                for row in &existing_rows {
                    tx.execute(
                        "UPDATE entries SET order_index = ?1 WHERE id = ?2",
                        params![-row.id - 1, row.id],
                    )?;
                }
            }

            // Исчезнувшие с диска строки сохраняем с пометкой и ставим после всех живых строк файла.
            for (ghost_no, (row, _)) in existing_rows
                .iter()
                .zip(&used_existing)
                .filter(|(_, used)| !**used)
                .enumerate()
            {
                tx.execute(
                    "UPDATE entries SET order_index = ?1, missing_on_disk = 1 WHERE id = ?2",
                    params![(doc.items.len() + ghost_no) as i64, row.id],
                )?;
                if !row.missing_on_disk {
                    report.entries_missing += 1;
                }
            }

            let mut restored_from_db = false;
            let mut updated_source_rpy: Option<String> = None;

            for (order_idx, item) in doc.items.iter().enumerate() {
                let order_index = order_idx as i64;
                let tl_id = match item.context.translate_id.as_deref() {
                    Some("strings") | None => None,
                    Some(id) => Some(id.to_string()),
                };
                let original_text = item
                    .original
                    .as_ref()
                    .map(|o| o.text.clone())
                    .unwrap_or_default();
                let existing_entry = matched_existing[order_idx].map(|i| &existing_rows[i]);
                let current_text = match existing_entry {
                    // Блок вернулся (например, tl перегенерирован), но пустой:
                    // берём сохранённый перевод и запишем его при следующем Sync.
                    Some(ex)
                        if ex.missing_on_disk
                            && item.text.trim().is_empty()
                            && !ex.current_text.trim().is_empty() =>
                    {
                        restored_from_db = true;
                        ex.current_text.clone()
                    }
                    _ => item.text.clone(),
                };

                let ctx_match = tl_id
                    .as_deref()
                    .and_then(|id| context.entries.get(id))
                    .or_else(|| {
                        if tl_id.is_none() {
                            context.strings.get(&original_text)
                        } else {
                            None
                        }
                    });

                if updated_source_rpy.is_none() {
                    if let Some(sf) = ctx_match.and_then(|c| c.source_file.as_ref()) {
                        updated_source_rpy = Some(sf.clone());
                    }
                }

                let block_kind = match ctx_match.and_then(|c| c.block_kind.as_deref()) {
                    Some(k) => BlockKind::parse(k),
                    None => match item.kind {
                        ItemKind::Dialogue => BlockKind::Dialogue,
                        ItemKind::Narration => BlockKind::Narration,
                        ItemKind::Choice => BlockKind::Choice,
                        _ => BlockKind::String,
                    },
                };

                let scene_label = ctx_match
                    .and_then(|c| c.scene_label.clone())
                    .or_else(|| tl_id.as_deref().and_then(infer_scene_label_from_tl_id));

                let speaker_tag = item
                    .char_tag
                    .clone()
                    .or_else(|| ctx_match.and_then(|c| c.speaker_tag.clone()));

                let context_json = ctx_match.map(serde_json::to_string).transpose()?;

                let review_status = match existing_entry {
                    Some(ex) if ex.current_text == current_text => {
                        ReviewStatus::parse(&ex.review_status)
                    }
                    _ => {
                        if current_text.trim().is_empty() {
                            ReviewStatus::Untranslated
                        } else {
                            ReviewStatus::Draft
                        }
                    }
                };

                let qa = lint_entry_with_rules(
                    &QaInput {
                        original_text: &original_text,
                        translated_text: &current_text,
                        block_kind,
                        glossary,
                        allow_empty: review_status == ReviewStatus::Untranslated,
                    },
                    &QaRuleContext {
                        file_rel_path: Some(rel_tl),
                        scene_label: scene_label.as_deref(),
                        speaker_tag: speaker_tag.as_deref(),
                        block_kind: Some(block_kind),
                    },
                    rules,
                    &[],
                );
                let qa_json = serde_json::to_string(&qa.issues)?;

                match existing_entry {
                    Some(ex) => {
                        let new_rev = if ex.current_text != current_text {
                            ex.rev + 1
                        } else {
                            ex.rev
                        };
                        tx.execute(
                            "UPDATE entries
                                 SET order_index = ?1,
                                     block_kind = ?2,
                                     scene_label = COALESCE(?3, scene_label),
                                     speaker_tag = COALESCE(?4, speaker_tag),
                                     original_text = ?5,
                                     current_text = ?6,
                                     rev = ?7,
                                     context_json = COALESCE(?8, context_json),
                                     review_status = ?9,
                                     qa_status = ?10,
                                     qa_json = ?11,
                                     missing_on_disk = 0,
                                     updated_at = ?12
                                 WHERE id = ?13",
                            params![
                                order_index,
                                block_kind.as_str(),
                                scene_label,
                                speaker_tag,
                                original_text,
                                current_text,
                                new_rev,
                                context_json,
                                review_status.as_str(),
                                qa.status.as_str(),
                                qa_json,
                                now,
                                ex.id
                            ],
                        )?;
                        report.entries_updated += 1;
                    }
                    None => {
                        tx.execute(
                                "INSERT INTO entries (
                                    file_id, order_index, tl_id, block_kind, scene_label, speaker_tag,
                                    original_text, current_text, rev, context_json, review_status,
                                    qa_status, qa_json, bookmarked, updated_at
                                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, 1, ?9, ?10, ?11, ?12, 0, ?13)",
                                params![
                                    file_id,
                                    order_index,
                                    tl_id,
                                    block_kind.as_str(),
                                    scene_label,
                                    speaker_tag,
                                    original_text,
                                    current_text,
                                    context_json,
                                    review_status.as_str(),
                                    qa.status.as_str(),
                                    qa_json,
                                    now
                                ],
                            )?;
                        report.entries_inserted += 1;
                    }
                }

                if !original_text.trim().is_empty()
                    && !current_text.trim().is_empty()
                    && qa.status != QaStatus::Error
                {
                    let norm = normalize_tm_key(&original_text);
                    if !norm.is_empty() {
                        tx.execute(
                                "INSERT INTO tm_entries (normalized_orig, original_text, translated_text, hits, updated_at)
                                 VALUES (?1, ?2, ?3, 1, ?4)
                                 ON CONFLICT(normalized_orig) DO UPDATE SET
                                     translated_text = excluded.translated_text,
                                     hits = tm_entries.hits + 1,
                                     updated_at = excluded.updated_at",
                                params![norm, original_text, current_text, now],
                            )?;
                    }
                }
            }

            if restored_from_db {
                tx.execute("UPDATE files SET dirty_export = 1 WHERE id = ?1", [file_id])?;
            }

            if let Some(sf) = updated_source_rpy {
                tx.execute(
                    "UPDATE files SET source_rpy_path = ?1 WHERE id = ?2",
                    params![sf, file_id],
                )?;
            }

            tx.commit()?;
            return Ok(());
        }

        // Новый файл в БД.
        let doc = Document::from_text(raw_text, Mode::Translate, parse_opts.clone());

        tx.execute(
                "INSERT INTO files (rel_tl_path, source_rpy_path, disk_sha256, dirty_export, updated_at)
                 VALUES (?1, ?2, ?3, 0, ?4)",
                params![rel_tl, rel_tl, disk_sha, now],
            )?;
        report.files_updated += 1;
        let file_id = tx.last_insert_rowid();

        let mut updated_source_rpy: Option<String> = None;

        for (order_idx, item) in doc.items.iter().enumerate() {
            let order_index = order_idx as i64;
            let tl_id = match item.context.translate_id.as_deref() {
                Some("strings") | None => None,
                Some(id) => Some(id.to_string()),
            };
            let original_text = item
                .original
                .as_ref()
                .map(|o| o.text.clone())
                .unwrap_or_default();
            let current_text = item.text.clone();

            let ctx_match = tl_id
                .as_deref()
                .and_then(|id| context.entries.get(id))
                .or_else(|| {
                    if tl_id.is_none() {
                        context.strings.get(&original_text)
                    } else {
                        None
                    }
                });

            if updated_source_rpy.is_none() {
                if let Some(sf) = ctx_match.and_then(|c| c.source_file.as_ref()) {
                    updated_source_rpy = Some(sf.clone());
                }
            }

            let block_kind = match ctx_match.and_then(|c| c.block_kind.as_deref()) {
                Some(k) => BlockKind::parse(k),
                None => match item.kind {
                    ItemKind::Dialogue => BlockKind::Dialogue,
                    ItemKind::Narration => BlockKind::Narration,
                    ItemKind::Choice => BlockKind::Choice,
                    _ => BlockKind::String,
                },
            };

            let scene_label = ctx_match
                .and_then(|c| c.scene_label.clone())
                .or_else(|| tl_id.as_deref().and_then(infer_scene_label_from_tl_id));

            let speaker_tag = item
                .char_tag
                .clone()
                .or_else(|| ctx_match.and_then(|c| c.speaker_tag.clone()));

            let context_json = ctx_match.map(serde_json::to_string).transpose()?;

            let review_status = if current_text.trim().is_empty() {
                ReviewStatus::Untranslated
            } else {
                ReviewStatus::Draft
            };

            let qa = lint_entry_with_rules(
                &QaInput {
                    original_text: &original_text,
                    translated_text: &current_text,
                    block_kind,
                    glossary,
                    allow_empty: review_status == ReviewStatus::Untranslated,
                },
                &QaRuleContext {
                    file_rel_path: Some(rel_tl),
                    scene_label: scene_label.as_deref(),
                    speaker_tag: speaker_tag.as_deref(),
                    block_kind: Some(block_kind),
                },
                rules,
                &[],
            );
            let qa_json = serde_json::to_string(&qa.issues)?;

            tx.execute(
                "INSERT INTO entries (
                        file_id, order_index, tl_id, block_kind, scene_label, speaker_tag,
                        original_text, current_text, rev, context_json, review_status,
                        qa_status, qa_json, bookmarked, updated_at
                     ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, 1, ?9, ?10, ?11, ?12, 0, ?13)",
                params![
                    file_id,
                    order_index,
                    tl_id,
                    block_kind.as_str(),
                    scene_label,
                    speaker_tag,
                    original_text,
                    current_text,
                    context_json,
                    review_status.as_str(),
                    qa.status.as_str(),
                    qa_json,
                    now
                ],
            )?;
            report.entries_inserted += 1;

            if !original_text.trim().is_empty()
                && !current_text.trim().is_empty()
                && qa.status != QaStatus::Error
            {
                let norm = normalize_tm_key(&original_text);
                if !norm.is_empty() {
                    tx.execute(
                            "INSERT INTO tm_entries (normalized_orig, original_text, translated_text, hits, updated_at)
                             VALUES (?1, ?2, ?3, 1, ?4)
                             ON CONFLICT(normalized_orig) DO UPDATE SET
                                 translated_text = excluded.translated_text,
                                 hits = tm_entries.hits + 1,
                                 updated_at = excluded.updated_at",
                            params![norm, original_text, current_text, now],
                        )?;
                }
            }
        }

        if let Some(sf) = updated_source_rpy {
            tx.execute(
                "UPDATE files SET source_rpy_path = ?1 WHERE id = ?2",
                params![sf, file_id],
            )?;
        }

        tx.commit()?;
        Ok(())
    }
}
