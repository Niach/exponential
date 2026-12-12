//! #EXP-2409 (domain core P0): the desktop's synced columns against the rows
//! manifest (`packages/domain-contract/fixtures/rows.json`, generated from the
//! shape proxies' allowlists + db-schema by `apps/web/scripts/rows-manifest.ts`).
//!
//! Two checks, each with today's intended differences listed one by one with
//! the reason (never a blanket ignore), and each listed entry must still BE a
//! difference, so a fixed drift drops out of the list:
//! * `sync::shapes::SHAPES`: the store's column set per table vs the manifest.
//! * `domain::rows`: every column a row struct reads (the serde field names)
//!   is one the manifest sends AND one the store keeps.
//!
//! The Android (`RowsManifestDriftTest.kt`) and iOS
//! (`RowsManifestDriftTests.swift`) tests have the same shape.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use serde::de::{self, Deserialize, Deserializer, Visitor};
use sync::shapes::SHAPES;

const MANIFEST: &str = include_str!("../../../../../packages/domain-contract/fixtures/rows.json");

/// Columns the proxy sends that the desktop store does not keep. (table, column, reason)
const NOT_STORED: &[(&str, &str, &str)] = &[
    ("attachments", "session_id", "#EXP-1730 a result's session; no desktop code reads attachments.session_id"),
    ("boards", "deleted_at", "board trash stamp; the shape's where clause already drops trashed boards (`deleted_at IS NULL`)"),
    ("comments", "board_id", "denormalized trash fan-out key; the desktop scopes comments by issue_id"),
    ("issue_events", "board_id", "denormalized trash fan-out key; the desktop scopes events by issue_id"),
    ("issue_labels", "board_id", "denormalized trash fan-out key; the desktop scopes labels by issue_id"),
    ("sessions", "subagent_key", "#EXP-1731 a CLI subagent row the device writes; the desktop session tree does not read it (eagent-hub-core has its own model)"),
];

/// Store columns the proxy no longer sends (always NULL locally). (table, column, reason)
const LOCAL_ONLY: &[(&str, &str, &str)] = &[
    ("issue_labels", "created_at", "the table has no timestamps; a local column from the first store schema, never filled"),
    ("sessions", "plan_mode", "retired server-side (#2655, NEW-14); the local column stays because heal_missing_columns is additive-only"),
    ("agents", "device_id", "left the shape (#EXP-2715, runner picks = `defaults`); kept local: backfill_one_tree_columns reads it on a fresh store"),
    ("agents", "cli", "left the shape (#EXP-2715, runner picks = `defaults`); kept local: backfill_one_tree_columns reads it on a fresh store"),
    ("agents", "account", "left the shape (#EXP-2715, runner picks = `defaults`); kept local: backfill_one_tree_columns reads it on a fresh store"),
    ("agents", "model", "left the shape (#EXP-2715, runner picks = `defaults`); kept local: backfill_one_tree_columns reads it on a fresh store"),
];

/// Row-struct fields the manifest does not send. (table, field, reason)
const ROW_FIELDS_NOT_SENT: &[(&str, &str, &str)] = &[
    ("issue_labels", "created_at", "IssueLabel.created_at: the table has none, hydrates as None"),
    ("sessions", "plan_mode", "SessionRow.plan_mode: retired server-side (#2655), hydrates false"),
];

/// Row-struct fields the store does not keep. (table, field, reason)
const ROW_FIELDS_NOT_STORED: &[(&str, &str, &str)] = &[
];

// ---------------------------------------------------------------------------
// The serde field names of a `Deserialize` struct: a deserializer that only
// records the `fields` list the derive hands `deserialize_struct`.

#[derive(Debug)]
struct Stop;

impl fmt::Display for Stop {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("field probe")
    }
}

impl std::error::Error for Stop {}

impl de::Error for Stop {
    fn custom<T: fmt::Display>(_msg: T) -> Self {
        Stop
    }
}

struct FieldProbe<'a>(&'a mut Option<&'static [&'static str]>);

impl<'de> Deserializer<'de> for FieldProbe<'_> {
    type Error = Stop;

    fn deserialize_any<V: Visitor<'de>>(self, _visitor: V) -> Result<V::Value, Stop> {
        Err(Stop)
    }

    fn deserialize_struct<V: Visitor<'de>>(
        self,
        _name: &'static str,
        fields: &'static [&'static str],
        _visitor: V,
    ) -> Result<V::Value, Stop> {
        *self.0 = Some(fields);
        Err(Stop)
    }

    serde::forward_to_deserialize_any! {
        bool i8 i16 i32 i64 i128 u8 u16 u32 u64 u128 f32 f64 char str string bytes byte_buf
        option unit unit_struct newtype_struct seq tuple tuple_struct map enum identifier ignored_any
    }
}

fn fields<T: for<'de> Deserialize<'de>>() -> BTreeSet<String> {
    let mut fields = None;
    let _ = T::deserialize(FieldProbe(&mut fields));
    fields
        .unwrap_or_else(|| panic!("{} is not a plain serde struct", std::any::type_name::<T>()))
        .iter()
        .map(|field| field.to_string())
        .collect()
}

/// Every synced table's row struct.
fn row_fields() -> Vec<(&'static str, BTreeSet<String>)> {
    use domain::rows::*;
    vec![
        ("teams", fields::<Team>()),
        ("boards", fields::<Board>()),
        ("issues", fields::<Issue>()),
        ("labels", fields::<Label>()),
        ("issue_labels", fields::<IssueLabel>()),
        ("issue_relations", fields::<IssueRelation>()),
        ("sidebar_layout", fields::<SidebarLayoutRow>()),
        ("repositories", fields::<RepositoryRow>()),
        ("composer_drafts", fields::<ComposerDraftRow>()),
        ("issue_drafts", fields::<IssueDraftRow>()),
        ("users", fields::<User>()),
        ("team_members", fields::<TeamMember>()),
        ("team_invites", fields::<TeamInvite>()),
        ("comments", fields::<Comment>()),
        ("attachments", fields::<Attachment>()),
        ("notifications", fields::<Notification>()),
        ("issue_events", fields::<IssueEvent>()),
        ("issue_subscribers", fields::<IssueSubscriber>()),
        ("sessions", fields::<SessionRow>()),
        ("session_issues", fields::<SessionIssueRow>()),
        ("messages", fields::<MessageRow>()),
        ("conversations", fields::<ConversationRow>()),
        ("session_reads", fields::<SessionReadRow>()),
        ("pull_requests", fields::<PullRequestRow>()),
        ("pull_request_checks", fields::<PullRequestCheckRow>()),
        ("pull_request_issues", fields::<PullRequestIssueRow>()),
        ("agents", fields::<AgentDefRow>()),
        ("events", fields::<EventRow>()),
        ("prompts", fields::<PromptRow>()),
        ("skills", fields::<SkillRow>()),
        ("design_systems", fields::<DesignSystemRow>()),
        ("design_system_versions", fields::<DesignSystemVersionRow>()),
        ("design_system_defaults", fields::<DesignSystemDefaultRow>()),
        ("apps", fields::<AppRow>()),
        ("app_versions", fields::<AppVersionRow>()),
        ("app_records", fields::<AppRecordRow>()),
        ("issue_statuses", fields::<IssueStatusRow>()),
        ("ci_runs", fields::<CiRunRow>()),
        ("ci_jobs", fields::<CiJobRow>()),
        ("merge_trains", fields::<MergeTrainRow>()),
        ("merge_train_events", fields::<MergeTrainEventRow>()),
        ("devices", fields::<DeviceRow>()),
        ("device_worktrees", fields::<DeviceWorktreeRow>()),
        ("cloud_devices", fields::<CloudDeviceRow>()),
    ]
}

// ---------------------------------------------------------------------------

struct Manifest {
    columns: BTreeMap<String, BTreeSet<String>>,
    pk: BTreeMap<String, Vec<String>>,
}

fn manifest() -> Manifest {
    let json: serde_json::Value = serde_json::from_str(MANIFEST).expect("rows.json parses");
    let tables = json["tables"].as_object().expect("rows.json `tables`");
    let mut columns = BTreeMap::new();
    let mut pk = BTreeMap::new();
    for (table, entry) in tables {
        columns.insert(
            table.clone(),
            entry["columns"].as_object().expect("columns").keys().cloned().collect(),
        );
        pk.insert(
            table.clone(),
            entry["pk"].as_array().expect("pk").iter().map(|c| c.as_str().unwrap().to_string()).collect(),
        );
    }
    Manifest { columns, pk }
}

fn listed(list: &[(&str, &str, &str)]) -> BTreeSet<(String, String)> {
    for (table, column, reason) in list {
        assert!(!reason.trim().is_empty(), "{table}.{column} needs a reason");
    }
    list.iter().map(|(t, c, _)| (t.to_string(), c.to_string())).collect()
}

fn pairs<'a>(table: &str, columns: impl IntoIterator<Item = &'a String>) -> BTreeSet<(String, String)> {
    columns.into_iter().map(|c| (table.to_string(), c.clone())).collect()
}

fn store_columns() -> BTreeMap<String, BTreeSet<String>> {
    SHAPES
        .iter()
        .map(|shape| (shape.name.to_string(), shape.columns.iter().map(|c| c.to_string()).collect()))
        .collect()
}

#[test]
fn desktop_syncs_every_manifest_table() {
    let manifest = manifest();
    let store = store_columns();
    // No intended differences at the table level: the desktop syncs all of them.
    assert_eq!(
        store.keys().collect::<Vec<_>>(),
        manifest.columns.keys().collect::<Vec<_>>(),
        "sync::shapes::SHAPES vs rows.json tables"
    );
    for shape in SHAPES.iter() {
        assert_eq!(
            shape.pk_columns().iter().map(|c| c.to_string()).collect::<Vec<_>>(),
            manifest.pk[shape.name],
            "{} primary key",
            shape.name
        );
    }
}

#[test]
fn store_columns_match_the_manifest() {
    let manifest = manifest();
    let store = store_columns();
    let mut not_stored = BTreeSet::new();
    let mut local_only = BTreeSet::new();
    for (table, sent) in &manifest.columns {
        let Some(kept) = store.get(table) else { continue };
        not_stored.extend(pairs(table, sent.difference(kept)));
        local_only.extend(pairs(table, kept.difference(sent)));
    }
    assert_eq!(not_stored, listed(NOT_STORED), "sent by the proxy, not in SHAPES (update NOT_STORED with a reason, or store it)");
    assert_eq!(local_only, listed(LOCAL_ONLY), "in SHAPES, not sent by the proxy (update LOCAL_ONLY with a reason, or drop it)");
}

#[test]
fn row_structs_read_only_sent_and_stored_columns() {
    let manifest = manifest();
    let store = store_columns();
    let rows = row_fields();
    assert_eq!(
        rows.iter().map(|(t, _)| *t).collect::<BTreeSet<_>>(),
        manifest.columns.keys().map(String::as_str).collect::<BTreeSet<_>>(),
        "one row struct per manifest table"
    );
    let mut not_sent = BTreeSet::new();
    let mut not_stored = BTreeSet::new();
    for (table, read) in &rows {
        not_sent.extend(pairs(table, read.difference(&manifest.columns[*table])));
        not_stored.extend(pairs(table, read.difference(&store[*table])));
    }
    assert_eq!(not_sent, listed(ROW_FIELDS_NOT_SENT), "row fields the proxy does not send");
    assert_eq!(not_stored, listed(ROW_FIELDS_NOT_STORED), "row fields the store does not keep");
}
