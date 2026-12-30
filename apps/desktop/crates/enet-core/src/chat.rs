//! Chat: reliable, ordered, acknowledged messages to one peer.
//!
//! Wire (`exp/enet/chat/1`): the sender keeps ONE bidirectional stream per
//! peer and writes frames `[u32 BE len][id:16][timestamp_ms: u64 BE][body]`;
//! the receiver answers every frame with its 16-byte id once the message is
//! queued as an [`crate::Event::Chat`]. One stream = in-order delivery; the
//! ack = the sender knows it arrived. Sends to one peer are serialized.
//!
//! EXP-1475: a peer that dials us afresh has lost its own link to us, most
//! likely because it restarted under the same identity (a reloaded browser
//! tab). Our cached link to it is then dead without a close, so it is closed
//! on that dial and the next send reconnects instead of waiting out the ack.
//!
//! EXP-1531: only a peer that dials us AGAIN counts (it already had a live
//! inbound link to us, so it lost its own): a peer's FIRST dial is its first
//! message our way, and steer talks both ways on two links. Closing our link
//! on every first dial made alternating directions reconnect on each turn
//! (a ping-pong that also re-sent messages caught mid-ack).
//!
//! #ARC-128: [`send_run`] writes several messages at once and then reads their
//! acks, on the same stream: one round trip for all of them, so speech keeps
//! its order on a slow path. The receiver answers frame by frame either way.
//!
//! ARC-88: what was sent when a link died may have arrived without its ack.
//! [`send`] sends it once more with the same id, and so does a caller of
//! [`send_run`] that passes the rest of its messages again. The receiver keeps
//! the last ids per peer: a repeat is acked and not handed on again. An app
//! that makes a new message of it gets a new id, and it arrives twice.

use std::{
    collections::{HashMap, VecDeque},
    sync::{
        atomic::{AtomicUsize, Ordering},
        Arc, Mutex,
    },
};

use iroh::{
    endpoint::{Connection, RecvStream, SendStream, WeakConnectionHandle},
    protocol::{AcceptError, ProtocolHandler},
    EndpointId,
};

use crate::{
    error::{NetError, Result},
    event::Event,
    node::{classify, refusal, Shared},
    util::{now_ms, random_bytes, read_frame, write_frame, Reader},
};

pub const CHAT_ALPN: &[u8] = b"exp/enet/chat/1";
/// The largest chat body (bigger payloads go through blobs).
pub const MAX_CHAT_MESSAGE: usize = 1024 * 1024;
/// The most messages [`send_run`] takes at once.
pub const MAX_CHAT_RUN: usize = 64;
const ACK_TIMEOUT_SECS: u64 = 20;

/// One chat message: opaque bytes (the app's encoding), a random id and the
/// sender's wall-clock timestamp.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChatMessage {
    pub id: [u8; 16],
    pub timestamp_ms: u64,
    pub body: Vec<u8>,
}

impl ChatMessage {
    /// A message to send, with an id of its own.
    pub fn new(body: Vec<u8>) -> Self {
        Self { id: random_bytes::<16>(), timestamp_ms: now_ms(), body }
    }
    fn encode(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(24 + self.body.len());
        out.extend_from_slice(&self.id);
        out.extend_from_slice(&self.timestamp_ms.to_be_bytes());
        out.extend_from_slice(&self.body);
        out
    }
    fn decode(buf: &[u8]) -> Result<Self> {
        let mut r = Reader::new(buf);
        let id = r.array::<16>()?;
        let timestamp_ms = r.u64()?;
        Ok(Self { id, timestamp_ms, body: r.rest().to_vec() })
    }
}

struct Link {
    _conn: Connection,
    send: SendStream,
    recv: RecvStream,
}

type Slot = Arc<tokio::sync::Mutex<Option<Link>>>;

#[derive(Default)]
pub(crate) struct ChatState {
    links: Mutex<HashMap<EndpointId, Slot>>,
    /// The connection under each peer's cached link, reachable while a send
    /// holds the slot (the slot's lock can be held for a whole ack wait).
    dialed: Mutex<HashMap<EndpointId, WeakConnectionHandle>>,
    /// The connections each peer dialed us on (its own outbound links).
    accepted: Mutex<HashMap<EndpointId, Vec<WeakConnectionHandle>>>,
    /// The ids of the last messages each peer sent us.
    received: Mutex<HashMap<EndpointId, VecDeque<[u8; 16]>>>,
}

/// How many ids are kept per peer. A peer's sends run one after the other, so
/// a repeat is at most a run ([`MAX_CHAT_RUN`]) and what was sent before it
/// went again behind.
const RECEIVED_KEPT: usize = 4 * MAX_CHAT_RUN;

/// The close code of a link dropped because the peer dialed us afresh.
const PEER_REDIALED_CODE: u32 = 0;

impl ChatState {
    /// The id of the connection our cached link to `peer` runs on.
    pub(crate) fn dialed_id(&self, peer: &EndpointId) -> Option<usize> {
        let dialed = self.dialed.lock().expect("chat lock");
        let conn = dialed.get(peer)?.upgrade()?;
        conn.close_reason().is_none().then(|| conn.stable_id())
    }

    fn slot(&self, peer: EndpointId) -> Slot {
        self.links.lock().expect("chat lock").entry(peer).or_default().clone()
    }

    /// Records `conn` (dialed by its peer) and returns the peer's OTHER open
    /// inbound links: non-empty = this dial replaces a link it lost.
    fn accepted(&self, conn: &Connection) -> Vec<Connection> {
        let mut accepted = self.accepted.lock().expect("chat lock");
        let list = accepted.entry(conn.remote_id()).or_default();
        list.retain(|weak| weak.upgrade().is_some_and(|c| c.close_reason().is_none()));
        let stale = list.iter().filter_map(|weak| weak.upgrade()).filter(|c| c.stable_id() != conn.stable_id()).collect();
        list.clear();
        list.push(conn.weak_handle());
        stale
    }

    /// Runs `hand_on` unless `id` already came from `peer`. Under the lock, so
    /// a repeat is acked (and the peer's next message comes) only after it.
    fn once(&self, peer: EndpointId, id: [u8; 16], hand_on: impl FnOnce()) {
        let mut received = self.received.lock().expect("chat lock");
        let ids = received.entry(peer).or_default();
        if ids.contains(&id) {
            return;
        }
        if ids.len() == RECEIVED_KEPT {
            ids.pop_front();
        }
        ids.push_back(id);
        hand_on();
    }

    /// The peer dialed us again: close our link to it, a send waiting on it
    /// fails at once and reconnects. EXP-1484: its lost inbound links close
    /// too: a dead one keeps the dead node's direct path in use, and our
    /// redial would handshake to that path instead of the peer's new one.
    fn peer_redialed(&self, peer: &EndpointId, stale: Vec<Connection>) {
        let dialed = self.dialed.lock().expect("chat lock").remove(peer);
        for conn in dialed.and_then(|weak| weak.upgrade()).into_iter().chain(stale) {
            conn.close(PEER_REDIALED_CODE.into(), b"peer redialed");
        }
    }
}

/// The carrier under a peer's chat link (P2P analytics, `steer-enet.json`
/// `connStats.paths`): a direct IP path or one through an iroh relay.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChatPath {
    Direct,
    Relay,
}

impl ChatState {
    /// The selected path of our cached link to `peer`; `None` = no live link.
    pub(crate) fn path(&self, peer: &EndpointId) -> Option<ChatPath> {
        let conn = self.dialed.lock().expect("chat lock").get(peer)?.upgrade()?;
        let paths = conn.paths();
        let selected = paths.iter().find(|path| path.is_selected())?;
        Some(if selected.is_relay() { ChatPath::Relay } else { ChatPath::Direct })
    }
}

pub(crate) async fn send(shared: &Shared, peer: EndpointId, body: Vec<u8>) -> Result<ChatMessage> {
    if body.len() > MAX_CHAT_MESSAGE {
        return Err(NetError::Invalid(format!("chat message over {MAX_CHAT_MESSAGE} bytes; use a blob")));
    }
    let msg = ChatMessage::new(body);
    let frame = msg.encode();
    let slot = shared.chat.slot(peer);
    let mut link = slot.lock().await;
    // A cached stream may be dead (peer restarted, network change): one retry
    // on a fresh connection.
    for attempt in 0..2 {
        // Out of the slot while in flight: a send cancelled mid-exchange (a
        // caller's timeout) drops the link instead of leaving it cached.
        // EXP-1531: a link whose connection already closed (idle timeout,
        // peer hung up) is skipped without spending the retry on it.
        let mut l = match link.take().filter(|l| l._conn.close_reason().is_none()) {
            Some(l) => l,
            None => dial(shared, peer).await?,
        };
        match exchange(&mut l, &frame, &msg.id).await {
            Ok(()) => {
                *link = Some(l);
                return Ok(msg);
            }
            Err(e) => {
                if let Some(refused) = refusal(&l._conn) {
                    return Err(refused);
                }
                if attempt == 1 {
                    return Err(e);
                }
            }
        }
    }
    unreachable!()
}

/// Sends `run` in this order, all written before the first ack is read.
/// `arrived` counts the acks as they come, so a caller that stops waiting
/// still knows which got there. `Ok(false)` = the link broke on the way: the
/// rest may go again, on the new link the next send dials; the same messages,
/// so that one whose ack was lost isn't handed on twice. `Err` = there is no
/// way to the peer right now.
pub(crate) async fn send_run(shared: &Shared, peer: EndpointId, run: &[ChatMessage], arrived: &AtomicUsize) -> Result<bool> {
    if run.len() > MAX_CHAT_RUN {
        return Err(NetError::Invalid(format!("over {MAX_CHAT_RUN} chat messages in one run")));
    }
    let mut frames = Vec::with_capacity(run.iter().map(|m| m.body.len() + 28).sum());
    for msg in run {
        if msg.body.len() > MAX_CHAT_MESSAGE {
            return Err(NetError::Invalid(format!("chat message over {MAX_CHAT_MESSAGE} bytes; use a blob")));
        }
        let frame = msg.encode();
        frames.extend_from_slice(&(frame.len() as u32).to_be_bytes());
        frames.extend_from_slice(&frame);
    }
    let slot = shared.chat.slot(peer);
    let mut link = slot.lock().await;
    // Out of the slot while in flight, as in [`send`].
    let mut l = match link.take().filter(|l| l._conn.close_reason().is_none()) {
        Some(l) => l,
        None => dial(shared, peer).await?,
    };
    let sent = async {
        l.send.write_all(&frames).await.map_err(crate::error::transport)?;
        for msg in run {
            read_ack(&mut l, &msg.id).await?;
            arrived.fetch_add(1, Ordering::SeqCst);
        }
        Ok::<_, NetError>(())
    }
    .await;
    match sent {
        Ok(()) => {
            *link = Some(l);
            Ok(true)
        }
        Err(_) => refusal(&l._conn).map_or(Ok(false), Err),
    }
}

/// A fresh link to `peer`.
async fn dial(shared: &Shared, peer: EndpointId) -> Result<Link> {
    let conn = shared.connect(peer, CHAT_ALPN).await?;
    let (send, recv) = match conn.open_bi().await {
        Ok(s) => s,
        Err(e) => return Err(classify(&conn, crate::error::transport(e))),
    };
    shared.chat.dialed.lock().expect("chat lock").insert(peer, conn.weak_handle());
    Ok(Link { _conn: conn, send, recv })
}

async fn exchange(link: &mut Link, frame: &[u8], id: &[u8; 16]) -> Result<()> {
    write_frame(&mut link.send, frame).await?;
    read_ack(link, id).await
}

async fn read_ack(link: &mut Link, id: &[u8; 16]) -> Result<()> {
    let mut ack = [0u8; 16];
    n0_future::time::timeout(std::time::Duration::from_secs(ACK_TIMEOUT_SECS), link.recv.read_exact(&mut ack))
        .await
        .map_err(|_| NetError::Timeout("chat ack".into()))?
        .map_err(crate::error::transport)?;
    if &ack != id {
        return Err(NetError::Transport("chat ack out of order".into()));
    }
    Ok(())
}

#[derive(Debug, Clone)]
pub(crate) struct ChatProtocol {
    pub(crate) shared: std::sync::Weak<Shared>,
}

impl ProtocolHandler for ChatProtocol {
    async fn accept(&self, conn: Connection) -> Result<(), AcceptError> {
        let from = conn.remote_id();
        let mut first = true;
        loop {
            let (mut send, mut recv) = match conn.accept_bi().await {
                Ok(s) => s,
                Err(_) => return Ok(()), // connection closed
            };
            // Only a connection that is used replaces the others: of two dials
            // (ARC-88) the peer drops one, and that may be the later one here.
            if std::mem::take(&mut first) {
                if let Some(shared) = self.shared.upgrade() {
                    let stale = shared.chat.accepted(&conn);
                    if !stale.is_empty() {
                        shared.chat.peer_redialed(&from, stale);
                    }
                }
            }
            let shared = self.shared.clone();
            n0_future::task::spawn(async move {
                while let Ok(Some(frame)) = read_frame(&mut recv, MAX_CHAT_MESSAGE + 24).await {
                    let Ok(message) = ChatMessage::decode(&frame) else { break };
                    let id = message.id;
                    let Some(shared) = shared.upgrade() else { break };
                    shared.chat.once(from, id, || shared.emit(Event::Chat { from, message }));
                    drop(shared);
                    if send.write_all(&id).await.is_err() {
                        break;
                    }
                }
            });
        }
    }
}
