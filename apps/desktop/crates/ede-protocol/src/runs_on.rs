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
}

static STARTED: OnceLock<Vec<String>> = OnceLock::new();
static USES: OnceLock<String> = OnceLock::new();

/// First thing in `main`: the `EXP_*` names of the environment now.
pub fn started() {
    STARTED.get_or_init(|| exp_names(std::env::vars_os().map(|(k, _)| k)));
}

/// The daemon's data directory, once it is known.
pub fn uses(data_dir: &std::path::Path) {
    let _ = USES.set(data_dir.to_string_lossy().into_owned());
}

/// What this process states, if it is a daemon that said [`uses`].
pub fn stated() -> Option<RunsOn> {
    let data_dir = USES.get()?.clone();
    let exp_env = STARTED.get().cloned().unwrap_or_else(|| vec!["(not read at start)".into()]);
    Some(RunsOn { data_dir, exp_env })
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
        let wire = serde_json::to_value(crate::Request::Hello { version: 1, token: None, runs_on: Some(said.clone()) }).unwrap();
        assert_eq!(wire["runs_on"]["data_dir"], "/home/p/.local/share/exponential");
    }
}
