//! #EXP-2628 (`issue-property-select.json`, `domain::issue_property_select`):
//! an issue's Status, Priority and Estimate are picked through THE genUI
//! Select ×4 ([`crate::select_host`]), never a hand-built picker or menu rows:
//! the issue header's chips, the create chips, the row chips, the bulk edit
//! (under the host's own trigger) and the row menu's Status / Priority /
//! Estimate items (at the menu's pointer, like Move to board).

use std::rc::Rc;

use domain::issue_property_select::{
    estimate_select_change, estimate_select_props, priority_select_props, status_select_props, PropertySelectStatus,
};
use domain::statuses::{ResolvedStatus, StatusTint};
use domain::IssuePriority;
use gpui::{AnyElement, App, EntityId, SharedString, Window};

use crate::pickers::{OnPick, StatusPick};
use crate::select_host::{Hosted, OnSelectChange, SelectHost, SelectProps};

/// The team's resolved rows as the Select's status input (value = the
/// group key, so a constructed `builtin:` row picks like a synced one).
pub(crate) fn status_rows(statuses: &[ResolvedStatus]) -> Vec<PropertySelectStatus> {
    statuses
        .iter()
        .map(|status| PropertySelectStatus {
            id: status.group_key.clone(),
            name: status.name.clone(),
            icon: status.glyph.file_name().to_string(),
            color: match &status.tint {
                StatusTint::Hex(hex) => Some(hex.clone()),
                StatusTint::Token(_) => None,
            },
            builtin_key: status.builtin_key.clone(),
        })
        .collect()
}

/// #EXP-2555: `props` runs only when the Select mounts: a row chip's
/// closed Select is its trigger alone, and every board frame used to build
/// the props document (the status rows, the options) of every row's two
/// Selects to throw it away.
fn host(key: SharedString, props: impl FnOnce() -> serde_json::Value + 'static, mount: Hosted, disabled: bool, on_change: OnSelectChange) -> SelectHost {
    let props = SelectProps::Lazy { disabled, build: Box::new(props) };
    SelectHost { element_id: key.clone(), key, props, mount: Some(mount), style: None, open: false, open_on_mount: false, on_change }
}

/// THE Status Select over `statuses` (the rows this surface offers, in
/// display order), `current` = the picked group key. A handle, never a
/// copy: a board frame hands every row the same vocabulary.
pub(crate) fn status_select(
    key: impl Into<SharedString>,
    statuses: Rc<Vec<ResolvedStatus>>,
    current: Option<&str>,
    mount: Hosted,
    disabled: bool,
    on_pick: OnPick<StatusPick>,
) -> AnyElement {
    let (rows, current) = (statuses.clone(), current.map(str::to_string));
    let props = move || status_select_props(&status_rows(&rows), current.as_deref(), false, None);
    let on_change: OnSelectChange = Rc::new(move |value, window, cx| {
        if let Some(status) = statuses.iter().find(|status| status.group_key == value) {
            on_pick(StatusPick::from_resolved(status), window, cx);
        }
    });
    host(key.into(), props, mount, disabled, on_change).render()
}

/// THE Priority Select, `current` = the picked priority (`None` = a bulk
/// edit's mixed selection: nothing marked).
pub(crate) fn priority_select(
    key: impl Into<SharedString>,
    current: Option<IssuePriority>,
    mount: Hosted,
    disabled: bool,
    on_pick: OnPick<IssuePriority>,
) -> AnyElement {
    let props = move || priority_select_props(current.and_then(|priority| priority.as_wire()), None);
    let on_change: OnSelectChange = Rc::new(move |value, window, cx| {
        let priority = IssuePriority::from_wire(&value);
        if priority != IssuePriority::Unknown {
            on_pick(priority, window, cx);
        }
    });
    host(key.into(), props, mount, disabled, on_change).render()
}

/// THE Estimate Select on the team's `scale`; a pick is the points, `None`
/// = No estimate.
pub(crate) fn estimate_select(
    key: impl Into<SharedString>,
    scale: &str,
    current: Option<i64>,
    mount: Hosted,
    on_pick: OnPick<Option<i64>>,
) -> AnyElement {
    let scale = scale.to_string();
    let props = move || estimate_select_props(&scale, current, None);
    let on_change: OnSelectChange = Rc::new(move |value, window, cx| on_pick(estimate_select_change(&value), window, cx));
    host(key.into(), props, mount, false, on_change).render()
}

/// A menu item's pick: `build` mounts its Select (hidden) at the pointer,
/// over the `host` view ([`crate::select_host::open_at_pointer`]).
pub(crate) fn open_at_pointer(
    host: EntityId,
    build: impl Fn(Hosted, &App) -> AnyElement + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    crate::select_host::open_at_pointer(host, Rc::new(build), window, cx);
}
