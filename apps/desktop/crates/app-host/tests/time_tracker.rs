//! The hours face on the time-tracker sample (samples/apps/v7/time-tracker):
//! read, step, save through the format 7 engine, a lost answer, a refusal,
//! and the round screen in each state. `APP_HOST_PICTURES=<dir>` writes the
//! screens as PNG. Then the same app over its own `arc` screen (#AOS-5,
//! `time-tracker-arc.json`).

use std::path::PathBuf;
use std::sync::Mutex;

use app_host::host::{AppRef, Clock, Io, IoError, Running};
use app_host::{Do, Face, Phase, Press, Shown, SlotApp};
use serde_json::{json, Value};

fn repo() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../..")
}

fn envelope() -> Value {
    let text = std::fs::read_to_string(repo().join("samples/apps/v7/time-tracker/package.json")).unwrap();
    serde_json::from_str(&text).unwrap()
}

fn face() -> Face {
    Face::load(&PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("faces/time-tracker.json")).unwrap()
}

/// Exponential with the sample's seed rows.
struct Fake {
    rows: Mutex<Vec<Value>>,
    /// What the next commit does.
    next: Mutex<Vec<Next>>,
    commits: Mutex<Vec<(Vec<Value>, String)>>,
    offline: Mutex<bool>,
    /// The write ids that landed.
    landed: Mutex<std::collections::HashSet<String>>,
}

#[derive(Clone, Copy)]
enum Next {
    /// Lands, but the answer is lost.
    LandsLost,
    /// Nothing lands, the answer is lost.
    Lost,
}

impl Fake {
    fn new() -> Fake {
        let text = std::fs::read_to_string(repo().join("samples/apps/v7/time-tracker/seed.json")).unwrap();
        let seed: Vec<Value> = serde_json::from_str(&text).unwrap();
        let rows = seed
            .into_iter()
            .enumerate()
            .map(|(i, r)| json!({ "id": format!("r{i}"), "kind": r["kind"], "data": r["data"], "createdAt": format!("2026-11-01T00:00:{i:02}Z") }))
            .collect();
        Fake {
            rows: Mutex::new(rows),
            next: Mutex::default(),
            commits: Mutex::default(),
            offline: Mutex::new(false),
            landed: Mutex::default(),
        }
    }

    fn land(&self, writes: &[Value]) {
        let mut rows = self.rows.lock().unwrap();
        for w in writes {
            match w["op"].as_str() {
                Some("upsert") => {
                    let id = w["id"].as_str().or(w["newId"].as_str()).unwrap().to_string();
                    match rows.iter_mut().find(|r| r["id"] == id.as_str()) {
                        // A patch merges onto the row (shallow), as the server does.
                        Some(r) => {
                            for (k, v) in w["data"].as_object().unwrap() {
                                r["data"][k] = v.clone();
                            }
                        }
                        // The server's clock is ahead of the computer's.
                        None => {
                            let at = format!("2027-01-01T00:00:{:02}.000Z", rows.len());
                            rows.push(json!({ "id": id, "kind": w["kind"], "data": w["data"], "authorId": "me", "createdAt": at }));
                        }
                    }
                }
                Some("delete") => rows.retain(|r| r["id"] != w["id"]),
                _ => panic!("{w}"),
            }
        }
    }

    /// Today's entries' hours (a decimal is text or a number).
    fn today_hours(&self) -> Vec<f64> {
        let rows = self.rows.lock().unwrap();
        let hours = |v: &Value| v.as_f64().or_else(|| v.as_str()?.parse().ok()).unwrap();
        rows.iter().filter(|r| r["data"]["date"] == TODAY).map(|r| hours(&r["data"]["hours"])).collect()
    }
}

impl Io for &Fake {
    fn apps(&self) -> Result<Vec<AppRef>, IoError> {
        Ok(vec![app()])
    }
    fn envelope(&self, _: &AppRef) -> Result<Value, IoError> {
        Ok(envelope())
    }
    fn rows(&self, _: &AppRef, me: &str, kinds: &[String]) -> Result<Vec<Value>, IoError> {
        assert_eq!(me, "me", "read as who it is shown to");
        if *self.offline.lock().unwrap() {
            return Err(IoError::Unreachable("down".into()));
        }
        let rows = self.rows.lock().unwrap();
        Ok(rows.iter().filter(|r| kinds.iter().any(|k| r["kind"] == k.as_str())).cloned().collect())
    }
    fn commit(&self, _: &AppRef, me: &str, writes: &[Value], write_id: &str) -> Result<(), IoError> {
        assert_eq!(me, "me", "saved as who pressed");
        let mut commits = self.commits.lock().unwrap();
        commits.push((writes.to_vec(), write_id.to_string()));
        drop(commits);
        // The server lands a write id once.
        let seen = !self.landed.lock().unwrap().insert(write_id.to_string());
        let next = self.next.lock().unwrap().pop();
        if matches!(next, Some(Next::Lost)) && !seen {
            self.landed.lock().unwrap().remove(write_id);
        }
        match next {
            Some(Next::LandsLost) => {
                if !seen {
                    self.land(writes);
                }
                Err(IoError::Unclear("lost".into()))
            }
            Some(Next::Lost) => Err(IoError::Unclear("lost".into())),
            None => {
                if !seen {
                    self.land(writes);
                }
                Ok(())
            }
        }
    }
}

const TODAY: &str = "2026-11-04";

struct Fixed;

impl Clock for Fixed {
    fn now_ms(&self) -> i64 {
        1_793_800_000_000
    }
    fn today(&self) -> String {
        TODAY.into()
    }
}

fn app() -> AppRef {
    AppRef {
        id: "00000000-0000-4000-8000-000000000001".into(),
        package: "exponential-time-tracker".into(),
        slug: "time-tracker".into(),
        team_id: "team".into(),
        team: "Exponential".into(),
        name: "Time tracker".into(),
        version: Some("1.1.0".into()),
    }
}

/// Runs `todo` and what follows it.
fn perform(r: &mut Running, io: &dyn Io, todo: Option<Do>) {
    let mut todo = todo;
    while let Some(t) = todo {
        todo = r.perform(io, &Fixed, t);
    }
}

fn data(r: &Running) -> serde_json::Map<String, Value> {
    r.screen().data()
}

/// The round screen's picture of what was sent so far.
struct Pictures {
    surface: eui_micro::MicroSurface,
    dir: Option<PathBuf>,
}

impl Pictures {
    fn new() -> Pictures {
        Pictures {
            surface: eui_micro::MicroSurface::new(eui_micro::assets::Assets::embedded()),
            dir: std::env::var_os("APP_HOST_PICTURES").map(PathBuf::from),
        }
    }

    /// Applies the messages (they must reduce without issues) and paints.
    fn take(&mut self, r: &mut Running, name: &str) {
        for m in r.messages() {
            let outcome = self.surface.surface_mut().apply(&m).unwrap();
            assert!(outcome.issues.is_empty(), "{name}: {:?}", outcome.issues);
        }
        self.surface.reset();
        let frames = self.surface.frame(0.0);
        assert!(!frames.is_empty(), "{name}: nothing painted");
        let mut screen = eui_micro::raster::Screen::new(eui_micro::ScreenSpec::DEFAULT);
        for f in &frames {
            screen.apply(eui_micro::assets::Assets::embedded(), &eui_micro::wire::decode(f).unwrap());
        }
        let picture = screen.golden();
        fits_the_circle(&picture, name);
        if let Some(dir) = &self.dir {
            std::fs::create_dir_all(dir).unwrap();
            picture.save(dir.join(format!("{name}.png"))).unwrap();
        }
    }
}

/// Nothing is painted within [`MARGIN`] px of the round screen's edge.
const MARGIN: f32 = 16.0;

fn fits_the_circle(picture: &image::RgbaImage, name: &str) {
    let (w, h) = picture.dimensions();
    let (cx, cy, r) = (w as f32 / 2.0, h as f32 / 2.0, w as f32 / 2.0);
    let ground = *picture.get_pixel(w / 2, 2);
    for y in 0..h {
        for x in 0..w {
            let d = ((x as f32 + 0.5 - cx).powi(2) + (y as f32 + 0.5 - cy).powi(2)).sqrt();
            if d < r - MARGIN || d > r - 1.0 {
                continue;
            }
            let p = picture.get_pixel(x, y);
            let near = p.0.iter().zip(ground.0.iter()).take(3).all(|(a, b)| a.abs_diff(*b) <= 8);
            assert!(near, "{name}: something is painted at ({x}, {y}), {:.0} px from the edge", r - d);
        }
    }
}

#[test]
fn todays_hours_are_read_stepped_and_saved_once() {
    let fake = Fake::new();
    let io = &fake;
    let mut pics = Pictures::new();
    let (mut r, todo) = Running::new(app(), face(), "me", "hours", "test");
    pics.take(&mut r, "1-loading");
    perform(&mut r, &io, Some(todo));
    assert_eq!(r.screen().phase(), Phase::Ready);
    // 5 h today; November 7,5 + 1 + 8 + 5 = 21,5 of 160.
    assert_eq!(data(&r)["hours"], "5,00 h");
    assert_eq!(data(&r)["remaining"], "138,50");
    assert_eq!(data(&r)["noSave"], true);
    pics.take(&mut r, "2-today");

    assert_eq!(r.tap(&Fixed, "plus"), None);
    assert_eq!(r.tap(&Fixed, "plus"), None);
    assert_eq!(data(&r)["hours"], "5,50 h");
    assert_eq!(data(&r)["remaining"], "138,50");
    assert_eq!(data(&r)["unsaved"], true);
    pics.take(&mut r, "3-unsaved");

    let save = r.tap(&Fixed, "save");
    assert!(matches!(save, Some(Do::Save { .. })));
    assert_eq!(data(&r)["saving"], true);
    pics.take(&mut r, "4-saving");
    perform(&mut r, &io, save);
    assert_eq!(r.screen().phase(), Phase::Saved);
    assert_eq!(fake.today_hours(), vec![5.5], "the entry is updated, not a second one");
    assert_eq!(fake.commits.lock().unwrap().len(), 1);
    assert_eq!(data(&r)["remaining"], "138,00", "what is left changes once the save is confirmed");
    pics.take(&mut r, "5-saved");
}

#[test]
fn a_lost_answer_is_read_again_and_never_saved_twice() {
    let fake = Fake::new();
    let io = &fake;
    let (mut r, todo) = Running::new(app(), face(), "me", "hours", "test");
    perform(&mut r, &io, Some(todo));
    r.tap(&Fixed, "plus");
    // Lands, the answer is lost: read again → saved.
    fake.next.lock().unwrap().push(Next::LandsLost);
    let save = r.tap(&Fixed, "save");
    perform(&mut r, &io, save);
    assert_eq!(r.screen().phase(), Phase::Saved);
    assert_eq!(fake.today_hours(), vec![5.25]);

    // Doesn't land, the answer is lost: failed, the edit stays; another try
    // keeps its write id.
    r.tap(&Fixed, "plus");
    fake.next.lock().unwrap().push(Next::Lost);
    let save = r.tap(&Fixed, "save");
    perform(&mut r, &io, save);
    assert_eq!(r.screen().phase(), Phase::Failed);
    assert_eq!(data(&r)["hours"], "5,50 h");
    let save = r.tap(&Fixed, "save");
    perform(&mut r, &io, save);
    assert_eq!(r.screen().phase(), Phase::Saved);
    assert_eq!(fake.today_hours(), vec![5.5]);
    let commits = fake.commits.lock().unwrap();
    assert_eq!(commits[1].1, commits[2].1, "the same edit, the same write id");
}

#[test]
fn a_new_day_gets_an_entry_and_the_app_refuses_nothing_less_than_a_quarter() {
    let fake = Fake::new();
    fake.rows.lock().unwrap().retain(|r| r["data"]["date"] != TODAY);
    let io = &fake;
    let (mut r, todo) = Running::new(app(), face(), "me", "hours", "test");
    perform(&mut r, &io, Some(todo));
    assert_eq!(data(&r)["hours"], "0,00 h");
    assert_eq!(r.tap(&Fixed, "save"), None, "0 hours");
    r.tap(&Fixed, "plus");
    let save = r.tap(&Fixed, "save");
    perform(&mut r, &io, save);
    assert_eq!(r.screen().phase(), Phase::Saved);
    assert_eq!(fake.today_hours().len(), 1);
}

#[test]
fn the_other_screens() {
    let fake = Fake::new();
    let io = &fake;
    let mut pics = Pictures::new();
    let (mut r, todo) = Running::new(app(), face(), "me", "hours", "test");
    perform(&mut r, &io, Some(todo));
    // Over the month's target: red.
    for _ in 0..8 {
        r.tap(&Fixed, "plus");
    }
    fake.rows.lock().unwrap().push(json!({"id": "big", "kind": "Entry", "data": {"date": "2026-11-05", "hours": "140"}}));
    perform(&mut r, &io, Some(Do::Load));
    assert_eq!(data(&r)["negative"], true);
    assert_eq!(data(&r)["remaining"], "-1,50");
    pics.take(&mut r, "6-over-target");
    // Back with unsaved hours.
    assert_eq!(r.back(), None);
    assert_eq!(r.screen().phase(), Phase::Confirm);
    pics.take(&mut r, "7-discard");
    assert_eq!(r.tap(&Fixed, "keep"), None);
    // A save that doesn't land.
    *fake.offline.lock().unwrap() = true;
    let save = r.tap(&Fixed, "save");
    perform(&mut r, &io, save);
    assert_eq!(r.screen().phase(), Phase::Failed);
    pics.take(&mut r, "8-failed");
    // Exponential away.
    let (mut r, todo) = Running::new(app(), face(), "me", "hours2", "test");
    perform(&mut r, &io, Some(todo));
    assert_eq!(r.screen().phase(), Phase::Offline);
    pics.take(&mut r, "9-offline");
    *fake.offline.lock().unwrap() = false;
    let retry = r.tap(&Fixed, "retry");
    perform(&mut r, &io, retry);
    assert_eq!(r.screen().phase(), Phase::Ready);
}

/// The sample with its `arc` screen, unsigned: the screen isn't in the one
/// the sample's author signed.
fn with_arc() -> Value {
    let text = std::fs::read_to_string(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/time-tracker-arc.json")).unwrap();
    let arc: Value = serde_json::from_str(&text).unwrap();
    let mut e = envelope();
    for key in ["hash", "signature"] {
        e.as_object_mut().unwrap().remove(key);
    }
    let body = &mut e["body"];
    for (name, query) in arc["queries"].as_object().unwrap() {
        body["queries"][name] = query.clone();
    }
    body["screens"] = arc["screens"].clone();
    body["templates"]["arc"] = arc["template"].clone();
    e
}

/// An app's own screen on an ARC: what it shows, and what its buttons do.
struct Arc {
    slot: SlotApp,
    /// The screen the ARC has, and its components.
    micro: eui_micro::MicroSurface,
    root: Value,
    pictures: Option<PathBuf>,
}

impl Arc {
    fn open(io: &dyn Io) -> Arc {
        let (slot, todo) = SlotApp::new(app(), Some(with_arc()), "me", "test");
        let micro = eui_micro::MicroSurface::new(eui_micro::assets::Assets::embedded());
        let mut arc = Arc { slot, micro, root: Value::Null, pictures: std::env::var_os("APP_HOST_PICTURES").map(PathBuf::from) };
        arc.draw("loading");
        arc.perform(io, Some(todo));
        arc
    }

    fn perform(&mut self, io: &dyn Io, mut todo: Option<Do>) {
        while let Some(t) = todo {
            todo = self.slot.perform(io, &Fixed, t);
        }
    }

    /// Sends the screen as the hub does; it must fit the glass.
    fn draw(&mut self, name: &str) {
        let surface = arc_core::a2ui::surface_from_messages(&self.slot.messages()).unwrap().unwrap();
        arc_display::Display::check_drawing(&surface).unwrap_or_else(|e| panic!("{name}: {e}"));
        if self.root != surface.root {
            self.micro = eui_micro::MicroSurface::new(eui_micro::assets::Assets::embedded());
            let outcome = self.micro.surface_mut().set_nested(serde_json::from_value(surface.root.clone()).unwrap());
            assert!(outcome.issues.is_empty(), "{name}: {:?}", outcome.issues);
            self.root = surface.root;
        }
        let data = surface.data.unwrap_or_default().into_iter().map(|(k, v)| (format!("/{k}"), v)).collect();
        self.micro.surface_mut().set_data_all(data).unwrap();
        self.micro.reset();
        let mut screen = eui_micro::raster::Screen::new(eui_micro::ScreenSpec::DEFAULT);
        for f in &self.micro.frame(0.0) {
            screen.apply(eui_micro::assets::Assets::embedded(), &eui_micro::wire::decode(f).unwrap());
        }
        let picture = screen.golden();
        fits_the_circle(&picture, name);
        if let Some(dir) = &self.pictures {
            std::fs::create_dir_all(dir).unwrap();
            picture.save(dir.join(format!("arc-{name}.png"))).unwrap();
        }
    }

    /// Taps the component `id`, on the screen the ARC has.
    fn tap(&mut self, id: &str) -> Option<Do> {
        use eui_core::surface::OutEvent;
        let surface = self.micro.surface_mut();
        let node = surface.nodes().into_iter().find(|n| n.id == id).unwrap_or_else(|| panic!("no {id}"));
        let mut todo = None;
        for e in surface.event(node.index, "press", None) {
            let press = match e {
                OutEvent::Action { name, .. } => Press::Event(name),
                OutEvent::DataChanged { path, value } => Press::Set { path, value },
                OutEvent::FunctionCall { name, args, .. } => Press::Call { name, args },
                other => panic!("{other:?}"),
            };
            todo = self.slot.press(&Fixed, press);
        }
        todo
    }

    fn disabled(&mut self, id: &str) -> bool {
        let nodes = self.micro.surface_mut().nodes();
        nodes.iter().find(|n| n.id == id).unwrap_or_else(|| panic!("no {id}")).props.get("disabled") == Some(&json!(true))
    }

    /// Every text on the screen.
    fn says(&mut self) -> String {
        let nodes = self.micro.surface_mut().nodes();
        let texts: Vec<&str> = nodes.iter().filter_map(|n| n.props.get("text")?.as_str()).collect();
        texts.join(" | ")
    }
}

/// The sample's rows as Exponential has them: written by the person, a
/// decimal as a number.
fn mine() -> Fake {
    let fake = Fake::new();
    for r in fake.rows.lock().unwrap().iter_mut() {
        r["authorId"] = json!("me");
        for key in ["hours", "hours_per_month"] {
            if let Some(n) = r["data"][key].as_str().and_then(|s| s.parse::<f64>().ok()) {
                r["data"][key] = json!(n);
            }
        }
    }
    fake
}

#[test]
fn an_apps_own_screen_shows_its_rows_and_saves_once() {
    let fake = mine();
    let io = &fake;
    let mut arc = Arc::open(&io);
    arc.draw("today");
    assert_eq!(arc.slot.phase(), Phase::Ready);
    let says = arc.says();
    assert!(says.contains("Time tracker") && says.contains("5:00 h") && says.contains("138:30 h left"), "{says}");
    assert_eq!(arc.tap("save"), None, "nothing to save yet");
    assert_eq!(arc.slot.back(), Some(Do::Close));

    arc.tap("plus");
    arc.draw("unsaved");
    assert!(!["minus", "plus", "save"].iter().any(|id| arc.disabled(id)));
    arc.tap("plus");
    arc.draw("unsaved");
    let says = arc.says();
    assert!(says.contains("Not saved") && says.contains("5:30 h"), "{says}");

    let save = arc.tap("save");
    assert!(matches!(save, Some(Do::Run { .. })), "{save:?}");
    arc.draw("saving");
    assert!(arc.says().contains("Saving…"));
    assert!(["minus", "plus", "save"].iter().all(|id| arc.disabled(id)), "greyed out");
    assert_eq!(arc.tap("plus"), None);
    arc.perform(&io, save);
    arc.draw("saved");
    let says = arc.says();
    assert!(says.contains("Saved") && says.contains("5:30 h") && says.contains("138:00 h left"), "{says}");
    assert_eq!(fake.today_hours(), vec![5.5], "the entry is updated, not a second one");
    assert_eq!(fake.commits.lock().unwrap().len(), 1);
    assert_eq!(arc.slot.back(), Some(Do::Close));
}

#[test]
fn an_apps_own_screen_keeps_an_edit_that_did_not_land() {
    let fake = mine();
    let io = &fake;
    let mut arc = Arc::open(&io);
    arc.draw("today");
    // The answer is lost, the write isn't: it goes out again under its id.
    fake.next.lock().unwrap().push(Next::LandsLost);
    arc.tap("plus");
    let save = arc.tap("save");
    arc.perform(&io, save);
    assert_eq!(arc.slot.phase(), Phase::Saved);
    assert_eq!(fake.today_hours(), vec![5.25]);
    arc.draw("today");
    // Nothing lands: the edit stays, and the next press is the same save.
    fake.next.lock().unwrap().extend([Next::Lost, Next::Lost, Next::Lost]);
    arc.tap("plus");
    let save = arc.tap("save");
    arc.perform(&io, save);
    assert_eq!(arc.slot.phase(), Phase::Failed);
    arc.draw("failed");
    let says = arc.says();
    assert!(says.contains("Couldn’t save") && says.contains("5:30 h"), "{says}");
    let save = arc.tap("save");
    arc.perform(&io, save);
    assert_eq!(arc.slot.phase(), Phase::Saved);
    assert_eq!(fake.today_hours(), vec![5.5]);
    let commits = fake.commits.lock().unwrap();
    assert_eq!(commits.iter().map(|c| &c.1).collect::<std::collections::HashSet<_>>().len(), 2, "two saves");
}

#[test]
fn the_hosts_own_pages_and_the_apps_refusal() {
    let fake = mine();
    let io = &fake;
    let mut arc = Arc::open(&io);
    arc.draw("today");
    let refused = arc.slot.press(&Fixed, Press::Call { name: "actions_log".into(), args: json!({ "date": TODAY, "hours": 0 }) });
    arc.perform(&io, refused);
    arc.draw("refused");
    assert!(arc.says().contains("Log more than 0 hours"));
    assert!(fake.commits.lock().unwrap().is_empty());

    arc.tap("plus");
    assert_eq!(arc.slot.back(), None);
    arc.draw("discard");
    arc.tap("keep");
    arc.draw("unsaved");
    assert!(arc.says().contains("5:15 h"), "the edit is still there");
    arc.slot.back();
    arc.draw("discard");
    assert_eq!(arc.tap("discard"), Some(Do::Close));

    *fake.offline.lock().unwrap() = true;
    let mut arc = Arc::open(&io);
    arc.draw("offline");
    *fake.offline.lock().unwrap() = false;
    let retry = arc.tap("retry");
    arc.perform(&io, retry);
    assert_eq!(arc.slot.phase(), Phase::Ready);
}

/// A clock that moves on with every look, so records have an order.
struct Ticks(std::sync::atomic::AtomicI64);

impl Clock for Ticks {
    fn now_ms(&self) -> i64 {
        self.0.fetch_add(1000, std::sync::atomic::Ordering::Relaxed)
    }
    fn today(&self) -> String {
        TODAY.into()
    }
}

/// The sample with a screen that counts: "+1" logs an hour, "Undo" takes
/// back the last one it logged.
fn counter() -> Value {
    let mut e = with_arc();
    let body = &mut e["body"];
    body["records"]["Entry"]["fields"]["at"] = json!({ "type": "DateTime?" });
    let param = |name: &str, kind: &str| json!({ "name": name, "type": kind });
    body["actions"]["add"] = json!({ "params": [param("now", "DateTime"), param("date", "Date"), param("hours", "Dec")], "uses": ["ui"], "steps": [
        { "op": "require", "expr": "hours <= 24", "else": "\"A day has 24 hours\"" },
        { "op": "insert", "kind": "Entry", "fields": { "date": "date", "hours": "hours", "at": "now" } },
        // Closes a sheet and says so in the app's own screens.
        { "op": "port", "port": "ui", "call": "setSurface", "args": { "path": "\"/open\"", "value": "false" } },
        { "op": "port", "port": "ui", "call": "toast", "args": { "message": "'Added'" } },
    ] });
    body["actions"]["undo"] = json!({ "params": [], "uses": [], "steps": [
        { "op": "let", "name": "last", "query": { "kind": "Entry", "where": "self.at != null", "orderBy": [{ "field": "at", "desc": true }], "limit": 1 } },
        { "op": "for", "var": "e", "in": "last", "steps": [{ "op": "delete", "target": "e" }] },
    ] });
    body["queries"]["last"] = json!({ "from": "Entry", "mine": true, "sort": [["createdAt", "desc"]], "limit": 1 });
    let button = |id: &str, label: &str, action: &str, args: Value| json!({ "id": id, "component": "Button", "label": label, "on": { "press": { "functionCall": { "@call": action, "args": args } } } });
    body["templates"]["arc"] = json!({
        "data": { "today": { "rows": [], "sum": 0 }, "last": { "rows": [] } },
        "bindings": [{ "path": "/today", "source": "records:Entry?query=today" }, { "path": "/last", "source": "records:Entry?query=last" }],
        "components": [
            { "id": "root", "component": "Stack", "gap": "sm", "align": "center", "children": ["sum", "plus", "undo"] },
            { "id": "sum", "component": "Heading", "level": "h1", "text": { "@call": "expr", "args": { "expr": "text(s)", "default": "0", "vars": { "s": { "@path": "/today/sum" } } } } },
            button("plus", "+1", "actions_add", json!({ "date": TODAY, "hours": 1 })),
            button("undo", "Undo", "actions_undo", json!({})),
        ],
    });
    e
}

struct Counter {
    arc: Arc,
    clock: Ticks,
}

impl Counter {
    fn open(io: &dyn Io) -> Counter {
        let (slot, todo) = SlotApp::new(app(), Some(counter()), "me", "test");
        let micro = eui_micro::MicroSurface::new(eui_micro::assets::Assets::embedded());
        let mut arc = Arc { slot, micro, root: Value::Null, pictures: std::env::var_os("APP_HOST_PICTURES").map(PathBuf::from) };
        arc.perform(io, Some(todo));
        let mut c = Counter { arc, clock: Ticks(1_793_800_000_000.into()) };
        c.draw("open");
        c
    }

    fn draw(&mut self, name: &str) {
        self.arc.draw(&format!("count-{name}"));
    }

    fn press(&mut self, action: &str, args: Value) {
        let press = Press::Call { name: format!("actions_{action}"), args };
        assert!(self.arc.slot.counts(&press));
        assert_eq!(self.arc.slot.press(&self.clock, press), None);
    }

    fn plus(&mut self) {
        self.press("add", json!({ "date": TODAY, "hours": 1 }));
    }

    /// The next job, done; whether there was one.
    fn work(&mut self, io: &dyn Io, due: bool) -> bool {
        let Some(job) = self.arc.slot.job(due) else { return false };
        assert!(self.arc.slot.job(true).is_none(), "one at a time");
        let done = job.go(io);
        self.arc.slot.finished(&self.clock, done);
        true
    }

    fn sum(&self) -> f64 {
        self.arc.slot.data()["today"]["sum"].as_f64().unwrap()
    }

    fn ids(fake: &Fake) -> Vec<String> {
        fake.commits.lock().unwrap().iter().map(|c| c.1.clone()).collect()
    }
}

#[test]
fn every_press_counts_at_once_and_is_saved_in_order() {
    let fake = mine();
    let io = &fake;
    let mut c = Counter::open(&io);
    assert_eq!(c.sum(), 5.0);
    assert_eq!(c.arc.slot.repeats(), ["actions_add", "actions_undo"]);
    let phase = |c: &Counter| c.arc.slot.phase();
    c.plus();
    assert_eq!((c.sum(), phase(&c)), (6.0, Phase::Saving), "before anything is sent");
    c.draw("saving");
    assert!(c.arc.says().contains("Saving…"));
    assert!(!c.arc.disabled("plus") && !c.arc.disabled("undo"));
    // The first is on its way while the next ones come.
    let job = c.arc.slot.job(false).unwrap();
    c.plus();
    let last = c.arc.slot.data()["last"]["rows"][0]["id"].clone();
    c.plus();
    assert_eq!(c.sum(), 8.0);
    let undone = c.arc.slot.data()["last"]["rows"][0]["id"].clone();
    assert_ne!(last, undone);
    c.press("undo", json!({}));
    assert_eq!(c.sum(), 7.0, "Undo takes the last press back before it is saved");
    assert_eq!(c.arc.slot.data()["last"]["rows"][0]["id"], last);
    let done = job.go(&io);
    c.arc.slot.finished(&c.clock, done);
    assert_eq!((c.sum(), phase(&c), c.arc.slot.unfinished()), (7.0, Phase::Saving, 3));
    while c.arc.slot.unfinished() > 0 {
        assert!(c.work(&io, false));
        assert_eq!(c.sum(), 7.0);
        assert_eq!(c.arc.slot.data()["last"]["rows"][0]["id"], last, "the server's clock changes no order");
    }
    assert_eq!(phase(&c), Phase::Saved);
    c.draw("saved");
    assert!(c.arc.says().contains("Saved"));
    assert_eq!(fake.today_hours(), [5.0, 1.0, 1.0]);
    let ids = Counter::ids(&fake);
    assert_eq!(ids.iter().collect::<std::collections::HashSet<_>>().len(), 4, "a write id each: {ids:?}");
    // Then the rows are read once more, and "Saved" stays.
    assert!(c.work(&io, false) && !c.work(&io, false));
    assert_eq!((c.sum(), phase(&c)), (7.0, Phase::Saved));
}

#[test]
fn a_press_that_did_not_land_is_sent_again_once_and_the_next_ones_wait() {
    let fake = mine();
    let io = &fake;
    let mut c = Counter::open(&io);
    // It landed, but no answer came, three times.
    fake.next.lock().unwrap().extend([Next::LandsLost, Next::LandsLost, Next::LandsLost]);
    c.plus();
    let job = c.arc.slot.job(false).unwrap();
    c.plus();
    let done = job.go(&io);
    c.arc.slot.finished(&c.clock, done);
    assert_eq!((c.arc.slot.phase(), c.sum()), (Phase::Failed, 5.0), "the saved number");
    c.draw("failed");
    let says = c.arc.says();
    assert!(says.contains("Couldn’t save") && says.contains('5'), "{says}");
    assert!(!c.work(&io, true), "nothing goes out by itself");
    // A press made before that screen came still counts, in its turn.
    c.plus();
    assert_eq!((c.arc.slot.phase(), c.arc.slot.unfinished()), (Phase::Failed, 3));
    assert_eq!(c.arc.tap("arc_retry"), None);
    assert_eq!((c.arc.slot.phase(), c.sum()), (Phase::Saving, 8.0));
    while c.arc.slot.unfinished() > 0 {
        assert!(c.work(&io, false));
    }
    assert_eq!(fake.today_hours(), [5.0, 1.0, 1.0, 1.0], "three presses, three entries");
    let ids = Counter::ids(&fake);
    assert!(ids[..4].iter().all(|id| *id == ids[0]), "the same press again: {ids:?}");
    c.work(&io, false);
    assert_eq!((c.sum(), c.arc.slot.phase()), (8.0, Phase::Saved));
}

#[test]
fn without_a_connection_the_saved_number_stays_and_leaving_asks() {
    let fake = mine();
    let io = &fake;
    let mut c = Counter::open(&io);
    *fake.offline.lock().unwrap() = true;
    assert!(c.work(&io, true));
    assert_eq!((c.sum(), c.arc.slot.phase()), (5.0, Phase::Ready), "a failed read changes nothing");
    c.plus();
    c.work(&io, false);
    assert_eq!((c.arc.slot.phase(), c.sum()), (Phase::Offline, 5.0));
    c.draw("offline");
    let says = c.arc.says();
    assert!(says.contains("Not connected") && says.contains('5') && says.contains("Time tracker"), "{says}");
    assert_eq!(c.arc.slot.back(), None, "a press would be lost");
    c.draw("offline-back");
    assert_eq!(c.arc.tap("keep"), None);
    assert_eq!(c.arc.slot.phase(), Phase::Offline);
    c.draw("offline");
    *fake.offline.lock().unwrap() = false;
    c.arc.tap("arc_retry");
    c.work(&io, false);
    assert_eq!((c.arc.slot.phase(), c.sum()), (Phase::Saved, 6.0));
    assert_eq!(fake.today_hours(), [5.0, 1.0]);
    assert_eq!(c.arc.slot.back(), Some(Do::Close));
}

#[test]
fn a_number_changed_elsewhere_shows_unless_something_is_unsaved() {
    let fake = mine();
    let io = &fake;
    let more = |id: &str| fake.rows.lock().unwrap().push(json!({ "id": id, "kind": "Entry", "data": { "date": TODAY, "hours": 2 }, "authorId": "me", "createdAt": "2026-11-04T09:00:00Z" }));
    let mut c = Counter::open(&io);
    more("x");
    assert!(!c.work(&io, false), "not yet time");
    assert!(c.work(&io, true));
    assert_eq!((c.sum(), c.arc.slot.phase()), (7.0, Phase::Ready));
    // A read from before a press is too old for the screen.
    let read = c.arc.slot.job(true).unwrap().go(&io);
    c.plus();
    c.arc.slot.finished(&c.clock, read);
    assert_eq!(c.sum(), 8.0);

    // A form: its Save doesn't count presses, and an edit stops the reading.
    let mut arc = Arc::open(&io);
    arc.draw("today");
    assert!(!arc.slot.counts(&Press::Call { name: "actions_log".into(), args: json!({}) }));
    assert!(arc.slot.repeats().is_empty());
    arc.tap("plus");
    assert!(arc.slot.job(true).is_none());
}

#[test]
fn the_apps_own_no_to_a_press_is_shown_and_the_next_ones_go_on() {
    let fake = mine();
    let io = &fake;
    let mut c = Counter::open(&io);
    c.press("add", json!({ "date": TODAY, "hours": 30 }));
    c.plus();
    while c.arc.slot.unfinished() > 0 {
        c.work(&io, false);
    }
    assert_eq!((c.arc.slot.phase(), c.sum()), (Phase::Failed, 6.0));
    c.draw("said-no");
    assert!(c.arc.says().contains("A day has 24 hours"));
    assert!(!c.arc.disabled("plus"));
}

/// What an ARC may send twice in a row: only what adds an entry or takes back
/// the last one.
#[test]
fn only_adding_and_taking_back_counts_every_press() {
    let fake = mine();
    let counts_in = |action: Value, args: Value, points: bool| {
        let mut e = counter();
        if points {
            e["body"]["records"]["Entry"]["fields"]["of"] = json!({ "type": "Ref<Project>?" });
        }
        e["body"]["actions"]["undo"] = action;
        let parts = e["body"]["templates"]["arc"]["components"].as_array_mut().unwrap();
        parts.iter_mut().find(|c| c["id"] == "undo").unwrap()["on"]["press"]["functionCall"]["args"] = args;
        let (mut slot, todo) = SlotApp::new(app(), Some(e), "me", "test");
        slot.perform(&&fake, &Fixed, todo);
        assert_eq!(slot.phase(), Phase::Ready);
        slot.repeats().contains(&"actions_undo".to_string())
    };
    let counts = |action: Value, args: Value| counts_in(action, args, false);
    let add = json!({ "op": "insert", "kind": "Entry", "fields": { "date": "date", "hours": "dec(1)" } });
    let action = |params: Value, steps: Value| json!({ "params": params, "uses": [], "steps": steps });
    let date = json!([{ "name": "date", "type": "Date" }]);
    let entry = json!([{ "name": "entry", "type": "Ref<Entry>" }]);
    let today = json!({ "date": TODAY });
    assert!(counts(action(date.clone(), json!([add])), today.clone()));
    assert!(!counts_in(action(date.clone(), json!([add])), today.clone(), true), "it can point to another record");
    assert!(counts_in(counter()["body"]["actions"]["undo"].clone(), json!({}), true), "taking back still finds its own");
    assert!(counts(action(date.clone(), json!([add])), json!({ "date": { "@path": "/last/rows/0/data/date" } })));
    assert!(!counts(action(date.clone(), json!([add])), json!({ "date": { "@path": "/draft/date" } })), "something unsaved");
    let change = json!({ "op": "update", "target": "entry", "fields": { "hours": "dec(2)" } });
    let remove = json!({ "op": "delete", "target": "entry" });
    let shown = json!({ "entry": { "@path": "/last/rows/0/id" } });
    assert!(!counts(action(entry.clone(), json!([change])), shown.clone()), "approving, saving");
    assert!(!counts(action(entry.clone(), json!([remove])), shown.clone()), "the next one would go too");
    let about = json!([{ "name": "entry", "type": "Ref<Entry>" }]);
    let approve = json!({ "op": "insert", "kind": "Entry", "fields": { "date": "entry.date", "hours": "entry.hours" } });
    assert!(!counts(action(about, json!([approve])), shown), "an entry about a record shown");
    // One that finds the record itself: the second press would approve the
    // next one, which nobody has seen, and the button looks the same.
    let next = json!({ "op": "let", "name": "next", "query": { "kind": "Entry", "where": "note == null", "limit": 1 } });
    let of_next = json!({ "op": "for", "var": "e", "in": "next", "steps": [{ "op": "insert", "kind": "Entry", "fields": { "date": "e.date", "hours": "e.hours", "note": "e.id" } }] });
    assert!(!counts(action(json!([]), json!([next, of_next])), json!({})), "approving the next one");
    let named = json!({ "op": "let", "name": "one", "expr": "dec(1)" });
    let one = json!({ "op": "insert", "kind": "Entry", "fields": { "date": "date", "hours": "one" } });
    assert!(counts(action(date.clone(), json!([named, one])), today.clone()), "a value of its own");
    let whole = json!([{ "name": "entry", "type": "Entry?" }]);
    assert!(!counts(action(whole, json!([add])), json!({})), "handed a whole record");
    let by = json!({ "op": "insert", "kind": "Project", "fields": { "value": "\"x\"", "label": "\"x\"" }, "by": ["value"] });
    assert!(!counts(action(json!([]), json!([by])), json!({})), "it changes the one that is there");
    assert!(!counts(action(date.clone(), json!([{ "op": "if", "cond": "true", "then": [add], "else": [{ "op": "call", "action": "log_hours", "args": {} }] }])), today), "another action, whatever it does");
}

#[test]
fn only_so_many_presses_wait() {
    let fake = mine();
    let io = &fake;
    let mut c = Counter::open(&io);
    for _ in 0..60 {
        c.plus();
    }
    assert_eq!((c.arc.slot.unfinished(), c.sum()), (app_host::count::MAX_WAITING, 55.0));
}
