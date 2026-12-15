//! THE DIALOG GUARD (security-relevant; app-wrappers.md 4.3).
//!
//! Toolkits expose no modal state (measured), so the guard looks at the
//! app's top-level windows before every resolution and on every poll of
//! an auto-wait:
//!
//! - a top-level of role `Dialog`, `AlertDialog` or `Alert` is a dialog,
//!   whatever its name (a dialog named like the main window too);
//! - any other top-level that is not a main window (the `app` block's
//!   `window` name; the loader refuses a pattern that matches everything)
//!   is judged like a dialog;
//! - only shown ones count (`showing` or `visible`, or no states at all,
//!   as a recording may say nothing): a toolkit keeps closed windows;
//! - an UNDECLARED dialog fails the call (`unexpected_dialog`, with its
//!   sanitised name) if it is still there when the call's auto-wait ends:
//!   a tooltip or splash that goes away does not;
//! - a dialog is declared by its window's name, or (an unnamed tooltip or
//!   menu) by a popup role (the loader allows no other role there);
//! - a declared one means what the package says: `ignore` lets the call
//!   go on; `needs_login` and `update_available` fail it with that code
//!   and become the instance's health. Nothing is ever clicked.

use eengine_provider::body::{DialogMeaning, UiSpec};
use eengine_provider::{UiCode, UiFailure};
use epilot_tree::{text, Role, State, WindowNode};

use crate::locate::{app_text, role_name, SEEN_TEXT};

/// Whether a top-level window is a dialog the guard must judge: every
/// shown top-level but the main windows. The role comes first: a dialog
/// named like the main window is still a dialog.
pub fn is_dialog(ui: &UiSpec, window: &WindowNode) -> bool {
    // A window the toolkit keeps but does not show is not open.
    let shown = window.states.is_empty() || window.states.iter().any(|s| matches!(s, State::Showing | State::Visible));
    if !shown {
        return false;
    }
    if matches!(window.role, Role::Dialog | Role::AlertDialog | Role::Alert) {
        return true;
    }
    !is_main(ui, window)
}

/// A main window: not of a dialog role, named by the `app` block's `window`.
pub fn is_main(ui: &UiSpec, window: &WindowNode) -> bool {
    !matches!(window.role, Role::Dialog | Role::AlertDialog | Role::Alert) && ui.app.window.matches(&app_text(&window.name), &Default::default())
}

/// The guard over the app's top-level windows: `Ok` = the call may go on.
pub fn check(ui: &UiSpec, windows: &[WindowNode]) -> Result<(), UiFailure> {
    let mut meaning: Option<(UiCode, String)> = None;
    for window in windows.iter().filter(|w| is_dialog(ui, w)) {
        let name = app_text(&window.name);
        let shown = text::clean(&window.name, SEEN_TEXT);
        let role = role_name(window.role);
        let declared = |d: &&eengine_provider::body::DialogDef| d.window.as_ref().is_some_and(|w| w.matches(&name, &Default::default())) || d.role.as_deref() == Some(role.as_str());
        match ui.dialogs.values().find(declared) {
            None => return Err(UiFailure { code: UiCode::UnexpectedDialog, locator: None, seen: Vec::new(), dialog: Some(shown), detail: None }),
            Some(d) => match d.means {
                DialogMeaning::Ignore => {}
                DialogMeaning::NeedsLogin => meaning = meaning.or(Some((UiCode::NeedsLogin, shown))),
                DialogMeaning::UpdateAvailable => meaning = meaning.or(Some((UiCode::UpdateAvailable, shown))),
            },
        }
    }
    match meaning {
        Some((code, dialog)) => Err(UiFailure { code, locator: None, seen: Vec::new(), dialog: Some(dialog), detail: None }),
        None => Ok(()),
    }
}
