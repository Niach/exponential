//! App-side wiring for the remote-steer subsystem (masterplan-v3 §08) — the
//! ONE place that ties the `steer` crate, the `sync::kill_watch` own-row
//! kill-switch, and the hosted `coding` sessions together. `steer` depends on
//! neither `sync` nor `ui`, and `coding` depends on neither `steer` nor `ui`
//! (§3.1); this module is the intended meeting point ("the app/ui layer wires
//! both", `steer::lib` docs).
//!
//! The three seams, stated exactly:
//!
//! 1. **Control channel — starts with the app session.** [`install`] (from the
//!    app bootstrap, `main.rs`) creates the single [`steer::SteerRuntime`],
//!    installs the [`sync::KillWatch`] and the session pickup
//!    ([`crate::session_pickup`], EXP-1294: starts arrive as `sessions` rows,
//!    never as relay frames). [`start_control_channel`] (from
//!    `session::connect_account`, once per signed-in account) dials the
//!    device-presence socket; [`stop_control_channel`] (from
//!    `session::sign_out_active`) tears it down.
//!
//! 2. **Publisher — the ENGINE's (EXP-746 D14, EXP-773).** A coding session
//!    runs in the in-process ACP engine, which owns its publisher, its
//!    activity vocabulary and its `bye`. Nothing here attaches one.
//!
//! 3. **Kill-switch — the own-row Electric watch (§8.8).** Every hosted
//!    session is registered with the [`sync::KillWatch`]; when its `sessions`
//!    row flips to `ended` (a `sessions.end` that reaches us over sync even
//!    when the relay is dead), [`register_kill_feed`] turns it into an
//!    [`engine::KillFeed`] edge — the only kill path that survives a dead
//!    relay.

use std::collections::HashMap;
use std::sync::Arc;

use gpui::{App, AppContext as _, Entity, Global};

use backend_exponential::TrpcControlApi;
use steer::{spawn_control_channel, ControlApi, ControlChannelHandle, DeviceIdentity, SteerRuntime};
use sync::{KillWatch, Store};

use crate::coding_flow;
use crate::queries;
use crate::session::AuthContext;

// ---------------------------------------------------------------------------
// Process globals (created by `install`)
// ---------------------------------------------------------------------------

/// The single steer tokio runtime (§3.5) — shared by the control channel and
/// every publisher. Absent ⇒ steer failed to init and stays off gracefully.
struct SteerRuntimeGlobal(Arc<SteerRuntime>);
impl Global for SteerRuntimeGlobal {}

/// The §8.8 own-row kill-switch entity.
struct KillWatchGlobal(Entity<KillWatch>);
impl Global for KillWatchGlobal {}

/// The ONE steer tokio runtime, once [`install`] has stood it up. `None` on a
/// build where it failed to start — every steer role (publisher, control
/// channel, and the EXP-696 viewer) is then simply off.
pub(crate) fn runtime(cx: &App) -> Option<Arc<SteerRuntime>> {
    cx.try_global::<SteerRuntimeGlobal>().map(|g| g.0.clone())
}

/// The steer runtime alone, for a test that starts an engine.
#[cfg(test)]
pub(crate) fn install_runtime_for_test(cx: &mut App) {
    if !cx.has_global::<SteerRuntimeGlobal>() {
        cx.set_global(SteerRuntimeGlobal(SteerRuntime::new().expect("the steer runtime")));
    }
}

/// Stand up the steer subsystem. Called ONCE from the app bootstrap, after the
/// `Store` + `AuthContext` globals are set and before the session bootstrap
/// connects an account (so the control-channel infra is ready).
pub fn install(cx: &mut App) {
    if cx.has_global::<SteerRuntimeGlobal>() {
        return;
    }
    match SteerRuntime::new() {
        Ok(rt) => cx.set_global(SteerRuntimeGlobal(rt)),
        Err(err) => {
            log::warn!("steer: runtime init failed — remote steer disabled ({err})");
            return;
        }
    }
    // EXP-1249: every gpui_linux portal (file prompts, open/reveal) rides
    // zbus on tokio — the main thread holds this runtime's context for life.
    if crate::file_picker::needs_tokio_context() {
        crate::file_picker::enter_tokio_context(cx);
    }

    // §8.8 own-row Electric kill-switch: install the watch over the shared
    // `sessions` collection.
    let store = Store::global(cx).clone();
    let kill_watch = KillWatch::install(&store, cx);
    cx.set_global(KillWatchGlobal(kill_watch));

    // Lazily-created entity globals — materialize now so later access never
    // races the first coding session.
    let _ = ControlChannels::global(cx);

    // EXP-1294: this machine picks its own `sessions` rows up from the
    // shapes — the one start path. #AOS-1: on eDE the computer's daemon
    // does (`ede_component::device_id`), #EXP-2919: and wherever its service
    // serves the login (signed out = known at sign-in, `connect_account`).
    if let (Some(login), Some(auth)) = (queries::login_account(cx), cx.try_global::<AuthContext>()) {
        crate::ede_component::settle(&login, &auth.data_dir);
    }
    if crate::ede_component::Role::current().is_device() {
        crate::session_pickup::install(cx);
    }
}

/// #AOS-1: the one gate in front of this module's device side (presence,
/// register, advertisement): only a device passes. Tests read which paths
/// passed ([`passed_device_side`]).
fn device_side(role: crate::ede_component::Role, path: &'static str) -> bool {
    let device = role.is_device();
    #[cfg(test)]
    if device {
        DEVICE_SIDE.with(|passed| passed.borrow_mut().push(path));
    }
    #[cfg(not(test))]
    let _ = path;
    device
}

#[cfg(test)]
thread_local! {
    static DEVICE_SIDE: std::cell::RefCell<Vec<&'static str>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// The device-side paths this thread passed, drained.
#[cfg(test)]
fn passed_device_side() -> Vec<&'static str> {
    DEVICE_SIDE.with(|passed| std::mem::take(&mut *passed.borrow_mut()))
}

// ---------------------------------------------------------------------------
// Control channel (§8.3) — per account, starts with the app session
// ---------------------------------------------------------------------------

/// Per-account [`ControlChannelHandle`]s (multi-window shares the one channel
/// per account — it is account-scoped, not window-scoped, §8.3).
#[derive(Default)]
struct ControlChannels {
    by_account: HashMap<String, ControlChannelHandle>,
    /// The agent advertisement the account's presence currently carries —
    /// runnable + signed-out sets (EXP-409), including the DELIBERATE
    /// absence (nothing installed → offline, EXP-367).
    /// [`refresh_device_advertisement`] compares against it so a doctor
    /// refresh only re-registers (or re-dials) when the sets actually changed.
    advertised: HashMap<String, coding::AgentAdvertisement>,
    /// #EXP-1941: the caps the account's last register carried. Caps reach
    /// the server only inside `devices.register`, so a changed list (the key
    /// holder came or went: `call-seal`) is a register trigger too.
    registered_caps: HashMap<String, Vec<String>>,
}
struct ControlChannelsGlobal(Entity<ControlChannels>);
impl Global for ControlChannelsGlobal {}

impl ControlChannels {
    fn global(cx: &mut App) -> Entity<ControlChannels> {
        if let Some(g) = cx.try_global::<ControlChannelsGlobal>() {
            return g.0.clone();
        }
        let entity = cx.new(|_| ControlChannels::default());
        cx.set_global(ControlChannelsGlobal(entity.clone()));
        entity
    }

    fn global_ref(cx: &App) -> Option<Entity<ControlChannels>> {
        cx.try_global::<ControlChannelsGlobal>().map(|g| g.0.clone())
    }
}

/// Dial the device-presence control socket for `account` (§8.3). Called from
/// `session::connect_account` on every sign-in / warm-start. A no-op when the
/// steer runtime failed to init; the channel itself no-ops when `steer.config`
/// reports the relay disabled (an unconfigured instance is silent).
pub fn start_control_channel(account: &api::Account, cx: &mut App) {
    start_control_channel_as(crate::ede_component::Role::current(), account, cx);
}

fn start_control_channel_as(role: crate::ede_component::Role, account: &api::Account, cx: &mut App) {
    // #EXP-1727: a Local desktop has no relay, no presence and no eNet.
    if account.is_local() {
        return;
    }
    // EXP-1457: this install's eNet node rides the same lifecycle (it waits
    // for the steer runtime itself).
    if role.runs_enet_node() {
        crate::enet_wiring::start(account, cx);
    }
    // #AOS-1: a viewer (eDE's component, #EXP-2919: the app beside the
    // computer's service) is no device: no presence, no
    // register, no history pass; the computer's daemon is the device.
    if !device_side(role, "control channel") {
        return;
    }
    let Some(runtime) = runtime(cx) else {
        return;
    };
    let auth = AuthContext::global(cx).clone();
    let provider = auth.auth.token_provider(&account.id);
    let trpc = Arc::new(api::TrpcClient::new(&account.instance_url, provider));

    // EXP-201: advertise which agent CLIs this machine can actually run —
    // remote Start-coding pickers only offer these. Probed via the coding
    // doctor (blocking `--version` spawns) on the BACKGROUND executor, then
    // the channel starts on the foreground with the result. A settings /
    // toolchain change re-advertises via `refresh_device_advertisement`
    // (every doctor refresh), besides the sign-in / account switch / relay
    // reconnect cycles that re-run this whole function.
    let settings = coding_flow::CodingHub::global(cx).read(cx).settings.clone();
    let settings2 = settings.clone();
    let device_id = steer::persistent_device_id(&auth.data_dir);
    let device_label = api::users::hostname();
    let check_in = crate::device_sync::check_in_flag(cx);
    let account_id = account.id.clone();
    // EXP-773: the transcript store this account's runs write to (VAPP-43:
    // eNet's STORED REPLAY serves it, `enet_wiring`).
    let history_dir = auth.data_dir.clone();
    // The register's account rows read the profile index.
    let register_dir = auth.data_dir.clone();
    // EXP-1138: the doctor reads the account profiles.
    let doctor_dir = auth.data_dir.clone();
    // Boot pass (EXP-886): apply the device's "Keep session history" window
    // to stored transcripts and resume records. Unlimited, the default, keeps
    // everything; Settings → Sessions re-runs it when the window shrinks.
    {
        let prune_dir = history_dir.clone();
        cx.background_executor()
            .spawn(async move {
                steer::prune_session_history(&prune_dir);
            })
            .detach();
    }
    // #EXP-2340: the device history index (`history-index.json`), the
    // same tailer the headless daemon runs, once per process. OFF unless
    // settings.json `historyIndex: true`: then nothing starts.
    {
        static STARTED: std::sync::Once = std::sync::Once::new();
        let index_dir = history_dir.clone();
        STARTED.call_once(move || {
            if let Err(err) = history_index::spawn(index_dir) {
                log::warn!("history index: not started: {err}");
            }
        });
    }
    cx.spawn(async move |cx| {
        // EXP-484: the REPORT is kept, not just the advertisement it
        // derives — `devices.register` also carries the per-agent accounts.
        let report: coding::DoctorReport = cx
            .background_executor()
            .spawn(async move { coding::run_doctor(&settings, &doctor_dir) })
            .await;
        let advertisement: coding::AgentAdvertisement = report.agent_advertisement(&settings2);
        let caps = device_caps(&advertisement);
        // EXP-403: record this machine in the per-user devices registry so the
        // agents UI can show it with an offline "last seen" state (relay
        // presence alone empties on every relay restart). Best-effort — a failed
        // register must never break control-channel start — and registered even with no agents so the
        // UI can explain WHY the machine is not startable. EXP-485: this row
        // is now the ONLY path the agent lists and launch defaults take to the
        // server; the online frame carries neither.
        // NEW-78 / NEW-55: the voice rows the doctor carries.
        // #EXP-2248: and what the Models report reads of the worker.
        let voice = cx.update(|cx| {
            crate::device_sync::publish_models_live(cx);
            crate::device_readiness::voice_rows(cx)
        });
        let enet_node = cx.update(|cx| crate::enet_wiring::node(&account_id, cx));
        register_device(
            Arc::clone(&trpc),
            account_id.clone(),
            device_id.clone(),
            device_label.clone(),
            &advertisement,
            &caps,
            &settings2,
            Some(&report),
            &register_dir,
            voice,
            enet_node,
            &cx.background_executor(),
        );
        let _ = cx.update(|cx| {
            // The probe raced a sign-out: starting a socket for an account
            // no longer signed in would leak it past its stop call.
            // #EXP-2782: the login's socket, whatever the app shows.
            if queries::login_account(cx).map(|account| account.id)
                != Some(account_id.clone())
            {
                return;
            }
            // EXP-367: NO agent CLI installed at all → this device cannot
            // run anything remotely, so it goes fully OFFLINE for remote
            // start: don't dial at all and hang up any live socket from
            // before the last agent vanished. An installed-but-signed-out
            // agent (EXP-409) still dials, so the machine list can say
            // "sign in" instead of showing the device offline. A later
            // doctor refresh re-dials via `refresh_device_advertisement`.
            if advertisement.nothing_installed() {
                let channels = ControlChannels::global(cx);
                channels.update(cx, |channels, _| {
                    if let Some(previous) = channels.by_account.remove(&account_id) {
                        previous.stop();
                    }
                    channels
                        .advertised
                        .insert(account_id, coding::AgentAdvertisement::default());
                });
                return;
            }
            // EXP-672: the control socket announces presence and nothing
            // else — `devices.register` above owns the label, the agent
            // lists, the launch defaults and the caps starts gate on.
            let device = DeviceIdentity {
                device_id,
                device_label,
            };
            // Non-blocking by contract: flip the flag — the device-sync
            // loop's next 1s tick beats immediately.
            let on_check_in: steer::control_channel::CheckInFn = Arc::new(move || {
                check_in.store(true, std::sync::atomic::Ordering::SeqCst);
                // EXP-1472: a new install may be waiting for its tree keys.
                coding::sealing::wake_holder();
            });
            // NEW-55: the relay rings this device for a streamed call; the
            // socket loop only hands it over, the IDE answers on its thread
            // (`voice_call::on_ring`). The task ends with the channel.
            let (ring_tx, ring_rx) = flume::unbounded::<steer::control_channel::CallRing>();
            cx.spawn(async move |cx| {
                while let Ok(ring) = ring_rx.recv_async().await {
                    let _ = cx.update(|cx| etalk_gpui::voice_call::on_ring(ring.call_id, ring.agent_id, ring.turn, cx));
                }
            })
            .detach();
            let on_call_ring: steer::control_channel::CallRingFn = Arc::new(move |ring| {
                let _ = ring_tx.send(ring);
            });
            // P2P analytics (`connStats`): this app's views and served feeds.
            steer::conn_stats::install(runtime.handle(), Arc::clone(&trpc) as _, "desktop");
            let control_api: Arc<dyn ControlApi> = Arc::new(TrpcControlApi(trpc));
            let handle = spawn_control_channel(
                &runtime,
                device,
                control_api,
                on_check_in,
                on_call_ring,
                {
                    let account_id = account_id.clone();
                    Arc::new(move |session_id| steer::held_gone::notice(&account_id, session_id))
                },
            );

            // #EDE-293: the offline watchdog redials it.
            crate::connection_watchdog::set_redialer(&account_id, handle.redialer());
            let channels = ControlChannels::global(cx);
            channels.update(cx, |channels, _| {
                channels.advertised.insert(account_id.clone(), advertisement);
                channels.registered_caps.insert(account_id.clone(), caps);
                if let Some(previous) = channels.by_account.insert(account_id, handle) {
                    previous.stop(); // never accumulate two sockets for one account
                }
            });
        });
    })
    .detach();
}

/// Stop the control socket for `account_id` (§8.3) — from
/// `session::sign_out_active`.
pub fn stop_control_channel(account_id: &str, cx: &mut App) {
    steer::conn_stats::uninstall();
    crate::enet_wiring::stop(account_id, cx);
    if let Some(channels) = ControlChannels::global_ref(cx) {
        channels.update(cx, |channels, _| {
            if let Some(handle) = channels.by_account.remove(account_id) {
                handle.stop();
            }
            crate::connection_watchdog::forget_redialer(account_id);
            // Sign-out forgets the device advertisement — the next sign-in
            // starts from a clean probe.
            channels.advertised.remove(account_id);
        });
    }
}

/// Re-post this machine's advertisement (and, when the DIAL decision itself
/// flipped, re-dial or hang up the control socket) after a doctor refresh.
/// Called from `CodingHub::refresh_doctor` completion — the one choke point
/// every "Check tools" / settings save / onboarding recheck funnels through.
///
/// EXP-485: the online frame no longer carries the agent lists or the launch
/// defaults, so a toolchain/settings change only has to reach the devices
/// ROW — a plain `devices.register`, no presence gap. The socket is only torn
/// down or brought up when the dial decision itself changes, i.e. when
/// `nothing_installed()` flips (EXP-367: the last agent CLI vanishing takes
/// the device offline for remote start; installing the first brings it back).
pub fn refresh_device_advertisement(cx: &mut App) {
    refresh_device_advertisement_as(crate::ede_component::Role::current(), cx);
}

fn refresh_device_advertisement_as(role: crate::ede_component::Role, cx: &mut App) {
    // #AOS-1: a viewer advertises nothing (the computer's daemon does).
    if !device_side(role, "advertisement") {
        return;
    }
    // #EXP-2782: the login's advertisement, whatever the app shows.
    let Some(account) = queries::login_account(cx) else {
        return;
    };
    let Some(hub) = coding_flow::CodingHub::global_ref(cx) else {
        return;
    };
    let Some(report) = hub.read(cx).doctor.report.clone() else {
        return;
    };
    let settings = hub.read(cx).settings.clone();
    // The advertisement embeds the per-agent launch defaults, so a Settings →
    // Agents edit (model/effort/toggles/default agent) re-registers just like
    // an install/uninstall does — the equality check covers both.
    let desired = report.agent_advertisement(&settings);
    let current = ControlChannels::global_ref(cx)
        .and_then(|channels| channels.read(cx).advertised.get(&account.id).cloned());
    let caps = device_caps(&desired);
    let registered_caps = ControlChannels::global_ref(cx)
        .and_then(|channels| channels.read(cx).registered_caps.get(&account.id).cloned());
    if !refresh_due(current.as_ref(), &desired, registered_caps.as_deref(), &caps) {
        return;
    }
    // The dial/hang-up decision flipped → the full path (`start_control_channel`
    // re-probes on the background executor itself, so a disagreeing race
    // converges on the set it actually advertises, and it registers too).
    let dialing = current
        .as_ref()
        .is_none_or(|current| current.nothing_installed());
    if dialing != desired.nothing_installed() {
        start_control_channel(&account, cx);
        return;
    }
    // Otherwise: the socket stays exactly as it is; only the row changes.
    let Some(auth) = cx.try_global::<AuthContext>().cloned() else {
        return;
    };
    let provider = auth.auth.token_provider(&account.id);
    let trpc = Arc::new(api::TrpcClient::new(&account.instance_url, provider));
    register_device(
        trpc,
        account.id.clone(),
        steer::persistent_device_id(&auth.data_dir),
        api::users::hostname(),
        &desired,
        &caps,
        &settings,
        Some(&report),
        &auth.data_dir,
        {
            // #EXP-2248: what the Models report reads of the worker.
            crate::device_sync::publish_models_live(cx);
            crate::device_readiness::voice_rows(cx)
        },
        crate::enet_wiring::node(&account.id, cx),
        &cx.background_executor(),
    );
    if let Some(channels) = ControlChannels::global_ref(cx) {
        channels.update(cx, |channels, _| {
            channels.advertised.insert(account.id.clone(), desired);
            channels.registered_caps.insert(account.id.clone(), caps);
        });
    }
}

/// EXP-746 (D9): the caps this device advertises — ONE list, shared with
/// the CLI daemon ([`runner::caps`]).
fn device_caps(advertisement: &coding::AgentAdvertisement) -> Vec<String> {
    device_caps_with(advertisement, coding::sealing::service().is_some())
}

/// #EXP-1941: [`refresh_device_advertisement`] has something to do: the
/// advertisement changed, or the caps this device would register now are not
/// the ones its last register carried (none recorded = the control channel's
/// start registers them).
fn refresh_due(current: Option<&coding::AgentAdvertisement>, desired: &coding::AgentAdvertisement, registered_caps: Option<&[String]>, caps: &[String]) -> bool {
    current != Some(desired) || registered_caps.is_some_and(|registered| registered != caps)
}

/// [`device_caps`] by whether this process has a key holder NOW. #EXP-1941:
/// `call-seal` is advertised only while it has one (the node of another
/// account stops, a first sign-in's holder starts beside the control
/// channel): a host without one would end every sealing call `no_key`.
/// #EXP-2174 / #EXP-2304: CI and eCode's git jobs where this app can hide
/// its data from them.
fn device_caps_with(advertisement: &coding::AgentAdvertisement, key_holder: bool) -> Vec<String> {
    let host = runner::caps::Host { ci_runner: crate::ci_runner_host::available(), ..runner::caps::Host::default() };
    runner::caps::device_caps_with(advertisement, key_holder, host)
}

/// Best-effort `devices.register` on the background executor (EXP-403) — the
/// machine's row in the per-user registry, and since EXP-485 the ONLY path the
/// agent lists and launch defaults take to the server. A failed register must
/// never break control-channel start, so failures are swallowed.
/// EXP-1417: the accounts whose register LANDED in this app process. The
/// first register per account is the launch (the only kind that brings back
/// a machine its owner removed); every later one, a re-dial or an
/// advertisement refresh, leaves a removed machine removed.
static LAUNCH_REGISTERED: std::sync::Mutex<std::collections::BTreeSet<String>> =
    std::sync::Mutex::new(std::collections::BTreeSet::new());

fn launch_registered() -> std::sync::MutexGuard<'static, std::collections::BTreeSet<String>> {
    match LAUNCH_REGISTERED.lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    }
}

/// DEV-ONLY `EXP_DEV_NO_REGISTER=1` (EXP-1654): never write this machine's
/// `devices` row (`devices.register`), so a capture launch stays out of the
/// fleet it photographs. Heartbeats only update an existing row, so nothing
/// else creates one.
fn dev_no_register() -> bool {
    std::env::var("EXP_DEV_NO_REGISTER").is_ok_and(|value| value.trim() == "1")
}

fn register_device(
    trpc: Arc<api::TrpcClient>,
    account_id: String,
    device_id: String,
    device_label: String,
    advertisement: &coding::AgentAdvertisement,
    caps: &[String],
    settings: &coding::Settings,
    report: Option<&coding::DoctorReport>,
    data_dir: &std::path::Path,
    voice: crate::device_readiness::VoiceRows,
    enet_node: Option<steer::enet::InstallNode>,
    executor: &gpui::BackgroundExecutor,
) {
    // EXP-1654: DEV-ONLY. The shots lane photographs the seeded demo fleet
    // (Alex's MacBook Pro + the team server), the same rows web and the
    // natives show; a capture launch that registered itself added the
    // capture Mac as a second "My devices" card. Unset in every real build.
    if dev_no_register() {
        return;
    }
    let agents = advertisement.agents.clone();
    let unauthed_agents = advertisement.unauthed_agents.clone();
    // EXP-749: which of those speak ACP here. Sent even when empty — the
    // column is what every client reads to say whether an agent can run a
    // session on this machine, and silence there reads as "none".
    let acp_agents = advertisement.acp_agents.clone();
    let caps = caps.to_vec();
    // EXP-484: WHO each installed CLI is signed in as, straight off the
    // doctor probe that produced this advertisement. Skipped when nothing is
    // installed — the server then leaves the column untouched, so an older
    // build's re-register can never blank a row.
    //
    // EXP-951: a shots capture (`EXP_DEV_AGENT_ACCOUNT`) registers DEMO
    // logins, never the capture machine's real ones.
    let agent_accounts = match crate::device_settings::dev_agent_status() {
        Some(demo) => demo.accounts_json(),
        None => report.and_then(|report| {
            let accounts = report.agent_accounts(&coding::agent_accounts::now_iso());
            (!accounts.is_empty())
                .then(|| serde_json::to_value(&accounts).ok())
                .flatten()
        }),
    };
    // EXP-481: the local defaults ride as a first-ever SEED (server-side no-op
    // once the column is set); the device-sync beat reconciles the response
    // copy within one interval, so it is deliberately dropped here.
    let launch_defaults = serde_json::to_value(coding::defaults_wire(settings))
        .expect("defaults serialize cannot fail");
    // EXP-1196: the readiness block, always on register (once the doctor
    // probe has landed). NEW-78: its microphone row probes the OS, so it is
    // added on the background executor. #EXP-2868: so is the rest of it
    // (`refresh_device_advertisement` registers from the UI thread, and the
    // doctor reads the job queue under its lock).
    let doctor_input = report.map(|report| (settings.clone(), report.clone()));
    let models_dir = data_dir.to_path_buf();
    executor
        .spawn(async move {
            // #EXP-2248: the Models report, always on register.
            let models = serde_json::to_value(etalk_engine::device_models::report(&models_dir)).ok();
            let doctor = doctor_input.map(|(settings, report)| coding::device_doctor::current(&settings, &models_dir, &report));
            let doctor = doctor.and_then(|mut doctor| {
                crate::device_readiness::add_voice_rows(&mut doctor, voice);
                serde_json::to_value(doctor).ok()
            });
            let launch = !launch_registered().contains(&account_id);
            let result = api::devices::register(
                &trpc,
                &api::devices::RegisterDevice {
                    device_id: &device_id,
                    label: &device_label,
                    kind: "desktop",
                    platform: Some(std::env::consts::OS),
                    agents: &agents,
                    unauthed_agents: &unauthed_agents,
                    acp_agents: Some(&acp_agents),
                    caps: &caps,
                    launch_defaults: Some(&launch_defaults),
                    agent_accounts: agent_accounts.as_ref(),
                    version: Some(domain::client_version::current_version()),
                    doctor: doctor.as_ref(),
                    models: models.as_ref(),
                    launch,
                    // FEED-154: a desktop row is never shareable, so it
                    // proves no machine key.
                    key: None,
                },
            );
            match result {
                Ok(result) if result.removed => {
                    log::info!("[steer] this machine was removed in Exponential; it stays removed until the app restarts");
                }
                Ok(_) => {
                    launch_registered().insert(account_id);
                    // #EXP-1983: the row exists now; an eNet install refused
                    // `Unknown device` before it registers at once.
                    if let Some(node) = enet_node {
                        node.device_registered();
                    }
                }
                Err(_) => {}
            }
        })
        .detach();
}

/// EXP-746 — the account facts the engine needs off the app state.
///
/// REV2-17: the account's `expu_` personal key. It is the redactor's
/// exact-match secret (a codex session carries it in the spawn env, never
/// in a worktree file) AND the bearer the engine puts on the agent's MCP
/// wiring. The store always holds the current one — the launcher's
/// `ensure_personal_key` reads-or-mints it there before any spawn.
pub(crate) fn personal_key(cx: &App) -> Option<String> {
    cx.try_global::<AuthContext>()
        .map(|auth| auth.data_dir.clone())
        .zip(queries::login_account(cx))
        .and_then(|(data_dir, account)| {
            api::token_store::TokenStore::new(data_dir).get(
                &account.id,
                api::token_store::SecretKind::PersonalApiKey,
            )
        })
}

/// EXP-444/EXP-432: a relay start whose requester is NOT the signed-in
/// account runs on a SHARED host — the login affordances stay suppressed for
/// it. `None` (a local or own start) is never foreign.
pub(crate) fn foreign_host(started_by_id: Option<&str>, cx: &App) -> bool {
    started_by_id.is_some_and(|requester| {
        queries::login_account(cx)
            .map(|account| account.user_id)
            .as_deref()
            != Some(requester)
    })
}

/// Drop `session_id`'s §8.8 own-row kill watch. Idempotent (an unwatched id
/// is a no-op), and deliberately separate from [`detach_publisher`]: an ACP
/// run has no publisher entry here at all (D14 — the engine owns its
/// publisher), but it still needs the watch dropped before its own `ended`
/// flip syncs back, or that flip reads as a remote kill (EXP-283).
pub(crate) fn unwatch_kill(session_id: &str, cx: &mut App) {
    if let Some(kill_watch) = cx.try_global::<KillWatchGlobal>().map(|g| g.0.clone()) {
        kill_watch.update(cx, |watch, _| watch.unwatch(session_id));
    }
}

/// EXP-746 — register the §8.8 kill watch for an ACP run and hand the engine
/// the receiving half.
///
/// The engine is gpui-free and runs on its own thread, so it can neither
/// register the watch (`KillWatch::watch` needs a `Context`) nor unwatch it
/// (`&mut App`). The host therefore registers HERE, with its own `cx`, BEFORE
/// `engine::start` — no edge can be missed between the row being created and
/// the first frame — and hands over a plain channel. `unwatch` marshals back
/// to the foreground through the same [`flume`] recipe every other steer
/// callback uses; the engine drops the feed FIRST in its end sequence, so the
/// run's own `ended` flip cannot bounce back at it (EXP-283).
///
/// EXP-1294: an ended row is always a stop-now — the row carries no
/// close-out any more.
pub(crate) fn register_kill_feed(session_id: &str, cx: &mut App) -> engine::KillFeed {
    let (kill_tx, kill_rx) = flume::unbounded::<engine::KillReason>();
    let (unwatch_tx, unwatch_rx) = flume::bounded::<()>(1);
    if let Some(kill_watch) = cx.try_global::<KillWatchGlobal>().map(|g| g.0.clone()) {
        let own_device_id = queries::own_device_id(cx);
        kill_watch.update(cx, |watch, cx| {
            watch.watch(
                session_id.to_string(),
                Some(own_device_id),
                Box::new(move |_facts| {
                    let _ = kill_tx.send(engine::KillReason::Now);
                }),
                cx,
            );
        });
    }
    let watched = session_id.to_string();
    cx.spawn(async move |cx| {
        if unwatch_rx.recv_async().await.is_err() {
            return;
        }
        let _ = cx.update(|cx| unwatch_kill(&watched, cx));
    })
    .detach();
    engine::KillFeed {
        rx: kill_rx,
        unwatch: Some(Box::new(move || {
            let _ = unwatch_tx.send(());
        })),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// #AOS-1: on eDE the app is a viewer: neither the sign-in's control
    /// channel nor a doctor refresh reaches presence or a register; a device
    /// passes the same gate (no runtime here, so it stops right after).
    #[gpui::test]
    fn a_viewer_starts_no_presence_and_registers_nothing(cx: &mut gpui::TestAppContext) {
        use crate::ede_component::Role;
        let account = api::Account {
            id: "acct".into(),
            instance_url: "https://exponential.invalid".into(),
            user_id: "u1".into(),
            email: "u1@example.invalid".into(),
            name: None,
            is_admin: false,
            onboarding_completed_at: None,
        };
        cx.update(|cx| {
            let _ = passed_device_side();
            start_control_channel_as(Role::Viewer, &account, cx);
            refresh_device_advertisement_as(Role::Viewer, cx);
            assert_eq!(passed_device_side(), Vec::<&str>::new(), "a viewer passes no device path");
            assert!(ControlChannels::global_ref(cx).is_none_or(|channels| channels.read(cx).by_account.is_empty()), "no channel dialed");
            start_control_channel_as(Role::Device, &account, cx);
            refresh_device_advertisement_as(Role::Device, cx);
            assert_eq!(passed_device_side(), vec!["control channel", "advertisement"], "a device passes both");
        });
    }

    /// #EXP-1941: `call-seal` follows the key holder, and the caps are part
    /// of what a refresh compares: the holder starts beside the control
    /// channel (a race a first sign-in loses) and a register that carries
    /// the cap follows; the holder goes, and the cap leaves the row.
    #[test]
    fn the_call_seal_cap_follows_the_key_holder_and_registers() {
        let advertisement = coding::AgentAdvertisement::default();
        let (without, with) = (device_caps_with(&advertisement, false), device_caps_with(&advertisement, true));
        assert!(with.contains(&"call-seal".to_string()) && !without.contains(&"call-seal".to_string()));
        assert_eq!(with.len(), without.len() + 1);
        let same = Some(&advertisement);
        assert!(!refresh_due(same, &advertisement, Some(&without), &without), "nothing changed");
        assert!(refresh_due(same, &advertisement, Some(&without), &with), "the holder came: register again");
        assert!(refresh_due(same, &advertisement, Some(&with), &without), "the holder went: the cap leaves the row");
        assert!(!refresh_due(same, &advertisement, None, &with), "no register yet: the channel's start carries them");
        assert!(refresh_due(None, &advertisement, Some(&with), &with), "a changed advertisement, as before");
    }

    /// #EXP-2304: a runner that runs CI jobs here also runs eCode's git jobs
    /// (a hosted repository's CI plan and merge train need both); where the
    /// sandbox cannot hide the app's data, neither.
    #[test]
    fn the_runner_serves_ecode_jobs_wherever_it_serves_ci_jobs() {
        let caps = device_caps_with(&coding::AgentAdvertisement::default(), false);
        let ci = caps.contains(&ci_runner::CI_RUNNER_CAP.to_string());
        let ecode = caps.contains(&ci_runner::ECODE_JOBS_CAP.to_string());
        assert_eq!(ci, ecode, "{caps:?}");
        assert_eq!(ci, crate::ci_runner_host::available());
    }
}
