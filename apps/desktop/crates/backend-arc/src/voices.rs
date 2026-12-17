//! The user's voices on this computer, kept in step with their other
//! computers (#ARC-19; rules in `arc_voice::sync`). The worker runs
//! [`VoiceSync::round`] every [`ROUND`]: what changed here (a wizard voice,
//! `arcd voice import|rename|delete` from another process) is published to
//! the user's registry space, and what the space holds is applied here: a
//! new voice's clip is fetched as an eNet blob from the computer that wrote
//! it, a deletion deletes it here too.
//!
//! The space and the blobs reach only the user's current devices (the
//! registry's access list), so a voice never leaves the user's own devices.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Duration;

use arc_voice::store::Store;
use arc_voice::sync::{self, Action, VoiceRecord};
use device_registry::RegistryNode;
use enet_core::{EndpointId, Node};
use tokio::sync::Mutex;

/// How often the worker syncs voices.
pub const ROUND: Duration = Duration::from_secs(10);

/// The voices' side of the worker's eNet node.
pub struct VoiceSync {
    store: Store,
    node: Arc<Node>,
    registry: Arc<RegistryNode>,
    /// Voice id → the blob hash this node serves its clip under.
    served: Mutex<HashMap<String, [u8; 32]>>,
    /// Fetches that failed: tried again next round, at most this often.
    failed: Mutex<HashSet<String>>,
}

/// What a round did.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Round {
    pub published: usize,
    pub fetched: usize,
    pub deleted: usize,
    pub updated: usize,
}

impl Round {
    /// Whether the voice list here changed.
    pub fn changed_here(&self) -> bool {
        self.fetched + self.deleted + self.updated > 0
    }
}

fn now() -> u64 {
    device_registry::net::now_secs()
}

impl VoiceSync {
    pub fn new(store: Store, node: Arc<Node>, registry: Arc<RegistryNode>) -> Self {
        VoiceSync {
            store,
            node,
            registry,
            served: Mutex::new(HashMap::new()),
            failed: Mutex::new(HashSet::new()),
        }
    }

    pub fn store(&self) -> &Store {
        &self.store
    }

    fn voice_records(&self) -> Vec<(String, Vec<u8>, [u8; 32])> {
        self.node
            .records(&self.registry.space())
            .into_iter()
            .filter(|r| r.key.starts_with(sync::PREFIX))
            .map(|r| (r.key, r.value, *r.author.as_bytes()))
            .collect()
    }

    fn is_current(&self, device: &[u8; 32]) -> bool {
        self.registry.with(|r| r.current(now()).contains(device))
    }

    /// One round: serve and publish what is here, apply what is there.
    pub async fn round(&self) -> Round {
        let mut out = Round::default();
        // Every local clip is served (the blob store is in memory).
        for v in self.store.list() {
            if self.served.lock().await.contains_key(&v.meta.id) {
                continue;
            }
            match self.node.blob_add_path(&v.wav).await {
                Ok(b) => {
                    self.served.lock().await.insert(v.meta.id.clone(), b.hash);
                }
                Err(e) => log::warn!("arc: voice {}: serve its clip: {e}", v.meta.id),
            }
        }
        let records = self.voice_records();
        let space: Vec<(String, Vec<u8>)> = records.iter().map(|(k, v, _)| (k.clone(), v.clone())).collect();
        let (tombstones, live) = sync::to_publish(&self.store, &space);
        for t in tombstones {
            if self.put(&t).await {
                out.published += 1;
            }
        }
        for id in live {
            let Ok(v) = self.store.get(&id) else { continue };
            let Some(blob) = self.served.lock().await.get(&id).copied() else {
                continue;
            };
            if self.put(&VoiceRecord::live(v.meta, blob)).await {
                out.published += 1;
            }
        }
        for (key, value, author) in records {
            let Some(record) = VoiceRecord::parse(&key, &value) else {
                continue;
            };
            if !self.is_current(&author) {
                continue;
            }
            match sync::decide(&self.store, &record) {
                Action::None => {}
                Action::Heal(t) => {
                    self.put(&t).await;
                }
                a @ (Action::Delete { .. } | Action::Update(_)) => match sync::apply(&self.store, &a) {
                    Ok(true) => {
                        if matches!(a, Action::Delete { .. }) {
                            log::info!("arc: voice {} was deleted on another computer", record.id());
                            self.served.lock().await.remove(record.id());
                            out.deleted += 1;
                        } else {
                            out.updated += 1;
                        }
                    }
                    Ok(false) => {}
                    Err(e) => log::warn!("arc: voice {}: {e}", record.id()),
                },
                Action::Fetch { meta, blob } => match self.fetch(&author, blob).await {
                    Ok(bytes) => match self.store.put(&meta, &bytes) {
                        Ok(_) => {
                            log::info!("arc: voice {} copied from another computer", meta.id);
                            self.failed.lock().await.remove(&meta.id);
                            out.fetched += 1;
                        }
                        Err(e) => log::warn!("arc: voice {}: {e}", meta.id),
                    },
                    Err(e) => {
                        if self.failed.lock().await.insert(meta.id.clone()) {
                            log::info!("arc: voice {}: not fetched yet ({e}); retrying", meta.id);
                        }
                    }
                },
            }
        }
        out
    }

    async fn put(&self, r: &VoiceRecord) -> bool {
        match self
            .node
            .put_record(self.registry.space(), sync::key(r.id()), r.encode())
            .await
        {
            Ok(_) => true,
            Err(e) => {
                log::warn!("arc: voice {}: publish: {e}", r.id());
                false
            }
        }
    }

    /// The clip from its author, else from any other current device.
    async fn fetch(&self, author: &[u8; 32], blob: [u8; 32]) -> Result<Vec<u8>, String> {
        if let Ok(Some(b)) = self.node.blob_get(blob).await {
            return Ok(b);
        }
        let me = *self.node.endpoint_id().as_bytes();
        let mut peers = vec![*author];
        peers.extend(
            self.registry
                .with(|r| r.current(now()))
                .into_iter()
                .filter(|d| d != author),
        );
        let mut last = "no device to fetch it from".to_string();
        for p in peers.into_iter().filter(|p| *p != me) {
            let Ok(peer) = EndpointId::from_bytes(&p) else { continue };
            match tokio::time::timeout(Duration::from_secs(30), self.node.blob_fetch(peer, blob)).await {
                Ok(Ok(bytes)) => return Ok(bytes),
                Ok(Err(e)) => last = e.to_string(),
                Err(_) => last = "timed out".into(),
            }
        }
        Err(last)
    }
}
