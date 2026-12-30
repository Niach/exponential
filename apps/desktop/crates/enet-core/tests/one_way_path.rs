//! ARC-88: the direct path works, then loses one direction. The side that
//! hears nothing any more must move to the relay by itself, within seconds.

use std::collections::BTreeSet;
use std::net::Ipv4Addr;
use std::sync::Arc;
use std::time::{Duration, Instant};

use enet_core::{Event, Identity, NetConfig, Node, PathKind, RelayChoice};
use iroh_relay::server::{RelayConfig, Server, ServerConfig};
use tokio::sync::mpsc::UnboundedReceiver;

/// How long a phone waits for an answer before it says "can't reach".
const ANSWER: Duration = Duration::from_secs(10);

async fn relay() -> (Server, String) {
    let mut config = ServerConfig::default();
    config.relay = Some(RelayConfig::new((Ipv4Addr::LOCALHOST, 0)));
    let server = Server::spawn(config).await.expect("relay starts");
    let url = format!("http://{}", server.http_addr().expect("http relay"));
    (server, url)
}

async fn node(relay: &str, secret: [u8; 32]) -> (Arc<Node>, UnboundedReceiver<Event>) {
    let config = NetConfig { relay: RelayChoice::Custom(vec![relay.to_string()]), ..NetConfig::local_only() };
    let node = Node::start(config, Identity::from_bytes(secret)).await.expect("node starts");
    let events = node.events().expect("events once");
    (Arc::new(node), events)
}

fn meet(a: &Node, b: &Node) {
    a.add_ticket(&b.ticket());
    b.add_ticket(&a.ticket());
    a.access().allow(b.endpoint_id());
    b.access().allow(a.endpoint_id());
}

async fn both_online(a: &Node, b: &Node) {
    for node in [a, b] {
        node.online(Duration::from_secs(15)).await.expect("the relay is up");
    }
}

/// Answers every question, as a computer does: on its own link to the asker.
fn answers(node: Arc<Node>, mut events: UnboundedReceiver<Event>) {
    tokio::spawn(async move {
        while let Some(e) = events.recv().await {
            if let Event::Chat { from, message } = e {
                let _ = node.send_chat(from, message.body).await;
            }
        }
    });
}

/// Asks once; how long the answer took.
async fn ask(phone: &Node, events: &mut UnboundedReceiver<Event>, computer: &Node, question: &str) -> Option<Duration> {
    let started = Instant::now();
    let answered = async {
        phone.send_chat(computer.endpoint_id(), question.into()).await.ok()?;
        loop {
            match events.recv().await? {
                Event::Chat { message, .. } if message.body == question.as_bytes() => return Some(()),
                _ => {}
            }
        }
    };
    tokio::time::timeout(ANSWER, answered).await.ok()??;
    Some(started.elapsed())
}

/// Everything `node` sends directly gets lost, over IPv4 and IPv6, or not any more.
fn lose_direct(ports: &BTreeSet<u16>, lost: bool) {
    for port in ports {
        if lost {
            iroh::fault::lose_direct_from(*port);
        } else {
            iroh::fault::restore_direct_from(*port);
        }
    }
}

fn direct_ports(node: &Node) -> BTreeSet<u16> {
    node.ticket().addrs.iter().map(|a| a.port()).collect()
}

async fn until_direct(a: &Node, b: &Node) {
    let started = Instant::now();
    while a.path_kind(&b.endpoint_id()) != Some(PathKind::Direct) || b.path_kind(&a.endpoint_id()) != Some(PathKind::Direct) {
        assert!(started.elapsed() < Duration::from_secs(15), "no direct path");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

/// What the computer sends directly gets lost from now on, for the running
/// phone and for one that starts again.
#[tokio::test(flavor = "multi_thread")]
async fn a_phone_that_hears_nothing_directly_goes_on_over_the_relay() {
    goes_on_over_the_relay(true).await;
}

/// They met before either had its relay.
#[tokio::test(flavor = "multi_thread")]
async fn also_when_the_relay_came_later() {
    goes_on_over_the_relay(false).await;
}

async fn goes_on_over_the_relay(relay_first: bool) {
    let (_relay, url) = relay().await;
    let secret = Identity::generate().to_bytes();
    let (computer, at_computer) = node(&url, Identity::generate().to_bytes()).await;
    let (phone, mut at_phone) = node(&url, secret).await;
    if relay_first {
        both_online(&phone, &computer).await;
    }
    meet(&phone, &computer);
    answers(computer.clone(), at_computer);
    ask(&phone, &mut at_phone, &computer, "works").await.expect("answered");
    until_direct(&phone, &computer).await;
    if !relay_first {
        both_online(&phone, &computer).await;
        tokio::time::sleep(Duration::from_secs(5)).await;
    }

    lose_direct(&direct_ports(&computer), true);
    let mut took = vec![ask(&phone, &mut at_phone, &computer, "lost?").await];
    // It knows by now: no question waits for the dead path again.
    for i in 0..5 {
        tokio::time::sleep(Duration::from_secs(1)).await;
        took.push(ask(&phone, &mut at_phone, &computer, &format!("again {i}")).await);
    }
    println!("running: {took:?}");
    // The question that finds out may get lost, the phone asks again.
    assert!(took[1..].iter().all(Option::is_some), "unanswered: {took:?}");
    assert!(took[1..].iter().flatten().all(|t| *t < Duration::from_secs(2)), "slow: {took:?}");

    // The app starts again.
    phone.shutdown().await.unwrap();
    let (phone, mut at_phone) = node(&url, secret).await;
    meet(&phone, &computer);
    let mut took = Vec::new();
    for i in 0..5 {
        took.push(ask(&phone, &mut at_phone, &computer, &format!("new app {i}")).await);
        tokio::time::sleep(Duration::from_secs(2)).await;
    }
    println!("started again: {took:?}");
    assert!(took.iter().all(Option::is_some), "unanswered: {took:?}");
    phone.shutdown().await.unwrap();
    computer.shutdown().await.unwrap();
}

/// The relay is gone as well: a dial still tries the silent direct address,
/// which works again.
#[tokio::test(flavor = "multi_thread")]
async fn a_silent_direct_path_is_dialled_again_when_the_relay_is_gone() {
    let (relay, url) = relay().await;
    let (computer, at_computer) = node(&url, Identity::generate().to_bytes()).await;
    let (phone, mut at_phone) = node(&url, Identity::generate().to_bytes()).await;
    both_online(&phone, &computer).await;
    meet(&phone, &computer);
    answers(computer.clone(), at_computer);
    ask(&phone, &mut at_phone, &computer, "works").await.expect("answered");
    until_direct(&phone, &computer).await;
    let ports = direct_ports(&computer);
    lose_direct(&ports, true);
    ask(&phone, &mut at_phone, &computer, "over the relay").await.expect("answered");
    lose_direct(&ports, false);
    relay.shutdown().await.unwrap();
    let started = Instant::now();
    let mut answered = None;
    while answered.is_none() && started.elapsed() < Duration::from_secs(45) {
        answered = ask(&phone, &mut at_phone, &computer, "directly").await;
    }
    println!("without a relay: answered after {:?}", started.elapsed());
    assert!(answered.is_some(), "never dialled directly again");
}

/// The phone just woke up: the direct path is one-way, and its relay is there
/// only a while later. Asking again and again gets through then.
#[tokio::test(flavor = "multi_thread")]
async fn a_dial_gets_through_once_the_relay_is_back() {
    let free = std::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let at = free.local_addr().unwrap();
    drop(free);
    let url = format!("http://{at}");
    let (computer, at_computer) = node(&url, Identity::generate().to_bytes()).await;
    let (phone, mut at_phone) = node(&url, Identity::generate().to_bytes()).await;
    lose_direct(&direct_ports(&computer), true);
    meet(&phone, &computer);
    // The relay, which the ticket doesn't name before it was reached.
    let mut ticket = computer.ticket();
    ticket.relays = vec![url.parse().unwrap()];
    phone.add_ticket(&ticket);
    answers(computer.clone(), at_computer);
    let late = tokio::spawn(async move {
        tokio::time::sleep(Duration::from_secs(8)).await;
        let mut config = ServerConfig::default();
        config.relay = Some(RelayConfig::new(at));
        Server::spawn(config).await.expect("relay starts")
    });
    let started = Instant::now();
    let mut answered = None;
    let mut asked = 0;
    while answered.is_none() && started.elapsed() < Duration::from_secs(60) {
        asked += 1;
        answered = ask(&phone, &mut at_phone, &computer, &format!("there? {asked}")).await;
    }
    println!("relay after 8 s: answered after {:?}, question {asked}", started.elapsed());
    assert!(answered.is_some(), "never got through");
    drop(late);
}
