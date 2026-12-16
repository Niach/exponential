//! `exponential computer-use on|off|status` — this machine's Computer use
//! switch (#EXP-2805 route c).
//!
//! Where the switch is held (`coding::computer_switch`), `on` asks for it
//! and PRINTS the one root command that confirms it, for the person to run
//! with their own `sudo`: this binary sits in a folder its user can write,
//! so it never runs as root itself. Under Exponential Desktop `on` raises
//! the polkit prompt instead (`pkexec` runs eDE's root-owned helper; a no
//! leaves the switch off). `off` needs no password: it drops the
//! confirmation at once.

use std::process::ExitCode;

use coding::computer_switch::{self as switch, Switch};

use super::CommandResult;
use crate::context;

const USAGE: &str = "usage: exponential computer-use on|off|status";

pub fn run(args: &[String]) -> CommandResult {
    let [verb] = args else { anyhow::bail!(USAGE) };
    let path = coding::Settings::default_path(&context::data_dir());
    let mut settings = coding::Settings::load(&path);
    match verb.as_str() {
        "on" => {
            if !settings.computer_use {
                settings.computer_use = true;
                settings.save(&path)?;
            }
            if !switch::enforced() || switch::store().held() {
                println!("Computer use is on.");
            } else if cfg!(target_os = "linux") {
                // Exponential Desktop: the polkit prompt asks for the
                // administrator's password (pkexec, never this binary as root).
                match switch::store().request_on() {
                    Ok(()) => println!("Computer use is on."),
                    Err(why) => {
                        log::info!("computer-use on: not confirmed: {why:?}");
                        settings.computer_use = false;
                        settings.save(&path)?;
                        println!("Computer use stays off: it was not confirmed on this computer.");
                    }
                }
            } else {
                println!("To turn Computer use on, confirm it on this Mac: run this in Terminal (it asks for your password):\n");
                println!("sudo {}", switch::root_command(uid()));
            }
        }
        "off" => {
            if settings.computer_use {
                settings.computer_use = false;
                settings.save(&path)?;
            }
            switch::settle(false);
            println!("Computer use is off.");
        }
        "status" => {
            let enforced = switch::enforced();
            let held = enforced && switch::store().held();
            let state = switch::state_of(enforced, settings.computer_use, held);
            println!(
                "{}",
                match state {
                    Switch::On => "Computer use is on.",
                    Switch::Off => "Computer use is off.",
                    Switch::NeedsConfirm if cfg!(target_os = "linux") => "Computer use is not confirmed on this computer yet (`exponential computer-use on` asks for it).",
                    Switch::NeedsConfirm => "Computer use is not confirmed on this Mac yet (`exponential computer-use on` prints how).",
                }
            );
        }
        _ => anyhow::bail!(USAGE),
    }
    Ok(ExitCode::SUCCESS)
}

#[cfg(unix)]
fn uid() -> u32 {
    // SAFETY: getuid cannot fail.
    unsafe { libc::getuid() }
}

#[cfg(not(unix))]
fn uid() -> u32 {
    0
}
