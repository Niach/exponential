//! ARC-88: when nothing at all arrives for a while (a phone that sleeps, no
//! network), that says nothing about the direct path: it is used again soon.
//! Alone in its binary: what is lost here is lost for the whole process.

use std::net::Ipv4Addr;
use std::time::{Duration, Instant};

use enet_core::{Event, Identity, NetConfig, Node, PathKind, RelayChoice, IDLE_TIMEOUT};
use iroh_relay::server::{RelayConfig, Server, ServerConfig};

fn direct(a: &Node, b: &Node) -> bool {
    [(a, b), (b, a)].iter().all(|(x, y)| x.path_kind(&y.endpoint_id()) == Some(PathKind::Direct))
}

async fn until_direct(a: &Node, b: &Node, within: Duration) -> Duration {
    let started = Instant::now();
    while !direct(a, b) {
        assert!(started.elapsed() < within, "not direct after {within:?}");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    started.elapsed()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_short_break_costs_no_direct_path() {
    let mut config = ServerConfig::default();
    config.relay = Some(RelayConfig::new((Ipv4Addr::LOCALHOST, 0)));
    let relay = Server::spawn(config).await.expect("relay starts");
    let url = format!("http://{}", relay.http_addr().expect("http relay"));
    let config = || NetConfig { relay: RelayChoice::Custom(vec![url.clone()]), ..NetConfig::local_only() };
    let a = Node::start(config(), Identity::generate()).await.unwrap();
    let b = Node::start(config(), Identity::generate()).await.unwrap();
    for (x, y) in [(&a, &b), (&b, &a)] {
        x.online(Duration::from_secs(15)).await.unwrap();
        x.access().allow(y.endpoint_id());
    }
    a.add_ticket(&b.ticket());
    b.add_ticket(&a.ticket());
    a.send_chat(b.endpoint_id(), b"1".to_vec()).await.unwrap();
    until_direct(&a, &b, Duration::from_secs(15)).await;
    for gone in [8, 7] {
        tokio::time::sleep(Duration::from_secs(6)).await;
        assert!(direct(&a, &b));
        iroh::fault::lose_all(true);
        tokio::time::sleep(Duration::from_secs(gone)).await;
        iroh::fault::lose_all(false);
        a.send_chat(b.endpoint_id(), b"2".to_vec()).await.unwrap();
        println!("{gone} s of nothing: direct again after {:?}", until_direct(&a, &b, Duration::from_secs(12)).await);
        // And stays so.
        tokio::time::sleep(Duration::from_secs(4)).await;
        assert!(direct(&a, &b));
    }
    // One that is gone for good is noticed as soon as ever, on two connections
    // too: a lost direct path is not opened again meanwhile.
    b.send_chat(a.endpoint_id(), b"3".to_vec()).await.unwrap();
    tokio::time::sleep(Duration::from_secs(3)).await;
    let mut events = a.events().unwrap();
    iroh::fault::lose_all(true);
    let started = Instant::now();
    while !matches!(events.recv().await.unwrap(), Event::PeerDisconnected { .. }) {}
    let took = started.elapsed();
    println!("gone for good: noticed after {took:?}");
    assert!(took <= IDLE_TIMEOUT + Duration::from_secs(3), "{took:?}");
}
