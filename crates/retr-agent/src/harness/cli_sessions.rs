//! Файлы сессий, которые внешние CLI хранят у себя в профиле ReTR.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use serde_json::Value;

use super::{
    agy_profile_app_data_dir, build_profile_cli_command, harness_profile_dir,
    resolve_harness_binary, HarnessKind, HarnessProfile,
};

/// Номер сессии попадает в пути и аргументы, поэтому ничего, кроме обычных символов, в нём не ждём.
fn is_plain_id(id: &str) -> bool {
    !id.is_empty()
        && !id.starts_with('-')
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

/// Удаляет сессию CLI из профиля. Где у программы есть своя команда, пользуемся ею.
pub async fn delete_cli_session(profile: &HarnessProfile, id: &str) {
    if !is_plain_id(id) {
        return;
    }
    let dir = harness_profile_dir(&profile.id);
    let args: &[&str] = match profile.resolved_kind() {
        HarnessKind::Codex => &["delete", "--force"],
        HarnessKind::Opencode => &["session", "delete"],
        HarnessKind::ClaudeCode => {
            for project in subdirs(&dir.join("projects")) {
                let _ = fs::remove_file(project.join(format!("{id}.jsonl")));
                let _ = fs::remove_dir_all(project.join(id));
                // Каталог чата остаётся пустым; если в нём есть что-то ещё, удаление не сработает.
                let _ = fs::remove_dir(project);
            }
            return;
        }
        HarnessKind::Pi => {
            if let Some(file) = pi_session_file(&dir, id) {
                let _ = fs::remove_file(file);
            }
            return;
        }
        HarnessKind::Antigravity => {
            let data = agy_profile_app_data_dir(&dir);
            for ext in ["db", "db-wal", "db-shm"] {
                let _ = fs::remove_file(data.join("conversations").join(format!("{id}.{ext}")));
            }
            let _ = fs::remove_dir_all(data.join("brain").join(id));
            let _ = fs::remove_file(data.join("annotations").join(format!("{id}.pbtxt")));
            return;
        }
    };
    let Some(bin) = resolve_harness_binary(profile) else {
        return;
    };
    let args: Vec<String> = args
        .iter()
        .copied()
        .chain([id])
        .map(ToString::to_string)
        .collect();
    let mut cmd = build_profile_cli_command(&bin, profile, &args);
    cmd.stdin(Stdio::null());
    let done = tokio::time::timeout(Duration::from_secs(30), cmd.output()).await;
    if !matches!(&done, Ok(Ok(out)) if out.status.success()) {
        tracing::warn!(profile = %profile.id, "could not delete a CLI session");
    }
}

fn subdirs(dir: &Path) -> Vec<PathBuf> {
    fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_dir())
        .collect()
}

/// Файл сессии pi: `<время>_<номер>.jsonl`.
fn pi_session_file(profile_dir: &Path, id: &str) -> Option<PathBuf> {
    let suffix = format!("_{id}.jsonl");
    fs::read_dir(profile_dir.join("sessions"))
        .ok()?
        .flatten()
        .map(|e| e.path())
        .find(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.ends_with(&suffix))
        })
}

pub(super) fn same_dir(a: &str, b: &str) -> bool {
    let norm = |s: &str| s.replace('\\', "/").trim_end_matches('/').to_lowercase();
    norm(a) == norm(b)
}

/// Продолжит ли pi эту сессию. Если её нет или она велась в другой папке, pi молча начнёт
/// пустую с тем же номером, и модель забудет весь разговор.
pub(super) fn pi_session_exists(profile: &HarnessProfile, id: &str, cwd: &Path) -> bool {
    let header = pi_session_file(&harness_profile_dir(&profile.id), id)
        .and_then(|file| fs::read_to_string(file).ok())
        .and_then(|text| serde_json::from_str::<Value>(text.lines().next()?).ok());
    header.is_some_and(|h| {
        h["cwd"]
            .as_str()
            .is_some_and(|dir| same_dir(dir, &cwd.to_string_lossy()))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_plain_ids_reach_paths_and_arguments() {
        for id in ["01a2aef2-abda-7413", "ses_d38577a91ffe", "retr-pi-7"] {
            assert!(is_plain_id(id), "{id}");
        }
        for id in ["", "..", "../x", "a/b", "a\\b", "--force", "a b"] {
            assert!(!is_plain_id(id), "{id}");
        }
    }

    #[tokio::test]
    async fn deleting_a_session_leaves_the_others() {
        let id = format!("cli-delete-test-{}", std::process::id());
        let dir = harness_profile_dir(&id);
        let touch = |p: PathBuf| {
            fs::create_dir_all(p.parent().unwrap()).unwrap();
            fs::write(&p, "{}").unwrap();
            p
        };

        let claude = HarnessProfile::from_kind(HarnessKind::ClaudeCode, &id, "T");
        let gone = touch(dir.join("projects/a/one.jsonl"));
        let kept = touch(dir.join("projects/b/two.jsonl"));
        delete_cli_session(&claude, "one").await;
        assert!(!gone.parent().unwrap().exists() && kept.exists());

        let agy = HarnessProfile::from_kind(HarnessKind::Antigravity, &id, "T");
        let data = agy_profile_app_data_dir(&dir);
        let gone = touch(data.join("conversations/one.db"));
        let brain = touch(data.join("brain/one/plan.md"));
        let kept = touch(data.join("conversations/two.db"));
        delete_cli_session(&agy, "one").await;
        delete_cli_session(&agy, "..").await;
        assert!(!gone.exists() && !brain.exists() && kept.exists());

        let pi = HarnessProfile::from_kind(HarnessKind::Pi, &id, "T");
        let file = dir.join("sessions/2026_one.jsonl");
        touch(file.clone());
        fs::write(
            &file,
            "{\"type\":\"session\",\"cwd\":\"C:\\\\Game\\\\s\"}\n{}",
        )
        .unwrap();
        assert!(pi_session_exists(&pi, "one", Path::new("c:/game/s")));
        assert!(!pi_session_exists(&pi, "one", Path::new("c:/moved/s")));
        assert!(!pi_session_exists(&pi, "two", Path::new("c:/game/s")));
        delete_cli_session(&pi, "one").await;
        assert!(!file.exists());

        let _ = fs::remove_dir_all(dir);
    }
}
