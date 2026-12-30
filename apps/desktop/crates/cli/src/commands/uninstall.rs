//! `uninstall` — the mirror of install.sh: stop and remove the daemon
//! service, then delete this binary. Signed-in accounts and settings are
//! deliberately KEPT — the data dir is shared with the desktop app, so
//! wiping it would sign the desktop out too. `exponential logout` must run
//! while the binary still exists.

use std::process::ExitCode;

use anyhow::Context as _;

use super::{daemon, reject_unknown_flags, take_flag, CommandResult};
use crate::{context, term};

pub fn run(args: &[String]) -> CommandResult {
    let mut args = args.to_vec();
    let yes = take_flag(&mut args, "--yes") || take_flag(&mut args, "-y");
    reject_unknown_flags(&args)?;

    let exe = std::env::current_exe().context("resolve the running binary path")?;
    if !yes {
        if !term::stdin_is_tty() {
            anyhow::bail!("no terminal to confirm on — re-run with `--yes`");
        }
        println!(
            "This removes the daemon service (if installed) and deletes {}.",
            exe.display()
        );
        println!("Signed-in accounts are kept (the data dir is shared with the desktop app) —");
        println!("run `exponential logout` first if you want to sign out.");
        let answer = term::prompt_line("Uninstall? [y/N] ")?;
        if !matches!(answer.trim().to_lowercase().as_str(), "y" | "yes") {
            println!("Aborted.");
            return Ok(ExitCode::FAILURE);
        }
    }

    daemon::remove_service()?;
    // The service stop covers managed daemons; a hand-started
    // `exponential daemon` keeps running from the unlinked inode.
    if let Some(pid) = daemon::daemon_pid(&context::data_dir()) {
        println!("A daemon is still running (pid {pid}) — stop it or it lives until reboot.");
    }
    // #EXP-2161: members' Assistants end with the host (saved by this binary).
    crate::members::teardown(&context::data_dir(), None);
    // The ARC app's note that it brought this binary (arc-tray's `NOTE`):
    // the next one may be somebody else's.
    let _ = std::fs::remove_file(exe.with_file_name(".exponential-from-arc"));
    updater::delete_running_exe(&exe)?;
    remove_second_name(&exe);
    #[cfg(windows)]
    daemon::remove_beside(&exe);
    println!("Deleted {}.", exe.display());
    if cfg!(windows) {
        println!("Reinstall any time: irm https://exponential.at/install.ps1 | iex");
    } else {
        println!("Reinstall any time: curl -fsSL https://exponential.at/install.sh | sh");
    }
    Ok(ExitCode::SUCCESS)
}

/// `arcd` beside it, when it is this program's other name (install.sh) and
/// not a program of its own.
fn remove_second_name(exe: &std::path::Path) {
    let link = exe.with_file_name(super::arc::ARCD);
    if std::fs::read_link(&link).is_ok_and(|to| link.with_file_name(to) == exe) {
        let _ = std::fs::remove_file(&link);
    }
}

#[cfg(all(test, unix))]
mod tests {
    #[test]
    fn only_our_own_second_name_goes() {
        let dir = std::env::temp_dir().join(format!("exp-second-name-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (exe, link) = (dir.join("exponential"), dir.join("arcd"));
        let there = || std::fs::symlink_metadata(&link).is_ok();
        for ours in [exe.clone(), "exponential".into()] {
            std::os::unix::fs::symlink(ours, &link).unwrap();
            super::remove_second_name(&exe);
            assert!(!there());
        }
        std::os::unix::fs::symlink("/opt/arcd", &link).unwrap();
        super::remove_second_name(&exe);
        assert!(there(), "another program's");
        std::fs::remove_file(&link).unwrap();
        std::fs::write(&link, "a program").unwrap();
        super::remove_second_name(&exe);
        assert!(there(), "an older arcd");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
