//! End-to-end tests: real nodes in one process over localhost UDP, relays
//! disabled, peers introduced by ticket.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use enet_core::{CallEndReason, ChatMessage, Clock, Event, Identity, NetConfig, NetError, Node, PathKind, Record, RelayChoice, Ticket, IDLE_TIMEOUT};
use tokio::sync::mpsc::UnboundedReceiver;

const WAIT: Duration = Duration::from_secs(20);

async fn node() -> (Node, UnboundedReceiver<Event>) {
    let n = Node::start(NetConfig::local_only(), Identity::generate()).await.expect("node starts");
    let ev = n.events().expect("events once");
    assert!(n.events().is_none());
    (n, ev)
}

/// Introduces both ways and lets both in.
fn pair(a: &Node, b: &Node) {
    a.add_ticket(&b.ticket());
    b.add_ticket(&a.ticket());
    a.access().allow(b.endpoint_id());
    b.access().allow(a.endpoint_id());
}

async fn next_matching<T>(ev: &mut UnboundedReceiver<Event>, mut f: impl FnMut(Event) -> Option<T>) -> T {
    tokio::time::timeout(WAIT, async {
        loop {
            let e = ev.recv().await.expect("event stream open");
            if let Some(t) = f(e) {
                return t;
            }
        }
    })
    .await
    .expect("event in time")
}

#[tokio::test(flavor = "multi_thread")]
async fn ticket_round_trip() {
    let (a, _ev) = node().await;
    let t = a.ticket();
    assert!(!t.addrs.is_empty(), "localhost node has a direct address");
    let s = t.to_string();
    assert!(s.starts_with("enet1"));
    assert_eq!(s.parse::<Ticket>().unwrap(), t);
    assert_eq!(s.to_ascii_uppercase().parse::<Ticket>().unwrap(), t, "QR alphanumeric form");
    let mut with_relay = t.clone();
    with_relay.relays = vec!["https://relay.exponential.at".parse().unwrap()];
    assert_eq!(with_relay.to_string().parse::<Ticket>().unwrap(), with_relay);
    assert!("enet1!!".parse::<Ticket>().is_err());
    assert!("blob1abc".parse::<Ticket>().is_err());
    a.shutdown().await.unwrap();
}

/// EXP-1471: the web builds a teammate's relay ticket itself
/// (apps/web/src/lib/enet/relay-ticket.test.ts replays this vector).
#[test]
fn relay_ticket_vector() {
    let id = Identity::from_bytes([7; 32]).endpoint_id();
    let mut t = Ticket::new(id);
    t.relays = vec!["https://relay.exponential.at".parse().unwrap()];
    assert_eq!(t.to_string(), "enet15jfgyy7ctrjavpxvkb5rglwf7gkuo5vox27hxescd3vgsfcg2iwachlior2ha4z2f4xxezlmmf4s4zlyobxw4zlooruwc3bomf2c6aa");
}

#[tokio::test(flavor = "multi_thread")]
async fn chat_round_trip_in_order() {
    let (a, _ea) = node().await;
    let (b, mut eb) = node().await;
    pair(&a, &b);
    let mut sent = Vec::new();
    for i in 0..20u8 {
        sent.push(a.send_chat(b.endpoint_id(), vec![i; i as usize + 1]).await.expect("delivered"));
    }
    for want in &sent {
        let (from, got) = next_matching(&mut eb, |e| match e {
            Event::Chat { from, message } => Some((from, message)),
            _ => None,
        })
        .await;
        assert_eq!(from, a.endpoint_id());
        assert_eq!(&got, want);
    }
    // and back
    b.send_chat(a.endpoint_id(), b"pong".to_vec()).await.unwrap();
    a.shutdown().await.unwrap();
    b.shutdown().await.unwrap();
}

/// #ARC-128: several messages in one round trip, in the same order as the ones
/// sent alone; what a lost peer didn't acknowledge isn't counted.
#[tokio::test(flavor = "multi_thread")]
async fn a_run_of_chat_messages_arrives_in_order() {
    let (a, _ea) = node().await;
    let (b, mut eb) = node().await;
    pair(&a, &b);
    let arrived = AtomicUsize::new(0);
    let run = |from: u8, to: u8| (from..to).map(|i| ChatMessage::new(vec![i; 100])).collect::<Vec<_>>();
    assert!(a.send_chat_run(b.endpoint_id(), &run(0, 40), &arrived).await.unwrap());
    let link = a.chat_link_id(&b.endpoint_id());
    a.send_chat(b.endpoint_id(), vec![40]).await.unwrap();
    assert!(a.send_chat_run(b.endpoint_id(), &run(41, 60), &arrived).await.unwrap());
    assert_eq!(arrived.load(Ordering::SeqCst), 59);
    assert_eq!(a.chat_link_id(&b.endpoint_id()), link, "one link for both");
    for want in 0..60 {
        let got = next_matching(&mut eb, |e| match e {
            Event::Chat { message, .. } => Some(message.body[0]),
            _ => None,
        })
        .await;
        assert_eq!(got, want);
    }

    // ARC-88: a run whose acks got lost goes again, a full one too: handed on
    // once, and what follows it is still in order.
    let again: Vec<_> = (0..enet_core::MAX_CHAT_RUN).map(|i| ChatMessage::new(vec![100 + i as u8])).collect();
    for _ in 0..2 {
        assert!(a.send_chat_run(b.endpoint_id(), &again, &AtomicUsize::new(0)).await.unwrap());
    }
    a.send_chat(b.endpoint_id(), vec![100 + again.len() as u8]).await.unwrap();
    for want in 0..=again.len() {
        let got = next_matching(&mut eb, |e| match e {
            Event::Chat { message, .. } => Some(message.body[0]),
            _ => None,
        })
        .await;
        assert_eq!(got, 100 + want as u8);
    }

    // It lets us in no more: said at once, and nothing counts as arrived.
    b.cut_off(&a.endpoint_id());
    let arrived = AtomicUsize::new(0);
    let mut went = a.send_chat_run(b.endpoint_id(), &run(0, 3), &arrived).await;
    if matches!(went, Ok(false)) {
        went = a.send_chat_run(b.endpoint_id(), &run(0, 3), &arrived).await;
    }
    assert!(matches!(went, Err(NetError::Refused(_))), "{went:?}");
    assert_eq!(arrived.load(Ordering::SeqCst), 0);
    a.shutdown().await.unwrap();
    b.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn unknown_peer_is_refused() {
    let (a, _ea) = node().await;
    let (b, mut eb) = node().await;
    // a knows how to reach b, but b never allowed a
    a.add_ticket(&b.ticket());
    let err = a.send_chat(b.endpoint_id(), b"hi".to_vec()).await.unwrap_err();
    assert!(matches!(err, NetError::Refused(_)), "{err:?}");
    let peer = next_matching(&mut eb, |e| match e {
        Event::PeerRefused { peer, .. } => Some(peer),
        Event::Chat { .. } => panic!("refused peer delivered a message"),
        _ => None,
    })
    .await;
    assert_eq!(peer, a.endpoint_id());
    // the app's hook can let it in
    let a_id = a.endpoint_id();
    b.access().set_hook(Some(move |p, alpn: &[u8]| p == a_id && alpn == enet_core::CHAT_ALPN));
    a.send_chat(b.endpoint_id(), b"now".to_vec()).await.expect("hook allows");
    a.shutdown().await.unwrap();
    b.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn revoking_a_peer_ends_its_live_link() {
    let (a, _ea) = node().await;
    let (b, _eb) = node().await;
    pair(&a, &b);
    a.send_chat(b.endpoint_id(), b"hi".to_vec()).await.expect("allowed");
    // a's chat link to b is cached; revoking a on b must end it, not just new dials.
    b.access().revoke(&a.endpoint_id());
    let err = a.send_chat(b.endpoint_id(), b"again".to_vec()).await.unwrap_err();
    assert!(matches!(err, NetError::Refused(_)), "{err:?}");
    // allowed again = welcome again
    b.access().allow(a.endpoint_id());
    a.send_chat(b.endpoint_id(), b"back".to_vec()).await.expect("re-allowed");
    a.shutdown().await.unwrap();
    b.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_cut_off_peer_is_neither_let_in_nor_dialed() {
    let (a, _ea) = node().await;
    let (b, _eb) = node().await;
    pair(&a, &b);
    // Links both ways, and sends of b's own under way all the time.
    a.send_chat(b.endpoint_id(), b"hi".to_vec()).await.expect("allowed");
    b.send_chat(a.endpoint_id(), b"hi".to_vec()).await.expect("allowed");
    let (b, to) = (std::sync::Arc::new(b), a.endpoint_id());
    let busy = tokio::spawn({
        let b = b.clone();
        async move { while b.send_chat(to, vec![1; 50_000]).await.is_ok() {} }
    });
    tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    b.cut_off(&to);
    tokio::time::timeout(std::time::Duration::from_secs(5), busy).await.expect("a send under way ends").unwrap();
    assert!(!b.is_connected(&to));
    assert!(matches!(b.send_chat(to, b"again".to_vec()).await, Err(NetError::Refused(_))));
    assert!(a.send_chat(b.endpoint_id(), b"again".to_vec()).await.is_err());
    b.access().allow(to);
    b.send_chat(to, b"back".to_vec()).await.expect("allowed again");
    a.send_chat(b.endpoint_id(), b"back".to_vec()).await.expect("allowed again");
    a.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn blob_add_and_fetch() {
    let (a, _ea) = node().await;
    let (b, _eb) = node().await;
    pair(&a, &b);
    let data: Vec<u8> = (0..300_000u32).map(|i| (i % 251) as u8).collect();
    let r = a.blob_add(data.clone()).await.unwrap();
    assert_eq!(r.size, data.len() as u64);
    assert!(r.ticket.starts_with("blob"));
    assert_eq!(a.blob_get(r.hash).await.unwrap().as_deref(), Some(&data[..]));
    assert_eq!(b.blob_get(r.hash).await.unwrap(), None);
    let got = b.blob_fetch(a.endpoint_id(), r.hash).await.unwrap();
    assert_eq!(got, data);
    assert_eq!(b.blob_get(r.hash).await.unwrap().as_deref(), Some(&data[..]));
    // by ticket, on a third node
    let (c, _ec) = node().await;
    a.access().allow(c.endpoint_id());
    assert_eq!(c.blob_fetch_ticket(&r.ticket).await.unwrap(), data);
    // unknown hash
    assert!(b.blob_fetch(a.endpoint_id(), [7u8; 32]).await.is_err());
    for n in [a, b, c] {
        n.shutdown().await.unwrap();
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn records_converge_lww_and_reject_bad_signatures() {
    let space = [42u8; 32];
    let (a, _ea) = node().await;
    let (b, mut eb) = node().await;
    let (c, _ec) = node().await;
    pair(&a, &b);
    pair(&b, &c);
    pair(&a, &c);

    // a writes before anyone joined: c must get it by sync on join
    a.join_space(space, vec![]).await.unwrap();
    a.put_record(space, "title", b"from a".to_vec()).await.unwrap();
    a.put_record(space, "early", b"1".to_vec()).await.unwrap();
    b.join_space(space, vec![a.endpoint_id()]).await.unwrap();
    let rec = next_matching(&mut eb, |e| match e {
        Event::Record { record } if record.key == "early" => Some(record),
        _ => None,
    })
    .await;
    assert_eq!(rec.value, b"1");
    assert_eq!(rec.author, a.endpoint_id());

    c.join_space(space, vec![b.endpoint_id()]).await.unwrap();
    // live write from c reaches a and b over gossip
    wait_for(space, &c, "early", b"1").await;
    c.put_record(space, "title", b"from c".to_vec()).await.unwrap();
    wait_for(space, &a, "title", b"from c").await;
    wait_for(space, &b, "title", b"from c").await;

    // LWW conflict: same clock stamp, different authors -> author tie-break,
    // regardless of the order they are applied in.
    let clock = Clock { millis: u64::MAX / 2, counter: 0 };
    let ra = Record::sign(a.identity(), space, "k".into(), b"A".to_vec(), clock).unwrap();
    let rb = Record::sign(b.identity(), space, "k".into(), b"B".to_vec(), clock).unwrap();
    let winner = if ra.supersedes(&rb) { ra.clone() } else { rb.clone() };
    assert_ne!(ra.supersedes(&rb), rb.supersedes(&ra));
    a.apply_records(vec![ra.clone(), rb.clone()]).unwrap();
    b.apply_records(vec![rb.clone(), ra.clone()]).unwrap();
    assert_eq!(a.get_record(&space, "k").unwrap(), winner);
    assert_eq!(b.get_record(&space, "k").unwrap(), winner);
    // a later clock beats both
    let later = Record::sign(c.identity(), space, "k".into(), b"C".to_vec(), Clock { millis: u64::MAX / 2, counter: 1 }).unwrap();
    assert_eq!(a.apply_records(vec![later.clone()]).unwrap(), 1);
    assert_eq!(a.get_record(&space, "k").unwrap(), later);
    // older loses
    assert_eq!(a.apply_records(vec![ra.clone()]).unwrap(), 0);

    // bad signature: tampered value, forged author
    let mut forged = later.clone();
    forged.value = b"evil".to_vec();
    forged.clock.counter = 9;
    assert_eq!(a.apply_records(vec![forged]).unwrap_err(), NetError::BadSignature);
    let mut stolen = ra.clone();
    stolen.author = c.endpoint_id();
    assert_eq!(a.apply_records(vec![stolen]).unwrap_err(), NetError::BadSignature);
    assert_eq!(a.get_record(&space, "k").unwrap(), later);
    // wire round trip
    assert_eq!(Record::decode(&later.encode()).unwrap(), later);

    // a local write after observing a far-future clock still wins (HLC)
    let r = a.put_record(space, "k", b"newest".to_vec()).await.unwrap();
    assert!(r.clock > later.clock);
    wait_for(space, &c, "k", b"newest").await;

    for n in [a, b, c] {
        n.shutdown().await.unwrap();
    }
}

async fn wait_for(space: [u8; 32], n: &Node, key: &str, value: &[u8]) {
    tokio::time::timeout(WAIT, async {
        loop {
            if n.get_record(&space, key).is_some_and(|r| r.value == value) {
                return;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .unwrap_or_else(|_| panic!("{key} did not converge on {n:?}"))
}

#[tokio::test(flavor = "multi_thread")]
async fn call_frames_round_trip() {
    let (a, mut ea) = node().await;
    let (b, mut eb) = node().await;
    pair(&a, &b);
    let call = a.start_call(b.endpoint_id()).await.unwrap();
    assert!(a.send_frame(call, b"too early").await.is_err());
    let (incoming, from) = next_matching(&mut eb, |e| match e {
        Event::CallIncoming { call, from } => Some((call, from)),
        _ => None,
    })
    .await;
    assert_eq!(from, a.endpoint_id());
    b.accept_call(incoming).await.unwrap();
    next_matching(&mut ea, |e| matches!(e, Event::CallAccepted { call: c } if c == call).then_some(())).await;

    // small frames go as datagrams
    for i in 0..10u8 {
        assert_eq!(a.send_frame(call, &[i; 80]).await.unwrap(), i as u32);
    }
    // an oversize frame takes the stream fallback
    let big = vec![9u8; 20_000];
    assert_eq!(a.send_frame(call, &big).await.unwrap(), 10);
    let mut got = std::collections::BTreeMap::new();
    while got.len() < 11 {
        let (seq, data) = next_matching(&mut eb, |e| match e {
            Event::CallFrame { call: c, seq, data } if c == incoming => Some((seq, data)),
            _ => None,
        })
        .await;
        got.insert(seq, data);
    }
    assert_eq!(got[&3], vec![3u8; 80]);
    assert_eq!(got[&10], big);
    // the other direction
    b.send_frame(incoming, b"opus").await.unwrap();
    let data = next_matching(&mut ea, |e| match e {
        Event::CallFrame { call: c, data, .. } if c == call => Some(data),
        _ => None,
    })
    .await;
    assert_eq!(data, b"opus");

    b.hang_up(incoming).unwrap();
    let reason = next_matching(&mut ea, |e| match e {
        Event::CallEnded { call: c, reason } if c == call => Some(reason),
        _ => None,
    })
    .await;
    assert_eq!(reason, CallEndReason::Remote);
    let reason = next_matching(&mut eb, |e| match e {
        Event::CallEnded { call: c, reason } if c == incoming => Some(reason),
        _ => None,
    })
    .await;
    assert_eq!(reason, CallEndReason::Local);
    assert!(a.send_frame(call, b"x").await.is_err());
    a.shutdown().await.unwrap();
    b.shutdown().await.unwrap();
}

#[test]
fn push_seal_open_via_public_api() {
    let id = Identity::generate();
    let kp = enet_core::PushKeypair::derive(&id);
    let sealed = enet_core::push_seal(&kp.public(), b"{\"t\":\"chat\"}").unwrap();
    assert_eq!(enet_core::push_open(&kp.secret(), &sealed).unwrap(), b"{\"t\":\"chat\"}");
    let mut bad = sealed.clone();
    *bad.last_mut().unwrap() ^= 1;
    assert!(enet_core::push_open(&kp.secret(), &bad).is_err());
}

#[test]
fn identity_bytes_round_trip() {
    let id = Identity::generate();
    let back = Identity::from_slice(&id.to_bytes()).unwrap();
    assert_eq!(back.endpoint_id(), id.endpoint_id());
    assert!(Identity::from_slice(&[1, 2, 3]).is_err());
}

/// Both allowed, but only `b` knows how to reach `a` (a browser: `a` learns
/// its path from `b`'s own dial).
fn meet(a: &Node, b: &Node) {
    b.add_ticket(&a.ticket());
    a.access().allow(b.endpoint_id());
    b.access().allow(a.endpoint_id());
}

/// EXP-1475: a peer that died without closing (a reloaded browser tab) and
/// came back under the same identity dials us first; our next message to it
/// must not wait on the dead node's cached stream. EXP-1484: nor on its dead
/// direct path (iroh is patched, `apps/desktop/vendor/iroh`).
#[tokio::test(flavor = "multi_thread")]
async fn chat_to_a_restarted_peer_does_not_wait_on_the_dead_link() {
    let (a, mut ea) = node().await;
    let secret = Identity::generate().to_bytes();
    // b runs on its own runtime: dropping that runtime kills it mid-flight,
    // no CONNECTION_CLOSE sent (its socket leaks, unread).
    let rt = tokio::runtime::Runtime::new().unwrap();
    let b = rt.spawn(async move { Node::start(NetConfig::local_only(), Identity::from_bytes(secret)).await.unwrap() }).await.unwrap();
    meet(&a, &b);
    let to_a = a.endpoint_id();
    let b = rt
        .spawn(async move {
            b.send_chat(to_a, b"join".to_vec()).await.unwrap();
            b
        })
        .await
        .unwrap();
    a.send_chat(b.endpoint_id(), b"replay".to_vec()).await.unwrap();
    // Gone without a close: the tab was reloaded.
    std::mem::forget(b);
    tokio::task::spawn_blocking(move || rt.shutdown_background()).await.unwrap();
    let b2 = Node::start(NetConfig::local_only(), Identity::from_bytes(secret)).await.unwrap();
    meet(&a, &b2);
    b2.send_chat(a.endpoint_id(), b"join again".to_vec()).await.unwrap();
    next_matching(&mut ea, |e| match e {
        Event::Chat { message, .. } if message.body == b"join again" => Some(()),
        _ => None,
    })
    .await;
    let started = std::time::Instant::now();
    a.send_chat(b2.endpoint_id(), b"replay again".to_vec()).await.expect("delivered");
    assert!(started.elapsed() < Duration::from_secs(5), "waited {:?} on the dead link", started.elapsed());
    a.shutdown().await.unwrap();
    b2.shutdown().await.unwrap();
}

/// EXP-1531: a live link reports its path (localhost = direct) and a peer
/// that hangs up raises `PeerDisconnected` at once.
#[tokio::test(flavor = "multi_thread")]
async fn path_kind_and_disconnect_on_close() {
    let (a, mut ea) = node().await;
    let (b, _eb) = node().await;
    pair(&a, &b);
    assert_eq!(a.path_kind(&b.endpoint_id()), None, "no connection yet");
    a.send_chat(b.endpoint_id(), b"hi".to_vec()).await.unwrap();
    assert!(a.is_connected(&b.endpoint_id()));
    assert_eq!(a.path_kind(&b.endpoint_id()), Some(PathKind::Direct));
    assert_eq!(PathKind::Direct.as_str(), "direct");
    assert_eq!(PathKind::IrohRelay.as_str(), "iroh_relay");
    let gone = b.endpoint_id();
    b.shutdown().await.unwrap();
    let started = std::time::Instant::now();
    next_matching(&mut ea, |e| matches!(e, Event::PeerDisconnected { peer } if peer == gone).then_some(())).await;
    assert!(started.elapsed() < Duration::from_secs(3), "close took {:?}", started.elapsed());
    assert!(!a.is_connected(&gone));
    assert_eq!(a.path_kind(&gone), None);
    a.shutdown().await.unwrap();
}

/// EXP-1531: a peer that vanishes mid-stream WITHOUT a close (killed app,
/// suspended phone, dead Wi-Fi) is detected by the QUIC idle timeout, not
/// after the 20 s ack wait or the viewer's 75 s stale timer.
#[tokio::test(flavor = "multi_thread")]
async fn peer_killed_mid_stream_is_detected_within_the_idle_timeout() {
    let (a, mut ea) = node().await;
    let rt = tokio::runtime::Runtime::new().unwrap();
    let b = rt.spawn(async move { Node::start(NetConfig::local_only(), Identity::generate()).await.unwrap() }).await.unwrap();
    pair(&a, &b);
    let to_a = a.endpoint_id();
    let b = rt
        .spawn(async move {
            b.send_chat(to_a, b"frame".to_vec()).await.unwrap();
            b
        })
        .await
        .unwrap();
    a.send_chat(b.endpoint_id(), b"join".to_vec()).await.unwrap();
    let gone = b.endpoint_id();
    // Gone without a close: its runtime dies under it.
    std::mem::forget(b);
    tokio::task::spawn_blocking(move || rt.shutdown_background()).await.unwrap();
    let started = std::time::Instant::now();
    next_matching(&mut ea, |e| matches!(e, Event::PeerDisconnected { peer } if peer == gone).then_some(())).await;
    let took = started.elapsed();
    assert!(took <= IDLE_TIMEOUT + Duration::from_secs(3), "dead link detected after {took:?}");
    assert!(!a.is_connected(&gone));
    a.shutdown().await.unwrap();
}

/// EXP-1531: steer talks both ways on two chat links (each side sends on its
/// own outbound stream). A peer's FIRST dial is not a restart: alternating
/// directions must keep reusing both links, not close the other side's link
/// on every turn (a reconnect ping-pong that re-sent in-flight messages).
#[tokio::test(flavor = "multi_thread")]
async fn alternating_directions_keep_both_links() {
    let (a, mut ea) = node().await;
    let (b, mut eb) = node().await;
    pair(&a, &b);
    let (ia, ib) = (a.endpoint_id(), b.endpoint_id());
    a.send_chat(ib, b"join".to_vec()).await.unwrap();
    let a_link = a.chat_link_id(&ib).expect("a's link");
    b.send_chat(ia, b"replay".to_vec()).await.unwrap();
    let b_link = b.chat_link_id(&ia).expect("b's link");
    for round in 0..3u8 {
        a.send_chat(ib, vec![b'i', round]).await.unwrap();
        b.send_chat(ia, vec![b'f', round]).await.unwrap();
    }
    assert_eq!(a.chat_link_id(&ib), Some(a_link), "a kept its link");
    assert_eq!(b.chat_link_id(&ia), Some(b_link), "b kept its link");
    // Every message arrived exactly once.
    let mut at_b = Vec::new();
    while at_b.len() < 4 {
        let body = next_matching(&mut eb, |e| match e {
            Event::Chat { message, .. } => Some(message.body),
            _ => None,
        })
        .await;
        at_b.push(body);
    }
    assert_eq!(at_b, vec![b"join".to_vec(), vec![b'i', 0], vec![b'i', 1], vec![b'i', 2]]);
    let mut at_a = 0;
    while at_a < 4 {
        next_matching(&mut ea, |e| matches!(e, Event::Chat { .. }).then_some(())).await;
        at_a += 1;
    }
    let extra = tokio::time::timeout(Duration::from_millis(300), ea.recv()).await;
    assert!(!matches!(extra, Ok(Some(Event::Chat { .. }))), "no duplicate");
    a.shutdown().await.unwrap();
    b.shutdown().await.unwrap();
}

/// Through the relay alone: the node has no address of its own to give away,
/// and without a relay there is no such node.
#[tokio::test]
async fn a_relay_only_node_has_no_addresses() {
    // Nobody listens there.
    let relay = RelayChoice::Custom(vec!["https://127.0.0.1:1".into()]);
    let config = NetConfig { relay, relay_only: true, ..NetConfig::default() };
    let n = Node::start(config, Identity::generate()).await.expect("node starts");
    assert!(n.online(Duration::from_millis(500)).await.is_err(), "it says so");
    assert!(n.ticket().addrs.is_empty());
    assert!(n.endpoint().bound_sockets().is_empty(), "no socket that could reach the local network");
    n.shutdown().await.unwrap();
    let config = NetConfig { relay_only: true, ..NetConfig::local_only() };
    assert!(matches!(Node::start(config, Identity::generate()).await, Err(NetError::Invalid(_))));
}

/// The real thing: a normal node finds a relay-only one by its ticket, and
/// both talk through the relay. Then the same with two normal ones.
#[tokio::test]
#[ignore = "needs the internet and Exponential's relay"]
async fn a_relay_only_node_is_found_over_the_real_relay() {
    for relay_only in [true, false] {
        for _ in 0..5 {
            let began = std::time::Instant::now();
            let computer = Node::start(NetConfig { relay_only, allow_all: true, ..NetConfig::default() }, Identity::generate()).await.unwrap();
            computer.online(WAIT).await.unwrap();
            let shown = began.elapsed();
            let phone = Node::start(NetConfig { allow_all: true, ..NetConfig::default() }, Identity::generate()).await.unwrap();
            let ticket: Ticket = computer.ticket().to_string().parse().unwrap();
            assert_eq!(ticket.addrs.is_empty(), relay_only);
            phone.add_ticket(&ticket);
            let began = std::time::Instant::now();
            phone.send_chat(computer.endpoint_id(), b"offer".to_vec()).await.unwrap();
            let there = began.elapsed();
            computer.send_chat(phone.endpoint_id(), b"answer".to_vec()).await.unwrap();
            println!("relay only {relay_only}: online after {shown:.2?}, first message {there:.2?}, both ways {:.2?}, {:?}", began.elapsed(), phone.path_kind(&computer.endpoint_id()));
            if relay_only {
                tokio::time::sleep(Duration::from_secs(3)).await;
                assert_eq!(phone.path_kind(&computer.endpoint_id()), Some(PathKind::IrohRelay));
            }
            phone.shutdown().await.unwrap();
            computer.shutdown().await.unwrap();
        }
    }
}

/// ARC-88: a dial that takes long is started a second time, and the peer may
/// see both. The one that is dropped unused must not close the link in use.
#[tokio::test(flavor = "multi_thread")]
async fn an_unused_second_dial_closes_no_link() {
    let (a, _ea) = node().await;
    let (b, mut eb) = node().await;
    pair(&a, &b);
    let ib = b.endpoint_id();
    a.send_chat(ib, b"1".to_vec()).await.unwrap();
    let link = a.chat_link_id(&ib).expect("a's link");
    let unused = a.endpoint().connect(ib, enet_core::CHAT_ALPN).await.unwrap();
    tokio::time::sleep(Duration::from_millis(500)).await;
    a.send_chat(ib, b"2".to_vec()).await.unwrap();
    assert_eq!(a.chat_link_id(&ib), Some(link), "the link in use was closed");
    drop(unused);
    a.send_chat(ib, b"3".to_vec()).await.unwrap();
    assert_eq!(a.chat_link_id(&ib), Some(link));
    for n in [b"1", b"2", b"3"] {
        let got = next_matching(&mut eb, |e| match e {
            Event::Chat { message, .. } => Some(message.body),
            _ => None,
        })
        .await;
        assert_eq!(got, n);
    }
    a.shutdown().await.unwrap();
    b.shutdown().await.unwrap();
}

/// ARC-88: a link that dies before the ack makes the sender send again, on a
/// new link with the same id. The receiver acks the repeat and does not hand
/// it on a second time; the same words sent anew still arrive.
#[tokio::test(flavor = "multi_thread")]
async fn a_message_sent_again_is_handed_on_once() {
    let (a, _ea) = node().await;
    let (b, mut eb) = node().await;
    pair(&a, &b);
    let ib = b.endpoint_id();
    let mut frame = vec![7u8; 16];
    frame.extend_from_slice(&1u64.to_be_bytes());
    frame.extend_from_slice(b"stop");
    for _ in 0..2 {
        let conn = a.endpoint().connect(ib, enet_core::CHAT_ALPN).await.unwrap();
        let (mut send, mut recv) = conn.open_bi().await.unwrap();
        send.write_all(&(frame.len() as u32).to_be_bytes()).await.unwrap();
        send.write_all(&frame).await.unwrap();
        let mut ack = [0u8; 16];
        tokio::time::timeout(WAIT, recv.read_exact(&mut ack)).await.expect("ack in time").unwrap();
        assert_eq!(ack, [7u8; 16], "a repeat is acked too");
    }
    for _ in 0..2 {
        a.send_chat(ib, b"stop".to_vec()).await.unwrap();
    }
    let mut ids = Vec::new();
    while ids.len() < 3 {
        ids.push(
            next_matching(&mut eb, |e| match e {
                Event::Chat { message, .. } => Some(message.id),
                _ => None,
            })
            .await,
        );
    }
    let extra = tokio::time::timeout(Duration::from_millis(300), async {
        next_matching(&mut eb, |e| matches!(e, Event::Chat { .. }).then_some(())).await
    })
    .await;
    assert!(extra.is_err(), "the repeat was handed on");
    assert_eq!(ids[0], [7u8; 16]);
    assert!(ids[1] != ids[2] && !ids[1..].contains(&ids[0]), "{ids:?}");
    a.shutdown().await.unwrap();
    b.shutdown().await.unwrap();
}
