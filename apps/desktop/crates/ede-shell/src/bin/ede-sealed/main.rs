//! `exponential-sealed` (#EDE-17, Tier B): the surfaces a document on disk must
//! never be, compiled into this binary (`apps/ede/sealed/*.json`, never
//! agent-editable; painted in eDE's factory theme as it ships, #EDE-235), each a
//! full-screen overlay layer surface with the keyboard to itself:
//!
//! - `exponential-sealed lock`: the lock screen, one surface per output
//!   (it follows outputs coming, going and changing size). The compositor
//!   starts it (no `[lock] command`), shows nothing but this process's
//!   surfaces while
//!   locked, and takes `unlock` only with the grant it minted for this
//!   process, handed over the descriptor `EDE_TOKEN_FD` names (never the
//!   environment, which `/proc` shows). The password goes to PAM in this
//!   process.
//! - `exponential-sealed polkit`: the polkit authentication agent for the session
//!   (`exponential-polkit-agent.service`): polkitd's `BeginAuthentication` opens
//!   the prompt, polkit's helper checks the password; it stays up between prompts,
//!   its renderer up from its start (#EDE-184).
//!   A request from an agent space is refused and opens nothing (#EDE-127);
//!   one from outside the person's login session opens the prompt without
//!   the keyboard (on demand: the person clicks into it) and names the
//!   asking process (#EDE-143).
//! - `exponential-sealed consent` (#EDE-322): a question to the person,
//!   started by the compositor alone for an allowed asker (the compositor's
//!   own root-token gate, the shell's `shell_edit`): the question and the
//!   answer (`allow` / `deny`) over the socket the compositor hands this
//!   process on its channel ([`ede_protocol::prompt`]). As the secret
//!   prompt's Approve: Allow counts after the person's click, or once the
//!   prompt is armed their own Tab to it and Enter; Escape answers `deny`.
//! - `exponential-sealed secret` (#EDE-316): the secret manager's approval
//!   and password prompts, started by the compositor alone for the
//!   `exponential-secrets` service; the request and the answer over a
//!   socket the compositor hands this process on its channel, never argv,
//!   the environment, stdout or a file ([`secret`]). Anything else that
//!   starts it gets nothing shown and exit 3.
//! - `exponential-sealed share`: the screen-share chooser (#EDE-15), started
//!   by the compositor for the portal (#EDE-322): the ask as JSON over the
//!   compositor's socket (`app_id`, `app_name`, `types`, `multiple`,
//!   `remote_control`, `outputs`, `windows`, `selected` = the rows a
//!   restored share starts with, `size`), the picks back over it, one per
//!   line (`output:NAME`, `window:ID`, and `allow` for remote control).
//!   Share counts as consent's Allow does; Escape cancels.
//!
//! None of them reads or writes the primary selection (#EDE-365: the
//! person's X11 apps read it freely); `tests/sealed_no_primary.rs` keeps it so.
//!
//! Drawn with the same gpui + eui-gpui the shell uses, the same tokens. A
//! surface is protected (black in captures, never driven, no input method)
//! only on the Wayland connection the compositor made for a process it
//! started itself (#EDE-322), never because this executable runs: every
//! mode but `secret` shows nothing and exits 3 when the compositor did not
//! start it. Every mode keeps its accessibility tree for a screen reader
//! and refuses every action from the accessibility bus
//! (`gpui_linux::refuse_accessibility_actions`); `secret` exports none.

mod arm;
#[path = "../../assets.rs"]
mod assets;
mod control;
mod keys;
mod pam;
mod polkit;
mod secret;

use std::{
    cell::RefCell,
    rc::Rc,
    sync::mpsc,
    time::Duration,
};

use eui_core::{surface::{SurfaceCommand, SurfaceSettings}, theme::{Mode, ModeSetting}, NestedNode};
use eui_gpui::host::{FunctionCallEvent, HostPlugin, InputEvent};
use eui_gpui::view::{SurfaceView, SurfaceViewOptions};
use gpui::{div, layer_shell::{Anchor, KeyboardInteractivity, Layer, LayerShellOptions}, point, prelude::*, px, size, App, Bounds, DisplayId, Entity, Pixels, Window, WindowBackgroundAppearance, WindowBounds, WindowHandle, WindowKind, WindowOptions};
use serde_json::{json, Value};

const LOCK: &str = include_str!("../../../../../../ede/sealed/lock.json");
const POLKIT: &str = include_str!("../../../../../../ede/sealed/polkit.json");
const CONSENT: &str = include_str!("../../../../../../ede/sealed/consent.json");
const SCREEN_RUN: &str = include_str!("../../../../../../ede/sealed/screen-run.json");
const SHARE: &str = include_str!("../../../../../../ede/sealed/share.json");
const SECRET: &str = include_str!("../../../../../../ede/sealed/secret.json");
const SECRET_PASSWORD: &str = include_str!("../../../../../../ede/sealed/secret-password.json");

struct Surface {
    view: Entity<SurfaceView>,
}

impl Render for Surface {
    fn render(&mut self, window: &mut Window, _: &mut gpui::Context<Self>) -> impl IntoElement {
        // #EDE-316: when the prompt showed, the person's moves inside its
        // card and their last click into it: the only way a press-kind
        // prompt's allowing click counts (review S6; #EDE-322: consent and
        // the share chooser too, `secret::answered_by_person`).
        secret::note_drawn(window);
        let view = self.view.clone();
        let scrolled = self.view.clone();
        div()
            .size_full()
            .capture_any_mouse_down(|_, _, _| secret::note_click())
            // #EDE-322 (review K2): releases and modifiers restart the
            // keyboard's quiet second too.
            .capture_key_up(|event, _, _| secret::note_key_up(&event.keystroke.key))
            .on_modifiers_changed(|event, _, _| {
                let m = &event.modifiers;
                secret::note_modifiers(m.shift || m.control || m.alt || m.platform || m.function);
            })
            // Only a wheel that moved nothing gets here (the view keeps the
            // others): #EXP-2791, the person's scroll of a body already at
            // its end.
            .on_scroll(move |event, _, cx| {
                let (x, y) = (f32::from(event.position.x), f32::from(event.position.y));
                let v = scrolled.read(cx);
                let over = v.surface().index_of("body").and_then(|i| v.frame(i)).is_some_and(|f| x >= f.x && x < f.x + f.w && y >= f.y && y < f.y + f.h);
                if over && f32::from(event.delta.pixel_delta(px(20.0)).y) < 0.0 {
                    secret::note_scroll_down();
                }
            })
            .on_mouse_move(move |event, _, cx| {
                let (x, y) = (f32::from(event.position.x), f32::from(event.position.y));
                let v = view.read(cx);
                let inside = v.surface().index_of("card").and_then(|i| v.frame(i)).is_some_and(|f| x >= f.x && x < f.x + f.w && y >= f.y && y < f.y + f.h);
                secret::note_move((x, y), inside);
            })
            .child(self.view.clone())
    }
}

/// What the person did in a surface.
enum Act {
    Call { name: String, args: Value },
    Input { path: String, value: Value },
}

/// #EDE-316: the names, never the values (a password rides in both).
impl std::fmt::Debug for Act {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Act::Call { name, .. } => f.debug_struct("Call").field("name", name).finish_non_exhaustive(),
            Act::Input { path, .. } => f.debug_struct("Input").field("path", path).finish_non_exhaustive(),
        }
    }
}

struct Host {
    acts: mpsc::Sender<Act>,
}

impl HostPlugin for Host {
    fn icon(&self, name: &str) -> Option<gpui::SharedString> {
        assets::icon_path(name)
    }
    fn on_function_call(&self, event: &FunctionCallEvent, _cx: &mut App) {
        let _ = self.acts.send(Act::Call { name: event.name.clone(), args: event.args.clone() });
    }
    fn on_input(&self, event: &InputEvent, _cx: &mut App) {
        if let Some(path) = &event.path {
            let _ = self.acts.send(Act::Input { path: path.clone(), value: event.value.clone() });
        }
    }
}

struct Open {
    handle: WindowHandle<Surface>,
    view: Entity<SurfaceView>,
}

/// A sealed document as a full-screen overlay with the keyboard, on the
/// first output, whose logical size is `size` when the caller said it.
fn open(doc: &str, data: Value, acts: mpsc::Sender<Act>, size: Option<(f32, f32)>, cx: &mut App) -> Option<Open> {
    open_taking(doc, data, acts, true, size, cx)
}

/// [`open`]; `keyboard` = the prompt takes the keyboard as it shows
/// (Exclusive), else on the person's click (OnDemand: #EDE-143, a polkit
/// request from outside their session). #EDE-172 (P7): a prompt whose
/// caller said its size (consent, the share chooser) asks the compositor
/// nothing; one that did not (the polkit agent) asks on its channel.
fn open_taking(doc: &str, data: Value, acts: mpsc::Sender<Act>, keyboard: bool, size: Option<(f32, f32)>, cx: &mut App) -> Option<Open> {
    let (w, h) = size
        .or_else(|| control::with(|c| c.outputs(), ede_protocol::Client::connect_env).ok().and_then(|o| o.into_iter().find(|o| o.is_persons()).map(|o| (o.width as f32, o.height as f32))))
        .unwrap_or((1280.0, 720.0));
    open_on(doc, data, acts, None, (w, h), Layer::Overlay, if keyboard { KeyboardInteractivity::Exclusive } else { KeyboardInteractivity::OnDemand }, cx)
}

/// [`open`] on `display` (`None` = the compositor's choice), whose logical
/// size is `w`×`h`: the root fills it in px (a layer window takes its
/// content's size otherwise) and the surface asks for it, on `layer`.
fn open_on(doc: &str, data: Value, acts: mpsc::Sender<Act>, display: Option<DisplayId>, (w, h): (f32, f32), layer: Layer, keyboard: KeyboardInteractivity, cx: &mut App) -> Option<Open> {
    let (tree, mut initial) = sized(doc, (w, h));
    if let (Some(base), Some(over)) = (initial.as_object_mut(), data.as_object()) {
        for (k, v) in over {
            base.insert(k.clone(), v.clone());
        }
    }
    // #EDE-322 (PR C): a prompt with the Ctrl+Alt+Delete line is unarmed
    // until the compositor says the person's chord armed it.
    let arms = initial.get("arm").is_some();
    if arms {
        arm::watch();
        initial["arm"] = arm::line(false);
    }
    // #EDE-235: eDE's factory theme as it ships, compiled in: never the
    // person's editable copy (a theme could hide a prompt's words).
    let theme = uicore_docs::factory_theme();
    let host: Rc<dyn HostPlugin> = Rc::new(Host { acts });
    let kind = WindowKind::LayerShell(LayerShellOptions {
        namespace: "exponential-sealed".into(),
        layer,
        anchor: Anchor::TOP | Anchor::BOTTOM | Anchor::LEFT | Anchor::RIGHT,
        exclusive_zone: Some(px(-1.0)),
        exclusive_edge: None,
        margin: None,
        keyboard_interactivity: keyboard,
    });
    let view_out: Rc<RefCell<Option<Entity<SurfaceView>>>> = Rc::new(RefCell::new(None));
    let out = view_out.clone();
    let opened = cx.open_window(
        WindowOptions {
            kind,
            window_bounds: Some(WindowBounds::Windowed(Bounds { origin: point(px(0.0), px(0.0)), size: size(px(w), px(h)) })),
            titlebar: None,
            display_id: display,
            app_id: Some("at.exponential.ede.sealed".into()),
            focus: true,
            is_resizable: false,
            window_background: WindowBackgroundAppearance::Transparent,
            ..Default::default()
        },
        move |window, cx| {
            let view = cx.new(|cx| {
                let mut v = SurfaceView::new(
                    SurfaceViewOptions { surface_id: "sealed".into(), theme: Some(theme), mode: Mode::Dark, host, settings: Some(SurfaceSettings { locale: "en-US".into(), mode: ModeSetting::Dark, ..SurfaceSettings::default() }), ..Default::default() },
                    window,
                    cx,
                );
                if let Some(obj) = initial.as_object() {
                    for (k, val) in obj {
                        let _ = v.set_data(&format!("/{k}"), Some(val.clone()), cx);
                    }
                }
                v.set_nested(tree.clone(), cx);
                v.command(&SurfaceCommand::Focus { id: "password".into() }, cx);
                v
            });
            *out.borrow_mut() = Some(view.clone());
            cx.new(|_| Surface { view })
        },
    );
    let open = match opened {
        Ok(handle) => view_out.borrow().clone().map(|view| Open { handle, view }),
        Err(e) => {
            tracing::error!(error = %e, "a sealed window could not open");
            None
        }
    };
    if let Some(o) = open.as_ref() {
        // #EDE-322: the surface takes the keyboard with nothing focused (the
        // person's own Tab moves into it); a password field then takes it.
        let root = o.view.read(cx).surface_focus_handle();
        let _ = o.handle.update(cx, |_, window, cx| window.focus(&root, cx));
        focus(o, "password", cx);
        secret::set_view(o.view.clone());
        if arms {
            follow_arm(o, cx);
        }
    }
    open
}

/// #EDE-322 (PR C): the pinned line follows [`arm::armed`] while `open`
/// shows.
fn follow_arm(open: &Open, cx: &mut App) {
    let (handle, view) = (open.handle, open.view.clone());
    cx.spawn(async move |cx| {
        let mut shown = false;
        loop {
            cx.background_executor().timer(arm::ASK_EVERY).await;
            let now = arm::armed();
            if now != shown {
                shown = now;
                let view = view.clone();
                let alive = cx.update(|cx| handle.update(cx, |_, _, cx| view.update(cx, |v, cx| {
                    let _ = v.set_data("/arm", Some(arm::line(now)), cx);
                })).is_ok());
                if !alive {
                    return;
                }
                if now {
                    tracing::info!("the person's Ctrl+Alt+Delete armed the prompt");
                }
            } else if cx.update(|cx| handle.update(cx, |_, _, _| ()).is_err()) {
                return;
            }
        }
    })
    .detach();
}

/// The sealed document `doc`'s tree, its root `w`×`h` in px, and its data.
fn sized(doc: &str, (w, h): (f32, f32)) -> (NestedNode, Value) {
    let mut parsed: Value = serde_json::from_str(doc).expect("a sealed document");
    if let Some(style) = parsed["root"].get_mut("style").and_then(Value::as_object_mut) {
        style.insert("width".into(), json!(w));
        style.insert("height".into(), json!(h));
    }
    let tree: NestedNode = serde_json::from_value(parsed["root"].clone()).expect("the sealed document's tree");
    (tree, parsed.get("data").cloned().unwrap_or(json!({})))
}

/// #EDE-209: `open`, showing `doc`, follows its output to a new logical
/// size: the compositor configures the window to it, the root takes it
/// here. The surface stays, and with it what the person typed and the
/// focus (a surface opened anew starts empty).
fn resize(open: &Open, doc: &str, size: (f32, f32), cx: &mut App) {
    let (tree, _) = sized(doc, size);
    let _ = open.handle.update(cx, |_, _, cx| {
        open.view.update(cx, |v, cx| {
            v.set_nested(tree, cx);
        })
    });
}

fn set(open: &Open, path: &str, value: Value, cx: &mut App) {
    let p = path.to_string();
    let _ = open.handle.update(cx, |_, _, cx| {
        open.view.update(cx, |v, cx| {
            let _ = v.set_data(&p, Some(value), cx);
        })
    });
}

/// A write the host makes over what the person typed: a focused field
/// bound to `path` takes it (`set` leaves a focused field its own text).
fn assign(open: &Open, path: &str, value: Value, cx: &mut App) {
    let p = path.to_string();
    let _ = open.handle.update(cx, |_, _, cx| {
        open.view.update(cx, |v, cx| {
            let _ = v.assign_data(&p, Some(value), cx);
        })
    });
}

fn focus(open: &Open, id: &str, cx: &mut App) {
    let id = id.to_string();
    let _ = open.handle.update(cx, |_, _, cx| {
        open.view.update(cx, |v, cx| {
            v.command(&SurfaceCommand::Focus { id }, cx);
            cx.notify();
        })
    });
}

fn close(open: Open, cx: &mut App) {
    arm::stop();
    let _ = open.handle.update(cx, |_, window, _| window.remove_window());
}

/// #EDE-184: what a process's first window pays for (wgpu's instance,
/// adapter and device, which gpui keeps for the process, the shaders and
/// the prompt's fonts) the polkit agent pays at its start: a prompt laid
/// out and painted once, on the background layer without the keyboard,
/// and closed before the compositor ever configures it, so it never shows
/// and never takes input. Without it the first prompt after login came up
/// seconds late on llvmpipe, and what the person typed meanwhile went to
/// the window under it.
fn warm(cx: &mut App) {
    let started = std::time::Instant::now();
    let data = json!({"message": "Authentication is needed to run `/usr/bin/true' as the super user", "identity": "org.freedesktop.policykit.exec · as root", "asker": "Asked by /usr/bin/bash (process 1)"});
    let (acts, _) = mpsc::channel();
    match open_on(POLKIT, data, acts, None, (1280.0, 720.0), Layer::Background, KeyboardInteractivity::None, cx) {
        Some(open) => {
            close(open, cx);
            tracing::info!(ms = started.elapsed().as_millis() as u64, "the renderer is up");
        }
        None => tracing::warn!("the renderer is not up ahead of the first prompt"),
    }
}

/// `HH:MM` local time.
fn clock() -> String {
    if let Some(fixed) = std::env::var_os("EDE_SHELL_CLOCK").filter(|v| !v.is_empty()) {
        return fixed.to_string_lossy().into_owned();
    }
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    // SAFETY: time() with a null pointer only returns; localtime_r writes the tm we own.
    unsafe {
        let now = libc::time(std::ptr::null_mut());
        libc::localtime_r(&now, &mut tm);
    }
    format!("{:02}:{:02}", tm.tm_hour, tm.tm_min)
}

fn user_name() -> String {
    std::env::var("USER").ok().filter(|u| !u.is_empty()).unwrap_or_else(|| {
        // SAFETY: getpwuid returns a static buffer or null.
        let pw = unsafe { libc::getpwuid(libc::getuid()) };
        if pw.is_null() { "user".into() } else { unsafe { std::ffi::CStr::from_ptr((*pw).pw_name) }.to_string_lossy().into_owned() }
    })
}

/// #EDE-312: the date under the lock's clock (`Tuesday, 15 December
/// 2026`; `EDE_SHELL_DATE` pins it like the shell's).
fn date_line() -> String {
    uicore_data::clock::date_text()["long"].as_str().unwrap_or_default().to_string()
}

/// #EDE-312: who the lock shows: the account's full name (its GECOS
/// field's first entry) else the login, and the initial in the disc.
fn shown_person(login: &str) -> (String, String) {
    // SAFETY: getpwuid returns a static buffer or null; the string is copied out.
    let gecos = unsafe {
        let pw = libc::getpwuid(libc::getuid());
        if pw.is_null() || (*pw).pw_gecos.is_null() { String::new() } else { std::ffi::CStr::from_ptr((*pw).pw_gecos).to_string_lossy().split(',').next().unwrap_or("").trim().to_string() }
    };
    let name = if gecos.is_empty() { login.to_string() } else { gecos };
    let initial = name.chars().find(|c| c.is_alphanumeric()).map(|c| c.to_uppercase().collect()).unwrap_or_default();
    (name, initial)
}

fn usage() -> ! {
    eprintln!("usage: exponential-sealed lock | polkit | consent | share | secret (each started by the compositor only)");
    std::process::exit(2)
}

/// #ERR-29: a dialog's failure exits: what is queued for GlitchTip gets out
/// first (the exit skips the diagnostics guard's drop). An answer's exit
/// does not wait on the network, nor does the lock's (the compositor
/// starts it again, and reports its end itself).
fn exit(code: i32) -> ! {
    ede_observability::flush();
    std::process::exit(code)
}

fn run_app(f: impl FnOnce(&mut App) + 'static) {
    run_on(gpui_platform::application(), f)
}

fn run_on(app: gpui::Application, f: impl FnOnce(&mut App) + 'static) {
    app.with_assets(assets::Assets).run(move |cx: &mut App| {
        // #EDE-172 (P4): gpui's Wayland connection did its first roundtrip.
        control::refuse_ptrace();
        gpui_component::init(cx);
        let _ = cx.text_system().add_fonts(assets::fonts());
        f(cx);
    });
}

/// The grant the compositor wrote to the inherited descriptor `fd`.
fn grant_from(fd: std::os::fd::RawFd) -> Option<ede_protocol::Token> {
    use std::os::fd::FromRawFd;
    // SAFETY: the compositor handed this descriptor to this process for this one read; nothing else here owns it.
    let mut pipe = unsafe { std::fs::File::from_raw_fd(fd) };
    let mut text = String::new();
    std::io::Read::read_to_string(&mut pipe, &mut text).ok()?;
    ede_protocol::Token::new(text.trim()).ok()
}

/// A lock surface and the output it covers.
struct Shown {
    display: DisplayId,
    size: (i32, i32),
    open: Open,
}

/// The outputs to cover: gpui's displays, each with the logical size the
/// compositor reports for the output of that name (gpui's own bounds
/// round a fractional scale up).
fn lock_outputs(cx: &App) -> Vec<(DisplayId, (i32, i32))> {
    let outputs = ede_protocol::persons(control::with(|c| c.outputs(), ede_protocol::Client::connect_env).unwrap_or_default());
    cx.displays()
        .into_iter()
        .map(|d| {
            let named = d.uuid().ok().and_then(|id| outputs.iter().find(|o| uuid::Uuid::new_v5(&uuid::Uuid::NAMESPACE_DNS, o.name.as_bytes()).as_bytes() == id.as_bytes()));
            let bounds = d.bounds().size;
            (d.id(), named.map_or((f32::from(bounds.width) as i32, f32::from(bounds.height) as i32), |o| (o.width, o.height)))
        })
        .collect()
}

/// One lock surface per output: opens the missing ones, closes those whose
/// output went, and resizes those whose output changed size (#EDE-209: a
/// new mode, a new scale; what was typed and the focus stay). `seen` is
/// what the outputs were at the last look. A surface the compositor closed
/// under us while its output is still there ends the process: the
/// compositor starts the lock client again.
fn cover_outputs(shown: &mut Vec<Shown>, seen: &mut Vec<(DisplayId, Bounds<Pixels>)>, data: Value, acts: &mpsc::Sender<Act>, cx: &mut App) {
    let now: Vec<(DisplayId, Bounds<Pixels>)> = cx.displays().iter().map(|d| (d.id(), d.bounds())).collect();
    if shown.iter().any(|s| now.iter().any(|(id, _)| *id == s.display) && s.open.handle.update(cx, |_, _, _| ()).is_err()) {
        tracing::error!("a lock surface was closed");
        std::process::exit(1);
    }
    if now == *seen {
        return;
    }
    *seen = now;
    let want = lock_outputs(cx);
    let (keep, gone): (Vec<Shown>, Vec<Shown>) = std::mem::take(shown).into_iter().partition(|s| want.iter().any(|(display, _)| *display == s.display));
    *shown = keep;
    for s in gone {
        close(s.open, cx);
    }
    for s in shown.iter_mut() {
        let Some(&(_, size)) = want.iter().find(|(display, _)| *display == s.display) else { continue };
        if size != s.size {
            resize(&s.open, LOCK, (size.0 as f32, size.1 as f32), cx);
            s.size = size;
        }
    }
    for (display, size) in want.iter().copied() {
        if shown.iter().any(|s| s.display == display) {
            continue;
        }
        match open_on(LOCK, data.clone(), acts.clone(), Some(display), (size.0 as f32, size.1 as f32), Layer::Overlay, KeyboardInteractivity::Exclusive, cx) {
            Some(open) => shown.push(Shown { display, size, open }),
            None => std::process::exit(1),
        }
    }
}

/// #EDE-322: a mode the compositor starts drew on the Wayland connection it
/// made for this process (`WAYLAND_SOCKET`, fd 4), never on one of its own.
fn handed_wayland() -> bool {
    std::env::var_os("WAYLAND_SOCKET").is_some_and(|v| !v.is_empty())
}

/// #EDE-322: anything but the compositor started this mode: nothing shows.
fn not_started_by_the_compositor(mode: &str, why: &str) -> ! {
    eprintln!("exponential-sealed {mode}: only the compositor starts it ({why}); nothing is shown");
    exit(3)
}

/// #EDE-322 (review K3): the compositor answers `helper_hello` on this
/// process's channel (or, `grant` = the lock's grant from stdin, on a
/// connection holding it) naming `helper` and this very process: it started
/// it. Asked before anything is drawn.
fn proves_the_compositor(helper: &str, grant: Option<&ede_protocol::Token>) -> bool {
    let connect = || grant.cloned().map_or_else(|| Err(ede_protocol::Error::Protocol("no channel and no grant".into())), ede_protocol::Client::connect_with_token);
    match control::with(|c| c.helper_hello(), connect) {
        Ok((name, pid)) => name == helper && pid == std::process::id(),
        Err(e) => {
            eprintln!("exponential-sealed: helper_hello: {e}");
            false
        }
    }
}

/// The lock screen: PAM, then the compositor's `unlock`.
fn lock() {
    // #EDE-322: the compositor's lock client holds its channel, or its
    // grant on stdin, and a Wayland connection it made.
    let handed_grant = std::env::var_os("EDE_TOKEN_FD").is_some();
    if !handed_wayland() || !(control::held() || handed_grant) {
        not_started_by_the_compositor("lock", "no channel or grant, or no Wayland connection from it");
    }
    let user = user_name();
    let grant = std::env::var("EDE_TOKEN_FD").ok().and_then(|fd| fd.parse().ok()).and_then(grant_from);
    // Review K3: a forged hand-over (a `WAYLAND_SOCKET` on the public
    // socket, any `EDE_TOKEN_FD`, a self-minted grant's channel) draws
    // nothing: the session stays locked and the compositor starts its own.
    if !proves_the_compositor(ede_protocol::prompt::LOCK_HELPER, grant.as_ref()) {
        not_started_by_the_compositor("lock", "the compositor did not name this process its lock client");
    }
    run_app(move |cx| {
        let (acts_tx, acts_rx) = mpsc::channel::<Act>();
        let (auth_tx, auth_rx) = mpsc::channel::<Result<(), pam::Denied>>();
        cx.spawn(async move |cx| {
            let mut shown: Vec<Shown> = Vec::new();
            let mut seen = Vec::new();
            let mut minute = clock();
            let mut password = String::new();
            let (name, initial) = shown_person(&user);
            loop {
                cx.update(|cx| cover_outputs(&mut shown, &mut seen, json!({"time": clock(), "date": date_line(), "name": name.clone(), "initial": initial.clone()}), &acts_tx, cx));
                while let Ok(act) = acts_rx.try_recv() {
                    match act {
                        Act::Input { path, value } if path == "/password" => {
                            let was_empty = password.is_empty();
                            password = value.as_str().unwrap_or_default().to_string();
                            // #EDE-312: Unlock waits for a password (the field's
                            // text stays in the field, so the document is told).
                            if was_empty != password.is_empty() {
                                let empty = password.is_empty();
                                cx.update(|cx| {
                                    for s in &shown {
                                        set(&s.open, "/empty", json!(empty), cx);
                                    }
                                });
                            }
                        }
                        Act::Call { name, args } if name == "sealed_unlock" => {
                            let typed = args.get("password").and_then(Value::as_str).map(String::from).unwrap_or_else(|| password.clone());
                            cx.update(|cx| {
                                for s in &shown {
                                    set(&s.open, "/busy", json!(true), cx);
                                    set(&s.open, "/error", json!(""), cx);
                                }
                            });
                            let (tx, user) = (auth_tx.clone(), user.clone());
                            std::thread::spawn(move || {
                                let _ = tx.send(pam::authenticate(&user, &typed));
                            });
                        }
                        _ => {}
                    }
                }
                while let Ok(result) = auth_rx.try_recv() {
                    match result {
                        // #EDE-172 (P4): on the channel when there is one: only it unlocks.
                        Ok(()) => match control::with(|c| c.unlock(), || grant.clone().map_or_else(ede_protocol::Client::connect_env, ede_protocol::Client::connect_with_token)) {
                            Ok(()) => {
                                tracing::info!("unlocked");
                                cx.update(|cx| cx.quit());
                                return;
                            }
                            Err(e) => {
                                tracing::error!(error = %e, "the compositor refused the unlock");
                                cx.update(|cx| {
                                    for s in &shown {
                                        set(&s.open, "/busy", json!(false), cx);
                                        set(&s.open, "/error", json!(format!("The session could not be unlocked: {e}")), cx);
                                    }
                                });
                            }
                        },
                        Err(e) => {
                            let shown_error = match &e {
                                pam::Denied::WrongPassword => {
                                    tracing::info!("wrong password");
                                    "Wrong password".to_string()
                                }
                                pam::Denied::Other(reason) => {
                                    tracing::warn!("authentication failed: {reason}");
                                    format!("The session could not be unlocked: {reason}")
                                }
                            };
                            password.clear();
                            cx.update(|cx| {
                                for s in &shown {
                                    set(&s.open, "/busy", json!(false), cx);
                                    assign(&s.open, "/password", json!(""), cx);
                                    set(&s.open, "/empty", json!(true), cx);
                                    set(&s.open, "/error", json!(shown_error), cx);
                                    focus(&s.open, "password", cx);
                                }
                            });
                        }
                    }
                }
                let now = clock();
                if now != minute {
                    minute = now.clone();
                    let date = date_line();
                    cx.update(|cx| {
                        for s in &shown {
                            set(&s.open, "/time", json!(now), cx);
                            set(&s.open, "/date", json!(date), cx);
                        }
                    });
                }
                cx.background_executor().timer(Duration::from_millis(100)).await;
            }
        })
        .detach();
    });
}

/// The polkit agent: a prompt per request. #EDE-322: only as the
/// compositor's helper (`[session] helpers = "compositor"`), on its channel
/// and the Wayland connection it made; started by its unit or by hand it
/// registers nothing and shows nothing.
fn polkit_agent() {
    if !handed_wayland() || !control::held() {
        not_started_by_the_compositor("polkit", "the compositor runs the polkit agent itself with [session] helpers = \"compositor\"");
    }
    // Review K3: a channel of a self-minted grant is no helper's.
    if !proves_the_compositor(ede_protocol::prompt::POLKIT_HELPER, None) {
        not_started_by_the_compositor("polkit", "the compositor did not name this process its polkit agent");
    }
    let (ui_tx, ui_rx) = mpsc::channel::<polkit::UiEvent>();
    let conn = match zbus::blocking::connection::Builder::system().and_then(|b| b.serve_at(polkit::AGENT_PATH, polkit::Agent { to_ui: ui_tx, space_of: std::sync::Arc::new(polkit::space_of) })).and_then(|b| b.build()) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("exponential-sealed polkit: no system bus: {e}");
            std::process::exit(1);
        }
    };
    match polkit::register(&conn) {
        Ok(session) => tracing::info!("polkit agent registered for session {session}"),
        Err(e) => {
            eprintln!("exponential-sealed polkit: not registered: {e}");
            std::process::exit(1);
        }
    }
    run_app(move |cx| {
        // #EDE-87: gpui quits when its last window closes; the agent's
        // last window is the prompt, and the agent outlives every prompt.
        cx.set_quit_mode(gpui::QuitMode::Explicit);
        warm(cx);
        let (acts_tx, acts_rx) = mpsc::channel::<Act>();
        // #EDE-322 (PR C): no password is typed before the person's
        // Ctrl+Alt+Delete armed the prompt. Escape cancels, armed or not,
        // as on every other sealed prompt (the document binds no Escape).
        let escape_tx = acts_tx.clone();
        cx.intercept_keystrokes(move |event, _, cx| {
            if event.keystroke.key == "escape" {
                let _ = escape_tx.send(Act::Call { name: "sealed_cancel".into(), args: json!({}) });
                cx.stop_propagation();
            } else if !arm::armed() {
                cx.stop_propagation();
            }
        })
        .detach();
        // The open prompt and its answer channel.
        let mut current: Option<(String, Open, mpsc::Sender<polkit::Answer>)> = None;
        let mut password = String::new();
        cx.spawn(async move |cx| {
            loop {
                while let Ok(event) = ui_rx.try_recv() {
                    match event {
                        polkit::UiEvent::Begin(request, answer) => {
                            if let Some((_, open, _)) = current.take() {
                                cx.update(|cx| close(open, cx));
                            }
                            let identity = format!("{} · as {}", request.action_id, request.users.join(" or "));
                            // #EDE-143: a request from outside the person's
                            // session names who asks and waits for a click.
                            let asker = request.asker.as_ref().map(|asker| format!("Asked by {asker}")).unwrap_or_default();
                            let keyboard = request.asker.is_none();
                            let data = json!({"message": request.message, "identity": identity, "asker": asker, "password": "", "busy": false, "error": ""});
                            let tx = acts_tx.clone();
                            if let Some(open) = cx.update(|cx| open_taking(POLKIT, data, tx, keyboard, None, cx)) {
                                current = Some((request.cookie, open, answer));
                            }
                            password.clear();
                        }
                        polkit::UiEvent::Failed(cookie, error) => {
                            if let Some((c, open, _)) = current.as_ref() {
                                if *c == cookie {
                                    cx.update(|cx| {
                                        set(open, "/busy", json!(false), cx);
                                        assign(open, "/password", json!(""), cx);
                                        set(open, "/error", json!(if error.contains("wrong") { "Wrong password".to_string() } else { error }), cx);
                                        focus(open, "password", cx);
                                    });
                                }
                            }
                        }
                        polkit::UiEvent::Done(cookie) => {
                            if current.as_ref().is_some_and(|(c, _, _)| *c == cookie) {
                                if let Some((_, open, _)) = current.take() {
                                    cx.update(|cx| close(open, cx));
                                }
                            }
                        }
                    }
                }
                while let Ok(act) = acts_rx.try_recv() {
                    match act {
                        Act::Input { path, value } if path == "/password" => password = value.as_str().unwrap_or_default().to_string(),
                        Act::Call { name, args } => {
                            if let Some((_, open, answer)) = current.as_ref() {
                                match name.as_str() {
                                    "sealed_authenticate" if !arm::armed() => {
                                        tracing::warn!("Authenticate before the person's Ctrl+Alt+Delete armed the prompt was ignored");
                                    }
                                    "sealed_authenticate" => {
                                        let typed = args.get("password").and_then(Value::as_str).map(String::from).unwrap_or_else(|| password.clone());
                                        cx.update(|cx| set(open, "/busy", json!(true), cx));
                                        let _ = answer.send(polkit::Answer::Password(typed));
                                    }
                                    "sealed_cancel" => {
                                        let _ = answer.send(polkit::Answer::Cancel);
                                    }
                                    _ => {}
                                }
                            }
                        }
                        _ => {}
                    }
                }
                cx.background_executor().timer(Duration::from_millis(100)).await;
            }
        })
        .detach();
    });
}

/// #EDE-172 (P7): the share chooser's size, from its ask: `size`, else
/// the first output it offers.
fn ask_size(ask: &Value) -> Option<(f32, f32)> {
    let pair = |w: &Value, h: &Value| Some((w.as_f64()? as f32, h.as_f64()? as f32)).filter(|(w, h)| *w > 0.0 && *h > 0.0);
    pair(&ask["size"][0], &ask["size"][1]).or_else(|| pair(&ask["outputs"][0]["width"], &ask["outputs"][0]["height"]))
}

/// #EDE-322: the request the compositor started this process for: its
/// end of the asker's socket and the request's bytes. Without the
/// compositor's channel, its Wayland connection, or a prompt of `want` on
/// that channel, nothing shows and the process exits 3.
fn compositor_request(want: ede_protocol::prompt::SealedPrompt) -> (std::os::unix::net::UnixStream, Vec<u8>, String) {
    let mode = want.mode();
    if !control::held() {
        not_started_by_the_compositor(mode, "no channel");
    }
    if !handed_wayland() {
        not_started_by_the_compositor(mode, "no Wayland connection from the compositor");
    }
    let taken = control::with(|c| c.take_sealed_request(), || Err(ede_protocol::Error::Protocol("no channel".into())));
    let (fd, controllable) = match taken {
        Ok((prompt, fd, controllable)) if prompt == want => (fd, controllable),
        Ok((prompt, ..)) => not_started_by_the_compositor(mode, &format!("it was started for {}", prompt.mode())),
        Err(e) => not_started_by_the_compositor(mode, &format!("the compositor did not start it for a prompt: {e}")),
    };
    let mut socket = std::os::unix::net::UnixStream::from(fd);
    match ede_protocol::prompt::request(&mut socket) {
        Ok(Some(request)) => (socket, request, ede_protocol::prompt::warning_line(&controllable)),
        // The asker went before it asked.
        _ => exit(1),
    }
}

/// Review hardening: a consent's body is shown up to this many characters
/// (its title as every name, [`ede_secrets::policy::MAX_TEXT`]).
const CONSENT_BODY_MAX: usize = 600;

/// A question; the answer (`allow` / `deny`) back over the compositor's
/// socket, the exit code 0 or 1. Allow counts only as the person's
/// ([`secret::answered_by_person`]: their click, or once armed their own
/// Tab and Enter; the compositor drops virtual devices' input on it):
/// never on a focus nobody moved. Escape denies.
fn consent(args: &[String]) {
    if !args.is_empty() {
        usage();
    }
    let (socket, request, warning) = compositor_request(ede_protocol::prompt::SealedPrompt::Consent);
    let Ok(question) = serde_json::from_slice::<ede_protocol::prompt::Consent>(&request) else {
        eprintln!("exponential-sealed consent: a request it cannot read; nothing is shown");
        exit(4);
    };
    if question.title.is_empty() {
        eprintln!("exponential-sealed consent: a question without a title; nothing is shown");
        exit(4);
    }
    ask_press(CONSENT, socket, question.title, question.body, "Allow", warning);
}

/// #EXP-2804: the compositor's per-run screen question: fixed words
/// around the run's label (the display rule's), Don't allow or Allow for
/// this run; answered as consent is.
fn screen_run() {
    use ede_protocol::prompt::screen_run;
    let (socket, request, warning) = compositor_request(ede_protocol::prompt::SealedPrompt::ScreenRun);
    let Ok(question) = serde_json::from_slice::<screen_run::Question>(&request) else {
        eprintln!("exponential-sealed screen_run: a request it cannot read; nothing is shown");
        exit(4);
    };
    let summary = ede_secrets::policy::shown_text_up_to(&question.summary, screen_run::SUMMARY_MAX).0;
    let session = ede_secrets::policy::shown_text_up_to(&question.session, 8).0;
    // #EXP-2818: a question that also covers screen memory says so, in
    // the protocol's fixed words.
    // A voice conversation's question (#EXP-2818) has its own body and
    // allowing button, the protocol's too.
    let shown = screen_run::Question { session, ..question };
    ask_press(SCREEN_RUN, socket, screen_run::TITLE.to_string(), screen_run::body_of(&summary, &shown), screen_run::allow_of(&shown), warning);
}

/// A press prompt of `doc` (consent's layout): its answer on `socket`, the
/// exit code 0 (allow), [`ede_protocol::prompt::EXIT_DECLINED`] (the
/// person's no) or 1 (no answer).
fn ask_press(doc: &'static str, mut socket: std::os::unix::net::UnixStream, title: String, body: String, allow: &'static str, warning: String) {
    let question = ede_protocol::prompt::Consent::new(title, body);
    run_app(move |cx| {
        let (acts_tx, acts_rx) = mpsc::channel::<Act>();
        // #EDE-322: as the secret prompt's Approve ([`secret::guard_keys`]):
        // the person's click, or once armed their own Tab then Enter;
        // Escape denies.
        secret::guard_keys(cx, acts_tx.clone(), || Act::Call { name: "sealed_answer".into(), args: json!({"answer": "deny"}) }, true);
        // Review hardening: the secret prompt's display rule; the labels are
        // the document's own, never the asker's.
        let title = ede_secrets::policy::shown_text(&question.title).0;
        let body = if question.body.is_empty() { String::new() } else { ede_secrets::policy::shown_text_up_to(&question.body, CONSENT_BODY_MAX).0 };
        let open = open(doc, json!({"title": title, "body": body, "allow": allow, "warning": warning}), acts_tx, None, cx);
        if open.is_none() {
            exit(1);
        }
        cx.spawn(async move |cx| {
            loop {
                while let Ok(act) = acts_rx.try_recv() {
                    if let Act::Call { name, args } = act {
                        if name == "sealed_answer" {
                            let answer = if args.get("answer").and_then(Value::as_str) == Some("allow") { "allow" } else { "deny" };
                            if answer == "allow" && !secret::answered_by_person() {
                                tracing::warn!("an allowing press without the person's click or keys was ignored");
                                continue;
                            }
                            let written = ede_protocol::prompt::answer(&mut socket, answer.as_bytes());
                            secret::leave(match (written.is_ok(), answer) {
                                (true, "allow") => 0,
                                (true, _) => ede_protocol::prompt::EXIT_DECLINED,
                                (false, _) => 1,
                            });
                        }
                    }
                }
                cx.background_executor().timer(Duration::from_millis(100)).await;
            }
        })
        .detach();
    });
}

/// The screen-share chooser: a pick (several when `multiple`), the
/// remote-control switch, Share or Cancel; the answer on stdout.
fn share() {
    // #EDE-322: the ask over the compositor's socket, never stdin.
    let (mut socket, request, warning) = compositor_request(ede_protocol::prompt::SealedPrompt::Share);
    let ask: Value = serde_json::from_slice(&request).unwrap_or(json!({}));
    // The app's desktop-entry name (the portal resolves it), else its id.
    // Review hardening: every name the app or a window chose passes the
    // secret prompt's display rule.
    let shown = |s: &str| ede_secrets::policy::shown_text(s).0;
    let app = [&ask["app_name"], &ask["app_id"]].into_iter().find_map(|v| v.as_str().filter(|a| !a.is_empty())).map_or_else(|| "An app".to_string(), shown);
    let types: Vec<String> = ask["types"].as_array().map(|l| l.iter().filter_map(Value::as_str).map(String::from).collect()).unwrap_or_default();
    let multiple = ask["multiple"].as_bool().unwrap_or(false);
    let remote = ask["remote_control"].as_bool().unwrap_or(false);
    let mut outputs: Vec<Value> = ask["outputs"].as_array().map(|l| l.iter().map(|o| json!({"id": format!("output:{}", o["name"].as_str().unwrap_or("")), "label": shown(o["name"].as_str().unwrap_or("")), "detail": format!("{}×{}", o["width"], o["height"]), "selected": false})).collect()).unwrap_or_default();
    let mut windows: Vec<Value> = ask["windows"].as_array().map(|l| l.iter().map(|w| json!({"id": format!("window:{}", w["id"].as_str().unwrap_or("")), "label": shown(w["title"].as_str().or(w["app_id"].as_str()).unwrap_or("Window")), "detail": w["app_name"].as_str().or(w["app_id"].as_str()).filter(|d| !d.is_empty()).map(shown).unwrap_or_default(), "selected": false})).collect()).unwrap_or_default();
    let preselected = preselect(&ask, multiple, &mut outputs, &mut windows);
    let what = match (types.iter().any(|t| t == "monitor"), types.iter().any(|t| t == "window")) {
        (true, true) => "share a screen or a window",
        (true, false) => "share a screen",
        (false, true) => "share a window",
        (false, false) => "control the keyboard and pointer",
    };
    let title = format!("{app} wants to {what}");
    let body = if remote { "It also asks to control this desktop. Nothing is shared until you choose.".to_string() } else { "Nothing is shared until you choose.".to_string() };
    let size = ask_size(&ask);
    run_app(move |cx| {
        let (acts_tx, acts_rx) = mpsc::channel::<Act>();
        // #EDE-322: as consent: the person's click, or once armed their own
        // Tab then Enter; Escape cancels.
        secret::guard_keys(cx, acts_tx.clone(), || Act::Call { name: "sealed_answer".into(), args: json!({"answer": "cancel"}) }, true);
        let data = json!({"title": title, "body": body, "outputs": outputs.clone(), "windows": windows.clone(), "remoteControl": remote, "allow": false, "warning": warning});
        let open = Rc::new(open(SHARE, data, acts_tx, size, cx));
        if open.is_none() {
            exit(1);
        }
        let mut picks = preselected;
        let (mut outputs, mut windows) = (outputs, windows);
        cx.spawn(async move |cx| {
            loop {
                while let Ok(act) = acts_rx.try_recv() {
                    match act {
                        Act::Call { name, args } => match name.as_str() {
                            "sealed_pick" => {
                                let id = args["id"].as_str().unwrap_or("").to_string();
                                if picks.contains(&id) {
                                    picks.retain(|p| p != &id);
                                } else {
                                    if !multiple {
                                        picks.clear();
                                    }
                                    picks.push(id);
                                }
                                for list in [&mut outputs, &mut windows] {
                                    for item in list.iter_mut() {
                                        let chosen = picks.iter().any(|p| Some(p.as_str()) == item["id"].as_str());
                                        item["selected"] = json!(chosen);
                                    }
                                }
                                if let Some(o) = open.as_ref() {
                                    let (os, ws) = (outputs.clone(), windows.clone());
                                    cx.update(|cx| {
                                        set(o, "/outputs", Value::Array(os), cx);
                                        set(o, "/windows", Value::Array(ws), cx);
                                    });
                                }
                            }
                            "sealed_answer" => {
                                if args["answer"].as_str() == Some("share") && !secret::answered_by_person() {
                                    tracing::warn!("a sharing press without the person's click or keys was ignored");
                                    continue;
                                }
                                let lines = share_answer(&args, &picks);
                                let shared = args["answer"].as_str() == Some("share");
                                let written = ede_protocol::prompt::answer(&mut socket, lines.join("\n").as_bytes());
                                secret::leave(match (written.is_ok(), shared) {
                                    (true, true) => 0,
                                    (true, false) => ede_protocol::prompt::EXIT_DECLINED,
                                    (false, _) => 1,
                                });
                            }
                            _ => {}
                        },
                        _ => {}
                    }
                }
                cx.background_executor().timer(Duration::from_millis(100)).await;
            }
        })
        .detach();
    });
}

/// The chooser's answer to the portal for `sealed_answer` `args`: on
/// Share, the picks, then `allow` when the remote-control switch is on.
/// #EDE-203: the switch's state comes with Share's args (`/allow`): a
/// `Switch` sends its host no input event, so it is never read from one.
fn share_answer(args: &Value, picks: &[String]) -> Vec<String> {
    if args["answer"].as_str() != Some("share") {
        return Vec::new();
    }
    let mut lines = picks.to_vec();
    if args["allow"].as_bool() == Some(true) {
        lines.push("allow".into());
    }
    lines
}

/// #EDE-172 (D6 a): the ask's `selected` (a restored share's last picks)
/// start selected, so one click on Share shares them again; an id not
/// offered is dropped, one pick unless `multiple`.
fn preselect(ask: &Value, multiple: bool, outputs: &mut [Value], windows: &mut [Value]) -> Vec<String> {
    let offered = |id: &str| outputs.iter().chain(windows.iter()).any(|row| row["id"] == id);
    let picks: Vec<String> = ask["selected"].as_array().into_iter().flatten().filter_map(Value::as_str).filter(|&id| offered(id)).take(if multiple { usize::MAX } else { 1 }).map(String::from).collect();
    for row in outputs.iter_mut().chain(windows.iter_mut()) {
        row["selected"] = json!(picks.iter().any(|p| row["id"] == p.as_str()));
    }
    picks
}

fn main() {
    // A crash-monitor process (ede-observability) runs and exits here, and
    // only when its own argument comes first: never in a secret prompt,
    // whose first argument is `secret` (#EDE-316 S8).
    ede_observability::run_crash_monitor_if_requested();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mode = args.first().map(String::as_str).unwrap_or_default();
    let component = match mode {
        "lock" => "sealed-lock",
        "polkit" => "sealed-polkit",
        "consent" => "sealed-consent",
        "screen_run" => "sealed-screen-run",
        "share" => "sealed-share",
        "secret" => "sealed-secret",
        _ => usage(),
    };
    // #EDE-316: before this process reads anything, no other process of
    // the person attaches to it, reads its memory or opens its /proc files.
    if mode == "secret" {
        if let Err(e) = ede_protocol::process::refuse_ptrace() {
            eprintln!("exponential-sealed secret: PR_SET_DUMPABLE: {e}");
            std::process::exit(3);
        }
    }
    // #EDE-172 (P4): the channel the compositor started the lock or the
    // polkit agent with, before the crash monitor or any thread starts.
    control::take();
    // #EDE-322: what a person types into a prompt (the lock's and polkit's
    // passwords) passes the toolkit's text shaping, whose trace lines name
    // it: no `RUST_LOG` of the environment's chooses this process's lines,
    // only the fixed filter below. Before any thread starts.
    // Safety: no other thread runs yet.
    unsafe { std::env::remove_var("RUST_LOG") };
    // #ERR-29: the compositor's diagnostics (panics, errors, native
    // crashes), tagged per mode; stdout is consent's and share's answer. A
    // report says where a line was logged, never what it said.
    // #EDE-316 (review S1, S8), #EDE-322: a prompt a password is typed into
    // (the secret prompts, the lock, polkit's) reports nothing off the
    // machine (no Sentry, no minidump, no crash monitor) and logs through a
    // filter fixed in code (no dependency below WARN: a text shaper's trace
    // line carried the typed password). Consent and the share chooser keep
    // the diagnostics (`Trail::Places`: where, never what), with `RUST_LOG`
    // gone above.
    let _diagnostics = if matches!(mode, "secret" | "lock" | "polkit") {
        secret::init_log();
        None
    } else {
        let guard = ede_observability::init_with(component, "info", ede_observability::Output::Stderr, ede_observability::Trail::Places);
        ede_observability::watch_native_crashes(component);
        Some(guard)
    };
    // #EDE-322: a screen reader reads every prompt; nothing on the
    // accessibility bus acts on one (focus, press, set a value): any process
    // of the person's can be an AT-SPI client.
    gpui_linux::refuse_accessibility_actions();
    match mode {
        "lock" => lock(),
        "polkit" => polkit_agent(),
        "consent" => consent(&args[1..]),
        "screen_run" if args.len() == 1 => screen_run(),
        "screen_run" => usage(),
        "secret" if args.len() == 1 => secret::run(),
        "secret" => usage(),
        _ => share(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The host functions this binary answers (A2UI 1.0's flat names).
    const FUNCTIONS: &[&str] = &["sealed_unlock", "sealed_authenticate", "sealed_cancel", "sealed_answer", "sealed_pick", "sealed_merge"];

    fn calls(node: &Value, out: &mut Vec<String>) {
        match node {
            Value::Object(o) => {
                if let Some(call) = o.get("functionCall").and_then(|f| f.get("@call")).and_then(Value::as_str) {
                    out.push(call.to_string());
                }
                o.values().for_each(|v| calls(v, out));
            }
            Value::Array(a) => a.iter().for_each(|v| calls(v, out)),
            _ => {}
        }
    }

    /// #EDE-172 (D6 a): a restored share opens with its last picks
    /// selected; a new one with none.
    #[test]
    fn a_restored_share_opens_with_its_last_picks_selected() {
        let row = |id: &str| json!({"id": id, "selected": false});
        let ask = json!({"selected": ["window:w2", "output:gone", "output:A"]});
        let (mut outputs, mut windows) = (vec![row("output:A"), row("output:B")], vec![row("window:w2")]);
        let selected = |rows: &[Value]| rows.iter().map(|r| r["selected"] == true).collect::<Vec<_>>();
        assert_eq!(preselect(&ask, true, &mut outputs, &mut windows), ["window:w2", "output:A"]);
        assert_eq!((selected(&outputs), selected(&windows)), (vec![true, false], vec![true]));
        assert_eq!(preselect(&ask, false, &mut outputs, &mut windows), ["window:w2"]);
        assert_eq!((selected(&outputs), selected(&windows)), (vec![false, false], vec![true]));
        assert!(preselect(&json!({}), true, &mut outputs, &mut windows).is_empty());
        assert_eq!((selected(&outputs), selected(&windows)), (vec![false, false], vec![false]));
    }

    /// #EDE-203: the chooser as eUI runs it: the remote-control switch on,
    /// then Share, answers the portal `allow`; with it off, no `allow`.
    /// Cancel answers nothing.
    #[test]
    fn share_with_the_switch_on_answers_allow() {
        use eui_core::{
            measure::FixedMeasure,
            surface::{OutEvent, Surface, SurfaceOptions},
        };
        let press = |toggle: bool, button: &str| {
            let parsed: Value = serde_json::from_str(SHARE).expect("the chooser");
            let tree: NestedNode = serde_json::from_value(parsed["root"].clone()).expect("its tree");
            let mut s = Surface::new("share", SurfaceOptions::default());
            let issues = s.set_nested(tree).issues;
            assert!(issues.is_empty(), "{issues:?}");
            for (path, value) in [("/title", json!("probe wants to control the keyboard and pointer")), ("/body", json!("")), ("/outputs", json!([])), ("/windows", json!([])), ("/remoteControl", json!(true)), ("/allow", json!(false))] {
                s.set_data(path, Some(value)).unwrap();
            }
            s.set_viewport(854.0, 534.0, None);
            let mut measure = FixedMeasure { sizes: Default::default(), wrap: true };
            s.layout(&mut measure);
            if toggle {
                let switch = s.index_of("control").expect("the remote-control switch shows");
                s.event(switch, "press", None);
                s.layout(&mut measure);
            }
            let out = s.event(s.index_of(button).expect("the button"), "press", None);
            let args = out.into_iter().find_map(|e| match e {
                OutEvent::FunctionCall { name, args, .. } if name == "sealed_answer" => Some(args),
                _ => None,
            });
            share_answer(&args.expect("the button answers"), &["output:Virtual-1".to_string()])
        };
        assert_eq!(press(true, "ok"), ["output:Virtual-1", "allow"]);
        assert_eq!(press(false, "ok"), ["output:Virtual-1"], "no allow with the switch off");
        assert!(press(true, "cancel").is_empty(), "Cancel answers nothing");
    }

    /// #EDE-172 (P7): the chooser's ask says the size the prompt covers
    /// (#EDE-322: consent asks it on the compositor's channel).
    #[test]
    fn the_caller_says_the_size() {
        assert_eq!(ask_size(&json!({"size": [853, 533], "outputs": [{"width": 1, "height": 1}]})), Some((853.0, 533.0)));
        assert_eq!(ask_size(&json!({"outputs": [{"name": "A", "width": 1920, "height": 1080}]})), Some((1920.0, 1080.0)), "an older portal's ask");
        assert_eq!(ask_size(&json!({"outputs": []})), None);
    }

    /// The unlock grant is read from the descriptor the compositor passed.
    #[test]
    fn the_grant_is_read_from_the_inherited_descriptor() {
        use std::{io::Write, os::fd::IntoRawFd};
        let (read, mut write) = std::io::pipe().unwrap();
        let grant = "5e".repeat(32);
        writeln!(write, "{grant}").unwrap();
        drop(write);
        assert_eq!(grant_from(read.into_raw_fd()).map(|t| t.as_str().to_string()), Some(grant));
    }

    /// The nodes from `node` down to the one with `id`, in that order.
    fn path_to<'a>(node: &'a Value, id: &str) -> Option<Vec<&'a Value>> {
        if node["id"] == id {
            return Some(vec![node]);
        }
        node["children"].as_array()?.iter().find_map(|child| path_to(child, id)).map(|mut path| {
            path.insert(0, node);
            path
        })
    }

    /// #EDE-181: every sealed prompt's card is opaque in both modes: an
    /// opaque colour lies under it in its document (the lock's screen, the
    /// others' `backing`). The dark theme's card is translucent, so a card
    /// over nothing let the window under the prompt show through its words.
    #[test]
    fn every_sealed_card_lies_on_an_opaque_colour() {
        let theme = uicore_docs::factory_theme();
        for (name, doc) in [("lock", LOCK), ("polkit", POLKIT), ("consent", CONSENT), ("screen-run", SCREEN_RUN), ("share", SHARE), ("secret", SECRET), ("secret-password", SECRET_PASSWORD)] {
            let parsed: Value = serde_json::from_str(doc).expect(name);
            let path = path_to(&parsed["root"], "card").unwrap_or_else(|| panic!("{name} has a card"));
            for mode in [Mode::Light, Mode::Dark] {
                let colors = &theme.modes.get(mode).color;
                let opaque = path.iter().filter_map(|n| n["style"]["backgroundColor"].as_str()).any(|c| {
                    let hex = c.strip_prefix("$color.").map_or(Some(c), |token| colors.get(token).map(String::as_str)).unwrap_or_else(|| panic!("{name}: {c} is no colour"));
                    hex.get(7..9).map_or(hex.len() == 7, |alpha| alpha.eq_ignore_ascii_case("ff"))
                });
                assert!(opaque, "{name}'s card lies on nothing opaque in {mode:?}");
            }
        }
    }

    /// #EDE-312: the lock's field says Password once (its placeholder; the
    /// accessible name for assistive tech, no visible label above it), and
    /// Unlock is disabled only while the field is empty, Checking… while PAM
    /// runs, else the one button that unlocks.
    #[test]
    fn the_lock_says_password_once_and_unlock_waits_for_one() {
        let parsed: Value = serde_json::from_str(LOCK).unwrap();
        let field = path_to(&parsed["root"], "password").unwrap().pop().unwrap();
        assert_eq!(field["props"]["label"], "");
        assert_eq!(field["props"]["placeholder"], "Password");
        assert_eq!(field["@accessibility"]["label"], "Password");
        let button = |id: &str| path_to(&parsed["root"], id).unwrap().pop().unwrap().clone();
        let (waiting, unlock, checking) = (button("unlock-waiting"), button("unlock"), button("unlock-checking"));
        assert_eq!(waiting["props"]["disabled"], true);
        assert!(waiting["on"].is_null() && checking["on"].is_null(), "only the live Unlock unlocks");
        assert_eq!(unlock["on"]["press"]["functionCall"]["@call"], "sealed_unlock");
        assert_eq!(checking["props"]["loading"], true);
        assert_eq!(checking["visible"], json!({"@path": "/busy"}));
        assert_eq!(unlock["visible"], json!({"@call": "and", "args": {"values": [{"@call": "not", "args": {"value": {"@path": "/empty"}}}, {"@call": "not", "args": {"value": {"@path": "/busy"}}}]}}));
        assert_eq!(waiting["visible"], json!({"@call": "and", "args": {"values": [{"@path": "/empty"}, {"@call": "not", "args": {"value": {"@path": "/busy"}}}]}}));
        assert_eq!(parsed["data"]["empty"], true, "Unlock starts disabled");
        assert!(include_str!("main.rs").contains(r#"set(&s.open, "/empty", json!(empty), cx)"#), "the binary tells the lock when the field fills");
        for key in ["time", "date", "name", "initial", "password", "empty", "busy", "error"] {
            assert!(parsed["data"].get(key).is_some(), "the lock's data has no {key}");
        }
    }

    /// Every call a sealed document makes is one this binary handles, and
    /// the source matches each by its flat name (#VAPP-289 renamed the
    /// documents' calls; the lock screen must keep unlocking).
    #[test]
    fn the_sealed_documents_call_what_the_binary_answers() {
        let source = [include_str!("main.rs"), include_str!("secret.rs")].concat();
        for (name, doc) in [("lock", LOCK), ("polkit", POLKIT), ("consent", CONSENT), ("screen-run", SCREEN_RUN), ("share", SHARE), ("secret", SECRET), ("secret-password", SECRET_PASSWORD)] {
            let parsed: Value = serde_json::from_str(doc).expect(name);
            let mut found = Vec::new();
            calls(&parsed, &mut found);
            let found: Vec<String> = found.into_iter().filter(|c| c.starts_with("sealed")).collect();
            assert!(!found.is_empty(), "{name} calls the binary");
            for call in found {
                assert!(FUNCTIONS.contains(&call.as_str()), "{name}: {call} is not a sealed function");
                assert!(source.contains(&format!("\"{call}\"")), "{name}: the binary never matches {call}");
            }
        }
    }
}
