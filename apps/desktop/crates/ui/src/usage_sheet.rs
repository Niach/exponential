//! EXP-863/EXP-877/EXP-909/EXP-1051 — the per-run usage sheet (this run's
//! context window, the run's account, its rate-limit windows and the other
//! accounts on the host) that the transcript composer's context ring opens.
//! Moved out of `session_screen` so the viewer's footer can host it; the SAME
//! layout the web popover, the iOS sheet and the Android sheet build, section
//! for section.

use std::rc::Rc;

use gpui::{
    div, px, relative, AnyElement, App, Hsla, InteractiveElement as _, IntoElement as _, ParentElement,
    SharedString, StatefulInteractiveElement as _, Styled, Window,
};
use gpui_component::{
    button::Button,
    h_flex,
    v_flex, ActiveTheme as _, Icon, Sizable as _,
};

use crate::controls::WebText as _;
use crate::icons::registry;

/// EXP-863/EXP-909/EXP-1051 — the usage sheet, the SAME layout on all four
/// clients:
///
/// 0. "Context window" — THIS run's own window, and the only place it is more
///    than one number: the headline (`65k / 200k (32%)`), the run's cost and
///    the segmented bar, with the LAYOUT legend one chevron away (one row per
///    layer, `Free` last). It LEADS the sheet because it is the run's own
///    number, and EXP-746's rule still holds — a token count has no percent
///    window of its own, so it never folds into the machine's windows below;
/// 1. the run's ACCOUNT, once: the agent's brand mark, the login's caption,
///    and either its health badge or its plan (muted) — never both, never a
///    second time further down;
/// 2. that account's rate-limit windows, two lines each, dimming to an
///    `as of …` caption once they are no longer current;
/// 3. "Accounts" — ONLY the OTHER logins on the host, each an identity line
///    with an icon-only switch and a mini usage line.
///
/// Sections are separated by hairlines and no sentence appears twice. The
/// windows and the context window are two different quantities (the machine's
/// rate limits, up to a heartbeat stale, vs. this conversation's tokens on
/// the wire), which is why they stay two sections and not one merged list.
///
/// EXP-1051 dropped the footer note: a row's refusal and the switch's one-time
/// cost both ride the switch control's OWN tooltip now, where the control is.
///
/// `windows` is the FALLBACK report — the caller's best guess for the agent
/// on that machine. The run's own login wins whenever its row carries
/// numbers: those are the limits this run actually spends (EXP-875 §2).
///
/// `layout` is the device's `context_layout` state (empty until it publishes
/// one), `legend_open` the viewer's own disclosure state and `on_toggle` the
/// flip — the sheet is a pure render, its state lives on the view that hosts
/// the popover.
pub(crate) fn render_usage_sheet(
    agent: Option<coding::CodingAgent>,
    usage: Option<&steer::SessionUsage>,
    layout: &[steer::ContextSegment],
    legend_open: bool,
    on_toggle: Rc<dyn Fn(&mut Window, &mut App)>,
    windows: Option<&coding::agent_usage::AgentUsage>,
    switch: Option<crate::account_switch::SwitchContext>,
    weekly: Option<&domain::weekly_usage::WeeklyUsageView>,
    cx: &App,
) -> AnyElement {
    let muted = cx.theme().muted_foreground;
    let now_epoch = chrono::Utc::now().timestamp();
    let resolved = switch.as_ref().and_then(|switch| switch.resolve(cx));
    let targets = resolved.as_deref().unwrap_or(&[]);
    let current = targets.iter().find(|target| target.current);
    let mut sections: Vec<AnyElement> = Vec::new();

    // #EXP-2370 (weekly-usage.json): the Exponential AI account's weekly
    // limit FIRST, above the context window.
    sections.extend(weekly.map(|view| render_weekly_section(view, cx)));

    // 0. This run's context window — the bar, and the layout behind it.
    sections.extend(render_context_window(
        usage,
        layout,
        legend_open,
        on_toggle,
        cx,
    ));

    // 1. The run's account, once: brand mark · caption · badge-or-plan.
    if let Some(current) = current {
        let badge = crate::usage_bar::health_badge(current.health, cx);
        // The plan says itself only BEHIND an email — a caption that already
        // IS the plan must not print it twice — and never beside a badge:
        // a broken login's plan is not the thing to read first.
        let plan = current
            .plan
            .clone()
            .filter(|plan| badge.is_none() && plan != &current.caption);
        sections.push(
            h_flex()
                .w_full()
                .min_w_0()
                .items_center()
                .gap_1p5()
                .children(agent.map(|agent| {
                    crate::coding_selects::agent_mark(agent)
                        .with_size(px(crate::surface::PillSize::Sm.glyph()))
                }))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_xs()
                        .font_weight(gpui::FontWeight::MEDIUM)
                        .child(SharedString::from(current.caption.clone())),
                )
                .children(badge)
                .children(plan.map(|plan| {
                    div()
                        .flex_shrink_0()
                        .text_xs()
                        .text_color(muted)
                        .child(SharedString::from(plan))
                }))
                .into_any_element(),
        );
    }

    // 2. That account's windows — its OWN row's numbers, the caller's
    //    fallback only when the row carries none (a machine that reported
    //    just the top-level map, or a device row that has not synced).
    let run_windows = current
        .and_then(|target| target.usage.as_ref())
        .filter(|usage| !usage.windows.is_empty())
        .or_else(|| windows.filter(|usage| !usage.windows.is_empty()));
    match run_windows {
        Some(run_windows) => sections.push(crate::usage_bar::render_usage_windows(
            run_windows,
            now_epoch,
            cx,
        )),
        None => {
            // EXP-862: a signed-in login nothing has read YET is "Checking…"
            // (the ×4 `usage_caption` rule) IN PLACE of the block. #EXP-1791:
            // only while an answer can still come — a host that reported no
            // login for the agent, a signed-out login or an offline host
            // SAYS so instead of checking forever.
            let host_online = switch.as_ref().is_some_and(|switch| switch.host_online(cx));
            let caption = run_windows_caption(current.map(|target| target.health), host_online);
            sections.push(
                div()
                    .text_xs()
                    .text_color(muted)
                    .child(caption)
                    .into_any_element(),
            );
        }
    }

    // 3. The OTHER accounts.
    if let Some(rows) = switch
        .as_ref()
        .and_then(|switch| switch.render_account_rows(targets, cx))
    {
        sections.push(
            v_flex()
                .w_full()
                .min_w_0()
                .gap_2()
                .child(crate::usage_bar::sheet_section_title(
                    crate::account_switch::SECTION_TITLE,
                    cx,
                ))
                .child(rows)
                .into_any_element(),
        );
    }

    let mut sheet = v_flex().w(px(320.)).min_w_0();
    for (index, section) in sections.into_iter().enumerate() {
        let mut slot = div().w_full().min_w_0().py_2();
        if index > 0 {
            slot = slot
                .border_t_1()
                .border_color(theme::tokens::glass::STROKE_ROW.to_hsla());
        }
        sheet = sheet.child(slot.child(section));
    }
    sheet.into_any_element()
}

/// #EXP-1791 — the line the sheet prints where the run's windows go when it
/// has none to draw. "Checking…" only while an answer can still arrive (a
/// healthy login on an online host — the sheet's open already asked it for a
/// read); otherwise the ×4 terminal captions: no login resolved for the run's
/// agent = [`crate::usage_bar::NO_LOGIN_REPORTED`], a signed-out or broken
/// login (its badge already says which) or an offline host = "No usage
/// reported". Before this the sheet said "Checking…" unconditionally, so a
/// run whose login never resolved checked forever.
pub(crate) fn run_windows_caption(
    login: Option<coding::agent_accounts::Health>,
    host_online: bool,
) -> String {
    use coding::agent_accounts::Health;
    use crate::usage_bar::{usage_caption, UsageState};
    let state = match login {
        None => return crate::usage_bar::NO_LOGIN_REPORTED.to_string(),
        Some(Health::SignedOut | Health::NeedsRelogin) => UsageState::None,
        Some(_) if !host_online => UsageState::None,
        Some(_) => UsageState::Checking,
    };
    usage_caption(state, None).unwrap_or_default()
}

/// EXP-877 — the composer footer's CONTEXT RING: a 16px radial meter of how
/// full the run's context window is, in the usual severity tone (muted, amber
/// from 75 %, destructive from 95 % — [`crate::usage_bar::severity`]). It is
/// the trigger for [`render_usage_sheet`], so it is a `Button`, and it says
/// the numbers in its tooltip rather than beside itself: a percentage printed
/// next to a meter of the same percentage is the same fact twice.
///
/// A run with no window to report renders NO ring at all — that is the
/// caller's check ([`crate::usage_bar::context_percent`] is `None`).
///
/// VAPP-90: the ring itself is the SDK's
/// `eui_gpui::controls::context_ring` (tone + tooltip in); the
/// severity tone and the tooltip's `steer::SessionUsage` wording stay here.
pub(crate) fn context_ring(
    id: impl Into<gpui::ElementId>,
    percent: u8,
    usage: Option<&steer::SessionUsage>,
    cx: &App,
) -> Button {
    let tone = crate::usage_bar::severity_color(crate::usage_bar::severity(percent), cx);
    eui_gpui::controls::context_ring(
        id,
        percent,
        tone,
        crate::usage_bar::format_context_usage(usage),
        cx,
    )
}

/// EXP-909 — the windows of ONE login on a machine, off that machine's
/// reported accounts: the profile's own `usage` row, falling back to the
/// top-level `agentUsage[agent]` map only when the resolved profile is the
/// machine's ACTIVE login or no profile could be resolved at all (the device
/// only ever puts the active login's numbers there).
///
/// `account` is the run's account. Resolution is the ×4 rule (§1): the named
/// profile, else the login whose email the machine reports at the top level,
/// else the active one — never `system` by default.
pub(crate) fn account_windows(
    accounts: &coding::agent_accounts::AgentAccounts,
    usage: &coding::agent_usage::AgentUsageMap,
    agent: coding::CodingAgent,
    account: Option<&str>,
) -> Option<coding::agent_usage::AgentUsage> {
    let ambient = || usage.get(agent.id()).cloned();
    let Some(entry) = accounts.get(agent.id()) else {
        return ambient();
    };
    let named = account
        .map(str::trim)
        .filter(|id| !id.is_empty())
        .and_then(|id| entry.profiles.iter().find(|profile| profile.id == id));
    let by_email = || {
        let email = entry.email.as_deref().map(str::trim).filter(|e| !e.is_empty())?;
        entry
            .profiles
            .iter()
            .find(|profile| profile.email.as_deref().map(str::trim) == Some(email))
    };
    let Some(profile) = named
        .or_else(by_email)
        .or_else(|| entry.profiles.iter().find(|profile| profile.active))
    else {
        return ambient();
    };
    profile
        .usage
        .clone()
        .or_else(|| profile.active.then(ambient).flatten())
}

/// Another machine's per-agent windows, off the synced `devices` row — the
/// same jsonb every client reads (the device reports it on heartbeat).
pub(crate) fn device_usage(
    device_id: Option<&str>,
    agent: coding::CodingAgent,
    cx: &App,
) -> Option<coding::agent_usage::AgentUsage> {
    let device_id = device_id?;
    let store = sync::Store::try_global(cx)?;
    let devices = store.collections().devices.read(cx);
    let row = devices
        .iter()
        .find(|row| row.device_id.as_deref() == Some(device_id))?;
    crate::device_settings::parse_agent_map::<coding::agent_usage::AgentUsage>(
        row.agent_usage.as_ref(),
    )
    .remove(agent.id())
}

// ---------------------------------------------------------------------------
// EXP-1051 — the context window block (section 0)
// ---------------------------------------------------------------------------

/// The legend swatch's side, and the bar's height.
const SWATCH: f32 = 10.;
const BAR_H: f32 = 4.;

/// A segment tone → its fill. The hues are the AVATAR palette's (the web's
/// `--avatar-*`), so the bar shares the app's ONE set of identity colours
/// instead of inventing a seventh palette; `neutral` is the glass foreground
/// every meter fills with, and `track` is the bar's own background so a `Free`
/// swatch matches the part of the track nothing painted. An unknown tone reads
/// as `neutral` — an older client draws a layer it cannot colour rather than
/// dropping it out of the geometry.
fn tone_color(tone: &str, cx: &App) -> Hsla {
    use theme::tokens::avatar;
    match tone {
        "orange" => avatar::ORANGE.to_hsla(),
        "yellow" => avatar::YELLOW.to_hsla(),
        "green" => avatar::GREEN.to_hsla(),
        "teal" => avatar::TEAL.to_hsla(),
        "blue" => avatar::BLUE.to_hsla(),
        "violet" => avatar::VIOLET.to_hsla(),
        "pink" => avatar::PINK.to_hsla(),
        "red" => avatar::RED.to_hsla(),
        "track" => theme::tokens::glass::STROKE_STRONG.to_hsla(),
        _ => cx.theme().foreground.opacity(0.30),
    }
}

/// EXP-1051 — the sheet's first section: `Context window` + the headline + the
/// cost on one clickable row, the stacked bar under it, and (once open) the
/// legend. `None` when the run has published no window at all — there is no
/// scale to draw on, and a lone title would be the only thing left.
fn render_context_window(
    usage: Option<&steer::SessionUsage>,
    layout: &[steer::ContextSegment],
    legend_open: bool,
    on_toggle: Rc<dyn Fn(&mut Window, &mut App)>,
    cx: &App,
) -> Option<AnyElement> {
    let view = crate::context_layout::context_window_view(usage, Some(layout))?;
    let muted = cx.theme().muted_foreground;
    let cost = crate::usage_bar::format_usage_cost(usage);

    // The fold row. The chevron TRAILS the numbers: the headline is what the
    // eye goes to, the indicator parks after it (web `chevron="trailing"`).
    let header = h_flex()
        .id("context-window-toggle")
        .role(gpui::Role::Button)
        .aria_label(domain::contract::CONTEXT_LAYOUT_TITLE)
        .aria_expanded(legend_open)
        .w_full()
        .min_w_0()
        .items_center()
        .gap_2()
        .cursor_pointer()
        .child(crate::usage_bar::sheet_section_title(
            domain::contract::CONTEXT_LAYOUT_TITLE,
            cx,
        ))
        .child(div().flex_1().min_w_0())
        .child(
            div()
                .flex_shrink_0()
                .text_xs()
                .child(SharedString::from(view.headline.clone())),
        )
        .children(cost.map(|cost| {
            div()
                .flex_shrink_0()
                .text_2xs()
                .text_color(muted)
                .child(SharedString::from(cost))
        }))
        .child(
            Icon::new(if legend_open {
                registry::UI_CHEVRON_DOWN
            } else {
                registry::UI_CHEVRON_RIGHT
            })
            .xsmall()
            .text_color(muted),
        )
        .on_click(move |_, window, cx| on_toggle(window, cx));

    // The bar. The slices are NEVER scaled to fit: when the device's estimates
    // overshoot the measured total the track CLIPS (`overflow_hidden` over
    // non-shrinking children) rather than rescaling every layer to hide it.
    let mut track = h_flex()
        .relative()
        .w_full()
        .h(px(BAR_H))
        .rounded_full()
        .overflow_hidden()
        .bg(theme::tokens::glass::STROKE_STRONG.to_hsla());
    for slice in &view.bar {
        track = track.child(
            div()
                .h_full()
                .flex_shrink_0()
                .w(relative(slice.percent as f32 / 100.))
                .bg(tone_color(slice.tone, cx)),
        );
    }
    // The three marks the reader measures against: the compaction floor, then
    // the two usage thresholds.
    for tick in view.ticks {
        track = track.child(
            div()
                .absolute()
                .left(relative(f32::from(tick) / 100.))
                .w(px(1.))
                .h_full()
                .bg(cx.theme().background.opacity(0.8)),
        );
    }

    let mut block = v_flex()
        .w_full()
        .min_w_0()
        .gap_1p5()
        .child(header)
        .child(track);

    if legend_open {
        let mut rows = v_flex().w_full().min_w_0();
        for (index, row) in view.legend.iter().enumerate() {
            rows = rows.child(render_legend_row(index, row, cx));
        }
        block = block.child(rows);
    }
    Some(block.into_any_element())
}

/// One legend row: swatch · label · `≈`-prefixed tokens · share. Only the
/// team prompt ACTS rather than reports: the one layer in here a person can
/// shorten, which is Settings → General.
fn render_legend_row(index: usize, row: &crate::context_layout::ContextLegendRow, cx: &App) -> AnyElement {
    let muted = cx.theme().muted_foreground;
    let line = h_flex()
        .w_full()
        .min_w_0()
        .items_center()
        .gap_2()
        .text_xs()
        .child(
            div()
                .flex_shrink_0()
                .size(px(SWATCH))
                .rounded(px(3.))
                .bg(tone_color(row.tone, cx)),
        )
        .child(div().min_w_0().truncate().child(row.label))
        .child(div().flex_1().min_w_0())
        .child(
            div()
                .flex_shrink_0()
                .text_color(muted)
                .child(SharedString::from(format!(
                    "{}{}",
                    if row.estimated { "≈" } else { "" },
                    row.tokens
                ))),
        )
        .child(
            div()
                .flex_shrink_0()
                .w(px(44.))
                .text_right()
                .font_weight(gpui::FontWeight::MEDIUM)
                .child(SharedString::from(row.percent.clone())),
        );
    // What the layer is MADE of, when the device named it — under the label,
    // never beside it: the 320px sheet has no room for a second column.
    let body = v_flex()
        .w_full()
        .min_w_0()
        .gap_0p5()
        .child(line)
        .children(row.detail.clone().map(|detail| {
            div()
                .w_full()
                .min_w_0()
                .truncate()
                .pl(px(SWATCH + 8.))
                .text_2xs()
                .text_color(muted.opacity(0.7))
                .child(SharedString::from(detail))
        }));
    let shell = div()
        .id(("context-legend-row", index))
        .w_full()
        .min_w_0()
        .px_1()
        .py_0p5()
        .rounded_sm();
    match row.key {
        "team" => shell
            .cursor_pointer()
            .hover(|this| this.bg(theme::tokens::glass::FILL_ACTIVE.to_hsla()))
            .on_click(|_, window, cx| {
                crate::navigation::navigate(window, cx, crate::navigation::Screen::Settings);
                crate::sidebar::select_settings_section(
                    window,
                    cx,
                    crate::settings::SettingsSection::General,
                );
            })
            .child(body)
            .into_any_element(),
        _ => shell.child(body).into_any_element(),
    }
}

// ---------------------------------------------------------------------------
// #EXP-2370 — the weekly limit section (weekly-usage.json)
// ---------------------------------------------------------------------------

/// The shared tooltip of a weekly slice or row: the model's label and share,
/// then the reset line.
fn weekly_tooltip(label: String, share: String, resets: String) -> impl Fn(&mut Window, &mut App) -> gpui::AnyView + 'static {
    move |window, cx| {
        let (label, share, resets) = (label.clone(), share.clone(), resets.clone());
        gpui_component::tooltip::Tooltip::element(move |_, cx| {
            v_flex()
                .gap_0p5()
                .child(SharedString::from(format!("{label} · {share}")))
                .child(
                    div()
                        .text_color(cx.theme().muted_foreground)
                        .child(SharedString::from(resets.clone())),
                )
        })
        .build(window, cx)
    }
}

/// THE weekly section: `Weekly limit` with the headline trailing, ONE
/// segmented track (a slice per model, the empty rest = the track), the
/// legend rows (the context legend's row: swatch · label · share) and the
/// muted reset line. Hovering a slice or a row = the shared tooltip.
fn render_weekly_section(view: &domain::weekly_usage::WeeklyUsageView, cx: &App) -> AnyElement {
    let ids = &domain::weekly_usage::WEEKLY_USAGE.test_ids;
    let muted = cx.theme().muted_foreground;
    let header = h_flex()
        .w_full()
        .min_w_0()
        .items_center()
        .gap_2()
        .child(crate::usage_bar::sheet_section_title(view.title.clone(), cx))
        .child(div().flex_1().min_w_0())
        .child(
            div()
                .flex_shrink_0()
                .text_xs()
                .child(SharedString::from(view.headline.clone())),
        );
    // The track: the slices never rescale (the view already clipped them).
    let mut track = h_flex()
        .id(SharedString::from(ids.bar.clone()))
        .relative()
        .w_full()
        .h(px(BAR_H))
        .rounded_full()
        .overflow_hidden()
        .bg(theme::tokens::glass::STROKE_STRONG.to_hsla());
    for (index, slice) in view.bar.iter().enumerate() {
        let row = view.rows.iter().find(|row| row.key == slice.key);
        let tooltip = weekly_tooltip(
            row.map(|row| row.label.clone()).unwrap_or_default(),
            row.map(|row| row.share.clone()).unwrap_or_default(),
            view.resets.clone(),
        );
        track = track.child(
            div()
                .id(("weekly-usage-slice", index))
                .h_full()
                .flex_shrink_0()
                .w(relative(slice.percent as f32 / 100.))
                .bg(tone_color(&slice.tone, cx))
                .tooltip(tooltip),
        );
    }
    let mut rows = v_flex().w_full().min_w_0();
    for (index, row) in view.rows.iter().enumerate() {
        rows = rows.child(
            h_flex()
                .id(SharedString::from(format!("{}-{index}", ids.row)))
                .w_full()
                .min_w_0()
                .px_1()
                .py_0p5()
                .rounded_sm()
                .items_center()
                .gap_2()
                .text_xs()
                .tooltip(weekly_tooltip(row.label.clone(), row.share.clone(), view.resets.clone()))
                .child(
                    div()
                        .flex_shrink_0()
                        .size(px(SWATCH))
                        .rounded(px(3.))
                        .bg(tone_color(&row.tone, cx)),
                )
                .child(div().min_w_0().truncate().child(SharedString::from(row.label.clone())))
                .child(div().flex_1().min_w_0())
                .child(
                    div()
                        .flex_shrink_0()
                        .w(px(44.))
                        .text_right()
                        .font_weight(gpui::FontWeight::MEDIUM)
                        .child(SharedString::from(row.share.clone())),
                ),
        );
    }
    v_flex()
        .id(SharedString::from(ids.section.clone()))
        .w_full()
        .min_w_0()
        .gap_1p5()
        .child(header)
        .child(track)
        .child(rows)
        .child(
            div()
                .text_xs()
                .text_color(muted)
                .child(SharedString::from(view.resets.clone())),
        )
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;
    use coding::agent_accounts::Health;

    /// #EXP-1791: "Checking…" is a beat, never a resting state — every case
    /// where no answer can come says so with the ×4 captions.
    #[test]
    fn the_windows_caption_only_checks_while_an_answer_can_come() {
        assert_eq!(run_windows_caption(Some(Health::Ok), true), "Checking…");
        assert_eq!(run_windows_caption(Some(Health::Unknown), true), "Checking…");
        assert_eq!(run_windows_caption(Some(Health::Ok), false), "No usage reported");
        assert_eq!(run_windows_caption(Some(Health::SignedOut), true), "No usage reported");
        assert_eq!(run_windows_caption(Some(Health::NeedsRelogin), true), "No usage reported");
        assert_eq!(run_windows_caption(None, true), "No login reported");
        assert_eq!(run_windows_caption(None, false), "No login reported");
    }
}
