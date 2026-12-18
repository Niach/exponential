//! # Exponential UI core (VAPP-86)
//!
//! The engine every native Exponential UI painter (gpui, SwiftUI, Compose)
//! runs on: an [A2UI](https://a2ui.org) surface comes in as messages, the
//! **reducer** turns the flat component list into ONE normalized tree in the
//! core vocabulary (the A2UI basic catalog mapped onto it, macros expanded
//! through the generated table, extension catalogs validated and their
//! natives passed through as `Extension` nodes), the **theme** resolves every
//! `$token` reference and per-part recipe into concrete visuals, **taffy**
//! lays the tree out against the surface width with a batched two-phase text
//! measurement that crosses the FFI at most three times per pass (sizes AND
//! first baselines), **overlay layers** (dialogs, drawers, popovers,
//! tooltips, menus and submenus, the Select / picker popups, the toast band)
//! get their own roots placed against the viewport, an anchor or a point,
//! and windowed `List`s / `Table`s lay out only the visible rows. Nodes live
//! in stable slots reconciled by id, so a data write, a tab switch or a
//! scroll touches only what changed (`NodeDelta`). The painter receives flat
//! `PlacedNode`s with RESOLVED visuals and paints; it never reads the
//! catalog or the theme.
//!
//! Round 1 (`packages/exponential-ui/docs/round-1-contract.md`): bound macro
//! inputs evaluate at bind time (`data::bind_tree`, `data::run_action`),
//! style conditions (`conditions`), the new style keys, responsive props,
//! the locale / strings / code / chart / a11y contracts (`locale`,
//! `strings`, `code`, `chart`, `a11y`), surface settings (mode incl.
//! `system`, density, contrast, font scale, safe-area insets).
//!
//! Round 2 (`docs/round-2-contract.md`): templates LIFTED out of the tree
//! (`ReduceResult::templates`), `#<index>` keys and accumulated instance
//! suffixes, a host [`format::Formatter`] (default: the English fallback),
//! display strings, per-node direction and physical text alignment
//! (`direction`), keyframe animations (`animation`), the Resizable
//! arithmetic (`resizable`) and native, one-axis windowing with sections,
//! sticky headers, unbounded lists and `scrollToIndex` (`list`),
//! `position: sticky`, `backdropBlur` and the shared layout numbers
//! (`layout`).
//!
//! The TypeScript reference implementation lives in `packages/exponential-ui`
//! (`@exponential_app/eui`); both replay the same fixtures byte for byte, and
//! the catalog, macro table and built-in themes are embedded here from the
//! same generator (`src/generated`).
//!
//! The coarse mobile facade is the sibling crate `exponential-ui-ffi`.

#![forbid(unsafe_op_in_unsafe_fn)]

pub mod generated;

/// VAPP-103: run one step of a recursive pass with at least 64 KB of stack
/// left, else on a fresh 1 MB segment: the recursion never ends in the
/// guard page, however the tree nests.
#[inline]
pub(crate) fn deep<R>(f: impl FnOnce() -> R) -> R {
    stack::maybe_grow(64 * 1024, 1024 * 1024, f)
}

/// VAPP-103: run a whole pass (a reduce, a rebuild, a layout) with at
/// least [`PASS_STACK`] of stack, else on a fresh 8 MB segment (mapped
/// lazily). A `maxDepth`-deep pass takes ~400 KB in a release build, so a
/// host thread of 1 MB (the Linux JVM's and ART's default) never switches:
/// a host callback (the formatter, the measurer, the shaper) must run on
/// the host's OWN stack. The JVM refuses an upcall whose stack pointer lies
/// below its thread's stack (Linux maps a new segment there) with a
/// StackOverflowError that JNA swallows into an empty answer: every
/// formatted number was blank on Linux. Smaller threads (an iOS secondary
/// thread has 512 KB) still get the segment. One check per pass, so the
/// per-level [`deep`] rarely switches.
#[inline]
pub(crate) fn roomy<R>(f: impl FnOnce() -> R) -> R {
    stack::maybe_grow(PASS_STACK, 8 * 1024 * 1024, f)
}

/// The stack a pass asks for before it runs on its own segment ([`roomy`]).
pub(crate) const PASS_STACK: usize = 512 * 1024;

pub(crate) mod stack;

pub mod a11y;
pub mod animation;
pub mod avatar;
pub mod basic_map;
pub mod bench;
pub mod catalog;
pub mod chart;
pub mod ci_log;
pub mod code;
pub mod conditions;
pub mod count_badge;
pub mod data;
pub mod data_viz;
pub mod cel;
pub mod dates;
pub mod diff_view;
pub mod direction;
pub mod embed;
pub mod engine;
pub mod expr;
pub mod extension;
pub mod focus;
pub mod fold;
pub mod forced;
pub mod tree;
pub mod format;
pub mod format_template;
pub mod functions;
pub mod geometry;
pub mod graph;
pub mod hold;
pub mod host;
pub mod ident;
pub mod job_graph;
pub mod json;
pub mod layout;
pub mod layout_tree;
pub mod limits;
pub mod list;
pub mod list_reorder;
pub mod locale;
pub mod macros;
pub mod measure;
pub mod menu_preview;
pub mod overlay;
pub mod qr_code;
pub mod read_only;
pub mod recipes;
pub mod reducer;
pub mod regex;
pub mod resizable;
pub mod segmented;
pub mod select_picker;
pub mod style;
pub mod strings;
pub mod style_check;
pub mod surface;
pub mod swipe;
pub mod table_fit;
pub mod text_highlight;
pub mod text_runs;
pub mod text_truncate;
pub mod tabs_strip;
pub mod tab_indicator;
pub mod theme;
pub mod text_shimmer;
pub mod voice_wave;
pub mod zoom;
pub mod themes;
pub mod tracks;
pub mod tree_guides;
pub mod types;
pub mod validate;

#[cfg(feature = "shaping")]
pub mod shaping;

/// #AXC-12: the Express inference format (`express` feature).
#[cfg(feature = "express")]
pub mod express;

pub use catalog::{
    is_known_token, parse_token_ref, CatalogView, A2UI_BASIC_CATALOG_ID, CORE_CATALOG_ID,
    CORE_LITE_CATALOG_ID, CORE_MICRO_CATALOG_ID, UNKNOWN_COMPONENT,
};
pub use taffy;
pub use types::*;
