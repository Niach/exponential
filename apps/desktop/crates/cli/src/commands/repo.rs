//! `exponential repo add <team>/<name> [--create] [--remote <name>]`
//! (#EXP-2175, onboarding without GitHub): points the git work tree in the
//! current directory at a team's hosted repository (`exp://<team>/<name>`),
//! creating it with `--create`, and makes sure git finds `git-remote-exp`.

use std::ffi::OsStr;
use std::path::Path;
use std::process::ExitCode;

use anyhow::{bail, Context as _};

use super::devices::tool_error;
use super::{take_flag, take_value, CommandResult};
use crate::context;

pub const USAGE: &str = "\
Usage: exponential repo add <team>/<name> [--create] [--remote <name>]

  Adds the team's hosted repository as a git remote of the repository in the
  current directory (exp://<team>/<name>), then prints the push to run.

  --create          create the repository when the team has none of that name
  --remote <name>   the remote's name (default: exponential)
";

const DEFAULT_REMOTE: &str = "exponential";

#[derive(Debug, PartialEq, Eq)]
struct AddArgs {
    team: String,
    name: String,
    create: bool,
    remote: String,
}

pub fn run(args: &[String]) -> CommandResult {
    match args.first().map(String::as_str) {
        Some("add") => add(&args[1..]),
        Some("help" | "--help" | "-h") => {
            print!("{USAGE}");
            Ok(ExitCode::SUCCESS)
        }
        None => {
            print!("{USAGE}");
            Ok(ExitCode::from(2))
        }
        Some(other) => {
            eprintln!("Unknown repo command `{other}`.\n");
            print!("{USAGE}");
            Ok(ExitCode::from(2))
        }
    }
}

fn add(args: &[String]) -> CommandResult {
    let args = match parse_add_args(args) {
        Ok(args) => args,
        Err(err) => {
            eprintln!("error: {err:#}\n");
            print!("{USAGE}");
            return Ok(ExitCode::from(2));
        }
    };
    let dir = std::env::current_dir().context("read the current directory")?;
    if !inside_work_tree(&dir) {
        bail!("{} is not inside a git repository. Run `git init` first.", dir.display());
    }

    let ctx = context::load()?;
    let teams = api::mcp_tools::teams_list(&ctx.trpc).map_err(tool_error).context("list your teams")?;
    let Some(team) = teams
        .iter()
        .find(|team| team.slug.eq_ignore_ascii_case(&args.team) || team.id == args.team)
    else {
        bail!("You are not a member of a team `{}`.", args.team);
    };
    let repos = api::repositories::list(&ctx.trpc, &team.id)
        .map_err(tool_error)
        .context("list the team's repositories")?;
    let url = match find_hosted(&repos, &team.slug, &args.name) {
        Some(repo) => remote_url_of(repo, &team.slug, &args.name),
        None => {
            let full_name = format!("{}/{}", team.slug, args.name);
            if !args.create && !confirm_create(&full_name)? {
                bail!("{full_name} does not exist. Re-run with --create to create it.");
            }
            api::repositories::create(&ctx.trpc, &team.id, &args.name, None, None, None, None)
                .map_err(tool_error)
                .with_context(|| format!("create {full_name}"))?;
            println!("Created {full_name}.");
            ecode_remote_url(&team.slug, &args.name)
        }
    };

    match set_remote(&dir, &args.remote, &url)? {
        RemoteAction::Add => println!("Added remote `{}` → {url}", args.remote),
        RemoteAction::SetUrl { from } => println!("Remote `{}`: {from} → {url}", args.remote),
        RemoteAction::Keep => println!("Remote `{}` already points at {url}", args.remote),
    }

    // git finds `git-remote-exp` on the PATH of the shell that runs the push,
    // not this process's: say so when the link landed outside it.
    let user_path = std::env::var_os("PATH").unwrap_or_default();
    coding::ecode_helper::install_git_helper(&ctx.data_dir);
    if !on_path(&user_path, HELPER) {
        // The helper's dir went in front of this process's PATH.
        let linked = std::env::var_os("PATH")
            .filter(|path| *path != user_path)
            .and_then(|path| std::env::split_paths(&path).next());
        match linked {
            Some(dir) => println!("Add {} to your PATH so git finds {HELPER}.", dir.display()),
            None => println!("{HELPER} is not on your PATH: git cannot push to exp:// without it."),
        }
    }

    println!();
    println!("Next: {}", next_command(&args.remote, &current_branch(&dir)));
    Ok(ExitCode::SUCCESS)
}

const HELPER: &str = "git-remote-exp";

/// Without `--create`, an interactive run asks; a script gets the error.
fn confirm_create(full_name: &str) -> anyhow::Result<bool> {
    if !crate::term::stdin_is_tty() {
        return Ok(false);
    }
    let answer = crate::term::prompt_line(&format!("{full_name} does not exist. Create it? [y/N] "))?;
    Ok(matches!(answer.trim().to_lowercase().as_str(), "y" | "yes"))
}

fn parse_add_args(args: &[String]) -> anyhow::Result<AddArgs> {
    let mut args = args.to_vec();
    let create = take_flag(&mut args, "--create");
    let remote = match take_value(&mut args, "--remote") {
        None => DEFAULT_REMOTE.to_string(),
        Some(remote) if valid_remote_name(&remote) => remote,
        Some(remote) => bail!("`{remote}` is not a valid remote name"),
    };
    super::reject_unknown_flags(&args)?;
    let target = match args.as_slice() {
        [target] => target,
        [] => bail!("name the repository: <team>/<name>"),
        [_, extra, ..] => bail!("unexpected argument `{extra}`"),
    };
    let (team, name) = parse_target(target)?;
    Ok(AddArgs { team, name, create, remote })
}

/// `<team>/<name>`; a pasted `exp://<team>/<name>` reads the same.
fn parse_target(target: &str) -> anyhow::Result<(String, String)> {
    let trimmed = target.strip_prefix("exp://").unwrap_or(target).trim_end_matches('/');
    let Some((team, name)) = trimmed.split_once('/') else {
        bail!("`{target}` is not <team>/<name>");
    };
    if team.is_empty() || name.is_empty() || name.contains('/') {
        bail!("`{target}` is not <team>/<name>");
    }
    if !valid_repo_name(name) {
        bail!("`{name}` is not a valid repository name: use letters, digits, '.', '_' or '-'");
    }
    Ok((team.to_string(), name.to_string()))
}

/// The server's rule (`lib/ecode/repo-names.ts`).
fn valid_repo_name(name: &str) -> bool {
    name.len() <= 100
        && !name.is_empty()
        && name.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
        && !name.starts_with('.')
        && !name.ends_with(".git")
}

fn valid_remote_name(name: &str) -> bool {
    !name.is_empty() && !name.starts_with('-') && !name.chars().any(|c| c.is_whitespace() || c.is_control())
}

fn ecode_remote_url(team_slug: &str, name: &str) -> String {
    format!("exp://{team_slug}/{name}")
}

/// The team's hosted (eCode) repository of that name.
fn find_hosted<'a>(
    repos: &'a [api::repositories::TeamRepository],
    team_slug: &str,
    name: &str,
) -> Option<&'a api::repositories::TeamRepository> {
    let full_name = format!("{team_slug}/{name}");
    repos
        .iter()
        .find(|repo| repo.provider == "ecode" && repo.full_name.eq_ignore_ascii_case(&full_name))
}

/// The row's own remote when it has one, else the one the server would build.
fn remote_url_of(repo: &api::repositories::TeamRepository, team_slug: &str, name: &str) -> String {
    repo.remote_url
        .clone()
        .filter(|url| !url.is_empty())
        .unwrap_or_else(|| ecode_remote_url(team_slug, name))
}

#[derive(Debug, PartialEq, Eq)]
enum RemoteAction {
    Add,
    SetUrl { from: String },
    Keep,
}

/// From the remote's current URL (`git remote get-url`, `None` = no remote).
fn decide_remote(current: Option<&str>, url: &str) -> RemoteAction {
    match current.map(str::trim) {
        None => RemoteAction::Add,
        Some(current) if current == url => RemoteAction::Keep,
        Some(current) => RemoteAction::SetUrl { from: current.to_string() },
    }
}

fn next_command(remote: &str, branch: &str) -> String {
    format!("git push -u {remote} {branch}")
}

fn on_path(path: &OsStr, program: &str) -> bool {
    std::env::split_paths(path).any(|dir| !dir.as_os_str().is_empty() && dir.join(program).exists())
}

fn git(dir: &Path, args: &[&str]) -> anyhow::Result<std::process::Output> {
    terminal::process::Git::new()
        .args(args)
        .current_dir(dir)
        .command()
        .and_then(|mut command| command.output())
        .context("run git (is it installed?)")
}

fn git_stdout(dir: &Path, args: &[&str]) -> Option<String> {
    let out = git(dir, args).ok()?;
    out.status.success().then(|| String::from_utf8_lossy(&out.stdout).trim().to_string())
}

fn inside_work_tree(dir: &Path) -> bool {
    git_stdout(dir, &["rev-parse", "--is-inside-work-tree"]).as_deref() == Some("true")
}

/// Adds the remote, or points it at `url`; the same URL is left alone.
fn set_remote(dir: &Path, remote: &str, url: &str) -> anyhow::Result<RemoteAction> {
    let current = git_stdout(dir, &["remote", "get-url", remote]);
    let action = decide_remote(current.as_deref(), url);
    let args: &[&str] = match action {
        RemoteAction::Add => &["remote", "add", remote, url],
        RemoteAction::SetUrl { .. } => &["remote", "set-url", remote, url],
        RemoteAction::Keep => return Ok(action),
    };
    let out = git(dir, args)?;
    if !out.status.success() {
        bail!("git {}: {}", args.join(" "), String::from_utf8_lossy(&out.stderr).trim());
    }
    Ok(action)
}

/// The checked-out branch; an unborn one by its symbolic HEAD, a detached
/// HEAD as `main`.
fn current_branch(dir: &Path) -> String {
    git_stdout(dir, &["symbolic-ref", "--short", "HEAD"])
        .filter(|branch| !branch.is_empty())
        .unwrap_or_else(|| "main".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use api::repositories::TeamRepository;

    fn strings(args: &[&str]) -> Vec<String> {
        args.iter().map(|arg| arg.to_string()).collect()
    }

    #[test]
    fn repo_add_args_parse() {
        assert_eq!(
            parse_add_args(&strings(&["acme/app"])).unwrap(),
            AddArgs { team: "acme".into(), name: "app".into(), create: false, remote: "exponential".into() }
        );
        assert_eq!(
            parse_add_args(&strings(&["--create", "exp://acme/app", "--remote", "origin"])).unwrap(),
            AddArgs { team: "acme".into(), name: "app".into(), create: true, remote: "origin".into() }
        );
        assert_eq!(parse_add_args(&strings(&["acme/app", "--remote=up"])).unwrap().remote, "up");
        assert!(parse_add_args(&strings(&[])).is_err());
        assert!(parse_add_args(&strings(&["acme/app", "extra"])).is_err());
        assert!(parse_add_args(&strings(&["acme/app", "--force"])).is_err());
        assert!(parse_add_args(&strings(&["acme/app", "--remote"])).is_err());
    }

    #[test]
    fn repo_target_is_team_slash_name() {
        assert_eq!(parse_target("acme/my-app.v2").unwrap(), ("acme".into(), "my-app.v2".into()));
        for bad in ["acme", "/app", "acme/", "acme/a/b", "acme/.hidden", "acme/app.git", "acme/a b"] {
            assert!(parse_target(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn repo_remote_decision() {
        assert_eq!(decide_remote(None, "exp://acme/app"), RemoteAction::Add);
        assert_eq!(decide_remote(Some("exp://acme/app\n"), "exp://acme/app"), RemoteAction::Keep);
        assert_eq!(
            decide_remote(Some("git@github.com:acme/app.git"), "exp://acme/app"),
            RemoteAction::SetUrl { from: "git@github.com:acme/app.git".into() }
        );
    }

    #[test]
    fn repo_next_command() {
        assert_eq!(next_command("exponential", "main"), "git push -u exponential main");
    }

    #[test]
    fn repo_finds_the_hosted_one() {
        let repos = [
            TeamRepository { id: "1".into(), full_name: "acme/app".into(), provider: "github".into(), remote_url: None },
            TeamRepository {
                id: "2".into(),
                full_name: "acme/app".into(),
                provider: "ecode".into(),
                remote_url: Some("exp://acme/app".into()),
            },
            TeamRepository { id: "3".into(), full_name: "acme/web".into(), provider: "ecode".into(), remote_url: None },
        ];
        assert_eq!(find_hosted(&repos, "acme", "app").map(|repo| repo.id.as_str()), Some("2"));
        assert_eq!(find_hosted(&repos, "acme", "nope"), None);
        assert_eq!(remote_url_of(&repos[2], "acme", "web"), "exp://acme/web");
    }

    #[test]
    fn repo_remote_added_then_updated_in_a_real_repo() {
        let dir = std::env::temp_dir().join(format!("exp-repo-add-{}-{}", std::process::id(), uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        assert!(git(&dir, &["init", "-q"]).unwrap().status.success());
        assert!(git(&dir, &["symbolic-ref", "HEAD", "refs/heads/trunk"]).unwrap().status.success());
        assert!(inside_work_tree(&dir));
        assert_eq!(current_branch(&dir), "trunk");

        assert_eq!(set_remote(&dir, "exponential", "exp://acme/app").unwrap(), RemoteAction::Add);
        assert_eq!(git_stdout(&dir, &["remote", "get-url", "exponential"]).as_deref(), Some("exp://acme/app"));
        assert_eq!(set_remote(&dir, "exponential", "exp://acme/app").unwrap(), RemoteAction::Keep);
        assert_eq!(
            set_remote(&dir, "exponential", "exp://acme/web").unwrap(),
            RemoteAction::SetUrl { from: "exp://acme/app".into() }
        );
        assert_eq!(git_stdout(&dir, &["remote", "get-url", "exponential"]).as_deref(), Some("exp://acme/web"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
