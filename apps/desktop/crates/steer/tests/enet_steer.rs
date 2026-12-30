//! VAPP-33: steer over eNet's chat channel (`fixtures/steer-enet.json`).
//! Two REAL local eNet nodes started the way the apps start them: the
//! device runs a publisher (VAPP-43: eNet is all it serves), the viewer
//! joins over chat, gets the journal replay, a live event and steers an
//! input; the run's end says `bye`. A teammate is refused from a private
//! session (its own test: both nodes live in one process, so they share the
//! viewer subscriptions). VAPP-43: STORED REPLAY off the device's journal
//! file, and the desktop viewer's no-feed states. VAPP-169: the
//! device-offline end redials once the device answers.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use api::error::ApiError;
use api::installs::{InstallEntry, RegisterInstall};
use enet_core::NetConfig;
use serde_json::Value;
use steer::enet::{self, InstallKind, InstallNode, InstallRegistry, InstallSpec};
use steer::enet_steer;
use steer::{
    ActivityEvent, ImageEmbeds, KillSignal, PublishSpec, PublisherHooks, SessionAgent, SteerRuntime,
};

const WAIT: Duration = Duration::from_secs(20);

/// One team, no signature checks (`enet_installs.rs` covers those).
#[derive(Default)]
struct Registry {
    installs: Mutex<Vec<InstallEntry>>,
}

struct As {
    user_id: String,
    registry: Arc<Registry>,
}

impl InstallRegistry for As {
    fn register(&self, input: &RegisterInstall) -> Result<String, ApiError> {
        let mut installs = self.registry.installs.lock().unwrap();
        if let Some(row) = installs.iter().find(|row| row.endpoint_id == input.endpoint_id) {
            return Ok(row.install_id.clone());
        }
        let install_id = format!("install-{}", installs.len());
        installs.push(InstallEntry {
            install_id: install_id.clone(),
            user_id: self.user_id.clone(),
            kind: input.kind.clone(),
            label: input.label.clone(),
            platform: input.platform.clone(),
            endpoint_id: input.endpoint_id.clone(),
            x25519_public: input.x25519_public.clone(),
            last_seen_at: None,
            device_id: input.device_id.clone(),
        });
        Ok(install_id)
    }
    fn list(&self, _team_id: &str) -> Result<Vec<InstallEntry>, ApiError> {
        Ok(self.registry.installs.lock().unwrap().clone())
    }
    fn revoke(&self, _install_id: &str) -> Result<(), ApiError> {
        Ok(())
    }
}

fn start(registry: &Arc<Registry>, dir: &std::path::Path, user: &str, kind: InstallKind) -> InstallNode {
    let spec = InstallSpec {
        kind,
        user_id: user.into(),
        device_id: Some(format!("device-{user}")),
        label: None,
        identity_path: enet::identity_path(dir, &format!("account-{user}"), kind),
        net: NetConfig::local_only(),
        leftover_device: false,
    };
    InstallNode::start(
        &tokio::runtime::Handle::current(),
        spec,
        Arc::new(As { user_id: user.into(), registry: Arc::clone(registry) }),
        Arc::new(|| vec!["team-1".to_string()]),
    )
}

#[derive(Default)]
struct Recorded {
    inputs: Mutex<Vec<Vec<u8>>>,
    kills: Mutex<Vec<KillSignal>>,
}

fn hooks(recorded: &Arc<Recorded>) -> PublisherHooks {
    let inputs = Arc::clone(recorded);
    let kills = Arc::clone(recorded);
    PublisherHooks {
        write_input: Arc::new(move |bytes| inputs.inputs.lock().unwrap().push(bytes.to_vec())),
        kill: Arc::new(move |signal| kills.kills.lock().unwrap().push(signal)),
        answers: None,
        agent: SessionAgent::Claude,
        text_sink: None,
        attachments: None,
        commands: None,
        config: None,
        interrupt: None,
        unqueue: None,
        compact: None,
    }
}

/// The next device frame within [`WAIT`], parsed.
async fn next(frames: &flume::Receiver<String>) -> Value {
    let text = tokio::time::timeout(WAIT, frames.recv_async()).await.expect("a frame in time").expect("subscribed");
    serde_json::from_str(&text).unwrap()
}

/// The next device frame that is not a keepalive.
async fn next_real(frames: &flume::Receiver<String>) -> Value {
    loop {
        let frame = next(frames).await;
        if frame["t"] != "keepalive" {
            return frame;
        }
    }
}

async fn wait_until(predicate: impl Fn() -> bool) {
    tokio::time::timeout(WAIT, async {
        while !predicate() {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("in time");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_viewer_joins_gets_the_replay_and_live_events_and_steers_over_enet() {
    let dir = std::env::temp_dir().join(format!("enet-steer-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let registry = Arc::new(Registry::default());
    let device = start(&registry, &dir, "alice", InstallKind::Daemon);
    let viewer = start(&registry, &dir, "alice", InstallKind::Desktop);
    let teammate = start(&registry, &dir, "bob", InstallKind::Desktop);
    for install in [&device, &viewer, &teammate] {
        tokio::time::timeout(WAIT, install.passes_at_least(1)).await.unwrap();
    }
    // The later ones registered after the first lists: re-read them all.
    for install in [&device, &viewer, &teammate] {
        install.refresh();
        tokio::time::timeout(WAIT, install.passes_at_least(2)).await.unwrap();
    }
    let d = device.node().unwrap();
    let v = viewer.node().unwrap();
    let t = teammate.node().unwrap();
    // Local-only nodes have no relay: introduce the direct addresses.
    for (a, b) in [(&d, &v), (&d, &t)] {
        a.add_ticket(&b.ticket());
        b.add_ticket(&a.ticket());
    }

    let session_id = format!("sess-enet-{}", std::process::id());
    // Leaked: a runtime may not drop inside the test's async context.
    let runtime: &SteerRuntime = Box::leak(Box::new(SteerRuntime::new().unwrap()));
    let recorded = Arc::new(Recorded::default());
    let handle = steer::publish(
        runtime,
        PublishSpec {
            session_id: session_id.clone(),
            issue_id: None,
            journal_dir: None,
            embeds: ImageEmbeds::default(),
            audience: Some(coding::SteerAudience {
                team_id: "team-1".into(),
                starter_user_id: "alice".into(),
                shared: false,
            }),
            resumed: false,
        },
        hooks(&recorded),
    );
    let activity = handle.activity_sender();
    activity.send(ActivityEvent::narration("before the join"));
    wait_until(|| enet_steer::has_room(&session_id)).await;
    assert!(handle.is_active(), "the run serves eNet until it ends");

    // Join: reset, the replay, the end-of-replay marker.
    let sub = enet_steer::subscribe(&session_id, d.endpoint_id());
    let join = vec![r#"{"t":"join","channel":"activity"}"#.to_string()];
    enet_steer::send_envelope(&v, d.endpoint_id(), &session_id, &join).await.expect("join acked");
    assert_eq!(next_real(&sub.frames).await["t"], "activity_reset");
    let replayed = next_real(&sub.frames).await;
    assert_eq!(replayed["t"], "activity");
    assert_eq!(replayed["seq"], 0);
    assert_eq!(replayed["event"]["text"], "before the join");
    let synced = next_real(&sub.frames).await;
    assert_eq!(synced, serde_json::json!({"t": "activity_synced", "firstSeq": 0, "lastSeq": 0}));

    // A live event reaches the joined viewer.
    activity.send(ActivityEvent::narration("live"));
    let live = next_real(&sub.frames).await;
    assert_eq!(live["seq"], 1);
    assert_eq!(live["event"]["text"], "live");

    // Steering: a keystroke reaches the run's input.
    let input = vec![r#"{"t":"input","data":"y"}"#.to_string()];
    enet_steer::send_envelope(&v, d.endpoint_id(), &session_id, &input).await.expect("input acked");
    wait_until(|| recorded.inputs.lock().unwrap().iter().any(|bytes| bytes == b"y")).await;

    // A session this install does not run says so.
    let missing = enet_steer::subscribe("no-such-session", d.endpoint_id());
    enet_steer::send_envelope(&v, d.endpoint_id(), "no-such-session", &join).await.expect("acked");
    assert_eq!(next_real(&missing.frames).await, serde_json::json!({"t": "error", "code": "no_such_session"}));

    // The run ends: the viewer hears `bye`.
    enet_steer::send_envelope(&v, d.endpoint_id(), &session_id, &join).await.expect("re-join acked");
    assert_eq!(next_real(&sub.frames).await["t"], "activity_reset");
    handle.shutdown(Some("exit:0".into()));
    let bye = loop {
        let frame = next_real(&sub.frames).await;
        if frame["t"] == "bye" {
            break frame;
        }
    };
    assert_eq!(bye["outcome"], "exit:0");
    wait_until(|| !enet_steer::has_room(&session_id)).await;
    assert!(recorded.kills.lock().unwrap().is_empty());

    device.stop();
    viewer.stop();
    teammate.stop();
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_teammate_is_refused_from_a_private_session() {
    let dir = std::env::temp_dir().join(format!("enet-steer-refused-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let registry = Arc::new(Registry::default());
    let device = start(&registry, &dir, "alice", InstallKind::Daemon);
    let teammate = start(&registry, &dir, "bob", InstallKind::Desktop);
    for install in [&device, &teammate] {
        tokio::time::timeout(WAIT, install.passes_at_least(1)).await.unwrap();
    }
    for install in [&device, &teammate] {
        install.refresh();
        tokio::time::timeout(WAIT, install.passes_at_least(2)).await.unwrap();
    }
    let d = device.node().unwrap();
    let t = teammate.node().unwrap();
    d.add_ticket(&t.ticket());
    t.add_ticket(&d.ticket());

    let session_id = format!("sess-private-{}", std::process::id());
    // Leaked: a runtime may not drop inside the test's async context.
    let runtime: &SteerRuntime = Box::leak(Box::new(SteerRuntime::new().unwrap()));
    let recorded = Arc::new(Recorded::default());
    let handle = steer::publish(
        runtime,
        PublishSpec {
            session_id: session_id.clone(),
            audience: Some(coding::SteerAudience {
                team_id: "team-1".into(),
                starter_user_id: "alice".into(),
                shared: false,
            }),
            ..Default::default()
        },
        hooks(&recorded),
    );
    wait_until(|| enet_steer::has_room(&session_id)).await;
    let sub = enet_steer::subscribe(&session_id, d.endpoint_id());
    let frames = vec![r#"{"t":"join","channel":"activity"}"#.to_string(), r#"{"t":"input","data":"n"}"#.to_string()];
    enet_steer::send_envelope(&t, d.endpoint_id(), &session_id, &frames).await.expect("acked");
    assert_eq!(next_real(&sub.frames).await, serde_json::json!({"t": "error", "code": "unauthorized"}));
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(recorded.inputs.lock().unwrap().is_empty(), "a refused envelope steers nothing");

    handle.shutdown(None);
    device.stop();
    teammate.stop();
    let _ = std::fs::remove_dir_all(&dir);
}

/// #EXP-2873: the device's own connection to a viewer outlives a revoke, so
/// what it feeds must end by itself: a live run's viewer and a waiting one.
#[tokio::test(flavor = "multi_thread")]
async fn a_cut_off_ends_what_a_viewer_already_watches() {
    let dir = std::env::temp_dir().join(format!("enet-steer-cut-off-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let registry = Arc::new(Registry::default());
    let device = start(&registry, &dir, "alice", InstallKind::Daemon);
    let viewer = start(&registry, &dir, "alice", InstallKind::Desktop);
    for install in [&device, &viewer] {
        tokio::time::timeout(WAIT, install.passes_at_least(1)).await.unwrap();
    }
    for install in [&device, &viewer] {
        install.refresh();
        tokio::time::timeout(WAIT, install.passes_at_least(2)).await.unwrap();
    }
    let d = device.node().unwrap();
    let v = viewer.node().unwrap();
    d.add_ticket(&v.ticket());
    v.add_ticket(&d.ticket());

    let session_id = format!("sess-cut-off-{}", std::process::id());
    // Leaked: a runtime may not drop inside the test's async context.
    let runtime: &SteerRuntime = Box::leak(Box::new(SteerRuntime::new().unwrap()));
    let handle = steer::publish(
        runtime,
        PublishSpec {
            session_id: session_id.clone(),
            audience: Some(coding::SteerAudience { team_id: "team-1".into(), starter_user_id: "alice".into(), shared: false }),
            ..Default::default()
        },
        hooks(&Arc::new(Recorded::default())),
    );
    wait_until(|| enet_steer::has_room(&session_id)).await;
    let sub = enet_steer::subscribe(&session_id, d.endpoint_id());
    let join = vec![r#"{"t":"join","channel":"activity"}"#.to_string()];
    enet_steer::send_envelope(&v, d.endpoint_id(), &session_id, &join).await.expect("join acked");
    while next_real(&sub.frames).await["t"] != "activity_synced" {}
    let activity = handle.activity_sender();
    activity.send(ActivityEvent::narration("before"));
    assert_eq!(next_real(&sub.frames).await["event"]["text"], "before");

    device.cut_off();
    activity.send(ActivityEvent::narration("after"));
    tokio::time::sleep(Duration::from_secs(2)).await;
    let late: Vec<String> = sub.frames.drain().collect();
    assert!(!late.iter().any(|frame| frame.contains("after")), "{late:?}");
    assert!(!d.is_connected(&v.endpoint_id()), "no connection either way");
    // Nor does the device dial it: an answer on its way, a feed's next frame.
    assert!(enet_steer::send_envelope(&d, v.endpoint_id(), &session_id, &join).await.is_err());
    assert!(!d.is_connected(&v.endpoint_id()));

    handle.shutdown(None);
    device.stop();
    viewer.stop();
    let _ = std::fs::remove_dir_all(&dir);
}

/// The desktop viewer's eNet source in the tests: a fixed node + endpoints.
struct Source {
    node: Option<Arc<enet_core::Node>>,
    endpoints: Vec<String>,
}

impl steer::EnetViewerSource for Source {
    fn node(&self) -> Option<Arc<enet_core::Node>> {
        self.node.clone()
    }
    fn endpoints(&self, _session_id: &str) -> Result<Vec<String>, ApiError> {
        Ok(self.endpoints.clone())
    }
}

async fn next_event(events: &flume::Receiver<steer::ViewerEvent>) -> steer::ViewerEvent {
    tokio::time::timeout(WAIT, events.recv_async()).await.expect("an event in time").expect("viewer running")
}

#[tokio::test(flavor = "multi_thread")]
async fn the_desktop_viewer_steers_over_enet_and_has_no_fallback() {
    use steer::{ViewerEvent, ViewerPhase};
    let dir = std::env::temp_dir().join(format!("enet-steer-viewer-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let registry = Arc::new(Registry::default());
    let device = start(&registry, &dir, "carol", InstallKind::Daemon);
    let viewer = start(&registry, &dir, "carol", InstallKind::Desktop);
    for install in [&device, &viewer] {
        tokio::time::timeout(WAIT, install.passes_at_least(1)).await.unwrap();
    }
    for install in [&device, &viewer] {
        install.refresh();
        tokio::time::timeout(WAIT, install.passes_at_least(2)).await.unwrap();
    }
    let d = device.node().unwrap();
    let v = viewer.node().unwrap();
    d.add_ticket(&v.ticket());
    v.add_ticket(&d.ticket());

    let session_id = format!("sess-viewer-{}", std::process::id());
    // Leaked: a runtime may not drop inside the test's async context.
    let runtime: &SteerRuntime = Box::leak(Box::new(SteerRuntime::new().unwrap()));
    let recorded = Arc::new(Recorded::default());
    let publisher = steer::publish(
        runtime,
        PublishSpec {
            session_id: session_id.clone(),
            audience: Some(coding::SteerAudience {
                team_id: "team-1".into(),
                starter_user_id: "carol".into(),
                shared: false,
            }),
            ..Default::default()
        },
        hooks(&recorded),
    );
    publisher.activity_sender().send(ActivityEvent::narration("hello from the device"));
    wait_until(|| enet_steer::has_room(&session_id)).await;

    // eNet: own endpoint skipped, the device joined, the reducer fed.
    let (events_tx, events) = flume::unbounded();
    let source = Source {
        node: Some(Arc::clone(&v)),
        endpoints: vec![enet::endpoint_hex(&v.endpoint_id()), enet::endpoint_hex(&d.endpoint_id())],
    };
    let handle = steer::spawn_viewer(runtime, Some(Arc::new(source)), session_id.clone(), events_tx);
    let mut seen = Vec::new();
    while !seen.iter().any(|event| matches!(event, ViewerEvent::Synced { .. })) {
        seen.push(next_event(&events).await);
    }
    assert!(seen.contains(&ViewerEvent::Reset));
    assert!(seen.contains(&ViewerEvent::Connected(true)));
    assert!(seen.contains(&ViewerEvent::Phase(ViewerPhase::Live)));
    assert!(seen.iter().any(|event| matches!(
        event,
        ViewerEvent::Activity(0, ActivityEvent::Narration { text, .. }) if text == "hello from the device"
    )));
    assert!(handle.send_message("go"));
    wait_until(|| recorded.inputs.lock().unwrap().iter().any(|bytes| bytes == b"go")).await;
    publisher.activity_sender().send(ActivityEvent::narration("live"));
    loop {
        if let ViewerEvent::Activity(1, _) = next_event(&events).await {
            break;
        }
    }
    // The run ends: the viewer ends with it.
    publisher.shutdown(Some("exit:0".into()));
    loop {
        if let ViewerEvent::Phase(ViewerPhase::Ended { outcome }) = next_event(&events).await {
            assert_eq!(outcome.as_deref(), Some("exit:0"));
            break;
        }
    }

    // VAPP-43 NO FEED (no endpoint): a live row waits in `Starting`…
    let (events_tx, events) = flume::unbounded();
    let nowhere = steer::spawn_viewer(
        runtime,
        Some(Arc::new(Source { node: Some(Arc::clone(&v)), endpoints: Vec::new() })),
        "sess-nowhere".into(),
        events_tx,
    );
    loop {
        if let ViewerEvent::Phase(ViewerPhase::Starting) = next_event(&events).await {
            break;
        }
    }
    // …and an ended one says its device is offline (no relay fallback),
    // VAPP-169: and keeps redialing under that copy.
    nowhere.note_session_ended();
    nowhere.kick();
    loop {
        if let ViewerEvent::Phase(ViewerPhase::Ended { outcome }) = next_event(&events).await {
            assert_eq!(outcome.as_deref(), Some(steer::viewer::DEVICE_OFFLINE));
            break;
        }
    }
    assert!(nowhere.is_active(), "VAPP-169: the device-offline end is not terminal");
    // VAPP-174: the row flips back to running — the next NO FEED is
    // `starting` again, not the sticky device-offline copy.
    nowhere.note_session_status(false);
    nowhere.kick();
    loop {
        if let ViewerEvent::Phase(ViewerPhase::Starting) = next_event(&events).await {
            break;
        }
    }
    nowhere.shutdown();
    // No node at all: the same.
    let (events_tx, events) = flume::unbounded();
    let offline = steer::spawn_viewer(runtime, None, "sess-no-node".into(), events_tx);
    offline.note_session_ended();
    loop {
        if let ViewerEvent::Phase(ViewerPhase::Ended { outcome }) = next_event(&events).await {
            assert_eq!(outcome.as_deref(), Some(steer::viewer::DEVICE_OFFLINE));
            break;
        }
    }

    device.stop();
    viewer.stop();
    let _ = std::fs::remove_dir_all(&dir);
}

/// The device's synced rows for STORED REPLAY: one session, ended or not.
/// EXP-1487: two viewers of ONE session on ONE install (the desktop agent
/// screen's transcript and its root composer) share the device's feed:
/// neither evicts the other (they used to rejoin in a loop, flickering
/// "Connection lost"), both get every live event, and the first one closing
/// does not end the second's feed.
#[tokio::test(flavor = "multi_thread")]
async fn two_viewers_of_one_session_on_one_install_share_the_feed() {
    use steer::{ViewerEvent, ViewerPhase};
    let dir = std::env::temp_dir().join(format!("enet-steer-two-viewers-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let registry = Arc::new(Registry::default());
    let device = start(&registry, &dir, "erin", InstallKind::Daemon);
    let viewer = start(&registry, &dir, "erin", InstallKind::Desktop);
    for install in [&device, &viewer] {
        tokio::time::timeout(WAIT, install.passes_at_least(1)).await.unwrap();
    }
    for install in [&device, &viewer] {
        install.refresh();
        tokio::time::timeout(WAIT, install.passes_at_least(2)).await.unwrap();
    }
    let d = device.node().unwrap();
    let v = viewer.node().unwrap();
    d.add_ticket(&v.ticket());
    v.add_ticket(&d.ticket());

    let session_id = format!("sess-two-viewers-{}", std::process::id());
    let runtime: &SteerRuntime = Box::leak(Box::new(SteerRuntime::new().unwrap()));
    let recorded = Arc::new(Recorded::default());
    let publisher = steer::publish(
        runtime,
        PublishSpec {
            session_id: session_id.clone(),
            audience: Some(coding::SteerAudience {
                team_id: "team-1".into(),
                starter_user_id: "erin".into(),
                shared: false,
            }),
            ..Default::default()
        },
        hooks(&recorded),
    );
    publisher.activity_sender().send(ActivityEvent::narration("before"));
    wait_until(|| enet_steer::has_room(&session_id)).await;

    let spawn = || {
        let (events_tx, events) = flume::unbounded();
        let source = Source { node: Some(Arc::clone(&v)), endpoints: vec![enet::endpoint_hex(&d.endpoint_id())] };
        (steer::spawn_viewer(runtime, Some(Arc::new(source)), session_id.clone(), events_tx), events)
    };
    let synced = |events: flume::Receiver<ViewerEvent>| async move {
        while !matches!(next_event(&events).await, ViewerEvent::Synced { .. }) {}
        events
    };
    let (first, events_first) = spawn();
    let events_first = synced(events_first).await;
    let (second, events_second) = spawn();
    let events_second = synced(events_second).await;

    // Both stay joined: a live event reaches both, and neither saw its feed
    // drop on the way.
    publisher.activity_sender().send(ActivityEvent::narration("to both"));
    for events in [&events_first, &events_second] {
        loop {
            match next_event(events).await {
                ViewerEvent::Activity(_, ActivityEvent::Narration { text, .. }) if text == "to both" => break,
                ViewerEvent::Connected(false) | ViewerEvent::Phase(ViewerPhase::Reconnecting) => {
                    panic!("a viewer lost its feed to the other")
                }
                _ => {}
            }
        }
    }
    assert!(first.is_connected() && second.is_connected());

    // The first closes: the second's feed carries on (no `leave` ended it).
    first.shutdown();
    tokio::time::sleep(Duration::from_millis(300)).await;
    publisher.activity_sender().send(ActivityEvent::narration("after"));
    loop {
        match next_event(&events_second).await {
            ViewerEvent::Activity(_, ActivityEvent::Narration { text, .. }) if text == "after" => break,
            ViewerEvent::Connected(false) => panic!("the second viewer lost its feed with the first"),
            _ => {}
        }
    }
    second.shutdown();
    publisher.shutdown(Some("exit:0".into()));
    let _ = std::fs::remove_dir_all(&dir);
}

fn stored(dir: &std::path::Path, session_id: &str, starter: &str, ended: Arc<std::sync::atomic::AtomicBool>) -> enet_steer::StoredJournals {
    let id = session_id.to_string();
    let starter = starter.to_string();
    enet_steer::StoredJournals {
        data_dir: dir.to_path_buf(),
        session: Arc::new(move |session_id| {
            (session_id == id).then(|| enet_steer::StoredSession {
                audience: coding::SteerAudience { team_id: "team-1".into(), starter_user_id: starter.clone(), shared: false },
                ended: ended.load(std::sync::atomic::Ordering::SeqCst),
            })
        }),
        device_id: None,
        chat_store: None,
    }
}

/// VAPP-43 STORED REPLAY: a join for a session with no live run here is
/// answered off the journal file — an ended row with `bye history`, an idle
/// one by staying joined (pages off the file) until the run comes back and
/// takes the viewer over; a session with a row but no file (or a file but no
/// row) is `no_such_session`, and a teammate is refused a private one.
#[tokio::test(flavor = "multi_thread")]
async fn a_stored_journal_is_replayed_over_enet() {
    use std::sync::atomic::{AtomicBool, Ordering};
    let dir = std::env::temp_dir().join(format!("enet-steer-stored-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let registry = Arc::new(Registry::default());
    let device = start(&registry, &dir, "dana", InstallKind::Daemon);
    let viewer = start(&registry, &dir, "dana", InstallKind::Desktop);
    let teammate = start(&registry, &dir, "erin", InstallKind::Desktop);
    for install in [&device, &viewer, &teammate] {
        tokio::time::timeout(WAIT, install.passes_at_least(1)).await.unwrap();
    }
    for install in [&device, &viewer, &teammate] {
        install.refresh();
        tokio::time::timeout(WAIT, install.passes_at_least(2)).await.unwrap();
    }
    let d = device.node().unwrap();
    let v = viewer.node().unwrap();
    let t = teammate.node().unwrap();
    for (a, b) in [(&d, &v), (&d, &t)] {
        a.add_ticket(&b.ticket());
        b.add_ticket(&a.ticket());
    }

    let session_id = format!("sess-stored-{}", std::process::id());
    let journals = dir.join("data");
    let mut writer = steer::JournalWriter::open(&journals, &session_id).unwrap();
    for i in 0..3 {
        writer.append(&ActivityEvent::narration(format!("row {i}")));
    }
    writer.append(&ActivityEvent::diff("state"));
    drop(writer);
    let ended = Arc::new(AtomicBool::new(true));
    device.serve_stored(stored(&journals, &session_id, "dana", Arc::clone(&ended)));
    let join = vec![r#"{"t":"join","channel":"activity"}"#.to_string()];

    // An ENDED row: the whole file, synced, then `bye history`.
    let sub = enet_steer::subscribe(&session_id, d.endpoint_id());
    enet_steer::send_envelope(&v, d.endpoint_id(), &session_id, &join).await.expect("join acked");
    assert_eq!(next_real(&sub.frames).await["t"], "activity_reset");
    for i in 0..3 {
        let row = next_real(&sub.frames).await;
        assert_eq!((row["seq"].as_u64(), row["event"]["text"].as_str()), (Some(i), Some(format!("row {i}").as_str())));
    }
    assert_eq!(next_real(&sub.frames).await["event"]["kind"], "diff");
    assert_eq!(next_real(&sub.frames).await, serde_json::json!({"t": "activity_synced", "firstSeq": 0, "lastSeq": 2}));
    assert_eq!(next_real(&sub.frames).await, serde_json::json!({"t": "bye", "outcome": "history"}));

    // #EDE-96: an ended row's search needs no join (its viewer was dropped
    // at `bye`): answered to the asker off the file, case-insensitive.
    let search = vec![r#"{"t":"search","requestId":"s1","query":"ROW 1","limit":10}"#.to_string()];
    enet_steer::send_envelope(&v, d.endpoint_id(), &session_id, &search).await.expect("search acked");
    assert_eq!(
        next_real(&sub.frames).await,
        serde_json::json!({"t": "search_result", "requestId": "s1", "hits": [
            {"seq": 1, "kind": "narration", "snippet": "row 1", "matchStart": 0, "matchLen": 5}
        ], "total": 1, "done": true, "scannedToSeq": 0})
    );

    // A teammate is refused a private session's journal too.
    let refused = enet_steer::subscribe(&session_id, d.endpoint_id());
    drop(sub);
    enet_steer::send_envelope(&t, d.endpoint_id(), &session_id, &join).await.expect("acked");
    assert_eq!(next_real(&refused.frames).await, serde_json::json!({"t": "error", "code": "unauthorized"}));
    drop(refused);

    // No file for a session = no_such_session.
    let missing = enet_steer::subscribe("sess-no-file", d.endpoint_id());
    enet_steer::send_envelope(&v, d.endpoint_id(), "sess-no-file", &join).await.expect("acked");
    assert_eq!(next_real(&missing.frames).await, serde_json::json!({"t": "error", "code": "no_such_session"}));
    drop(missing);

    // An IDLE row: the replay, no `bye`; a page comes off the file.
    ended.store(false, Ordering::SeqCst);
    let sub = enet_steer::subscribe(&session_id, d.endpoint_id());
    enet_steer::send_envelope(&v, d.endpoint_id(), &session_id, &join).await.expect("join acked");
    loop {
        if next_real(&sub.frames).await["t"] == "activity_synced" {
            break;
        }
    }
    wait_until(|| enet_steer::has_stored_viewer(&session_id, &v.endpoint_id())).await;
    let page = vec![r#"{"t":"history_page","requestId":"p1","beforeSeq":2,"limit":1}"#.to_string()];
    enet_steer::send_envelope(&v, d.endpoint_id(), &session_id, &page).await.expect("page acked");
    let chunk = next_real(&sub.frames).await;
    assert_eq!(chunk["t"], "history_chunk");
    assert_eq!(chunk["requestId"], "p1");
    assert_eq!(chunk["seqs"], serde_json::json!([1]));
    // #EDE-96: a joined idle viewer's search comes through its feed; the
    // limit stops it with more below.
    let search = vec![r#"{"t":"search","requestId":"s2","query":"row","beforeSeq":2,"limit":1}"#.to_string()];
    enet_steer::send_envelope(&v, d.endpoint_id(), &session_id, &search).await.expect("search acked");
    let result = next_real(&sub.frames).await;
    assert_eq!((result["t"].as_str(), result["requestId"].as_str()), (Some("search_result"), Some("s2")));
    assert_eq!(result["hits"][0]["seq"], 1);
    assert_eq!((result["done"].as_bool(), result["scannedToSeq"].as_u64()), (Some(false), Some(1)));
    assert!(result.get("total").is_none());

    // The run comes back here (a resume): the stored viewer becomes a live
    // join off the file, and the agent's history replay is not recorded again.
    let runtime: &SteerRuntime = Box::leak(Box::new(SteerRuntime::new().unwrap()));
    let recorded = Arc::new(Recorded::default());
    let handle = steer::publish(
        runtime,
        PublishSpec {
            session_id: session_id.clone(),
            journal_dir: Some(journals.clone()),
            audience: Some(coding::SteerAudience {
                team_id: "team-1".into(),
                starter_user_id: "dana".into(),
                shared: false,
            }),
            resumed: true,
            ..Default::default()
        },
        hooks(&recorded),
    );
    assert_eq!(next_real(&sub.frames).await["t"], "activity_reset");
    for i in 0..3 {
        assert_eq!(next_real(&sub.frames).await["seq"].as_u64(), Some(i));
    }
    assert_eq!(next_real(&sub.frames).await["event"]["kind"], "diff");
    assert_eq!(next_real(&sub.frames).await["t"], "activity_synced");
    assert!(!enet_steer::has_stored_viewer(&session_id, &v.endpoint_id()));
    handle.activity_sender().send(ActivityEvent::narration("row 2"));
    handle.activity_sender().send(ActivityEvent::turn(steer::TurnState::Ended));
    handle.activity_sender().send(ActivityEvent::narration("back"));
    assert_eq!(next_real(&sub.frames).await["event"]["kind"], "turn");
    let live = next_real(&sub.frames).await;
    assert_eq!((live["seq"].as_u64(), live["event"]["text"].as_str()), (Some(5), Some("back")));
    // #EDE-96: the live run answers a search off its journal file.
    let search = vec![r#"{"t":"search","requestId":"s3","query":"row 0","limit":5}"#.to_string()];
    enet_steer::send_envelope(&v, d.endpoint_id(), &session_id, &search).await.expect("search acked");
    let result = next_real(&sub.frames).await;
    assert_eq!((result["t"].as_str(), result["requestId"].as_str()), (Some("search_result"), Some("s3")));
    assert_eq!(result["hits"], serde_json::json!([{"seq": 0, "kind": "narration", "snippet": "row 0", "matchStart": 0, "matchLen": 5}]));
    handle.shutdown(Some("exit:0".into()));

    device.stop();
    viewer.stop();
    teammate.stop();
    let _ = std::fs::remove_dir_all(&dir);
}

/// VAPP-167: the daemon VIEWS FOR THE CLI. A CLI on a machine whose daemon
/// holds the install's eNet identity asks the daemon over its local socket;
/// the daemon joins the session's device over its own node and streams the
/// replay back as viewer events, through to the stored replay's `bye`.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn the_daemon_proxies_a_cli_viewer_over_its_local_socket() {
    use steer::{ViewerEvent, ViewerPhase};
    let dir = std::env::temp_dir().join(format!("enet-steer-proxy-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let registry = Arc::new(Registry::default());
    let device = start(&registry, &dir, "fay", InstallKind::Daemon);
    let daemon = start(&registry, &dir, "fay", InstallKind::Desktop);
    for install in [&device, &daemon] {
        tokio::time::timeout(WAIT, install.passes_at_least(1)).await.unwrap();
    }
    for install in [&device, &daemon] {
        install.refresh();
        tokio::time::timeout(WAIT, install.passes_at_least(2)).await.unwrap();
    }
    let d = device.node().unwrap();
    let v = daemon.node().unwrap();
    d.add_ticket(&v.ticket());
    v.add_ticket(&d.ticket());

    let session_id = format!("sess-proxy-{}", std::process::id());
    let journals = dir.join("data");
    let mut writer = steer::JournalWriter::open(&journals, &session_id).unwrap();
    writer.append(&ActivityEvent::narration("done elsewhere"));
    drop(writer);
    device.serve_stored(stored(&journals, &session_id, "fay", Arc::new(std::sync::atomic::AtomicBool::new(true))));

    let runtime: &'static SteerRuntime = Box::leak(Box::new(SteerRuntime::new().unwrap()));
    let source: Arc<dyn steer::EnetViewerSource> = Arc::new(Source {
        node: Some(Arc::clone(&v)),
        endpoints: vec![enet::endpoint_hex(&d.endpoint_id())],
    });
    let socket = dir.join("cli-daemon.sock");
    let proxy = steer::viewer_proxy::serve(
        &socket,
        Arc::new(move |session_id, events_tx| steer::spawn_viewer(runtime, Some(Arc::clone(&source)), session_id, events_tx)),
    )
    .unwrap();

    let (events_tx, events) = flume::unbounded();
    let cli = steer::viewer_proxy::follow(&socket, &session_id, true, events_tx).unwrap();
    let mut seen = Vec::new();
    loop {
        let event = next_event(&events).await;
        let done = matches!(event, ViewerEvent::Phase(ViewerPhase::Ended { .. }));
        seen.push(event);
        if done {
            break;
        }
    }
    assert!(seen.iter().any(|event| matches!(
        event,
        ViewerEvent::Activity(0, ActivityEvent::Narration { text, .. }) if text == "done elsewhere"
    )), "{seen:?}");
    assert!(seen.iter().any(|event| matches!(event, ViewerEvent::Synced { .. })), "{seen:?}");
    assert_eq!(seen.last(), Some(&ViewerEvent::Phase(ViewerPhase::Ended { outcome: Some("history".into()) })));
    // The daemon closes the stream after the terminal phase.
    assert!(tokio::time::timeout(WAIT, events.recv_async()).await.expect("closed in time").is_err());

    cli.shutdown();
    proxy.stop();
    device.stop();
    daemon.stop();
    let _ = std::fs::remove_dir_all(&dir);
}


/// VAPP-169 OFFLINE REDIAL: an ended row whose device does not answer shows
/// the device-offline `Ended` and keeps the loop alive; once the device
/// answers, a kick (presence online, a wakeup) and, separately, the stale
/// timer alone redial silently (no `Connecting`) and the stored replay
/// arrives, ending in the plain `bye history`.
#[tokio::test(flavor = "multi_thread")]
async fn a_device_offline_viewer_redials_when_the_device_comes_back() {
    use std::sync::atomic::AtomicBool;
    use steer::{ViewerEvent, ViewerPhase, ViewerTimings};
    let dir = std::env::temp_dir().join(format!("enet-steer-redial-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let registry = Arc::new(Registry::default());
    let device = start(&registry, &dir, "fred", InstallKind::Daemon);
    let viewer = start(&registry, &dir, "fred", InstallKind::Desktop);
    for install in [&device, &viewer] {
        tokio::time::timeout(WAIT, install.passes_at_least(1)).await.unwrap();
    }
    for install in [&device, &viewer] {
        install.refresh();
        tokio::time::timeout(WAIT, install.passes_at_least(2)).await.unwrap();
    }
    let d = device.node().unwrap();
    let v = viewer.node().unwrap();
    d.add_ticket(&v.ticket());
    v.add_ticket(&d.ticket());

    let session_id = format!("sess-redial-{}", std::process::id());
    let journals = dir.join("data");
    let mut writer = steer::JournalWriter::open(&journals, &session_id).unwrap();
    writer.append(&ActivityEvent::narration("kept on the device"));
    drop(writer);
    device.serve_stored(stored(&journals, &session_id, "fred", Arc::new(AtomicBool::new(true))));
    let runtime: &SteerRuntime = Box::leak(Box::new(SteerRuntime::new().unwrap()));

    for by_kick in [true, false] {
        let source = Arc::new(Redial { node: Arc::clone(&v), endpoints: Mutex::new(Vec::new()) });
        let timings = ViewerTimings {
            retry_base: Duration::from_millis(50),
            retry_cap: Duration::from_millis(100),
            // The kick round must not be rescued by the timer.
            offline_redial: if by_kick { Duration::from_secs(600) } else { Duration::from_millis(300) },
            ..Default::default()
        };
        let (events_tx, events) = flume::unbounded();
        let handle = steer::spawn_viewer_with(runtime, Some(source.clone()), session_id.clone(), events_tx, timings);
        handle.note_session_ended();
        loop {
            if let ViewerEvent::Phase(phase) = next_event(&events).await {
                if phase.is_device_offline() {
                    break;
                }
            }
        }
        assert!(handle.is_active(), "the device-offline end keeps the loop");
        // A few NO FEED redials under the copy: no phase flaps.
        tokio::time::sleep(Duration::from_millis(400)).await;
        assert!(handle.is_active());
        if by_kick {
            assert!(events.try_iter().all(|event| !matches!(event, ViewerEvent::Phase(_))), "the phase holds");
        }
        // The device comes back.
        *source.endpoints.lock().unwrap() = vec![enet::endpoint_hex(&d.endpoint_id())];
        if by_kick {
            handle.kick();
        }
        let mut seen = Vec::new();
        loop {
            let event = next_event(&events).await;
            let done = matches!(&event, ViewerEvent::Phase(ViewerPhase::Ended { .. }));
            seen.push(event);
            if done {
                break;
            }
        }
        assert!(!seen.contains(&ViewerEvent::Phase(ViewerPhase::Connecting)), "a silent redial");
        assert!(seen.contains(&ViewerEvent::Reset));
        assert!(seen.iter().any(|event| matches!(
            event,
            ViewerEvent::Activity(0, ActivityEvent::Narration { text, .. }) if text == "kept on the device"
        )));
        assert!(seen.iter().any(|event| matches!(event, ViewerEvent::Synced { .. })));
        assert_eq!(seen.last(), Some(&ViewerEvent::Phase(ViewerPhase::Ended { outcome: Some("history".into()) })));
        wait_until(|| !handle.is_active()).await;
    }

    device.stop();
    viewer.stop();
    let _ = std::fs::remove_dir_all(&dir);
}

/// #EXP-2119: a suspended run's `bye` is not the end. An IDLE suspension
/// (the device stays, nothing feeds) holds the transcript: no banner phase,
/// no redial before the stale beat; a row wake joins the revived run. A
/// daemon RESTART (the device goes and comes back) is rejoined on the beat.
#[tokio::test(flavor = "multi_thread")]
async fn a_suspended_runs_viewer_holds_its_transcript_and_comes_back() {
    use steer::{ViewerEvent, ViewerPhase, ViewerTimings};
    let dir = std::env::temp_dir().join(format!("enet-steer-suspend-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let registry = Arc::new(Registry::default());
    let device = start(&registry, &dir, "fred", InstallKind::Daemon);
    let viewer = start(&registry, &dir, "fred", InstallKind::Desktop);
    for install in [&device, &viewer] {
        tokio::time::timeout(WAIT, install.passes_at_least(1)).await.unwrap();
    }
    for install in [&device, &viewer] {
        install.refresh();
        tokio::time::timeout(WAIT, install.passes_at_least(2)).await.unwrap();
    }
    let d = device.node().unwrap();
    let v = viewer.node().unwrap();
    d.add_ticket(&v.ticket());
    v.add_ticket(&d.ticket());
    let runtime: &SteerRuntime = Box::leak(Box::new(SteerRuntime::new().unwrap()));
    let here = vec![enet::endpoint_hex(&d.endpoint_id())];

    // A restart may take the agent down first: its exit, on a persistent row.
    for (restart, outcome) in [(false, steer::viewer::SUSPENDED), (true, steer::viewer::SUSPENDED), (true, "exit:143")] {
        let session_id = format!("sess-suspend-{restart}-{outcome}-{}", std::process::id()).replace(':', "-");
        let run = || {
            steer::publish(
                runtime,
                PublishSpec {
                    session_id: session_id.clone(),
                    audience: Some(coding::SteerAudience {
                        team_id: "team-1".into(),
                        starter_user_id: "fred".into(),
                        shared: false,
                    }),
                    ..Default::default()
                },
                hooks(&Arc::new(Recorded::default())),
            )
        };
        let first = run();
        wait_until(|| enet_steer::has_room(&session_id)).await;
        let source = Arc::new(Redial { node: Arc::clone(&v), endpoints: Mutex::new(here.clone()) });
        let timings = ViewerTimings {
            retry_base: Duration::from_millis(50),
            retry_cap: Duration::from_millis(100),
            // The idle round must not be rescued by the beat.
            offline_redial: if restart { Duration::from_millis(300) } else { Duration::from_secs(600) },
            lost_grace: Duration::from_millis(50),
            ..Default::default()
        };
        let (events_tx, events) = flume::unbounded();
        let handle = steer::spawn_viewer_with(runtime, Some(source.clone()), session_id.clone(), events_tx, timings);
        handle.note_persistent(true);
        while !matches!(next_event(&events).await, ViewerEvent::Synced { .. }) {}

        if restart {
            source.endpoints.lock().unwrap().clear();
        }
        first.shutdown(Some(outcome.into()));
        while next_event(&events).await != ViewerEvent::Phase(ViewerPhase::Ended { outcome: Some(steer::viewer::SUSPENDED.into()) }) {}
        assert!(handle.is_active(), "a suspended run's viewer keeps its loop");
        wait_until(|| !enet_steer::has_room(&session_id)).await;
        let _second = run();
        wait_until(|| enet_steer::has_room(&session_id)).await;
        tokio::time::sleep(Duration::from_millis(900)).await;
        assert!(
            events.try_iter().all(|event| !matches!(event, ViewerEvent::Phase(_) | ViewerEvent::Reset)),
            "the phase holds, nothing is dialed or lost (restart {restart})"
        );
        if restart {
            // The device is back: the beat alone rejoins.
            *source.endpoints.lock().unwrap() = here.clone();
        } else {
            handle.note_row_wake();
        }
        let mut seen = Vec::new();
        while !matches!(seen.last(), Some(ViewerEvent::Synced { .. })) {
            seen.push(next_event(&events).await);
        }
        assert!(seen.contains(&ViewerEvent::Phase(ViewerPhase::Live)), "{seen:?}");
        assert!(!seen.contains(&ViewerEvent::Phase(ViewerPhase::Connecting)), "a silent redial");
        handle.shutdown();
    }

    device.stop();
    viewer.stop();
    let _ = std::fs::remove_dir_all(&dir);
}

/// VAPP-169: a source whose endpoints appear once the device is back.
struct Redial {
    node: Arc<enet_core::Node>,
    endpoints: Mutex<Vec<String>>,
}

impl steer::EnetViewerSource for Redial {
    fn node(&self) -> Option<Arc<enet_core::Node>> {
        Some(Arc::clone(&self.node))
    }
    fn endpoints(&self, _session_id: &str) -> Result<Vec<String>, ApiError> {
        Ok(self.endpoints.lock().unwrap().clone())
    }
}

/// EXP-1531: eNet dies UNDER a live feed (every connection between viewer
/// and device closes). The viewer notices at once through the node's
/// `PeerDisconnected` (not after `staleMs` = 75 s of silence), redials
/// silently (the phase holds: no `connecting`, no "Connection lost") and
/// is live on eNet again once the link is back.
#[tokio::test(flavor = "multi_thread")]
async fn a_feed_whose_enet_link_dies_mid_stream_is_dropped_at_once_and_comes_back() {
    use steer::{ViewerEvent, ViewerPhase};
    let dir = std::env::temp_dir().join(format!("enet-steer-link-dies-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let registry = Arc::new(Registry::default());
    let device = start(&registry, &dir, "frank", InstallKind::Daemon);
    let viewer = start(&registry, &dir, "frank", InstallKind::Desktop);
    for install in [&device, &viewer] {
        tokio::time::timeout(WAIT, install.passes_at_least(1)).await.unwrap();
    }
    for install in [&device, &viewer] {
        install.refresh();
        tokio::time::timeout(WAIT, install.passes_at_least(2)).await.unwrap();
    }
    let d = device.node().unwrap();
    let v = viewer.node().unwrap();
    d.add_ticket(&v.ticket());
    v.add_ticket(&d.ticket());

    let session_id = format!("sess-link-dies-{}", std::process::id());
    let runtime: &SteerRuntime = Box::leak(Box::new(SteerRuntime::new().unwrap()));
    let recorded = Arc::new(Recorded::default());
    let publisher = steer::publish(
        runtime,
        PublishSpec {
            session_id: session_id.clone(),
            audience: Some(coding::SteerAudience {
                team_id: "team-1".into(),
                starter_user_id: "frank".into(),
                shared: false,
            }),
            ..Default::default()
        },
        hooks(&recorded),
    );
    publisher.activity_sender().send(ActivityEvent::narration("before"));
    wait_until(|| enet_steer::has_room(&session_id)).await;

    let (events_tx, events) = flume::unbounded();
    let source = Source { node: Some(Arc::clone(&v)), endpoints: vec![enet::endpoint_hex(&d.endpoint_id())] };
    let handle = steer::spawn_viewer(runtime, Some(Arc::new(source)), session_id.clone(), events_tx);
    while !matches!(next_event(&events).await, ViewerEvent::Synced { .. }) {}
    assert!(v.is_connected(&d.endpoint_id()));
    assert_eq!(v.path_kind(&d.endpoint_id()).map(|p| p.as_str()), Some("direct"));

    // Kill eNet mid-stream: every connection between the two closes.
    assert!(v.disconnect(&d.endpoint_id()) >= 2, "one chat stream each way");
    let dropped_at = std::time::Instant::now();
    let mut seen = Vec::new();
    loop {
        let event = next_event(&events).await;
        let dropped = matches!(event, ViewerEvent::Connected(false));
        seen.push(event);
        if dropped {
            break;
        }
    }
    assert!(dropped_at.elapsed() < Duration::from_secs(5), "drop noticed after {:?}", dropped_at.elapsed());

    // Back on eNet: a fresh replay, then live events again.
    publisher.activity_sender().send(ActivityEvent::narration("after the drop"));
    loop {
        let event = next_event(&events).await;
        let done = matches!(&event, ViewerEvent::Activity(_, ActivityEvent::Narration { text, .. }) if text == "after the drop");
        seen.push(event);
        if done {
            break;
        }
    }
    assert!(seen.contains(&ViewerEvent::Connected(true)), "re-joined");
    assert!(!seen.contains(&ViewerEvent::Phase(ViewerPhase::Connecting)), "a silent redial");
    assert!(!seen.iter().any(|event| matches!(event, ViewerEvent::Phase(ViewerPhase::Ended { .. }))));
    assert!(v.is_connected(&d.endpoint_id()));
    handle.shutdown();
    publisher.shutdown(Some("exit:0".into()));
    let _ = std::fs::remove_dir_all(&dir);
}

/// #EXP-2079 (steer-enet.json `access`, A TEAM WITHOUT A LIST): the
/// Assistant's conversation sits in its starter's personal team, which the
/// device never syncs (no registry list). Its starter's install joins the
/// live feed and is answered a catch-up page; a teammate (in the device's
/// other list) is refused both, `shared` or not.
#[tokio::test(flavor = "multi_thread")]
async fn a_team_without_a_registry_list_admits_only_the_starter() {
    use chat_store::catchup::Ask;
    let dir = std::env::temp_dir().join(format!("enet-steer-personal-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let registry = Arc::new(Registry::default());
    // Every install syncs `team-1` only: nobody holds a list for the
    // personal team.
    let device = start(&registry, &dir, "alice", InstallKind::Daemon);
    let viewer = start(&registry, &dir, "alice", InstallKind::Desktop);
    let teammate = start(&registry, &dir, "bob", InstallKind::Desktop);
    for install in [&device, &viewer, &teammate] {
        tokio::time::timeout(WAIT, install.passes_at_least(1)).await.unwrap();
    }
    for install in [&device, &viewer, &teammate] {
        install.refresh();
        tokio::time::timeout(WAIT, install.passes_at_least(2)).await.unwrap();
    }
    let d = device.node().unwrap();
    let v = viewer.node().unwrap();
    let t = teammate.node().unwrap();
    for (a, b) in [(&d, &v), (&d, &t)] {
        a.add_ticket(&b.ticket());
        b.add_ticket(&a.ticket());
    }
    assert_eq!(device.user_in_team("personal-alice", &v.endpoint_id()), None, "no list for the personal team");

    let personal = |shared| coding::SteerAudience {
        team_id: "personal-alice".into(),
        starter_user_id: "alice".into(),
        shared,
    };
    let join = vec![r#"{"t":"join","channel":"activity"}"#.to_string()];
    // Leaked: a runtime may not drop inside the test's async context.
    let runtime: &SteerRuntime = Box::leak(Box::new(SteerRuntime::new().unwrap()));

    // THE LIVE FEED, private: the starter joins, the teammate is refused.
    let session_id = format!("sess-personal-{}", std::process::id());
    let recorded = Arc::new(Recorded::default());
    let handle = steer::publish(
        runtime,
        PublishSpec { session_id: session_id.clone(), audience: Some(personal(false)), ..Default::default() },
        hooks(&recorded),
    );
    handle.activity_sender().send(ActivityEvent::narration("the Assistant's answer"));
    wait_until(|| enet_steer::has_room(&session_id)).await;
    let sub = enet_steer::subscribe(&session_id, d.endpoint_id());
    enet_steer::send_envelope(&v, d.endpoint_id(), &session_id, &join).await.expect("join acked");
    assert_eq!(next_real(&sub.frames).await["t"], "activity_reset");
    assert_eq!(next_real(&sub.frames).await["event"]["text"], "the Assistant's answer");
    assert_eq!(next_real(&sub.frames).await["t"], "activity_synced");
    let steer = vec![r#"{"t":"input","data":"n"}"#.to_string()];
    enet_steer::send_envelope(&t, d.endpoint_id(), &session_id, &[join.clone(), steer].concat()).await.expect("acked");
    assert_eq!(next_real(&sub.frames).await, serde_json::json!({"t": "error", "code": "unauthorized"}));
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(recorded.inputs.lock().unwrap().is_empty(), "a refused envelope steers nothing");
    drop(sub);
    handle.shutdown(None);
    wait_until(|| !enet_steer::has_room(&session_id)).await;

    // `shared` never opens a team without a list to anyone else.
    let shared_id = format!("sess-personal-shared-{}", std::process::id());
    let shared = steer::publish(
        runtime,
        PublishSpec { session_id: shared_id.clone(), audience: Some(personal(true)), ..Default::default() },
        hooks(&recorded),
    );
    wait_until(|| enet_steer::has_room(&shared_id)).await;
    let sub = enet_steer::subscribe(&shared_id, d.endpoint_id());
    enet_steer::send_envelope(&t, d.endpoint_id(), &shared_id, &join).await.expect("acked");
    assert_eq!(next_real(&sub.frames).await, serde_json::json!({"t": "error", "code": "unauthorized"}));
    drop(sub);
    shared.shutdown(None);

    // BACKGROUND CATCH-UP off the device's journal: the same rule.
    let stored_id = format!("sess-personal-stored-{}", std::process::id());
    let journals = dir.join("data");
    let mut writer = steer::JournalWriter::open(&journals, &stored_id).unwrap();
    for i in 0..3 {
        writer.append(&ActivityEvent::narration(format!("row {i}")));
    }
    drop(writer);
    let id = stored_id.clone();
    device.serve_stored(enet_steer::StoredJournals {
        data_dir: journals.clone(),
        session: Arc::new(move |session_id| {
            (session_id == id).then(|| enet_steer::StoredSession { audience: personal(false), ended: true })
        }),
        device_id: Some("device-alice".into()),
        chat_store: None,
    });
    let ask = Ask { after_seq: None, limit: 10, have: Vec::new(), min_at: None };
    let page = steer::enet_catchup::ask_page(&v, d.endpoint_id(), &stored_id, "device-alice", &ask).await.expect("the starter's page");
    assert_eq!(page.events.iter().map(|event| event.0).collect::<Vec<_>>(), [0, 1, 2]);
    let refused = steer::enet_catchup::ask_page(&t, d.endpoint_id(), &stored_id, "device-alice", &ask).await;
    assert_eq!(refused.unwrap_err(), "unauthorized");
    // STORED REPLAY of the same journal: the starter, never the teammate.
    let sub = enet_steer::subscribe(&stored_id, d.endpoint_id());
    enet_steer::send_envelope(&t, d.endpoint_id(), &stored_id, &join).await.expect("acked");
    assert_eq!(next_real(&sub.frames).await, serde_json::json!({"t": "error", "code": "unauthorized"}));
    enet_steer::send_envelope(&v, d.endpoint_id(), &stored_id, &join).await.expect("join acked");
    assert_eq!(next_real(&sub.frames).await["t"], "activity_reset");

    device.stop();
    viewer.stop();
    teammate.stop();
    let _ = std::fs::remove_dir_all(&dir);
}
