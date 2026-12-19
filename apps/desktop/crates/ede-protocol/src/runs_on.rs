//! #EDE-327 (review V8): the CLI's daemon states, in its `hello`, the data
//! directory it actually uses and which `EXP_*` variables its environment
//! held when `main` began; the compositor trusts it without a question only
//! on the defaults. A preload that plants configuration in the process
//! (`setenv` in its constructor, then gone) leaves no code behind; the
//! genuine program then reports what it runs on, so a lie needs code,
//! which the compositor's mapping checks look for. It does not close a
//! preload that both plants configuration and patches this report.

use std::sync::OnceLock;

use serde::{Deserialize, Serialize};

/// What [`stated`] sends.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RunsOn {
    /// The data directory in use (accounts, servers, settings).
    pub data_dir: String,
    /// The names of the `EXP_*` variables set when `main` began.
    pub exp_env: Vec<String>,
    /// The directory variables ([`DIRS`]) set when `main` began, as
    /// `NAME=value`: they move its data, config and state elsewhere.
    #[serde(default)]
    pub dirs: Vec<String>,
    /// #EDE-327 (M5): the server it is signed in to (its account's
    /// instance URL) and the account's id: the CLI's identity on eDE,
    /// granted once each. None = it has no account yet.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub server: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account: Option<String>,
    /// The address the server answered for the daemon's token at this
    /// start (`get-session`), never one read from its files: the prompt
    /// names the account by it. None = the server did not answer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub email: Option<String>,
}

/// The variables that choose the daemon's home and base directories.
pub const DIRS: &[&str] = &["HOME", "XDG_CACHE_HOME", "XDG_CONFIG_HOME", "XDG_DATA_HOME", "XDG_STATE_HOME"];

/// #EDE-327: what the daemon's unit unsets (`UnsetEnvironment=`), after
/// the manager's environment and its own: every variable the dynamic
/// loader, the C library or a TLS library reads to load code or choose
/// files of code, so that one set in the manager by
/// `systemctl --user set-environment` (and taken out again) or by its
/// `ManagerEnvironment` never reaches the daemon. The unit writer and the
/// compositor's judge both read this list: the judge refuses a unit that
/// does not unset all of it.
pub const UNSET: &[&str] = &[
    "LD_PRELOAD", "LD_LIBRARY_PATH", "LD_AUDIT", "LD_BIND_NOT", "LD_DEBUG", "LD_DEBUG_OUTPUT", "LD_DYNAMIC_WEAK", "LD_HWCAP_MASK",
    "LD_ORIGIN_PATH", "LD_PROFILE", "LD_PROFILE_OUTPUT", "LD_SHOW_AUXV", "LD_USE_LOAD_BIAS", "LD_ASSUME_KERNEL", "LD_PREFER_MAP_32BIT_EXEC",
    "GCONV_PATH", "GETCONF_DIR", "GLIBC_TUNABLES", "HOSTALIASES", "LOCALDOMAIN", "LOCPATH", "MALLOC_TRACE", "NIS_PATH", "NLSPATH",
    "RESOLV_HOST_CONF", "RES_OPTIONS", "TMPDIR", "TZDIR", "OPENSSL_CONF", "OPENSSL_ENGINES", "OPENSSL_MODULES",
];

/// The unit's line for [`UNSET`].
pub fn unset_environment_line() -> String {
    format!("UnsetEnvironment={}", UNSET.join(" "))
}

static STARTED: OnceLock<(Vec<String>, Vec<String>)> = OnceLock::new();
static USES: OnceLock<String> = OnceLock::new();
static ON: OnceLock<(String, String, Option<String>)> = OnceLock::new();

/// First thing in `main`: the `EXP_*` names and the directory variables of
/// the environment now.
pub fn started() {
    STARTED.get_or_init(|| {
        let dirs = DIRS.iter().filter_map(|name| std::env::var_os(name).map(|v| format!("{name}={}", v.to_string_lossy()))).collect();
        (exp_names(std::env::vars_os().map(|(k, _)| k)), dirs)
    });
}

/// The daemon's data directory, once it is known.
pub fn uses(data_dir: &std::path::Path) {
    let _ = USES.set(data_dir.to_string_lossy().into_owned());
}

/// #EDE-327 (M5): the server and account the daemon works for, once it
/// has its account, and the address the server answered for its token.
/// Once per process image: the daemon signs in to another account only
/// through `exec_self`, which starts this anew (and says hello again).
pub fn on(server: &str, account: &str, email: Option<&str>) {
    let _ = ON.set((server.to_string(), account.to_string(), email.map(str::to_string)));
}

/// What this process states, if it is a daemon that said [`uses`].
pub fn stated() -> Option<RunsOn> {
    let data_dir = USES.get()?.clone();
    let (exp_env, dirs) = STARTED.get().cloned().unwrap_or_else(|| (vec!["(not read at start)".into()], Vec::new()));
    let (server, account, email) = ON.get().cloned().map_or((None, None, None), |(s, a, e)| (Some(s), Some(a), e));
    Some(RunsOn { data_dir, exp_env, dirs, server, account, email })
}

/// The `EXP_*` names among `names`, sorted.
pub fn exp_names(names: impl Iterator<Item = std::ffi::OsString>) -> Vec<String> {
    let mut found: Vec<String> = names.filter_map(|k| k.into_string().ok()).filter(|k| k.starts_with("EXP_")).collect();
    found.sort();
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_exp_names_and_a_report_only_once_a_directory_is_in_use() {
        let names = ["PATH", "EXP_DATA_DIR", "HOME", "EXP_DEV_SERVER", "XEXP_X"].map(std::ffi::OsString::from);
        assert_eq!(exp_names(names.into_iter()), vec!["EXP_DATA_DIR".to_string(), "EXP_DEV_SERVER".to_string()]);
        assert_eq!(stated(), None);
        started();
        uses(std::path::Path::new("/home/p/.local/share/exponential"));
        let said = stated().unwrap();
        assert_eq!(said.data_dir, "/home/p/.local/share/exponential");
        assert_eq!((said.server.as_deref(), said.account.as_deref()), (None, None), "no account yet");
        on("https://app.exponential.at", "app.exponential.at-u1", Some("p@example.org"));
        let said = stated().unwrap();
        assert_eq!(said.server.as_deref(), Some("https://app.exponential.at"));
        assert_eq!(said.account.as_deref(), Some("app.exponential.at-u1"));
        assert_eq!(said.email.as_deref(), Some("p@example.org"));
        assert!(said.dirs.iter().any(|d| d.starts_with("HOME=")), "{:?}", said.dirs);
        assert!(unset_environment_line().starts_with("UnsetEnvironment=LD_PRELOAD LD_LIBRARY_PATH LD_AUDIT "));
        let wire = serde_json::to_value(crate::Request::Hello { version: 1, token: None, runs_on: Some(said.clone()) }).unwrap();
        assert_eq!(wire["runs_on"]["data_dir"], "/home/p/.local/share/exponential");
    }
}
