//! #EXP-2370 (weekly-usage.json): THE weekly limit of the Exponential AI
//! account on the desktop — the `billing.weeklyUsage {sessionId}` feed per
//! session (fetched when the usage sheet opens and once a minute while the
//! session's composer is on screen; an error or `null` = nothing draws) and
//! the pure view ([`domain::weekly_usage::weekly_usage_view`]) the usage
//! sheet's weekly section and the Alert over the composer read.

use std::cell::RefCell;
use std::collections::HashMap;
use std::time::{Duration, Instant};

use domain::weekly_usage::{WeeklyUsageFeed, WeeklyUsageView};
use gpui::App;

/// The poll while the session view is visible.
const POLL: Duration = Duration::from_secs(60);
/// A session whose composer has not rendered for this long is off screen:
/// its poll stops (the next render starts a new one).
const UNSEEN: Duration = Duration::from_secs(90);

#[derive(Default)]
struct Entry {
    feed: Option<WeeklyUsageFeed>,
    in_flight: bool,
    polling: bool,
    seen: Option<Instant>,
    /// The views that rendered this session's composer (notified on a change).
    views: Vec<gpui::EntityId>,
}

thread_local! {
    // The main thread's cache (every read and write happens on it); a
    // thread-local instead of a gpui global so the per-frame `watch` pushes
    // no global-observer effect.
    static CACHE: RefCell<HashMap<String, Entry>> = RefCell::new(HashMap::new());
}

/// The session's composer rendered: keep its feed fresh — the first call
/// fetches at once and starts the minute poll, which stops once the composer
/// has gone unseen for [`UNSEEN`].
pub(crate) fn watch(session_id: &str, view: gpui::EntityId, cx: &mut App) {
    let start = CACHE.with(|cache| {
        let mut cache = cache.borrow_mut();
        let entry = cache.entry(session_id.to_string()).or_default();
        entry.seen = Some(Instant::now());
        if !entry.views.contains(&view) {
            entry.views.push(view);
        }
        !std::mem::replace(&mut entry.polling, true)
    });
    if !start {
        return;
    }
    let session_id = session_id.to_string();
    cx.spawn(async move |cx| loop {
        fetch_now(&session_id, cx).await;
        cx.background_executor().timer(POLL).await;
        let visible = CACHE.with(|cache| {
            let mut cache = cache.borrow_mut();
            let Some(entry) = cache.get_mut(&session_id) else { return false };
            let visible = entry.seen.is_some_and(|seen| seen.elapsed() < UNSEEN);
            if !visible {
                entry.polling = false;
            }
            visible
        });
        if !visible {
            break;
        }
    })
    .detach();
}

/// The usage sheet opened: one fresh read (no-op while one is in flight).
pub(crate) fn refresh(session_id: &str, cx: &mut App) {
    let session_id = session_id.to_string();
    cx.spawn(async move |cx| fetch_now(&session_id, cx).await).detach();
}

async fn fetch_now(session_id: &str, cx: &mut gpui::AsyncApp) {
    let busy = CACHE.with(|cache| {
        let mut cache = cache.borrow_mut();
        let entry = cache.entry(session_id.to_string()).or_default();
        std::mem::replace(&mut entry.in_flight, true)
    });
    if busy {
        return;
    }
    let trpc = cx.update(|cx| crate::queries::trpc_client(cx));
    let feed = match trpc {
        Some(trpc) => {
            let id = session_id.to_string();
            cx.background_executor()
                .spawn(async move { api::billing::billing_weekly_usage(&trpc, &id) })
                .await
                .map_err(|err| log::debug!("[ui] billing.weeklyUsage failed (nothing draws): {err}"))
                .ok()
                .flatten()
        }
        None => None,
    };
    let changed = CACHE.with(|cache| {
        let mut cache = cache.borrow_mut();
        let entry = cache.entry(session_id.to_string()).or_default();
        entry.in_flight = false;
        let changed = entry.feed != feed;
        entry.feed = feed;
        changed.then(|| entry.views.clone())
    });
    if let Some(views) = changed {
        cx.update(|cx| {
            for view in views {
                cx.notify(view);
            }
            cx.refresh_windows();
        });
    }
}

/// The weekly view of `session_id` now (`None` = nothing draws).
pub(crate) fn view(session_id: &str) -> Option<WeeklyUsageView> {
    let feed = CACHE.with(|cache| cache.borrow().get(session_id).and_then(|entry| entry.feed.clone()))?;
    let now_ms = chrono::Utc::now().timestamp_millis();
    let offset_minutes = i64::from(chrono::Local::now().offset().local_minus_utc()) / 60;
    domain::weekly_usage::weekly_usage_view(Some(&feed), now_ms, offset_minutes)
}

/// Whether the session's Send is walled (`sendDisabled`: the week is used up
/// on the Exponential AI account). Stop still stops.
pub(crate) fn send_disabled(session_id: &str) -> bool {
    view(session_id).is_some_and(|view| view.send_disabled)
}
