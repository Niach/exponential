//! #EXP-2231 (`packages/domain-contract/fixtures/device-sandbox.json`): the
//! git the host runs on a device sandbox's paths (`<data>/sandbox/`: the
//! team clones, their worktrees, the per-session dirs).
//!
//! A teammate's session writes its team clone's git dir and its worktree,
//! so what git reads there is theirs to plant: config (`core.fsmonitor`,
//! `core.hooksPath`, `core.sshCommand`, filter and diff drivers, `includeIf`,
//! aliases), hooks, `config.worktree`, `commondir`, the worktree's `.git`
//! pointer. So every git on such a path runs INSIDE a fresh git-only
//! session space ([`build`]), as #EXP-2161's last save does: built by the
//! same member-space launcher, it sees
//!
//! - read-write: the clone's git dir and the worktrees the call names (the
//!   clone's own checkout when it names that), nothing of another session;
//! - read-only: the system (git with it), the other worktrees' `.git` link
//!   files (so git still knows they live);
//! - the network a session has: public addresses, the instance and the
//!   owner's allowed hosts;
//! - the repository's git token alone (the clone's credential file; a first
//!   clone's in its environment, the op's own), a HOME of its own, none of
//!   the owner's; `exp://` remotes through `/exp/bin/git-remote-exp`, which
//!   signs in with that token at the instance ([`session_sandbox::GIT_SERVER_VAR`]).
//!
//! Every git goes through `eagent::process::Git`, whose [`Git::command`]
//! sends a sandbox path here and never to a plain git: no launcher (not
//! probed, not Linux), a path that is no team's, a worktree whose pointer is
//! not its clone's: the git step fails ([`install`] arms it; until then
//! such a git fails too). The host reads nothing a teammate wrote that could
//! redirect it: a git dir git names is used only once [`confine`]d.

use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::time::Duration;

use eagent::process::{real_path, Git};

use crate::session_sandbox;

/// What a git space reaches beyond the public internet: the backend's
/// instance (#EXP-2750: held by the builder [`install`] hands git, was
/// process-wide).
#[derive(Clone, Debug, Default)]
struct Config {
    instance: Option<(String, u16)>,
    /// The instance's URL as a space reaches it.
    server: String,
}

/// How long a git space's dirs stay after it ran (one still running keeps
/// its lock and is never removed).
const SPACE_KEEP: Duration = Duration::from_secs(60);

/// `<clone>.worktrees`: [`crate::git_worktree::worktrees_dir`].
const WORKTREES: &str = ".worktrees";

/// At most this many other worktrees are shown (their `.git` links).
const MAX_SIBLINGS: usize = 512;

/// The sandbox root of `data_dir`.
pub fn root(data_dir: &Path) -> PathBuf {
    data_dir.join("sandbox")
}

/// Marks `<data>/sandbox` (made private) as a device sandbox's root: any
/// path below it is a sandbox path for every git of this process.
pub fn mark(data_dir: &Path) -> io::Result<PathBuf> {
    let root = root(data_dir);
    std::fs::create_dir_all(&root)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::set_permissions(&root, std::fs::Permissions::from_mode(0o700))?;
    }
    let marker = root.join(eagent::process::SANDBOX_MARKER);
    if !marker.is_file() {
        std::fs::write(&marker, "")?;
    }
    eagent::process::register_sandbox_root(&root);
    Ok(root)
}

/// The daemon's: arms the sandbox's git for this process (`instance_url` =
/// the instance its spaces reach). Idempotent.
pub fn install(data_dir: &Path, instance_url: &str) {
    if let Err(err) = mark(data_dir) {
        log::warn!("the device sandbox's root: {err}");
    }
    let reach = session_sandbox::Reach::new(instance_url);
    let config = Config { instance: reach.instance, server: reach.server };
    eagent::process::install_sandbox(Arc::new(move |git: &Git, root: &Path| build_with(&config, git, root)));
}

fn refused(what: impl std::fmt::Display) -> io::Error {
    io::Error::other(format!("the device sandbox's git: {what}"))
}

fn segment(name: &str) -> bool {
    !name.is_empty() && name.len() <= 255 && name != "." && name != ".." && !name.starts_with('.')
}

/// What of a sandbox one path names.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Unit {
    /// A team clone's own checkout (`<team>/repos/<owner>/<name>`).
    Clone(PathBuf),
    /// Its git dir alone (a path in `<clone>/.git`).
    GitDir(PathBuf),
    /// One of its worktrees (`<team>/repos/<owner>/<name>.worktrees/<w>`).
    Worktree { clone: PathBuf, worktree: PathBuf },
    /// A session's own dir (`homes/<id>`, `sessions/<id>`) or the caches.
    Dir(PathBuf),
}

impl Unit {
    fn team(&self, root: &Path) -> Option<String> {
        let path = match self {
            Unit::Clone(path) | Unit::GitDir(path) | Unit::Dir(path) => path,
            Unit::Worktree { worktree, .. } => worktree,
        };
        path.strip_prefix(root).ok()?.components().next().map(|part| part.as_os_str().to_string_lossy().into_owned())
    }

    fn clone_dir(&self) -> Option<&Path> {
        match self {
            Unit::Clone(clone) | Unit::GitDir(clone) | Unit::Worktree { clone, .. } => Some(clone),
            Unit::Dir(_) => None,
        }
    }

}

/// The unit `path` (resolved, under `root`) lies in.
fn unit_of(root: &Path, path: &Path) -> io::Result<Unit> {
    let rel = path.strip_prefix(root).map_err(|_| refused(format!("{} is not the sandbox's", path.display())))?;
    let parts: Vec<String> = rel.components().map(|part| part.as_os_str().to_string_lossy().into_owned()).collect();
    let no_team = || refused(format!("{} is no team's", path.display()));
    let team = parts.first().filter(|team| segment(team)).ok_or_else(no_team)?;
    let at = |names: &[&String]| names.iter().fold(root.join(team), |dir, name| dir.join(name.as_str()));
    match parts.get(1).map(String::as_str) {
        Some("repos") => {
            let (owner, name) = (parts.get(2).filter(|s| segment(s)).ok_or_else(no_team)?, parts.get(3).ok_or_else(no_team)?);
            match name.strip_suffix(WORKTREES) {
                Some(stem) if segment(stem) => {
                    let worktree = parts.get(4).filter(|s| segment(s)).ok_or_else(no_team)?;
                    let stem = stem.to_string();
                    Ok(Unit::Worktree { clone: at(&[&parts[1], owner, &stem]), worktree: at(&[&parts[1], owner, name, worktree]) })
                }
                Some(_) => Err(no_team()),
                None if segment(name) && parts.get(4).is_some_and(|part| part == ".git") => Ok(Unit::GitDir(at(&[&parts[1], owner, name]))),
                None if segment(name) => Ok(Unit::Clone(at(&[&parts[1], owner, name]))),
                None => Err(no_team()),
            }
        }
        Some(kind @ ("homes" | "sessions")) => {
            let id = parts.get(2).filter(|s| segment(s)).ok_or_else(no_team)?;
            Ok(Unit::Dir(at(&[&kind.to_string(), id])))
        }
        Some("cache") => Ok(Unit::Dir(at(&[&parts[1]]))),
        _ => Err(no_team()),
    }
}

/// `dir` made (for a clone or worktree git is about to fill) and checked:
/// a real directory, never a link.
fn real_dir(dir: &Path, make: bool) -> io::Result<PathBuf> {
    if make {
        std::fs::create_dir_all(dir)?;
    }
    let meta = std::fs::symlink_metadata(dir)?;
    if !meta.is_dir() || dir.canonicalize()? != dir {
        return Err(refused(format!("{} is not a real directory", dir.display())));
    }
    Ok(dir.to_path_buf())
}

/// #EXP-2231: a worktree's `.git` pointer as its clone left it: a file
/// (never a link or a dir) naming `<clone>/.git/worktrees/<name>`, whose
/// `commondir` (if any) names the clone's git dir again. Ok(None) = no
/// `.git` yet (a worktree about to be added). Err = rewritten.
pub fn worktree_git_dir(clone: &Path, worktree: &Path) -> io::Result<Option<PathBuf>> {
    let link = worktree.join(".git");
    let meta = match std::fs::symlink_metadata(&link) {
        Ok(meta) => meta,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(err) => return Err(err),
    };
    let not_its_clone = || refused(format!("{}'s git pointer is not its clone's", worktree.display()));
    if !meta.is_file() || meta.len() > 4096 {
        return Err(not_its_clone());
    }
    let text = std::fs::read_to_string(&link)?;
    let pointer = text.trim_end_matches(['\n', '\r']).strip_prefix("gitdir: ").ok_or_else(not_its_clone)?;
    let pointer = if Path::new(pointer).is_absolute() { PathBuf::from(pointer) } else { worktree.join(pointer) };
    let git_dir = pointer.canonicalize().map_err(|_| not_its_clone())?;
    let worktrees = clone.join(".git").join("worktrees").canonicalize().map_err(|_| not_its_clone())?;
    if git_dir.parent() != Some(worktrees.as_path()) || !std::fs::symlink_metadata(&git_dir).is_ok_and(|meta| meta.is_dir()) {
        return Err(not_its_clone());
    }
    let commondir = git_dir.join("commondir");
    if let Ok(meta) = std::fs::symlink_metadata(&commondir) {
        let common = if meta.is_file() { std::fs::read_to_string(&commondir).unwrap_or_default() } else { String::new() };
        let common = common.trim_end_matches(['\n', '\r']);
        let common = if Path::new(common).is_absolute() { PathBuf::from(common) } else { git_dir.join(common) };
        if common.canonicalize().ok() != clone.join(".git").canonicalize().ok() {
            return Err(not_its_clone());
        }
    }
    Ok(Some(git_dir))
}

/// What one git space shows of the sandbox.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Shown {
    cwd: PathBuf,
    write: Vec<PathBuf>,
    read: Vec<PathBuf>,
}

/// The units `git` names under `root`, as one space's binds. Err = several
/// teams, several repositories, or a path that is no team's.
fn shown(git: &Git, root: &Path) -> io::Result<Shown> {
    // Where git works: its `-C` dir, else its cwd. Only a path it is told
    // to fill (`clone <dir>`, `worktree add <dir>`) is made here.
    let named = git.named_paths();
    let args = git.get_args();
    let dash_c = args.iter().position(|arg| arg == "-C").and_then(|at| args.get(at + 1)).map(|dir| named[0].join(dir));
    let cwd = real_path(dash_c.as_deref().unwrap_or(&named[0]));
    let mut units: Vec<Unit> = Vec::new();
    let mut made: Vec<Unit> = Vec::new();
    for path in &named {
        if eagent::process::sandbox_root_of(path).as_deref() != Some(root) {
            continue;
        }
        let real = real_path(path);
        let unit = unit_of(root, &real)?;
        if !units.contains(&unit) {
            units.push(unit.clone());
        }
        let is_cwd = unit_of(root, &cwd).is_ok_and(|at| at == unit);
        if !is_cwd && !made.contains(&unit) {
            made.push(unit);
        }
    }
    let cwd = Some(cwd);
    let first = units.first().cloned().ok_or_else(|| refused("no path of the sandbox"))?;
    if units.iter().any(|unit| unit.team(root) != first.team(root) || unit.clone_dir() != first.clone_dir()) {
        return Err(refused("one git reaches one team's repository"));
    }
    let mut shown = Shown::default();
    match first.clone_dir() {
        None => {
            if units.len() > 1 {
                return Err(refused("one git reaches one directory"));
            }
            let Unit::Dir(dir) = &first else { return Err(refused("no directory")) };
            shown.write.push(real_dir(dir, false)?);
        }
        Some(clone) => {
            let names_clone = units.iter().any(|unit| matches!(unit, Unit::Clone(_)));
            let clone = real_dir(clone, made.iter().any(|unit| matches!(unit, Unit::Clone(_))))?;
            if names_clone {
                shown.write.push(clone.clone());
            } else {
                shown.write.push(real_dir(&clone.join(".git"), false)?);
            }
            if let Ok(meta) = std::fs::symlink_metadata(clone.join(".git")) {
                if !meta.is_dir() {
                    return Err(refused(format!("{} has no git dir of its own", clone.display())));
                }
            }
            let worktrees = crate::git_worktree::worktrees_dir(&clone);
            for unit in &units {
                if let Unit::Worktree { worktree, .. } = unit {
                    let make = made.contains(unit);
                    if make {
                        real_dir(&worktrees, true)?;
                    }
                    let worktree = real_dir(worktree, make)?;
                    worktree_git_dir(&clone, &worktree)?;
                    shown.write.push(worktree);
                }
            }
            // The other worktrees' links, so git (`worktree prune`, `list`)
            // still sees them: by the layout alone, never by what a git dir
            // says (a teammate writes that).
            if let Ok(entries) = std::fs::read_dir(&worktrees) {
                for entry in entries.flatten().take(MAX_SIBLINGS) {
                    let dir = entry.path();
                    let link = dir.join(".git");
                    let plain = std::fs::symlink_metadata(&dir).is_ok_and(|meta| meta.is_dir())
                        && std::fs::symlink_metadata(&link).is_ok_and(|meta| meta.is_file())
                        && link.canonicalize().is_ok_and(|real| real == link);
                    if plain && !shown.write.contains(&dir) {
                        shown.read.push(link);
                    }
                }
            }
        }
    }
    shown.cwd = match cwd {
        Some(cwd) if cwd.is_dir() && shown.write.iter().any(|dir| cwd.starts_with(dir)) => cwd,
        _ => match &first {
            Unit::Worktree { worktree, .. } => worktree.clone(),
            _ => shown.write[0].clone(),
        },
    };
    Ok(shown)
}

/// A fresh home and host-only dir for one git space (`<root>/.spaces/<id>`),
/// the ones that ran long enough ago removed.
fn fresh_space(root: &Path) -> io::Result<(PathBuf, PathBuf)> {
    use std::sync::atomic::{AtomicU64, Ordering};
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let spaces = root.join(".spaces");
    std::fs::create_dir_all(&spaces)?;
    if let Ok(entries) = std::fs::read_dir(&spaces) {
        for entry in entries.flatten() {
            let old = entry.metadata().and_then(|meta| meta.modified()).ok().and_then(|at| at.elapsed().ok()).is_some_and(|age| age > SPACE_KEEP);
            if old && member_space::quiet(&entry.path().join("host")).is_ok() {
                let _ = member_space::remove_tree(&entry.path());
            }
        }
    }
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
    let dir = spaces.join(format!("{}-{}-{nanos}", std::process::id(), SEQ.fetch_add(1, Ordering::Relaxed)));
    let (home, host) = (dir.join("home"), dir.join("host"));
    for made in [&dir, &home, &host] {
        std::fs::create_dir(made)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            std::fs::set_permissions(made, std::fs::Permissions::from_mode(0o700))?;
        }
    }
    Ok((home.canonicalize()?, host.canonicalize()?))
}

/// The system's git (the space shows the system read-only, git with it).
fn system_git() -> io::Result<PathBuf> {
    ["/usr/bin/git", "/bin/git", "/usr/local/bin/git"]
        .iter()
        .filter_map(|path| Path::new(path).canonicalize().ok())
        .find(|real| real.is_file() && ["/usr", "/bin"].iter().any(|dir| real.starts_with(dir)))
        .ok_or_else(|| refused("no system git"))
}

/// The allowed hosts of this device as its synced row says now.
fn device_hosts() -> Vec<(String, std::net::SocketAddr)> {
    let rows = session_sandbox::rows_of(&runner_core::WorkItem::default());
    session_sandbox::resolve_hosts(rows.device.as_ref().map_or(&[][..], |device| device.sandbox_hosts.as_slice()))
}

/// The member-space spec of `git`'s space (no argv yet).
fn spec(config: &Config, git: &Git, root: &Path, exe: &Path) -> io::Result<member_space::Spec> {
    let shown = shown(git, root)?;
    let (home, host) = fresh_space(root)?;
    let program = system_git()?;
    let env: Vec<(String, String)> = git
        .get_env()
        .iter()
        .map(|(key, value)| (key.to_string_lossy().into_owned(), value.to_string_lossy().into_owned()))
        .chain([("GIT_TERMINAL_PROMPT".to_string(), "0".to_string())])
        .chain((!config.server.is_empty()).then(|| (session_sandbox::GIT_SERVER_VAR.to_string(), config.server.clone())))
        .collect();
    let plan = member_space::session::Plan {
        exe: exe.to_path_buf(),
        program: program.clone(),
        owner_home: None,
        home,
        host,
        cwd: shown.cwd,
        write: shown.write,
        read: shown.read,
        cache: None,
        env,
        instance: config.instance.clone(),
        hosts: device_hosts(),
        loopback: Vec::new(),
        host_env: std::env::vars().collect(),
    };
    let mut spec = member_space::session::spec(&plan).map_err(refused)?;
    spec.args = std::iter::once(program.display().to_string())
        .chain(git.get_args().iter().map(|arg| arg.to_string_lossy().into_owned()))
        .collect();
    if git.get_args().iter().any(|arg| arg.to_str().is_none()) {
        return Err(refused("an argument that is not UTF-8"));
    }
    Ok(spec)
}

/// [`build_with`] reaching no instance.
#[cfg(test)]
fn build(git: &Git, root: &Path) -> io::Result<Command> {
    build_with(&Config::default(), git, root)
}

/// `eagent::process::Git`'s builder for a sandbox path: the launcher of a
/// fresh git-only session space. Err = the sandbox is unavailable here or
/// the call reaches past one repository of one team.
fn build_with(config: &Config, git: &Git, root: &Path) -> io::Result<Command> {
    let exe = session_sandbox::launcher().map_err(refused)?;
    let spec = spec(config, git, root, &exe)?;
    #[cfg(unix)]
    {
        Ok(member_space::session_command(&exe, &spec))
    }
    #[cfg(not(unix))]
    {
        let _ = spec;
        Err(refused("Linux servers only"))
    }
}

/// A path git printed for `cwd` (its git dir, its common dir), only when it
/// stays in `cwd`'s sandbox; any path when `cwd` is no sandbox's. A
/// teammate writes what a sandboxed git prints: the host never follows it
/// out (a link, a pointer elsewhere).
pub fn confine(cwd: &Path, printed: PathBuf) -> Option<PathBuf> {
    match eagent::process::sandbox_root_of(cwd) {
        None => Some(printed),
        Some(root) => {
            let real = real_path(&printed);
            let inside = repo_of(&root, &real).is_some_and(|repo| repo.is_some() && Some(repo) == repo_of(&root, cwd));
            if !inside {
                log::warn!("{}: git named {} outside its sandbox, not used", cwd.display(), printed.display());
            }
            inside.then_some(real)
        }
    }
}

/// The repository (clone) of `path`'s unit; `Some(None)` = a session dir.
fn repo_of(root: &Path, path: &Path) -> Option<Option<PathBuf>> {
    unit_of(root, &real_path(path)).ok().map(|unit| unit.clone_dir().map(Path::to_path_buf))
}

fn open_plain(path: &Path, options: &mut std::fs::OpenOptions) -> io::Result<std::fs::File> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        // Never through a link; a planted FIFO fails instead of hanging.
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    let file = options.open(path)?;
    if !file.metadata()?.is_file() {
        return Err(io::Error::other(format!("{} is not a file", path.display())));
    }
    Ok(file)
}

/// Writes `bytes` to the file at `path` (made 0600 if new), never through a
/// link: a file in a git dir or worktree a teammate can write.
pub fn write_file(path: &Path, bytes: &[u8]) -> io::Result<()> {
    use std::io::Write as _;
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        options.mode(0o600);
    }
    open_plain(path, &mut options)?.write_all(bytes)
}

/// Reads the file at `path`, never through a link.
pub fn read_file(path: &Path) -> io::Result<String> {
    use std::io::Read as _;
    let mut text = String::new();
    open_plain(path, std::fs::OpenOptions::new().read(true))?.read_to_string(&mut text)?;
    Ok(text)
}

/// Writes `rel` in `worktree` for the host: in a sandbox's worktree only
/// where it stays in it, never through a link.
pub fn write_in(worktree: &Path, rel: &str, bytes: &[u8]) -> io::Result<()> {
    let path = worktree.join(rel);
    if eagent::process::sandbox_root_of(worktree).is_none() {
        return std::fs::write(&path, bytes);
    }
    let parent = path.parent().unwrap_or(worktree);
    if !eagent::process::confined(parent, worktree) || Path::new(rel).components().any(|part| part == std::path::Component::ParentDir) {
        return Err(io::Error::other(format!("{rel} leads out of the worktree")));
    }
    write_file(&path, bytes)
}

/// Removes `rel` in `worktree` (a link itself, never what it names), in a
/// sandbox's worktree only where it stays in it.
pub fn remove_in(worktree: &Path, rel: &str) -> io::Result<()> {
    let path = worktree.join(rel);
    let sandboxed = eagent::process::sandbox_root_of(worktree).is_some();
    if sandboxed && !eagent::process::confined(path.parent().unwrap_or(worktree), worktree) {
        return Err(io::Error::other(format!("{rel} leads out of the worktree")));
    }
    std::fs::remove_file(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    struct TempDir(PathBuf);
    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn sandbox(tag: &str) -> (TempDir, PathBuf) {
        let dir = std::env::temp_dir().join(format!("exp-git-space-{tag}-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let dir = dir.canonicalize().unwrap();
        let root = mark(&dir).unwrap().canonicalize().unwrap();
        (TempDir(dir), root)
    }

    #[test]
    fn a_path_names_its_teams_unit_and_nothing_else() {
        let root = Path::new("/d/sandbox");
        let repo = |rest: &str| unit_of(root, &root.join(rest));
        assert_eq!(repo("t1/repos/acme/web").unwrap(), Unit::Clone(root.join("t1/repos/acme/web")));
        assert_eq!(repo("t1/repos/acme/web/.git/hooks").unwrap(), Unit::GitDir(root.join("t1/repos/acme/web")));
        assert_eq!(repo("t1/repos/acme/web/src").unwrap(), Unit::Clone(root.join("t1/repos/acme/web")));
        assert_eq!(
            repo("t1/repos/acme/web.worktrees/mine/src").unwrap(),
            Unit::Worktree { clone: root.join("t1/repos/acme/web"), worktree: root.join("t1/repos/acme/web.worktrees/mine") }
        );
        assert_eq!(repo("t1/homes/s1").unwrap(), Unit::Dir(root.join("t1/homes/s1")));
        for none in ["t1", "t1/repos", "t1/repos/acme", "t1/repos/acme/web.worktrees", ".spaces/1/home", "t1/other/x", "t1/repos/.x/web"] {
            assert!(repo(none).is_err(), "{none}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_space_shows_the_git_dir_and_the_named_worktree_alone() {
        let (_dir, root) = sandbox("shown");
        let clone = root.join("t1/repos/acme/web");
        let git_dir = clone.join(".git");
        std::fs::create_dir_all(git_dir.join("worktrees/mine")).unwrap();
        std::fs::create_dir_all(git_dir.join("worktrees/sib")).unwrap();
        let (mine, sib) = (root.join("t1/repos/acme/web.worktrees/mine"), root.join("t1/repos/acme/web.worktrees/sib"));
        for (tree, name) in [(&mine, "mine"), (&sib, "sib")] {
            std::fs::create_dir_all(tree).unwrap();
            std::fs::write(tree.join(".git"), format!("gitdir: {}\n", git_dir.join("worktrees").join(name).display())).unwrap();
            std::fs::write(git_dir.join("worktrees").join(name).join("commondir"), "../..\n").unwrap();
        }
        // A sibling whose link is a link is never shown.
        let odd = root.join("t1/repos/acme/web.worktrees/odd");
        std::fs::create_dir_all(&odd).unwrap();
        std::os::unix::fs::symlink("/etc/passwd", odd.join(".git")).unwrap();

        let status = Git::new().current_dir(&mine).args(["status"]);
        let got = shown(&status, &root).unwrap();
        assert_eq!(got.cwd, mine);
        assert_eq!(got.write, vec![git_dir.clone(), mine.clone()]);
        assert_eq!(got.read, vec![sib.join(".git")]);
        // From the clone: its checkout, and a new worktree's dir made.
        let fresh = root.join("t1/repos/acme/web.worktrees/fresh");
        let add = Git::new().current_dir(&clone).args(["worktree", "add"]).arg(&fresh);
        let got = shown(&add, &root).unwrap();
        assert_eq!(got.write, vec![clone.clone(), fresh.clone()]);
        assert!(fresh.is_dir());
        // A rewritten pointer, a rewritten commondir: refused.
        std::fs::write(mine.join(".git"), "gitdir: /home/owner/repo/.git\n").unwrap();
        assert!(shown(&status, &root).is_err());
        std::fs::write(mine.join(".git"), format!("gitdir: {}\n", git_dir.join("worktrees/mine").display())).unwrap();
        std::fs::write(git_dir.join("worktrees/mine/commondir"), "/home/owner/repo/.git\n").unwrap();
        assert!(shown(&status, &root).is_err());
        std::fs::write(git_dir.join("worktrees/mine/commondir"), "../..\n").unwrap();
        assert!(shown(&status, &root).is_ok());
        // Two teams, or two repositories, in one git: refused.
        std::fs::create_dir_all(root.join("t2/repos/acme/web/.git")).unwrap();
        std::fs::create_dir_all(root.join("t1/repos/acme/api/.git")).unwrap();
        assert!(shown(&Git::new().current_dir(&clone).arg("fetch").arg(root.join("t2/repos/acme/web")), &root).is_err());
        assert!(shown(&Git::new().current_dir(&clone).arg("fetch").arg(root.join("t1/repos/acme/api")), &root).is_err());
    }

    #[test]
    fn without_a_launcher_a_sandbox_git_fails_and_never_runs_plain() {
        let (_dir, root) = sandbox("closed");
        let clone = root.join("t1/repos/acme/web");
        std::fs::create_dir_all(clone.join(".git")).unwrap();
        if session_sandbox::launcher().is_err() {
            let err = build(&Git::new().current_dir(&clone).arg("status"), &root).unwrap_err();
            assert!(err.to_string().contains("sandbox"), "{err}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_printed_path_is_used_only_inside_its_sandbox() {
        let (dir, root) = sandbox("confine");
        let clone = root.join("t1/repos/acme/web");
        std::fs::create_dir_all(clone.join(".git/worktrees/mine")).unwrap();
        let mine = root.join("t1/repos/acme/web.worktrees/mine");
        std::fs::create_dir_all(&mine).unwrap();
        let owner = dir.0.join("home/.config");
        std::fs::create_dir_all(&owner).unwrap();
        assert_eq!(confine(&mine, clone.join(".git/worktrees/mine")), Some(clone.join(".git/worktrees/mine")));
        assert_eq!(confine(&mine, owner.clone()), None);
        std::os::unix::fs::symlink(&owner, clone.join(".git/out")).unwrap();
        assert_eq!(confine(&mine, clone.join(".git/out")), None);
        assert_eq!(confine(&mine, root.join("t2/repos/acme/web/.git")), None);
        assert_eq!(confine(&owner, owner.clone()), Some(owner.clone()));
        // A planted link where the host writes is never followed.
        let target = owner.join("autostart");
        std::fs::write(&target, "mine").unwrap();
        std::os::unix::fs::symlink(&target, clone.join(".git/exp-wip-paths")).unwrap();
        assert!(write_file(&clone.join(".git/exp-wip-paths"), b"a\0").is_err());
        assert!(read_file(&clone.join(".git/exp-wip-paths")).is_err());
        assert_eq!(std::fs::read_to_string(&target).unwrap(), "mine");
        std::fs::remove_file(clone.join(".git/exp-wip-paths")).unwrap();
        write_file(&clone.join(".git/exp-wip-paths"), b"a\0").unwrap();
        assert_eq!(std::fs::read(clone.join(".git/exp-wip-paths")).unwrap(), b"a\0");
        // Nor a dir of the worktree that is a link out of it.
        std::os::unix::fs::symlink(&owner, mine.join("out")).unwrap();
        assert!(write_in(&mine, "out/autostart", b"x").is_err());
        assert!(remove_in(&mine, "out/autostart").is_err());
        assert_eq!(std::fs::read_to_string(&target).unwrap(), "mine");
        write_in(&mine, "notes", b"x").unwrap();
    }

    /// Every git this app runs is an `eagent::process::Git`: no crate
    /// spawns `git` itself (the one constructor is `eagent::git_command`).
    #[test]
    fn no_crate_spawns_git_but_through_the_one_builder() {
        let crates = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        // eCode is a library of its own on its own caches (`<data>/ecode`):
        // never a sandbox's path.
        let allowed = [crates.join("eagent/src/git_command.rs")];
        let skipped = ["ecode", "target"];
        let patterns = ["Command::new(\"git\")", "command(\"git\")", "CommandBuilder::new(\"git\")"];
        let mut found = Vec::new();
        let mut stack = vec![crates.to_path_buf()];
        while let Some(dir) = stack.pop() {
            for entry in std::fs::read_dir(&dir).unwrap().flatten() {
                let path = entry.path();
                let name = entry.file_name().to_string_lossy().into_owned();
                if path.is_dir() {
                    let top = path.parent() == Some(crates);
                    if !(top && skipped.contains(&name.as_str())) && name != "tests" && name != "benches" && !name.starts_with('.') {
                        stack.push(path);
                    }
                    continue;
                }
                // A test module moved out to its own file (`<name>/tests.rs`,
                // `*_tests.rs`, behind `#[cfg(test)] mod …;`) is tests' git too.
                let test_file = name == "tests.rs" || name.ends_with("_tests.rs");
                if !name.ends_with(".rs") || test_file || allowed.contains(&path) {
                    continue;
                }
                let text = std::fs::read_to_string(&path).unwrap_or_default();
                // Test modules (`#[cfg(test)] mod …{`, to their closing
                // brace at column 0) are the tests' own git.
                let mut in_test = false;
                let mut armed = false;
                for (number, line) in text.lines().enumerate() {
                    if in_test {
                        in_test = line != "}";
                        continue;
                    }
                    if line == "#[cfg(test)]" {
                        armed = true;
                        continue;
                    }
                    if armed && line.starts_with("mod ") && line.ends_with('{') {
                        in_test = true;
                        armed = false;
                        continue;
                    }
                    armed = false;
                    if patterns.iter().any(|pattern| line.contains(pattern)) && !line.trim_start().starts_with("//") {
                        found.push(format!("{}:{}", path.strip_prefix(crates).unwrap().display(), number + 1));
                    }
                }
            }
        }
        assert!(found.is_empty(), "git spawned past eagent::process::Git: {found:?}");
    }
}
