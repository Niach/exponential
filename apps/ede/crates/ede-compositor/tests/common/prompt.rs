//! #EDE-322: a stand-in for `exponential-sealed consent|share` that speaks
//! the sealed prompts' wire as the real one does (no gpui): the compositor
//! starts it through [`script`], it takes its request on the channel at
//! fd 3, draws a layer on the Wayland connection at fd 4 and answers what
//! its role says. Each test binary that uses it names an ignored test
//! `role_prompt` that calls [`role`].

use std::{
    io::Write,
    os::{fd::FromRawFd, unix::net::UnixStream},
    path::{Path, PathBuf},
};

use ede_protocol::{prompt, Error};
use wayland_protocols_wlr::layer_shell::v1::client::zwlr_layer_surface_v1::Anchor;

pub const ROLE: &str = "EDE322_PROMPT_ROLE";
pub const OUT: &str = "EDE322_PROMPT_OUT";
pub const RED: u32 = 0xffff_0000;

/// A script in `dir` the compositor starts as `exponential-sealed`
/// (`<script> consent|share`): this test binary's `role_prompt` with
/// `role` (`allow`, `deny` (exit 1), `allow-abort` (Allow, then SIGABRT), `picks`, `hold`: answer nothing until
/// the asker goes),
/// what it does written to `out`.
pub fn script(dir: &Path, role: &str, out: &Path) -> String {
    let path = dir.join(format!("sealed-{role}"));
    let exe = std::env::current_exe().unwrap();
    let text = format!(
        "#!/bin/sh\nexport {ROLE}={role} {OUT}='{}' EDE322_MODE=\"$1\"\nexec '{}' --exact role_prompt --ignored --nocapture --test-threads=1\n",
        out.display(),
        exe.display()
    );
    super::exec::write_exec(&path, text);
    path.to_string_lossy().into_owned()
}

pub fn lines(out: &Path) -> Vec<String> {
    std::fs::read_to_string(out).unwrap_or_default().lines().map(String::from).collect()
}

/// The role (in the process the compositor started).
pub fn role() {
    let Ok(role) = std::env::var(ROLE) else { return };
    let out = PathBuf::from(std::env::var_os(OUT).unwrap());
    let mut file = std::fs::OpenOptions::new().create(true).append(true).open(&out).unwrap();
    let mut say = |line: String| {
        writeln!(file, "{line}").unwrap();
        file.flush().unwrap();
    };
    say(format!("mode {}", std::env::var("EDE322_MODE").unwrap_or_default()));
    let mut channel = ede_protocol::Client::inherited().expect("started with a channel").expect("the channel");
    // The Wayland connection the compositor made for it.
    let fd: i32 = std::env::var("WAYLAND_SOCKET").expect("WAYLAND_SOCKET").parse().unwrap();
    // SAFETY: the compositor handed this descriptor to this process.
    let mut wayland = super::Session::connect(unsafe { UnixStream::from_raw_fd(fd) });
    // `<role>+keyboard`: an Exclusive overlay that takes the keyboard (the
    // person's Ctrl+Alt+Delete arms it), as the real prompt does.
    let (role, keyboard) = match role.strip_suffix("+keyboard") {
        Some(r) => (r.to_string(), true),
        None => (role, false),
    };
    let layer = if keyboard {
        wayland.keyboard_layer("exponential-sealed", wayland_protocols_wlr::layer_shell::v1::client::zwlr_layer_shell_v1::Layer::Overlay, (300, 120), wayland_protocols_wlr::layer_shell::v1::client::zwlr_layer_surface_v1::KeyboardInteractivity::Exclusive)
    } else {
        wayland.layer("exponential-sealed", Anchor::Top | Anchor::Left | Anchor::Right, (0, 60), 0)
    };
    wayland.draw_layer(&layer, RED);
    wayland.roundtrip();
    let (kind, fd, controllable) = channel.take_sealed_request().expect("the compositor started it for a prompt");
    say(format!("took {}", kind.mode()));
    say(format!("controllable {controllable:?}"));
    let again = match channel.take_sealed_request() {
        Err(Error::Failed(f)) => format!("{:?}", f.code).to_lowercase(),
        other => format!("{other:?}"),
    };
    say(format!("again {again}"));
    let mut socket = UnixStream::from(fd);
    let request = prompt::request(&mut socket).unwrap().unwrap_or_default();
    say(format!("request {}", String::from_utf8_lossy(&request)));
    say("drawn".into());
    // An asker that went first (the test is over with it) reads nothing:
    // said, not a panic in this process's output.
    let answered = match role.as_str() {
        "allow" | "deny" => prompt::answer(&mut socket, role.as_bytes()),
        // #EDE-327: what a reviewer saw of the real one: Allow, then an abort at exit.
        "allow-abort" => prompt::answer(&mut socket, b"allow"),
        "picks" => prompt::answer(&mut socket, b"output:HEADLESS-1"),
        // As a prompt that refuses to start: no answer, exit 3.
        "fail" => {
            say("done".into());
            std::process::exit(3)
        }
        // Until the asker goes.
        _ => {
            let _ = prompt::request(&mut socket);
            Ok(())
        }
    };
    if let Err(e) = answered {
        say(format!("unanswered {e}"));
    }
    say("done".into());
    // As the real one: anything but a yes ends with a non-zero status
    // (review K2 rule 4 keeps that asker's next press prompt away); the
    // person's no has its own. `fail` ends as a prompt that refused to
    // start (no answer of the person's).
    if role == "deny" {
        std::process::exit(prompt::EXIT_DECLINED);
    }
    if role == "allow-abort" {
        std::process::abort();
    }
}
