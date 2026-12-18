//! `exponential sweep-target [--if-low] [--dry-run] [<target-dir>]` — the
//! shared cargo target sweep (#EXP-1865, `coding::cargo_target_gc`) on
//! demand. `scripts/lanes/lane.sh` runs it with `--if-low` before a lane's
//! build: a no-op unless the target's disk is under `cargoSweep.freeDiskGb`
//! (and the setting is on). Without a dir it takes `$CARGO_TARGET_DIR`, else
//! every clone's shared target under the repos root. The sweep is recorded
//! for the doctor's `Build cache` row exactly like the daemon's. #EXP-2518:
//! then the disk keeper (`coding::disk_keeper`: unused triples, stale
//! DerivedData, ended sessions' temp dirs): `--if-low` on its shared
//! cadence, without it now (both only near or under the floor).

use std::path::PathBuf;
use std::process::ExitCode;

use coding::cargo_target_gc::{self, Config};

use super::{reject_unknown_flags, take_flag, CommandResult};
use crate::context;

pub fn run(args: &[String]) -> CommandResult {
    let mut args = args.to_vec();
    let if_low = take_flag(&mut args, "--if-low");
    let dry_flag = take_flag(&mut args, "--dry-run");
    reject_unknown_flags(&args)?;
    if args.len() > 1 {
        anyhow::bail!("usage: exponential sweep-target [--if-low] [--dry-run] [<target-dir>]");
    }
    let data_dir = context::data_dir();
    let config = Config::load(&data_dir);
    if if_low && !config.enabled {
        return Ok(ExitCode::SUCCESS);
    }
    let targets: Vec<PathBuf> = match args.first() {
        Some(dir) => vec![PathBuf::from(dir)],
        None => match std::env::var_os("CARGO_TARGET_DIR").filter(|dir| !dir.is_empty()) {
            Some(dir) => vec![PathBuf::from(dir)],
            None => {
                let settings = coding::Settings::load(&coding::Settings::default_path(&data_dir));
                coding::scan_clones(&settings.repos_root_path())
                    .iter()
                    .map(|clone| coding::git_worktree::shared_cargo_target_dir(&clone.path))
                    .collect()
            }
        },
    };
    let targets: Vec<PathBuf> = targets.into_iter().filter(|target| cargo_target_gc::is_cargo_target(target)).collect();
    for target in &targets {
        if if_low && !config.is_low(target) {
            continue;
        }
        // It logs its one line (stderr + exponential-cli.log).
        cargo_target_gc::sweep_now(target, &data_dir, dry_flag || config.dry_run);
    }
    // It logs its one line too. #FEED-387: `--if-low --dry-run` is a dry
    // pass now (keep_if_due has no dry run: it would delete).
    if if_low && !dry_flag {
        coding::disk_keeper::keep_if_due(&targets, &data_dir);
    } else {
        coding::disk_keeper::keep_now(&targets, &data_dir, dry_flag);
    }
    Ok(ExitCode::SUCCESS)
}
