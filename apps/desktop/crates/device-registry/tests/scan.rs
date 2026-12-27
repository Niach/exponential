//! A scanned code opens once, for a while, and only for the phone that
//! scanned it; without one, both people compare (`device_registry::pair`).

use device_registry::scan::{SCAN_TTL_SECS, SECRET_LEN};
use device_registry::{
    Answer, Approver, Candidate, CandidateStep, Caps, DeviceKind, Error, PairMessage, PairRequest, Registry, ScanLink,
    ScanRefusal, ScanWindow, ScannedOffer, Seed,
};

const SECRET: [u8; SECRET_LEN] = [9; SECRET_LEN];
const PHONE: [u8; 32] = [1; 32];
const STRANGER: [u8; 32] = [2; 32];

fn approver(byte: u8) -> Approver {
    Approver::new(Seed::from_bytes([byte; 32]).user_key())
}

fn computer() -> (Candidate, ScanWindow) {
    (Candidate::new(&[3; 32], DeviceKind::Runner, Caps::RUNNER, "MacBook"), ScanWindow::new(SECRET, 100))
}

fn scan_named(secret: &[u8; SECRET_LEN], c: &Candidate, from: &[u8; 32], user: &Approver, name: &str) -> Vec<u8> {
    let offer = ScannedOffer::new(secret, &c.device(), from, user.user(), Answer::Exponential, name);
    PairMessage::Scanned(offer).encode()
}

fn scan(secret: &[u8; SECRET_LEN], c: &Candidate, from: &[u8; 32], user: &Approver) -> Vec<u8> {
    scan_named(secret, c, from, user, "iPhone")
}

fn plain(user: &Approver) -> Vec<u8> {
    PairMessage::Offer { user: user.user() }.encode()
}

fn decline() -> Vec<u8> {
    PairMessage::Decline.encode()
}

fn request_of(message: &[u8]) -> PairRequest {
    let PairMessage::Request(request) = PairMessage::decode(message).unwrap() else { panic!("a request") };
    request
}

fn grant(user: &Approver, request: &[u8]) -> Vec<u8> {
    let cert = user.approve(&request_of(request), Caps::RUNNER, 1_800_000_000, None).unwrap();
    PairMessage::Grant { cert, registry: Registry::new(user.user()).export() }.encode()
}

fn reply(step: Result<CandidateStep, Error>) -> Vec<u8> {
    let Ok(CandidateStep::Reply(reply)) = step else { panic!("a reply") };
    reply
}

fn compare(step: Result<CandidateStep, Error>) -> (Vec<u8>, String) {
    let Ok(CandidateStep::Compare { reply, code }) = step else { panic!("a code to compare") };
    (reply, code)
}

fn refused(step: Result<CandidateStep, Error>) -> ScanRefusal {
    let PairMessage::ScanRefused(why) = PairMessage::decode(&reply(step)).unwrap() else { panic!("a refusal") };
    why
}

#[test]
fn a_scan_pairs_and_brings_the_choice() {
    let (mut c, mut w) = computer();
    let me = approver(7);
    let msg = scan_named(&SECRET, &c, &PHONE, &me, "Anna\u{1b}[2J\u{202e}'s");
    let request = reply(c.on_message(&PHONE, &msg, &mut w, 101));
    let scanned = c.scanned().unwrap();
    assert_eq!((scanned.name.as_str(), scanned.answer), ("Anna[2J's", Answer::Exponential));
    let step = c.on_message(&PHONE, &grant(&me, &request), &mut w, 102).unwrap();
    assert!(matches!(step, CandidateStep::Paired { cert, .. } if cert.user == me.user()));
}

#[test]
fn a_code_opens_once_and_not_forever() {
    let (mut c, mut w) = computer();
    let msg = scan(&SECRET, &c, &PHONE, &approver(7));
    let request = reply(c.on_message(&PHONE, &msg, &mut w, 101));
    assert!(w.spent(101));
    // The same message again only asks for the lost answer.
    assert_eq!(reply(c.on_message(&PHONE, &msg, &mut w, 101)), request);
    let (stranger, other) = (scan(&SECRET, &c, &STRANGER, &approver(8)), scan(&SECRET, &c, &PHONE, &approver(8)));
    assert_eq!(refused(c.on_message(&STRANGER, &msg, &mut w, 101)), ScanRefusal::Spent);
    assert_eq!(refused(c.on_message(&STRANGER, &stranger, &mut w, 101)), ScanRefusal::Spent);
    assert_eq!(refused(c.on_message(&PHONE, &other, &mut w, 101)), ScanRefusal::Spent);
    assert_eq!(c.scanned().unwrap().approver, PHONE);
    // The phone never grants: the next code works, the used one does not.
    c.abandon();
    w.renew([8; SECRET_LEN], 140);
    assert_eq!(refused(c.on_message(&PHONE, &msg, &mut w, 141)), ScanRefusal::Spent);
    let next = scan(&[8; SECRET_LEN], &c, &PHONE, &approver(7));
    reply(c.on_message(&PHONE, &next, &mut w, 141));

    let (mut c, mut w) = computer();
    let end = 100 + SCAN_TTL_SECS;
    assert!(!w.spent(end - 1));
    assert_eq!(refused(c.on_message(&PHONE, &msg, &mut w, end)), ScanRefusal::Spent);
    w.renew([8; SECRET_LEN], end);
    assert_eq!(refused(c.on_message(&PHONE, &msg, &mut w, end)), ScanRefusal::Spent);
    assert!(c.offered().is_none());
}

#[test]
fn a_wrong_proof_goes_on_by_comparing() {
    let (mut c, mut w) = computer();
    let me = approver(7);
    // Another secret, somebody else's message, a changed choice.
    let mut changed = scan(&SECRET, &c, &PHONE, &me);
    changed[1 + 33] = 2;
    for (from, msg) in [
        (PHONE, scan(&[8; SECRET_LEN], &c, &PHONE, &me)),
        (STRANGER, scan(&SECRET, &c, &PHONE, &me)),
        (PHONE, changed),
    ] {
        assert_eq!(refused(c.on_message(&from, &msg, &mut w, 101)), ScanRefusal::Proof);
        assert!(c.offered().is_none() && c.scanned().is_none() && !w.spent(101));
    }
    let (request, code) = compare(c.on_message(&PHONE, &plain(&me), &mut w, 101));
    assert_eq!(code, request_of(&request).compare_code(&me.user()));
    assert!(c.confirm().is_none());
    let step = c.on_message(&PHONE, &grant(&me, &request), &mut w, 102).unwrap();
    assert!(matches!(step, CandidateStep::Paired { .. }) && c.scanned().is_none());
}

#[test]
fn after_a_scan_nobody_else_is_heard() {
    let (mut c, mut w) = computer();
    let (me, other) = (approver(7), approver(8));
    // Also when a stranger offered first.
    compare(c.on_message(&STRANGER, &plain(&other), &mut w, 101));
    let msg = scan(&SECRET, &c, &PHONE, &me);
    let request = reply(c.on_message(&PHONE, &msg, &mut w, 101));
    for msg in [plain(&other), grant(&other, &request), grant(&me, &request), decline()] {
        assert_eq!(c.on_message(&STRANGER, &msg, &mut w, 102).unwrap_err(), Error::NotAsked);
    }
    // Nor may the phone itself switch to another user.
    assert!(c.on_message(&PHONE, &plain(&other), &mut w, 102).is_err());
    assert!(c.on_message(&PHONE, &grant(&other, &request), &mut w, 102).is_err());
    assert_eq!(c.offered(), Some(me.user()));
    assert!(matches!(c.on_message(&PHONE, &decline(), &mut w, 103), Ok(CandidateStep::Declined)));
}

#[test]
fn a_pasted_ticket_waits_for_both_people() {
    let (mut c, mut w) = computer();
    let (me, thief) = (approver(7), approver(8));
    // Nobody grants or declines unasked.
    for msg in [decline(), grant(&me, &PairMessage::Request(PairRequest::new(&[3; 32], DeviceKind::Runner, Caps::RUNNER, "x")).encode())] {
        assert_eq!(c.on_message(&STRANGER, &msg, &mut w, 101).unwrap_err(), Error::NotAsked);
    }
    // A stranger who knows the ticket: its grant is held, its code differs.
    let (request, strange) = compare(c.on_message(&STRANGER, &plain(&thief), &mut w, 101));
    assert!(matches!(c.on_message(&STRANGER, &grant(&thief, &request), &mut w, 101), Ok(CandidateStep::Held)));
    assert_ne!(strange, request_of(&request).compare_code(&me.user()));
    c.reject();
    assert!(c.confirm().is_none());
    assert_eq!(c.on_message(&STRANGER, &plain(&thief), &mut w, 101).unwrap_err(), Error::NotAsked);
    // The person's own phone, which first takes its offer back.
    compare(c.on_message(&PHONE, &plain(&me), &mut w, 102));
    assert!(matches!(c.on_message(&PHONE, &decline(), &mut w, 102), Ok(CandidateStep::Withdrawn)));
    let (request, _) = compare(c.on_message(&PHONE, &plain(&me), &mut w, 102));
    assert!(matches!(c.on_message(&PHONE, &grant(&me, &request), &mut w, 103), Ok(CandidateStep::Held)));
    assert!(matches!(c.confirm(), Some(CandidateStep::Paired { cert, .. }) if cert.user == me.user()));
}

#[test]
fn a_scanned_computer_becomes_a_runner_and_nothing_else() {
    let me = approver(7);
    let request = |kind, caps| PairRequest::new(&[3; 32], kind, caps, "MacBook");
    let device = request(DeviceKind::Runner, Caps::RUNNER).req.device;
    let ticket = enet_core::Ticket::new(enet_core::EndpointId::from_bytes(&device).unwrap());
    let link = ScanLink { ticket, secret: SECRET };
    let greedy = request(DeviceKind::Runner, Caps(u32::MAX));
    assert_eq!(me.approve_scanned(&link, &device, &greedy, 1).unwrap().caps, Caps::RUNNER);
    assert!(me.approve_scanned(&link, &device, &request(DeviceKind::Phone, Caps::RUNNER), 1).is_err());
    assert_eq!(me.approve_scanned(&link, &STRANGER, &greedy, 1).unwrap_err(), Error::NotAsked);
    let other = PairRequest::new(&[4; 32], DeviceKind::Runner, Caps::RUNNER, "MacBook");
    assert_eq!(me.approve_scanned(&link, &device, &other, 1).unwrap_err(), Error::NotAsked);
}

#[test]
fn a_name_is_plain_text_on_one_short_line() {
    let shown = |name: &str| device_registry::shown_name(name, "Phone");
    assert_eq!(shown("Anna's iPhone"), "Anna's iPhone");
    assert_eq!(shown("  Anna\n\u{1b}[2J\u{202e}\t iPhone "), "Anna [2J iPhone");
    assert_eq!(shown("📱 \u{e0041}Pixel\u{200b}"), "📱 Pixel");
    for nothing in ["", " \n ", "\u{200b}\u{3164}\u{2800}", "\u{200d}\u{fe0f}", "\u{202e}\u{2066}"] {
        assert_eq!(shown(nothing), "Phone", "{nothing:?}");
    }
    let long = shown(&"ä".repeat(500));
    assert_eq!(long, "ä".repeat(16), "32 bytes, no half letter");
}
