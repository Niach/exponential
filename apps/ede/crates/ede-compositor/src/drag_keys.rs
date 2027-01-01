//! #AOS-28: Ctrl copies and Shift moves what the person drags, pressed
//! before or during it. The source then offers that action alone, so the
//! window under the drag hears it whatever it would rather do (GTK 3 asks
//! nobody else); without a key that window has its preference.

use std::{
    any::Any,
    os::fd::OwnedFd,
    sync::{
        atomic::{AtomicU8, Ordering},
        Arc,
    },
};

use smithay::{
    input::dnd::{DndAction, Source, SourceMetadata},
    utils::IsAlive,
};

use crate::state::Ede;

/// What the keys held ask for, shared with the drag under way.
#[derive(Debug, Clone, Default)]
pub struct DragKeys(Arc<AtomicU8>);

const COPY: u8 = 1;
const MOVE: u8 = 2;

impl DragKeys {
    /// `true` = it changed.
    fn set(&self, ctrl: bool, shift: bool) -> bool {
        let asks = match (ctrl, shift) {
            (true, false) => COPY,
            (false, true) => MOVE,
            _ => 0,
        };
        self.0.swap(asks, Ordering::Relaxed) != asks
    }

    fn asks(&self) -> Option<DndAction> {
        match self.0.load(Ordering::Relaxed) {
            COPY => Some(DndAction::Copy),
            MOVE => Some(DndAction::Move),
            _ => None,
        }
    }

    fn dragging(&self) -> bool {
        Arc::strong_count(&self.0) > 1
    }
}

/// A drag's source that offers what the keys ask for.
pub struct KeyedSource<S> {
    source: S,
    keys: DragKeys,
}

impl<S: Source> IsAlive for KeyedSource<S> {
    fn alive(&self) -> bool {
        self.source.alive()
    }
}

impl<S: Source> Source for KeyedSource<S> {
    fn is_client_local(&self, target: &dyn Any) -> bool {
        self.source.is_client_local(target)
    }

    fn metadata(&self) -> Option<SourceMetadata> {
        let mut metadata = self.source.metadata()?;
        if let Some(asked) = self.keys.asks().filter(|a| metadata.dnd_actions.contains(a)) {
            metadata.dnd_actions.retain(|a| *a == asked);
        }
        Some(metadata)
    }

    fn accepted(&self, mime_type: Option<String>) {
        self.source.accepted(mime_type);
    }

    fn choose_action(&self, action: DndAction) {
        self.source.choose_action(action);
    }

    fn send(&self, mime_type: &str, fd: OwnedFd) {
        self.source.send(mime_type, fd);
    }

    fn drop_performed(&self) {
        self.source.drop_performed();
    }

    fn cancel(&self) {
        self.source.cancel();
    }

    fn finished(&self) {
        self.source.finished();
    }
}

impl Ede {
    /// A drag of the person's begins.
    pub(crate) fn keyed_source<S: Source>(&self, source: S) -> KeyedSource<S> {
        KeyedSource { source, keys: self.drag_keys.clone() }
    }

    /// The person's modifiers may have changed: the window under a drag
    /// hears it at once, as with a motion on the spot.
    pub(crate) fn drag_keys_changed(&mut self, time: u32) {
        let mods = self.desk.seat.get_keyboard().unwrap().modifier_state();
        if self.drag_keys.set(mods.ctrl, mods.shift) && self.drag_keys.dragging() {
            let at = self.desk.seat.get_pointer().unwrap().current_location();
            self.pointer_motion_to(at, time);
        }
    }
}
