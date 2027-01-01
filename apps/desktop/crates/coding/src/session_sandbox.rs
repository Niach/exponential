//! #EXP-2231 (`packages/domain-contract/fixtures/device-sandbox.json`): a
//! teammate's session on a shared device, run in the device's SANDBOX.
//!
//! WHO ([`decide`]): from the synced rows, on the device: the row says it is
//! sandboxed, or the device's sandbox is on and the person its tree works for
//! is not the device's owner (a root nobody here can see counts as a
//! teammate's). Such a session is NEVER started unsandboxed: every step that
//! fails refuses the start with the fixture's copy
//! ([`DisabledReason::SandboxRefused`](crate::DisabledReason)).
//!
//! WHERE: `<data>/sandbox/<teamId>/` holds the team's own clones
//! (`repos/<owner>/<name>`, never the owner's), its caches (`cache/`), each
//! session's private HOME (`homes/<sessionId>`) and host-only dir
//! (`sessions/<sessionId>`). What the session sees of it, and of the rest of
//! the machine, is `member_space::session`'s.
//!
//! CREDENTIALS: the picked login's ACCESS token alone, written into the
//! session's HOME ([`login`]); the session's MCP key in its env; the
//! repository's git token in the team clone's git dir: an `exp://` remote's
//! helper (`/exp/bin/git-remote-exp`) signs in with it alone, at the
//! instance as the session reaches it ([`GIT_SERVER_VAR`]).

use std::collections::HashMap;
use std::net::{IpAddr, SocketAddr, ToSocketAddrs as _};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, RwLock};

use domain::rows::DeviceRow;
use runner_core::WorkItem;
use eagent::spawn::SpaceWrap;

use crate::agent::CodingAgent;

/// What the device knows of a session's tree from its synced rows.
#[derive(Clone, Debug, Default)]
pub struct Rows {
    /// THIS device's row.
    pub device: Option<DeviceRow>,
    /// The tree's root's `user_id` (`None` = not visible here).
    pub root_user_id: Option<String>,
}

type RowsFn = Arc<dyn Fn(&WorkItem) -> Rows + Send + Sync>;

static ROWS: RwLock<Option<RowsFn>> = RwLock::new(None);

/// The host's synced store, read at every start (the daemon installs it).
pub fn install_rows(rows: RowsFn) {
    *ROWS.write().unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(rows);
}

pub(crate) fn rows_of(row: &WorkItem) -> Rows {
    let rows = ROWS.read().unwrap_or_else(|poisoned| poisoned.into_inner()).clone();
    rows.map(|rows| rows(row)).unwrap_or_default()
}

/// `sandboxed || (device.sandbox && root.user_id != device owner)`.
pub fn decide(row: &WorkItem, rows: &Rows) -> bool {
    if row.sandboxed {
        return true;
    }
    let Some(device) = &rows.device else { return false };
    let tree_is_owner = matches!((&rows.root_user_id, &device.user_id), (Some(root), Some(owner)) if root == owner);
    domain::device_sandbox::is_sandboxed(device.sandbox, tree_is_owner)
}

/// Whether `row` runs sandboxed here, with the rows that said so.
pub fn sandboxed(row: &WorkItem) -> (bool, Rows) {
    let rows = rows_of(row);
    (decide(row, &rows), rows)
}

static PROBED: Mutex<Option<(PathBuf, Result<(), String>)>> = Mutex::new(None);

/// The daemon's probe ([`member_space::probe_session`]) of `exe`, the binary
/// that is the launcher.
pub fn set_probed(exe: PathBuf, probed: Result<(), String>) {
    *PROBED.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = Some((exe, probed));
}

/// The launcher, once the probe read ok here (`availableCases`); else why not.
pub fn launcher() -> Result<PathBuf, String> {
    if !cfg!(target_os = "linux") {
        return Err("Linux servers only".into());
    }
    match PROBED.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).as_ref() {
        Some((exe, Ok(()))) => Ok(exe.clone()),
        Some((_, Err(reason))) => Err(reason.clone()),
        None => Err("not probed yet".into()),
    }
}

/// `copy.unavailable` for this device.
pub fn refusal(device_label: &str) -> crate::DisabledReason {
    crate::DisabledReason::SandboxRefused { message: domain::device_sandbox::unavailable(device_label) }
}

/// `copy.noToken`.
pub fn no_token() -> crate::DisabledReason {
    crate::DisabledReason::SandboxRefused { message: domain::device_sandbox::DEVICE_SANDBOX.copy.no_token.clone() }
}

fn segment(id: &str) -> Option<&str> {
    let plain = !id.is_empty() && id.len() <= 64 && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
    plain.then_some(id)
}

/// A team's place on this device (`<data>/sandbox/<teamId>`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TeamDirs {
    pub root: PathBuf,
}

impl TeamDirs {
    /// `None` = an id that is no path segment.
    pub fn of(data_dir: &Path, team_id: &str) -> Option<TeamDirs> {
        Some(TeamDirs { root: data_dir.join("sandbox").join(segment(team_id)?) })
    }

    /// The team's own clones: `repos/<owner>/<name>`.
    pub fn repos_root(&self) -> PathBuf {
        self.root.join("repos")
    }

    pub fn cache(&self) -> PathBuf {
        self.root.join("cache")
    }

    pub fn home(&self, session_id: &str) -> Option<PathBuf> {
        Some(self.root.join("homes").join(segment(session_id)?))
    }

    /// A repo-less session's scratch dir: `scratch/<root>/<session>`
    /// inside the team's place (never the owner's `<data>/scratch`).
    pub fn scratch(&self, root_id: &str, session_id: &str) -> Option<PathBuf> {
        Some(self.root.join("scratch").join(segment(root_id)?).join(segment(session_id)?))
    }

    pub fn host(&self, session_id: &str) -> Option<PathBuf> {
        Some(self.root.join("sessions").join(segment(session_id)?))
    }

    /// Made (0700), real paths: the launcher refuses a link.
    pub fn ensure(&self, session_id: &str) -> Result<(PathBuf, PathBuf), String> {
        let (home, host) = (self.home(session_id).ok_or("the session id")?, self.host(session_id).ok_or("the session id")?);
        // Every git on what lies below runs in the sandbox (`git_space`).
        if let Some(data) = self.root.parent().and_then(Path::parent) {
            crate::git_space::mark(data).map_err(|err| format!("the sandbox's root: {err}"))?;
        }
        for dir in [&self.root, &self.repos_root(), &self.cache(), &home, &host] {
            make_private(dir)?;
        }
        Ok((real(&home)?, real(&host)?))
    }
}

fn make_private(dir: &Path) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|err| format!("{}: {err}", dir.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700)).map_err(|err| format!("{}: {err}", dir.display()))?;
    }
    Ok(())
}

fn real(path: &Path) -> Result<PathBuf, String> {
    path.canonicalize().map_err(|err| format!("{}: {err}", path.display()))
}

/// Where an agent's login lives in the session's HOME (host path) and the
/// variable that names it inside.
pub fn config_dir(home: &Path, agent: CodingAgent) -> (PathBuf, &'static str, String) {
    let sub = match agent {
        CodingAgent::Claude => ".claude",
        CodingAgent::Codex => ".codex",
    };
    let var = crate::agent_profiles::config_env_var(agent).unwrap_or("HOME");
    (home.join(sub), var, format!("{}/{sub}", member_space::SPACE_HOME))
}

/// The picked login (`account`, a profile of `data_dir`) as its ACCESS token
/// alone, written into the session's HOME; `(var, inside path)` for its env.
/// Err = a login without one (`copy.noToken`).
pub fn login(data_dir: &Path, home: &Path, agent: CodingAgent, account: Option<&str>) -> Result<(String, String), crate::DisabledReason> {
    // #EXP-2312: a Codex profile on a custom provider that needs no login (a
    // local model, a gateway route) has no token to carry: its model pick and
    // provider entry are the login, credentials stripped
    // (`eagent::codex_provider::sandbox_config`).
    if agent == CodingAgent::Codex {
        let carried = crate::agent_profiles::account_dir(data_dir, Some(agent), account)
            .and_then(|dir| std::fs::read_to_string(dir.join("config.toml")).ok())
            .and_then(|config| eagent::codex_provider::sandbox_config(&config));
        if let Some(carried) = carried {
            let (dir, var, inside) = config_dir(home, agent);
            make_private(&dir).map_err(|_| no_token())?;
            crate::atomic_config::write_atomic(&dir.join("config.toml"), &carried).map_err(|_| no_token())?;
            return Ok((var.to_string(), inside));
        }
    }
    let document = crate::space_logins::access_document(data_dir, agent, account).ok_or_else(no_token)?;
    let (dir, var, inside) = config_dir(home, agent);
    make_private(&dir).map_err(|_| no_token())?;
    let file = match agent {
        CodingAgent::Claude => ".credentials.json",
        CodingAgent::Codex => crate::agent_login::CODEX_AUTH_FILE,
    };
    crate::atomic_config::write_atomic(&dir.join(file), &document.to_string()).map_err(|_| no_token())?;
    Ok((var.to_string(), inside))
}

/// `(host, port)` of a URL.
pub fn endpoint(url: &str) -> Option<(String, u16)> {
    let (scheme, rest) = url.split_once("://")?;
    let authority = rest.split(['/', '?', '#']).next()?.rsplit('@').next()?;
    let default = if scheme == "http" { 80 } else { 443 };
    let (host, port) = match authority.rsplit_once(':') {
        Some((host, port)) if !port.contains(']') => (host, port.parse().ok()?),
        _ => (authority, default),
    };
    let host = host.trim_start_matches('[').trim_end_matches(']');
    (!host.is_empty()).then(|| (host.to_string(), port))
}

fn is_loopback(host: &str) -> bool {
    host == "localhost" || host.parse::<IpAddr>().is_ok_and(|ip| ip.is_loopback())
}

/// What the session reaches of this host: the instance and the ports of the
/// device's own loopback servers (the MCP gateway, code mode, the team hub)
/// its URLs name. Each is a token's door, nothing more.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Reach {
    pub instance: Option<(String, u16)>,
    pub loopback: Vec<u16>,
    /// The instance's URL as the session reaches it.
    pub server: String,
}

/// The instance an `exp://` remote's helper talks to inside a sandbox (it
/// then signs in with the repository's own token: `git_remote_exp::auth_from_env`).
pub const GIT_SERVER_VAR: &str = "EXP_GIT_SERVER";

impl Reach {
    pub fn new(instance_url: &str) -> Reach {
        let mut reach = Reach { instance: endpoint(instance_url), loopback: Vec::new(), server: String::new() };
        reach.server = reach.inside(instance_url.trim_end_matches('/'));
        reach
    }

    /// `url` as the session reaches it: the instance's on loopback at its
    /// stand-in ([`member_space::net::INSTANCE_ADDR`]); another loopback
    /// server's UNCHANGED, its port opened (the space's own loopback
    /// forwards it to the host's, so the `Host` it checks still matches);
    /// any other as it is.
    pub fn inside(&mut self, url: &str) -> String {
        let Some((host, port)) = endpoint(url).filter(|(host, _)| is_loopback(host)) else { return url.to_string() };
        if !self.instance.as_ref().is_some_and(|(_, instance)| *instance == port) {
            if !self.loopback.contains(&port) {
                self.loopback.push(port);
            }
            return url.to_string();
        }
        let authority = |host: &str| if host.contains(':') { format!("[{host}]:{port}") } else { format!("{host}:{port}") };
        url.replacen(&authority(&host), &format!("{}:{port}", member_space::net::INSTANCE_ADDR), 1)
    }
}

/// `devices.sandbox_hosts` resolved now, each address checked by
/// `hostAllowed` (`addressCases`): what the session may reach on the LAN.
pub fn resolve_hosts(entries: &[String]) -> Vec<(String, SocketAddr)> {
    let mut out: Vec<(String, SocketAddr)> = Vec::new();
    for entry in entries {
        let Some(valid) = domain::device_sandbox::valid_host(entry) else { continue };
        let Some((host, port)) = valid.rsplit_once(':').and_then(|(host, port)| Some((host.trim_start_matches('[').trim_end_matches(']').to_string(), port.parse::<u16>().ok()?))) else {
            continue;
        };
        let addrs: Vec<IpAddr> = match host.parse::<IpAddr>() {
            Ok(ip) => vec![ip],
            Err(_) => (host.as_str(), port).to_socket_addrs().map(|addrs| addrs.map(|addr| addr.ip()).collect()).unwrap_or_default(),
        };
        let resolved = HashMap::from([(host.clone(), addrs.clone())]);
        for ip in addrs {
            let addr = SocketAddr::new(ip, port);
            if domain::device_sandbox::host_allowed(ip, port, entries, &resolved) && member_space::net::lan_allowed(ip) && !out.iter().any(|(_, have)| *have == addr) {
                out.push((host.clone(), addr));
            }
        }
    }
    out
}

/// What a sandboxed launch carries from its prepare to its spawn.
#[derive(Clone, Debug)]
pub struct Launch {
    pub exe: PathBuf,
    pub dirs: TeamDirs,
    /// The session's private HOME and host-only dir (real paths).
    pub home: PathBuf,
    pub host: PathBuf,
    pub hosts: Vec<(String, SocketAddr)>,
    pub reach: Reach,
    /// The login's `(var, inside path)` ([`login`]).
    pub login: (String, String),
    /// The device's label for the fixture's refusal (`copy.unavailable`).
    pub label: String,
    /// The session's opened copies of encrypted files (its own, no other's).
    pub files: Option<PathBuf>,
}

/// The owner's HOME (the toolchains are shown from it).
fn owner_home() -> Option<PathBuf> {
    dirs::home_dir().and_then(|home| home.canonicalize().ok())
}

/// The spawn's [`SpaceWrap`]: `program` in `cwd` (the worktree, or a
/// scratch dir), `clone` = the team's clone (its git dir read-write), `env`
/// = the run's own pairs, `arg_roots` = where the launch files its argv
/// names lie.
pub fn wrap(launch: &Launch, program: &Path, cwd: &Path, clone: Option<&Path>, env: Vec<(String, String)>, arg_roots: Vec<PathBuf>) -> Result<SpaceWrap, String> {
    let program = which(program).ok_or_else(|| format!("{} is not installed", program.display()))?;
    let mut write = vec![real(&launch.dirs.cache())?];
    if let Some(clone) = clone {
        let git = real(&clone.join(".git"))?;
        // Never the owner's clone: only this team's.
        if !git.starts_with(real(&launch.dirs.repos_root())?) {
            return Err(format!("{} is not the team's clone", clone.display()));
        }
        write.push(git);
    }
    let cwd = real(cwd)?;
    if !cwd.starts_with(real(&launch.dirs.root)?) && !cwd.starts_with(real(&launch.home)?) {
        return Err(format!("{} is not the team's", cwd.display()));
    }
    let mut env = env;
    env.push(launch.login.clone());
    env.push((GIT_SERVER_VAR.to_string(), launch.reach.server.clone()));
    let plan = member_space::session::Plan {
        exe: launch.exe.clone(),
        program,
        owner_home: owner_home(),
        home: launch.home.clone(),
        host: launch.host.clone(),
        cwd,
        write,
        read: launch.files.iter().map(|dir| real(dir)).collect::<Result<_, _>>()?,
        cache: Some(real(&launch.dirs.cache())?),
        env,
        instance: launch.reach.instance.clone(),
        hosts: launch.hosts.clone(),
        loopback: launch.reach.loopback.clone(),
        host_env: std::env::vars().collect(),
    };
    let spec = member_space::session::spec(&plan)?;
    Ok(SpaceWrap {
        launcher: launch.exe.display().to_string(),
        launcher_arg: member_space::SESSION_ARG.to_string(),
        spec_env: member_space::SPEC_ENV.to_string(),
        spec: serde_json::to_value(&spec).map_err(|err| err.to_string())?,
        arg_roots,
    })
}

/// A program name on the login `PATH`, or the path itself.
fn which(program: &Path) -> Option<PathBuf> {
    if program.is_absolute() {
        return program.exists().then(|| program.to_path_buf());
    }
    let path = eagent::spawn::login_path();
    std::env::split_paths(&path).map(|dir| dir.join(program)).find(|candidate| candidate.is_file())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(value: serde_json::Value) -> WorkItem {
        WorkItem::from(serde_json::from_value::<domain::rows::SessionRow>(value).unwrap())
    }

    fn device(sandbox: bool) -> DeviceRow {
        serde_json::from_value(serde_json::json!({"id": "d1", "user_id": "owner", "sandbox": sandbox, "shared_team_ids": "{t1}"})).unwrap()
    }

    #[test]
    fn the_daemon_decides_from_the_synced_rows() {
        let teammate = row(serde_json::json!({"id": "s1", "team_id": "t1"}));
        let marked = row(serde_json::json!({"id": "s1", "team_id": "t1", "sandboxed": true}));
        let rows = |sandbox: bool, root: Option<&str>| Rows { device: Some(device(sandbox)), root_user_id: root.map(str::to_string) };
        // sandboxedCases, from the device's side.
        assert!(decide(&teammate, &rows(true, Some("mira"))));
        assert!(!decide(&teammate, &rows(true, Some("owner"))));
        assert!(!decide(&teammate, &rows(false, Some("mira"))));
        // A root nobody here can see is a teammate's.
        assert!(decide(&teammate, &rows(true, None)));
        // The row's own word wins, whatever the device says now.
        assert!(decide(&marked, &rows(false, Some("owner"))));
        assert!(decide(&marked, &Rows::default()));
        assert!(!decide(&teammate, &Rows::default()));
    }

    #[test]
    fn a_start_where_the_sandbox_is_unavailable_says_the_fixtures_copy() {
        assert_eq!(refusal("mint").message(), "mint can't sandbox teammates' sessions. Its owner can allow full access.");
        assert_eq!(no_token().message(), "This login can't be used in the sandbox");
        if !cfg!(target_os = "linux") {
            assert!(launcher().is_err());
        }
    }

    #[test]
    fn the_team_dirs_are_its_own() {
        let dirs = TeamDirs::of(Path::new("/data"), "t-1").unwrap();
        assert_eq!(dirs.repos_root(), Path::new("/data/sandbox/t-1/repos"));
        assert_eq!(crate::git_worktree::clone_path(&dirs.repos_root(), "acme/web"), Path::new("/data/sandbox/t-1/repos/acme/web"));
        assert_eq!(dirs.cache(), Path::new("/data/sandbox/t-1/cache"));
        assert_eq!(dirs.home("s1").unwrap(), Path::new("/data/sandbox/t-1/homes/s1"));
        assert!(TeamDirs::of(Path::new("/data"), "../x").is_none());
        assert!(dirs.home("../../etc").is_none());
        // A repo-less session's scratch dir stays in the team's place.
        assert_eq!(dirs.scratch("r1", "s1").unwrap(), Path::new("/data/sandbox/t-1/scratch/r1/s1"));
        assert!(dirs.scratch("..", "s1").is_none());
    }

    #[test]
    fn loopback_urls_reach_their_stand_ins() {
        let mut reach = Reach::new("http://localhost:3000");
        // A loopback server keeps its URL (and the Host it checks).
        assert_eq!(reach.inside("http://127.0.0.1:4455/gateway"), "http://127.0.0.1:4455/gateway");
        assert_eq!(reach.inside("http://localhost:3000/api/mcp"), "http://198.18.0.3:3000/api/mcp");
        assert_eq!(reach.inside("https://exponential.at/api/mcp"), "https://exponential.at/api/mcp");
        assert_eq!(reach.inside("http://127.0.0.1:4455/mcp"), "http://127.0.0.1:4455/mcp");
        assert_eq!(reach.inside("http://localhost:5100/mcp"), "http://localhost:5100/mcp");
        assert_eq!(reach.loopback, vec![4455, 5100]);
        assert_eq!(reach.instance, Some(("localhost".to_string(), 3000)));
        assert_eq!(reach.server, "http://198.18.0.3:3000");
        assert_eq!(Reach::new("https://exponential.at/").server, "https://exponential.at");
    }

    #[test]
    fn only_allowed_lan_addresses_are_resolved() {
        let hosts = ["192.168.1.20:5432", "127.0.0.1:22", "100.100.100.100:53", "169.254.169.254:80", "localhost:5432", "[fd00::12]:8080"].map(String::from);
        let got: Vec<String> = resolve_hosts(&hosts).into_iter().map(|(_, addr)| addr.to_string()).collect();
        assert_eq!(got, ["192.168.1.20:5432", "[fd00::12]:8080"]);
    }

    #[test]
    fn the_wrap_runs_in_the_teams_dirs_alone() {
        let data = std::env::temp_dir().join(format!("exp-sandbox-wrap-{}", uuid::Uuid::new_v4()));
        let dirs = TeamDirs::of(&data, "t1").unwrap();
        let (home, host) = dirs.ensure("s1").unwrap();
        let clone = dirs.repos_root().join("acme/web");
        std::fs::create_dir_all(clone.join(".git")).unwrap();
        let worktree = dirs.repos_root().join("acme/web.worktrees/mine");
        std::fs::create_dir_all(&worktree).unwrap();
        let owners = data.join("repos/acme/web");
        std::fs::create_dir_all(owners.join(".git")).unwrap();
        let exe = std::env::current_exe().unwrap();
        let launch = Launch {
            label: "mint".into(),
            exe: exe.clone(),
            dirs: dirs.clone(),
            home,
            host,
            hosts: Vec::new(),
            reach: Reach::new("https://exponential.at"),
            login: ("CLAUDE_CONFIG_DIR".into(), "/space/.claude".into()),
            files: None,
        };
        let env = vec![("EXP_MCP_TOKEN".to_string(), "k".to_string()), ("SSH_AUTH_SOCK".to_string(), "/x".to_string())];
        let wrap = wrap(&launch, &exe, &worktree, Some(&clone), env.clone(), vec![data.join("claude-hooks")]).unwrap();
        let spec: member_space::Spec = serde_json::from_value(wrap.spec.clone()).unwrap();
        let session = spec.session.as_ref().unwrap();
        assert!(session.binds.iter().any(|bind| bind.write && bind.path == real(&clone.join(".git")).unwrap()));
        assert!(spec.env.iter().any(|(k, v)| k == "CLAUDE_CONFIG_DIR" && v == "/space/.claude"));
        assert!(spec.env.iter().any(|(k, v)| k == GIT_SERVER_VAR && v == "https://exponential.at"));
        assert!(!spec.env.iter().any(|(k, _)| k == "EXP_GIT_TOKEN"), "the token stays in the clone's git dir");
        assert!(!spec.env.iter().any(|(k, _)| k == "SSH_AUTH_SOCK"));
        // Never the owner's clone, never a dir outside the team's.
        assert!(super::wrap(&launch, &exe, &worktree, Some(&owners), env.clone(), Vec::new()).is_err());
        assert!(super::wrap(&launch, &exe, &owners, None, env.clone(), Vec::new()).is_err());

        // The transport completes it with the spawn's argv and launch files.
        let hooks = data.join("claude-hooks/1");
        std::fs::create_dir_all(&hooks).unwrap();
        std::fs::write(hooks.join("mcp.json"), "{}").unwrap();
        let mcp = real(&hooks.join("mcp.json")).unwrap();
        let mut run = eagent::spawn::SpawnSpec::new(exe.display().to_string()).args(["--mcp-config", &mcp.display().to_string()]).env("EXP_MCP_TOKEN", "k");
        run.space = Some(eagent::spawn::SpaceWrap { arg_roots: vec![real(&data).unwrap()], ..wrap });
        let spawned = eagent::spawn::sandboxed(&run).unwrap();
        assert_eq!(spawned.args, [member_space::SESSION_ARG]);
        let (key, json) = &spawned.env[0];
        assert_eq!(key, member_space::SPEC_ENV);
        let spec: member_space::Spec = serde_json::from_str(json).unwrap();
        assert_eq!(spec.args, [exe.display().to_string(), "--mcp-config".to_string(), mcp.display().to_string()]);
        assert!(spec.session.unwrap().binds.iter().any(|bind| !bind.write && bind.path == mcp));
        let _ = std::fs::remove_dir_all(&data);
    }
}
