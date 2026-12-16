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

/// How long `on` waits for the password question's answer.
const ON_PROMPT_WAIT: std::time::Duration = std::time::Duration::from_secs(60);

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
                // A seat switched away shows the prompt to nobody: give up
                // after a bounded wait (the asked value goes back to off, so
                // a late yes turns nothing on).
                let (tx, rx) = std::sync::mpsc::channel();
                std::thread::spawn(move || {
                    let _ = tx.send(switch::store().request_on());
                });
                match rx.recv_timeout(ON_PROMPT_WAIT) {
                    Ok(Ok(())) => println!("Computer use is on."),
                    outcome => {
                        log::info!("computer-use on: not confirmed: {outcome:?}");
                        settings.computer_use = false;
                        settings.save(&path)?;
                        match outcome {
                            Err(_) => println!("Computer use stays off: no answer to the password question."),
                            Ok(_) => println!("Computer use stays off: it was not confirmed on this computer."),
                        }
                        return Ok(ExitCode::FAILURE);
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
            if switch::enforced() && switch::store().clear_pending() {
                #[cfg(target_os = "linux")]
                if switch::ede::in_agent_space() {
                    println!("Computer use is off here, but the switch cannot be locked from an agent space. Run this again from your own session.");
                    return Ok(ExitCode::FAILURE);
                }
                println!("Computer use is off here, but the switch could not be locked. Run this again from your own session.");
                return Ok(ExitCode::FAILURE);
            }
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
