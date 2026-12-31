//! Generates `fixtures/registry/*.json` and fails when the files on disk
//! drift. The firmware (Monocypher) and the phones replay them.
//!
//! ```sh
//! REGISTRY_BLESS=1 cargo test -p device-registry --test fixtures
//! ```
//!
//! Every input is fixed, so the vectors are a pure function of the code.
//! Byte strings are lowercase hex.

use std::path::PathBuf;

use device_registry::cert::{CERT_CONTEXT, REVOKE_CONTEXT};
use device_registry::pair::{COMPARE_CONTEXT, PAIR_CONTEXT};
use device_registry::{
    compare_code, pairing_code, space_id, Approver, Caps, CertRequest, DeviceCert, DeviceKind, Error, PairMessage,
    PairRequest, Registry, Revocation, Seed, WordsError,
};
use ed25519_dalek::SigningKey;
use serde_json::{json, Value};

fn h(b: impl AsRef<[u8]>) -> String {
    hex::encode(b)
}

/// The phrase of the vectors: the BIP39 reference seed 000102…1f.
fn user_seed() -> Seed {
    Seed::from_bytes(std::array::from_fn(|i| i as u8))
}

const DEVICE_SEED: [u8; 32] = [0x20; 32];
const ISSUED_AT: u64 = 1_800_000_000;

fn device_pk() -> [u8; 32] {
    SigningKey::from_bytes(&DEVICE_SEED).verifying_key().to_bytes()
}

fn err_name(e: &Error) -> &'static str {
    match e {
        Error::Malformed(_) => "malformed",
        Error::Version(_) => "version",
        Error::BadSignature => "bad_signature",
        Error::OtherUser => "other_user",
        Error::NotAsked | Error::Refused(_) | Error::Net(_) => "other",
    }
}

/// Rerusted's `identity` user-v1 vectors (crates/identity/tests/vectors at
/// eba1129): the same words must give the same user key here.
const RERUSTED_USER_V1: &[(&str, &str)] = &[
    (
        "0000000000000000000000000000000000000000000000000000000000000000",
        "49e859c2baea1ca9bfe81abe4daede7772fdab7e9afab5a4e166d410936fb2d4",
    ),
    (
        "ffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff",
        "43ec27691760978cfbd627a530ab7869ddcee5e1fdafeb8f4dfd333eaa52ad3e",
    ),
    (
        "7f7f7f7f7f7f7f7f7f7f7f7f7f7f7f7f7f7f7f7f7f7f7f7f7f7f7f7f7f7f7f7f",
        "da9b0d2f572968d4a958d10724cf6ba0b1aa043b9b5e3634b48caef7b45fa095",
    ),
    (
        "8080808080808080808080808080808080808080808080808080808080808080",
        "929962355c69f91462d4286de5c06a64dd65f8c72cd597db944078ca77f179c3",
    ),
    (
        "68a79eaca2324873eacc50cb9c6eca8cc68ea5d936f98787c60c7ebc74e6ce7c",
        "d726e5f055ab9787308b7c358612ce31bb57561a2ea0acfac8acb6c28cc18146",
    ),
    (
        "9f6a2878b2520799a44ef18bc7df394e7061a224d2c33cd015b157d746869863",
        "0dc9c472c757cd34ff85b787d07d43ac55bda4f3988b02cf99080f19a770eb2c",
    ),
    (
        "000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f",
        "241ac6eae0e0f6849a71b9344422b003bb53e74bb413bc4768cae67316ad6747",
    ),
];

fn words() -> Value {
    let mut vectors = Vec::new();
    for (seed, user) in RERUSTED_USER_V1 {
        let s = Seed::from_bytes(hex::decode(seed).unwrap().try_into().unwrap());
        let phrase = s.phrase();
        assert_eq!(Seed::from_words(&phrase.to_uppercase()).unwrap(), s);
        assert_eq!(h(s.user_key().id().0), *user, "Rerusted user-v1 vector");
        vectors.push(json!({"seed": seed, "words": phrase, "user_pk": user}));
    }
    let s = user_seed();
    let mut swapped: Vec<&str> = s.words().to_vec();
    swapped.swap(0, 1);
    assert_eq!(Seed::from_words(&swapped.join(" ")), Err(WordsError::Checksum));
    assert_eq!(Seed::from_words("abandon abandon"), Err(WordsError::Count(2)));
    json!({
        "description": "24 words ↔ seed ↔ user key (docs/registry.md#user-key). words = BIP39 English over the 32-byte seed (no PBKDF2); user key = Ed25519 with secret seed SHA-256(\"rerusted/user/1\" ‖ seed), the same as Rerusted's identity crate.",
        "user_key_context": "rerusted/user/1",
        "vectors": vectors,
        "invalid": [
            {"name": "checksum", "words": swapped.join(" "), "error": "checksum"},
            {"name": "count", "words": "abandon abandon", "error": "count"},
            {"name": "unknown", "words": s.phrase().replacen(s.words()[3], "zzzz", 1), "error": "unknown"},
        ],
    })
}

fn cert_fields(c: &DeviceCert) -> Value {
    json!({
        "user_pk": h(c.user.0),
        "device_pk": h(c.device),
        "kind": c.kind.byte(),
        "caps": c.caps.0,
        "caps_names": c.caps.names(),
        "issued_at": c.issued_at,
        "expires_at": c.expires_at.unwrap_or(0),
        "name": c.name,
    })
}

fn cert() -> Value {
    let approver = Approver::new(user_seed().user_key());
    let req = CertRequest {
        device: device_pk(),
        kind: DeviceKind::Remote,
        caps: Caps::REMOTE,
        name: "ARC".into(),
    };
    let cert = approver.certify(&req, ISSUED_AT, None).unwrap();
    let bytes = cert.encode();
    assert_eq!(DeviceCert::decode(&bytes).unwrap(), cert);
    let runner = approver
        .certify(
            &CertRequest {
                device: SigningKey::from_bytes(&[0x21; 32]).verifying_key().to_bytes(),
                kind: DeviceKind::Phone,
                caps: Caps::LOCAL_MODEL | Caps::RUNNER,
                name: "Pixel 9 Pro".into(),
            },
            ISSUED_AT,
            Some(ISSUED_AT + 365 * 86400),
        )
        .unwrap();

    let mut invalid = Vec::new();
    let mut case = |name: &str, b: Vec<u8>| {
        let e = DeviceCert::decode(&b).unwrap_err();
        invalid.push(json!({"name": name, "cert": h(&b), "error": err_name(&e)}));
    };
    let mut t = bytes.clone();
    t[0] = 2;
    case("bad_version", t);
    case("truncated", bytes[..bytes.len() - 1].to_vec());
    let mut t = bytes.clone();
    t[86] = 33;
    case("name_too_long", t);
    let mut t = bytes.clone();
    t[66] ^= 0x02; // caps: grant RUNNER
    case("caps_tampered", t);
    let mut t = bytes.clone();
    let n = t.len();
    t[n - 1] ^= 0x01;
    case("sig_flipped", t);
    let other = Approver::new(Seed::from_bytes([0xee; 32]).user_key());
    let forged = other.certify(&req, ISSUED_AT, None).unwrap();
    let mut t = forged.encode();
    t[1..33].copy_from_slice(&cert.user.0); // claims our user, other key signed
    case("other_signer", t);

    json!({
        "description": "Device certificate v1 (docs/registry.md#certificate). Little-endian. sig = Ed25519(user key, context ‖ bytes[0 .. 87 + name_len]). A verifier checks: ver, length = 151 + name_len, name_len ≤ 32, user_pk is its user, device_pk is the peer's key, the signature, expires_at (0 = never) > now, caps ⊇ needed.",
        "context": std::str::from_utf8(CERT_CONTEXT).unwrap(),
        "user_seed": h(user_seed().as_bytes()),
        "user_words": user_seed().phrase(),
        "device_seed": h(DEVICE_SEED),
        "valid": [
            {"name": "arc", "fields": cert_fields(&cert), "cert": h(&bytes), "signed_bytes": h([CERT_CONTEXT, &cert.body()].concat()), "len": bytes.len()},
            {"name": "phone_expiring", "fields": cert_fields(&runner), "cert": h(runner.encode()), "signed_bytes": h([CERT_CONTEXT, &runner.body()].concat()), "len": runner.encode().len()},
        ],
        "invalid": invalid,
        "kinds": {"remote": 1, "phone": 2, "runner": 3, "desktop": 4},
        "caps": {"remote": Caps::REMOTE.0, "runner": Caps::RUNNER.0, "local-model": Caps::LOCAL_MODEL.0},
    })
}

fn revocation() -> Value {
    let approver = Approver::new(user_seed().user_key());
    let r = approver.revoke(&device_pk(), ISSUED_AT + 60);
    let bytes = r.encode();
    assert_eq!(Revocation::decode(&bytes).unwrap(), r);
    let mut reg = Registry::new(approver.user());
    reg.add_cert(
        approver
            .certify(
                &CertRequest {
                    device: device_pk(),
                    kind: DeviceKind::Remote,
                    caps: Caps::REMOTE,
                    name: "ARC".into(),
                },
                ISSUED_AT,
                None,
            )
            .unwrap(),
    )
    .unwrap();
    reg.add_revocation(r.clone()).unwrap();
    assert!(reg.check(&device_pk(), Caps::NONE, ISSUED_AT + 61).is_err());
    let mut flipped = bytes.clone();
    flipped[70] ^= 1;
    assert_eq!(Revocation::decode(&flipped).unwrap_err(), Error::BadSignature);
    json!({
        "description": "Revocation v1 (docs/registry.md#revocation): the user key takes device_pk out for good. Little-endian. sig = Ed25519(user key, context ‖ bytes[0 .. 73]).",
        "context": std::str::from_utf8(REVOKE_CONTEXT).unwrap(),
        "user_pk": h(r.user.0),
        "device_pk": h(r.device),
        "revoked_at": r.revoked_at,
        "revocation": h(&bytes),
        "signed_bytes": h([REVOKE_CONTEXT, &r.body()].concat()),
        "invalid": [{"name": "time_tampered", "revocation": h(&flipped), "error": "bad_signature"}],
    })
}

fn pairing() -> Value {
    let req = PairRequest::new(&DEVICE_SEED, DeviceKind::Runner, Caps::RUNNER, "MacBook");
    let bytes = req.encode();
    assert_eq!(PairRequest::decode(&bytes).unwrap(), req);
    let user = user_seed().user_key().id();
    json!({
        "description": "Pairing (docs/registry.md#pairing). request sig = Ed25519(device key, context ‖ bytes before sig). code = enet-core install_code(hex device_pk). compare_code = install_code(hex SHA-256(compare_context ‖ device_pk ‖ user_pk)): what both screens show after a pasted ticket. space = SHA-256(\"device-registry/space/v1\" ‖ user_pk).",
        "context": std::str::from_utf8(PAIR_CONTEXT).unwrap(),
        "device_seed": h(DEVICE_SEED),
        "device_pk": h(device_pk()),
        "request": h(&bytes),
        "code": pairing_code(&device_pk()),
        "compare_context": std::str::from_utf8(COMPARE_CONTEXT).unwrap(),
        "compare_code": compare_code(&device_pk(), &user),
        "offer_message": h(PairMessage::Offer { user }.encode()),
        "user_pk": h(user.0),
        "space_id": h(space_id(&user)),
    })
}

/// The computer's QR code and the offer of the phone that scanned it.
fn scan() -> Value {
    use device_registry::scan::{LINK_PREFIX, SCAN_CONTEXT, SCAN_TTL_SECS};
    use device_registry::{Answer, ScanLink, ScanRefusal, ScannedOffer};
    use enet_core::{EndpointId, Ticket};
    const PHONE_SEED: [u8; 32] = [0x60; 32];

    let secret: [u8; 16] = std::array::from_fn(|i| 0xa0 + i as u8);
    let phone_pk = SigningKey::from_bytes(&PHONE_SEED).verifying_key().to_bytes();
    let mut ticket = Ticket::new(EndpointId::from_bytes(&device_pk()).unwrap());
    ticket.addrs.push("192.0.2.7:4433".parse().unwrap());
    let link = ScanLink { ticket: ticket.clone(), secret };
    assert_eq!(ScanLink::parse(&link.encode()).unwrap(), link);
    let user = user_seed().user_key().id();
    let offers: Vec<Value> = [Answer::Unset, Answer::Exponential, Answer::Computer]
        .into_iter()
        .map(|answer| {
            let offer = ScannedOffer::new(&secret, &device_pk(), &phone_pk, user, answer, "iPhone");
            json!({"answer": answer.byte(), "message": h(PairMessage::Scanned(offer).encode())})
        })
        .collect();
    let text = link.encode();
    let invalid: Vec<Value> = [
        ("the ARC's own link", text.replace("/c#", "/a#")),
        ("another host", text.replace("agentremotecontrols.com", "agentremotecontrols.com.evil.io")),
        ("a newer version", text.replace("#1", "#2")),
        ("cut short", text[..LINK_PREFIX.len() + 20].to_string()),
        ("not https", text.replace("https:", "http:")),
        ("a pasted ticket", ticket.to_string()),
    ]
    .into_iter()
    .map(|(name, link)| json!({"name": name, "link": link, "error": err_name(&ScanLink::parse(&link).unwrap_err())}))
    .collect();
    json!({
        "description": "Scan to connect a computer (docs/registry.md#scanning). link = prefix ‖ \"1\" ‖ base64url(secret[16] ‖ ticket bytes). message = 5 ‖ ver=1 ‖ user_pk ‖ answer ‖ name_len ‖ name ‖ proof; proof = keyed BLAKE2b-256(key = secret, context ‖ device_pk ‖ approver_pk ‖ the message's bytes between its tag and the proof). answer: 0 not chosen, 1 Exponential, 2 Claude or Codex on the computer.",
        "context": std::str::from_utf8(SCAN_CONTEXT).unwrap(),
        "ttl_secs": SCAN_TTL_SECS,
        "link": text,
        "secret": h(secret),
        "ticket": ticket.to_string(),
        "device_pk": h(device_pk()),
        "approver_pk": h(phone_pk),
        "user_pk": h(user.0),
        "name": "iPhone",
        "offers": offers,
        "refused": {
            "spent": h(PairMessage::ScanRefused(ScanRefusal::Spent).encode()),
            "proof": h(PairMessage::ScanRefused(ScanRefusal::Proof).encode()),
        },
        "invalid_links": invalid,
    })
}

fn seq32(start: u8) -> [u8; 32] {
    std::array::from_fn(|i| start + i as u8)
}

/// user → ARC cert + endpoint cert → a Noise handshake whose payloads carry
/// them. Seeds and ephemerals are fixtures/proto/handshake.json's.
fn chain() -> Value {
    use arc_proto::identity::ed25519_pk;
    use arc_proto::noise::{HandshakePayload, Initiator, Responder};
    use device_registry::noise;

    let approver = Approver::new(user_seed().user_key());
    let user = approver.user();
    let (arc, ep) = (seq32(0x00), seq32(0x20));
    let (arc_e, ep_e) = (seq32(0x40), seq32(0x60));
    let (arc_pk, ep_pk) = (ed25519_pk(&arc), ed25519_pk(&ep));
    let arc_cert = approver
        .certify(
            &CertRequest {
                device: arc_pk,
                kind: DeviceKind::Remote,
                caps: Caps::REMOTE,
                name: "ARC".into(),
            },
            ISSUED_AT,
            None,
        )
        .unwrap();
    let ep_cert = approver
        .certify(
            &CertRequest {
                device: ep_pk,
                kind: DeviceKind::Runner,
                caps: Caps::RUNNER,
                name: "MacBook".into(),
            },
            ISSUED_AT,
            None,
        )
        .unwrap();
    let now = ISSUED_AT + 1;

    // The ARC knows only the pinned user: an empty registry. It accepts an
    // endpoint with runner OR local-model.
    let arc_view = Registry::new(user);
    let ep_view = Registry::new(user);
    let endpoint_caps = Caps::RUNNER | Caps::LOCAL_MODEL;
    let (i, msg1) = Initiator::start_with_ephemeral(&arc, Some(arc_cert.encode()), &arc_e).unwrap();
    let (r, msg2) = Responder::respond_with_ephemeral(&ep, Some(ep_cert.encode()), &msg1, &ep_e).unwrap();
    let (msg3, a) = i
        .read_msg2(&msg2, |p| {
            noise::check(&arc_view, p, Caps::NONE, now).is_ok_and(|c| c.caps.intersects(endpoint_caps))
        })
        .unwrap();
    let b = r.read_msg3(&msg3, noise::trust(&ep_view, Caps::REMOTE, now)).unwrap();
    assert_eq!(a.handshake_hash, b.handshake_hash);
    assert_eq!(a.peer.cert.as_deref(), Some(&ep_cert.encode()[..]));
    assert_eq!(b.peer.cert.as_deref(), Some(&arc_cert.encode()[..]));

    // After the ARC is revoked the endpoint refuses the same msg3.
    let mut revoked_view = Registry::new(user);
    revoked_view
        .add_revocation(approver.revoke(&arc_pk, ISSUED_AT + 1))
        .unwrap();
    let (i, msg1) = Initiator::start_with_ephemeral(&arc, Some(arc_cert.encode()), &arc_e).unwrap();
    let (r, msg2) = Responder::respond_with_ephemeral(&ep, Some(ep_cert.encode()), &msg1, &ep_e).unwrap();
    let (msg3_again, _) = i.read_msg2(&msg2, |_| true).unwrap();
    assert_eq!(msg3_again, msg3);
    assert_eq!(
        r.read_msg3(&msg3, noise::trust(&revoked_view, Caps::REMOTE, now))
            .unwrap_err(),
        arc_proto::Error::Untrusted
    );

    json!({
        "description": "The whole chain (docs/registry.md#certificate, docs/proto.md#handshake): the user key certifies the ARC (remote) and the endpoint (runner); the handshake carries each cert as payload key 2. The ARC, pinned to user_pk, accepts the endpoint when its cert verifies, device_pk == payload key 1 and caps & (runner|local-model) != 0; the endpoint accepts the ARC when its cert verifies, has remote and is not revoked. Seeds and ephemerals = fixtures/proto/handshake.json. now = issued_at + 1.",
        "user_words": user_seed().phrase(),
        "user_pk": h(user.0),
        "now": now,
        "arc": {"ed25519_seed": h(arc), "ed25519_pk": h(arc_pk), "ephemeral_sk": h(arc_e), "cert": h(arc_cert.encode()), "needs_from_endpoint_any_of": endpoint_caps.0},
        "endpoint": {"ed25519_seed": h(ep), "ed25519_pk": h(ep_pk), "ephemeral_sk": h(ep_e), "cert": h(ep_cert.encode()), "needs_from_arc": Caps::REMOTE.0},
        "msg1": h(&msg1),
        "msg2_payload": h(HandshakePayload { ed25519_pk: ep_pk, cert: Some(ep_cert.encode()), waits_for: arc_proto::noise::WaitsFor::Unsaid, sealed_screens: false, pictures: false, whole_asks: false }.encode()),
        "msg2": h(&msg2),
        "msg3_payload": h(HandshakePayload { ed25519_pk: arc_pk, cert: Some(arc_cert.encode()), waits_for: arc_proto::noise::WaitsFor::Unsaid, sealed_screens: false, pictures: false, whole_asks: false }.encode()),
        "msg3": h(&msg3),
        "handshake_hash": h(a.handshake_hash),
        "revoked_arc": {"revocation": h(approver.revoke(&arc_pk, ISSUED_AT + 1).encode()), "endpoint_accepts_msg3": false},
    })
}

/// Keys sorted at every level, whether or not a workspace crate turns on
/// serde_json's `preserve_order` (eagent's agent-client-protocol does, and
/// `cargo test --workspace` unifies features).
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
fn fixtures() {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../arc/fixtures/registry");
    let files = [
        ("words.json", words()),
        ("cert.json", cert()),
        ("revocation.json", revocation()),
        ("pairing.json", pairing()),
        ("scan.json", scan()),
        ("chain.json", chain()),
    ];
    let bless = std::env::var_os("REGISTRY_BLESS").is_some();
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
        "fixtures/registry drifted: {drift:?}. If intended (a format change needs the lead's OK), run `REGISTRY_BLESS=1 cargo test -p device-registry --test fixtures`."
    );
}
