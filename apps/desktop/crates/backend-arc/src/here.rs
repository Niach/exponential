//! Who is connected right now, for this computer's own screens (the tray and
//! the setup window, another process): the worker keeps it in
//! `<store>/here.json` while it runs.

use std::collections::BTreeMap;
use std::path::Path;

use serde::{Deserialize, Serialize};

pub const FILE: &str = "here.json";

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Here {
    /// Each connected ARC (device key, hex) and the phone it comes through.
    pub arcs: BTreeMap<String, String>,
    /// Their names (device key, hex), as the person's devices have them.
    pub names: BTreeMap<String, String>,
    /// How full they are (device key, hex), of those that said it.
    pub batteries: BTreeMap<String, Battery>,
    /// The phone signs this computer in (#ARC-44): `None` = it doesn't, or
    /// it did.
    pub link: Option<Link>,
    /// When the agent last answered (unix s).
    pub answered: Option<u64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Battery {
    pub pct: u8,
    pub charging: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Link {
    /// It has the code and approves it.
    Confirm,
    /// It didn't work: the person signs in here.
    Failed,
}

impl Here {
    /// With each connected ARC's name from `registry`.
    pub fn named(mut self, registry: &device_registry::Registry) -> Here {
        if self.arcs.is_empty() {
            return self;
        }
        let named = registry.certs().map(|cert| (crate::session::hex(&cert.device), cert.name.clone()));
        self.names = named.filter(|(device, _)| self.arcs.contains_key(device)).collect();
        self
    }

    /// Nobody is here when no worker runs.
    pub fn load(store: &Path) -> Here {
        std::fs::read(store.join(FILE)).ok().and_then(|raw| serde_json::from_slice(&raw).ok()).unwrap_or_default()
    }

    pub fn save(&self, store: &Path) {
        let raw = serde_json::to_vec(self).unwrap_or_default();
        let next = store.join(".here.json.tmp");
        if let Err(e) = std::fs::write(&next, raw).and_then(|()| std::fs::rename(&next, store.join(FILE))) {
            log::warn!("arc: {FILE}: {e}");
        }
    }

    pub fn forget(store: &Path) {
        let _ = std::fs::remove_file(store.join(FILE));
    }
}

pub fn unix_now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs())
}
