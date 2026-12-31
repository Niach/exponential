//! The whole life of a device, over real eNet nodes on localhost (relays off):
//! pair a runner by ticket → approve → certify an ARC "over BLE" → Noise
//! handshake accepted → revoke → the revocation reaches the runner → handshake
//! rejected. Run with `--nocapture` for the transcript.

use std::sync::Arc;
use std::time::Duration;

use arc_proto::noise::{Initiator, Responder};
use device_registry::net::now_secs;
use device_registry::noise;
use device_registry::{
    Approver, Candidate, CandidateStep, Caps, CertRequest, Change, DeviceKind, PairMessage, Refusal,
    Registry, RegistryNode, ScanWindow, Seed, Status,
};
use enet_core::{Event, Identity, NetConfig, Node};
use tokio::sync::mpsc::UnboundedReceiver;

const WAIT: Duration = Duration::from_secs(20);

async fn node(seed: [u8; 32]) -> (Arc<Node>, UnboundedReceiver<Event>) {
    let n = Node::start(NetConfig::local_only(), Identity::from_bytes(seed))
        .await
        .expect("node starts");
    let ev = n.events().expect("events");
    (Arc::new(n), ev)
}

async fn next_chat(ev: &mut UnboundedReceiver<Event>) -> Vec<u8> {
    tokio::time::timeout(WAIT, async {
        loop {
            if let Event::Chat { message, .. } = ev.recv().await.expect("events open") {
                return message.body;
            }
        }
    })
    .await
    .expect("chat in time")
}

/// Feeds node events to the registry until `done` holds.
async fn pump(rn: &RegistryNode, ev: &mut UnboundedReceiver<Event>, done: impl Fn(&Registry) -> bool) {
    tokio::time::timeout(WAIT, async {
        while !rn.with(&done) {
            let e = ev.recv().await.expect("events open");
            rn.handle(&e).await;
        }
    })
    .await
    .expect("registry converged in time")
}

fn say(line: &str) {
    println!("{line}");
}

#[tokio::test(flavor = "multi_thread")]
async fn pair_approve_handshake_revoke() {
    // The user: 24 words, kept on the phone, which approves.
    let seed = Seed::from_bytes([0x5a; 32]);
    let words = seed.phrase();
    let approver = Approver::new(Seed::from_words(&words).unwrap().user_key());
    let user = approver.user();
    say(&format!("user     24 words → user key {}", hex::encode(user.0)));

    // The phone certifies itself and opens the registry space.
    let phone_seed = [0x01; 32];
    let (phone, mut phone_ev) = node(phone_seed).await;
    let phone_key = *phone.endpoint_id().as_bytes();
    let mut reg = Registry::new(user);
    let own = approver
        .certify(
            &CertRequest {
                device: phone_key,
                kind: DeviceKind::Phone,
                caps: Caps::LOCAL_MODEL,
                name: "Pixel".into(),
            },
            now_secs(),
            None,
        )
        .unwrap();
    reg.add_cert(own).unwrap();
    let phone_rn = RegistryNode::join(phone.clone(), reg, vec![]).await.unwrap();

    // ── pair: the runner shows its ticket, the phone scans it ──
    let runner_seed = [0x02; 32];
    let (runner, mut runner_ev) = node(runner_seed).await;
    let ticket = runner.ticket().to_string();
    say(&format!("pair     runner shows {}…", &ticket[..24]));
    let mut cand = Candidate::new(&runner_seed, DeviceKind::Runner, Caps::RUNNER, "MacBook");
    runner.access().set_open(true); // the pairing window
    phone.add_ticket(&ticket.parse().unwrap());
    phone.access().allow(runner.endpoint_id());
    phone
        .send_chat(runner.endpoint_id(), PairMessage::Offer { user }.encode())
        .await
        .unwrap();
    let mut window = ScanWindow::new([7; 16], 0);
    let from_phone = next_chat(&mut runner_ev).await;
    let CandidateStep::Compare { reply: req, code } = cand.on_message(&phone_key, &from_phone, &mut window, 1).unwrap()
    else {
        panic!()
    };
    runner.send_chat(phone.endpoint_id(), req).await.unwrap();
    let PairMessage::Request(req) = PairMessage::decode(&next_chat(&mut phone_ev).await).unwrap() else {
        panic!()
    };
    assert_eq!(req.compare_code(&user), code, "both screens show the same code");
    assert!(cand.confirm().is_none());
    say(&format!("pair     code on both screens: {code}"));

    // ── approve ──
    let cert = approver.approve(&req, Caps::RUNNER, now_secs(), None).unwrap();
    phone_rn.publish_cert(cert.clone()).await.unwrap();
    let grant = PairMessage::Grant {
        cert,
        registry: phone_rn.with(Registry::export),
    };
    phone.send_chat(runner.endpoint_id(), grant.encode()).await.unwrap();
    let CandidateStep::Paired {
        cert: runner_cert,
        registry,
    } = cand.on_message(&phone_key, &next_chat(&mut runner_ev).await, &mut window, 2).unwrap()
    else {
        panic!("not paired")
    };
    runner.access().set_open(false);
    say(&format!(
        "approve  runner certified: {} B, caps {:?}",
        runner_cert.encode().len(),
        runner_cert.caps.names()
    ));
    let runner_rn = RegistryNode::join(runner.clone(), registry, vec![phone.endpoint_id()])
        .await
        .unwrap();
    assert!(runner_rn.with(|r| r.check(&phone_key, Caps::NONE, now_secs()).is_ok()));

    // ── the ARC, certified by the phone over BLE (no eNet on the ARC) ──
    let arc_seed = [0x03; 32];
    let arc_key = arc_proto::identity::ed25519_pk(&arc_seed);
    let arc_cert = approver
        .certify(
            &CertRequest {
                device: arc_key,
                kind: DeviceKind::Remote,
                caps: Caps::REMOTE,
                name: "ARC".into(),
            },
            now_secs(),
            None,
        )
        .unwrap();
    phone_rn.publish_cert(arc_cert.clone()).await.unwrap();
    pump(&runner_rn, &mut runner_ev, |r| r.cert(&arc_key).is_some()).await;
    say(&format!(
        "approve  ARC certified on the phone ({} B), seen by the runner",
        arc_cert.encode().len()
    ));

    // Presence.
    runner_rn.announce().await.unwrap();
    pump(&phone_rn, &mut phone_ev, |r| r.presence(&runner_cert.device).is_some()).await;
    assert!(phone_rn.is_online(&runner_cert.device, 60_000));
    say("presence runner online on the phone");

    // ── handshake: the ARC (initiator) ↔ the runner (responder) ──
    // The ARC knows only the user key (a firmware's view): an empty registry.
    let arc_view = Registry::new(user);
    let handshake = |runner_view: &Registry| {
        let (i, m1) = Initiator::start(&arc_seed, Some(arc_cert.encode())).unwrap();
        let (r, m2) = Responder::respond(&runner_seed, Some(runner_cert.encode()), &m1).unwrap();
        let (m3, _) = i
            .read_msg2(&m2, noise::trust(&arc_view, Caps::RUNNER, now_secs()))
            .unwrap();
        let mut refusal = None;
        let res = r.read_msg3(&m3, |p| {
            let c = noise::check(runner_view, p, Caps::REMOTE, now_secs());
            refusal = c.as_ref().err().cloned();
            c.is_ok()
        });
        (res.map(|_| ()), refusal)
    };
    let (res, _) = runner_rn.with(handshake);
    assert!(res.is_ok());
    say("noise    ARC → runner handshake accepted");

    // ── revoke the ARC on the phone ──
    let rev = approver.revoke(&arc_key, now_secs());
    assert_eq!(
        phone_rn.publish_revocation(rev).await.unwrap(),
        Change::Revoked(arc_key)
    );
    pump(&runner_rn, &mut runner_ev, |r| r.is_revoked(&arc_key)).await;
    say("revoke   ARC revoked on the phone, revocation reached the runner");
    let (res, refusal) = runner_rn.with(handshake);
    assert_eq!(res.unwrap_err(), arc_proto::Error::Untrusted);
    assert_eq!(refusal, Some(Refusal::Revoked));
    say("noise    ARC → runner handshake rejected: revoked");

    let status = runner_rn.with(|r| r.devices(now_secs()));
    assert_eq!(status.iter().filter(|d| d.status == Status::Current).count(), 2);

    phone.shutdown().await.unwrap();
    runner.shutdown().await.unwrap();
}

/// Removed and paired again: the newer certificate counts for eNet's access
/// list too, also after the next change of the list.
#[tokio::test(flavor = "multi_thread")]
async fn a_device_paired_again_is_let_in_again() {
    let approver = Approver::new(Seed::from_bytes([0x5b; 32]).user_key());
    let (node, _events) = node([0x11; 32]).await;
    let device = Identity::from_bytes([0x12; 32]).endpoint_id();
    let request = |device: [u8; 32]| CertRequest { device, kind: DeviceKind::Runner, caps: Caps::RUNNER, name: "Mac".into() };
    let at = now_secs();
    let rn = RegistryNode::join(node.clone(), Registry::new(approver.user()), vec![]).await.unwrap();
    let allowed = || node.access().allowed_peers().contains(&device);
    rn.publish_cert(approver.certify(&request(*device.as_bytes()), at, None).unwrap()).await.unwrap();
    assert!(allowed());
    rn.publish_revocation(approver.revoke(device.as_bytes(), at)).await.unwrap();
    assert!(!allowed());
    rn.publish_cert(approver.certify(&request(*device.as_bytes()), at + 1, None).unwrap()).await.unwrap();
    assert!(allowed());
    let other = *Identity::from_bytes([0x13; 32]).endpoint_id().as_bytes();
    rn.publish_cert(approver.certify(&request(other), at, None).unwrap()).await.unwrap();
    assert!(allowed());
}

/// The user's order to an ARC to keep an app (amendments 32): the ARC checks
/// it with the user key it pins, over the bytes it gets.
#[test]
fn an_app_for_the_arc_is_signed_by_the_user() {
    use ed25519_dalek::{Signature, VerifyingKey};
    let approver = Approver::new(Seed::from_bytes([0x5a; 32]).user_key());
    let user = VerifyingKey::from_bytes(&approver.user().0).unwrap();
    let (m, sig) = approver.sign_app(&[3; 32], "focus", 1, b"{}").unwrap();
    assert_eq!(m, arc_proto::app::install(&[3; 32], "focus", 1, b"{}").unwrap());
    let sig = Signature::from_bytes(&sig);
    user.verify_strict(&[b"arc/app/v1", &m[..]].concat(), &sig).unwrap();
    assert!(user.verify_strict(&m, &sig).is_err());
    assert!(approver.sign_app(&[3; 32], "Focus", 1, b"{}").is_err());
}
