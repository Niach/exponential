//! The worker's eNet side: this runner's node in the user's registry space
//! (`RegistryNode::join`: the access list follows the user's devices, so
//! only the user's phones reach it), the phones' relay envelopes in and the
//! hub's messages out.
//!
//! #ARC-128: speech goes out on `chat` like everything else. On the `call`
//! channel's datagrams it got lost or overtook itself, and neither the phone
//! nor the ARC puts it back in order. The mic's sound still comes in on the
//! call, which the phone rings.

use std::collections::{HashMap, HashSet};
use std::str::FromStr;
use std::sync::atomic::AtomicUsize;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use arc_proto::noise::HandshakePayload;
use device_registry::{Caps, Change, DeviceKind, Registry, RegistryNode};
use enet_core::{CallId, ChatMessage, EndpointId, Event, Node, PathKind};

use crate::hub::Input;
use crate::outbox::Went;
use crate::session::{ArcStanding, Trust};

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

    fn arc(&self, arc: &[u8; 32]) -> ArcStanding {
        self.0.with(|r| arc_standing(r, arc))
    }

    fn path(&self, endpoint: &str) -> Option<&'static str> {
        let id = EndpointId::from_str(endpoint).ok()?;
        self.0.node().path_kind(&id).map(|path| match path {
            PathKind::Direct => "direct",
            PathKind::IrohRelay => "relay",
        })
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

    fn arc(&self, arc: &[u8; 32]) -> ArcStanding {
        arc_standing(&self.0, arc)
    }
}

/// What `registry` says of the ARC with ed25519 key `arc`.
pub fn arc_standing(registry: &Registry, arc: &[u8; 32]) -> ArcStanding {
    if registry.is_revoked(arc) {
        return ArcStanding::Removed;
    }
    match registry.check(arc, Caps::REMOTE, device_registry::net::now_secs()) {
        Ok(cert) if cert.kind == DeviceKind::Remote => ArcStanding::Mine,
        _ => ArcStanding::Unknown,
    }
}

/// A current, unrevoked device of the user's, certified as a phone.
fn is_phone(registry: &Registry, endpoint: &str) -> bool {
    let Ok(id) = EndpointId::from_str(endpoint) else { return false };
    let cert = registry.check(id.as_bytes(), Caps::NONE, device_registry::net::now_secs());
    cert.is_ok_and(|cert| cert.kind == DeviceKind::Phone)
}

/// How long a phone may take to hand over its device list. When it comes back,
/// the ARC waits 3 s for its `pong`.
const LIST_WAIT: Duration = Duration::from_secs(2);

/// The phones' device lists. What changed while a phone was away, or before
/// this program started, must count before anything it sends (amendments 27):
/// its list comes first. Again when the phone says that it changed
/// (amendments 38); that holds nothing up.
#[derive(Default)]
struct Lists {
    /// The phones connected whose list was asked for since.
    here: HashSet<EndpointId>,
    /// One at a time per phone.
    running: HashMap<EndpointId, Fetch>,
    fetches: u64,
}

struct Fetch {
    number: u64,
    /// What the phone sent meanwhile; `None` = nothing waits for the list.
    held: Option<Vec<Vec<u8>>>,
    /// The list changed meanwhile: once more.
    again: bool,
}

/// `devices.changed`: the phone's device list changed.
fn list_changed(bytes: &[u8]) -> bool {
    use arc_proto::sealed::{Command, Sealed};
    use arc_proto::voice_wire::{decode, is_voice};
    bytes.len() < 64 && is_voice(bytes) && matches!(decode(bytes), Ok(Sealed::Command(Command::DevicesChanged)))
}

/// The node, its registry space and each phone's call (its mic).
pub struct Net {
    node: Arc<Node>,
    registry: Arc<RegistryNode>,
    calls: Mutex<HashMap<EndpointId, CallId>>,
    lists: Mutex<Lists>,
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
            lists: Default::default(),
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
                let old = self.calls.lock().expect("calls lock").insert(from, call);
                if let Some(old) = old.filter(|old| *old != call) {
                    let _ = self.node.hang_up(old);
                }
                if let Err(e) = self.node.accept_call(call).await {
                    log::debug!("arc: call from {from}: {e}");
                }
            }
            Event::CallFrame { call, data, .. } => {
                if let Some(from) = self.node.call_peer(call) {
                    self.relay(from, data, hub);
                }
            }
            Event::CallEnded { call, .. } => {
                self.calls.lock().expect("calls lock").retain(|_, id| *id != call);
            }
            Event::PeerDisconnected { peer } => {
                {
                    let mut l = self.lists.lock().expect("lists lock");
                    l.running.remove(&peer);
                    l.here.remove(&peer);
                }
                let _ = hub.send(Input::PeerGone { from: peer.to_string() });
            }
            _ => {}
        }
    }

    /// `from`'s message to the hub. A phone's first ones since it connected
    /// wait for its device list.
    fn relay(self: &Arc<Self>, from: EndpointId, bytes: Vec<u8>, hub: &flume::Sender<Input>) {
        let to_hub = |bytes| {
            let _ = hub.send(Input::Relay { from: from.to_string(), bytes });
        };
        let changed = list_changed(&bytes);
        let mut l = self.lists.lock().expect("lists lock");
        if let Some(f) = l.running.get_mut(&from) {
            f.again |= changed;
            return match &mut f.held {
                Some(held) => held.push(bytes),
                None => to_hub(bytes),
            };
        }
        let first = !l.here.contains(&from);
        if !(first || changed) || !self.registry.with(|r| is_phone(r, &from.to_string())) {
            return to_hub(bytes);
        }
        l.here.insert(from);
        l.fetches += 1;
        let number = l.fetches;
        let held = match first {
            true => Some(vec![bytes]),
            false => {
                to_hub(bytes);
                None
            }
        };
        l.running.insert(from, Fetch { number, held, again: false });
        drop(l);
        let (net, hub) = (self.clone(), hub.clone());
        tokio::spawn(async move {
            loop {
                let got = net.fetch_list(from).await;
                if got {
                    // Also when the phone left meanwhile: the list counts.
                    let _ = hub.send(Input::DevicesChanged);
                }
                // Under the lock: nothing newer overtakes what was held.
                let mut l = net.lists.lock().expect("lists lock");
                let Some(f) = l.running.get_mut(&from).filter(|f| f.number == number) else {
                    return; // it left again
                };
                let (held, again) = (f.held.take(), std::mem::take(&mut f.again));
                match (got, &held) {
                    (true, _) => {}
                    (false, Some(_)) => {
                        let _ = hub.send(Input::Unchecked { from: from.to_string() });
                    }
                    // Its next message asks again.
                    (false, None) => {
                        l.here.remove(&from);
                    }
                }
                for bytes in held.into_iter().flatten() {
                    let _ = hub.send(Input::Relay { from: from.to_string(), bytes });
                }
                if !again {
                    l.running.remove(&from);
                    return;
                }
            }
        });
    }

    /// Takes over the device list of `phone`; whether it gave one in time.
    pub async fn fetch_list(&self, phone: EndpointId) -> bool {
        let sync = self.node.sync_space(self.registry.space(), phone);
        match tokio::time::timeout(LIST_WAIT, sync).await {
            // None at all: the phone holds no list (it did not join).
            Ok(Ok(synced)) if synced.received > 0 => {
                self.registry.ingest().await;
                true
            }
            failed => {
                log::info!("arc: no device list from a phone: {failed:?}");
                false
            }
        }
    }

    /// The hub's messages to one phone, in order; `arrived` counts them.
    pub async fn send(&self, to: &str, run: &[ChatMessage], arrived: &AtomicUsize) -> Went {
        let Ok(peer) = EndpointId::from_str(to) else {
            log::warn!("arc: bad peer id {to}");
            return Went::Nowhere;
        };
        match self.node.send_chat_run(peer, run, arrived).await {
            Ok(true) => Went::All,
            Ok(false) => Went::Cut,
            Err(e) => {
                log::debug!("arc: chat to {to}: {e}");
                Went::Nowhere
            }
        }
    }
}
