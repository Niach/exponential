//! The ARC app, as far as pairing by scan and signing the computer in go
//! (#ARC-44): a real eNet node with the user's key.
#![allow(dead_code)]

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use arc_proto::sealed::{Command, Event as Told, Sealed};
use arc_proto::voice_wire;
use device_registry::net::now_secs;
use device_registry::{Answer, Approver, Caps, CertRequest, DeviceKind, PairMessage, Registry, ScanLink, ScannedOffer, Seed};
use enet_core::{EndpointId, Event, Identity, NetConfig, Node, Ticket};

pub mod arc;

pub const WAIT: Duration = Duration::from_secs(30);

/// How long the phone waits before it asks again.
const AGAIN: Duration = Duration::from_secs(3);

/// An `agent.link.info`: state, server, code.
pub type Info = (String, Option<String>, Option<String>);

pub struct Phone {
    pub node: Arc<Node>,
    events: tokio::sync::mpsc::UnboundedReceiver<Event>,
    approver: Approver,
    /// Never in a message.
    secrets: Vec<String>,
}

impl Phone {
    pub async fn new(seed: u8, user: u8, net: NetConfig, secrets: &[&str]) -> Phone {
        let node = Arc::new(Node::start(net, Identity::from_bytes([seed; 32])).await.unwrap());
        let events = node.events().unwrap();
        let approver = Approver::new(Seed::from_bytes([user; 32]).user_key());
        Phone { node, events, approver, secrets: secrets.iter().map(|secret| secret.to_string()).collect() }
    }

    /// The user's devices: this phone, and another one.
    fn registry(&self, other: &Phone) -> Registry {
        let mut registry = Registry::new(self.approver.user());
        for (phone, name) in [(self, "Anna's iPhone"), (other, "A phone with a very long name 32")] {
            let device = *phone.node.endpoint_id().as_bytes();
            let request = CertRequest { device, kind: DeviceKind::Phone, caps: Caps::NONE, name: name.into() };
            registry.add_cert(self.approver.certify(&request, now_secs(), None).unwrap()).unwrap();
        }
        registry.add_cert(arc::certificate(&self.approver)).unwrap();
        registry
    }

    async fn message(&mut self) -> Vec<u8> {
        loop {
            if let Event::Chat { message, .. } = self.events.recv().await.expect("events open") {
                return message.body;
            }
        }
    }

    /// Scans and grants; the computer it paired.
    pub async fn pair(&mut self, link: &str, other: &Phone) -> EndpointId {
        let link = ScanLink::parse(link).unwrap();
        let to = link.ticket.endpoint_id;
        self.node.add_ticket(&link.ticket);
        self.node.access().allow(to);
        let own = *self.node.endpoint_id().as_bytes();
        let offer = ScannedOffer::new(&link.secret, to.as_bytes(), &own, self.approver.user(), Answer::Exponential, "Anna's iPhone");
        self.node.send_chat(to, PairMessage::Scanned(offer).encode()).await.unwrap();
        let PairMessage::Request(request) = PairMessage::decode(&self.message().await).unwrap() else { panic!("a request") };
        let cert = self.approver.approve_scanned(&link, to.as_bytes(), &request, now_secs()).unwrap();
        let registry = self.registry(other).export();
        self.node.send_chat(to, PairMessage::Grant { cert, registry }.encode()).await.unwrap();
        to
    }

    /// The computer's service listens at `addr`: outside of tests the relay
    /// finds it.
    pub fn meet(&self, computer: EndpointId, addr: SocketAddr) {
        self.node.access().allow(computer);
        self.node.add_ticket(&Ticket { addrs: vec![addr], ..Ticket::new(computer) });
    }

    pub async fn say(&self, to: EndpointId, command: Command) -> bool {
        let bytes = voice_wire::encode(&Sealed::Command(command)).unwrap();
        matches!(tokio::time::timeout(AGAIN, self.node.send_chat(to, bytes)).await, Ok(Ok(_)))
    }

    /// The next `agent.link.info`.
    pub async fn told(&mut self) -> Info {
        tokio::time::timeout(WAIT, self.next()).await.expect("an answer")
    }

    async fn next(&mut self) -> Info {
        loop {
            let message = self.message().await;
            if !voice_wire::is_voice(&message) {
                continue;
            }
            for secret in &self.secrets {
                assert!(!message.windows(secret.len()).any(|bytes| bytes == secret.as_bytes()), "a message names a secret");
            }
            if let Sealed::Event(Told::AgentLinkInfo { state, server, code }) = voice_wire::decode(&message).unwrap() {
                return (state, server, code);
            }
        }
    }

    /// The next `agent.sign_in.info`: id, state, url, code, reason.
    pub async fn told_of_an_agent(&mut self) -> (String, String, Option<String>, Option<String>, Option<String>) {
        tokio::time::timeout(WAIT, async {
            loop {
                let message = self.message().await;
                if !voice_wire::is_voice(&message) {
                    continue;
                }
                if let Sealed::Event(Told::AgentSignInInfo { id, state, url, code, reason }) = voice_wire::decode(&message).unwrap() {
                    return (id, state, url, code, reason);
                }
            }
        })
        .await
        .expect("an answer")
    }

    /// How the attempt ends; a `confirm` said twice is no end.
    pub async fn ends(&mut self) -> String {
        loop {
            let (state, ..) = self.told().await;
            if state != "confirm" {
                return state;
            }
        }
    }

    /// Asks until it hears: what went to the program that paired is lost.
    pub async fn asks(&mut self, computer: EndpointId) -> Info {
        tokio::time::timeout(WAIT, async {
            loop {
                self.say(computer, Command::AgentLink).await;
                if let Ok(told) = tokio::time::timeout(AGAIN, self.next()).await {
                    return told;
                }
            }
        })
        .await
        .expect("an answer")
    }
}
