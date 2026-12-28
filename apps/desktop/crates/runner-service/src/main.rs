//! `exponential-service.exe <log file> [daemon arguments…]`: starts at
//! sign-in (`exponential daemon install` writes the Run value) and keeps
//! `exponential.exe daemon` running, without a window
//! ([`runner_service::win::keep`]).
#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(windows)]
fn main() {
    let mut args = std::env::args_os().skip(1);
    let Some(log) = args.next() else { std::process::exit(2) };
    let Some(daemon) = std::env::current_exe().ok().map(|exe| exe.with_file_name("exponential.exe")) else {
        std::process::exit(1)
    };
    runner_service::win::keep(&daemon, log.as_ref(), &args.collect::<Vec<_>>());
}

#[cfg(not(windows))]
fn main() {
    eprintln!("exponential-service is Windows' launcher of the daemon; here `exponential daemon install` uses the system's own.");
    std::process::exit(2);
}
