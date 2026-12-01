//! #EXP-2285: the built-ins of a run's code-mode scripts
//! (`tools.local.{sh, read, write, edit, glob, grep}`, `emcp::codemode`'s
//! `local.rs`), scoped to the run's worktree and started like the run
//! itself: the shell gets the run's OWN spawn environment without its
//! tokens (the MCP key, the code-mode token, every resolved team secret,
//! any other `EXP_*` but the few that are paths and names), and a
//! sandboxed run's shell runs inside its sandbox, through the same wrap the
//! agent was spawned with (#EXP-2231).

use std::path::Path;
use std::process::Command;
use std::sync::Arc;

use eagent::spawn::SpawnSpec;

/// `EXP_*` variables a command may see: where git keeps its data, which
/// instance an `exp://` remote signs in at, the session's id. Every other
/// `EXP_*` is a credential or the launcher's own.
const KEPT_EXP_VARS: &[&str] = &[
    crate::session_env::GIT_DATA_DIR_VAR,
    crate::session_sandbox::GIT_SERVER_VAR,
    crate::argv::MCP_SESSION_ID_ENV,
];

/// Whether `key` stays out of a script's shell: an `EXP_*` not in
/// [`KEPT_EXP_VARS`], or any name `secrets` (the resolved team servers'
/// spawn env) carries.
fn withheld(key: &str, secrets: &[(String, String)]) -> bool {
    (key.starts_with("EXP_") && !KEPT_EXP_VARS.contains(&key)) || secrets.iter().any(|(name, _)| name == key)
}

fn shell_env(env: &[(String, String)], secrets: &[(String, String)]) -> Vec<(String, String)> {
    env.iter().filter(|(key, _)| !withheld(key, secrets)).cloned().collect()
}

/// Give the admitted code-mode run `session_id` its built-ins over `cwd`,
/// shelling out like `spawn` (the agent's own spawn spec). Best-effort: a
/// run that cannot have them keeps code mode over MCP tools alone.
pub fn attach(session_id: &str, cwd: &Path, spawn: &SpawnSpec, secrets: &[(String, String)]) -> bool {
    let shell: Arc<dyn codemode::Shell> = match &spawn.space {
        None => {
            let mut env = vec![("PATH".to_string(), eagent::spawn::login_path())];
            env.extend(shell_env(&spawn.env, secrets));
            Arc::new(codemode::PlainShell { env, env_remove: spawn.env_remove.clone() })
        }
        Some(wrap) => {
            let mut wrap = wrap.clone();
            if let Some(pairs) = wrap.spec.get_mut("env").and_then(serde_json::Value::as_array_mut) {
                pairs.retain(|pair| !pair.get(0).and_then(serde_json::Value::as_str).is_some_and(|key| withheld(key, secrets)));
            }
            Arc::new(SandboxShell {
                spec: SpawnSpec {
                    program: "/bin/sh".to_string(),
                    args: Vec::new(),
                    cwd: spawn.cwd.clone(),
                    env: shell_env(&spawn.env, secrets),
                    env_remove: spawn.env_remove.clone(),
                    space: Some(wrap),
                },
                root: cwd.to_path_buf(),
            })
        }
    };
    match codemode::LocalScope::new(cwd, shell) {
        Ok(scope) => {
            let attached = codemode::set_local(session_id, scope);
            if !attached {
                log::warn!("coding: session {session_id} has no code-mode grant; its scripts get no built-ins");
            }
            attached
        }
        Err(reason) => {
            log::warn!("coding: code-mode built-ins unavailable for {session_id}: {reason}");
            false
        }
    }
}

/// A sandboxed run's shell: `/bin/sh -c` inside the run's sandbox (its
/// launcher, the run's spec), in the worktree; a `cwd` below it is a `cd`
/// first, since the sandbox fixes its own working directory.
struct SandboxShell {
    spec: SpawnSpec,
    root: std::path::PathBuf,
}

impl codemode::Shell for SandboxShell {
    fn command(&self, script: &str, cwd: &Path) -> Result<Command, String> {
        let root = self.root.canonicalize().unwrap_or_else(|_| self.root.clone());
        let script = match cwd.strip_prefix(&root).ok().filter(|below| !below.as_os_str().is_empty()) {
            Some(below) => format!("cd {} && {{\n{script}\n}}", quote(&below.to_string_lossy())),
            None => script.to_string(),
        };
        let mut spec = self.spec.clone();
        spec.args = vec!["-c".to_string(), script];
        let launched = eagent::spawn::sandboxed(&spec).map_err(|err| err.to_string())?;
        Ok(command_of(&launched))
    }
}

/// A single-quoted shell word.
fn quote(text: &str) -> String {
    format!("'{}'", text.replace('\'', r"'\''"))
}

/// The std command for a (non-sandboxed) spawn spec: no inherited `EXP_*`.
fn command_of(spec: &SpawnSpec) -> Command {
    let mut command = Command::new(&spec.program);
    command.args(&spec.args);
    if let Some(cwd) = &spec.cwd {
        command.current_dir(cwd);
    }
    for (key, _) in std::env::vars_os() {
        if key.to_string_lossy().starts_with("EXP_") {
            command.env_remove(key);
        }
    }
    for key in &spec.env_remove {
        command.env_remove(key);
    }
    for (key, value) in &spec.env {
        command.env(key, value);
    }
    command
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_shell_env_drops_tokens_and_team_secrets_and_keeps_the_rest() {
        let secrets = vec![("LINEAR_API_KEY".to_string(), "s".to_string()), ("EXP_MCP_TOKEN_1".to_string(), "t".to_string())];
        let env: Vec<(String, String)> = [
            ("EXP_MCP_TOKEN", "expu_x"),
            ("EXP_CODEMODE_TOKEN", "c"),
            ("EXP_MCP_TOKEN_1", "t"),
            ("LINEAR_API_KEY", "s"),
            ("EXP_MCP_SESSION_ID", "sess"),
            ("EXP_GIT_DATA_DIR", "/d"),
            ("CARGO_TARGET_DIR", "/t"),
            ("XDG_CONFIG_HOME", "/x"),
        ]
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect();
        let kept: Vec<String> = shell_env(&env, &secrets).into_iter().map(|(key, _)| key).collect();
        assert_eq!(kept, ["EXP_MCP_SESSION_ID", "EXP_GIT_DATA_DIR", "CARGO_TARGET_DIR", "XDG_CONFIG_HOME"]);
    }

    #[test]
    fn a_sandboxed_cwd_below_the_root_is_a_quoted_cd() {
        assert_eq!(quote("it's"), r"'it'\''s'");
    }
}
