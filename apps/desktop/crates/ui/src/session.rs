//! Session wiring between the `api` auth layer and the `sync` store
//! (masterplan-v3 §5.7/§5.10) — the glue the login surface, the app-shell
//! bootstrap, and the sign-out action all share.
//!
//! The [`AuthContext`] global carries the process-wide auth handles (the
//! `AuthStore`, one blocking `AuthClient`, the data dir). It is installed by
//! the app shell at bootstrap, before any window opens.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use gpui::{App, Global};
use sync::{SessionPhase, Store};

use crate::coding_flow::CodingHub;

/// Process-wide auth handles. Cheap to clone (Arcs + a path).
#[derive(Clone)]
pub struct AuthContext {
    /// The signed-in account set + session tokens (0600 file store).
    pub auth: Arc<api::AuthStore>,
    /// Blocking Better Auth client — drive it from a background task, never
    /// on the foreground.
    pub client: Arc<api::AuthClient>,
    /// `{data_dir}` of §5.4 — `accounts.json`, per-account sync DBs, token
    /// file fallback.
    pub data_dir: PathBuf,
}

impl Global for AuthContext {}

impl AuthContext {
    pub fn global(cx: &App) -> &AuthContext {
        cx.global::<AuthContext>()
    }
}

/// Build the EXP-104 upgrade-required hook the sync manager invokes on an HTTP
/// 426 (a stale build). The sync layer calls it from a shape thread, so — like
/// the auth layer's `unauthorized_handler_fn` — it must be `Send + Sync`;
/// unlike that handler, it has to reach a gpui global (`UpdateState`), which is
/// foreground-only. It bridges the gap with a flume channel drained on ONE
/// foreground task (the same pattern as the sync `ShapeDelta` drain), where it
/// flips the app into the blocking "Update required" state.
///
/// Call once at bootstrap (before `Store::open`), with the returned hook passed
/// into it.
pub fn upgrade_required_handler(cx: &mut App) -> sync::UpgradeRequiredFn {
    let (tx, rx) = flume::unbounded::<()>();
    cx.spawn(async move |cx| {
        while rx.recv_async().await.is_ok() {
            let _ = cx.update(|cx| crate::update::UpdateState::set_blocked(cx));
        }
    })
    .detach();
    Arc::new(move || {
        let _ = tx.send(());
    })
}

/// EXP-757: the startup pass of [`coding::scratch::sweep`], off the
/// foreground. The keep set is what THIS process has live plus what the
/// shared session registry attributes to a live sibling (the CLI daemon on
/// the same machine — REV-20, one data dir).
///
/// EXP-1487: plus every session that is idle, not over: one the registry
/// still names (whatever process recorded it: a left-behind run is re-claimed
/// AFTER this pass, "idle, waiting for its next message") and every synced
/// row on this device that has not ended. An idle chat's scratch dir, run
/// record and journal ARE its transcript and its resume; purging them left
/// the view on "The agent is starting" forever.
///
/// #EXP-2653: the EXP-229 reconcile runs first on the same background
/// thread (a file plus a pid probe per entry, `tasklist` on Windows): the
/// sessions it hands to the re-claim are in the keep set before the sweep.
fn reconcile_and_sweep(account: &api::Account, cx: &mut App) {
    let registry_dir = AuthContext::global(cx).data_dir.clone();
    let account_id = account.id.clone();
    let data_dir = crate::coding_flow::coding_data_dir(cx);
    let mut live: Vec<String> = crate::session_registry::live_local_ids(cx);
    let local = live.clone();
    let device_id = crate::queries::own_device_id(cx);
    if let Some(store) = Store::try_global(cx) {
        live.extend(
            store
                .collections()
                .sessions
                .read(cx)
                .iter()
                .filter(|row| row.on_device(&device_id) && !row.is_ended())
                .map(|row| row.id.clone()),
        );
    }
    cx.background_executor()
        .spawn(async move {
            crate::session_registry::reconcile_stale_sessions(&registry_dir, &account_id, &local);
            live.extend(crate::session_registry::left_behind());
            // EXP-1794: every claude login onto the one conversation store
            // (whichever host starts first; spawns wait for its lock).
            coding::agent_profiles::migrate_claude_store(&data_dir);
            live.extend(crate::session_registry::live_ids(&data_dir));
            live.extend(crate::session_registry::recorded_ids(&data_dir));
            let report = coding::scratch::sweep(&data_dir, &live);
            // #EXP-1658: ended runs' team skills folders.
            let skills = coding::team_skills::sweep(&data_dir, &live);
            api::chat_files::sweep(&data_dir, &live);
            if skills > 0 {
                log::info!("skills sweep: removed {skills} folder(s)");
            }
            if !report.is_noop() {
                log::info!(
                    "scratch sweep: removed {} run dir(s), dropped {} trust entr(y/ies), kept {} live + {} young",
                    report.removed.len(),
                    report.trust_dropped,
                    report.kept_live,
                    report.kept_young
                );
            }
        })
        .detach();
}

fn sync_config(account: &api::Account, auth: &AuthContext) -> sync::AccountSyncConfig {
    sync::AccountSyncConfig {
        account_id: account.id.clone(),
        base_url: account.instance_url.clone(),
        db_path: api::account_db_path(&auth.data_dir, &account.id),
        token: auth.auth.token_provider_fn(&account.id),
        // The desktop syncs all 23 shapes; only the CLI daemon subsets.
        shapes: None,
    }
}

/// #EXP-2782: the store shows a Local desktop now: the login's sync runs on
/// and its work rows stay in memory beside it (the pickup, the ended sweep
/// and eNet's allowlist read them, `queries::login_rows`).
pub(crate) fn keep_login_beside(cx: &mut App) {
    let Some(login) = crate::queries::login_account(cx) else { return };
    let auth = AuthContext::global(cx).clone();
    let device_id = crate::queries::own_device_id(cx);
    let store = Store::global(cx).clone();
    if let Err(err) = store.keep_beside(sync_config(&login, &auth), &device_id, crate::session_pickup::MOVE_EVENTS, cx) {
        log::warn!("[exp-desktop] session: the login's rows beside the Local desktop: {err}");
    }
}

/// Start (or resume) syncing `account`: builds the [`sync::AccountSyncConfig`]
/// (per-account DB path + call-time token provider, §5.7) and flips the
/// session machine to `Synced` via [`Store::connect`]. Returns `false` (and
/// rolls the session back to `SignedOut`) when the local store cannot open.
pub fn connect_account(account: &api::Account, cx: &mut App) -> bool {
    let auth = AuthContext::global(cx).clone();
    let store = Store::global(cx).clone();
    let config = sync_config(account, &auth);
    // #EXP-2919: the app's role for this login, before its device side.
    let role = crate::ede_component::settle(account, &auth.data_dir);
    // The private folder for encrypted chats' files, off the main thread (it
    // can wait for the service).
    let accounts = Arc::clone(&auth.auth);
    let (played_dir, played_by) = (auth.data_dir.clone(), account.id.clone());
    cx.background_executor()
        .spawn(async move {
            accounts.settle_chat_files();
            api::chat_files::forget_played(&played_dir, &played_by);
        })
        .detach();
    // Sealed rows open from the first frame: the persisted tree keys are
    // in memory before the store hydrates its rows.
    crate::sealing::preload(account, &auth.data_dir);
    let trpc = api::TrpcClient::new(&account.instance_url, auth.auth.token_provider(&account.id));
    crate::sealed_files::start(&account.id, auth.data_dir.clone(), trpc);
    match store.connect(config, cx) {
        Ok(_) => {
            // #AOS-1: on eDE the computer's daemon is the device; the
            // component is a viewer install (`ede_component::Role`),
            // #EXP-2919: as the app is beside the computer's service.
            let device = role.is_device();
            if device {
                crate::session_pickup::install(cx);
            } else {
                crate::device_merge::start(account, cx);
                crate::talk_host::follow_voice_settings(account, cx);
            }
            // §08 device presence: dial the steer control socket for this
            // account (no-op when steer is disabled/unconfigured). A viewer
            // gets its eNet node from it and nothing of the device side.
            crate::steer_wiring::start_control_channel(account, cx);
            if device {
                // EXP-481: the device-state sync loop (heartbeat/work pull/
                // inventory reports) rides beside the control socket.
                crate::device_sync::start_device_sync(account, cx);
            }
            // EXP-1005: walled runs rotate to another account between turns.
            crate::account_rotation_host::start_account_rotation_host(cx);
            // EXP-229: end the sessions rows a crash / forced logout
            // stranded `running` — this is the single choke point every
            // sign-in path (warm start, dev inject, OAuth, login form) runs
            // through, so orphans heal on the next connect instead of
            // blocking "coding now" for the server sweep's 2h window.
            // EXP-757/764: reclaim the scratch dirs of the repo-less runs
            // nothing is running any more — crashes, older builds — and
            // their claude trust entries (#EXP-2138: never a run record or a
            // journal). Live runs, ours and a sibling
            // daemon's, are the keep set. Background: a dir walk plus a
            // `~/.claude.json` rewrite.
            if device {
                reconcile_and_sweep(account, cx);
            }
            // EXP-369: give the account a clock for its daily digest.
            claim_timezone(account, cx);
            // #EDE-105: the account's chat store opens and starts filling.
            crate::chat_store::start(&account.id, cx);
            // #EXP-2138: a deleted chat's leftovers on this machine go.
            crate::held_gone::start(account, cx);
            true
        }
        Err(err) => {
            eprintln!(
                "[exp-desktop] session: opening sync store for {} failed: {err}",
                account.id
            );
            store.abort_sign_in(cx);
            false
        }
    }
}

/// #EDE-231: the account whose device stays online while the login starts on
/// a Local desktop: the login's one account (#EDE-221), never a Local one.
pub(crate) fn beside_local(accounts: Vec<api::accounts::Account>) -> Option<api::accounts::Account> {
    accounts.into_iter().find(|a| !a.is_local())
}

/// EXP-369 best-effort timezone claim: stamp the OS zone on the account the
/// first time one is seen (`onlyIfUnset` — an explicit pick in settings, or
/// on the web, always wins). The daily digest's send hour is read in it, so
/// an account that never sets one would fall back to UTC. Fire-and-forget on
/// the background executor: failures (offline, a transport error) only
/// mean the next sign-in tries again.
fn claim_timezone(account: &api::Account, cx: &mut App) {
    // #EXP-1727: a Local desktop has no digest to send.
    if account.is_local() {
        return;
    }
    let timezone = match iana_time_zone::get_timezone() {
        Ok(timezone) => timezone,
        Err(err) => {
            log::warn!("[exp-desktop] session: no system timezone: {err}");
            return;
        }
    };
    let Some(auth) = cx.try_global::<AuthContext>() else {
        return;
    };
    let provider = auth.auth.token_provider(&account.id);
    let trpc = api::TrpcClient::new(&account.instance_url, provider);
    cx.background_executor()
        .spawn(async move {
            if let Err(err) = api::users::users_set_timezone(&trpc, &timezone, true) {
                log::warn!("[exp-desktop] session: timezone claim failed: {err}");
            }
        })
        .detach();
}

/// Sign the active (or auth-expired) account out: best-effort server-side
/// revocation on a background thread, local token deletion, pipeline stop,
/// collections cleared, session → `SignedOut` (§5.10 — the SQLite DB stays on
/// disk for offline resume).
///
/// EXP-229: the same background task first ENDS every sessions row
/// this process launched — sign-out used to strand them `running` (ghost
/// "coding now" on every client) until the server's 2h sweep. Ordering is
/// load-bearing: the ends must precede the revocation, and both use a
/// SNAPSHOTTED token (`StaticToken`) — the provider-backed client would race
/// the foreground's `auth.auth.sign_out` token deletion below. Failed ends
/// just leave their registry entries for the next sign-in's reconcile.
/// (Local claude children survive sign-out unchanged — pre-existing
/// behavior; only the synced rows are closed out here.)
///
/// The answer's channel closes once the server round trips are over.
pub fn sign_out_active(cx: &mut App) -> flume::Receiver<()> {
    // #EDE-226: on Exponential Desktop the app holds the login's account, so
    // its sign-out is the login's: the keys and the stores go too.
    sign_out_with(crate::session_holder::holds_login(), cx)
}

pub(crate) fn sign_out_with(forget: bool, cx: &mut App) -> flume::Receiver<()> {
    let (running, over) = flume::bounded(1);
    let store = Store::global(cx).clone();
    let Some(account_id) = store.session(cx).account_id().map(String::from) else {
        return over;
    };
    // #EXP-1727: leaving a Local desktop signs nobody out.
    if crate::local_desktops::account(&account_id, cx).is_some() {
        crate::local_desktops::leave(cx);
        return over;
    }
    // #EXP-1514 (row 14): every agent space this app keeps for the
    // account's sessions closes (off the foreground: the compositor).
    {
        let data_dir = crate::coding_flow::coding_data_dir(cx);
        let account = account_id.clone();
        let spawned = std::thread::Builder::new().name("exp-space-sign-out".to_string()).spawn(move || {
            coding::session_teardown::close_account_spaces(&data_dir, &account);
        });
        if let Err(err) = spawned {
            log::warn!("[session] sign-out: the agent spaces were not closed: {err}");
        }
    }
    // EXP-1457: an explicit sign-out revokes this install's eNet endpoint
    // (taken before the control-channel stop, which only stops it).
    let enet = crate::enet_wiring::stop(&account_id, cx);
    // #EXP-1538: the Dock's last-known stream slots belong to this account.
    crate::steer_viewer::StreamSlotMemo::clear(cx);
    // #EDE-120: a deliberate sign-out stops the account's chat store and
    // deletes it (it holds chats decrypted); an expiry never comes here.
    crate::held_gone::stop(cx);
    crate::chat_store::sign_out(&account_id, cx);
    // §08: stop this account's steer control socket before tearing sync down.
    crate::steer_wiring::stop_control_channel(&account_id, cx);
    crate::device_sync::stop_device_sync(&account_id, cx);
    let auth = AuthContext::global(cx).clone();

    // Best-effort server-side session ends + revocation — local sign-out
    // proceeds even when this fails (offline sign-out is legal, §5.7).
    if let (Some(token), Some(account)) = (
        auth.auth.token(&account_id),
        auth.auth.account(&account_id),
    ) {
        let session_ids = crate::coding_flow::LocalSessions::global_ref(cx)
            .map(|sessions| sessions.read(cx).session_ids())
            .unwrap_or_default();
        let data_dir = auth.data_dir.clone();
        let client = Arc::clone(&auth.client);
        // EXP-1275: the BLOCKING wait covers every window until the server
        // round trips settle (offline included: they are best-effort; only
        // what stays on the server is told).
        crate::feedback::Blocking::begin(crate::feedback::BLOCKING_SIGN_OUT, cx);
        let forgetting = forget.then(|| Arc::clone(&auth.auth));
        let ends = cx.background_executor().spawn(async move {
            let _running = running;
            // First: what else is slow must not keep the keys alive.
            let trpc = api::TrpcClient::new(&account.instance_url, Arc::new(api::StaticToken(token.clone())));
            let keys = api::users::revoke_computer_keys(&trpc, &data_dir, &account.id);
            if let Err(err) = &keys {
                eprintln!("[exp-desktop] session: revoking this computer's keys failed: {err}");
            }
            if forgetting.is_some() {
                // The CLI daemon's install of this login too.
                let trpc = api::TrpcClient::new(&account.instance_url, Arc::new(api::StaticToken(token.clone())));
                steer::enet::revoke_stored_blocking(&trpc, &steer::enet::identity_path(&data_dir, &account.id, steer::enet::InstallKind::Daemon));
            }
            if let Some(enet) = enet {
                let trpc = api::TrpcClient::new(
                    &account.instance_url,
                    Arc::new(api::StaticToken(token.clone())),
                );
                enet.revoke_blocking(&backend_exponential::TrpcInstalls(Arc::new(trpc)));
            }
            if !session_ids.is_empty() {
                let trpc = api::TrpcClient::new(
                    &account.instance_url,
                    Arc::new(api::StaticToken(token.clone())),
                );
                for id in session_ids {
                    let result = api::sessions::end(&trpc, &id).map_err(runner_core::WorkError::from);
                    if let Err(err) = &result {
                        eprintln!(
                            "[exp-desktop] session: sign-out end of coding session {id} failed: {err}"
                        );
                    }
                    if crate::session_registry::end_outcome_resolves(&result) {
                        crate::session_registry::remove(&data_dir, &id);
                    }
                }
            }
            let session = client.sign_out(&account.instance_url, &token);
            if let Err(err) = &session {
                eprintln!("[exp-desktop] session: server-side sign-out failed: {err}");
            }
            if let Some(store) = forgetting {
                store.forget_account(&account.id, &data_dir);
            }
            api::users::left(&keys, &session)
        });
        cx.spawn(async move |cx| {
            let left = ends.await;
            let _ = cx.update(|cx| {
                crate::feedback::Blocking::end(cx);
                if let Some((title, what_to_do)) = left {
                    let toast = if left == Some(api::users::SIGNED_OUT) { crate::toast::Toast::info(title) } else { crate::toast::Toast::error(title) };
                    crate::toast::show_in_active_window(toast.description(what_to_do), cx);
                }
            });
        })
        .detach();
    }

    auth.auth.sign_out(&account_id);
    // Running opens stop first.
    crate::sealed_files::close();
    let accounts = auth.auth.clone();
    let signed_out = account_id.clone();
    // A thread of its own: it waits for files that are being opened. What a
    // quit cuts short the next start finishes.
    let wiping = std::thread::Builder::new()
        .name("exp-chat-files-sign-out".to_string())
        .spawn(move || accounts.close_chat_files(&signed_out));
    if let Err(err) = wiping {
        log::warn!("[session] sign-out: the opened chat files stay until the next start: {err}");
    }
    store.sign_out(&account_id, cx);
    over
}

/// #EDE-226: another process signed `account_id` out (the CLI, the shell):
/// this app lets go of it. Nothing is revoked or deleted here (the token is
/// gone; an expiry elsewhere looks the same).
pub(crate) fn signed_out_elsewhere(account_id: &str, cx: &mut App) {
    let store = Store::global(cx).clone();
    let active = store.session(cx).account_id() == Some(account_id);
    if active {
        crate::sealed_files::close();
        crate::steer_viewer::StreamSlotMemo::clear(cx);
        crate::chat_store::stop(cx);
    }
    crate::steer_wiring::stop_control_channel(account_id, cx);
    crate::device_sync::stop_device_sync(account_id, cx);
    if active {
        store.sign_out(account_id, cx);
    } else if store.beside_account(cx).as_deref() == Some(account_id) {
        // #EXP-2782: the login, kept beside the open Local desktop.
        store.drop_beside(cx);
        store.manager().stop_account(account_id);
    }
}

/// #EXP-2873: the server ended a sign-in of this app (a hard 401; the store
/// shows the login screen, or drops the account beside): nobody reaches this
/// computer for it any more, until the next sign-in.
pub fn follow_expired_sign_ins(cx: &mut App) {
    let events = AuthContext::global(cx).auth.events();
    cx.spawn(async move |cx| {
        while let Ok(event) = events.recv_async().await {
            if let api::AuthEvent::Unauthorized { account_id } = event {
                cx.update(|cx| expired(&account_id, cx));
            }
        }
    })
    .detach();
}

fn expired(account_id: &str, cx: &mut App) {
    // Signed in again before this was heard.
    if AuthContext::global(cx).auth.token(account_id).is_some() {
        return;
    }
    if Store::global(cx).session(cx).account_id() == Some(account_id) {
        crate::sealed_files::close();
        crate::steer_viewer::StreamSlotMemo::clear(cx);
        crate::chat_store::stop(cx);
    }
    crate::steer_wiring::stop_control_channel(account_id, cx);
    crate::device_sync::stop_device_sync(account_id, cx);
}

/// EXP-367 "Reset IDE data" (Settings → Tools → Danger zone; built for
/// testing fresh-install flows): sign everything out, delete ALL local IDE
/// state, and relaunch onto the login screen.
///
/// Deletes ALL THREE local roots — the data dir (`accounts.json`, tokens,
/// per-account sync DBs, `settings.json`, session registry, hook/action
/// scratch), the window-state dir (`window-size.json`, `layouts/`,
/// `updates/`; a DIFFERENT directory on macOS), and — since EXP-369 — the
/// repos root with every clone and worktree under it (the confirm dialog
/// names the path and warns about uncommitted work). Deletion is
/// best-effort: a straggling handle (Windows file locks, a detached sqlite
/// reader) logs and moves on — the restart lands on whatever is left, which
/// a fresh boot recreates or re-deletes.
///
/// The sign-outs come first, for at most [`RESET_WAITS`]: without a server
/// the reset goes on.
pub fn reset_ide_data(cx: &mut App) {
    let auth = AuthContext::global(cx).clone();
    let store = Store::global(cx).clone();

    // The active account goes through the full sign-out path (steer stop,
    // best-effort session ends + server revocation, pipeline stop with
    // grace); other signed-in accounts get their sockets stopped and their
    // sessions revoked best-effort.
    let active = store.session(cx).account_id().map(String::from);
    let mut running = vec![sign_out_active(cx)];
    for account in auth.auth.signed_in_accounts() {
        if Some(&account.id) == active.as_ref() {
            continue;
        }
        crate::steer_wiring::stop_control_channel(&account.id, cx);
        crate::device_sync::stop_device_sync(&account.id, cx);
        if let Some(token) = auth.auth.token(&account.id) {
            let client = Arc::clone(&auth.client);
            let instance = account.instance_url.clone();
            let (data_dir, account_id) = (auth.data_dir.clone(), account.id.clone());
            let (work, over) = flume::bounded::<()>(1);
            running.push(over);
            cx.background_executor()
                .spawn(async move {
                    let _work = work;
                    let trpc = api::TrpcClient::new(&instance, Arc::new(api::StaticToken(token.clone())));
                    if let Err(err) = api::users::revoke_computer_keys(&trpc, &data_dir, &account_id) {
                        log::warn!("[exp-desktop] reset: revoking this computer's keys failed: {err}");
                    }
                    if let Err(err) = client.sign_out(&instance, &token) {
                        log::warn!("[exp-desktop] reset: server-side sign-out failed: {err}");
                    }
                })
                .detach();
        }
    }

    crate::sealed_files::close();
    let chat_files = auth.data_dir.clone();
    let mut roots = vec![auth.data_dir.clone()];
    if let Some(local) = crate::window_size::app_data_dir() {
        if !roots.contains(&local) {
            roots.push(local);
        }
    }
    // EXP-369: the clones go too. The path is user-editable (Settings →
    // Tools), so it only qualifies when it is strictly INSIDE the user's home
    // directory (see [`repos_root_is_deletable`]) — never `/`, `/Users`,
    // `/home`, `/tmp` or `~` itself.
    let repos_root = CodingHub::global(cx)
        .read(cx)
        .settings
        .repos_root_path();
    let sane = repos_root_is_deletable(&repos_root, dirs::home_dir().as_deref());
    if sane && !roots.contains(&repos_root) {
        roots.push(repos_root);
    }
    cx.spawn(async move |cx| {
        cx.background_executor()
            .spawn(async move {
                // The keys' ids are in there: revoked first, then deleted.
                over_within(&running, RESET_WAITS);
                api::chat_files::wipe_all(&chat_files);
                for root in roots {
                    match std::fs::remove_dir_all(&root) {
                        Ok(()) => {}
                        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
                        Err(err) => {
                            log::warn!(
                                "[ui] reset: could not fully delete {}: {err}",
                                root.display()
                            );
                        }
                    }
                }
            })
            .await;
        let _ = cx.update(|cx| crate::update::relaunch(None, cx));
    })
    .detach();
}

/// How long [`reset_ide_data`] waits for the server.
const RESET_WAITS: std::time::Duration = std::time::Duration::from_secs(15);

/// Blocks until every channel of `running` is closed, `within` at most in
/// all. `false` = something still runs.
fn over_within(running: &[flume::Receiver<()>], within: std::time::Duration) -> bool {
    let deadline = std::time::Instant::now() + within;
    running.iter().all(|over| matches!(over.recv_deadline(deadline), Err(flume::RecvTimeoutError::Disconnected)))
}

/// Whether [`reset_ide_data`] may recursively delete `repos_root`. The path is
/// user-editable (Settings → Tools), so the bar is deliberately high: the
/// user's home directory must be a PROPER ancestor of it. That refuses the
/// filesystem root, `~` itself, and every shared parent a stray setting could
/// name (`/Users`, `/home`, `/tmp`, `/`), while allowing the default
/// `~/.exponential/repos` and any other in-home location. An unknown home dir
/// (`home == None`) refuses outright — nothing to prove containment against.
fn repos_root_is_deletable(repos_root: &Path, home: Option<&Path>) -> bool {
    // `..` would satisfy the prefix test while resolving anywhere (`~/../..`).
    if repos_root
        .components()
        .any(|component| matches!(component, std::path::Component::ParentDir))
    {
        return false;
    }
    repos_root.parent().is_some()
        && home.is_some_and(|home| repos_root != home && repos_root.starts_with(home))
}

/// The startup session bootstrap (app-shell wiring):
///
/// 1. **Dev override** — `EXP_DEV_SERVER` + `EXP_DEV_TOKEN` inject a session
///    for headless verification: the token is validated against
///    `/api/auth/get-session` on a background thread, then signed in and
///    connected exactly like a real login. **Dev-only** — never document for
///    users; a dead dev token lands on the login screen (the same
///    dead-token routing the runtime gate checks).
/// 2. Otherwise resume the first persisted signed-in account (warm start —
///    the pipeline resumes from the persisted cursor, §5.11 gate 3).
pub fn bootstrap(cx: &mut App) {
    crate::sealing::init(cx);
    let dev_server = std::env::var("EXP_DEV_SERVER").ok();
    let dev_token = std::env::var("EXP_DEV_TOKEN").ok();
    if let (Some(server), Some(token)) = (dev_server, dev_token) {
        dev_inject_session(server, token, cx);
        return;
    }

    // #EXP-2782: no switcher, no active account: the login holds the store
    // (#EDE-293: a Local desktop as the app's account stopped the device's
    // beat and the session pickup); on Exponential Desktop the current Local
    // desktop only without a login. A Local desktop opens when asked (eDE's
    // start menu, an `exponential://local/<id>` link).
    if on_exponential_desktop() && beside_local(AuthContext::global(cx).auth.signed_in_accounts()).is_none() && crate::local_desktops::enter_current(cx) {
        return;
    }
    crate::ui_prefs::set_on_local_desktop(false);
    let auth = AuthContext::global(cx).clone();
    if let Some(account) = beside_local(auth.auth.signed_in_accounts()) {
        connect_account(&account, cx);
    }
}

/// The session is Exponential Desktop (eDE sets `XDG_CURRENT_DESKTOP`).
fn on_exponential_desktop() -> bool {
    crate::local_desktops::available()
}

/// DEV-ONLY (§11.4 headless verification). Validates the injected token via
/// `get-session`, then runs the normal sign-in + connect path.
fn dev_inject_session(server: String, token: String, cx: &mut App) {
    let auth = AuthContext::global(cx).clone();
    let store = Store::global(cx).clone();
    store.begin_sign_in(cx);
    eprintln!("[exp-desktop] session: DEV bootstrap via EXP_DEV_SERVER={server}");

    cx.spawn(async move |cx| {
        let client = Arc::clone(&auth.client);
        let (server_bg, token_bg) = (server.clone(), token.clone());
        let result = cx
            .background_executor()
            .spawn(async move { client.fetch_session(&server_bg, &token_bg) })
            .await;

        cx.update(|cx| {
            // Guard against a state change while the validation was in
            // flight (e.g. the user already signed in via the form).
            if Store::global(cx).session(cx) != SessionPhase::SigningIn {
                return;
            }
            let store = Store::global(cx).clone();
            match result {
                Ok(Some(user)) => match auth.auth.sign_in(&server, &token, &user) {
                    Ok(account) => {
                        connect_account(&account, cx);
                    }
                    Err(err) => {
                        eprintln!("[exp-desktop] session: dev sign-in failed: {err}");
                        store.abort_sign_in(cx);
                    }
                },
                Ok(None) => {
                    // Dead dev token → login screen, never an empty board.
                    eprintln!("[exp-desktop] session: EXP_DEV_TOKEN does not resolve — login");
                    store.abort_sign_in(cx);
                }
                Err(err) => {
                    eprintln!("[exp-desktop] session: dev session validation failed: {err}");
                    store.abort_sign_in(cx);
                }
            }
        });
    })
    .detach();
}

#[cfg(test)]
mod tests {
    use super::*;

    /// #ARC-44: the reset deletes the keys' ids only once they are used, or
    /// when a server takes too long.
    #[test]
    fn a_reset_waits_for_the_sign_outs_but_not_forever() {
        use std::time::{Duration, Instant};
        let (first, first_over) = flume::bounded::<()>(1);
        let (second, second_over) = flume::bounded::<()>(1);
        let running = [first_over, second_over];
        let from = Instant::now();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(150));
            drop(first);
        });
        assert!(!over_within(&running, Duration::from_millis(400)), "one never answers");
        assert!(from.elapsed() >= Duration::from_millis(400));
        drop(second);
        assert!(over_within(&running, Duration::from_secs(60)));
    }

    /// #EDE-231: a login that starts on a saved Local pick keeps its
    /// signed-in account's device online beside it; a Local desktop's own
    /// account is never one (it has no device).
    #[test]
    fn a_local_start_keeps_the_logins_account_device() {
        let account = |id: &str, url: &str| -> api::accounts::Account {
            serde_json::from_value(serde_json::json!({"id": id, "instanceUrl": url, "userId": format!("u-{id}"), "email": format!("{id}@example.com")})).unwrap()
        };
        let local = || account("local-87858284", &format!("{}87858284", api::accounts::LOCAL_SCHEME));
        assert!(local().is_local());
        assert_eq!(beside_local(vec![local(), account("a1", "https://app.exponential.at")]).map(|a| a.id), Some("a1".into()));
        assert_eq!(beside_local(vec![local()]), None, "a Local desktop alone: no device to keep");
        assert_eq!(beside_local(Vec::new()), None, "signed out: nothing");
    }

    /// #EDE-65: on Local the app opens the desktop eDE's switcher made
    /// current in the shared index, not the one the app had open last.
    #[gpui::test]
    fn a_local_start_opens_the_desktop_ede_made_current(cx: &mut gpui::TestAppContext) {
        cx.executor().allow_parking();
        let dir = crate::test_home::tempdir().unwrap();
        let path = dir.path().to_path_buf();
        let mut ede = elocal::Desktops::open(&path).unwrap();
        let first = ede.current().unwrap().to_string();
        let work = ede.create("Work").unwrap().id;
        assert!(ede.set_current(&first).unwrap());
        cx.update(|cx| {
            let store = sync::Store::open(cx, None, None);
            cx.set_global(store);
            crate::local_desktops::install(path.clone(), cx);
        });
        // eDE picks Work after the app opened the index.
        assert!(ede.set_current(&work).unwrap());
        cx.update(|cx| {
            assert!(crate::local_desktops::enter_current(cx));
            assert_eq!(Store::global(cx).session(cx).account_id(), Some(format!("local-{work}").as_str()));
        });
        std::mem::forget(dir);
        let _ = cx.add_window_view(|_, _| gpui::Empty);
    }

    /// EXP-367: "Reset IDE data" only recurses into a repos root the home
    /// directory PROPERLY contains — every shared parent is refused.
    #[test]
    fn repos_root_must_live_under_the_home_directory() {
        let home = PathBuf::from("/Users/dev");
        let deletable = |path: &str| repos_root_is_deletable(Path::new(path), Some(&home));

        assert!(deletable("/Users/dev/.exponential/repos"));
        assert!(deletable("/Users/dev/code"));

        assert!(!deletable("/Users/dev")); // home itself
        assert!(!deletable("/Users")); // the shared parent of every home
        assert!(!deletable("/home"));
        assert!(!deletable("/tmp"));
        assert!(!deletable("/"));
        assert!(!deletable("/Users/other/code")); // a sibling user's tree
        assert!(!deletable("/Users/dev/../other")); // escapes via `..`
        assert!(!deletable("/Users/dev/..")); // ditto, straight to /Users
    }

    /// No resolvable home directory ⇒ nothing to prove containment against.
    #[test]
    fn repos_root_without_a_home_directory_is_refused() {
        assert!(!repos_root_is_deletable(
            Path::new("/Users/dev/.exponential/repos"),
            None
        ));
    }
}
