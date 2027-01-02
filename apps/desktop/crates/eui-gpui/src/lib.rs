//! # Exponential UI gpui painter (VAPP-90)
//!
//! The desktop painter of the Exponential UI SDK. It uses the core
//! (`exponential-ui`) DIRECTLY — no FFI: the core reduces the A2UI surface,
//! resolves the theme and lays the tree out with taffy against a gpui
//! text-system `Measure`; this crate paints every placed node as an absolute
//! gpui element at the core's frame (nested like the tree so clipping and
//! opacity inherit), never mapping the catalog onto gpui's `Styled` layout.
//!
//! Modules:
//! - [`host`]: the [`host::HostPlugin`] an embedding app provides (icons,
//!   actions, input echoes, URLs, markdown, unknown components).
//! - [`measure`]: the in-process `Measure` over gpui's text system.
//! - [`view`]: [`view::SurfaceView`], the gpui entity that owns a surface.
//! - [`paint`]: the native painters, one per catalog kind + the overlays and
//!   the windowed list.
//! - [`extension`]: the painter trait registered per extension kind.
//! - [`text`]: web-aligned line breaking shared by the measurer and painter.
//! - [`runtime`] + [`transport`] (VAPP-91): the host runtime
//!   ([`runtime::ExponentialHost`]: transport, router, one `SurfaceView` per
//!   surface, sources, functions, policy) and its transports.
//! - [`canvas`] (round 8): the Canvas player (raster + native text ops).
//! - [`media`]: images through the host's media rules (headers).
//! - [`binding`] (#EXP-1629): the native host binding, a host's own screen
//!   (a settings pane) as a document: state → data model, events → optimistic
//!   mutations with toasts, host-owned editors' commits.
//! - [`chrome`] + [`controls`]: the generic glass controls the IDE and the SDK
//!   share, keyed on a host-installed [`chrome::Chrome`].

#![forbid(unsafe_op_in_unsafe_fn)]

#[cfg(feature = "audio")]
pub mod audio;
pub mod binding;
pub mod canvas;
pub mod chrome;
pub mod controls;
pub mod extension;
pub mod fallback;
pub mod host;
pub mod image_menu;
pub mod measure;
pub mod media;
pub mod motion;
pub mod paint;
pub mod picture;
pub mod runtime;
pub mod symbol_fonts;
pub mod text;
pub mod transport;
pub mod view;

/// `EXP_UI_TRACE` (the crate README): the painter prints one line per
/// layout pass and per measure. #EXP-2555: read once; it was looked up in
/// the process environment (under its lock) on every measure of every
/// surface, every frame.
pub(crate) fn trace_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("EXP_UI_TRACE").is_some())
}

pub use eui_core;
