//! #EXP-2680 (event core P5, `packages/emcp/fixtures/hub.json` `events` +
//! `upstream.json` `events.device`): upstream MCP events of the servers
//! routed to THIS device (stdio, LAN). The host (the steer control channel
//! of the desktop app or the CLI daemon) implements [`DeviceEventsHost`]
//! over its own API; [`spawn`] reads the subscriptions on start and every
//! `resyncMs`, holds ONE `events/stream` per subscription
//! ([`Client::stream_events`]) and forwards what the reducer forwards in
//! batches of at most `batchMax`, the stream's cursor with each. A stream
//! reopens after `graceful`/`dead` (and a failed connect) after
//! [`reconnect_delay_ms`] plus random jitter up to the same again, never
//! after `terminated`; a subscription that left the list is closed. Every
//! loop here is a plain thread: hosts are blocking code.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use rand::Rng;
use serde::Deserialize;
use serde_json::{json, Value};

use crate::client::{with_events_extension, Client, ClientError, StdioUpstream, StreamOutcome, Upstream};
use crate::contract::events::{reconnect_delay_ms, DEVICE_BATCH_MAX, HEARTBEAT_MS, RESYNC_MS};
use crate::device_call::ClaimedServer;

/// The `clientInfo.name` event streams connect with.
pub const EVENTS_CLIENT_NAME: &str = "exponential-device-events";
/// One connect's ceiling.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(20);
/// How often a sleeping loop checks it was stopped.
const SLICE: Duration = Duration::from_millis(250);

/// One `mcpServers.deviceEventSubscriptions` row. `server` is the member's
/// RESOLVED server (claimDeviceCall's shape; its values are secrets, never
/// logged); `None` = not resolvable (`skipped` says why).
#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeviceSubscription {
    pub id: String,
    #[serde(default)]
    pub server_id: String,
    #[serde(default)]
    pub server: Option<ClaimedServer>,
    #[serde(default)]
    pub skipped: Option<String>,
    pub name: String,
    #[serde(default)]
    pub arguments: Value,
    #[serde(default)]
    pub cursor: Option<String>,
}

impl std::fmt::Debug for DeviceSubscription {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let server = self.server.as_ref().map(|server| server.name.as_str());
        write!(f, "DeviceSubscription({} on {:?} {}: {})", self.id, server, self.server_id, self.name)
    }
}

/// A host call's failure.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HostError {
    /// An older server without the procedure (or NOT_FOUND): idle until the
    /// next resync.
    Unsupported,
    Failed(String),
}

impl std::fmt::Display for HostError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            HostError::Unsupported => write!(f, "not supported by the server"),
            HostError::Failed(text) => write!(f, "{text}"),
        }
    }
}

/// The host's two calls (blocking).
pub trait DeviceEventsHost: Send + Sync + 'static {
    /// `events.device.listProcedure`: the rows as JSON (parsed here).
    fn subscriptions(&self) -> Result<Vec<Value>, HostError>;
    /// `events.device.forwardProcedure`: one batch with the cursor.
    fn forward(&self, subscription_id: &str, items: &[Value], cursor: Option<&str>) -> Result<(), HostError>;
}

/// Stops every stream ([`spawn`]); dropping it does not.
#[derive(Clone)]
pub struct DeviceEventsHandle {
    shutdown: Arc<AtomicBool>,
}

impl DeviceEventsHandle {
    pub fn stop(&self) {
        self.shutdown.store(true, Ordering::SeqCst);
    }

    pub fn is_stopped(&self) -> bool {
        self.shutdown.load(Ordering::SeqCst)
    }
}

/// Parse the rows; a malformed row is skipped (logged by id only).
pub fn parse_subscriptions(rows: Vec<Value>) -> Vec<(DeviceSubscription, String)> {
    rows.into_iter()
        .filter_map(|row| {
            // The fingerprint (in memory only: it holds the credential):
            // the row without its cursor, so a new credential or new
            // arguments reopen the stream, a moved cursor does not.
            let mut print = row.clone();
            if let Some(map) = print.as_object_mut() {
                map.remove("cursor");
            }
            match serde_json::from_value::<DeviceSubscription>(row.clone()) {
                Ok(subscription) => Some((subscription, print.to_string())),
                Err(err) => {
                    log::warn!("[emcp] events: subscription {} does not parse ({err})", row.get("id").and_then(Value::as_str).unwrap_or("?"));
                    None
                }
            }
        })
        .collect()
}

/// Sleep `wait` unless `stop` flips first; false when stopped.
fn sleep_unless(stop: &AtomicBool, wait: Duration) -> bool {
    let until = Instant::now() + wait;
    while Instant::now() < until {
        if stop.load(Ordering::SeqCst) {
            return false;
        }
        std::thread::sleep(SLICE.min(until.saturating_duration_since(Instant::now())));
    }
    !stop.load(Ordering::SeqCst)
}

/// The reopen delay with its jitter (up to the same again).
pub fn jittered_delay(attempt: u32) -> Duration {
    let base = reconnect_delay_ms(attempt);
    Duration::from_millis(base + rand::thread_rng().gen_range(0..=base))
}

/// Connect a resolved server as a 2026-07-28 client declaring the events
/// extension (an older server falls back to `initialize`).
pub fn connect(server: &ClaimedServer, timeout: Duration) -> Result<Client, ClientError> {
    let capabilities = with_events_extension(&json!({}));
    if server.transport == "stdio" {
        let command = server.command.clone().filter(|c| !c.is_empty()).ok_or_else(|| ClientError::Transport(format!("{}: no command", server.name)))?;
        let upstream = StdioUpstream {
            name: server.name.clone(),
            command,
            args: server.args.clone(),
            env: server.env.iter().map(|e| (e.name.clone(), e.value.clone())).collect(),
        };
        return Client::spawn_with(&upstream, EVENTS_CLIENT_NAME, &capabilities, timeout);
    }
    let url = server.url.clone().filter(|u| !u.is_empty()).ok_or_else(|| ClientError::Transport(format!("{}: no URL", server.name)))?;
    let upstream = Upstream { name: server.name.clone(), url, headers: server.headers.iter().map(|h| (h.name.clone(), h.value.clone())).collect() };
    Client::connect_with(&upstream, EVENTS_CLIENT_NAME, &capabilities, timeout)
}

struct Worker {
    print: String,
    /// The stream's own stop (the loop's, or a forward that failed).
    stop: Arc<AtomicBool>,
    /// Set only by the loop: the worker exits.
    gone: Arc<AtomicBool>,
}

impl Worker {
    fn close(&self) {
        self.gone.store(true, Ordering::SeqCst);
        self.stop.store(true, Ordering::SeqCst);
    }
}

/// Start the device loop on its own thread.
pub fn spawn(host: Arc<dyn DeviceEventsHost>) -> DeviceEventsHandle {
    spawn_until(host, Arc::new(AtomicBool::new(false)))
}

/// [`spawn`] stopped by the host's own flag (its channel's stop).
pub fn spawn_until(host: Arc<dyn DeviceEventsHost>, shutdown: Arc<AtomicBool>) -> DeviceEventsHandle {
    let handle = DeviceEventsHandle { shutdown: shutdown.clone() };
    let spawned = std::thread::Builder::new().name("emcp-events".to_string()).spawn(move || run(host, shutdown));
    if let Err(err) = spawned {
        log::warn!("[emcp] events: the device loop did not start ({err})");
    }
    handle
}

fn run(host: Arc<dyn DeviceEventsHost>, shutdown: Arc<AtomicBool>) {
    let mut workers: HashMap<String, Worker> = HashMap::new();
    let mut unsupported_logged = false;
    while !shutdown.load(Ordering::SeqCst) {
        match host.subscriptions() {
            Ok(rows) => {
                unsupported_logged = false;
                let listed = parse_subscriptions(rows);
                let ids: HashSet<&str> = listed.iter().map(|(subscription, _)| subscription.id.as_str()).collect();
                workers.retain(|id, worker| {
                    let keep = ids.contains(id.as_str());
                    if !keep {
                        log::info!("[emcp] events: subscription {id} left the list, its stream closes");
                        worker.close();
                    }
                    keep
                });
                for (subscription, print) in listed {
                    if let Some(worker) = workers.get(&subscription.id) {
                        if worker.print == print {
                            continue;
                        }
                        worker.close();
                    }
                    let Some(_) = subscription.server.as_ref() else {
                        log::info!(
                            "[emcp] events: subscription {} has no server ({})",
                            subscription.id,
                            subscription.skipped.as_deref().unwrap_or("not connected")
                        );
                        continue;
                    };
                    let worker = Worker { print, stop: Arc::new(AtomicBool::new(false)), gone: Arc::new(AtomicBool::new(false)) };
                    let (stop, gone, host) = (worker.stop.clone(), worker.gone.clone(), host.clone());
                    let id = subscription.id.clone();
                    let spawned = std::thread::Builder::new()
                        .name("emcp-event-stream".to_string())
                        .spawn(move || stream_subscription(host, subscription, stop, gone));
                    match spawned {
                        Ok(_) => {
                            workers.insert(id, worker);
                        }
                        Err(err) => log::warn!("[emcp] events: subscription {id}: no thread ({err})"),
                    }
                }
            }
            Err(HostError::Unsupported) => {
                if !unsupported_logged {
                    log::info!("[emcp] events: the server has no device event subscriptions (older server): idle until the next resync");
                    unsupported_logged = true;
                }
            }
            Err(err) => log::warn!("[emcp] events: listing the subscriptions failed: {err}"),
        }
        if !sleep_unless(&shutdown, Duration::from_millis(RESYNC_MS)) {
            break;
        }
    }
    for worker in workers.values() {
        worker.close();
    }
}

/// One subscription's stream, reopened until terminated or closed.
fn stream_subscription(host: Arc<dyn DeviceEventsHost>, mut subscription: DeviceSubscription, stop: Arc<AtomicBool>, gone: Arc<AtomicBool>) {
    let id = subscription.id.clone();
    let mut cursor = subscription.cursor.clone();
    let mut attempt: u32 = 0;
    // "a 401 resolving again once": the list is read again (it resolves
    // the credential) once per successful open.
    let mut resolved_again = false;
    while !gone.load(Ordering::SeqCst) {
        let Some(server) = subscription.server.clone() else { return };
        let unauthorized = |error: &ClientError| matches!(error, ClientError::Unauthorized);
        let failure = match connect(&server, CONNECT_TIMEOUT) {
            Err(err) => Some(err),
            Ok(client) => {
                if !client.events_advertised().0 {
                    log::info!("[emcp] events: {} does not advertise events: subscription {id} stays idle", server.name);
                    return;
                }
                // The cursor the server holds: the last batch it accepted.
                let acked = Arc::new(Mutex::new(cursor.clone()));
                let forward_failed = Arc::new(AtomicBool::new(false));
                let ended = {
                    let (acked, forward_failed, stop, host, id) = (acked.clone(), forward_failed.clone(), stop.clone(), host.clone(), id.clone());
                    client.stream_events(&subscription.name, subscription.arguments.clone(), cursor.as_deref(), HEARTBEAT_MS, stop.clone(), move |items, at| {
                        if forward_failed.load(Ordering::SeqCst) {
                            return;
                        }
                        for batch in items.chunks(DEVICE_BATCH_MAX) {
                            if let Err(err) = host.forward(&id, batch, at) {
                                log::warn!("[emcp] events: forwarding subscription {id} failed ({err}): the stream reopens from the last accepted cursor");
                                forward_failed.store(true, Ordering::SeqCst);
                                stop.store(true, Ordering::SeqCst);
                                return;
                            }
                        }
                        *acked.lock().unwrap() = at.map(str::to_string);
                    })
                };
                if ended.active {
                    attempt = 0;
                    resolved_again = false;
                }
                if forward_failed.load(Ordering::SeqCst) {
                    cursor = acked.lock().unwrap().clone();
                    if !gone.load(Ordering::SeqCst) {
                        stop.store(false, Ordering::SeqCst);
                    }
                    None
                } else {
                    cursor = ended.cursor.clone();
                    match ended.outcome {
                        StreamOutcome::Terminated => {
                            log::info!("[emcp] events: subscription {id} was terminated by {}", server.name);
                            return;
                        }
                        StreamOutcome::Stopped | StreamOutcome::NotAdvertised => return,
                        StreamOutcome::Graceful => None,
                        StreamOutcome::Dead => {
                            log::info!("[emcp] events: subscription {id}: {} went silent, reopening", server.name);
                            None
                        }
                        StreamOutcome::Failed(err) => Some(err),
                    }
                }
            }
        };
        if let Some(err) = &failure {
            if unauthorized(err) && !resolved_again {
                resolved_again = true;
                match host.subscriptions().map(parse_subscriptions) {
                    Ok(rows) => match rows.into_iter().find(|(row, _)| row.id == id) {
                        Some((row, _)) => {
                            subscription.server = row.server;
                            continue;
                        }
                        None => return,
                    },
                    Err(err) => log::warn!("[emcp] events: subscription {id}: resolving again failed ({err})"),
                }
            } else {
                log::info!("[emcp] events: subscription {id} on {}: {err}", server.name);
            }
        }
        let wait = jittered_delay(attempt);
        attempt = attempt.saturating_add(1);
        if !sleep_unless(&gone, wait) {
            return;
        }
    }
}
