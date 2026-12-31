//! Presses that count ("+1", "Undo", #ARC-67): each is saved on its own, in
//! order, and lands once. The caller sends them away from the thread that
//! draws ([`Job::go`] blocks on Exponential), so more can be pressed
//! meanwhile.

use eengine_plan::{Planned, Refused, RunInputs, Step};
use serde_json::{json, Value};

use crate::host::{AppRef, Clock, Io, IoError};
use crate::slot::{iso, TRIES};

/// One press: the same time, chance and id however often it is worked out
/// and sent, so it makes the same records and lands once.
#[derive(Debug, Clone)]
pub struct Tap {
    pub(crate) action: String,
    pub(crate) args: Value,
    pub(crate) now_ms: i64,
    today: String,
    rand: String,
    pub(crate) write_id: String,
    /// What was sent when it isn't known whether that landed: only the same
    /// again may follow.
    pub(crate) sent: Option<Planned>,
}

impl Tap {
    pub(crate) fn new(clock: &dyn Clock, action: &str, args: &Value) -> Tap {
        Tap {
            action: action.into(),
            args: args.clone(),
            now_ms: clock.now_ms(),
            today: clock.today(),
            // The engine takes 32 random bytes.
            rand: format!("{}{}", uuid::Uuid::new_v4().simple(), uuid::Uuid::new_v4().simple()),
            write_id: uuid::Uuid::new_v4().to_string(),
            sent: None,
        }
    }

    pub(crate) fn inputs<'a>(&'a self, me: &'a str, device: &'a str) -> RunInputs<'a> {
        RunInputs { now_ms: self.now_ms, rand_hex: &self.rand, device, today: Some(&self.today), me: Some(me), devices: &[] }
    }
}

/// What `action` makes of `rows`; `Err` = why not: the app's own words (they
/// can carry its data: shown, not logged), or none of them.
pub(crate) fn plan(app: &AppRef, envelope: &Value, rows: &[Value], action: &str, args: &Value, inputs: &RunInputs<'_>) -> Result<Planned, Option<String>> {
    let host = |why: &str| {
        log::info!("apps: {}: a save didn't start: {why}", app.package);
        None
    };
    let rows: Vec<Value> = rows.iter().map(|r| json!({ "id": r["id"], "kind": r["kind"], "data": r["data"], "createdBy": r["createdBy"], "authorId": r["authorId"] })).collect();
    match eengine_plan::plan(&app.id, envelope, &rows, action, args, inputs, &[]) {
        Ok(Step::Done(p)) if p.calls.is_empty() => Ok(p),
        Ok(_) => Err(host("the action needs more than the app's own records")),
        Err(Refused::App(why)) => Err(Some(why)),
        Err(Refused::Host(why)) => Err(host(&why)),
    }
}

/// `writes` on `rows`, as the server lands them: newest first, a change
/// merged onto its record. A new record is the newest whatever the clocks of
/// this computer and the server say, or "Undo" would take back another one.
pub(crate) fn land(rows: &mut Vec<Value>, writes: &[Value], me: &str, now_ms: i64) {
    let made = |r: &Value| chrono::DateTime::parse_from_rfc3339(r["createdAt"].as_str()?).ok().map(|t| t.timestamp_millis() + 1);
    let at = iso(rows.iter().filter_map(made).max().map_or(now_ms, |last| last.max(now_ms)));
    for w in writes {
        let id = w["id"].as_str().or(w["newId"].as_str()).unwrap_or_default();
        let found = rows.iter().position(|r| r["id"] == id);
        match (w["op"].as_str(), found) {
            (Some("delete"), Some(i)) => {
                rows.remove(i);
            }
            (Some("upsert"), Some(i)) => {
                for (field, value) in w["data"].as_object().into_iter().flatten() {
                    rows[i]["data"][field] = value.clone();
                }
                rows[i]["updatedAt"] = json!(at);
            }
            (Some("upsert"), None) => {
                rows.insert(0, json!({ "id": id, "kind": w["kind"], "data": w["data"], "createdBy": me, "authorId": me, "createdAt": at, "updatedAt": at }));
            }
            _ => {}
        }
    }
}

/// The most presses that wait; one more isn't taken, and its number doesn't
/// change.
pub const MAX_WAITING: usize = 50;

/// What an app needs done on Exponential.
#[allow(clippy::large_enum_variant)] // one at a time
pub enum Job {
    /// Its rows, to see what changed elsewhere.
    Read { app: AppRef, me: String, kinds: Vec<String>, rev: u64 },
    /// The first waiting press.
    Send { app: AppRef, envelope: Value, kinds: Vec<String>, tap: Tap, me: String, device: String },
}

/// How a press ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Fate {
    Landed,
    /// The app itself said no, in its words: nothing to try again.
    Said(String),
    Failed,
    /// Exponential can't be reached.
    Offline,
}

/// What came of a [`Job`].
#[allow(clippy::large_enum_variant)] // one at a time
pub enum Done {
    Read { kinds: Vec<String>, rev: u64, rows: Option<Vec<Value>> },
    /// `rows` as they were before the press, if they were read; `planned`
    /// when it landed or may have.
    Sent { write_id: String, rows: Option<Vec<Value>>, planned: Option<Planned>, fate: Fate },
}

impl Job {
    /// Whether this only reads.
    pub fn reads(&self) -> bool {
        matches!(self, Job::Read { .. })
    }

    /// Does it (blocks on Exponential).
    pub fn go(self, io: &dyn Io) -> Done {
        match self {
            Job::Read { app, me, kinds, rev } => {
                let rows = io.rows(&app, &me, &kinds).map_err(|_| log::info!("apps: {}: reading again failed", app.package)).ok();
                Done::Read { kinds, rev, rows }
            }
            Job::Send { app, envelope, kinds, tap, me, device } => {
                let ended = |rows, planned, fate| Done::Sent { write_id: tap.write_id.clone(), rows, planned, fate };
                let (rows, planned) = match &tap.sent {
                    Some(sent) => (None, sent.clone()),
                    None => {
                        // Fresh rows: the action works on what is stored now.
                        let rows = match io.rows(&app, &me, &kinds) {
                            Ok(rows) => rows,
                            Err(IoError::Refused(_)) => return ended(None, None, Fate::Failed),
                            Err(_) => return ended(None, None, Fate::Offline),
                        };
                        match plan(&app, &envelope, &rows, &tap.action, &tap.args, &tap.inputs(&me, &device)) {
                            Ok(planned) => (Some(rows), planned),
                            Err(Some(why)) => return ended(Some(rows), None, Fate::Said(why)),
                            Err(None) => return ended(Some(rows), None, Fate::Failed),
                        }
                    }
                };
                let mut unclear = tap.sent.is_some();
                let mut fate = Fate::Landed;
                if !planned.writes.is_empty() {
                    for _ in 0..TRIES {
                        fate = match io.commit(&app, &me, &planned.writes, &tap.write_id) {
                            Ok(()) => Fate::Landed,
                            Err(IoError::Unreachable(_)) => Fate::Offline,
                            Err(IoError::Refused(_)) => Fate::Failed,
                            Err(IoError::Unclear(_)) => {
                                (unclear, fate) = (true, Fate::Failed);
                                continue;
                            }
                        };
                        break;
                    }
                }
                if fate != Fate::Landed {
                    log::info!("apps: {}: a press didn't land", app.package);
                }
                let keep = unclear || fate == Fate::Landed;
                ended(rows, keep.then_some(planned), fate)
            }
        }
    }
}
