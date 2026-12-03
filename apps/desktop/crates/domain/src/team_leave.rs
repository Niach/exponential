//! #FEED-328 (fixtures/team-leave.json): LEAVING A TEAM. Rust twin of
//! `packages/domain-contract/src/team-leave.ts`; replays `dropCases` whole.

const TEAM_LEAVE_JSON: &str = include_str!("../../../../../packages/domain-contract/fixtures/team-leave.json");

/// Where the desktop lands after Leave team: the team's settings close back to Home.
pub const TEAM_LEAVE_LANDING_DESKTOP: &str = "home";
/// The failed-action verb + thing (`Couldn't leave the team`).
pub const TEAM_LEAVE_FAILURE_VERB: &str = "leave";
pub const TEAM_LEAVE_FAILURE_THING: &str = "the team";

/// The local rows a left team takes with it, as `(table, column)`: the `teams`
/// row by `id`, and in every other synced table with an exact `team_id`
/// column, the team's rows by `team_id`. Input order kept; other tables wait
/// for the refetch.
pub fn team_leave_drops<N, C>(tables: &[(N, Vec<C>)]) -> Vec<(String, &'static str)>
where
    N: AsRef<str>,
    C: AsRef<str>,
{
    tables
        .iter()
        .filter_map(|(name, columns)| {
            let name = name.as_ref();
            if name == "teams" {
                Some((name.to_string(), "id"))
            } else if columns.iter().any(|c| c.as_ref() == "team_id") {
                Some((name.to_string(), "team_id"))
            } else {
                None
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    fn fixture() -> Value {
        serde_json::from_str(TEAM_LEAVE_JSON).unwrap()
    }

    #[test]
    fn landing_and_failure_match_the_fixture() {
        let f = fixture();
        assert_eq!(f["landing"]["desktop"], TEAM_LEAVE_LANDING_DESKTOP);
        assert_eq!(f["failure"]["verb"], TEAM_LEAVE_FAILURE_VERB);
        assert_eq!(f["failure"]["thing"], TEAM_LEAVE_FAILURE_THING);
    }

    #[test]
    fn drop_cases_replay() {
        let f = fixture();
        let cases = f["dropCases"].as_array().unwrap();
        assert_eq!(cases.len(), 4);
        for case in cases {
            let tables: Vec<(String, Vec<String>)> = case["tables"]
                .as_array()
                .unwrap()
                .iter()
                .map(|t| {
                    let cols = t["columns"].as_array().unwrap().iter().map(|c| c.as_str().unwrap().to_string()).collect();
                    (t["name"].as_str().unwrap().to_string(), cols)
                })
                .collect();
            let want: Vec<(String, String)> = case["drops"]
                .as_array()
                .unwrap()
                .iter()
                .map(|d| (d["table"].as_str().unwrap().to_string(), d["column"].as_str().unwrap().to_string()))
                .collect();
            let got: Vec<(String, String)> =
                team_leave_drops(&tables).into_iter().map(|(t, c)| (t, c.to_string())).collect();
            assert_eq!(got, want, "{}", case["name"]);
        }
    }
}
