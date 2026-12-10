//! #EXP-2685: a Row's `revealTrailing`. Its trailing controls (the topmost
//! Buttons and Menus of the `trailing` part) are `display: none` until the
//! row is REVEALED: its root hovered or keyboard-focused, keyboard focus on
//! a node inside its trailing part, or a Menu there open. `swap` also hides
//! the trailing part's other items (those holding no control, beside a
//! control) while revealed. It rides the interaction states the painters
//! already report, as a restyle: no data write, no rebuild. The web paints
//! the same rule as CSS (`web/base-css.ts`).

use serde_json::Value;

use super::Surface;
use crate::layout_tree::LNode;

/// What a node is to its Row's reveal.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Role {
    /// Shown only while revealed.
    Control,
    /// Hidden while revealed (`swap` only).
    Rest,
}

/// A node's part in a reveal Row: the Row's root and trailing part slots,
/// its role, and whether the Row swaps.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct RevealRole {
    root: u32,
    trailing: u32,
    role: Role,
    swap: bool,
}

fn is_row_part(n: &LNode, part: &str) -> bool {
    n.owner.is_none() && n.part_query.as_ref().is_some_and(|q| q.component == "Row" && q.part == part)
}

/// A Button or a Menu: what the reveal shows.
fn is_control(n: &LNode) -> bool {
    n.part.is_none() && matches!(n.component.as_str(), "Button" | "Menu")
}

/// The reveal mode of a Row root (`hover` / `swap`), else `None`.
fn mode_of(n: &LNode) -> Option<&str> {
    if !is_row_part(n, "root") {
        return None;
    }
    n.part_query.as_ref()?.props.get("revealTrailing").and_then(Value::as_str).filter(|m| matches!(*m, "hover" | "swap"))
}

impl Surface {
    fn holds_control(&self, slot: u32) -> bool {
        let mut stack = vec![slot];
        while let Some(i) = stack.pop() {
            let Some(n) = self.nodes.get(i as usize) else { continue };
            if !self.live.get(i as usize).copied().unwrap_or(false) {
                continue;
            }
            if is_control(n) {
                return true;
            }
            stack.extend(n.children.iter().copied());
        }
        false
    }

    /// The reveal Row (root slot, trailing part slot) whose trailing part
    /// holds `slot` (or is it).
    fn reveal_row_of(&self, slot: u32) -> Option<(u32, u32)> {
        let mut cur = Some(slot);
        while let Some(i) = cur {
            let n = self.nodes.get(i as usize)?;
            if is_row_part(n, "trailing") {
                let root = n.parent?;
                return mode_of(self.nodes.get(root as usize)?).map(|_| (root, i));
            }
            if is_row_part(n, "root") {
                return None;
            }
            cur = n.parent;
        }
        None
    }

    fn role_of(&self, slot: u32, trailing: u32) -> Option<Role> {
        let n = &self.nodes[slot as usize];
        let parent = n.parent?;
        if slot == trailing {
            return None;
        }
        // Every node between the trailing part and this one is no control.
        let mut cur = parent;
        while cur != trailing {
            let a = &self.nodes[cur as usize];
            if is_control(a) {
                return None;
            }
            cur = a.parent?;
        }
        if is_control(n) {
            return Some(Role::Control);
        }
        if self.holds_control(parent) && !self.holds_control(slot) {
            return Some(Role::Rest);
        }
        None
    }

    fn revealed(&self, root: u32, trailing: u32) -> bool {
        let shown = |id: &str, own: bool| self.interaction_of(id).iter().any(|s| s == "focus-visible" || (own && s == "hover"));
        if shown(&self.nodes[root as usize].id, true) {
            return true;
        }
        let mut stack = vec![trailing];
        while let Some(i) = stack.pop() {
            let n = &self.nodes[i as usize];
            if !self.live.get(i as usize).copied().unwrap_or(false) {
                continue;
            }
            if shown(&n.id, false) || (n.component == "Menu" && n.part.is_none() && self.is_open_now(&n.id)) {
                return true;
            }
            stack.extend(n.children.iter().copied());
        }
        false
    }

    /// Every slot's [`RevealRole`], computed again only when the tree's
    /// structure changed: a node of no reveal Row pays one lookup.
    pub(super) fn refresh_reveal_roles(&mut self) {
        let key = (self.structure_version, self.nodes.len());
        if (self.reveal_roles.0, self.reveal_roles.1) == key {
            return;
        }
        let mut roles = vec![None; self.nodes.len()];
        for (root, n) in self.nodes.iter().enumerate() {
            if !self.live.get(root).copied().unwrap_or(false) {
                continue;
            }
            let Some(mode) = mode_of(n) else { continue };
            let swap = mode == "swap";
            let Some(trailing) = n.children.iter().copied().find(|c| self.nodes.get(*c as usize).is_some_and(|c| is_row_part(c, "trailing"))) else { continue };
            let mut stack = vec![trailing];
            while let Some(i) = stack.pop() {
                let Some(c) = self.nodes.get(i as usize) else { continue };
                stack.extend(c.children.iter().copied());
                if let Some(role) = self.role_of(i, trailing) {
                    roles[i as usize] = Some(RevealRole { root: root as u32, trailing, role, swap });
                }
            }
        }
        self.reveal_roles = (key.0, key.1, roles);
    }

    /// Is `slot` hidden by its Row's reveal right now?
    pub(super) fn reveal_hidden(&self, slot: u32) -> bool {
        let Some(r) = self.reveal_roles.2.get(slot as usize).copied().flatten() else { return false };
        match (r.role, self.revealed(r.root, r.trailing)) {
            (Role::Control, revealed) => !revealed,
            (Role::Rest, revealed) => r.swap && revealed,
        }
    }

    /// `slot`'s states or open changed: restyle the controls and rest items
    /// of the reveal Row it belongs to (as its root or inside its trailing
    /// part).
    pub(super) fn reveal_touch(&mut self, slot: u32) {
        let Some(n) = self.nodes.get(slot as usize) else { return };
        let trailing = if mode_of(n).is_some() {
            n.children.iter().copied().find(|c| self.nodes.get(*c as usize).is_some_and(|c| is_row_part(c, "trailing")))
        } else {
            self.reveal_row_of(slot).map(|(_, t)| t)
        };
        let Some(trailing) = trailing else { return };
        let mut stack = vec![trailing];
        while let Some(i) = stack.pop() {
            let Some(n) = self.nodes.get(i as usize) else { continue };
            stack.extend(n.children.iter().copied());
            if self.role_of(i, trailing).is_some() {
                self.style_dirty.insert(i);
            }
        }
    }

    /// Round 2 hover tracking: a reveal Row's root reports its hover.
    pub(super) fn reveals_on_hover(n: &LNode) -> bool {
        mode_of(n).is_some()
    }
}
