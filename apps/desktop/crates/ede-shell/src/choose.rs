//! The file chooser. The desktop portal looks at `/proc/<pid>/root` of who
//! asks and refuses one it can't read, and nobody reads the shell's
//! (`control::refuse_ptrace`): a request of the shell's own never opened.
//! So `arcos-shell choose-file` asks: a process that gets nothing of the
//! shell's (two variables to find the bus, no descriptor, no secret), prints
//! the picked paths, each ended by a NUL, and ends with the answer or with
//! its stdin, which the shell holds as long as the asking window is there.

use std::collections::HashMap;
use std::ffi::OsString;
use std::io::{Read, Write};
use std::os::unix::{ffi::OsStrExt, ffi::OsStringExt, process::CommandExt};
use std::path::PathBuf;
use std::process::{Command, Output, Stdio};
use std::time::Duration;

use futures_util::future::{select, Either};
use gpui::{AnyWindowHandle, App, Task};
use zbus::blocking::{Connection, MessageIterator};
use zbus::zvariant::{OwnedObjectPath, OwnedValue, Value};

const COMMAND: &str = "choose-file";
const MULTIPLE: &str = "--multiple";
/// What finds the session bus.
const ENV: [&str; 2] = ["DBUS_SESSION_BUS_ADDRESS", "XDG_RUNTIME_DIR"];

/// The picked files; none when the person cancelled or `window`, which
/// asks, was closed (the chooser closes with it).
pub fn files(multiple: bool, window: Option<AnyWindowHandle>, cx: &mut App) -> Task<Result<Vec<PathBuf>, String>> {
    cx.spawn(async move |cx| {
        let mut helper = command(multiple).spawn().map_err(|e| e.to_string())?;
        let held = helper.stdin.take();
        let mut answer = Box::pin(blocking::unblock(move || helper.wait_with_output()));
        loop {
            let tick = Box::pin(cx.background_executor().timer(Duration::from_millis(250)));
            match select(answer, tick).await {
                Either::Left((out, _)) => return out.map_err(|e| e.to_string()).and_then(picked),
                Either::Right((_, waiting)) => answer = waiting,
            }
            if window.is_some_and(|window| window.update(cx, |_, _, _| ()).is_err()) {
                drop(held);
                let _ = answer.await;
                return Ok(Vec::new());
            }
        }
    })
}

fn command(multiple: bool) -> Command {
    let mut command = Command::new("/proc/self/exe");
    command.arg(COMMAND).args(multiple.then_some(MULTIPLE)).env_clear().envs(ENV.iter().filter_map(|name| Some((name, std::env::var_os(name)?))));
    command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
    // Safety: one system call between fork and exec. Every descriptor but
    // the three above closes on exec, also one a library left open.
    unsafe {
        command.pre_exec(|| match libc::syscall(libc::SYS_close_range, 3, libc::c_uint::MAX, libc::CLOSE_RANGE_CLOEXEC) {
            0 => Ok(()),
            _ => Err(std::io::Error::last_os_error()),
        });
    }
    command
}

/// What the helper's end says: whole absolute paths, or why there are none.
fn picked(out: Output) -> Result<Vec<PathBuf>, String> {
    if !out.status.success() {
        let why = String::from_utf8_lossy(&out.stderr).trim().to_string();
        return Err(if why.is_empty() { "It closed unexpectedly.".into() } else { why });
    }
    Ok(out.stdout.split_inclusive(|b| *b == 0).filter_map(|path| path.strip_suffix(&[0])).map(|path| PathBuf::from(OsString::from_vec(path.to_vec()))).filter(|path| path.is_absolute()).collect())
}

/// The helper: called first in `main`, before anything of the shell's.
pub fn run_if_asked() {
    let mut args = std::env::args().skip(1);
    if args.next().as_deref() != Some(COMMAND) {
        return;
    }
    let multiple = args.any(|a| a == MULTIPLE);
    // The window that asked, or the shell, is gone: so is the request (the
    // portal closes the chooser of who left the bus).
    std::thread::spawn(|| {
        let _ = std::io::stdin().read_to_end(&mut Vec::new());
        std::process::exit(0);
    });
    let done = Connection::session().map_err(|e| e.to_string()).and_then(|bus| ask(&bus, multiple)).and_then(|paths| {
        let out: Vec<u8> = paths.iter().flat_map(|path| path.as_os_str().as_bytes().iter().copied().chain([0])).collect();
        std::io::stdout().write_all(&out).and_then(|()| std::io::stdout().flush()).map_err(|e| e.to_string())
    });
    if let Err(e) = &done {
        eprintln!("{e}");
    }
    std::process::exit(done.is_err() as i32);
}

fn ask(bus: &Connection, multiple: bool) -> Result<Vec<PathBuf>, String> {
    const PORTAL: &str = "org.freedesktop.portal.Desktop";
    let failed = |e: zbus::Error| match e {
        zbus::Error::MethodError(_, Some(message), _) => message,
        e => e.to_string(),
    };
    // The answer may come before the call returns: listened for first, at
    // the path the portal makes of our name and token.
    let token = format!("arcos{}", std::process::id());
    let name = bus.unique_name().ok_or("no name on the session bus")?.trim_start_matches(':').replace('.', "_");
    let request = format!("/org/freedesktop/portal/desktop/request/{name}/{token}");
    let rule = zbus::MatchRule::builder().msg_type(zbus::message::Type::Signal).interface("org.freedesktop.portal.Request").and_then(|r| r.member("Response")).and_then(|r| r.path(request)).map_err(failed)?.build();
    let mut answers = MessageIterator::for_match_rule(rule, bus, None).map_err(failed)?;
    let options = HashMap::from([("handle_token", Value::from(token)), ("modal", Value::from(true)), ("multiple", Value::from(multiple))]);
    let title = if multiple { "Open Files" } else { "Open File" };
    let _: OwnedObjectPath = bus
        .call_method(Some(PORTAL), "/org/freedesktop/portal/desktop", Some("org.freedesktop.portal.FileChooser"), "OpenFile", &("", title, options))
        .and_then(|reply| reply.body().deserialize())
        .map_err(failed)?;
    let answer = answers.next().ok_or("the session bus went away")?.map_err(failed)?;
    let (code, mut results): (u32, HashMap<String, OwnedValue>) = answer.body().deserialize().map_err(failed)?;
    match code {
        0 => {
            let uris: Vec<String> = results.remove("uris").and_then(|v| v.try_into().ok()).unwrap_or_default();
            Ok(uris.iter().filter_map(|uri| crate::desktop_files::uri_path(uri)).collect())
        }
        // Cancelled.
        1 => Ok(Vec::new()),
        _ => Err("the file chooser did not open".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dbus::private_bus::PrivateBus;

    /// Answers as told, at the path the caller's token names.
    struct Portal(u32, Vec<&'static str>);

    #[zbus::interface(name = "org.freedesktop.portal.FileChooser")]
    impl Portal {
        async fn open_file(&self, #[zbus(header)] header: zbus::message::Header<'_>, #[zbus(connection)] bus: &zbus::Connection, _parent: String, _title: String, options: HashMap<String, OwnedValue>) -> zbus::fdo::Result<OwnedObjectPath> {
            if self.0 == 9 {
                return Err(zbus::fdo::Error::AccessDenied("Portal operation not allowed".into()));
            }
            let sender = header.sender().unwrap().to_string();
            let token: String = options["handle_token"].try_clone().unwrap().try_into().unwrap();
            let path = format!("/org/freedesktop/portal/desktop/request/{}/{token}", sender.trim_start_matches(':').replace('.', "_"));
            let results = HashMap::from([("uris", Value::from(self.1.clone()))]);
            bus.emit_signal(Some(sender.as_str()), path.as_str(), "org.freedesktop.portal.Request", "Response", &(self.0, results)).await.unwrap();
            Ok(path.try_into().unwrap())
        }
    }

    fn asked(code: u32, uris: Vec<&'static str>) -> Result<Vec<PathBuf>, String> {
        let bus = PrivateBus::start();
        let _portal = bus.builder().unwrap().name("org.freedesktop.portal.Desktop").unwrap().serve_at("/org/freedesktop/portal/desktop", Portal(code, uris)).unwrap().build().unwrap();
        ask(&bus.builder().unwrap().build().unwrap(), true)
    }

    #[test]
    fn what_the_helper_prints_is_read_as_paths_only() {
        use std::os::unix::process::ExitStatusExt;
        let out = |status: i32, stdout: &[u8], stderr: &str| picked(Output { status: std::process::ExitStatus::from_raw(status), stdout: stdout.to_vec(), stderr: stderr.into() });
        assert_eq!(out(0, b"/a b\0/line\nbreak\0/\xff\0", ""), Ok(vec!["/a b".into(), "/line\nbreak".into(), PathBuf::from(OsString::from_vec(b"/\xff".to_vec()))]));
        assert_eq!(out(0, b"", ""), Ok(vec![]), "cancelled");
        assert_eq!(out(0, b"relative\0/cut off", ""), Ok(vec![]));
        assert_eq!(out(1 << 8, b"/a\0", "refused\n"), Err("refused".into()));
        assert_eq!(out(11, b"", ""), Err("It closed unexpectedly.".into()), "a crash");
    }

    #[test]
    fn the_helper_is_told_how_to_find_the_bus_and_nothing_else() {
        let command = command(true);
        assert_eq!(command.get_args().collect::<Vec<_>>(), [COMMAND, MULTIPLE]);
        assert!(command.get_envs().all(|(name, _)| ENV.iter().any(|n| *n == name)));
    }

    #[test]
    fn the_picked_files_come_back_and_a_refusal_says_why() {
        assert_eq!(asked(0, vec!["file:///home/a/My%20screen.icc", "file:///b%0Ac"]), Ok(vec!["/home/a/My screen.icc".into(), "/b\nc".into()]));
        assert_eq!(asked(1, vec![]), Ok(vec![]), "cancelled");
        assert!(asked(2, vec![]).is_err());
        assert_eq!(asked(9, vec![]), Err("Portal operation not allowed".into()));
    }
}
