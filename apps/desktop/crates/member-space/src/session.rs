//! #EXP-2231 (`packages/domain-contract/fixtures/device-sandbox.json`,
//! INSIDE): what a teammate's session on a shared device sees, as one
//! [`Spec`] the launcher builds ([`spec`]). Pure: the host resolves what it
//! names (the team's dirs, the login it may use, the allowed hosts); the
//! launcher checks it again before anything is mounted.
//!
//! - read-write: the session's worktree (its cwd), its team's own clone's git
//!   dir and its team's caches (`write`), its private HOME (`/space`);
//! - read-only: the system, the agent CLI, and the toolchains of the owner's
//!   HOME that exist ([`TOOLCHAINS`], bin dirs only, never `~/.cargo`);
//!   `/exp/bin` (on `PATH`, first): this binary as `exponential` and as git's
//!   `exp://` helper ([`GIT_HELPER`]), which signs in with the repository's
//!   own token alone (`git_remote_exp::auth_from_env`);
//! - the environment: an allowlist ([`base_env`]), the caller's own pairs on
//!   top but never one of [`DENIED_ENV`] or one that moves a path the base
//!   sets ([`PINNED_ENV`]) — [`normalize_env`], run again by the launcher.

use std::net::SocketAddr;
use std::path::{Path, PathBuf};

use crate::{Bind, Session, Spec, SPACE_HOME};

/// device-sandbox.json `toolchains`: under the owner's HOME, read-only.
pub const TOOLCHAINS: [&str; 8] = [".cargo/bin", ".rustup", ".bun/bin", ".nvm", ".local/bin", ".deno/bin", "go/bin", ".volta"];

/// Never inside, whoever names them: the owner's agents, buses, screens.
pub const DENIED_ENV: [&str; 12] = [
    "SSH_AUTH_SOCK",
    "SSH_AGENT_PID",
    "DISPLAY",
    "WAYLAND_DISPLAY",
    "XDG_RUNTIME_DIR",
    "XAUTHORITY",
    "GPG_AGENT_INFO",
    "LD_PRELOAD",
    "LD_LIBRARY_PATH",
    "DOCKER_HOST",
    "KRB5CCNAME",
    "APPIMAGE",
];
const DENIED_PREFIXES: [&str; 2] = ["DBUS_", "XDG_SESSION_"];

/// Set by [`base_env`] alone: a caller's pair never moves them.
pub const PINNED_ENV: [&str; 18] = [
    "PATH",
    "HOME",
    "USER",
    "LOGNAME",
    "SHELL",
    "TMPDIR",
    "XDG_CONFIG_HOME",
    "XDG_DATA_HOME",
    "XDG_CACHE_HOME",
    "XDG_STATE_HOME",
    "CARGO_HOME",
    "CARGO_TARGET_DIR",
    "RUSTUP_HOME",
    "BUN_INSTALL_CACHE_DIR",
    "npm_config_cache",
    "PIP_CACHE_DIR",
    "GOMODCACHE",
    "GOCACHE",
];

/// git's `exp://` remote helper, a name of this binary under `/exp/bin`.
pub const GIT_HELPER: &str = "git-remote-exp";

/// What a session space is built from (host paths).
#[derive(Clone, Debug)]
pub struct Plan {
    /// This binary (the space's init).
    pub exe: PathBuf,
    /// The agent CLI as configured (a link is followed).
    pub program: PathBuf,
    /// The owner's HOME, for the toolchains (`None` = none shown).
    pub owner_home: Option<PathBuf>,
    /// The session's private HOME (`/space` inside).
    pub home: PathBuf,
    /// The session's host-only dir (`/exp/host`, read-only inside).
    pub host: PathBuf,
    /// The worktree (or scratch dir) it runs in, read-write.
    pub cwd: PathBuf,
    /// More read-write dirs: the team clone's git dir, the team's caches.
    pub write: Vec<PathBuf>,
    /// More read-only paths (a git space: the other worktrees' links).
    pub read: Vec<PathBuf>,
    /// The team's cache dir (`cargo`, `target`, `bun`, `npm`, `pip`, `go`).
    pub cache: Option<PathBuf>,
    /// The caller's pairs (the login, the MCP key, the model picks).
    pub env: Vec<(String, String)>,
    pub instance: Option<(String, u16)>,
    pub hosts: Vec<(String, SocketAddr)>,
    pub loopback: Vec<u16>,
    /// The host's locale and time zone, as [`crate::environment`] keeps them.
    pub host_env: Vec<(String, String)>,
}

fn is_system(path: &Path) -> bool {
    ["/usr", "/bin", "/sbin", "/lib", "/lib32", "/lib64", "/libx32", "/nix", "/etc"].iter().any(|root| path.starts_with(root))
}

/// The toolchain dirs of `home` that exist as real directories.
pub fn toolchains(home: &Path) -> Vec<PathBuf> {
    TOOLCHAINS
        .iter()
        .map(|dir| home.join(dir))
        .filter(|dir| dir.is_dir() && dir.canonicalize().is_ok_and(|real| real == *dir))
        .collect()
}

/// The allowlisted environment of a session space.
pub fn base_env(plan: &Plan) -> Vec<(String, String)> {
    let shown = plan.owner_home.as_deref().map(toolchains).unwrap_or_default();
    // The space's own programs first: they win over a toolchain dir's or the
    // system's program of the same name.
    let mut path: Vec<String> = vec![crate::TOOLS_DIR.to_string()];
    // Then the agent CLI's own bin dir (an nvm node beside its `claude`).
    if let Some(dir) = plan.program.parent().filter(|dir| shown.iter().any(|shown| dir.starts_with(shown))) {
        path.push(dir.display().to_string());
    }
    for dir in &shown {
        let bin = if dir.ends_with("bin") { dir.clone() } else { dir.join("bin") };
        if bin.is_dir() && !path.contains(&bin.display().to_string()) {
            path.push(bin.display().to_string());
        }
    }
    path.extend(["/usr/local/bin", "/usr/bin", "/bin", "/usr/local/sbin", "/usr/sbin", "/sbin"].map(str::to_string));
    let mut env: Vec<(String, String)> = vec![
        ("PATH".into(), path.join(":")),
        ("HOME".into(), SPACE_HOME.into()),
        ("USER".into(), "space".into()),
        ("LOGNAME".into(), "space".into()),
        ("SHELL".into(), "/bin/sh".into()),
        ("TERM".into(), "xterm-256color".into()),
        ("TMPDIR".into(), "/tmp".into()),
        ("XDG_CONFIG_HOME".into(), format!("{SPACE_HOME}/.config")),
        ("XDG_DATA_HOME".into(), format!("{SPACE_HOME}/.local/share")),
        ("XDG_CACHE_HOME".into(), format!("{SPACE_HOME}/.cache")),
        ("XDG_STATE_HOME".into(), format!("{SPACE_HOME}/.local/state")),
        ("CARGO_INCREMENTAL".into(), "0".into()),
    ];
    if let Some(cache) = &plan.cache {
        for (key, sub) in [
            ("CARGO_HOME", "cargo"),
            ("CARGO_TARGET_DIR", "target"),
            ("BUN_INSTALL_CACHE_DIR", "bun"),
            ("npm_config_cache", "npm"),
            ("PIP_CACHE_DIR", "pip"),
            ("GOMODCACHE", "go/mod"),
            ("GOCACHE", "go/build"),
        ] {
            env.push((key.into(), cache.join(sub).display().to_string()));
        }
    }
    if let Some(home) = &plan.owner_home {
        for (key, dir) in [("RUSTUP_HOME", ".rustup"), ("NVM_DIR", ".nvm"), ("VOLTA_HOME", ".volta")] {
            if shown.contains(&home.join(dir)) {
                env.push((key.into(), home.join(dir).display().to_string()));
            }
        }
    }
    const INHERITED: [&str; 5] = ["LANG", "LC_ALL", "LC_CTYPE", "LANGUAGE", "TZ"];
    for (key, value) in &plan.host_env {
        let plain = value.len() <= 64 && value.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-:@/+".contains(&b));
        if INHERITED.contains(&key.as_str()) && plain {
            env.push((key.clone(), value.clone()));
        }
    }
    env
}

/// Whether `key` may never be set inside.
pub fn denied(key: &str) -> bool {
    DENIED_ENV.contains(&key) || DENIED_PREFIXES.iter().any(|prefix| key.starts_with(prefix))
}

/// The base first, then each later pair: a denied key is dropped, a pinned
/// one the base set keeps the base's value, anything else replaces.
pub fn normalize_env(pairs: &[(String, String)]) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    for (key, value) in pairs {
        if denied(key) || key.is_empty() || key.contains('=') || key.contains('\0') || value.contains('\0') {
            continue;
        }
        match out.iter_mut().find(|(have, _)| have == key) {
            Some(_) if PINNED_ENV.contains(&key.as_str()) => {}
            Some(slot) => slot.1 = value.clone(),
            None => out.push((key.clone(), value.clone())),
        }
    }
    out
}

/// The agent CLI's real path and what must be shown for it to run: nothing
/// in the system or a shown toolchain, the file itself when it is one
/// binary, else its package dir (a script beside its modules).
pub fn program_binds(program: &Path, shown: &[PathBuf]) -> Result<(PathBuf, Vec<Bind>), String> {
    let real = program.canonicalize().map_err(|err| format!("{}: {err}", program.display()))?;
    if is_system(&real) || shown.iter().any(|dir| real.starts_with(dir)) {
        return Ok((real, Vec::new()));
    }
    let path = if crate::bindable(&real) { real.clone() } else { real.parent().ok_or("the agent CLI")?.to_path_buf() };
    Ok((real, vec![Bind { path, write: false }]))
}

/// The session space of `plan`; `Spec::args` stays empty (the caller's
/// spawn names the argv, [`Spec::args`] = the program's whole argv).
pub fn spec(plan: &Plan) -> Result<Spec, String> {
    let shown = plan.owner_home.as_deref().map(toolchains).unwrap_or_default();
    let (program, program_binds) = program_binds(&plan.program, &shown)?;
    let mut binds: Vec<Bind> = shown.iter().map(|path| Bind { path: path.clone(), write: false }).collect();
    binds.extend(program_binds);
    binds.push(Bind { path: plan.cwd.clone(), write: true });
    for dir in &plan.write {
        if !binds.iter().any(|bind| bind.write && bind.path == *dir) {
            binds.push(Bind { path: dir.clone(), write: true });
        }
    }
    for path in &plan.read {
        binds.push(Bind { path: path.clone(), write: false });
    }
    let mut env = base_env(plan);
    env.extend(plan.env.iter().cloned());
    Ok(Spec {
        data: plan.home.clone(),
        host: plan.host.clone(),
        tools: vec![("exponential".into(), plan.exe.clone()), (GIT_HELPER.into(), plan.exe.clone())],
        args: Vec::new(),
        env: normalize_env(&env),
        instance: plan.instance.clone(),
        only: None,
        grace_secs: 5,
        session: Some(Session {
            program,
            cwd: plan.cwd.clone(),
            binds,
            hosts: plan.hosts.clone(),
            loopback: plan.loopback.clone(),
        }),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const FIXTURE: &str = include_str!("../../../../../packages/domain-contract/fixtures/device-sandbox.json");

    #[test]
    fn the_toolchains_are_the_fixtures() {
        let fixture: serde_json::Value = serde_json::from_str(FIXTURE).unwrap();
        let listed: Vec<&str> = fixture["toolchains"].as_array().unwrap().iter().map(|v| v.as_str().unwrap()).collect();
        assert_eq!(listed, TOOLCHAINS);
        assert!(!TOOLCHAINS.contains(&".cargo"), "never the dir that holds cargo's tokens");
    }

    #[test]
    fn the_environment_is_an_allowlist_the_caller_cannot_move() {
        let pairs: Vec<(String, String)> = [
            ("PATH", "/usr/bin"),
            ("HOME", "/space"),
            ("SSH_AUTH_SOCK", "/run/user/1000/ssh"),
            ("DBUS_SESSION_BUS_ADDRESS", "unix:path=/run/user/1000/bus"),
            ("DISPLAY", ":0"),
            ("WAYLAND_DISPLAY", "wayland-0"),
            ("XDG_RUNTIME_DIR", "/run/user/1000"),
            ("HOME", "/home/owner"),
            ("PATH", "/home/owner/bin"),
            ("EXP_MCP_TOKEN", "a"),
            ("EXP_MCP_TOKEN", "b"),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect();
        let env = normalize_env(&pairs);
        let get = |key: &str| env.iter().find(|(k, _)| k == key).map(|(_, v)| v.as_str());
        assert_eq!(get("HOME"), Some("/space"));
        assert_eq!(get("PATH"), Some("/usr/bin"));
        assert_eq!(get("EXP_MCP_TOKEN"), Some("b"));
        for key in ["SSH_AUTH_SOCK", "DBUS_SESSION_BUS_ADDRESS", "DISPLAY", "WAYLAND_DISPLAY", "XDG_RUNTIME_DIR"] {
            assert_eq!(get(key), None, "{key}");
        }
    }

    #[test]
    fn a_plan_shows_the_toolchains_that_exist_and_never_cargo_itself() {
        let root = std::env::temp_dir().join(format!("exp-session-plan-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let home = root.join("home");
        for dir in [".cargo/bin", ".rustup/toolchains", ".ssh", "work", "space", "host", "cache"] {
            std::fs::create_dir_all(home.join(dir)).unwrap();
        }
        std::fs::write(home.join(".cargo/credentials.toml"), "token").unwrap();
        let home = home.canonicalize().unwrap();
        let program = std::env::current_exe().unwrap();
        let plan = Plan {
            exe: program.clone(),
            program: program.clone(),
            owner_home: Some(home.clone()),
            home: home.join("space"),
            host: home.join("host"),
            cwd: home.join("work"),
            write: vec![],
            read: vec![],
            cache: Some(home.join("cache")),
            env: vec![("CARGO_HOME".into(), home.join(".cargo").display().to_string()), ("EXP_MCP_TOKEN".into(), "k".into())],
            instance: None,
            hosts: vec![],
            loopback: vec![],
            host_env: vec![("LANG".into(), "C.UTF-8".into())],
        };
        let spec = spec(&plan).unwrap();
        let session = spec.session.unwrap();
        let paths: Vec<&Path> = session.binds.iter().map(|bind| bind.path.as_path()).collect();
        assert!(paths.contains(&home.join(".cargo/bin").as_path()));
        assert!(paths.contains(&home.join(".rustup").as_path()));
        assert!(!paths.contains(&home.join(".cargo").as_path()));
        assert!(!paths.iter().any(|path| path.ends_with(".ssh")));
        assert!(session.binds.iter().all(|bind| bind.write == (bind.path == home.join("work"))));
        let get = |key: &str| spec.env.iter().find(|(k, _)| k == key).map(|(_, v)| v.clone());
        assert_eq!(get("CARGO_HOME"), Some(home.join("cache/cargo").display().to_string()), "never the owner's ~/.cargo");
        assert_eq!(get("RUSTUP_HOME"), Some(home.join(".rustup").display().to_string()));
        assert_eq!(get("EXP_MCP_TOKEN").as_deref(), Some("k"));
        assert_eq!(get("HOME").as_deref(), Some(SPACE_HOME));
        // git finds the space's own `exp://` helper (this binary) before one
        // in a toolchain dir or the system's.
        let path = get("PATH").unwrap();
        assert!(path.starts_with(&format!("/exp/bin:{}:", home.join(".cargo/bin").display())), "{path}");
        assert_eq!(path.matches("/exp/bin").count(), 1, "{path}");
        assert!(spec.tools.contains(&(GIT_HELPER.to_string(), program.clone())));
        let _ = std::fs::remove_dir_all(&root);
    }
}
