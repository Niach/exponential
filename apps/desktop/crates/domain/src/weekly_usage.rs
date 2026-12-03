//! #EXP-2370 (for #EXP-2288): THE weekly limit of the Exponential AI account,
//! inside the composer's usage sheet (`ui::usage_sheet`) and, once the week is
//! used up, the inline Alert over the composer. Pure mirror of
//! `packages/domain-contract/src/weekly-usage.ts` (`weeklyUsageView`,
//! `weeklyWindow`, `resetsLine`); `fixtures/weekly-usage.json`'s `$comment` is
//! the spec and the tests replay every case, comparing the whole value.

use std::sync::LazyLock;

use chrono::{DateTime, Datelike as _, Timelike as _};
use serde::{Deserialize, Serialize};

const WEEKLY_USAGE_JSON: &str = include_str!("../../../../../packages/domain-contract/fixtures/weekly-usage.json");

const WEEK_MS: i64 = 7 * 24 * 60 * 60 * 1000;
const WEEKDAYS: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WeeklyUsageCopy {
    pub title: String,
    pub alert_title: String,
    pub upgrade: String,
    pub own_account: String,
    pub resets: String,
}

#[derive(Clone, Debug, Deserialize)]
pub struct WeeklyUsageTestIds {
    pub section: String,
    pub bar: String,
    pub row: String,
    pub alert: String,
}

#[derive(Clone, Debug, Deserialize)]
pub struct WeeklyThresholds {
    pub warning: f64,
    pub danger: f64,
}

/// The fixture's constants (copy, test ids, the upgrade URL, the tones, the
/// thresholds).
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WeeklyUsageSpec {
    pub copy: WeeklyUsageCopy,
    pub test_ids: WeeklyUsageTestIds,
    pub upgrade_url: String,
    pub tones: Vec<String>,
    pub thresholds: WeeklyThresholds,
}

pub static WEEKLY_USAGE: LazyLock<WeeklyUsageSpec> =
    LazyLock::new(|| serde_json::from_str(WEEKLY_USAGE_JSON).expect("weekly-usage.json parses"));

/// One model's use in the window the figures were counted in.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WeeklyModelUse {
    pub id: String,
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub used: f64,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WeeklyUsageFigures {
    pub window_start: String,
    pub limit: f64,
    #[serde(default)]
    pub models: Vec<WeeklyModelUse>,
}

/// THE feed (`billing.weeklyUsage {sessionId}`).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WeeklyUsageFeed {
    #[serde(default)]
    pub tier: Option<String>,
    #[serde(default)]
    pub gateway: bool,
    pub period_start: String,
    #[serde(default)]
    pub usage: Option<WeeklyUsageFigures>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct WeeklyBarSlice {
    pub key: String,
    pub tone: String,
    /// Percent of the WHOLE track (two decimals), clipped at 100 in total.
    pub percent: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct WeeklyModelRow {
    pub key: String,
    pub label: String,
    pub tone: String,
    /// `72%`; the rows sum to 100%.
    pub share: String,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct WeeklyAction {
    /// `upgrade` | `ownAccount`.
    pub id: String,
    pub label: String,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct WeeklyAlert {
    pub title: String,
    /// The reset line (M only).
    pub detail: Option<String>,
    pub actions: Vec<WeeklyAction>,
}

pub const ACTION_UPGRADE: &str = "upgrade";
pub const ACTION_OWN_ACCOUNT: &str = "ownAccount";

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WeeklyUsageView {
    pub title: String,
    pub percent: u32,
    pub headline: String,
    /// `normal` | `warning` | `danger`.
    pub severity: String,
    pub bar: Vec<WeeklyBarSlice>,
    pub rows: Vec<WeeklyModelRow>,
    pub resets_at: String,
    pub resets: String,
    pub blocked: bool,
    pub alert: Option<WeeklyAlert>,
    pub send_disabled: bool,
}

fn parse_ms(iso: &str) -> Option<i64> {
    DateTime::parse_from_rfc3339(iso).ok().map(|at| at.timestamp_millis())
}

/// JS `Math.floor(a / b)` on integers.
fn floor_div(a: i64, b: i64) -> i64 {
    a.div_euclid(b)
}

/// The window holding `now_ms`: the 7-day step from `period_start_ms`
/// (floor: a now before the anchor lands in the week before it).
pub fn weekly_window(period_start_ms: i64, now_ms: i64) -> (i64, i64) {
    let k = floor_div(now_ms - period_start_ms, WEEK_MS);
    let start = period_start_ms + k * WEEK_MS;
    (start, start + WEEK_MS)
}

/// `Resets Mon 09:00` in the viewer's local time.
pub fn resets_line(resets_at_ms: i64, utc_offset_minutes: i64) -> String {
    let local = DateTime::from_timestamp_millis(resets_at_ms + utc_offset_minutes * 60_000).unwrap_or_default();
    let day = WEEKDAYS[local.weekday().num_days_from_sunday() as usize];
    let time = format!("{:02}:{:02}", local.hour(), local.minute());
    WEEKLY_USAGE.copy.resets.replace("{day}", day).replace("{time}", &time)
}

fn iso(ms: i64) -> String {
    DateTime::from_timestamp_millis(ms)
        .unwrap_or_default()
        .format("%Y-%m-%dT%H:%M:%S%.3fZ")
        .to_string()
}

/// JS `Math.round(x)`.
fn js_round(x: f64) -> f64 {
    (x + 0.5).floor()
}

fn round2(x: f64) -> f64 {
    js_round(x * 100.) / 100.
}

/// Largest remainder: integer shares summing to exactly 100 (ties to the
/// earlier entry).
fn largest_remainder(values: &[f64]) -> Vec<i64> {
    let total: f64 = values.iter().sum();
    if total <= 0. {
        return vec![0; values.len()];
    }
    let raw: Vec<f64> = values.iter().map(|value| value * 100. / total).collect();
    let mut floors: Vec<i64> = raw.iter().map(|value| value.floor() as i64).collect();
    let mut left = 100 - floors.iter().sum::<i64>();
    let mut order: Vec<(usize, f64)> = raw.iter().enumerate().map(|(index, value)| (index, value - value.floor())).collect();
    order.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal).then(a.0.cmp(&b.0)));
    for (index, _) in order {
        if left <= 0 {
            break;
        }
        floors[index] += 1;
        left -= 1;
    }
    floors
}

pub fn weekly_severity(percent: u32) -> &'static str {
    let percent = f64::from(percent);
    if percent >= WEEKLY_USAGE.thresholds.danger {
        "danger"
    } else if percent >= WEEKLY_USAGE.thresholds.warning {
        "warning"
    } else {
        "normal"
    }
}

/// THE view: `None` = nothing to draw (no feed, no figures, no limit).
pub fn weekly_usage_view(feed: Option<&WeeklyUsageFeed>, now_ms: i64, utc_offset_minutes: i64) -> Option<WeeklyUsageView> {
    let feed = feed?;
    let usage = feed.usage.as_ref()?;
    let limit = usage.limit;
    if !limit.is_finite() || limit <= 0. {
        return None;
    }
    let anchor = parse_ms(&feed.period_start)?;
    let (window_start, window_end) = weekly_window(anchor, now_ms);
    // Figures counted in an older window belong to a week that is over.
    let current = parse_ms(&usage.window_start).is_some_and(|at| at >= window_start);
    let mut models: Vec<&WeeklyModelUse> = if current { usage.models.iter().collect() } else { Vec::new() };
    models.retain(|model| model.used.is_finite() && model.used > 0.);
    models.sort_by(|a, b| {
        b.used
            .partial_cmp(&a.used)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| a.id.cmp(&b.id))
    });
    let used: f64 = models.iter().map(|model| model.used).sum();
    let blocked = used >= limit;
    let percent: u32 = if blocked {
        100
    } else if used <= 0. {
        0
    } else {
        ((used * 100. / limit).floor()).clamp(1., 99.) as u32
    };
    let tones = &WEEKLY_USAGE.tones;
    let tone_at = |index: usize| tones.get(index).cloned().unwrap_or_else(|| "neutral".to_string());
    let mut room = 100.;
    let bar = models
        .iter()
        .enumerate()
        .map(|(index, model)| {
            let width = f64::min(room, round2(model.used * 100. / limit));
            room = round2(room - width);
            WeeklyBarSlice { key: model.id.clone(), tone: tone_at(index), percent: width }
        })
        .collect();
    let shares = largest_remainder(&models.iter().map(|model| model.used).collect::<Vec<_>>());
    let rows = models
        .iter()
        .enumerate()
        .map(|(index, model)| WeeklyModelRow {
            key: model.id.clone(),
            label: model.label.clone(),
            tone: tone_at(index),
            share: format!("{}%", shares[index]),
        })
        .collect();
    let resets = resets_line(window_end, utc_offset_minutes);
    let walled = blocked && feed.gateway;
    let small = feed.tier.as_deref() == Some("s");
    let copy = &WEEKLY_USAGE.copy;
    let alert = walled.then(|| {
        let mut actions = Vec::new();
        if small {
            actions.push(WeeklyAction { id: ACTION_UPGRADE.to_string(), label: copy.upgrade.clone() });
        }
        actions.push(WeeklyAction { id: ACTION_OWN_ACCOUNT.to_string(), label: copy.own_account.clone() });
        WeeklyAlert { title: copy.alert_title.clone(), detail: (!small).then(|| resets.clone()), actions }
    });
    Some(WeeklyUsageView {
        title: copy.title.clone(),
        percent,
        headline: format!("{percent}%"),
        severity: weekly_severity(percent).to_string(),
        bar,
        rows,
        resets_at: iso(window_end),
        resets,
        blocked,
        alert,
        send_disabled: walled,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Input {
        now: String,
        utc_offset_minutes: i64,
        feed: Option<WeeklyUsageFeed>,
    }

    #[derive(Deserialize)]
    struct Case {
        name: String,
        input: Input,
        expected: Value,
    }

    #[derive(Deserialize)]
    struct Fixture {
        cases: Vec<Case>,
    }

    /// Every number as f64 (`72` and `72.0` are the same value in JSON).
    fn normalize(value: Value) -> Value {
        match value {
            Value::Number(n) => serde_json::json!(n.as_f64().unwrap()),
            Value::Array(items) => Value::Array(items.into_iter().map(normalize).collect()),
            Value::Object(map) => Value::Object(map.into_iter().map(|(k, v)| (k, normalize(v))).collect()),
            other => other,
        }
    }

    #[test]
    fn replays_every_weekly_usage_case() {
        let fixture: Fixture = serde_json::from_str(WEEKLY_USAGE_JSON).unwrap();
        assert!(fixture.cases.len() >= 17, "the fixture lost cases");
        for case in fixture.cases {
            let now = parse_ms(&case.input.now).unwrap();
            let view = weekly_usage_view(case.input.feed.as_ref(), now, case.input.utc_offset_minutes);
            let actual = normalize(serde_json::to_value(&view).unwrap());
            assert_eq!(actual, normalize(case.expected), "case: {}", case.name);
        }
    }

    #[test]
    fn the_window_floors_before_the_anchor() {
        let anchor = parse_ms("2026-11-30T08:00:00Z").unwrap();
        let now = parse_ms("2026-11-29T12:00:00Z").unwrap();
        let (start, end) = weekly_window(anchor, now);
        assert_eq!(iso(start), "2026-11-23T08:00:00.000Z");
        assert_eq!(iso(end), "2026-11-30T08:00:00.000Z");
    }
}
