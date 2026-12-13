//! EXP-1037 — the launcher composer in a DIALOG (the desktop half of the ×4
//! rule).
//!
//! Every play button used to NAVIGATE to Home with a
//! [`ChatSeed`], where the subject showed up as a small badge inside the
//! composer card — so people did not realise a second press was still needed.
//! A seed that carries a SUBJECT now opens the SAME composer, prefilled, in
//! its own window: the headline says what is about to run and the send is the
//! only thing left to do. A subject-less start (the rail's Home entry) still
//! opens Home (EXP-1294: a sent dialog closes and lands its opener on the new
//! session's root).
//!
//! This file is only the WINDOW HOST: the composer, its pickers, its launch
//! options and its start paths are
//! [`ChatScreenView`] in its `Dialog` presentation — one composer, two
//! presentations, no second implementation.
//!
//! #EXP-2696 (new-composer.json `presentation`): the dialog IS THE New
//! composer FLOATING: `floatingWidth` wide, `topOffset` from the top over the
//! scrim, chromeless (its own top row carries expand and close); `expand`
//! grows it to `expandedWidth` and most of the height.

use gpui::{px, size, App, AppContext as _, Window};

use crate::chat_screen::{self, ChatScreenView};
use crate::native_dialog::{self, DialogContent, DialogSpec};
use crate::navigation::{self, ChatSeed};

/// #EXP-2696: the floating composer's width (new-composer.json
/// `presentation.floatingWidth`), never wider than the window allows.
fn dialog_w() -> f32 {
    domain::new_composer::NEW_COMPOSER.presentation.floating_width
}
/// Its opening height: the title bar, the headline, the agent row (EXP-1451:
/// its label line, the circles and `rowToCard`), the card, the options row
/// and one line of room for a note — the compact first frame. EXP-1155: from
/// there the window FOLLOWS its content (`ChatScreenView::fit_dialog`): an
/// action's typed input rows or an image strip grow
/// it downward instead of hiding behind a scrollbar, up to
/// [`DIALOG_MAX_FRACTION`] of the opener; past that only the parameter bands
/// (issue chips, action inputs) scroll.
const DIALOG_H: f32 = 338.;
/// EXP-1155: the content-height cap, as a share of the opener's height.
const DIALOG_MAX_FRACTION: f32 = 0.85;
/// EXP-1155: the window's top edge, as a share of the opener's height — a
/// window that grows downward cannot open centered.
const DIALOG_TOP: f32 = 0.08;
/// The resize floor (the card alone still fits).
const DIALOG_MIN_H: f32 = 240.;

/// Open the composer prefilled with `seed`. Called from the ONE funnel
/// (`navigation::navigate_to_chat_inner`), never from the play buttons
/// themselves.
pub(crate) fn open(window: &mut Window, cx: &mut App, seed: ChatSeed) {
    open_new(window, cx, seed);
}

/// #EXP-2696: THE New composer, floating (the New button, a play button, a
/// New issue opener, the draft toast's Reopen).
pub(crate) fn open_new(window: &mut Window, cx: &mut App, seed: ChatSeed) {
    // The dialog is its own window, so it gets its own `Navigation` — seed
    // its team from the opener's, or the composer would resolve the last
    // PERSISTED team instead of the one the ▶ was pressed in.
    let opener_id = window.window_handle().window_id();
    let viewport = window.viewport_size();
    let grow_cap = viewport.height * DIALOG_MAX_FRACTION;
    let max_height = grow_cap.min(px(DIALOG_H));
    let min_height = px(DIALOG_MIN_H).min(max_height);
    // new-composer.json `presentation.topOffset`, as the panel's top share.
    let top = domain::new_composer::NEW_COMPOSER.presentation.top_offset / f32::from(viewport.height).max(1.);
    let spec = DialogSpec::new(
        domain::contract::COMPOSER_UI_DIALOG_TITLE,
        size(px(dialog_w()), max_height),
    )
    .resizable(size(px(520.), min_height))
    .chromeless()
    .anchor_top(top.clamp(0., DIALOG_TOP.max(0.3)));
    native_dialog::open_dialog_window(window, cx, spec, move |window, cx| {
        navigation::seed_window_team(window, cx, opener_id);
        let view = cx.new(|cx| ChatScreenView::dialog(seed, grow_cap, window, cx));
        // EXP-862: a pinned action row lights up while its run is composed —
        // the seed no longer passes through the nav, so the open dialog is
        // the answer (`chat_screen::dialog_action_id`).
        chat_screen::register_open_dialog(&view, cx);
        let busy = view.clone();
        DialogContent::new(view)
            // #EXP-2696: the composer's own top row closes it.
            .padless()
            // The composer owns its own scrolling: the window follows the
            // launcher (EXP-1155), and past the cap the options row and the
            // blocker note must stay reachable.
            .self_scrolling()
            // A start is in flight (images uploading, `coding::prepare`
            // running): closing the window would drop the view the launch
            // reports back to. `after_started` closes it on success.
            .can_close(move |cx| !busy.read(cx).starting())
    });
}

/// #EXP-2696: expand / collapse the floating composer: `expandedWidth` and
/// most of the window's height, or back to `floatingWidth` (its height then
/// follows its content again).
pub(crate) fn set_expanded(expanded: bool, window: &mut Window, cx: &mut App) {
    let Some(current) = crate::native_dialog::dialog_size(window, cx) else {
        return;
    };
    let spec = &domain::new_composer::NEW_COMPOSER.presentation;
    let viewport = window.viewport_size();
    let target = if expanded {
        size(px(spec.expanded_width).min(viewport.width - px(48.)), viewport.height * DIALOG_MAX_FRACTION)
    } else {
        size(px(spec.floating_width).min(viewport.width - px(48.)), current.height.min(px(DIALOG_H)))
    };
    crate::native_dialog::resize_dialog_keeping_top(window, cx, target);
}

/// #EXP-2696: close the floating composer (its close button, Escape): the
/// draft stays (the view's release shows "Draft saved · Reopen").
pub(crate) fn close(window: &mut Window, cx: &mut App) {
    crate::native_dialog::close_dialog_window(window, cx);
}
