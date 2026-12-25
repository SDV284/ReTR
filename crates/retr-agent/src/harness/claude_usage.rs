//! Лимиты подписки Claude Code из его команды `/usage`: она отвечает сама, без обращения к модели.

use std::collections::HashMap;
use std::path::Path;
use std::process::Stdio;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use chrono::{DateTime, Datelike, Local, NaiveDate, NaiveTime, TimeZone};
use serde_json::Value;

use super::{build_profile_cli_command, probe_cli_version, HarnessProfile, QuotaWindow};

/// С этой версии проверено, что `/usage` работает без интерфейса. Более старая могла бы
/// отправить её модели как обычный вопрос и потратить лимит.
const MIN_VERSION: [u32; 3] = [2, 1, 358];
const TTL: Duration = Duration::from_secs(45);

#[derive(Clone)]
enum Cached {
    Windows(Instant, Vec<QuotaWindow>),
    /// `/usage` на этой установке не работает, больше не спрашиваем.
    Unsupported,
}

fn cache() -> &'static Mutex<HashMap<String, Cached>> {
    static CACHE: OnceLock<Mutex<HashMap<String, Cached>>> = OnceLock::new();
    CACHE.get_or_init(Default::default)
}

pub(super) fn forget(profile_id: &str) {
    if let Ok(mut map) = cache().lock() {
        map.remove(profile_id);
    }
}

pub(super) async fn fetch(bin: &Path, profile: &HarnessProfile) -> Option<Vec<QuotaWindow>> {
    let known = cache().lock().ok()?.get(&profile.id).cloned();
    match known {
        Some(Cached::Unsupported) => return None,
        Some(Cached::Windows(at, w)) if at.elapsed() < TTL => return Some(w),
        _ => {}
    }
    let version = probe_cli_version(bin).await?;
    let found = if supports_usage(&version) {
        query(bin, profile).await?
    } else {
        Cached::Unsupported
    };
    if let Ok(mut map) = cache().lock() {
        map.insert(profile.id.clone(), found.clone());
    }
    match found {
        Cached::Windows(_, w) => Some(w),
        Cached::Unsupported => None,
    }
}

async fn query(bin: &Path, profile: &HarnessProfile) -> Option<Cached> {
    let args = [
        "-p",
        "/usage",
        "--output-format",
        "json",
        "--no-session-persistence",
        "--strict-mcp-config",
        "--tools",
        "",
        // Если команда всё же уйдёт модели, пусть это будет самая дешёвая.
        "--model",
        "haiku",
        "--max-budget-usd",
        "0.01",
    ]
    .map(String::from);
    let mut cmd = build_profile_cli_command(bin, profile, &args);
    cmd.stdin(Stdio::null()).kill_on_drop(true);
    let out = tokio::time::timeout(Duration::from_secs(10), cmd.output())
        .await
        .ok()?
        .ok()?;
    let reply: Value = serde_json::from_slice(&out.stdout).ok()?;
    if reply["num_turns"].as_i64() != Some(0) {
        return Some(Cached::Unsupported);
    }
    let windows = parse_usage(reply["result"].as_str()?, Local::now());
    (!windows.is_empty()).then(|| Cached::Windows(Instant::now(), windows))
}

fn supports_usage(version: &str) -> bool {
    let parts: Vec<u32> = version
        .split(['.', '-', ' '])
        .take(3)
        .map_while(|p| p.parse().ok())
        .collect();
    parts.len() == 3 && parts.as_slice() >= MIN_VERSION.as_slice()
}

/// `Current session: 75% used · 3h 18m of 5h · resets Dec 26, 12:40am (Europe/Kyiv)`
fn parse_usage(text: &str, now: DateTime<Local>) -> Vec<QuotaWindow> {
    text.lines()
        .filter_map(|line| {
            let (name, rest) = line.trim().split_once(':')?;
            let label = match name {
                "Current session" => "5ч".to_string(),
                "Current week (all models)" | "Current week" => "7д".to_string(),
                other => {
                    let model = other.strip_prefix("Current week (")?.strip_suffix(')')?;
                    format!("Неделя, {model}")
                }
            };
            let used: f64 = rest.split_once("% used")?.0.trim().parse().ok()?;
            Some(QuotaWindow {
                label,
                used_percent: Some(used.clamp(0.0, 100.0)),
                resets_at: rest
                    .split_once("resets ")
                    .and_then(|(_, when)| parse_reset(when, now)),
                detail: None,
            })
        })
        .collect()
}

/// `Dec 26, 12:40am (Europe/Kyiv)`, `Dec 31, 10am` или только время, если это сегодня.
fn parse_reset(when: &str, now: DateTime<Local>) -> Option<i64> {
    let when = when.split('(').next()?.trim();
    let (date, time) = match when.rsplit_once(", ") {
        Some((d, t)) => (Some(d), t),
        None => (None, when),
    };
    let (clock, half) = time.split_at(time.len().checked_sub(2)?);
    let clock = if clock.contains(':') {
        clock.to_string()
    } else {
        format!("{clock}:00")
    };
    let time = NaiveTime::parse_from_str(&format!("{clock} {half}"), "%I:%M %p").ok()?;
    let today = now.date_naive();
    let day = match date {
        None => today,
        Some(d) => {
            let of_year = |y: i32| NaiveDate::parse_from_str(&format!("{d} {y}"), "%b %d %Y").ok();
            // В конце декабря сброс может быть уже в январе.
            of_year(today.year())
                .filter(|d| *d >= today)
                .or_else(|| of_year(today.year() + 1))?
        }
    };
    Some(
        Local
            .from_local_datetime(&day.and_time(time))
            .earliest()?
            .timestamp(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn usage_text_becomes_windows_with_local_reset_time() {
        let now = Local.with_ymd_and_hms(2026, 12, 25, 22, 58, 0).unwrap();
        let text = "You are currently using your subscription\n\n\
            Current session: 75% used · 3h 18m of 5h · resets Dec 26, 12:40am (Europe/Kyiv)\n\
            Current week (all models): 15% used · day 2 of 7 · resets Jan 1, 10am (Europe/Kyiv)\n\
            Current week (Opus): 3% used\n\n\
            Last 24h · 5 requests\n  76%  Turn off retr when you don't need it\n";
        let w = parse_usage(text, now);
        let at = |y, m, d, h, min| {
            Some(
                Local
                    .with_ymd_and_hms(y, m, d, h, min, 0)
                    .unwrap()
                    .timestamp(),
            )
        };
        assert_eq!(w.len(), 3);
        assert_eq!((w[0].label.as_str(), w[0].used_percent), ("5ч", Some(75.0)));
        assert_eq!(w[0].resets_at, at(2026, 12, 26, 0, 40));
        assert_eq!((w[1].label.as_str(), w[1].used_percent), ("7д", Some(15.0)));
        assert_eq!(w[1].resets_at, at(2027, 1, 1, 10, 0));
        assert_eq!(
            (w[2].label.as_str(), w[2].resets_at),
            ("Неделя, Opus", None)
        );
    }

    #[test]
    fn old_versions_are_never_asked() {
        assert!(supports_usage("2.1.358"));
        assert!(supports_usage("2.2.0"));
        assert!(supports_usage("3.0.1-beta"));
        for v in ["2.1.357", "1.9.999", "2.1", "", "unknown"] {
            assert!(!supports_usage(v), "{v}");
        }
    }
}
