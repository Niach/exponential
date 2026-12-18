//! `exponential-service.exe <log file> [daemon arguments…]`: starts at
//! sign-in (`exponential daemon install` writes the Run value) and keeps
//! `exponential.exe daemon` running, without a window.
#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(windows)]
fn main() {
    use std::process::{Command, Stdio};
    use std::time::{Duration, Instant};

    use runner_service::{win, Keeper, Next, SUPERVISED_FLAG};
    use std::os::windows::process::CommandExt as _;

    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    /// Longer than the daemon's own quit (80 s for its workers).
    const HANDOVER: Duration = Duration::from_secs(100);

    let mut args = std::env::args_os().skip(1);
    let Some(log) = args.next() else { std::process::exit(2) };
    let daemon_args: Vec<_> = args.collect();
    let Some(daemon) = std::env::current_exe().ok().map(|exe| exe.with_file_name("exponential.exe")) else {
        std::process::exit(1)
    };
    let Ok(Some(place)) = win::Place::take(HANDOVER) else { return };
    let mut keeper = Keeper::default();
    loop {
        let output = || {
            std::fs::OpenOptions::new().create(true).append(true).open(&log).map_or_else(|_| Stdio::null(), Stdio::from)
        };
        let started = Instant::now();
        let child = Command::new(&daemon)
            .args(["daemon", SUPERVISED_FLAG])
            .args(&daemon_args)
            .stdin(Stdio::null())
            .stdout(output())
            .stderr(output())
            .creation_flags(CREATE_NO_WINDOW)
            .spawn();
        let status = match child {
            Ok(mut child) => {
                if place.stop_asked(Some(&child), None) {
                    // One that only starts has no ear yet.
                    while !win::request_stop(child.id()) && started.elapsed() < Duration::from_secs(10) {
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

#[cfg(not(windows))]
fn main() {
    eprintln!("exponential-service is Windows' launcher of the daemon; here `exponential daemon install` uses the system's own.");
    std::process::exit(2);
}
