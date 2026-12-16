//! #EXP-2231 (`packages/domain-contract/fixtures/device-sandbox.json`): the
//! ONE way this app runs `git` ([`Git`]), re-exported as
//! `eagent::process::Git` (and `terminal::process::Git`).
//!
//! A teammate's sandboxed session writes its team clone's git dir and its
//! worktree, so everything git reads there (`.git/config`'s fsmonitor,
//! hooks, filters, `sshCommand`, includes; `config.worktree`; `commondir`;
//! the worktree's own `.git` pointer) is THEIR code. A git the host runs
//! on such a path runs that code with the owner's rights, so it never runs
//! plainly: a [`Git`] that names a path under a device sandbox
//! ([`sandbox_root_of`]) is built by the sandbox's own builder
//! ([`install_sandbox`], `coding::git_space`: a fresh git-only session
//! space). No builder installed, or the builder refusing, is an error:
//! never a plain git.

use std::ffi::{OsStr, OsString};
use std::io;
use std::path::{Component, Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, RwLock};

/// The file that marks a device sandbox's root (`<data>/sandbox`): a path
/// below a dir holding it is a sandbox path, whoever asks.
pub const SANDBOX_MARKER: &str = ".exp-device-sandbox";

/// How a sandbox path's git is built (`coding::git_space`).
pub type SandboxBuilder = Arc<dyn Fn(&Git, &Path) -> io::Result<Command> + Send + Sync>;

static BUILDER: RwLock<Option<SandboxBuilder>> = RwLock::new(None);
static ROOTS: RwLock<Vec<PathBuf>> = RwLock::new(Vec::new());

/// Installs the sandbox's git builder (`root` = the sandbox root a call
/// named a path under).
pub fn install_sandbox(builder: SandboxBuilder) {
    *BUILDER.write().unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(builder);
}

/// A sandbox root known without its marker (a root made before markers).
pub fn register_sandbox_root(root: &Path) {
    let mut roots = ROOTS.write().unwrap_or_else(|poisoned| poisoned.into_inner());
    for root in [Some(root.to_path_buf()), root.canonicalize().ok()].into_iter().flatten() {
        if !roots.contains(&root) {
            roots.push(root);
        }
    }
}

/// `path` without `.` and with each `..` taken back (lexically).
fn normal(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other),
        }
    }
    out
}

/// `path` as the filesystem resolves it: its longest existing prefix
/// canonicalized, the rest appended.
pub fn real_path(path: &Path) -> PathBuf {
    let path = normal(path);
    let mut existing = path.as_path();
    let mut rest: Vec<&OsStr> = Vec::new();
    loop {
        if let Ok(real) = existing.canonicalize() {
            return rest.iter().rev().fold(real, |acc, part| acc.join(part));
        }
        match (existing.parent(), existing.file_name()) {
            (Some(parent), Some(name)) => {
                rest.push(name);
                existing = parent;
            }
            _ => return path,
        }
    }
}

/// The device sandbox root `path` lies under (lexically or once resolved),
/// if any: a registered root, or a dir holding [`SANDBOX_MARKER`]; the
/// root as the filesystem resolves it.
pub fn sandbox_root_of(path: &Path) -> Option<PathBuf> {
    marked_root(path).map(|root| real_path(&root))
}

/// Whether `path`, once resolved, lies in `root` (a sandbox's answer that
/// may be read or written: never a link out of it).
pub fn confined(path: &Path, root: &Path) -> bool {
    real_path(path).starts_with(real_path(root))
}

fn marked_root(path: &Path) -> Option<PathBuf> {
    let absolute = if path.is_absolute() { path.to_path_buf() } else { std::env::current_dir().ok()?.join(path) };
    let roots = ROOTS.read().unwrap_or_else(|poisoned| poisoned.into_inner()).clone();
    for candidate in [normal(&absolute), real_path(&absolute)] {
        if let Some(root) = roots.iter().find(|root| candidate.starts_with(root)) {
            return Some(root.clone());
        }
        if let Some(root) = candidate.ancestors().find(|dir| dir.join(SANDBOX_MARKER).is_file()) {
            return Some(root.to_path_buf());
        }
    }
    None
}

/// One git invocation: everything about it is given here, before
/// [`Git::command`] decides how it runs (a sandboxed one is another
/// program's argv, so nothing may be added to the `Command` after but its
/// stdio).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Git {
    cwd: Option<PathBuf>,
    args: Vec<OsString>,
    env: Vec<(OsString, OsString)>,
}

impl Git {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn current_dir(mut self, cwd: impl AsRef<Path>) -> Self {
        self.cwd = Some(cwd.as_ref().to_path_buf());
        self
    }

    pub fn arg(mut self, arg: impl AsRef<OsStr>) -> Self {
        self.args.push(arg.as_ref().to_os_string());
        self
    }

    pub fn args<I: IntoIterator<Item = S>, S: AsRef<OsStr>>(mut self, args: I) -> Self {
        self.args.extend(args.into_iter().map(|arg| arg.as_ref().to_os_string()));
        self
    }

    pub fn env(mut self, key: impl AsRef<OsStr>, value: impl AsRef<OsStr>) -> Self {
        self.env.push((key.as_ref().to_os_string(), value.as_ref().to_os_string()));
        self
    }

    pub fn get_cwd(&self) -> Option<&Path> {
        self.cwd.as_deref()
    }

    pub fn get_args(&self) -> &[OsString] {
        &self.args
    }

    pub fn get_env(&self) -> &[(OsString, OsString)] {
        &self.env
    }

    /// Every path this call names: its cwd (the process's when unset), a
    /// `-C` dir, each absolute argument or `--flag=` value (and a relative
    /// one that climbs, against the cwd), each absolute env value.
    pub fn named_paths(&self) -> Vec<PathBuf> {
        let cwd = self.cwd.clone().or_else(|| std::env::current_dir().ok()).unwrap_or_else(|| PathBuf::from("/"));
        let cwd = if cwd.is_absolute() { cwd } else { std::env::current_dir().map(|dir| dir.join(&cwd)).unwrap_or(cwd) };
        let mut paths = vec![cwd.clone()];
        let mut values: Vec<&OsStr> = Vec::new();
        for arg in &self.args {
            values.push(arg);
            if let Some((_, value)) = arg.to_str().and_then(|arg| arg.split_once('=')) {
                values.push(OsStr::new(value));
            }
        }
        values.extend(self.env.iter().map(|(_, value)| value.as_os_str()));
        let mut after_c = false;
        for value in values {
            let path = Path::new(value);
            if path.is_absolute() {
                paths.push(path.to_path_buf());
            } else if after_c || path.components().any(|part| part == Component::ParentDir) {
                paths.push(cwd.join(path));
            }
            after_c = value == "-C";
        }
        paths
    }

    /// The sandbox root this call reaches into, if any.
    pub fn sandbox_root(&self) -> Option<PathBuf> {
        self.named_paths().iter().find_map(|path| sandbox_root_of(path))
    }

    /// The command to run: plain git, or a sandbox path's git as its
    /// builder makes it. Err = a sandbox path and no builder (or it refused).
    pub fn command(&self) -> io::Result<Command> {
        if let Some(root) = self.sandbox_root() {
            let builder = BUILDER.read().unwrap_or_else(|poisoned| poisoned.into_inner()).clone();
            let builder = builder.ok_or_else(|| io::Error::other("the device sandbox's git is not available here"))?;
            return builder(self, &root);
        }
        // #EXP-2820: disclaimed on macOS (`background_command`'s default). A
        // worktree's hooks and config (`core.fsmonitor`, filters, diff
        // drivers) are the agent's to write, and the git this app runs
        // executes them: never with the app's privacy grants. Its `PATH`
        // carries the `git-remote-exp` link's dir, which is never on the
        // app's own.
        let mut command = crate::process::background_command("git");
        if let Some(path) = helper_path() {
            command.env("PATH", path);
        }
        command.args(&self.args);
        if let Some(cwd) = &self.cwd {
            command.current_dir(cwd);
        }
        for (key, value) in &self.env {
            command.env(key, value);
        }
        Ok(command)
    }
}

/// #EXP-2820: the dir of the `git-remote-exp` link (`<data dir>/bin` when
/// it cannot sit beside the binary). On macOS it goes only into the PATH of
/// the git this app runs and of the runs it starts ([`helper_path`]), never
/// onto the app's own PATH: a run can write that dir, and a bare-name
/// housekeeping spawn (`ps`) would find what it dropped there.
static HELPER_DIR: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();

/// Record the helper link's dir (first call wins).
pub fn set_helper_dir(dir: PathBuf) {
    let _ = HELPER_DIR.set(dir);
}

/// This process's PATH with the helper dir in front, `None` when no helper
/// dir was recorded or it is already on it.
pub fn helper_path() -> Option<std::ffi::OsString> {
    path_with_helper(std::env::var_os("PATH"))
}

/// `base` with the helper dir in front (`None` = no dir, or already there).
pub fn path_with_helper(base: Option<std::ffi::OsString>) -> Option<std::ffi::OsString> {
    let dir = HELPER_DIR.get()?;
    let base = base.unwrap_or_default();
    if std::env::split_paths(&base).any(|entry| entry == *dir) {
        return None;
    }
    let mut parts = vec![dir.clone()];
    parts.extend(std::env::split_paths(&base).filter(|entry| !entry.as_os_str().is_empty()));
    std::env::join_paths(parts).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn a_path_under_a_marked_root_is_the_sandboxs_and_never_plain() {
        let dir = std::env::temp_dir().join(format!("exp-git-command-{}", std::process::id()));
        let root = dir.join("data/sandbox");
        std::fs::create_dir_all(root.join("t1/repos/acme/web")).unwrap();
        std::fs::create_dir_all(dir.join("data/repos/acme/web")).unwrap();
        assert_eq!(sandbox_root_of(&root.join("t1/repos/acme/web")), None, "no marker yet");
        std::fs::write(root.join(SANDBOX_MARKER), "").unwrap();
        let root = root.canonicalize().unwrap();
        let owner = dir.join("data/repos/acme/web");
        assert_eq!(sandbox_root_of(&root.join("t1/repos/acme/web")), Some(root.clone()));
        assert_eq!(sandbox_root_of(&root.join("t1/repos/acme/web.worktrees/not-yet")), Some(root.clone()));
        assert_eq!(sandbox_root_of(&owner), None);
        // A link into it, a climb into it, a -C into it, an env value in it.
        std::os::unix::fs::symlink(root.join("t1/repos/acme/web"), dir.join("link")).unwrap();
        assert_eq!(sandbox_root_of(&dir.join("link")), Some(root.clone()));
        let plain = Git::new().current_dir(&owner).args(["status", "--porcelain"]);
        assert_eq!(plain.sandbox_root(), None);
        assert!(plain.command().is_ok());
        for call in [
            Git::new().current_dir(&owner).args(["-C", "../../../sandbox/t1/repos/acme/web", "status"]),
            Git::new().current_dir(&owner).args(["worktree", "add"]).arg(root.join("t1/repos/acme/web.worktrees/x")),
            Git::new().current_dir(&owner).arg(format!("--pathspec-from-file={}", root.join("t1/p").display())),
            Git::new().current_dir(&owner).env("GIT_DIR", root.join("t1/repos/acme/web/.git")),
            Git::new().current_dir(dir.join("link")).arg("status"),
        ] {
            assert_eq!(call.sandbox_root(), Some(root.clone()), "{call:?}");
            // No builder in this process: never plain git.
            assert!(call.command().is_err(), "{call:?}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
