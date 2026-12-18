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
/// What [`crate::own_env::confine`] took out of the compositor's own
/// environment: the person's, for its children too.
static ASIDE: OnceLock<Vec<(OsString, OsString)>> = OnceLock::new();
static ALL: OnceLock<Vec<(OsString, OsString)>> = OnceLock::new();

/// [`crate::own_env::confine`]'s removed variables (once, at start).
pub fn keep_aside(aside: Vec<(OsString, OsString)>) {
    let _ = ASIDE.set(aside);
}

/// At the start of `main`, on its one thread: the handover leaves the
/// compositor's environment; its values are kept for its children.
pub fn take() {
    let value = std::env::var(ede_protocol::process::SESSION_STRIPPED_ENV).ok();
    std::env::remove_var(ede_protocol::process::SESSION_STRIPPED_ENV);
    let _ = HANDED.set(value.as_deref().map(ede_protocol::process::read_stripped_handoff).unwrap_or_default());
}

/// The handed-over variables and those the compositor set aside, for a
/// child.
pub fn restored() -> &'static [(OsString, OsString)] {
    ALL.get_or_init(|| {
        let handed = HANDED.get().map(Vec::as_slice).unwrap_or_default();
        merged(handed.to_vec(), ASIDE.get().map(Vec::as_slice).unwrap_or_default())
    })
}

/// The environment a child starts from: the compositor's own (without
/// what it forces on itself, [`crate::own_env::FORCED`], and with the
/// person's PATH rather than its own), and the person's variables it lacks.
pub fn base() -> Vec<(OsString, OsString)> {
    merged(without_forced(std::env::vars_os().collect()), restored())
}

/// `own` without the compositor's forced variables, and without its own
/// PATH where the person's is aside.
pub fn without_forced(own: Vec<(OsString, OsString)>) -> Vec<(OsString, OsString)> {
    let persons_path = restored().iter().any(|(name, _)| name == "PATH");
    own.into_iter().filter(|(name, _)| !crate::own_env::FORCED.iter().any(|(f, _)| name == f) && !(persons_path && name == "PATH")).collect()
}

/// The person's PATH (what the programs it starts for the person search),
/// not the compositor's own ([`crate::own_env::ROOT_PATH`]).
pub fn path() -> Option<OsString> {
    restored().iter().find(|(name, _)| name == "PATH").map(|(_, value)| value.clone()).or_else(|| std::env::var_os("PATH"))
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

    /// The architect's condition on M1: the compositor never reads a
    /// handed-over variable. No source file asks for one by name, and the
    /// handed values reach only the code that builds a child's command.
    #[test]
    fn the_compositor_never_reads_a_handed_over_variable() {
        let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut files = vec![src];
        let mut callers = std::collections::BTreeSet::new();
        while let Some(path) = files.pop() {
            if path.is_dir() {
                files.extend(std::fs::read_dir(&path).unwrap().map(|e| e.unwrap().path()));
                continue;
            }
            if path.extension().is_none_or(|e| e != "rs") || path.ends_with("person_env.rs") {
                continue;
            }
            let text = std::fs::read_to_string(&path).unwrap();
            for call in ["var(\"", "var_os(\""] {
                for (at, _) in text.match_indices(call) {
                    let name: String = text[at + call.len()..].chars().take_while(|c| *c != '"').collect();
                    assert!(!ede_protocol::process::at_secure_strips(&name), "{}: reads {name}", path.display());
                }
            }
            if text.contains("person_env::restored") || text.contains("person_env::base") {
                callers.insert(path.file_name().unwrap().to_string_lossy().into_owned());
            }
        }
        // Each builds a child's environment (helpers, launches, clients).
        assert_eq!(callers.into_iter().collect::<Vec<_>>(), ["helpers.rs", "launch.rs", "state.rs"]);
    }

    /// #EDE-327 (the reader's item 5): the grants service trusts a code
    /// mapping that is "recorded, or a root file now"; that holds only if
    /// the compositor itself loads no code by a name from its config or
    /// environment (the GPU and Vulkan loaders' fixed names in its
    /// dependencies aside).
    #[test]
    fn the_compositor_loads_no_code_by_name() {
        let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut files = vec![src];
        while let Some(path) = files.pop() {
            if path.is_dir() {
                files.extend(std::fs::read_dir(&path).unwrap().map(|e| e.unwrap().path()));
                continue;
            }
            if path.extension().is_none_or(|e| e != "rs") || path.ends_with("person_env.rs") {
                continue;
            }
            let text = std::fs::read_to_string(&path).unwrap();
            for word in ["dlopen", "libloading", "Library::new", "dlmopen"] {
                assert!(!text.contains(word), "{}: {word}", path.display());
            }
        }
    }

    #[test]
    fn take_is_the_first_thing_main_does() {
        let main = include_str!("main.rs");
        let body = &main[main.find("fn main() {").unwrap()..];
        let take = body.find("person_env::take()").expect("main takes the handover");
        let refuse = body.find("refuse_ptrace_from_exec();").expect("non-dumpable first (#EDE-327)");
        let first = body.find("drop_capabilities();").unwrap();
        assert!(refuse < first && first < take && body[..take].matches(';').count() <= 3, "before anything else runs");
    }
}
