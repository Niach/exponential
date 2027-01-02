//! One ARC backend's worker: the eNet node, the hub thread, speech, the
//! agent and the tools server, until it is asked to stop. [`crate::ArcKind`]
//! runs it under a host (`exponential daemon`).

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use eagent::agent::CodingAgent;
use enet_core::{NetConfig, Node};

use crate::agent::{AgentConfig, EagentAgent, ToolsEndpoint};
use crate::answers::Chosen;
use crate::hub::{Hub, Input};
use crate::modules::Modules;
use crate::net::{Net, RegistryTrust};
use crate::outbox::Outbox;
use crate::session::{Me, Trust};
use crate::speech::{EtalkSpeech, NoSpeech, Speech};
use crate::store::Store;
use crate::tools::{ArcTools, INSTRUCTIONS};
use arc_display::Display;

/// The hub's timer.
pub const TICK: Duration = Duration::from_millis(50);
/// How often presence is written and the device list saved.
const ANNOUNCE_EVERY: Duration = Duration::from_secs(60);

/// How often an idle worker looks for a new build of its binary.
const RENEW_EVERY: Duration = Duration::from_secs(10);

/// How often a worker looks whether its pairing is still there.
const LOOK: Duration = Duration::from_secs(1);

/// Whether the person disconnected this pairing ([`crate::kind::disconnected`]).
#[derive(Clone)]
pub struct Disconnected(pub Arc<dyn Fn() -> bool + Send + Sync>);

impl std::fmt::Debug for Disconnected {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Disconnected(..)")
    }
}

/// What a worker runs with.
#[derive(Clone, Debug)]
pub struct WorkerConfig {
    pub store: Store,
    /// The machine data dir (the speech models, shared by every backend).
    pub machine_dir: PathBuf,
    pub agent: CodingAgent,
    /// The agent conversation's working directory.
    pub cwd: PathBuf,
    /// `auto` | `de` | `en`: the language setting until an ARC sends its own.
    pub language: String,
    /// The binary that answers `__speech-worker`; `None` = no speech
    /// (replies are text on the ARC).
    pub speech_exe: Option<PathBuf>,
    pub net: NetConfig,
    /// #ARC-27: `generate_ui` among the ARC's tools (`None` = off).
    pub genui: Option<Arc<crate::genui::Genui>>,
    /// Exponential's sign-in, for the phone that just scanned (#ARC-44).
    pub sign_in: Arc<dyn crate::link::SignIn>,
    /// Claude's and Codex's, for the phones.
    pub agent_sign_in: Option<Arc<dyn crate::sign_in::AgentSignIn>>,
    /// Once true, nothing it was asked for goes on.
    pub disconnected: Disconnected,
}

/// How long an answer holds up a new build or the service's end: one that
/// asks and is never told would do so forever.
pub const LONGEST: Duration = Duration::from_secs(60 * 60);

/// How long a stop waits for the phone's sign-in to break off.
const SIGN_IN_ENDS: Duration = Duration::from_secs(10);

/// How a worker ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ended {
    /// `stop()` turned true, or its pairing is gone.
    Stopped,
    /// A new build is installed: start again on it.
    Renew,
}

/// How often this computer's sign-in is looked at.
const ACCOUNT: Duration = Duration::from_secs(5);

/// Tells the hub when another Exponential account is signed in here, or none.
fn watch_account(machine_dir: PathBuf, mut accounts: Vec<String>, stopping: Arc<AtomicBool>, hub: flume::Sender<Input>) {
    let run = move || loop {
        std::thread::sleep(ACCOUNT);
        if stopping.load(Ordering::SeqCst) {
            return;
        }
        let now = crate::exponential::signed_in_as(&machine_dir);
        if now != accounts {
            accounts = now.clone();
            if hub.send(Input::Account(now)).is_err() {
                return;
            }
        }
    };
    if let Err(e) = std::thread::Builder::new().name("arc-account".into()).spawn(run) {
        log::warn!("arc: a change of the account isn't noticed: {e}");
    }
}

/// Runs until `stop()` turns true, or `renew()` does while no turn runs (or
/// for [`LONGEST`]). `working` is told whether one runs.
pub fn run(cfg: WorkerConfig, stop: &dyn Fn() -> bool, renew: &dyn Fn() -> bool, working: &dyn Fn(bool)) -> Result<Ended, String> {
    let paired = cfg.store.load()?;
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .thread_name("arc-net")
        .enable_all()
        .build()
        .map_err(|e| e.to_string())?;
    let (hub_tx, hub_rx) = flume::unbounded::<Input>();

    let node = Arc::new(
        rt.block_on(Node::start(
            cfg.net.clone(),
            enet_core::Identity::from_bytes(paired.seed),
        ))
        .map_err(|e| format!("eNet: {e}"))?,
    );
    let net = rt.block_on(Net::start(node.clone(), paired.registry.clone(), hub_tx.clone()))?;
    log::info!(
        "arc: runner {} up as {}",
        crate::session::hex(&paired.cert.device),
        node.endpoint_id()
    );

    let mut outbox = Outbox::new(rt.handle().clone(), Arc::new(net.clone()), hub_tx.clone());

    // #ARC-19: the user's voices, in step with their other computers.
    let voice_sync = Arc::new(crate::voices::VoiceSync::new(
        cfg.store.voices(),
        node.clone(),
        net.registry().clone(),
    ));
    {
        let (sync, hub) = (voice_sync.clone(), hub_tx.clone());
        rt.spawn(async move {
            loop {
                let round = sync.round().await;
                if round.published + round.fetched + round.deleted + round.updated > 0 {
                    log::debug!("arc: voices {round:?}");
                }
                if round.changed_here() {
                    let _ = hub.send(Input::VoicesChanged);
                }
                tokio::time::sleep(crate::voices::ROUND).await;
            }
        });
    }

    let modules = Arc::new(Mutex::new(Modules::new(Some(cfg.store.file("modules.json")))));
    let tools = emcp::Server::serve(
        emcp::ServerInfo {
            name: "arc".into(),
            version: crate::VERSION.into(),
            instructions: Some(INSTRUCTIONS.into()),
        },
        Arc::new(ArcTools::new(modules.clone(), hub_tx.clone(), cfg.genui.clone())),
    )?;
    let run_id = emcp::SessionId::new("arc-voice").map_err(|e| e.to_string())?;
    let token = tools.grant(&run_id, "ARC voice");
    let tools_endpoint = ToolsEndpoint {
        url: tools.url().to_string(),
        token: token.as_str().to_string(),
    };

    let stopping = Arc::new(AtomicBool::new(false));
    // #ARC-44: the scan that paired this computer, taken away before any
    // phone is heard.
    let link = {
        let registry = net.registry().clone();
        let (stopping, disconnected) = (stopping.clone(), cfg.disconnected.clone());
        let here = move |phone: &device_registry::DeviceKey| {
            !stopping.load(Ordering::SeqCst) && !(disconnected.0)() && registry.with(|r| r.current(device_registry::net::now_secs()).contains(phone))
        };
        let window = crate::link::Window::take(&cfg.store, &here);
        let tx = hub_tx.clone();
        crate::link::watch(window, cfg.sign_in.clone(), here, move |phone, event| {
            if let Ok(to) = enet_core::EndpointId::from_bytes(phone) {
                let _ = tx.send(Input::LinkInfo { to: to.to_string(), event });
            }
        })
    };
    let (linking, link_ended) = (link.busy(), link.ended());
    let sign_ins = {
        let (trust, disconnected) = (RegistryTrust(net.registry().clone()), cfg.disconnected.clone());
        let stopping = stopping.clone();
        let here = move |phone: &device_registry::DeviceKey| {
            let phone = enet_core::EndpointId::from_bytes(phone);
            !stopping.load(Ordering::SeqCst) && !(disconnected.0)() && phone.is_ok_and(|phone| trust.is_phone(&phone.to_string()))
        };
        let tx = hub_tx.clone();
        crate::sign_in::watch(cfg.machine_dir.clone(), cfg.agent_sign_in.clone(), here, move |phone, event| {
            if let Ok(to) = enet_core::EndpointId::from_bytes(phone) {
                let _ = tx.send(Input::AgentInfo { to: vec![to.to_string()], event });
            }
        })
    };
    let (signing, signing_ended) = (sign_ins.busy(), sign_ins.ended());

    let busy = Arc::new(AtomicBool::new(false));
    let hub_thread = {
        let (stopping, hub_tx, store) = (stopping.clone(), hub_tx.clone(), cfg.store.clone());
        let registry = net.registry().clone();
        let devices = registry.clone();
        let me = Me::new(paired.seed, Some(paired.cert.encode()));
        let agent_cfg = AgentConfig {
            agent: cfg.agent,
            choice_file: store.file(crate::accounts::FILE),
            accounts: crate::accounts::machine_store(),
            program: None,
            cwd: cfg.cwd.clone(),
            state_file: store.file("agent-session"),
            tools: Some(tools_endpoint),
        };
        let (speech_exe, language) = (cfg.speech_exe.clone(), cfg.language.clone());
        let (machine_dir, busy) = (cfg.machine_dir.clone(), busy.clone());
        let (answers_dir, paired_agent, speaks) = (cfg.machine_dir.clone(), cfg.agent, cfg.speech_exe.is_some());
        let here_dir = cfg.store.dir().to_path_buf();
        let machine_dir_apps = cfg.machine_dir.clone();
        let account_dir = cfg.machine_dir.clone();
        let (net_apps, rt_apps) = (net.clone(), rt.handle().clone());
        std::thread::Builder::new()
            .name("arc-hub".into())
            .spawn(move || {
                let tx = hub_tx.clone();
                let speech_emit: crate::speech::Emit<_> = Arc::new(move |e| {
                    let _ = tx.send(Input::Speech(e));
                });
                let setting = arc_voice::Setting::parse(&language).unwrap_or_default();
                let voices = store.voices();
                let first = crate::speech::SpeakAs {
                    lang: setting.fixed().unwrap_or(arc_voice::lang::FALLBACK),
                    voice: voices.resolve(None).map(|v| crate::speech::VoiceRef {
                        wav: v.wav,
                        text: v.meta.text,
                    }),
                };
                let speech: Box<dyn Speech> = match speech_exe {
                    Some(exe) => Box::new(EtalkSpeech::new(exe, machine_dir, store.dir(), &first, speech_emit)),
                    None => Box::new(NoSpeech::new(speech_emit)),
                };
                let tx = hub_tx.clone();
                let agent_emit: crate::speech::Emit<_> = Arc::new(move |e| {
                    let _ = tx.send(Input::Agent(e));
                });
                let desk = crate::exponential::LocalDesk {
                    machine_dir: answers_dir.clone(),
                };
                let agent = Chosen::new(
                    store.clone(),
                    Box::new(EagentAgent::new(agent_cfg, agent_emit.clone())),
                    Box::new(crate::exponential::ExponentialAgent::new(Box::new(desk), agent_emit)),
                );
                let tx = hub_tx.clone();
                let answers = crate::answers::watch(store.clone(), answers_dir, paired_agent, speaks, move |to, event| {
                    let _ = tx.send(Input::AgentInfo { to, event });
                });
                let tx = hub_tx.clone();
                let changed = hub_tx.clone();
                let fetch = move |phone: &str| {
                    let Ok(phone) = phone.parse() else { return };
                    let (net, (got, list)) = (net_apps.clone(), flume::bounded(1));
                    // Not `block_on`: that panics when the worker stops meanwhile.
                    rt_apps.spawn(async move { got.send(net.fetch_list(phone).await) });
                    if list.recv() == Ok(true) {
                        let _ = changed.send(Input::DevicesChanged);
                    }
                };
                let apps = crate::apps::watch(machine_dir_apps, store.clone(), Arc::new(RegistryTrust(registry.clone())), fetch, move |told| {
                    let _ = tx.send(Input::Apps(told));
                });
                let accounts = crate::exponential::signed_in_as(&account_dir);
                watch_account(account_dir, accounts.clone(), stopping.clone(), hub_tx.clone());
                let mut display = Display::new(Some(store.file("surface.json")));
                let pictures = crate::pictures::Setting::load(store.clone(), &accounts);
                match crate::pictures::start(pictures.switch()) {
                    Ok(loader) => display.set_loader(Box::new(loader)),
                    Err(e) => log::warn!("arc: no pictures on the ARC: {e}"),
                }
                let mut hub = Hub::new(
                    me,
                    Arc::new(RegistryTrust(registry)),
                    speech,
                    Box::new(agent),
                    display,
                    modules,
                )
                .with_voice(crate::hub::VoiceSetup {
                    store: voices,
                    default_lang: setting,
                })
                .with_answers(answers)
                .with_apps(apps)
                .with_pictures(pictures)
                .with_link(link)
                .with_sign_in(sign_ins);
                let mut here = devices.with(|r| hub.here().named(r));
                here.save(&here_dir);
                let mut last_tick = Instant::now();
                while !stopping.load(Ordering::SeqCst) {
                    let input = match hub_rx.recv_timeout(TICK) {
                        Ok(input) => Some(input),
                        Err(flume::RecvTimeoutError::Timeout) => None,
                        Err(flume::RecvTimeoutError::Disconnected) => break,
                    };
                    let now = Instant::now();
                    if let Some(Input::PeerGone { from }) = &input {
                        outbox.gone(from);
                    }
                    let mut outs = input.map(|i| hub.handle(i, now)).unwrap_or_default();
                    if now.duration_since(last_tick) >= TICK {
                        last_tick = now;
                        outs.extend(hub.handle(Input::Tick, now));
                    }
                    busy.store(hub.busy(), Ordering::SeqCst);
                    let now_here = devices.with(|r| hub.here().named(r));
                    if now_here != here {
                        here = now_here;
                        here.save(&here_dir);
                    }
                    for phone in hub.take_quiet() {
                        outbox.quiet(&phone);
                    }
                    for o in outs {
                        outbox.send(o);
                    }
                }
            })
            .map_err(|e| e.to_string())?
    };

    let mut last_announce: Option<Instant> = None;
    let mut last_renew = Instant::now();
    let mut last_look = Instant::now();
    let (mut busy_since, mut new_since) = (None::<Instant>, None::<Instant>);
    let mut ended = Ended::Stopped;
    while !stop() {
        if last_look.elapsed() >= LOOK {
            last_look = Instant::now();
            if (cfg.disconnected.0)() {
                log::info!("arc: disconnected here");
                break;
            }
        }
        let answers = busy.load(Ordering::SeqCst);
        busy_since = answers.then(|| busy_since.unwrap_or_else(Instant::now));
        working(busy_since.is_some_and(|since| since.elapsed() < LONGEST));
        if last_renew.elapsed() >= RENEW_EVERY {
            last_renew = Instant::now();
            new_since = renew().then(|| new_since.unwrap_or_else(Instant::now));
            let idle = !answers && !linking.load(Ordering::SeqCst) && !signing.load(Ordering::SeqCst);
            if new_since.is_some_and(|since| idle || since.elapsed() >= LONGEST) {
                log::info!("arc: a new build is installed: starting again on it");
                ended = Ended::Renew;
                break;
            }
        }
        if last_announce.is_none_or(|t| t.elapsed() >= ANNOUNCE_EVERY) {
            last_announce = Some(Instant::now());
            if let Err(e) = rt.block_on(net.registry().announce()) {
                log::debug!("arc: announce: {e}");
            }
            let list = net.registry().with(|r| r.clone());
            if let Err(e) = cfg.store.save_registry(&list) {
                log::warn!("arc: save the device list: {e}");
            }
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    log::info!("arc: worker stopping");
    stopping.store(true, Ordering::SeqCst);
    drop(hub_tx);
    let _ = hub_thread.join();
    if !link_ended.wait(SIGN_IN_ENDS) {
        log::warn!("arc: the phone's sign-in still runs {} s after the stop", SIGN_IN_ENDS.as_secs());
    }
    if !signing_ended.wait(SIGN_IN_ENDS) {
        log::warn!("arc: a sign-in of Claude or Codex still runs {} s after the stop", SIGN_IN_ENDS.as_secs());
    }
    crate::here::Here::forget(cfg.store.dir());
    tools.revoke_all();
    // The local genUI model's llama-server (ours only, by its handle).
    if cfg.genui.is_some() {
        genui_local::server::shutdown();
    }
    let _ = rt.block_on(node.shutdown());
    rt.shutdown_timeout(Duration::from_secs(2));
    Ok(ended)
}
