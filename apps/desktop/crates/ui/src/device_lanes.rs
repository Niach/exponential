//! #EXP-2582 THE LANES SECTION (devices-list.json `lanes`): a device's job
//! queue in its settings page, from its doctor's `lanes` (device-doctor.json),
//! drawn as catalog components (Section of Rows, a Badge trailing) through
//! the shared genUI renderer. The rows are `domain::devices_list::lane_rows`
//! (the fixture replay); this file only builds the document.

use std::rc::Rc;
use std::time::Duration;

use domain::devices_list::{lane_rows, LaneEntry, LANES_TITLE};
use eui_gpui::host::ActionEvent;
use eui_gpui::view::SurfaceView;
use gpui::{div, App, Context, Entity, IntoElement, ParentElement as _, Render, Styled as _, WeakEntity, Window};
use serde_json::{json, Value};

use crate::ci_run::{mount, show};

/// How often the elapsed times move while the section shows.
const TICK: Duration = Duration::from_secs(10);

/// The document for `lanes` at `now_ms`; `None` = no section (no queue).
pub(crate) fn lanes_tree(lanes: Option<&[LaneEntry]>, now_ms: i64) -> Option<Value> {
    lanes?;
    let (count, rows) = lane_rows(lanes, now_ms);
    let children: Vec<Value> = rows
        .iter()
        .enumerate()
        .map(|(index, row)| {
            let id = format!("lanes.row.{index}");
            let mut props = json!({"title": row.title, "subtitle": row.subtitle, "icon": row.icon});
            if let Some(meta) = &row.meta {
                props["meta"] = json!(meta);
            }
            let mut node = json!({"id": id, "component": "Row", "props": props});
            if let Some((text, variant)) = &row.badge {
                node["slots"] = json!({"trailing": {"id": format!("{id}.badge"), "component": "Badge", "props": {"text": text, "variant": variant}}});
            }
            node
        })
        .collect();
    Some(json!({
        "id": "lanes",
        "component": "Section",
        "props": {"title": LANES_TITLE, "count": count},
        "children": children,
    }))
}

pub(crate) struct LanesSection {
    lanes: Option<Vec<LaneEntry>>,
    view: Entity<SurfaceView>,
    last: Value,
    ticking: bool,
}

impl LanesSection {
    pub(crate) fn new(surface_id: &str, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let on_action: Rc<dyn Fn(ActionEvent, &mut App)> = Rc::new(|_, _| {});
        let view = mount(surface_id, on_action, window, cx);
        Self { lanes: None, view, last: Value::Null, ticking: false }
    }

    /// The device's doctor (a synced `devices.doctor` value, or the local
    /// report as JSON); every render of the host.
    pub(crate) fn set_doctor(&mut self, doctor: Option<&Value>, cx: &mut Context<Self>) {
        let lanes = domain::devices_list::lane_entries(doctor);
        if lanes != self.lanes {
            self.lanes = lanes;
            cx.notify();
        }
        if self.lanes.is_some() && !self.ticking {
            self.ticking = true;
            cx.spawn(async move |this: WeakEntity<Self>, cx| loop {
                cx.background_executor().timer(TICK).await;
                let Ok(showing) = this.update(cx, |this, cx| {
                    cx.notify();
                    this.lanes.is_some()
                }) else {
                    return;
                };
                if !showing {
                    let _ = this.update(cx, |this, _| this.ticking = false);
                    return;
                }
            })
            .detach();
        }
    }

    pub(crate) fn shows(&self) -> bool {
        self.lanes.is_some()
    }
}

impl Render for LanesSection {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let now_ms = chrono::Utc::now().timestamp_millis();
        let Some(tree) = lanes_tree(self.lanes.as_deref(), now_ms) else {
            return div();
        };
        show(&self.view, &mut self.last, tree, cx);
        div().w_full().min_w_0().child(self.view.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The first `lanes.cases` case as the document: a Section titled Lanes
    /// with the job count, a Row per entry, a Badge trailing the jobs.
    #[test]
    fn lanes_document_is_a_section_of_rows() {
        let fixture: Value =
            serde_json::from_str(include_str!("../../../../../packages/domain-contract/fixtures/devices-list.json")).unwrap();
        let case = &fixture["lanes"]["cases"][0];
        let doctor = json!({"items": [], "lanes": case["input"]["lanes"]});
        let now = chrono::DateTime::parse_from_rfc3339(case["input"]["now"].as_str().unwrap()).unwrap().timestamp_millis();
        let tree = lanes_tree(domain::devices_list::lane_entries(Some(&doctor)).as_deref(), now).unwrap();
        assert_eq!(tree["component"], "Section");
        assert_eq!(tree["props"], json!({"title": "Lanes", "count": 4}));
        let rows = tree["children"].as_array().unwrap();
        assert_eq!(rows.len(), 6);
        assert_eq!(rows[0]["props"], json!({"title": "heavy", "subtitle": "d4ef444c", "icon": "cpu", "meta": "12m"}));
        assert_eq!(rows[0]["slots"]["trailing"]["props"], json!({"text": "Running", "variant": "secondary"}));
        assert_eq!(rows[5]["props"], json!({"title": "android", "subtitle": "Free", "icon": "smartphone"}));
        assert!(rows[5].get("slots").is_none());
        let nested: Result<eui_core::NestedNode, _> = serde_json::from_value(tree);
        assert!(nested.is_ok(), "the document parses as catalog components");
        assert!(lanes_tree(None, now).is_none(), "no queue, no section");
    }
}
