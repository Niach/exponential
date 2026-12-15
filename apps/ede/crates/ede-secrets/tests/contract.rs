//! packages/ede/fixtures/secrets-sync.json replayed (#EDE-316): the
//! conflict-copy names and the keeper's transitions.

use std::path::Path;

use ede_secrets::sync::{
    keeper::{Event, Phase, Step},
    naming::{conflict_of, sort_oldest_first, ConflictCopy, ConflictName},
};
use serde_json::Value;

const FIXTURE: &str = include_str!("../../../../../packages/ede/fixtures/secrets-sync.json");

fn fixture() -> Value {
    serde_json::from_str(FIXTURE).unwrap()
}

#[test]
fn naming_cases() {
    let fixture = fixture();
    let known = Path::new("/sync").join(fixture["known"].as_str().unwrap());
    for case in fixture["namingCases"].as_array().unwrap() {
        let name = case["name"].as_str().unwrap();
        let file = case["file"].as_str().unwrap();
        let got = ConflictName::parse(file).map(|n| serde_json::json!({"base": n.base, "stamp": n.stamp.to_string(), "device": n.device}));
        assert_eq!(got.unwrap_or(Value::Null), case["expected"], "{name}");
        assert_eq!(conflict_of(&known, &known.with_file_name(file)).is_some(), case["ofKnown"].as_bool().unwrap(), "{name}: of the known file");
    }
}

#[test]
fn a_copy_in_another_folder_is_not_the_files() {
    let known = Path::new("/sync/Passwords.kdbx");
    assert!(conflict_of(known, Path::new("/other/Passwords.sync-conflict-20261215-101112-ABCDEFG.kdbx")).is_none());
}

#[test]
fn order_cases() {
    for case in fixture()["orderCases"].as_array().unwrap() {
        let mut copies: Vec<ConflictCopy> = case["files"].as_array().unwrap().iter().map(|f| {
            let f = f.as_str().unwrap();
            ConflictCopy { path: Path::new("/sync").join(f), name: ConflictName::parse(f).unwrap() }
        }).collect();
        sort_oldest_first(&mut copies);
        let got: Vec<&str> = copies.iter().map(|c| c.file_name()).collect();
        let expected: Vec<&str> = case["expected"].as_array().unwrap().iter().map(|f| f.as_str().unwrap()).collect();
        assert_eq!(got, expected, "{}", case["name"]);
    }
}

fn phase(s: &str) -> Phase {
    serde_json::from_value(Value::String(s.into())).unwrap()
}

#[test]
fn transitions_are_the_whole_table() {
    let fixture = fixture();
    let listed: Vec<(Phase, Event, Phase)> = fixture["transitions"].as_array().unwrap().iter().map(|t| {
        let event = t["event"].as_str().unwrap();
        (phase(t["from"].as_str().unwrap()), Event::parse(event).unwrap_or_else(|| panic!("event {event}")), phase(t["to"].as_str().unwrap()))
    }).collect();
    let phases = [Phase::Detected, Phase::BackedUp, Phase::DryRun, Phase::Merged, Phase::Moved, Phase::Done, Phase::Failed];
    let steps = [Step::Backup, Step::DryRun, Step::Merge, Step::Move, Step::Finish];
    let mut events: Vec<Event> = steps.iter().flat_map(|s| [Event::Ok(*s), Event::Failed(*s)]).collect();
    events.extend([Event::ConflictsChanged, Event::MainChanged]);
    for from in phases {
        for event in &events {
            let expected = listed.iter().find(|(f, e, _)| *f == from && e == event).map(|(_, _, to)| *to);
            assert_eq!(from.next(*event), expected, "{from:?} on {event:?}");
        }
    }
}
