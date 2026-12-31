//! Which of this computer's apps are in each ARC's own list (amendments 35,
//! #ARC-67). The person chooses on a phone, the computer keeps the choice
//! (`arc-apps.json` in the backend's store): app ids under the ARC's ed25519
//! key, for one Exponential account. Nothing else of an app is kept here.

use std::collections::BTreeMap;

use arc_proto::sealed::{MAX_APP_ID, MAX_LISTED_APPS};
use serde::{Deserialize, Serialize};

use crate::session::hex;
use crate::store::Store;

/// The choice's file in the backend's store.
pub const FILE: &str = "arc-apps.json";

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
struct Kept {
    /// Whose apps they are: the signed-in person's user id.
    account: Option<String>,
    /// App ids in the person's order, by the ARC's key in hex.
    arcs: BTreeMap<String, Vec<String>>,
}

/// The choice, kept in `store` when there is one.
#[derive(Default)]
pub struct Lists {
    store: Option<Store>,
    kept: Kept,
}

impl Lists {
    pub fn load(store: Store) -> Lists {
        let kept = match std::fs::read(store.file(FILE)) {
            Ok(bytes) => serde_json::from_slice(&bytes).unwrap_or_else(|e| {
                log::warn!("arc: the ARCs' app lists can't be read, they start empty: {e}");
                Kept::default()
            }),
            Err(_) => Kept::default(),
        };
        Lists { store: Some(store), kept }
    }

    fn change(&mut self, change: impl FnOnce(&mut Kept)) -> bool {
        let before = self.kept.clone();
        change(&mut self.kept);
        if self.kept == before {
            return false;
        }
        if let Some(store) = &self.store {
            let saved = serde_json::to_vec_pretty(&self.kept).map_err(std::io::Error::from).and_then(|b| store.save_app_lists(&b));
            if let Err(e) = saved {
                log::warn!("arc: the ARCs' app lists aren't saved: {e}");
            }
        }
        true
    }

    /// `account` is signed in: another account's choice isn't carried over.
    pub fn claim(&mut self, account: &str) {
        self.change(|k| {
            if k.account.as_deref().is_some_and(|a| a != account) {
                k.arcs.clear();
            }
            k.account = Some(account.into());
        });
    }

    /// The apps in `arc`'s list from now on, in this order.
    pub fn choose(&mut self, arc: &[u8; 32], ids: Vec<String>) {
        let mut list: Vec<String> = Vec::new();
        for id in ids {
            if id.len() <= MAX_APP_ID && list.len() < MAX_LISTED_APPS && !list.contains(&id) {
                list.push(id);
            }
        }
        self.change(|k| {
            match list.is_empty() {
                true => k.arcs.remove(&hex(arc)),
                false => k.arcs.insert(hex(arc), list),
            };
        });
    }

    /// Forgets every ARC that is `gone`; whether there was one.
    pub fn forget(&mut self, gone: impl Fn(&[u8; 32]) -> bool) -> bool {
        self.change(|k| k.arcs.retain(|arc, _| key(arc).is_some_and(|arc| !gone(&arc))))
    }

    pub fn of(&self, arc: &[u8; 32]) -> &[String] {
        self.kept.arcs.get(&hex(arc)).map_or(&[], Vec::as_slice)
    }

    /// The ARCs whose list has app `id`.
    pub fn with(&self, id: &str) -> Vec<[u8; 32]> {
        self.kept.arcs.iter().filter(|(_, ids)| ids.iter().any(|i| i == id)).filter_map(|(arc, _)| key(arc)).collect()
    }
}

/// The key `hex` spells.
fn key(hex: &str) -> Option<[u8; 32]> {
    if hex.len() != 64 || !hex.is_ascii() {
        return None;
    }
    let mut out = [0; 32];
    for (i, b) in out.iter_mut().enumerate() {
        *b = u8::from_str_radix(&hex[2 * i..2 * i + 2], 16).ok()?;
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_choice_is_kept_per_arc_and_account() {
        let dir = std::env::temp_dir().join(format!("arc-app-lists-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let load = || Lists::load(Store::new(dir.clone()));
        let ids = |ids: &[&str]| ids.iter().map(|i| i.to_string()).collect::<Vec<_>>();
        let (a, b) = ([0xa7; 32], [0x0b; 32]);

        let mut lists = load();
        lists.claim("me");
        lists.choose(&a, ids(&["two", "one", "two"]));
        lists.choose(&b, ids(&["one"]));
        lists = load();
        assert_eq!(lists.of(&a), ["two", "one"], "the person's order, each once");
        assert_eq!(lists.with("one"), [b, a]);
        lists.choose(&b, vec![]);
        assert_eq!((load().of(&b).len(), load().with("one")), (0, vec![a]));

        let many: Vec<String> = (0..20).map(|i| i.to_string()).chain(["x".repeat(65)]).collect();
        lists.choose(&b, many);
        assert_eq!(lists.of(&b).len(), MAX_LISTED_APPS);

        assert!(lists.forget(|arc| *arc == b), "a removed ARC");
        assert!(!lists.forget(|arc| *arc == b));
        lists.claim("me");
        assert_eq!(load().of(&a), ["two", "one"]);
        lists.claim("somebody else");
        assert!(load().of(&a).is_empty());

        std::fs::write(dir.join(FILE), "{").unwrap();
        assert!(load().with("one").is_empty(), "a broken file");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
