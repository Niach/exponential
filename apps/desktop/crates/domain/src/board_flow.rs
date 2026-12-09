//! #EXP-2583 (`packages/domain-contract/fixtures/board-flow.json`): a board's
//! Flow page as THE genUI tree (Segmented weeks, three StatTiles, one line
//! Chart), node for node web's `apps/web/src/lib/board-flow-view.ts`;
//! `viewCases` replayed below.

use serde::Deserialize;
use serde_json::{json, Value};

const FIXTURE: &str = include_str!("../../../../../packages/domain-contract/fixtures/board-flow.json");

/// The page's title (copy.title).
pub const TITLE: &str = "Flow";
/// The weeks switcher's change event.
pub const EVENT_WEEKS: &str = "flow-weeks";
pub const DEFAULT_WEEKS: u32 = 12;
pub const WEEK_OPTIONS: [u32; 3] = [4, 12, 26];
const CHART_HEIGHT: u32 = 240;
const PHONE_LABEL_EVERY: usize = 3;
const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];

/// One week of tRPC `boards.flow`.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct FlowWeek {
    pub week_start: String,
    pub created: u32,
    pub closed: u32,
    pub open: u32,
}

/// A week's Monday (`yyyy-mm-dd`) as `d MMM`.
pub fn week_label(week_start: &str) -> String {
    let mut parts = week_start.split('-').skip(1);
    let month = parts.next().and_then(|m| m.parse::<usize>().ok()).unwrap_or(1).clamp(1, 12);
    let day = parts.next().and_then(|d| d.parse::<u32>().ok()).unwrap_or(1);
    format!("{day} {}", MONTHS[month - 1])
}

/// THE tree for `flow` over `weeks` (`phone`: every third label from the newest).
pub fn tree(flow: &[FlowWeek], weeks: u32, phone: bool) -> Value {
    let tile = |id: &str, label: &str, value: u32| json!({"id": id, "component": "StatTile", "props": {"label": label, "value": value.to_string()}});
    let n = flow.len();
    let categories: Vec<String> = flow
        .iter()
        .enumerate()
        .map(|(i, week)| if !phone || (n - 1 - i) % PHONE_LABEL_EVERY == 0 { week_label(&week.week_start) } else { String::new() })
        .collect();
    json!({
        "id": "flow",
        "component": "Stack",
        "props": {"gap": "md"},
        "children": [
            {
                "id": "flow-range",
                "component": "Segmented",
                "props": {
                    "items": WEEK_OPTIONS.iter().map(|n| json!({"label": format!("{n} weeks"), "value": n.to_string()})).collect::<Vec<_>>(),
                    "value": weeks.to_string(),
                },
                "on": {"change": {"event": {"name": EVENT_WEEKS}}},
            },
            {
                "id": "flow-tiles",
                "component": "Grid",
                "props": {"columns": {"base": 3}},
                "children": [
                    tile("flow-created", "Created", flow.iter().map(|w| w.created).sum()),
                    tile("flow-closed", "Closed", flow.iter().map(|w| w.closed).sum()),
                    tile("flow-open", "Open now", flow.last().map(|w| w.open).unwrap_or(0)),
                ],
            },
            {
                "id": "flow-chart",
                "component": "Chart",
                "props": {
                    "kind": "line",
                    "categories": categories,
                    "series": [
                        {"name": "Created", "values": flow.iter().map(|w| w.created).collect::<Vec<_>>(), "tone": "primary"},
                        {"name": "Closed", "values": flow.iter().map(|w| w.closed).collect::<Vec<_>>(), "tone": "success"},
                    ],
                    "showLegend": true,
                    "height": CHART_HEIGHT,
                },
            },
        ],
    })
}

/// The fixture's `viewCases` (tests).
pub fn view_cases() -> Vec<Value> {
    let fixture: Value = serde_json::from_str(FIXTURE).expect("board-flow.json parses");
    fixture["viewCases"].as_array().cloned().unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replays_the_view_cases() {
        for case in view_cases() {
            let flow: Vec<FlowWeek> = serde_json::from_value(case["flow"].clone()).unwrap();
            let actual = tree(&flow, case["weeks"].as_u64().unwrap() as u32, case["phone"].as_bool().unwrap());
            assert_eq!(actual, case["tree"], "{}", case["name"]);
        }
    }
}
