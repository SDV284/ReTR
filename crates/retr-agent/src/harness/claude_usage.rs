//! Лимиты подписки Claude Code управляющим запросом `get_usage`: CLI отвечает сам,
//! без обращения к модели.

use std::collections::HashMap;
use std::path::Path;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use serde_json::Value;

use super::{claude_control, parse_rfc3339_utc_secs, HarnessProfile, QuotaWindow};

const TTL: Duration = Duration::from_secs(45);

type Cache = HashMap<String, (Instant, Vec<QuotaWindow>)>;

fn cache() -> &'static Mutex<Cache> {
    static CACHE: OnceLock<Mutex<Cache>> = OnceLock::new();
    CACHE.get_or_init(Default::default)
}

pub(super) fn forget(profile_id: &str) {
    if let Ok(mut map) = cache().lock() {
        map.remove(profile_id);
    }
}

/// `None`, если CLI не ответил, не знает такого запроса или у аккаунта нет лимитов подписки.
pub(super) async fn fetch(bin: &Path, profile: &HarnessProfile) -> Option<Vec<QuotaWindow>> {
    if let Some((at, windows)) = cache().lock().ok()?.get(&profile.id) {
        if at.elapsed() < TTL {
            return Some(windows.clone());
        }
    }
    let usage = serde_json::json!({ "subtype": "get_usage", "skip_behaviors": true });
    let windows = parse_usage(&claude_control(bin, profile, usage).await?);
    if windows.is_empty() {
        return None;
    }
    if let Ok(mut map) = cache().lock() {
        map.insert(profile.id.clone(), (Instant::now(), windows.clone()));
    }
    Some(windows)
}

fn parse_usage(reply: &Value) -> Vec<QuotaWindow> {
    let limits = &reply["rate_limits"];
    let window = |v: &Value, label: String| {
        Some(QuotaWindow {
            label,
            used_percent: Some(v["utilization"].as_f64()?.clamp(0.0, 100.0)),
            resets_at: v["resets_at"].as_str().and_then(parse_rfc3339_utc_secs),
            detail: None,
        })
    };
    let mut out: Vec<QuotaWindow> = [("five_hour", "5ч"), ("seven_day", "7д")]
        .into_iter()
        .filter_map(|(key, label)| window(&limits[key], label.to_string()))
        .collect();
    let scoped = limits["model_scoped"].as_array().into_iter().flatten();
    out.extend(scoped.filter_map(|v| {
        let name = v["display_name"].as_str()?;
        window(v, format!("Неделя, {name}"))
    }));
    // Старый вид тех же недельных лимитов, без списка по моделям.
    if limits["model_scoped"].is_null() {
        for (key, name) in [("seven_day_opus", "Opus"), ("seven_day_sonnet", "Sonnet")] {
            out.extend(window(&limits[key], format!("Неделя, {name}")));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn usage_reply_becomes_windows() {
        let w = parse_usage(&json!({
            "rate_limits_available": true,
            "rate_limits": {
                "five_hour": { "utilization": 75, "resets_at": "2026-12-25T22:40:00Z" },
                "seven_day": { "utilization": 15.5, "resets_at": "2027-01-01T08:00:00.123+00:00" },
                "seven_day_opus": { "utilization": 9, "resets_at": null },
                "model_scoped": [
                    { "display_name": "Opus", "utilization": 3, "resets_at": null },
                    { "display_name": "Sonnet", "utilization": null, "resets_at": null }
                ]
            }
        }));
        let short: Vec<_> = w
            .iter()
            .map(|w| (w.label.as_str(), w.used_percent, w.resets_at))
            .collect();
        assert_eq!(
            short,
            [
                ("5ч", Some(75.0), Some(1_798_238_400)),
                ("7д", Some(15.5), Some(1_798_790_400)),
                ("Неделя, Opus", Some(3.0), None),
            ]
        );
    }

    #[test]
    fn accounts_without_plan_limits_have_no_windows() {
        let reply = json!({ "rate_limits_available": false, "rate_limits": null });
        assert!(parse_usage(&reply).is_empty());
    }
}
