//! #LOGS-2: errors, performance and lag diagnostics for the desktop IDE and
//! the `exponential` CLI daemon, sent to the team's GlitchTip THROUGH the
//! server the app is connected to (`POST <server>/api/monitoring`).
//!
//! Off unless the server says on (`GET /api/monitoring/config`, cached in
//! `{data_dir}/diagnostics.json`) AND the person's "Send diagnostics"
//! switch is on (`EXP_DIAGNOSTICS=0` opts a process out). `EXP_SENTRY_DSN`
//! overrides the server's DSN for local testing; the envelopes still go to
//! the tunnel. Errors are always sent, transactions at
//! `SENTRY_TRACES_SAMPLE_RATE` (default 0.1). The user is the pseudonymous
//! Exponential user id, nothing else ([`scrub`]).
//!
//! `EXP_FRAME_STATS=1` turns on the lag instrumentation ([`lag`]) with a
//! stderr summary, with or without Sentry.
//!
//! Native crashes (#ERR-12, [`crash_monitor`]): with `Setup::native_crashes`
//! and the person's consent, a monitor process writes a report of every
//! signal/abort/SEH crash; the next launch sends it once its client is up
//! (or deletes it unsent when diagnostics are off).
//!
//! Rust panics (#ERR-18, [`keep_panic`]): the panic hook sends the event
//! in-process, but only within a bounded flush and through a tunnel that can
//! answer 5xx; so the event is also written beside the native crashes and
//! deleted once the tunnel answered 2xx for it, else the next launch sends
//! it. #ERR-29: the hook is ours ([`install_panic_hook`]) and sends through
//! the MAIN hub, whatever thread panicked.
//!
//! Stalls (#EXP-2091, [`stall`]): the main thread or the device heartbeat
//! silent for two minutes = the thread stacks in `crashes/stall-*.txt`,
//! written by a watchdog that uses neither the logger nor Sentry (both may
//! be what is stuck). The next start names the file in the log, and its
//! event waits beside the panics for the next client ([`watch_stalls`]).
//!
//! Never a dependency of `crates/eagent` or the Engine runner.

pub mod config;
pub mod lag;
pub mod native_stack;
pub mod probe;
pub mod scrub;
mod transport;

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, Once, OnceLock};
use std::time::Duration;

/// #EXP-2091: the watched loops call `stall::beat`.
pub use stall_watch as stall;
pub use transport::HttpClient;

use config::RemoteConfig;

/// Which binary reports.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Product {
    Desktop,
    Cli,
}

impl Product {
    fn release_name(self) -> &'static str {
        match self {
            Product::Desktop => "exponential-desktop",
            Product::Cli => "exponential-cli",
        }
    }

    /// The `platform` the config endpoint takes.
    pub fn platform(self) -> &'static str {
        match self {
            Product::Desktop => "desktop",
            Product::Cli => "cli",
        }
    }
}

pub struct Setup {
    pub product: Product,
    pub version: String,
    pub data_dir: PathBuf,
    pub http: HttpClient,
    /// Report native crashes (a monitor process per launch): the desktop
    /// app and the CLI daemon, not one-shot CLI commands.
    pub native_crashes: bool,
}

/// First thing in `main`: a crash-monitor process runs and exits here.
pub use crash_monitor::run_monitor_if_requested as run_crash_monitor_if_requested;

/// `{data_dir}/crashes`: walked native crashes waiting for the next launch.
fn crashes_dir(data_dir: &std::path::Path) -> PathBuf {
    data_dir.join("crashes")
}

/// The person's consent to native crash reports: the "Send diagnostics"
/// switch, unless `EXP_DIAGNOSTICS=0` opts the process out.
fn crash_consent(data_dir: &std::path::Path) -> bool {
    config::load(data_dir).send_diagnostics && !config::env_opt_out()
}

/// #ERR-29: a helper process of this binary (the speech worker, where the
/// voice model's native code runs) reports its native crashes like the
/// binary does: a monitor of its own writes them to the host's
/// `{data_dir}/crashes` with the binary's release and `component`, and the
/// host's next client sends them. Nothing without the person's consent.
pub fn watch_helper_crashes(product: Product, version: &str, data_dir: &std::path::Path, component: &str) {
    if crash_consent(data_dir) {
        crash_monitor::install(crash_monitor::Setup {
            dir: crashes_dir(data_dir),
            release: format!("{}@{version}", product.release_name()),
            component: component.to_string(),
        });
    }
}

struct State {
    product: Product,
    version: String,
    data_dir: PathBuf,
    http: HttpClient,
    /// The server connected to and the config the client was built from.
    server: Option<String>,
    built_from: Option<(String, RemoteConfig)>,
    user_id: Option<String>,
}

static STATE: OnceLock<Mutex<State>> = OnceLock::new();
static SENTRY_ON: AtomicBool = AtomicBool::new(false);
/// A `log` record being forwarded (a send that logs must not recurse).
static FORWARDING: AtomicBool = AtomicBool::new(false);
/// #ERR-18: where a panic's event waits (set while a client is up) and the
/// events this process kept.
static PANIC_DIR: Mutex<Option<PathBuf>> = Mutex::new(None);
static KEPT_PANICS: Mutex<Vec<(sentry::types::Uuid, PathBuf)>> = Mutex::new(Vec::new());
static PANIC_HOOK: Once = Once::new();
/// How long a panicking process waits, after sentry's own flush, for the
/// tunnel to take its event before leaving it for the next launch.
const PANIC_DELIVERY_WAIT: Duration = Duration::from_secs(3);

fn set_panic_dir(dir: Option<PathBuf>) {
    *PANIC_DIR.lock().unwrap_or_else(|e| e.into_inner()) = dir;
}

fn is_panic(event: &sentry::protocol::Event<'_>) -> bool {
    event.exception.values.iter().any(|e| e.mechanism.as_ref().is_some_and(|m| m.ty == "panic"))
}

/// `before_send`: a panic's event, captured while the thread unwinds (the
/// next launch resending it is not), is written to the crash directory
/// first. Runs inside the panic hook: no locks it could wait on, no panics.
fn keep_panic(event: &sentry::protocol::Event<'_>) {
    if !std::thread::panicking() || !is_panic(event) {
        return;
    }
    let Some(dir) = PANIC_DIR.try_lock().ok().and_then(|dir| dir.clone()) else { return };
    if let Ok(path) = crash_monitor::write_panic(&dir, event) {
        if let Ok(mut kept) = KEPT_PANICS.try_lock() {
            kept.push((event.event_id, path));
        }
    }
}

/// After the panic hook's capture and flush: delete each kept event
/// the tunnel took; a panic the tunnel never took stays for the next launch.
fn settle_kept_panics(wait: Duration) {
    let Ok(mut kept) = KEPT_PANICS.try_lock() else { return };
    let ids: Vec<_> = kept.iter().map(|(id, _)| *id).collect();
    if ids.is_empty() {
        return;
    }
    transport::wait_delivered(&ids, wait);
    kept.retain(|(id, path)| {
        let sent = transport::delivered(id);
        if sent {
            let _ = std::fs::remove_file(path);
        }
        !sent
    });
}

/// #ERR-29: the panic hook, in place of sentry's panic integration (left
/// out of every client): sentry's sends through the panicking thread's own
/// hub, a snapshot of the main hub taken when that thread first touched
/// sentry, so after a client rebuild (the "Send diagnostics" switch, a new
/// server config) the panics of every thread that had touched it went to
/// the closed client, nowhere. This one sends through the main hub (the
/// live client, the person's id, the newest breadcrumbs) and flushes
/// (sentry's bound), runs the previous hook (the log file's panic line),
/// then settles the kept event. Once per process.
fn install_panic_hook() {
    PANIC_HOOK.call_once(|| {
        let previous = std::panic::take_hook();
        let integration = sentry::integrations::panic::PanicIntegration::new();
        std::panic::set_hook(Box::new(move |info| {
            let hub = sentry::Hub::main();
            let client = hub.client().filter(|client| sentry_enabled() && client.is_enabled());
            if let Some(client) = &client {
                crash_monitor::panics::note(info);
                hub.capture_event(integration.event_from_panic_info(info));
                client.flush(None);
            }
            previous(info);
            if client.is_some() {
                settle_kept_panics(PANIC_DELIVERY_WAIT);
            }
        }));
    });
}

fn state() -> Option<std::sync::MutexGuard<'static, State>> {
    STATE.get().map(|state| state.lock().unwrap_or_else(|e| e.into_inner()))
}

pub(crate) fn sentry_enabled() -> bool {
    SENTRY_ON.load(Ordering::Relaxed)
}

/// `EXP_FRAME_STATS=1`.
pub fn frame_stats_requested() -> bool {
    std::env::var("EXP_FRAME_STATS").is_ok_and(|value| value == "1" || value.eq_ignore_ascii_case("true"))
}

/// Once, first thing in `main`, on the thread that runs the UI: installs
/// the `tracing` subscriber (only when something listens) and starts the
/// client from the cached config, so early panics are caught before any
/// network.
pub fn init(setup: Setup) {
    // The main thread owns the process hub: a client bound later (the
    // config arrived, the switch came back on) reaches it.
    let _ = sentry::Hub::main();
    let frame_stats = frame_stats_requested();
    let file = config::load(&setup.data_dir);
    let server = file.last_server.clone();
    if setup.native_crashes && crash_consent(&setup.data_dir) {
        crash_monitor::install(crash_monitor::Setup {
            dir: crashes_dir(&setup.data_dir),
            release: format!("{}@{}", setup.product.release_name(), setup.version),
            component: setup.product.platform().to_string(),
        });
    }
    let _ = STATE.set(Mutex::new(State {
        product: setup.product,
        version: setup.version,
        data_dir: setup.data_dir,
        http: setup.http,
        server: server.clone(),
        built_from: None,
        user_id: None,
    }));
    install_subscriber(frame_stats);
    if frame_stats {
        lag::activate(true);
    }
    if let Some(server) = server {
        let cached = file.servers.get(&server).cloned();
        apply(cached.unwrap_or_default());
    }
}

/// Global `tracing` subscriber: the lag layer (it ignores every thread but
/// the UI thread) and Sentry's span + breadcrumb + error layer, both over
/// our own crates only. Both filters start OFF unless something listens
/// (`EXP_FRAME_STATS`): a process that ships nothing pays one relaxed load
/// per span callsite. [`set_levels`] opens them when a client comes up.
fn install_subscriber(frame_stats: bool) {
    use tracing_subscriber::filter::LevelFilter;
    use tracing_subscriber::layer::SubscriberExt as _;
    use tracing_subscriber::{reload, Layer as _};

    // #EXP-2653: debug builds always read the main thread's spans, so a
    // slow wait logs its name in development too.
    let lag_level = if frame_stats || cfg!(debug_assertions) { LevelFilter::TRACE } else { LevelFilter::OFF };
    let (lag_filter, lag_handle) = reload::Layer::new(our_targets(lag_level));
    let (sentry_filter, sentry_handle) = reload::Layer::new(our_targets(LevelFilter::OFF));
    use sentry::integrations::tracing::{BreadcrumbLayer, ErrorLayer, SpanLayer};
    let sentry_layer = SpanLayer::new()
        .and_then(BreadcrumbLayer::new())
        .and_then(ErrorLayer::new())
        .with_filter(sentry_filter);
    let subscriber = tracing_subscriber::registry()
        .with(lag::MainThreadLayer.with_filter(lag_filter))
        .with(sentry_layer);
    if tracing::subscriber::set_global_default(subscriber).is_ok() {
        let _ = LEVELS.set(Box::new(move |lag, sentry| {
            let _ = lag_handle.reload(our_targets(lag));
            let _ = sentry_handle.reload(our_targets(sentry));
        }));
    }
}

type SetLevels = Box<dyn Fn(tracing_subscriber::filter::LevelFilter, tracing_subscriber::filter::LevelFilter) + Send + Sync>;
static LEVELS: OnceLock<SetLevels> = OnceLock::new();

/// Open (or close) the two filters: Sentry's at INFO, the lag layer's at
/// TRACE whenever the lag data is wanted (stderr or Sentry).
fn set_levels(sentry_on: bool) {
    use tracing_subscriber::filter::LevelFilter;
    if let Some(set) = LEVELS.get() {
        let lag = if sentry_on || frame_stats_requested() || cfg!(debug_assertions) { LevelFilter::TRACE } else { LevelFilter::OFF };
        set(lag, if sentry_on { LevelFilter::INFO } else { LevelFilter::OFF });
    }
}

fn our_targets(level: tracing_subscriber::filter::LevelFilter) -> tracing_subscriber::filter::Targets {
    OUR_TARGETS.iter().fold(tracing_subscriber::filter::Targets::new(), |targets, target| targets.with_target(*target, level))
}

/// The crates whose spans and events we read (module-path prefixes).
pub(crate) const OUR_TARGETS: &[&str] = &[
    "app", "exp_cli", "exp_desktop", "ui", "sync", "api", "coding", "steer", "engine", "eengine", "eengine_ffi", "eengine_desktop",
    "gpui_markdown_editor", "uicore_docs", "uicore_gpui", "uicore_data", "eui_gpui", "eui_core", "terminal", "observability",
];

/// The app (or daemon) is now talking to `server` as `user_id`: fetch the
/// server's monitoring config on a background thread, cache it and
/// (re)start the client when it changed.
pub fn connect(server: &str, user_id: Option<&str>) {
    let server = config::normalize_server(server);
    let (platform, data_dir, http) = {
        let Some(mut state) = state() else { return };
        state.server = Some(server.clone());
        state.user_id = user_id.map(str::to_string);
        (state.product.platform(), state.data_dir.clone(), state.http)
    };
    apply_user();
    // Init from the cache first (a server switch, a first launch with a
    // cache); the next launch starts from this server's cache.
    let file = config::load(&data_dir);
    if file.last_server.as_deref() != Some(server.as_str()) {
        config::update(&data_dir, |file| file.last_server = Some(server.clone()));
    }
    let cached = file.servers.get(&server).cloned();
    apply(cached.unwrap_or_default());
    std::thread::Builder::new()
        .name("exp-diagnostics-config".into())
        .spawn(move || {
            let url = config::config_url(&server, platform);
            let Some(client) = http() else { return };
            let answer = client
                .get(&url)
                .timeout(Duration::from_secs(15))
                .send()
                .ok()
                .filter(|response| response.status().is_success())
                .and_then(|response| response.text().ok())
                .and_then(|body| serde_json::from_str::<RemoteConfig>(&body).ok());
            let Some(answer) = answer else { return };
            config::update(&data_dir, |file| {
                file.last_server = Some(server.clone());
                file.servers.insert(server.clone(), answer.clone());
            });
            let current = state().and_then(|state| state.server.clone());
            if current.as_deref() == Some(server.as_str()) {
                apply(answer);
            }
        })
        .ok();
}

/// The "Send diagnostics" switch.
pub fn diagnostics_enabled() -> bool {
    match state() {
        Some(state) => config::load(&state.data_dir).send_diagnostics,
        None => true,
    }
}

/// Flip the switch: persisted locally, and the client starts or closes now.
pub fn set_diagnostics_enabled(enabled: bool) {
    let Some(data_dir) = state().map(|state| state.data_dir.clone()) else { return };
    config::update(&data_dir, |file| file.send_diagnostics = enabled);
    reapply();
}

fn reapply() {
    let Some((data_dir, server)) = state().map(|state| (state.data_dir.clone(), state.server.clone())) else { return };
    let Some(server) = server else { return };
    let cached = config::load(&data_dir).servers.get(&server).cloned().unwrap_or_default();
    // Force a rebuild: the switch changed, not the config.
    if let Some(mut state) = state() {
        state.built_from = None;
    }
    apply(cached);
}

/// Start, rebuild or close the client for `remote` from the current server.
fn apply(remote: RemoteConfig) {
    let Some(mut state) = state() else { return };
    let Some(server) = state.server.clone() else { return };
    let consent = config::load(&state.data_dir).send_diagnostics && !config::env_opt_out();
    let dsn_override = std::env::var("EXP_SENTRY_DSN").ok().filter(|dsn| !dsn.trim().is_empty());
    let dsn = dsn_override.or_else(|| remote.enabled.then(|| remote.dsn.clone()).flatten());
    let wanted = match (consent, dsn) {
        (true, Some(dsn)) => Some(RemoteConfig { dsn: Some(dsn), ..remote }),
        _ => None,
    };
    if !consent {
        // Off: a crash report is never sent later either.
        crash_monitor::discard_pending(&crashes_dir(&state.data_dir));
    }
    let key = wanted.clone().map(|config| (server.clone(), config));
    if state.built_from == key && (key.is_some() == sentry_enabled()) {
        return;
    }
    state.built_from = key;
    let hub = sentry::Hub::main();
    if let Some(client) = hub.client() {
        SENTRY_ON.store(false, Ordering::Relaxed);
        set_panic_dir(None);
        hub.bind_client(None);
        set_levels(false);
        close_off_thread(client);
    }
    let Some(config) = wanted else { return };
    let Ok(dsn) = config.dsn.as_deref().unwrap_or_default().parse::<sentry::types::Dsn>() else {
        log::warn!(target: "observability", "diagnostics: the configured DSN does not parse; staying off");
        return;
    };
    let environment = std::env::var("SENTRY_ENVIRONMENT")
        .ok()
        .or(config.environment.clone())
        .unwrap_or_else(|| config::derive_environment(Some(&server)).to_string());
    let mut options = sentry::ClientOptions::new();
    options.dsn = Some(dsn);
    options.release = Some(format!("{}@{}", state.product.release_name(), state.version).into());
    options.environment = Some(environment.into());
    options.event_sampling_strategy = sentry::EventSamplingStrategy::FixedRate(1.0);
    options.traces_sampling_strategy = sentry::TracesSamplingStrategy::FixedRate(config::traces_sample_rate(config.traces_sample_rate));
    options.send_default_pii = false;
    options.server_name = None;
    options.max_breadcrumbs = 100;
    options.before_send = Some(Arc::new(|mut event| {
        // #AOS-5: first, before anything keeps or sends it.
        crash_monitor::panics::wordless(&mut event);
        let event = scrub::scrub_event(event);
        keep_panic(&event);
        Some(event)
    }));
    options.before_breadcrumb = Some(Arc::new(|breadcrumb| Some(scrub::scrub_breadcrumb(breadcrumb))));
    options.before_send_log = Some(Arc::new(|log| Some(scrub::scrub_log(log))));
    options.transport = Some(transport::TunnelTransport::factory(config::tunnel_url(&server), state.http));
    let mut options = sentry::apply_defaults(options);
    options.server_name = None;
    // #ERR-29: panics are [`install_panic_hook`]'s, through the main hub.
    options.integrations.retain(|integration| integration.name() != "panic");
    let client = Arc::new(sentry::Client::from(options));
    install_panic_hook();
    hub.bind_client(Some(client));
    SENTRY_ON.store(true, Ordering::Relaxed);
    let crashes = crashes_dir(&state.data_dir);
    set_panic_dir(Some(crashes.clone()));
    drop(state);
    apply_user();
    // #ERR-12 / #ERR-18: the last launches' native crashes and panics,
    // each with its own release; deleted once the tunnel took every one
    // (a 2xx), off the UI thread.
    let _ = std::thread::Builder::new().name("exp-crash-reports".into()).spawn(move || {
        let hub = sentry::Hub::main();
        let ids = std::cell::RefCell::new(Vec::new());
        let sent = crash_monitor::send_pending(
            &crashes,
            |event| {
                ids.borrow_mut().push(hub.capture_event(event));
            },
            || {
                hub.client().is_some_and(|client| client.flush(Some(Duration::from_secs(10))))
                    && transport::wait_delivered(&ids.borrow(), Duration::from_secs(5))
            },
        );
        if sent > 0 {
            log::info!(target: "observability", "diagnostics: sent {sent} crash report(s)");
        }
    });
    // The lag data feeds Sentry's hang and long-frame transactions too.
    set_levels(true);
    lag::activate(frame_stats_requested());
}

/// #EXP-2653: a replaced client flushes what it queued (up to 2 s) on a
/// thread of its own, never under the state lock nor on the caller's
/// thread (the UI's, on an account change).
fn close_off_thread(client: Arc<sentry::Client>) {
    let spawned = std::thread::Builder::new().name("exp-diagnostics-close".into()).spawn({
        let client = Arc::clone(&client);
        move || {
            client.close(Some(Duration::from_secs(2)));
        }
    });
    if spawned.is_err() {
        client.close(Some(Duration::from_secs(2)));
    }
}

/// How much of a stall's sample its event carries (the file has all of it).
const STALL_EVENT_SAMPLE: usize = 48 * 1024;

/// #EXP-2091: once, after [`init`], in the process whose loops beat (the
/// desktop app): the last run's stall files are named in the log, then the
/// stall watchdog starts on a thread of its own.
pub fn watch_stalls() {
    let Some((data_dir, release)) = state().map(|state| (state.data_dir.clone(), format!("{}@{}", state.product.release_name(), state.version))) else { return };
    let crashes = crashes_dir(&data_dir);
    report_stalls(&crashes);
    // The environment is read here: the watchdog thread never takes its lock.
    let opted_out = config::env_opt_out();
    let home = home();
    let watch = stall::Watch::new(crashes, release, stall::SystemClock::new(), stall::PlatformSampler, stall::beats())
        .on_stall(Box::new(move |report| keep_stall_event(&data_dir, opted_out, home.as_deref(), report)));
    let _ = std::thread::Builder::new().name("exp-stall-watchdog".into()).spawn(move || watch.run());
}

/// The person's home directory, as a stall event shortens it to `~`. Not
/// `$HOME`: Windows has none.
pub fn home() -> Option<String> {
    dirs::home_dir().and_then(|home| home.into_os_string().into_string().ok()).filter(|home| home.len() > 1)
}

/// The next start's log line for every stall file no start reported yet;
/// how many.
pub fn report_stalls(crashes: &std::path::Path) -> usize {
    let reports = stall::take_unreported(crashes);
    for report in &reports {
        log::warn!(
            target: "observability",
            "{} stalled at {} UTC ({}): its thread stacks are in {}",
            report.release,
            report.at_utc,
            report.stalled,
            report.path.display()
        );
    }
    reports.len()
}

/// The stall as an event waiting in the crash directory, like a panic the
/// tunnel did not take: the next client sends it and deletes it once
/// delivered ([`crash_monitor::send_pending`]), or discards it unsent when
/// diagnostics are off. Runs on the stall watchdog: no logger, no Sentry
/// hub, no lock; the consent is read from its file. `home` (the person's
/// home directory, its name is theirs) reads `~` in the event.
pub fn keep_stall_event(data_dir: &std::path::Path, opted_out: bool, home: Option<&str>, report: &stall::Report) {
    if opted_out || !config::load(data_dir).send_diagnostics {
        return;
    }
    let mut event = sentry::protocol::Event {
        level: sentry::Level::Error,
        message: Some(format!("Stalled: {}", report.stalled)),
        logger: Some("stall".into()),
        release: Some(report.release.clone().into()),
        timestamp: std::time::UNIX_EPOCH + Duration::from_secs(report.at),
        // One issue per set of stalled sources, whatever the seconds.
        fingerprint: vec!["stall".into(), report.stalled.split(", ").map(|part| part.trim_end_matches(|c: char| c.is_ascii_digit() || c == ' ' || c == 's')).collect::<Vec<_>>().join("+").into()].into(),
        ..Default::default()
    };
    event.extra.insert("file".into(), report.path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default().into());
    let sample = report.sample(STALL_EVENT_SAMPLE);
    event.extra.insert("sample".into(), home.map_or(sample.clone(), |home| sample.replace(home, "~")).into());
    let _ = crash_monitor::write_panic(&crashes_dir(data_dir), &event);
}

fn apply_user() {
    let user_id = state().and_then(|state| state.user_id.clone());
    sentry::Hub::main().configure_scope(|scope| {
        scope.set_user(user_id.map(|id| sentry::User { id: Some(id), ..Default::default() }));
    });
}

/// `coding::logging::install_panic_hook`'s line.
const PANIC_TARGET: &str = "coding::panic";

/// `coding::logging`'s tap: every `log` record the file logger writes.
/// Errors become events, warnings and infos breadcrumbs.
pub fn log_tap(record: &log::Record) {
    if !sentry_enabled() || record.level() > log::Level::Info {
        return;
    }
    if FORWARDING.swap(true, Ordering::Acquire) {
        return;
    }
    // #AOS-5: the log file's panic line quotes the panic (`crash_monitor::panics`);
    // where it happened is in its own event.
    let message = if record.target() == PANIC_TARGET { "a panic".to_string() } else { record.args().to_string() };
    let hub = sentry::Hub::main();
    if record.level() == log::Level::Error && record.target() != PANIC_TARGET {
        hub.capture_event(sentry::protocol::Event {
            level: sentry::Level::Error,
            logger: Some(record.target().to_string()),
            message: Some(message),
            ..Default::default()
        });
    } else {
        hub.add_breadcrumb(sentry::Breadcrumb {
            category: Some(record.target().to_string()),
            level: match record.level() {
                log::Level::Error => sentry::Level::Error,
                log::Level::Warn => sentry::Level::Warning,
                _ => sentry::Level::Info,
            },
            message: Some(message),
            ..Default::default()
        });
    }
    FORWARDING.store(false, Ordering::Release);
}

/// Before exit: what is queued gets out (bounded).
pub fn flush() {
    if let Some(client) = sentry::Hub::main().client() {
        client.flush(Some(Duration::from_secs(2)));
    }
}
