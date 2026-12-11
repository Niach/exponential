//! #EXP-2700: Tab / Shift-Tab walk the window's tab stops even while
//! nothing is focused.
//!
//! gpui-component's `Root` binds Tab to `focus_next` in its `Root` key
//! context, but a key with no focused element dispatches on the window's
//! root node alone: no context, so the binding never matched and a board's
//! row chips stayed out of reach (a row press focuses nothing). This
//! interceptor takes only that case, a Tab whose dispatch path has no key
//! context at all; anything focused (a text field, an editor, the composer,
//! a genUI surface, a dialog) keeps its own Tab and the `Root` binding.

use gpui::{App, Keystroke, Window};

pub(crate) fn init(cx: &mut App) {
    cx.intercept_keystrokes(|event, window, cx| {
        if event.context_stack.is_empty() {
            if let Some(backwards) = tab_direction(&event.keystroke) {
                walk(backwards, window, cx);
                cx.stop_propagation();
            }
        }
    })
    .detach();
}

/// `Some(backwards)` for a plain Tab or Shift-Tab.
fn tab_direction(keystroke: &Keystroke) -> Option<bool> {
    let m = keystroke.modifiers;
    (keystroke.key == "tab" && !(m.control || m.alt || m.platform || m.function)).then_some(m.shift)
}

fn walk(backwards: bool, window: &mut Window, cx: &mut App) {
    if backwards {
        window.focus_prev(cx);
    } else {
        window.focus_next(cx);
    }
}

#[cfg(test)]
mod tests {
    use super::tab_direction;
    use gpui::Keystroke;

    #[test]
    fn only_plain_tab_and_shift_tab_walk() {
        let of = |k: &'static str| tab_direction(&Keystroke::parse(k).unwrap());
        assert_eq!(of("tab"), Some(false));
        assert_eq!(of("shift-tab"), Some(true));
        assert_eq!(of("ctrl-tab"), None);
        assert_eq!(of("alt-tab"), None);
        assert_eq!(of("enter"), None);
    }
}
