//! `Remote`: where objects go. Credentials come from a [`CredentialSource`]
//! (the server's `repositories.credentials`, a GitHub token, a keyring);
//! fetch and push run on git argv with a helper scoped to exactly this
//! remote (`credential_helper_key`, `remote.json`). The token reaches git
//! through the child's environment, never its argv or the repo config.

use std::path::Path;

use crate::{CredentialSource, Credentials, GitCommand, Result};

/// #EXP-2176: the merge train's refs: no mirror or import carries them.
pub const TRAIN_REFS: &str = "refs/heads/exp-train/*";

/// Refs a mirror never pushes nor prunes: the merge train's, and (#EXP-2833)
/// the `exp/leftover-<id8>` branches a device parks a session's unpushed work
/// on: nobody released it, and the mirror may be public.
pub const MIRROR_EXCLUDED: &[&str] = &[TRAIN_REFS, "refs/heads/exp/leftover-*"];

/// One ref update to push: `src` (a sha or local ref, empty = delete) to `dst`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PushSpec {
    pub src: String,
    pub dst: String,
    /// Overwrite a non-fast-forward (`+src:dst`).
    pub force: bool,
}

impl PushSpec {
    pub fn branch(src: impl Into<String>, branch: &str, force: bool) -> Self {
        Self { src: src.into(), dst: format!("refs/heads/{branch}"), force }
    }

    fn refspec(&self) -> String {
        format!("{}{}:{}", if self.force { "+" } else { "" }, self.src, self.dst)
    }
}

/// Where objects go: credentials, fetch, push.
pub trait Remote: Send + Sync {
    /// The tokenless URL (`https://…` or `exp://team/repo`).
    fn url(&self) -> String;
    /// Credentials fresh enough for one network op (`None` = anonymous).
    fn credentials(&self) -> Result<Option<Credentials>>;
    /// Fetches `refspecs` into the repository at `repo`.
    fn fetch(&self, repo: &Path, refspecs: &[&str]) -> Result<()>;
    /// Pushes ref updates from the repository at `repo`, all or nothing.
    fn push(&self, repo: &Path, updates: &[PushSpec]) -> Result<()>;
}

/// A git remote reached with git's own transports. `exp://` URLs go through
/// `git-remote-exp` (shipped with the CLI, #EXP-1616), which authenticates
/// on its own; https gets the scoped helper.
pub struct GitRemote<C> {
    url: String,
    source: Option<C>,
}

impl GitRemote<Credentials> {
    /// An anonymous remote (a local path, a public URL): over http(s) it is
    /// read with no credential at all, the person's own git login included.
    pub fn anonymous(url: impl Into<String>) -> Self {
        Self { url: url.into(), source: None }
    }
}

impl<C: CredentialSource> GitRemote<C> {
    /// A remote whose URL and credentials come from `source`.
    pub fn new(source: C) -> Result<Self> {
        let url = source.credentials()?.remote_url().to_string();
        Ok(Self { url, source: Some(source) })
    }

    fn git(&self, repo: &Path) -> Result<GitCommand> {
        let mut command = GitCommand::new(Some(repo));
        let Some(credentials) = self.credentials()? else { return without_credentials(command, &self.url) };
        if let (Some(helper), Some(use_path)) = (credentials.helper_key(), credentials.use_http_path_key()) {
            command = command
                .args(["-c", &format!("{use_path}=true")])
                // The empty entry resets inherited helpers for THIS remote only.
                .args(["-c", &format!("{helper}=")])
                .args([
                    "-c",
                    &format!(
                        "{helper}=!f() {{ test \"$1\" = get && printf 'username=%s\\npassword=%s\\n' \"$ECODE_GIT_USERNAME\" \"$ECODE_GIT_TOKEN\"; :; }}; f"
                    ),
                ])
                .env("ECODE_GIT_USERNAME", credentials.username())
                .env("ECODE_GIT_TOKEN", credentials.token());
        }
        Ok(command.scrub(credentials.token()))
    }
}

/// #EXP-2863: an http(s) remote without credentials is anonymous: no
/// inherited helper or header (a header set for this URL included), no
/// user config (stored helpers, `insteadOf`), no config passed in the
/// environment, no `~/.netrc` (`HOME` is an empty directory of its own).
/// The system config stays (proxy, CAs).
fn without_credentials(command: GitCommand, url: &str) -> Result<GitCommand> {
    let lower = url.to_ascii_lowercase();
    if !lower.starts_with("https://") && !lower.starts_with("http://") {
        return Ok(command);
    }
    Ok(command
        .args(["-c", "credential.helper=", "-c", "http.extraHeader="])
        .arg("-c")
        .arg(format!("http.{url}.extraHeader="))
        .env_remove("GIT_CONFIG_PARAMETERS")
        .env_remove("GIT_CONFIG_COUNT")
        .env_remove("GIT_CONFIG_SYSTEM")
        .env("GIT_CONFIG_GLOBAL", if cfg!(windows) { "NUL" } else { "/dev/null" })
        .env("HOME", empty_home()?))
}

/// A directory of this process's own, created empty and never written.
fn empty_home() -> Result<&'static Path> {
    static HOME: std::sync::OnceLock<std::result::Result<std::path::PathBuf, String>> = std::sync::OnceLock::new();
    HOME.get_or_init(|| {
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
        let dir = std::env::temp_dir().join(format!("ecode-anonymous-{}-{nanos}", std::process::id()));
        let mut builder = std::fs::DirBuilder::new();
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
        // `create`, never reuse: a directory that already exists is someone else's.
        builder.create(&dir).map(|()| dir).map_err(|e| format!("an empty HOME for git: {e}"))
    })
    .as_deref()
    .map_err(|e| crate::Error::Invalid(e.clone()))
}

impl<C: CredentialSource> GitRemote<C> {
    /// Makes the remote's branches and tags EQUAL this repository's: every
    /// one pushed forced, and every one the repository lacks deleted
    /// (`--prune`). A mirror push (#EXP-1616).
    /// #EXP-2176: the merge train's `exp-train/*` refs are internal: never
    /// pushed, never pruned (a negative refspec, git 2.29+); so are the
    /// devices' leftover branches ([`MIRROR_EXCLUDED`]).
    /// #EXP-2534: `prune` false keeps the remote's own branches (a hand-over
    /// while the other side still takes pushes); only ours are forced.
    pub fn push_mirror(&self, repo: &Path, prune: bool) -> Result<()> {
        self.git(repo)?
            .args(["push", "--force", "--porcelain"])
            .args(prune.then_some("--prune"))
            .arg(&self.url)
            .args(["+refs/heads/*:refs/heads/*", "+refs/tags/*:refs/tags/*"])
            .args(MIRROR_EXCLUDED.iter().map(|pattern| format!("^{pattern}")))
            .run()?;
        Ok(())
    }

    /// #EXP-2176: the remote's default branch (its `HEAD` symref), if it names one.
    pub fn head_branch(&self, repo: &Path) -> Result<Option<String>> {
        let out = self.git(repo)?.args(["ls-remote", "--symref", &self.url, "HEAD"]).run()?;
        Ok(out.lines().find_map(|line| {
            let rest = line.strip_prefix("ref: refs/heads/")?;
            let (branch, target) = rest.split_once('\t')?;
            (target.trim() == "HEAD" && !branch.is_empty()).then(|| branch.to_string())
        }))
    }
}

impl<C: CredentialSource> Remote for GitRemote<C> {
    fn url(&self) -> String {
        self.url.clone()
    }

    fn credentials(&self) -> Result<Option<Credentials>> {
        self.source.as_ref().map(CredentialSource::credentials).transpose()
    }

    fn fetch(&self, repo: &Path, refspecs: &[&str]) -> Result<()> {
        self.git(repo)?.args(["fetch", "--no-tags", "--quiet", &self.url]).args(refspecs.iter().copied()).run()?;
        Ok(())
    }

    fn push(&self, repo: &Path, updates: &[PushSpec]) -> Result<()> {
        if updates.is_empty() {
            return Ok(());
        }
        let refspecs: Vec<String> = updates.iter().map(PushSpec::refspec).collect();
        self.git(repo)?.args(["push", "--atomic", "--porcelain", &self.url]).args(refspecs).run()?;
        Ok(())
    }
}

#[cfg(all(test, feature = "exponential"))]
mod tests {
    use super::*;
    use crate::http::mock::MockServer;
    use serde_json::json;

    struct Dir(std::path::PathBuf);
    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// A repository whose config answers every credential question.
    fn repo_with_a_login(tag: &str) -> Dir {
        let path = std::env::temp_dir().join(format!("ecode-remote-{tag}-{}", std::process::id()));
        std::fs::create_dir_all(&path).unwrap();
        let dir = Dir(path);
        let git = |args: &[&str]| GitCommand::new(Some(&dir.0)).args(args.iter().copied()).run().unwrap();
        git(&["init", "--quiet"]);
        git(&["config", "credential.helper", "!f() { echo username=me; echo password=mine; }; f"]);
        git(&["config", "http.extraHeader", "X-Login: mine"]);
        dir
    }

    /// Plus a header for exactly `url` (the most specific match).
    fn with_a_header_for(dir: &Dir, url: &str) {
        GitCommand::new(Some(&dir.0)).args(["config", &format!("http.{url}.extraHeader"), "X-Scoped: mine"]).run().unwrap();
    }

    #[test]
    fn an_anonymous_http_remote_sends_no_login() {
        let server = MockServer::start(|_, _, _| (401, json!({})));
        let repo = repo_with_a_login("http");
        let url = format!("{}/acme/app.git", server.url());
        with_a_header_for(&repo, &url);
        assert!(GitRemote::anonymous(url).head_branch(&repo.0).is_err());
        let requests = server.requests();
        assert!(!requests.is_empty());
        for request in requests {
            let request = request.to_lowercase();
            assert!(!request.contains("authorization:") && !request.contains("x-login") && !request.contains("x-scoped"), "{request}");
        }
    }

    #[test]
    fn it_reads_neither_the_users_config_nor_home() {
        let repo = repo_with_a_login("env");
        let shown = |url: &str| {
            GitRemote::anonymous(url)
                .git(&repo.0)
                .unwrap()
                .args(["-c", "alias.shown=!echo \"$HOME|$GIT_CONFIG_GLOBAL\"", "shown"])
                .run()
                .unwrap()
        };
        let none = if cfg!(windows) { "NUL" } else { "/dev/null" };
        let anonymous = shown("https://git.example.com/acme/app");
        let (home, global) = anonymous.trim().split_once('|').unwrap();
        assert_eq!(global, none);
        // HOME is an empty directory of its own, not the repository.
        assert_ne!(Path::new(home), repo.0.as_path());
        assert_eq!(std::fs::read_dir(home).unwrap().count(), 0);
        // A local path keeps the person's environment.
        assert!(!shown("/srv/app.git").contains(&repo.0.display().to_string()));
    }
}
