//! #EDE-322: consent and the share chooser on the secret prompts'
//! mechanism ([`crate::secret`], #EDE-316). One rule for every sealed
//! surface: it is sealed only because the compositor made its Wayland
//! client for a process it started itself ([`crate::helpers::Kind::Sealed`],
//! [`crate::sealed::origin_of`]), never because of which executable runs.
//!
//! - **Who asks.** `open_sealed_prompt` ([`Ede::open_sealed_prompt`]):
//!   consent for a root principal holding the shell's grant (the shell's
//!   `shell_edit`); the share chooser for the portal the compositor started
//!   (its helper grant), the portal its unit started (while the compositor
//!   starts no helpers: known by its connection's PEER, the installed
//!   root-owned portal binary, never by the name a grant bears; review K1)
//!   and root. The compositor's own
//!   consent (the root token's gate, [`crate::consent`]) asks through
//!   [`Ede::start_sealed_prompt`] directly. A computer-use principal, a
//!   space, any other grant: `forbidden`.
//! - **The prompt is the compositor's child**, started as the secret prompt
//!   is: `exponential-sealed consent|share`, the helpers' pinned
//!   environment, a channel of its own at fd 3 (a bound grant holding
//!   nothing) and a Wayland connection it made at fd 4.
//! - **The request and the answer go over one socket pair**: the asker's
//!   end with the reply, the prompt's end once to `take_sealed_request` on
//!   the prompt's own channel ([`Ede::take_sealed_request`]). A copy of the
//!   binary started any other way gets `forbidden` there and shows nothing.
//! - A few at a time per asker ([`MAX_OPEN`], review K1: one asker's flood
//!   never takes the compositor's own consent's place), none opened by an
//!   asker while the session is locked.
//! - Review K2 rule 4: after a press prompt ended without a yes
//!   (declined, timed out, closed), EVERY asker's next press prompt on the
//!   seat is refused for [`BUSY_AFTER_NO`] (`conflict`, busy; re-check:
//!   two askers alternating dodged a per-asker wait), and after a yes the
//!   same asker's next for [`BUSY_AFTER_YES`]: a re-raise flood never
//!   puts a fresh button under a typing person's Enter.

use std::{
    os::{fd::OwnedFd, unix::net::UnixStream},
    process::Child,
    time::{Duration, Instant},
};

use ede_protocol::{
    prompt::{SealedPrompt, PROMPT_SESSION},
    ErrorCode, Failure, Token,
};
use smithay::{
    desktop::{layer_map_for_output, LayerSurface},
    output::Output,
    reexports::wayland_server::{protocol::wl_surface::WlSurface, Client, Resource},
    utils::{IsAlive, Transform},
};

use crate::{
    consent::Principal,
    helpers::{Channel, Kind},
    state::{ClientState, Ede},
};

/// The prompts open at once per asker, at most (an asker's flood waits;
/// the compositor's own consent is an asker of its own, so its place is
/// always kept).
pub const MAX_OPEN: usize = 4;

/// Review K2 rule 4: how long an asker's next press prompt is refused
/// after its last one ended without a yes.
pub const BUSY_AFTER_NO: Duration = Duration::from_secs(3);

/// Re-check K2 c: how long an asker's next press prompt is refused after
/// its last one was answered yes.
pub const BUSY_AFTER_YES: Duration = Duration::from_secs(1);

/// #EDE-322 (read): display changes that end an asker's prompts one after
/// another, each within this of the last, count as one run.
pub const DISPLAY_WINDOW: Duration = Duration::from_secs(60);

/// #EDE-322 (read): from the second prompt of an asker the display ended in
/// a run ([`DISPLAY_WINDOW`]), its next waits this long after the last end,
/// one step further each time (the steps of an unanswered screen-use
/// question): ending prompts by moving outputs never re-asks at once.
/// #EDE-322 (read): ends of an asker's prompts this close together are one
/// (a dock or a waking screen sends two or three changes).
pub const DISPLAY_SAME: Duration = Duration::from_secs(2);

pub const DISPLAY_BACKOFF: [Duration; 5] = [Duration::from_secs(3), Duration::from_secs(10), Duration::from_secs(30), Duration::from_secs(120), Duration::from_secs(600)];

/// Who raised a prompt, for [`MAX_OPEN`] and [`BUSY_AFTER_NO`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Asker {
    /// The compositor's own consent, for the program at its gate.
    Consent(crate::consent::Key),
    /// An allowed asker's grant (root, the portal).
    Grant(Token),
    /// The secrets service the compositor runs (its approval).
    Secrets,
    /// #EXP-2804: the compositor's own per-run screen question, for the
    /// connection that asked ([`crate::screen_run`]).
    ScreenRun(u64),
}

/// The portal's helper name ([`crate::helpers::session_specs`]).
pub const PORTAL: &str = "xdg-desktop-portal-exponential";

/// The user manager's unit that runs the portal in units mode.
pub const PORTAL_UNIT: &str = "xdg-desktop-portal-exponential.service";

/// Re-check K1: a test's stand-in for the portal's unit (only code inside
/// this process sets it): the cgroup the portal must run in, and its own
/// binary as a mapping that counts.
#[derive(Debug, Clone, Default)]
pub struct UnitStandIn {
    pub cgroup: String,
    pub mapped: Option<std::path::PathBuf>,
}

/// Re-check K1 (units mode): `peer` is the portal its unit runs: the
/// installed root-owned binary ([`crate::peer::Installed::is`]), in the
/// cgroup of [`PORTAL_UNIT`] under the person's user manager (a copy
/// started by hand runs in its starter's scope), untraced, started without
/// `LD_PRELOAD`/`LD_AUDIT`, mapping no code but root-owned files
/// ([`crate::signed::untampered_system`]). Why not, otherwise.
pub fn unit_portal(peer: &crate::peer::Peer, installed: &crate::peer::Installed, stand_in: Option<&UnitStandIn>) -> Result<(), String> {
    if !installed.is(peer, PORTAL) {
        return Err("it is not the installed portal binary".into());
    }
    let cgroup = ede_protocol::process::cgroup(peer.pid).ok_or("its cgroup is unreadable")?;
    let path = cgroup.lines().find_map(|l| l.strip_prefix("0::")).unwrap_or_default();
    let in_unit = match stand_in {
        Some(s) => path == s.cgroup,
        None => in_unit(path, peer.uid, PORTAL_UNIT),
    };
    if !in_unit {
        return Err(format!("it runs in {path}, not the user manager's {PORTAL_UNIT}"));
    }
    let exe = peer.exe.as_ref().ok_or("its executable is unreadable")?;
    crate::signed::untampered_system(peer.pid, exe, stand_in.and_then(|s| s.mapped.as_deref()))?;
    if !peer.alive() {
        return Err("it is gone".into());
    }
    Ok(())
}

/// A cgroup v2 `path` is `unit`'s own under `user@<uid>.service`.
pub fn in_unit(path: &str, uid: u32, unit: &str) -> bool {
    let manager = format!("user@{uid}.service");
    let parts: Vec<&str> = path.split('/').filter(|p| !p.is_empty()).collect();
    parts.last() == Some(&unit) && parts.iter().any(|p| *p == manager)
}

/// A prompt process the compositor started with a channel and a sealed
/// Wayland client of its own: the secret prompt's and these.
#[derive(Debug)]
pub struct Started {
    pub child: Child,
    /// Its channel's connection.
    pub conn: u64,
    pub grant: Option<Token>,
    pub client: Client,
}

/// A consent or share prompt the compositor runs.
#[derive(Debug)]
pub struct OpenPrompt {
    pub prompt: SealedPrompt,
    pub asker: Asker,
    pub child: Option<Child>,
    pub conn: u64,
    grant: Option<Token>,
    /// The prompt's end of the socket pair, until it takes it.
    request: Option<OwnedFd>,
    /// The same end again: the compositor tells the asker on it why it
    /// ended the prompt ([`ede_protocol::prompt::ended`]).
    tell: Option<UnixStream>,
    /// The compositor ended it (the lock, a device, the display): not the
    /// person's answer.
    killed: bool,
    pub(crate) client: Option<Client>,
}

/// Tells the asker on `tell` (the prompt's end, its process gone) that the
/// display change ended the prompt, not the person. An answer the prompt
/// wrote before stands: the asker reads one frame.
fn tell_ended(tell: Option<UnixStream>) {
    let Some(mut tell) = tell else { return };
    // Never waits: the process that shared this end is gone.
    let _ = tell.set_nonblocking(true);
    if let Err(e) = ede_protocol::prompt::ended(&mut tell, ede_protocol::prompt::DISPLAY_CHANGED) {
        tracing::debug!("the asker was not told why its prompt ended: {e}");
    }
}

impl Drop for OpenPrompt {
    /// The prompt never outlives the compositor's record of it.
    fn drop(&mut self) {
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

#[derive(Debug, Default)]
pub struct Prompts {
    pub open: Vec<OpenPrompt>,
    /// A test's `exponential-sealed` instead of the installed one (the
    /// mode is appended); only code inside this process sets it.
    pub binary: Option<String>,
    /// Review K2 rule 4: until when every press prompt is refused (the
    /// last one ended without a yes).
    pub busy_until: Option<Instant>,
    /// Re-check K2 c: askers whose last press prompt was answered yes,
    /// until when their next is refused.
    pub busy: Vec<(Asker, Instant)>,
    /// Re-check K1: a test's unit ([`UnitStandIn`]).
    pub unit_stand_in: Option<UnitStandIn>,
    /// Sealed prompts whose output went away while no other was left: they
    /// wait for the next one ([`Ede::sealed_prompts_rehome`]).
    pub(crate) homeless: Vec<LayerSurface>,
    /// #EDE-322 (read): when the display ended each asker's prompts
    /// ([`DISPLAY_BACKOFF`]).
    pub display_ends: Vec<(Asker, Instant)>,
    /// #EDE-322 (read 3): a `reload_config` refused while a press prompt
    /// was open; it runs once none is ([`Ede::reload_when_answered`]).
    pub reload_pending: bool,
}

/// Where a sealed prompt is on the person's screens: its surface, its
/// output, where that lies, its scale and rotation (a sealed prompt fills
/// its output, whatever the panels reserve).
pub(crate) type SealedPlace = (WlSurface, Output, Option<crate::layout::Rect>, f64, Transform);

/// Where an output is: its rect, scale and rotation.
type OutputPlace = (Output, Option<crate::layout::Rect>, f64, Transform);

/// What an output change is compared against ([`Ede::sealed_places`]): the
/// sealed prompts' places, every output's, and the primary one.
pub(crate) struct Before {
    places: Vec<SealedPlace>,
    layout: Vec<OutputPlace>,
    primary: Option<Output>,
}

/// Another output in `layout` overlaps `output`'s rect.
fn overlapped(layout: &[OutputPlace], output: &Output) -> bool {
    let Some(rect) = layout.iter().find(|p| p.0 == *output).and_then(|p| p.1) else { return false };
    layout.iter().any(|p| p.0 != *output && p.1.is_some_and(|r| r.overlaps(rect)))
}

impl Prompts {
    /// `asker`'s next press prompt is refused now (rule 4).
    pub fn is_busy(&mut self, asker: &Asker, now: Instant) -> bool {
        self.busy.retain(|(_, until)| *until > now);
        self.busy_until.is_some_and(|until| until > now) || self.busy.iter().any(|(a, _)| a == asker) || self.display_backing_off(asker, now)
    }

    /// The display ended `asker`'s prompts twice or more in a run: its next
    /// waits ([`DISPLAY_BACKOFF`]).
    fn display_backing_off(&mut self, asker: &Asker, now: Instant) -> bool {
        let longest = DISPLAY_WINDOW + DISPLAY_BACKOFF[DISPLAY_BACKOFF.len() - 1];
        self.display_ends.retain(|(_, at)| now.saturating_duration_since(*at) < longest);
        let ends: Vec<Instant> = self.display_ends.iter().filter(|(a, _)| a == asker).map(|(_, at)| *at).collect();
        let Some(last) = ends.last() else { return false };
        // The run: the last end and those before it, each within the window of the next.
        let run = 1 + ends.windows(2).rev().take_while(|w| w[1].saturating_duration_since(w[0]) < DISPLAY_WINDOW).count();
        run >= 2 && *last + DISPLAY_BACKOFF[(run - 2).min(DISPLAY_BACKOFF.len() - 1)] > now
    }

    /// The display ended `asker`'s prompts at `now`: one end of its run
    /// (ends within [`DISPLAY_SAME`] of its last are the same one).
    fn display_ended(&mut self, asker: &Asker, now: Instant) {
        if self.display_ends.iter().any(|(a, at)| a == asker && now.saturating_duration_since(*at) < DISPLAY_SAME) {
            return;
        }
        self.display_ends.push((asker.clone(), now));
    }

    /// The person answered one of `asker`'s prompts: its run is over.
    pub fn answered(&mut self, asker: &Asker) {
        self.display_ends.retain(|(a, _)| a != asker);
    }

    /// A press prompt ended at `now`, answered yes or not.
    pub fn ended(&mut self, asker: Asker, yes: bool, now: Instant) {
        if yes {
            self.busy.retain(|(a, _)| *a != asker);
            self.busy.push((asker, now + BUSY_AFTER_YES));
        } else {
            self.busy_until = Some(self.busy_until.map_or(now + BUSY_AFTER_NO, |u| u.max(now + BUSY_AFTER_NO)));
        }
    }
}

fn fail(code: ErrorCode, message: &str) -> Failure {
    Failure::new(code, message)
}

impl Ede {
    /// Starts `argv` as a sealed prompt: a channel for `session` holding
    /// nothing, a Wayland client of [`Kind::Sealed`], the helpers' pinned
    /// environment. The secret prompt and these start here.
    pub(crate) fn spawn_sealed_prompt(&mut self, session: &str, argv: &[String]) -> Result<Started, Failure> {
        let channel = Channel::Child { session: session.into(), capabilities: vec![] };
        let (conn, channel_fd, grant) = self.ipc_helper_channel(&channel).ok_or_else(|| fail(ErrorCode::Internal, "no channel for the prompt"))?;
        let Some((client, wayland_fd)) = self.helper_wayland_client(Kind::Sealed) else {
            self.ipc_end_channel(conn, grant.as_ref());
            return Err(fail(ErrorCode::Internal, "no Wayland connection for the prompt"));
        };
        let started = match self.helper_command(session, argv, &[], None) {
            Some(mut command) => {
                // Review S8: an allow list, not the helpers' deny list; the
                // session bus for the read-only accessibility tree.
                command.env_clear().envs(self.sealed_env_for(&crate::helpers::SEALED_A11Y));
                ede_protocol::process::hand_over(&mut command, Some(channel_fd), Some(wayland_fd)).and_then(|()| command.spawn())
            }
            None => Err(std::io::Error::other("no prompt to start")),
        };
        match started {
            Ok(child) => {
                if let Some(state) = client.get_data::<ClientState>() {
                    state.helper_pid.store(child.id(), std::sync::atomic::Ordering::Relaxed);
                }
                Ok(Started { child, conn, grant, client })
            }
            Err(e) => {
                self.display_handle.backend_handle().kill_client(client.id(), smithay::reexports::wayland_server::backend::DisconnectReason::ConnectionClosed);
                self.ipc_end_channel(conn, grant.as_ref());
                tracing::error!("a sealed prompt could not start: {}: {e}", argv.first().map(String::as_str).unwrap_or("?"));
                Err(fail(ErrorCode::Unavailable, "the sealed prompt could not start"))
            }
        }
    }

    /// A prompt's channel, grant and Wayland client go (it ended).
    pub(crate) fn end_sealed_prompt(&mut self, conn: u64, grant: Option<&Token>, client: Option<Client>) {
        if let Some(client) = client {
            self.display_handle.backend_handle().kill_client(client.id(), smithay::reexports::wayland_server::backend::DisconnectReason::ConnectionClosed);
        }
        self.ipc_end_channel(conn, grant);
    }

    /// Connection `conn`, holding `grant` as `principal` from `peer` (a
    /// socket connection's process; `None` on a channel), may raise
    /// `prompt`. Review K1: no grant's NAME counts: `ede-portal` is any
    /// child a root holder opens a channel for.
    pub fn may_raise(&self, prompt: SealedPrompt, principal: Principal, grant: &ede_protocol::Grant, peer: Option<&crate::peer::Peer>) -> bool {
        // The root grant is the one grant bearing the shell's session name
        // (`mint_refused` refuses that name to every mint and channel).
        let root = principal == Principal::Root && grant.session_id.as_str() == crate::ipc::ROOT_SESSION;
        match prompt {
            SealedPrompt::Consent => root,
            SealedPrompt::Share => {
                let portal = self.helpers.running.iter().any(|r| r.spec.name == PORTAL && r.child.is_some() && r.grant.as_ref() == Some(&grant.token));
                // The portal its unit started (only while the compositor
                // starts no helpers): by the file its process runs, the
                // unit's cgroup it runs in, and nothing put into it.
                let unit_portal = !self.helpers.on
                    && peer.is_some_and(|peer| match unit_portal(peer, &self.installed, self.prompts.unit_stand_in.as_ref()) {
                        Ok(()) => true,
                        Err(why) => {
                            tracing::warn!(pid = peer.pid, "a share chooser refused: {why}");
                            false
                        }
                    });
                root || portal || unit_portal
            }
            // #EXP-2804: the compositor's own question alone.
            SealedPrompt::ScreenRun => false,
        }
    }

    /// `open_sealed_prompt` from an asker allowed to ([`Ede::may_raise`],
    /// checked by the caller), holding `grant`: the asker's end.
    pub fn open_sealed_prompt(&mut self, prompt: SealedPrompt, grant: &Token) -> Result<OwnedFd, Failure> {
        if self.is_locked() {
            return Err(fail(ErrorCode::Unavailable, "the session is locked"));
        }
        self.start_sealed_prompt(prompt, Asker::Grant(grant.clone()))
    }

    /// Starts `exponential-sealed <prompt>` for `asker`: the asker's end
    /// of its socket pair. The compositor's own consent asks here too.
    pub fn start_sealed_prompt(&mut self, prompt: SealedPrompt, asker: Asker) -> Result<OwnedFd, Failure> {
        self.sealed_prompts_tick();
        if self.prompts.is_busy(&asker, Instant::now()) {
            return Err(fail(ErrorCode::Conflict, "busy: the last prompt was not answered yes"));
        }
        if self.prompts.open.iter().filter(|o| o.asker == asker).count() >= MAX_OPEN {
            return Err(fail(ErrorCode::Conflict, "too many sealed prompts are open"));
        }
        let (ours, theirs) = UnixStream::pair().map_err(|e| fail(ErrorCode::Internal, &e.to_string()))?;
        let tell = theirs.try_clone().ok();
        // Review S7: an absolute path only, never `PATH`.
        let Some(binary) = self.prompts.binary.clone().or_else(crate::sealed::sealed_binary) else {
            return Err(fail(ErrorCode::Unavailable, "no sealed prompt is installed next to the compositor or in /usr/bin"));
        };
        let started = self.spawn_sealed_prompt(PROMPT_SESSION, &[binary, prompt.mode().into()])?;
        tracing::info!(pid = started.child.id(), prompt = prompt.mode(), "a sealed prompt asks the person");
        self.prompts.open.push(OpenPrompt { prompt, asker, child: Some(started.child), conn: started.conn, grant: started.grant, request: Some(theirs.into()), tell, killed: false, client: Some(started.client) });
        Ok(ours.into())
    }

    /// `take_sealed_request` on connection `conn`: the prompt's end, once,
    /// to the prompt's own channel.
    pub fn take_sealed_request(&mut self, conn: u64) -> Result<(SealedPrompt, OwnedFd), Failure> {
        let Some(open) = self.prompts.open.iter_mut().find(|o| o.conn == conn) else {
            tracing::warn!(conn, "take_sealed_request from a connection that is no sealed prompt's");
            return Err(fail(ErrorCode::Forbidden, "only a sealed prompt the compositor started takes its request"));
        };
        let fd = open.request.take().ok_or_else(|| fail(ErrorCode::Forbidden, "the request was taken already"))?;
        Ok((open.prompt, fd))
    }

    /// Once a second, and before a new one opens: a prompt that ended goes,
    /// with its channel, its grant and its Wayland client.
    pub fn sealed_prompts_tick(&mut self) {
        let mut i = 0;
        while i < self.prompts.open.len() {
            let ended = self.prompts.open[i].child.as_mut().is_none_or(|c| !matches!(c.try_wait(), Ok(None)));
            if !ended {
                i += 1;
                continue;
            }
            let mut open = self.prompts.open.remove(i);
            let status = open.child.as_mut().and_then(|c| c.try_wait().ok().flatten());
            if let Some(status) = status {
                tracing::info!(%status, prompt = open.prompt.mode(), "a sealed prompt ended");
            }
            // Read: it ended by itself with the person's answer (read 3:
            // not a refusal to start, a failure, a crash or a signal).
            if !open.killed && status.is_some_and(|s| ede_protocol::prompt::persons_answer(s.code())) {
                self.prompts.answered(&open.asker);
            }
            // Rule 4: both are press prompts; anything but a yes (exit 0).
            // #EXP-2804: the screen-use question reports its own end
            // (only the person's no pauses the seat; `crate::screen_run`).
            if !matches!(open.asker, Asker::ScreenRun(_)) {
                self.prompts.ended(open.asker.clone(), status.is_some_and(|s| s.success()), Instant::now());
            }
            open.child = None;
            let (client, grant) = (open.client.take(), open.grant.take());
            self.end_sealed_prompt(open.conn, grant.as_ref(), client);
        }
    }

    /// The lock begins: every consent and share chooser and the secret
    /// prompt end, declined (the asker's end reads no answer).
    pub(crate) fn close_prompts_for_lock(&mut self) {
        let closed = self.close_prompts(true, false);
        if closed > 0 {
            tracing::info!(closed, "the lock began: the sealed prompts that were open are declined");
        }
    }

    /// Re-check K4: an input device other programs can control appeared
    /// while press prompts are up: they end, declined (their warning was
    /// decided without it); the asker's next one says so.
    pub fn close_press_prompts_for_device(&mut self) {
        let closed = self.close_prompts(false, false);
        if closed > 0 {
            tracing::warn!(closed, "an input device other programs can control appeared: the press prompts that were open are declined");
        }
    }

    /// #EDE-322: where every sealed prompt is (not the lock's surfaces),
    /// from where its output was last laid out: before an output change,
    /// for [`Ede::sealed_prompts_moved`].
    pub(crate) fn sealed_places(&self) -> Before {
        let laid = self.laid_out();
        let rect = |o: &Output| laid.iter().find(|(l, _)| l == o).map(|(_, r)| *r);
        Before { places: self.places_with(rect), layout: self.layout_with(rect), primary: self.primary_output() }
    }

    fn layout_with(&self, rect: impl Fn(&Output) -> Option<crate::layout::Rect>) -> Vec<OutputPlace> {
        self.desk.space.outputs().map(|o| (o.clone(), rect(o), o.current_scale().fractional_scale(), o.current_transform())).collect()
    }

    fn places_with(&self, rect: impl Fn(&Output) -> Option<crate::layout::Rect>) -> Vec<SealedPlace> {
        let mut places = Vec::new();
        for o in self.desk.space.outputs() {
            for l in layer_map_for_output(o).layers().filter(|l| self.is_prompt_layer(l)) {
                places.push((l.wl_surface().clone(), o.clone(), rect(o), o.current_scale().fractional_scale(), o.current_transform()));
            }
        }
        places
    }

    /// `layer` is a sealed prompt's, not the lock screen's.
    fn is_prompt_layer(&self, layer: &LayerSurface) -> bool {
        let origin = crate::sealed::layer_origin(layer);
        origin.sealed && !matches!(&self.lock, crate::lock::LockState::Sealed(s) if s.pid == origin.pid)
    }

    /// #EDE-322: the outputs changed (`before` = [`Ede::sealed_places`]
    /// until then: a `set_output`, a config reload, a monitor plugged,
    /// unplugged or resized). A sealed prompt that is not where it was may
    /// have put Allow under the pointer: the press prompts end, no yes
    /// (the asker's next one is a new prompt), and the typed ones (polkit,
    /// the secret password) wait for the person's next Ctrl+Alt+Delete.
    /// Called in the same turn of the loop as the change: no press comes
    /// between. A prompt that did not move stays as it is. The askers are
    /// told it was the display ([`ede_protocol::prompt::DISPLAY_CHANGED`]):
    /// never the person's no: [`BUSY_AFTER_NO`] follows, and from an
    /// asker's second in a run [`DISPLAY_BACKOFF`].
    ///
    /// Read: any other change of the outputs while a sealed prompt is up
    /// (another output moved, removed, turned, the primary) may put the
    /// pointer on a prompt that stayed: nothing ends, but no prompt stays
    /// armed. A prompt whose output another one starts to overlap counts as
    /// moved.
    pub(crate) fn sealed_prompts_moved(&mut self, before: &Before) {
        let geometry = |o: &Output| self.desk.space.output_geometry(o);
        let layout = self.layout_with(geometry);
        let changed = layout != before.layout || self.primary_output() != before.primary;
        if !changed && before.places.is_empty() {
            return;
        }
        let now = self.places_with(geometry);
        let moved = before.places.iter().filter(|p| p.0.is_alive()).any(|p| !now.contains(p) || (overlapped(&layout, &p.1) && !overlapped(&before.layout, &p.1)));
        if !moved {
            if changed && self.sealed_prompt_up() {
                self.arm.disarm();
                self.render_hint = true;
                tracing::info!("the outputs changed while a sealed prompt is up: it is no longer armed");
            }
            return;
        }
        self.arm.disarm();
        self.render_hint = true;
        // #EXP-2804: the screen-use question ends as the display's, not the
        // person's no nor the asker's silence (no backoff).
        if let Some(p) = self.screen_run.open.as_mut().filter(|p| p.ended.is_none()) {
            p.ended = Some(crate::screen_run::DISPLAY_CHANGED);
        }
        let closed = self.close_prompts(false, true);
        tracing::warn!(closed, "ended: the display changed: the press prompts that were open ended unanswered, the typed ones are no longer armed");
    }

    /// `output` went away: the sealed prompts on it go to one that is left
    /// (or wait for the next), never stay where nobody sees them.
    pub(crate) fn sealed_prompts_off(&mut self, output: &Output) {
        let mut map = layer_map_for_output(output);
        let layers: Vec<LayerSurface> = map.layers().filter(|l| self.is_prompt_layer(l)).cloned().collect();
        for layer in &layers {
            map.unmap_layer(layer);
        }
        drop(map);
        self.prompts.homeless.extend(layers);
        self.sealed_prompts_rehome();
    }

    pub(crate) fn sealed_prompts_rehome(&mut self) {
        let Some(output) = self.primary_output() else { return };
        for layer in std::mem::take(&mut self.prompts.homeless).iter().filter(|l| l.alive()) {
            crate::outputs::set_surface_scale(layer.wl_surface(), output.current_scale().fractional_scale());
            if let Err(e) = layer_map_for_output(&output).map_layer(layer) {
                tracing::warn!("a sealed prompt did not move to {}: {e}", output.name());
            }
        }
    }

    /// Ends the consent and share prompts and the secret approval (with
    /// `password`, the secret password prompt too): how many. `display` =
    /// the display changed under them: their askers are told.
    fn close_prompts(&mut self, password: bool, display: bool) -> usize {
        let mut closed = 0;
        let now = Instant::now();
        let mut askers: Vec<Asker> = Vec::new();
        for open in &mut self.prompts.open {
            if let Some(child) = open.child.as_mut() {
                let _ = child.kill();
                let _ = child.wait();
                open.killed = true;
                closed += 1;
                if display {
                    tell_ended(open.tell.take());
                    if !askers.contains(&open.asker) {
                        askers.push(open.asker.clone());
                    }
                }
            }
        }
        if let Some(open) = self.secret.open.as_mut().filter(|o| password || o.kind == ede_protocol::secret::PromptKind::Approve) {
            if let Some(child) = open.child.as_mut() {
                let _ = child.kill();
                let _ = child.wait();
                closed += 1;
                open.killed = true;
                if display {
                    tell_ended(open.tell.take());
                    askers.push(Asker::Secrets);
                }
            }
        }
        // Read: one end per asker per change, however many of its prompts.
        for asker in &askers {
            self.prompts.display_ended(asker, now);
        }
        self.sealed_prompts_tick();
        self.secret_prompt_tick();
        closed
    }

    /// #EDE-322 (read 3): the `reload_config` a press prompt refused, once
    /// none is open. Called from the second's timer after the prompts'
    /// ticks, never from inside an output change (a closed prompt's tick
    /// runs there, and the reload changes the outputs again).
    pub fn reload_when_answered(&mut self) {
        if !self.prompts.reload_pending || self.sealed_prompt_kind() == Some(crate::virtual_input::Prompt::Press) {
            return;
        }
        match self.reload_config() {
            Ok(()) => tracing::info!("the config reload a sealed prompt held back ran"),
            Err(e) => tracing::warn!("the config reload a sealed prompt held back failed: {e}"),
        }
    }

    /// #EDE-323: the sealed prompt that is up, by what answers it: a press
    /// alone (consent, the share chooser, the secret approval) wins over a
    /// typed secret (the lock, polkit, the secret password prompt).
    pub fn sealed_prompt_kind(&self) -> Option<crate::virtual_input::Prompt> {
        use crate::virtual_input::Prompt;
        let secret = self.secret.open.as_ref().map(|o| o.kind);
        if !self.prompts.open.is_empty() || secret == Some(ede_protocol::secret::PromptKind::Approve) {
            return Some(Prompt::Press);
        }
        self.sealed_prompt_up().then_some(Prompt::Typed)
    }

    /// #EDE-322: a sealed prompt is up, any of them: the lock screen (ours,
    /// sealed), a secret prompt, consent or the share chooser, or a sealed
    /// surface on an output (the polkit prompt). Only the person's own
    /// hands reach the desk then: the bindings path is refused.
    pub fn sealed_prompt_up(&self) -> bool {
        matches!(self.lock, crate::lock::LockState::Sealed(_))
            || self.secret_prompt_up()
            || !self.prompts.open.is_empty()
            || self.prompts.homeless.iter().any(|l| l.alive())
            || self.desk.space.outputs().any(|o| {
                let map = smithay::desktop::layer_map_for_output(o);
                let sealed = map.layers().any(|l| crate::sealed::layer_origin(l).sealed);
                sealed
            })
    }
}

#[cfg(test)]
mod unit_tests {
    #[test]
    fn the_portals_unit_is_its_cgroup_under_the_user_manager() {
        use super::{in_unit, PORTAL_UNIT};
        assert!(in_unit("/user.slice/user-1000.slice/user@1000.service/app.slice/xdg-desktop-portal-exponential.service", 1000, PORTAL_UNIT));
        assert!(!in_unit("/user.slice/user-1000.slice/user@1000.service/app.slice/vte-spawn-1.scope", 1000, PORTAL_UNIT), "a terminal's scope");
        assert!(!in_unit("/user.slice/user-1000.slice/user@1001.service/app.slice/xdg-desktop-portal-exponential.service", 1000, PORTAL_UNIT), "another person's manager");
        assert!(!in_unit("/user.slice/user-1000.slice/user@1000.service/app.slice/xdg-desktop-portal-exponential.service/sub", 1000, PORTAL_UNIT), "a child cgroup");
        assert!(!in_unit("/system.slice/xdg-desktop-portal-exponential.service", 1000, PORTAL_UNIT));
    }
}
