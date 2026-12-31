//! Pictures on a painted screen (`docs/micro-display.md` § Pictures, #ARC-134).
//!
//! The painter never scales or decodes anything but one finished file per
//! picture, so whoever lays the surface out also gets its pictures ready.
//! This module says which ones ([`Wanted`]) and what became of each
//! ([`Picture`]); loading and packing them is the host's.

/// The longest edge of a picture, device px.
pub const MAX_EDGE: i32 = 466;
/// The most pictures on one screen, and their pixels together: an `Image`
/// past either shows its description.
pub const MAX_PICTURES: usize = 4;
pub const MAX_AREA: i64 = 466 * 466;

/// A picture the laid-out surface shows.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Wanted {
    /// The Image's `src`, as it stands in the surface.
    pub src: String,
    /// The size it is painted at, device px: what the file has to have.
    pub w: i32,
    pub h: i32,
    /// The corner radius it is painted with (the file stays rectangular).
    pub r: i32,
}

/// What became of a wanted picture.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Picture {
    /// Not there yet: a quiet plain area in its place.
    #[default]
    Pending,
    /// Ready to be fetched: the op names it by this id.
    Ready(u32),
    /// It won't come: its description as text.
    Failed,
}
