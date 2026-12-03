//! #EXP-2351: the `systemd-run` an agent run finds first on its PATH.
//!
//! On mint, 2026-12-03 08:31–09:00 UTC, the machine ran out of memory (anon
//! 60 of 62 GB, swap full). The biggest holder was a 15.6 GB llama-server
//! that session 4d96941c had started as the user service
//! `exp2312-llama.service`: in app.slice, outside expbg.slice's cap and every
//! scope sweep. Every run's PATH therefore starts with `<data_dir>/run-shim`,
//! whose `systemd-run` ([`SCRIPT`], POSIX sh) puts a `--user` unit started
//! without a `--slice` into the run's own slice (with the device's
//! `EXP_RUN_MEMORY_MAX`, if any) and stamps every `--user` unit with the
//! run's `EXP_MCP_SESSION_ID`, so `crate::scope_escapes` can name it. Then it
//! execs the real `systemd-run` (the first one on PATH that is not itself).
//! Linux only; best-effort (a shim that cannot be written leaves the PATH).

use std::path::{Path, PathBuf};

use eagent::spawn::SpawnSpec;

/// The wrapper script.
pub const SCRIPT: &str = include_str!("run_shim.sh");

/// The test hook naming the file the script reads its cgroup from (default
/// `/proc/self/cgroup`).
pub const CGROUP_FILE_ENV: &str = "EXP_RUN_SHIM_CGROUP_FILE";

/// `<data_dir>/run-shim`.
pub fn shim_dir(data_dir: &Path) -> PathBuf {
    data_dir.join("run-shim")
}

/// Write the shim into `dir` (`dir/systemd-run`, 0755) unless it is there
/// already, byte for byte. Atomic (a rename): two hosts may write at once.
#[cfg(unix)]
pub fn install(dir: &Path) -> std::io::Result<PathBuf> {
    use std::os::unix::fs::PermissionsExt as _;
    let path = dir.join("systemd-run");
    let current = std::fs::read(&path).ok();
    let executable = std::fs::metadata(&path).is_ok_and(|meta| meta.permissions().mode() & 0o111 == 0o111);
    if current.as_deref() == Some(SCRIPT.as_bytes()) && executable {
        return Ok(path);
    }
    std::fs::create_dir_all(dir)?;
    let staged = dir.join(format!(".systemd-run.{}", std::process::id()));
    std::fs::write(&staged, SCRIPT)?;
    std::fs::set_permissions(&staged, std::fs::Permissions::from_mode(0o755))?;
    std::fs::rename(&staged, &path)?;
    Ok(path)
}

/// (pure) `spawn` with `dir` first on its PATH: the spawn's own PATH if it
/// sets one, else `base` (what `eagent::engine::transport::spawn_lines`
/// would give it). A dir a PATH cannot hold (`:`) changes nothing.
pub fn with_shim_path(mut spawn: SpawnSpec, dir: &Path, base: &str) -> SpawnSpec {
    let Some(dir) = dir.to_str().filter(|dir| !dir.contains(':') && !dir.is_empty()) else { return spawn };
    let own = spawn.env.iter().rposition(|(key, _)| key == "PATH");
    let rest = own.map_or_else(|| base.to_string(), |at| spawn.env.remove(at).1);
    let path = if rest.is_empty() { dir.to_string() } else { format!("{dir}:{rest}") };
    spawn.env.push(("PATH".to_string(), path));
    spawn
}

/// A run's spawn with the shim first on its PATH (Linux; nothing in unit
/// tests, which must not resolve the login shell's PATH).
pub fn apply(spawn: SpawnSpec, data_dir: &Path) -> SpawnSpec {
    if cfg!(test) || !cfg!(target_os = "linux") {
        return spawn;
    }
    #[cfg(unix)]
    {
        let dir = shim_dir(data_dir);
        if let Err(err) = install(&dir) {
            log::warn!("run shim: {} not written ({err}); runs keep their PATH", dir.display());
            return spawn;
        }
        with_shim_path(spawn, &dir, &eagent::spawn::login_path())
    }
    #[cfg(not(unix))]
    {
        let _ = data_dir;
        spawn
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("exp-2351-{name}-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// Run the shim against a stand-in "real" `systemd-run` that prints its
    /// argv, one argument a line; `cgroup` is the run's `/proc/self/cgroup`.
    fn run(args: &[&str], cgroup: &str, env: &[(&str, &str)]) -> (Vec<String>, String) {
        use std::os::unix::fs::PermissionsExt as _;
        let dir = scratch("shim");
        let shim = install(&dir.join("shim")).unwrap();
        assert!(shim.ends_with("shim/systemd-run"));
        install(&dir.join("shim")).unwrap();
        let real = dir.join("real");
        std::fs::create_dir_all(&real).unwrap();
        std::fs::write(real.join("systemd-run"), "#!/bin/sh\nfor a in \"$@\"; do printf '%s\\n' \"$a\"; done\n").unwrap();
        std::fs::set_permissions(real.join("systemd-run"), std::fs::Permissions::from_mode(0o755)).unwrap();
        std::fs::write(dir.join("cgroup"), cgroup).unwrap();
        // The shim's own dir twice (a PATH that names it again) is skipped.
        let path = format!("{}:{}:{}:/usr/bin:/bin", dir.join("shim").display(), dir.join("shim").display(), real.display());
        let mut command = std::process::Command::new(&shim);
        command.env_clear().env("PATH", &path).env(CGROUP_FILE_ENV, dir.join("cgroup")).args(args);
        for (key, value) in env {
            command.env(key, value);
        }
        let output = command.output().unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
        let argv = String::from_utf8_lossy(&output.stdout).lines().map(str::to_string).collect();
        (argv, String::from_utf8_lossy(&output.stderr).into_owned())
    }

    const IN_RUN: &str = "0::/user.slice/user-1000.slice/user@1000.service/expbg.slice/run-exp-4d96941c-1x2.scope\n";

    fn owned(args: &[&str]) -> Vec<String> {
        args.iter().map(|arg| arg.to_string()).collect()
    }

    /// The 2026-12-03 escape: `systemd-run --user --unit exp2312-llama …`
    /// from inside a run lands in the run's slice, capped, stamped.
    #[test]
    fn a_user_unit_without_a_slice_lands_in_the_runs_slice() {
        let session = ("EXP_MCP_SESSION_ID", "4d96941c");
        let (argv, said) = run(
            &["--user", "--unit", "exp2312-llama", "-p", "Restart=no", "llama-server", "--slice", "x"],
            IN_RUN,
            &[session, ("EXP_RUN_MEMORY_MAX", "8G")],
        );
        assert_eq!(
            argv,
            owned(&[
                "--slice=expbg.slice",
                "--property=MemoryMax=8G",
                "--setenv=EXP_MCP_SESSION_ID=4d96941c",
                "--user",
                "--unit",
                "exp2312-llama",
                "-p",
                "Restart=no",
                "llama-server",
                "--slice",
                "x",
            ])
        );
        assert!(said.contains("expbg.slice"), "{said}");
        // No MemoryMax named = none added.
        let (argv, _) = run(&["--user", "--scope", "--", "sleep", "1"], IN_RUN, &[session]);
        assert_eq!(argv, owned(&["--slice=expbg.slice", "--setenv=EXP_MCP_SESSION_ID=4d96941c", "--user", "--scope", "--", "sleep", "1"]));
    }

    #[test]
    fn a_chosen_slice_a_system_unit_and_a_run_outside_a_scope_pass_through() {
        let session = ("EXP_MCP_SESSION_ID", "4d96941c");
        let (argv, said) = run(&["--user", "--slice", "app.slice", "foo"], IN_RUN, &[session]);
        assert_eq!(argv, owned(&["--setenv=EXP_MCP_SESSION_ID=4d96941c", "--user", "--slice", "app.slice", "foo"]));
        assert!(said.is_empty(), "{said}");
        let (argv, _) = run(&["--user", "--slice=app.slice", "foo"], IN_RUN, &[]);
        assert_eq!(argv, owned(&["--user", "--slice=app.slice", "foo"]));
        // `--user` after the command is the command's own.
        let (argv, _) = run(&["--scope", "foo", "--user"], IN_RUN, &[session]);
        assert_eq!(argv, owned(&["--scope", "foo", "--user"]));
        let (argv, _) = run(&["--unit", "--user", "foo"], IN_RUN, &[session]);
        assert_eq!(argv, owned(&["--unit", "--user", "foo"]), "--user is --unit's value");
        // Not inside a scope under the user manager: no slice to name.
        let daemon = "0::/user.slice/user-1000.slice/user@1000.service/app.slice/exponential-daemon.service\n";
        let (argv, _) = run(&["--user", "foo"], daemon, &[session]);
        assert_eq!(argv, owned(&["--setenv=EXP_MCP_SESSION_ID=4d96941c", "--user", "foo"]));
    }

    #[test]
    fn the_shim_goes_first_on_the_runs_path() {
        let dir = Path::new("/data/run-shim");
        let spawn = with_shim_path(SpawnSpec::new("claude"), dir, "/usr/local/bin:/usr/bin");
        assert_eq!(spawn.env, vec![("PATH".to_string(), "/data/run-shim:/usr/local/bin:/usr/bin".to_string())]);
        let spawn = with_shim_path(SpawnSpec::new("claude").env("PATH", "/own/bin").env("A", "1"), dir, "/usr/bin");
        assert_eq!(spawn.env.iter().filter(|(key, _)| key == "PATH").count(), 1);
        assert!(spawn.env.contains(&("PATH".to_string(), "/data/run-shim:/own/bin".to_string())));
        let spawn = with_shim_path(SpawnSpec::new("claude"), Path::new("/a:b"), "/usr/bin");
        assert!(spawn.env.is_empty(), "a dir a PATH cannot hold");
    }
}
