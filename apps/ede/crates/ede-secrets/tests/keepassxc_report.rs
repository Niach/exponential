//! The keepassxc-cli report (#EDE-316 slice 2) without the CLI: its
//! English output as measured on 2.8.0 (`tests/data`, throwaway data), the
//! XML summaries of the same throwaway databases, and the report built
//! from both. The real CLI runs in `tests/keepassxc_cli.rs` (ignored).

mod common;

use common::kdbx::{self, uuid, Side as S, WEIRD, WEIRD_GROUP};
use ede_secrets::sync::{
    keeper::{Report, Side},
    keepassxc::{
        output::{parse, render, Kind, Trailer},
        report::build,
        xml::{summarize, time, uuid_text},
    },
};

const DRY_RUN_1: &str = include_str!("data/keepassxc-2.8.0-dry-run-1.txt");
const MERGE_1: &str = include_str!("data/keepassxc-2.8.0-merge-1.txt");
const DRY_RUN_2: &str = include_str!("data/keepassxc-2.8.0-dry-run-2.txt");
const MERGE_2: &str = include_str!("data/keepassxc-2.8.0-merge-2.txt");

fn ids(list: impl IntoIterator<Item = String>) -> Vec<String> {
    let mut v: Vec<String> = list.into_iter().collect();
    v.sort();
    v
}

#[test]
fn the_measured_output_splits_into_records() {
    let out = parse(DRY_RUN_1);
    assert!(out.unparsed.is_empty(), "{:?}", out.unparsed);
    assert_eq!(out.trailer, Some(Trailer::NotModified));
    let kinds: Vec<(Kind, &str)> = out.changes.iter().map(|c| (c.kind, c.uuid.as_str())).collect();
    assert_eq!(kinds.len(), 7);
    let weird = out.changes.iter().find(|c| c.uuid == uuid(15)).unwrap();
    assert_eq!(weird.kind, Kind::Modified);
    assert_eq!(weird.location, render(&["Root".into()], Some(WEIRD)));
    assert_eq!(weird.details.as_deref(), Some("Username, History (Add local modifications to new entry)"));
    let new = out.changes.iter().find(|c| c.uuid == uuid(22)).unwrap();
    assert_eq!(new.location, render(&["Root".into(), WEIRD_GROUP.into()], Some("New 'one'/x")));
    assert_eq!(new.details, None);
    let moved = out.changes.iter().find(|c| c.uuid == uuid(13)).unwrap();
    assert_eq!((moved.kind, moved.details.as_deref()), (Kind::Moved, Some("Previous location: Root")));

    assert_eq!(parse(MERGE_1).trailer, Some(Trailer::Merged));
    let two = parse(MERGE_2);
    assert!(two.unparsed.is_empty());
    let group = two.changes.iter().find(|c| c.uuid == uuid(2)).unwrap();
    assert_eq!((group.location.as_str(), group.details.as_deref()), ("'/Root/G renamed'", Some("Group name, Modification time")));
}

#[test]
fn what_is_not_a_record_is_unparsed_never_dropped() {
    let u = uuid(5);
    let upper = uuid(0xabc).to_uppercase();
    let cases: Vec<(String, usize, Vec<String>)> = vec![
        (String::new(), 0, vec![]),
        ("Something new\n".into(), 0, vec!["Something new".into()]),
        (format!("\tAdded: '/Root'/'A' [{{{u}}}]\nsome other line\nDatabase was not modified by merge operation.\n"), 1, vec!["some other line".into()]),
        // A record that never closes takes the lines after it and is unparsed whole.
        ("\tAdded: '/Root'/'A' [{nope}]\nmore\n".into(), 0, vec!["\tAdded: '/Root'/'A' [{nope}]\nmore".into()]),
        // Not the measured format: an upper-case UUID, no quotes.
        (format!("\tAdded: '/Root'/'A' [{{{upper}}}]\n"), 0, vec![format!("\tAdded: '/Root'/'A' [{{{upper}}}]")]),
        (format!("\tAdded: /Root/A [{{{u}}}]\n"), 0, vec![format!("\tAdded: /Root/A [{{{u}}}]")]),
        // Nothing after the trailer.
        (format!("Database was not modified by merge operation.\n\tAdded: '/Root'/'A' [{{{u}}}]\n"), 0, vec![format!("\tAdded: '/Root'/'A' [{{{u}}}]")]),
    ];
    for (text, changes, unparsed) in cases {
        let out = parse(&text);
        assert_eq!((out.changes.len(), out.unparsed), (changes, unparsed), "{text:?}");
    }
    // A title holding a UUID-like part: the first one after which the
    // record can end closes it (when that is still wrong, the files' titles
    // do not match and the record is unparsed, see below).
    let out = parse(&format!("\tAdded: '/Root'/'a' [{{{u}}}] (b' [{{{u}}}]\n"));
    assert_eq!(out.changes.len(), 1);
    assert_eq!(out.changes[0].location, format!("'/Root'/'a' [{{{u}}}] (b'"));
}

#[test]
fn xml_summaries_keep_names_and_times_only() {
    let summary = summarize(kdbx::scenario1(S::Conflict, false).as_bytes()).unwrap();
    let weird = &summary.entries[&uuid(15)];
    assert_eq!(weird.title, WEIRD);
    assert_eq!(weird.group, ["Root"]);
    assert_eq!(weird.modified, time(kdbx::T2).unwrap());
    assert_eq!(weird.history, [time(kdbx::T0).unwrap()]);
    assert_eq!(summary.entries[&uuid(22)].group, ["Root", WEIRD_GROUP]);
    assert_eq!(summary.entries[&uuid(11)].group, ["Root", "Recycle Bin"]);
    assert_eq!(summary.entries[&uuid(11)].location_changed, time(kdbx::T2).unwrap());
    assert_eq!(summary.groups[&uuid(2)], ["Root", WEIRD_GROUP]);
    assert!(!summary.entries.contains_key(&uuid(12)) || summary.deleted.is_empty());
    let main = summarize(kdbx::scenario1(S::Main, false).as_bytes()).unwrap();
    assert_eq!(main.deleted.iter().cloned().collect::<Vec<_>>(), [uuid(12)]);
    // History versions are not entries.
    assert_eq!(main.entries.len(), 6);
    // KDBX 4's binary times and KDBX 3's text times agree.
    assert_eq!(time("ALDn4A4AAAA="), time(kdbx::T0));
    assert_eq!(time("2026-01-01T00:00:00Z").unwrap() - time("2025-12-31T23:59:59Z").unwrap(), 1);
    assert_eq!(time("0001-01-01T00:00:00Z"), Some(0));
    assert_eq!(uuid_text("AAAAAAAAAAAAAAAAAAAAFQ=="), Some(uuid(0x15)));
    assert!(summarize(&b"<KeePassFile><Root></Root></KeePassFile>"[..]).is_err());
    assert!(summarize(&b"<KeePassFile><Root><Group>"[..]).is_err());
}

fn report1(text: &str, dry_run: bool) -> Report {
    let target = summarize(kdbx::scenario1(S::Main, false).as_bytes()).unwrap();
    let source = summarize(kdbx::scenario1(S::Conflict, false).as_bytes()).unwrap();
    build(&parse(text), &target, &source, dry_run)
}

#[test]
fn scenario_1_reports_added_changed_on_both_sides_and_returned() {
    for (text, dry_run) in [(DRY_RUN_1, true), (MERGE_1, false)] {
        let r = report1(text, dry_run);
        assert!(r.unparsed.is_empty(), "{:?}", r.unparsed);
        assert_eq!(ids(r.added.iter().map(|e| e.uuid.clone())), [uuid(0x15), uuid(0x16)]);
        let new = r.added.iter().find(|e| e.uuid == uuid(0x16)).unwrap();
        assert_eq!((new.title.as_str(), new.group.clone()), ("New 'one'/x", vec!["Root".to_string(), WEIRD_GROUP.to_string()]));
        // E1: both changed, this side newer. E2: changed here, binned there.
        let both: Vec<(String, Side)> = r.changed_both.iter().map(|b| (b.entry.title.clone(), b.winner)).collect();
        assert_eq!(both, [("E1".to_string(), Side::Target), ("E2".to_string(), Side::Target)]);
        // D: deleted permanently here, back from there.
        assert_eq!(r.returned.len(), 1);
        assert_eq!((r.returned[0].entry.title.as_str(), r.returned[0].deleted_on), ("D", Side::Target));
    }
    // The dry run's trailer on a real merge (and the other way round) is unparsed.
    assert!(!report1(MERGE_1, true).unparsed.is_empty());
}

#[test]
fn scenario_2_reports_a_deletion_on_the_other_side_the_cli_does_not_print() {
    let target = summarize(kdbx::scenario2(S::Main).as_bytes()).unwrap();
    let source = summarize(kdbx::scenario2(S::Conflict).as_bytes()).unwrap();
    for (text, dry_run) in [(DRY_RUN_2, true), (MERGE_2, false)] {
        let r = build(&parse(text), &target, &source, dry_run);
        assert!(r.unparsed.is_empty(), "{:?}", r.unparsed);
        assert_eq!(r.added.iter().map(|e| (e.title.as_str(), e.group.join("/"))).collect::<Vec<_>>(), [("in new group", "Root/NewG".to_string())]);
        // B2: binned here, changed there later: that change wins, the entry stays in the bin.
        assert_eq!(r.changed_both.iter().map(|b| (b.entry.title.as_str(), b.winner)).collect::<Vec<_>>(), [("B2", Side::Source)]);
        assert_eq!(r.returned.iter().map(|b| (b.entry.title.as_str(), b.deleted_on)).collect::<Vec<_>>(), [("D2", Side::Source)]);
    }
}

#[test]
fn records_the_files_do_not_explain_are_unparsed() {
    let target = summarize(kdbx::scenario1(S::Main, false).as_bytes()).unwrap();
    let source = summarize(kdbx::scenario1(S::Conflict, false).as_bytes()).unwrap();
    // A title that does not match the file's, a UUID no file has, a Deleted record.
    let text = DRY_RUN_1.replace("'/Root'/'Y'", "'/Root'/'Not Y'").replace("Database was", &format!("\tAdded: '/Root'/'Q' [{{{}}}]\n\tDeleted: '/Root'/'T' [{{{}}}]\nDatabase was", uuid(99), uuid(14)));
    let r = build(&parse(&text), &target, &source, true);
    assert!(r.added.iter().all(|e| e.title != "Y"));
    assert_eq!(r.unparsed.len(), 4, "{:#?}", r.unparsed);
    assert!(r.unparsed.iter().any(|l| l.contains("'Not Y'")));
    assert!(r.unparsed.iter().any(|l| l.starts_with("keepassxc-cli named")));
    // No output at all is no merge.
    assert!(!build(&parse(""), &target, &source, true).unparsed.is_empty());
}
