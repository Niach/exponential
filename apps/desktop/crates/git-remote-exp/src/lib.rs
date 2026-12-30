//! git's remote helper for `exp://<team>/<repo>` (#EXP-1616, eCode E3):
//! `git clone/fetch/push exp://…` on eCode's own git, where the team bucket
//! IS the remote ([`ecode::exp_git`]). Plain git clients reach eCode only
//! through this helper.
//!
//! The protocol (gitremote-helpers(7)): `capabilities`, `option`, `list`
//! (`for-push`), batches of `fetch <sha> <name>` and of `push
//! [+]<src>:<dst>`, each batch ended by a blank line. git sets `GIT_DIR`.
//!
//! Auth: a short-lived repo token. Hosts resolve it their own way
//! ([`main_with`]): the CLI and the desktop app from their signed-in
//! account (`repositories.credentials {remote}`), the standalone binary from
//! the environment ([`auth_from_env`]).
//!
//! #EXP-2231: inside a device sandbox there is no account: the host sets
//! `EXP_GIT_SERVER` alone and the helper uses the token of the repository
//! git runs in, from that repository's own credential file
//! ([`CREDENTIAL_FILE`], which the host keeps fresh), or `EXP_GIT_TOKEN` for
//! the one op that has no repository yet (a first clone).

use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use ecode::exp_git::{common_dir, ExpGit, Kept, RefPush};
use ecode::{CredentialSource, GitCommand};

/// Where the helper talks to, and as whom.
#[derive(Clone, Debug)]
pub struct Auth {
    /// The instance (`https://app.exponential.at`).
    pub server: String,
    /// A repo token (`expg_…`).
    pub token: String,
}

/// Mints a repo token for `url` with a session `bearer` on `server`.
pub fn auth_from_session(server: &str, bearer: &str, url: &str) -> Result<Auth, String> {
    let source = ecode::exponential::ExponentialCredentials::for_remote(server, bearer, url).map_err(|e| e.to_string())?;
    let credentials = source.credentials().map_err(|e| e.to_string())?;
    Ok(Auth { server: server.to_string(), token: credentials.token().to_string() })
}

/// The repo token file in a clone's shared git dir (`coding::git_credentials`
/// writes it, git-credential form: `username=…\npassword=…\n`).
pub const CREDENTIAL_FILE: &str = "exp-git-credentials";

/// The repo token in `git_dir`'s repository's [`CREDENTIAL_FILE`].
pub fn token_of_repository(git_dir: &Path) -> Option<String> {
    let text = std::fs::read_to_string(common_dir(git_dir).join(CREDENTIAL_FILE)).ok()?;
    text.lines().find_map(|line| line.strip_prefix("password=")).map(str::trim).filter(|token| !token.is_empty()).map(str::to_string)
}

/// The environment's credential (the standalone binary, device jobs, CI, a
/// device sandbox).
pub fn auth_from_env(url: &str) -> Result<Auth, String> {
    let var = |name: &str| std::env::var(name).ok().filter(|v| !v.is_empty());
    if let Some(server) = var("EXP_GIT_SERVER") {
        let git_dir = std::env::var_os("GIT_DIR").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(".git"));
        if let Some(token) = var("EXP_GIT_TOKEN").or_else(|| token_of_repository(&git_dir)) {
            return Ok(Auth { server, token });
        }
    }
    if let (Some(server), Some(bearer)) = (var("EXP_SERVER"), var("EXP_SESSION_TOKEN")) {
        return auth_from_session(&server, &bearer, url);
    }
    Err("no credential for exp:// remotes: sign in with `exponential login`, or set EXP_GIT_SERVER and EXP_GIT_TOKEN".into())
}

/// The helper's entry: argv `<remote> <url>` (after [`HELPER_ARG`] when
/// Windows' script starts it), stdin/stdout git's pipes.
pub fn main_with(resolve: impl Fn(&str) -> Result<Auth, String>) -> ExitCode {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().is_some_and(|arg| arg == HELPER_ARG) {
        args.remove(0);
    }
    let Some(url) = args.get(1).or(args.first()).cloned() else {
        eprintln!("usage: git-remote-exp <remote> <url>");
        return ExitCode::from(2);
    };
    let git_dir = std::env::var_os("GIT_DIR").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(".git"));
    let auth = match resolve(&url) {
        Ok(auth) => auth,
        Err(why) => {
            eprintln!("fatal: {why}");
            return ExitCode::from(128);
        }
    };
    let stdin = std::io::stdin();
    let stdout = std::io::stdout();
    match run(&git_dir, &auth, stdin.lock(), stdout.lock()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(why) => {
            eprintln!("fatal: {}", ecode::core::redact(&why, &[&auth.token]));
            ExitCode::from(128)
        }
    }
}

fn resolve_local(git_dir: &Path, rev: &str) -> Result<String, String> {
    GitCommand::new(None)
        .arg(format!("--git-dir={}", git_dir.display()))
        .args(["rev-parse", "--verify", &format!("{rev}^{{commit}}")])
        .run()
        .map(|sha| sha.trim().to_string())
        .map_err(|e| e.to_string())
}

/// Speaks the helper protocol until git closes the pipe.
pub fn run(git_dir: &Path, auth: &Auth, input: impl BufRead, mut output: impl Write) -> Result<(), String> {
    let git = ExpGit::new(&auth.server, auth.token.clone()).map_err(|e| e.to_string())?;
    let mut lines = input.lines();
    let io = |e: std::io::Error| e.to_string();
    // #EXP-2836: every pack fetched stays kept until git hangs up (a blank
    // line or EOF), which it does only after writing the fetched refs (or
    // giving up); then this drops and the packs are ordinary ones gc packs.
    let mut kept = Kept::default();
    while let Some(line) = lines.next() {
        let line = line.map_err(io)?;
        let command = line.trim_end();
        if command.is_empty() {
            break;
        }
        if command == "capabilities" {
            write!(output, "fetch\npush\noption\n\n").map_err(io)?;
        } else if let Some(option) = command.strip_prefix("option ") {
            let known = option.starts_with("verbosity ") || option.starts_with("progress ");
            writeln!(output, "{}", if known { "ok" } else { "unsupported" }).map_err(io)?;
        } else if command == "list" || command == "list for-push" {
            let remote = git.refs().map_err(|e| e.to_string())?;
            for (name, sha) in &remote.refs {
                writeln!(output, "{sha} {name}").map_err(io)?;
            }
            if let Some(head) = remote.head.filter(|head| remote.refs.contains_key(head)) {
                writeln!(output, "@{head} HEAD").map_err(io)?;
            }
            writeln!(output).map_err(io)?;
        } else if command.starts_with("fetch ") {
            // A batch: every `fetch` line, then a blank one.
            let mut wanted = vec![command.split(' ').nth(1).unwrap_or_default().to_string()];
            for next in lines.by_ref() {
                let next = next.map_err(io)?;
                if next.trim().is_empty() {
                    break;
                }
                wanted.extend(next.split(' ').nth(1).map(str::to_string));
            }
            let refs: Vec<&str> = wanted.iter().map(String::as_str).collect();
            kept.absorb(git.fetch_wanted(git_dir, &refs).map_err(|e| e.to_string())?);
            writeln!(output).map_err(io)?;
        } else if command.starts_with("push ") {
            let mut specs = vec![command["push ".len()..].to_string()];
            for next in lines.by_ref() {
                let next = next.map_err(io)?;
                if next.trim().is_empty() {
                    break;
                }
                specs.extend(next.strip_prefix("push ").map(str::to_string));
            }
            let mut updates = Vec::new();
            let mut refused = Vec::new();
            for spec in specs {
                let (force, spec) = match spec.strip_prefix('+') {
                    Some(rest) => (true, rest.to_string()),
                    None => (false, spec),
                };
                let (src, dst) = spec.split_once(':').unwrap_or((spec.as_str(), spec.as_str()));
                if src.is_empty() {
                    updates.push(RefPush { src: None, dst: dst.to_string(), force });
                    continue;
                }
                match resolve_local(git_dir, src) {
                    Ok(sha) => updates.push(RefPush { src: Some(sha), dst: dst.to_string(), force }),
                    Err(why) => refused.push((dst.to_string(), why)),
                }
            }
            for (dst, result) in git.push(git_dir, &updates).map_err(|e| e.to_string())? {
                match result {
                    Ok(()) => writeln!(output, "ok {dst}").map_err(io)?,
                    Err(why) => writeln!(output, "error {dst} {why}").map_err(io)?,
                }
            }
            for (dst, why) in refused {
                writeln!(output, "error {dst} {}", why.lines().next().unwrap_or("unknown source")).map_err(io)?;
            }
            writeln!(output).map_err(io)?;
        } else {
            return Err(format!("unknown command `{command}`"));
        }
        output.flush().map_err(io)?;
    }
    drop(kept);
    Ok(())
}

/// The first argument that says "run as the helper" where argv[0] cannot:
/// Windows, whose helper is a script that starts the program by its path.
pub const HELPER_ARG: &str = "__git-remote-exp";

/// Installs `git-remote-exp` for `exe` in `dir` (so git finds it on `PATH`);
/// best effort, idempotent. The CLI and the desktop app call it at start
/// with their own executable. Unix: a link to `exe`. Windows (#EXP-2932):
/// a link needs a privilege there and a copy would go stale with the next
/// update, so it is a small script ([`helper_script`]) naming `exe`.
pub fn install_link(exe: &Path, dir: &Path) -> std::io::Result<PathBuf> {
    std::fs::create_dir_all(dir)?;
    let link = dir.join("git-remote-exp");
    #[cfg(unix)]
    {
        if std::fs::read_link(&link).ok().as_deref() == Some(exe) {
            return Ok(link);
        }
        let _ = std::fs::remove_file(&link);
        std::os::unix::fs::symlink(exe, &link)?;
    }
    #[cfg(not(unix))]
    {
        let script = helper_script(exe).ok_or_else(|| std::io::Error::other("the program's path is not Unicode"))?;
        if std::fs::read(&link).is_ok_and(|now| now == script.as_bytes()) {
            return Ok(link);
        }
        // Renamed into place: a git that starts it now reads a whole script.
        let new = dir.join(format!("git-remote-exp.{}.new", std::process::id()));
        std::fs::write(&new, script)?;
        std::fs::rename(&new, &link).inspect_err(|_| {
            let _ = std::fs::remove_file(&new);
        })?;
    }
    Ok(link)
}

/// The Windows helper: git runs an extensionless `#!` file found on `PATH`
/// with the `sh` it ships. It names the program, which an update replaces at
/// the same path, so it is never older than the program.
#[cfg(any(not(unix), test))]
fn helper_script(exe: &Path) -> Option<String> {
    let exe = exe.to_str()?;
    let exe = match exe.strip_prefix(r"\\?\UNC\") {
        Some(share) => format!(r"\\{share}"),
        None => exe.strip_prefix(r"\\?\").unwrap_or(exe).to_string(),
    };
    let quoted = exe.replace('\\', "/").replace('\'', r"'\''");
    // MSYS rewrites arguments that look like Unix paths: git's stay as they are.
    Some(format!("#!/bin/sh\nexport MSYS_NO_PATHCONV=1 MSYS2_ARG_CONV_EXCL='*'\nexec '{quoted}' {HELPER_ARG} \"$@\"\n"))
}

/// Whether this process was started AS the helper (argv[0] is
/// `git-remote-exp`, or [`HELPER_ARG`] comes first): the CLI and the desktop
/// app check this first.
pub fn invoked_as_helper() -> bool {
    let mut args = std::env::args_os();
    let named = args
        .next()
        .and_then(|arg0| Path::new(&arg0).file_stem().map(|s| s.to_string_lossy().into_owned()))
        .is_some_and(|stem| stem == "git-remote-exp");
    named || args.next().is_some_and(|arg| arg == HELPER_ARG)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_windows_script_names_the_program() {
        let script = |exe: &str| helper_script(Path::new(exe)).unwrap();
        let last = |exe: &str| script(exe).lines().last().unwrap().to_string();
        assert!(script(r"C:\x.exe").starts_with("#!/bin/sh\n"));
        assert_eq!(last(r"C:\Program Files\Exponential.exe"), r#"exec 'C:/Program Files/Exponential.exe' __git-remote-exp "$@""#);
        assert_eq!(last(r"C:\Users\O'Hara $x\e.exe"), r#"exec 'C:/Users/O'\''Hara $x/e.exe' __git-remote-exp "$@""#);
        assert_eq!(last(r"\\?\C:\e.exe"), r#"exec 'C:/e.exe' __git-remote-exp "$@""#);
        assert_eq!(last(r"\\?\UNC\nas\apps\e.exe"), r#"exec '//nas/apps/e.exe' __git-remote-exp "$@""#);
    }

    #[test]
    fn a_worktree_uses_its_repositorys_token() {
        let root = std::env::temp_dir().join(format!("git-remote-exp-token-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let git_dir = root.join("clone/.git");
        let linked = git_dir.join("worktrees/w1");
        std::fs::create_dir_all(&linked).unwrap();
        assert_eq!(token_of_repository(&git_dir), None);
        std::fs::write(git_dir.join(CREDENTIAL_FILE), "username=exp\npassword=expg_a.b\n").unwrap();
        std::fs::write(linked.join("commondir"), "../..\n").unwrap();
        assert_eq!(token_of_repository(&git_dir).as_deref(), Some("expg_a.b"));
        assert_eq!(token_of_repository(&linked).as_deref(), Some("expg_a.b"));
        let _ = std::fs::remove_dir_all(&root);
    }
}
