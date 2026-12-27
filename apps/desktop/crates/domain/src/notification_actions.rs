//! #VAPP-357: the buttons an app's own notification offers on a desktop's OS
//! notification, from the synced row's `app_actions`. Byte-locked by
//! `packages/domain-contract/fixtures/notification-actions.json`
//! (`rowActionCases`; its `$comment` is the spec); mirrors `rowActions` of TS
//! `src/notification-actions.ts`.

use serde_json::Value;

/// The fixture's `maxAppActions`.
pub const MAX_APP_ACTIONS: usize = 3;

/// The fixture's `copy.failed`.
pub const FAILED: &str = "Couldn't send. Open Exponential to retry.";

const APP_PREFIX: &str = "app:";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RowAction {
    /// `app:<i>`: `i` is the action's place on the row ([`action_index`]).
    pub id: String,
    pub title: String,
}

/// The row's button actions; a typed one is left out (an OS notification
/// here takes no text).
pub fn row_actions(actions: Option<&Value>) -> Vec<RowAction> {
    let Some(actions) = actions.and_then(Value::as_array) else {
        return Vec::new();
    };
    actions
        .iter()
        .take(MAX_APP_ACTIONS)
        .enumerate()
        .filter(|(_, action)| action.get("input").is_none_or(Value::is_null))
        .filter_map(|(i, action)| {
            let title = action.get("title")?.as_str()?;
            Some(RowAction { id: format!("{APP_PREFIX}{i}"), title: title.to_string() })
        })
        .collect()
}

/// The action's place on its row (`notifications.runAction`'s `action`).
pub fn action_index(id: &str) -> Option<u32> {
    id.strip_prefix(APP_PREFIX)?.parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replays_the_fixture() {
        let fixture: Value =
            serde_json::from_str(include_str!("../../../../../packages/domain-contract/fixtures/notification-actions.json")).unwrap();
        assert_eq!(fixture["maxAppActions"], MAX_APP_ACTIONS);
        assert_eq!(fixture["copy"]["failed"], FAILED);
        let cases = fixture["rowActionCases"].as_array().unwrap();
        assert!(!cases.is_empty());
        for case in cases {
            let got: Vec<(String, String)> = row_actions(Some(&case["input"])).into_iter().map(|a| (a.id, a.title)).collect();
            let want: Vec<(String, String)> = case["expected"]
                .as_array()
                .unwrap()
                .iter()
                .map(|a| (a["id"].as_str().unwrap().to_string(), a["title"].as_str().unwrap().to_string()))
                .collect();
            assert_eq!(got, want, "{}", case["name"]);
        }
        assert_eq!(row_actions(None), Vec::new());
    }

    #[test]
    fn an_action_id_names_its_place() {
        assert_eq!(action_index("app:2"), Some(2));
        assert_eq!(action_index("open"), None);
        assert_eq!(action_index("app:x"), None);
    }
}
