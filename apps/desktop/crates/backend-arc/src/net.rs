//! The worker's eNet side: this runner's node in the user's registry space
//! (`RegistryNode::join`: the access list follows the user's devices, so
//! only the user's phones reach it), the phones' relay envelopes in and the
//! hub's messages out (`chat` for everything but SEALED_AUDIO, which rides
//! the `call` channel's datagrams).

use std::collections::{HashMap, VecDeque};
use std::str::FromStr;
use std::sync::Arc;

use arc_proto::noise::HandshakePayload;
use arc_proto::relay::Channel;
use device_registry::{Caps, DeviceKind, Registry, RegistryNode};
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

/// The node, its registry space and one call per phone.
pub struct Net {
    node: Arc<Node>,
    registry: Arc<RegistryNode>,
    calls: Mutex<HashMap<EndpointId, CallSlot>>,
}

impl Net {
    /// Joins the user's space with `registry` and pumps the node's events
    /// into `hub` (the registry's records into the registry).
    pub async fn start(
        node: Arc<Node>,
        registry: device_registry::Registry,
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
            if let Some(Err(err)) = self.registry.handle(&e).await {
                log::debug!("arc: registry record: {err}");
            }
            return;
        }
        match e {
            Event::Chat { from, message } => {
                let _ = hub.send(Input::Relay {
                    from: from.to_string(),
                    bytes: message.body,
                });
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
                    let _ = hub.send(Input::Relay {
                        from: from.to_string(),
                        bytes: data,
                    });
                }
            }
            Event::CallEnded { call, .. } => {
                self.calls.lock().await.retain(|_, s| s.id != Some(call));
            }
            Event::PeerDisconnected { peer } => {
                let _ = hub.send(Input::PeerGone { from: peer.to_string() });
            }
            _ => {}
        }
    }

    async fn flush(&self, slot: &mut CallSlot) {
        let Some(id) = slot.id else { return };
        while let Some(f) = slot.pending.pop_front() {
            if self.node.send_frame(id, &f).await.is_err() {
                break;
            }
        }
    }

    /// One hub output.
    pub async fn send(&self, out: Output) {
        let Output::Send { to, channel, bytes } = out;
        let Ok(peer) = EndpointId::from_str(&to) else {
            return log::warn!("arc: bad peer id {to}");
        };
        match channel {
            Channel::Chat => {
                if let Err(e) = self.node.send_chat(peer, bytes).await {
                    log::debug!("arc: chat to {to}: {e}");
                }
            }
            Channel::Call => {
                let mut calls = self.calls.lock().await;
                let slot = calls.entry(peer).or_default();
                if let (Some(id), true) = (slot.id, slot.accepted) {
                    if self.node.send_frame(id, &bytes).await.is_ok() {
                        return;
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
    }
}
