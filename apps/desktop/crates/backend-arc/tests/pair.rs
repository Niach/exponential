//! A phone scans the computer's link and both pair, over real eNet nodes on
//! localhost (#EXP-2808): no codes are compared, and the phone's choice
//! arrives. A phone with a wrong secret is told so and goes on by comparing.

use std::sync::Arc;
use std::time::Duration;

use backend_arc::pair::{pair, Pairing, Progress};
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
}
