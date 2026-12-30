//! #ARC-128: speech reaches the phone complete, in order and in time over a
//! path that holds back whole blocks of packets and loses some, as seen with
//! a real ARC on 2026-12-30. The phone and the ARC don't sort: what comes
//! out of order is a hole in the answer.

use std::net::SocketAddr;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use arc_proto::relay::Channel;
use backend_arc::hub::Output;
use backend_arc::net::Net;
use backend_arc::outbox::Outbox;
use device_registry::net::now_secs;
use device_registry::{Approver, Caps, CertRequest, DeviceKind, Registry, Seed};
use enet_core::{Event, Identity, NetConfig, Node};
use tokio::net::UdpSocket;

const FRAME: Duration = Duration::from_millis(20);
/// 10 s of speech.
const PACKETS: usize = 500;
/// How far ahead of the playback speech goes out (`arc_audio::TTS_LEAD`).
const LEAD: Duration = Duration::from_secs(3);
/// What the ARC holds before it starts to play.
const HELD: Duration = Duration::from_millis(200);
const DELAY: Duration = Duration::from_millis(60);
/// From when to when (ms into the answer) packets are held back, and for how
/// long: 10 to 40 packets of speech, 0.3 to 1 s. Later ones overtake them.
const BLOCKS: [(u64, u64, u64); 6] = [
    (500, 700, 300),
    (1500, 2300, 1000),
    (3400, 3700, 700),
    (4800, 5600, 500),
    (6300, 6800, 1000),
    (7600, 7800, 900),
];

/// A slow path between `runner` and the phone at `phone`; the address the
/// runner finds the phone at. `rough` = the trouble has begun.
async fn path(phone: SocketAddr, rough: Arc<AtomicBool>, carried: Arc<AtomicUsize>) -> SocketAddr {
    let near = Arc::new(UdpSocket::bind("127.0.0.1:0").await.unwrap());
    let far = Arc::new(UdpSocket::bind("127.0.0.1:0").await.unwrap());
    let addr = near.local_addr().unwrap();
    tokio::spawn(async move {
        let (mut a, mut b) = (vec![0; 65536], vec![0; 65536]);
        let (mut runner, mut began, mut n) = (None, None, 0usize);
        loop {
            tokio::select! {
                got = near.recv_from(&mut a) => {
                    let Ok((len, from)) = got else { continue };
                    runner = Some(from);
                    let mut wait = DELAY;
                    if rough.load(Ordering::SeqCst) {
                        n += 1;
                        if n % 50 == 7 {
                            continue;
                        }
                        let at = began.get_or_insert_with(Instant::now).elapsed().as_millis() as u64;
                        if let Some((.., late)) = BLOCKS.iter().find(|(from, to, _)| (*from..*to).contains(&at)) {
                            wait += Duration::from_millis(*late);
                        }
                    }
                    carried.fetch_add(1, Ordering::SeqCst);
                    let (far, data) = (far.clone(), a[..len].to_vec());
                    tokio::spawn(async move {
                        tokio::time::sleep(wait).await;
                        let _ = far.send_to(&data, phone).await;
                    });
                }
                got = far.recv_from(&mut b) => {
                    let (Ok((len, _)), Some(to)) = (got, runner) else { continue };
                    let (near, data) = (near.clone(), b[..len].to_vec());
                    tokio::spawn(async move {
                        tokio::time::sleep(DELAY).await;
                        let _ = near.send_to(&data, to).await;
                    });
                }
            }
        }
    });
    addr
}

async fn node(seed: [u8; 32]) -> Arc<Node> {
    let n = Node::start(NetConfig::local_only(), Identity::from_bytes(seed)).await;
    Arc::new(n.expect("node starts"))
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn speech_keeps_its_order_on_a_rough_path() {
    let approver = Approver::new(Seed::from_bytes([0x5b; 32]).user_key());
    let (phone, runner) = (node([5; 32]).await, node([6; 32]).await);
    let mut list = Registry::new(approver.user());
    for (n, kind, caps) in [(&phone, DeviceKind::Phone, Caps::NONE), (&runner, DeviceKind::Runner, Caps::RUNNER)] {
        let req = CertRequest { device: *n.endpoint_id().as_bytes(), kind, caps, name: "x".into() };
        list.add_cert(approver.certify(&req, now_secs(), None).unwrap()).unwrap();
    }
    phone.access().allow(runner.endpoint_id());
    let (rough, carried) = (Arc::new(AtomicBool::new(false)), Arc::new(AtomicUsize::new(0)));
    let mut ticket = phone.ticket();
    ticket.addrs = vec![path(ticket.addrs[0], rough.clone(), carried.clone()).await];
    runner.add_ticket(&ticket);

    let mut events = phone.events().unwrap();
    let (tx, hub) = flume::unbounded();
    let net = Net::start(runner.clone(), list, tx.clone()).await.unwrap();
    let mut outbox = Outbox::new(tokio::runtime::Handle::current(), Arc::new(net), tx);
    let to = phone.endpoint_id().to_string();
    let mut say = |channel, n: usize| {
        let mut bytes = vec![0u8; 130];
        bytes[..8].copy_from_slice(&(n as u64).to_be_bytes());
        outbox.send(Output::Send { to: to.clone(), channel, bytes });
    };

    // The phone: what it hands to the ARC, and when. A call it takes, as the
    // app does.
    let (heard_tx, heard) = flume::unbounded();
    let app = phone.clone();
    tokio::spawn(async move {
        while let Some(e) = events.recv().await {
            let body = match e {
                Event::Chat { message, .. } => message.body,
                Event::CallFrame { data, .. } => data,
                Event::CallIncoming { call, .. } => {
                    app.accept_call(call).await.unwrap();
                    continue;
                }
                _ => continue,
            };
            let n = u64::from_be_bytes(body[..8].try_into().unwrap()) as usize;
            let _ = heard_tx.send((n, Instant::now()));
        }
    });
    let next = |within: Duration| {
        let heard = heard.clone();
        async move { tokio::time::timeout(within, heard.recv_async()).await.ok().and_then(Result::ok) }
    };

    // Up before the answer starts.
    say(Channel::Chat, usize::MAX);
    assert_eq!(next(Duration::from_secs(20)).await.expect("the link comes up").0, usize::MAX);
    rough.store(true, Ordering::SeqCst);
    let before = carried.load(Ordering::SeqCst);

    // Every 25th is a message (a screen, a state) in between.
    let began = Instant::now();
    let mut out = 0;
    while out < PACKETS {
        while out < PACKETS && FRAME * out as u32 <= began.elapsed() + LEAD {
            say(if out % 25 == 24 { Channel::Chat } else { Channel::Call }, out);
            out += 1;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let mut got = Vec::new();
    while got.len() < PACKETS {
        let Some(one) = next(Duration::from_secs(5)).await else { break };
        got.push(one);
    }
    assert!(carried.load(Ordering::SeqCst) - before > 50, "it took the rough path");

    let start = got[0].1 + HELD;
    let late = got.iter().filter(|(n, at)| *at > start + FRAME * *n as u32).count();
    let behind = got.iter().scan(0, |top, (n, _)| { *top = (*top).max(*n); Some(*top > *n) }).filter(|b| *b).count();
    println!("{} of {PACKETS} arrived, {behind} overtaken, {late} too late to play", got.len());
    assert_eq!((got.len(), behind, late), (PACKETS, 0, 0), "(arrived, overtaken, too late)");
    assert!(hub.try_iter().all(|input| !matches!(input, backend_arc::hub::Input::Undelivered { .. })));
}
