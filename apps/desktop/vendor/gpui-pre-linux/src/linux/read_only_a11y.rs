//! Exponential patch (#EDE-322): an accessibility tree that is read and
//! never acted on. Exponential Desktop's sealed prompts (the lock screen,
//! the polkit prompt, consent, the share chooser) keep their tree on the
//! accessibility bus, so a screen reader reads them, but no request from
//! the bus acts on them: `Focus` (AT-SPI `Component.GrabFocus`), `Click`
//! (`Action.DoAction`), `SetValue`, text selection and every other
//! `accesskit::Action` is dropped before gpui sees it. Any process of the
//! person's user can be an AT-SPI client; a prompt must answer to the
//! person's own keys and pointer only.

use std::sync::atomic::{AtomicBool, Ordering};

static REFUSED: AtomicBool = AtomicBool::new(false);

/// From now on, for the rest of this process, every window drops every
/// action request from the accessibility bus; the tree is still exported.
/// One way: nothing turns it off again.
pub fn refuse_accessibility_actions() {
    REFUSED.store(true, Ordering::SeqCst);
}

/// `request` reaches the window's handler: false once
/// [`refuse_accessibility_actions`] was called.
#[allow(dead_code)]
pub(crate) fn admits(request: &accesskit::ActionRequest) -> bool {
    if REFUSED.load(Ordering::SeqCst) {
        log::warn!("an accessibility action was refused: {:?} on {:?}", request.action, request.target_node);
        return false;
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn once_refused_no_action_reaches_the_window() {
        let request = |action| accesskit::ActionRequest { action, target_tree: accesskit::TreeId::ROOT, target_node: accesskit::NodeId(7), data: None };
        assert!(admits(&request(accesskit::Action::Focus)), "admitted until refused");
        refuse_accessibility_actions();
        for action in [accesskit::Action::Focus, accesskit::Action::Click, accesskit::Action::SetValue, accesskit::Action::Blur, accesskit::Action::ReplaceSelectedText, accesskit::Action::SetTextSelection] {
            assert!(!admits(&request(action)), "{action:?}");
        }
    }
}
