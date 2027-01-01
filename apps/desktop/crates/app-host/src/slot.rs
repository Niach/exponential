//! An app's own `arc` screen on a round screen (#AOS-5): the first screen of
//! its package whose widget names the `arc` slot, drawn from the app's rows,
//! its buttons run by the format 7 engine.
//!
//! The app draws what it is about; the host draws what every app needs: the
//! line over a screen that saves (the app's name, or how the save stands),
//! "Loading…", "Discard changes?" and "Not connected". What a person changes
//! before saving is the template's `/draft`: a press `set`s it, a save that
//! landed puts it back, and leaving with a changed one asks first.
//!
//! An action that only adds or takes back entries, with nothing of the draft,
//! counts presses ("+1", "Undo", [`counting`]): each press is one of its own,
//! waits its turn and is sent under its own write id ([`crate::count`]), and
//! the screen shows at once what the presses will make of the rows.

use std::collections::{BTreeMap, HashMap, VecDeque};

use eengine_plan::Planned;
use eui_core::catalog::{A2UI_VERSION, CORE_MICRO_CATALOG_ID};
use eui_core::data::{get_pointer, set_pointer};
use eui_core::host::query::expand_query_source_with;
use eui_core::host::{
    fill_host_params, kind_computed, kind_refs, kind_transitions, package_widgets, parse_records_source, parse_source, records_value_owned, RecordRow, RecordsContext,
    RecordsQuery,
};
use serde_json::{json, Value};

use crate::count::{land, plan, Done, Fate, Job, Tap, MAX_WAITING};
use crate::host::{AppRef, Clock, Io, IoError, Press, Shown};
use crate::screen::{Do, Phase};

const SLOT: &str = "arc";
/// A press that runs one of the app's actions calls this and its name.
pub const ACTION: &str = "actions_";
const DRAFT: &str = "draft";
/// Where the host's own line reads from.
const LINE: &str = "arc_line";
/// How often a save whose answer is lost is sent (it lands once).
pub(crate) const TRIES: usize = 3;

/// The `arc` screen a package brings.
#[derive(Debug, Clone)]
struct Template {
    components: Vec<Value>,
    data: Value,
    /// Data path, source.
    bindings: Vec<(String, String)>,
    queries: Value,
    records: Value,
    /// It has a press that runs an action.
    saves: bool,
    /// The actions that count presses; whether their arguments are the same
    /// on every screen.
    counts: BTreeMap<String, bool>,
}

/// The action a component's press runs, and its arguments.
fn run_by(component: &Value) -> Option<(&str, &Value)> {
    let call = &component["on"]["press"]["functionCall"];
    Some((call["@call"].as_str()?.strip_prefix(ACTION)?, &call["args"]))
}

/// What an action's steps do to the app's records.
#[derive(Default)]
struct Does {
    adds: bool,
    removes: bool,
    /// Finds records itself: an expression only sees the params and what a
    /// step named, so no other step can.
    looks: bool,
    /// Adds one that points to another record.
    points: bool,
    /// Changes one, calls something, or a step not known here.
    other: bool,
}

impl Does {
    fn read(&mut self, steps: &Value, records: &Value) {
        for step in steps.as_array().into_iter().flatten() {
            match step["op"].as_str() {
                Some("let") if step["if"].is_null() => self.looks |= step["expr"].is_null(),
                Some("require") => {}
                // With `by` it changes the one that is there.
                Some("insert") if step["by"].is_null() => {
                    self.adds = true;
                    let fields = step["kind"].as_str().and_then(|k| records[k]["fields"].as_object());
                    self.points |= fields.is_none_or(|f| f.values().any(|f| about(&f["type"], records)));
                }
                Some("delete") => self.removes = true,
                Some("for") => self.read(&step["steps"], records),
                Some("if") => {
                    self.read(&step["then"], records);
                    self.read(&step["else"], records);
                }
                // The app's own screens' (a toast).
                Some("port") if step["port"] == "ui" && step["let"].is_null() => {}
                _ => self.other = true,
            }
        }
    }
}

/// Whether a value of type `t` is or holds a record, or points to one.
fn about(t: &Value, records: &Value) -> bool {
    let named = |t: &str| t.split(|c: char| !c.is_alphanumeric() && c != '_').any(|w| w == "Ref" || records.get(w).is_some());
    t.as_str().is_none_or(named)
}

/// The actions whose every press counts, and whether their arguments are the
/// same on every screen. Only what adds an entry about no other record
/// ("+1"), or takes back one it finds itself ("Undo"), with nothing of the
/// draft: never one that changes a record, as saving, approving or answering
/// does, and never one that adds after looking for a record: a quick second
/// press would be about the next one, which nobody has seen.
fn counting(components: &[Value], actions: &Value, records: &Value) -> BTreeMap<String, bool> {
    let mut out: BTreeMap<String, Option<bool>> = BTreeMap::new();
    for (action, args) in components.iter().filter_map(run_by) {
        let text = args.to_string();
        let fixed = !text.contains("@path") && !text.contains("${");
        let mut does = Does::default();
        does.read(&actions[action]["steps"], records);
        let refers = actions[action]["params"].as_array().is_some_and(|p| p.iter().any(|p| about(&p["type"], records)));
        let blind = does.adds && (does.looks || does.points);
        let counts = !text.contains(DRAFT) && !refers && !blind && !does.other && (does.adds || does.removes) && (fixed || !does.removes);
        let one = counts.then_some(fixed);
        let all = out.entry(action.to_string()).or_insert(one);
        *all = all.zip(one).map(|(a, b)| a && b);
    }
    out.into_iter().filter_map(|(action, fixed)| Some((action, fixed?))).collect()
}

/// How a screen that keeps the last saved numbers says why.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Stuck {
    /// A press didn't land.
    Failed,
    /// Exponential can't be reached.
    Offline,
}

impl Template {
    fn of(envelope: &Value) -> Option<Template> {
        let view = eengine_plan::view(envelope, envelope["id"].as_str()?, &[]).ok()?;
        let widget = package_widgets(&view).into_iter().find(|w| w.slots.iter().any(|s| s == SLOT))?;
        let t = &view["templates"][&widget.template];
        let components = t["components"].as_array()?.clone();
        let text = |v: &Value| v.as_str().map(str::to_string);
        Some(Template {
            saves: components.iter().any(|c| run_by(c).is_some()),
            counts: counting(&components, &envelope["body"]["actions"], &envelope["body"]["records"]),
            data: if t["data"].is_object() { t["data"].clone() } else { json!({}) },
            bindings: t["bindings"].as_array().into_iter().flatten().filter_map(|b| Some((text(&b["path"])?, text(&b["source"])?))).collect(),
            queries: view["queries"].clone(),
            records: view["records"].clone(),
            components,
        })
    }

    /// The kinds its bindings show.
    fn shown(&self) -> Vec<String> {
        let mut kinds: Vec<String> = self.queries("", "").iter().filter_map(|(_, q)| q.from.clone()).collect();
        kinds.sort();
        kinds.dedup();
        kinds
    }

    /// Every kind: what an action looks at isn't known before it runs.
    fn every(&self) -> Vec<String> {
        self.records.as_object().into_iter().flat_map(|r| r.keys().cloned()).collect()
    }

    /// The queries of its bindings, the host's params (`${today}`…) filled in.
    fn queries(&self, today: &str, now: &str) -> Vec<(&str, RecordsQuery)> {
        let params = json!({ "today": today, "now": now, "month": today.get(..7) });
        let query = |source: &str| parse_records_source(&parse_source(&expand_query_source_with(&fill_host_params(source, Some(&params)), Some(&self.queries), Some(&params)))?);
        self.bindings.iter().filter_map(|(path, source)| Some((path.as_str(), query(source)?))).collect()
    }

    /// Its screen over `data`: as the app draws it, under the host's line
    /// when it saves, no button to press meanwhile but one that counts.
    /// `stuck`: no button but "Try again".
    fn components(&self, stuck: Option<Stuck>) -> Vec<Value> {
        let mut out = self.components.clone();
        if !self.saves && stuck.is_none() {
            return out;
        }
        if let Some(root) = out.iter_mut().find(|c| c["id"] == "root") {
            root["id"] = json!("app_root");
            if stuck == Some(Stuck::Offline) {
                root["style"]["opacity"] = json!(0.5);
            }
        }
        for button in out.iter_mut().filter(|c| c["component"] == "Button") {
            if stuck.is_some() {
                button["visible"] = json!(false);
                continue;
            }
            if run_by(button).is_some_and(|(action, _)| self.counts.contains_key(action)) {
                continue;
            }
            let own = button.get("disabled").cloned().unwrap_or(json!(false));
            button["disabled"] = json!({ "@call": "or", "args": { "values": [bound(&format!("/{LINE}/saving")), own] } });
        }
        let lines = [("name", None), ("unsaved", Some("warning")), ("saving", None), ("saved", Some("success")), ("failed", Some("danger"))];
        let mut children: Vec<Value> = Vec::new();
        for (state, tone) in lines {
            let tone = match state {
                "saving" | "saved" if !self.counts.is_empty() => Some("info"),
                "failed" if stuck.is_some() => Some("warning"),
                _ => tone,
            };
            let mut line = json!({ "id": format!("{LINE}_{state}"), "component": "Text", "variant": "caption", "align": "center", "lines": 2,
                "text": bound(&format!("/{LINE}/text")), "visible": bound(&format!("/{LINE}/{state}")) });
            if let Some(tone) = tone {
                line["tone"] = json!(tone);
            }
            children.push(line["id"].clone());
            out.push(line);
        }
        children.push(json!("app_root"));
        if stuck == Some(Stuck::Offline) {
            children.push(json!("arc_offline"));
            out.push(json!({ "id": "arc_offline", "component": "Text", "variant": "caption", "tone": "warning", "align": "center", "text": "Not connected" }));
        }
        if stuck.is_some() {
            children.push(json!("arc_retry"));
            out.push(json!({ "id": "arc_retry", "component": "Button", "size": "sm", "label": "Try again", "on": { "press": { "event": { "name": "retry" } } } }));
        }
        out.push(json!({ "id": "root", "component": "Stack", "gap": "xs", "align": "center", "justify": "center", "children": children }));
        out
    }
}

/// The screen `envelope` has for the ARC as it stands before anything is
/// read, for the caller to check that the ARC draws it; `None` = it has none.
pub fn preview(envelope: &Value) -> Option<Vec<Value>> {
    let t = Template::of(envelope)?;
    let data = read(&t.components, &t.data);
    Some(surface(t.components(None), data))
}

/// A save on its way: the same press again sends the same writes under the
/// same id, so it lands once.
struct Sent {
    action: String,
    args: Value,
    planned: Planned,
    write_id: String,
}

/// An app's `arc` screen on one ARC.
pub struct SlotApp {
    app: AppRef,
    me: String,
    device: String,
    envelope: Option<Value>,
    template: Option<Template>,
    data: Value,
    /// The draft with nothing unsaved in it.
    clean: Option<Value>,
    phase: Phase,
    /// The day the rows were read.
    day: String,
    /// Why the app refused.
    refusal: Option<String>,
    sent: Option<Sent>,
    /// The rows as Exponential has them, as far as known.
    rows: Vec<Value>,
    /// The rows once the waiting presses are saved, if that is known.
    expected: Option<Vec<Value>>,
    /// The presses that count and haven't landed, in order.
    taps: VecDeque<Tap>,
    /// Why the first of them waits for "Try again".
    stuck: Option<Stuck>,
    /// A job is out.
    busy: bool,
    /// The presses landed: read the rows once more.
    check: bool,
    /// The read that is out is that one.
    checking: bool,
    /// Counts what changed the screen: a read from before it is too old.
    rev: u64,
}

impl SlotApp {
    /// The screen starts as "loading". `envelope`: a package of this
    /// computer; `None` = the published one is read.
    pub fn new(app: AppRef, envelope: Option<Value>, me: &str, device: &str) -> (SlotApp, Do) {
        let slot = SlotApp {
            app,
            me: me.into(),
            device: device.into(),
            envelope,
            template: None,
            data: json!({}),
            clean: None,
            phase: Phase::Loading,
            day: String::new(),
            refusal: None,
            sent: None,
            rows: Vec::new(),
            expected: None,
            taps: VecDeque::new(),
            stuck: None,
            busy: false,
            check: false,
            checking: false,
            rev: 0,
        };
        (slot, Do::Load)
    }

    pub fn data(&self) -> &Value {
        &self.data
    }

    fn dirty(&self) -> bool {
        self.data.get(DRAFT) != self.clean.as_ref()
    }

    /// The draft as the template has it.
    fn reset_draft(&mut self) {
        let fresh = self.template.as_ref().and_then(|t| t.data.get(DRAFT)).cloned();
        let _ = set_pointer(&mut self.data, &format!("/{DRAFT}"), fresh.clone());
        self.clean = fresh;
    }

    fn load(&mut self, io: &dyn Io, clock: &dyn Clock) -> Result<(), IoError> {
        if self.template.is_none() {
            let envelope = match self.envelope.take() {
                Some(e) => e,
                None => io.envelope(&self.app)?,
            };
            let template = Template::of(&envelope).ok_or_else(|| IoError::Refused("no arc screen".into()))?;
            self.data = template.data.clone();
            self.envelope = Some(envelope);
            self.template = Some(template);
            self.reset_draft();
        }
        let Some(t) = &self.template else { return Ok(()) };
        // A press that counts is worked out here before it is saved.
        let kinds = if t.counts.is_empty() { t.shown() } else { t.every() };
        self.rows = if kinds.is_empty() { Vec::new() } else { io.rows(&self.app, &self.me, &kinds)? };
        self.show(clock);
        Ok(())
    }

    /// Works out what all the waiting presses make of the saved rows.
    fn foresee_all(&mut self) {
        self.expected = Some(self.rows.clone());
        for i in 0..self.taps.len() {
            self.foresee(i);
        }
    }

    /// What the `i`th press makes of the rows expected before it. One that
    /// can't be worked out here ends it: the next ones wait to be saved.
    fn foresee(&mut self, i: usize) {
        let (Some(envelope), Some(rows)) = (&self.envelope, &mut self.expected) else { return };
        let tap = &self.taps[i];
        let planned = match &tap.sent {
            Some(sent) => Ok(sent.clone()),
            None => plan(&self.app, envelope, rows, &tap.action, &tap.args, &tap.inputs(&self.me, &self.device)),
        };
        match planned {
            Ok(planned) => land(rows, &planned.writes, &self.me, tap.now_ms),
            Err(Some(_)) => {}
            Err(None) => self.expected = None,
        }
    }

    /// Fills the screen's data from the rows.
    fn show(&mut self, clock: &dyn Clock) {
        // The saved rows when nothing waits or the presses are stuck.
        let expected = self.expected.as_ref().filter(|_| self.stuck.is_none() && !self.taps.is_empty());
        let rows: Vec<RecordRow> = expected.unwrap_or(&self.rows).iter().filter_map(record).collect();
        let Some(t) = &self.template else { return };
        let (today, now) = (clock.today(), iso(clock.now_ms()));
        for (path, query) in t.queries(&today, &now) {
            let (records, from) = (Some(&t.records), query.from.as_deref());
            let (computed, refs) = (kind_computed(records, from), kind_refs(records, from));
            let transitions = kind_transitions(from.and_then(|k| t.records.get(k)));
            let context = RecordsContext {
                me: Some(&self.me),
                now: &now,
                today: Some(&today),
                names: &HashMap::new(),
                computed: computed.as_ref(),
                refs: refs.as_ref(),
                issues: None,
                transitions: transitions.as_ref(),
                role: None,
            };
            if let Some(value) = records_value_owned(&rows, &query, context) {
                let _ = set_pointer(&mut self.data, path, Some(value));
            }
        }
        self.day = today;
    }

    /// Whether `press` counts and can be taken now.
    fn counted(&self, clock: &dyn Clock, name: &str) -> Option<String> {
        let action = name.strip_prefix(ACTION)?;
        let fixed = self.template.as_ref()?.counts.get(action)?;
        // What a screen of another day says isn't today's.
        let today = *fixed || self.day == clock.today();
        // Also one made before "Not connected" or "Discard changes?" showed.
        let open = self.phase != Phase::Loading && !self.day.is_empty();
        (open && today).then(|| action.to_string())
    }

    /// The phase that says how the presses stand.
    fn standing(&self) -> Phase {
        match self.stuck {
            Some(Stuck::Failed) => Phase::Failed,
            Some(Stuck::Offline) => Phase::Offline,
            None if !self.taps.is_empty() => Phase::Saving,
            None => Phase::Ready,
        }
    }

    /// Nothing unsaved and nothing under way: the rows may be read again.
    fn rests(&self) -> bool {
        let phase = matches!(self.phase, Phase::Ready | Phase::Saved | Phase::Failed | Phase::Offline);
        phase && !self.dirty() && self.taps.is_empty() && self.sent.is_none() && !self.day.is_empty()
    }

    /// Plans `action` over the rows as they are now.
    fn plan(&self, io: &dyn Io, clock: &dyn Clock, action: &str, args: &Value) -> Result<Planned, Option<String>> {
        let (Some(envelope), Some(t)) = (&self.envelope, &self.template) else { return Err(None) };
        let Ok(rows) = io.rows(&self.app, &self.me, &t.every()) else {
            log::info!("apps: {}: a save didn't start: the rows can't be read", self.app.package);
            return Err(None);
        };
        let tap = Tap::new(clock, action, args);
        plan(&self.app, envelope, &rows, action, args, &tap.inputs(&self.me, &self.device))
    }

    fn save(&mut self, io: &dyn Io, clock: &dyn Clock, action: String, args: Value) -> Option<Do> {
        self.refusal = None;
        let sent = match self.sent.take().filter(|s| s.action == action && s.args == args) {
            Some(again) => again,
            None => match self.plan(io, clock, &action, &args) {
                Ok(planned) => Sent { action, args, planned, write_id: uuid::Uuid::new_v4().to_string() },
                Err(why) => {
                    self.refusal = why;
                    self.phase = Phase::Failed;
                    return None;
                }
            },
        };
        let commit = || match sent.planned.writes.is_empty() {
            true => Ok(()),
            false => io.commit(&self.app, &self.me, &sent.planned.writes, &sent.write_id),
        };
        let mut landed = commit();
        for _ in 1..TRIES {
            if !matches!(landed, Err(IoError::Unclear(_))) {
                break;
            }
            landed = commit();
        }
        match landed {
            Ok(()) => {
                self.reset_draft();
                for (path, value) in &sent.planned.sets {
                    let _ = set_pointer(&mut self.data, path, Some(value.clone()));
                }
                self.clean = self.data.get(DRAFT).cloned();
                Some(Do::Load)
            }
            Err(e) => {
                log::info!("apps: {}: the save didn't land", self.app.package);
                // It may have landed after all: the same press keeps its id.
                if !matches!(e, IoError::Refused(_)) {
                    self.sent = Some(sent);
                }
                self.phase = Phase::Failed;
                None
            }
        }
    }

    /// The host's line: how the save stands, else the app's name.
    fn line(&self) -> Value {
        let (state, text) = match self.phase {
            Phase::Saving => ("saving", "Saving…"),
            Phase::Saved => ("saved", "Saved"),
            Phase::Failed => ("failed", self.refusal.as_deref().unwrap_or("Couldn’t save")),
            _ if self.dirty() => ("unsaved", "Not saved"),
            _ => ("name", self.app.name.as_str()),
        };
        json!({ state: true, "text": text })
    }
}

impl Shown for SlotApp {
    fn app(&self) -> &AppRef {
        &self.app
    }

    fn phase(&self) -> Phase {
        self.phase
    }

    fn press(&mut self, clock: &dyn Clock, press: Press) -> Option<Do> {
        self.rev += 1;
        if let Press::Call { name, args } = &press {
            if let Some(action) = self.counted(clock, name) {
                if self.taps.len() >= MAX_WAITING {
                    log::warn!("apps: {}: {MAX_WAITING} presses wait, another one isn't taken", self.app.package);
                    return None;
                }
                self.refusal = None;
                self.taps.push_back(Tap::new(clock, &action, args));
                match self.taps.len() {
                    1 => self.foresee_all(),
                    n => self.foresee(n - 1),
                }
                if self.phase != Phase::Confirm {
                    self.phase = self.standing();
                }
                self.show(clock);
                return None;
            }
        }
        match (self.phase, press) {
            (Phase::Confirm, Press::Event(name)) if name == "keep" => {
                self.phase = self.standing();
                None
            }
            (Phase::Confirm, Press::Event(name)) if name == "discard" => {
                self.reset_draft();
                // Presses on their way still land.
                if self.stuck.take().is_some() {
                    self.taps.clear();
                }
                Some(Do::Close)
            }
            (Phase::Failed | Phase::Offline, Press::Event(name)) if name == "retry" && self.stuck.is_some() => {
                self.stuck = None;
                self.foresee_all();
                self.phase = self.standing();
                self.show(clock);
                None
            }
            // Only "Try again" is there to press.
            (Phase::Failed | Phase::Offline, _) if self.stuck.is_some() => None,
            (Phase::Offline, Press::Event(name)) if name == "retry" => {
                self.phase = Phase::Loading;
                Some(Do::Load)
            }
            // The screen is of another day: today's numbers first.
            (Phase::Ready | Phase::Saved | Phase::Failed, _) if !self.dirty() && self.day != clock.today() => {
                self.phase = Phase::Loading;
                Some(Do::Load)
            }
            (Phase::Ready | Phase::Saved | Phase::Failed, Press::Set { path, value }) => {
                let _ = set_pointer(&mut self.data, &path, Some(value));
                self.phase = Phase::Ready;
                None
            }
            (Phase::Ready | Phase::Saved | Phase::Failed, Press::Call { name, args }) => {
                let Some(action) = name.strip_prefix(ACTION) else {
                    log::info!("apps: {}: {name} doesn't run on the ARC", self.app.package);
                    return None;
                };
                self.phase = Phase::Saving;
                Some(Do::Run { action: action.to_string(), args })
            }
            _ => None,
        }
    }

    fn back(&mut self) -> Option<Do> {
        match self.phase {
            Phase::Ready | Phase::Failed | Phase::Offline if self.dirty() || self.stuck.is_some() => {
                self.phase = Phase::Confirm;
                None
            }
            Phase::Confirm => {
                self.phase = self.standing();
                None
            }
            _ => Some(Do::Close),
        }
    }

    fn perform(&mut self, io: &dyn Io, clock: &dyn Clock, todo: Do) -> Option<Do> {
        self.rev += 1;
        match todo {
            Do::Load => {
                let saved = self.phase == Phase::Saving;
                self.phase = match self.load(io, clock) {
                    Ok(()) if saved => Phase::Saved,
                    Ok(()) => Phase::Ready,
                    Err(_) => {
                        log::info!("apps: {}: reading failed", self.app.package);
                        Phase::Offline
                    }
                };
                None
            }
            Do::Run { action, args } => self.save(io, clock, action, args),
            _ => None,
        }
    }

    fn counts(&self, press: &Press) -> bool {
        let Press::Call { name, .. } = press else { return false };
        let counts = self.template.as_ref().map(|t| &t.counts);
        name.strip_prefix(ACTION).is_some_and(|action| counts.is_some_and(|c| c.contains_key(action)))
    }

    fn repeats(&self) -> Vec<String> {
        self.template.iter().flat_map(|t| t.counts.keys()).map(|action| format!("{ACTION}{action}")).collect()
    }

    fn job(&mut self, due: bool) -> Option<Job> {
        let (Some(envelope), Some(t)) = (&self.envelope, &self.template) else { return None };
        if self.busy {
            return None;
        }
        let job = match self.taps.front() {
            Some(_) if self.stuck.is_some() => return None,
            Some(tap) => Job::Send { app: self.app.clone(), envelope: envelope.clone(), kinds: t.every(), tap: tap.clone(), me: self.me.clone(), device: self.device.clone() },
            None if (due || self.check) && self.rests() => {
                let kinds = t.shown();
                if kinds.is_empty() {
                    return None;
                }
                Job::Read { app: self.app.clone(), me: self.me.clone(), kinds, rev: self.rev }
            }
            None => return None,
        };
        self.busy = true;
        // A failed one isn't repeated at once.
        self.checking = std::mem::take(&mut self.check);
        Some(job)
    }

    fn finished(&mut self, clock: &dyn Clock, done: Done) {
        self.busy = false;
        match done {
            Done::Read { kinds, rev, rows } => {
                // A read that failed keeps the old numbers.
                let Some(rows) = rows.filter(|_| rev == self.rev && self.rests()) else { return };
                self.rows.retain(|r| !kinds.iter().any(|k| r["kind"] == k.as_str()));
                self.rows.extend(rows);
                // "Saved" stays until the next one.
                if !self.checking {
                    self.refusal = None;
                    self.phase = Phase::Ready;
                }
                self.show(clock);
            }
            Done::Sent { write_id, rows, planned, fate } => {
                if let Some(rows) = rows {
                    self.rows = rows;
                }
                let own = self.taps.front().is_some_and(|t| t.write_id == write_id);
                match fate {
                    Fate::Landed => {
                        if let Some(planned) = &planned {
                            let at = self.taps.front().map_or_else(|| clock.now_ms(), |t| t.now_ms);
                            land(&mut self.rows, &planned.writes, &self.me, at);
                            if !self.dirty() {
                                for (path, value) in &planned.sets {
                                    let _ = set_pointer(&mut self.data, path, Some(value.clone()));
                                }
                                self.clean = self.data.get(DRAFT).cloned();
                            }
                        }
                        if own {
                            self.taps.pop_front();
                        }
                    }
                    Fate::Said(why) => {
                        self.refusal = Some(why);
                        if own {
                            self.taps.pop_front();
                        }
                    }
                    Fate::Failed | Fate::Offline if own => {
                        self.stuck = Some(if fate == Fate::Offline { Stuck::Offline } else { Stuck::Failed });
                        self.taps[0].sent = planned;
                    }
                    Fate::Failed | Fate::Offline => {}
                }
                if self.refusal.is_some() {
                    // The app itself said no to one: without it.
                    self.foresee_all();
                }
                self.rev += 1;
                self.check = self.taps.is_empty();
                if self.phase != Phase::Confirm {
                    self.phase = match self.standing() {
                        Phase::Ready if self.refusal.is_some() => Phase::Failed,
                        Phase::Ready => Phase::Saved,
                        standing => standing,
                    };
                }
                self.show(clock);
            }
        }
    }

    fn unfinished(&self) -> usize {
        self.taps.len()
    }

    fn waits(&self) -> bool {
        self.stuck.is_some()
    }

    fn messages(&mut self) -> Vec<Value> {
        // The last saved numbers stay in sight.
        let stuck = match self.phase {
            Phase::Offline if !self.day.is_empty() && !self.dirty() => Some(Stuck::Offline),
            Phase::Failed => self.stuck,
            _ => None,
        };
        match (self.phase, &self.template) {
            (Phase::Confirm, _) => page("Discard changes?", None, &[("keep", "Keep editing", "secondary"), ("discard", "Discard", "destructive")]),
            (Phase::Offline, _) if stuck.is_none() => page("Not connected", Some("Open ARC on your computer."), &[("retry", "Try again", "secondary")]),
            (Phase::Loading, _) | (_, None) => page("Loading…", None, &[]),
            (_, Some(t)) => {
                let mut data = read(&t.components, &self.data);
                if t.saves || stuck.is_some() {
                    data[LINE] = self.line();
                }
                surface(t.components(stuck), data)
            }
        }
    }
}

/// The part of `data` that `components` read: a query answers far more than
/// a small screen shows, and the ARC's surfaces are small.
fn read(components: &[Value], data: &Value) -> Value {
    fn paths<'a>(v: &'a Value, out: &mut Vec<&'a str>) {
        match v {
            Value::Object(o) => o.iter().for_each(|(k, v)| match v.as_str() {
                Some(path) if (k == "@path" || k == "path") && path.starts_with('/') => out.push(path),
                _ => paths(v, out),
            }),
            Value::Array(a) => a.iter().for_each(|v| paths(v, out)),
            _ => {}
        }
    }
    let mut found = Vec::new();
    components.iter().for_each(|c| paths(c, &mut found));
    // The whole before its parts.
    found.sort_unstable();
    let mut out = json!({});
    for path in found {
        // A list is one value: up to the first one.
        let ends = path.match_indices('/').map(|(i, _)| i).skip(1).chain([path.len()]);
        let whole = ends.map(|i| &path[..i]).find(|p| get_pointer(data, p).is_none_or(Value::is_array)).unwrap_or(path);
        if let Some(value) = get_pointer(data, whole) {
            let _ = set_pointer(&mut out, whole, Some(value.clone()));
        }
    }
    out
}

/// One of the host's own pages.
fn page(title: &str, text: Option<&str>, buttons: &[(&str, &str, &str)]) -> Vec<Value> {
    let mut children = vec![json!({ "id": "title", "component": "Text", "variant": "title", "align": "center", "text": title })];
    children.extend(text.map(|t| json!({ "id": "text", "component": "Text", "variant": "muted", "align": "center", "text": t })));
    children.extend(buttons.iter().map(|(name, label, variant)| json!({ "id": name, "component": "Button", "variant": variant, "label": label, "on": { "press": { "event": { "name": name } } } })));
    let ids: Vec<Value> = children.iter().map(|c| c["id"].clone()).collect();
    children.insert(0, json!({ "id": "root", "component": "Stack", "gap": "sm", "align": "center", "justify": "center", "children": ids }));
    surface(children, json!({}))
}

fn surface(components: Vec<Value>, data: Value) -> Vec<Value> {
    vec![json!({ "version": A2UI_VERSION, "createSurface": { "surfaceId": "app", "catalogId": CORE_MICRO_CATALOG_ID, "components": components, "dataModel": data } })]
}

fn bound(path: &str) -> Value {
    json!({ "@path": path })
}

pub(crate) fn iso(ms: i64) -> String {
    chrono::DateTime::from_timestamp_millis(ms).unwrap_or_default().to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
}

fn record(row: &Value) -> Option<RecordRow> {
    let text = |key: &str| row[key].as_str().map(str::to_string);
    let at = text("createdAt").unwrap_or_default();
    Some(RecordRow {
        id: text("id")?,
        kind: text("kind")?,
        data: row["data"].clone(),
        created_by: text("createdBy"),
        author_id: text("authorId"),
        updated_at: text("updatedAt").unwrap_or_else(|| at.clone()),
        created_at: at,
    })
}
