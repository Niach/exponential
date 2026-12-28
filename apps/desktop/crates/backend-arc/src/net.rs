//! The worker's eNet side: this runner's node in the user's registry space
//! (`RegistryNode::join`: the access list follows the user's devices, so
//! only the user's phones reach it), the phones' relay envelopes in and the
//! hub's messages out (`chat` for everything but SEALED_AUDIO, which rides
//! the `call` channel's datagrams).

use std::collections::{HashMap, HashSet, VecDeque};
use std::str::FromStr;
use std::sync::Arc;
use std::time::Duration;

use arc_proto::noise::HandshakePayload;
use arc_proto::relay::Channel;
use device_registry::{Caps, Change, DeviceKind, Registry, RegistryNode};
use enet_core::{CallId, EndpointId, Event, Node};
use tokio::sync::Mutex;

use crate::hub::{Input, Output};
use crate::session::Trust;

/// Audio frames kept while a call rings: 5 s of 20 ms frames. Speech goes out
/// 3 s ahead (`arc_audio::TTS_LEAD`), 150 of them at once, and the start of
/// the sentence must not be lost (#ARC-59).
const MAX_PENDING_FRAMES: usize = 250;

/// The registry as the Noise trust callback: the ARC's handshake cert must
/// be a current, unrevoked device of this user with cap `remote`.
pub struct RegistryTrust(pub Arc<RegistryNode>);

impl Trust for RegistryTrust {
    fn check(&self, peer: &HandshakePayload) -> Result<(), String> {
        let now = device_registry::net::now_secs();
        self.0
            .with(|r| device_registry::noise::check(r, peer, Caps::REMOTE, now))
            .map(drop)
            .map_err(|e| e.to_string())
    }

    fn is_phone(&self, endpoint: &str) -> bool {
        self.0.with(|r| is_phone(r, endpoint))
    }
}

/// A registry held in memory, for tests and the doctor.
pub struct StaticTrust(pub Registry);

impl Trust for StaticTrust {
    fn check(&self, peer: &HandshakePayload) -> Result<(), String> {
        let now = device_registry::net::now_secs();
        device_registry::noise::check(&self.0, peer, Caps::REMOTE, now)
            .map(drop)
            .map_err(|e| e.to_string())
    }

    fn is_phone(&self, endpoint: &str) -> bool {
        is_phone(&self.0, endpoint)
    }
}

/// A current, unrevoked device of the user's, certified as a phone.
fn is_phone(registry: &Registry, endpoint: &str) -> bool {
    let Ok(id) = EndpointId::from_str(endpoint) else { return false };
    let cert = registry.check(id.as_bytes(), Caps::NONE, device_registry::net::now_secs());
    cert.is_ok_and(|cert| cert.kind == DeviceKind::Phone)
}

#[derive(Default)]
struct CallSlot {
    id: Option<CallId>,
    accepted: bool,
    ringing: bool,
    pending: VecDeque<Vec<u8>>,
}

/// How long a phone that comes back may take to hand over its device list:
/// the ARC waits 3 s for its `pong`.
const LIST_WAIT: Duration = Duration::from_secs(2);

/// The phones that were away. A removal made meanwhile must count before
/// anything they send (amendments 27), so their device list comes first.
#[derive(Default)]
struct Returning {
    away: HashSet<EndpointId>,
    /// What a phone sent while its list is fetched, and that fetch's number.
    held: HashMap<EndpointId, (u64, Vec<Vec<u8>>)>,
    fetches: u64,
}

/// The node, its registry space and one call per phone.
pub struct Net {
    node: Arc<Node>,
    registry: Arc<RegistryNode>,
    calls: Mutex<HashMap<EndpointId, CallSlot>>,
    returning: std::sync::Mutex<Returning>,
}

impl Net {
    /// Joins the user's space with `registry` and pumps the node's events
    /// into `hub` (the registry's records into the registry).
    pub async fn start(
        node: Arc<Node>,
        registry: Registry,
        hub: flume::Sender<Input>,
    ) -> Result<Arc<Net>, String> {
        let mut events = node.events().ok_or("the node's events are taken")?;
        // Sync from the user's other devices that announced themselves.
        let bootstrap: Vec<EndpointId> = registry
            .current(device_registry::net::now_secs())
            .iter()
            .filter(|d| **d != *node.endpoint_id().as_bytes())
            .filter_map(|d| EndpointId::from_bytes(d).ok())
            .collect();
        for d in registry.current(device_registry::net::now_secs()) {
            if let Some(p) = registry.presence(&d) {
                if let Ok(t) = enet_core::Ticket::from_str(&p.ticket) {
                    node.add_ticket(&t);
                }
            }
        }
        let rn = Arc::new(
            RegistryNode::join(node.clone(), registry, bootstrap)
                .await
                .map_err(|e| e.to_string())?,
        );
        let net = Arc::new(Net {
            node,
            registry: rn,
            calls: Mutex::new(HashMap::new()),
            returning: Default::default(),
        });
        let pump = net.clone();
        tokio::spawn(async move {
            while let Some(e) = events.recv().await {
                pump.on_event(e, &hub).await;
            }
        });
        Ok(net)
    }

    pub fn registry(&self) -> &Arc<RegistryNode> {
        &self.registry
    }

    pub fn node(&self) -> &Arc<Node> {
        &self.node
    }

    async fn on_event(self: &Arc<Self>, e: Event, hub: &flume::Sender<Input>) {
        if let Event::Record { .. } = e {
            match self.registry.handle(&e).await {
                // A phone or an ARC may be removed now.
                Some(Ok(Change::Added(_) | Change::Updated(_) | Change::Revoked(_))) => {
                    let _ = hub.send(Input::DevicesChanged);
                }
                Some(Err(err)) => log::debug!("arc: registry record: {err}"),
                _ => {}
            }
            return;
        }
        match e {
            Event::Chat { from, message } => {
                self.relay(from, message.body, hub);
            }
            Event::CallIncoming { call, from } => {
                // Only the user's devices get here (the access list); a
                // phone rings us with its first audio.
                let mut calls = self.calls.lock().await;
                let slot = calls.entry(from).or_default();
                if let Some(old) = slot.id.replace(call) {
                    if old != call {
                        let _ = self.node.hang_up(old);
                    }
                }
                if self.node.accept_call(call).await.is_ok() {
                    slot.accepted = true;
                    slot.ringing = false;
                    self.flush(slot).await;
                }
            }
            Event::CallAccepted { call } => {
                let mut calls = self.calls.lock().await;
                if let Some(slot) = calls.values_mut().find(|s| s.id == Some(call)) {
                    slot.accepted = true;
                    slot.ringing = false;
                    self.flush(slot).await;
                }
            }
            Event::CallFrame { call, data, .. } => {
                if let Some(from) = self.node.call_peer(call) {
                    self.relay(from, data, hub);
                }
            }
            Event::CallEnded { call, .. } => {
                self.calls.lock().await.retain(|_, s| s.id != Some(call));
            }
            Event::PeerDisconnected { peer } => {
                {
                    let mut r = self.returning.lock().expect("returning lock");
                    r.held.remove(&peer);
                    r.away.insert(peer);
                }
                let _ = hub.send(Input::PeerGone { from: peer.to_string() });
            }
            _ => {}
        }
    }

    /// `from`'s message to the hub; the first ones after an absence wait
    /// for its device list.
    fn relay(self: &Arc<Self>, from: EndpointId, bytes: Vec<u8>, hub: &flume::Sender<Input>) {
        let fetch = {
            let mut r = self.returning.lock().expect("returning lock");
            if let Some((_, held)) = r.held.get_mut(&from) {
                return held.push(bytes);
            }
            if !r.away.remove(&from) {
                let from = from.to_string();
                let _ = hub.send(Input::Relay { from, bytes });
                return;
            }
            r.fetches += 1;
            let fetch = r.fetches;
            r.held.insert(from, (fetch, vec![bytes]));
            fetch
        };
        let (net, hub) = (self.clone(), hub.clone());
        tokio::spawn(async move {
            let sync = net.node.sync_space(net.registry.space(), from);
            let first = match tokio::time::timeout(LIST_WAIT, sync).await {
                // None at all: the phone holds no list (it did not join).
                Ok(Ok(synced)) if synced.received > 0 => {
                    net.registry.ingest().await;
                    Input::DevicesChanged
                }
                failed => {
                    log::info!("arc: no device list from a phone that came back: {failed:?}");
                    Input::Unchecked { from: from.to_string() }
                }
            };
            // Under the lock: nothing newer overtakes what was held.
            let mut r = net.returning.lock().expect("returning lock");
            if r.held.get(&from).is_none_or(|(f, _)| *f != fetch) {
                return; // it left again
            }
            let (_, held) = r.held.remove(&from).expect("just seen");
            let _ = hub.send(first);
            for bytes in held {
                let from = from.to_string();
                let _ = hub.send(Input::Relay { from, bytes });
            }
        });
    }

    async fn flush(&self, slot: &mut CallSlot) {
        let Some(id) = slot.id else { return };
        while let Some(f) = slot.pending.pop_front() {
            if self.node.send_frame(id, &f).await.is_err() {
                break;
            }
        }
    }

    /// `phone` is gone: a call that still rang there is over.
    pub async fn forget(&self, phone: &str) {
        if let Ok(peer) = EndpointId::from_str(phone) {
            self.calls.lock().await.remove(&peer);
        }
    }

    /// One hub output; `false` = a chat message the phone did not get.
    pub async fn send(&self, out: Output) -> bool {
        let Output::Send { to, channel, bytes } = out;
        let Ok(peer) = EndpointId::from_str(&to) else {
            log::warn!("arc: bad peer id {to}");
            return true;
        };
        match channel {
            Channel::Chat => {
                if let Err(e) = self.node.send_chat(peer, bytes).await {
                    log::debug!("arc: chat to {to}: {e}");
                    return false;
                }
            }
            Channel::Call => {
                let mut calls = self.calls.lock().await;
                let slot = calls.entry(peer).or_default();
                if let (Some(id), true) = (slot.id, slot.accepted) {
                    if self.node.send_frame(id, &bytes).await.is_ok() {
                        return true;
                    }
                    *slot = CallSlot::default();
                }
                if slot.pending.len() == MAX_PENDING_FRAMES {
                    slot.pending.pop_front();
                }
                slot.pending.push_back(bytes);
                if !slot.ringing {
                    slot.ringing = true;
                    match self.node.start_call(peer).await {
                        Ok(id) => slot.id = Some(id),
                        Err(e) => {
                            slot.ringing = false;
                            log::debug!("arc: call {to}: {e}");
                        }
                    }
                }
            }
        }
        true
    }
}
