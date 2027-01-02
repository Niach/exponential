//! The ARC's screen from the endpoint that answers it (#ARC-6 "show", #ARC-3
//! amendments 3, 4 and 7): arcd, or the phone when an assistant behind the
//! bridge answers.
//!
//! The show tool's surface is the bridge's shape (`arc_core::bridge::Surface`,
//! genUI `{version: "1.0", root, data?}` on the core-micro catalog). The
//! LATEST one is kept (and persisted) per backend, laid out by eui-micro at
//! the size and shape the ARC reports (amendments 17; 466 × 466 round when it
//! reports none) and sent as DISPLAY messages through the phone, inside the
//! sealed session to an ARC that takes them so (amendments 31):
//!
//! - a keyframe when an ARC's session is established (a reconnect) and when
//!   it asks with LOCAL `display.refresh`; with no surface the ask is
//!   answered with LOCAL `display.clear` (amendments 15);
//! - a new show = a keyframe to every connected ARC; an animating surface
//!   gets its diffs on the hub's tick;
//! - a clear drops it and sends LOCAL `display.clear`.
//!
//! An ARC that said so in the handshake paints pictures (amendments 34,
//! #ARC-134): [`Display::set_loader`], [`Display::established_with`], and
//! [`Display::picture`] / [`Display::picture_bad`] for its `pic.*`. A screen
//! never waits for one: [`Display::tick`] brings it as a diff, or its
//! description after 10 s ([`pictures`], [`prepare`]).
//!
//! Every ARC has its own [`MicroSurface`] of the latest surface, kept until
//! the next show, also while the ARC is away: its frame numbers keep
//! counting (a tap names the frame it was made on) and what a tap changed
//! stays. A `display.refresh` with another screen lays the same surface out
//! again: same id, the next frame number, a new input table, and a tap made on
//! the old layout is stale. Every show gets a new surface id. A surface the person left
//! (`display.close`) is over for that ARC, as if there were none, until the
//! next show; `surface-arcs.json` keeps that across restarts.
//!
//! No surface = nothing is painted: a keyframe would put the ARC on its A2UI
//! app screen (amendments 4).

mod memory;
pub mod parts;
pub mod pictures;
pub mod prepare;
pub mod review;

use std::collections::{BTreeMap, HashMap, HashSet};
use std::num::NonZeroU32;
use std::path::{Path, PathBuf};

use arc_core::bridge::Surface;
use arc_proto::local;
use eui_core::surface::OutEvent;
use eui_micro::assets::{Assets, FIRST_ICONS};
use eui_micro::{MicroSurface, ScreenSpec, Tap};

use crate::pictures::Pictures;
pub use crate::pictures::{Load, Loader, Origin};
pub use crate::prepare::{Limits, NoPicture};

/// One ARC's screen state.
struct Screen {
    micro: MicroSurface,
    /// The number of the last frame sent.
    frame: u16,
    /// The ARC has a session and shows this surface.
    shown: bool,
}

impl Screen {
    /// The DISPLAY messages of the frame at `t`; empty when nothing changed.
    fn paint(&mut self, t: f64) -> Vec<Vec<u8>> {
        let messages = self.micro.frame(t);
        if let Some(m) = messages.first().and_then(|m| eui_micro::wire::decode(m).ok()) {
            self.frame = m.frame;
        }
        messages
    }
}

/// What is kept of one ARC across restarts (`surface-arcs.json`).
#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
struct Kept {
    /// The latest show's surface ids on this ARC, never 0, the current one
    /// last. After a restart the show gets a new id, and the ARC may still
    /// close the one from before.
    ids: Vec<u32>,
    /// The person left the latest show's surface.
    closed: bool,
    /// The ARC takes input (amendments 15), so it asks for its keyframe in
    /// every session and needs none unasked.
    asks: bool,
    /// The screen of its last `display.refresh` (amendments 17): a show can
    /// come before the first one of a session. `None` = it reported none.
    #[serde(skip_serializing_if = "Option::is_none")]
    screen: Option<KeptScreen>,
    /// How many icons it said it has then (amendments 22). `None` = the
    /// first pack's: a newer icon goes out as its stand-in.
    #[serde(skip_serializing_if = "Option::is_none")]
    icons: Option<u16>,
}

#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
struct KeptScreen {
    w: u32,
    h: u32,
    round: bool,
}

impl Kept {
    fn spec(&self) -> ScreenSpec {
        self.screen
            .and_then(|s| ScreenSpec::new(s.w, s.h, s.round).ok())
            .unwrap_or(ScreenSpec::DEFAULT)
    }
}

/// The latest surface as `surface.json` keeps it.
#[derive(serde::Serialize, serde::Deserialize)]
struct Stored<S> {
    #[serde(flatten)]
    surface: S,
    /// Its pictures may be loaded, from the web only. Missing = they aren't.
    #[serde(default)]
    pictures: bool,
}

/// The most ids kept per ARC.
const MAX_IDS: usize = 8;

/// The latest surface and every connected ARC's screen.
pub struct Display {
    latest: Option<Surface>,
    /// It is for this ARC alone: no other gets it, and it is never kept in a
    /// file ([`Self::show_private`]).
    only: Option<[u8; 32]>,
    /// Who drew it ([`Stored`] says what is kept of it).
    origin: Origin,
    pictures: Pictures,
    /// The pictures were dropped under screens that show them.
    repaint: bool,
    file: Option<PathBuf>,
    screens: HashMap<[u8; 32], Screen>,
    /// By the ARC's key in hex.
    kept: BTreeMap<String, Kept>,
    /// The ARCs that said in their current session that they take input.
    input: HashSet<[u8; 32]>,
    /// The ARCs whose phone is away ([`Self::pause`]): the show it was then
    /// ([`Self::shows`]), and whether they showed it.
    paused: HashMap<[u8; 32], (u64, bool)>,
    /// Counts shows and clears.
    shows: u64,
    /// The last surface id given out.
    last_id: u32,
    /// What the latest surface's app says counts every press.
    repeat: Vec<String>,
    started: std::time::Instant,
}

impl Display {
    /// `file` keeps the latest surface across restarts (`None` = memory only).
    pub fn new(file: Option<PathBuf>) -> Self {
        let latest = file
            .as_ref()
            .and_then(|f| std::fs::read(f).ok())
            .and_then(|b| serde_json::from_slice::<Stored<Surface>>(&b).ok())
            .filter(|s| s.surface.check().is_ok());
        let origin = match &latest {
            Some(Stored { pictures: true, .. }) => Origin::Elsewhere,
            _ => Origin::App,
        };
        let kept = file
            .as_ref()
            .and_then(|f| std::fs::read(kept_file(f)).ok())
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        Display {
            latest: latest.map(|s| s.surface),
            only: None,
            origin,
            pictures: Pictures::new(),
            repaint: false,
            file,
            screens: HashMap::new(),
            kept,
            input: HashSet::new(),
            paused: HashMap::new(),
            shows: 0,
            // Random: never an id an ARC still remembers from before a restart.
            last_id: random_u32(),
            repeat: Vec::new(),
            started: std::time::Instant::now(),
        }
    }

    /// Who gets the pictures. Without one every picture is its description.
    pub fn set_loader(&mut self, loader: Box<dyn Loader>) {
        self.pictures.set_loader(loader);
    }

    pub fn latest(&self) -> Option<&Surface> {
        self.latest.as_ref()
    }

    fn t_ms(&self) -> f64 {
        self.started.elapsed().as_secs_f64() * 1000.0
    }

    /// The ARCs' state first: a crash in between must not leave a new
    /// surface marked as closed.
    fn persist(&self) {
        self.persist_kept();
        let Some(file) = &self.file else { return };
        let pictures = self.origin != Origin::App;
        write_or_remove(file, self.latest.as_ref().filter(|_| self.only.is_none()).map(|surface| Stored { surface, pictures }).as_ref());
    }

    fn persist_kept(&self) {
        let Some(file) = &self.file else { return };
        write_or_remove(&kept_file(file), (!self.kept.is_empty()).then_some(&self.kept));
    }

    fn screen_for(surface: &Surface) -> Result<MicroSurface, String> {
        let mut micro = MicroSurface::new(Assets::embedded());
        // Room for the seal (amendments 31).
        micro.set_max_message(arc_proto::sealed::MAX_SCREEN);
        // A bare Text or Heading as the root is laid out at its own width
        // and lands at the screen's left edge, cut off by the round glass:
        // it goes into a Stack, so it wraps inside the safe area, centred.
        let root = match surface.root.get("component").and_then(serde_json::Value::as_str) {
            Some("Text" | "Heading") => serde_json::json!({
                "id": "arc-root",
                "component": "Stack",
                "props": { "align": "center", "justify": "center" },
                "children": [surface.root.clone()],
            }),
            _ => surface.root.clone(),
        };
        let tree = serde_json::from_value(root).map_err(|e| format!("surface.root: {e}"))?;
        let outcome = micro.surface_mut().set_nested(tree);
        if !outcome.issues.is_empty() {
            log::debug!("arc: surface issues: {:?}", outcome.issues);
        }
        if let Some(data) = &surface.data {
            let writes = data
                .iter()
                .map(|(k, v)| (format!("/{}", escape(k)), v.clone()))
                .collect();
            micro.surface_mut().set_data_all(writes)?;
        }
        Ok(micro)
    }

    /// Validates `surface` (shape and layout) before it is kept.
    pub fn check(surface: &Surface) -> Result<(), String> {
        surface.check()?;
        Self::screen_for(surface).map(|_| ())
    }

    /// [`Self::check`] for an app's screen: also whether it looks as meant on
    /// the round ARC ([`review::problems`]).
    pub fn check_drawing(surface: &Surface) -> Result<(), String> {
        Self::check_drawing_from(surface, Origin::default())
    }

    /// [`Self::check_drawing`] of what an agent draws. `origin` decides what
    /// its pictures may name.
    pub fn check_drawing_from(surface: &Surface, origin: Origin) -> Result<(), String> {
        surface.check()?;
        let problems = review::problems_from(surface, origin)?;
        if problems.is_empty() {
            return Ok(());
        }
        Err(format!("Nothing was shown. {}", problems.join(" ")))
    }

    fn next_id(&mut self) -> u32 {
        self.last_id = self.last_id.wrapping_add(1).max(1);
        self.last_id
    }

    /// The latest show is over on every ARC.
    fn over(&mut self) {
        self.shows += 1;
        self.screens.clear();
        self.pictures.forget();
        self.kept
            .retain(|_, k| k.asks || k.screen.is_some() || k.icons.is_some());
        for k in self.kept.values_mut() {
            k.ids.clear();
            k.closed = false;
        }
    }

    /// Keep `surface`; returns each connected ARC's keyframe. Its pictures
    /// are their descriptions ([`Origin::App`]).
    #[allow(clippy::type_complexity)]
    pub fn show(&mut self, surface: Surface, arcs: &[[u8; 32]]) -> Result<Vec<([u8; 32], Vec<Vec<u8>>)>, String> {
        self.show_app(surface, Vec::new(), arcs)
    }

    /// [`Self::show`] for an app of the person's: every press on an element
    /// that calls one of the functions `repeat` counts by itself
    /// (`MicroSurface::set_repeat`). What an agent draws never says so.
    #[allow(clippy::type_complexity)]
    pub fn show_app(&mut self, surface: Surface, repeat: Vec<String>, arcs: &[[u8; 32]]) -> Result<Vec<([u8; 32], Vec<Vec<u8>>)>, String> {
        self.keep(surface, repeat, Origin::App, arcs)
    }

    /// [`Self::show_app`] of something private: for `arc` alone.
    pub fn show_private(&mut self, surface: Surface, arc: [u8; 32]) -> Result<Vec<Vec<u8>>, String> {
        Self::check(&surface)?;
        self.keep_for(surface, Vec::new(), Origin::App, Some(arc));
        Ok(self.keyframe(arc))
    }

    /// The only ARC the latest surface is for; `None` = it is for all.
    pub fn only(&self) -> Option<[u8; 32]> {
        self.only
    }

    /// [`Self::show`] of a surface from `origin`.
    #[allow(clippy::type_complexity)]
    pub fn show_from(&mut self, surface: Surface, origin: Origin, arcs: &[[u8; 32]]) -> Result<Vec<([u8; 32], Vec<Vec<u8>>)>, String> {
        self.keep(surface, Vec::new(), origin, arcs)
    }

    #[allow(clippy::type_complexity)]
    fn keep(&mut self, surface: Surface, repeat: Vec<String>, origin: Origin, arcs: &[[u8; 32]]) -> Result<Vec<([u8; 32], Vec<Vec<u8>>)>, String> {
        Self::check(&surface)?;
        self.keep_for(surface, repeat, origin, None);
        Ok(arcs.iter().map(|arc| (*arc, self.keyframe(*arc))).collect())
    }

    fn keep_for(&mut self, surface: Surface, repeat: Vec<String>, origin: Origin, only: Option<[u8; 32]>) {
        self.repeat = repeat;
        self.latest = Some(surface);
        self.only = only;
        self.origin = origin;
        self.over();
        self.persist();
    }

    /// The show tool's clear: forget the surface (the caller sends LOCAL
    /// `display.clear` to every connected ARC).
    pub fn clear(&mut self) {
        self.latest = None;
        self.only = None;
        self.origin = Origin::default();
        self.over();
        self.persist();
    }

    /// A new session: the keyframe the ARC gets unasked. Empty when it will
    /// ask by itself (amendments 15): it may have left the surface while it
    /// was away, and says so first.
    pub fn established(&mut self, arc: [u8; 32]) -> Vec<Vec<u8>> {
        self.established_with(arc, false)
    }

    /// [`Self::established`]; `pictures` = the ARC said in the handshake that
    /// it paints them. Without it, and without a loader, it gets descriptions.
    pub fn established_with(&mut self, arc: [u8; 32], pictures: bool) -> Vec<Vec<u8>> {
        self.away(&arc);
        if self.pictures.session(arc, pictures, std::time::Instant::now()) {
            self.paint_pictures_anew();
        }
        if self.kept.get(&hex(&arc)).is_some_and(|k| k.asks) {
            return Vec::new();
        }
        self.keyframe(arc)
    }

    /// LOCAL `display.refresh {input?, w?, h?, round?, icons?}`: the keyframe,
    /// laid out for `screen` (`None` = 466 × 466 round) and drawn with the
    /// first `icons` icons (`None` = the first pack's); empty = answer with
    /// `display.clear`.
    pub fn refresh(
        &mut self,
        arc: [u8; 32],
        input: Option<u32>,
        screen: Option<local::Screen>,
        icons: Option<u16>,
    ) -> Vec<Vec<u8>> {
        let takes = input.is_some_and(|n| n >= 1);
        if takes {
            self.input.insert(arc);
        } else {
            self.input.remove(&arc);
        }
        let key = hex(&arc);
        let screen = screen.map(|s| KeptScreen {
            w: s.w.into(),
            h: s.h.into(),
            round: s.round,
        });
        let known = self.kept.get(&key);
        if known.is_some_and(|k| k.asks) != takes
            || known.and_then(|k| k.screen) != screen
            || known.and_then(|k| k.icons) != icons
        {
            let kept = self.kept.entry(key).or_default();
            kept.asks = takes;
            kept.screen = screen;
            kept.icons = icons;
            self.persist_kept();
        }
        self.keyframe(arc)
    }

    /// A keyframe for `arc`; empty with
    /// no surface, or one the person left.
    pub fn keyframe(&mut self, arc: [u8; 32]) -> Vec<Vec<u8>> {
        let key = hex(&arc);
        if self.kept.get(&key).is_some_and(|k| k.closed) || self.only.is_some_and(|only| only != arc) {
            return Vec::new();
        }
        let Some(surface) = &self.latest else {
            return Vec::new();
        };
        if !self.screens.contains_key(&arc) {
            let micro = match Self::screen_for(surface) {
                Ok(micro) => micro,
                Err(e) => {
                    log::warn!("arc: the kept surface does not lay out: {e}");
                    return Vec::new();
                }
            };
            self.screens.insert(
                arc,
                Screen {
                    micro,
                    frame: 0,
                    shown: false,
                },
            );
            let id = self.next_id();
            let ids = &mut self.kept.entry(key.clone()).or_default().ids;
            ids.push(id);
            if ids.len() > MAX_IDS {
                ids.remove(0);
            }
            self.persist_kept();
        }
        // The input table goes only to an ARC that asked for it in this session.
        let id = self.kept.get(&key).and_then(|k| k.ids.last().copied());
        let input = id.filter(|_| self.input.contains(&arc)).and_then(NonZeroU32::new);
        let spec = self.kept.get(&key).map_or(ScreenSpec::DEFAULT, Kept::spec);
        let icons = self.kept.get(&key).and_then(|k| k.icons).unwrap_or(FIRST_ICONS);
        let screen = self.screens.get_mut(&arc).expect("just set");
        screen.micro.set_screen(spec);
        screen.micro.set_icons(icons);
        screen.micro.set_input(input);
        screen.micro.set_repeat(self.repeat.clone());
        screen.shown = true;
        screen.micro.reset();
        self.paint(&arc)
    }

    /// The DISPLAY messages of `arc`'s screen as it is now, with the pictures
    /// that are ready; asks for the ones it newly shows.
    fn paint(&mut self, arc: &[u8; 32]) -> Vec<Vec<u8>> {
        let t = self.t_ms();
        let Some(screen) = self.screens.get_mut(arc) else {
            return Vec::new();
        };
        screen.micro.set_pictures(self.origin != Origin::App && self.pictures.paints(arc));
        if screen.micro.pictures() {
            self.pictures.tell(arc, &mut screen.micro);
        }
        let messages = screen.paint(t);
        if screen.micro.wanted().is_empty() {
            return messages;
        }
        let wanted = screen.micro.wanted().to_vec();
        let [r, g, b, _] = eui_micro::display::rgba(eui_micro::render::background(screen.micro.surface()));
        let on_screens = self.screens.values().flat_map(|s| s.micro.wanted()).map(pictures::key).collect();
        self.pictures
            .want(&wanted, self.origin, [r, g, b], &on_screens, std::time::Instant::now());
        messages
    }

    /// `pic.get`: the file of picture `id`, only while `arc`'s screen shows
    /// it. `None` = answer `pic.none`, and [`Self::picture_none`].
    pub fn picture(&self, arc: &[u8; 32], id: u32) -> Option<&[u8]> {
        let screen = self.screens.get(arc).filter(|s| s.shown)?;
        self.pictures.file(arc, screen.micro.wanted(), id)
    }

    /// After a `pic.none`: what changes on `arc`'s screen. It paints the
    /// description by itself if that picture is on it, so it doesn't get it
    /// again ([`Self::picture_bad`]). A request that crossed another screen
    /// says nothing about the picture.
    pub fn picture_none(&mut self, arc: [u8; 32], id: u32) -> Vec<Vec<u8>> {
        if self.screens.get(&arc).is_some_and(|s| s.shown && s.micro.sent_picture(id)) {
            self.picture_bad(arc, id)
        } else {
            Vec::new()
        }
    }

    /// `pic.bad`: picture `id` doesn't work on `arc`, and it doesn't get it
    /// again in this session. What changes on its screen: the description in
    /// the picture's place.
    pub fn picture_bad(&mut self, arc: [u8; 32], id: u32) -> Vec<Vec<u8>> {
        self.pictures.bad(arc, id);
        if self.screens.get(&arc).is_some_and(|s| s.shown) {
            self.paint(&arc)
        } else {
            Vec::new()
        }
    }

    /// Drops every picture, as when another agent is picked. A screen that
    /// still shows one gets it anew.
    pub fn forget_pictures(&mut self) {
        self.pictures.forget();
        self.paint_pictures_anew();
    }

    /// The ARC whose finished pictures are kept for a short while after its
    /// session ([`pictures::KEPT_FOR`]); `None` while anybody has one.
    pub fn kept_pictures_for(&self) -> Option<[u8; 32]> {
        self.pictures.kept_for()
    }

    /// Drops them: that ARC was removed, or somebody else signed in here.
    pub fn forget_kept_pictures(&mut self) {
        if self.pictures.kept_for().is_some() {
            self.forget_pictures();
        }
    }

    /// No screen relies on a picture it had.
    fn paint_pictures_anew(&mut self) {
        for screen in self.screens.values_mut().filter(|s| s.micro.pictures()) {
            screen.micro.set_pictures(false);
            screen.micro.set_pictures(true);
            self.repaint = true;
        }
    }

    /// A picture is on its way: a host that calls [`Self::tick`] only while
    /// something animates goes on calling it.
    pub fn loading(&self) -> bool {
        self.pictures.loading()
    }

    /// The number of the last frame sent to `arc` (0 = none): what a tap
    /// without a `frame` is checked against (amendments 17).
    pub fn last_frame(&self, arc: &[u8; 32]) -> u16 {
        self.screens.get(arc).map_or(0, |s| s.frame)
    }

    /// Whether `surface` is what `arc` shows.
    pub fn is_current(&self, arc: &[u8; 32], surface: u32) -> bool {
        self.screens.get(arc).is_some_and(|s| s.shown) && self.kept.get(&hex(arc)).and_then(|k| k.ids.last()) == Some(&surface)
    }

    /// `display.tap`: fires the element's press. `None` = not accepted (a
    /// stale tap, or an action that could not start): nothing happened.
    /// Send [`Self::after_tap`] next.
    pub fn tap(&mut self, arc: &[u8; 32], surface: u32, frame: u16, el: u16) -> Option<Vec<OutEvent>> {
        let screen = self.screens.get_mut(arc).filter(|s| s.shown)?;
        match screen.micro.tap(surface, frame, el) {
            Tap::Stale => None,
            Tap::Fired(events) => started(events),
        }
    }

    /// The orange key on an app's screen (#AOS-5): presses its first button
    /// that calls a function starting with `prefix`. `None` = it has none.
    pub fn press_call(&mut self, arc: &[u8; 32], prefix: &str) -> Option<Vec<OutEvent>> {
        let surface = self.screens.get_mut(arc).filter(|s| s.shown)?.micro.surface_mut();
        let calls = |action: serde_json::Value| {
            action["action"]["functionCall"]["@call"]
                .as_str()
                .is_some_and(|f| f.starts_with(prefix))
        };
        let node = surface
            .nodes()
            .into_iter()
            .find(|n| surface.press_action(n.index).is_some_and(calls))?;
        started(surface.event(node.index, "press", None))
    }

    /// What a tap changed on the screen.
    pub fn after_tap(&mut self, arc: &[u8; 32]) -> Vec<Vec<u8>> {
        if self.screens.get(arc).is_some_and(|s| s.shown) {
            self.paint(arc)
        } else {
            Vec::new()
        }
    }

    /// `display.close`: the person left `surface`; it is over for this ARC
    /// until the next show. A close of another show's surface changes nothing.
    pub fn close(&mut self, arc: &[u8; 32], surface: u32) {
        let Some(kept) = self.kept.get_mut(&hex(arc)) else {
            return;
        };
        if !kept.closed && kept.ids.contains(&surface) {
            kept.closed = true;
            self.screens.remove(arc);
            if self.screens.is_empty() {
                self.pictures.forget();
            }
            self.persist_kept();
        }
    }

    /// `arc`'s session is gone: nothing goes out until the next one. The
    /// surface's state stays.
    pub fn away(&mut self, arc: &[u8; 32]) {
        self.paused.remove(arc);
        self.input.remove(arc);
        if let Some(s) = self.screens.get_mut(arc) {
            s.shown = false;
        }
        if self.pictures.over(arc, std::time::Instant::now()) {
            self.paint_pictures_anew();
        }
    }

    /// `arc`'s phone is away but its session is kept (amendments 27):
    /// nothing goes out until [`Self::resume`].
    pub fn pause(&mut self, arc: &[u8; 32]) {
        if self.paused.contains_key(arc) {
            return;
        }
        let shown = self
            .screens
            .get_mut(arc)
            .is_some_and(|s| std::mem::replace(&mut s.shown, false));
        self.paused.insert(*arc, (self.shows, shown));
    }

    /// The phone is back: what changed on `arc`'s screen meanwhile. `missed`
    /// = something sent before did not arrive. `None` = `display.clear`.
    pub fn resume(&mut self, arc: [u8; 32], missed: bool) -> Option<Vec<Vec<u8>>> {
        let (shows, shown) = self.paused.remove(&arc).unwrap_or((self.shows, true));
        if shows != self.shows || missed {
            return Some(self.keyframe(arc)).filter(|k| !k.is_empty());
        }
        Some(match self.screens.get_mut(&arc).filter(|_| shown) {
            Some(s) => {
                s.shown = true;
                self.paint(&arc)
            }
            None => Vec::new(),
        })
    }

    /// `surface` again where only its data may differ from the latest show
    /// (an app's screen after a tap or a save, #ARC-67): the same surface
    /// stays and only the changed values go out, as diffs to each ARC that
    /// shows it. `Ok(None)` = its components differ: [`Self::show`] it.
    #[allow(clippy::type_complexity)]
    pub fn update(&mut self, surface: &Surface) -> Result<Option<Vec<([u8; 32], Vec<Vec<u8>>)>>, String> {
        let Some(latest) = self.latest.as_mut() else {
            return Ok(None);
        };
        if latest.root != surface.root || latest.version != surface.version {
            return Ok(None);
        }
        let (old, new) = (latest.data.clone().unwrap_or_default(), surface.data.clone().unwrap_or_default());
        let mut writes: Vec<(String, serde_json::Value)> = new
            .iter()
            .filter(|(k, v)| old.get(*k) != Some(*v))
            .map(|(k, v)| (format!("/{}", escape(k)), v.clone()))
            .collect();
        writes.extend(old.keys().filter(|k| !new.contains_key(*k)).map(|k| (format!("/{}", escape(k)), serde_json::Value::Null)));
        if writes.is_empty() && self.origin == Origin::App {
            return Ok(Some(Vec::new()));
        }
        latest.data = surface.data.clone();
        // It is the app's now, whoever drew the screen.
        self.origin = Origin::App;
        self.pictures.forget();
        self.persist();
        for screen in self.screens.values_mut() {
            screen.micro.surface_mut().set_data_all(writes.clone())?;
        }
        let shown: Vec<[u8; 32]> = self.screens.iter().filter(|(_, s)| s.shown).map(|(arc, _)| *arc).collect();
        let mut out = Vec::new();
        for arc in shown {
            let messages = self.paint(&arc);
            if !messages.is_empty() {
                out.push((arc, messages));
            }
        }
        Ok(Some(out))
    }

    /// The diffs of animating screens, and of those whose pictures came or
    /// didn't (call ≈ 15 times a second). Also drops kept pictures in time, so
    /// call it now and then while no ARC is there.
    pub fn tick(&mut self) -> Vec<([u8; 32], Vec<Vec<u8>>)> {
        let now = std::time::Instant::now();
        if self.pictures.kept_too_long(now) {
            self.forget_pictures();
        }
        let pictures = self.pictures.poll(now) | std::mem::take(&mut self.repaint);
        let moves = |s: &Screen| s.shown && (s.micro.animates() || (pictures && s.micro.pictures()));
        let arcs: Vec<[u8; 32]> = self.screens.iter().filter(|(_, s)| moves(s)).map(|(arc, _)| *arc).collect();
        arcs.into_iter()
            .map(|arc| (arc, self.paint(&arc)))
            .filter(|(_, m)| !m.is_empty())
            .collect()
    }
}

/// What a press did; `None` = its action could not start.
fn started(events: Vec<OutEvent>) -> Option<Vec<OutEvent>> {
    let failed = events.iter().find_map(|e| match e {
        OutEvent::ActionFailed { message, .. } => Some(message),
        _ => None,
    });
    if let Some(why) = failed {
        log::warn!("arc: a tap's action did not start: {why}");
        return None;
    }
    Some(events)
}

/// Where the ARCs' state is kept, beside the surface's file.
fn kept_file(surface: &Path) -> PathBuf {
    surface.with_file_name("surface-arcs.json")
}

fn write_or_remove<T: serde::Serialize>(file: &Path, value: Option<&T>) {
    let result = match value {
        Some(v) => serde_json::to_vec(v).map_err(std::io::Error::other).and_then(|b| {
            let tmp = file.with_extension("tmp");
            std::fs::write(&tmp, b)?;
            std::fs::rename(&tmp, file)
        }),
        None => match std::fs::remove_file(file) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        },
    };
    if let Err(e) = result {
        log::warn!("arc: keep the surface in {}: {e}", file.display());
    }
}

/// The longest message a tap sends the agent (bytes).
const MAX_TAP_TEXT: usize = 4000;

fn clip(s: &str, max: usize) -> String {
    let mut end = s.len().min(max);
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    s[..end].to_string()
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// What the agent reads of a tap: the author's words if the event has some
/// (`userMessage`, or the `text` of a `reply`), else what was tapped.
pub fn tap_text(component: &str, name: &str, context: &serde_json::Value, user_message: Option<&str>) -> String {
    let said = user_message
        .or_else(|| (name == "reply").then(|| context.get("text")?.as_str()).flatten())
        .filter(|t| !t.trim().is_empty());
    let text = match said {
        Some(t) => t.to_string(),
        None if context.as_object().is_none_or(|c| c.is_empty()) => {
            format!("The user tapped {component} on the ARC: {name}")
        }
        None => format!("The user tapped {component} on the ARC: {name} {context}"),
    };
    clip(&text, MAX_TAP_TEXT)
}

/// A random number from the standard library's randomly keyed hasher.
fn random_u32() -> u32 {
    use std::hash::{BuildHasher, Hasher};
    std::collections::hash_map::RandomState::new().build_hasher().finish() as u32
}

/// A JSON pointer token (`~` and `/` escaped).
fn escape(key: &str) -> String {
    key.replace('~', "~0").replace('/', "~1")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// #AOS-5: the orange key presses the first button that runs an action
    /// and isn't off; an item of a template list has its own data.
    #[test]
    fn the_key_presses_the_first_button_that_runs_an_action() {
        let call = |name: &str| json!({ "press": { "functionCall": { "@call": name, "args": { "id": { "@path": "id" } } } } });
        let surface = arc_core::a2ui::surface_from_messages(&[json!({ "version": "1.0", "createSurface": {
            "surfaceId": "app",
            "components": [
                { "id": "root", "component": "Stack", "children": ["other", "off", "rows"] },
                { "id": "other", "component": "Button", "label": "Other", "on": { "press": { "event": { "name": "x" } } } },
                { "id": "off", "component": "Button", "label": "Off", "disabled": true, "on": call("actions_off") },
                { "id": "rows", "component": "Stack", "children": { "componentId": "row", "path": "/rows", "key": "id" } },
                { "id": "row", "component": "Button", "size": "sm", "label": { "@path": "name" }, "on": call("actions_done") }
            ],
            "dataModel": { "rows": [{ "id": "a", "name": "First" }, { "id": "b", "name": "Second" }] }
        } })])
        .unwrap()
        .unwrap();
        let arc = [1; 32];
        let mut d = Display::new(None);
        d.show(surface, &[arc]).unwrap();
        let events = d.press_call(&arc, "actions_").unwrap();
        assert!(
            matches!(&events[..], [OutEvent::FunctionCall { name, args, .. }] if name == "actions_done" && args["id"] == "a"),
            "{events:?}"
        );
        assert!(d.press_call(&arc, "records_").is_none());
    }

    pub(crate) fn sample() -> Surface {
        serde_json::from_value(json!({
            "version": "1.0",
            "root": {"id": "root", "component": "Stack", "props": {"direction": "vertical", "gap": "sm", "align": "center", "justify": "center"},
                     "style": {"width": "100%", "height": "100%", "padding": 28},
                     "children": [{"id": "t", "component": "Text", "props": {"text": {"@path": "/title"}, "variant": "body"}}]},
            "data": {"title": "Hello ARC"}
        }))
        .unwrap()
    }

    #[test]
    fn show_keyframe_refresh_clear_and_persist() {
        let dir = std::env::temp_dir().join(format!("arc-display-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("surface.json");
        let arc = [3u8; 32];
        let mut d = Display::new(Some(file.clone()));
        assert!(d.keyframe(arc).is_empty(), "no surface, no keyframe");
        assert!(d.show(sample(), &[]).unwrap().is_empty(), "no ARC connected yet");
        let key = d.keyframe(arc);
        assert!(!key.is_empty());
        assert!(key.iter().all(|m| m.len() <= eui_micro::wire::MAX_MESSAGE));
        // A keyframe again is the same picture (a new frame number).
        let number = |m: &[Vec<u8>]| eui_micro::wire::decode(&m[0]).unwrap().frame;
        let second = d.keyframe(arc);
        assert_eq!(second.len(), key.len());
        assert_eq!(number(&second), number(&key) + 1, "the same surface keeps counting");
        // Kept across a restart.
        let mut again = Display::new(Some(file.clone()));
        assert_eq!(again.latest(), Some(&sample()));
        assert!(!again.keyframe(arc).is_empty());
        // A show reaches connected ARCs.
        assert_eq!(d.show(sample(), &[arc]).unwrap().len(), 1);
        d.clear();
        assert!(d.keyframe(arc).is_empty());
        assert!(!file.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_update_sends_only_what_changed() {
        let arc = [4u8; 32];
        let mut d = Display::new(None);
        assert_eq!(d.show(sample(), &[arc]).unwrap().len(), 1);
        let mut changed = sample();
        changed.data.as_mut().unwrap().insert("title".into(), json!("Hello again"));
        let diffs = d.update(&changed).unwrap().expect("same components");
        assert_eq!(diffs.len(), 1);
        assert!(!diffs[0].1.is_empty());
        assert_eq!(d.latest(), Some(&changed));
        assert_eq!(d.update(&changed).unwrap(), Some(Vec::new()), "nothing changed");
        assert_eq!(d.update(&spinner()).unwrap(), None, "other components: a new show");
    }

    /// #AOS-5: Email's screen is for its one ARC, and never in the file.
    #[test]
    fn a_private_surface_has_one_arc_and_no_file() {
        let dir = std::env::temp_dir().join(format!("arc-display-private-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("surface.json");
        let (arc, other) = ([1u8; 32], [2u8; 32]);
        let mut d = Display::new(Some(file.clone()));
        d.show(spinner(), &[arc, other]).unwrap();
        assert!(file.exists());
        assert!(!d.show_private(sample(), arc).unwrap().is_empty());
        assert!(!file.exists(), "nor is the one before");
        let mut changed = sample();
        changed.data.as_mut().unwrap().insert("title".into(), json!("Hello again"));
        assert_eq!(d.update(&changed).unwrap().unwrap().len(), 1);
        assert!(!file.exists());
        for got in [d.keyframe(other), d.established(other), d.refresh(other, Some(1), None, None)] {
            assert!(got.is_empty());
        }
        assert!(!d.keyframe(arc).is_empty());
        d.show(spinner(), &[]).unwrap();
        assert!(file.exists() && !d.keyframe(other).is_empty(), "the next one is everybody's again");
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn spinner() -> Surface {
        serde_json::from_value(json!({
            "version": "1.0",
            "root": {"id": "root", "component": "Stack", "children": [{"id": "s", "component": "Spinner"}]}
        }))
        .unwrap()
    }

    #[test]
    fn ids_close_and_sessions() {
        let arc = [4u8; 32];
        let mut d = Display::new(None);
        let id = |d: &Display| *d.kept[&hex(&arc)].ids.last().unwrap();
        let wait = || std::thread::sleep(std::time::Duration::from_millis(120));
        d.show(spinner(), &[arc]).unwrap();
        let first = id(&d);
        assert_ne!(first, 0);
        wait();
        assert_eq!(d.tick().len(), 1, "it animates");

        // Without a session nothing goes out; the surface stays the same.
        d.away(&arc);
        wait();
        assert!(d.tick().is_empty());
        assert!(!d.keyframe(arc).is_empty());
        assert_eq!(id(&d), first);

        // A late close of another surface changes nothing; the real one ends it.
        d.close(&arc, first.wrapping_sub(1));
        wait();
        assert_eq!(d.tick().len(), 1);
        d.close(&arc, first);
        wait();
        assert!(d.tick().is_empty());
        assert!(d.keyframe(arc).is_empty(), "over until the next show");
        assert!(!d.keyframe([5; 32]).is_empty(), "only on that ARC");

        // Every show is a new surface.
        assert!(!d.show(spinner(), &[arc]).unwrap()[0].1.is_empty());
        assert_ne!(id(&d), first);
        d.last_id = u32::MAX;
        assert_eq!(d.next_id(), 1, "never 0");
    }

    #[test]
    fn a_closed_surface_stays_closed_across_a_restart() {
        let dir = std::env::temp_dir().join(format!("arc-display-closed-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let start = || Display::new(Some(dir.join("surface.json")));
        let arc = [6u8; 32];
        let mut d = start();
        d.show(spinner(), &[arc]).unwrap();
        let before = d.kept[&hex(&arc)].ids[0];

        // Left while arcd was down: the ARC closes the id it remembers,
        // after arcd painted the same show under a new one.
        let mut d = start();
        assert!(!d.keyframe(arc).is_empty());
        assert_ne!(d.kept[&hex(&arc)].ids[1], before);
        d.close(&arc, before);
        assert!(d.keyframe(arc).is_empty());

        let mut d = start();
        assert!(d.latest().is_some());
        assert!(d.keyframe(arc).is_empty(), "still closed");
        d.show(spinner(), &[]).unwrap();
        assert!(!start().keyframe(arc).is_empty(), "the next show comes up");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_arc_that_asks_gets_no_keyframe_unasked() {
        let arc = [8u8; 32];
        let mut d = Display::new(None);
        d.show(sample(), &[]).unwrap();
        assert!(!d.established(arc).is_empty(), "an older ARC does not ask");
        assert!(!d.refresh(arc, Some(1), None, None).is_empty());
        assert!(d.input.contains(&arc));
        assert!(d.established(arc).is_empty());
        assert!(!d.input.contains(&arc), "it has to say so in every session");
        // Also after another show; that one is painted at once.
        assert!(!d.show(sample(), &[arc]).unwrap()[0].1.is_empty());
        assert!(d.established(arc).is_empty());
        // Older firmware again: it stops saying so.
        assert!(!d.refresh(arc, None, None, None).is_empty());
        assert!(!d.established(arc).is_empty());
    }

    /// #EXP-2764: the agent's Tasks surface (a bare Stack: "Tasks", a check
    /// icon, "All clear, no tasks") as arcd's show sends it, painted by
    /// eui-micro's reference painter: everything it draws is inside the
    /// round screen, nothing clipped at its edge.
    #[test]
    fn the_tasks_surface_lands_inside_the_round_screen() {
        use eui_micro::display::{rgba, SCREEN};
        use eui_micro::raster::Screen;
        let tasks: Surface = serde_json::from_value(json!({
            "version": "1.0",
            "root": {"id": "s", "component": "Stack", "children": [
                {"id": "h", "component": "Heading", "props": {"text": "Tasks"}},
                {"id": "i", "component": "Icon", "props": {"name": "check"}},
                {"id": "t", "component": "Text", "props": {"text": "All clear, no tasks"}}]}
        }))
        .unwrap();
        let arc = [5u8; 32];
        let mut d = Display::new(None);
        let sent = d.show(tasks, &[arc]).unwrap();
        let frames = &sent[0].1;
        assert!(!frames.is_empty());
        let assets = Assets::embedded();
        let mut screen = Screen::default();
        let mut background = None;
        for bytes in frames {
            let m = eui_micro::wire::decode(bytes).unwrap();
            background = background.or(m.patches.first().map(|p| p.background));
            screen.apply(&assets, &m);
        }
        let bg = rgba(background.expect("a keyframe paints a background"));
        let (c, r) = (SCREEN as f32 / 2.0, SCREEN as f32 / 2.0);
        let (mut ink, mut outside) = (0, Vec::new());
        for (i, px) in screen.pixmap.data().chunks(4).enumerate() {
            if px[..3] == bg[..3] {
                continue;
            }
            let (x, y) = ((i as i32 % SCREEN) as f32 + 0.5, (i as i32 / SCREEN) as f32 + 0.5);
            if (x - c).powi(2) + (y - c).powi(2) <= r * r {
                ink += 1;
            } else {
                outside.push((x as i32, y as i32));
            }
        }
        assert!(ink > 500, "the surface draws: {ink} px");
        assert!(
            outside.is_empty(),
            "{} px drawn outside the circle, e.g. {:?}",
            outside.len(),
            &outside[..outside.len().min(8)]
        );
    }

    const RECT: local::Screen = local::Screen {
        w: 368,
        h: 448,
        round: false,
    };
    const STOPWATCH: local::Screen = local::Screen {
        w: 466,
        h: 466,
        round: true,
    };

    /// The canvas a keyframe's patches tile.
    fn extent(messages: &[Vec<u8>]) -> (i32, i32) {
        let frames: Vec<_> = messages.iter().map(|m| eui_micro::wire::decode(m).unwrap()).collect();
        assert!(frames[0].key, "a keyframe");
        frames.iter().flat_map(|m| &m.patches).fold((0, 0), |(w, h), p| {
            (w.max(p.rect.x + p.rect.w), h.max(p.rect.y + p.rect.h))
        })
    }

    fn number(messages: &[Vec<u8>]) -> u16 {
        eui_micro::wire::decode(&messages[0]).unwrap().frame
    }

    /// The hard rule of amendments 17: no size, or the StopWatch's, gets the
    /// bytes from before it (`fixtures/arcd/display-466.json`, made by arcd
    /// before it knew sizes).
    #[test]
    fn the_stopwatch_gets_the_bytes_from_before_sizes() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../arc/fixtures/arcd/display-466.json");
        let buttons: Surface = serde_json::from_value(json!({
            "version": "1.0",
            "root": {"id": "root", "component": "Stack", "children": [
                {"id": "h", "component": "Heading", "props": {"text": {"@path": "/title"}}},
                {"id": "t", "component": "Text", "props": {"text": "CI is green on all ten checks."}},
                {"id": "b", "component": "Button", "props": {"label": "Merge"},
                 "on": {"press": {"event": {"name": "merge"}}}}]},
            "data": {"title": "Pull request 31"}
        }))
        .unwrap();
        let arc = [9u8; 32];
        let frames = |screen: Option<local::Screen>| {
            let mut d = Display::new(None);
            d.last_id = 41;
            let mut out = d.show(buttons.clone(), &[arc]).unwrap().remove(0).1;
            out.extend(d.refresh(arc, Some(1), screen, None));
            out.extend(d.refresh(arc, None, screen, None));
            out.iter().map(hex::encode).collect::<Vec<_>>()
        };
        let plain = frames(None);
        assert_eq!(frames(Some(STOPWATCH)), plain);
        if std::env::var_os("ARCD_BLESS").is_some() {
            let v = json!({
                "description": "DISPLAY messages to an ARC that reports no screen, or 466/466/true (#ARC-43): a show, a display.refresh {input: 1}, a display.refresh {}.",
                "frames": plain,
            });
            std::fs::write(&path, serde_json::to_string_pretty(&v).unwrap() + "\n").unwrap();
        } else {
            let stored: serde_json::Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
            assert_eq!(stored["frames"], json!(plain), "ARCD_BLESS=1 rewrites it");
        }
    }

    #[test]
    fn the_reported_screen_is_laid_out_and_kept() {
        let dir = std::env::temp_dir().join(format!("arc-display-screen-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let start = || Display::new(Some(dir.join("surface.json")));
        let arc = [7u8; 32];
        let mut d = start();
        // A show before the first refresh ever: the default.
        let shown = d.show(sample(), &[arc, [1; 32]]).unwrap();
        assert_eq!(extent(&shown[0].1), (466, 466));
        let id = d.kept[&hex(&arc)].ids.clone();

        // The same surface, its counter running on.
        let key = d.refresh(arc, Some(1), Some(RECT), None);
        assert_eq!(extent(&key), (368, 448));
        assert_eq!(number(&key), number(&shown[0].1) + 1);
        assert_eq!(d.last_frame(&arc), number(&key));
        assert_eq!(d.kept[&hex(&arc)].ids, id);
        assert_eq!(
            extent(&d.refresh([1; 32], Some(1), None, None)),
            (466, 466),
            "only that ARC"
        );

        // A later session, and a later arcd: a show comes before the refresh.
        d.away(&arc);
        assert_eq!(extent(&d.show(sample(), &[arc]).unwrap()[0].1), (368, 448));
        let mut d = start();
        assert_eq!(extent(&d.show(sample(), &[arc]).unwrap()[0].1), (368, 448));
        d.clear();
        let mut d = start();
        assert_eq!(extent(&d.show(sample(), &[arc]).unwrap()[0].1), (368, 448));

        // The latest refresh counts: none reported = 466 round again.
        assert_eq!(extent(&d.refresh(arc, Some(1), None, None)), (466, 466));
        assert_eq!(extent(&start().keyframe(arc)), (466, 466));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Amendments 22: an ARC gets a newer icon only once it says it has it,
    /// its stand-in until then; kept across restarts.
    #[test]
    fn an_arc_gets_the_icons_it_has() {
        let dir = std::env::temp_dir().join(format!("arc-display-icons-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let start = || Display::new(Some(dir.join("surface.json")));
        let icon = |key: &[Vec<u8>]| {
            key.iter()
                .flat_map(|m| eui_micro::wire::decode(m).unwrap().patches)
                .flat_map(|p| p.ops)
                .find_map(|op| match op {
                    eui_micro::wire::WireOp::Draw(eui_micro::display::Op::Icon { icon, .. }) => Some(icon),
                    _ => None,
                })
                .unwrap()
        };
        let assets = Assets::embedded();
        let (own, stand_in) = (assets.icon_id("bus").unwrap(), assets.icon_id("map-pin").unwrap());
        assert!(own >= FIRST_ICONS && stand_in < FIRST_ICONS);
        let surface: Surface = serde_json::from_value(json!({
            "version": "1.0",
            "root": {"id": "i", "component": "Icon", "props": {"name": "bus"}}
        }))
        .unwrap();
        let arc = [7u8; 32];
        let mut d = start();
        assert_eq!(icon(&d.show(surface.clone(), &[arc]).unwrap()[0].1), stand_in);
        assert_eq!(icon(&d.refresh(arc, Some(1), None, None)), stand_in);
        let all = assets.icons.len() as u16;
        assert_eq!(icon(&d.refresh(arc, Some(1), None, Some(all))), own);
        let mut d = start();
        assert_eq!(icon(&d.show(surface, &[arc]).unwrap()[0].1), own);
        // Older firmware again.
        assert_eq!(icon(&d.refresh(arc, Some(1), None, None)), stand_in);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_bad_kept_screen_is_the_default() {
        let k: Kept =
            serde_json::from_value(json!({"asks": true, "screen": {"w": 9, "h": 9, "round": false}})).unwrap();
        assert_eq!(k.spec(), ScreenSpec::DEFAULT);
        assert!(!serde_json::to_string(&Kept::default()).unwrap().contains("screen"));
    }

    #[test]
    fn a_bad_surface_is_refused() {
        let mut s = sample();
        s.version = "2".into();
        assert!(Display::new(None).show(s, &[]).is_err());
    }
}
