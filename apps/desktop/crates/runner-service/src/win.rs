//! Named kernel objects of the signed-in user's own session (`Local\`).

use std::ffi::OsString;
use std::io;
use std::os::windows::ffi::OsStringExt as _;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::os::windows::process::CommandExt as _;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::ptr::null;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::{SetHandleInformation, HANDLE, HANDLE_FLAG_INHERIT, WAIT_OBJECT_0, WAIT_TIMEOUT};
use windows_sys::Win32::System::Console::{
    GetConsoleMode, GetStdHandle, SetConsoleMode, ENABLE_ECHO_INPUT, STD_INPUT_HANDLE,
};
use windows_sys::Win32::System::Threading::{
    CreateEventW, CreateMutexW, GetExitCodeProcess, OpenEventW, OpenMutexW, OpenProcess, QueryFullProcessImageNameW, SetEvent, TerminateProcess, WaitForMultipleObjects,
    WaitForSingleObject, CREATE_NO_WINDOW, EVENT_MODIFY_STATE, INFINITE, PROCESS_QUERY_LIMITED_INFORMATION,
    PROCESS_NAME_WIN32, PROCESS_SYNCHRONIZE, PROCESS_TERMINATE, SYNCHRONIZATION_SYNCHRONIZE,
};

use crate::{Keeper, Next, EXE, SERVICE_ARG, SUPERVISED_FLAG};

const SERVICE_STOP: &str = "Local\\exponential-service-stop";
const SERVICE_LOCK: &str = "Local\\exponential-service";

fn wide(name: &str) -> Vec<u16> {
    name.encode_utf16().chain([0]).collect()
}

fn owned(handle: HANDLE) -> io::Result<OwnedHandle> {
    if handle.is_null() {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: a fresh handle nobody else owns.
    Ok(unsafe { OwnedHandle::from_raw_handle(handle) })
}

/// An auto-reset event, created or opened.
pub struct Event(OwnedHandle);

impl Event {
    fn create(name: &str) -> io::Result<Self> {
        // SAFETY: `name` outlives the call and ends in 0.
        owned(unsafe { CreateEventW(null(), 0, 0, wide(name).as_ptr()) }).map(Event)
    }

    /// Sets the event `name`; false when nobody has it open.
    fn set(name: &str) -> bool {
        // SAFETY: as above.
        let Ok(event) = owned(unsafe { OpenEventW(EVENT_MODIFY_STATE, 0, wide(name).as_ptr()) }) else {
            return false;
        };
        // SAFETY: a live event handle.
        unsafe { SetEvent(event.as_raw_handle()) != 0 }
    }
}

fn stop_name(pid: u32) -> String {
    format!("Local\\exponential-stop-{pid}")
}

/// Asks the runner process `pid` to end as SIGTERM does on Unix; false when
/// it doesn't listen (it is gone, or only starting).
pub fn request_stop(pid: u32) -> bool {
    Event::set(&stop_name(pid))
}

/// Calls `stop` when another process asks this one to end.
pub fn on_stop_request(stop: fn()) -> io::Result<()> {
    let event = Event::create(&stop_name(std::process::id()))?;
    std::thread::Builder::new().name("stop-request".into()).spawn(move || loop {
        // SAFETY: the thread owns the handle.
        if unsafe { WaitForSingleObject(event.0.as_raw_handle(), INFINITE) } != WAIT_OBJECT_0 {
            return;
        }
        stop();
    })?;
    Ok(())
}

/// The processes started by [`spawn_kept`]: an open handle keeps the exit
/// code readable by pid.
static KEPT: Mutex<Vec<Child>> = Mutex::new(Vec::new());

/// Starts `command` without a console window and keeps its exit code for
/// [`exited`].
pub fn spawn_kept(command: &mut Command) -> io::Result<u32> {
    let child = command.creation_flags(CREATE_NO_WINDOW).spawn()?;
    let pid = child.id();
    KEPT.lock().unwrap_or_else(|e| e.into_inner()).push(child);
    Ok(pid)
}

/// `Some(exit code)` once `pid` ended (`None` inside = it is gone and was
/// not started here).
pub fn exited(pid: u32) -> Option<Option<i32>> {
    let status = exit_status(pid);
    if status.is_some() {
        KEPT.lock().unwrap_or_else(|e| e.into_inner()).retain(|child| child.id() != pid);
    }
    status
}

/// Whether a process `pid` runs.
pub fn alive(pid: u32) -> bool {
    pid != 0 && exit_status(pid).is_none()
}

/// Ends `pid` without asking it.
pub fn kill(pid: u32) -> bool {
    // SAFETY: plain calls on a pid and the handle it opened.
    unsafe { owned(OpenProcess(PROCESS_TERMINATE, 0, pid)).is_ok_and(|process| TerminateProcess(process.as_raw_handle(), 1) != 0) }
}

/// The file `pid` runs.
pub fn image(pid: u32) -> Option<PathBuf> {
    // SAFETY: the buffer and its length belong together.
    unsafe {
        let process = owned(OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid)).ok()?;
        let mut path = vec![0u16; 32 * 1024];
        let mut len = path.len() as u32;
        (QueryFullProcessImageNameW(process.as_raw_handle(), PROCESS_NAME_WIN32, path.as_mut_ptr(), &mut len) != 0)
            .then(|| PathBuf::from(OsString::from_wide(&path[..len as usize])))
    }
}

fn exit_status(pid: u32) -> Option<Option<i32>> {
    // SAFETY: plain calls on a pid and the handle it opened.
    unsafe {
        let Ok(process) = owned(OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE, 0, pid)) else {
            return Some(None);
        };
        if WaitForSingleObject(process.as_raw_handle(), 0) == WAIT_TIMEOUT {
            return None;
        }
        let mut code = 0u32;
        Some((GetExitCodeProcess(process.as_raw_handle(), &mut code) != 0).then_some(code as i32))
    }
}

/// This process' own input and output stay its own: a child inherits every
/// inheritable handle, also with its three set to null. One that outlives
/// this process would hold a pipe open whose reader waits for its end
/// (`$out = exponential daemon install 2>&1`).
fn keep_own_output() {
    for handle in [io::stdin().as_raw_handle(), io::stdout().as_raw_handle(), io::stderr().as_raw_handle()] {
        // SAFETY: a flag of this process' own handle; without one it fails.
        // `Stdio::inherit` hands on a copy, so other children still get it.
        unsafe { SetHandleInformation(handle, HANDLE_FLAG_INHERIT, 0) };
    }
}

/// Starts the launcher `exe`; `args` go to the daemon. Returns at once.
pub fn start_service(exe: &Path, log: &Path, args: &[String]) -> io::Result<()> {
    keep_own_output();
    Command::new(exe)
        .args(own_arg(exe))
        .arg(log)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map(drop)
}

/// What makes `exe` the launcher: [`EXE`] is nothing else, the desktop app
/// is told ([`SERVICE_ARG`]).
pub fn own_arg(exe: &Path) -> Option<&'static str> {
    (!exe.file_name().is_some_and(|name| name.eq_ignore_ascii_case(EXE))).then_some(SERVICE_ARG)
}

/// The launcher: keeps `<daemon> daemon` running until it ends by itself or
/// [`stop_service`] is called.
pub fn keep(daemon: &Path, log: &Path, args: &[OsString]) {
    /// Longer than the daemon's own quit (80 s for its workers).
    const HANDOVER: Duration = Duration::from_secs(100);

    let Ok(Some(place)) = Place::take(HANDOVER) else { return };
    let mut keeper = Keeper::default();
    loop {
        let output = || {
            std::fs::OpenOptions::new().create(true).append(true).open(log).map_or_else(|_| Stdio::null(), Stdio::from)
        };
        let started = Instant::now();
        let child = Command::new(daemon)
            .args(["daemon", SUPERVISED_FLAG])
            .args(args)
            .stdin(Stdio::null())
            .stdout(output())
            .stderr(output())
            .creation_flags(CREATE_NO_WINDOW)
            .spawn();
        let status = match child {
            Ok(mut child) => {
                if place.stop_asked(Some(&child), None) {
                    // One that only starts has no ear yet.
                    while !request_stop(child.id()) && started.elapsed() < Duration::from_secs(10) {
                        if matches!(child.try_wait(), Ok(Some(_))) {
                            return;
                        }
                        std::thread::sleep(Duration::from_millis(100));
                    }
                    while still_runs(&mut child, HANDOVER) {
                        let _ = child.kill();
                    }
                    return;
                }
                child.wait().ok().and_then(|status| status.code())
            }
            Err(_) => None,
        };
        match keeper.ended(status, started.elapsed()) {
            Next::Stop => return,
            Next::StartIn(wait) if place.stop_asked(None, Some(wait)) => return,
            Next::StartIn(_) => {}
        }
    }

    /// Whether `child` still runs after `patience`.
    fn still_runs(child: &mut std::process::Child, patience: Duration) -> bool {
        let until = Instant::now() + patience;
        while Instant::now() < until {
            if !matches!(child.try_wait(), Ok(None)) {
                return false;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        true
    }
}

/// Asks the running launcher to stop its daemon and end; false when none runs.
pub fn stop_service() -> bool {
    Event::set(SERVICE_STOP)
}

/// Whether a launcher is there, also one that waits for another's place: it
/// would start the daemon again once that one stopped.
pub fn launcher_runs() -> bool {
    // SAFETY: `name` outlives the call; the handle is checked and closed.
    owned(unsafe { OpenMutexW(SYNCHRONIZATION_SYNCHRONIZE, 0, wide(SERVICE_LOCK).as_ptr()) }).is_ok()
}

/// The launcher's place: one per signed-in user.
pub struct Place {
    stop: Event,
    _lock: OwnedHandle,
}

impl Place {
    /// Waits up to `patience` for a launcher that is ending; `None` = one
    /// keeps running.
    pub fn take(patience: Duration) -> io::Result<Option<Place>> {
        // SAFETY: `name` outlives the call; the handle is checked.
        let lock = owned(unsafe { CreateMutexW(null(), 0, wide(SERVICE_LOCK).as_ptr()) })?;
        // SAFETY: a live mutex handle. An abandoned one is taken as well.
        if unsafe { WaitForSingleObject(lock.as_raw_handle(), patience.as_millis() as u32) } == WAIT_TIMEOUT {
            return Ok(None);
        }
        Ok(Some(Place { stop: Event::create(SERVICE_STOP)?, _lock: lock }))
    }

    /// Whether a stop was asked for before `child` ended or `wait` was over.
    pub fn stop_asked(&self, child: Option<&Child>, wait: Option<Duration>) -> bool {
        let mut handles = vec![self.stop.0.as_raw_handle()];
        handles.extend(child.map(|child| child.as_raw_handle()));
        let millis = wait.map_or(INFINITE, |wait| wait.as_millis() as u32);
        // SAFETY: live handles for the whole call.
        let woke = unsafe { WaitForMultipleObjects(handles.len() as u32, handles.as_ptr(), 0, millis) };
        woke == WAIT_OBJECT_0
    }
}

/// Runs `read` with the terminal's echo off (as it is when stdin is none).
pub fn without_echo<T>(read: impl FnOnce() -> T) -> T {
    // SAFETY: the process's own stdin handle; a mode is only set when read.
    unsafe {
        let stdin = GetStdHandle(STD_INPUT_HANDLE);
        let mut mode = 0;
        let quiet = GetConsoleMode(stdin, &mut mode) != 0 && SetConsoleMode(stdin, mode & !ENABLE_ECHO_INPUT) != 0;
        let value = read();
        if quiet {
            SetConsoleMode(stdin, mode);
        }
        value
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stop_reaches_the_process_that_listens() {
        static ASKED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
        let me = std::process::id();
        assert!(!request_stop(me));
        on_stop_request(|| ASKED.store(true, std::sync::atomic::Ordering::SeqCst)).unwrap();
        assert!(request_stop(me));
        std::thread::sleep(Duration::from_millis(500));
        assert!(ASKED.load(std::sync::atomic::Ordering::SeqCst));
    }

    #[test]
    fn an_exit_code_outlives_its_process() {
        let pid = spawn_kept(Command::new("cmd").args(["/C", "exit 75"])).unwrap();
        let status = loop {
            if let Some(status) = exited(pid) {
                break status;
            }
            std::thread::sleep(Duration::from_millis(50));
        };
        assert_eq!(status, Some(75));
        assert!(alive(std::process::id()) && image(std::process::id()).is_some());
    }

    #[test]
    fn one_launcher_at_a_time() {
        assert!(!launcher_runs());
        let place = Place::take(Duration::ZERO).unwrap().unwrap();
        assert!(launcher_runs());
        let second = std::thread::spawn(|| Place::take(Duration::ZERO).unwrap().is_none());
        assert!(second.join().unwrap());
        assert!(!place.stop_asked(None, Some(Duration::ZERO)));
        assert!(stop_service());
        assert!(place.stop_asked(None, Some(Duration::from_secs(1))));
        drop(place);
        assert!(!launcher_runs());
    }
}
