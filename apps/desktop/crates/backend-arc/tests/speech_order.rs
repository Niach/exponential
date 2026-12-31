//! #ARC-128: speech reaches the phone complete, in order and in time over a
//! path that holds back whole blocks of packets and loses some, as seen with
//! a real ARC on 2026-12-30. The phone and the ARC don't sort: what comes
//! out of order is a hole in the answer.
#![cfg(target_os = "linux")] // the phone's sockets get a filter ([`only_from`])

use std::collections::{HashMap, HashSet};
use std::net::SocketAddr;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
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

/// The UDP sockets of this process, by descriptor.
fn sockets() -> HashSet<i32> {
    let is_udp = |fd: &i32| {
        let (mut kind, mut len) = (0i32, 4);
        let kind_ptr = (&raw mut kind).cast();
        let ok = unsafe { libc::getsockopt(*fd, libc::SOL_SOCKET, libc::SO_TYPE, kind_ptr, &mut len) };
        ok == 0 && kind == libc::SOCK_DGRAM
    };
    let fds = std::fs::read_dir("/proc/self/fd").unwrap();
    fds.filter_map(|fd| fd.unwrap().file_name().to_str()?.parse().ok()).filter(is_udp).collect()
}

/// `socket` takes nothing but what comes from `port`: the two find each other
/// on this computer without the slow path otherwise. The port it is bound to
/// itself; `None` = it was closed since it was listed.
fn only_from(socket: i32, port: u16) -> Option<u16> {
    let step = |code: u32, k: u32, jf: u8| libc::sock_filter { code: code as u16, jt: 0, jf, k };
    let mut steps = [
        // The first field of the UDP header: the sender's port.
        step(libc::BPF_LD | libc::BPF_H | libc::BPF_ABS, 0, 0),
        step(libc::BPF_JMP | libc::BPF_JEQ | libc::BPF_K, port.into(), 1),
        step(libc::BPF_RET | libc::BPF_K, u32::MAX, 0),
        step(libc::BPF_RET | libc::BPF_K, 0, 0),
    ];
    let filter = libc::sock_fprog { len: steps.len() as u16, filter: steps.as_mut_ptr() };
    let size = std::mem::size_of_val(&filter) as u32;
    let done = unsafe { libc::setsockopt(socket, libc::SOL_SOCKET, libc::SO_ATTACH_FILTER, (&raw const filter).cast(), size) };
    if done != 0 {
        let why = std::io::Error::last_os_error();
        // Its number may be a file's by now.
        assert!(matches!(why.raw_os_error(), Some(libc::EBADF | libc::ENOTSOCK)), "{why}");
        return None;
    }
    // Family, then the port, for IPv4 and IPv6.
    let (mut bound, mut len): (libc::sockaddr_storage, _) = (unsafe { std::mem::zeroed() }, size_of::<libc::sockaddr_storage>() as u32);
    let ok = unsafe { libc::getsockname(socket, (&raw mut bound).cast(), &mut len) };
    (ok == 0).then(|| u16::from_be(unsafe { (&raw const bound).cast::<u16>().add(1).read() }))
}

/// A slow path between `runner` and, from its socket `far`, the phone at
/// `phone`; the address the runner finds the phone at. `rough` = the trouble
/// has begun.
async fn path(phone: SocketAddr, far: UdpSocket, rough: Arc<AtomicBool>, carried: Arc<AtomicUsize>) -> SocketAddr {
    let near = Arc::new(UdpSocket::bind("127.0.0.1:0").await.unwrap());
    let far = Arc::new(far);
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
                        let at = began.get_or_insert_with(Instant::now).elapsed().as_millis() as u64;
                        // Not among the first: the ARC holds little then, so a
                        // loss plus a hold-up is late whatever our code does.
                        if n % 50 == 30 {
                            continue;
                        }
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

/// When the machine held this process up. A delay in our code isn't in here,
/// not even one that blocks the runtime.
#[derive(Default)]
struct HeldUp {
    /// The whole process, or the thread that sends: a thread that only sleeps
    /// woke too late.
    late: Mutex<Vec<(Instant, Instant)>>,
    /// How long its threads were ready but got no core, all together, by when.
    /// On a busy machine that hits the runtime's, and hardly one that sleeps.
    no_core: Mutex<Vec<(Instant, Duration)>>,
}

impl HeldUp {
    /// Watches from now on, until the test's process ends.
    fn watch() -> Arc<HeldUp> {
        const TICK: Duration = Duration::from_millis(5);
        let held = Arc::new(HeldUp::default());
        let (watch, before) = (held.clone(), no_core());
        let mut waits = before.clone();
        std::thread::spawn(move || loop {
            for _ in 0..10 {
                let since = Instant::now();
                std::thread::sleep(TICK);
                watch.waited(since, TICK);
            }
            // A thread that has ended still counts.
            waits.extend(no_core());
            let sum = waits.iter().map(|(thread, ns)| ns - before.get(thread).unwrap_or(&0)).sum();
            watch.no_core.lock().unwrap().push((Instant::now(), Duration::from_nanos(sum)));
        });
        held
    }

    /// A thread meant to go on `meant` after `since`, and does so now.
    fn waited(&self, since: Instant, meant: Duration) {
        let (due, now) = (since + meant, Instant::now());
        // A few ms are normal, and would add up.
        if now > due + Duration::from_millis(10) {
            self.late.lock().unwrap().push((due, now));
        }
    }

    /// For how long, up to `at`; what two threads slept through counts once.
    fn until(&self, at: Instant) -> Duration {
        let mut late = self.late.lock().unwrap().clone();
        late.sort();
        let mut counted = None;
        let late = late.iter().fold(Duration::ZERO, |sum, (from, to)| {
            let from = counted.map_or(*from, |counted| (*from).max(counted));
            counted = Some(from.max(*to));
            sum + (*to).min(at).saturating_duration_since(from)
        });
        let no_core = self.no_core.lock().unwrap();
        let by_then = no_core.iter().find(|(when, _)| *when >= at).or(no_core.last());
        late + by_then.map_or(Duration::ZERO, |(_, sum)| *sum)
    }
}

/// How long each thread of this process was ready but got no core so far, in
/// ns: the second number of its `schedstat`.
fn no_core() -> HashMap<String, u64> {
    let threads = std::fs::read_dir("/proc/self/task").unwrap();
    let wait = |thread: std::fs::DirEntry| {
        let stat = std::fs::read_to_string(thread.path().join("schedstat")).ok()?;
        Some((thread.file_name().into_string().ok()?, stat.split(' ').nth(1)?.parse().ok()?))
    };
    threads.flatten().filter_map(wait).collect()
}

async fn node(seed: [u8; 32]) -> Arc<Node> {
    let n = Node::start(NetConfig::local_only(), Identity::from_bytes(seed)).await;
    Arc::new(n.expect("node starts"))
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn speech_keeps_its_order_on_a_rough_path() {
    let approver = Approver::new(Seed::from_bytes([0x5b; 32]).user_key());
    let far = UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let before = sockets();
    let phone = node([5; 32]).await;
    let port = far.local_addr().unwrap().port();
    let filtered: HashSet<u16> = sockets().difference(&before).filter_map(|socket| only_from(*socket, port)).collect();
    // Without this the fast path could go unnoticed.
    let used: HashSet<u16> = phone.ticket().addrs.iter().map(SocketAddr::port).collect();
    assert!(!used.is_empty() && used.is_subset(&filtered), "the node uses {used:?}, filtered are {filtered:?}");
    let runner = node([6; 32]).await;
    let mut list = Registry::new(approver.user());
    for (n, kind, caps) in [(&phone, DeviceKind::Phone, Caps::NONE), (&runner, DeviceKind::Runner, Caps::RUNNER)] {
        let req = CertRequest { device: *n.endpoint_id().as_bytes(), kind, caps, name: "x".into() };
        list.add_cert(approver.certify(&req, now_secs(), None).unwrap()).unwrap();
    }
    phone.access().allow(runner.endpoint_id());
    let (rough, carried) = (Arc::new(AtomicBool::new(false)), Arc::new(AtomicUsize::new(0)));
    let mut ticket = phone.ticket();
    ticket.addrs = vec![path(*ticket.addrs.iter().find(|a| a.is_ipv4()).unwrap(), far, rough.clone(), carried.clone()).await];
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
    let held = HeldUp::watch();
    let began = Instant::now();
    let mut out = 0;
    // This thread is none of the runtime's either. Held up between two
    // packets, it sends the second one late.
    let (mut since, mut pause) = (began, Duration::ZERO);
    while out < PACKETS {
        while out < PACKETS && FRAME * out as u32 <= began.elapsed() + LEAD {
            held.waited(since, pause);
            say(if out % 25 == 24 { Channel::Chat } else { Channel::Call }, out);
            out += 1;
            (since, pause) = (Instant::now(), Duration::ZERO);
        }
        held.waited(since, pause);
        (since, pause) = (Instant::now(), Duration::from_millis(50));
        std::thread::sleep(pause);
    }
    let mut got = Vec::new();
    while got.len() < PACKETS {
        let Some(one) = next(Duration::from_secs(5)).await else { break };
        got.push(one);
    }
    assert!(carried.load(Ordering::SeqCst) - before > 50, "it took the rough path");

    let start = got[0].1 + HELD;
    let late = got.iter().filter(|(n, at)| *at > start + FRAME * *n as u32 + held.until(*at)).count();
    let behind = got.iter().scan(0, |top, (n, _)| { *top = (*top).max(*n); Some(*top > *n) }).filter(|b| *b).count();
    println!("{} of {PACKETS} arrived, {behind} overtaken, {late} too late to play, held up for {:?}", got.len(), held.until(Instant::now()));
    assert_eq!((got.len(), behind, late), (PACKETS, 0, 0), "(arrived, overtaken, too late)");
    assert!(hub.try_iter().all(|input| !matches!(input, backend_arc::hub::Input::Undelivered { .. })));
}
