//! The person's Exponential apps on the ARC (#ARC-67, amendments 23): the
//! phone lists them (`apps.get`) and shows one on an ARC (`apps.show`); this
//! computer reads and writes the app with its own Exponential sign-in, and
//! the app's screen goes to the ARC as A2UI, like any screen a host shows.
//!
//! An app is listed when this computer has a face for it: a file in
//! `<data dir>/app-faces/*.json` that says which of the app's numbers the
//! round screen shows and which action saves it (`app_host::Face`). Faces
//! are the person's own and stay out of every repository.
//!
//! One thread does the work: listing, reading and saving block on
//! Exponential, and the hub must not wait for them. Nothing of an app's data,
//! its definition or the app's own messages is logged.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use app_host::host::{AppRef, Clock, Io, IoError, LocalClock, Running};
use app_host::{Do, Face, Phase};
use arc_proto::sealed::{AppItem, Event, MAX_APPS};
use serde_json::{json, Value};

use crate::exponential::{self, CallError, Desk, LocalDesk, Standing};

/// Where the faces are, in the data folder.
pub const FACES: &str = "app-faces";
/// A phone that doesn't ask again this long gets no more changes.
const INTEREST: Duration = Duration::from_secs(90);
/// Rows read per call, and the most read of one kind.
const PAGE: usize = 200;
const MAX_ROWS: usize = 5000;
/// What the engine is told runs the action.
const DEVICE: &str = "arc";

/// What the hub asks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Ask {
    /// `apps.get`.
    Get { phone: String },
    /// `apps.show` / `apps.hide`.
    Show {
        phone: String,
        id: String,
        arc: [u8; 32],
    },
    Hide {
        phone: String,
        id: String,
        arc: [u8; 32],
    },
    /// The phone's connection closed.
    Gone { phone: String },
    /// A tap on the app's screen fired this event.
    Tap { arc: [u8; 32], name: String },
    /// The orange key while the app shows: save.
    Key { arc: [u8; 32] },
    /// The blue key (`display.close`): back.
    Back { arc: [u8; 32] },
    /// Something else took the screen (the agent's `show`).
    Displaced,
}

/// What the thread tells the hub.
#[derive(Debug, Clone, PartialEq)]
pub enum Told {
    /// `apps.info` for these phones.
    Info { to: Vec<String>, event: Event },
    /// The app's whole screen as A2UI messages; `fresh` = show it as a new
    /// surface even when only its data changed (the ARC left it).
    Screen {
        arc: [u8; 32],
        messages: Vec<Value>,
        fresh: bool,
    },
    /// The app left the ARC: clear its screen.
    Off { arc: [u8; 32] },
}

/// Answers the phones' `apps.*` and runs the shown app. `tell` reaches the
/// hub.
pub fn watch(machine_dir: PathBuf, tell: impl Fn(Told) + Send + 'static) -> flume::Sender<Ask> {
    let (tx, rx) = flume::unbounded::<Ask>();
    let run = move || {
        let io = DeskIo::new(LocalDesk {
            machine_dir: machine_dir.clone(),
        });
        let mut host = Host::new(
            machine_dir,
            Box::new(io),
            Box::new(LocalClock),
            Box::new(tell),
        );
        while let Ok(ask) = rx.recv() {
            host.on(ask);
        }
    };
    if let Err(e) = std::thread::Builder::new()
        .name("arc-apps".into())
        .spawn(run)
    {
        log::error!("arc: the apps thread: {e}");
    }
    tx
}

/// An app the phone can show: its listing and its face.
struct Listed {
    app: AppRef,
    face: Face,
}

/// The apps thread's state.
pub struct Host {
    machine_dir: PathBuf,
    io: Box<dyn AppsIo>,
    clock: Box<dyn Clock>,
    tell: Box<dyn Fn(Told) + Send>,
    phones: Vec<(String, Instant)>,
    listed: Vec<Listed>,
    signed_in: bool,
    /// The app on each ARC (one app per ARC; the ARCs share one screen
    /// today, so one app at a time).
    showing: HashMap<[u8; 32], Running>,
}

/// [`Io`] plus who is signed in.
pub trait AppsIo: Io {
    /// The signed-in person's user id; `None` = nobody is.
    fn me(&self) -> Option<String>;
    fn signed_in(&self) -> bool;
}

impl Host {
    pub fn new(
        machine_dir: PathBuf,
        io: Box<dyn AppsIo>,
        clock: Box<dyn Clock>,
        tell: Box<dyn Fn(Told) + Send>,
    ) -> Host {
        Host {
            machine_dir,
            io,
            clock,
            tell,
            phones: Vec::new(),
            listed: Vec::new(),
            signed_in: false,
            showing: HashMap::new(),
        }
    }

    pub fn on(&mut self, ask: Ask) {
        match ask {
            Ask::Gone { phone } => self.phones.retain(|(p, _)| *p != phone),
            Ask::Get { phone } => {
                self.list();
                self.interested(&phone);
                self.info(Some(&phone));
            }
            Ask::Show { phone, id, arc } => {
                self.interested(&phone);
                if !self.listed.iter().any(|l| l.app.id == id) {
                    self.list();
                }
                self.show(&id, arc);
                self.info(None);
            }
            Ask::Hide { phone, id, arc } => {
                self.interested(&phone);
                if self.showing.get(&arc).is_some_and(|r| r.app.id == id) {
                    self.off(arc);
                }
                self.info(None);
            }
            Ask::Tap { arc, name } => {
                let Some(r) = self.showing.get_mut(&arc) else {
                    return;
                };
                let todo = r.tap(self.clock.as_ref(), &name);
                self.run(arc, todo, false);
            }
            Ask::Key { arc } => {
                let Some(r) = self.showing.get_mut(&arc) else {
                    return;
                };
                let todo = r.key_save();
                self.run(arc, todo, false);
            }
            Ask::Back { arc } => {
                let Some(r) = self.showing.get_mut(&arc) else {
                    return;
                };
                match r.back() {
                    Some(Do::Close) => {
                        self.off(arc);
                        self.info(None);
                    }
                    // "Änderungen verwerfen?" on a screen the ARC has left.
                    todo => self.run(arc, todo, true),
                }
            }
            Ask::Displaced => {
                if !self.showing.is_empty() {
                    self.showing.clear();
                    self.info(None);
                }
            }
        }
    }

    fn interested(&mut self, phone: &str) {
        self.phones
            .retain(|(p, since)| p != phone && since.elapsed() < INTEREST);
        self.phones.push((phone.to_string(), Instant::now()));
    }

    /// Lists the person's apps that have a face here.
    fn list(&mut self) {
        self.signed_in = self.io.signed_in();
        if !self.signed_in {
            self.listed.clear();
            return;
        }
        let mut faces = Face::all_in(&self.machine_dir.join(FACES));
        if faces.is_empty() {
            self.listed.clear();
            return;
        }
        match self.io.apps() {
            Ok(apps) => {
                self.listed = apps
                    .into_iter()
                    .filter_map(|app| {
                        Some(Listed {
                            face: faces.remove(&app.package)?,
                            app,
                        })
                    })
                    .take(MAX_APPS)
                    .collect();
            }
            // The last list stays.
            Err(e) => log::info!("arc: listing the apps failed: {}", what(&e)),
        }
    }

    fn info(&mut self, asker: Option<&str>) {
        self.phones.retain(|(_, since)| since.elapsed() < INTEREST);
        let to: BTreeSet<String> = self
            .phones
            .iter()
            .map(|(p, _)| p.clone())
            .chain(asker.map(str::to_string))
            .collect();
        if to.is_empty() {
            return;
        }
        let apps = self
            .listed
            .iter()
            .map(|l| {
                let arc = self
                    .showing
                    .iter()
                    .find(|(_, r)| r.app.id == l.app.id)
                    .map(|(arc, _)| *arc);
                AppItem {
                    id: l.app.id.clone(),
                    name: l.app.name.clone(),
                    about: l.face.about.clone(),
                    team: l.app.team.clone(),
                    state: if arc.is_some() {
                        "showing"
                    } else {
                        "available"
                    }
                    .into(),
                    arc,
                }
            })
            .collect();
        let event = Event::AppsInfo {
            signed_in: self.signed_in,
            apps,
        };
        (self.tell)(Told::Info {
            to: to.into_iter().collect(),
            event,
        });
    }

    fn show(&mut self, id: &str, arc: [u8; 32]) {
        let Some(listed) = self.listed.iter().find(|l| l.app.id == id) else {
            log::info!("arc: apps.show for an app that isn't listed here");
            return;
        };
        let Some(me) = self.io.me() else { return };
        let (app, face) = (listed.app.clone(), listed.face.clone());
        // The ARCs share one screen: the app replaces whatever showed.
        self.showing.clear();
        log::info!("arc: an app shows on the ARC {}", &hex(&arc)[..8]);
        let (running, todo) = Running::new(app, face, &me, "app", DEVICE);
        self.showing.insert(arc, running);
        self.run(arc, Some(todo), true);
    }

    /// Sends the screen, then does `todo` and what follows, sending the
    /// screen after each step ("Wird gespeichert…" before the save).
    fn run(&mut self, arc: [u8; 32], mut todo: Option<Do>, fresh: bool) {
        self.send(arc, fresh);
        while let Some(t) = todo {
            if t == Do::Close {
                return self.off(arc);
            }
            let Some(r) = self.showing.get_mut(&arc) else {
                return;
            };
            todo = r.perform(self.io.as_ref(), self.clock.as_ref(), t);
            self.send(arc, false);
        }
    }

    fn send(&mut self, arc: [u8; 32], fresh: bool) {
        let Some(r) = self.showing.get_mut(&arc) else {
            return;
        };
        // Always the whole screen: the hub sends only what changed.
        r.reset();
        let messages = r.messages();
        (self.tell)(Told::Screen {
            arc,
            messages,
            fresh,
        });
    }

    fn off(&mut self, arc: [u8; 32]) {
        if self.showing.remove(&arc).is_some() {
            (self.tell)(Told::Off { arc });
        }
    }

    /// The phase of the app on `arc` (tests).
    pub fn phase(&self, arc: &[u8; 32]) -> Option<Phase> {
        self.showing.get(arc).map(|r| r.screen().phase())
    }
}

fn what(e: &IoError) -> &'static str {
    match e {
        IoError::Unreachable(_) => "unreachable",
        IoError::Refused(_) => "refused",
        IoError::Unclear(_) => "unclear",
    }
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// Exponential through this computer's sign-in: reads through its key
/// holder's tools (as the Assistant does, #ARC-63), the save as one
/// `apps.records.batch` with its write id.
pub struct DeskIo {
    desk: LocalDesk,
    /// Published packages by app id and version.
    envelopes: Mutex<BTreeMap<(String, i64), Value>>,
}

impl DeskIo {
    pub fn new(desk: LocalDesk) -> DeskIo {
        DeskIo {
            desk,
            envelopes: Mutex::default(),
        }
    }

    fn call(&self, tool: &str, args: Value) -> Result<Value, IoError> {
        self.desk.call(tool, &args).map_err(|e| match e {
            CallError::NotSent { error, .. } => IoError::Unreachable(error),
            // A read that may have happened: read again later.
            CallError::Unclear(error) => IoError::Unreachable(error),
        })
    }

    fn published(
        &self,
        team_id: &str,
        slug: &str,
        id: &str,
        version: i64,
    ) -> Result<Value, IoError> {
        let key = (id.to_string(), version);
        if let Some(e) = self.envelopes.lock().unwrap().get(&key) {
            return Ok(e.clone());
        }
        let got = self.call(
            "exponential_apps",
            json!({ "op": "get", "slug": slug, "teamId": team_id, "version": version }),
        )?;
        let envelope = got["package"].clone();
        if !envelope.is_object() {
            return Err(IoError::Refused("no package".into()));
        }
        self.envelopes.lock().unwrap().insert(key, envelope.clone());
        Ok(envelope)
    }
}

fn list_of(v: &Value, key: &str) -> Vec<Value> {
    v.as_array()
        .or_else(|| v[key].as_array())
        .cloned()
        .unwrap_or_default()
}

impl Io for DeskIo {
    fn apps(&self) -> Result<Vec<AppRef>, IoError> {
        let teams = list_of(
            &self.call("exponential_teams", json!({ "op": "list" }))?,
            "teams",
        );
        let mut out = Vec::new();
        for team in &teams {
            let (Some(team_id), Some(team_name)) = (team["id"].as_str(), team["name"].as_str())
            else {
                continue;
            };
            let apps = list_of(
                &self.call(
                    "exponential_apps",
                    json!({ "op": "list", "teamId": team_id, "limit": PAGE }),
                )?,
                "apps",
            );
            for app in &apps {
                let (Some(id), Some(slug), Some(version)) = (
                    app["id"].as_str(),
                    app["slug"].as_str(),
                    app["publishedVersion"].as_i64(),
                ) else {
                    continue;
                };
                if version < 1 {
                    continue;
                }
                // The package id is what a face names.
                let package = match self.published(team_id, slug, id, version) {
                    Ok(envelope) => envelope["id"].as_str().unwrap_or_default().to_string(),
                    Err(IoError::Refused(_)) => continue,
                    Err(e) => return Err(e),
                };
                out.push(AppRef {
                    id: id.into(),
                    package,
                    slug: slug.into(),
                    team_id: team_id.into(),
                    team: team_name.into(),
                    name: app["name"].as_str().unwrap_or(slug).into(),
                    version: Some(version.to_string()),
                });
            }
        }
        Ok(out)
    }

    fn envelope(&self, app: &AppRef) -> Result<Value, IoError> {
        let version = app
            .version
            .as_deref()
            .and_then(|v| v.parse().ok())
            .ok_or_else(|| IoError::Refused("not published".into()))?;
        self.published(&app.team_id, &app.slug, &app.id, version)
    }

    fn rows(&self, app: &AppRef, kinds: &[String]) -> Result<Vec<Value>, IoError> {
        let mut rows = Vec::new();
        for kind in kinds {
            let mut offset = 0;
            loop {
                let args = json!({ "op": "records_list", "slug": app.slug, "teamId": app.team_id, "kind": kind, "limit": PAGE, "offset": offset });
                let page = list_of(&self.call("exponential_apps", args)?, "records");
                let n = page.len();
                rows.extend(page);
                offset += n;
                if n < PAGE || offset >= MAX_ROWS {
                    break;
                }
            }
        }
        Ok(rows)
    }

    fn commit(&self, app: &AppRef, writes: &[Value], write_id: &str) -> Result<(), IoError> {
        let (_, trpc) = self.desk.trpc().map_err(|e| match e {
            CallError::NotSent { error, .. } | CallError::Unclear(error) => {
                IoError::Unreachable(error)
            }
        })?;
        match api::apps::records_batch(&trpc, &app.id, writes, Some(write_id), None) {
            Ok(_) => Ok(()),
            Err(api::ApiError::Transport {
                message,
                offline: true,
            }) => Err(IoError::Unreachable(message)),
            Err(api::ApiError::Http { status, message }) if status < 500 => {
                Err(IoError::Refused(message))
            }
            Err(api::ApiError::Unauthorized) | Err(api::ApiError::UpgradeRequired) => {
                Err(IoError::Refused("sign-in".into()))
            }
            Err(e) => Err(IoError::Unclear(e.to_string())),
        }
    }
}

impl AppsIo for DeskIo {
    fn me(&self) -> Option<String> {
        self.desk.trpc().ok().map(|(me, _)| me)
    }

    fn signed_in(&self) -> bool {
        exponential::standing(&self.desk.machine_dir) != Standing::SignedOut
    }
}

/// The faces' folder of a data folder.
pub fn faces_dir(machine_dir: &Path) -> PathBuf {
    machine_dir.join(FACES)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    /// The time-tracker sample with its seed, as Exponential.
    struct Fake {
        commits: Arc<Mutex<Vec<String>>>,
    }

    fn repo() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../..")
    }

    fn sample(file: &str) -> Value {
        let text = std::fs::read_to_string(repo().join("samples/apps/v7/time-tracker").join(file))
            .unwrap();
        serde_json::from_str(&text).unwrap()
    }

    fn app() -> AppRef {
        AppRef {
            id: "00000000-0000-4000-8000-000000000001".into(),
            package: "exponential-time-tracker".into(),
            slug: "time-tracker".into(),
            team_id: "team".into(),
            team: "Exponential".into(),
            name: "Time tracker".into(),
            version: Some("1".into()),
        }
    }

    impl Io for Fake {
        fn apps(&self) -> Result<Vec<AppRef>, IoError> {
            let other = AppRef {
                id: "other".into(),
                package: "no-face".into(),
                ..app()
            };
            Ok(vec![app(), other])
        }
        fn envelope(&self, _: &AppRef) -> Result<Value, IoError> {
            Ok(sample("package.json"))
        }
        fn rows(&self, _: &AppRef, _: &[String]) -> Result<Vec<Value>, IoError> {
            let seed = sample("seed.json");
            Ok(seed
                .as_array()
                .unwrap()
                .iter()
                .enumerate()
                .map(
                    |(i, r)| json!({ "id": format!("r{i}"), "kind": r["kind"], "data": r["data"] }),
                )
                .collect())
        }
        fn commit(&self, _: &AppRef, _: &[Value], write_id: &str) -> Result<(), IoError> {
            self.commits.lock().unwrap().push(write_id.into());
            Ok(())
        }
    }

    impl AppsIo for Fake {
        fn me(&self) -> Option<String> {
            Some("me".into())
        }
        fn signed_in(&self) -> bool {
            true
        }
    }

    struct Fixed;

    impl Clock for Fixed {
        fn now_ms(&self) -> i64 {
            1_793_800_000_000
        }
        fn today(&self) -> String {
            "2026-11-04".into()
        }
    }

    #[test]
    fn a_phone_lists_shows_and_saves_an_app_with_a_face() {
        let dir = std::env::temp_dir().join(format!("arc-apps-{}", std::process::id()));
        std::fs::create_dir_all(dir.join(FACES)).unwrap();
        std::fs::copy(
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../app-host/faces/time-tracker.json"),
            dir.join(FACES).join("time-tracker.json"),
        )
        .unwrap();
        let told = Arc::new(Mutex::new(Vec::<Told>::new()));
        let commits = Arc::new(Mutex::new(Vec::new()));
        let sink = told.clone();
        let mut host = Host::new(
            dir.clone(),
            Box::new(Fake {
                commits: commits.clone(),
            }),
            Box::new(Fixed),
            Box::new(move |t| sink.lock().unwrap().push(t)),
        );
        let take = || std::mem::take(&mut *told.lock().unwrap());
        let arc = [7u8; 32];

        host.on(Ask::Get { phone: "p".into() });
        let [Told::Info {
            to,
            event:
                Event::AppsInfo {
                    signed_in: true,
                    apps,
                },
        }] = &take()[..]
        else {
            panic!()
        };
        assert_eq!(to, &["p".to_string()]);
        assert_eq!(apps.len(), 1, "only the app with a face");
        assert_eq!((apps[0].state.as_str(), apps[0].arc), ("available", None));

        host.on(Ask::Show {
            phone: "p".into(),
            id: app().id,
            arc,
        });
        let told_now = take();
        let screens: Vec<_> = told_now
            .iter()
            .filter_map(|t| match t {
                Told::Screen {
                    messages, fresh, ..
                } => Some((messages, *fresh)),
                _ => None,
            })
            .collect();
        assert!(screens[0].1, "a new app is a new surface");
        for (messages, _) in &screens {
            arc_core::a2ui::surface_from_messages(messages)
                .unwrap()
                .unwrap();
        }
        assert_eq!(host.phase(&arc), Some(Phase::Ready));
        let Some(Told::Info {
            event: Event::AppsInfo { apps, .. },
            ..
        }) = told_now.last()
        else {
            panic!()
        };
        assert_eq!(
            (apps[0].state.as_str(), apps[0].arc),
            ("showing", Some(arc))
        );

        host.on(Ask::Tap {
            arc,
            name: "plus".into(),
        });
        host.on(Ask::Key { arc });
        assert_eq!(commits.lock().unwrap().len(), 1, "the orange key saved");
        assert_eq!(host.phase(&arc), Some(Phase::Saved));
        take();

        host.on(Ask::Back { arc });
        assert!(
            matches!(&take()[..], [Told::Off { .. }, Told::Info { .. }]),
            "back with nothing unsaved leaves"
        );
        assert_eq!(host.phase(&arc), None);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
