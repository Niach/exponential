//! `arcos-compositor`: eDE's Wayland compositor, built on smithay.
//!
//! Floating windows (Mint-like) with magnetic edges and edge tiling,
//! workspaces, xdg-shell, wlr-layer-shell, fractional scale, damage-tracked
//! rendering, and a config file (outputs: mode, scale, position).
//! ext-session-lock, idle notify/inhibit, input methods, and protected
//! surfaces that are never captured, lent or driven. `ede-protocol`, the
//! control socket with capability tokens ([`ipc`]); the hotkeys the shell
//! answers ([`hotkeys`]); the person's input held out while an agent
//! drives the seat ([`hold`]).
//! Backends: `winit` (nested, for development), `udev` (the real session:
//! DRM/KMS + libinput, feature `udev`) and `headless` (CI).

pub mod backend;
pub mod clipboard;
pub mod config;
pub mod consent;
pub mod desk;
pub mod dialogs;
pub mod doctor;
pub mod drag_keys;
pub mod fallback;
pub mod focus;
pub mod foreign;
pub mod frames;
pub mod gamma;
pub mod grabs;
pub mod gtk_shell;
pub mod helpers;
mod handlers;
pub mod hold;
pub mod hot_corners;
pub mod hotkeys;
pub mod idle;
pub mod input;
pub mod input_method_run;
pub mod ipc;
pub mod keymap;
pub mod keysym;
pub mod launch;
pub mod layout;
#[cfg(any(feature = "udev", test))]
mod libinput_log;
pub mod lock;
pub mod logind;
pub mod minimize;
pub mod motion;
mod shadow;
pub mod outputs;
pub mod outputs_off;
pub mod peer;
pub mod pointer_devices;
pub mod pointer_keep;
pub mod popup_namespace;
pub mod priority;
pub mod protected;
pub mod recovery;
pub mod scaling;
pub mod prompts;
pub mod secret;
pub mod screen_pick;
pub mod screen_gate;
pub mod screencopy;
pub mod sealed;
pub mod virtual_input;
pub mod services;
pub mod typing_aids;
pub mod signed;
pub mod shortcuts;
pub mod spaces;
pub mod state;
pub mod text;
pub mod window_menu;
mod windows_back;
pub mod workspaces;
pub mod xauth;
pub mod zoom;

pub use config::Config;
/// #EDE-172 (P3): who sees the virtual keyboard and input-method managers.
pub use handlers::input_method::InputMethods;
pub use state::Ede;
