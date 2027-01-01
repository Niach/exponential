//! The pictures on the ARCs' screens (amendments 34, #ARC-134): what the
//! latest surface wants is loaded by the host ([`Loader`]), made ready
//! ([`crate::prepare`]) and kept in memory while it is on a screen.
//!
//! Nothing here touches a disk or the network, and nothing waits: a loader
//! answers whenever it is done, [`crate::Display::tick`] takes what came.

use std::collections::{HashMap, HashSet};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Weak};
use std::time::{Duration, Instant, SystemTime};

use eui_micro::{MicroSurface, Picture, Wanted};

use crate::prepare::{prepare_within, Limits, NoPicture, Prepared};

/// How long a screen waits for a picture, then its description takes its place.
pub const READY_WITHIN: Duration = Duration::from_secs(10);
/// How long the finished ones are kept for an ARC whose session is over. It
/// forgets them itself, and fetches them again in the next one.
pub const KEPT_FOR: Duration = Duration::from_secs(5 * 60);
/// The most pictures kept or on their way: a few screens' worth of sizes.
const MAX_KEPT: usize = 16;

/// Who drew a surface, and with that what its pictures may name. It comes
/// with the surface ([`crate::Display::show_from`]) and is never guessed
/// later: whatever isn't known is taken for an app's. A surface read back from
/// the disk is never from this computer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Origin {
    /// An app, or unknown: nothing is loaded, every picture is its
    /// description.
    #[default]
    App,
    /// A chat (its agent may run on another computer) or the phone: `https`
    /// addresses only.
    Elsewhere,
    /// The drawing tool of an agent that runs on this computer: it can read
    /// files here anyway, so it may name one.
    ThisComputer,
}

/// Gets the bytes of a picture. It decides what `src` may be; a loader must
/// refuse everything it isn't sure of.
pub trait Loader: Send {
    /// Returns at once: the answer goes to [`Load::done`] from another thread.
    /// A dropped `Load` counts as one that failed.
    fn load(&self, load: Load);

    /// What [`Load::done`] takes from it.
    fn limits(&self) -> Limits {
        Limits::COMPUTER
    }
}

type Key = (String, i32, i32);

/// One picture to load.
pub struct Load {
    src: String,
    origin: Origin,
    until: Instant,
    size: (u32, u32),
    background: [u8; 3],
    limits: Limits,
    key: Key,
    /// Dead once nobody waits for it any more.
    wanted: Weak<()>,
    /// `None` = answered.
    answer: Option<Sender<Done>>,
}

type Done = (Key, Weak<()>, Result<Prepared, NoPicture>);

impl Load {
    /// The Image's `src`, not checked in any way.
    pub fn src(&self) -> &str {
        &self.src
    }

    pub fn origin(&self) -> Origin {
        self.origin
    }

    /// When the screen gives up on it.
    pub fn until(&self) -> Instant {
        self.until
    }

    /// Nobody waits for it any more.
    pub fn expired(&self) -> bool {
        self.wanted.strong_count() == 0 || Instant::now() >= self.until
    }

    /// The picture's file, or that there is none. Makes it ready on this
    /// thread, which can take a while.
    pub fn done(mut self, bytes: Result<Vec<u8>, NoPicture>) {
        let ready = match bytes {
            Ok(bytes) if !self.expired() => prepare_within(&self.limits, &bytes, self.size.0, self.size.1, self.background),
            _ => Err(NoPicture),
        };
        self.answer(ready);
    }

    fn answer(&mut self, ready: Result<Prepared, NoPicture>) {
        if let Some(answer) = self.answer.take() {
            let _ = answer.send((self.key.clone(), self.wanted.clone(), ready));
        }
    }
}

impl Drop for Load {
    fn drop(&mut self) {
        self.answer(Err(NoPicture));
    }
}

enum Slot {
    Loading { until: Instant, wanted: Arc<()> },
    Ready(Prepared),
    Failed,
}

/// The latest show's pictures, for every ARC.
pub(crate) struct Pictures {
    loader: Option<Box<dyn Loader>>,
    slots: HashMap<Key, Slot>,
    tx: Sender<Done>,
    rx: Receiver<Done>,
    /// The ARCs that said in their current session that they paint pictures.
    paints: HashSet<[u8; 32]>,
    /// What didn't work on an ARC: not again in its session.
    bad: HashMap<[u8; 32], HashSet<u32>>,
    /// Nobody has a session: whose the pictures were last, and how long they
    /// are kept for it.
    kept: Option<Kept>,
}

/// Until when, by both clocks: `Instant` stands still while the computer
/// sleeps, the wall clock may be set back. Whichever comes first.
struct Kept {
    arc: [u8; 32],
    until: Instant,
    wall: SystemTime,
}

impl Kept {
    fn too_long(&self, now: Instant) -> bool {
        now >= self.until || SystemTime::now() >= self.wall
    }
}

impl Pictures {
    pub fn new() -> Self {
        let (tx, rx) = channel();
        Pictures {
            loader: None,
            slots: HashMap::new(),
            tx,
            rx,
            paints: HashSet::new(),
            bad: HashMap::new(),
            kept: None,
        }
    }

    pub fn set_loader(&mut self, loader: Box<dyn Loader>) {
        self.loader = Some(loader);
    }

    /// `arc`'s session: whether it paints pictures. Without a loader nobody
    /// gets one. `true` = what was kept is gone: it was another ARC's, or too
    /// old.
    pub fn session(&mut self, arc: [u8; 32], paints: bool, now: Instant) -> bool {
        self.bad.remove(&arc);
        let gone = self.kept.take().is_some_and(|kept| !paints || kept.arc != arc || kept.too_long(now));
        if gone {
            self.forget();
        }
        if paints && self.loader.is_some() {
            self.paints.insert(arc);
        } else {
            self.paints.remove(&arc);
        }
        gone
    }

    /// `arc`'s session is over. `true` = nobody has a picture any more: only
    /// the finished ones are left, for [`KEPT_FOR`].
    pub fn over(&mut self, arc: &[u8; 32], now: Instant) -> bool {
        self.bad.remove(arc);
        if !self.paints.remove(arc) || !self.paints.is_empty() {
            return false;
        }
        self.slots.retain(|_, s| matches!(s, Slot::Ready(_)));
        self.kept = Some(Kept { arc: *arc, until: now + KEPT_FOR, wall: SystemTime::now() + KEPT_FOR });
        true
    }

    /// The ARC they are kept for while nobody has a session.
    pub fn kept_for(&self) -> Option<[u8; 32]> {
        self.kept.as_ref().map(|kept| kept.arc)
    }

    /// They were kept long enough.
    pub fn kept_too_long(&self, now: Instant) -> bool {
        self.kept.as_ref().is_some_and(|kept| kept.too_long(now))
    }

    pub fn paints(&self, arc: &[u8; 32]) -> bool {
        self.paints.contains(arc)
    }

    /// Drops every picture; what is still on its way comes to nothing.
    pub fn forget(&mut self) {
        self.slots.clear();
        self.kept = None;
    }

    /// Something is on its way or came: [`Self::poll`] has work.
    pub fn loading(&self) -> bool {
        self.slots.values().any(|s| matches!(s, Slot::Loading { .. }))
    }

    /// Takes what came and gives up on what takes too long; `true` = the
    /// screens change.
    pub fn poll(&mut self, now: Instant) -> bool {
        let mut changed = false;
        while let Ok((key, token, ready)) = self.rx.try_recv() {
            // Only the answer to the load that still waits.
            let Some(slot) = self.slots.get_mut(&key) else { continue };
            if !matches!(slot, Slot::Loading { wanted, .. } if Weak::ptr_eq(&Arc::downgrade(wanted), &token)) {
                continue;
            }
            *slot = ready.map_or(Slot::Failed, Slot::Ready);
            changed = true;
        }
        for slot in self.slots.values_mut() {
            if matches!(slot, Slot::Loading { until, .. } if now >= *until) {
                *slot = Slot::Failed;
                changed = true;
            }
        }
        changed
    }

    /// Tells `arc`'s screen what became of the pictures.
    pub fn tell(&self, arc: &[u8; 32], micro: &mut MicroSurface) {
        for ((src, w, h), slot) in &self.slots {
            let picture = match slot {
                Slot::Loading { .. } => Picture::Pending,
                Slot::Ready(p) if !self.is_bad(arc, p.pic) => Picture::Ready(p.pic),
                Slot::Ready(_) | Slot::Failed => Picture::Failed,
            };
            micro.set_picture(src, *w, *h, picture);
        }
    }

    /// Asks for the pictures of a frame just painted that nobody asked for
    /// yet. `on_screens` = what any screen shows: the rest makes room.
    pub fn want(&mut self, wanted: &[Wanted], origin: Origin, background: [u8; 3], on_screens: &HashSet<Key>, now: Instant) {
        let Some(loader) = &self.loader else { return };
        for w in wanted {
            let key = key(w);
            if self.slots.contains_key(&key) {
                continue;
            }
            if self.slots.len() >= MAX_KEPT {
                self.slots.retain(|k, _| on_screens.contains(k));
            }
            let token = Arc::new(());
            let load = Load {
                src: w.src.clone(),
                origin,
                until: now + READY_WITHIN,
                size: (w.w.max(0) as u32, w.h.max(0) as u32),
                background,
                limits: loader.limits(),
                key: key.clone(),
                wanted: Arc::downgrade(&token),
                answer: Some(self.tx.clone()),
            };
            let until = load.until;
            self.slots.insert(key, Slot::Loading { until, wanted: token });
            loader.load(load);
        }
    }

    /// The file of picture `id`, if it is one of `wanted` and `arc` still
    /// takes it.
    pub fn file(&self, arc: &[u8; 32], wanted: &[Wanted], id: u32) -> Option<&[u8]> {
        if !self.paints(arc) || self.is_bad(arc, id) {
            return None;
        }
        wanted.iter().find_map(|w| match self.slots.get(&key(w)) {
            Some(Slot::Ready(p)) if p.pic == id => Some(p.jpeg.as_slice()),
            _ => None,
        })
    }

    /// Picture `id` doesn't work on `arc`.
    pub fn bad(&mut self, arc: [u8; 32], id: u32) {
        if self.paints(&arc) {
            let bad = self.bad.entry(arc).or_default();
            // More than a session ever shows; an ARC gone wild fills nothing.
            if bad.len() < 1024 {
                bad.insert(id);
            }
        }
    }

    fn is_bad(&self, arc: &[u8; 32], id: u32) -> bool {
        self.bad.get(arc).is_some_and(|b| b.contains(&id))
    }
}

pub(crate) fn key(w: &Wanted) -> Key {
    (w.src.clone(), w.w, w.h)
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use image::ImageFormat;
    use serde_json::json;

    use super::*;
    use crate::prepare::prepare;
    use crate::Display;
    use arc_core::bridge::Surface;
    use eui_micro::display::Op;
    use eui_micro::wire::{self, WireOp};

    const ARC: [u8; 32] = [7; 32];
    const OTHER: [u8; 32] = [8; 32];

    /// Keeps what it is asked for until the test answers.
    #[derive(Clone, Default)]
    struct Asked(Arc<Mutex<Vec<Load>>>);

    impl Loader for Asked {
        fn load(&self, load: Load) {
            self.0.lock().unwrap().push(load);
        }
    }

    impl Asked {
        fn take(&self) -> Vec<Load> {
            std::mem::take(&mut self.0.lock().unwrap())
        }

        fn one(&self) -> Load {
            let mut all = self.take();
            assert_eq!(all.len(), 1);
            all.pop().unwrap()
        }
    }

    fn surface(src: &str) -> Surface {
        serde_json::from_value(json!({ "version": "1.0", "root": {
            "id": "p", "component": "Image", "props": { "src": { "@path": "/src" }, "alt": "A cat" }, "style": { "width": 100, "height": 80 }
        }, "data": { "src": src } }))
        .unwrap()
    }

    fn png(shade: u8) -> Vec<u8> {
        crate::prepare::tests::file(image::RgbImage::from_pixel(9, 9, image::Rgb([shade; 3])), ImageFormat::Png)
    }

    fn display() -> (Display, Asked) {
        let asked = Asked::default();
        let mut d = Display::new(None);
        d.set_loader(Box::new(asked.clone()));
        d.established_with(ARC, true);
        (d, asked)
    }

    /// `(the IMAGE op's pic, the texts)` of some messages.
    fn seen(messages: &[Vec<u8>]) -> (Option<u32>, Vec<String>) {
        let ops = messages.iter().flat_map(|m| wire::decode(m).unwrap().patches).flat_map(|p| p.ops);
        let (mut pic, mut texts) = (None, Vec::new());
        for op in ops {
            match op {
                WireOp::Draw(Op::Image { pic: id, .. }) => pic = Some(id),
                WireOp::Draw(Op::Text { text, .. }) => texts.push(text),
                _ => {}
            }
        }
        (pic, texts)
    }

    /// The only ARC's messages of one tick.
    fn tick(d: &mut Display) -> Vec<Vec<u8>> {
        let mut all = d.tick();
        assert!(all.len() <= 1);
        all.pop().map_or(Vec::new(), |(_, m)| m)
    }

    const CAT: &str = "https://example.com/cat.png";

    #[test]
    fn a_screen_never_waits_and_the_picture_comes_as_a_diff() {
        let (mut d, asked) = display();
        let first = d.show_from(surface(CAT), Origin::Elsewhere, &[ARC]).unwrap();
        assert_eq!(seen(&first[0].1), (None, vec![]), "a plain area");
        assert!(d.loading());
        assert!(tick(&mut d).is_empty());
        let load = asked.one();
        assert_eq!((load.src(), load.origin(), load.expired()), (CAT, Origin::Elsewhere, false));
        load.done(Ok(png(200)));
        let diff = tick(&mut d);
        assert!(!wire::decode(&diff[0]).unwrap().key);
        let pic = seen(&diff).0.expect("the IMAGE op");
        assert!(!d.loading());

        let file = d.picture(&ARC, pic).expect("the file").to_vec();
        assert_eq!(file, prepare(&png(200), 200, 160, [0; 3]).unwrap().jpeg);
        assert!(d.picture(&ARC, pic ^ 1).is_none());
        assert!(d.picture(&OTHER, pic).is_none());

        // Painted again, also as a keyframe: not loaded or made ready again.
        assert_eq!(seen(&d.keyframe(ARC)).0, Some(pic));
        // Another ARC of the same screen has it at once.
        d.established_with(OTHER, true);
        assert_eq!(seen(&d.keyframe(OTHER)).0, Some(pic));
        assert!(asked.take().is_empty());
        // The phone's nap changes nothing.
        d.pause(&ARC);
        assert!(d.picture(&ARC, pic).is_none());
        d.resume(ARC, false);
        assert!(d.picture(&ARC, pic).is_some());
    }

    #[test]
    fn what_doesnt_come_is_its_description() {
        let (mut d, asked) = display();
        d.show_from(surface(CAT), Origin::Elsewhere, &[ARC]).unwrap();
        asked.one().done(Err(NoPicture));
        assert_eq!(seen(&tick(&mut d)), (None, vec!["A cat".to_string()]));

        // Bytes that are no picture, and a loader that forgets to answer.
        d.show_from(surface(CAT), Origin::Elsewhere, &[ARC]).unwrap();
        asked.one().done(Ok(b"root:x:0:0".to_vec()));
        assert_eq!(seen(&tick(&mut d)).1, ["A cat"]);
        d.show_from(surface(CAT), Origin::Elsewhere, &[ARC]).unwrap();
        drop(asked.one());
        assert_eq!(seen(&tick(&mut d)).1, ["A cat"]);
    }

    #[test]
    fn it_takes_ten_seconds_at_most() {
        let (tx, wanted) = (Asked::default(), Wanted { src: CAT.into(), w: 10, h: 10, r: 0 });
        let mut p = Pictures::new();
        p.set_loader(Box::new(tx.clone()));
        let now = Instant::now();
        p.want(&[wanted.clone()], Origin::Elsewhere, [0; 3], &HashSet::new(), now);
        assert!(!p.poll(now + READY_WITHIN - Duration::from_millis(1)) && p.loading());
        assert!(p.poll(now + READY_WITHIN) && !p.loading());
        let load = tx.one();
        assert!(load.expired(), "nobody waits any more");
        // Too late.
        load.done(Ok(png(1)));
        assert!(!p.poll(now + READY_WITHIN));
        assert!(matches!(p.slots[&key(&wanted)], Slot::Failed));
    }

    #[test]
    fn a_new_show_forgets_and_an_old_answer_is_nothing() {
        let (mut d, asked) = display();
        d.show_from(surface(CAT), Origin::Elsewhere, &[ARC]).unwrap();
        let old = asked.one();
        d.show_from(surface(CAT), Origin::Elsewhere, &[ARC]).unwrap();
        assert!(old.expired());
        old.done(Ok(png(10)));
        assert!(tick(&mut d).is_empty());
        asked.one().done(Ok(png(20)));
        let pic = seen(&tick(&mut d)).0.unwrap();
        d.clear();
        assert!(d.picture(&ARC, pic).is_none());
        d.show_from(surface(CAT), Origin::Elsewhere, &[ARC]).unwrap();
        asked.one().done(Ok(png(20)));
        assert_eq!(seen(&tick(&mut d)).0, Some(pic));
        // Another agent: the screen stays, the picture comes anew.
        d.forget_pictures();
        assert!(d.picture(&ARC, pic).is_none());
        assert_eq!(seen(&tick(&mut d)), (None, vec![]));
        asked.one().done(Ok(png(20)));
        assert_eq!(seen(&tick(&mut d)).0, Some(pic));
    }

    /// A screen with a finished picture whose only ARC has just left.
    fn left() -> (Display, Asked, u32) {
        let (mut d, asked) = display();
        d.show_from(surface(CAT), Origin::Elsewhere, &[ARC]).unwrap();
        asked.one().done(Ok(png(20)));
        let pic = seen(&tick(&mut d)).0.unwrap();
        d.away(&ARC);
        (d, asked, pic)
    }

    #[test]
    fn a_finished_picture_waits_for_its_arc() {
        let (mut d, asked, pic) = left();
        assert!(d.picture(&ARC, pic).is_none(), "nobody is there");
        assert_eq!(d.kept_pictures_for(), Some(ARC));
        assert!(tick(&mut d).is_empty());
        d.established_with(ARC, true);
        assert_eq!(seen(&d.keyframe(ARC)).0, Some(pic));
        assert!(d.picture(&ARC, pic).is_some() && asked.take().is_empty(), "not loaded again");
        assert_eq!(d.kept_pictures_for(), None);
        // A new handshake without leaving first.
        d.established_with(ARC, true);
        assert_eq!(seen(&d.keyframe(ARC)).0, Some(pic));
        assert!(asked.take().is_empty());
    }

    #[test]
    fn a_kept_picture_goes_after_five_minutes_or_with_what_it_was_for() {
        fn age(d: &mut Display, by: Duration) {
            d.pictures.kept.as_mut().unwrap().until -= by;
        }
        let gone: [(&str, fn(&mut Display)); 9] = [
            ("another ARC", |d| drop(d.established_with(OTHER, true))),
            ("it paints none any more", |d| drop(d.established_with(ARC, false))),
            ("switched off, another agent", |d| d.forget_pictures()),
            ("a new screen", |d| drop(d.show_from(surface("https://example.com/dog.png"), Origin::Elsewhere, &[]))),
            ("no screen", |d| d.clear()),
            ("an app's data", |d| drop(d.update(&surface("https://example.com/dog.png")))),
            ("the ARC is removed, another account", |d| d.forget_kept_pictures()),
            ("five minutes", |d| {
                age(d, KEPT_FOR - Duration::from_secs(5));
                d.tick();
                assert!(!d.pictures.slots.is_empty(), "not yet");
                age(d, Duration::from_secs(5));
                d.tick();
            }),
            ("five minutes asleep", |d| {
                d.pictures.kept.as_mut().unwrap().wall -= KEPT_FOR;
                d.tick();
            }),
        ];
        for (why, what) in gone {
            let (mut d, _, pic) = left();
            assert_eq!(d.pictures.slots.len(), 1);
            what(&mut d);
            let ready = d.pictures.slots.values().any(|s| matches!(s, Slot::Ready(_)));
            assert!(!ready && d.kept_pictures_for().is_none(), "{why}");
            d.established_with(ARC, true);
            assert_ne!(seen(&d.keyframe(ARC)).0, Some(pic), "{why}");
        }
        // Nobody ticked in between.
        let (mut d, asked, _) = left();
        age(&mut d, KEPT_FOR);
        d.established_with(ARC, true);
        assert_eq!(seen(&d.keyframe(ARC)), (None, vec![]), "loaded anew");
        asked.one();
    }

    #[test]
    fn only_finished_ones_are_kept() {
        let (mut d, asked) = display();
        d.show_from(surface(CAT), Origin::Elsewhere, &[ARC]).unwrap();
        let load = asked.one();
        d.away(&ARC);
        assert!(load.expired() && d.pictures.slots.is_empty());
        d.established_with(ARC, true);
        d.keyframe(ARC);
        asked.one().done(Err(NoPicture));
        tick(&mut d);
        d.away(&ARC);
        d.established_with(ARC, true);
        assert_eq!(seen(&d.keyframe(ARC)), (None, vec![]), "tried again");
        asked.one();
        // Another one that is still there has them anyway.
        d.established_with(OTHER, true);
        d.away(&ARC);
        assert_eq!(d.kept_pictures_for(), None);
    }

    #[test]
    fn one_that_didnt_work_there_stays_text_for_the_session() {
        let (mut d, asked) = display();
        d.established_with(OTHER, true);
        d.show_from(surface(CAT), Origin::Elsewhere, &[ARC, OTHER]).unwrap();
        asked.one().done(Ok(png(30)));
        let both = d.tick();
        assert_eq!(both.len(), 2);
        let pic = seen(&both[0].1).0.unwrap();
        assert_eq!(seen(&d.picture_bad(ARC, pic)), (None, vec!["A cat".to_string()]));
        assert!(d.picture(&ARC, pic).is_none());
        assert!(d.picture(&OTHER, pic).is_some(), "only there");
        // The next show of the same picture too, until a new session.
        d.show_from(surface(CAT), Origin::Elsewhere, &[ARC]).unwrap();
        asked.one().done(Ok(png(30)));
        let next: HashMap<_, _> = d.tick().into_iter().collect();
        assert_eq!(seen(&next[&ARC]), (None, vec!["A cat".to_string()]));
        d.established_with(ARC, true);
        assert_eq!(seen(&d.keyframe(ARC)).0, Some(pic));
    }

    #[test]
    fn an_arc_without_pictures_gets_words_and_loads_nothing() {
        let (mut d, asked) = display();
        d.established(ARC);
        assert_eq!(seen(&d.show_from(surface(CAT), Origin::Elsewhere, &[ARC]).unwrap()[0].1).1, ["A cat"]);
        assert!(asked.take().is_empty());
        // Nor does a host that can't load any.
        let mut d = Display::new(None);
        d.established_with(ARC, true);
        assert_eq!(seen(&d.show_from(surface(CAT), Origin::Elsewhere, &[ARC]).unwrap()[0].1).1, ["A cat"]);
        assert!(!d.loading());
    }

    /// A file for the tests that open a display more than once.
    fn kept(name: &str) -> (std::path::PathBuf, std::path::PathBuf) {
        let dir = std::env::temp_dir().join(format!("arc-display-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("surface.json");
        (dir, file)
    }

    fn open(file: &std::path::Path, asked: &Asked) -> Display {
        let mut d = Display::new(Some(file.to_path_buf()));
        d.set_loader(Box::new(asked.clone()));
        d.established_with(ARC, true);
        d
    }

    /// Where a surface is from comes with it. Read back, it is from elsewhere.
    #[test]
    fn only_a_show_from_here_is_from_here() {
        let (dir, file) = kept("origin");
        let asked = Asked::default();
        let mut d = open(&file, &asked);
        d.show_from(surface("/a.png"), Origin::ThisComputer, &[ARC]).unwrap();
        assert_eq!(asked.one().origin(), Origin::ThisComputer);
        d.show_from(surface("/a.png"), Origin::Elsewhere, &[ARC]).unwrap();
        assert_eq!(asked.one().origin(), Origin::Elsewhere);
        d.show_from(surface("/a.png"), Origin::ThisComputer, &[ARC]).unwrap();
        asked.take();
        let mut again = open(&file, &asked);
        assert!(!again.keyframe(ARC).is_empty());
        assert_eq!(asked.one().origin(), Origin::Elsewhere);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Shown, with new data, and read back: an app's picture is its
    /// description, and nobody is asked for it.
    #[test]
    fn an_apps_screen_loads_nothing() {
        const DOG: &str = "https://example.com/dog.png";
        let words = || (None, vec!["A cat".to_string()]);
        let (dir, file) = kept("app");
        let asked = Asked::default();
        let mut d = open(&file, &asked);
        assert_eq!(seen(&d.show(surface(CAT), &[ARC]).unwrap()[0].1), words());
        d.update(&surface(DOG)).unwrap().expect("the same components");
        assert_eq!(seen(&d.keyframe(ARC)), words());
        assert!(tick(&mut d).is_empty() && !d.loading());
        let mut again = open(&file, &asked);
        assert_eq!(seen(&again.keyframe(ARC)), words());
        assert!(asked.take().is_empty());

        // A file from before this was kept.
        std::fs::write(&file, serde_json::to_vec(&surface(CAT)).unwrap()).unwrap();
        assert_eq!(seen(&open(&file, &asked).keyframe(ARC)), words());
        assert!(asked.take().is_empty());

        // An app goes on with a chat's screen, with the same data or other.
        for next in [CAT, DOG] {
            d.show_from(surface(CAT), Origin::Elsewhere, &[ARC]).unwrap();
            asked.one().done(Ok(png(40)));
            let pic = seen(&tick(&mut d)).0.expect("the chat's picture");
            let sent = d.update(&surface(next)).unwrap().expect("the same components");
            assert_eq!(seen(&sent[0].1), words());
            assert!(d.picture(&ARC, pic).is_none());
            assert!(asked.take().is_empty());
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
