//! Replays `packages/domain-contract/fixtures/sessions-history.json`'s
//! `fanout` (#EXP-2343): which devices are asked, the reach sent up, the
//! merge and the holder's rule.

use history_index::fanout::{self, Install, PeerAnswer};
use history_index::history;
use serde_json::{json, Value};

fn fixture() -> Value {
    serde_json::from_str(include_str!("../../../../../packages/domain-contract/fixtures/sessions-history.json"))
        .expect("fixture parses")
}

fn strings(v: &Value) -> Vec<String> {
    v.as_array().unwrap().iter().map(|s| s.as_str().unwrap().to_string()).collect()
}

fn text(v: &Value, key: &str) -> Option<String> {
    v.get(key).and_then(Value::as_str).map(str::to_string)
}

#[test]
fn constants_match_the_crate() {
    let f = &fixture()["fanout"];
    assert_eq!(f["fanoutDevicesMax"], fanout::FANOUT_DEVICES_MAX as u64);
    assert_eq!(f["fanoutTimeoutMs"], fanout::FANOUT_TIMEOUT_MS);
    assert_eq!(f["unreachedError"], fanout::UNREACHED_ERROR);
    assert_eq!(f["refusedError"], fanout::REFUSED_ERROR);
    assert_eq!(f["tooLargeError"], fanout::TOO_LARGE_ERROR);
}

#[test]
fn peers_cases() {
    for case in fixture()["fanout"]["peers"]["cases"].as_array().unwrap() {
        let name = case["name"].as_str().unwrap();
        let installs: Vec<Install> = case["installs"]
            .as_array()
            .unwrap()
            .iter()
            .map(|i| Install {
                endpoint_id: text(i, "endpointId").unwrap(),
                user_id: text(i, "userId").unwrap(),
                kind: text(i, "kind").unwrap(),
                device_id: text(i, "deviceId"),
                last_seen_at: text(i, "lastSeenAt"),
            })
            .collect();
        let got = fanout::peers(
            &installs,
            case["userId"].as_str().unwrap(),
            case["deviceId"].as_str(),
            case["selfEndpoint"].as_str().unwrap(),
            case["device"].as_str(),
        );
        let got: Vec<Value> = got.iter().map(|p| json!({ "endpointId": p.endpoint_id, "deviceId": p.device_id })).collect();
        assert_eq!(Value::Array(got), case["expect"], "{name}");
    }
}

#[test]
fn reach_cases() {
    for case in fixture()["fanout"]["reach"]["cases"].as_array().unwrap() {
        let name = case["name"].as_str().unwrap();
        let peers: Vec<Vec<String>> = case["peers"].as_array().unwrap().iter().map(strings).collect();
        let max = case["reachMax"].as_u64().map_or(history::REACH_MAX, |m| m as usize);
        let got = fanout::union_reach(&strings(&case["local"]), &peers, max);
        assert_eq!(got, strings(&case["expect"]), "{name}");
    }
}

#[test]
fn merge_cases() {
    for case in fixture()["fanout"]["merge"]["cases"].as_array().unwrap() {
        let name = case["name"].as_str().unwrap();
        let args = history::parse(&case["args"]).unwrap();
        let local = Some(case["local"].clone()).filter(|v| !v.is_null());
        let peers: Vec<(String, PeerAnswer)> = case["peers"]
            .as_array()
            .unwrap()
            .iter()
            .map(|p| {
                let said = match (p.get("answer"), text(p, "error")) {
                    (_, Some(error)) => PeerAnswer::Error(error),
                    (Some(answer), None) if !answer.is_null() => PeerAnswer::Answer(answer.clone()),
                    _ => PeerAnswer::Silent,
                };
                (text(p, "deviceId").unwrap(), said)
            })
            .collect();
        let got = fanout::merge(args.mode, args.limit, local, &peers);
        match text(case, "error") {
            Some(error) => assert_eq!(got, Err(error), "{name}"),
            None => assert_eq!(got.unwrap(), case["expect"], "{name}"),
        }
    }
}

#[test]
fn holder_cases() {
    for case in fixture()["fanout"]["holder"]["cases"].as_array().unwrap() {
        let name = case["name"].as_str().unwrap();
        let asker = case["askerUserId"].as_str();
        let owner = asker == case["ownUserId"].as_str();
        let rows = &case["rows"];
        // The steer access rule over the row (steer-enet.json `access`).
        let allowed = |id: &str| -> Option<bool> {
            let row = rows.get(id)?;
            Some(asker == row["starterUserId"].as_str() || row["shared"] == true)
        };
        let got = fanout::holder_kept(owner, &strings(&case["asked"]), &allowed);
        match text(case, "error") {
            Some(error) => assert_eq!(got, Err(error), "{name}"),
            None => assert_eq!(got.unwrap(), strings(&case["expect"]), "{name}"),
        }
    }
}
