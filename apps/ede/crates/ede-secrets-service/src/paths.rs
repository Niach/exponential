//! Where the process reads and writes: its config switch in
//! `compositor.toml` (where eDE's other services read theirs), its state
//! under `$XDG_STATE_HOME/exponential-desktop/secrets/` (0700, files 0600),
//! the default backup folder inside it, and KeePassXC's browser socket.

use std::path::{Path, PathBuf};

/// The process's view of the person's folders, from its environment (the
/// compositor passes an allow list: `HOME`, `XDG_CONFIG_HOME`,
/// `XDG_RUNTIME_DIR`, the bus, and the state folder and config file it
/// resolved itself, [`STATE_ENV`] and [`CONFIG_ENV`]).
#[derive(Clone, Debug)]
pub struct Paths {
    pub home: PathBuf,
    pub config_home: PathBuf,
    pub state_home: PathBuf,
    pub runtime: Option<PathBuf>,
    /// The state folder the compositor resolved ([`STATE_ENV`]); `None` =
    /// under `state_home` (tests).
    pub state_dir: Option<PathBuf>,
    /// The `compositor.toml` the compositor read ([`CONFIG_ENV`]); `None`
    /// = under `config_home` (tests).
    pub config_file: Option<PathBuf>,
}

/// `ede_compositor::helpers::SECRETS_STATE_ENV`.
pub const STATE_ENV: &str = "EDE_SECRETS_STATE_DIR";
/// `ede_compositor::helpers::SECRETS_CONFIG_ENV`.
pub const CONFIG_ENV: &str = "EDE_SECRETS_CONFIG";

fn var(name: &str) -> Option<PathBuf> {
    std::env::var_os(name).filter(|v| !v.is_empty()).map(PathBuf::from).filter(|p| p.is_absolute())
}

impl Paths {
    pub fn from_env() -> Self {
        let home = var("HOME").unwrap_or_else(|| PathBuf::from("/nonexistent"));
        Self { config_home: var("XDG_CONFIG_HOME").unwrap_or_else(|| home.join(".config")), state_home: var("XDG_STATE_HOME").unwrap_or_else(|| home.join(".local/state")), runtime: var("XDG_RUNTIME_DIR"), state_dir: var(STATE_ENV), config_file: var(CONFIG_ENV), home }
    }

    /// `$XDG_CONFIG_HOME/exponential-desktop/compositor.toml`.
    pub fn compositor_toml(&self) -> PathBuf {
        self.config_file.clone().unwrap_or_else(|| self.config_home.join("exponential-desktop").join("compositor.toml"))
    }

    /// `[secrets] enabled` of [`Paths::compositor_toml`] (read, never written).
    pub fn enabled(&self) -> bool {
        enabled(std::fs::read_to_string(self.compositor_toml()).ok().as_deref())
    }

    /// `$XDG_STATE_HOME/exponential-desktop/secrets`: the log, the stores,
    /// `keeper.json`.
    pub fn state(&self) -> PathBuf {
        self.state_dir.clone().unwrap_or_else(|| self.state_home.join("exponential-desktop").join("secrets"))
    }

    /// The backup folder unless the person chose another.
    pub fn default_backups(&self) -> PathBuf {
        self.state().join("backups")
    }

    /// The running KeePassXC's browser socket, when it is there (2.7+: under
    /// `app/org.keepassxc.KeePassXC/`; older: in the runtime folder).
    pub fn keepassxc_socket(&self) -> Option<PathBuf> {
        let runtime = self.runtime.as_ref()?;
        [runtime.join("app/org.keepassxc.KeePassXC/org.keepassxc.KeePassXC.BrowserServer"), runtime.join("org.keepassxc.KeePassXC.BrowserServer")].into_iter().find(|p| is_socket(p))
    }
}

fn is_socket(path: &Path) -> bool {
    use std::os::unix::fs::FileTypeExt;
    std::fs::symlink_metadata(path).is_ok_and(|m| m.file_type().is_socket())
}

/// `[secrets] enabled`: off when unset, unreadable or not a boolean.
pub fn enabled(compositor_toml: Option<&str>) -> bool {
    compositor_toml.and_then(|t| t.parse::<toml::Table>().ok()).and_then(|t| t.get("secrets")?.get("enabled")?.as_bool()).unwrap_or(false)
}

/// Whether KeePassXC is installed where a distribution puts it.
pub fn keepassxc_installed() -> bool {
    ["/usr/bin/keepassxc", "/usr/local/bin/keepassxc"].iter().any(|p| Path::new(p).is_file())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn off_unless_said() {
        assert!(!enabled(None));
        assert!(!enabled(Some("[secrets]\nenabled = 1")));
        assert!(!enabled(Some("[secrets.sync]\nenabled = true")));
        assert!(enabled(Some("[theme]\nicons = \"x\"\n[secrets]\nenabled = true")));
    }
}
