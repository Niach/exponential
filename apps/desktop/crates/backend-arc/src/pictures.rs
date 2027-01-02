//! Loads the ARC's pictures (amendments 34, #ARC-134). What a screen names is
//! not trusted: it may come from a chat, and an agent may have been
//! talked into it. The rules:
//!
//! - **A file** only on a screen drawn by the tool of an agent on this very
//!   computer ([`Origin::ThisComputer`]): a full local path, no network share.
//!   Only a regular file, checked on the opened handle, at most 10 MB.
//! - **`https`** for every screen but an app's, as [`arc_pictures`] says: only
//!   public addresses, at most 10 MB, and 10 s for everything. For a screen from
//!   a chat ([`Origin::Elsewhere`]) only when switched on ([`Setting`]): else
//!   nobody is asked, and it shows the descriptions.
//! - **Nothing** for an app's screen ([`Origin::App`]): it shows the
//!   descriptions, and nobody is asked here.
//! - Nothing else: no `http`, `file`, `data` or anything relative.
//!
//! Whatever goes wrong is one and the same [`NoPicture`]: "missing", "not
//! allowed" and "not a picture" look alike, also in the log, which names at
//! most the host. What the bytes are is [`arc_display::prepare`]'s to check.

use std::fs::File;
use std::io::Read;
use std::path::{Component, Path};

use arc_display::prepare::MAX_FILE;
use arc_display::{Limits, NoPicture, Origin};
use arc_pictures::choice::{Choice, Kept};
use arc_pictures::{Switch, Web, Workers};

use crate::store::Store;

/// The setting's file in the store.
pub const FILE: &str = "pictures.json";
/// Loads at the same time. A share that hangs holds up only its own.
const WORKERS: usize = 3;

/// The loader of [`crate::worker`]. `chats` = [`Setting::switch`].
pub fn start(chats: Switch) -> std::io::Result<Workers> {
    let web = Web::new(MAX_FILE);
    Workers::start(WORKERS, Limits::COMPUTER, move |load| {
        let stop = || load.expired() || !may_ask(load.origin(), &chats);
        fetch(load.src(), load.origin(), &chats, |src| web.get(src, load.until(), &stop))
    })
}

/// Whether a screen from `origin` may ask the web at all.
fn may_ask(origin: Origin, chats: &Switch) -> bool {
    match origin {
        Origin::ThisComputer => true,
        Origin::Elsewhere => chats.on(),
        Origin::App => false,
    }
}

/// The bytes `src` names for a screen from `origin`. `web` asks for them.
fn fetch(src: &str, origin: Origin, chats: &Switch, web: impl FnOnce(&str) -> Result<Vec<u8>, NoPicture>) -> Result<Vec<u8>, NoPicture> {
    if !may_ask(origin, chats) {
        log::debug!("arc: a picture was not loaded: not for this screen");
        return Err(NoPicture);
    }
    if let Some(host) = arc_pictures::host(src) {
        return web(src).inspect_err(|_| log::info!("arc: a picture from {host} was not loaded"));
    }
    match origin {
        Origin::ThisComputer => read_file(src),
        Origin::Elsewhere | Origin::App => Err(NoPicture),
    }
    .inspect_err(|_| log::info!("arc: a picture was not loaded"))
}

/// "Load pictures from the web" (amendments 39): the person's choice for
/// screens from a chat, made on a phone and kept here ([`FILE`]) for one
/// Exponential account. Never told = off.
pub struct Setting {
    store: Store,
    switch: Switch,
    account: Option<String>,
    kept: Kept,
}

#[derive(Debug, Default, serde::Serialize, serde::Deserialize)]
struct Stored {
    /// The signed-in person's user id then.
    account: Option<String>,
    on: bool,
    at: u64,
    /// [`Kept::ahead`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    ahead: Option<(bool, u64)>,
}

impl Setting {
    /// `accounts` = who is signed in on this computer now.
    pub fn load(store: Store, accounts: &[String]) -> Self {
        let stored: Option<Stored> = std::fs::read(store.file(FILE)).ok().and_then(|b| serde_json::from_slice(&b).ok());
        let mut setting = Setting {
            store,
            switch: Switch::default(),
            account: stored.as_ref().and_then(|s| s.account.clone()),
            kept: stored.map_or(Kept::default(), |s| Kept {
                choice: Some(Choice { on: s.on, at: s.at }),
                ahead: s.ahead.map(|(on, at)| Choice { on, at }),
            }),
        };
        setting.signed_in(accounts);
        setting.switch.set(setting.on());
        setting
    }

    pub fn switch(&self) -> Switch {
        self.switch.clone()
    }

    fn on(&self) -> bool {
        self.kept.choice.is_some_and(|c| c.on)
    }

    /// What the phones are told; `None` = never told here.
    pub fn choice(&self) -> Option<Choice> {
        self.kept.choice
    }

    /// `accounts` are signed in now, the one the ARC works with first. The
    /// choice stays as long as its own account is one of them; it isn't
    /// carried over to another one. `true` = it went.
    pub fn signed_in(&mut self, accounts: &[String]) -> bool {
        let chosen = self.account.as_ref().filter(|a| self.kept.choice.is_some() && accounts.contains(a));
        let account = chosen.or(accounts.first()).cloned();
        if account == self.account {
            return false;
        }
        // The first one to sign in takes over what was chosen before.
        let gone = self.account.is_some() && self.kept.choice.is_some();
        if gone {
            self.kept = Kept::default();
            self.switch.set(false);
        }
        self.account = account;
        self.save();
        gone
    }

    /// `pictures.web {on, at}` from a phone; `true` = taken.
    pub fn choose(&mut self, choice: Choice, now: u64) -> bool {
        if !self.kept.take(choice, now) {
            return false;
        }
        self.switch.set(self.on());
        self.save();
        true
    }

    fn save(&self) {
        let forget = || match std::fs::remove_file(self.store.file(FILE)) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => log::warn!("arc: the setting for pictures is still there: {e}"),
            _ => {}
        };
        let Some(Choice { on, at }) = self.kept.choice else { return forget() };
        let (account, ahead) = (self.account.clone(), self.kept.ahead.map(|c| (c.on, c.at)));
        if let Err(e) = self.store.save_pictures(&serde_json::json!(Stored { account, on, at, ahead })) {
            log::warn!("arc: the setting for pictures was not kept: {e}");
            // Off after a restart, whatever it was.
            forget();
        }
    }
}

// ---- files ----

/// A full path on a disk of this computer: no share, no device.
fn local(src: &str) -> Option<&Path> {
    // `//server/share` and `\\server\share`, `\\.\pipe\x`, `\\?\UNC\…`.
    let shared = |c: char| c == '/' || c == '\\';
    if src.contains('\0') || src.chars().take(2).filter(|c| shared(*c)).count() == 2 {
        return None;
    }
    let path = Path::new(src);
    let disk = match path.components().next()? {
        Component::Prefix(p) => matches!(p.kind(), std::path::Prefix::Disk(_)),
        Component::RootDir => cfg!(unix),
        _ => false,
    };
    (disk && path.is_absolute()).then_some(path)
}

fn read_file(src: &str) -> Result<Vec<u8>, NoPicture> {
    let path = local(src).ok_or(NoPicture)?;
    // Looked at first, so a pipe or a device is not even opened, and again
    // once it is open: only that counts.
    if !path.metadata().map_err(|_| NoPicture)?.is_file() {
        return Err(NoPicture);
    }
    let file = open(path).map_err(|_| NoPicture)?;
    let meta = file.metadata().map_err(|_| NoPicture)?;
    if !meta.is_file() || meta.len() > MAX_FILE as u64 {
        return Err(NoPicture);
    }
    let mut bytes = Vec::new();
    // What the length said before doesn't count.
    file.take(MAX_FILE as u64 + 1).read_to_end(&mut bytes).map_err(|_| NoPicture)?;
    if bytes.len() > MAX_FILE {
        return Err(NoPicture);
    }
    Ok(bytes)
}

fn open(path: &Path) -> std::io::Result<File> {
    let mut how = File::options();
    how.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        // Never waits for a pipe's other end, never takes a terminal.
        how.custom_flags(libc::O_NONBLOCK | libc::O_NOCTTY);
    }
    how.open(path)
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use super::*;

    fn switched(on: bool) -> Switch {
        let switch = Switch::default();
        switch.set(on);
        switch
    }

    /// No request for a chat's screen unless it is switched on, and none for an
    /// app's ever. The drawing tool here needs no switch.
    #[test]
    fn a_chats_pictures_only_when_switched_on() {
        let url = "https://example.com/a.png";
        for (origin, on, asks) in [
            (Origin::Elsewhere, false, false),
            (Origin::Elsewhere, true, true),
            (Origin::ThisComputer, false, true),
            (Origin::ThisComputer, true, true),
            (Origin::App, false, false),
            (Origin::App, true, false),
        ] {
            let mut asked = Vec::new();
            let got = fetch(url, origin, &switched(on), |src| {
                asked.push(src.to_string());
                Ok(b"x".to_vec())
            });
            assert_eq!((got.is_ok(), asked.len()), (asks, usize::from(asks)), "{origin:?} {on}");
        }
        assert!(!Switch::default().on());
    }

    #[test]
    fn the_choice_is_kept_for_one_account() {
        let dir = dir("setting");
        let ids = |who: &[&str]| who.iter().map(|w| w.to_string()).collect::<Vec<_>>();
        let load = |who: &[&str]| Setting::load(Store::new(dir.clone()), &ids(who));
        let (on, off) = (|at| Choice { on: true, at }, |at| Choice { on: false, at });
        let mut s = load(&[]);
        let switch = s.switch();
        assert!(!switch.on() && s.choice().is_none(), "never told");
        assert!(!dir.join(FILE).exists());
        assert!(s.choose(on(100), 1000) && switch.on());
        assert!(load(&[]).switch().on(), "after a restart");
        assert!(!s.signed_in(&ids(&["me"])) && switch.on(), "the first to sign in takes it over");
        assert!(load(&["me"]).switch().on());
        assert!(s.choose(off(200), 1000) && !switch.on());
        assert_eq!(load(&["me"]).choice(), Some(off(200)));
        assert!(s.choose(on(300), 1000));

        // A second account, also one that comes first now, changes nothing.
        for both in [["me", "you"], ["you", "me"]] {
            assert!(!s.signed_in(&ids(&both)) && switch.on());
            assert_eq!(load(&both).choice(), Some(on(300)));
        }

        // Another account, or none any more, also while it didn't run.
        for now in [&["you"][..], &[]] {
            std::fs::create_dir_all(&dir).unwrap();
            let mut s = load(&["me"]);
            s.choose(on(400), 1000);
            assert_eq!(load(now).choice(), None);
            let mut s = load(&["me"]);
            assert!(s.choose(on(400), 1000));
            let switch = s.switch();
            assert!(s.signed_in(&ids(now)) && !switch.on() && s.choice().is_none());
            assert!(!dir.join(FILE).exists());
        }
        // A file nobody can read is "never told".
        std::fs::write(dir.join(FILE), b"{\"on\":1}").unwrap();
        assert!(!load(&[]).switch().on());
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn dir(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("arc-pictures-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn a_file_only_for_a_screen_drawn_here() {
        let dir = dir("files");
        let file = dir.join("a.png");
        std::fs::write(&file, b"bytes").unwrap();
        let src = file.to_str().unwrap();
        let get = |src: &str, origin| fetch(src, origin, &switched(true), |_| panic!("no web address"));
        assert_eq!(get(src, Origin::ThisComputer).unwrap(), b"bytes");
        assert_eq!(get(src, Origin::Elsewhere), Err(NoPicture));
        assert_eq!(get(src, Origin::App), Err(NoPicture));
        // Missing, no regular file, too large: all the same.
        assert_eq!(get(dir.join("b.png").to_str().unwrap(), Origin::ThisComputer), Err(NoPicture));
        assert_eq!(get(dir.to_str().unwrap(), Origin::ThisComputer), Err(NoPicture));
        let large = dir.join("large");
        File::create(&large).unwrap().set_len(MAX_FILE as u64 + 1).unwrap();
        assert_eq!(get(large.to_str().unwrap(), Origin::ThisComputer), Err(NoPicture));
        assert_eq!(get(&format!("file://{src}"), Origin::ThisComputer), Err(NoPicture));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn no_shares_and_nothing_relative() {
        for bad in [
            "//server/share/a.png", r"\\server\share\a.png", r"\\.\pipe\a", r"\\?\UNC\server\share\a.png", r"\\?\C:\a.png",
            "a.png", "./a.png", "../a.png", "~/a.png", "", "/a\0.png", "C:a.png",
        ] {
            assert!(local(bad).is_none(), "{bad}");
        }
        assert_eq!(local("/tmp/a.png").is_some(), cfg!(unix));
        assert_eq!(local(r"C:\a.png").is_some(), cfg!(windows));
    }

    /// Nothing that isn't a regular file, and none of them holds it up.
    #[cfg(unix)]
    #[test]
    fn no_devices_pipes_or_sockets() {
        let dir = dir("special");
        let pipe = dir.join("pipe");
        let name = std::ffi::CString::new(pipe.to_str().unwrap()).unwrap();
        assert_eq!(unsafe { libc::mkfifo(name.as_ptr(), 0o600) }, 0);
        let link = dir.join("link");
        std::os::unix::fs::symlink(&pipe, &link).unwrap();
        let _socket = std::os::unix::net::UnixListener::bind(dir.join("socket")).unwrap();
        for special in [pipe.clone(), link, dir.join("socket"), "/dev/zero".into(), "/dev/tty".into()] {
            assert_eq!(read_file(special.to_str().unwrap()), Err(NoPicture), "{special:?}");
        }
        // Were it swapped for a pipe in between, opening it wouldn't wait.
        assert!(!open(&pipe).unwrap().metadata().unwrap().is_file());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The loader itself, with the display it works for.
    #[test]
    fn the_loader_answers_from_its_own_threads() {
        let dir = dir("loader");
        let file = dir.join("a.png");
        let png = {
            let picture = image::RgbImage::from_pixel(9, 9, image::Rgb([200, 10, 10]));
            let mut out = std::io::Cursor::new(Vec::new());
            picture.write_to(&mut out, image::ImageFormat::Png).unwrap();
            out.into_inner()
        };
        std::fs::write(&file, png).unwrap();
        let arc = [1; 32];
        let shown = |origin| {
            let surface = serde_json::from_value(serde_json::json!({ "version": "1.0", "root": {
                "id": "p", "component": "Image", "props": { "src": file.to_str().unwrap(), "alt": "Red" }, "style": { "width": 50, "height": 50 } } }));
            let mut d = arc_display::Display::new(None);
            d.set_loader(Box::new(start(Switch::default()).unwrap()));
            d.established_with(arc, true);
            d.show_from(surface.unwrap(), origin, &[arc]).unwrap();
            let begun = Instant::now();
            loop {
                if let Some((_, messages)) = d.tick().pop() {
                    let m = eui_micro::wire::decode(&messages[0]).unwrap();
                    return format!("{:?}", m.patches[0].ops);
                }
                assert!(begun.elapsed() < Duration::from_secs(9));
                std::thread::sleep(Duration::from_millis(10));
            }
        };
        assert!(shown(Origin::ThisComputer).contains("Image {"));
        assert!(shown(Origin::Elsewhere).contains("text: \"Red\""));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
