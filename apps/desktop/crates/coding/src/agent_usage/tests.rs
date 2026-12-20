use super::*;

/// The fixed profile id the single-login fixtures run on (every
/// [`usage_dir`] carries it for both agents, the last used login).
const MAIN: &str = "0000beef";

/// A signed-in, usage-eligible probe of `id`, as the doctor would record it.
fn probe(id: &str) -> crate::doctor::ProfileProbe {
    crate::doctor::ProfileProbe {
        id: id.to_string(),
        account: crate::agent_accounts::AgentAccount {
            signed_in: true,
            ..crate::agent_accounts::AgentAccount::default()
        },
        usage_eligible: true,
    }
}

/// The modern `limits[]` body: every window it lists, in report order,
/// plus the enabled credits pool. EXP-688: an inactive window is kept —
/// at 0% when it reports no utilization at all.
#[test]
fn claude_limits_body_parses_into_the_locked_windows() {
    let body = r#"{
            "limits": [
                {"kind": "session", "group": "session", "percent": 42, "severity": "ok", "resets_at": "2026-08-28T14:00:00.000Z", "scope": null, "is_active": true},
                {"kind": "weekly_all", "group": "weekly", "percent": 61.4, "severity": "warning", "resets_at": "2026-09-01T00:00:00.000Z", "scope": null, "is_active": true},
                {"kind": "weekly_scoped", "group": "weekly", "percent": 12, "severity": "ok", "resets_at": null, "scope": {"model": {"display_name": "Fable"}}, "is_active": true},
                {"kind": "weekly_scoped", "group": "weekly", "percent": 3, "resets_at": null, "scope": {"model": {"display_name": "Sonnet"}}, "is_active": false}
            ],
            "extra_usage": {"is_enabled": true, "utilization": 7}
        }"#;
    let windows = parse_claude_usage(body).unwrap();
    assert_eq!(
        windows
            .iter()
            .map(|window| (window.key.as_str(), window.label.as_str(), window.percent))
            .collect::<Vec<_>>(),
        vec![
            ("session", "5h", 42),
            ("weekly", "Week", 61),
            ("model:fable", "Fable", 12),
            ("model:sonnet", "Sonnet", 3),
            ("credits", "Credits", 7),
        ]
    );
    assert_eq!(windows[0].resets_at.as_deref(), Some("2026-08-28T14:00:00.000Z"));
    assert_eq!(windows[2].resets_at, None);

    // The idle machine: the session window is inactive and reports no
    // utilization — it still renders, at 0% (EXP-688).
    let idle = r#"{"limits": [
            {"kind": "session", "group": "session", "resets_at": null, "scope": null, "is_active": false}
        ]}"#;
    let windows = parse_claude_usage(idle).unwrap();
    assert_eq!(
        windows
            .iter()
            .map(|window| (window.key.as_str(), window.label.as_str(), window.percent))
            .collect::<Vec<_>>(),
        vec![("session", "5h", 0)]
    );
}

/// The legacy body (no `limits[]`) still yields the two named windows,
/// and unix reset stamps normalize to ISO.
#[test]
fn claude_legacy_body_falls_back_to_the_named_windows() {
    let body = r#"{
            "five_hour": {"utilization": 10, "resets_at": 1756000000},
            "seven_day": {"utilization": 90, "resets_at": "2026-09-01T00:00:00.000Z"}
        }"#;
    let windows = parse_claude_usage(body).unwrap();
    assert_eq!(windows.len(), 2);
    assert_eq!(windows[0].key, "session");
    assert_eq!(windows[0].resets_at.as_deref(), Some("2025-08-24T01:46:40.000Z"));
    assert_eq!(windows[1].key, "weekly");
    assert_eq!(windows[1].percent, 90);

    // Not a usage body at all → None (keep the old numbers, stale).
    assert_eq!(parse_claude_usage("{\"error\":\"nope\"}"), None);
    assert_eq!(parse_claude_usage("<html>"), None);
    // An empty limits array is a VALID answer: no windows.
    assert_eq!(parse_claude_usage("{\"limits\":[]}"), Some(Vec::new()));
}

#[test]
fn claude_user_agent_mirrors_the_cli() {
    assert_eq!(
        claude_user_agent(Some("2.1.251 (Claude Code)")),
        "claude-cli/2.1.251 (external, cli)"
    );
    assert_eq!(
        claude_user_agent(None),
        format!(
            "claude-cli/{}.{}.{} (external, cli)",
            MIN_CLAUDE_VERSION.0, MIN_CLAUDE_VERSION.1, MIN_CLAUDE_VERSION.2
        )
    );
}

/// Codex labels its two windows by DURATION; a single month window
/// renders as `Month`, and the credits balance is never a window.
#[test]
fn codex_rate_limits_label_by_window_duration() {
    let value: Value = serde_json::from_str(
        r#"{"rateLimits": {
                "primary": {"usedPercent": 23, "windowDurationMins": 300, "resetsAt": 1756000000},
                "secondary": {"usedPercent": 71.6, "windowDurationMins": 10080}
            }, "creditsBalance": 12.5}"#,
    )
    .unwrap();
    let windows = parse_codex_rate_limits(&value);
    assert_eq!(
        windows
            .iter()
            .map(|window| (window.key.as_str(), window.label.as_str(), window.percent))
            .collect::<Vec<_>>(),
        vec![("session", "5h", 23), ("weekly", "Week", 72)]
    );
    assert_eq!(windows[0].resets_at.as_deref(), Some("2025-08-24T01:46:40.000Z"));
    assert!(
        !windows.iter().any(|window| window.key == "credits"),
        "a credits BALANCE is not a window"
    );

    // A single 43200-minute window is the monthly plan shape.
    let value: Value = serde_json::from_str(
        r#"{"rateLimits":{"primary":{"usedPercent":5,"windowDurationMins":43200}}}"#,
    )
    .unwrap();
    let windows = parse_codex_rate_limits(&value);
    assert_eq!(windows.len(), 1);
    assert_eq!((windows[0].key.as_str(), windows[0].label.as_str()), ("43200", "Month"));

    // An unknown duration keeps its raw minutes; no answer at all = no
    // windows (never a fabricated zero).
    let value: Value =
        serde_json::from_str(r#"{"rateLimits":{"primary":{"usedPercent":9,"windowDurationMins":60}}}"#)
            .unwrap();
    assert_eq!(parse_codex_rate_limits(&value)[0].label, "60m");
    assert!(parse_codex_rate_limits(&serde_json::json!({})).is_empty());
}

#[test]
fn codex_account_reads_chatgpt_apikey_and_signed_out() {
    let chatgpt: Value = serde_json::from_str(
        r#"{"account":{"type":"chatgpt","email":"dev@acme.test","planType":"pro"}}"#,
    )
    .unwrap();
    let account = parse_codex_account(&chatgpt, "NOW").unwrap();
    assert!(account.signed_in);
    assert_eq!(account.email.as_deref(), Some("dev@acme.test"));
    assert_eq!(account.plan.as_deref(), Some("pro"));
    assert_eq!(account.checked_at, "NOW");

    let api_key: Value = serde_json::from_str(r#"{"account":{"type":"apiKey"}}"#).unwrap();
    let account = parse_codex_account(&api_key, "NOW").unwrap();
    assert!(account.signed_in);
    assert_eq!(account.email, None);
    assert_eq!(account.plan.as_deref(), Some("api key"));

    let signed_out: Value = serde_json::from_str(r#"{"account":null}"#).unwrap();
    let account = parse_codex_account(&signed_out, "NOW").unwrap();
    assert!(!account.signed_in);
    assert_eq!(account.plan, None);

    // An answer this build cannot read fails OPEN.
    assert_eq!(parse_codex_account(&serde_json::json!("nope"), "NOW"), None);
}

#[test]
fn claude_credentials_parse_and_expire() {
    let raw = r#"{"claudeAiOauth":{"accessToken":"sk-ant-oat-secret","expiresAt":1756000000000,"subscriptionType":"max","scopes":["user:inference"]}}"#;
    let credential = parse_claude_credentials(raw).unwrap();
    assert_eq!(credential.access_token, "sk-ant-oat-secret");
    assert_eq!(credential.subscription_type.as_deref(), Some("max"));
    assert!(!credential.expired(1_755_999_999_000));
    assert!(credential.expired(1_756_000_000_000));

    // The token NEVER reaches a log line.
    let rendered = format!("{credential:?}");
    assert!(!rendered.contains("sk-ant-oat-secret"), "{rendered}");
    assert!(rendered.contains("<redacted>"));

    // An unknown expiry is treated as live (the 401 is the real gate).
    let credential =
        parse_claude_credentials(r#"{"claudeAiOauth":{"accessToken":"tok"}}"#).unwrap();
    assert!(!credential.expired(i64::MAX));
    // No OAuth branch at all (an API-key install) → nothing to borrow.
    assert_eq!(parse_claude_credentials(r#"{"apiKey":"sk-x"}"#), None);
    assert_eq!(parse_claude_credentials("not json"), None);
}


#[test]
fn usage_serializes_the_locked_wire_shape() {
    let usage = AgentUsage {
        fetched_at: "2026-08-28T10:00:00.000Z".into(),
        stale: false,
        windows: vec![UsageWindow {
            key: "session".into(),
            label: "5h".into(),
            percent: 42,
            resets_at: Some("2026-08-28T14:00:00.000Z".into()),
        }],
    };
    assert_eq!(
        serde_json::to_string(&usage).unwrap(),
        r#"{"fetchedAt":"2026-08-28T10:00:00.000Z","stale":false,"windows":[{"key":"session","label":"5h","percent":42,"resetsAt":"2026-08-28T14:00:00.000Z"}]}"#
    );
    // `resetsAt` is present-with-null, never absent (locked vocabulary).
    let unbounded = AgentUsage {
        windows: vec![UsageWindow {
            key: "credits".into(),
            label: "Credits".into(),
            percent: 0,
            resets_at: None,
        }],
        ..usage
    };
    assert!(serde_json::to_string(&unbounded)
        .unwrap()
        .contains(r#""resetsAt":null"#));
}

/// EXP-484: a pass over a report with nothing to poll reports the
/// doctor's accounts, fetches nothing, and writes no cache — the
/// no-network half of the collector, locked so a refactor cannot start
/// spending requests for a signed-out or uninstalled agent.
#[test]
fn collect_reports_accounts_without_polling_a_signed_out_agent() {
    use crate::agent_accounts::AgentAccount;
    use crate::doctor::{Tool, ToolCheck};

    let mut dir = std::env::temp_dir();
    dir.push(format!(
        "exp-collect-if-due-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();

    let signed_out = ToolCheck {
        tool: Tool::Claude,
        ok: false,
        version: Some("2.1.251 (Claude Code)".to_string()),
        error: Some("signed out".to_string()),
        authed: Some(false),
        account: Some(AgentAccount::default()),
        usage_eligible: false,
        signed_in_profile: None,
        profiles: Vec::new(),
        acp: None,
        acp_note: None,
    };
    let missing = |tool| ToolCheck {
        tool,
        ok: false,
        version: None,
        error: Some("not found".to_string()),
        authed: None,
        account: None,
        usage_eligible: false,
        signed_in_profile: None,
        profiles: Vec::new(),
        acp: None,
        acp_note: None,
    };
    let report = DoctorReport {
        claude: signed_out,
        codex: missing(Tool::Codex),
        git: missing(Tool::Git),
    };
    let payload = collect_if_due(&dir, &Settings::default(), &report, 1_756_000_000);
    assert_eq!(payload.accounts.keys().collect::<Vec<_>>(), vec!["claude"]);
    assert!(!payload.accounts["claude"].signed_in);
    assert_eq!(
        payload.accounts["claude"].checked_at,
        "2025-08-24T01:46:40.000Z"
    );
    assert!(payload.usage.is_empty(), "a signed-out agent is never polled");
    assert_eq!(payload.usage_json(), None);
    assert!(
        !dir.join("agent-usage.json").exists(),
        "nothing was fetched, so nothing was cached"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

// -----------------------------------------------------------------
// EXP-754 — the live path
// -----------------------------------------------------------------

/// [`live`] is process-global, so the tests that assert on it run one at
/// a time and each starts from empty.
static LIVE_TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn live_lock() -> std::sync::MutexGuard<'static, ()> {
    match LIVE_TEST_LOCK.lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    }
}

fn usage_dir(tag: &str) -> std::path::PathBuf {
    let mut dir = std::env::temp_dir();
    dir.push(format!(
        "exp-live-usage-{tag}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    for agent in CodingAgent::ALL {
        crate::agent_profiles::create_with_id(&dir, agent, MAIN).unwrap();
    }
    dir
}

/// EXP-881: the reset is far in the FUTURE on purpose. A live frame stops
/// answering once a window it carries has reset (`any_reset_passed`), so a
/// fixture with a stamp in the past would silently kill every live test
/// the moment the wall clock caught up with it.
fn session_window(percent: u8) -> UsageWindow {
    UsageWindow {
        key: "session".to_string(),
        label: "5h".to_string(),
        percent,
        resets_at: Some("2099-09-06T14:00:00.000Z".to_string()),
    }
}

/// codex installed and signed in, nothing else on the machine — so a pass
/// touches codex and only codex.
fn codex_ready_report() -> DoctorReport {
    use crate::doctor::{Tool, ToolCheck};

    let missing = |tool| ToolCheck {
        tool,
        ok: false,
        version: None,
        error: Some("not found".to_string()),
        authed: None,
        account: None,
        usage_eligible: false,
        signed_in_profile: None,
        profiles: Vec::new(),
        acp: None,
        acp_note: None,
    };
    DoctorReport {
        claude: missing(Tool::Claude),
        codex: ToolCheck {
            tool: Tool::Codex,
            ok: true,
            version: Some("codex-cli 0.144.5".to_string()),
            error: None,
            authed: Some(true),
            account: Some(crate::agent_accounts::AgentAccount {
                signed_in: true,
                ..crate::agent_accounts::AgentAccount::default()
            }),
            usage_eligible: false,
            signed_in_profile: None,
            profiles: vec![probe(MAIN)],
            acp: None,
            acp_note: None,
        },
        git: missing(Tool::Git),
    }
}

/// The codex path points at nothing: if the collector fell back to its
/// `codex app-server` probe the numbers could only come back missing or
/// stale. They come back live — and the SECOND pass proves the live read
/// is not held back by `MIN_POLL_SECS`.
#[test]
fn live_codex_windows_land_without_spawning_the_app_server() {
    let _lock = live_lock();
    live::reset();
    let dir = usage_dir("live-codex");
    let settings = Settings {
        codex_path: "/nonexistent/codex".to_string(),
        ..Settings::default()
    };
    let report = codex_ready_report();

    let session = live::attach(CodingAgent::Codex, MAIN);
    live::publish(CodingAgent::Codex, MAIN, vec![session_window(4)]);

    let now = crate::run_registry::now_secs();
    let payload = collect_if_due(&dir, &settings, &report, now);
    let usage = payload.usage.get("codex").expect("the live windows");
    assert_eq!(usage.windows, vec![session_window(4)]);
    assert!(!usage.stale, "a live read is a read, not a fallback");

    // Ten seconds later — deep inside the poll floor — moving numbers
    // still land, because reading them costs nothing.
    live::publish(CodingAgent::Codex, MAIN, vec![session_window(9)]);
    let payload = collect_if_due(&dir, &settings, &report, now + 10);
    let usage = payload.usage.get("codex").expect("the live windows");
    assert_eq!(usage.windows, vec![session_window(9)]);
    assert!(!usage.stale);

    drop(session);
    live::reset();
    let _ = std::fs::remove_dir_all(&dir);
}

/// A session that ended long enough ago is not a source any more: the
/// pass goes back to the probe, and the probe's failure dims the numbers
/// the last real fetch left behind instead of reporting the dead
/// session's.
#[test]
fn a_stale_live_snapshot_with_no_session_falls_back_to_the_probe() {
    let _lock = live_lock();
    live::reset();
    let dir = usage_dir("stale-live");
    let settings = Settings {
        codex_path: "/nonexistent/codex".to_string(),
        ..Settings::default()
    };

    // A session ran, published, and ended.
    drop(live::attach(CodingAgent::Codex, MAIN));
    live::publish(CodingAgent::Codex, MAIN, vec![session_window(4)]);

    // What an earlier real poll cached.
    let earlier = vec![session_window(71)];
    let mut entry = AgentCacheEntry::default();
    usage_cache::apply_outcome(
        &mut entry,
        PollOutcome::Changed,
        Some(earlier.clone()),
        1_000,
        "EARLIER",
    );
    let mut cache = usage_cache::UsageCache::default();
    cache.insert(usage_cache::entry_key("codex", MAIN), entry);
    usage_cache::save(&dir, &cache);

    let now = crate::run_registry::now_secs() + usage_cache::SHARED_TTL_SECS + 60;
    let payload = collect_if_due(&dir, &settings, &codex_ready_report(), now);
    let usage = payload.usage.get("codex").expect("the cached windows");
    assert_eq!(usage.windows, earlier, "a dead session is not a source");
    assert_eq!(usage.fetched_at, "EARLIER", "the numbers keep their own age");
    assert!(usage.stale, "the probe could not run, so the bar is dimmed");
    let reloaded = usage_cache::load(&dir);
    assert_eq!(
        reloaded
            .get(&usage_cache::entry_key("codex", MAIN))
            .unwrap()
            .next_poll_at_secs,
        now + usage_cache::FAILED_BACKOFF_SECS
    );

    live::reset();
    let _ = std::fs::remove_dir_all(&dir);
}

/// A failed probe dims the numbers and pins a 5-minute backoff. A live
/// session confirming those EXACT numbers is a read, so it undims them
/// (and refreshes what the sibling process sees) without waiting the
/// backoff out.
#[test]
fn a_live_confirmation_undims_a_stale_entry_inside_its_backoff() {
    let _lock = live_lock();
    live::reset();
    let dir = usage_dir("live-undim");
    let settings = Settings {
        codex_path: "/nonexistent/codex".to_string(),
        ..Settings::default()
    };
    let now = crate::run_registry::now_secs();
    let windows = vec![session_window(37)];

    // What the last good fetch cached, then a probe that failed.
    let mut entry = AgentCacheEntry::default();
    usage_cache::apply_outcome(
        &mut entry,
        PollOutcome::Changed,
        Some(windows.clone()),
        now - 400,
        "EARLIER",
    );
    // The identity is already known, so this pass owes nobody a probe.
    entry.account = Some(crate::agent_accounts::AgentAccount {
        signed_in: true,
        email: Some("dev@example.com".to_string()),
        ..Default::default()
    });
    usage_cache::apply_outcome(&mut entry, PollOutcome::Failed, None, now, "EARLIER");
    assert!(entry.usage.as_ref().unwrap().stale);
    assert!(!usage_cache::poll_due(&entry, now), "deep in the backoff");
    let mut cache = usage_cache::UsageCache::default();
    cache.insert(usage_cache::entry_key("codex", MAIN), entry);
    usage_cache::save(&dir, &cache);

    // A session starts and reports the very same percentages.
    let session = live::attach(CodingAgent::Codex, MAIN);
    live::publish(CodingAgent::Codex, MAIN, windows.clone());

    let payload = collect_if_due(&dir, &settings, &codex_ready_report(), now);
    let usage = payload.usage.get("codex").expect("the live windows");
    assert_eq!(usage.windows, windows);
    assert!(!usage.stale, "a live confirmation is the freshest attempt");
    assert_ne!(usage.fetched_at, "EARLIER", "and it re-ages the numbers");

    // The sibling process reading the file sees the same.
    let reloaded = usage_cache::load(&dir);
    let stored = reloaded
        .get(&usage_cache::entry_key("codex", MAIN))
        .expect("the shared entry");
    assert!(!stored.usage.as_ref().unwrap().stale);
    assert_eq!(stored.fetched_at_secs, now);

    drop(session);
    live::reset();
    let _ = std::fs::remove_dir_all(&dir);
}

/// A rate-limit frame names nobody. A machine that has never probed (a
/// fresh cache, or a login that just called `usage_cache::forget`) still
/// spends ONE app-server probe on the identity while a session runs —
/// and only one: the beats after it ride the live shortcut.
#[cfg(unix)]
#[test]
fn a_live_session_still_probes_once_to_name_the_codex_account() {
    use std::os::unix::fs::PermissionsExt as _;

    let _lock = live_lock();
    live::reset();
    let dir = usage_dir("live-identity");
    // A stand-in codex that records the spawn and exits: the probe fails
    // (no app-server answers), but the marker proves it ran.
    let marker = dir.join("probed");
    let program = dir.join("codex-stub.sh");
    std::fs::write(
        &program,
        format!("#!/bin/sh\necho ran >> {}\n", marker.display()),
    )
    .unwrap();
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
    let settings = Settings {
        codex_path: program.to_string_lossy().to_string(),
        ..Settings::default()
    };

    let session = live::attach(CodingAgent::Codex, MAIN);
    let windows = vec![session_window(12)];
    live::publish(CodingAgent::Codex, MAIN, windows.clone());

    let now = crate::run_registry::now_secs();
    let payload = collect_if_due(&dir, &settings, &codex_ready_report(), now);
    assert!(
        marker.exists(),
        "a nameless account owes the identity one probe"
    );
    let usage = payload.usage.get("codex").expect("the live windows");
    assert_eq!(usage.windows, windows, "the live windows still land");
    assert!(!usage.stale, "and the failed identity probe never dims them");

    // The next beat is inside the floor: no second spawn.
    std::fs::remove_file(&marker).unwrap();
    live::publish(CodingAgent::Codex, MAIN, vec![session_window(13)]);
    let payload = collect_if_due(&dir, &settings, &codex_ready_report(), now + 10);
    assert!(!marker.exists(), "every later beat rides the live shortcut");
    assert_eq!(
        payload.usage.get("codex").expect("the live windows").windows,
        vec![session_window(13)],
        "moving numbers still reach the bar"
    );

    drop(session);
    live::reset();
    let _ = std::fs::remove_dir_all(&dir);
}

// -----------------------------------------------------------------
// EXP-819 — claude's live frame
// -----------------------------------------------------------------

/// The measured `unifiedWindows` object (2.1.267): fractions and unix
/// seconds, both arms. A rejected window reports `1.0`.
#[test]
fn claude_rate_limit_windows_parse_the_measured_unified_map() {
    let unified = serde_json::json!({
        "five_hour": { "utilization": 1.0, "resetsAt": 1788703200 },
        "seven_day": { "utilization": 0.62, "resetsAt": 1789066800 },
    });
    assert_eq!(
        parse_claude_rate_limit_windows(Some(&unified), None),
        vec![
            UsageWindow {
                key: "session".to_string(),
                label: "5h".to_string(),
                percent: 100,
                resets_at: Some("2026-09-06T14:00:00.000Z".to_string()),
            },
            UsageWindow {
                key: "weekly".to_string(),
                label: "Week".to_string(),
                percent: 62,
                resets_at: Some("2026-09-10T19:00:00.000Z".to_string()),
            },
        ]
    );
}

/// The scale is a fraction: `0.91` is 91 %, not 1 %; past the cap clamps
/// to 100; a reset-less arm (2.1.263) still lands, without a reset. The
/// overage-included arm is dropped, and an unparseable map is no windows.
#[test]
fn claude_rate_limit_windows_scale_clamp_and_skip_the_overage_bucket() {
    let unified = serde_json::json!({
        "five_hour": { "utilization": 0.91 },
        "seven_day": { "utilization": 1.37, "resetsAt": 1789066800 },
        "seven_day_overage_included": { "utilization": 0.1, "resetsAt": 1789066800 },
    });
    let windows = parse_claude_rate_limit_windows(Some(&unified), None);
    assert_eq!(
        windows.iter().map(|window| (window.key.as_str(), window.percent)).collect::<Vec<_>>(),
        vec![("session", 91), ("weekly", 100)]
    );
    assert_eq!(windows[0].resets_at, None);
    assert!(parse_claude_rate_limit_windows(Some(&serde_json::json!("nope")), None).is_empty());
    assert!(parse_claude_rate_limit_windows(None, None).is_empty());
}

/// No map: the top-level limiting triple answers for its one window —
/// unless it names a model-scoped kind (the endpoint's row would get a
/// duplicate) — and never overrides an arm the map carries.
#[test]
fn claude_rate_limit_windows_fall_back_to_the_limiting_window() {
    let limiting = ClaudeLimitingWindow {
        kind: "seven_day",
        utilization: 0.335,
        resets_at_secs: Some(1789066800),
    };
    assert_eq!(
        parse_claude_rate_limit_windows(None, Some(limiting)),
        vec![UsageWindow {
            key: "weekly".to_string(),
            label: "Week".to_string(),
            percent: 34,
            resets_at: Some("2026-09-10T19:00:00.000Z".to_string()),
        }]
    );
    let opus = ClaudeLimitingWindow { kind: "seven_day_opus", ..limiting };
    assert!(parse_claude_rate_limit_windows(None, Some(opus)).is_empty());
    let unified = serde_json::json!({ "seven_day": { "utilization": 0.5 } });
    let windows = parse_claude_rate_limit_windows(Some(&unified), Some(limiting));
    assert_eq!(windows.len(), 1);
    assert_eq!(windows[0].percent, 50, "the map wins over the triple");
}

/// The merge keeps the endpoint's order and its extra rows, moves the
/// percent of every key the frame carries, takes the frame's reset only
/// when it names one, and appends a key the endpoint never had.
#[test]
fn live_windows_merge_over_the_endpoint_report_by_key() {
    let window = |key: &str, label: &str, percent: u8, resets: Option<&str>| UsageWindow {
        key: key.to_string(),
        label: label.to_string(),
        percent,
        resets_at: resets.map(str::to_string),
    };
    let reported = vec![
        window("session", "5h", 40, Some("2026-09-05T19:00:00.000Z")),
        window("model:opus", "Opus", 33, Some("2026-09-10T00:00:00.000Z")),
        window("weekly", "Week", 10, Some("2026-09-10T00:00:00.000Z")),
    ];
    let live = vec![
        window("weekly", "Week", 12, None),
        window("session", "5h", 55, Some("2026-09-06T14:00:00.000Z")),
        window("credits", "Credits", 3, None),
    ];
    assert_eq!(
        merge_live_windows(&reported, &live),
        vec![
            window("session", "5h", 55, Some("2026-09-06T14:00:00.000Z")),
            window("model:opus", "Opus", 33, Some("2026-09-10T00:00:00.000Z")),
            window("weekly", "Week", 12, Some("2026-09-10T00:00:00.000Z")),
            window("credits", "Credits", 3, None),
        ]
    );
    assert_eq!(merge_live_windows(&[], &live), live, "nothing reported yet: the frame as is");
}

/// claude installed, signed in with an OAuth login the endpoint answers
/// for, nothing else on the machine.
fn claude_ready_report() -> DoctorReport {
    use crate::doctor::{Tool, ToolCheck};

    let missing = |tool| ToolCheck {
        tool,
        ok: false,
        version: None,
        error: Some("not found".to_string()),
        authed: None,
        account: None,
        usage_eligible: false,
        signed_in_profile: None,
        profiles: Vec::new(),
        acp: None,
        acp_note: None,
    };
    DoctorReport {
        claude: ToolCheck {
            tool: Tool::Claude,
            ok: true,
            version: Some("2.1.267 (Claude Code)".to_string()),
            error: None,
            authed: Some(true),
            account: Some(crate::agent_accounts::AgentAccount {
                signed_in: true,
                ..crate::agent_accounts::AgentAccount::default()
            }),
            usage_eligible: true,
            signed_in_profile: None,
            profiles: vec![probe(MAIN)],
            acp: None,
            acp_note: None,
        },
        codex: missing(Tool::Codex),
        git: missing(Tool::Git),
    }
}

/// EXP-1607 — a token-only login (a persisted token with no browser
/// login, so the doctor calls it usage-INeligible) is still a target. Its
/// first pass reads the windows through ONE CLI probe that carries the
/// token in its own config home; the next beats inside the half-hour
/// floor spawn nothing; a run's live frame lands for free; and with the
/// token gone the login is no target at all.
#[cfg(unix)]
#[test]
fn a_token_only_login_reads_its_windows_through_the_rationed_cli_probe() {
    use std::os::unix::fs::PermissionsExt;

    let _lock = live_lock();
    live::reset();
    let dir = usage_dir("token-only");
    let calls = dir.join("calls");
    let cli = dir.join("fake-claude");
    let home = crate::agent_profiles::profile_dir(&dir, CodingAgent::Claude, MAIN).unwrap();
    std::fs::write(
        &cli,
        format!(
            "#!/bin/sh\necho \"$CLAUDE_CODE_OAUTH_TOKEN $CLAUDE_CONFIG_DIR\" >> '{}'\n\
                 echo '{{\"type\":\"system\",\"subtype\":\"init\"}}'\n\
                 echo '{{\"type\":\"rate_limit_event\",\"rate_limit_info\":{{\"status\":\"allowed\",\"unifiedWindows\":{{\"seven_day\":{{\"utilization\":0.31,\"resetsAt\":4092066000}}}}}}}}'\n",
            calls.display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&cli, std::fs::Permissions::from_mode(0o755)).unwrap();
    let settings = Settings {
        claude_path: cli.to_string_lossy().into_owned(),
        ..Settings::default()
    };
    let mut report = claude_ready_report();
    report.claude.usage_eligible = false;
    report.claude.profiles = vec![crate::doctor::ProfileProbe {
        usage_eligible: false,
        ..probe(MAIN)
    }];
    // The pass clock runs BEHIND the wall clock, so the live frame
    // published below is newer than the probe's read (as a real run's is).
    let now = crate::run_registry::now_secs() - 2000;

    // No token: an ineligible login is not read.
    let payload = collect_if_due(&dir, &settings, &report, now);
    assert!(payload.usage.get("claude").is_none());
    assert!(!calls.exists(), "nothing spawned");

    let token = crate::claude_token::SetupToken::minted(
        "sk-ant-oat01-probe".into(),
        chrono::Utc::now(),
        crate::claude_token::TOKEN_LIFETIME_SECS,
    );
    crate::claude_token::write(&home, &token).unwrap();
    let payload = collect_if_due(&dir, &settings, &report, now);
    let usage = payload.usage.get("claude").expect("the probe's windows");
    // EXP-1626: the weekly window alone, as the token's headers carry it.
    assert_eq!(
        usage.windows.iter().map(|window| (window.key.as_str(), window.percent)).collect::<Vec<_>>(),
        vec![("weekly", 31)]
    );
    let logged = std::fs::read_to_string(&calls).unwrap();
    assert_eq!(
        logged.trim(),
        format!("sk-ant-oat01-probe {}", dir.join(TOKEN_PROBE_DIR).display()),
        "the token, in the probe's own config home, never the profile's"
    );

    // Ten minutes on: the endpoint cadence would poll, the token's does not.
    collect_if_due(&dir, &settings, &report, now + 600);
    assert_eq!(std::fs::read_to_string(&calls).unwrap().lines().count(), 1);

    // A run on the login moves the numbers without a probe.
    let session = live::attach(CodingAgent::Claude, MAIN);
    live::publish(
        CodingAgent::Claude,
        MAIN,
        vec![UsageWindow {
            key: "weekly".to_string(),
            label: "Week".to_string(),
            percent: 33,
            resets_at: Some("2099-09-06T14:00:00.000Z".to_string()),
        }],
    );
    let payload = collect_if_due(&dir, &settings, &report, now + 620);
    let usage = payload.usage.get("claude").expect("the live windows");
    assert_eq!(usage.windows.len(), 1, "no 5h row appears");
    assert_eq!(usage.windows[0].percent, 33);
    assert_eq!(std::fs::read_to_string(&calls).unwrap().lines().count(), 1);
    drop(session);
    live::reset();

    // Past the floor it reads again.
    collect_if_due(&dir, &settings, &report, now + 620 + usage_cache::TOKEN_PROBE_SECS);
    assert_eq!(std::fs::read_to_string(&calls).unwrap().lines().count(), 2);
    let _ = std::fs::remove_dir_all(&dir);
}

/// #FEED-211 — a pass probes its logins in PARALLEL (in series, three slow
/// logins held the heartbeat for minutes): each login's probe answers only
/// once all three probes have started, so in series the first one waits
/// alone and answers nothing (#EXP-2672: proven by that rendezvous, never
/// by a wall-clock sum), and every login still lands its own numbers in its
/// own row and its own cache entry.
#[cfg(unix)]
#[test]
fn a_pass_probes_its_logins_in_parallel() {
    use std::os::unix::fs::PermissionsExt;

    let _lock = live_lock();
    live::reset();
    let dir = usage_dir("parallel");
    let cli = dir.join("slow-claude");
    std::fs::write(
        &cli,
        "#!/bin/sh\ntouch \"$0.started.$$\"\nwaited=0\n\
             while [ \"$(ls \"$0\".started.* | wc -l)\" -lt 3 ]; do\n\
             waited=$((waited + 1)); [ \"$waited\" -gt 400 ] && exit 1\n\
             sleep 0.05\ndone\n\
             echo '{\"type\":\"rate_limit_event\",\"rate_limit_info\":{\"status\":\"allowed\",\"unifiedWindows\":{\"seven_day\":{\"utilization\":0.31,\"resetsAt\":4092066000}}}}'\n",
    )
    .unwrap();
    std::fs::set_permissions(&cli, std::fs::Permissions::from_mode(0o755)).unwrap();
    let settings = Settings {
        claude_path: cli.to_string_lossy().into_owned(),
        ..Settings::default()
    };
    let mut ids = vec![MAIN.to_string()];
    for _ in 0..2 {
        ids.push(crate::agent_profiles::create(&dir, CodingAgent::Claude).unwrap().id);
    }
    let token = crate::claude_token::SetupToken::minted(
        "sk-ant-oat01-parallel".into(),
        chrono::Utc::now(),
        crate::claude_token::TOKEN_LIFETIME_SECS,
    );
    for id in &ids {
        let home = crate::agent_profiles::profile_dir(&dir, CodingAgent::Claude, id).unwrap();
        crate::claude_token::write(&home, &token).unwrap();
    }
    let mut report = claude_ready_report();
    report.claude.usage_eligible = false;
    report.claude.profiles = ids
        .iter()
        .map(|id| crate::doctor::ProfileProbe { usage_eligible: false, ..probe(id) })
        .collect();

    let payload = collect_if_due(&dir, &settings, &report, crate::run_registry::now_secs());
    let rows = &payload.accounts["claude"].profiles;
    let cache = usage_cache::load(&dir);
    for id in &ids {
        let row = rows.iter().find(|row| &row.id == id).expect("a row per login");
        let usage = row.usage.as_ref().unwrap_or_else(|| panic!("{id}: no numbers: its probe never saw the other two run beside it"));
        assert_eq!(usage.windows[0].percent, 31, "{id}");
        let entry = cache.get(&usage_cache::entry_key("claude", id)).expect("its cache entry");
        assert!(entry.fetched_at_secs > 0, "{id}: persisted");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// EXP-1626 — a browser-eligible login whose stored credential is
/// inference-only (no `user:profile` scope) is never sent to the usage
/// endpoint (which 429s such a token): when the profile holds a
/// long-lived token the CLI probe answers in its place, and between two
/// of the probe's slots the decline dims nothing and spawns nothing.
#[cfg(unix)]
#[test]
fn an_inference_only_credential_reads_through_the_token_probe_not_the_endpoint() {
    use std::os::unix::fs::PermissionsExt;

    let _lock = live_lock();
    live::reset();
    let dir = usage_dir("inference-only");
    let calls = dir.join("calls");
    let cli = dir.join("fake-claude");
    let home = crate::agent_profiles::profile_dir(&dir, CodingAgent::Claude, MAIN).unwrap();
    std::fs::write(
        home.join(".credentials.json"),
        r#"{"claudeAiOauth":{"accessToken":"at-inference","expiresAt":4092066000000,"scopes":["user:inference"]}}"#,
    )
    .unwrap();
    std::fs::write(
        &cli,
        format!(
            "#!/bin/sh\necho probe >> '{}'\n\
                 echo '{{\"type\":\"rate_limit_event\",\"rate_limit_info\":{{\"status\":\"allowed\",\"unifiedWindows\":{{\"seven_day\":{{\"utilization\":0.4,\"resetsAt\":4092066000}}}}}}}}'\n",
            calls.display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&cli, std::fs::Permissions::from_mode(0o755)).unwrap();
    let settings = Settings {
        claude_path: cli.to_string_lossy().into_owned(),
        ..Settings::default()
    };
    let report = claude_ready_report();
    let now = crate::run_registry::now_secs() - 2000;

    let token = crate::claude_token::SetupToken::minted(
        "sk-ant-oat01-inference".into(),
        chrono::Utc::now(),
        crate::claude_token::TOKEN_LIFETIME_SECS,
    );
    crate::claude_token::write(&home, &token).unwrap();
    let payload = collect_if_due(&dir, &settings, &report, now);
    let usage = payload.usage.get("claude").expect("the token probe's windows");
    assert_eq!(
        usage.windows.iter().map(|window| (window.key.as_str(), window.percent)).collect::<Vec<_>>(),
        vec![("weekly", 40)]
    );
    assert_eq!(std::fs::read_to_string(&calls).unwrap().lines().count(), 1);

    // The endpoint cadence comes round again inside the token's floor:
    // no spawn, and the numbers stay undimmed.
    let payload = collect_if_due(&dir, &settings, &report, now + 600);
    assert_eq!(std::fs::read_to_string(&calls).unwrap().lines().count(), 1);
    assert!(!payload.usage.get("claude").expect("kept").stale);

    // The token gone: nothing reads the windows, the endpoint is still
    // not asked — the old numbers dim, and the login is NOT painted
    // `Needs re-login` (nor held behind a 429 it never got).
    crate::claude_token::remove(&home).unwrap();
    let payload = collect_if_due(&dir, &settings, &report, now + 1_200);
    assert!(payload.usage.get("claude").expect("kept, dimmed").stale);
    assert_eq!(std::fs::read_to_string(&calls).unwrap().lines().count(), 1);
    let entry = usage_cache::load(&dir)
        .get(&usage_cache::entry_key("claude", MAIN))
        .cloned()
        .unwrap();
    assert_ne!(entry.health.as_deref(), Some("needs_relogin"));
    assert_eq!(entry.rate_limited_until_secs, None);
    live::reset();
    let _ = std::fs::remove_dir_all(&dir);
}

/// EXP-1626 — PERSIST LOGIN: a profile holding a persisted token whose
/// BROWSER refresh grant is dead stays usable (health `ok`, signed in:
/// runs spend the token), the usage endpoint is not asked, the usage
/// reads through the token's probe (weekly only) and the wire row says
/// `usageSource: "token"`. Once the browser login serves again the
/// source goes back to it.
#[cfg(unix)]
#[test]
fn a_persisted_login_whose_browser_grant_died_reads_usage_through_its_token() {
    use std::os::unix::fs::PermissionsExt;

    let _lock = live_lock();
    live::reset();
    let dir = usage_dir("persisted-dead-grant");
    let calls = dir.join("calls");
    let cli = dir.join("fake-claude");
    let home = crate::agent_profiles::profile_dir(&dir, CodingAgent::Claude, MAIN).unwrap();
    let browser = r#"{"claudeAiOauth":{"accessToken":"at-browser","refreshToken":"rt-dead","expiresAt":4092066000000,"scopes":["user:inference","user:profile"]}}"#;
    std::fs::write(home.join(".credentials.json"), browser).unwrap();
    std::fs::write(
        &cli,
        format!(
            "#!/bin/sh\necho \"$CLAUDE_CODE_OAUTH_TOKEN $CLAUDE_CONFIG_DIR\" >> '{}'\n\
                 echo '{{\"type\":\"rate_limit_event\",\"rate_limit_info\":{{\"status\":\"allowed\",\"unifiedWindows\":{{\"seven_day\":{{\"utilization\":0.25,\"resetsAt\":4092066000}}}}}}}}'\n",
            calls.display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&cli, std::fs::Permissions::from_mode(0o755)).unwrap();
    let settings = Settings {
        claude_path: cli.to_string_lossy().into_owned(),
        ..Settings::default()
    };
    let report = claude_ready_report();
    let now = crate::run_registry::now_secs() - 2000;
    crate::claude_token::write(
        &home,
        &crate::claude_token::SetupToken::minted(
            "sk-ant-oat01-persisted".into(),
            chrono::Utc::now(),
            crate::claude_token::TOKEN_LIFETIME_SECS,
        ),
    )
    .unwrap();
    // The keep-alive already saw the grant die (invalid_grant), and
    // holds the refresh off.
    let key = usage_cache::entry_key("claude", MAIN);
    let mut cache = usage_cache::load(&dir);
    cache.insert(
        key.clone(),
        AgentCacheEntry {
            relogin_required: true,
            health: Some(crate::agent_accounts::Health::NeedsRelogin.as_str().into()),
            refresh_backoff_until_secs: Some(now + 86_400),
            ..AgentCacheEntry::default()
        },
    );
    usage_cache::save(&dir, &cache);

    let payload = collect_if_due(&dir, &settings, &report, now);
    let usage = payload.usage.get("claude").expect("the token probe's windows");
    assert_eq!(
        usage.windows.iter().map(|window| (window.key.as_str(), window.percent)).collect::<Vec<_>>(),
        vec![("weekly", 25)]
    );
    let logged = std::fs::read_to_string(&calls).unwrap();
    assert_eq!(
        logged.trim(),
        format!("sk-ant-oat01-persisted {}", dir.join(TOKEN_PROBE_DIR).display()),
        "the probe spends the token in its own home, never the profile's"
    );
    let row = payload.accounts["claude"]
        .profiles
        .iter()
        .find(|row| row.id == MAIN)
        .cloned()
        .expect("the profile row");
    assert_eq!(row.usage_source.as_deref(), Some(crate::agent_accounts::USAGE_SOURCE_TOKEN));
    assert!(row.signed_in);
    assert_eq!(row.health(), crate::agent_accounts::Health::Ok, "usable for runs");
    assert!(row.token_expires_at.is_some());
    // The browser login is never touched by any of it.
    assert_eq!(std::fs::read_to_string(home.join(".credentials.json")).unwrap(), browser);
    let wire = serde_json::to_value(&row).unwrap();
    assert_eq!(wire["usageSource"], "token");
    // The rotation's snapshot (start picks, the wall's move) agrees: the
    // cache still says `needs_relogin` for the browser login, the login
    // is usable all the same.
    let snapshot = profile_usage_snapshot(CodingAgent::Claude, &dir);
    let usable = snapshot.iter().find(|row| row.profile_id == MAIN).unwrap();
    assert!(usable.signed_in);
    assert_eq!(usable.health, crate::agent_accounts::Health::Ok);
    assert_eq!(
        usage_cache::load(&dir).get(&key).unwrap().health.as_deref(),
        Some(crate::agent_accounts::Health::NeedsRelogin.as_str()),
        "the browser login's own verdict is kept, not rewritten"
    );

    // Once a browser read produced the numbers (the flag cleared, as the
    // poll arm does), the row carries no source at all.
    let mut cache = usage_cache::load(&dir);
    let mut entry = cache.get(&key).cloned().unwrap();
    assert!(entry.usage_from_token);
    entry.usage_from_token = false;
    cache.insert(key.clone(), entry);
    usage_cache::save(&dir, &cache);
    let payload = collect_if_due(&dir, &settings, &report, now + 60);
    let row = payload.accounts["claude"].profiles.iter().find(|row| row.id == MAIN).cloned().unwrap();
    assert_eq!(row.usage_source, None);
    assert!(serde_json::to_value(&row).unwrap().get("usageSource").is_none());
    live::reset();
    let _ = std::fs::remove_dir_all(&dir);
}

/// EXP-1626 — what counts as the browser login NOT serving the usage:
/// a declined endpoint and a 401/403; a failed or rate-limit-free read
/// is not (a flaky network is not a dead login).
#[test]
fn a_dead_or_declining_browser_login_cannot_serve_usage() {
    let probe = |outcome, endpoint_declined| AgentProbe { outcome, endpoint_declined, ..AgentProbe::NONE };
    assert!(browser_cannot_serve(&probe(PollOutcome::Unauthorized, false)));
    assert!(browser_cannot_serve(&probe(PollOutcome::Failed, true)));
    assert!(browser_cannot_serve(&probe(PollOutcome::RateLimited, true)));
    assert!(!browser_cannot_serve(&probe(PollOutcome::Failed, false)));
    assert!(!browser_cannot_serve(&probe(PollOutcome::Changed, false)));
}

/// EXP-1626 — a 429's `retry-after` is honoured (delta-seconds or an
/// HTTP-date), never under the policy's floor nor past the cap, and the
/// hold outlives a success folded in after it.
#[test]
fn a_usage_429_holds_for_its_retry_after() {
    assert_eq!(parse_retry_after("120", 1_000), Some(120));
    assert_eq!(parse_retry_after(" 3600 ", 1_000), Some(3600));
    assert_eq!(parse_retry_after("Thu, 01 Jan 1970 00:20:00 GMT", 1_000), Some(200));
    assert_eq!(parse_retry_after("Thu, 01 Jan 1970 00:00:10 GMT", 1_000), Some(0));
    assert_eq!(parse_retry_after("soon", 1_000), None);

    assert_eq!(rate_limit_floor(None), usage_cache::RATE_LIMITED_FLOOR_SECS);
    assert_eq!(rate_limit_floor(Some(5)), usage_cache::RATE_LIMITED_FLOOR_SECS);
    assert_eq!(rate_limit_floor(Some(1_800)), 1_800);
    assert_eq!(rate_limit_floor(Some(10 * 86_400)), MAX_RETRY_AFTER_SECS);

    let now = 1_000_000;
    let mut entry = AgentCacheEntry::default();
    usage_cache::apply_outcome(&mut entry, PollOutcome::Changed, Some(vec![session_window(5)]), now, "s");
    usage_cache::hold_rate_limited(&mut entry, now, 1_800);
    assert_eq!(entry.rate_limited_until_secs, Some(now + 1_800));
    assert_eq!(entry.next_poll_at_secs, now + 1_800);
    assert!(!usage_cache::poll_due(&entry, now + 1_799));
    assert_eq!(usage_cache::force_due(&mut entry.clone(), now + 10), Err(now + 1_800));
    // Never pulled in by a shorter one.
    usage_cache::hold_rate_limited(&mut entry, now, 300);
    assert_eq!(entry.rate_limited_until_secs, Some(now + 1_800));
}

/// EXP-1626 — only a credential that NAMES its scopes without
/// `user:profile` is inference-only; a store without `scopes` is the
/// browser login's full set.
#[test]
fn an_inference_only_credential_is_read_off_its_scopes() {
    let only = parse_claude_credentials(r#"{"claudeAiOauth":{"accessToken":"a","scopes":["user:inference"]}}"#).unwrap();
    assert!(only.inference_only);
    let full = parse_claude_credentials(r#"{"claudeAiOauth":{"accessToken":"a","scopes":["user:inference","user:profile"]}}"#).unwrap();
    assert!(!full.inference_only);
    let unnamed = parse_claude_credentials(r#"{"claudeAiOauth":{"accessToken":"a"}}"#).unwrap();
    assert!(!unnamed.inference_only);
}

/// EXP-819 — a live claude session moves the session and weekly windows
/// per turn, inside the poll floor, WITHOUT touching the endpoint's
/// model-scoped row: it keeps the last polled numbers instead of
/// vanishing. The cache entry is fresh and not due (its endpoint stamp
/// included), so the pass owes the endpoint nothing.
///
/// EXP-881: every reset here is in 2099 — a window that has already reset
/// stops the frame answering at all — and the last leg locks the other
/// half of the overlay rule: a report read AFTER the frame already
/// contains that turn, so the frame steps aside instead of dragging the
/// numbers back.
#[test]
fn live_claude_windows_lay_over_the_endpoint_report() {
    let _lock = live_lock();
    live::reset();
    let dir = usage_dir("live-claude");
    let settings = Settings::default();
    let report = claude_ready_report();
    let window = |key: &str, label: &str, percent: u8, resets: &str| UsageWindow {
        key: key.to_string(),
        label: label.to_string(),
        percent,
        resets_at: Some(resets.to_string()),
    };
    let opus = window("model:opus", "Opus", 33, "2099-09-10T00:00:00.000Z");

    let now = crate::run_registry::now_secs();
    let mut cache = usage_cache::load(&dir);
    cache.insert(
        usage_cache::entry_key("claude", MAIN),
        cached(
            vec![
                window("session", "5h", 40, "2099-09-05T19:00:00.000Z"),
                opus.clone(),
                window("weekly", "Week", 10, "2099-09-10T00:00:00.000Z"),
            ],
            now - 10,
        ),
    );
    usage_cache::save(&dir, &cache);

    let session = live::attach(CodingAgent::Claude, MAIN);
    live::publish(
        CodingAgent::Claude,
        MAIN,
        vec![
            window("session", "5h", 55, "2099-09-06T14:00:00.000Z"),
            UsageWindow { key: "weekly".to_string(), label: "Week".to_string(), percent: 12, resets_at: None },
        ],
    );
    let payload = collect_if_due(&dir, &settings, &report, now);
    let usage = payload.usage.get("claude").expect("the merged windows");
    assert_eq!(
        usage.windows,
        vec![
            window("session", "5h", 55, "2099-09-06T14:00:00.000Z"),
            opus.clone(),
            window("weekly", "Week", 12, "2099-09-10T00:00:00.000Z"),
        ],
        "the frame's keys move, the endpoint's row and its reset stay"
    );
    assert!(!usage.stale);

    // The next turn, seconds later: still lands, still over the report.
    live::publish(
        CodingAgent::Claude,
        MAIN,
        vec![window("session", "5h", 58, "2099-09-06T14:00:00.000Z")],
    );
    let payload = collect_if_due(&dir, &settings, &report, now + 10);
    let usage = payload.usage.get("claude").expect("the merged windows");
    assert_eq!(
        usage.windows.iter().map(|window| (window.key.as_str(), window.percent)).collect::<Vec<_>>(),
        vec![("session", 58), ("model:opus", 33), ("weekly", 12)]
    );

    // EXP-881 — an endpoint report read AFTER that frame already covers
    // the frame's turn. Re-laying the frame would push `session` back to
    // 58; the frame stops answering instead and the report stands.
    let mut cache = usage_cache::load(&dir);
    let mut entry = cache
        .get(&usage_cache::entry_key("claude", MAIN))
        .cloned()
        .expect("the live-applied entry");
    usage_cache::apply_outcome(
        &mut entry,
        PollOutcome::Changed,
        Some(vec![
            window("session", "5h", 61, "2099-09-06T14:00:00.000Z"),
            opus.clone(),
            window("weekly", "Week", 14, "2099-09-10T00:00:00.000Z"),
        ]),
        now + 20,
        "LATER",
    );
    entry.endpoint_fetched_at_secs = Some(now + 20);
    entry.next_poll_at_secs = now + 10_000;
    entry.endpoint_due_at_secs = Some(now + 10_000);
    cache.insert(usage_cache::entry_key("claude", MAIN), entry);
    usage_cache::save(&dir, &cache);

    let payload = collect_if_due(&dir, &settings, &report, now + 30);
    let usage = payload.usage.get("claude").expect("the endpoint's report");
    assert_eq!(
        usage.windows.iter().map(|window| (window.key.as_str(), window.percent)).collect::<Vec<_>>(),
        vec![("session", 61), ("model:opus", 33), ("weekly", 14)],
        "a frame older than the report never overlays it"
    );
    assert_eq!(usage.fetched_at, "LATER", "and it never restamps it either");

    drop(session);
    live::reset();
    let _ = std::fs::remove_dir_all(&dir);
}

/// Live frames restamp `fetched_at`/`next_poll_at` on every turn, so the
/// endpoint's own schedule under a live claude run is a separate stamp: a
/// poll sets it no sooner than the live cadence or any backoff it earned,
/// a live apply leaves it alone, and a forced refresh makes it owed now.
#[test]
fn a_live_run_still_owes_the_endpoint_its_other_windows() {
    let now = 50_000;
    let mut entry = AgentCacheEntry::default();
    assert!(usage_cache::live_endpoint_due(&entry, now), "never polled = owed");

    usage_cache::apply_outcome(&mut entry, PollOutcome::Changed, Some(Vec::new()), now, "s");
    usage_cache::schedule_live_endpoint(&mut entry, now);
    assert_eq!(entry.endpoint_due_at_secs, Some(now + usage_cache::LIVE_ENDPOINT_POLL_SECS));

    // A burst of live applies keeps pushing the poll clock forward…
    for tick in 1..=30 {
        let windows = vec![UsageWindow { key: "session".into(), percent: tick, ..Default::default() }];
        usage_cache::apply_outcome(&mut entry, PollOutcome::Changed, Some(windows), now + u64::from(tick) * 20, "s");
    }
    assert!(!usage_cache::poll_due(&entry, now + 600));
    // …but the endpoint still comes due on its own cadence.
    assert!(!usage_cache::live_endpoint_due(&entry, now + 599));
    assert!(usage_cache::live_endpoint_due(&entry, now + 600));

    // A refused keychain read backs the owed poll off for its full hour.
    usage_cache::apply_outcome(&mut entry, PollOutcome::Failed, None, now, "s");
    entry.credential_denied_until_secs = Some(now + usage_cache::CREDENTIAL_DENIED_BACKOFF_SECS);
    usage_cache::schedule_live_endpoint(&mut entry, now);
    assert!(!usage_cache::live_endpoint_due(&entry, now + 1_800));

    assert_eq!(usage_cache::force_due(&mut entry, now), Ok(()));
    assert!(usage_cache::live_endpoint_due(&entry, now));

    // EXP-881: through all of that, `endpoint_fetched_at_secs` never
    // moved — only the collector's POLL arm stamps it, and no poll ran
    // here. It is the frame's yardstick, so a live apply must never touch
    // it (that is what made a frame look newer than the report forever).
    assert_eq!(entry.endpoint_fetched_at_secs, None);
}

/// EXP-909 — the registry is keyed by LOGIN, so a run on the ambient
/// account says nothing about the machine's ACTIVE one. Before this, the
/// only key was the agent and whatever ran last wrote the active login's
/// numbers — a run on a second account silently rewrote the bar of an
/// account it never touched.
#[test]
fn a_live_session_on_one_account_never_moves_anothers_numbers() {
    let _lock = live_lock();
    live::reset();
    let dir = usage_dir("live-per-login");
    let settings = Settings {
        codex_path: "/usr/bin/true".to_string(),
        ..Settings::default()
    };
    let work = crate::agent_profiles::create(&dir, CodingAgent::Codex).unwrap();
    crate::agent_profiles::note_last_used(&dir, CodingAgent::Codex, &work.id).unwrap();

    let now = crate::run_registry::now_secs();
    let mut cache = usage_cache::load(&dir);
    cache.insert(
        usage_cache::entry_key("codex", MAIN),
        cached(vec![session_window(11)], now),
    );
    cache.insert(
        usage_cache::entry_key("codex", &work.id),
        cached(vec![session_window(22)], now),
    );
    usage_cache::save(&dir, &cache);

    // A run on the AMBIENT login while `work` is the machine default.
    let session = live::attach(CodingAgent::Codex, MAIN);
    live::publish(CodingAgent::Codex, MAIN, vec![session_window(88)]);

    let payload = collect_if_due(&dir, &settings, &codex_named_report(), now);
    let row = |id: &str| {
        payload.accounts["codex"]
            .profiles
            .iter()
            .find(|row| row.id == id)
            .and_then(|row| row.usage.as_ref())
            .map(|usage| usage.windows.clone())
            .unwrap_or_default()
    };
    assert_eq!(row(MAIN), vec![session_window(88)], "the run's own login moved");
    assert_eq!(row(&work.id), vec![session_window(22)], "the active login did NOT");
    assert_eq!(
        payload.usage["codex"].windows,
        vec![session_window(22)],
        "and the top-level map still reports the active login"
    );

    drop(session);
    live::reset();
    let _ = std::fs::remove_dir_all(&dir);
}

/// EXP-881 — an ATTACHED session widens how long its frame is trusted (a
/// live run republishes every turn), it does not make an old frame
/// current. Past the endpoint's own cadence an idle run's last frame
/// stops answering and the poll takes the question back.
#[test]
fn a_live_snapshot_older_than_the_endpoints_cadence_stops_answering() {
    let _lock = live_lock();
    live::reset();
    let entry = AgentCacheEntry::default();
    let session = live::attach(CodingAgent::Codex, MAIN);
    live::publish(CodingAgent::Codex, MAIN, vec![session_window(4)]);
    let published = crate::run_registry::now_secs();

    assert!(
        live_probe(CodingAgent::Codex, MAIN, &entry, published).is_some(),
        "a frame from this turn answers"
    );
    assert!(
        live_probe(
            CodingAgent::Codex,
            MAIN,
            &entry,
            published + usage_cache::LIVE_ENDPOINT_POLL_SECS - 1,
        )
        .is_some(),
        "and it keeps answering inside the cadence, session attached"
    );
    assert!(
        live_probe(
            CodingAgent::Codex,
            MAIN,
            &entry,
            published + usage_cache::LIVE_ENDPOINT_POLL_SECS,
        )
        .is_none(),
        "past it the session being open is not evidence of anything"
    );

    // Detached, the frame is trusted for the shared TTL and no longer.
    drop(session);
    assert!(
        live_probe(
            CodingAgent::Codex,
            MAIN,
            &entry,
            published + usage_cache::SHARED_TTL_SECS - 1,
        )
        .is_some()
    );
    assert!(
        live_probe(
            CodingAgent::Codex,
            MAIN,
            &entry,
            published + usage_cache::SHARED_TTL_SECS,
        )
        .is_none()
    );
    live::reset();
}

/// EXP-881 — a percentage belongs to the window it was measured in. Once
/// that window's `resets_at` is behind us the frame says nothing about
/// the fresh one, and a stuck 100 % is exactly the number the user is
/// waiting to see fall. An unreadable stamp is not evidence of a reset.
#[test]
fn a_window_whose_reset_has_passed_kills_the_live_snapshot() {
    let _lock = live_lock();
    live::reset();
    let entry = AgentCacheEntry::default();
    let now = crate::run_registry::now_secs();
    let window = |resets: Option<&str>| UsageWindow {
        key: "session".to_string(),
        label: "5h".to_string(),
        percent: 100,
        resets_at: resets.map(str::to_string),
    };

    let session = live::attach(CodingAgent::Codex, MAIN);
    live::publish(
        CodingAgent::Codex,
        MAIN,
        vec![window(Some("2026-09-06T14:00:00.000Z"))],
    );
    assert!(
        live_probe(CodingAgent::Codex, MAIN, &entry, now).is_none(),
        "that window reset long ago"
    );

    live::publish(
        CodingAgent::Codex,
        MAIN,
        vec![window(Some("2099-09-06T14:00:00.000Z"))],
    );
    assert!(live_probe(CodingAgent::Codex, MAIN, &entry, now).is_some());

    // Neither an absent nor an unparsable stamp is evidence of a reset.
    live::publish(CodingAgent::Codex, MAIN, vec![window(None)]);
    assert!(live_probe(CodingAgent::Codex, MAIN, &entry, now).is_some());
    live::publish(CodingAgent::Codex, MAIN, vec![window(Some("soon"))]);
    assert!(live_probe(CodingAgent::Codex, MAIN, &entry, now).is_some());

    drop(session);
    live::reset();
}

/// EXP-881, THE regression — a frame that says exactly what the cache
/// already holds must not restamp it. `apply_outcome` moves
/// `fetched_at`, which is the age every client renders, so re-applying an
/// UNCHANGED frame on a due beat made numbers that had not moved in hours
/// read as freshly fetched. A poll being due is not a reason to apply
/// anything.
#[test]
fn an_unchanged_live_frame_never_restamps_the_numbers() {
    let _lock = live_lock();
    live::reset();
    let dir = usage_dir("live-unchanged");
    let settings = Settings {
        codex_path: "/nonexistent/codex".to_string(),
        ..Settings::default()
    };
    let windows = vec![session_window(46)];
    let now = crate::run_registry::now_secs();

    let mut entry = AgentCacheEntry::default();
    usage_cache::apply_outcome(
        &mut entry,
        PollOutcome::Changed,
        Some(windows.clone()),
        now - 10_000,
        "EARLIER",
    );
    // The identity is known, so this pass owes nobody a probe…
    entry.account = Some(crate::agent_accounts::AgentAccount {
        signed_in: true,
        email: Some("dev@example.com".to_string()),
        ..Default::default()
    });
    // …and a poll IS due, which used to be reason enough to re-apply.
    entry.next_poll_at_secs = now - 1;
    assert!(usage_cache::poll_due(&entry, now));
    let mut cache = usage_cache::UsageCache::default();
    cache.insert(usage_cache::entry_key("codex", MAIN), entry);
    usage_cache::save(&dir, &cache);

    let session = live::attach(CodingAgent::Codex, MAIN);
    live::publish(CodingAgent::Codex, MAIN, windows.clone());

    let payload = collect_if_due(&dir, &settings, &codex_ready_report(), now);
    let usage = payload.usage.get("codex").expect("the cached windows");
    assert_eq!(usage.windows, windows);
    assert_eq!(
        usage.fetched_at, "EARLIER",
        "the numbers keep the age they actually have"
    );
    let stored = usage_cache::load(&dir)
        .get(&usage_cache::entry_key("codex", MAIN))
        .cloned()
        .expect("the entry");
    assert_eq!(stored.fetched_at_secs, now - 10_000, "nothing was restamped");

    drop(session);
    live::reset();
    let _ = std::fs::remove_dir_all(&dir);
}

/// EXP-881 — claude's frame is a SUBSET of the endpoint's report, laid
/// over it by key. That is only sound while the frame is the newer of the
/// two: a report read after the frame already covers the frame's turn, so
/// overlaying it would drag those keys backwards.
#[test]
fn a_live_frame_older_than_the_endpoint_report_stays_under_it() {
    let _lock = live_lock();
    live::reset();
    let window = |percent: u8| UsageWindow {
        key: "session".to_string(),
        label: "5h".to_string(),
        percent,
        resets_at: Some("2099-09-06T14:00:00.000Z".to_string()),
    };
    let session = live::attach(CodingAgent::Claude, MAIN);
    live::publish(CodingAgent::Claude, MAIN, vec![window(55)]);
    let published = crate::run_registry::now_secs();

    let mut entry = AgentCacheEntry::default();
    usage_cache::apply_outcome(
        &mut entry,
        PollOutcome::Changed,
        Some(vec![window(61)]),
        published,
        "REPORT",
    );

    // A report read BEFORE the frame: the frame is the newer word.
    entry.endpoint_fetched_at_secs = Some(published - 1);
    let probe = live_probe(CodingAgent::Claude, MAIN, &entry, published)
        .expect("the frame answers");
    assert_eq!(probe.windows.as_deref(), Some(&[window(55)][..]));

    // Read at the same second or later: the report stands on its own.
    entry.endpoint_fetched_at_secs = Some(published);
    assert!(live_probe(CodingAgent::Claude, MAIN, &entry, published).is_none());
    entry.endpoint_fetched_at_secs = Some(published + 30);
    assert!(live_probe(CodingAgent::Claude, MAIN, &entry, published + 30).is_none());

    // codex's frame is the WHOLE report, so no such question arises.
    let codex = live::attach(CodingAgent::Codex, MAIN);
    live::publish(CodingAgent::Codex, MAIN, vec![window(55)]);
    assert!(live_probe(CodingAgent::Codex, MAIN, &entry, published).is_some());

    drop(codex);
    drop(session);
    live::reset();
}

/// EXP-909 — the identity probe under a live session is still a REQUEST,
/// and a secondary login's requests wait their stagger slot like every
/// other one. Before this, consulting the live registry for every profile
/// would have let a nameless secondary spawn an app-server on any beat,
/// multiplying this machine's request rate by the number of accounts on
/// it — the very thing the stagger exists to stop.
#[cfg(unix)]
#[test]
fn a_secondary_logins_identity_probe_still_waits_its_stagger_slot() {
    use std::os::unix::fs::PermissionsExt as _;

    let _lock = live_lock();
    live::reset();
    let dir = usage_dir("secondary-identity");
    // A stand-in codex that records the ARGV of every spawn (`login
    // status` answers 0 with no output, so both logins read as signed in
    // for the doctor). The identity probe is the one that asks for
    // `app-server`, which is how this test tells it from the doctor's own
    // spawns.
    let marker = dir.join("probed");
    let program = dir.join("codex-stub.sh");
    std::fs::write(
        &program,
        format!("#!/bin/sh\necho \"$@\" >> {}\n", marker.display()),
    )
    .unwrap();
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
    let settings = Settings {
        codex_path: program.to_string_lossy().to_string(),
        ..Settings::default()
    };
    let home = crate::agent_profiles::create(&dir, CodingAgent::Codex).unwrap();
    let other = crate::agent_profiles::create(&dir, CodingAgent::Codex).unwrap();

    // The ambient login is the machine default. `home` is a secondary
    // that IS due a poll and whose identity nobody has named yet — but a
    // sibling secondary was read a second ago, so this beat's secondary
    // slot is already spent and `home` may not poll.
    let now = crate::run_registry::now_secs();
    let mut cache = usage_cache::load(&dir);
    cache.insert(
        usage_cache::entry_key("codex", MAIN),
        cached(vec![session_window(11)], now),
    );
    cache.insert(
        usage_cache::entry_key("codex", &home.id),
        AgentCacheEntry {
            fetched_at_secs: now - 10_000,
            next_poll_at_secs: 0,
            ..AgentCacheEntry::default()
        },
    );
    cache.insert(
        usage_cache::entry_key("codex", &other.id),
        cached(vec![session_window(33)], now - 1),
    );
    usage_cache::save(&dir, &cache);

    // The state the guard is about: a poll IS due for `home`, and its
    // stagger slot is NOT free.
    let eligible = std::collections::BTreeMap::from([
        (usage_cache::entry_key("codex", MAIN), true),
        (usage_cache::entry_key("codex", &home.id), true),
        (usage_cache::entry_key("codex", &other.id), true),
    ]);
    let targets = usage_targets(
        &dir,
        &codex_named_report(),
        &eligible,
        &usage_cache::load(&dir),
        now,
        Forced::None,
    );
    let target = targets
        .iter()
        .find(|target| target.profile == home.id)
        .expect("the secondary is a target");
    assert!(!target.may_poll, "its slot is spent this beat");
    assert!(usage_cache::poll_due(
        usage_cache::load(&dir)
            .get(&usage_cache::entry_key("codex", &home.id))
            .unwrap(),
        now
    ));

    // A run on that secondary login publishes its windows.
    let session = live::attach(CodingAgent::Codex, &home.id);
    live::publish(CodingAgent::Codex, &home.id, vec![session_window(64)]);

    let payload = collect_if_due(&dir, &settings, &codex_named_report(), now);
    let spawns = std::fs::read_to_string(&marker).unwrap_or_default();
    assert!(
        !spawns.contains("app-server"),
        "a secondary login's identity probe waits its slot: {spawns}"
    );
    let windows = payload.accounts["codex"]
        .profiles
        .iter()
        .find(|row| row.id == home.id)
        .and_then(|row| row.usage.as_ref())
        .map(|usage| usage.windows.clone())
        .unwrap_or_default();
    assert_eq!(
        windows,
        vec![session_window(64)],
        "its windows still land — reading them costs nothing"
    );

    drop(session);
    live::reset();
    let _ = std::fs::remove_dir_all(&dir);
}

/// Only codex's probe names the login; a live claude session never owes
/// the identity a request.
#[test]
fn only_a_codex_probe_is_owed_the_identity() {
    assert!(probe_names_account(CodingAgent::Codex));
    assert!(!probe_names_account(CodingAgent::Claude));
    assert_eq!(live_source(CodingAgent::Codex), Some(LiveSource::Whole));
    assert_eq!(live_source(CodingAgent::Claude), Some(LiveSource::Partial));
}

#[test]
fn payload_json_is_absent_when_there_is_nothing_to_say() {
    let empty = AgentStatusPayload::default();
    assert_eq!(empty.accounts_json(), None);
    assert_eq!(empty.usage_json(), None);

    let mut payload = AgentStatusPayload::default();
    payload.usage.insert("claude".into(), AgentUsage::default());
    assert!(payload.usage_json().is_some());
    assert_eq!(payload.accounts_json(), None);
}

/// EXP-792: a forced refresh clears the schedule + shared TTL but stops
/// at the 429 floor.
#[test]
fn force_due_honors_only_the_rate_limit_floor() {
    let mut entry = usage_cache::AgentCacheEntry {
        fetched_at_secs: 1_000,
        next_poll_at_secs: 5_000,
        ..Default::default()
    };
    assert!(!usage_cache::poll_due(&entry, 1_010));
    assert_eq!(usage_cache::force_due(&mut entry, 1_010), Ok(()));
    assert!(usage_cache::poll_due(&entry, 1_010));
    usage_cache::apply_outcome(&mut entry, PollOutcome::RateLimited, None, 1_010, "s");
    assert_eq!(
        entry.rate_limited_until_secs,
        Some(1_010 + usage_cache::RATE_LIMITED_FLOOR_SECS)
    );
    assert_eq!(
        usage_cache::force_due(&mut entry, 1_020),
        Err(1_010 + usage_cache::RATE_LIMITED_FLOOR_SECS)
    );
    assert_eq!(
        usage_cache::force_due(&mut entry, 1_010 + usage_cache::RATE_LIMITED_FLOOR_SECS),
        Ok(())
    );
    // A successful read lifts the floor.
    usage_cache::apply_outcome(&mut entry, PollOutcome::Changed, Some(Vec::new()), 2_000, "s");
    assert_eq!(entry.rate_limited_until_secs, None);
}

/// The two floors a force must NOT wash away.
///
/// EXP-817: while EVERY window sits at 100 % the schedule is pinned to just
/// past the earliest reset, so a forced read there does not spend a
/// request to re-read 100 %. #FEED-304: never further out than
/// `MAX_PIN_SECS` after the read.
///
/// The keychain refusal is kept because `agent_usage_refresh` arrives both
/// from a person pressing Refresh and from a page's periodic one, and the
/// command carries no way to tell them apart: clearing it would let an
/// open Accounts page re-raise the macOS ACL modal on every beat.
#[test]
fn a_force_keeps_the_maxed_reset_pin_and_the_keychain_refusal() {
    let stamp = "2099-09-06T14:00:00.000Z";
    let reset = chrono::DateTime::parse_from_rfc3339(stamp).unwrap().timestamp() as u64;
    let now = reset - 3_600;
    let maxed = vec![
        UsageWindow { key: "session".into(), percent: 100, resets_at: Some(stamp.to_string()), ..Default::default() },
        UsageWindow { key: "weekly".into(), percent: 100, resets_at: Some(stamp.to_string()), ..Default::default() },
    ];
    let mut entry = AgentCacheEntry::default();
    let read = iso_from_unix_secs(now as i64).unwrap();
    usage_cache::apply_outcome(&mut entry, PollOutcome::Changed, Some(maxed), now, &read);
    assert_eq!(entry.earliest_reset_secs, Some(reset), "every window maxed");
    let pinned = now + usage_cache::MAX_PIN_SECS;
    assert_eq!(entry.next_poll_at_secs, pinned);

    assert_eq!(usage_cache::force_due(&mut entry, now + 60), Ok(()));
    assert_eq!(entry.next_poll_at_secs, pinned, "the reset pin survives a force");
    assert_eq!(entry.endpoint_due_at_secs, Some(pinned));
    assert!(!usage_cache::poll_due(&entry, now + 60), "nothing can have moved yet");
    assert!(!usage_cache::live_endpoint_due(&entry, now + 60));
    // Past the pin the same force opens everything.
    assert_eq!(usage_cache::force_due(&mut entry, pinned), Ok(()));
    assert_eq!(entry.next_poll_at_secs, 0);
    assert_eq!(entry.endpoint_due_at_secs, None);
    assert!(usage_cache::poll_due(&entry, pinned));

    // The hour after a refused credential store is the other keeper.
    let mut denied = AgentCacheEntry {
        credential_denied_until_secs: Some(now + usage_cache::CREDENTIAL_DENIED_BACKOFF_SECS),
        ..AgentCacheEntry::default()
    };
    assert_eq!(usage_cache::force_due(&mut denied, now), Ok(()));
    assert_eq!(
        denied.credential_denied_until_secs,
        Some(now + usage_cache::CREDENTIAL_DENIED_BACKOFF_SECS),
        "a force never re-raises the ACL modal"
    );
    assert!(!usage_cache::poll_due(&denied, now));
    assert!(usage_cache::poll_due(
        &denied,
        now + usage_cache::CREDENTIAL_DENIED_BACKOFF_SECS
    ));
}

// -----------------------------------------------------------------
// EXP-808 — the per-profile fan-out
// -----------------------------------------------------------------

/// codex installed, signed in and NAMED — the doctor row a machine with
/// account profiles has (a row is what makes the pass look at profiles
/// at all).
fn codex_named_report() -> DoctorReport {
    let mut report = codex_ready_report();
    report.codex.account = Some(AgentAccount {
        signed_in: true,
        checked_at: String::new(),
        ..AgentAccount::default()
    });
    report
}

/// A cache entry that already holds numbers and is nowhere near due.
fn cached(windows: Vec<UsageWindow>, now: u64) -> AgentCacheEntry {
    AgentCacheEntry {
        usage: Some(AgentUsage {
            fetched_at: "2026-09-09T10:00:00.000Z".to_string(),
            stale: false,
            windows,
        }),
        fetched_at_secs: now,
        next_poll_at_secs: now + 10_000,
        endpoint_due_at_secs: Some(now + 10_000),
        // EXP-881: the ENDPOINT produced this report, so its own stamp is
        // set too — a live frame is only laid over a report it is NEWER
        // than.
        endpoint_fetched_at_secs: Some(now),
        ..AgentCacheEntry::default()
    }
}

/// The login keys `agent-usage.json` holds right now.
fn cache_keys(dir: &std::path::Path) -> Vec<String> {
    let raw = std::fs::read_to_string(dir.join("agent-usage.json")).unwrap_or_default();
    match serde_json::from_str::<Value>(&raw) {
        Ok(Value::Object(object)) => object.keys().cloned().collect(),
        _ => Vec::new(),
    }
}

/// EXP-849 — the health a pass stamps on the wire map: signed out wins
/// outright, a probed login carries the cache's verdict, a never-probed
/// one is `unknown`, the top-level fields mirror the ACTIVE profile, and
/// a login past [`MAX_USAGE_PROFILES`] is flagged `unmonitored` rather
/// than looking like a login with no usage.
#[test]
fn apply_health_stamps_every_row_from_the_probe_cache() {
    use crate::agent_accounts::{AgentProfileEntry, Health};
    let dir = usage_dir("health");
    let mut ids = Vec::new();
    for _ in 0..MAX_USAGE_PROFILES + 1 {
        ids.push(
            crate::agent_profiles::create(&dir, CodingAgent::Claude)
                .unwrap()
                .id,
        );
    }
    let mut cache = usage_cache::UsageCache::default();
    cache.insert(
        usage_cache::entry_key("claude", MAIN),
        AgentCacheEntry {
            health: Some(Health::Ok.as_str().into()),
            ..AgentCacheEntry::default()
        },
    );
    cache.insert(
        usage_cache::entry_key("claude", &ids[0]),
        AgentCacheEntry {
            health: Some(Health::NeedsRelogin.as_str().into()),
            ..AgentCacheEntry::default()
        },
    );
    // A stale `needs_relogin` for a login that has since signed OUT must
    // not outlive the sign-out.
    cache.insert(
        usage_cache::entry_key("claude", &ids[1]),
        AgentCacheEntry {
            health: Some(Health::NeedsRelogin.as_str().into()),
            ..AgentCacheEntry::default()
        },
    );

    let mut accounts = AgentAccounts::new();
    let mut rows = vec![AgentProfileEntry {
        id: MAIN.into(),
        signed_in: true,
        active: true,
        ..AgentProfileEntry::default()
    }];
    for (n, id) in ids.iter().enumerate() {
        rows.push(AgentProfileEntry {
            id: id.clone(),
            signed_in: n != 1,
            ..AgentProfileEntry::default()
        });
    }
    accounts.insert(
        "claude".into(),
        AgentAccount {
            signed_in: true,
            profiles: rows,
            ..AgentAccount::default()
        },
    );
    // A single-login agent: the account row IS the ambient login.
    accounts.insert(
        "codex".into(),
        AgentAccount {
            signed_in: false,
            ..AgentAccount::default()
        },
    );

    apply_health(&mut accounts, &cache, &dir);

    let claude = &accounts["claude"];
    let row = |id: &str| {
        claude
            .profiles
            .iter()
            .find(|row| row.id == id)
            .unwrap()
            .clone()
    };
    assert_eq!(
        row(MAIN).health(),
        Health::Ok
    );
    // The top-level fields mirror the active profile.
    assert_eq!(claude.health(), Health::Ok);
    assert_eq!(row(&ids[0]).health(), Health::NeedsRelogin);
    assert_eq!(row(&ids[1]).health(), Health::SignedOut, "signed out wins");
    // Signed in, never probed.
    assert_eq!(row(&ids[2]).health(), Health::Unknown);
    assert_eq!(accounts["codex"].health(), Health::SignedOut);

    // Exactly the logins past the cap are flagged, and the active one is
    // never among them.
    let unmonitored: Vec<String> = claude
        .profiles
        .iter()
        .filter(|row| row.unmonitored)
        .map(|row| row.id.clone())
        .collect();
    assert_eq!(
        unmonitored.len(),
        claude.profiles.len() - MAX_USAGE_PROFILES,
        "{unmonitored:?}"
    );
    assert!(!unmonitored.contains(&MAIN.to_string()));

    // EXP-1533: a valid long-lived token outranks the browser login's
    // `needs_relogin`; an expired one does not.
    let home = crate::agent_profiles::profile_dir(&dir, CodingAgent::Claude, &ids[0]).unwrap();
    let now = chrono::Utc::now();
    let token = |minted| crate::claude_token::SetupToken::minted(
        "sk-ant-oat01-test-token".into(),
        minted,
        crate::claude_token::TOKEN_LIFETIME_SECS,
    );
    crate::claude_token::write(&home, &token(now)).unwrap();
    apply_health(&mut accounts, &cache, &dir);
    let health = |accounts: &AgentAccounts| {
        accounts["claude"].profiles.iter().find(|row| row.id == ids[0]).unwrap().health()
    };
    assert_eq!(health(&accounts), Health::Ok);
    crate::claude_token::write(&home, &token(now - chrono::Duration::days(400))).unwrap();
    apply_health(&mut accounts, &cache, &dir);
    assert_eq!(health(&accounts), Health::NeedsRelogin);
    let _ = std::fs::remove_dir_all(&dir);
}

/// #EXP-2815 — a launch found the login signed out (`note_signed_out`)
/// while `auth status` still names it (an expired OAuth session keeps its
/// credential file): the wire row says ONE thing, signed out, top level
/// included, and keeps the numbers it holds.
#[test]
fn a_login_the_cache_signed_out_is_never_reported_signed_in() {
    use crate::agent_accounts::{AgentProfileEntry, Health};
    let dir = usage_dir("health-contradicting");
    let mut cache = usage_cache::UsageCache::default();
    cache.insert(
        usage_cache::entry_key("claude", MAIN),
        AgentCacheEntry {
            health: Some(Health::SignedOut.as_str().into()),
            ..AgentCacheEntry::default()
        },
    );
    let usage = AgentUsage {
        fetched_at: "2026-12-15T20:11:48.000Z".into(),
        stale: false,
        windows: vec![session_window(47)],
    };
    let mut accounts = AgentAccounts::new();
    accounts.insert(
        "claude".into(),
        AgentAccount {
            signed_in: true,
            profiles: vec![AgentProfileEntry {
                id: MAIN.into(),
                signed_in: true,
                active: true,
                usage: Some(usage.clone()),
                ..AgentProfileEntry::default()
            }],
            ..AgentAccount::default()
        },
    );
    apply_health(&mut accounts, &cache, &dir);
    let claude = &accounts["claude"];
    assert!(!claude.profiles[0].signed_in);
    assert_eq!(claude.profiles[0].health(), Health::SignedOut);
    assert!(!claude.signed_in, "the top level mirrors the active login");
    assert_eq!(claude.health(), Health::SignedOut);
    assert_eq!(claude.profiles[0].usage.as_ref(), Some(&usage), "the numbers stay");
    let _ = std::fs::remove_dir_all(&dir);
}

/// #EXP-2815 — signing out a login this machine already judged dead never
/// fails on a run still holding it (every request on it fails anyway):
/// nothing left to sign out of is not an error.
#[test]
fn a_dead_login_signs_out_even_with_a_run_on_it() {
    let _lock = live_lock();
    live::reset();
    let dir = usage_dir("sign-out-dead");
    let settings = Settings {
        // `login status` exits non-zero: the re-probe finds nobody.
        codex_path: "/usr/bin/false".to_string(),
        ..Settings::default()
    };
    let report = codex_named_report();
    let work = crate::agent_profiles::create(&dir, CodingAgent::Codex).unwrap();
    let home = crate::agent_profiles::profile_dir(&dir, CodingAgent::Codex, &work.id).unwrap();
    std::fs::write(home.join(crate::agent_login::CODEX_AUTH_FILE), "{}").unwrap();
    usage_cache::note_signed_out(&dir, "codex", &work.id);
    let live = [(CodingAgent::Codex, work.id.clone(), "sess-1".to_string())];
    let outcome = sign_out_profile(&dir, &settings, &report, CodingAgent::Codex, &work.id, &live, 1_800_000_000);
    assert!(outcome.is_ok(), "{:?}", outcome.err());
    assert!(!home.join(crate::agent_login::CODEX_AUTH_FILE).exists());
    assert!(crate::agent_profiles::get(&dir, CodingAgent::Codex, &work.id).is_some(), "the row stays");
    live::reset();
    let _ = std::fs::remove_dir_all(&dir);
}

/// EXP-964 — the rotation prefers a login whose WINDOW reset over one
/// whose numbers are merely older. A third login sitting at "100 %, as of
/// 10h ago" is exactly the row a person is watching, and the
/// oldest-numbers rule alone could leave it behind staler siblings for
/// hours. One per pass still: the stagger between passes is untouched.
#[test]
fn a_reset_due_secondary_wins_the_rotation_slot() {
    let dir = usage_dir("targets-reset");
    let report = codex_named_report();
    let mut eligible = BTreeMap::new();
    eligible.insert(
        usage_cache::entry_key("codex", MAIN),
        true,
    );
    let mut ids = Vec::new();
    for _ in 0..2 {
        let profile =
            crate::agent_profiles::create(&dir, CodingAgent::Codex)
                .unwrap();
        eligible.insert(usage_cache::entry_key("codex", &profile.id), true);
        ids.push(profile.id);
    }
    // The ambient login is the active one; both named logins are
    // secondaries competing for the pass's single slot.
    let now = 1_800_000_000;
    let read_at = now - 36_000;
    // The STALEST login: older numbers, but its window is still open.
    let stale = AgentCacheEntry {
        usage: Some(AgentUsage {
            fetched_at: crate::agent_accounts::iso_from_unix_secs(read_at as i64 - 3_600)
                .expect("a stamp"),
            stale: false,
            windows: vec![UsageWindow {
                key: "session".into(),
                percent: 40,
                resets_at: crate::agent_accounts::iso_from_unix_secs(now as i64 + 3_600),
                ..Default::default()
            }],
        }),
        fetched_at_secs: read_at - 3_600,
        endpoint_fetched_at_secs: Some(read_at - 3_600),
        ..AgentCacheEntry::default()
    };
    // The NEWER login, pinned at 100 % — and its reset came and went.
    let reset = AgentCacheEntry {
        usage: Some(AgentUsage {
            fetched_at: crate::agent_accounts::iso_from_unix_secs(read_at as i64)
                .expect("a stamp"),
            stale: false,
            windows: vec![UsageWindow {
                key: "session".into(),
                percent: 100,
                resets_at: crate::agent_accounts::iso_from_unix_secs(now as i64 - 600),
                ..Default::default()
            }],
        }),
        fetched_at_secs: read_at,
        endpoint_fetched_at_secs: Some(read_at),
        earliest_reset_secs: Some(now - 600),
        // The pin an earlier all-maxed report installed, still holding
        // this login's schedule well past the reset it outlived — the
        // whole EXP-964 shape.
        next_poll_at_secs: now + 10_000,
        ..AgentCacheEntry::default()
    };
    let mut cache = usage_cache::UsageCache::default();
    cache.insert(usage_cache::entry_key("codex", &ids[0]), stale);
    cache.insert(usage_cache::entry_key("codex", &ids[1]), reset.clone());

    let polled: Vec<String> = usage_targets(&dir, &report, &eligible, &cache, now, Forced::None)
        .into_iter()
        .filter(|target| target.may_poll && !target.active)
        .map(|target| target.profile)
        .collect();
    assert_eq!(
        polled,
        vec![ids[1].clone()],
        "the login whose window reset goes first, older numbers or not"
    );

    // With nothing reset-due the old rule stands: the stalest wins.
    let mut open = usage_cache::UsageCache::default();
    open.insert(
        usage_cache::entry_key("codex", &ids[0]),
        cache
            .get(&usage_cache::entry_key("codex", &ids[0]))
            .expect("the stale entry")
            .clone(),
    );
    let mut not_due = reset;
    not_due.usage.as_mut().expect("windows").windows[0].resets_at =
        crate::agent_accounts::iso_from_unix_secs(now as i64 + 600);
    not_due.earliest_reset_secs = Some(now + 600);
    not_due.next_poll_at_secs = 0;
    open.insert(usage_cache::entry_key("codex", &ids[1]), not_due);
    let polled: Vec<String> = usage_targets(&dir, &report, &eligible, &open, now, Forced::None)
        .into_iter()
        .filter(|target| target.may_poll && !target.active)
        .map(|target| target.profile)
        .collect();
    assert_eq!(polled, vec![ids[0].clone()], "back to the stalest-first rule");

    let _ = std::fs::remove_dir_all(&dir);
}

/// EXP-808/EXP-862 — the plan a pass runs: every login of the agent, the
/// ACTIVE one first (so the cap can never truncate it away), at most
/// [`MAX_USAGE_PROFILES`] of them, a login this machine has NEVER read
/// always, and past that at most one non-active login per pass — the one
/// whose numbers are oldest, spaced by [`PROFILE_STAGGER_SECS`].
#[test]
fn the_profile_fan_out_is_capped_ordered_and_spaced() {
    let dir = usage_dir("targets");
    let report = codex_named_report();
    let mut eligible = BTreeMap::new();
    eligible.insert(
        usage_cache::entry_key("codex", MAIN),
        true,
    );
    let mut ids = Vec::new();
    // Two logins past the cap, so the truncation is exercised whatever
    // [`MAX_USAGE_PROFILES`] is set to.
    for _ in 0..MAX_USAGE_PROFILES + 1 {
        let profile =
            crate::agent_profiles::create(&dir, CodingAgent::Codex)
                .unwrap();
        eligible.insert(usage_cache::entry_key("codex", &profile.id), true);
        ids.push(profile.id);
    }
    // The device's default is the LAST profile created: past the cap in
    // list order, so only the ordering keeps it in the plan.
    let active = ids.last().unwrap().clone();
    crate::agent_profiles::note_last_used(&dir, CodingAgent::Codex, &active).unwrap();

    // A machine that has read NOTHING yet: every login it plans to look
    // at is read on this very pass. A fresh account waiting minutes for
    // its rotation slot is what EXP-862 fixed, and the first read is the
    // cheapest one — a machine only gains an account when a person adds
    // one.
    let now = 1_800_000_000;
    let empty = usage_cache::UsageCache::default();
    let targets = usage_targets(&dir, &report, &eligible, &empty, now, Forced::None);
    assert_eq!(
        targets.len(),
        MAX_USAGE_PROFILES,
        "{} logins, {MAX_USAGE_PROFILES} probed",
        ids.len() + 1
    );
    assert_eq!(targets[0].profile, active);
    assert!(targets[0].active && targets[0].may_poll);
    assert!(
        targets.iter().all(|target| target.may_poll),
        "every never-read login is read at once"
    );
    // Every profile carries its config dir.
    assert!(targets.iter().all(|target| target.dir.is_some()));

    // Now every login has numbers, each staler than the last. One pass
    // takes ONE of them: the oldest.
    let mut cache = usage_cache::UsageCache::default();
    let planned: Vec<String> = targets
        .iter()
        .map(|target| target.profile.clone())
        .collect();
    for (age, profile) in planned.iter().enumerate() {
        cache.insert(
            usage_cache::entry_key("codex", profile),
            AgentCacheEntry {
                fetched_at_secs: now - 10_000 - age as u64 * 100,
                ..AgentCacheEntry::default()
            },
        );
    }
    let oldest = planned.last().unwrap().clone();
    let targets = usage_targets(&dir, &report, &eligible, &cache, now, Forced::None);
    let polled: Vec<&str> = targets
        .iter()
        .filter(|target| target.may_poll && !target.active)
        .map(|target| target.profile.as_str())
        .collect();
    assert_eq!(
        polled,
        vec![oldest.as_str()],
        "one secondary per pass, the stalest first"
    );

    // A secondary probed moments ago holds the whole rotation back: the
    // poll floors are per LOGIN, so an unspaced fan-out would multiply
    // this machine's request rate by the number of accounts on it.
    let mut hot = usage_cache::UsageCache::default();
    for profile in &planned {
        hot.insert(
            usage_cache::entry_key("codex", profile),
            AgentCacheEntry {
                fetched_at_secs: now - 1,
                ..AgentCacheEntry::default()
            },
        );
    }
    let targets = usage_targets(&dir, &report, &eligible, &hot, now, Forced::None);
    assert!(
        !targets.iter().any(|target| target.may_poll && !target.active),
        "a secondary probed a second ago spaces the next one out"
    );

    // EXP-881 — a LIVE frame is not a probe. One secondary running a
    // session restamps `fetched_at_secs` on every turn without spending a
    // request; the rotation keys on `endpoint_fetched_at_secs`, so an idle
    // sibling still wins the pass's endpoint slot instead of waiting out
    // somebody else's run.
    let mut live_frames = usage_cache::UsageCache::default();
    for (index, profile) in planned.iter().enumerate() {
        let busy = index == 1;
        live_frames.insert(
            usage_cache::entry_key("codex", profile),
            AgentCacheEntry {
                // The busy login's frames land every turn…
                fetched_at_secs: if busy { now - 1 } else { now - 10_000 - index as u64 * 100 },
                // …but no endpoint answered for anybody in hours.
                endpoint_fetched_at_secs: Some(now - 10_000 - index as u64 * 100),
                ..AgentCacheEntry::default()
            },
        );
    }
    let targets = usage_targets(&dir, &report, &eligible, &live_frames, now, Forced::None);
    let polled: Vec<&str> = targets
        .iter()
        .filter(|target| target.may_poll && !target.active)
        .map(|target| target.profile.as_str())
        .collect();
    assert_eq!(
        polled,
        vec![oldest.as_str()],
        "a live run on one secondary never holds an idle one's slot"
    );

    // A person pressing Refresh is not a beat: the forced login polls
    // whatever the spacing says.
    let forced = ids[0].clone();
    let targets = usage_targets(
        &dir,
        &report,
        &eligible,
        &hot,
        now,
        Forced::Profile(CodingAgent::Codex, &forced),
    );
    assert!(
        targets
            .iter()
            .find(|target| target.profile == forced)
            .unwrap()
            .may_poll
    );

    // A login that cannot answer for usage (signed out, or an API-key
    // claude) is not a target at all — no probe is ever spent on it.
    eligible.insert(usage_cache::entry_key("codex", &ids[0]), false);
    let targets = usage_targets(&dir, &report, &eligible, &empty, now, Forced::None);
    assert!(!targets.iter().any(|target| target.profile == ids[0]));

    let _ = std::fs::remove_dir_all(&dir);
}

/// EXP-808 — the payload: every login's numbers ride its OWN profile row
/// (which is what the web reads first), the top-level `agentUsage` map
/// stays the ACTIVE login's, and a pass never drops the `profiles` array
/// it just built.
#[test]
fn every_profile_reports_its_own_windows_and_the_map_stays_the_active_login() {
    let _lock = live_lock();
    live::reset();
    let dir = usage_dir("profile-windows");
    // `login status` answers 0 with no output = signed in, so both
    // profiles read as real logins without a codex on this machine.
    let settings = Settings {
        codex_path: "/usr/bin/true".to_string(),
        ..Settings::default()
    };
    let work = crate::agent_profiles::create(&dir, CodingAgent::Codex).unwrap();
    let home = crate::agent_profiles::create(&dir, CodingAgent::Codex).unwrap();
    crate::agent_profiles::note_last_used(&dir, CodingAgent::Codex, &work.id).unwrap();

    // Every login already has numbers and none is due, so this pass
    // spends no probe at all — it only has to REPORT. EXP-881: the wall
    // clock, because the live leg below publishes against it and a frame
    // is only current relative to the real instant it was stamped at.
    let now = crate::run_registry::now_secs();
    let mut cache = usage_cache::load(&dir);
    cache.insert(
        usage_cache::entry_key("codex", MAIN),
        cached(vec![session_window(11)], now),
    );
    cache.insert(
        usage_cache::entry_key("codex", &work.id),
        cached(vec![session_window(22)], now),
    );
    cache.insert(
        usage_cache::entry_key("codex", &home.id),
        cached(vec![session_window(33)], now),
    );
    usage_cache::save(&dir, &cache);

    let payload = collect_if_due(&dir, &settings, &codex_named_report(), now);
    let codex = &payload.accounts["codex"];
    assert_eq!(codex.profiles.len(), 3, "the profile rows survive the pass");
    let row = |id: &str| {
        codex
            .profiles
            .iter()
            .find(|row| row.id == id)
            .unwrap_or_else(|| panic!("no row for {id}"))
    };
    let windows = |id: &str| row(id).usage.as_ref().expect("this login's own numbers").windows.clone();
    assert_eq!(windows(MAIN), vec![session_window(11)]);
    assert_eq!(windows(&work.id), vec![session_window(22)]);
    assert_eq!(windows(&home.id), vec![session_window(33)]);
    assert!(row(&work.id).active && !row(&home.id).active);
    assert_eq!(
        payload.usage["codex"].windows,
        vec![session_window(22)],
        "the top-level map is the ACTIVE login's, not the ambient one's"
    );

    // EXP-909 — a live session on the NON-active login. Its frame moves
    // that login's row and nothing else: not its siblings' rows, and not
    // the top-level map, which stays the active login's.
    let session = live::attach(CodingAgent::Codex, &home.id);
    live::publish(CodingAgent::Codex, &home.id, vec![session_window(77)]);
    let payload = collect_if_due(&dir, &settings, &codex_named_report(), now);
    let codex = &payload.accounts["codex"];
    let windows = |id: &str| {
        codex
            .profiles
            .iter()
            .find(|row| row.id == id)
            .unwrap_or_else(|| panic!("no row for {id}"))
            .usage
            .as_ref()
            .expect("this login's own numbers")
            .windows
            .clone()
    };
    assert_eq!(windows(&home.id), vec![session_window(77)], "its own row moved");
    assert_eq!(windows(&work.id), vec![session_window(22)], "the active login did not");
    assert_eq!(
        windows(MAIN),
        vec![session_window(11)],
        "and neither did the ambient one"
    );
    assert_eq!(
        payload.usage["codex"].windows,
        vec![session_window(22)],
        "the map still reports the ACTIVE login"
    );

    drop(session);
    live::reset();
    let _ = std::fs::remove_dir_all(&dir);
}

/// #FEED-304 — the MacBook's yourev login: a secondary read at 100 % on
/// every window, two days before its reset, then forced once (an open
/// Devices page). The force re-pinned it to the reset and no beat ever
/// read it again. Now the beat past the pin's ceiling spends its
/// secondary slot on it.
#[test]
fn a_maxed_secondary_login_is_read_again_after_a_force() {
    let _lock = live_lock();
    live::reset();
    let dir = usage_dir("feed-304-maxed");
    let settings = Settings {
        codex_path: "/usr/bin/true".to_string(),
        ..Settings::default()
    };
    let report = codex_named_report();
    let work = crate::agent_profiles::create(&dir, CodingAgent::Codex).unwrap();
    let home = crate::agent_profiles::create(&dir, CodingAgent::Codex).unwrap();
    crate::agent_profiles::note_last_used(&dir, CodingAgent::Codex, &work.id).unwrap();

    let read_at = 1_795_384_828; // 2026-11-22T22:00:28Z
    let reset = iso_from_unix_secs(1_795_546_800); // 2026-11-24T19:00:00Z
    let maxed = |key: &str| UsageWindow {
        key: key.to_string(),
        label: key.to_string(),
        percent: 100,
        resets_at: reset.clone(),
    };
    let key = usage_cache::entry_key("codex", &home.id);
    let mut entry = AgentCacheEntry::default();
    usage_cache::apply_outcome(
        &mut entry,
        PollOutcome::Changed,
        Some(vec![maxed("weekly"), maxed("model:fable")]),
        read_at,
        &iso_from_unix_secs(read_at as i64).unwrap(),
    );
    entry.endpoint_fetched_at_secs = Some(read_at);
    usage_cache::store_entry(&dir, &key, &entry);

    // The Devices page asks: the pin holds, nothing is spent.
    let payload = force_collect(&dir, &settings, &report, CodingAgent::Codex, &home.id, read_at + 120)
        .expect("no 429 floor");
    let row = |payload: &AgentStatusPayload| {
        payload.accounts["codex"]
            .profiles
            .iter()
            .find(|row| row.id == home.id)
            .and_then(|row| row.usage.clone())
            .expect("the login reports its numbers")
    };
    assert!(!row(&payload).stale);
    let held = usage_cache::load(&dir).get(&key).cloned().unwrap();
    assert_eq!(held.usage, entry.usage, "the pinned login was not read");

    // Half an hour on, a beat reads it (the stand-in codex answers
    // nothing, so the attempt shows as the claimed slot).
    let later = read_at + usage_cache::MAX_PIN_SECS + 300;
    collect_if_due(&dir, &settings, &report, later);
    let after = usage_cache::load(&dir).get(&key).cloned().unwrap();
    assert_eq!(after.fetched_at_secs, later, "the maxed login was read again");

    live::reset();
    let _ = std::fs::remove_dir_all(&dir);
}

/// #FEED-304 — numbers a pass could not refresh ship `stale` once they
/// are an hour old or a window of theirs has reset; the cache's own flag
/// (a failed attempt's backoff) is not touched.
#[test]
fn a_pass_ships_aged_numbers_stale() {
    let _lock = live_lock();
    live::reset();
    let dir = usage_dir("feed-304-stale");
    let settings = Settings {
        codex_path: "/usr/bin/true".to_string(),
        ..Settings::default()
    };
    let report = codex_named_report();
    let work = crate::agent_profiles::create(&dir, CodingAgent::Codex).unwrap();
    let home = crate::agent_profiles::create(&dir, CodingAgent::Codex).unwrap();
    crate::agent_profiles::note_last_used(&dir, CodingAgent::Codex, &work.id).unwrap();

    let now = 1_800_000_000;
    let key = usage_cache::entry_key("codex", &home.id);
    let mut entry = AgentCacheEntry::default();
    usage_cache::apply_outcome(
        &mut entry,
        PollOutcome::Changed,
        Some(vec![UsageWindow {
            key: "weekly".into(),
            label: "Week".into(),
            percent: 40,
            resets_at: iso_from_unix_secs(now as i64 + 86_400),
        }]),
        now - 2 * 3_600,
        &iso_from_unix_secs(now as i64 - 2 * 3_600).unwrap(),
    );
    // A sibling process tried a moment ago: nothing is due on this pass.
    entry.fetched_at_secs = now - 10;
    usage_cache::store_entry(&dir, &key, &entry);

    let payload = collect_if_due(&dir, &settings, &report, now);
    let row = payload.accounts["codex"]
        .profiles
        .iter()
        .find(|row| row.id == home.id)
        .and_then(|row| row.usage.clone())
        .expect("the login reports its numbers");
    assert_eq!(row.windows[0].percent, 40);
    assert!(row.stale, "two-hour-old numbers are not current");
    let held = usage_cache::load(&dir).get(&key).cloned().unwrap();
    assert!(!held.usage.unwrap().stale, "the cache flag means a failed attempt");

    live::reset();
    let _ = std::fs::remove_dir_all(&dir);
}

/// EXP-862 — a machine that has read nothing reads every login it plans
/// to look at on its first beat (nobody waits minutes for an account they
/// just added), and from then on one beat claims the active login plus at
/// most one secondary slot: the poll floors are per LOGIN, so an unspaced
/// fan-out would multiply this machine's request rate by the number of
/// accounts on it.
#[test]
fn a_first_beat_reads_every_login_then_one_secondary_per_window() {
    let _lock = live_lock();
    live::reset();
    let dir = usage_dir("stagger-claims");
    let settings = Settings {
        codex_path: "/usr/bin/true".to_string(),
        ..Settings::default()
    };
    let report = codex_named_report();
    let work = crate::agent_profiles::create(&dir, CodingAgent::Codex).unwrap();
    let home = crate::agent_profiles::create(&dir, CodingAgent::Codex).unwrap();
    crate::agent_profiles::note_last_used(&dir, CodingAgent::Codex, &work.id).unwrap();

    // Nothing cached: all three logins are read on this pass.
    let now = 1_800_000_000;
    collect_if_due(&dir, &settings, &report, now);
    let claimed = cache_keys(&dir);
    assert_eq!(claimed.len(), 3, "3 never-read logins, 3 probed: {claimed:?}");
    for id in [MAIN, &work.id, &home.id] {
        assert!(claimed.contains(&usage_cache::entry_key("codex", id)), "{id}");
    }

    // Every login now has an entry, and the probes just spent space the
    // next secondary out: a beat inside the window moves only the active
    // login's slot.
    let before: Vec<u64> = [work.id.as_str(), home.id.as_str()]
        .iter()
        .map(|id| {
            usage_cache::load(&dir)
                .get(&usage_cache::entry_key("codex", id))
                .unwrap()
                .next_poll_at_secs
        })
        .collect();
    collect_if_due(&dir, &settings, &report, now + 1);
    let cache = usage_cache::load(&dir);
    let after: Vec<u64> = [work.id.as_str(), home.id.as_str()]
        .iter()
        .map(|id| {
            cache
                .get(&usage_cache::entry_key("codex", id))
                .unwrap()
                .next_poll_at_secs
        })
        .collect();
    assert_eq!(before, after, "no secondary is re-probed inside the window");
    live::reset();
    let _ = std::fs::remove_dir_all(&dir);
}

/// EXP-808 — a forced refresh names a LOGIN, not just an agent: the
/// profile's own slot is the one that is cleared and re-read, and an id
/// this machine does not have falls back to the ambient login rather
/// than refreshing nothing at all.
#[test]
fn a_forced_refresh_targets_one_profile() {
    let _lock = live_lock();
    live::reset();
    let dir = usage_dir("force-profile");
    let settings = Settings {
        codex_path: "/usr/bin/true".to_string(),
        ..Settings::default()
    };
    let report = codex_named_report();
    let work = crate::agent_profiles::create(&dir, CodingAgent::Codex).unwrap();
    crate::agent_profiles::note_last_used(&dir, CodingAgent::Codex, &work.id).unwrap();

    // Everything is fresh and far from due, so only a FORCED login moves.
    let now = 1_800_000_000;
    let mut cache = usage_cache::load(&dir);
    for id in [MAIN, work.id.as_str()] {
        cache.insert(
            usage_cache::entry_key("codex", id),
            cached(vec![session_window(7)], now),
        );
    }
    usage_cache::save(&dir, &cache);

    force_collect(
        &dir,
        &settings,
        &report,
        CodingAgent::Codex,
        MAIN,
        now,
    )
    .unwrap();
    let cache = usage_cache::load(&dir);
    let system = cache
        .get(&usage_cache::entry_key("codex", MAIN))
        .unwrap()
        .clone();
    let active = cache.get(&usage_cache::entry_key("codex", &work.id)).unwrap();
    assert_eq!(system.fetched_at_secs, now, "the named login was re-read");
    assert!(
        system.usage.as_ref().is_some_and(|usage| usage.stale),
        "the probe failed, so its numbers dimmed — it ran"
    );
    assert_eq!(
        active.fetched_at_secs, now,
        "the active login's slot is untouched by another login's refresh"
    );
    assert!(active.usage.as_ref().is_some_and(|usage| !usage.stale));

    // An unknown id (a picker that raced a deletion) refreshes the
    // ambient login instead of refusing.
    assert!(force_collect(&dir, &settings, &report, CodingAgent::Codex, "deadbeef", now + 1).is_ok());
    live::reset();
    let _ = std::fs::remove_dir_all(&dir);
}

/// EXP-862 — "Remove account": the machine's copy of ONE login goes (its
/// profile dir and its index row), the account itself is untouched, and
/// two things are refused: an id this machine does not have, and an
/// account a live run here is still using.
#[test]
fn removing_an_account_deletes_only_this_machines_login() {
    let _lock = live_lock();
    live::reset();
    let dir = usage_dir("remove-profile");
    let settings = Settings {
        codex_path: "/usr/bin/true".to_string(),
        ..Settings::default()
    };
    let report = codex_named_report();
    let now = 1_800_000_000;
    let work = crate::agent_profiles::create(&dir, CodingAgent::Codex).unwrap();
    crate::agent_profiles::note_last_used(&dir, CodingAgent::Codex, &work.id).unwrap();
    let dir_on_disk = crate::agent_profiles::profile_dir(&dir, CodingAgent::Codex, &work.id)
        .expect("the profile has a config dir");
    let mut cache = usage_cache::load(&dir);
    cache.insert(
        usage_cache::entry_key("codex", &work.id),
        cached(vec![session_window(42)], now),
    );
    usage_cache::save(&dir, &cache);

    let remove = |profile: &str, live: &[(CodingAgent, String, String)]| {
        remove_profile(&dir, &settings, &report, CodingAgent::Codex, profile, live, now)
            .map(|(payload, _)| payload)
    };

    assert_eq!(
        remove("deadbeef", &[]).unwrap_err(),
        "No such codex account on this machine."
    );
    // The guard is per (agent, profile): the same id on the OTHER agent is
    // not this login.
    assert_eq!(
        remove(&work.id, &[(CodingAgent::Codex, work.id.clone(), "803f235d-cce0".to_string())]).unwrap_err(),
        "A live session on this machine still uses that account (803f235d). End it first."
    );
    // Nothing was touched by any of those refusals.
    assert!(dir_on_disk.is_dir());

    assert!(remove(&work.id, &[(CodingAgent::Claude, work.id.clone(), "sess-1".to_string())]).is_ok());
    assert!(
        crate::agent_profiles::get(&dir, CodingAgent::Codex, &work.id).is_none(),
        "the index row is gone"
    );
    assert!(!dir_on_disk.exists(), "the credentials went with it");
    assert_eq!(
        crate::agent_profiles::active_profile(&dir, CodingAgent::Codex).as_deref(),
        Some(MAIN),
        "the last used login falls back to the first profile"
    );
    assert!(
        usage_cache::load(&dir)
            .get(&usage_cache::entry_key("codex", &work.id))
            .is_none(),
        "its numbers and its identity go with it"
    );
    live::reset();
    let _ = std::fs::remove_dir_all(&dir);
}

/// EXP-1137: a sign-out keeps the profile and refuses exactly what the
/// removal refuses. (The sign-out itself runs the agent CLI, or deletes
/// codex's credential file — `agent_login`'s tests cover the file; the
/// refusals here never reach it.)
#[test]
fn a_sign_out_refuses_an_unknown_or_live_login_before_touching_anything() {
    let _lock = live_lock();
    live::reset();
    let dir = usage_dir("sign-out-refusals");
    let settings = Settings {
        codex_path: "/usr/bin/true".to_string(),
        ..Settings::default()
    };
    let report = codex_named_report();
    let now = 1_800_000_000;
    let work = crate::agent_profiles::create(&dir, CodingAgent::Codex).unwrap();
    let home = crate::agent_profiles::profile_dir(&dir, CodingAgent::Codex, &work.id).unwrap();
    std::fs::write(home.join(crate::agent_login::CODEX_AUTH_FILE), "{}").unwrap();
    let sign_out = |profile: &str, live: &[(CodingAgent, String, String)]| {
        sign_out_profile(&dir, &settings, &report, CodingAgent::Codex, profile, live, now)
    };
    assert_eq!(
        sign_out("deadbeef", &[]).unwrap_err(),
        "No such codex account on this machine."
    );
    assert_eq!(
        sign_out(&work.id, &[(CodingAgent::Codex, work.id.clone(), "sess-1".to_string())]).unwrap_err(),
        live_run_uses_account(&["sess-1"])
    );
    assert!(
        home.join(crate::agent_login::CODEX_AUTH_FILE).exists(),
        "nothing was touched by a refusal"
    );
    live::reset();
    let _ = std::fs::remove_dir_all(&dir);
}

// -----------------------------------------------------------------
// EXP-852 — claude's keep-alive
// -----------------------------------------------------------------

/// claude installed, signed in and NAMED — the doctor row a machine with
/// account profiles has (a row is what makes the pass look at profiles at
/// all; [`DoctorReport::agent_accounts`] carries only the agents whose
/// check named one).
fn claude_named_report() -> DoctorReport {
    let mut report = claude_ready_report();
    report.claude.account = Some(AgentAccount {
        signed_in: true,
        checked_at: String::new(),
        ..AgentAccount::default()
    });
    report
}

/// A stand-in `claude` whose `auth status` answers as a signed-in
/// claude.ai subscription on first-party Anthropic — what makes an account
/// PROFILE usage-eligible, and therefore a login a pass looks at at all.
#[cfg(unix)]
fn claude_auth_stub(dir: &std::path::Path) -> String {
    use std::os::unix::fs::PermissionsExt as _;
    let program = dir.join("claude-stub.sh");
    std::fs::write(
        &program,
        "#!/bin/sh\necho '{\"loggedIn\":true,\"authMethod\":\"claude.ai\",\"apiProvider\":\"firstParty\",\"email\":\"dev@acme.test\",\"subscriptionType\":\"max\"}'\n",
    )
    .unwrap();
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
    program.to_string_lossy().to_string()
}

/// A machine with one NAMED claude account beside the ambient login, both
/// holding numbers too fresh to be due — so the only thing a beat can
/// still do is the keep-alive.
///
/// The named login's token sits inside [`usage_cache::CLAUDE_REFRESH_MARGIN_SECS`];
/// the ambient one's is a month out, deliberately: its config dir is this
/// MACHINE's own `~/.claude`, and no test may go near it.
///
/// The `+60 s` expiry sits INSIDE the refresh margin, so every login the
/// fixture creates is due on its first beat; `expire_claude_login` moves
/// it into the past for the cases that need a dead token.
#[cfg(unix)]
fn claude_keep_alive_fixture(
    tag: &str,
    now: u64,
) -> (
    std::path::PathBuf,
    Settings,
    crate::agent_profiles::AgentProfile,
) {
    let dir = usage_dir(tag);
    let settings = Settings {
        claude_path: claude_auth_stub(&dir),
        ..Settings::default()
    };
    let work = crate::agent_profiles::create(&dir, CodingAgent::Claude).unwrap();
    // A store the step could READ but never spend: an access token and no
    // refresh token at all. It is what keeps these tests honest — a gate
    // that wrongly fired would answer `NoRefreshToken` and stamp
    // `refresh_backoff_until_secs`, which `assert_never_kept_alive`
    // refuses — and it does it without a request ever leaving the machine.
    std::fs::write(
        crate::agent_profiles::profile_dir(&dir, CodingAgent::Claude, &work.id)
            .expect("the profile has a config dir")
            .join(".credentials.json"),
        format!(
            r#"{{"claudeAiOauth":{{"accessToken":"at-1","expiresAt":{}}}}}"#,
            (now as i64 + 60) * 1000
        ),
    )
    .unwrap();
    let mut cache = usage_cache::load(&dir);
    cache.insert(
        usage_cache::entry_key("claude", MAIN),
        AgentCacheEntry {
            claude_expires_at_ms: Some((now as i64 + 30 * 86_400) * 1000),
            ..cached(vec![session_window(5)], now)
        },
    );
    cache.insert(
        usage_cache::entry_key("claude", &work.id),
        AgentCacheEntry {
            claude_expires_at_ms: Some((now as i64 + 60) * 1000),
            ..cached(vec![session_window(9)], now)
        },
    );
    usage_cache::save(&dir, &cache);
    (dir, settings, work)
}

/// Nothing was taken and nothing was recorded for `profile` — the
/// assertion every "the keep-alive did not run" test makes.
#[cfg(unix)]
fn assert_never_kept_alive(dir: &std::path::Path, profile: &str) {
    let config_dir = crate::agent_profiles::profile_dir(dir, CodingAgent::Claude, profile)
        .expect("the profile has a config dir");
    assert!(
        !config_dir
            .join(crate::claude_oauth::REFRESH_LOCK_NAME)
            .exists(),
        "no refresh lock was ever taken under {}",
        config_dir.display()
    );
    let entry = usage_cache::load(dir)
        .get(&usage_cache::entry_key("claude", profile))
        .cloned()
        .expect("the login's cache entry");
    assert_eq!(entry.refresh_backoff_until_secs, None, "no refresh state");
    assert_eq!(entry.refreshed_at_secs, None, "no rotation was stamped");
    assert!(entry.dead_refresh_tokens.is_empty());
    assert_eq!(entry.credential_denied_until_secs, None);
}

/// EXP-881 — the MIRROR of [`assert_never_kept_alive`]: a refresh was
/// attempted for `profile`. The fixture's store holds an access token and
/// no refresh token, so the attempt cannot spend a grant and cannot leave
/// the machine; what it does leave is `NoRefreshToken`'s backoff, which is
/// the proof the gate fired.
#[cfg(unix)]
fn assert_refresh_attempted(dir: &std::path::Path, profile: &str) {
    let entry = usage_cache::load(dir)
        .get(&usage_cache::entry_key("claude", profile))
        .cloned()
        .expect("the login's cache entry");
    assert!(
        entry.refresh_backoff_until_secs.is_some(),
        "the keep-alive step ran and recorded its outcome"
    );
}

/// EXP-881 — put `profile`'s token in the PAST, in both places the
/// collector reads it: the store the step opens and the cached expiry the
/// gate keys on.
#[cfg(unix)]
fn expire_claude_login(dir: &std::path::Path, profile: &str, now: u64) {
    let expired = (now as i64 - 60) * 1000;
    std::fs::write(
        crate::agent_profiles::profile_dir(dir, CodingAgent::Claude, profile)
            .expect("the profile has a config dir")
            .join(".credentials.json"),
        format!(r#"{{"claudeAiOauth":{{"accessToken":"at-1","expiresAt":{expired}}}}}"#),
    )
    .unwrap();
    let mut cache = usage_cache::load(dir);
    let key = usage_cache::entry_key("claude", profile);
    let mut entry = cache.get(&key).cloned().expect("the login's cache entry");
    entry.claude_expires_at_ms = Some(expired);
    cache.insert(key, entry);
    usage_cache::save(dir, &cache);
}

/// EXP-852/EXP-909 — ONE refresh path, no setting: a login whose token
/// sits inside the refresh margin is rotated on the beat, before its
/// numbers are read.
#[cfg(unix)]
#[test]
fn a_login_inside_the_refresh_margin_is_rotated_on_the_beat() {
    let _lock = live_lock();
    live::reset();
    let now = 1_800_000_000;
    let (dir, settings, work) = claude_keep_alive_fixture("refresh-margin", now);
    crate::agent_profiles::note_last_used(&dir, CodingAgent::Claude, &work.id).unwrap();
    assert!(
        usage_cache::claude_refresh_due(
            usage_cache::load(&dir)
                .get(&usage_cache::entry_key("claude", &work.id))
                .unwrap(),
            now
        ),
        "the fixture's login is due"
    );

    collect_if_due(&dir, &settings, &claude_named_report(), now);

    assert_refresh_attempted(&dir, &work.id);
    live::reset();
    let _ = std::fs::remove_dir_all(&dir);
}

/// ONE refresh actor per login, machine-wide: the daemon beside the IDE
/// holds this login's claim, so this pass leaves the credential alone
/// rather than rotating a token the holder is already replacing.
#[cfg(unix)]
#[test]
fn a_held_refresh_claim_parks_the_claude_refresh() {
    let _lock = live_lock();
    live::reset();
    let now = 1_800_000_000;
    let (dir, settings, work) = claude_keep_alive_fixture("keep-alive-claim", now);
    crate::agent_profiles::note_last_used(&dir, CodingAgent::Claude, &work.id).unwrap();
    // The sibling process's claim, taken a moment ago (pid + when).
    std::fs::write(
        dir.join(format!("claude-{}.refresh.claim", work.id)),
        format!("4242 {now}"),
    )
    .unwrap();

    collect_if_due(&dir, &settings, &claude_named_report(), now);

    assert_never_kept_alive(&dir, &work.id);
    live::reset();
    let _ = std::fs::remove_dir_all(&dir);
}

/// EXP-909 — a PARKED login (added and signed in here, never the device
/// default, never run here) is refreshed like any other: its numbers are
/// shown on the Devices page like everybody's, and a token left to expire
/// would paint them `Needs re-login`.
#[cfg(unix)]
#[test]
fn a_parked_login_is_refreshed_like_any_other() {
    let _lock = live_lock();
    live::reset();
    let now = 1_800_000_000;
    let (dir, settings, work) = claude_keep_alive_fixture("refresh-parked", now);
    // MAIN stays the last used login, so `work` is a login this machine
    // merely HOLDS…
    assert_eq!(
        crate::agent_profiles::active_profile(&dir, CodingAgent::Claude).as_deref(),
        Some(MAIN)
    );
    // …and no recorded run ever named it.
    assert!(crate::run_registry::all(&dir).is_empty());

    collect_if_due(&dir, &settings, &claude_named_report(), now);

    assert_refresh_attempted(&dir, &work.id);
    live::reset();
    let _ = std::fs::remove_dir_all(&dir);
}

/// EXP-881 — an EXPIRED token is rotated before its numbers are read:
/// every usage read on it 401s and a 401 is painted as `Needs re-login`,
/// so the rotation is the only way to tell a working account from a
/// broken one.
#[cfg(unix)]
#[test]
fn an_expired_login_is_rotated_before_its_numbers_are_read() {
    let _lock = live_lock();
    live::reset();
    let now = 1_800_000_000;
    let (dir, settings, work) = claude_keep_alive_fixture("expired-login", now);
    crate::agent_profiles::note_last_used(&dir, CodingAgent::Claude, &work.id).unwrap();
    expire_claude_login(&dir, &work.id, now);
    // An expired token is trivially inside the margin, so the ONE gate
    // says due (EXP-909 folded the separate "already expired" predicate
    // into it).
    assert!(usage_cache::claude_refresh_due(
        usage_cache::load(&dir)
            .get(&usage_cache::entry_key("claude", &work.id))
            .unwrap(),
        now
    ));

    collect_if_due(&dir, &settings, &claude_named_report(), now);

    assert_refresh_attempted(&dir, &work.id);
    live::reset();
    let _ = std::fs::remove_dir_all(&dir);
}

/// EXP-881 — the point of rotating an expired token: the login stops
/// reading `Needs re-login`. A rotation lands, the FAILED backoff it was
/// sitting behind is released so the read happens on this beat, and the
/// read's answer (a 200) is what sets the health — there is no new health
/// code anywhere, just an account that can answer again.
///
/// The usage GET has no URL seam ([`CLAUDE_USAGE_URL`] is a const), so the
/// 200 is folded in through [`usage_cache::apply_outcome`] exactly as
/// `probe_agent` would; the rotation itself is the real machinery against
/// a canned token endpoint.
#[test]
fn an_expired_login_that_rotates_stops_reading_needs_relogin() {
    let dir = usage_dir("expired-rotates");
    let now = 1_800_000_000;
    let expired = (now as i64 - 60) * 1000;
    std::fs::write(
        dir.join(".credentials.json"),
        format!(
            r#"{{"claudeAiOauth":{{"accessToken":"at-old","refreshToken":"rt-1","expiresAt":{expired}}}}}"#
        ),
    )
    .unwrap();
    let (base, _requests) = crate::test_support::canned_server_recording(vec![(
        200,
        r#"{"access_token":"at-new","refresh_token":"rt-2","expires_in":28800}"#.to_string(),
    )]);

    // Where the login stood: a 401 named it broken and dimmed its numbers.
    let mut entry = AgentCacheEntry::default();
    usage_cache::apply_outcome(
        &mut entry,
        PollOutcome::Changed,
        Some(vec![session_window(12)]),
        now - 10_000,
        "EARLIER",
    );
    usage_cache::apply_outcome(&mut entry, PollOutcome::Unauthorized, None, now - 1, "EARLIER");
    assert_eq!(
        entry.health.as_deref(),
        Some(crate::agent_accounts::Health::NeedsRelogin.as_str())
    );
    assert!(entry.usage.as_ref().unwrap().stale, "and the bar is dimmed");
    assert!(!usage_cache::poll_due(&entry, now), "behind the failure's wall");
    assert!(usage_cache::claude_refresh_due(&entry, now), "and the token is due");

    // The rotation, through the real step against the canned endpoint.
    let token = claude_keep_alive_step_at(&base, Some(&dir), &mut entry, now);
    assert_eq!(token.as_deref(), Some("at-new"));
    assert!(
        entry.claude_expires_at_ms.unwrap() > (now as i64) * 1000,
        "a live token now"
    );
    usage_cache::note_token_rotated(&mut entry, now);
    assert!(
        entry.next_poll_at_secs <= now,
        "the wall the FAILURE put up is down"
    );
    // What is left is only the machine-wide shared TTL, which every read
    // waits out — the login is no longer serving out a five-minute
    // failure backoff for a token that has since been replaced.
    assert!(usage_cache::poll_due(&entry, now + usage_cache::SHARED_TTL_SECS));

    // And the read the new token buys answers — which is the health.
    usage_cache::apply_outcome(
        &mut entry,
        PollOutcome::Changed,
        Some(vec![session_window(12)]),
        now,
        "NOW",
    );
    assert_eq!(
        entry.health.as_deref(),
        Some(crate::agent_accounts::Health::Ok.as_str()),
        "the account was never broken, its token was"
    );
    assert!(!entry.usage.as_ref().unwrap().stale);

    let _ = std::fs::remove_dir_all(&dir);
}

/// EXP-852 — the step itself, through the real `claude_oauth` machinery
/// against a local token endpoint: a token inside the margin is rotated
/// under the CLI's own locks, exactly ONE grant is spent, the rotated pair
/// lands in the store it came from, and the access token comes back for
/// the usage GET to ride (so the probe skips a second store read).
#[test]
fn a_used_profile_refreshes_through_the_step() {
    let dir = usage_dir("keep-alive-step");
    let now = 1_700_000_000u64;
    seed_claude_credentials(&dir, (now as i64 + 60) * 1000);
    let (base, requests) = crate::test_support::canned_server_recording(vec![(
        200,
        r#"{"access_token":"at-2","refresh_token":"rt-2","expires_in":3600}"#.to_string(),
    )]);

    let mut entry = AgentCacheEntry::default();
    let token = claude_keep_alive_step_at(&base, Some(&dir), &mut entry, now);

    assert_eq!(
        token.as_deref(),
        Some("at-2"),
        "the probe rides the new token"
    );
    assert_eq!(requests.lock().unwrap().len(), 1, "exactly one POST");
    assert_eq!(
        entry.claude_expires_at_ms,
        Some(now as i64 * 1000 + 3_600_000),
        "the gate now schedules off the NEW expiry"
    );
    assert_eq!(entry.refreshed_at_secs, Some(now));
    assert_eq!(entry.refresh_backoff_until_secs, None);
    assert_eq!(
        entry.health, None,
        "a rotation is not the probe's verdict (EXP-849)"
    );
    assert!(
        !usage_cache::claude_refresh_due(&entry, now),
        "and it is done"
    );

    let stored = stored_claude_credentials(&dir);
    assert_eq!(stored["claudeAiOauth"]["accessToken"], "at-2");
    assert_eq!(stored["claudeAiOauth"]["refreshToken"], "rt-2");
    assert_eq!(
        stored["claudeAiOauth"]["subscriptionType"], "max",
        "the keys we do not understand survive"
    );
    assert!(
        !dir.join(crate::claude_oauth::REFRESH_LOCK_NAME).exists(),
        "the lock is released"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// A dead grant is the ONE failure that is the account's own answer: the
/// login is flagged `needs_relogin`, the marker is remembered so a restart
/// never re-spends it, and the backoff keeps the next beats off the store.
#[test]
fn an_invalid_grant_marks_the_login_needs_relogin() {
    let dir = usage_dir("keep-alive-dead");
    let now = 1_700_000_000u64;
    seed_claude_credentials(&dir, (now as i64 + 60) * 1000);
    let (base, requests) = crate::test_support::canned_server_recording(vec![(
        400,
        r#"{"error":"invalid_grant"}"#.to_string(),
    )]);

    let mut entry = AgentCacheEntry::default();
    assert_eq!(
        claude_keep_alive_step_at(&base, Some(&dir), &mut entry, now),
        None
    );

    assert_eq!(
        entry.health.as_deref(),
        Some(crate::agent_accounts::Health::NeedsRelogin.as_str())
    );
    assert_eq!(
        entry.dead_refresh_tokens,
        vec![crate::claude_oauth::dead_marker("rt-1")]
    );
    assert_eq!(
        entry.refresh_backoff_until_secs,
        Some(now + usage_cache::REFRESH_UNSUPPORTED_BACKOFF_SECS),
        "the dead marker alone would still cost a store read every beat"
    );
    assert_eq!(requests.lock().unwrap().len(), 1);
    // The store is untouched: a dead grant never rewrites a credential.
    assert_eq!(
        stored_claude_credentials(&dir)["claudeAiOauth"]["accessToken"],
        "at-1"
    );

    // The next beat recognises the grant before it reaches the endpoint.
    assert_eq!(
        claude_keep_alive_step_at(&base, Some(&dir), &mut entry, now + 1),
        None
    );
    assert_eq!(
        requests.lock().unwrap().len(),
        1,
        "a dead grant is never POSTed twice"
    );
    assert_eq!(entry.dead_refresh_tokens.len(), 1, "moved, not duplicated");
    let _ = std::fs::remove_dir_all(&dir);
}

/// A file-backed `.credentials.json` under `config_dir` — the store shape
/// an account profile keeps beside its config.
/// A document with no `expiresAt` cannot be scheduled off its expiry and
/// is never refreshed on a guess, so the keep-alive backs it off for an
/// hour instead of re-reading the store (on macOS: the keychain) on every
/// 30 s beat.
#[test]
fn a_login_with_no_expiry_backs_off_an_hour_instead_of_polling_the_store() {
    let dir = usage_dir("keep-alive-no-expiry");
    let now = 1_700_000_000u64;
    std::fs::write(
        dir.join(".credentials.json"),
        serde_json::json!({
            "claudeAiOauth": { "accessToken": "at-1", "refreshToken": "rt-1" }
        })
        .to_string(),
    )
    .unwrap();
    let (base, requests) = crate::test_support::canned_server_recording(vec![]);

    let mut entry = AgentCacheEntry::default();
    assert!(usage_cache::claude_refresh_due(&entry, now), "never read: look once");
    let token = claude_keep_alive_step_at(&base, Some(&dir), &mut entry, now);

    assert_eq!(token.as_deref(), Some("at-1"), "the stored token serves");
    assert!(requests.lock().unwrap().is_empty(), "no POST on a guess");
    assert_eq!(entry.claude_expires_at_ms, None, "the read saw no expiry");
    assert_eq!(
        entry.refresh_backoff_until_secs,
        Some(now + usage_cache::REFRESH_UNSUPPORTED_BACKOFF_SECS)
    );
    assert!(!usage_cache::claude_refresh_due(&entry, now + 30), "the next beat skips the store");
    assert!(usage_cache::claude_refresh_due(
        &entry,
        now + usage_cache::REFRESH_UNSUPPORTED_BACKOFF_SECS
    ));
    assert_eq!(entry.health, None, "not the account's answer");
    let _ = std::fs::remove_dir_all(&dir);
}

fn seed_claude_credentials(dir: &std::path::Path, expires_at_ms: i64) {
    std::fs::write(
        dir.join(".credentials.json"),
        serde_json::json!({
            "claudeAiOauth": {
                "accessToken": "at-1",
                "refreshToken": "rt-1",
                "expiresAt": expires_at_ms,
                "subscriptionType": "max",
            }
        })
        .to_string(),
    )
    .unwrap();
}

fn stored_claude_credentials(dir: &std::path::Path) -> Value {
    serde_json::from_str(&std::fs::read_to_string(dir.join(".credentials.json")).unwrap())
        .unwrap()
}

/// EXP-1005 — the cache read back in the picker's shape: keys map to the
/// three window kinds, ISO resets become unix ms, health and identity
/// ride along, and a login never probed reads `unknown` (never picked).
#[test]
fn the_profile_snapshot_maps_the_cache_into_the_pickers_shape() {
    let dir = usage_dir("snapshot-shape");
    let work = crate::agent_profiles::create(&dir, CodingAgent::Codex).unwrap();
    let now = 1_800_000_000;
    let mut cache = usage_cache::load(&dir);
    let mut entry = cached(
        vec![
            session_window(42),
            UsageWindow {
                key: "weekly".to_string(),
                label: "Week".to_string(),
                percent: 7,
                resets_at: None,
            },
            UsageWindow {
                key: "model:fable".to_string(),
                label: "Fable".to_string(),
                percent: 100,
                resets_at: Some("2099-09-06T14:00:00.000Z".to_string()),
            },
            UsageWindow {
                key: "credits".to_string(),
                label: "Credits".to_string(),
                percent: 1,
                resets_at: None,
            },
        ],
        now,
    );
    entry.health = Some("ok".to_string());
    entry.account = Some(crate::agent_accounts::AgentAccount {
        signed_in: true,
        email: Some("work@example.com".to_string()),
        ..Default::default()
    });
    cache.insert(usage_cache::entry_key("codex", &work.id), entry);
    usage_cache::save(&dir, &cache);

    let profiles = profile_usage_snapshot(CodingAgent::Codex, &dir);
    // The ACTIVE login first (ties in the picker keep it).
    assert_eq!(profiles[0].profile_id, MAIN);
    assert_eq!(profiles[0].health, crate::agent_accounts::Health::Unknown);
    assert!(!profiles[0].signed_in, "never probed: never picked");
    assert_eq!(profiles[0].name, "No email");
    let row = &profiles[1];
    assert_eq!(row.profile_id, work.id);
    assert_eq!(row.health, crate::agent_accounts::Health::Ok);
    assert!(row.signed_in);
    // Named by the probed email (`accountName`).
    assert_eq!(row.name, "work@example.com");
    assert_eq!(row.windows.session.as_ref().map(|w| w.percent), Some(42));
    assert!(row.windows.session.as_ref().unwrap().resets_at.is_some());
    assert_eq!(row.windows.weekly.as_ref().map(|w| (w.percent, w.resets_at)), Some((7, None)));
    assert_eq!(row.windows.model.get("fable").map(|w| w.percent), Some(100));
    assert_eq!(row.windows.model.len(), 1, "credits is not a model window");
}

/// EXP-1005 — a wall's forced collection re-reads EVERY monitored login
/// of the agent in one pass, past the schedule and the shared TTL that
/// hold a beat back (the stagger too), and never a login inside its 429
/// floor.
#[test]
fn collect_now_re_reads_every_profile_of_the_agent_past_the_floors() {
    let _lock = live_lock();
    live::reset();
    let dir = usage_dir("collect-now");
    let settings = Settings {
        codex_path: "/usr/bin/true".to_string(),
        ..Settings::default()
    };
    let report = codex_named_report();
    let work = crate::agent_profiles::create(&dir, CodingAgent::Codex).unwrap();
    let home = crate::agent_profiles::create(&dir, CodingAgent::Codex).unwrap();
    let now = 1_800_000_000;
    let mut cache = usage_cache::load(&dir);
    for id in [MAIN, work.id.as_str(), home.id.as_str()] {
        cache.insert(
            usage_cache::entry_key("codex", id),
            cached(vec![session_window(7)], now),
        );
    }
    // The 429 floor is the endpoint's own instruction: it stands.
    let mut limited = cached(vec![session_window(9)], now);
    limited.rate_limited_until_secs = Some(now + 100);
    cache.insert(usage_cache::entry_key("codex", &home.id), limited);
    usage_cache::save(&dir, &cache);

    let profiles = collect_now(CodingAgent::Codex, &dir, &settings, &report, now);
    assert_eq!(profiles.len(), 3, "every monitored login is reported");
    let cache = usage_cache::load(&dir);
    for id in [MAIN, work.id.as_str()] {
        let entry = cache.get(&usage_cache::entry_key("codex", id)).unwrap();
        assert!(
            entry.usage.as_ref().is_some_and(|usage| usage.stale),
            "{id}: the probe ran (and failed against /usr/bin/true, so it dimmed)"
        );
    }
    let held = cache.get(&usage_cache::entry_key("codex", &home.id)).unwrap();
    assert!(
        held.usage.as_ref().is_some_and(|usage| !usage.stale),
        "a login inside its 429 floor keeps its numbers"
    );
}

/// #FEED-363: a non-active claude login with a lived-in config dir (a run
/// switched off it, its memory still in the store) goes, while a live run
/// on the OTHER login holds nothing; a run on it is named in the refusal.
#[cfg(unix)]
#[test]
fn a_lived_in_claude_login_a_switched_run_left_is_removed() {
    use std::os::unix::fs::PermissionsExt;
    let _lock = live_lock();
    live::reset();
    let dir = usage_dir("feed363");
    let settings = Settings { claude_path: "/usr/bin/false".to_string(), ..Settings::default() };
    let report = claude_ready_report();
    let team = crate::agent_profiles::create(&dir, CodingAgent::Claude).unwrap();
    crate::agent_profiles::note_last_used(&dir, CodingAgent::Claude, MAIN).unwrap();
    let home = crate::agent_profiles::profile_dir(&dir, CodingAgent::Claude, &team.id).unwrap();
    for sub in ["projects/-scratch/memory", "plugins/marketplaces/x/.git/objects/ab", "session-env/abc", "sessions", "shell-snapshots"] {
        std::fs::create_dir_all(home.join(sub)).unwrap();
    }
    std::fs::write(home.join("projects/-scratch/memory/MEMORY.md"), "- x\n").unwrap();
    std::fs::write(home.join(".credentials.json"), "{}").unwrap();
    std::fs::write(home.join("sessions/999999.json"), "{}").unwrap();
    let object = home.join("plugins/marketplaces/x/.git/objects/ab/cd");
    std::fs::write(&object, "x").unwrap();
    std::fs::set_permissions(&object, std::fs::Permissions::from_mode(0o444)).unwrap();
    let remove = |live: &[(CodingAgent, String, String)]| {
        remove_profile(&dir, &settings, &report, CodingAgent::Claude, &team.id, live, 1_800_000_000).map(|_| ())
    };

    let assistant = "803f235d-cce0-42d5-ad82-49925c544ca9".to_string();
    assert_eq!(
        remove(&[(CodingAgent::Claude, team.id.clone(), assistant.clone())]).unwrap_err(),
        "A live session on this machine still uses that account (803f235d). End it first."
    );
    assert!(home.join(".credentials.json").exists(), "a refusal touches nothing");

    // The run moved to the active login: nothing holds this one any more.
    assert!(remove(&[(CodingAgent::Claude, MAIN.to_string(), assistant)]).is_ok());
    assert!(!home.exists(), "the login's dir is gone");
    assert!(crate::agent_profiles::get(&dir, CodingAgent::Claude, &team.id).is_none());
    assert!(
        dir.join("agents/claude/store/projects/-scratch/memory/MEMORY.md").exists(),
        "its memory stays in the device's store"
    );
    live::reset();
    let _ = std::fs::remove_dir_all(&dir);
}

/// #AOS-1 — a LINKED login (the CLI's own, in place) is read, never kept
/// warm: no claude keep-alive, no codex refreshing probe. A refresh would
/// rotate the CLI's own credential (the #EXP-1532 class).
#[test]
fn a_linked_login_is_read_but_never_refreshed() {
    let dir = usage_dir("linked");
    let linked = crate::agent_profiles::link_for_test(&dir, CodingAgent::Codex, "me@x.at");
    let eligible = BTreeMap::from([
        (usage_cache::entry_key("codex", MAIN), true),
        (usage_cache::entry_key("codex", &linked.id), true),
    ]);
    let targets = usage_targets(&dir, &codex_named_report(), &eligible, &usage_cache::UsageCache::default(), 1_800_000_000, Forced::None);
    let target = targets.iter().find(|target| target.profile == linked.id).expect("the linked login is read");
    assert!(target.linked && target.dir.is_none() && target.may_poll);
    assert!(!target.may_refresh());
    let own = targets.iter().find(|target| target.profile == MAIN).unwrap();
    assert!(!own.linked && own.may_refresh());
    let _ = std::fs::remove_dir_all(&dir);
}
