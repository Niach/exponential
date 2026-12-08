//! VAPP-120 — typed host ACTIONS, the Rust twin of
//! `packages/domain-contract/src/app-actions.ts` (iOS `AppActions.swift`,
//! Android `AppActions.kt`), byte-locked by `fixtures/app-actions.json`
//! (`parseCases`, `grantCases`, `declaredCases`, `consentCases`,
//! `ownerOnlyCases`, `failureCases`, `sealedWrites`): which
//! `exponential_<noun>_<op>` functions exist, what a name resolves to, what a
//! package declares, what an app's grants allow, and the consent card's
//! words. Pure: the app host feeds it names, grants and args.

use std::collections::BTreeMap;
use std::sync::LazyLock;

use serde::Deserialize;
use serde_json::{Map, Value};

use crate::contract::{EXP_TOOL_NAMES, EXP_TOOL_PREFIX, EXP_TOOL_SUBJECT_KEYS, EXP_TOOL_TITLES};

const ACTIONS_JSON: &str =
    include_str!("../../../../../packages/domain-contract/fixtures/app-actions.json");

/// The fixture's `copy`: the app settings page's Tools group.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct ActionsCopy {
    pub title: String,
    pub hint: String,
    pub none: String,
    pub granted: String,
    /// The row of a destructive or owner-only action, in place of its switch.
    pub always: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
struct ToolRow {
    tool: String,
    op: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
struct ActionsSpec {
    prefix: String,
    #[serde(rename = "grantRole")]
    grant_role: String,
    #[serde(rename = "destructiveWords")]
    destructive_words: Vec<String>,
    #[serde(rename = "destructiveArgs")]
    destructive_args: BTreeMap<String, Vec<String>>,
    #[serde(rename = "ownerActions")]
    owner_actions: Vec<String>,
    functions: Vec<String>,
    tools: BTreeMap<String, ToolRow>,
    aliases: BTreeMap<String, String>,
    copy: ActionsCopy,
    failure: FailureCopy,
    #[serde(rename = "sealedWrites")]
    sealed_writes: SealedWrites,
}

/// #VAPP-342: the fixture's `sealedWrites`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
struct SealedWrites {
    functions: Vec<String>,
    keys: Vec<String>,
}

/// FEED-301: the fixture's `failure`: a failed call's toast words.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct FailureCopy {
    /// The verb of `harness_mcp` and a name without a display row.
    #[serde(rename = "runVerb")]
    pub run_verb: String,
    /// The description of a failure without text.
    pub fallback: String,
}

static SPEC: LazyLock<ActionsSpec> =
    LazyLock::new(|| serde_json::from_str(ACTIONS_JSON).expect("app-actions.json parses"));

/// `exponential_`
pub static APP_ACTION_PREFIX: LazyLock<&'static str> = LazyLock::new(|| SPEC.prefix.as_str());
/// Every function name, sorted (the fixture's ×4 list).
pub static APP_ACTIONS: LazyLock<&'static [String]> = LazyLock::new(|| SPEC.functions.as_slice());
/// EXP-1657: the names from before the `team_config` split (old → new). A
/// host registers each as a function too, so a published package keeps
/// working; never listed in `APP_ACTIONS` or a declared list.
pub static APP_ACTION_ALIASES: LazyLock<&'static BTreeMap<String, String>> =
    LazyLock::new(|| &SPEC.aliases);

/// The name an action is judged by: an alias's new name, else the name.
pub fn canonical_action(name: &str) -> String {
    SPEC.aliases.get(name).cloned().unwrap_or_else(|| name.to_string())
}

/// The settings page's Tools group copy.
pub static APP_ACTIONS_COPY: LazyLock<&'static ActionsCopy> = LazyLock::new(|| &SPEC.copy);

/// What an action runs: the MCP tool and the noun's op (None for a verb tool).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActionTarget {
    pub tool: String,
    pub op: Option<String>,
}

/// `exponential_issues_update_status` → the tool and op it runs (an alias →
/// its new name's); None for anything that is not an offered action.
pub fn parse_action_name(name: &str) -> Option<ActionTarget> {
    SPEC.tools.get(&canonical_action(name)).map(|row| ActionTarget { tool: row.tool.clone(), op: row.op.clone() })
}

/// VAPP-107's pattern rule: an exact name or a `prefix*`.
fn matches(pattern: &str, name: &str) -> bool {
    match pattern.strip_suffix('*') {
        Some(prefix) => name.starts_with(prefix),
        None => pattern == name,
    }
}

/// The actions a package's `functions` list names (patterns expanded, over
/// the aliases too: an alias declares its NEW name), in the fixture's order;
/// anything that is not an offered action is dropped.
pub fn declared_actions<S: AsRef<str>>(functions: &[S]) -> Vec<String> {
    let named = |name: &str| functions.iter().any(|pattern| matches(pattern.as_ref(), name));
    APP_ACTIONS
        .iter()
        .filter(|name| {
            named(name) || SPEC.aliases.iter().any(|(old, new)| new == *name && named(old))
        })
        .cloned()
        .collect()
}

/// The team role that sets or changes an app's grants (the fixture's
/// `grantRole`, `owner`): the creator gets no grant power from creating it.
pub const GRANT_ROLE: &str = "owner";

/// May a member with `role` set an app's grants? Owners only.
pub fn can_grant_actions(role: Option<&str>) -> bool {
    role == Some(GRANT_ROLE)
}

/// A destructive action: a word of its tool name or op is delete, merge,
/// close, end, remove or trash. Never grantable; always asks.
pub fn action_destructive(name: &str) -> bool {
    let Some(target) = parse_action_name(name) else { return false };
    let words = format!("{} {}", target.tool, target.op.as_deref().unwrap_or("")).to_lowercase();
    words
        .split(|c: char| !c.is_ascii_lowercase())
        .any(|w| SPEC.destructive_words.iter().any(|d| d == w))
}

/// VAPP-158: an operation the server runs for a team owner only (members,
/// invites, MCP servers, prompts, the team's settings). Never grantable;
/// always asks (the plain card).
pub fn action_owner_only(name: &str) -> bool {
    let name = canonical_action(name);
    SPEC.owner_actions.iter().any(|a| *a == name)
}

/// May `name` be granted at all: an offered action that is neither
/// destructive nor owner-only.
pub fn action_grantable(name: &str) -> bool {
    parse_action_name(name).is_some() && !action_destructive(name) && !action_owner_only(name)
}

/// A destructive CALL: a destructive action, or a grantable one whose args
/// carry a `destructiveArgs` key (present and not false/null):
/// `exponential_sessions_send` with `stop` = prompts.json's stop-run.
pub fn call_destructive(name: &str, args: &Map<String, Value>) -> bool {
    if action_destructive(name) {
        return true;
    }
    SPEC.destructive_args.get(&canonical_action(name)).is_some_and(|keys| {
        keys.iter()
            .any(|key| args.get(key).is_some_and(|v| !v.is_null() && *v != Value::Bool(false)))
    })
}

/// Does the app's `granted_tools` list let this call run without asking?
/// Exact names only (a grant is a person's choice, never a pattern; an alias
/// and its new name are the same action), and a destructive action or call
/// ignores a stored grant: it always asks.
pub fn grant_allows<S: AsRef<str>>(granted: &[S], name: &str, args: &Map<String, Value>) -> bool {
    let action = canonical_action(name);
    action_grantable(name)
        && !call_destructive(name, args)
        && granted.iter().any(|g| canonical_action(g.as_ref()) == action)
}

/// The consent card's words for a typed action call.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActionConsent {
    pub tool: String,
    pub title: String,
    pub destructive: bool,
    /// The arguments as compact JSON, None when there are none.
    pub args: Option<String>,
}

/// The contract `expToolDisplay` row (`<noun>_<op>`) an action shows as:
/// (title, subjectKey).
fn display_row(target: &ActionTarget) -> Option<(&'static str, &'static str)> {
    let noun = target.tool.strip_prefix(EXP_TOOL_PREFIX).unwrap_or(&target.tool);
    let row_name = match &target.op {
        Some(op) => format!("{noun}_{op}"),
        None => noun.to_string(),
    };
    let index = EXP_TOOL_NAMES.iter().position(|row| *row == row_name)?;
    Some((EXP_TOOL_TITLES[index], EXP_TOOL_SUBJECT_KEYS[index]))
}

/// The display row's title for an action (`Set issue status`), the name
/// itself for anything else: the settings page's row label.
pub fn action_title(name: &str) -> String {
    parse_action_name(name)
        .and_then(|target| display_row(&target))
        .map(|(title, _)| title.to_string())
        .unwrap_or_else(|| name.to_string())
}

/// The consent card's words for a typed action call: the display row's
/// title lower-cased after "Allow this surface to", the subject arg when the
/// row names one, the destructive flag from the tool name and op, the args
/// as compact JSON (the given key order). None for a name that is not an
/// offered action (the generic `exponential-ui-consent` copy applies).
pub fn action_consent(name: &str, args: &Map<String, Value>) -> Option<ActionConsent> {
    let target = parse_action_name(name)?;
    let row = display_row(&target);
    let base = match row {
        Some((title, _)) => {
            let mut chars = title.chars();
            match chars.next() {
                Some(first) => format!("{}{}", first.to_lowercase(), chars.as_str()),
                None => String::new(),
            }
        }
        None => name.to_string(),
    };
    let subject = row
        .filter(|(_, key)| !key.is_empty())
        .and_then(|(_, key)| args.get(key))
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty());
    let title = match subject {
        Some(subject) => format!("Allow this surface to {base} {subject}?"),
        None => format!("Allow this surface to {base}?"),
    };
    let destructive = call_destructive(name, args);
    let args = (!args.is_empty()).then(|| Value::Object(args.clone()).to_string());
    Some(ActionConsent { tool: target.tool, title, destructive, args })
}

/// FEED-301: a failed call's toast (`Couldn't <verb> <thing>` + the
/// description).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActionFailure {
    pub verb: String,
    pub thing: String,
    pub description: String,
}

/// FEED-301: the failed-action toast's words for a call: a typed action's
/// display row title split at its first word (`Send to session` → `send`,
/// `to session`); `harness_mcp` (its `tool` arg) and anything without a row
/// = `run` + the tool.
pub fn action_failed_words(name: &str, args: &Map<String, Value>) -> (String, String) {
    let target = parse_action_name(name);
    if let Some((title, _)) = target.as_ref().and_then(display_row) {
        if let Some((verb, thing)) = title.split_once(' ') {
            if !verb.is_empty() {
                return (verb.to_lowercase(), thing.to_string());
            }
        }
    }
    let tool = if name == "harness_mcp" {
        match args.get("tool") {
            Some(Value::String(s)) => s.clone(),
            Some(Value::Null) | None => String::new(),
            Some(other) => other.to_string(),
        }
    } else {
        target.map(|t| t.tool).unwrap_or_else(|| name.to_string())
    };
    (SPEC.failure.run_verb.clone(), tool)
}

/// FEED-301: an MCP answer that is a FAILURE (`isError: true`): the toast's
/// words + the server's sentence (the text items joined by a newline,
/// trimmed; empty = the fallback). None for any other answer: the value.
pub fn action_failure(name: &str, args: &Map<String, Value>, result: &Value) -> Option<ActionFailure> {
    if result.get("isError") != Some(&Value::Bool(true)) {
        return None;
    }
    let text = result
        .get("content")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter(|item| item.get("type").and_then(Value::as_str) == Some("text"))
                .filter_map(|item| item.get("text").and_then(Value::as_str))
                .collect::<Vec<_>>()
                .join("\n")
        })
        .unwrap_or_default();
    let text = text.trim();
    let (verb, thing) = action_failed_words(name, args);
    let description = if text.is_empty() { SPEC.failure.fallback.clone() } else { text.to_string() };
    Some(ActionFailure { verb, thing, description })
}

/// #VAPP-342 (`sealedWrites`): a call the host seals like the composer's
/// send and card answer before its tools/call: `exponential_sessions_send`
/// with a non-empty `text` or `name`, or an `answer` that is no dismiss;
/// never a `stop`.
pub fn call_seals(name: &str, args: &Map<String, Value>) -> bool {
    if !SPEC.sealed_writes.functions.contains(&canonical_action(name)) {
        return false;
    }
    if !matches!(args.get("stop"), None | Some(Value::Null) | Some(Value::Bool(false))) {
        return false;
    }
    text_seals(args) || answer_seals(args)
}

/// #VAPP-342: the call's `text` or `name` is sealed (the composer's sealer).
pub fn text_seals(args: &Map<String, Value>) -> bool {
    let filled = |key: &str| args.get(key).and_then(Value::as_str).is_some_and(|s| !s.is_empty());
    filled("text") || filled("name")
}

/// #VAPP-342: the call's `answer` is sealed (a card answer, not a dismiss).
pub fn answer_seals(args: &Map<String, Value>) -> bool {
    args.get("answer").and_then(Value::as_object).is_some_and(|answer| answer.get("dismissed") != Some(&Value::Bool(true)))
}

/// #VAPP-342 (`answerCases`): a sealed card's answer as the call's `answer`:
/// the card's id, the clear `decision`/`fresh`/`attachmentIds`, `sealedCard`.
pub fn sealed_answer_arg(answer: &Map<String, Value>, message_id: &str, sealed_card: &Value) -> Map<String, Value> {
    let mut out = Map::new();
    out.insert("messageId".into(), Value::String(message_id.to_string()));
    for key in ["decision", "fresh", "attachmentIds"] {
        if let Some(value) = answer.get(key).filter(|v| !v.is_null()) {
            out.insert(key.into(), value.clone());
        }
    }
    out.insert("sealedCard".into(), sealed_card.clone());
    out
}

/// #VAPP-342: the tools/call's args of a sealed call: the call's own, with
/// `sealedWrites.keys` taken from the sealer's output (a key it lacks dropped).
pub fn sealed_call_args(args: &Map<String, Value>, sealed: &Map<String, Value>) -> Map<String, Value> {
    let mut out = args.clone();
    for key in &SPEC.sealed_writes.keys {
        match sealed.get(key) {
            None | Some(Value::Null) => {
                out.remove(key);
            }
            Some(value) => {
                out.insert(key.clone(), value.clone());
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cases(key: &str) -> Vec<Value> {
        let fixture: Value = serde_json::from_str(ACTIONS_JSON).unwrap();
        fixture[key].as_array().unwrap().clone()
    }

    fn strings(v: &Value) -> Vec<String> {
        v.as_array().unwrap().iter().map(|s| s.as_str().unwrap().to_string()).collect()
    }

    #[test]
    fn the_fixture_parses() {
        assert_eq!(*APP_ACTION_PREFIX, "exponential_");
        let fixture: Value = serde_json::from_str(ACTIONS_JSON).unwrap();
        assert_eq!(APP_ACTIONS.to_vec(), strings(&fixture["functions"]));
        assert!(APP_ACTIONS.iter().all(|name| name.starts_with(*APP_ACTION_PREFIX)));
        assert!(APP_ACTIONS.iter().all(|name| parse_action_name(name).is_some()));
        assert_eq!(APP_ACTIONS.len(), SPEC.tools.len());
        assert!(!APP_ACTIONS_COPY.title.is_empty() && !APP_ACTIONS_COPY.none.is_empty());
        // Every offered action has a display row (the settings label).
        for name in APP_ACTIONS.iter() {
            assert_ne!(action_title(name), *name, "{name} has no expToolDisplay row");
        }
    }

    #[test]
    fn aliases_are_never_offered() {
        assert!(!APP_ACTION_ALIASES.is_empty());
        for (old, new) in APP_ACTION_ALIASES.iter() {
            assert!(!APP_ACTIONS.contains(old), "{old}");
            assert!(APP_ACTIONS.contains(new), "{new}");
            assert_eq!(parse_action_name(old), parse_action_name(new), "{old}");
        }
    }

    #[test]
    fn parse_cases() {
        for case in cases("parseCases") {
            let name = case["name"].as_str().unwrap();
            let got = parse_action_name(name).map(|t| {
                serde_json::json!({ "tool": t.tool, "op": t.op })
            });
            let expected = (!case["expected"].is_null()).then(|| case["expected"].clone());
            assert_eq!(got, expected, "{name}");
        }
    }

    #[test]
    fn grant_cases() {
        for case in cases("grantCases") {
            let name = case["name"].as_str().unwrap();
            let empty = Map::new();
            let args = case["args"].as_object().unwrap_or(&empty);
            assert_eq!(
                grant_allows(&strings(&case["granted"]), name, args),
                case["expected"].as_bool().unwrap(),
                "{name}"
            );
        }
    }

    #[test]
    fn grantable_cases() {
        for case in cases("grantableCases") {
            let name = case["name"].as_str().unwrap();
            assert_eq!(action_grantable(name), case["expected"].as_bool().unwrap(), "{name}");
        }
        assert_eq!(SPEC.grant_role, GRANT_ROLE);
        assert!(!SPEC.destructive_words.is_empty() && SPEC.destructive_args.contains_key("exponential_sessions_send"));
    }

    #[test]
    fn owner_only_cases() {
        for case in cases("ownerOnlyCases") {
            let name = case["name"].as_str().unwrap();
            assert_eq!(action_owner_only(name), case["expected"].as_bool().unwrap(), "{name}");
        }
        // Every owner action is an offered one, and the card stays plain.
        for name in &SPEC.owner_actions {
            assert!(parse_action_name(name).is_some(), "{name}");
            assert!(!action_grantable(name), "{name}");
            assert!(!call_destructive(name, &Map::new()), "{name}");
        }
    }

    #[test]
    fn can_grant_cases() {
        for case in cases("canGrantCases") {
            let role = case["role"].as_str().unwrap();
            assert_eq!(can_grant_actions(Some(role)), case["expected"].as_bool().unwrap(), "{role}");
        }
        assert!(!can_grant_actions(None));
    }

    #[test]
    fn declared_cases() {
        for case in cases("declaredCases") {
            assert_eq!(
                declared_actions(&strings(&case["functions"])),
                strings(&case["expected"]),
                "{}",
                case["functions"]
            );
        }
    }

    #[test]
    fn consent_cases() {
        for case in cases("consentCases") {
            let name = case["name"].as_str().unwrap();
            let got = action_consent(name, case["args"].as_object().unwrap()).map(|c| {
                serde_json::json!({ "tool": c.tool, "title": c.title, "destructive": c.destructive, "args": c.args })
            });
            let expected = (!case["expected"].is_null()).then(|| case["expected"].clone());
            assert_eq!(got, expected, "{name}");
        }
    }

    #[test]
    fn failure_cases() {
        for case in cases("failureCases") {
            let name = case["name"].as_str().unwrap();
            let got = action_failure(name, case["args"].as_object().unwrap(), &case["result"]).map(|f| {
                serde_json::json!({ "verb": f.verb, "thing": f.thing, "description": f.description })
            });
            let expected = (!case["expected"].is_null()).then(|| case["expected"].clone());
            assert_eq!(got, expected, "{name} {}", case["result"]);
        }
    }

    #[test]
    fn seals_cases() {
        let fixture: Value = serde_json::from_str(ACTIONS_JSON).unwrap();
        for case in fixture["sealedWrites"]["sealsCases"].as_array().unwrap() {
            let name = case["name"].as_str().unwrap();
            assert_eq!(call_seals(name, case["args"].as_object().unwrap()), case["expected"].as_bool().unwrap(), "{name} {}", case["args"]);
        }
    }

    #[test]
    fn merge_cases() {
        let fixture: Value = serde_json::from_str(ACTIONS_JSON).unwrap();
        for case in fixture["sealedWrites"]["mergeCases"].as_array().unwrap() {
            let got = sealed_call_args(case["args"].as_object().unwrap(), case["sealed"].as_object().unwrap());
            assert_eq!(Value::Object(got), case["expected"], "{}", case["id"]);
        }
    }

    #[test]
    fn answer_cases() {
        let fixture: Value = serde_json::from_str(ACTIONS_JSON).unwrap();
        for case in fixture["sealedWrites"]["answerCases"].as_array().unwrap() {
            let got = sealed_answer_arg(case["answer"].as_object().unwrap(), case["messageId"].as_str().unwrap(), &case["sealedCard"]);
            assert_eq!(Value::Object(got), case["expected"], "{}", case["id"]);
        }
    }
}
