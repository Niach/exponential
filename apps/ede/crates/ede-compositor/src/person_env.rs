//! #EDE-327 (M1): the person's variables AT_SECURE keeps from the
//! compositor (`ede_protocol::process::AT_SECURE_STRIPPED`: `TMPDIR`,
//! `LD_LIBRARY_PATH`, ...). `exponential-session` hands them over in
//! [`ede_protocol::process::SESSION_STRIPPED_ENV`]; [`take`] takes that out
//! of the compositor's own environment at its first instruction and keeps
//! the values aside. They go back only into what it starts ([`base`],
//! [`restored`]), never into its own environment: the compositor never
//! reads them.

use std::{ffi::OsString, sync::OnceLock};

static HANDED: OnceLock<Vec<(OsString, OsString)>> = OnceLock::new();

/// At the start of `main`, on its one thread: the handover leaves the
/// compositor's environment; its values are kept for its children.
pub fn take() {
    let value = std::env::var(ede_protocol::process::SESSION_STRIPPED_ENV).ok();
    std::env::remove_var(ede_protocol::process::SESSION_STRIPPED_ENV);
    let _ = HANDED.set(value.as_deref().map(ede_protocol::process::read_stripped_handoff).unwrap_or_default());
}

/// The handed-over variables, for a child.
pub fn restored() -> &'static [(OsString, OsString)] {
    HANDED.get().map(Vec::as_slice).unwrap_or_default()
}

/// The environment a child starts from: the compositor's own, and the
/// handed-over variables it lacks.
pub fn base() -> Vec<(OsString, OsString)> {
    merged(std::env::vars_os().collect(), restored())
}

/// `own` with each of `handed` that `own` lacks.
pub fn merged(mut own: Vec<(OsString, OsString)>, handed: &[(OsString, OsString)]) -> Vec<(OsString, OsString)> {
    for (name, value) in handed {
        if !own.iter().any(|(n, _)| n == name) {
            own.push((name.clone(), value.clone()));
        }
    }
    own
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn handed_over_variables_reach_children_only() {
        let own = vec![("HOME".into(), "/home/n".into())];
        let handed = ede_protocol::process::read_stripped_handoff(r#"{"TMPDIR":"/tmp/n","LD_LIBRARY_PATH":"/opt/x/lib"}"#);
        let child = merged(own, &handed);
        assert!(child.contains(&("TMPDIR".into(), "/tmp/n".into())) && child.contains(&("LD_LIBRARY_PATH".into(), "/opt/x/lib".into())));
        // The compositor's own environment never gets them: this module
        // only removes the handover from it.
        let source = include_str!("person_env.rs");
        let code = &source[..source.find("#[cfg(test)]").unwrap()];
        assert!(!code.contains("set_var"), "the compositor never sets a handed-over variable on itself");
    }

    #[test]
    fn take_is_the_first_thing_main_does() {
        let main = include_str!("main.rs");
        let body = &main[main.find("fn main() {").unwrap()..];
        let take = body.find("person_env::take()").expect("main takes the handover");
        let first = body.find("drop_capabilities();").unwrap();
        assert!(first < take && body[..take].matches(';').count() <= 2, "before anything else runs");
    }
}
