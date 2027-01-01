//! #EXP-2582 THE LANES SECTION (devices-list.json `lanes`): a device's job
//! queue in its settings page, from its doctor's `lanes` (device-doctor.json),
//! drawn as catalog components (Section of Rows, a Badge trailing) through
//! the shared genUI renderer (#EDE-359: inside the device page's one
//! document). The rows are `domain::devices_list::lane_rows`
//! (the fixture replay); this file only builds the document.

use domain::devices_list::{lane_rows, LaneEntry, LANES_TITLE};
use serde_json::{json, Value};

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
