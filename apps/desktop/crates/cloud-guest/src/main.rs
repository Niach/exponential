//! `exponential-cloud-guest boot|agent` (apps/cloud-image's systemd units).

use std::process::ExitCode;

const USAGE: &str = "usage: exponential-cloud-guest boot|agent|version";

fn main() -> ExitCode {
    let command = std::env::args().nth(1).unwrap_or_default();
    let result = match command.as_str() {
        #[cfg(unix)]
        "boot" => cloud_guest::boot::run(&cloud_guest::boot::Paths::default()),
        #[cfg(target_os = "linux")]
        "agent" => cloud_guest::agent::run(),
        "version" => {
            println!("{}", env!("CARGO_PKG_VERSION"));
            Ok(())
        }
        _ => {
            eprintln!("{USAGE}");
            return ExitCode::from(2);
        }
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("cloud-guest: {err:#}");
            ExitCode::FAILURE
        }
    }
}
