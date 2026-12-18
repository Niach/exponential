//! The hours face on the time-tracker sample (samples/apps/v7/time-tracker):
//! read, step, save through the format 7 engine, a lost answer, a refusal,
//! and the round screen in each state. `APP_HOST_PICTURES=<dir>` writes the
//! screens as PNG.

use std::path::PathBuf;
use std::sync::Mutex;

use app_host::host::{AppRef, Clock, Io, IoError, Running};
use app_host::{Do, Face, Phase};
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
                        None => rows.push(json!({ "id": id, "kind": w["kind"], "data": w["data"] })),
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
    fn rows(&self, _: &AppRef, kinds: &[String]) -> Result<Vec<Value>, IoError> {
        if *self.offline.lock().unwrap() {
            return Err(IoError::Unreachable("down".into()));
        }
        let rows = self.rows.lock().unwrap();
        Ok(rows.iter().filter(|r| kinds.iter().any(|k| r["kind"] == k.as_str())).cloned().collect())
    }
    fn commit(&self, _: &AppRef, writes: &[Value], write_id: &str) -> Result<(), IoError> {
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
