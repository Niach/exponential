//! A merge's [`Report`] from what `keepassxc-cli` printed and what the two
//! files held before it (design v3 §5.5, measured on 2.8.0):
//!
//! - **added**: the CLI's `Added` entry records, each matched by UUID to
//!   the source's entry and checked against its title and group path;
//! - **returned**: an `Added` entry whose UUID is in the target's deleted
//!   objects (the target's device had deleted it permanently; 2.8.0 brings
//!   it back and still keeps the UUID among the deleted objects), and an
//!   entry the target has whose UUID is in the source's deleted objects
//!   (the merge keeps it; the deleting device gets it back with the merged
//!   file). The CLI prints nothing for the second kind;
//! - **changedBoth**: an entry both files have where each side holds a
//!   change the other lacks: its modification time is neither the other
//!   side's nor in the other side's history, or it moved later than the
//!   other side and to another group (a move to the recycle bin is a
//!   change). The newer modification wins as a whole; the CLI's own
//!   `Modified` lines cannot tell this from a one-sided change.
//!
//! A record that names no entry or group of either file, a `Deleted` or
//! `Metadata` record (2.8.0 printed neither in any measured case), a line
//! that is no record, and a CLI added list that differs from the files'
//! all go to `unparsed`: shown, never dropped.

use std::collections::BTreeSet;

use super::{
    output::{render, Kind, Output, Trailer},
    xml::{EntryInfo, Summary},
};
use crate::sync::keeper::{BothChanged, EntryRef, Report, Returned, Side};

fn entry_ref(uuid: &str, info: &EntryInfo) -> EntryRef {
    EntryRef { uuid: uuid.to_string(), title: info.title.clone(), group: info.group.clone() }
}

/// `a` holds a change `b` lacks.
fn ahead(a: &EntryInfo, b: &EntryInfo) -> bool {
    let content = a.modified != b.modified && !b.history.contains(&a.modified);
    let moved = a.location_changed > b.location_changed && a.group_uuid != b.group_uuid;
    content || moved
}

/// `dry_run`: the output of `merge --dry-run` (which never says merged).
pub fn build(output: &Output, target: &Summary, source: &Summary, dry_run: bool) -> Report {
    let mut report = Report { unparsed: output.unparsed.clone(), ..Report::default() };
    match output.trailer {
        Some(Trailer::NotModified) => {}
        Some(Trailer::Merged) if !dry_run => {}
        Some(Trailer::Merged) => report.unparsed.push("a dry run said it merged".into()),
        None => report.unparsed.push("keepassxc-cli's output did not end as a merge does".into()),
    }
    let mut cli_added = BTreeSet::new();
    for change in &output.changes {
        let entry = [source, target].into_iter().find_map(|s| s.entries.get(&change.uuid).filter(|e| render(&e.group, Some(&e.title)) == change.location));
        let group = [source, target].into_iter().any(|s| s.groups.get(&change.uuid).is_some_and(|g| render(g, None) == change.location));
        match (change.kind, entry) {
            (Kind::Added, Some(info)) => {
                cli_added.insert(change.uuid.clone());
                if target.deleted.contains(&change.uuid) {
                    report.returned.push(Returned { entry: entry_ref(&change.uuid, info), deleted_on: Side::Target });
                } else {
                    report.added.push(entry_ref(&change.uuid, info));
                }
            }
            (Kind::Modified | Kind::Moved, Some(_)) => {}
            (Kind::Added | Kind::Modified | Kind::Moved, None) if group => {}
            _ => report.unparsed.push(change.raw.clone()),
        }
    }
    let expected: BTreeSet<String> = source.entries.keys().filter(|u| !target.entries.contains_key(*u)).cloned().collect();
    if cli_added != expected {
        report.unparsed.push(format!("keepassxc-cli named {} added entries, the files differ by {}", cli_added.len(), expected.len()));
    }
    for (uuid, t) in &target.entries {
        if let Some(s) = source.entries.get(uuid) {
            if ahead(t, s) && ahead(s, t) {
                let (winner, info) = if s.modified > t.modified { (Side::Source, s) } else { (Side::Target, t) };
                report.changed_both.push(BothChanged { entry: entry_ref(uuid, info), winner });
            }
        } else if source.deleted.contains(uuid) {
            report.returned.push(Returned { entry: entry_ref(uuid, t), deleted_on: Side::Source });
        }
    }
    report
}
