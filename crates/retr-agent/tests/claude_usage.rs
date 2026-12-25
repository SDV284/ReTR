//! Optional real CLI check: `claude -p "/usage"` answers without the model, so it costs nothing.
//! Set RETR_LIVE_PROFILES to the `harness-profiles` directory.
use retr_agent::harness::{
    fetch_harness_quotas, set_harness_profiles_base_dir, HarnessKind, HarnessProfile,
};

#[tokio::test]
#[ignore = "requires a signed-in Claude Code profile, makes no model request"]
async fn claude_reports_limits_with_percentages() {
    let base = std::env::var("RETR_LIVE_PROFILES").expect("RETR_LIVE_PROFILES");
    set_harness_profiles_base_dir(base.into());
    let profile = HarnessProfile::from_kind(HarnessKind::ClaudeCode, "claude_code", "Test");
    let quotas = fetch_harness_quotas(&[profile]).await;
    let windows = &quotas.first().expect("лимиты не пришли").windows;
    for w in windows {
        println!("WINDOW {w:?}");
    }
    assert!(!windows.is_empty());
}
