//! Запуск sidecar-декомпилятора unrpyc (RETR_ARCH §2.1).
//!
//! Бинарник собирается PyInstaller'ом из `sidecar/unrpyc/retr_unrpyc.py`
//! и подключается через `bundle.externalBin` (`src-tauri/sidecar/retr-unrpyc`).
//! Запуск — из Rust-бэкенда через `tokio::process` (webview процесса не видит).
//!
//! Протокол: `retr-unrpyc --json --clobber <file1.rpyc> [<file2.rpyc> ...]`;
//! stdout — по одной JSON-строке на файл:
//! `{"file", "status": "ok"|"skipped"|"error"|"bad_header", "error"?, "out"?}`.
//! stderr логируется через tracing.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, BufReader};
use tokio::process::Command;
use tokio_util::sync::CancellationToken;

use crate::error::AppError;

/// Таймаут на один файл.
pub const FILE_TIMEOUT: Duration = Duration::from_secs(60);

/// Базовое имя бинарника (externalBin в tauri.conf.json).
pub const SIDECAR_BASE: &str = "retr-unrpyc";

/// Переменная окружения для переопределения пути (тесты/dev).
pub const ENV_OVERRIDE: &str = "RETR_UNRPYC_BIN";

/// Маркер заглушки, которую создаёт `build.rs`, когда реальный бинарник ещё не
/// собран (dev/CI без PyInstaller). Такая «бинарь» считается недоступной.
pub const STUB_MARKER: &str = "retr sidecar stub";

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Одна строка протокола sidecar.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SidecarLine {
    pub file: String,
    /// ok | skipped | error | bad_header
    pub status: String,
    pub error: Option<String>,
    pub out: Option<String>,
}

/// Расширенная строка протокола `--generate-tl` / `--extract-context`.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TlSidecarLine {
    pub file: String,
    pub status: String,
    pub error: Option<String>,
    pub out: Option<String>,
    #[serde(default)]
    pub dialogues_total: usize,
    #[serde(default)]
    pub strings_total: usize,
    #[serde(default)]
    pub dialogues_added: usize,
    #[serde(default)]
    pub strings_added: usize,
}

impl TlSidecarLine {
    pub fn is_ok(&self) -> bool {
        self.status == "ok"
    }

    pub fn is_skipped(&self) -> bool {
        self.status == "skipped"
    }
}

/// Элемент JSON-манифеста `--files-manifest` для передачи смешанных корней (`game/` + `.retr/cache/unpacked/`).
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TlManifestItem {
    pub rel: String,
    pub path: String,
}

impl SidecarLine {
    pub fn is_ok(&self) -> bool {
        self.status == "ok"
    }

    pub fn is_skipped(&self) -> bool {
        self.status == "skipped"
    }
}

fn target_triple() -> &'static str {
    // Устанавливается tauri-build (cargo:rustc-env=TAURI_ENV_TARGET_TRIPLE).
    env!("TAURI_ENV_TARGET_TRIPLE")
}

fn binary_names() -> Vec<String> {
    let triple = target_triple();
    let ext = if cfg!(windows) { ".exe" } else { "" };
    vec![
        format!("{SIDECAR_BASE}-{triple}{ext}"), // бандл/дистрибутив
        format!("{SIDECAR_BASE}{ext}"),          // tauri-build копирует без тройки в target/
    ]
}

fn is_stub(path: &Path) -> bool {
    match std::fs::File::open(path) {
        Ok(mut f) => {
            let mut head = [0u8; 64];
            let n = std::io::Read::read(&mut f, &mut head).unwrap_or(0);
            let s = String::from_utf8_lossy(&head[..n]);
            s.contains(STUB_MARKER) || s.contains("rpyedit sidecar stub")
        }
        Err(_) => false,
    }
}

fn usable(path: PathBuf) -> Option<PathBuf> {
    if path.is_file() && !is_stub(&path) {
        Some(path)
    } else {
        None
    }
}

/// Ищет бинарник unrpyc: override из окружения → рядом с exe →
/// `src-tauri/sidecar/` (dev-сборка из исходников) → `target/{debug,release}`.
pub fn resolve_unrpyc_bin() -> Option<PathBuf> {
    if let Ok(p) = std::env::var(ENV_OVERRIDE) {
        let path = PathBuf::from(p);
        return usable(path);
    }

    let mut dirs: Vec<PathBuf> = Vec::new();
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            dirs.push(dir.to_path_buf());
        }
    }
    if let Some(dir) = option_env!("CARGO_MANIFEST_DIR") {
        dirs.push(PathBuf::from(dir).join("sidecar"));
    }
    // Доп. кандидат: рядом с target/ (полезно в `cargo test`, где exe в deps/).
    if let Some(dir) = option_env!("CARGO_MANIFEST_DIR") {
        let p = PathBuf::from(dir);
        if let Some(parent) = p.parent() {
            dirs.push(parent.join("target").join("debug"));
            dirs.push(parent.join("target").join("release"));
        }
    }

    for dir in dirs {
        for name in binary_names() {
            if let Some(found) = usable(dir.join(&name)) {
                return Some(found);
            }
        }
    }
    None
}

pub fn unrpyc_available() -> bool {
    resolve_unrpyc_bin().is_some()
}

/// Разбирает stdout sidecar: ищет JSON-строку со статусом для `rpyc`.
pub fn parse_sidecar_stdout(stdout: &str, rpyc: &Path) -> Result<SidecarLine, AppError> {
    let mut last: Option<SidecarLine> = None;
    for line in stdout.lines() {
        let line = line.trim();
        if !line.starts_with('{') {
            continue;
        }
        let Ok(parsed) = serde_json::from_str::<SidecarLine>(line) else {
            continue;
        };
        if Path::new(&parsed.file) == rpyc {
            return Ok(parsed);
        }
        last = Some(parsed);
    }
    match last {
        Some(line) => Ok(line),
        None => Err(AppError::Sidecar(format!(
            "sidecar не вернул статус для {}",
            rpyc.display()
        ))),
    }
}

fn spawn_sidecar(bin: &Path, rpyc_files: &[PathBuf]) -> Result<tokio::process::Child, AppError> {
    let mut cmd = Command::new(bin);
    cmd.arg("--json")
        .arg("--clobber")
        .args(rpyc_files)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);

    cmd.spawn().map_err(|e| {
        AppError::Sidecar(format!(
            "не удалось запустить sidecar {}: {e}",
            bin.display()
        ))
    })
}

fn canonical_key(path: &Path) -> PathBuf {
    std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
}

/// Декомпилирует пачку `.rpyc` за один запуск sidecar-процесса (без повторной
/// распаковки PyInstaller `--onefile` на каждый файл). Стримит JSON-строки по
/// мере готовности через `on_line`.
pub async fn decompile_batch<F>(
    bin: &Path,
    rpyc_files: &[PathBuf],
    per_file_timeout: Duration,
    mut on_line: F,
) -> Result<Vec<(PathBuf, Result<SidecarLine, AppError>)>, AppError>
where
    F: FnMut(&Path, &Result<SidecarLine, AppError>),
{
    if rpyc_files.is_empty() {
        return Ok(Vec::new());
    }

    let mut child = spawn_sidecar(bin, rpyc_files)?;
    let stdout = child.stdout.take().expect("stdout piped");
    let mut stderr = child.stderr.take().expect("stderr piped");

    let expected_keys: Vec<(PathBuf, PathBuf)> = rpyc_files
        .iter()
        .map(|p| (p.clone(), canonical_key(p)))
        .collect();
    let mut seen: HashSet<usize> = HashSet::with_capacity(rpyc_files.len());
    let mut results: Vec<(PathBuf, Result<SidecarLine, AppError>)> =
        Vec::with_capacity(rpyc_files.len());

    let batch_timeout = per_file_timeout.saturating_mul(rpyc_files.len() as u32);

    let run = async {
        let mut lines = BufReader::new(stdout).lines();
        let mut stderr_buf = Vec::new();
        let stderr_fut = stderr.read_to_end(&mut stderr_buf);
        let stdout_fut = async {
            while let Ok(Some(raw)) = lines.next_line().await {
                let trimmed = raw.trim();
                if !trimmed.starts_with('{') {
                    continue;
                }
                let Ok(parsed) = serde_json::from_str::<SidecarLine>(trimmed) else {
                    continue;
                };
                let parsed_path = Path::new(&parsed.file);
                let parsed_canon = canonical_key(parsed_path);
                let matched_idx = expected_keys
                    .iter()
                    .enumerate()
                    .find(|(idx, (orig, canon))| {
                        !seen.contains(idx) && (orig == parsed_path || canon == &parsed_canon)
                    })
                    .or_else(|| {
                        expected_keys
                            .iter()
                            .enumerate()
                            .find(|(idx, _)| !seen.contains(idx))
                    })
                    .map(|(idx, _)| idx);

                if let Some(idx) = matched_idx {
                    seen.insert(idx);
                    let orig_path = expected_keys[idx].0.clone();
                    let outcome = Ok(parsed);
                    on_line(&orig_path, &outcome);
                    results.push((orig_path, outcome));
                }
            }
        };

        let (_, stderr_res, status_res) = tokio::join!(stdout_fut, stderr_fut, child.wait());
        (stderr_buf, stderr_res, status_res)
    };

    match tokio::time::timeout(batch_timeout, run).await {
        Err(_) => {
            // Заполняем оставшиеся файлы ошибкой таймаута (child убьётся на drop).
            for (idx, (orig_path, _)) in expected_keys.iter().enumerate() {
                if !seen.contains(&idx) {
                    let err = Err(AppError::Sidecar(format!(
                        "таймаут sidecar ({} с) для {}",
                        batch_timeout.as_secs(),
                        orig_path.display()
                    )));
                    on_line(orig_path, &err);
                    results.push((orig_path.clone(), err));
                }
            }
        }
        Ok((stderr_buf, _stderr_res, status_res)) => {
            let stderr_text = String::from_utf8_lossy(&stderr_buf);
            if !stderr_text.trim().is_empty() {
                tracing::debug!("unrpyc stderr: {}", stderr_text.trim());
            }
            let status_code = status_res.ok().and_then(|s| s.code());
            for (idx, (orig_path, _)) in expected_keys.iter().enumerate() {
                if !seen.contains(&idx) {
                    let err = Err(AppError::Sidecar(format!(
                        "sidecar не вернул статус (код {status_code:?}) для {}",
                        orig_path.display()
                    )));
                    on_line(orig_path, &err);
                    results.push((orig_path.clone(), err));
                }
            }
        }
    }

    Ok(results)
}

/// Декомпилирует один `.rpyc` через sidecar. Таймаут — [`FILE_TIMEOUT`];
/// при отмене/таймауте процесс убивается (`kill_on_drop`).
pub async fn decompile_file(
    bin: &Path,
    rpyc: &Path,
    timeout: Duration,
) -> Result<SidecarLine, AppError> {
    let mut results = decompile_batch(bin, &[rpyc.to_path_buf()], timeout, |_, _| {}).await?;
    match results.pop() {
        Some((_, res)) => res,
        None => Err(AppError::Sidecar(format!(
            "sidecar не вернул статус для {}",
            rpyc.display()
        ))),
    }
}

/// Запускает `retr-unrpyc --generate-tl <lang>` (и/или `--extract-context`) по JSON-манифесту
/// в одном процессе (единая дедупликация `tl_id` и `strings` по всему проекту, обход лимита
/// командной строки Windows).
#[allow(clippy::too_many_arguments)]
pub async fn generate_tl_manifest<F>(
    bin: &Path,
    lang: &str,
    out_dir: Option<&Path>,
    context_out: Option<&Path>,
    manifest_path: &Path,
    timeout: Duration,
    cancel: &CancellationToken,
    mut on_line: F,
) -> Result<Vec<TlSidecarLine>, AppError>
where
    F: FnMut(&TlSidecarLine),
{
    let mut cmd = Command::new(bin);
    cmd.arg("--json");
    if let Some(out) = out_dir {
        cmd.arg("--generate-tl").arg(lang).arg("--out").arg(out);
        if let Some(ctx) = context_out {
            cmd.arg("--context-out").arg(ctx);
        }
    } else if let Some(ctx) = context_out {
        cmd.arg("--extract-context")
            .arg(ctx)
            .arg("--lang")
            .arg(lang);
    } else {
        return Err(AppError::Sidecar(
            "generate_tl_manifest требует out_dir или context_out".to_string(),
        ));
    }
    cmd.arg("--files-manifest")
        .arg(manifest_path)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);

    let mut child = cmd.spawn().map_err(|e| {
        AppError::Sidecar(format!(
            "не удалось запустить sidecar {}: {e}",
            bin.display()
        ))
    })?;
    let stdout = child.stdout.take().expect("stdout piped");
    let mut stderr = child.stderr.take().expect("stderr piped");

    let mut results = Vec::new();
    let run = async {
        let mut lines = BufReader::new(stdout).lines();
        let mut stderr_buf = Vec::new();
        let stderr_fut = stderr.read_to_end(&mut stderr_buf);
        let stdout_fut = async {
            while let Ok(Some(raw)) = lines.next_line().await {
                let trimmed = raw.trim();
                if !trimmed.starts_with('{') {
                    continue;
                }
                if let Ok(parsed) = serde_json::from_str::<TlSidecarLine>(trimmed) {
                    on_line(&parsed);
                    results.push(parsed);
                }
            }
        };
        let (_, _, status_res) = tokio::join!(stdout_fut, stderr_fut, child.wait());
        (stderr_buf, status_res)
    };

    let timed = tokio::select! {
        biased;
        _ = cancel.cancelled() => {
            return Err(AppError::Cancelled("cancelled".to_string()));
        }
        res = tokio::time::timeout(timeout, run) => res,
    };

    match timed {
        Err(_) => Err(AppError::Sidecar(format!(
            "таймаут генерации tl ({} с)",
            timeout.as_secs()
        ))),
        Ok((stderr_buf, status_res)) => {
            let stderr_text = String::from_utf8_lossy(&stderr_buf);
            if !stderr_text.trim().is_empty() {
                tracing::debug!("retr-unrpyc --generate-tl stderr: {}", stderr_text.trim());
            }
            if results.is_empty() {
                let code = status_res.ok().and_then(|s| s.code());
                if code != Some(0) {
                    return Err(AppError::Sidecar(format!(
                        "retr-unrpyc --generate-tl завершился с кодом {code:?}: {}",
                        stderr_text.trim()
                    )));
                }
            }
            Ok(results)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_finds_matching_line() {
        let stdout = r#"
            some noise
            {"file": "a.rpyc", "status": "ok", "error": null, "out": null}
            {"file": "b.rpyc", "status": "error", "error": "boom", "out": null}
        "#;
        let line = parse_sidecar_stdout(stdout, Path::new("b.rpyc")).unwrap();
        assert_eq!(line.status, "error");
        assert_eq!(line.error.as_deref(), Some("boom"));
    }

    #[test]
    fn parse_falls_back_to_last_line() {
        let stdout = r#"{"file": "x.rpyc", "status": "ok", "error": null, "out": null}"#;
        let line = parse_sidecar_stdout(stdout, Path::new("other.rpyc")).unwrap();
        assert!(line.is_ok());
    }

    #[test]
    fn parse_no_lines_is_error() {
        let err = parse_sidecar_stdout("no json here", Path::new("a.rpyc")).unwrap_err();
        assert!(matches!(err, AppError::Sidecar(_)));
    }
}
