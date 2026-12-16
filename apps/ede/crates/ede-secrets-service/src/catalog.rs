//! The policy's metadata cache: the items the adapters listed (names,
//! kinds, folders; never a value), shared between the policy and the
//! service that refreshes it.

use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex},
};

use ede_secrets::{
    adapter::{BackendId, ItemMeta},
    policy::{Catalog, ItemInfo, ItemRef},
};

#[derive(Clone, Default)]
pub struct SharedCatalog(Arc<Mutex<Inner>>);

#[derive(Default)]
struct Inner {
    items: BTreeMap<ItemRef, ItemInfo>,
    names: BTreeMap<BackendId, String>,
}

impl SharedCatalog {
    /// Replaces what is known of `backend` with a fresh list.
    pub fn set(&self, backend: &BackendId, name: &str, items: &[ItemMeta]) {
        let mut inner = self.0.lock().unwrap_or_else(|p| p.into_inner());
        inner.items.retain(|k, _| k.backend != *backend);
        for m in items {
            let item = ItemRef { backend: backend.clone(), id: m.id.clone() };
            inner.items.insert(item.clone(), ItemInfo { item, name: m.name.clone(), kind: m.kind, folder: m.folder.clone() });
        }
        inner.names.insert(backend.clone(), name.to_string());
    }

    /// Names `backend` (a known file is a backend before KeePassXC lists it).
    pub fn name(&self, backend: &BackendId, name: &str) {
        self.0.lock().unwrap_or_else(|p| p.into_inner()).names.insert(backend.clone(), name.to_string());
    }

    /// Forgets `backend` (its file was removed).
    pub fn forget(&self, backend: &BackendId) {
        let mut inner = self.0.lock().unwrap_or_else(|p| p.into_inner());
        inner.items.retain(|k, _| k.backend != *backend);
        inner.names.remove(backend);
    }

    pub fn len(&self) -> usize {
        self.0.lock().unwrap_or_else(|p| p.into_inner()).items.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

impl Catalog for SharedCatalog {
    fn item(&self, item: &ItemRef) -> Option<ItemInfo> {
        self.0.lock().unwrap_or_else(|p| p.into_inner()).items.get(item).cloned()
    }
    fn backend_name(&self, backend: &BackendId) -> Option<String> {
        self.0.lock().unwrap_or_else(|p| p.into_inner()).names.get(backend).cloned()
    }
}
