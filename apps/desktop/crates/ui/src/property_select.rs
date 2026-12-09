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
use crate::select_host::{Hosted, OnSelectChange, SelectHost};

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

fn host(key: SharedString, props: serde_json::Value, mount: Hosted, disabled: bool, on_change: OnSelectChange) -> SelectHost {
    let mut props = props;
    if disabled {
        props["disabled"] = serde_json::json!(true);
    }
    SelectHost { element_id: key.clone(), key, props, mount: Some(mount), style: None, open: false, open_on_mount: false, on_change }
}

/// THE Status Select over `statuses` (the rows this surface offers, in
/// display order), `current` = the picked group key.
pub(crate) fn status_select(
    key: impl Into<SharedString>,
    statuses: &[ResolvedStatus],
    current: Option<&str>,
    mount: Hosted,
    disabled: bool,
    on_pick: OnPick<StatusPick>,
) -> AnyElement {
    let props = status_select_props(&status_rows(statuses), current, false, None);
    let picks: Vec<ResolvedStatus> = statuses.to_vec();
    let on_change: OnSelectChange = Rc::new(move |value, window, cx| {
        if let Some(status) = picks.iter().find(|status| status.group_key == value) {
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
    let props = priority_select_props(current.and_then(|priority| priority.as_wire()), None);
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
    let props = estimate_select_props(scale, current, None);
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
