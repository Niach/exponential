//! #EXP-2628: an issue's Status, Priority and Estimate as THE genUI Select's
//! props, the desktop mirror of
//! `packages/domain-contract/src/issue-property-select.ts`, locked by
//! `fixtures/issue-property-select.json` (its `$comment` is the spec; replayed
//! by `tests/issue_property_select.rs`). Every host mounts these props in a
//! genUI surface and maps `change {value}` back: status and priority = the
//! value as is, estimate through [`estimate_select_change`].

use std::collections::HashMap;
use std::sync::LazyLock;

use serde::Deserialize;
use serde_json::{json, Value};

use crate::issue_estimate::{estimate_label, estimate_picker_values};

const FIXTURE: &str = include_str!("../../../../../packages/domain-contract/fixtures/issue-property-select.json");

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PropertySelectCopy {
    pub status: String,
    pub priority: String,
    pub estimate: String,
    pub no_estimate: String,
    pub do_nothing: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct PropertySelectColors {
    pub neutral: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct PropertySelectBuiltinColors {
    pub status: HashMap<String, String>,
    pub priority: HashMap<String, String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct PropertySelectPriority {
    pub value: String,
    pub label: String,
    pub icon: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IssuePropertySelectSpec {
    pub copy: PropertySelectCopy,
    pub colors: PropertySelectColors,
    pub builtin_colors: PropertySelectBuiltinColors,
    pub priorities: Vec<PropertySelectPriority>,
}

pub static ISSUE_PROPERTY_SELECT: LazyLock<IssuePropertySelectSpec> =
    LazyLock::new(|| serde_json::from_str(FIXTURE).expect("issue-property-select.json parses"));

/// A resolved team status row as a surface offers it.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PropertySelectStatus {
    pub id: String,
    pub name: String,
    /// The resolved glyph (registry name).
    pub icon: String,
    /// The row's hex (custom rows paint it).
    #[serde(default)]
    pub color: Option<String>,
    /// `None` = a custom row.
    #[serde(default)]
    pub builtin_key: Option<String>,
}

fn base(name: &str, label: &str, title: Option<&str>, value: String, options: Vec<Value>) -> Value {
    let title = title.filter(|t| !t.is_empty()).unwrap_or(label);
    json!({"triggerVariant": "button", "name": name, "label": label, "title": title, "placeholder": label, "value": value, "options": options})
}

/// The Status Select. `none` = the PR automation rows (Do nothing trails).
pub fn status_select_props(statuses: &[PropertySelectStatus], value: Option<&str>, none: bool, title: Option<&str>) -> Value {
    let spec = &*ISSUE_PROPERTY_SELECT;
    let mut options: Vec<Value> = statuses
        .iter()
        .map(|status| {
            let color = status
                .builtin_key
                .as_deref()
                .and_then(|key| spec.builtin_colors.status.get(key))
                .cloned()
                .or_else(|| status.color.clone().filter(|c| !c.is_empty()))
                .unwrap_or_else(|| spec.colors.neutral.clone());
            json!({"label": status.name, "value": status.id, "icon": status.icon, "iconColor": color})
        })
        .collect();
    if none {
        options.push(json!({"label": spec.copy.do_nothing, "value": "none", "icon": "ban", "iconColor": spec.colors.neutral}));
    }
    base("status", &spec.copy.status, title, value.unwrap_or_default().to_string(), options)
}

/// The Priority Select: the contract display order, value = the wire priority.
pub fn priority_select_props(value: Option<&str>, title: Option<&str>) -> Value {
    let spec = &*ISSUE_PROPERTY_SELECT;
    let options = spec
        .priorities
        .iter()
        .map(|row| {
            let color = spec.builtin_colors.priority.get(&row.value).cloned().unwrap_or_else(|| spec.colors.neutral.clone());
            json!({"label": row.label, "value": row.value, "icon": row.icon, "iconColor": color})
        })
        .collect();
    base("priority", &spec.copy.priority, title, value.unwrap_or_default().to_string(), options)
}

/// The Estimate Select on the team's `scale`: No estimate, then the ladder.
pub fn estimate_select_props(scale: &str, value: Option<i64>, title: Option<&str>) -> Value {
    let spec = &*ISSUE_PROPERTY_SELECT;
    let mut options = vec![json!({"label": spec.copy.no_estimate, "value": "none"})];
    for points in estimate_picker_values(value, scale) {
        options.push(json!({"label": estimate_label(Some(points), scale), "value": points.to_string()}));
    }
    let value = value.map(|v| v.to_string()).unwrap_or_else(|| "none".to_string());
    base("estimate", &spec.copy.estimate, title, value, options)
}

/// The Select's `change {value}` as the issue's estimate (`None` = cleared):
/// only a whole number >= 0 is a value.
pub fn estimate_select_change(value: &str) -> Option<i64> {
    if value.is_empty() || !value.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    value.parse().ok()
}
