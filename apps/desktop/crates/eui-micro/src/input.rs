//! Taps on a painted screen (`docs/micro-display.md` § Input): the press
//! targets a frame shows, and what makes a tap on an older one stale.

use eui_core::surface::OutEvent;
use serde_json::Value;

use crate::display::{Color, Item, Rect};
use crate::wire::{Element, InputTable};

/// A piece of what a target paints, comparable between frames.
#[derive(Debug, Clone, PartialEq)]
pub enum Painted {
    Item(Item),
    /// An animation (a Spinner, a moving VoiceWave) whatever its phase, or a
    /// picture whether it is there yet or not.
    Animation { rect: Rect, clip: Option<Rect>, color: Color, what: String },
}

/// A visible, enabled node with an `on.press`.
#[derive(Debug, Clone, PartialEq)]
pub struct Target {
    /// Its layout node now.
    pub index: u32,
    pub node: String,
    /// The hit rectangle: device px, clipped.
    pub rect: Rect,
    pub primary: bool,
    /// Every press of it counts ([`crate::MicroSurface::set_repeat`]).
    pub repeat: bool,
    /// The action with its resolved arguments (`Surface::press_action`).
    pub action: Value,
    /// What the node and everything in it paints.
    pub painted: Vec<Painted>,
}

/// The table that names `targets` by their position.
pub fn table(surface: u32, targets: &[Target]) -> InputTable {
    InputTable { surface, elements: targets.iter().enumerate().map(|(i, t)| Element { el: i as u16, rect: t.rect, primary: t.primary, repeat: t.repeat }).collect() }
}

/// Whether a table made from `a` still holds for `b`: every number names the
/// same place, node and action.
pub fn same_table(a: &[Target], b: &[Target]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(a, b)| a.rect == b.rect && a.primary == b.primary && a.repeat == b.repeat && a.node == b.node && a.action == b.action)
}

/// The same table, painting the same content.
pub fn same_content(a: &[Target], b: &[Target]) -> bool {
    same_table(a, b) && a.iter().zip(b).all(|(a, b)| a.painted == b.painted)
}

/// What became of a tap.
#[derive(Debug, Clone, PartialEq)]
pub enum Tap {
    /// Dropped: another surface, or content the person didn't see.
    Stale,
    /// The node's `press` ran; what the host has to do for it.
    Fired(Vec<OutEvent>),
}
