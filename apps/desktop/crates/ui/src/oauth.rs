//! OAuth browser round-trip (masterplan-v3 §5.7, wired by the §4.2 login
//! view).
//!
//! Flow: [`start`] records the pending instance URL + PKCE verifier and opens
//! the system browser (through the `api::opener` chain — never a raw
//! `xdg-open`) at `/api/mobile-oauth-start?...&code_challenge=…`. The server
//! runs the OAuth dance and redirects to `/api/mobile-oauth-return`, which
//! deep-links back as `exponential://oauth-return?code=…#code=…` — a
//! single-use short-TTL code, NOT the session token (REV-13: xdg/HKCU scheme
//! dispatch is hijackable by any other registered handler, so the deep link
//! must carry nothing redeemable without in-app state). The app shell's
//! `on_open_urls` channel delivers that URL to [`handle_open_urls`], which
//! exchanges the code + held verifier for the session token over TLS
//! (`POST /api/mobile-oauth-exchange`) and adopts it exactly like a password
//! sign-in. Legacy pre-PKCE servers (self-hosted lag) still deep-link
//! `#token=<session-token>`; that path is kept for compatibility. A FAILING
//! hop deep-links `?error=<reason>#error=<reason>` (REV2-53) — routed to
//! [`crate::login::report_oauth_failure`] with the same copy iOS and Android
//! show, so a failure ends the attempt instead of stranding the login button
//! on "Waiting for your browser…".
//!
//! The v3-era `127.0.0.1` loopback fallback was dropped (its server half — a
//! `redirect=` param on `/api/mobile-oauth-return` — is not scheduled by any
//! live plan): unpackaged dev builds without the `exponential://` scheme
//! registration rely on the copyable-URL degradation instead.

use std::sync::Arc;

use api::login::OAuthCallback;
use gpui::{App, Global, SharedString};
use sync::{SessionPhase, Store};

use crate::session::{connect_account, AuthContext};

/// The in-flight OAuth attempt (one at a time — starting a new one replaces
/// the old, whose late callback would then be adopted against the newer
/// instance URL; both point at the URL the user last chose). The PKCE
/// verifier lives here in memory only (never persisted) and pairs with the
/// code_challenge the start URL carried (REV-13).
#[derive(Default)]
struct PendingOAuth {
    instance_url: Option<String>,
    verifier: Option<String>,
    /// EXP-1126: a LINK-mode attempt (Settings → Account → Sign-in methods)
    /// is in flight. Its callbacks (`?linked=` / `?error=`) route to
    /// [`SignInLinkOutcome`] instead of the login surface.
    link: Option<PendingLink>,
}

impl Global for PendingOAuth {}

/// The account + provider a link-mode attempt attaches.
#[derive(Clone, Debug)]
struct PendingLink {
    account_id: String,
    provider_id: String,
}

/// EXP-1126: the last link-mode outcome. The completion runs on the `App`
/// (the settings window may be gone by the time the browser hands back), so
/// the Sign-in methods section adopts it through `observe_global`, keyed on
/// `seq` so the same outcome is never shown twice. `result`: `Ok(providerId)`
/// on success, `Err(copy)` with the web's `oauthLinkErrorMessage` line.
#[derive(Default)]
pub(crate) struct SignInLinkOutcome {
    pub seq: u64,
    pub account_id: Option<String>,
    /// The provider the attempt was for (SLOP-25: a failure names it too, so
    /// the GitHub connection surfaces can tell their hop from a sign-in
    /// method's). `None` only for a hand-back no attempt in this process
    /// started.
    pub provider_id: Option<String>,
    pub result: Option<Result<String, SharedString>>,
}

impl Global for SignInLinkOutcome {}

/// Open the browser for an OAuth start URL. `verifier` is the PKCE verifier
/// whose challenge is baked into `start_url`. `Err(url)` = the ENTIRE opener
/// chain failed: the caller must surface the URL copyably — a broken
/// opener degrades to copy-paste, never a dead end.
pub(crate) fn start(
    instance_url: String,
    start_url: String,
    verifier: String,
    cx: &mut App,
) -> Result<(), String> {
    crate::reset::somebody_comes();
    let pending = cx.default_global::<PendingOAuth>();
    pending.instance_url = Some(instance_url);
    pending.verifier = Some(verifier);
    // A sign-in attempt replaces any link attempt still pending.
    pending.link = None;
    open_start_url(start_url)
}

/// EXP-1126: open the browser handoff in LINK mode
/// (`api::login::link_start_url`) to attach `provider_id` to the signed-in
/// `account_id`. The verifier is held like a sign-in's (the route requires
/// PKCE), but `instance_url` stays `None`, so a stray `code=` callback can
/// never sign anybody in off this attempt. Same `Err(url)` degradation as
/// [`start`].
pub(crate) fn start_link(
    account_id: String,
    provider_id: String,
    start_url: String,
    verifier: String,
    cx: &mut App,
) -> Result<(), String> {
    let pending = cx.default_global::<PendingOAuth>();
    pending.instance_url = None;
    pending.verifier = Some(verifier);
    pending.link = Some(PendingLink {
        account_id,
        provider_id,
    });
    open_start_url(start_url)
}

fn open_start_url(start_url: String) -> Result<(), String> {
    match api::opener::open_in_browser(&start_url) {
        Ok(()) => Ok(()),
        Err(err) => {
            log::warn!("[ui] oauth: browser open failed: {err}");
            Err(start_url)
        }
    }
}

/// EXP-1126: end a link-mode attempt — clear it, publish the outcome.
fn finish_link(result: Result<String, SharedString>, cx: &mut App) {
    let pending = cx.default_global::<PendingOAuth>();
    let link = pending.link.take();
    pending.verifier = None;
    if let Some(link) = &link {
        log::info!("[ui] oauth: link attempt for {} ended", link.provider_id);
    }
    let outcome = cx.default_global::<SignInLinkOutcome>();
    outcome.seq += 1;
    outcome.provider_id = link
        .as_ref()
        .map(|link| link.provider_id.clone())
        .or_else(|| result.as_ref().ok().cloned());
    outcome.account_id = link.map(|link| link.account_id);
    outcome.result = Some(result);
}

/// The `on_open_urls` sink (call from the app shell's foreground drain).
/// Routes OAuth callbacks, the EXP-368 `exponential://github-connected`
/// hand-back, the §4.2 `exponential://invite/<token>` deep link and the
/// EXP-4 `exponential://issue/<IDENTIFIER>` deep link and the #EDE-65
/// `exponential://team/<id>` and `exponential://local/<desktop id>` ones
/// and #EXP-2782 `exponential://login` (eDE leaving a Local desktop);
/// anything else is ignored.
pub fn handle_open_urls(urls: Vec<String>, cx: &mut App) {
    for url in urls {
        // #EDE-226: what eDE's shell asks of the login's holder (no link:
        // it comes on the app's socket alone).
        if crate::session_holder::command(&url, cx) {
            continue;
        }
        // EXP-368: checked before parse_oauth_callback — the host-agnostic
        // param scan would otherwise adopt `github-connected?error=…` as an
        // OAuth Error callback and silently eat it (complete() ignores
        // callbacks while signed in). Belt to the api-crate scheme-host
        // guard's suspenders.
        if let Some(outcome) = crate::github_connect::parse_github_connected_deep_link(&url) {
            crate::github_connect::report_github_connected(outcome, cx);
            continue;
        }
        if let Some(callback) = api::login::parse_oauth_callback(&url) {
            // #EDE-226: the shell's Connect waits for it, not the app.
            let own = cx.try_global::<PendingOAuth>().is_some_and(|pending| pending.instance_url.is_some() || pending.link.is_some());
            if crate::session_holder::forward_return(&url, &callback, own) {
                log::info!("[ui] oauth: the sign-in's return went to the shell");
                continue;
            }
            complete(callback, cx);
            continue;
        }
        if let Some(token) = crate::join_team::parse_invite_deep_link(&url) {
            // #EXP-2298: a pending invite is the team-setup flow's `join`
            // (the wizard owns the window). Signed out, the request waits in
            // the window and the flow opens right after the sign-in. eDE's
            // component shows no wizard: its invite is the dialog.
            let window = crate::navigation::active_or_primary_window(cx);
            if !crate::ede_component::is_component() {
                crate::onboarding::start_join(window.map(|window| window.window_id()), cx, token);
            } else if let Some(window) = window {
                let _ = window.update(cx, |_, window, cx| crate::join_team::open(window, cx, Some(token)));
            }
            continue;
        }
        if let Some(identifier) = parse_issue_deep_link(&url) {
            open_issue_deep_link(&identifier, cx);
            continue;
        }
        if let Some(team_id) = parse_team_deep_link(&url) {
            open_team_deep_link(team_id, cx);
            continue;
        }
        if let Some(desktop_id) = parse_local_deep_link(&url) {
            open_local_deep_link(&desktop_id, cx);
            continue;
        }
        if is_login_deep_link(&url) {
            open_login_deep_link(cx);
            continue;
        }
        if let Some(link) = parse_session_deep_link(&url) {
            open_session_deep_link(link, cx);
            continue;
        }
        if let Some(link) = api::app_deep_link::AppDeepLink::parse(&url) {
            open_app_deep_link(link, cx);
            continue;
        }
        if let Some(team_id) = parse_new_issue_deep_link(&url) {
            open_new_issue_deep_link(team_id, cx);
            continue;
        }
        if is_new_composer_deep_link(&url) {
            open_new_composer_deep_link(cx);
            continue;
        }
        log::info!("[ui] open-urls: unhandled URL {url}");
    }
}

/// `exponential://issue/<IDENTIFIER>` → `Some(identifier)` (e.g. `EXP-42` —
/// the EXP-4 deep-link form; mirror of
/// [`crate::join_team::parse_invite_deep_link`]).
pub(crate) fn parse_issue_deep_link(url: &str) -> Option<String> {
    let prefix = format!("{}://issue/", api::login::OAUTH_CALLBACK_SCHEME);
    let rest = url.strip_prefix(prefix.as_str())?;
    let identifier = rest
        .split(['?', '#'])
        .next()
        .unwrap_or_default()
        .trim_end_matches('/');
    (!identifier.is_empty()).then(|| identifier.to_string())
}

/// #EDE-65 `exponential://team/<id>` → `Some(id)`: eDE's switcher picked a team.
pub(crate) fn parse_team_deep_link(url: &str) -> Option<String> {
    let prefix = format!("{}://team/", api::login::OAUTH_CALLBACK_SCHEME);
    let rest = url.strip_prefix(prefix.as_str())?;
    let id = rest.split(['?', '#']).next().unwrap_or_default().trim_end_matches('/');
    (!id.is_empty()).then(|| id.to_string())
}

/// #EDE-65 `exponential://local/<desktop id>` → `Some(id)`: eDE's switcher
/// picked a Local desktop (the machine's one index, so the IDE knows it).
pub(crate) fn parse_local_deep_link(url: &str) -> Option<String> {
    let prefix = format!("{}://local/", api::login::OAUTH_CALLBACK_SCHEME);
    let rest = url.strip_prefix(prefix.as_str())?;
    let id = rest.split(['?', '#']).next().unwrap_or_default().trim_end_matches('/');
    (!id.is_empty()).then(|| id.to_string())
}

/// #EXP-2782 `exponential://login` (a trailing `/`, query or hash allowed):
/// back to the login, no team named.
pub(crate) fn is_login_deep_link(url: &str) -> bool {
    let prefix = format!("{}://login", api::login::OAUTH_CALLBACK_SCHEME);
    url.strip_prefix(prefix.as_str()).is_some_and(|rest| rest.split(['?', '#']).next().unwrap_or_default().trim_end_matches('/').is_empty())
}

/// The app leaves an open Local desktop for the login; on the login it stays as it is.
fn open_login_deep_link(cx: &mut App) {
    if crate::local_desktops::open_id(cx).is_none() {
        return;
    }
    // #EDE-226: the shell may have signed in a moment ago.
    crate::session::AuthContext::global(cx).auth.reload();
    crate::local_desktops::leave(cx);
}

/// The app opens the Local desktop as its "account" (the switcher's own
/// pick, `local_desktops::enter`); the one already open stays as it is.
fn open_local_deep_link(desktop_id: &str, cx: &mut App) {
    if crate::local_desktops::open_id(cx).as_deref() == Some(desktop_id) {
        return;
    }
    if !crate::local_desktops::enter(desktop_id, cx) {
        log::info!("[ui] open-urls: local deep link {desktop_id} matches no Local desktop — ignored");
    }
}

/// #VAPP-356: the app on its screen, like its inbox row; an app this account
/// does not sync is ignored like an unknown issue link.
fn open_app_deep_link(link: api::app_deep_link::AppDeepLink, cx: &mut App) {
    if Store::global(cx).collections().apps.read(cx).get(&link.app_id).is_none() {
        log::info!("[ui] open-urls: app deep link {} matches no synced app — ignored", link.app_id);
        return;
    }
    let Some(window) = crate::navigation::active_or_primary_window(cx) else { return };
    let _ = window.update(cx, |_, window, cx| crate::app_screen::open_target(window, cx, link.app_id, link.screen, link.params));
}

/// #EDE-65 `exponential://session/<id>[?opens=plan|card|results|chat&message=<id>]`:
/// eDE's tray opens an inbox row's session or a Needs you row's card.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SessionDeepLink {
    pub session_id: String,
    pub opens: Option<String>,
    pub message_id: Option<String>,
}

pub(crate) fn parse_session_deep_link(url: &str) -> Option<SessionDeepLink> {
    let prefix = format!("{}://session/", api::login::OAUTH_CALLBACK_SCHEME);
    let rest = url.strip_prefix(prefix.as_str())?.split('#').next().unwrap_or_default();
    let (path, query) = rest.split_once('?').unwrap_or((rest, ""));
    let session_id = path.trim_end_matches('/');
    if session_id.is_empty() {
        return None;
    }
    let param = |key: &str| {
        query.split('&').find_map(|pair| pair.strip_prefix(key)?.strip_prefix('=')).filter(|v| !v.is_empty()).map(str::to_string)
    };
    Some(SessionDeepLink { session_id: session_id.to_string(), opens: param("opens"), message_id: param("message") })
}

/// Opens the session like its inbox row does, or (a Needs you row) on its
/// plan, its card or its Results like the Needs you page's press; a session
/// this app has not synced is ignored like an unknown issue link.
fn open_session_deep_link(link: SessionDeepLink, cx: &mut App) {
    let root_id = Store::global(cx).collections().sessions.read(cx).get(&link.session_id).map(|row| row.root_id_or_self().to_string());
    let Some(root_id) = root_id else {
        log::info!("[ui] open-urls: session deep link {} matches no synced session — ignored", link.session_id);
        return;
    };
    let Some(window) = crate::navigation::active_or_primary_window(cx) else { return };
    let _ = window.update(cx, |_, window, cx| {
        match (link.opens.as_deref(), link.message_id.as_deref()) {
            (Some("plan"), Some(message_id)) => return crate::plan_page::open(&link.session_id, message_id, window, cx),
            (Some("card"), Some(message_id)) => crate::session_chat::request_chat_card(&root_id, message_id, cx),
            (Some("results"), _) => crate::session_chat::request_chat_results(&root_id, cx),
            _ => {
                let screen = crate::plan_page::screen_for_session(&link.session_id, cx);
                crate::plan_page::prime_session(&link.session_id, cx);
                return crate::navigation::navigate(window, cx, screen);
            }
        }
        let screen = crate::navigation::session_screen_for(&root_id, cx);
        crate::navigation::navigate(window, cx, screen);
    });
}

/// #EDE-65 `exponential://new-issue[/<team id>]` → `Some(team)`: eDE's
/// new-issue button (`None` = the window's own team).
pub(crate) fn parse_new_issue_deep_link(url: &str) -> Option<Option<String>> {
    let prefix = format!("{}://new-issue", api::login::OAUTH_CALLBACK_SCHEME);
    let rest = url.strip_prefix(prefix.as_str())?;
    if !(rest.is_empty() || rest.starts_with(['/', '?', '#'])) {
        return None;
    }
    let team = rest.trim_start_matches('/').split(['?', '#']).next().unwrap_or_default().trim_end_matches('/');
    Some((!team.is_empty()).then(|| team.to_string()))
}

/// A new issue on the team's board (the window's active one, else the
/// team's first), as the sidebar's new button opens it. #EDE-65 J3: a Local
/// desktop's id names its team, so the app opens that desktop first; the
/// resident app (no window on eDE) brings one up, and the page opens once
/// the team's boards are there ([`land_when_ready`]).
fn open_new_issue_deep_link(team_id: Option<String>, cx: &mut App) {
    if let Some(id) = team_id.as_deref() {
        let synced = Store::global(cx).collections().teams.read(cx).get(id).is_some();
        if !synced && crate::local_desktops::open_id(cx).as_deref() != Some(id) && crate::local_desktops::knows(id, cx) {
            crate::local_desktops::enter(id, cx);
        }
    }
    land_when_ready(&NEW_ISSUE_LINK, true, cx, move |cx| {
        let collections = Store::global(cx).collections().clone();
        let team = team_id.clone().filter(|id| collections.teams.read(cx).get(id).is_some());
        if team_id.is_some() && team.is_none() {
            return false;
        }
        let Some(window) = crate::navigation::active_or_primary_window(cx) else { return false };
        window
            .update(cx, |_, window, cx| {
                if let Some(team) = team.clone() {
                    crate::navigation::reveal_team(window, cx, team);
                }
                let nav = crate::navigation::nav_for_window(window, cx);
                let first = || team.as_ref().and_then(|t| collections.boards_in_team(t, cx).first().map(|b| b.id.clone()));
                let Some(board) = crate::navigation::active_board_id(&nav, cx).or_else(first) else { return false };
                #[cfg(test)]
                OPENED_NEW_ISSUE.with(|o| *o.borrow_mut() = Some(board.clone()));
                // #EDE-355: the window its composer opens in comes forward
                // (before, it stayed behind the others: a dead press).
                window.activate_window();
                crate::issue_draft_screen::open_new_from_rail(window, cx, board);
                true
            })
            .unwrap_or(false)
    });
}

/// #EDE-355 `exponential://new`: eDE's panel `+`, THE New composer
/// (new-composer.json) floating, as the app's New button opens it.
pub(crate) fn is_new_composer_deep_link(url: &str) -> bool {
    let prefix = format!("{}://new", api::login::OAUTH_CALLBACK_SCHEME);
    url.strip_prefix(prefix.as_str()).is_some_and(|rest| rest.is_empty() || rest == "/" || rest.starts_with(['?', '#']))
}

/// #EDE-355: the New composer over the window the link lands in (eDE: the
/// active page window, else the newest; the bus opens one for the link when
/// there is none), and that window comes FORWARD with the press's token. The
/// panel's old new-issue button opened its composer in a window it never
/// brought forward: behind the others, the press looked dead.
fn open_new_composer_deep_link(cx: &mut App) {
    land_when_ready(&NEW_COMPOSER_LINK, true, cx, |cx| {
        let Some(window) = crate::navigation::active_or_primary_window(cx) else { return false };
        window
            .update(cx, |_, window, cx| {
                window.activate_window();
                #[cfg(test)]
                OPENED_NEW_COMPOSER.with(|o| o.set(true));
                crate::composer_dialog::open_new(window, cx, crate::navigation::ChatSeed::default());
            })
            .is_ok()
    });
}

/// The latest New composer link.
static NEW_COMPOSER_LINK: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// The latest new-issue link (a newer one ends an older one's wait).
static NEW_ISSUE_LINK: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// #EDE-65: a link that needs a window and the store's rows: the resident
/// app (no window on eDE) opens one, then `land` runs until it lands (true),
/// every [`ISSUE_LINK_TICK`] for [`ISSUE_LINK_WAIT`]; a newer link of the
/// same kind (`slot`) ends the wait.
fn land_when_ready(slot: &'static std::sync::atomic::AtomicU64, needs_window: bool, cx: &mut App, mut land: impl FnMut(&mut App) -> bool + 'static) {
    use std::sync::atomic::Ordering;
    let generation = slot.fetch_add(1, Ordering::SeqCst) + 1;
    if needs_window && cx.windows().is_empty() && crate::window_hooks::resident_device(cx) {
        crate::talk_host::open_ide(cx);
    }
    if land(cx) {
        return;
    }
    cx.spawn(async move |cx| {
        let tries = ISSUE_LINK_WAIT.as_millis() / ISSUE_LINK_TICK.as_millis();
        for _ in 0..tries {
            cx.background_executor().timer(ISSUE_LINK_TICK).await;
            if slot.load(Ordering::SeqCst) != generation {
                return;
            }
            if cx.update(|cx| land(cx)) {
                return;
            }
        }
        log::info!("[ui] open-urls: a deep link found nothing to open within {ISSUE_LINK_WAIT:?} — ignored");
    })
    .detach();
}

/// The window switches to the team (a resident app without a window opens
/// on it next time); a team this app has not synced (another account's) is
/// ignored like an unknown issue link. On a Local desktop the app goes
/// back to the account first, the team remembered for when it has synced.
fn open_team_deep_link(team_id: String, cx: &mut App) {
    if crate::local_desktops::open_id(cx).is_some_and(|open| open != team_id) {
        // #EDE-226: the shell may have signed in a moment ago.
        crate::session::AuthContext::global(cx).auth.reload();
        crate::local_desktops::leave(cx);
        match crate::navigation::active_or_primary_window(cx) {
            Some(window) => {
                let _ = window.update(cx, |_, window, cx| crate::navigation::reveal_team(window, cx, team_id));
            }
            None => crate::navigation::remember_team(cx, team_id),
        }
        return;
    }
    if Store::global(cx).collections().teams.read(cx).get(&team_id).is_none() {
        log::info!("[ui] open-urls: team deep link {team_id} matches no synced team — ignored");
        return;
    }
    match crate::navigation::active_or_primary_window(cx) {
        Some(window) => {
            let _ = window.update(cx, |_, window, cx| crate::navigation::reveal_team(window, cx, team_id));
        }
        None => crate::navigation::remember_team(cx, team_id),
    }
}

/// Resolve an issue deep link and navigate to its detail. Unlike the
/// team-scoped `#IDENT` pill path
/// (`description_editor::open_issue_by_identifier`), a deep link carries only
/// the identifier — so it resolves case-insensitively across ALL synced
/// issues. #EDE-65 J4: eDE's start menu sends the switch to the issue's team
/// or Local desktop first, so an identifier not there yet waits for the
/// store to load (a newer issue link replaces it); unknown after
/// [`ISSUE_LINK_WAIT`], it logs and no-ops, consistent with unhandled deep links.
fn open_issue_deep_link(identifier: &str, cx: &mut App) {
    let identifier = identifier.to_string();
    // On eDE the issue is a page window of its own (no shell window first:
    // that one opened on Home and the issue was dropped); elsewhere it needs
    // the shell's window, which the resident app opens first.
    let needs_window = !crate::ede_component::is_component();
    land_when_ready(&ISSUE_LINK, needs_window, cx, move |cx| match find_issue(&identifier, cx) {
        Some(found) => open_found_issue(found, cx),
        None => false,
    });
}

/// How long an issue link waits for its team or Local desktop to load.
const ISSUE_LINK_WAIT: std::time::Duration = std::time::Duration::from_secs(20);
const ISSUE_LINK_TICK: std::time::Duration = std::time::Duration::from_millis(250);
/// The latest issue link (a newer one ends an older one's wait).
static ISSUE_LINK: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// The issue an identifier names in the active store: `(id, board id)`.
fn find_issue(identifier: &str, cx: &App) -> Option<(String, String)> {
    Store::global(cx)
        .collections()
        .issues
        .read(cx)
        .iter()
        .find(|issue| issue.identifier.eq_ignore_ascii_case(identifier))
        .map(|issue| (issue.id.clone(), issue.board_id.clone()))
}

/// Opens the issue; false while there is no window to open it in (the
/// resident app's window is still on its way: the link waits for it).
fn open_found_issue((issue_id, board_id): (String, String), cx: &mut App) -> bool {
    #[cfg(test)]
    OPENED_ISSUE.with(|o| *o.borrow_mut() = Some(issue_id.clone()));
    // eDE's component may have no window at all (the start menu's first
    // issue of a login): the issue's own page window, focus-or-open.
    // eDE is Linux-only (`ede_windows::open_key` has no Windows twin).
    #[cfg(target_os = "linux")]
    if crate::ede_component::is_component() {
        return crate::ede_windows::open_key(&format!("issue:{issue_id}"), cx);
    }
    let Some(window) = crate::navigation::active_or_primary_window(cx) else { return false };
    window
        .update(cx, |_, window, cx| {
            // EXP-510: land scoped on the issue's board; EXP-1192: with no
            // list beside it (a deep link was opened from nowhere on screen).
            crate::navigation::open_issue_scoped(window, cx, issue_id, board_id, None);
        })
        .is_ok()
}

#[cfg(test)]
thread_local! {
    /// The issue the last issue link resolved to (the tests read it).
    static OPENED_ISSUE: std::cell::RefCell<Option<String>> = const { std::cell::RefCell::new(None) };
    /// #EDE-355: a New composer link opened the composer.
    static OPENED_NEW_COMPOSER: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// The board the last new-issue link opened its page on.
    static OPENED_NEW_ISSUE: std::cell::RefCell<Option<String>> = const { std::cell::RefCell::new(None) };
}

#[cfg(test)]
pub(crate) fn opened_issue() -> Option<String> {
    OPENED_ISSUE.with(|o| o.borrow().clone())
}

#[cfg(test)]
pub(crate) fn opened_new_issue() -> Option<String> {
    OPENED_NEW_ISSUE.with(|o| o.borrow().clone())
}

/// The login-surface message when the callback lands but the exchange /
/// session resolve fails (expired one-time code, offline, 401) — same line as
/// iOS `LoginViewModel` and Android's `reportLoginError`; the cause stays in
/// the log.
const COMPLETION_FAILED: &str = "Couldn't verify your sign-in. Please try again.";

/// Human copy for the `error` reason slug the server deep-links back on a
/// failed OAuth hop (REV2-53 — `exponential://oauth-return?error=…`). Mirrors
/// the web `oauthErrorMessage` (apps/web/src/lib/deep-link.ts), iOS
/// `LoginViewModel.oauthErrorMessage` and Android's `oauthErrorMessage` — the
/// slugs are already clamped server-side by `normalizeOauthErrorReason`, and an
/// unknown one gets the generic line so a new server slug is never shown raw.
fn oauth_error_message(reason: &str) -> &'static str {
    match reason {
        "access_denied" => "Sign-in was cancelled.",
        "state_missing" | "state_invalid" | "state_mismatch" | "state_not_found"
        | "please_restart_the_process" => "That sign-in link expired. Please try again.",
        "no_session" | "session_cookie_missing" => {
            "Sign-in didn't complete on the server. Please try again."
        }
        "account_not_linked" => domain::step_up::ACCOUNT_NOT_LINKED,
        _ => "Couldn't complete sign-in. Please try again.",
    }
}

/// Adopt an OAuth callback: for a PKCE code, first redeem it via
/// `POST /api/mobile-oauth-exchange` with the held verifier (REV-13); then
/// validate the token via `get-session`, persist the account, connect sync —
/// the same path as a password sign-in (§5.7 step 4).
fn complete(callback: OAuthCallback, cx: &mut App) {
    // EXP-1126 link mode, BEFORE the signed-in guard below: linking happens
    // while signed in by definition. A `linked=` hand-back carries no
    // credential (it only says "refresh"), and a failure while a link is
    // pending belongs to the Sign-in methods section, not the login surface.
    let link_pending = cx
        .try_global::<PendingOAuth>()
        .is_some_and(|pending| pending.link.is_some());
    match &callback {
        OAuthCallback::Linked(provider_id) => {
            log::info!("[ui] oauth: provider {provider_id} linked");
            finish_link(Ok(provider_id.clone()), cx);
            return;
        }
        OAuthCallback::Error(reason) if link_pending => {
            log::warn!("[ui] oauth: server reported link failure ({reason})");
            finish_link(
                Err(api::login::link_error_message(reason).into()),
                cx,
            );
            return;
        }
        _ => {}
    }
    let store = Store::global(cx).clone();
    if matches!(store.session(cx), SessionPhase::Synced { .. }) {
        log::info!("[ui] oauth: callback while already signed in — ignored");
        return;
    }
    // The server declared the hop failed (REV2-53). Surface it and end the
    // attempt here — there is nothing to redeem, and falling through would
    // leave the login button stuck on "Waiting for your browser…" forever.
    // Handled BEFORE the pending-attempt checks: a failure that arrives
    // without in-process state must still un-stick the surface, exactly like
    // iOS clearing `pendingPkce` and Android consuming the verifier.
    if let OAuthCallback::Error(reason) = &callback {
        log::warn!("[ui] oauth: server reported sign-in failure ({reason})");
        let pending = cx.default_global::<PendingOAuth>();
        pending.instance_url = None;
        pending.verifier = None;
        crate::login::report_oauth_failure(oauth_error_message(reason), cx);
        // Only our own in-flight attempt may be aborted — a password sign-in
        // that raced the callback owns the phase now.
        if store.session(cx) == SessionPhase::SigningIn {
            store.abort_sign_in(cx);
        }
        return;
    }
    let Some(instance_url) = cx
        .try_global::<PendingOAuth>()
        .and_then(|pending| pending.instance_url.clone())
    else {
        log::warn!("[ui] oauth: callback with no pending attempt — ignored");
        return;
    };
    let verifier = cx
        .try_global::<PendingOAuth>()
        .and_then(|pending| pending.verifier.clone());
    if matches!(callback, OAuthCallback::Code(_)) && verifier.is_none() {
        // A code arrived without an attempt this process started (out-of-band
        // or replay) — nothing to redeem it with; mirror the
        // no-pending-attempt branch above.
        log::warn!("[ui] oauth: code callback with no held PKCE verifier — ignored");
        return;
    }

    let auth = AuthContext::global(cx).clone();
    crate::reset::somebody_comes();
    store.begin_sign_in(cx);

    cx.spawn(async move |cx| {
        let client = Arc::clone(&auth.client);
        let (server_bg, callback_bg, verifier_bg) =
            (instance_url.clone(), callback, verifier.clone());
        // Result<(token, session user), ApiError> — the token comes straight
        // from a legacy callback, or from the code exchange (checked above:
        // a Code always has a verifier here).
        let result = cx
            .background_executor()
            .spawn(async move {
                let token = match callback_bg {
                    OAuthCallback::Token(token) => token,
                    OAuthCallback::Code(code) => client.exchange_oauth_code(
                        &server_bg,
                        &code,
                        verifier_bg.as_deref().unwrap_or_default(),
                    )?,
                    // Unreachable — `complete` returns on the error arm above;
                    // spelled out rather than panicked so a future caller can
                    // never turn a failure callback into a crash.
                    OAuthCallback::Error(reason) => {
                        return Err(api::ApiError::Decode(format!(
                            "oauth error callback: {reason}"
                        )))
                    }
                    // Unreachable too — link hand-backs return above.
                    OAuthCallback::Linked(provider) => {
                        return Err(api::ApiError::Decode(format!(
                            "oauth linked callback: {provider}"
                        )))
                    }
                };
                let user = client.fetch_session(&server_bg, &token)?;
                Ok::<_, api::ApiError>((token, user))
            })
            .await;

        cx.update(|cx| {
            if Store::global(cx).session(cx) != SessionPhase::SigningIn {
                return; // superseded (e.g. password sign-in raced the callback)
            }
            let store = Store::global(cx).clone();
            match result {
                Ok((token, Some(user))) => match auth.auth.sign_in(&instance_url, &token, &user)
                {
                    Ok(account) => {
                        let pending = cx.default_global::<PendingOAuth>();
                        pending.instance_url = None;
                        pending.verifier = None;
                        connect_account(&account, cx);
                    }
                    Err(err) => {
                        log::warn!("[ui] oauth: storing the session failed: {err}");
                        crate::login::report_oauth_failure(
                            format!("Could not store the session: {err}"),
                            cx,
                        );
                        store.abort_sign_in(cx);
                    }
                },
                Ok((_, None)) => {
                    log::warn!("[ui] oauth: callback token does not resolve — login stays");
                    crate::login::report_oauth_failure(COMPLETION_FAILED, cx);
                    store.abort_sign_in(cx);
                }
                Err(err) => {
                    log::warn!("[ui] oauth: sign-in completion failed: {err}");
                    crate::login::report_oauth_failure(COMPLETION_FAILED, cx);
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

    #[test]
    fn issue_deep_link_parses_identifier() {
        assert_eq!(
            parse_issue_deep_link("exponential://issue/EXP-42"),
            Some("EXP-42".to_string())
        );
        assert_eq!(
            parse_issue_deep_link("exponential://issue/EXP-42/"),
            Some("EXP-42".to_string())
        );
        assert_eq!(
            parse_issue_deep_link("exponential://issue/EXP-42?utm=x#frag"),
            Some("EXP-42".to_string())
        );
        assert_eq!(parse_issue_deep_link("exponential://issue/"), None);
        assert_eq!(parse_issue_deep_link("exponential://invite/abc123"), None);
        assert_eq!(parse_issue_deep_link("exponential://oauth-return#token=t"), None);
        assert_eq!(parse_issue_deep_link("https://x/issue/EXP-42"), None);
    }

    /// #EDE-65: eDE's switcher sends `exponential://team/<id>`; it is no
    /// OAuth callback and no issue link.
    #[test]
    fn team_deep_link_parses_the_team_id() {
        let url = "exponential://team/e891ab20-6354-485f-a4ec-f0369a6de726";
        assert_eq!(parse_team_deep_link(url).as_deref(), Some("e891ab20-6354-485f-a4ec-f0369a6de726"));
        assert_eq!(parse_team_deep_link("exponential://team/t1/?x=1").as_deref(), Some("t1"));
        assert_eq!(parse_team_deep_link("exponential://team/"), None);
        assert_eq!(parse_team_deep_link("exponential://issue/EXP-1"), None);
        assert_eq!(parse_team_deep_link("exponential://local/d1"), None);
        assert!(api::login::parse_oauth_callback(url).is_none());
        assert_eq!(parse_issue_deep_link(url), None);
    }

    /// #EDE-65: eDE's switcher picks a Local desktop.
    #[test]
    fn parses_the_login_deep_link() {
        assert!(is_login_deep_link("exponential://login"));
        assert!(is_login_deep_link("exponential://login/?x=1"));
        assert!(!is_login_deep_link("exponential://login/t1"));
        assert!(!is_login_deep_link("exponential://loginx"));
        assert!(!is_login_deep_link("exponential://local/d1"));
    }

    #[test]
    fn parses_local_deep_links() {
        assert_eq!(parse_local_deep_link("exponential://local/87858284-4a75-4d80-9c77-fdebc809cbab"), Some("87858284-4a75-4d80-9c77-fdebc809cbab".into()));
        assert_eq!(parse_local_deep_link("exponential://local/d1/?x=1"), Some("d1".into()));
        assert_eq!(parse_local_deep_link("exponential://local/"), None);
        assert_eq!(parse_local_deep_link("exponential://team/t1"), None);
        assert!(api::login::parse_oauth_callback("exponential://local/d1").is_none());
    }

    /// #EDE-65: eDE's tray sends `exponential://session/<id>`, a Needs you
    /// row with the card it lands on.
    #[test]
    fn session_deep_link_parses_the_session_and_its_card() {
        let plain = parse_session_deep_link("exponential://session/s1").unwrap();
        assert_eq!(plain, SessionDeepLink { session_id: "s1".into(), opens: None, message_id: None });
        let card = parse_session_deep_link("exponential://session/s1/?opens=card&message=m1").unwrap();
        assert_eq!(card, SessionDeepLink { session_id: "s1".into(), opens: Some("card".into()), message_id: Some("m1".into()) });
        assert_eq!(parse_session_deep_link("exponential://session/"), None);
        assert_eq!(parse_session_deep_link("exponential://team/t1"), None);
        assert!(api::login::parse_oauth_callback("exponential://session/s1?opens=card&message=m1").is_none());
        assert_eq!(parse_team_deep_link("exponential://session/s1"), None);
    }

    /// #EDE-65: eDE's new-issue button sends `exponential://new-issue[/<team>]`.
    #[test]
    fn the_new_issue_link_parses() {
        assert_eq!(parse_new_issue_deep_link("exponential://new-issue"), Some(None));
        assert_eq!(parse_new_issue_deep_link("exponential://new-issue/t1"), Some(Some("t1".into())));
        assert_eq!(parse_new_issue_deep_link("exponential://new-issues"), None);
        assert_eq!(parse_new_issue_deep_link("exponential://team/t1"), None);
        assert!(api::login::parse_oauth_callback("exponential://new-issue/t1").is_none());
        assert_eq!(parse_team_deep_link("exponential://new-issue/t1"), None);
        assert_eq!(parse_issue_deep_link("exponential://new-issue/t1"), None);
    }

    #[test]
    fn oauth_error_copy_matches_the_other_clients() {
        // Byte-parity with iOS `LoginViewModel.oauthErrorMessage` and Android's
        // `oauthErrorMessage` — the same slug must read the same on every
        // client (the web's own copy differs only on the expired-link line).
        assert_eq!(oauth_error_message("access_denied"), "Sign-in was cancelled.");
        for reason in [
            "state_missing",
            "state_invalid",
            "state_mismatch",
            "state_not_found",
            "please_restart_the_process",
        ] {
            assert_eq!(
                oauth_error_message(reason),
                "That sign-in link expired. Please try again.",
                "{reason}"
            );
        }
        assert_eq!(oauth_error_message("account_not_linked"), domain::step_up::ACCOUNT_NOT_LINKED);
        for reason in ["no_session", "session_cookie_missing"] {
            assert_eq!(
                oauth_error_message(reason),
                "Sign-in didn't complete on the server. Please try again.",
                "{reason}"
            );
        }
    }

    #[test]
    fn oauth_link_error_copy_matches_the_web() {
        // EXP-1126: byte-parity with the web `oauthLinkErrorMessage`
        // (apps/web/src/lib/deep-link.ts) — the link surface's copy, distinct
        // from the sign-in lines above.
        let Some(OAuthCallback::Error(reason)) = api::login::parse_oauth_callback(
            "exponential://oauth-return?error=account_already_linked_to_different_user",
        ) else {
            panic!("link failure deep link did not parse as an error callback");
        };
        assert_eq!(
            api::login::link_error_message(&reason),
            "That account is already linked to a different user."
        );
        assert_eq!(
            api::login::link_error_message("access_denied"),
            "Linking was cancelled."
        );
        assert_eq!(
            api::login::link_error_message("link_ticket_invalid"),
            "That link request expired. Please try again."
        );
        assert_eq!(
            api::login::link_error_message("unable_to_link_account"),
            "Couldn't link that account. Please try again."
        );
        assert_eq!(
            api::login::parse_oauth_callback("exponential://oauth-return?linked=google#linked=google"),
            Some(OAuthCallback::Linked("google".to_string()))
        );
    }

    #[test]
    fn unknown_oauth_error_slugs_get_the_generic_line() {
        // A slug a newer server invents must never reach the user raw.
        for reason in ["oauth_failed", "server_exploded", "", "ACCESS_DENIED"] {
            assert_eq!(
                oauth_error_message(reason),
                "Couldn't complete sign-in. Please try again.",
                "{reason}"
            );
        }
    }

    #[test]
    fn error_callbacks_route_to_the_failure_copy() {
        // The seam the desktop was missing: the server's failure deep link
        // must parse as `Error` and map to user-facing copy, not fall through
        // to the unhandled-URL log.
        let Some(OAuthCallback::Error(reason)) = api::login::parse_oauth_callback(
            "exponential://oauth-return?error=access_denied#error=access_denied",
        ) else {
            panic!("failure deep link did not parse as an OAuth error callback");
        };
        assert_eq!(oauth_error_message(&reason), "Sign-in was cancelled.");
    }

    /// #EDE-65 J4: eDE's start menu opens a Local issue: the switch to its
    /// desktop comes first, the issue link waits for the store, then opens.
    #[gpui::test]
    fn an_issue_link_waits_for_its_local_desktop(cx: &mut gpui::TestAppContext) {
        cx.executor().allow_parking();
        let dir = crate::test_home::tempdir().unwrap();
        let path = dir.path().to_path_buf();
        cx.update(|cx| {
            let store = sync::Store::open(cx, None, None);
            cx.set_global(store);
            crate::local_desktops::install(path, cx);
            assert!(crate::local_desktops::enter_current(cx));
            handle_open_urls(vec!["exponential://issue/gen-1".into()], cx);
        });
        let client = cx.update(|cx| crate::local_desktops::client(cx).expect("a local client"));
        let board = cx.update(|cx| {
            let c = Store::global(cx).collections().clone();
            let team = c.teams_sorted(cx)[0].id.clone();
            c.boards_in_team(&team, cx)[0].id.clone()
        });
        let created = api::issues::issues_create(&client, &api::issues::IssuesCreateInput::new(&board, "Opened from the start menu")).unwrap();
        for _ in 0..200 {
            cx.executor().advance_clock(ISSUE_LINK_TICK);
            cx.run_until_parked();
            if opened_issue().is_some() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert_eq!(opened_issue(), Some(created.issue.id.clone()));
        std::mem::forget(dir);
        let _ = cx.add_window_view(|_, _| gpui::Empty);
    }

    /// #EDE-355: eDE's panel `+` sends `exponential://new`.
    #[test]
    fn the_new_composer_link_parses() {
        assert!(is_new_composer_deep_link("exponential://new"));
        assert!(is_new_composer_deep_link("exponential://new/"));
        assert!(is_new_composer_deep_link("exponential://new?x=1"));
        assert!(!is_new_composer_deep_link("exponential://new-issue"));
        assert!(!is_new_composer_deep_link("exponential://news"));
        assert!(!is_new_composer_deep_link("exponential://new/t1"));
    }

    /// #EDE-355: the panel's `+` opens THE New composer floating over the
    /// window the link lands in.
    #[gpui::test]
    fn the_new_composer_link_opens_the_composer(cx: &mut gpui::TestAppContext) {
        cx.update(|cx| {
            gpui_component::init(cx);
            crate::native_dialog::init(cx);
            let store = sync::Store::open(cx, None, None);
            cx.set_global(store);
        });
        let window = cx.add_window(|_, _| gpui::Empty);
        cx.update(|cx| handle_open_urls(vec!["exponential://new".into()], cx));
        cx.run_until_parked();
        assert!(OPENED_NEW_COMPOSER.with(|o| o.get()), "the + opened no composer");
        let open = window.update(cx, |_, window, cx| crate::native_dialog::dialog_size(window, cx).is_some()).unwrap();
        assert!(open, "the composer is the window's dialog");
    }

    /// #EDE-65 J3: eDE's new-issue button on a Local desktop sends
    /// `new-issue/<desktop id>`: the app (on an account, or another
    /// desktop) opens that desktop and its new-issue page on its board.
    #[gpui::test]
    fn the_new_issue_link_opens_on_its_local_desktop(cx: &mut gpui::TestAppContext) {
        cx.executor().allow_parking();
        let dir = crate::test_home::tempdir().unwrap();
        let path = dir.path().to_path_buf();
        let (first, work) = {
            let mut desktops = elocal::Desktops::open(&path).unwrap();
            let first = desktops.current().unwrap().to_string();
            (first, desktops.create("Work").unwrap().id)
        };
        cx.update(|cx| {
            // The new-issue page is THE New composer (#EXP-2696): it reads the theme.
            gpui_component::init(cx);
            let store = sync::Store::open(cx, None, None);
            cx.set_global(store);
            crate::local_desktops::install(path, cx);
            assert!(crate::local_desktops::enter(&first, cx));
        });
        let _window = cx.add_window_view(|_, _| gpui::Empty);
        cx.update(|cx| handle_open_urls(vec![format!("exponential://new-issue/{work}")], cx));
        cx.update(|cx| assert_eq!(crate::local_desktops::open_id(cx).as_deref(), Some(work.as_str())));
        let board = cx.update(|cx| Store::global(cx).collections().boards_in_team(&work, cx).first().map(|b| b.id.clone()));
        for _ in 0..200 {
            cx.executor().advance_clock(ISSUE_LINK_TICK);
            cx.run_until_parked();
            if opened_new_issue().is_some() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        let board = board.or_else(|| cx.update(|cx| Store::global(cx).collections().boards_in_team(&work, cx).first().map(|b| b.id.clone())));
        assert!(board.is_some());
        assert_eq!(opened_new_issue(), board);
        std::mem::forget(dir);
    }
}
