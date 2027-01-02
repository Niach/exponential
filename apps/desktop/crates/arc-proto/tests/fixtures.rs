//! Generates `fixtures/proto/*.json` and fails when the files on disk drift.
//!
//! Bless (rewrite them) with:
//!
//! ```sh
//! ARC_PROTO_BLESS=1 cargo test -p arc-proto --test fixtures
//! ```
//!
//! Every input is fixed (seeds, P-256 scalar, Noise ephemerals), so the
//! vectors are a pure function of the code. Byte strings are lowercase hex.

use std::path::PathBuf;

use arc_proto::app;
use arc_proto::frame::{self, Close, Hello, Kind, Reassembler};
use arc_proto::identity::{self, IdentityRecord};
use arc_proto::local::{ArcApp, Local, Screen, Settings};
use arc_proto::noise::{HandshakePayload, Initiator, Responder, WaitsFor, PATTERN, PROLOGUE};
use arc_proto::pairing::{self, QrLink};
use arc_proto::relay::{forwards, kind_forwards, Direction, Envelope};
use arc_proto::sealed::{AgentOption, AppItem, AppName, Command, Event, GlanceItem, Priority, Sealed, State, VoiceItem};
use arc_proto::transport::{Receiver, Sender};
use arc_proto::Error;
use serde_json::{json, Value};

fn h(b: impl AsRef<[u8]>) -> String {
    hex::encode(b)
}

fn seq32(start: u8) -> [u8; 32] {
    std::array::from_fn(|i| start + i as u8)
}

fn refresh(input: Option<u32>, screen: Option<Screen>) -> Local {
    Local::DisplayRefresh {
        input,
        screen,
        icons: None,
    }
}

/// Amendments 22: an ARC that says how many icons it has.
fn refresh_icons() -> Local {
    Local::DisplayRefresh {
        input: Some(1),
        screen: Some(STOPWATCH),
        icons: Some(354),
    }
}

const STOPWATCH: Screen = Screen {
    w: 466,
    h: 466,
    round: true,
};
const RECT: Screen = Screen {
    w: 368,
    h: 448,
    round: false,
};

const ARC_SEED: u8 = 0x00; // 00 01 .. 1f
const ENDPOINT_SEED: u8 = 0x20; // 20 21 .. 3f
const ARC_EPHEMERAL: u8 = 0x40; // 40 41 .. 5f
const ENDPOINT_EPHEMERAL: u8 = 0x60; // 60 61 .. 7f
const P256_SK: [u8; 32] = [0x11; 32];

fn kind_name(k: Kind) -> &'static str {
    match k {
        Kind::Hello => "HELLO",
        Kind::Handshake => "HANDSHAKE",
        Kind::Sealed => "SEALED",
        Kind::Close => "CLOSE",
        Kind::Local => "LOCAL",
        Kind::Display => "DISPLAY",
        Kind::SealedAudio => "SEALED_AUDIO",
        Kind::Unknown(_) => "UNKNOWN",
    }
}

fn identity() -> Value {
    let seed = seq32(ARC_SEED);
    let rec = IdentityRecord::sign(&seed, &P256_SK).unwrap();
    let bytes = rec.encode();
    let back = IdentityRecord::decode(&bytes).unwrap();
    back.verify().unwrap();
    assert_eq!(back, rec);
    let mut bad_ver = bytes.clone();
    bad_ver[0] = 2;
    let mut flipped = bytes.clone();
    flipped[40] ^= 1;
    assert!(matches!(
        IdentityRecord::decode(&bytes[..bytes.len() - 1]),
        Err(Error::Malformed(_))
    ));
    assert_eq!(IdentityRecord::decode(&bad_ver), Err(Error::Version(2)));
    assert!(matches!(
        IdentityRecord::decode(&flipped).unwrap().verify(),
        Err(Error::BadSignature(_))
    ));
    json!({
        "description": "IdentityRecord of the ARC (docs/proto.md#identityrecord). ed_sig = Ed25519 over signed_bytes; p256_sig = ECDSA-P256-SHA256 (RFC 6979, DER) over signed_bytes. x25519_* = libsodium crypto_sign_ed25519_{sk,pk}_to_curve25519.",
        "ed25519_seed": h(seed),
        "ed25519_pk": h(rec.ed25519_pk),
        "x25519_sk": h(identity::ed25519_sk_to_x25519(&seed)),
        "x25519_pk": h(identity::ed25519_pk_to_x25519(&rec.ed25519_pk).unwrap()),
        "p256_sk": h(P256_SK),
        "p256_pk": h(rec.p256_pk),
        "signed_bytes": h(identity::signed_bytes(&rec.ed25519_pk, &rec.p256_pk)),
        "ed_sig": h(rec.ed_sig),
        "p256_sig": h(&rec.p256_sig),
        "record": h(&bytes),
        "record_len": bytes.len(),
        "invalid": [
            { "name": "truncated", "record": h(&bytes[..bytes.len() - 1]), "error": "malformed" },
            { "name": "bad_version", "record": h(&bad_ver), "error": "version" },
            { "name": "flipped_p256_pk_byte", "record": h(&flipped), "error": "bad_signature" },
        ],
    })
}

fn frames() -> Value {
    let multi: Vec<u8> = (0..600u32).map(|i| (i % 251) as u8).collect();
    let small_mtu: Vec<u8> = (0..40u8).collect();
    let local = Local::Trust {
        keys: vec![identity::ed25519_pk(&seq32(ENDPOINT_SEED))],
    }
    .encode()
    .unwrap();
    let cases: Vec<(&str, Kind, u8, Vec<u8>, u16)> = vec![
        ("hello", Kind::Hello, 0, Hello::default().encode(), 247),
        ("handshake_32", Kind::Handshake, 1, seq32(0x80).to_vec(), 247),
        ("sealed_short", Kind::Sealed, 2, (0..30u8).collect(), 247),
        ("close", Kind::Close, 3, Close { code: 0 }.encode(), 247),
        ("local_trust", Kind::Local, 4, local, 247),
        ("display", Kind::Display, 5, b"\x01\x02\x03display".to_vec(), 247),
        ("sealed_audio", Kind::SealedAudio, 6, (0..60u8).collect(), 247),
        ("empty_body", Kind::Sealed, 7, vec![], 247),
        ("multi_fragment_600_mtu247", Kind::Sealed, 255, multi, 247),
        ("multi_fragment_40_mtu23", Kind::Handshake, 9, small_mtu, 23),
    ];
    let cases: Vec<Value> = cases
        .into_iter()
        .map(|(name, kind, seq, body, mtu)| {
            let frags = frame::fragment(kind, seq, &body, mtu).unwrap();
            let mut r = Reassembler::new();
            let mut out = None;
            for f in &frags {
                out = r.push(f).unwrap();
            }
            assert_eq!(out.unwrap().body, body);
            json!({
                "name": name,
                "kind": kind.to_u8(),
                "kind_name": kind_name(kind),
                "seq": seq,
                "att_mtu": mtu,
                "body": h(&body),
                "fragments": frags.iter().map(h).collect::<Vec<_>>(),
            })
        })
        .collect();

    // Reassembly: each step = one GATT value fed to a fresh-per-case
    // reassembler and the expected outcome.
    let a = frame::fragment(Kind::Local, 3, &[0xaa; 40], 23).unwrap(); // 3 fragments
    let b = frame::fragment(Kind::Local, 4, &[0xbb; 10], 23).unwrap(); // 1 fragment
    let c = frame::fragment(Kind::Local, 5, &[0xcc; 40], 23).unwrap(); // 3 fragments
    let mut big = vec![vec![frame::FIRST | 3, 0]];
    big[0].extend_from_slice(&[0; 4000]);
    big.push([&[frame::LAST | 3, 0][..], &[0; 97][..]].concat());
    let reassembly = vec![
        ("in_order", vec![a[0].clone(), a[1].clone(), a[2].clone()]),
        ("lost_first", vec![a[1].clone(), a[2].clone(), b[0].clone()]),
        (
            "lost_last_then_next_first",
            vec![a[0].clone(), a[1].clone(), b[0].clone()],
        ),
        ("seq_mismatch", vec![a[0].clone(), c[1].clone(), a[1].clone()]),
        ("over_4096", big),
    ];
    let reassembly: Vec<Value> = reassembly
        .into_iter()
        .map(|(name, values)| {
            let mut r = Reassembler::new();
            let steps: Vec<Value> = values
                .iter()
                .map(|v| {
                    let mut step = json!({ "value": h(v) });
                    match r.push(v) {
                        Ok(None) => step["result"] = json!("pending"),
                        Ok(Some(m)) => {
                            step["result"] = json!("message");
                            step["kind"] = json!(m.kind.to_u8());
                            step["seq"] = json!(m.seq);
                            step["body"] = json!(h(&m.body));
                        }
                        Err(Error::Gap) => step["result"] = json!("gap"),
                        Err(Error::TooLarge(_)) => step["result"] = json!("too_large"),
                        Err(e) => panic!("{e}"),
                    }
                    step
                })
                .collect();
            json!({ "name": name, "steps": steps, "dropped": r.dropped() })
        })
        .collect();

    let hello = Hello::default();
    json!({
        "description": "Link frames (docs/proto.md#link-frames): hdr (bit7 FIRST, bit6 LAST, bits0-5 kind) | seq | body. Fragments carry at most att_mtu - 3 bytes. `reassembly` feeds `steps` in order to one fresh reassembler; result is pending | message | gap | too_large; `dropped` = partly reassembled messages discarded by the end (stray continuations report gap but don't count).",
        "hello": { "proto_ver": hello.proto_ver, "max_msg": hello.max_msg, "features": hello.features, "body": h(hello.encode()) },
        "hello_features_set": { "proto_ver": 1, "max_msg": 4096, "features": 0x0102_0304u32, "body": h(Hello { proto_ver: 1, max_msg: 4096, features: 0x0102_0304 }.encode()) },
        "cases": cases,
        "reassembly": reassembly,
    })
}

struct Handshake {
    json: Value,
    k1: [u8; 32],
    k2: [u8; 32],
}

fn handshake() -> Handshake {
    let (arc, ep) = (seq32(ARC_SEED), seq32(ENDPOINT_SEED));
    let (arc_e, ep_e) = (seq32(ARC_EPHEMERAL), seq32(ENDPOINT_EPHEMERAL));
    let (arc_pk, ep_pk) = (identity::ed25519_pk(&arc), identity::ed25519_pk(&ep));
    let (i, msg1) = Initiator::start_with_ephemeral(&arc, None, &arc_e).unwrap();
    let (r, msg2) = Responder::respond_with_ephemeral(&ep, None, &msg1, &ep_e).unwrap();
    let (msg3, a) = i.read_msg2(&msg2, |p| p.ed25519_pk == ep_pk).unwrap();
    let b = r.read_msg3(&msg3, |p| p.ed25519_pk == arc_pk).unwrap();
    assert_eq!(a.handshake_hash, b.handshake_hash);
    let (k1, k2) = (a.transport.send.key(), a.transport.recv.key());
    assert_eq!((b.transport.recv.key(), b.transport.send.key()), (k1, k2));

    // Cross-check the split and nonce layout against snow's own transport.
    let mut si = snow_state(&arc, &arc_e, true);
    let mut sr = snow_state(&ep, &ep_e, false);
    let mut buf = [0u8; 1024];
    let mut pl = [0u8; 1024];
    let n = si.write_message(&[], &mut buf).unwrap();
    sr.read_message(&buf[..n], &mut pl).unwrap();
    let n = sr
        .write_message(
            &HandshakePayload {
                ed25519_pk: ep_pk,
                cert: None,
                waits_for: WaitsFor::Unsaid,
                sealed_screens: false,
                pictures: false,
                whole_asks: false,
            }
            .encode(),
            &mut buf,
        )
        .unwrap();
    assert_eq!(&buf[..n], &msg2[..]);
    si.read_message(&buf[..n], &mut pl).unwrap();
    let n = si
        .write_message(
            &HandshakePayload {
                ed25519_pk: arc_pk,
                cert: None,
                waits_for: WaitsFor::Unsaid,
                sealed_screens: false,
                pictures: false,
                whole_asks: false,
            }
            .encode(),
            &mut buf,
        )
        .unwrap();
    assert_eq!(&buf[..n], &msg3[..]);
    sr.read_message(&buf[..n], &mut pl).unwrap();
    let ti = si.into_stateless_transport_mode().unwrap();
    let mut ours = Sender::new(&k1);
    for ctr in 0..3u64 {
        let sealed = ours.seal(b"cross-check").unwrap();
        let n = ti.write_message(ctr, b"cross-check", &mut buf).unwrap();
        assert_eq!(&sealed[8..], &buf[..n]);
    }

    // msg3 with what a newer ARC puts into its payload (amendments 30).
    let msg3_with = |payload: &[u8], waits_for: WaitsFor| -> Value {
        let mut si = snow_state(&arc, &arc_e, true);
        let (mut buf, mut pl) = ([0u8; 1024], [0u8; 1024]);
        si.write_message(&[], &mut buf).unwrap();
        si.read_message(&msg2, &mut pl).unwrap();
        let n = si.write_message(payload, &mut buf).unwrap();
        let (r, again) = Responder::respond_with_ephemeral(&ep, None, &msg1, &ep_e).unwrap();
        assert_eq!(again, msg2);
        let b = r.read_msg3(&buf[..n], |p| p.ed25519_pk == arc_pk).unwrap();
        assert_eq!(b.peer.waits_for, waits_for);
        assert_eq!((b.transport.recv.key(), b.transport.send.key()), (k1, k2));
        with_key_3(
            json!({ "msg3_payload": h(payload), "msg3": h(&buf[..n]), "handshake_hash": h(b.handshake_hash) }),
            waits_for,
        )
    };
    let waits = HandshakePayload {
        ed25519_pk: arc_pk,
        cert: None,
        waits_for: WaitsFor::Turn(7),
        sealed_screens: false,
        pictures: false,
        whole_asks: false,
    }
    .encode();
    let (i, _) = Initiator::start_with_ephemeral(&arc, None, &arc_e).unwrap();
    let (ours, _) = i.waits_for(WaitsFor::Turn(7)).read_msg2(&msg2, |_| true).unwrap();
    let with_waits = msg3_with(&waits, WaitsFor::Turn(7));
    assert_eq!(with_waits["msg3"], h(&ours));
    let nothing = HandshakePayload {
        ed25519_pk: arc_pk,
        cert: None,
        waits_for: WaitsFor::Nothing,
        sealed_screens: false,
        pictures: false,
        whole_asks: false,
    }
    .encode();
    // One more key than a decoder knows: `5: "a"`.
    let mut later = waits.clone();
    later[0] += 1;
    later.extend([0x05, 0x61, b'a']);

    // Amendments 31: both sides say so, the ARC in msg3 and the endpoint in msg2.
    let (i, _) = Initiator::start_with_ephemeral(&arc, None, &arc_e).unwrap();
    let (r, msg2_31) =
        Responder::respond_sealing_screens_with_ephemeral(&ep, None, &msg1, &ep_e).unwrap();
    let (msg3_31, a31) = i.sealed_screens().read_msg2(&msg2_31, |_| true).unwrap();
    let b31 = r.read_msg3(&msg3_31, |_| true).unwrap();
    assert!(a31.peer.sealed_screens && b31.peer.sealed_screens);
    assert_eq!(
        a31.transport.send.key(),
        k1,
        "the payloads don't change the keys"
    );
    let ability = |ed25519_pk| {
        h(HandshakePayload {
            ed25519_pk,
            cert: None,
            waits_for: WaitsFor::Unsaid,
            sealed_screens: true,
            pictures: false,
            whole_asks: false,
        }
        .encode())
    };
    let sealed_screens = json!({
        "description": "Amendments 31 (#ARC-115): the same handshake when both sides know key 4 (uint, a bit field). Bit 0 in msg3 = the ARC takes screens as sealed SCREEN; in msg2 = the endpoint sends them only so to such an ARC, which then refuses plain DISPLAY. Other bits, and a value that is no uint, are ignored. k1 and k2 stay the same.",
        "msg2_payload": ability(ep_pk), "msg2": h(&msg2_31),
        "msg3_payload": ability(arc_pk), "msg3": h(&msg3_31),
        "handshake_hash": h(b31.handshake_hash),
    });

    // Amendments 34: the ARC paints pictures, said in msg3 only.
    let (i, _) = Initiator::start_with_ephemeral(&arc, None, &arc_e).unwrap();
    let (r, _) = Responder::respond_sealing_screens_with_ephemeral(&ep, None, &msg1, &ep_e).unwrap();
    let (msg3_34, _) = i.pictures().read_msg2(&msg2_31, |_| true).unwrap();
    let b34 = r.read_msg3(&msg3_34, |_| true).unwrap();
    assert!(b34.peer.sealed_screens && b34.peer.pictures);
    assert_eq!(b34.transport.recv.key(), k1);
    let pictures = json!({
        "description": "Amendments 34 (#ARC-134): the handshake of `sealed_screens` with an ARC that paints pictures: key 4 of msg3 also has bit 1. Bit 1 implies bit 0. msg2 is that of `sealed_screens`.",
        "msg3_payload": h(HandshakePayload { ed25519_pk: arc_pk, cert: None, waits_for: WaitsFor::Unsaid, sealed_screens: true, pictures: true, whole_asks: false }.encode()),
        "msg3": h(&msg3_34),
        "handshake_hash": h(b34.handshake_hash),
    });

    let json = json!({
        "description": "Noise_XX_25519_ChaChaPoly_BLAKE2b, prologue \"arc/noise/v1\", ARC = initiator (docs/proto.md#handshake). Static keys = X25519 form of the ed25519 seeds; ephemerals fixed (test only). msg2/msg3 payloads = CBOR {1: ed25519_pk} (no cert). k1 = ARC -> endpoint, k2 = endpoint -> ARC (raw Split, 32 B each).",
        "pattern": PATTERN,
        "prologue": h(PROLOGUE),
        "arc": {
            "ed25519_seed": h(arc), "ed25519_pk": h(arc_pk),
            "static_sk": h(identity::ed25519_sk_to_x25519(&arc)), "static_pk": h(identity::ed25519_pk_to_x25519(&arc_pk).unwrap()),
            "ephemeral_sk": h(arc_e),
        },
        "endpoint": {
            "ed25519_seed": h(ep), "ed25519_pk": h(ep_pk),
            "static_sk": h(identity::ed25519_sk_to_x25519(&ep)), "static_pk": h(identity::ed25519_pk_to_x25519(&ep_pk).unwrap()),
            "ephemeral_sk": h(ep_e),
        },
        "msg1": h(&msg1),
        "msg2_payload": h(HandshakePayload { ed25519_pk: ep_pk, cert: None, waits_for: WaitsFor::Unsaid, sealed_screens: false, pictures: false, whole_asks: false }.encode()),
        "msg2": h(&msg2),
        "msg3_payload": h(HandshakePayload { ed25519_pk: arc_pk, cert: None, waits_for: WaitsFor::Unsaid, sealed_screens: false, pictures: false, whole_asks: false }.encode()),
        "msg3": h(&msg3),
        "msg3_variants": {
            "description": "Amendments 30 (#ARC-109): the same handshake with more in msg3's payload. Key 3 (uint) = the turn the ARC still waits for the answer to, null = for none; the agent works on. Without it (msg3 above; an older ARC, or one that just restarted) an unanswered turn ends. `waits_for` is there exactly when key 3 is. An unknown key (here 5) is ignored. k1 and k2 stay the same.",
            "waits_for": with_waits,
            "waits_for_nothing": msg3_with(&nothing, WaitsFor::Nothing),
            "waits_for_and_unknown_key": msg3_with(&later, WaitsFor::Turn(7)),
        },
        "sealed_screens": sealed_screens,
        "pictures": pictures,
        "handshake_hash": h(a.handshake_hash),
        "k1": h(k1),
        "k2": h(k2),
    });
    Handshake { json, k1, k2 }
}

fn snow_state(seed: &[u8; 32], e: &[u8; 32], initiator: bool) -> snow::HandshakeState {
    let sk = identity::ed25519_sk_to_x25519(seed);
    let b = snow::Builder::new(PATTERN.parse().unwrap())
        .local_private_key(&sk)
        .unwrap()
        .prologue(PROLOGUE)
        .unwrap()
        .fixed_ephemeral_key_for_testing_only(e);
    if initiator {
        b.build_initiator().unwrap()
    } else {
        b.build_responder().unwrap()
    }
}

fn transport(hs: &Handshake) -> Value {
    // ARC -> endpoint under k1: counters 0..=70, a few listed.
    let mut s = Sender::new(&hs.k1);
    let plain = |ctr: u64| -> Vec<u8> {
        match ctr {
            0 => Sealed::Command(Command::TalkStart { turn: 1 }).encode().unwrap(),
            1 => Sealed::Audio {
                stream: 0,
                seq: 0,
                opus: vec![0xf8, 0xff, 0xfe],
            }
            .encode()
            .unwrap(),
            2 => Sealed::AudioEnd { stream: 0, frames: 1 }.encode().unwrap(),
            3 => Sealed::Command(Command::TalkEnd { turn: 1, frames: None }).encode().unwrap(),
            n => vec![n as u8],
        }
    };
    let all: Vec<(Vec<u8>, Vec<u8>)> = (0..=70u64)
        .map(|ctr| {
            let p = plain(ctr);
            (s.seal(&p).unwrap(), p)
        })
        .collect();
    let listed = [0u64, 1, 2, 3, 66, 70];
    let messages: Vec<Value> = listed
        .iter()
        .map(|&c| json!({ "ctr": c, "plaintext": h(&all[c as usize].1), "message": h(&all[c as usize].0) }))
        .collect();

    let mut tampered = all[70].0.clone();
    *tampered.last_mut().unwrap() ^= 0x01;
    let order: Vec<(&str, Vec<u8>)> = vec![
        ("ctr 2 first", all[2].0.clone()),
        ("ctr 0 late", all[0].0.clone()),
        ("ctr 0 replayed", all[0].0.clone()),
        ("ctr 1 late", all[1].0.clone()),
        ("ctr 66 jumps ahead", all[66].0.clone()),
        ("ctr 3 = 66 - 63, last slot in window", all[3].0.clone()),
        ("ctr 2 = 66 - 64, out of window", all[2].0.clone()),
        ("ctr 70 tag flipped", tampered),
        (
            "ctr 70 genuine (a forgery does not burn the counter)",
            all[70].0.clone(),
        ),
        ("truncated (< 24 B)", all[70].0[..23].to_vec()),
    ];
    let mut r = Receiver::new(&hs.k1);
    let receive: Vec<Value> = order
        .into_iter()
        .map(|(name, m)| {
            let mut step = json!({ "name": name, "message": h(&m) });
            match r.open(&m) {
                Ok(p) => {
                    step["result"] = json!("ok");
                    step["plaintext"] = json!(h(p));
                }
                Err(Error::Replay(_)) => step["result"] = json!("replay"),
                Err(Error::Decrypt) => step["result"] = json!("decrypt"),
                Err(Error::Malformed(_)) => step["result"] = json!("malformed"),
                Err(e) => panic!("{e}"),
            }
            step
        })
        .collect();

    // Endpoint -> ARC under k2.
    let mut s2 = Sender::new(&hs.k2);
    let mut r2 = Receiver::new(&hs.k2);
    let back: Vec<Value> = [
        Sealed::Event(Event::State { s: State::Listening }),
        Sealed::Audio {
            stream: 0x80,
            seq: 0,
            opus: vec![0xf8, 0xff, 0xfe],
        },
        Sealed::Event(Event::Reply {
            turn: 1,
            text: "Done.".into(),
        }),
    ]
    .iter()
    .enumerate()
    .map(|(ctr, p)| {
        let p = p.encode().unwrap();
        let m = s2.seal(&p).unwrap();
        assert_eq!(r2.open(&m).unwrap(), p);
        json!({ "ctr": ctr, "plaintext": h(&p), "message": h(&m) })
    })
    .collect();

    json!({
        "description": "Transport messages (docs/proto.md#transport): ctr u64 LE | ChaCha20-Poly1305-IETF(k, nonce = 00000000 || ctr LE, aad = empty). Keys from handshake.json. `receive` feeds messages in order to one fresh receiver (k1); result is ok | replay | decrypt | malformed.",
        "k1": h(hs.k1),
        "k2": h(hs.k2),
        "arc_to_endpoint": messages,
        "receive": receive,
        "endpoint_to_arc": back,
    })
}

fn cbor() -> Value {
    let ep_pk = identity::ed25519_pk(&seq32(ENDPOINT_SEED));
    let arc_pk = identity::ed25519_pk(&seq32(ARC_SEED));

    let sealed = |name: &str, fields: Value, s: Sealed| -> Value {
        let b = s.encode().unwrap();
        assert_eq!(Sealed::decode(&b).unwrap(), s);
        json!({ "name": name, "fields": fields, "link_kind": s.link_kind().to_u8(), "plaintext": h(b) })
    };
    let commands = vec![
        sealed(
            "talk.start",
            json!({"t": "talk.start", "turn": 1}),
            Sealed::Command(Command::TalkStart { turn: 1 }),
        ),
        sealed(
            "talk.end",
            json!({"t": "talk.end", "turn": 1}),
            Sealed::Command(Command::TalkEnd { turn: 1, frames: None }),
        ),
        // Amendments 28 (#ARC-94).
        sealed(
            "talk.end_frames",
            json!({"t": "talk.end", "turn": 1, "frames": 170}),
            Sealed::Command(Command::TalkEnd {
                turn: 1,
                frames: Some(170),
            }),
        ),
        sealed(
            "talk.cancel",
            json!({"t": "talk.cancel", "turn": 300}),
            Sealed::Command(Command::TalkCancel { turn: 300 }),
        ),
        sealed(
            "ask.answer",
            json!({"t": "ask.answer", "ask": "a-7", "option": 1, "turn": 2}),
            Sealed::Command(Command::AskAnswer {
                ask: "a-7".into(),
                option: 1,
                turn: Some(2),
            }),
        ),
        sealed(
            "ask.answer_no_turn",
            json!({"t": "ask.answer", "ask": "a-7", "option": 0}),
            Sealed::Command(Command::AskAnswer {
                ask: "a-7".into(),
                option: 0,
                turn: None,
            }),
        ),
        sealed("ping", json!({"t": "ping"}), Sealed::Command(Command::Ping)),
        // Amendments 13 (#ARC-19/#ARC-20): the voice wizard and preview.
        sealed(
            "voice.new",
            json!({"t": "voice.new", "wizard": 3, "lang": "de"}),
            Sealed::Command(Command::VoiceNew {
                wizard: 3,
                lang: "de".into(),
            }),
        ),
        sealed(
            "voice.rec.start",
            json!({"t": "voice.rec.start", "wizard": 3, "line": 0}),
            Sealed::Command(Command::VoiceRecStart { wizard: 3, line: 0 }),
        ),
        sealed(
            "voice.rec.end",
            json!({"t": "voice.rec.end", "wizard": 3, "line": 0}),
            Sealed::Command(Command::VoiceRecEnd { wizard: 3, line: 0 }),
        ),
        sealed(
            "voice.make",
            json!({"t": "voice.make", "wizard": 3}),
            Sealed::Command(Command::VoiceMake { wizard: 3 }),
        ),
        sealed(
            "voice.cancel",
            json!({"t": "voice.cancel", "wizard": 3}),
            Sealed::Command(Command::VoiceCancel { wizard: 3 }),
        ),
        sealed(
            "voice.preview",
            json!({"t": "voice.preview", "voice": "builtin"}),
            Sealed::Command(Command::VoicePreview {
                voice: "builtin".into(),
            }),
        ),
        // Amendments 15 (#ARC-34): input on painted surfaces.
        sealed(
            "display.tap",
            json!({"t": "display.tap", "surface": 4_000_000_001u32, "frame": 258, "el": 2}),
            Sealed::Command(Command::DisplayTap {
                surface: 4_000_000_001,
                frame: Some(258),
                el: 2,
                n: None,
            }),
        ),
        // Amendments 36: a tap with its number.
        sealed(
            "display.tap_n",
            json!({"t": "display.tap", "surface": 4_000_000_001u32, "frame": 258, "el": 2, "n": 70_000}),
            Sealed::Command(Command::DisplayTap {
                surface: 4_000_000_001,
                frame: Some(258),
                el: 2,
                n: Some(70_000),
            }),
        ),
        sealed(
            "display.close",
            json!({"t": "display.close", "surface": 4_000_000_001u32}),
            Sealed::Command(Command::DisplayClose { surface: 4_000_000_001 }),
        ),
        // Amendments 34 (#ARC-134): pictures.
        sealed(
            "pic.get",
            json!({"t": "pic.get", "id": 4_022_250_974u32, "off": 960, "n": 8}),
            Sealed::Command(Command::PicGet { id: 0xefbe_adde, off: 960, n: 8 }),
        ),
        sealed(
            "pic.bad",
            json!({"t": "pic.bad", "id": 4_022_250_974u32}),
            Sealed::Command(Command::PicBad { id: 0xefbe_adde }),
        ),
        // Amendments 35 (#ARC-67).
        sealed(
            "apps.open",
            json!({"t": "apps.open", "id": "exponential-time-tracker"}),
            Sealed::Command(Command::AppsOpen { id: "exponential-time-tracker".into() }),
        ),
    ];
    let events = vec![
        sealed(
            "state",
            json!({"t": "state", "s": "thinking"}),
            Sealed::Event(Event::State { s: State::Thinking }),
        ),
        sealed(
            "reply",
            json!({"t": "reply", "turn": 1, "text": "Merged. CI is green."}),
            Sealed::Event(Event::Reply {
                turn: 1,
                text: "Merged. CI is green.".into(),
            }),
        ),
        sealed(
            "ask",
            json!({"t": "ask", "ask": "a-7", "text": "Ship it?", "options": ["Yes", "Not now"]}),
            Sealed::Event(Event::Ask {
                ask: "a-7".into(),
                text: "Ship it?".into(),
                options: vec!["Yes".into(), "Not now".into()],
            }),
        ),
        sealed(
            "ask_done",
            json!({"t": "ask.done", "ask": "a-7"}),
            Sealed::Event(Event::AskDone { ask: "a-7".into() }),
        ),
        sealed(
            "asks_open",
            json!({"t": "asks.open", "asks": ["a-7", "a-8"]}),
            Sealed::Event(Event::AsksOpen {
                asks: vec!["a-7".into(), "a-8".into()],
            }),
        ),
        sealed(
            "asks_open_none",
            json!({"t": "asks.open", "asks": []}),
            Sealed::Event(Event::AsksOpen { asks: vec![] }),
        ),
        sealed(
            "notify",
            json!({"t": "notify", "title": "CI", "text": "Build failed", "priority": 2}),
            Sealed::Event(Event::Notify {
                title: Some("CI".into()),
                text: "Build failed".into(),
                priority: Priority::High,
            }),
        ),
        sealed(
            "notify_no_title",
            json!({"t": "notify", "text": "Hi", "priority": 1}),
            Sealed::Event(Event::Notify {
                title: None,
                text: "Hi".into(),
                priority: Priority::Normal,
            }),
        ),
        sealed("pong", json!({"t": "pong"}), Sealed::Event(Event::Pong)),
        sealed(
            "transcript",
            json!({"t": "transcript", "turn": 3, "text": "ship the", "final": false}),
            Sealed::Event(Event::Transcript {
                turn: 3,
                text: "ship the".into(),
                is_final: false,
            }),
        ),
        sealed(
            "transcript_final",
            json!({"t": "transcript", "turn": 3, "text": "ship the fix", "final": true}),
            Sealed::Event(Event::Transcript {
                turn: 3,
                text: "ship the fix".into(),
                is_final: true,
            }),
        ),
        sealed(
            "glance_tasks",
            json!({"t": "glance", "g": "tasks", "items": [
                {"title": "Pair the ARC", "state": "doing", "meta": "ARC-4"},
                {"title": "Glance screens", "state": "todo"},
            ]}),
            Sealed::Event(Event::Glance {
                g: "tasks".into(),
                items: vec![
                    GlanceItem {
                        title: "Pair the ARC".into(),
                        state: "doing".into(),
                        meta: Some("ARC-4".into()),
                    },
                    GlanceItem {
                        title: "Glance screens".into(),
                        state: "todo".into(),
                        meta: None,
                    },
                ],
            }),
        ),
        sealed(
            "glance_ci",
            json!({"t": "glance", "g": "ci", "items": [{"title": "main", "state": "passed", "meta": "2m"}]}),
            Sealed::Event(Event::Glance {
                g: "ci".into(),
                items: vec![GlanceItem {
                    title: "main".into(),
                    state: "passed".into(),
                    meta: Some("2m".into()),
                }],
            }),
        ),
        // Amendments 13: the voice list and the wizard (synthetic names only).
        sealed(
            "voices",
            json!({"t": "voices", "items": [{"id": "builtin", "name": "Standard", "lang": "auto"}, {"id": "0123456789abcdef", "name": "My voice", "lang": "de"}], "default": "builtin"}),
            Sealed::Event(Event::Voices {
                items: vec![
                    VoiceItem {
                        id: "builtin".into(),
                        name: "Standard".into(),
                        lang: "auto".into(),
                    },
                    VoiceItem {
                        id: "0123456789abcdef".into(),
                        name: "My voice".into(),
                        lang: "de".into(),
                    },
                ],
                default: "builtin".into(),
            }),
        ),
        sealed(
            "voice.lines",
            json!({"t": "voice.lines", "wizard": 3, "lang": "en", "lines": ["Hi, it's me.", "Thanks a lot!"]}),
            Sealed::Event(Event::VoiceLines {
                wizard: 3,
                lang: "en".into(),
                lines: vec!["Hi, it's me.".into(), "Thanks a lot!".into()],
            }),
        ),
        sealed(
            "voice.take_ok",
            json!({"t": "voice.take", "wizard": 3, "line": 0, "ok": true}),
            Sealed::Event(Event::VoiceTake {
                wizard: 3,
                line: 0,
                ok: true,
                reason: None,
            }),
        ),
        sealed(
            "voice.take_quiet",
            json!({"t": "voice.take", "wizard": 3, "line": 1, "ok": false, "reason": "quiet"}),
            Sealed::Event(Event::VoiceTake {
                wizard: 3,
                line: 1,
                ok: false,
                reason: Some("quiet".into()),
            }),
        ),
        sealed(
            "voice.making",
            json!({"t": "voice.making", "wizard": 3}),
            Sealed::Event(Event::VoiceMaking { wizard: 3 }),
        ),
        sealed(
            "voice.done",
            json!({"t": "voice.done", "wizard": 3, "voice": "0123456789abcdef", "name": "My voice"}),
            Sealed::Event(Event::VoiceDone {
                wizard: 3,
                voice: "0123456789abcdef".into(),
                name: "My voice".into(),
            }),
        ),
        sealed(
            "voice.failed",
            json!({"t": "voice.failed", "wizard": 3, "reason": "takes"}),
            Sealed::Event(Event::VoiceFailed {
                wizard: 3,
                reason: "takes".into(),
            }),
        ),
        // Amendments 15.
        sealed(
            "display.ack",
            json!({"t": "display.ack", "surface": 4_000_000_001u32, "frame": 258, "el": 2, "ok": true}),
            Sealed::Event(Event::DisplayAck {
                surface: 4_000_000_001,
                frame: 258,
                el: 2,
                ok: true,
                n: None,
            }),
        ),
        // Amendments 36.
        sealed(
            "display.ack_n",
            json!({"t": "display.ack", "surface": 4_000_000_001u32, "frame": 258, "el": 2, "ok": true, "n": 70_000}),
            Sealed::Event(Event::DisplayAck {
                surface: 4_000_000_001,
                frame: 258,
                el: 2,
                ok: true,
                n: Some(70_000),
            }),
        ),
        sealed(
            "display.ack_stale",
            json!({"t": "display.ack", "surface": 7, "frame": 0, "el": 0, "ok": false}),
            Sealed::Event(Event::DisplayAck {
                surface: 7,
                frame: 0,
                el: 0,
                ok: false,
                n: None,
            }),
        ),
        // Amendments 34.
        sealed(
            "pic.part",
            json!({"t": "pic.part", "id": 4_022_250_974u32, "size": 964, "off": 960, "d": "01020304"}),
            Sealed::Event(Event::PicPart {
                id: 0xefbe_adde,
                size: 964,
                off: 960,
                d: vec![1, 2, 3, 4],
            }),
        ),
        sealed(
            "pic.none",
            json!({"t": "pic.none", "id": 4_022_250_974u32}),
            Sealed::Event(Event::PicNone { id: 0xefbe_adde }),
        ),
        // Amendments 35 (#ARC-67).
        sealed(
            "apps.on",
            json!({"t": "apps.on", "apps": [{"id": "exponential-counter", "name": "Zähler"}, {"id": "exponential-time-tracker", "name": "Time tracker"}]}),
            Sealed::Event(Event::AppsOn {
                apps: vec![
                    AppName { id: "exponential-counter".into(), name: "Zähler".into() },
                    AppName { id: "exponential-time-tracker".into(), name: "Time tracker".into() },
                ],
            }),
        ),
        sealed("apps.on_none", json!({"t": "apps.on", "apps": []}), Sealed::Event(Event::AppsOn { apps: vec![] })),
    ];
    let audio = vec![
        sealed(
            "audio_voice_take",
            json!({"stream": 1, "seq": 0, "opus": "f8fffe"}),
            Sealed::Audio {
                stream: 1,
                seq: 0,
                opus: vec![0xf8, 0xff, 0xfe],
            },
        ),
        sealed(
            "audio_mic",
            json!({"stream": 0, "seq": 258, "opus": "f8fffe"}),
            Sealed::Audio {
                stream: 0,
                seq: 258,
                opus: vec![0xf8, 0xff, 0xfe],
            },
        ),
        sealed(
            "audio_end_tts",
            json!({"stream": 128, "frames": 51}),
            Sealed::AudioEnd {
                stream: 0x80,
                frames: 51,
            },
        ),
    ];

    // Must decode to Unknown and be ignored.
    let unknown_event = {
        let mut b = vec![0x11];
        ciborium::into_writer(
            &ciborium::Value::Map(vec![
                (ciborium::Value::Text("t".into()), ciborium::Value::Text("dance".into())),
                (ciborium::Value::Text("x".into()), ciborium::Value::Integer(1.into())),
            ]),
            &mut b,
        )
        .unwrap();
        assert_eq!(
            Sealed::decode(&b).unwrap(),
            Sealed::Event(Event::Unknown("dance".into()))
        );
        b
    };
    // Amendments 31: a DISPLAY message as it is, here the longest one too.
    let longest = vec![0x5a; arc_proto::sealed::MAX_SCREEN];
    assert_eq!(
        1 + longest.len() + arc_proto::transport::OVERHEAD,
        arc_proto::frame::MAX_MESSAGE
    );
    assert!(Sealed::Screen(vec![0; longest.len() + 1]).encode().is_err());
    assert_eq!(
        Sealed::decode(&Sealed::Screen(longest.clone()).encode().unwrap()).unwrap(),
        Sealed::Screen(longest)
    );
    let screens = vec![sealed(
        "screen",
        json!({"message": "010203"}),
        Sealed::Screen(vec![1, 2, 3]),
    )];
    let ignored = vec![
        json!({ "name": "unknown_type", "plaintext": h([0x7e, 0x01, 0x02]) }),
        json!({ "name": "unknown_event_t", "plaintext": h(unknown_event) }),
    ];

    let local = |name: &str, fields: Value, l: Local| -> Value {
        let b = l.encode().unwrap();
        assert_eq!(Local::decode(&b).unwrap(), l);
        json!({ "name": name, "fields": fields, "body": h(b) })
    };
    // #ARC-5 Cert v1 (151 + 3 B, name "arc") and Revocation v1 (137 B):
    // opaque byte strings to arc-proto; their contents are registry.md's.
    let user = seq32(0xa0);
    let cert: Vec<u8> = (0..154u32).map(|i| i as u8).collect();
    let rev: Vec<u8> = (0..137u32).map(|i| (i as u8).wrapping_mul(3)).collect();
    // Amendments 32: the user's signed orders to keep an app and to drop it.
    let user_key = ed25519_dalek::SigningKey::from_bytes(&seq32(0x60));
    let begin = |m: Vec<u8>| -> Local {
        use ed25519_dalek::Signer;
        let sig = user_key.sign(&app::signed_bytes(&m)).to_bytes();
        Local::AppBegin { m, sig }
    };
    let app_file = br#"{"format":7}"#;
    let install = begin(app::install(&arc_pk, "focus", 2, app_file).unwrap());
    let begin_case = |name: &str, order: Value, l: Local| -> Value {
        let Local::AppBegin { m, sig } = &l else { unreachable!() };
        let mut v = local(name, json!({"t": "app.begin", "m": h(m), "sig": h(sig)}), l.clone());
        v["order"] = order;
        v["user"] = json!(h(user_key.verifying_key().to_bytes()));
        v
    };
    let locals = vec![
        local(
            "trust",
            json!({"t": "trust", "keys": [h(ep_pk)]}),
            Local::Trust { keys: vec![ep_pk] },
        ),
        local(
            "endpoint",
            json!({"t": "endpoint", "key": h(ep_pk), "name": "desk"}),
            Local::Endpoint {
                key: ep_pk,
                name: "desk".into(),
                check: false,
            },
        ),
        // Amendments 16: the endpoint came back on the relay.
        local(
            "endpoint_check",
            json!({"t": "endpoint", "key": h(ep_pk), "name": "desk", "check": 1}),
            Local::Endpoint {
                key: ep_pk,
                name: "desk".into(),
                check: true,
            },
        ),
        local(
            "time",
            json!({"t": "time", "unix": 1_797_163_200u64, "tz": 60}),
            Local::Time {
                unix: 1_797_163_200,
                tz: 60,
            },
        ),
        local(
            "time_negative_tz",
            json!({"t": "time", "unix": 0, "tz": -300}),
            Local::Time { unix: 0, tz: -300 },
        ),
        local(
            "cert",
            json!({"t": "cert", "cert": h(&cert), "user": h(user)}),
            Local::Cert {
                cert: cert.clone(),
                user,
            },
        ),
        local(
            "revoked",
            json!({"t": "revoked", "revs": [h(&rev)]}),
            Local::Revoked {
                revs: vec![rev.clone()],
            },
        ),
        local(
            "revoked_none",
            json!({"t": "revoked", "revs": []}),
            Local::Revoked { revs: vec![] },
        ),
        local("display_clear", json!({"t": "display.clear"}), Local::DisplayClear),
        local("display_refresh", json!({"t": "display.refresh"}), refresh(None, None)),
        // Amendments 15: the ARC takes input tables.
        local(
            "display_refresh_input",
            json!({"t": "display.refresh", "input": 1}),
            refresh(Some(1), None),
        ),
        // Amendments 17: the ARC's screen.
        local(
            "display_refresh_screen_round",
            json!({"t": "display.refresh", "input": 1, "w": 466, "h": 466, "round": true}),
            refresh(Some(1), Some(STOPWATCH)),
        ),
        local(
            "display_refresh_screen_rect",
            json!({"t": "display.refresh", "input": 1, "w": 368, "h": 448, "round": false}),
            refresh(Some(1), Some(RECT)),
        ),
        // Amendments 22: how many icons the ARC has.
        local(
            "display_refresh_icons",
            json!({"t": "display.refresh", "input": 1, "w": 466, "h": 466, "round": true, "icons": 354}),
            refresh_icons(),
        ),
        local(
            "battery",
            json!({"t": "battery", "pct": 87, "charging": false}),
            Local::Battery {
                pct: 87,
                charging: false,
            },
        ),
        local(
            "status",
            json!({"t": "status", "endpoint": h(ep_pk), "sealed": true}),
            Local::Status {
                endpoint: Some(ep_pk),
                sealed: true,
                reason: None,
            },
        ),
        local(
            "status_refused",
            json!({"t": "status", "endpoint": h(ep_pk), "sealed": false, "reason": "cert_caps"}),
            Local::Status {
                endpoint: Some(ep_pk),
                sealed: false,
                reason: Some("cert_caps".into()),
            },
        ),
        local(
            "status_none",
            json!({"t": "status", "endpoint": null, "sealed": false}),
            Local::Status {
                endpoint: None,
                sealed: false,
                reason: None,
            },
        ),
        // Amendments 12 (#ARC-21): the settings sync.
        local(
            "settings",
            json!({"t": "settings", "lang": "auto", "voice": "builtin", "brightness": 80, "sound": 60, "haptics": true, "avatar": "pinna"}),
            Local::Settings(Settings {
                lang: Some("auto".into()),
                voice: Some("builtin".into()),
                brightness: Some(80),
                sound: Some(60),
                haptics: Some(true),
                avatar: Some("pinna".into()),
                avatars: None,
            }),
        ),
        // #ARC-64: the looks the ARC can draw.
        local(
            "settings_avatars",
            json!({"t": "settings", "avatar": "orb", "avatars": ["orb", "clawd", "orb-striped", "moss"]}),
            Local::Settings(Settings {
                avatar: Some("orb".into()),
                avatars: Some(vec!["orb".into(), "clawd".into(), "orb-striped".into(), "moss".into()]),
                ..Default::default()
            }),
        ),
        local(
            "settings_set_lang",
            json!({"t": "settings.set", "lang": "de"}),
            Local::SettingsSet(Settings {
                lang: Some("de".into()),
                ..Default::default()
            }),
        ),
        local(
            "settings_set_voice_sound",
            json!({"t": "settings.set", "voice": "0123456789abcdef", "sound": 0}),
            Local::SettingsSet(Settings {
                voice: Some("0123456789abcdef".into()),
                sound: Some(0),
                ..Default::default()
            }),
        ),
        // Amendments 32: apps that run on the ARC.
        local("apps", json!({"t": "apps"}), Local::Apps),
        local(
            "apps_list",
            json!({"t": "apps.list", "apps": [{"id": "focus", "v": 2, "h": "0001020304050607"}], "free": 7, "max": 16384}),
            Local::AppsList {
                apps: vec![ArcApp {
                    id: "focus".into(),
                    version: 2,
                    hash: [0, 1, 2, 3, 4, 5, 6, 7],
                }],
                free: 7,
                max: 16384,
                on: false,
            },
        ),
        // Amendments 35: this ARC lists a computer's apps too.
        local(
            "apps_list_on",
            json!({"t": "apps.list", "apps": [], "free": 8, "max": 16384, "on": 1}),
            Local::AppsList {
                apps: vec![],
                free: 8,
                max: 16384,
                on: true,
            },
        ),
        begin_case(
            "app_begin_install",
            json!({"what": "install", "id": "focus", "version": 2, "file": h(app_file)}),
            install.clone(),
        ),
        begin_case(
            "app_begin_remove",
            json!({"what": "remove", "id": "focus"}),
            begin(app::remove(&arc_pk, "focus").unwrap()),
        ),
        local("app_next", json!({"t": "app.next", "off": 960}), Local::AppNext { off: 960 }),
        local(
            "app_part",
            json!({"t": "app.part", "off": 0, "b": h(app_file)}),
            Local::AppPart {
                off: 0,
                b: app_file.to_vec(),
            },
        ),
        local("app_done", json!({"t": "app.done", "ok": true}), Local::AppDone { refused: None }),
        local(
            "app_done_refused",
            json!({"t": "app.done", "ok": false, "why": "old"}),
            Local::AppDone {
                refused: Some("old".into()),
            },
        ),
    ];

    // Valid messages with a value the decoder ignores: `fields` is what is
    // left, so they don't encode back to `body`.
    let refresh_sized = |w: u32, h: u32, round: bool| -> Vec<u8> {
        use ciborium::Value as C;
        let mut b = Vec::new();
        let key = |k: &str| C::Text(k.into());
        ciborium::into_writer(
            &C::Map(vec![
                (key("t"), key("display.refresh")),
                (key("input"), C::Integer(1.into())),
                (key("w"), C::Integer(w.into())),
                (key("h"), C::Integer(h.into())),
                (key("round"), C::Bool(round)),
            ]),
            &mut b,
        )
        .unwrap();
        b
    };
    assert_eq!(
        refresh_sized(368, 448, false),
        refresh(Some(1), Some(RECT)).encode().unwrap()
    );
    let ignored_screen = |name: &str, body: Vec<u8>| -> Value {
        assert_eq!(Local::decode(&body).unwrap(), refresh(Some(1), None));
        json!({ "name": name, "fields": {"t": "display.refresh", "input": 1}, "body": h(body) })
    };
    let local_lenient = vec![
        ignored_screen("display_refresh_screen_round_not_square", refresh_sized(368, 448, true)),
        ignored_screen("display_refresh_screen_too_large", refresh_sized(368, 1025, false)),
    ];

    let env = |name: &str, kind: Kind, bytes: Vec<u8>, screen: bool| -> Value {
        let e = Envelope { arc_pk, kind, bytes, screen };
        let b = e.encode().unwrap();
        assert_eq!(Envelope::decode(&b).unwrap(), e);
        json!({ "name": name, "arc_pk": h(arc_pk), "kind": kind.to_u8(), "channel": format!("{:?}", e.channel()).to_lowercase(), "bytes": h(&e.bytes), "screen": screen, "envelope": h(b) })
    };
    let relay = vec![
        env("handshake", Kind::Handshake, seq32(0x80).to_vec(), false),
        env("sealed", Kind::Sealed, (0..30u8).collect(), false),
        env("sealed_screen", Kind::Sealed, (0..30u8).collect(), true),
        env("sealed_audio", Kind::SealedAudio, (0..40u8).collect(), false),
    ];

    // Amendments 7: LOCAL and DISPLAY across the relay, with the phone's
    // allowlist (`forward`). The dropped cases are there to be replayed too.
    let plain = |name: &str, direction: Direction, kind: Kind, bytes: Vec<u8>| -> Value {
        let e = Envelope { arc_pk, kind, bytes, screen: false };
        let b = e.encode().unwrap();
        assert_eq!(Envelope::decode(&b).unwrap(), e);
        let forward = kind_forwards(kind, direction)
            && (kind != Kind::Local || forwards(&Local::decode(&e.bytes).unwrap(), direction));
        let dir = match direction {
            Direction::ToArc => "to_arc",
            Direction::ToEndpoint => "to_endpoint",
        };
        json!({ "name": name, "direction": dir, "arc_pk": h(arc_pk), "kind": kind.to_u8(), "channel": "chat", "bytes": h(&e.bytes), "envelope": h(b), "forward": forward })
    };
    let lb = |l: Local| l.encode().unwrap();
    let mut relay_plain = vec![
        plain(
            "display",
            Direction::ToArc,
            Kind::Display,
            vec![0x87, 0x01, 0x01, 0x01, 0x00, 0x01, 0x00, 0x80],
        ),
        plain("display_clear", Direction::ToArc, Kind::Local, lb(Local::DisplayClear)),
        plain(
            "display_refresh",
            Direction::ToEndpoint,
            Kind::Local,
            lb(refresh(None, None)),
        ),
        plain(
            "display_refresh_input",
            Direction::ToEndpoint,
            Kind::Local,
            lb(refresh(Some(1), None)),
        ),
        plain(
            "display_refresh_screen_round",
            Direction::ToEndpoint,
            Kind::Local,
            lb(refresh(Some(1), Some(STOPWATCH))),
        ),
        plain(
            "display_refresh_screen_rect",
            Direction::ToEndpoint,
            Kind::Local,
            lb(refresh(Some(1), Some(RECT))),
        ),
        plain(
            "display_refresh_icons",
            Direction::ToEndpoint,
            Kind::Local,
            lb(refresh_icons()),
        ),
        plain(
            "battery",
            Direction::ToEndpoint,
            Kind::Local,
            lb(Local::Battery { pct: 87, charging: false }),
        ),
        plain(
            "dropped_battery_to_arc",
            Direction::ToArc,
            Kind::Local,
            lb(Local::Battery { pct: 87, charging: false }),
        ),
        // The phone judges nothing: also this body goes on unchanged.
        plain(
            "display_refresh_screen_invalid",
            Direction::ToEndpoint,
            Kind::Local,
            refresh_sized(368, 448, true),
        ),
        plain(
            "dropped_display_to_endpoint",
            Direction::ToEndpoint,
            Kind::Display,
            vec![0x80],
        ),
        plain(
            "dropped_refresh_to_arc",
            Direction::ToArc,
            Kind::Local,
            lb(refresh(None, None)),
        ),
        plain(
            "dropped_clear_to_endpoint",
            Direction::ToEndpoint,
            Kind::Local,
            lb(Local::DisplayClear),
        ),
        plain(
            "dropped_trust",
            Direction::ToArc,
            Kind::Local,
            lb(Local::Trust { keys: vec![ep_pk] }),
        ),
        plain(
            "dropped_endpoint",
            Direction::ToArc,
            Kind::Local,
            lb(Local::Endpoint {
                key: ep_pk,
                name: "x".into(),
                check: false,
            }),
        ),
        plain(
            "dropped_time",
            Direction::ToArc,
            Kind::Local,
            lb(Local::Time {
                unix: 1_800_000_000,
                tz: 60,
            }),
        ),
        plain(
            "dropped_cert",
            Direction::ToArc,
            Kind::Local,
            lb(Local::Cert {
                cert: vec![1],
                user: ep_pk,
            }),
        ),
        plain(
            "dropped_revoked",
            Direction::ToArc,
            Kind::Local,
            lb(Local::Revoked { revs: vec![vec![2]] }),
        ),
        plain(
            "dropped_status",
            Direction::ToEndpoint,
            Kind::Local,
            lb(Local::Status {
                endpoint: None,
                sealed: false,
                reason: None,
            }),
        ),
        plain(
            "settings_to_endpoint",
            Direction::ToEndpoint,
            Kind::Local,
            lb(Local::Settings(Settings {
                lang: Some("auto".into()),
                ..Default::default()
            })),
        ),
        plain(
            "dropped_settings_set_to_arc",
            Direction::ToArc,
            Kind::Local,
            lb(Local::SettingsSet(Settings {
                lang: Some("en".into()),
                ..Default::default()
            })),
        ),
    ];
    // Amendments 32: the apps on an ARC are the phone's business, both ways.
    for (name, l) in [
        ("apps", Local::Apps),
        (
            "apps_list",
            Local::AppsList {
                apps: vec![],
                free: 8,
                max: 16384,
                on: false,
            },
        ),
        ("app_begin", install),
        ("app_next", Local::AppNext { off: 0 }),
        ("app_part", Local::AppPart { off: 0, b: vec![1] }),
        ("app_done", Local::AppDone { refused: None }),
    ] {
        for (to, direction) in [("arc", Direction::ToArc), ("endpoint", Direction::ToEndpoint)] {
            let v = plain(&format!("dropped_{name}_to_{to}"), direction, Kind::Local, lb(l.clone()));
            assert_eq!(v["forward"], json!(false));
            relay_plain.push(v);
        }
    }

    let payload = |name: &str, p: HandshakePayload| -> Value {
        let b = p.encode();
        assert_eq!(HandshakePayload::decode(&b).unwrap(), p);
        let mut v = with_key_3(
            json!({ "name": name, "ed25519_pk": h(p.ed25519_pk), "cert": p.cert.as_ref().map(h), "sealed_screens": p.sealed_screens, "payload": h(b) }),
            p.waits_for,
        );
        // Amendments 34: there exactly when bit 1 is.
        if p.pictures {
            v["pictures"] = json!(true);
        }
        // Amendments 37: there exactly when bit 2 is.
        if p.whole_asks {
            v["whole_asks"] = json!(true);
        }
        v
    };
    let payloads = vec![
        payload(
            "no_cert",
            HandshakePayload {
                ed25519_pk: ep_pk,
                cert: None,
                waits_for: WaitsFor::Unsaid,
                sealed_screens: false,
                pictures: false,
                whole_asks: false,
            },
        ),
        payload(
            "with_cert",
            HandshakePayload {
                ed25519_pk: ep_pk,
                cert: Some(b"cert".to_vec()),
                waits_for: WaitsFor::Unsaid,
                sealed_screens: false,
                pictures: false,
                whole_asks: false,
            },
        ),
        payload(
            "waits_for",
            HandshakePayload {
                ed25519_pk: ep_pk,
                cert: Some(b"cert".to_vec()),
                waits_for: WaitsFor::Turn(300),
                sealed_screens: false,
                pictures: false,
                whole_asks: false,
            },
        ),
        payload(
            "sealed_screens",
            HandshakePayload {
                ed25519_pk: ep_pk,
                cert: Some(b"cert".to_vec()),
                waits_for: WaitsFor::Unsaid,
                sealed_screens: true,
                pictures: false,
                whole_asks: false,
            },
        ),
        payload(
            "pictures",
            HandshakePayload {
                ed25519_pk: ep_pk,
                cert: Some(b"cert".to_vec()),
                waits_for: WaitsFor::Unsaid,
                sealed_screens: true,
                pictures: true,
                whole_asks: false,
            },
        ),
        payload(
            "whole_asks",
            HandshakePayload {
                ed25519_pk: ep_pk,
                cert: Some(b"cert".to_vec()),
                waits_for: WaitsFor::Unsaid,
                sealed_screens: true,
                pictures: false,
                whole_asks: true,
            },
        ),
        payload(
            "all_abilities",
            HandshakePayload {
                ed25519_pk: ep_pk,
                cert: Some(b"cert".to_vec()),
                waits_for: WaitsFor::Unsaid,
                sealed_screens: true,
                pictures: true,
                whole_asks: true,
            },
        ),
        payload(
            "waits_for_nothing",
            HandshakePayload {
                ed25519_pk: ep_pk,
                cert: Some(b"cert".to_vec()),
                waits_for: WaitsFor::Nothing,
                sealed_screens: false,
                pictures: false,
                whole_asks: false,
            },
        ),
    ];

    json!({
        "description": "CBOR and binary message bodies (docs/proto.md). `relay_plain` = amendments 7: LOCAL/DISPLAY envelopes and whether the phone forwards them in `direction`. `plaintext` = sealed plaintext (type u8 | body) with the link kind that carries it; `fields` = the decoded map (byte strings as hex). Encoders write \"t\" first, then fields in spec order, definite lengths, shortest ints; decoders accept any order and ignore unknown keys. `ignored` must decode without error and be ignored. `local` `app.begin` also says what was signed (`order`) and with which key (`user`).",
        "commands": commands,
        "events": events,
        "audio": audio,
        "screens": screens,
        "ignored": ignored,
        "local": locals,
        "local_lenient": local_lenient,
        "relay": relay,
        "relay_plain": relay_plain,
        "handshake_payloads": payloads,
    })
}

/// `waits_for` in a vector is there exactly when key 3 is.
fn with_key_3(mut vector: Value, waits_for: WaitsFor) -> Value {
    match waits_for {
        WaitsFor::Unsaid => {}
        WaitsFor::Nothing => vector["waits_for"] = Value::Null,
        WaitsFor::Turn(turn) => vector["waits_for"] = json!(turn),
    }
    vector
}

fn pairing_vectors(hs: &Handshake) -> Value {
    let arc_pk = identity::ed25519_pk(&seq32(ARC_SEED));
    let secrets: [[u8; 16]; 2] = [std::array::from_fn(|i| 0x80 + i as u8), [0xff; 16]];
    let links: Vec<Value> = secrets
        .iter()
        .map(|secret| {
            let l = QrLink {
                ed25519_pk: arc_pk,
                secret: *secret,
            };
            let s = l.encode();
            assert_eq!(QrLink::parse(&s).unwrap(), l);
            json!({ "ed25519_pk": h(arc_pk), "secret": h(secret), "link": s, "tag": h(l.tag()), "name": l.name() })
        })
        .collect();
    let good = QrLink::parse(links[0]["link"].as_str().unwrap()).unwrap();
    let good_link = good.encode();
    let invalid: Vec<Value> = [
        (
            "other host",
            good_link.replace("agentremotecontrols.com", "example.com"),
        ),
        ("other path", good_link.replace("/a#", "/b#")),
        ("query, not fragment", good_link.replace("/a#", "/a?")),
        ("short body", good_link[..good_link.len() - 4].to_string()),
        ("long body", format!("{good_link}AAAA")),
        ("bad character", good_link.replace("#1", "#1*")),
        ("version 2", good_link.replace("#1", "#2")),
        ("not a link", "enet1qqqq".to_string()),
    ]
    .into_iter()
    .map(|(name, link)| {
        assert!(QrLink::parse(&link).is_err(), "{name}");
        json!({ "name": name, "link": link })
    })
    .collect();
    let lenient: Vec<Value> = [
        good_link.replace("https://", "HTTPS://"),
        good_link.replace("https://", "https://www."),
        good_link.replace("https://", "http://"),
        format!("{good_link}\n"),
    ]
    .into_iter()
    .map(|link| {
        assert_eq!(QrLink::parse(&link).unwrap(), good);
        Value::String(link)
    })
    .collect();

    let hash = hex::decode(hs.json["handshake_hash"].as_str().unwrap()).unwrap();
    let proof = pairing::proof(&good.secret, &hash);
    assert!(pairing::verify_proof(&good.secret, &hash, &proof));
    let plaintext = Sealed::Pair { proof }.encode().unwrap();
    assert_eq!(Sealed::decode(&plaintext).unwrap(), Sealed::Pair { proof });
    // The phone's first transport message: endpoint -> ARC under k2, counter 0.
    let sealed = Sender::new(&hs.k2).seal(&plaintext).unwrap();
    let mut wrong = proof;
    wrong[0] ^= 1;
    json!({
        "description": "Scan to connect (#ARC-18, amendments 11). link = https://agentremotecontrols.com/a#1 + unpadded base64url(ed25519_pk[32] || secret[16]); name = \"ARC-\" + uppercase hex of ed25519_pk[0..2]; tag = BLAKE2b-512(secret)[0..4], advertised as 128-bit service data on the ARC service UUID. proof = keyed BLAKE2b, 32-byte output, key = secret, message = the handshake hash of handshake.json; pair_plaintext = 0x12 | proof; pair_sealed = it sealed under handshake.json's k2 at counter 0 (the phone's first transport message). `invalid` links must be refused; `lenient` ones parse to links[0].",
        "links": links,
        "invalid": invalid,
        "lenient": lenient,
        "proof": {
            "secret": h(good.secret),
            "handshake_hash": h(&hash),
            "proof": h(proof),
            "wrong_proof": h(wrong),
            "pair_plaintext": h(&plaintext),
            "pair_sealed": h(&sealed),
        },
    })
}

/// Keys sorted at every level, whether or not a workspace crate turns on
/// serde_json's `preserve_order` (eagent's agent-client-protocol does, and
/// `cargo test --workspace` unifies features).
/// Amendments 14: the phone app's voice messages to an endpoint, `AV1` ‖
/// a sealed plaintext, on eNet chat.
fn voice_wire() -> Value {
    let v = voice_vector;
    // A tiny synthetic WAV header + 4 samples (the real one is ≤ 10 s).
    let mut wav = b"RIFF".to_vec();
    wav.extend_from_slice(&[0x2c, 0, 0, 0]);
    wav.extend_from_slice(b"WAVEfmt ");
    wav.extend_from_slice(&[16, 0, 0, 0, 1, 0, 1, 0, 0x80, 0x3e, 0, 0, 0, 0x7d, 0, 0, 2, 0, 16, 0]);
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&[8, 0, 0, 0, 0, 0, 0xe8, 3, 0, 0, 0x18, 0xfc]);
    json!({
        "description": "ARC wire v1 amendments 14 and 18 (#ARC-21, #ARC-61): phone <-> endpoint voice messages on eNet chat. bytes = \"AV1\" ‖ sealed plaintext (type byte + body). Byte strings are lowercase hex.",
        "magic": h(arc_proto::voice_wire::MAGIC),
        "phone_to_endpoint": [
            v("voices.get", json!({"t": "voices.get"}), Sealed::Command(Command::VoicesGet)),
            v(
                "voice.rename",
                json!({"t": "voice.rename", "voice": "0123456789abcdef", "name": "Studio"}),
                Sealed::Command(Command::VoiceRename { voice: "0123456789abcdef".into(), name: "Studio".into() }),
            ),
            v(
                "voice.delete",
                json!({"t": "voice.delete", "voice": "0123456789abcdef"}),
                Sealed::Command(Command::VoiceDelete { voice: "0123456789abcdef".into() }),
            ),
            v(
                "voice.preview",
                json!({"t": "voice.preview", "voice": "builtin"}),
                Sealed::Command(Command::VoicePreview { voice: "builtin".into() }),
            ),
            v(
                "voice.new",
                json!({"t": "voice.new", "wizard": 7, "lang": "en"}),
                Sealed::Command(Command::VoiceNew { wizard: 7, lang: "en".into() }),
            ),
            v(
                "audio_take",
                json!({"stream": 1, "seq": 0, "opus": "f8fffe"}),
                Sealed::Audio { stream: 1, seq: 0, opus: vec![0xf8, 0xff, 0xfe] },
            ),
            v("audio_end_take", json!({"stream": 1, "frames": 1}), Sealed::AudioEnd { stream: 1, frames: 1 }),
            v("listen.check", json!({"t": "listen.check"}), Sealed::Command(Command::ListenCheck)),
            v(
                "listen.start",
                json!({"t": "listen.start", "listen": 9, "lang": "auto"}),
                Sealed::Command(Command::ListenStart { listen: 9, lang: "auto".into() }),
            ),
            v(
                "listen.audio",
                json!({"t": "listen.audio", "listen": 9, "seq": 0, "opus": ["f8fffe", "f8fffe"]}),
                Sealed::Command(Command::ListenAudio {
                    listen: 9,
                    seq: 0,
                    opus: vec![vec![0xf8, 0xff, 0xfe]; 2],
                }),
            ),
            v("listen.end", json!({"t": "listen.end", "listen": 9}), Sealed::Command(Command::ListenEnd { listen: 9 })),
            v(
                "listen.cancel",
                json!({"t": "listen.cancel", "listen": 9}),
                Sealed::Command(Command::ListenCancel { listen: 9 }),
            ),
            v("agent.get", json!({"t": "agent.get"}), Sealed::Command(Command::AgentGet)),
            v(
                "agent.use",
                json!({"t": "agent.use", "who": "exponential"}),
                Sealed::Command(Command::AgentUse { who: "exponential".into(), account: None, model: None }),
            ),
            v(
                "agent.use: a login and a model",
                json!({"t": "agent.use", "who": "claude", "account": "0a1b2c3d", "model": "opus"}),
                Sealed::Command(Command::AgentUse {
                    who: "claude".into(),
                    account: Some("0a1b2c3d".into()),
                    model: Some("opus".into()),
                }),
            ),
            v(
                "agent.link",
                json!({"t": "agent.link"}),
                Sealed::Command(Command::AgentLink),
            ),
            v(
                "agent.link.cancel",
                json!({"t": "agent.link.cancel"}),
                Sealed::Command(Command::AgentLinkCancel),
            ),
            v(
                "agent.use: only a model",
                json!({"t": "agent.use", "who": "codex", "model": "gpt-6-sol"}),
                Sealed::Command(Command::AgentUse {
                    who: "codex".into(),
                    account: None,
                    model: Some("gpt-6-sol".into()),
                }),
            ),
            v("apps.get", json!({"t": "apps.get"}), Sealed::Command(Command::AppsGet)),
            v(
                "apps.show",
                json!({"t": "apps.show", "id": "exponential-time-tracker", "arc": hex::encode(ARC_KEY)}),
                Sealed::Command(Command::AppsShow {
                    id: "exponential-time-tracker".into(),
                    arc: ARC_KEY,
                }),
            ),
            v(
                "apps.hide",
                json!({"t": "apps.hide", "id": "exponential-time-tracker", "arc": hex::encode(ARC_KEY)}),
                Sealed::Command(Command::AppsHide {
                    id: "exponential-time-tracker".into(),
                    arc: ARC_KEY,
                }),
            ),
            v(
                "apps.choose",
                json!({"t": "apps.choose", "arc": hex::encode(ARC_KEY), "ids": ["exponential-counter", "exponential-time-tracker"]}),
                Sealed::Command(Command::AppsChoose {
                    arc: ARC_KEY,
                    ids: vec!["exponential-counter".into(), "exponential-time-tracker".into()],
                }),
            ),
            v(
                "apps.choose: none",
                json!({"t": "apps.choose", "arc": hex::encode(ARC_KEY), "ids": []}),
                Sealed::Command(Command::AppsChoose { arc: ARC_KEY, ids: vec![] }),
            ),
            v("devices.changed", json!({"t": "devices.changed"}), Sealed::Command(Command::DevicesChanged)),
            v(
                "pictures.web",
                json!({"t": "pictures.web", "on": true, "at": 1_800_000_000}),
                Sealed::Command(Command::PicturesWeb { on: true, at: 1_800_000_000 }),
            ),
            v(
                "agent.sign_in: another login",
                json!({"t": "agent.sign_in", "id": SIGN_IN, "who": "codex"}),
                Sealed::Command(Command::AgentSignIn { id: SIGN_IN.into(), who: "codex".into(), account: None }),
            ),
            v(
                "agent.sign_in: one that is signed out",
                json!({"t": "agent.sign_in", "id": SIGN_IN, "who": "claude", "account": "0a1b2c3d"}),
                Sealed::Command(Command::AgentSignIn { id: SIGN_IN.into(), who: "claude".into(), account: Some("0a1b2c3d".into()) }),
            ),
            v(
                "agent.sign_in.code",
                json!({"t": "agent.sign_in.code", "id": SIGN_IN, "code": "abc#xyz"}),
                Sealed::Command(Command::AgentSignInCode { id: SIGN_IN.into(), code: "abc#xyz".into() }),
            ),
            v(
                "agent.sign_in.cancel",
                json!({"t": "agent.sign_in.cancel", "id": SIGN_IN}),
                Sealed::Command(Command::AgentSignInCancel { id: SIGN_IN.into() }),
            ),
        ],
        "endpoint_to_phone": [
            v(
                "voices",
                json!({"t": "voices", "items": [{"id": "builtin", "name": "Standard", "lang": "auto"}], "default": "builtin"}),
                Sealed::Event(Event::Voices {
                    items: vec![VoiceItem { id: "builtin".into(), name: "Standard".into(), lang: "auto".into() }],
                    default: "builtin".into(),
                }),
            ),
            v(
                "voice.sample",
                json!({"t": "voice.sample", "voice": "builtin", "wav": h(&wav)}),
                Sealed::Event(Event::VoiceSample { voice: "builtin".into(), wav: wav.clone() }),
            ),
            v(
                "voice.error",
                json!({"t": "voice.error", "op": "delete", "voice": "builtin", "reason": "builtin"}),
                Sealed::Event(Event::VoiceError { op: "delete".into(), voice: "builtin".into(), reason: "builtin".into() }),
            ),
            v(
                "voice.failed",
                json!({"t": "voice.failed", "wizard": 7, "reason": "busy"}),
                Sealed::Event(Event::VoiceFailed { wizard: 7, reason: "busy".into() }),
            ),
            v(
                "listen.info",
                json!({"t": "listen.info", "state": "ready"}),
                Sealed::Event(Event::ListenInfo { state: "ready".into() }),
            ),
            v("listen.ready", json!({"t": "listen.ready", "listen": 9}), Sealed::Event(Event::ListenReady { listen: 9 })),
            v(
                "listen.text",
                json!({"t": "listen.text", "listen": 9, "text": "Wie spät ist es?", "final": true}),
                Sealed::Event(Event::ListenText { listen: 9, text: "Wie spät ist es?".into(), is_final: true }),
            ),
            v(
                "listen.error",
                json!({"t": "listen.error", "listen": 9, "reason": "busy"}),
                Sealed::Event(Event::ListenError { listen: 9, reason: "busy".into() }),
            ),
            v(
                "listen.error for an id the computer doesn't know",
                json!({"t": "listen.error", "listen": 9, "reason": "unknown"}),
                Sealed::Event(Event::ListenError { listen: 9, reason: "unknown".into() }),
            ),
            v(
                "listen.error after 10 s without audio",
                json!({"t": "listen.error", "listen": 9, "reason": "timeout"}),
                Sealed::Event(Event::ListenError { listen: 9, reason: "timeout".into() }),
            ),
            agent_info("nobody chosen, nothing signed in", "", "ready", None, &[("exponential", "sign_in", None), ("claude", "sign_in", None), ("codex", "sign_in", None)]),
            agent_info("the computer needs an approval", "exponential", "ready", None, &[("exponential", "approve", Some("1YNQ9 20192"))]),
            agent_info("the agent's sign-in is missing", "exponential", "ready", None, &[("exponential", "agent_sign_in", None)]),
            agent_info("the service starts", "exponential", "ready", None, &[("exponential", "starting", None)]),
            agent_info("the voice downloads", "exponential", "loading", Some(42), &[("exponential", "ready", None)]),
            agent_info("ready", "exponential", "ready", None, &[("exponential", "ready", None), ("claude", "ready", None), ("codex", "sign_in", None)]),
            agent_info_24("Exponential answers", "exponential", None, None, false),
            agent_info_24("a login and a model are picked", "claude", Some("0a1b2c3d"), Some("opus"), false),
            agent_info_24("it keeps the ARC's session while the phone is away", "exponential", None, None, true),
            agent_link_info("confirm", Some(("https://app.exponential.at", "ABCD2345"))),
            agent_link_info("done", None),
            agent_link_info("already", None),
            agent_link_info("local", None),
            agent_link_info("failed", None),
            apps_info("not signed in", false, None, None),
            apps_info("available", true, None, None),
            apps_info("showing on an ARC", true, Some(ARC_KEY), None),
            apps_info("in no ARC's list", true, None, Some(&[])),
            apps_info("in an ARC's list", true, None, Some(&[ARC_KEY])),
            v(
                "pictures.web",
                json!({"t": "pictures.web", "on": false, "at": 1_800_000_060}),
                Sealed::Event(Event::PicturesWeb { on: false, at: 1_800_000_060 }),
            ),
            sign_in_info("starting", None, None, None),
            sign_in_info("page", Some("https://claude.ai/oauth/authorize?code=true&state=xyz"), None, None),
            sign_in_info("page", Some("https://auth.openai.com/codex/device"), Some("ABCD-12345"), None),
            sign_in_info("checking", None, None, None),
            sign_in_info("done", None, None, None),
            sign_in_info("failed", None, None, Some("expired")),
        ],
    })
}

fn voice_vector(name: &str, fields: Value, s: Sealed) -> Value {
    let b = arc_proto::voice_wire::encode(&s).unwrap();
    assert_eq!(arc_proto::voice_wire::decode(&b).unwrap(), s);
    json!({ "name": name, "fields": fields, "bytes": h(b) })
}

/// A sign-in's id in the `agent.sign_in*` vectors.
const SIGN_IN: &str = "5f0c6a1e9b7d4c32a8e15b60d94f7c21";

fn sign_in_info(state: &str, url: Option<&str>, code: Option<&str>, reason: Option<&str>) -> Value {
    let mut fields = json!({"t": "agent.sign_in.info", "id": SIGN_IN, "state": state});
    for (key, value) in [("url", url), ("code", code), ("reason", reason)] {
        if let Some(value) = value {
            fields[key] = value.into();
        }
    }
    let name = match code {
        Some(_) => format!("agent.sign_in.info: {state}, with a code to type there"),
        None => format!("agent.sign_in.info: {state}"),
    };
    let info = Event::AgentSignInInfo {
        id: SIGN_IN.into(),
        state: state.into(),
        url: url.map(Into::into),
        code: code.map(Into::into),
        reason: reason.map(Into::into),
    };
    voice_vector(&name, fields, Sealed::Event(info))
}

/// An ARC's ed25519 key in the `apps.*` vectors.
const ARC_KEY: [u8; 32] = [0xa7; 32];

/// `on`: `None` = a computer before amendments 35.
fn apps_info(name: &str, signed_in: bool, arc: Option<[u8; 32]>, on: Option<&[[u8; 32]]>) -> serde_json::Value {
    let item = AppItem {
        id: "exponential-time-tracker".into(),
        name: "Time tracker".into(),
        about: Some("Log your hours per day.".into()),
        team: "Exponential".into(),
        state: if arc.is_some() { "showing" } else { "available" }.into(),
        arc,
        on: on.map(<[_]>::to_vec),
    };
    let apps = if signed_in { vec![item] } else { Vec::new() };
    let fields = json!({
        "t": "apps.info",
        "signedIn": signed_in,
        "apps": apps.iter().map(|a| {
            let mut m = json!({"id": a.id, "name": a.name, "about": a.about, "team": a.team, "state": a.state});
            if let Some(arc) = a.arc {
                m["arc"] = json!(hex::encode(arc));
            }
            if let Some(on) = &a.on {
                m["on"] = on.iter().map(hex::encode).collect();
            }
            m
        }).collect::<Vec<_>>(),
    });
    let message = Sealed::Event(Event::AppsInfo { signed_in, apps });
    voice_vector(&format!("apps.info: {name}"), fields, message)
}

/// An `agent.link.info` of amendments 26; `confirm` = its server and code.
fn agent_link_info(state: &str, confirm: Option<(&str, &str)>) -> serde_json::Value {
    let mut fields = json!({"t": "agent.link.info", "state": state});
    if let Some((server, code)) = confirm {
        fields["server"] = json!(server);
        fields["code"] = json!(code);
    }
    let message = Sealed::Event(Event::AgentLinkInfo {
        state: state.into(),
        server: confirm.map(|c| c.0.into()),
        code: confirm.map(|c| c.1.into()),
    });
    voice_vector(&format!("agent.link.info: {state}"), fields, message)
}

/// An `agent.info` of amendments 21, as a computer before 24 sends it.
fn agent_info(
    name: &str,
    who: &str,
    voice: &str,
    progress: Option<u8>,
    options: &[(&str, &str, Option<&str>)],
) -> serde_json::Value {
    let mut fields = json!({"t": "agent.info", "who": who, "voice": voice});
    if let Some(progress) = progress {
        fields["progress"] = json!(progress);
    }
    fields["options"] = options
        .iter()
        .map(|(who, state, code)| match code {
            Some(code) => json!({"who": who, "state": state, "code": code}),
            None => json!({"who": who, "state": state}),
        })
        .collect();
    let options = options.iter().map(|(who, state, code)| AgentOption {
        who: who.to_string(),
        state: state.to_string(),
        code: code.map(str::to_string),
    });
    let message = Sealed::Event(Event::AgentInfo {
        who: who.into(),
        voice: voice.into(),
        progress,
        options: options.collect(),
        account: None,
        model: None,
        key: None,
        keeps: false,
    });
    voice_vector(&format!("agent.info: {name}"), fields, message)
}

/// A computer's local device key in the `agent.info` vectors.
const COMPUTER_KEY: [u8; 32] = [0xc4; 32];

/// An `agent.info` of amendments 24; `keeps` = 27.
fn agent_info_24(name: &str, who: &str, account: Option<&str>, model: Option<&str>, keeps: bool) -> serde_json::Value {
    let mut fields = json!({"t": "agent.info", "who": who, "voice": "ready", "key": hex::encode(COMPUTER_KEY)});
    fields["options"] = json!([{"who": who, "state": "ready"}]);
    if let Some(account) = account {
        fields["account"] = json!(account);
    }
    if let Some(model) = model {
        fields["model"] = json!(model);
    }
    if keeps {
        fields["keeps"] = json!(true);
    }
    let message = Sealed::Event(Event::AgentInfo {
        who: who.into(),
        voice: "ready".into(),
        progress: None,
        options: vec![AgentOption {
            who: who.into(),
            state: "ready".into(),
            code: None,
        }],
        account: account.map(str::to_string),
        model: model.map(str::to_string),
        key: Some(COMPUTER_KEY),
        keeps,
    });
    voice_vector(&format!("agent.info: {name}"), fields, message)
}

fn canonical(value: serde_json::Value) -> serde_json::Value {
    match value {
        serde_json::Value::Object(map) => {
            let mut entries: Vec<_> = map.into_iter().collect();
            entries.sort_by(|a, b| a.0.cmp(&b.0));
            serde_json::Value::Object(entries.into_iter().map(|(k, v)| (k, canonical(v))).collect())
        }
        serde_json::Value::Array(items) => serde_json::Value::Array(items.into_iter().map(canonical).collect()),
        other => other,
    }
}

#[test]
fn fixtures_up_to_date() {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../arc/fixtures/proto");
    let hs = handshake();
    let files = [
        ("identity.json", identity()),
        ("frames.json", frames()),
        ("transport.json", transport(&hs)),
        ("pairing.json", pairing_vectors(&hs)),
        ("handshake.json", hs.json),
        ("messages.json", cbor()),
        ("voice_wire.json", voice_wire()),
    ];
    let bless = std::env::var_os("ARC_PROTO_BLESS").is_some();
    let mut drift = Vec::new();
    for (name, value) in files {
        let text = serde_json::to_string_pretty(&canonical(value)).unwrap() + "\n";
        let path = dir.join(name);
        if bless {
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(&path, &text).unwrap();
        } else if std::fs::read_to_string(&path).ok().as_deref() != Some(text.as_str()) {
            drift.push(name);
        }
    }
    assert!(
        drift.is_empty(),
        "fixtures/proto drifted: {drift:?}. If the change is intended (a wire change needs the lead's OK), run `ARC_PROTO_BLESS=1 cargo test -p arc-proto --test fixtures`."
    );
}
