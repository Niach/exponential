//! The registry over eNet: one signed records space per user, shared by the
//! user's devices, plus presence and the node's access policy.
//!
//! - Space id = SHA-256("device-registry/space/v1" ‖ user_pk).
//! - Records (each signed by its author's node key, last writer wins per
//!   key): `cert/<hex key>` = certificate, `revoked/<hex key>` = revocation,
//!   `seen/<hex key>` = [`Presence`], written only by that device.
//! - Values are checked by the [`Registry`] rules, not trusted for being in
//!   the space; a revocation this device holds is written back whenever the
//!   space shows anything else under its key.
//! - Access: every current device of the user is allowed in; a revoked one is
//!   refused and its live links are cut (enet-core `Access::revoke`).
//!   Peers the app allowed for its own reasons are left alone.
//!
//! The app owns the node and its event stream: it hands record events to
//! [`RegistryNode::handle`].

use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use enet_core::{EndpointId, Event, Node, SpaceId};
use sha2::{Digest, Sha256};

use crate::cert::{DeviceCert, Revocation};
use crate::registry::{cert_key, revoked_key, seen_key, Change, Presence, Registry, Status, REVOKED_PREFIX};
use crate::{DeviceKey, Error, UserId};

pub const SPACE_CONTEXT: &[u8] = b"device-registry/space/v1";

pub fn space_id(user: &UserId) -> SpaceId {
    Sha256::new()
        .chain_update(SPACE_CONTEXT)
        .chain_update(user.0)
        .finalize()
        .into()
}

pub fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

pub fn now_secs() -> u64 {
    now_ms() / 1000
}

fn endpoint(key: &DeviceKey) -> Option<EndpointId> {
    EndpointId::from_bytes(key).ok()
}

/// A node taking part in its user's registry space.
pub struct RegistryNode {
    node: Arc<Node>,
    space: SpaceId,
    registry: Mutex<Registry>,
}

impl std::fmt::Debug for RegistryNode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RegistryNode").field("node", &self.node).finish()
    }
}

impl RegistryNode {
    /// Joins the user's space with `registry` as this device holds it (from
    /// storage, or a pairing grant), lets the current devices in, publishes
    /// what it holds and pulls from `bootstrap`.
    pub async fn join(node: Arc<Node>, registry: Registry, bootstrap: Vec<EndpointId>) -> Result<Self, Error> {
        let space = space_id(&registry.user());
        let rn = RegistryNode {
            node,
            space,
            registry: Mutex::new(registry),
        };
        rn.sync_access();
        rn.node.join_space(space, bootstrap.clone()).await?;
        let records = rn.lock().records();
        for (key, value) in records {
            rn.node.put_record(space, key, value).await?;
        }
        for peer in bootstrap {
            // A peer not up yet syncs when gossip brings it up.
            if rn.node.sync_space(space, peer).await.is_ok() {
                rn.ingest().await;
            }
        }
        Ok(rn)
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Registry> {
        self.registry.lock().expect("registry lock")
    }

    pub fn node(&self) -> &Arc<Node> {
        &self.node
    }

    pub fn space(&self) -> SpaceId {
        self.space
    }

    /// Reads the registry (to check a device, list them, export it).
    pub fn with<R>(&self, f: impl FnOnce(&Registry) -> R) -> R {
        f(&self.lock())
    }

    /// Adds a certificate (from this device's [`crate::Approver`]) and
    /// publishes it.
    pub async fn publish_cert(&self, cert: DeviceCert) -> Result<Change, Error> {
        let change = self.lock().add_cert(cert.clone())?;
        if change != Change::None {
            self.node
                .put_record(self.space, cert_key(&cert.device), cert.encode())
                .await?;
            self.sync_access();
        }
        Ok(change)
    }

    /// Adds a revocation and publishes it; the device is cut off here at once.
    pub async fn publish_revocation(&self, r: Revocation) -> Result<Change, Error> {
        let change = self.lock().add_revocation(r.clone())?;
        self.node
            .put_record(self.space, revoked_key(&r.device), r.encode())
            .await?;
        self.sync_access();
        Ok(change)
    }

    /// Writes this device's presence: now, and its current ticket.
    pub async fn announce(&self) -> Result<(), Error> {
        let me = *self.node.endpoint_id().as_bytes();
        let p = Presence {
            seen_ms: now_ms(),
            ticket: self.node.ticket().to_string(),
        };
        self.lock()
            .set_presence(me, p.clone(), now_secs())
            .map_err(Error::Refused)?;
        self.node.put_record(self.space, seen_key(&me), p.encode()).await?;
        Ok(())
    }

    /// Whether `device` announced itself within `ttl_ms`, or is connected now.
    pub fn is_online(&self, device: &DeviceKey, ttl_ms: u64) -> bool {
        let connected = endpoint(device).is_some_and(|e| self.node.is_connected(&e));
        let recent = self
            .lock()
            .presence(device)
            .is_some_and(|p| now_ms().saturating_sub(p.seen_ms) <= ttl_ms);
        connected || recent
    }

    /// Takes a node event; `Some` when it was a record of this space.
    pub async fn handle(&self, event: &Event) -> Option<Result<Change, Error>> {
        let Event::Record { record } = event else { return None };
        if record.space != self.space {
            return None;
        }
        Some(self.apply(&record.key, &record.value, record.author.as_bytes()).await)
    }

    /// Applies every record the node holds for the space (after a sync).
    pub async fn ingest(&self) -> Vec<Change> {
        let mut out = Vec::new();
        for r in self.node.records(&self.space) {
            if let Ok(c) = self.apply(&r.key, &r.value, r.author.as_bytes()).await {
                if c != Change::None {
                    out.push(c);
                }
            }
        }
        out
    }

    async fn apply(&self, key: &str, value: &[u8], author: &DeviceKey) -> Result<Change, Error> {
        let result = self.lock().apply_record(key, value, author, now_secs());
        if matches!(result, Ok(Change::Added(_) | Change::Updated(_) | Change::Revoked(_))) {
            self.sync_access();
        }
        self.heal(key, value).await;
        result
    }

    /// A revocation held here but overwritten in the space is written back.
    async fn heal(&self, key: &str, value: &[u8]) {
        let Some(k) = key.strip_prefix(REVOKED_PREFIX) else {
            return;
        };
        let held = self
            .lock()
            .revocations()
            .find(|r| crate::hex(&r.device) == k)
            .map(Revocation::encode);
        if let Some(held) = held {
            if held != value {
                let _ = self.node.put_record(self.space, key.to_string(), held).await;
            }
        }
    }

    /// Lets the current devices in, shuts the revoked ones out. One that was
    /// paired again after a revocation is current.
    fn sync_access(&self) {
        let me = self.node.endpoint_id();
        let reg = self.lock();
        let access = self.node.access();
        for entry in reg.devices(now_secs()) {
            let Some(e) = endpoint(&entry.cert.device).filter(|e| *e != me) else {
                continue;
            };
            if entry.status == Status::Current {
                access.allow(e);
            } else {
                access.revoke(&e);
                self.node.disconnect(&e);
            }
        }
        for r in reg.effective_revocations() {
            if let Some(e) = endpoint(&r.device) {
                access.revoke(&e);
                self.node.disconnect(&e);
            }
        }
    }
}
