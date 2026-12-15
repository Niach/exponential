//! Associations: KeePassXC keeps one per database (its `id` and our
//! identity key, in the database's custom data as `KPXC_BROWSER_<id>`).
//! Whoever holds the key can ask that database for values, so it is as
//! secret as a password: the adapter takes and returns it through an
//! [`AssociationStore`] the broker implements (the plan: gnome-keyring) and
//! writes it nowhere itself.

use std::{
    collections::BTreeMap,
    fmt,
    sync::{Arc, Mutex},
};

use crate::adapter::{BackendId, Secret};

/// One database's association.
#[derive(Debug)]
pub struct Association {
    /// The name the person gave eDE in KeePassXC's dialog. Not a secret.
    pub id: String,
    /// The identity key, base64 as the protocol carries it.
    pub key: Secret,
    /// The database's hash as KeePassXC reports it (`get-databasehash`):
    /// how the adapter knows which database is the active one. Not a secret.
    pub hash: String,
}

impl Association {
    /// A second copy (the store hands out copies; [`Secret`] has no `Clone`).
    pub fn copy(&self) -> Self {
        Self { id: self.id.clone(), key: Secret::new(self.key.expose().to_vec()), hash: self.hash.clone() }
    }
}

/// The store could not answer. Carries no key.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StoreError(pub String);

impl fmt::Display for StoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "the association store failed: {}", self.0)
    }
}

/// Where the associations live, per backend (one per KeePass database).
pub trait AssociationStore: Send {
    fn load(&self) -> Result<Vec<(BackendId, Association)>, StoreError>;
    fn save(&mut self, backend: &BackendId, association: Association) -> Result<(), StoreError>;
}

/// In memory, for tests; clones share the same map.
#[derive(Clone, Debug, Default)]
pub struct MemoryStore(Arc<Mutex<BTreeMap<BackendId, Association>>>);

impl MemoryStore {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn insert(&self, backend: BackendId, association: Association) {
        self.0.lock().unwrap().insert(backend, association);
    }

    pub fn get(&self, backend: &BackendId) -> Option<Association> {
        self.0.lock().unwrap().get(backend).map(Association::copy)
    }

    pub fn len(&self) -> usize {
        self.0.lock().unwrap().len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

impl AssociationStore for MemoryStore {
    fn load(&self) -> Result<Vec<(BackendId, Association)>, StoreError> {
        Ok(self.0.lock().unwrap().iter().map(|(b, a)| (b.clone(), a.copy())).collect())
    }

    fn save(&mut self, backend: &BackendId, association: Association) -> Result<(), StoreError> {
        self.insert(backend.clone(), association);
        Ok(())
    }
}
