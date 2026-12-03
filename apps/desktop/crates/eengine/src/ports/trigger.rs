//! Package triggers: `on schedule("*/10 * * * *")`, `on event("archive.put",
//! debounce: "10m")`, `on record(Invoice, update)`, `on hook` (a webhook
//! port). The host runs them (a desktop scheduler, the server for
//! Exponential); the [`TriggerRunner`] only decides WHEN an action fires.
//! Times are inputs (unix ms), so every host fires the same way
//! (ports.json `cronCases`, `durationCases`, `triggerCases`, `hmacCases`).
//!
//! - schedule: five-field cron (minute hour day-of-month month day-of-week;
//!   `*`, `a-b`, `a,b`, `*/n`, `a-b/n`; day-of-week 0–7, 0 and 7 = Sunday;
//!   when both day fields are restricted either may match, as cron does) in
//!   the runner's wall-clock offset. Missed runs coalesce into ONE fire.
//! - event / record: fire at once, or with `debounce` once the source was
//!   quiet that long (trailing; each new event restarts the wait; the last
//!   payload wins). Events never cross apps: an app hears only its own.
//! - webhook: the host verifies the request ([`verify_hmac`]) and fires.

use chrono::{DateTime, Datelike, Duration, NaiveDateTime, Timelike};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// One `on …` clause. The IR's form (express-package.json `trigger`, one
/// key of): `{schedule: "<cron>"}`, `{event: "<name>", debounce?}`,
/// `{record: {kind, change}, debounce?}`, `{webhook: "<webhook port>"}`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Trigger {
    Schedule { cron: String },
    Event { name: String, debounce: Option<String> },
    Record { kind: String, change: String, debounce: Option<String> },
    Webhook { port: String },
}

impl Trigger {
    /// The IR's trigger object → a trigger (`None` = malformed: `badTrigger`).
    pub fn from_ir(on: &Value) -> Option<Trigger> {
        let o = on.as_object()?;
        let text = |k: &str| o.get(k).and_then(Value::as_str).map(str::to_string);
        let debounce = match o.get("debounce") {
            None => None,
            Some(Value::String(d)) => Some(d.clone()),
            Some(_) => return None,
        };
        let keys = ["schedule", "event", "record", "webhook"].iter().filter(|k| o.contains_key(**k)).count();
        if keys != 1 || o.keys().any(|k| !["schedule", "event", "record", "webhook", "debounce"].contains(&k.as_str())) {
            return None;
        }
        if let Some(cron) = text("schedule") {
            return debounce.is_none().then_some(Trigger::Schedule { cron });
        }
        if let Some(name) = text("event") {
            return Some(Trigger::Event { name, debounce });
        }
        if let Some(port) = text("webhook") {
            return debounce.is_none().then_some(Trigger::Webhook { port });
        }
        let record = o.get("record")?.as_object()?;
        let kind = record.get("kind")?.as_str()?.to_string();
        let change = record.get("change")?.as_str().filter(|c| ["insert", "update", "delete"].contains(c))?.to_string();
        Some(Trigger::Record { kind, change, debounce })
    }
}

/// An action and one of its triggers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TriggerDecl {
    pub action: String,
    pub on: Trigger,
}

/// Every action's `on` in the IR body: actions in name order, each one's
/// triggers in order. `Err` = the first malformed one (`badTrigger`).
pub fn triggers_of_body(body: &Value) -> Result<Vec<TriggerDecl>, String> {
    let mut out = Vec::new();
    let Some(actions) = body.get("actions").and_then(Value::as_object) else { return Ok(out) };
    let mut names: Vec<&String> = actions.keys().collect();
    names.sort();
    for name in names {
        for on in actions[name].get("on").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default() {
            let on = Trigger::from_ir(on).ok_or_else(|| "badTrigger".to_string())?;
            out.push(TriggerDecl { action: name.clone(), on });
        }
    }
    Ok(out)
}

/// One firing: run `action` of `app` with `payload`; `at_ms` = when it fires
/// (the action's `now`; a coalesced or debounced fire carries the tick's time).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Fire {
    pub app: String,
    pub action: String,
    pub kind: String,
    pub at_ms: i64,
    pub payload: Value,
}

/// A debounce (`^[0-9]+(s|m|h)$`, express-package.json): `30s`, `10m`,
/// `2h` → milliseconds (`0s` = none); `None` for anything else.
pub fn parse_duration_ms(text: &str) -> Option<i64> {
    let unit = text.chars().last()?;
    let digits = &text[..text.len() - 1];
    if digits.is_empty() || !digits.bytes().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let n: i64 = digits.parse().ok()?;
    let ms = match unit {
        's' => 1_000,
        'm' => 60_000,
        'h' => 3_600_000,
        _ => return None,
    };
    n.checked_mul(ms)
}

/// A parsed five-field cron expression.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cron {
    minutes: u64,
    hours: u32,
    days: u32,
    months: u16,
    weekdays: u8,
    days_any: bool,
    weekdays_any: bool,
}

fn field(text: &str, min: u32, max: u32) -> Option<(u64, bool)> {
    let mut bits = 0u64;
    for part in text.split(',') {
        let (range, step) = match part.split_once('/') {
            Some((r, s)) => (r, s.parse::<u32>().ok().filter(|s| *s > 0)?),
            None => (part, 1),
        };
        let (lo, hi) = if range == "*" {
            (min, max)
        } else if let Some((a, b)) = range.split_once('-') {
            (a.parse().ok()?, b.parse().ok()?)
        } else {
            let v: u32 = range.parse().ok()?;
            (v, if part.contains('/') { max } else { v })
        };
        if lo < min || hi > max || lo > hi {
            return None;
        }
        let mut v = lo;
        while v <= hi {
            bits |= 1 << v;
            v += step;
        }
    }
    Some((bits, text == "*"))
}

impl Cron {
    pub fn parse(text: &str) -> Option<Cron> {
        let parts: Vec<&str> = text.split_whitespace().collect();
        if parts.len() != 5 {
            return None;
        }
        let (minutes, _) = field(parts[0], 0, 59)?;
        let (hours, _) = field(parts[1], 0, 23)?;
        let (days, days_any) = field(parts[2], 1, 31)?;
        let (months, _) = field(parts[3], 1, 12)?;
        let (mut weekdays, weekdays_any) = field(parts[4], 0, 7)?;
        if weekdays & (1 << 7) != 0 {
            weekdays |= 1;
        }
        Some(Cron { minutes, hours: hours as u32, days: days as u32, months: months as u16, weekdays: (weekdays & 0x7f) as u8, days_any, weekdays_any })
    }

    fn day_matches(&self, t: &NaiveDateTime) -> bool {
        if self.months & (1 << t.month()) == 0 {
            return false;
        }
        let dom = self.days & (1 << t.day()) != 0;
        let dow = self.weekdays & (1 << t.weekday().num_days_from_sunday()) != 0;
        match (self.days_any, self.weekdays_any) {
            (true, true) => true,
            (true, false) => dow,
            (false, true) => dom,
            (false, false) => dom || dow,
        }
    }

    /// The first matching minute strictly after `after` (wall clock), within five years.
    pub fn next_after(&self, after: NaiveDateTime) -> Option<NaiveDateTime> {
        let start = after.with_second(0)?.with_nanosecond(0)? + Duration::minutes(1);
        let mut day = start.date();
        let limit = day + Duration::days(366 * 5);
        while day <= limit {
            let midnight = day.and_hms_opt(0, 0, 0)?;
            if self.day_matches(&midnight) {
                let (h0, m0) = if day == start.date() { (start.hour(), start.minute()) } else { (0, 0) };
                for h in h0..24 {
                    if self.hours & (1 << h) == 0 {
                        continue;
                    }
                    let from = if h == h0 { m0 } else { 0 };
                    for m in from..60 {
                        if self.minutes & (1 << m) != 0 {
                            return day.and_hms_opt(h, m, 0);
                        }
                    }
                }
            }
            day = day.succ_opt()?;
        }
        None
    }
}

fn wall(ms: i64, offset_minutes: i32) -> Option<NaiveDateTime> {
    DateTime::from_timestamp_millis(ms + offset_minutes as i64 * 60_000).map(|t| t.naive_utc())
}

fn unwall(t: NaiveDateTime, offset_minutes: i32) -> i64 {
    t.and_utc().timestamp_millis() - offset_minutes as i64 * 60_000
}

/// A trigger's running state.
#[derive(Clone, Debug)]
struct Armed {
    app: String,
    decl: TriggerDecl,
    cron: Option<Cron>,
    debounce_ms: Option<i64>,
    /// schedule: the next fire; debounce: when the quiet wait ends.
    due_ms: Option<i64>,
    payload: Value,
}

/// Decides when package actions fire. One per host.
#[derive(Default)]
pub struct TriggerRunner {
    /// The wall-clock offset cron reads in (minutes east of UTC).
    pub offset_minutes: i32,
    armed: Vec<Armed>,
}

fn kind_name(t: &Trigger) -> &'static str {
    match t {
        Trigger::Schedule { .. } => "schedule",
        Trigger::Event { .. } => "event",
        Trigger::Record { .. } => "record",
        Trigger::Webhook { .. } => "webhook",
    }
}

impl TriggerRunner {
    pub fn new(offset_minutes: i32) -> Self {
        TriggerRunner { offset_minutes, armed: Vec::new() }
    }

    fn next_schedule(&self, cron: &Cron, after_ms: i64) -> Option<i64> {
        cron.next_after(wall(after_ms, self.offset_minutes)?).map(|t| unwall(t, self.offset_minutes))
    }

    /// Arm a package's triggers (replacing any it had). `Err` = the first
    /// malformed one (`badCron`, `badDebounce`), nothing armed.
    pub fn install(&mut self, app: &str, decls: &[TriggerDecl], now_ms: i64) -> Result<(), String> {
        let mut armed = Vec::new();
        for decl in decls {
            let (cron, debounce) = match &decl.on {
                Trigger::Schedule { cron } => (Some(Cron::parse(cron).ok_or("badCron")?), None),
                Trigger::Event { debounce, .. } | Trigger::Record { debounce, .. } => (None, debounce.as_deref().map(|d| parse_duration_ms(d).ok_or("badDebounce")).transpose()?.filter(|d| *d > 0)),
                Trigger::Webhook { .. } => (None, None),
            };
            let due_ms = cron.as_ref().and_then(|c| self.next_schedule(c, now_ms));
            armed.push(Armed { app: app.into(), decl: decl.clone(), cron, debounce_ms: debounce, due_ms, payload: Value::Null });
        }
        self.remove(app);
        self.armed.extend(armed);
        Ok(())
    }

    /// Arm the triggers of a package body (its actions' `on`).
    pub fn install_body(&mut self, app: &str, body: &Value, now_ms: i64) -> Result<(), String> {
        let decls = triggers_of_body(body)?;
        self.install(app, &decls, now_ms)
    }

    pub fn remove(&mut self, app: &str) {
        self.armed.retain(|a| a.app != app);
    }

    fn hit(&mut self, now_ms: i64, payload: &Value, matches: impl Fn(&Armed) -> bool) -> Vec<Fire> {
        let mut fires = Vec::new();
        for a in self.armed.iter_mut().filter(|a| matches(a)) {
            match a.debounce_ms {
                Some(d) => {
                    a.due_ms = Some(now_ms + d);
                    a.payload = payload.clone();
                }
                None => fires.push(Fire { app: a.app.clone(), action: a.decl.action.clone(), kind: kind_name(&a.decl.on).into(), at_ms: now_ms, payload: payload.clone() }),
            }
        }
        fires
    }

    /// An event the app's own ports or actions raised.
    pub fn event(&mut self, app: &str, name: &str, payload: &Value, now_ms: i64) -> Vec<Fire> {
        self.hit(now_ms, payload, |a| a.app == app && matches!(&a.decl.on, Trigger::Event { name: n, .. } if n == name))
    }

    /// A committed change to one of the app's records.
    pub fn record(&mut self, app: &str, record: &str, op: &str, payload: &Value, now_ms: i64) -> Vec<Fire> {
        self.hit(now_ms, payload, |a| {
            a.app == app && matches!(&a.decl.on, Trigger::Record { kind, change, .. } if kind == record && change == op)
        })
    }

    /// A verified webhook request for the app's `port` binding.
    pub fn webhook(&mut self, app: &str, port: &str, payload: &Value, now_ms: i64) -> Vec<Fire> {
        self.hit(now_ms, payload, |a| a.app == app && matches!(&a.decl.on, Trigger::Webhook { port: p } if p == port))
    }

    /// What is due at `now_ms`: schedules (missed runs coalesce into one)
    /// and debounced events whose quiet wait ended. In arming order.
    pub fn tick(&mut self, now_ms: i64) -> Vec<Fire> {
        let offset = self.offset_minutes;
        let mut fires = Vec::new();
        for a in self.armed.iter_mut() {
            if !a.due_ms.is_some_and(|d| d <= now_ms) {
                continue;
            }
            let payload = std::mem::take(&mut a.payload);
            fires.push(Fire { app: a.app.clone(), action: a.decl.action.clone(), kind: kind_name(&a.decl.on).into(), at_ms: now_ms, payload });
            a.due_ms = match &a.cron {
                Some(c) => wall(now_ms, offset).and_then(|t| c.next_after(t)).map(|t| unwall(t, offset)),
                None => None,
            };
        }
        fires
    }

    /// When the host must call [`TriggerRunner::tick`] next.
    pub fn next_wake_ms(&self) -> Option<i64> {
        self.armed.iter().filter_map(|a| a.due_ms).min()
    }
}

fn base64_decode(text: &str) -> Option<Vec<u8>> {
    let value = |c: u8| -> Option<u32> {
        Some(match c {
            b'A'..=b'Z' => (c - b'A') as u32,
            b'a'..=b'z' => (c - b'a' + 26) as u32,
            b'0'..=b'9' => (c - b'0' + 52) as u32,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            _ => return None,
        })
    };
    let bytes: Vec<u8> = text.trim_end_matches('=').bytes().collect();
    let mut out = Vec::with_capacity(bytes.len() * 3 / 4);
    let (mut acc, mut bits) = (0u32, 0u32);
    for c in bytes {
        acc = (acc << 6) | value(c)?;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
            acc &= (1 << bits) - 1;
        }
    }
    Some(out)
}

fn hex_decode(text: &str) -> Option<Vec<u8>> {
    if text.len() % 2 != 0 || !text.bytes().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    (0..text.len()).step_by(2).map(|i| u8::from_str_radix(&text[i..i + 2], 16).ok()).collect()
}

/// A webhook's HMAC-SHA256 signature over the raw body, compared in
/// constant time. `signature` = `sha256=<hex>` (GitHub), bare hex, or
/// base64 (Shopify).
pub fn verify_hmac(secret: &[u8], body: &[u8], signature: &str) -> bool {
    let sig = signature.trim();
    let sig = sig.strip_prefix("sha256=").unwrap_or(sig);
    let tag = if sig.len() == 64 { hex_decode(sig) } else { None }.or_else(|| base64_decode(sig));
    let Some(tag) = tag.filter(|t| t.len() == 32) else { return false };
    let key = ring::hmac::Key::new(ring::hmac::HMAC_SHA256, secret);
    ring::hmac::verify(&key, body, &tag).is_ok()
}
