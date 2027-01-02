//! Email on the ARC (#AOS-5). On arcOS the mail is the desktop shell's: it
//! makes the screen (how many are unread, the newest by sender and subject)
//! and does what a press on it says. The compositor connects this service
//! with it, and only the released one. Here the screen is passed on to the
//! one ARC the person chose Email for, and the name of the pressed button
//! back. It isn't kept, logged or told to anyone else ([`crate::apps`]).

use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::Shutdown;
use std::os::unix::net::UnixStream;
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::Duration;

use app_host::host::{AppRef, Clock, Io};
use app_host::{Do, Phase, Press, Shown};
use serde_json::{json, Value};

/// The store's package, and its line on the phone.
pub const EMAIL: &str = "at-exponential-email";
pub const ABOUT: &str = "Shows senders and subjects on the ARC.";

/// How long the first screen may take.
const PATIENCE: Duration = Duration::from_secs(5);
/// How long the compositor may: it checks who asks.
#[cfg(target_os = "linux")]
const HELLO: Duration = Duration::from_secs(20);
/// A screen is far smaller.
const MAX_LINE: u64 = 64 * 1024;
const RETRY: &str = "retry";

/// Where the screen comes from, and whose Email counts.
#[derive(Clone)]
pub struct Door {
    /// The key the store signs with.
    pub key: Option<String>,
    pub open: Arc<dyn Fn() -> io::Result<UnixStream> + Send + Sync>,
}

/// This computer's, when its desktop is arcOS.
#[cfg(target_os = "linux")]
pub fn door() -> Option<Door> {
    let arcos = std::env::var("XDG_CURRENT_DESKTOP").is_ok_and(|d| d.split(':').any(|d| d == "Exponential"));
    let open = || {
        let mut desktop = ede_protocol::Client::connect_env_waiting(HELLO).map_err(io::Error::other)?;
        desktop.open_email_screen().map(UnixStream::from).map_err(io::Error::other)
    };
    arcos.then(|| Door { key: app_host::store::pinned_pubkey().map(Into::into), open: Arc::new(open) })
}

#[cfg(not(target_os = "linux"))]
pub fn door() -> Option<Door> {
    None
}

#[derive(Default)]
struct Came {
    screen: Option<Vec<Value>>,
    /// Back leads to another page.
    inner: bool,
    over: bool,
}

#[derive(Default)]
struct Shared {
    came: Mutex<Came>,
    first: Condvar,
}

impl Shared {
    fn came(&self) -> MutexGuard<'_, Came> {
        self.came.lock().unwrap_or_else(|p| p.into_inner())
    }

    fn change(&self, change: impl FnOnce(&mut Came)) {
        change(&mut self.came());
        self.first.notify_all();
    }
}

/// The connection to the shell: over when this is dropped.
struct Link {
    stream: UnixStream,
    shared: Arc<Shared>,
}

impl Drop for Link {
    fn drop(&mut self) {
        let _ = self.stream.shutdown(Shutdown::Both);
    }
}

/// Email on one ARC.
pub struct Mail {
    app: AppRef,
    door: Door,
    /// Something came: [`Shown::messages`] has it.
    wake: Arc<dyn Fn() + Send + Sync>,
    link: Option<Link>,
    loading: bool,
}

impl Mail {
    pub fn new(app: AppRef, door: Door, wake: Arc<dyn Fn() + Send + Sync>) -> (Mail, Do) {
        (Mail { app, door, wake, link: None, loading: true }, Do::Load)
    }

    fn connect(&self) -> io::Result<Link> {
        let stream = (self.door.open)()?;
        stream.set_write_timeout(Some(PATIENCE))?;
        let (from, shared) = (stream.try_clone()?, Arc::<Shared>::default());
        let (to, wake) = (shared.clone(), self.wake.clone());
        let link = Link { stream, shared };
        std::thread::Builder::new().name("arc-mail".into()).spawn(move || {
            let mut from = BufReader::new(from);
            let mut next = || {
                let mut line = Vec::new();
                from.by_ref().take(MAX_LINE).read_until(b'\n', &mut line).ok().filter(|_| line.ends_with(b"\n"))?;
                let mut said: Value = serde_json::from_slice(&line).ok()?;
                let Value::Array(screen) = said["messages"].take() else { return None };
                Some((screen, said["inner"] == true))
            };
            while let Some((screen, inner)) = next() {
                to.change(|c| (c.screen, c.inner) = (Some(screen), inner));
                wake();
            }
            to.change(|c| (c.screen, c.over) = (None, true));
            wake();
        })?;
        let came = link.shared.came();
        let (came, _) = link.shared.first.wait_timeout_while(came, PATIENCE, |c| c.screen.is_none() && !c.over).unwrap_or_else(|p| p.into_inner());
        if came.screen.is_none() {
            return Err(io::ErrorKind::TimedOut.into());
        }
        drop(came);
        Ok(link)
    }

    fn say(&mut self, what: Value) {
        if let Some(link) = &self.link {
            if (&link.stream).write_all(format!("{what}\n").as_bytes()).is_err() {
                self.link = None;
            }
        }
    }

    fn off(&self) -> bool {
        self.link.as_ref().is_none_or(|l| l.shared.came().over)
    }
}

impl Shown for Mail {
    fn app(&self) -> &AppRef {
        &self.app
    }

    fn phase(&self) -> Phase {
        match () {
            _ if self.loading => Phase::Loading,
            _ if self.off() => Phase::Offline,
            _ => Phase::Ready,
        }
    }

    fn press(&mut self, _: &dyn Clock, press: Press) -> Option<Do> {
        let Press::Event(name) = press else { return None };
        if self.off() {
            self.loading = name == RETRY;
            return self.loading.then_some(Do::Load);
        }
        self.say(json!({ "press": name }));
        None
    }

    fn back(&mut self) -> Option<Do> {
        let inner = self.link.as_ref().is_some_and(|l| {
            let mut came = l.shared.came();
            // The page the ARC left isn't shown again until the next one is here.
            came.inner && came.screen.take().is_some()
        });
        if !inner {
            return Some(Do::Close);
        }
        self.say(json!({ "back": true }));
        None
    }

    fn perform(&mut self, _: &dyn Io, _: &dyn Clock, _: Do) -> Option<Do> {
        self.link = None;
        self.link = self.connect().inspect_err(|e| log::info!("arc: no screen of Email from this computer: {e}")).ok();
        self.loading = false;
        None
    }

    /// Empty = the next page is on its way.
    fn messages(&mut self) -> Vec<Value> {
        if self.loading {
            return page(&[json!({ "id": "title", "component": "Text", "variant": "title", "align": "center", "text": "Loading…" })]);
        }
        match &self.link {
            Some(link) if !link.shared.came().over => link.shared.came().screen.clone().unwrap_or_default(),
            _ => page(&[
                json!({ "id": "title", "component": "Text", "variant": "title", "align": "center", "tone": "warning", "text": "Not connected to your computer" }),
                json!({ "id": RETRY, "component": "Button", "variant": "secondary", "label": "Try again", "on": { "press": { "event": { "name": RETRY } } } }),
            ]),
        }
    }
}

fn page(parts: &[Value]) -> Vec<Value> {
    let ids: Vec<&Value> = parts.iter().map(|p| &p["id"]).collect();
    let mut all = vec![json!({ "id": "root", "component": "Stack", "gap": "sm", "align": "center", "justify": "center", "children": ids })];
    all.extend_from_slice(parts);
    vec![json!({ "version": "1.0", "updateComponents": { "surfaceId": "app", "components": all } })]
}
