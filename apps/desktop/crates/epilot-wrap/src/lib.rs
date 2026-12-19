//! EXP-2784: the GUI wrapper's `ui` port (docs/spec/app-wrappers.md 3.2,
//! 4, 5, 7, 8; the contract is `packages/eengine/fixtures/express-provider.json`,
//! its `ui` section and the `ui` host port).
//!
//! A `provider` package with a port of kind `ui` reads the windows of ONE
//! app, the one its `app` block launches, through the elements its
//! `locators` declare. eengine-provider loads and checks the package, runs
//! the script in its worker and serves the port's host functions
//! (`ui_find`, `ui_names`, `ui_read`, `ui_table`, `ui_exists`,
//! `ui_wait_for`, `ui_expect`) by calling [`UiPort`], which implements its
//! [`eengine_provider::ports::Ui`] trait over epilot-tree.
//!
//! **READ OPS ONLY in this round.** No action exists (`press`, `set_text`,
//! `select`, the action ladder), a package with a ui port declares no
//! effect op (`uiEffectNotYet`), and agents get a ui provider's read ops
//! only until #EXP-2791 (the untrusted-text rule) is done.
//!
//! Where the security-relevant code is, for a reviewer:
//!
//! - **Typed locators**: a script holds a `Locator` value it can make only
//!   with `locator("<declared name>")`, a string literal checked at load
//!   (eengine-provider `body.rs`, `engine.rs` `script_locators`) and again
//!   by the worker and the host at run time (`host.rs` `ui`).
//! - **Resolution** ([`locate`]): every call resolves afresh (no stored
//!   node; one whole read of the window may serve the ui calls of ONE op
//!   call, under the rules of [`port`], #EXP-2840), strictly (exactly one, or any number for `many`), only inside
//!   the wrapped app (another app's nodes, protected nodes and what is
//!   below them are never matched or descended into), scoped to the
//!   `within` parent's subtree, read whole or failing `truncated` ([`locate::walk`], [`locate::MAX_WALK_NODES`]).
//! - **The dialog guard** ([`dialogs`]): an undeclared top-level dialog
//!   still there when the call's auto-wait ends fails it
//!   (`unexpected_dialog`); a declared one is a health state, never
//!   clicked.
//! - **Sanitising** ([`locate::app_text`]): every app-supplied string that
//!   leaves this crate passes `epilot_tree::text::clean`.
//! - **Deadlines** ([`port`]): auto-wait and `ui_wait_for` end inside the
//!   call's deadline; a tree call that hangs is cut by eengine-provider's
//!   `bounded` at the deadline and counted as a hung port call.
//! - **The app** ([`space`]): launched by a [`SpaceHost`] with the
//!   package's pinned language, theme and size; the accessibility
//!   switches are the host's (eDE's compositor sets them); the package
//!   sets no environment variable.
//!   Protected apps stay refused by epilot-tree and the compositor.

pub mod conformance;
pub mod dialogs;
pub mod health;
pub mod locate;
pub mod port;
pub mod space;
#[cfg(target_os = "linux")]
pub mod ede;

pub use health::Health;
pub use port::{process_start, Report, Stopped, UiPort};
pub use space::{launch_env, Launched, ManagedApp, RecordedSpace, SpaceHost, SpaceWindow, SpaceWindows, StaticSpace, ACCESSIBILITY_SWITCHES};
