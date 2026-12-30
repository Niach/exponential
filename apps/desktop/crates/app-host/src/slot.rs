//! An app's own `arc` screen on a round screen (#AOS-5): the first screen of
//! its package whose widget names the `arc` slot, drawn from the app's rows,
//! its buttons run by the format 7 engine.
//!
//! The app draws what it is about; the host draws what every app needs: the
//! line over a screen that saves (the app's name, or how the save stands),
//! "Loading…", "Discard changes?" and "Not connected". What a person changes
//! before saving is the template's `/draft`: a press `set`s it, a save that
//! landed puts it back, and leaving with a changed one asks first.

use std::collections::HashMap;

use eengine_plan::{Planned, Refused, RunInputs, Step};
use eui_core::catalog::{A2UI_VERSION, CORE_MICRO_CATALOG_ID};
use eui_core::data::{get_pointer, set_pointer};
use eui_core::host::query::expand_query_source_with;
use eui_core::host::{
    fill_host_params, kind_computed, kind_refs, kind_transitions, package_widgets, parse_records_source, parse_source, records_value_owned, RecordRow, RecordsContext,
    RecordsQuery,
};
use serde_json::{json, Value};

use crate::host::{AppRef, Clock, Io, IoError, Press, Shown};
use crate::screen::{Do, Phase};

const SLOT: &str = "arc";
/// A press that runs one of the app's actions calls this and its name.
pub const ACTION: &str = "actions_";
const DRAFT: &str = "draft";
/// Where the host's own line reads from.
const LINE: &str = "arc_line";
/// How often a save whose answer is lost is sent (it lands once).
const TRIES: usize = 3;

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
}

impl Template {
    fn of(envelope: &Value) -> Option<Template> {
        let view = eengine_plan::view(envelope, envelope["id"].as_str()?, &[]).ok()?;
        let widget = package_widgets(&view).into_iter().find(|w| w.slots.iter().any(|s| s == SLOT))?;
        let t = &view["templates"][&widget.template];
        let components = t["components"].as_array()?.clone();
        let text = |v: &Value| v.as_str().map(str::to_string);
        Some(Template {
            saves: components.iter().any(|c| c["on"]["press"]["functionCall"]["@call"].as_str().is_some_and(|f| f.starts_with(ACTION))),
            data: if t["data"].is_object() { t["data"].clone() } else { json!({}) },
            bindings: t["bindings"].as_array().into_iter().flatten().filter_map(|b| Some((text(&b["path"])?, text(&b["source"])?))).collect(),
            queries: view["queries"].clone(),
            records: view["records"].clone(),
            components,
        })
    }

    /// The queries of its bindings, the host's params (`${today}`…) filled in.
    fn queries(&self, today: &str, now: &str) -> Vec<(&str, RecordsQuery)> {
        let params = json!({ "today": today, "now": now, "month": today.get(..7) });
        let query = |source: &str| parse_records_source(&parse_source(&expand_query_source_with(&fill_host_params(source, Some(&params)), Some(&self.queries), Some(&params)))?);
        self.bindings.iter().filter_map(|(path, source)| Some((path.as_str(), query(source)?))).collect()
    }

    /// Its screen over `data`: as the app draws it, under the host's line
    /// when it saves, no button to press meanwhile.
    fn components(&self) -> Vec<Value> {
        let mut out = self.components.clone();
        if !self.saves {
            return out;
        }
        if let Some(root) = out.iter_mut().find(|c| c["id"] == "root") {
            root["id"] = json!("app_root");
        }
        for button in out.iter_mut().filter(|c| c["component"] == "Button") {
            let own = button.get("disabled").cloned().unwrap_or(json!(false));
            button["disabled"] = json!({ "@call": "or", "args": { "values": [bound(&format!("/{LINE}/saving")), own] } });
        }
        let lines = [("name", None), ("unsaved", Some("warning")), ("saving", None), ("saved", Some("success")), ("failed", Some("danger"))];
        let mut children: Vec<Value> = Vec::new();
        for (state, tone) in lines {
            let mut line = json!({ "id": format!("{LINE}_{state}"), "component": "Text", "variant": "caption", "align": "center", "lines": 2,
                "text": bound(&format!("/{LINE}/text")), "visible": bound(&format!("/{LINE}/{state}")) });
            if let Some(tone) = tone {
                line["tone"] = json!(tone);
            }
            children.push(line["id"].clone());
            out.push(line);
        }
        children.push(json!("app_root"));
        out.push(json!({ "id": "root", "component": "Stack", "gap": "xs", "align": "center", "justify": "center", "children": children }));
        out
    }
}

/// The screen `envelope` has for the ARC as it stands before anything is
/// read, for the caller to check that the ARC draws it; `None` = it has none.
pub fn preview(envelope: &Value) -> Option<Vec<Value>> {
    let t = Template::of(envelope)?;
    let data = read(&t.components, &t.data);
    Some(surface(t.components(), data))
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
        let (today, now) = (clock.today(), iso(clock.now_ms()));
        let queries = t.queries(&today, &now);
        let mut kinds: Vec<String> = queries.iter().filter_map(|(_, q)| q.from.clone()).collect();
        kinds.sort();
        kinds.dedup();
        let rows = if kinds.is_empty() { Vec::new() } else { io.rows(&self.app, &kinds)? };
        let rows: Vec<RecordRow> = rows.iter().filter_map(record).collect();
        for (path, query) in queries {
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
        Ok(())
    }

    /// Plans `action` over the rows as they are now.
    fn plan(&self, io: &dyn Io, clock: &dyn Clock, action: &str, args: &Value) -> Result<Planned, Option<String>> {
        let (Some(envelope), Some(t)) = (&self.envelope, &self.template) else { return Err(None) };
        let host = |why: &str| {
            log::info!("apps: {}: a save didn't start: {why}", self.app.package);
            None
        };
        // What an action looks at isn't known before it runs: every kind.
        let kinds: Vec<String> = t.records.as_object().into_iter().flat_map(|r| r.keys().cloned()).collect();
        let rows = io.rows(&self.app, &kinds).map_err(|_| host("the rows can't be read"))?;
        let rows: Vec<Value> = rows.iter().map(|r| json!({ "id": r["id"], "kind": r["kind"], "data": r["data"], "createdBy": r["createdBy"], "authorId": r["authorId"] })).collect();
        let rand = format!("{}{}", uuid::Uuid::new_v4().simple(), uuid::Uuid::new_v4().simple());
        let today = clock.today();
        let inputs = RunInputs { now_ms: clock.now_ms(), rand_hex: &rand, device: &self.device, today: Some(&today), me: Some(&self.me), devices: &[] };
        match eengine_plan::plan(&self.app.id, envelope, &rows, action, args, &inputs, &[]) {
            Ok(Step::Done(p)) if p.calls.is_empty() => Ok(p),
            Ok(_) => Err(host("the action needs more than the app's own records")),
            // The app's own message can carry its data: shown, not logged.
            Err(Refused::App(why)) => Err(Some(why)),
            Err(Refused::Host(why)) => Err(host(&why)),
        }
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
            false => io.commit(&self.app, &sent.planned.writes, &sent.write_id),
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
        match (self.phase, press) {
            (Phase::Confirm, Press::Event(name)) if name == "keep" => {
                self.phase = Phase::Ready;
                None
            }
            (Phase::Confirm, Press::Event(name)) if name == "discard" => {
                self.reset_draft();
                Some(Do::Close)
            }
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
            Phase::Ready | Phase::Failed if self.dirty() => {
                self.phase = Phase::Confirm;
                None
            }
            Phase::Confirm => {
                self.phase = Phase::Ready;
                None
            }
            _ => Some(Do::Close),
        }
    }

    fn perform(&mut self, io: &dyn Io, clock: &dyn Clock, todo: Do) -> Option<Do> {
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

    fn messages(&mut self) -> Vec<Value> {
        match (self.phase, &self.template) {
            (Phase::Confirm, _) => page("Discard changes?", None, &[("keep", "Keep editing", "secondary"), ("discard", "Discard", "destructive")]),
            (Phase::Offline, _) => page("Not connected", Some("Open ARC on your computer."), &[("retry", "Try again", "secondary")]),
            (Phase::Loading, _) | (_, None) => page("Loading…", None, &[]),
            (_, Some(t)) => {
                let mut data = read(&t.components, &self.data);
                if t.saves {
                    data[LINE] = self.line();
                }
                surface(t.components(), data)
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

fn iso(ms: i64) -> String {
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
