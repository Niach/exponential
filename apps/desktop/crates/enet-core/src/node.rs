use std::sync::{Arc, Mutex};

use iroh::{
    address_lookup::MemoryLookup,
    endpoint::{presets, AfterHandshakeOutcome, Connection, EndpointHooks, QuicTransportConfig, Side},
    protocol::Router,
    Endpoint, EndpointAddr, EndpointId, RelayMode,
};
use iroh_blobs::{api::Store, BlobsProtocol};
use iroh_gossip::Gossip;
use tokio::sync::mpsc;

use crate::{
    access::Access,
    blobs::{self, BlobRef},
    call::{self, CallId, CallProtocol, CALL_ALPN},
    chat::{self, ChatMessage, ChatProtocol, CHAT_ALPN},
    config::NetConfig,
    error::{NetError, Result},
    event::Event,
    identity::Identity,
    links::{Links, PathKind},
    records::{self, Record, SpaceId, SyncProtocol, GOSSIP_ALPN, GOSSIP_MAX_MESSAGE, RECORDS_SYNC_ALPN},
    ticket::Ticket,
};

/// State shared by the node handle and its protocol handlers.
pub(crate) struct Shared {
    pub(crate) identity: Identity,
    pub(crate) endpoint: Endpoint,
    pub(crate) lookup: MemoryLookup,
    pub(crate) relays: Vec<iroh::RelayUrl>,
    pub(crate) store: Store,
    pub(crate) gossip: Gossip,
    pub(crate) chat: chat::ChatState,
    pub(crate) calls: call::CallState,
    pub(crate) records: records::RecordsState,
    pub(crate) links: Links,
    access: Access,
    #[cfg(all(feature = "xfer", not(wasm_browser)))]
    pub(crate) xfer: crate::xfer::XferState,
    events: mpsc::UnboundedSender<Event>,
}

impl Shared {
    pub(crate) fn emit(&self, event: Event) {
        let _ = self.events.send(event);
    }

    pub(crate) fn add_peer(&self, addr: EndpointAddr) {
        if !addr.is_empty() {
            self.lookup.add_endpoint_info(addr);
        }
    }

    pub(crate) async fn connect(&self, peer: EndpointId, alpn: &[u8]) -> Result<Connection> {
        if peer == self.endpoint.id() {
            return Err(NetError::Invalid("cannot connect to self".into()));
        }
        if self.access.is_cut_off(&peer) {
            return Err(NetError::Refused(format!("{} was cut off", peer.fmt_short())));
        }
        self.dial(peer, alpn).await.map_err(|e| {
            let reason = e.to_string();
            let refused = format!("{e:?}").contains("NOT_ALLOWED") || reason.contains("not allowed");
            if refused {
                NetError::Refused(reason)
            } else {
                NetError::Connect { peer: peer.to_string(), reason }
            }
        })
    }

    /// ARC-88: a handshake the peer answers on a direct path we hear nothing
    /// on never ends, whatever else is tried in it. A second one, begun after
    /// [`SECOND_DIAL`], goes over the relay alone (`vendor/iroh/PATCHES.md`).
    async fn dial(&self, peer: EndpointId, alpn: &[u8]) -> std::result::Result<Connection, iroh::endpoint::ConnectError> {
        let mut first = std::pin::pin!(self.endpoint.connect(peer, alpn));
        if let Ok(done) = n0_future::time::timeout(SECOND_DIAL, &mut first).await {
            return done;
        }
        let second = async {
            match self.endpoint.connect(peer, alpn).await {
                Ok(conn) => Ok(conn),
                // What went wrong is the first one's to tell; it always ends.
                Err(_) => std::future::pending().await,
            }
        };
        n0_future::future::or(first, second).await
    }

    pub(crate) fn ticket(&self) -> Ticket {
        let mut t = Ticket::from_addr(&self.endpoint.addr());
        #[cfg(not(wasm_browser))]
        for a in self.endpoint.bound_sockets() {
            if !a.ip().is_unspecified() && !t.addrs.contains(&a) {
                t.addrs.push(a);
            }
        }
        if t.relays.is_empty() {
            t.relays = self.relays.clone();
        }
        t
    }
}

/// Refuses incoming connections the [`Access`] policy does not allow. Runs
/// after the TLS handshake, so the remote id is authenticated.
#[derive(Debug)]
struct AccessHook {
    access: Access,
    links: Links,
    events: mpsc::UnboundedSender<Event>,
}

/// ARC-88: iroh keeps to the relay from 2 s to 5 s into a dial, then every
/// other 3 s: one of two dials this far apart begins there.
const SECOND_DIAL: std::time::Duration = std::time::Duration::from_secs(3);

/// EXP-1531: how often an idle connection proves it is alive (iroh's default
/// is 5 s)...
pub const KEEP_ALIVE: std::time::Duration = std::time::Duration::from_secs(2);
/// ...and how long without a packet before it counts as dead (QUIC's default
/// is 30 s, during which a send into a vanished peer waited out its ack and
/// the viewer its stale timer). The peers negotiate the smaller of the two
/// sides' values, so an older install gets the fast detection too.
pub const IDLE_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(10);

/// ARC-88: how long a direct path may stay silent before the relay takes over
/// (iroh's default is 15 s, longer than [`IDLE_TIMEOUT`]). The peer may not
/// notice: what we send can still reach it. A phone that asks gives up after
/// 8 s, so this plus a round trip over the relay must be shorter.
pub const PATH_IDLE_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(6);

fn transport_config() -> QuicTransportConfig {
    QuicTransportConfig::builder()
        .default_path_keep_alive_interval(KEEP_ALIVE)
        .default_path_max_idle_timeout(PATH_IDLE_TIMEOUT)
        .keep_alive_interval(KEEP_ALIVE)
        .max_idle_timeout(Some(IDLE_TIMEOUT.try_into().expect("idle timeout in range")))
        .build()
}

/// The QUIC application error code an access refusal closes with.
pub(crate) const NOT_ALLOWED_CODE: u32 = 403;

/// `Some(Refused)` when the peer closed `conn` because its access policy
/// does not let us in (the dial itself succeeds: the refusal comes right
/// after the handshake).
pub(crate) fn refusal(conn: &Connection) -> Option<NetError> {
    match conn.close_reason()? {
        iroh::endpoint::ConnectionError::ApplicationClosed(c) if c.error_code == NOT_ALLOWED_CODE.into() => {
            Some(NetError::Refused(format!("{} does not allow this node", conn.remote_id().fmt_short())))
        }
        _ => None,
    }
}

/// `map_err` adapter: a transport failure on `conn`, or `Refused`.
pub(crate) fn on_conn<E: std::fmt::Display>(conn: &Connection) -> impl Fn(E) -> NetError + '_ {
    move |e| classify(conn, crate::error::transport(e))
}

/// Maps a failure on `conn` to `Refused` when the peer refused us.
pub(crate) fn classify(conn: &Connection, err: NetError) -> NetError {
    refusal(conn).unwrap_or(err)
}

impl EndpointHooks for AccessHook {
    async fn after_handshake<'a>(&'a self, conn: &'a Connection) -> AfterHandshakeOutcome {
        if matches!(conn.side(), Side::Server) {
            let peer = conn.remote_id();
            if !self.access.is_allowed(&peer, conn.alpn()) {
                let _ = self.events.send(Event::PeerRefused { peer, alpn: conn.alpn().to_vec() });
                return AfterHandshakeOutcome::Reject { error_code: NOT_ALLOWED_CODE.into(), reason: b"not allowed".to_vec() };
            }
            self.access.admitted(conn);
        }
        self.links.track(conn, self.events.clone());
        // Refused while this handshake ran: closing the peer's links missed it.
        let peer = conn.remote_id();
        let refused = match conn.side() {
            Side::Client => self.access.is_cut_off(&peer),
            Side::Server => !self.access.is_allowed(&peer, conn.alpn()),
        };
        if refused {
            return AfterHandshakeOutcome::Reject { error_code: NOT_ALLOWED_CODE.into(), reason: b"not allowed".to_vec() };
        }
        AfterHandshakeOutcome::Accept
    }
}

/// One eNet node: an iroh endpoint + router serving chat, blobs, records
/// (gossip + sync) and calls. Cheap to share behind an `Arc`; every method
/// takes `&self`.
pub struct Node {
    shared: Arc<Shared>,
    router: Router,
    access: Access,
    events: Mutex<Option<mpsc::UnboundedReceiver<Event>>>,
}

impl std::fmt::Debug for Node {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Node({})", self.endpoint_id().fmt_short())
    }
}

impl Node {
    /// Binds the endpoint and starts serving. Needs a tokio runtime on
    /// native hosts (the browser runs on the JS event loop).
    pub async fn start(config: NetConfig, identity: Identity) -> Result<Node> {
        let relay_mode = config.relay_mode()?;
        let relays: Vec<iroh::RelayUrl> = match &relay_mode {
            RelayMode::Custom(map) => map.urls(),
            _ => Vec::new(),
        };
        #[cfg(wasm_browser)]
        if relays.is_empty() {
            return Err(NetError::Invalid("browsers need a relay".into()));
        }
        if relays.is_empty() && config.relay_only {
            return Err(NetError::Invalid("only through a relay, and none is set".into()));
        }
        let access = Access::default();
        access.set_open(config.allow_all);
        for p in &config.allowed_peers {
            access.allow(*p);
        }
        let (tx, rx) = mpsc::unbounded_channel();
        let lookup = MemoryLookup::new();
        let links = Links::default();
        #[allow(unused_mut)]
        let mut builder = Endpoint::builder(presets::Minimal)
            .secret_key(identity.secret_key().clone())
            .relay_mode(relay_mode)
            .address_lookup(lookup.clone())
            .transport_config(transport_config())
            .hooks(AccessHook { access: access.clone(), links: links.clone(), events: tx.clone() });
        #[cfg(not(wasm_browser))]
        if let Some(addr) = config.bind_addr {
            builder = builder.bind_addr(addr).map_err(|e| NetError::Bind(e.to_string()))?;
        }
        #[cfg(not(wasm_browser))]
        if config.relay_only {
            // No router is asked for a port either: that searches the network.
            builder = builder.clear_ip_transports().portmapper_config(iroh::endpoint::PortmapperConfig::Disabled);
        }
        let endpoint = builder.bind().await.map_err(|e| NetError::Bind(e.to_string()))?;
        let store = blobs::open_store(&config).await?;
        let gossip = Gossip::builder().max_message_size(GOSSIP_MAX_MESSAGE).alpn(GOSSIP_ALPN).spawn(endpoint.clone());
        let shared = Arc::new(Shared {
            identity,
            endpoint: endpoint.clone(),
            lookup,
            relays,
            store: store.clone(),
            gossip: gossip.clone(),
            chat: Default::default(),
            calls: Default::default(),
            records: Default::default(),
            links,
            access: access.clone(),
            #[cfg(all(feature = "xfer", not(wasm_browser)))]
            xfer: Default::default(),
            events: tx,
        });
        let weak = Arc::downgrade(&shared);
        let builder = Router::builder(endpoint);
        // #FEED-295: files between one person's own installs.
        #[cfg(all(feature = "xfer", not(wasm_browser)))]
        let builder = builder.accept(crate::xfer::XFER_ALPN, crate::xfer::XferProtocol { shared: weak.clone() });
        let router = builder
            .accept(CHAT_ALPN, ChatProtocol { shared: weak.clone() })
            .accept(CALL_ALPN, CallProtocol { shared: weak.clone() })
            .accept(GOSSIP_ALPN, gossip)
            .accept(RECORDS_SYNC_ALPN, SyncProtocol { shared: weak })
            .accept(iroh_blobs::ALPN, BlobsProtocol::new(&store, None))
            .spawn();
        Ok(Node { shared, router, access, events: Mutex::new(Some(rx)) })
    }

    // --- identity, addressing, access ---------------------------------

    pub fn endpoint_id(&self) -> EndpointId {
        self.shared.endpoint.id()
    }
    pub fn identity(&self) -> &Identity {
        &self.shared.identity
    }
    /// The underlying iroh endpoint (escape hatch; prefer the channels).
    pub fn endpoint(&self) -> &Endpoint {
        &self.shared.endpoint
    }
    /// The node's current address card (home relay + direct addresses).
    pub fn ticket(&self) -> Ticket {
        self.shared.ticket()
    }
    /// Waits until the node is reachable through its home relay (no-op
    /// without relays). Times out after `timeout`.
    pub async fn online(&self, timeout: std::time::Duration) -> Result<()> {
        if self.shared.relays.is_empty() {
            return Ok(());
        }
        n0_future::time::timeout(timeout, self.shared.endpoint.online())
            .await
            .map_err(|_| NetError::Timeout("relay connection".into()))
    }
    pub fn access(&self) -> &Access {
        &self.access
    }
    /// Teaches the node how to reach a peer (from a ticket, a QR code, the
    /// app's contact list). Does not allow the peer in: see [`Node::access`].
    pub fn add_peer(&self, addr: EndpointAddr) {
        self.shared.add_peer(addr)
    }
    pub fn add_ticket(&self, ticket: &Ticket) {
        self.shared.add_peer(ticket.to_addr())
    }
    /// The event stream (taken once; later calls return `None`).
    pub fn events(&self) -> Option<mpsc::UnboundedReceiver<Event>> {
        self.events.lock().expect("events lock").take()
    }

    // --- links (EXP-1531) ---------------------------------------------

    /// Whether any connection to `peer` is open right now.
    pub fn is_connected(&self, peer: &EndpointId) -> bool {
        self.shared.links.connected(peer)
    }
    /// The path `peer` is reached on right now (direct beats relayed);
    /// `None` = no open connection.
    pub fn path_kind(&self, peer: &EndpointId) -> Option<PathKind> {
        self.shared.links.path(peer)
    }
    /// Closes every connection to `peer`, both directions (the peer sees
    /// them close; `PeerDisconnected` follows here). The next send dials
    /// afresh. Returns how many were open.
    pub fn disconnect(&self, peer: &EndpointId) -> usize {
        self.shared.links.close(peer)
    }
    /// `peer` may no longer reach this node, nor be dialed by it, until it is
    /// allowed again: every connection closes, and a send that is waiting on
    /// one fails instead of dialing afresh ([`Access::revoke`] alone leaves
    /// this node's own connections to the peer open).
    pub fn cut_off(&self, peer: &EndpointId) {
        self.access.cut_off(peer);
        self.shared.links.close(peer);
    }
    /// The app came back (foreground, network up, wake from sleep): tells
    /// iroh to re-probe its network and migrate its paths (Android reports
    /// no network change to native code; a suspended iOS app misses it).
    /// Connections that died while suspended close on their idle timeout
    /// and raise `PeerDisconnected`.
    pub async fn network_change(&self) {
        self.shared.endpoint.network_change().await;
    }

    /// Diagnostics: the connection id our cached chat link to `peer` runs
    /// on (`None` = no live link). Stable while the link is reused.
    #[doc(hidden)]
    pub fn chat_link_id(&self, peer: &EndpointId) -> Option<usize> {
        self.shared.chat.dialed_id(peer)
    }

    // --- chat ----------------------------------------------------------

    /// Sends a message and waits for the peer's acknowledgement.
    pub async fn send_chat(&self, peer: EndpointId, body: Vec<u8>) -> Result<ChatMessage> {
        chat::send(&self.shared, peer, body).await
    }
    /// Several chat messages in this order, in one round trip (#ARC-128: for
    /// what [`Node::send_chat`], one at a time, is too slow for). `arrived`
    /// counts those the peer acknowledged, while they are under way too.
    /// `Ok(false)` = the link broke before the last one: the rest may be sent
    /// again, as the same messages: the peer doesn't hand on twice what it had
    /// already. Nothing is sent twice by itself.
    pub async fn send_chat_run(&self, peer: EndpointId, run: &[ChatMessage], arrived: &std::sync::atomic::AtomicUsize) -> Result<bool> {
        chat::send_run(&self.shared, peer, run, arrived).await
    }

    /// The path our chat link to `peer` runs on right now (`None` = no
    /// live link yet).
    pub fn chat_path(&self, peer: &EndpointId) -> Option<chat::ChatPath> {
        self.shared.chat.path(peer)
    }

    // --- files ---------------------------------------------------------

    pub async fn blob_add(&self, data: Vec<u8>) -> Result<BlobRef> {
        blobs::add_bytes(&self.shared, data).await
    }
    #[cfg(not(wasm_browser))]
    pub async fn blob_add_path(&self, path: &std::path::Path) -> Result<BlobRef> {
        blobs::add_path(&self.shared, path).await
    }
    /// A blob from the local store, if present.
    pub async fn blob_get(&self, hash: [u8; 32]) -> Result<Option<Vec<u8>>> {
        blobs::get(&self.shared, hash).await
    }
    /// Fetches (verified) a blob from `peer` into the local store.
    pub async fn blob_fetch(&self, peer: EndpointId, hash: [u8; 32]) -> Result<Vec<u8>> {
        blobs::fetch(&self.shared, peer, hash).await
    }
    pub async fn blob_fetch_ticket(&self, ticket: &str) -> Result<Vec<u8>> {
        blobs::fetch_ticket(&self.shared, ticket).await
    }

    // --- xfer (#FEED-295) ---------------------------------------------

    /// Serves `offer.root` under `offer.id` to the peers in `offer.peers`
    /// (any other peer gets "unknown transfer", like a wrong id), replacing
    /// an offer of that id. The receiver resolves when a peer reports the
    /// end; [`Node::xfer_withdraw`] stops serving.
    #[cfg(all(feature = "xfer", not(wasm_browser)))]
    pub fn xfer_offer(&self, offer: crate::xfer::XferOffer) -> tokio::sync::watch::Receiver<Option<crate::xfer::XferEnd>> {
        self.shared.xfer.offer(offer)
    }
    /// Stops serving offer `id` (`false` = there was none).
    #[cfg(all(feature = "xfer", not(wasm_browser)))]
    pub fn xfer_withdraw(&self, id: &str) -> bool {
        self.shared.xfer.withdraw(id)
    }
    /// One attempt to pull offer `id` from `peer` into `dest` (absolute; a
    /// fresh transfer refuses an existing one), resuming from `journal`.
    /// A [`crate::xfer_retryable`] error is worth another attempt (another
    /// peer, or the same one later).
    #[cfg(all(feature = "xfer", not(wasm_browser)))]
    pub async fn xfer_fetch(
        &self,
        peer: EndpointId,
        id: &str,
        dest: &std::path::Path,
        journal: &std::path::Path,
        progress: Arc<crate::xfer::XferProgress>,
    ) -> Result<crate::xfer::XferSummary> {
        crate::xfer::fetch(&self.shared, peer, id, dest, journal, progress).await
    }
    /// Tells the source a fetch gave up for good (best effort).
    #[cfg(all(feature = "xfer", not(wasm_browser)))]
    pub async fn xfer_fail(&self, peer: EndpointId, id: &str, error: String) -> Result<()> {
        crate::xfer::end(&self.shared, peer, id, Some(error)).await
    }

    // --- records -------------------------------------------------------

    /// Joins a space's gossip topic (bootstrapping from known peers) and
    /// pulls their state as neighbours come up.
    pub async fn join_space(&self, space: SpaceId, bootstrap: Vec<EndpointId>) -> Result<()> {
        records::join(&self.shared, space, bootstrap).await
    }
    pub fn leave_space(&self, space: &SpaceId) {
        self.shared.records.leave(space)
    }
    /// Signs, applies and broadcasts a record.
    pub async fn put_record(&self, space: SpaceId, key: impl Into<String>, value: Vec<u8>) -> Result<Record> {
        records::put(&self.shared, space, key.into(), value).await
    }
    pub fn get_record(&self, space: &SpaceId, key: &str) -> Option<Record> {
        self.shared.records.get(space, key)
    }
    /// Every current record of a space, by key.
    pub fn records(&self, space: &SpaceId) -> Vec<Record> {
        self.shared.records.snapshot(space)
    }
    /// Applies records from elsewhere (a persisted snapshot, another
    /// transport). Each is verified; returns how many won their key.
    /// Raises no events.
    pub fn apply_records(&self, records: Vec<Record>) -> Result<usize> {
        let mut n = 0;
        for r in records {
            if self.shared.records.apply(r)? {
                n += 1;
            }
        }
        Ok(n)
    }
    /// Pulls a space's state from one peer now; `received: 0` = it holds none.
    pub async fn sync_space(&self, space: SpaceId, peer: EndpointId) -> Result<records::Synced> {
        records::sync_from(&self.shared, space, peer).await
    }

    // --- calls ---------------------------------------------------------

    /// Rings `peer`; [`Event::CallAccepted`] follows when it answers.
    pub async fn start_call(&self, peer: EndpointId) -> Result<CallId> {
        call::start(&self.shared, peer).await
    }
    pub async fn accept_call(&self, call: CallId) -> Result<()> {
        call::accept(&self.shared, call).await
    }
    /// Sends one encoded audio frame; returns its sequence number.
    pub async fn send_frame(&self, call: CallId, frame: &[u8]) -> Result<u32> {
        call::send_frame(&self.shared, call, frame).await
    }
    pub fn hang_up(&self, call: CallId) -> Result<()> {
        call::hang_up(&self.shared, call)
    }
    pub fn call_peer(&self, call: CallId) -> Option<EndpointId> {
        self.shared.calls.peer(call)
    }

    // --- lifecycle -----------------------------------------------------

    /// Stops serving and closes the endpoint (peers see the connections close).
    pub async fn shutdown(&self) -> Result<()> {
        self.router.shutdown().await.map_err(|e| NetError::Transport(e.to_string()))
    }
}
