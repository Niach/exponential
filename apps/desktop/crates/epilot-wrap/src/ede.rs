//! App-wrappers.md 17.3: the real [`SpaceHost`] on eDE. The wrapped app
//! runs in a SERVICE space of its own (`create_space` with
//! [`ServiceOwner`]), not in an agent's: the space belongs to the wrapper
//! instance, keeps the app's profile across spaces and restarts (the
//! compositor's, by key), runs exactly the one app its first launch pins,
//! and exists only while `[spaces] wrappers` is above 0 (the default 0
//! refuses every service space: wrappers stay off until their consent
//! screen and store exist, #VAPP-354).
//!
//! A module of epilot-wrap, Linux only, not a crate of its own: it is the
//! one host the port's lifetime rules ([`crate::UiPort::idle_stop`],
//! [`crate::UiPort::report`], [`crate::ManagedApp`]) were written for, and
//! its only new dependency (ede-protocol, already a Linux dev-dependency)
//! stays off macOS and Windows, which have no spaces.
//!
//! - **The grant.** Every space grant of an instance is minted by the ROOT
//!   principal ([`Control`]; computer use may not) bound to the service:
//!   its key, label, the one launch it pins (argv, the pinned settings, the
//!   directory) and the package's `stop_grace`. Only that grant reaches
//!   the service's space and profile, and only that launch starts there.
//!   A compositor older than service spaces answers with a session's space:
//!   refused ([`ede_protocol::service_space_refused`]). The package's
//!   `argv[0]` must be an absolute path (the pin binds a file). Who holds
//!   that minting side for a real wrapper is not built yet (#EDE-373): in
//!   the tests it is a root token.
//! - **Lifetime is the runtime's.** The space is made at the first call
//!   (the port's lazy launch). A keeper thread renews the grant while the
//!   wrapper is wanted (a tree call within [`EdeOptions::idle`], or the
//!   person driving the space, [`idle`]); after that it ends the app
//!   through the port ([`crate::UiPort::idle_stop`]), which closes the
//!   space. The compositor has no idle timer: a grant that is not renewed
//!   lapses, and the compositor stops the app gracefully then.
//! - **Restart.** Nothing is pinned or held across a runtime's restart but
//!   the profile: the minted grant carries the rest. A space of the key
//!   that outlived the runtime is never adopted and never closed the hard
//!   way: a new runtime's grant (same session) asks its app to stop
//!   (`stop_app`, graceful), then launches; `wrapper busy` (the old space
//!   still closing in its app's grace) is "starting", retried with backoff.
//! - **Stop.** Through the compositor ([`ede_protocol::Request::StopApp`]):
//!   SIGTERM through the pidfd it kept from the spawn, the package's
//!   `stop_grace`, then SIGKILL; it answers how it went. This crate's own
//!   signalling (`Launched::signal`, the start-time check) is the test
//!   hosts' and is never used here (`signal: false`); `started` comes from
//!   the compositor's `Launched`, a reported fact.
//! - **Memory.** [`ManagedApp::memory_current`] reads the space's
//!   `memory_current` (`list_spaces`, on request) for
//!   [`crate::UiPort::report`].
//! - **Uninstall.** [`uninstall`]: the space closed (the port stopped
//!   first), then the profile deleted by key (`system`).
//! - **Consent: a seam, not built.** The launch line (the complete argv)
//!   is to be shown through PR 288's prompt kinds
//!   ([`ede_protocol::prompt::SealedPrompt::Consent`], words:
//!   [`launch_question`]). Two things are missing, so nothing here asks
//!   anyone: the consent sheet and its store (#VAPP-354), and a principal
//!   that may open that prompt for the daemon (the compositor opens a
//!   `consent` prompt for the shell's root principal only). Every launch
//!   asks [`LaunchConsent`] first; [`NoConsentScreen`], the only real
//!   answer today, refuses.
//!
//! **The known hole.** An agent's shell runs as the same user and can READ
//! a wrapper's profile directory (its cookies and tokens) today: the
//! profile's 0700 keeps other users out, not the person's own processes.
//! Wrapper profiles are out of agents' reach only once agent sessions are
//! sandboxed (#EDE-145); that is a condition before any wrapper runs on a
//! real login. Nothing here pretends otherwise.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, Instant};

use ede_protocol::{prompt::Consent, Client, ErrorCode, ServiceGrant, ServiceOwner, ServicePin, SessionId, SpaceControl, SpaceId, StopOutcome, Token, WRAPPER_BUSY, WRAPPER_RUNS};
use eengine_provider::body::UiApp;
use epilot_tree::{atspi::AtspiBackend, ActOutcome, Action, AppInfo, EventStream, Fields, Guard, Located, NodeRef, Scope, Snapshot, Table, TreeBackend, TreeError};

use crate::{Launched, ManagedApp, SpaceHost, SpaceWindow, SpaceWindows, Stopped, UiPort};

/// The person's side of the control plane the runtime holds (the ROOT
/// principal's: only it binds a grant to a service, app-wrappers.md 17.1):
/// what mints the space grant, what connects with one, and the uninstall.
pub trait Control: Send + Sync {
    /// A `[space]` grant for `session` bound to `service` (its key, label,
    /// pinned launch and stop grace), expiring at `expires_at` (unix ms).
    fn mint_service_grant(&self, session: &SessionId, service: &ServiceGrant, expires_at: i64) -> Result<Token, String>;
    /// A connection holding `token`.
    fn connect(&self, token: &Token) -> Result<Client, String>;
    /// `delete_service_profile` of `key`.
    fn delete_service_profile(&self, key: &str) -> Result<(), String>;
}

/// [`Control`] over a compositor's socket with a token that holds `system`.
pub struct SocketControl {
    pub socket: PathBuf,
    pub token: Token,
}

impl Control for SocketControl {
    fn mint_service_grant(&self, session: &SessionId, service: &ServiceGrant, expires_at: i64) -> Result<Token, String> {
        let mut root = Client::connect(&self.socket, self.token.clone()).map_err(|e| e.to_string())?;
        root.mint_service(session.clone(), service.clone(), Some(expires_at)).map(|g| g.token).map_err(|e| e.to_string())
    }

    fn connect(&self, token: &Token) -> Result<Client, String> {
        Client::connect(&self.socket, token.clone()).map_err(|e| e.to_string())
    }

    fn delete_service_profile(&self, key: &str) -> Result<(), String> {
        let mut root = Client::connect(&self.socket, self.token.clone()).map_err(|e| e.to_string())?;
        root.delete_service_profile(key).map_err(|e| e.to_string())
    }
}

/// Whether the person allowed this wrapper to launch exactly `argv`
/// (the consent sheet's `launch` line). Asked before every launch.
pub trait LaunchConsent: Send + Sync {
    fn allowed(&self, key: &str, label: &str, argv: &[String]) -> Result<(), String>;
}

/// The consent answer that exists today: none. Refuses every launch and
/// says what is missing.
pub struct NoConsentScreen;

impl LaunchConsent for NoConsentScreen {
    fn allowed(&self, _: &str, _: &str, _: &[String]) -> Result<(), String> {
        Err("no consent for this launch: the consent sheet does not exist yet (#VAPP-354), and only the shell may open eDE's consent prompt".into())
    }
}

/// The launch line as PR 288's consent prompt would ask it: the app's
/// name and its complete argv, each argument quoted.
pub fn launch_question(label: &str, argv: &[String]) -> Consent {
    let line = argv.iter().map(|arg| format!("{arg:?}")).collect::<Vec<_>>().join(" ");
    Consent::new(format!("Let the {label} wrapper start an app?"), format!("It starts, in a space of its own, and reads its windows: {line}"))
}

/// The runtime's lifetime settings for one instance.
#[derive(Clone, Debug)]
pub struct EdeOptions {
    /// The wrapper is wanted while a tree call came within this long.
    pub idle: Duration,
    /// Each space grant's life; renewed at a third of it.
    pub grant_life: Duration,
}

impl Default for EdeOptions {
    fn default() -> Self {
        Self { idle: Duration::from_secs(5 * 60), grant_life: Duration::from_secs(5 * 60) }
    }
}

/// The session a service's space grant names: derived from the key, one
/// per instance (a session has one space).
pub fn service_session(key: &str) -> SessionId {
    use sha2::Digest;
    // Stable across builds and restarts (a space that outlived the daemon
    // is found again): the key's sha256, its first 16 bytes.
    let hex: String = sha2::Sha256::digest(key.as_bytes()).iter().take(16).map(|b| format!("{b:02x}")).collect();
    SessionId::new(format!("wrapper-{hex}")).expect("a valid session id")
}

fn now_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64)
}

/// One live space and the connection holding its current grant.
struct Live {
    client: Mutex<Client>,
    space: SpaceId,
    /// Set when the space is closed: the keeper ends.
    closed: Arc<AtomicBool>,
}

struct Shared {
    control: Arc<dyn Control>,
    session: SessionId,
    owner: ServiceOwner,
    options: EdeOptions,
    /// The last tree call.
    last_use: Mutex<Instant>,
    live: Mutex<Option<Arc<Live>>>,
    /// The port, for the idle stop.
    port: Mutex<Weak<UiPort>>,
    /// The last launch as the compositor answered it: (pid, start time).
    launched: Mutex<Option<(u32, Option<u64>)>>,
    /// What every grant of this instance is bound to (its launch pinned):
    /// set at the first launch, the same for each renewal.
    service: Mutex<Option<ServiceGrant>>,
    /// How the app an earlier runtime left in the space was stopped, when
    /// a launch found one (the restart rule).
    restarted: Mutex<Option<StopOutcome>>,
}

impl Shared {
    fn touch(&self) {
        *self.last_use.lock().unwrap_or_else(|p| p.into_inner()) = Instant::now();
    }

    fn wanted(&self) -> bool {
        self.last_use.lock().unwrap_or_else(|p| p.into_inner()).elapsed() < self.options.idle
    }

    fn mint(&self) -> Result<Token, String> {
        let service = self.service.lock().unwrap_or_else(|p| p.into_inner()).clone().ok_or("no launch was pinned yet")?;
        let expires = now_ms() + self.options.grant_life.as_millis() as i64;
        self.control.mint_service_grant(&self.session, &service, expires)
    }
}

/// #494 review 8: the person driving the wrapper's space (a Take over, to
/// sign in) is a use: the idle stop never ends the app under their hands.
pub fn idle(last_use: Duration, idle: Duration, control: Option<SpaceControl>) -> bool {
    last_use >= idle && control != Some(SpaceControl::Person)
}

/// The real host: one wrapper instance's service space on eDE.
pub struct EdeSpaceHost {
    shared: Arc<Shared>,
    consent: Arc<dyn LaunchConsent>,
    /// Where the app starts (`None` = the compositor's default, the home).
    cwd: Option<String>,
}

impl EdeSpaceHost {
    /// The host of service `key` (the runtime's
    /// `wrapper:<package id>@<hash>/<instance>`), shown as `label`.
    pub fn new(control: Arc<dyn Control>, consent: Arc<dyn LaunchConsent>, key: &str, label: &str, options: EdeOptions) -> Self {
        let shared = Shared {
            control,
            session: service_session(key),
            owner: ServiceOwner { key: key.into(), label: label.into() },
            options,
            last_use: Mutex::new(Instant::now()),
            live: Mutex::new(None),
            port: Mutex::new(Weak::new()),
            launched: Mutex::new(None),
            service: Mutex::new(None),
            restarted: Mutex::new(None),
        };
        Self { shared: Arc::new(shared), consent, cwd: None }
    }

    /// The app starts in `cwd` (a fixture's directory in a test).
    pub fn with_cwd(mut self, cwd: impl Into<String>) -> Self {
        self.cwd = Some(cwd.into());
        self
    }

    /// The port whose app this host runs: its idle stop is this host's.
    pub fn attach(&self, port: &Arc<UiPort>) {
        *self.shared.port.lock().unwrap_or_else(|p| p.into_inner()) = Arc::downgrade(port);
    }

    /// The space now, if one lives.
    pub fn space(&self) -> Option<SpaceId> {
        self.shared.live.lock().unwrap_or_else(|p| p.into_inner()).as_ref().map(|l| l.space.clone())
    }

    /// The last launch: the app's pid and its start time as the
    /// compositor read it right after the spawn.
    pub fn launched(&self) -> Option<(u32, Option<u64>)> {
        *self.shared.launched.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// How the last launch stopped the app an earlier runtime had left
    /// running in the space (`None` = it found none).
    pub fn restarted(&self) -> Option<StopOutcome> {
        *self.shared.restarted.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// The session its grants name.
    pub fn session(&self) -> &SessionId {
        &self.shared.session
    }

    fn connect_fresh(&self) -> Result<Client, String> {
        let token = self.shared.mint()?;
        self.shared.control.connect(&token)
    }

    /// App-wrappers.md 17.3, the restart rule: the service's space for
    /// this launch. A space of the key that outlived an earlier runtime
    /// (this session's, so the new grant reaches it) is never adopted and
    /// never closed the hard way: its app gets a graceful `stop_app`
    /// first. `wrapper busy` (an earlier space still closing, its app in
    /// its grace) is "starting": retried with backoff until `deadline`.
    fn service_space(&self, client: &mut Client, app: &UiApp, deadline: Instant) -> Result<ede_protocol::SpaceInfo, String> {
        let mut wait = Duration::from_millis(200);
        loop {
            match client.create_service_space(app.width as i32, app.height as i32, self.shared.owner.clone()) {
                Ok(space) => return Ok(space),
                Err(ede_protocol::Error::Failed(f)) if f.code == ErrorCode::Conflict && f.message.starts_with(WRAPPER_BUSY) && Instant::now() + wait < deadline => {
                    eprintln!("epilot-wrap: {}: starting (an earlier space of it is still closing)", self.shared.owner.label);
                    std::thread::sleep(wait);
                    wait = (wait * 2).min(Duration::from_secs(2));
                }
                Err(e) => return Err(e.to_string()),
            }
        }
    }
}

/// Renews the grant while the wrapper is wanted; once it is not, ends the
/// app through the port (which closes the space), or lets the grant lapse.
fn keeper(shared: Arc<Shared>, live: Arc<Live>) {
    let step = (shared.options.grant_life / 3).max(Duration::from_millis(100));
    let tick = Duration::from_millis(100).min(step);
    let mut renewed = Instant::now();
    while !live.closed.load(Ordering::SeqCst) {
        std::thread::sleep(tick);
        if live.closed.load(Ordering::SeqCst) {
            return;
        }
        // Who drives the space: asked only once the wrapper looks idle.
        let driven = || live.client.lock().unwrap_or_else(|p| p.into_inner()).spaces().ok().and_then(|spaces| spaces.into_iter().find(|s| s.id == live.space)).map(|s| s.control);
        let since = shared.last_use.lock().unwrap_or_else(|p| p.into_inner()).elapsed();
        if since >= shared.options.idle && !idle(since, shared.options.idle, driven()) {
            // The person drives it: as good as a use.
            shared.touch();
        } else if since >= shared.options.idle {
            // The idle stop: the port ends the app gracefully, then the
            // host's stop closes the space (which sets `closed`).
            let port = shared.port.lock().unwrap_or_else(|p| p.into_inner()).upgrade();
            match port {
                Some(port) => {
                    let how = port.idle_stop();
                    eprintln!("epilot-wrap: {} idle: stopped ({how:?})", shared.owner.label);
                }
                None => live.closed.store(true, Ordering::SeqCst),
            }
            return;
        }
        if renewed.elapsed() >= step {
            let renewal = shared.mint().and_then(|token| shared.control.connect(&token));
            match renewal {
                Ok(client) => {
                    *live.client.lock().unwrap_or_else(|p| p.into_inner()) = client;
                    renewed = Instant::now();
                }
                Err(e) => eprintln!("epilot-wrap: {}: the space grant was not renewed: {e}", shared.owner.label),
            }
        }
    }
}

/// A tree call is a use: it keeps the wrapper wanted.
struct Touching {
    inner: AtspiBackend,
    shared: Arc<Shared>,
}

impl Touching {
    fn used(&self) -> &AtspiBackend {
        self.shared.touch();
        &self.inner
    }
}

impl TreeBackend for Touching {
    fn apps(&self) -> Result<Vec<AppInfo>, TreeError> {
        self.used().apps()
    }
    fn snapshot(&self, scope: &Scope, max_depth: u32) -> Result<Snapshot, TreeError> {
        self.used().snapshot(scope, max_depth)
    }
    fn snapshot_fields(&self, scope: &Scope, max_depth: u32, fields: Fields) -> Result<Snapshot, TreeError> {
        self.used().snapshot_fields(scope, max_depth, fields)
    }
    fn act(&self, node: &NodeRef, action: &Action) -> Result<ActOutcome, TreeError> {
        self.used().act(node, action)
    }
    fn table(&self, node: &NodeRef) -> Result<Table, TreeError> {
        self.used().table(node)
    }
    fn focus(&self) -> Result<Option<NodeRef>, TreeError> {
        self.used().focus()
    }
    fn events(&self, app: &NodeRef) -> Result<EventStream, TreeError> {
        self.used().events(app)
    }
    fn locate(&self, node: &NodeRef) -> Result<Located, TreeError> {
        self.used().locate(node)
    }
}

/// The app as the compositor holds it.
struct Held {
    live: Arc<Live>,
}

impl ManagedApp for Held {
    fn terminate(&self, grace: Duration) -> Stopped {
        let asked = Instant::now();
        let grace_ms = grace.as_millis().min(u32::MAX as u128) as u32;
        match self.live.client.lock().unwrap_or_else(|p| p.into_inner()).stop_app(grace_ms) {
            Ok(StopOutcome::Graceful) => Stopped::Graceful { after: asked.elapsed() },
            Ok(StopOutcome::Forced) => Stopped::Forced { grace },
            Ok(StopOutcome::AlreadyEnded) => Stopped::AlreadyEnded,
            Err(e) => {
                eprintln!("epilot-wrap: stop_app failed: {e}");
                Stopped::NotAsked
            }
        }
    }

    fn memory_current(&self) -> Option<u64> {
        let spaces = self.live.client.lock().unwrap_or_else(|p| p.into_inner()).spaces().ok()?;
        spaces.into_iter().find(|s| s.id == self.live.space)?.memory_current
    }
}

impl SpaceHost for EdeSpaceHost {
    fn launch(&self, app: &UiApp, env: &BTreeMap<String, String>) -> Result<Launched, String> {
        // The pin binds a file: a bare name would be looked up on PATH at the
        // launch (app-wrappers.md 17.1); refused before anything is minted.
        if !app.argv.first().is_some_and(|program| std::path::Path::new(program).is_absolute()) {
            return Err(format!("{}: the package's argv[0] must be an absolute path for eDE (app-wrappers.md 17.1)", self.shared.owner.label));
        }
        self.consent.allowed(&self.shared.owner.key, &self.shared.owner.label, &app.argv)?;
        self.shared.touch();
        // The grant pins exactly this launch (app-wrappers.md 17.1).
        let pinned = ServicePin { argv: app.argv.clone(), env: env.clone(), cwd: self.cwd.clone() };
        let grace_ms = app.stop_grace.as_millis().min(u32::MAX as u128) as u32;
        *self.shared.service.lock().unwrap_or_else(|p| p.into_inner()) = Some(ServiceGrant { key: self.shared.owner.key.clone(), label: self.shared.owner.label.clone(), pin: pinned, stop_grace_ms: grace_ms });
        let mut client = self.connect_fresh()?;
        // Within the longest a closing space's app may take, and a margin.
        let deadline = Instant::now() + Duration::from_millis(ede_protocol::STOP_GRACE_MS.1 as u64) + Duration::from_secs(10);
        let space = self.service_space(&mut client, app, deadline)?;
        // Every close of a service space is the app's graceful stop first.
        let close = |client: &mut Client| {
            let _ = client.destroy_space(space.id.clone());
        };
        let launched = match client.launch_app(app.argv.clone(), env.clone(), self.cwd.clone()) {
            Ok(launched) => launched,
            // The restart rule: the app of an earlier runtime runs there. Not
            // adopted: stopped gracefully, then this launch.
            Err(ede_protocol::Error::Failed(f)) if f.code == ErrorCode::Conflict && f.message.starts_with(WRAPPER_RUNS) => {
                let how = client.stop_app(grace_ms);
                eprintln!("epilot-wrap: {}: an earlier runtime's app was stopped first ({how:?})", self.shared.owner.label);
                *self.shared.restarted.lock().unwrap_or_else(|p| p.into_inner()) = how.ok();
                match client.launch_app(app.argv.clone(), env.clone(), self.cwd.clone()) {
                    Ok(launched) => launched,
                    Err(e) => {
                        close(&mut client);
                        return Err(e.to_string());
                    }
                }
            }
            Err(e) => {
                close(&mut client);
                return Err(e.to_string());
            }
        };
        *self.shared.launched.lock().unwrap_or_else(|p| p.into_inner()) = Some((launched.pid, launched.started));
        // The space's bus comes with its first launch.
        let deadline = Instant::now() + Duration::from_secs(15);
        let access = loop {
            match client.space_accessibility() {
                Ok(access) => break access,
                Err(_) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(100)),
                Err(e) => {
                    let _ = client.stop_app(app.stop_grace.as_millis() as u32);
                    close(&mut client);
                    return Err(format!("the space's accessibility bus: {e}"));
                }
            }
        };
        let guard = Guard { identities: Vec::new(), pids: Vec::new(), processes: Some(access.processes.iter().map(|p| (p.pid, p.protected)).collect()) };
        let backend = match AtspiBackend::connect(&access.bus, guard) {
            Ok(backend) => backend,
            Err(e) => {
                let _ = client.stop_app(app.stop_grace.as_millis() as u32);
                close(&mut client);
                return Err(e.to_string());
            }
        };
        let live = Arc::new(Live { client: Mutex::new(client), space: space.id.clone(), closed: Arc::new(AtomicBool::new(false)) });
        *self.shared.live.lock().unwrap_or_else(|p| p.into_inner()) = Some(live.clone());
        {
            let (shared, live) = (self.shared.clone(), live.clone());
            // #494 review 12: no keeper, no app (it would run unrenewed and unstopped).
            if let Err(e) = std::thread::Builder::new().name("epilot-wrap-keeper".into()).spawn(move || keeper(shared, live)) {
                let live = self.shared.live.lock().unwrap_or_else(|p| p.into_inner()).take();
                if let Some(live) = live {
                    let mut client = live.client.lock().unwrap_or_else(|p| p.into_inner());
                    let _ = client.stop_app(grace_ms);
                    let _ = client.destroy_space(live.space.clone());
                }
                return Err(format!("the keeper thread: {e}"));
            }
        }
        let windows: SpaceWindows = {
            let live = live.clone();
            Arc::new(move || {
                let access = live.client.lock().unwrap_or_else(|p| p.into_inner()).space_accessibility().map_err(|e| e.to_string())?;
                Ok(access.windows.into_iter().map(|w| SpaceWindow { title: w.title, pid: w.pid }).collect())
            })
        };
        let stop = {
            let (shared, live) = (self.shared.clone(), live.clone());
            Box::new(move || {
                live.closed.store(true, Ordering::SeqCst);
                let _ = live.client.lock().unwrap_or_else(|p| p.into_inner()).destroy_space(live.space.clone());
                let mut current = shared.live.lock().unwrap_or_else(|p| p.into_inner());
                if current.as_ref().is_some_and(|l| Arc::ptr_eq(l, &live)) {
                    *current = None;
                }
            }) as Box<dyn FnOnce() + Send>
        };
        Ok(Launched {
            backend: Arc::new(Touching { inner: backend, shared: self.shared.clone() }),
            pid: Some(launched.pid),
            by_window_name: false,
            stop,
            // Never this crate's own signal: the compositor stops it by its pidfd.
            signal: false,
            started: launched.started,
            windows: Some(windows),
            managed: Some(Arc::new(Held { live })),
        })
    }
}

/// The wrapper's uninstall: its port stopped (the app ended gracefully,
/// the space closed), then its profile deleted by key. The compositor
/// refuses the delete while a space or an ending app holds the key.
pub fn uninstall(port: &UiPort, control: &dyn Control, key: &str) -> Result<Stopped, String> {
    let how = port.stop();
    control.delete_service_profile(key)?;
    Ok(how)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_session_is_the_keys_and_the_question_shows_the_whole_argv() {
        assert_eq!(service_session("wrapper:a@1/0"), service_session("wrapper:a@1/0"));
        assert_ne!(service_session("wrapper:a@1/0"), service_session("wrapper:a@1/1"));
        assert!(service_session("k").as_str().starts_with("wrapper-"));
        let q = launch_question("Element", &["element-desktop".into(), "--profile".into(), "a b".into()]);
        assert!(q.body.contains(r#""element-desktop" "--profile" "a b""#), "{}", q.body);
        assert!(NoConsentScreen.allowed("k", "L", &[]).unwrap_err().contains("#VAPP-354"));
    }

    /// #494 review 8: a Take over (the person drives the space) keeps the
    /// wrapper from its idle stop; their pause or the agent's control do not.
    #[test]
    fn the_person_driving_the_space_is_a_use() {
        let five = Duration::from_secs(300);
        assert!(!idle(Duration::from_secs(10), five, None), "used recently");
        assert!(idle(Duration::from_secs(301), five, Some(SpaceControl::Agent)));
        assert!(idle(Duration::from_secs(301), five, Some(SpaceControl::Paused)));
        assert!(idle(Duration::from_secs(301), five, None), "the space is gone or unknown");
        assert!(!idle(Duration::from_secs(301), five, Some(SpaceControl::Person)), "under the person's hands");
    }
}
