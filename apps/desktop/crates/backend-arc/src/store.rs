//! What an ARC backend keeps on disk: the kind's own store, one dir per
//! paired runner identity (`<data>/arc/<device hex>/`), never in
//! `backends.json`:
//!
//! | file | what |
//! |---|---|
//! | `identity` | the ed25519 seed (eNet identity, Noise static), 0600 |
//! | `cert` | this runner's #ARC-5 certificate (caps `runner`) |
//! | `registry` | the user's device list as last held (`Registry::export`) |
//! | `surface.json` | the latest show surface |
//! | `surface-arcs.json` | its ids on each ARC, and which ARCs left it |
//! | `modules.json` | tasks and CI |
//! | `agent-session` | the agent conversation to resume |
//! | `agent.json` | the agent's CLI, login and model (`arcd agent use`) |
//! | `answers.json` | who answers: Exponential, Claude or Codex (#ARC-63) |
//! | `arc-apps.json` | which apps are in each ARC's own list ([`crate::app_lists`]) |
//! | `pictures.json` | whether screens from a chat load pictures ([`crate::pictures`]) |
//! | `scanned.json` | the phone that just scanned, for the worker ([`crate::link`]), 0600 |
//! | `voices/` | the user's voices (#ARC-19, `arc_voice::Store`) |

use std::path::{Path, PathBuf};

use device_registry::{DeviceCert, Registry};

/// The kind's store root under the machine data dir.
pub const STORE_DIR: &str = "arc";

/// One paired identity's dir.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Store {
    dir: PathBuf,
}

/// A paired runner, loaded.
#[derive(Clone)]
pub struct Paired {
    pub seed: [u8; 32],
    pub cert: DeviceCert,
    pub registry: Registry,
}

impl std::fmt::Debug for Paired {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Paired")
            .field("device", &crate::session::hex(&self.cert.device))
            .finish_non_exhaustive()
    }
}

pub fn root(data_dir: &Path) -> PathBuf {
    data_dir.join(STORE_DIR)
}

impl Store {
    pub fn new(dir: PathBuf) -> Self {
        Store { dir }
    }

    /// The store of `device` (hex) under `data_dir`.
    pub fn of(data_dir: &Path, device_hex: &str) -> Self {
        Store {
            dir: root(data_dir).join(device_hex),
        }
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    pub fn file(&self, name: &str) -> PathBuf {
        self.dir.join(name)
    }

    /// The user's voices on this computer (#ARC-19).
    pub fn voices(&self) -> arc_voice::Store {
        arc_voice::Store::new(self.dir.join("voices"))
    }

    fn write(&self, name: &str, bytes: &[u8], secret: bool) -> std::io::Result<()> {
        std::fs::create_dir_all(&self.dir)?;
        let tmp = self.dir.join(format!(".{name}.tmp"));
        {
            use std::io::Write;
            let mut opts = std::fs::OpenOptions::new();
            opts.write(true).create(true).truncate(true);
            #[cfg(unix)]
            if secret {
                use std::os::unix::fs::OpenOptionsExt;
                opts.mode(0o600);
            }
            #[cfg(not(unix))]
            let _ = secret;
            let mut f = opts.open(&tmp)?;
            f.write_all(bytes)?;
            f.sync_all()?;
        }
        std::fs::rename(&tmp, self.dir.join(name))
    }

    pub fn save_seed(&self, seed: &[u8; 32]) -> std::io::Result<()> {
        self.write("identity", seed, true)
    }

    pub fn seed(&self) -> Option<[u8; 32]> {
        std::fs::read(self.file("identity")).ok()?.try_into().ok()
    }

    pub fn save_paired(&self, p: &Paired) -> std::io::Result<()> {
        self.save_seed(&p.seed)?;
        self.write("cert", &p.cert.encode(), false)?;
        self.save_registry(&p.registry)
    }

    pub fn save_registry(&self, r: &Registry) -> std::io::Result<()> {
        self.write("registry", &r.export(), false)
    }

    /// The agent, login and model picked for this backend (#EXP-2806).
    pub fn save_choice(&self, choice: &crate::accounts::Choice) -> std::io::Result<()> {
        self.write(crate::accounts::FILE, &serde_json::to_vec_pretty(choice)?, false)
    }

    /// Who answers on this computer (#ARC-63); `None` = nobody is chosen.
    pub fn save_answers(&self, who: Option<crate::answers::Who>) -> std::io::Result<()> {
        self.write(
            crate::answers::FILE,
            &serde_json::to_vec_pretty(&serde_json::json!({ "who": who }))?,
            false,
        )
    }

    /// The ARCs' app lists ([`crate::app_lists`]).
    pub(crate) fn save_app_lists(&self, lists: &[u8]) -> std::io::Result<()> {
        self.write(crate::app_lists::FILE, lists, false)
    }

    /// Whether screens from a chat load pictures ([`crate::pictures`]).
    pub(crate) fn save_pictures(&self, choice: &serde_json::Value) -> std::io::Result<()> {
        self.write(crate::pictures::FILE, &serde_json::to_vec(choice)?, false)
    }

    /// The proven scan the worker takes away ([`crate::link`]).
    pub(crate) fn save_scanned(&self, scanned: &[u8]) -> std::io::Result<()> {
        self.write(crate::link::FILE, scanned, true)
    }

    /// The paired identity; `Err` says what is missing or broken.
    pub fn load(&self) -> Result<Paired, String> {
        let seed = self
            .seed()
            .ok_or_else(|| format!("no identity in {}", self.dir.display()))?;
        let cert = std::fs::read(self.file("cert")).map_err(|_| "not paired yet (no certificate)".to_string())?;
        let cert = DeviceCert::decode(&cert).map_err(|e| format!("certificate: {e}"))?;
        if cert.device != arc_proto::identity::ed25519_pk(&seed) {
            return Err("the certificate is for another key".into());
        }
        let registry = std::fs::read(self.file("registry")).map_err(|_| "no device list".to_string())?;
        let registry = Registry::import(&registry).map_err(|e| format!("device list: {e}"))?;
        if registry.user() != cert.user {
            return Err("the device list is another user's".into());
        }
        Ok(Paired { seed, cert, registry })
    }

    /// Forgets the identity (after `backends remove`).
    pub fn remove(&self) -> std::io::Result<()> {
        match std::fs::remove_dir_all(&self.dir) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        }
    }
}
