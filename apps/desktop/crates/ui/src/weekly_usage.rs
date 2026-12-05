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

/// THE dock's limit Alert over the composer (#EXP-2370 weekly-usage.json
/// `alert`; #EXP-2369 the cloud device's `limitAlert` in the same slot): the
/// warning glyph, `title`, `detail` (the reset line on M), then the
/// `(id, label)` actions as buttons in a row (the first primary, the rest
/// outline). `upgrade` opens the pricing page (`upgradeUrl`); `ownAccount` =
/// THE session account switch (`switch`'s picker; `None` = no login
/// reported). `test_id` = the Alert's id (and its buttons' prefix).
pub(crate) fn dock_limit_alert(
    test_id: &str,
    title: String,
    detail: Option<String>,
    actions: Vec<(String, String)>,
    switch: Option<crate::account_switch::SwitchContext>,
    cx: &App,
) -> gpui::AnyElement {
    use gpui::{div, prelude::FluentBuilder as _, ClickEvent, InteractiveElement as _, IntoElement as _, ParentElement as _, SharedString, Styled as _};
    use gpui_component::button::{Button, ButtonVariants as _};
    use gpui_component::{h_flex, v_flex, ActiveTheme as _, Icon, Sizable as _};
    let spec = &*domain::weekly_usage::WEEKLY_USAGE;
    let mut buttons = h_flex().flex_wrap().gap_2().pt_1();
    for (index, (action_id, label)) in actions.into_iter().enumerate() {
        let button = Button::new(SharedString::from(format!("{test_id}-{action_id}"))).small().cursor_pointer().label(label);
        let button = if index == 0 { button.primary() } else { button.outline() };
        let element = if action_id == domain::weekly_usage::ACTION_UPGRADE {
            let url = spec.upgrade_url.clone();
            button
                .on_click(move |_: &ClickEvent, _, cx| {
                    cx.stop_propagation();
                    cx.open_url(&url);
                })
                .into_any_element()
        } else {
            let switch = switch.clone();
            gpui_component::popover::Popover::new(SharedString::from(format!("{test_id}-switch")))
                .p_2()
                .trigger(button)
                .content(move |_, _window, cx| {
                    switch.as_ref().and_then(|switch| switch.render(cx)).unwrap_or_else(|| {
                        div().text_xs().text_color(cx.theme().muted_foreground).child(crate::usage_bar::NO_LOGIN_REPORTED).into_any_element()
                    })
                })
                .into_any_element()
        };
        buttons = buttons.child(element);
    }
    let warning = cx.theme().warning;
    div()
        .id(SharedString::from(test_id.to_string()))
        .w_full()
        .min_w_0()
        .child(
            crate::controls::alert(crate::controls::AlertVariant::Default, Some(Icon::new(crate::icons::registry::UI_WARNING).text_color(warning)), cx).child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_0p5()
                    .child(crate::controls::alert_title(title))
                    .when_some(detail, |this, detail| this.child(div().text_color(cx.theme().muted_foreground).child(SharedString::from(detail))))
                    .child(buttons),
            ),
        )
        .into_any_element()
}

/// The weekly view of `session_id` now (`None` = nothing draws).
pub(crate) fn view(session_id: &str) -> Option<WeeklyUsageView> {
    let feed = CACHE.with(|cache| cache.borrow().get(session_id).and_then(|entry| entry.feed.clone()))?;
    let now_ms = chrono::Utc::now().timestamp_millis();
    let offset_minutes = i64::from(chrono::Local::now().offset().local_minus_utc()) / 60;
    domain::weekly_usage::weekly_usage_view(Some(&feed), now_ms, offset_minutes)
}
