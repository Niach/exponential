//! A phone scans the computer's link and both pair, over real eNet nodes on
//! localhost (#EXP-2808): no codes are compared, and the phone's choice
//! arrives. A phone with a wrong secret is told so and goes on by comparing.

use std::sync::Arc;
use std::time::Duration;

use backend_arc::pair::{pair, pair_until, PairError, Pairing, Progress};
use device_registry::net::now_secs;
use device_registry::{Answer, Approver, Caps, PairMessage, Registry, ScanLink, ScanRefusal, ScannedOffer, Seed};
use enet_core::{Event, Identity, NetConfig, Node};

const WAIT: Duration = Duration::from_secs(20);
const COMPUTER: [u8; 32] = [0x42; 32];

async fn node(seed: [u8; 32]) -> Arc<Node> {
    Arc::new(Node::start(NetConfig::local_only(), Identity::from_bytes(seed)).await.expect("node starts"))
}

struct Phone {
    node: Arc<Node>,
    events: tokio::sync::mpsc::UnboundedReceiver<Event>,
    approver: Approver,
    link: ScanLink,
}

impl Phone {
    async fn scan(link: &str) -> Phone {
        let node = node([0x41; 32]).await;
        let events = node.events().expect("events");
        let link = ScanLink::parse(link).expect("the link");
        node.add_ticket(&link.ticket);
        node.access().allow(link.ticket.endpoint_id);
        Phone { node, events, approver: Approver::new(Seed::from_bytes([0x5a; 32]).user_key()), link }
    }

    async fn send(&mut self, message: PairMessage) {
        self.node.send_chat(self.link.ticket.endpoint_id, message.encode()).await.expect("sent");
    }

    async fn heard(&mut self) -> PairMessage {
        loop {
            if let Event::Chat { message, .. } = self.events.recv().await.expect("events open") {
                return PairMessage::decode(&message.body).expect("a pair message");
            }
        }
    }

    async fn offer(&mut self, secret: &[u8; 16]) {
        let (device, own) = (*self.link.ticket.endpoint_id.as_bytes(), *self.node.endpoint_id().as_bytes());
        let offer =
            ScannedOffer::new(secret, &device, &own, self.approver.user(), Answer::Exponential, "Anna's iPhone");
        self.send(PairMessage::Scanned(offer)).await;
    }

    /// Grants and returns the code a person would compare.
    async fn grant(&mut self) -> String {
        let PairMessage::Request(request) = self.heard().await else { panic!("a request") };
        let from = *self.link.ticket.endpoint_id.as_bytes();
        let cert = self.approver.approve_scanned(&self.link, &from, &request, now_secs()).unwrap();
        let registry = Registry::new(self.approver.user()).export();
        self.send(PairMessage::Grant { cert, registry }).await;
        request.compare_code(&self.approver.user())
    }
}

/// Runs the computer's side and, once its code shows, `phone` with the link.
/// Returns the pairing and what the screen said; the person says yes.
async fn with_phone<F: std::future::Future<Output = Phone>>(phone: impl FnOnce(String) -> F) -> (Pairing, Vec<String>) {
    let (show, shown) = tokio::sync::oneshot::channel();
    let mut show = Some(show);
    let mut scanned = Vec::new();
    let computer = node(COMPUTER).await;
    let pairing = pair(computer.clone(), COMPUTER, "MacBook Pro", WAIT, |progress| match progress {
        Progress::Waiting(waiting) => {
            if let Some(show) = show.take() {
                let _ = show.send(waiting.link);
            }
        }
        Progress::Scanned { phone } => scanned.push(phone),
        Progress::Compare { code, same } => {
            scanned.push(code);
            let _ = same.send(true);
        }
    });
    let (pairing, _phone) = tokio::time::timeout(WAIT, async {
        tokio::join!(pairing, async { phone(shown.await.expect("a code shows")).await })
    })
    .await
    .expect("paired in time");
    (pairing.map_err(|e| e.to_string()).unwrap(), scanned)
}

#[tokio::test(flavor = "multi_thread")]
async fn a_scan_pairs_without_comparing() {
    let (pairing, scanned) = with_phone(|link| async move {
        let mut phone = Phone::scan(&link).await;
        let secret = phone.link.secret;
        phone.offer(&secret).await;
        phone.grant().await;
        phone
    })
    .await;
    assert_eq!(pairing.answer, Answer::Exponential);
    assert_eq!(scanned, ["Anna's iPhone"]);
    assert_eq!(pairing.paired.cert.caps, Caps::RUNNER);
    // This phone may sign the computer in (#ARC-44).
    let phone = Identity::from_bytes([0x41; 32]).endpoint_id();
    assert_eq!(pairing.scanned.as_ref(), Some(phone.as_bytes()));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_wrong_secret_falls_back_to_comparing() {
    let (tell, phone_code) = tokio::sync::oneshot::channel();
    let (pairing, seen) = with_phone(|link| async move {
        let mut phone = Phone::scan(&link).await;
        phone.offer(&[0; 16]).await;
        assert_eq!(phone.heard().await, PairMessage::ScanRefused(ScanRefusal::Proof));
        let user = phone.approver.user();
        phone.send(PairMessage::Offer { user }).await;
        let _ = tell.send(phone.grant().await);
        phone
    })
    .await;
    assert_eq!(pairing.answer, Answer::Unset);
    assert_eq!(seen, [phone_code.await.unwrap()]);
    assert_eq!(pairing.scanned, None, "a compared code signs nobody in");
}

/// What the person at the computer does while the codes show.
#[derive(Clone, Copy, PartialEq)]
enum Does {
    SaysNo,
    /// Nothing, until the time is up.
    Nothing,
    /// Closes the window: the question goes, and with it the pairing.
    Leaves,
}

/// The phone compares, says yes and hears no from the computer. Another
/// grant after that pairs nothing either.
async fn the_phone_hears_no(does: Does, timeout: Duration) -> PairError {
    let (show, shown) = tokio::sync::oneshot::channel();
    let (asked, ask) = tokio::sync::oneshot::channel();
    let (leave, left) = tokio::sync::oneshot::channel::<()>();
    let (mut show, mut asked) = (Some(show), Some(asked));
    let computer = node(COMPUTER).await;
    let stop = async { drop(left.await) };
    let pairing = pair_until(computer.clone(), COMPUTER, "MacBook Pro", timeout, stop, |progress| match progress {
        Progress::Waiting(waiting) => {
            if let Some(show) = show.take() {
                let _ = show.send(waiting.link);
            }
        }
        Progress::Scanned { .. } => panic!("nothing was scanned"),
        Progress::Compare { same, .. } => {
            let _ = asked.take().expect("asked once").send(same);
        }
    });
    let phone = async {
        let mut phone = Phone::scan(&shown.await.unwrap()).await;
        let user = phone.approver.user();
        phone.send(PairMessage::Offer { user }).await;
        let PairMessage::Request(request) = phone.heard().await else { panic!("a request") };
        let grant = PairMessage::Grant {
            cert: phone.approver.approve(&request, Caps::RUNNER, now_secs(), None).unwrap(),
            registry: Registry::new(user).export(),
        };
        phone.send(grant.clone()).await;
        let same = ask.await.unwrap();
        // Kept, the question stays open.
        let _open = match does {
            Does::SaysNo => {
                same.send(false).unwrap();
                (None, Some(leave))
            }
            Does::Nothing => (Some(same), Some(leave)),
            Does::Leaves => {
                drop(same);
                leave.send(()).unwrap();
                (None, None)
            }
        };
        assert_eq!(phone.heard().await, PairMessage::Decline);
        // It may be out of reach by now.
        let to = phone.link.ticket.endpoint_id;
        let _ = tokio::time::timeout(Duration::from_secs(2), phone.node.send_chat(to, grant.encode())).await;
        // Its leave stays open until the pairing ended by itself.
        (phone, _open)
    };
    let (pairing, (phone, _open)) =
        tokio::time::timeout(WAIT, async { tokio::join!(pairing, phone) }).await.expect("in time");
    assert!(!computer.access().allowed_peers().contains(&phone.node.endpoint_id()), "it keeps no access");
    pairing.err().expect("nothing was paired")
}

/// #ARC-3 amendments 26: the person here says no. The phone hears it, and its
/// grant, sent before or after, pairs nothing.
#[tokio::test(flavor = "multi_thread")]
async fn a_no_tells_the_phone_and_refuses_its_grant() {
    let err = the_phone_hears_no(Does::SaysNo, Duration::from_secs(5)).await;
    assert!(matches!(err, PairError::Timeout(_)), "{err}");
}

/// The pairing ends while the codes show: the phone hears a no as well.
#[tokio::test(flavor = "multi_thread")]
async fn an_unanswered_question_is_a_no() {
    let err = the_phone_hears_no(Does::Nothing, Duration::from_secs(3)).await;
    assert!(matches!(err, PairError::Timeout(_)), "{err}");
    let err = the_phone_hears_no(Does::Leaves, WAIT).await;
    assert_eq!(err, PairError::Stopped);
}

/// A stand-in phone for trying the tray app by hand: reads what it scans (a
/// link) or is given (a code) from the file `ARC_SCAN`, pairs, and prints the
/// code a person compares. `ARC_ANSWER` = who answers.
#[tokio::test(flavor = "multi_thread")]
async fn a_phone_for_the_tray_app() {
    let Some(file) = std::env::var_os("ARC_SCAN") else { return };
    let text = std::fs::read_to_string(file).unwrap();
    let mut seed = [0u8; 32];
    seed[..8].copy_from_slice(&now_secs().to_le_bytes());
    let node = Arc::new(Node::start(NetConfig::local_only(), Identity::from_bytes(seed)).await.unwrap());
    let mut events = node.events().unwrap();
    let approver = Approver::new(Seed::from_bytes(seed).user_key());
    let link = ScanLink::parse(text.trim());
    let ticket = link.as_ref().map_or_else(|_| text.trim().parse().expect("a link or a code"), |link| link.ticket.clone());
    let to = ticket.endpoint_id;
    node.add_ticket(&ticket);
    node.access().allow(to);
    let first = match &link {
        Ok(link) => {
            let answer = match std::env::var("ARC_ANSWER").as_deref() {
                Ok("computer") => Answer::Computer,
                Ok("exponential") => Answer::Exponential,
                _ => Answer::Unset,
            };
            PairMessage::Scanned(ScannedOffer::new(&link.secret, to.as_bytes(), node.endpoint_id().as_bytes(), approver.user(), answer, "Anna’s iPhone"))
        }
        Err(_) => PairMessage::Offer { user: approver.user() },
    };
    node.send_chat(to, first.encode()).await.unwrap();
    loop {
        let Event::Chat { message, .. } = events.recv().await.unwrap() else { continue };
        let PairMessage::Request(request) = PairMessage::decode(&message.body).unwrap() else { panic!("a request") };
        println!("code {}", request.compare_code(&approver.user()));
        let cert = match &link {
            Ok(link) => approver.approve_scanned(link, to.as_bytes(), &request, now_secs()).unwrap(),
            Err(_) => {
                tokio::time::sleep(Duration::from_secs(8)).await;
                approver.approve(&request, Caps::RUNNER, now_secs(), None).unwrap()
            }
        };
        node.send_chat(to, PairMessage::Grant { cert, registry: Registry::new(approver.user()).export() }.encode()).await.unwrap();
        tokio::time::sleep(Duration::from_secs(5)).await;
        return;
    }
}
