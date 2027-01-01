//! #AOS-4: the person's ONE model per job (`fixtures/model-jobs.json`
//! STORAGE). It rides every `devices.heartbeat` as `modelJobs`; a computer
//! hands its own picks up with [`push`]; a person's client reads it with
//! [`get`] and saves a pick with [`update`].

use domain::model_jobs::ModelJobs;
use serde::{Deserialize, Serialize};

use crate::{ApiError, TrpcClient};

/// The person's row.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StoredModelJobs {
    pub jobs: ModelJobs,
    /// The row's stamp, compared for equality only.
    pub updated_at: String,
}

/// `modelJobs.update`'s answer: `conflict` = the row moved and nothing was
/// written; `current` = the row now.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct Pushed {
    #[serde(default)]
    pub conflict: bool,
    #[serde(default)]
    pub current: Option<StoredModelJobs>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct UpdateInput<'a> {
    jobs: &'a ModelJobs,
    /// Always sent, null included: a computer never writes blindly.
    expected_updated_at: Option<&'a str>,
}

/// A computer's `modelJobs.update`: `jobs` = only what it changes,
/// `expected` = the stamp it last took over (`None` = there was no row).
pub fn push(trpc: &TrpcClient, jobs: &ModelJobs, expected: Option<&str>) -> Result<Pushed, ApiError> {
    trpc.mutation("modelJobs.update", &UpdateInput { jobs, expected_updated_at: expected })
}

/// `modelJobs.get`: the person's row (`None` = nothing picked yet).
pub fn get(trpc: &TrpcClient) -> Result<Option<StoredModelJobs>, ApiError> {
    trpc.query("modelJobs.get")
}

/// A person's pick in Settings: `jobs` = only what changes, the last write
/// wins (no stamp).
pub fn update(trpc: &TrpcClient, jobs: &ModelJobs) -> Result<Pushed, ApiError> {
    trpc.mutation("modelJobs.update", &serde_json::json!({ "jobs": jobs }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::trpc::tests::one_shot_server;
    use std::sync::Arc;

    #[test]
    fn a_push_states_the_stamp_it_knows_null_included() {
        let (url, sent) = one_shot_server(
            200,
            r#"{"result":{"data":{"conflict":true,"current":{"jobs":{"interface":{"kind":"off"}},"updatedAt":"2026-12-28T10:00:00.000Z"}}}}"#,
        );
        let jobs = domain::model_jobs::clamp(&serde_json::json!({ "fallback": { "kind": "off" } }));
        let answer = push(&TrpcClient::new(&url, Arc::new(crate::StaticToken("tok".to_string()))), &jobs, None).unwrap();
        assert!(answer.conflict);
        assert_eq!(answer.current.unwrap().updated_at, "2026-12-28T10:00:00.000Z");
        let sent = sent.recv().unwrap();
        assert!(sent.contains("/api/trpc/modelJobs.update"), "{sent}");
        assert!(sent.contains(r#"{"jobs":{"fallback":{"kind":"off"}},"expectedUpdatedAt":null}"#), "{sent}");
    }
    #[test]
    fn a_pick_in_settings_states_no_stamp() {
        let (url, sent) = one_shot_server(200, r#"{"result":{"data":{"conflict":false,"current":null}}}"#);
        let jobs = domain::model_jobs::clamp(&serde_json::json!({ "interface": { "kind": "off" } }));
        update(&TrpcClient::new(&url, Arc::new(crate::StaticToken("tok".to_string()))), &jobs).unwrap();
        let sent = sent.recv().unwrap();
        assert!(sent.contains(r#"{"jobs":{"interface":{"kind":"off"}}}"#), "{sent}");
    }

    #[test]
    fn nobody_picked_yet_is_no_row() {
        let (url, _sent) = one_shot_server(200, r#"{"result":{"data":null}}"#);
        assert_eq!(get(&TrpcClient::new(&url, Arc::new(crate::StaticToken("tok".to_string())))).unwrap(), None);
    }
}
