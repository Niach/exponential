//! #EXP-1616: git's `exp://` remote helper inside the CLI and the desktop
//! app. Both binaries answer as `git-remote-exp` when started under that
//! name (argv[0]; on Windows a script starts them with
//! `git_remote_exp::HELPER_ARG`); at start they link the name to themselves
//! so git finds it, and the helper signs in with the app's own account.

use std::path::Path;

/// Makes `git-remote-exp` findable for git: a link to this executable next
/// to it, else in `<data_dir>/bin`; the link's dir is then put on this
/// process's PATH when it is not there yet (git, the CI runner's checkouts
/// and the sessions it starts inherit it). #EXP-2188: a daemon started
/// without its bin dir on PATH (mint-ci's) linked the helper beside itself
/// and git never found it, so every CI checkout of an `exp://` repo failed.
/// Never inside a macOS app bundle (a write there breaks its signature),
/// nor beside a Windows program (#EXP-2932: that is one file put anywhere,
/// Downloads included, and all of that dir would land on PATH).
pub fn install_git_helper(data_dir: &Path) {
    let Ok(exe) = std::env::current_exe() else { return };
    let in_bundle = exe.to_string_lossy().contains(".app/Contents/");
    let beside = exe.parent().map(Path::to_path_buf).filter(|_| !in_bundle && !cfg!(windows));
    let linked = beside
        .filter(|dir| git_remote_exp::install_link(&exe, dir).is_ok())
        .or_else(|| {
            let dir = data_dir.join("bin");
            match git_remote_exp::install_link(&exe, &dir) {
                Ok(_) => Some(dir),
                Err(err) => {
                    log::warn!("git-remote-exp: could not link the helper: {err}");
                    None
                }
            }
        });
    // #EXP-2820: on macOS the dir (a run can write `<data dir>/bin`) goes
    // only into the PATH of the git this app runs and of the runs and
    // terminals it starts, never onto the app's own: a bare-name spawn of
    // the app would find what a run dropped there.
    if cfg!(target_os = "macos") {
        if let Some(dir) = linked {
            eagent::git_command::set_helper_dir(dir);
        }
        return;
    }
    if let Some(path) = linked.and_then(|dir| path_with(&dir, std::env::var_os("PATH"))) {
        std::env::set_var("PATH", path);
    }
}

/// `path` with `dir` in front, or `None` when `dir` is already on it.
fn path_with(dir: &Path, path: Option<std::ffi::OsString>) -> Option<std::ffi::OsString> {
    let path = path.unwrap_or_default();
    if std::env::split_paths(&path).any(|entry| entry == dir) {
        return None;
    }
    let mut parts = vec![dir.to_path_buf()];
    parts.extend(std::env::split_paths(&path).filter(|entry| !entry.as_os_str().is_empty()));
    std::env::join_paths(parts).ok()
}

/// #EXP-2187: the data dir the helper signs in from: the app's, as the
/// launcher passed it to a session whose own XDG dirs hide it, else this
/// process's default.
fn helper_data_dir(passed: Option<std::ffi::OsString>) -> std::path::PathBuf {
    passed.filter(|dir| !dir.is_empty()).map(std::path::PathBuf::from).unwrap_or_else(api::default_data_dir)
}

/// The helper's credential when this binary runs AS `git-remote-exp`: the
/// signed-in account mints a repo token for the URL.
pub fn helper_auth(url: &str) -> Result<git_remote_exp::Auth, String> {
    if let Ok(auth) = git_remote_exp::auth_from_env(url) {
        return Ok(auth);
    }
    let store = api::accounts::AuthStore::load(helper_data_dir(std::env::var_os(crate::session_env::GIT_DATA_DIR_VAR)));
    let selector = std::env::var("EXP_ACCOUNT").ok().filter(|v| !v.is_empty());
    auth_from_accounts(&store.signed_in_accounts(), selector.as_deref(), |account| {
        let bearer = store.token(&account.id).ok_or("the Exponential account has no session: run `exponential login`")?;
        git_remote_exp::auth_from_session(&account.instance_url, &bearer, url)
    })
}

/// #FEED-352: the account the helper signs in as. `EXP_ACCOUNT` (an id or
/// email) names one; else each signed-in account in turn, the first whose
/// mint succeeds (the one in the repository's team) wins: with two accounts
/// on a device the clone failed outright before. Fails only when none fits.
fn auth_from_accounts(
    accounts: &[api::accounts::Account],
    selector: Option<&str>,
    mint: impl Fn(&api::accounts::Account) -> Result<git_remote_exp::Auth, String>,
) -> Result<git_remote_exp::Auth, String> {
    if let Some(selector) = selector {
        let account = accounts
            .iter()
            .find(|a| a.id == selector || a.email == selector)
            .ok_or_else(|| format!("EXP_ACCOUNT `{selector}` does not match a signed-in account"))?;
        return mint(account);
    }
    if accounts.is_empty() {
        return Err("not signed in to an Exponential account: run `exponential login`".into());
    }
    let mut failures = Vec::new();
    for account in accounts {
        match mint(account) {
            Ok(auth) => return Ok(auth),
            Err(why) => failures.push(format!("{}: {why}", account.email)),
        }
    }
    Err(match failures.as_slice() {
        [only] => only.clone(),
        _ => format!("no signed-in Exponential account can reach this repository ({})", failures.join("; ")),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_helper_signs_in_from_the_dir_the_launcher_passed() {
        assert_eq!(helper_data_dir(Some("/real/exponential".into())), std::path::PathBuf::from("/real/exponential"));
        assert_eq!(helper_data_dir(Some("".into())), api::default_data_dir());
        assert_eq!(helper_data_dir(None), api::default_data_dir());
    }

    fn account(id: &str, email: &str) -> api::accounts::Account {
        serde_json::from_value(serde_json::json!({
            "id": id,
            "instanceUrl": "https://app.exponential.at",
            "userId": format!("user-{email}"),
            "email": email,
        }))
        .unwrap()
    }

    /// Real-shaped ids ([`api::accounts::account_id_for`]'s form).
    fn two_accounts() -> Vec<api::accounts::Account> {
        vec![
            account(&api::accounts::account_id_for("https://app.exponential.at", "u7Hq2LkP9xVb3NcR"), "ada@example.com"),
            account(&api::accounts::account_id_for("https://app.exponential.at", "Zm4Tg8YwQe1RkJpS"), "bo@example.com"),
        ]
    }

    fn mint_for(member: &'static str) -> impl Fn(&api::accounts::Account) -> Result<git_remote_exp::Auth, String> {
        move |account| {
            if account.email == member {
                Ok(git_remote_exp::Auth { server: account.instance_url.clone(), token: format!("expg_{}", account.email) })
            } else {
                Err("Repository not found".into())
            }
        }
    }

    #[test]
    fn two_accounts_sign_in_as_the_one_in_the_repositorys_team() {
        let accounts = two_accounts();
        for member in ["ada@example.com", "bo@example.com"] {
            let auth = auth_from_accounts(&accounts, None, mint_for(member)).unwrap();
            assert_eq!(auth.token, format!("expg_{member}"));
        }
    }

    #[test]
    fn exp_account_names_the_account_by_id_or_email() {
        let accounts = two_accounts();
        let auth = auth_from_accounts(&accounts, Some(&accounts[1].id), mint_for("bo@example.com")).unwrap();
        assert_eq!(auth.token, "expg_bo@example.com");
        let named = auth_from_accounts(&accounts, Some("ada@example.com"), mint_for("bo@example.com")).unwrap_err();
        assert_eq!(named, "Repository not found");
        let unknown = auth_from_accounts(&accounts, Some("cy@example.com"), mint_for("bo@example.com")).unwrap_err();
        assert!(unknown.contains("does not match"), "{unknown}");
    }

    #[test]
    fn no_fitting_account_fails_naming_each() {
        let why = auth_from_accounts(&two_accounts(), None, mint_for("cy@example.com")).unwrap_err();
        assert!(why.contains("ada@example.com") && why.contains("bo@example.com"), "{why}");
        assert!(auth_from_accounts(&[], None, mint_for("cy@example.com")).unwrap_err().contains("not signed in"));
    }

    #[test]
    fn the_helper_dir_goes_on_path_once() {
        let dir = std::path::Path::new("/opt/exp/bin");
        assert_eq!(path_with(dir, Some("/usr/bin:/bin".into())), Some("/opt/exp/bin:/usr/bin:/bin".into()));
        assert_eq!(path_with(dir, Some("/usr/bin:/opt/exp/bin".into())), None);
        assert_eq!(path_with(dir, None), Some("/opt/exp/bin".into()));
    }
}
