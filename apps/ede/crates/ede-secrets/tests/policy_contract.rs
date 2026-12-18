//! packages/ede/fixtures/secrets-policy.json replayed (#EDE-316): the
//! vocabulary tables and the decision table, grants made through the real
//! ask → approve flow.

mod policy_common;

use ede_secrets::{
    adapter::ItemKind,
    grants::Lifetime,
    policy::*,
};
use policy_common::*;
use serde_json::{json, Value};
use std::collections::BTreeSet;

fn consumer_of(v: &Value) -> Result<Consumer, DenyReason> {
    Consumer::from_channel(v["kind"].as_str().unwrap(), v["id"].as_str(), v["hash"].as_str())
}

fn strs(v: &Value) -> Vec<String> {
    v.as_array().unwrap().iter().map(|s| s.as_str().unwrap().to_owned()).collect()
}

#[test]
fn operations_by_kind() {
    let f = fixture();
    let table = f["operationsByKind"].as_object().unwrap();
    assert_eq!(table.len(), 6);
    for (kind, ops) in table {
        let kind: ItemKind = serde_json::from_value(json!(kind)).unwrap();
        let got: Vec<String> = Operation::for_kind(kind).iter().map(|o| o.as_str().to_owned()).collect();
        assert_eq!(got, strs(ops), "{kind:?}");
    }
}

#[test]
fn destinations_by_operation() {
    let f = fixture();
    let table = f["destinationsByOperation"].as_object().unwrap();
    for op in Operation::ALL {
        let got: Vec<String> = op.destinations().iter().map(|d| serde_json::to_value(d).unwrap().as_str().unwrap().to_owned()).collect();
        match table.get(op.as_str()) {
            Some(ds) => assert_eq!(got, strs(ds), "{op}"),
            None => assert!(op.is_managing() && got.is_empty(), "{op}"),
        }
        assert_eq!(Operation::parse(op.as_str()), Some(op));
    }
    let person_only: Vec<String> = [DestinationKind::Pipe, DestinationKind::Fill, DestinationKind::Clipboard, DestinationKind::View].into_iter().filter(|d| d.person_only()).map(|d| serde_json::to_value(d).unwrap().as_str().unwrap().to_owned()).collect();
    assert_eq!(person_only, strs(&f["personOnlyDestinations"]));
}

#[test]
fn approve_choices() {
    let f = fixture();
    let table = &f["approveChoices"];
    let t = t0();
    for (kind, consumer) in [("session", session("s1")), ("package", package("aaaa1111")), ("person", person())] {
        for (which, req) in [("reveal", request("e1", Operation::Reveal, Destination::View)), ("other", request("e1", Operation::UseLogin, Destination::Pipe))] {
            let offered = strs(&table[kind][which]);
            for choice in [Choice::Deny, Choice::Once, Choice::Session, Choice::Standing] {
                let name = serde_json::to_value(choice).unwrap().as_str().unwrap().to_owned();
                let mut rig = Rig::new();
                let mut req = req.clone();
                if !consumer.is_person() && which == "reveal" {
                    // Never asked at all: decide denies it.
                    assert!(matches!(rig.policy.decide(&consumer, &own(), &clean(), req, t), Decision::Deny { reason: DenyReason::RevealPersonOnly }));
                    assert!(offered.is_empty());
                    continue;
                }
                if consumer.is_person() && which == "other" {
                    req.destination = Destination::Clipboard;
                }
                if consumer.is_package() && which == "other" {
                    req.destination = Destination::Fill { space: 2, field: "login.password".into() };
                }
                let prompt = rig.ask(&consumer, req, t);
                let got = rig.answer(&prompt, choice, t);
                assert_eq!(got.is_ok(), offered.contains(&name), "{kind} {which} {name}: {got:?}");
                if got.is_err() {
                    assert_eq!(got.unwrap_err(), DenyReason::ChoiceNotAllowed);
                }
            }
        }
    }
}

fn spaces_of(case: &Value) -> BTreeSet<SpaceId> {
    match case.get("spaces") {
        Some(s) => s.as_array().unwrap().iter().map(|s| s.as_u64().unwrap() as SpaceId).collect(),
        None => own(),
    }
}

/// `t` moved by `seconds` (negative = earlier) on both clocks.
fn at(t: Now, seconds: i64) -> Now {
    Now::new(UnixTime((t.wall.0 as i64 + seconds) as u64), (t.tick as i64 + seconds * 1000) as u64)
}

/// Moves the replay's clock to `to` the way the service does: a sweep at
/// least every five minutes (the fixture's times only go forward).
fn go(rig: &mut Rig, last: &mut Option<Now>, to: Now) {
    if let Some(from) = *last {
        assert!(to.tick >= from.tick, "the fixture's times go forward");
        rig.walk(from, to);
    }
    *last = Some(to);
}

fn grant_from(rig: &mut Rig, g: &Value, t: Now, last: &mut Option<Now>) {
    let at = at(t, g["at"].as_i64().unwrap());
    go(rig, last, at);
    let item = g["item"].as_str().unwrap();
    let operation = Operation::parse(g["operation"].as_str().unwrap()).unwrap();
    let destination: Destination = serde_json::from_value(g["destination"].clone()).unwrap();
    if g["holder"] == "any_session" {
        assert!(!matches!(destination, Destination::Fill { .. }), "always allow by fill: not in the fixture");
        return rig.always_allow(item, operation, destination.kind(), at);
    }
    let consumer = consumer_of(&g["holder"]).unwrap();
    let choice = match g["lifetime"].as_str().unwrap() {
        "once" => Choice::Once,
        "session" => Choice::Session,
        "standing" => Choice::Standing,
        other => panic!("lifetime {other}"),
    };
    let allowance = rig.grant(&consumer, request(item, operation, destination), choice, at);
    if g["spent"] == true {
        rig.policy.confirm_use(allowance, &own(), &clean(), at).unwrap();
    }
}

/// The cases the spec cannot lose: a replay of a cut fixture fails here.
const REQUIRED: &[&str] = &[
    "no setting, no grant: ask",
    "a session grant allows its session",
    "another session's grant is not this session's",
    "a fill grant does not cover another field",
    "a fill into a space that is not the consumer's",
    "a grant does not follow a space that changed hands",
    "an ended session is denied, its grant gone",
    "screen_locked ends a session grant",
    "a session grant ends 8 hours after it was made",
    "a once approval is no grant for the next request",
    "never on the item beats a session grant",
    "never on a folder beats a standing grant",
    "a package reads no login: pipe is denied",
    "an ended session stays denied under always allow",
    "a fill field with a hidden character is malformed",
    "the nearer folder beats the farther one",
    "a package with another hash is another consumer",
    "never beats always allow",
    "reveal is the person's and always asks",
    "reveal by a session is denied",
    "the clipboard is the person's",
    "an unknown item",
    "an unknown consumer kind",
    "a request naming its own consumer is malformed",
];

#[test]
fn the_table_is_whole() {
    let f = fixture();
    let names: Vec<&str> = f["cases"].as_array().unwrap().iter().map(|c| c["name"].as_str().unwrap()).collect();
    assert_eq!(names.len(), 52, "the case count is pinned: a case added or removed changes it here too");
    for name in REQUIRED {
        assert!(names.contains(name), "missing case: {name}");
    }
    let mut unique = names.clone();
    unique.sort();
    unique.dedup();
    assert_eq!(unique.len(), names.len(), "case names are unique");
}

#[test]
fn decision_table() {
    let f = fixture();
    let t = t0();
    for case in f["cases"].as_array().unwrap() {
        let name = case["name"].as_str().unwrap();
        let mut rig = Rig::new();
        let mut last = None;
        for g in case["grants"].as_array().into_iter().flatten() {
            grant_from(&mut rig, g, t, &mut last);
        }
        for s in case["settings"].as_array().into_iter().flatten() {
            testing::set_setting(&mut rig.settings, &serde_json::from_value(s["scope"].clone()).unwrap(), Some(serde_json::from_value(s["setting"].clone()).unwrap())).unwrap();
        }
        for e in case["events"].as_array().into_iter().flatten() {
            let at = at(t, e["at"].as_i64().unwrap());
            go(&mut rig, &mut last, at);
            let event = match e["event"].as_str().unwrap() {
                "screen_locked" => Event::ScreenLocked,
                "session_ended" => Event::SessionEnded(SessionId(e["session"].as_str().unwrap().into())),
                other => panic!("event {other}"),
            };
            rig.policy.on_event(event, at).unwrap();
        }
        go(&mut rig, &mut last, t);
        let consumer = consumer_of(&case["consumer"]);
        let request = Request::parse(&case["request"]);
        let decision = match (&consumer, request) {
            (Err(reason), _) => rig.policy.deny_unparsed(None, *reason, t),
            (Ok(c), Err(reason)) => rig.policy.deny_unparsed(Some(c), reason, t),
            (Ok(c), Ok(r)) => rig.policy.decide(c, &spaces_of(case), &clean(), r, t),
        };
        let expected = &case["expected"];
        match (expected["decision"].as_str().unwrap(), decision) {
            ("allow", Decision::Allow { grant }) => {
                let lifetime: Lifetime = serde_json::from_value(expected["lifetime"].clone()).unwrap();
                assert_eq!(grant.lifetime(), lifetime, "{name}");
                rig.policy.confirm_use(grant, &spaces_of(case), &clean(), t).unwrap_or_else(|e| panic!("{name}: confirm_use {e}"));
            }
            ("ask", Decision::Ask { ticket }) => {
                assert_eq!(ticket.expires, t.plus(TICKET_TTL).wall, "{name}");
                assert_eq!(ticket.compute_digest(), ticket.digest, "{name}");
            }
            ("deny", Decision::Deny { reason }) => assert_eq!(json!(reason), expected["reason"], "{name}"),
            (want, got) => panic!("{name}: expected {want}, got {got:?}"),
        }
        let line = rig.last();
        for (key, want) in expected["log"].as_object().unwrap() {
            let got = &line[key];
            match (key.as_str(), want) {
                ("ticket" | "grant", Value::Bool(present)) => assert_eq!(!got.is_null(), *present, "{name}: log {key} in {line}"),
                _ => assert_eq!(got, want, "{name}: log {key} in {line}"),
            }
        }
        assert!(line["time"].as_str().unwrap().ends_with('Z'), "{name}");
        ede_secrets::audit::verify(rig.log.lines()).unwrap_or_else(|e| panic!("{name}: {e}"));
    }
}
