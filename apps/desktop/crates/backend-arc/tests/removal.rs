//! Amendments 27: a removal reaches arcd over eNet from another of the
//! user's devices, and its hub hears of it at once (relays off, localhost).

use std::sync::Arc;
use std::time::Duration;

use arc_proto::noise::HandshakePayload;
use backend_arc::hub::Input;
use backend_arc::net::{Net, RegistryTrust};
use backend_arc::session::{ArcStanding, Trust};
use device_registry::net::now_secs;
use device_registry::{Approver, Caps, CertRequest, DeviceCert, DeviceKind, Registry, RegistryNode, Seed};
use enet_core::{EndpointId, Identity, NetConfig, Node};

async fn node(seed: [u8; 32]) -> Arc<Node> {
    let n = Node::start(NetConfig::local_only(), Identity::from_bytes(seed)).await;
    Arc::new(n.expect("node starts"))
}

fn changed(hub: &flume::Receiver<Input>) {
    loop {
        let input = hub.recv_timeout(Duration::from_secs(20)).expect("the hub hears of it");
        if matches!(input, Input::DevicesChanged) {
            return;
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_removal_reaches_the_hub() {
    let approver = Approver::new(Seed::from_bytes([0x5a; 32]).user_key());
    let certify = |device: [u8; 32], kind, caps, name: &str| -> DeviceCert {
        let name = name.into();
        let req = CertRequest { device, kind, caps, name };
        approver.certify(&req, now_secs(), None).unwrap()
    };
    let (phone, other, runner) = (node([1; 32]).await, node([2; 32]).await, node([3; 32]).await);
    let key = |n: &Node| *n.endpoint_id().as_bytes();
    let arc_pk = arc_proto::identity::ed25519_pk(&[4; 32]);
    let arc_cert = certify(arc_pk, DeviceKind::Remote, Caps::REMOTE, "ARC");
    let mut list = Registry::new(approver.user());
    for cert in [
        certify(key(&phone), DeviceKind::Phone, Caps::NONE, "iPhone"),
        certify(key(&other), DeviceKind::Phone, Caps::NONE, "Pixel"),
        certify(key(&runner), DeviceKind::Runner, Caps::RUNNER, "MacBook"),
        arc_cert.clone(),
    ] {
        list.add_cert(cert).unwrap();
    }
    phone.add_ticket(&runner.ticket());
    runner.add_ticket(&phone.ticket());
    let peers = vec![EndpointId::from_bytes(&key(&runner)).unwrap()];
    let (tx, hub) = flume::unbounded();
    let net = Net::start(runner.clone(), list.clone(), tx).await.unwrap();
    let on_phone = RegistryNode::join(phone.clone(), list, peers).await.unwrap();

    let trust = RegistryTrust(net.registry().clone());
    let arc = HandshakePayload {
        ed25519_pk: arc_pk,
        cert: Some(arc_cert.encode()),
        waits_for: arc_proto::noise::WaitsFor::Unsaid,
        sealed_screens: false,
        pictures: false,
        whole_asks: false,
    };
    let (this, that) = (phone.endpoint_id().to_string(), other.endpoint_id().to_string());
    trust.check(&arc).unwrap();
    assert!(trust.is_phone(&this));
    assert!(trust.is_phone(&that));
    assert!(!trust.is_phone("nobody"));
    let itself = runner.endpoint_id().to_string();
    assert!(!trust.is_phone(&itself), "a computer is no phone");

    on_phone.publish_revocation(approver.revoke(&arc_pk, now_secs())).await.unwrap();
    tokio::task::block_in_place(|| changed(&hub));
    assert!(trust.check(&arc).is_err());
    assert!(trust.is_phone(&this));

    on_phone.publish_revocation(approver.revoke(&key(&other), now_secs())).await.unwrap();
    tokio::task::block_in_place(|| changed(&hub));
    assert!(!trust.is_phone(&that));
    assert!(trust.is_phone(&this));
}

/// The phone removed the ARC while arcd could not hear it. When the phone is
/// back, that counts before its first message does.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_device_list_comes_before_the_first_message() {
    let approver = Approver::new(Seed::from_bytes([0x5b; 32]).user_key());
    let certify = |device: [u8; 32], kind, caps| -> DeviceCert {
        let name = "x".into();
        let req = CertRequest { device, kind, caps, name };
        approver.certify(&req, now_secs(), None).unwrap()
    };
    let (phone, runner) = (node([11; 32]).await, node([13; 32]).await);
    let key = |n: &Node| *n.endpoint_id().as_bytes();
    let arc_pk = arc_proto::identity::ed25519_pk(&[14; 32]);
    let mut list = Registry::new(approver.user());
    for cert in [
        certify(key(&phone), DeviceKind::Phone, Caps::NONE),
        certify(key(&runner), DeviceKind::Runner, Caps::RUNNER),
        certify(arc_pk, DeviceKind::Remote, Caps::REMOTE),
    ] {
        list.add_cert(cert).unwrap();
    }
    phone.add_ticket(&runner.ticket());
    phone.access().allow(runner.endpoint_id());
    let (tx, hub) = flume::unbounded();
    let net = Net::start(runner.clone(), list.clone(), tx).await.unwrap();
    let next = || {
        tokio::task::block_in_place(|| hub.recv_timeout(Duration::from_secs(20)).expect("an input"))
    };
    phone.send_chat(runner.endpoint_id(), b"1".to_vec()).await.unwrap();
    assert!(matches!(next(), Input::Unchecked { .. }), "it holds no list yet");
    assert!(matches!(next(), Input::Relay { bytes, .. } if bytes == b"1"));
    phone.shutdown().await.unwrap();
    assert!(matches!(next(), Input::PeerGone { .. }));

    // The same phone again, with the removal, joined to nobody.
    let phone = node([11; 32]).await;
    phone.add_ticket(&runner.ticket());
    runner.add_ticket(&phone.ticket());
    list.add_revocation(approver.revoke(&arc_pk, now_secs())).unwrap();
    let _on_phone = RegistryNode::join(phone.clone(), list, vec![]).await.unwrap();
    assert!(!net.registry().with(|r| r.is_revoked(&arc_pk)));
    for n in [b"2", b"3"] {
        phone.send_chat(runner.endpoint_id(), n.to_vec()).await.unwrap();
    }
    // The list, maybe announced twice, and only then the messages, in order.
    let mut seen = Vec::new();
    while seen.last() != Some(&b"3".to_vec()) {
        match next() {
            Input::DevicesChanged => assert!(net.registry().with(|r| r.is_revoked(&arc_pk))),
            Input::Relay { bytes, .. } => {
                assert!(net.registry().with(|r| r.is_revoked(&arc_pk)), "before the list");
                seen.push(bytes);
            }
            Input::Unchecked { .. } => panic!("no list"),
            _ => {}
        }
    }
    assert_eq!(seen, [b"2".to_vec(), b"3".to_vec()]);
}

/// A phone that comes back without its device list (it did not join the
/// user's space) answers with an empty one: that is no check.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_empty_device_list_is_no_check() {
    let approver = Approver::new(Seed::from_bytes([0x5c; 32]).user_key());
    let (phone, runner) = (node([21; 32]).await, node([23; 32]).await);
    let mut list = Registry::new(approver.user());
    for (n, kind, caps) in [
        (&phone, DeviceKind::Phone, Caps::NONE),
        (&runner, DeviceKind::Runner, Caps::RUNNER),
    ] {
        let (device, name) = (*n.endpoint_id().as_bytes(), "x".into());
        let req = CertRequest { device, kind, caps, name };
        list.add_cert(approver.certify(&req, now_secs(), None).unwrap()).unwrap();
    }
    let (tx, hub) = flume::unbounded();
    let _net = Net::start(runner.clone(), list, tx).await.unwrap();
    let next = || {
        tokio::task::block_in_place(|| hub.recv_timeout(Duration::from_secs(20)).expect("an input"))
    };
    let meet = |phone: &Node| {
        phone.add_ticket(&runner.ticket());
        runner.add_ticket(&phone.ticket());
        // It lets the runner in, so its answer is an empty list, no refusal.
        phone.access().allow(runner.endpoint_id());
    };
    meet(&phone);
    phone.send_chat(runner.endpoint_id(), b"1".to_vec()).await.unwrap();
    assert!(matches!(next(), Input::Unchecked { .. }), "it holds no list yet");
    assert!(matches!(next(), Input::Relay { bytes, .. } if bytes == b"1"));
    phone.shutdown().await.unwrap();
    assert!(matches!(next(), Input::PeerGone { .. }));

    let phone = node([21; 32]).await;
    meet(&phone);
    phone.send_chat(runner.endpoint_id(), b"2".to_vec()).await.unwrap();
    assert!(matches!(next(), Input::Unchecked { from } if from == phone.endpoint_id().to_string()));
    assert!(matches!(next(), Input::Relay { bytes, .. } if bytes == b"2"));
    // It was an empty list, no refusal.
    let space = device_registry::net::space_id(&approver.user());
    let synced = runner.sync_space(space, phone.endpoint_id()).await.expect("it answers");
    assert_eq!(synced.received, 0);
}

/// A phone joined to nobody, as the phone app does, and a computer that
/// doesn't know a way to it; both hold `list`, and the computer heard "1".
struct Pair {
    approver: Approver,
    phone: Arc<Node>,
    on_phone: RegistryNode,
    net: Arc<Net>,
    hub: flume::Receiver<Input>,
}

const ARC_SEED: [u8; 32] = [34; 32];

impl Pair {
    /// `later`: what only the phone's list has when they meet.
    async fn new(n: u8, later: impl Fn(&Approver, &mut Registry)) -> Pair {
        let approver = Approver::new(Seed::from_bytes([n; 32]).user_key());
        let (phone, runner) = (node([n + 1; 32]).await, node([n + 2; 32]).await);
        let mut list = Registry::new(approver.user());
        for (n, kind, caps) in [(&phone, DeviceKind::Phone, Caps::NONE), (&runner, DeviceKind::Runner, Caps::RUNNER)] {
            let req = CertRequest { device: *n.endpoint_id().as_bytes(), kind, caps, name: "x".into() };
            list.add_cert(approver.certify(&req, now_secs(), None).unwrap()).unwrap();
        }
        let (tx, hub) = flume::unbounded();
        let net = Net::start(runner.clone(), list.clone(), tx).await.unwrap();
        later(&approver, &mut list);
        let on_phone = RegistryNode::join(phone.clone(), list, vec![]).await.unwrap();
        phone.add_ticket(&runner.ticket());
        let pair = Pair { approver, phone, on_phone, net, hub };
        pair.say(b"1").await;
        pair.hears(b"1");
        pair
    }

    async fn say(&self, bytes: &[u8]) {
        self.phone.send_chat(self.net.node().endpoint_id(), bytes.to_vec()).await.unwrap();
    }

    /// Everything up to the message `bytes`.
    fn hears(&self, bytes: &[u8]) {
        tokio::task::block_in_place(|| loop {
            match self.hub.recv_timeout(Duration::from_secs(20)).expect("an input") {
                Input::Relay { bytes: b, .. } if b == bytes => return,
                _ => {}
            }
        })
    }

    async fn is(&self, standing: ArcStanding) {
        let trust = RegistryTrust(self.net.registry().clone());
        for _ in 0..200 {
            if trust.arc(&arc_proto::identity::ed25519_pk(&ARC_SEED)) == standing {
                return;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        panic!("never {standing:?}");
    }
}

fn arc_cert(approver: &Approver) -> DeviceCert {
    let device = arc_proto::identity::ed25519_pk(&ARC_SEED);
    let req = CertRequest { device, kind: DeviceKind::Remote, caps: Caps::REMOTE, name: "ARC".into() };
    approver.certify(&req, now_secs(), None).unwrap()
}

/// First setup: the ARC is paired while the phone is connected. Asked for its
/// list, the phone hands over the ARC.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_phone_is_asked_for_an_arc_paired_meanwhile() {
    let p = Pair::new(41, |_, _| {}).await;
    p.on_phone.publish_cert(arc_cert(&p.approver)).await.unwrap();
    assert!(p.net.fetch_list(p.phone.endpoint_id()).await);
    p.is(ArcStanding::Mine).await;
}

/// This program started after the list changed: that counts before the
/// phone's first message.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_first_message_since_the_start_brings_the_list() {
    let p = Pair::new(51, |approver, list| drop(list.add_cert(arc_cert(approver)).unwrap())).await;
    let trust = RegistryTrust(p.net.registry().clone());
    assert_eq!(trust.arc(&arc_proto::identity::ed25519_pk(&ARC_SEED)), ArcStanding::Mine);
}

/// Amendments 38: a change arrives while the phone stays connected, the last
/// of many too, and the phone's other messages don't wait for it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_changed_list_arrives_at_once() {
    use arc_proto::sealed::{Command, Sealed};
    let changed = arc_proto::voice_wire::encode(&Sealed::Command(Command::DevicesChanged)).unwrap();
    let p = Pair::new(61, |_, _| {}).await;
    p.on_phone.publish_cert(arc_cert(&p.approver)).await.unwrap();
    p.say(&changed).await;
    p.is(ArcStanding::Mine).await;
    for _ in 0..20 {
        p.say(&changed).await;
    }
    let arc = arc_proto::identity::ed25519_pk(&ARC_SEED);
    p.on_phone.publish_revocation(p.approver.revoke(&arc, now_secs())).await.unwrap();
    p.say(&changed).await;
    p.say(b"2").await;
    p.hears(b"2");
    p.is(ArcStanding::Removed).await;

    // The phone can't hand it over now: its messages go on.
    p.phone.leave_space(&p.net.registry().space());
    p.say(&changed).await;
    p.say(b"3").await;
    p.hears(b"3");
}
