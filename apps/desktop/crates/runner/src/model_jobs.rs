//! #AOS-4: this computer's copy of the ONE model per job
//! ([`coding::model_jobs`]) kept in step with the person's row, for both
//! hosts: the background service's beat and the desktop app's.

use std::path::Path;

use api::model_jobs::StoredModelJobs;
use api::{Account, AuthStore};
use runner_core::backends::{self, Registry};

use crate::exponential_kind::{ACCOUNT_ID, KIND};

/// Whether `account_id`'s row is the one `data_dir`'s copy follows. A
/// backend's own folder has one account; the main folder follows the main
/// account, however many the desktop app beats for.
fn follows(data_dir: &Path, account_id: &str) -> bool {
    if backends::machine_dir(data_dir) != data_dir {
        return true;
    }
    let root = Registry::load(data_dir)
        .ok()
        .flatten()
        .and_then(|registry| registry.primary().cloned())
        .filter(|entry| entry.kind == KIND)
        .and_then(|entry| entry.config_str(ACCOUNT_ID).map(str::to_string));
    let signed_in = AuthStore::load(data_dir.to_path_buf()).signed_in_accounts();
    main_account(&signed_in, root.as_deref(), coding::model_jobs::owner(data_dir).as_deref()) == Some(account_id)
}

/// The root backend's account, else the one the copy follows already, else
/// the first one signed in.
fn main_account<'a>(signed_in: &'a [Account], root: Option<&str>, owner: Option<&str>) -> Option<&'a str> {
    let find = |id: Option<&str>| signed_in.iter().find(|account| Some(account.id.as_str()) == id);
    find(root)
        .or_else(|| find(owner))
        .or_else(|| signed_in.iter().find(|account| !account.is_local()))
        .map(|account| account.id.as_str())
}

/// A beat's `modelJobs` for `account_id` (`None` inside = no row yet): take
/// it over, then hand up what was picked or converted here.
pub fn sync(trpc: &api::TrpcClient, data_dir: &Path, account_id: &str, row: Option<&StoredModelJobs>) {
    // #EXP-2161: a space's models are its host's.
    if api::member_spaces::active() || !follows(data_dir, account_id) {
        return;
    }
    if let Err(err) = step(trpc, data_dir, account_id, row) {
        log::warn!("model jobs: models.json: {err}");
    }
}

fn step(trpc: &api::TrpcClient, data_dir: &Path, account_id: &str, row: Option<&StoredModelJobs>) -> std::io::Result<()> {
    coding::model_jobs::convert_settings(data_dir)?;
    let mut left = coding::model_jobs::observe(data_dir, account_id, row)?;
    // Once more after a conflict; what is left then waits for the next beat.
    for _ in 0..2 {
        let Some(push) = left.take() else { break };
        match api::model_jobs::push(trpc, &push.jobs, push.expected.as_deref()) {
            Ok(answer) => left = coding::model_jobs::answered(data_dir, account_id, &push, &answer)?,
            // Offline or refused: the picks stay pending.
            Err(err) => log::debug!("model jobs: push failed ({err}), queued"),
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn account(id: &str) -> Account {
        serde_json::from_value(serde_json::json!({ "id": id, "instanceUrl": "https://x.example", "email": "", "userId": id })).unwrap()
    }

    #[test]
    fn the_main_folder_follows_one_account() {
        let both = [account("a"), account("b")];
        assert_eq!(main_account(&both, Some("b"), Some("a")), Some("b"), "the root backend's");
        assert_eq!(main_account(&both, None, Some("b")), Some("b"), "the one it follows");
        assert_eq!(main_account(&both, None, None), Some("a"));
        assert_eq!(main_account(&both, Some("gone"), Some("gone")), Some("a"), "signed out");
        assert_eq!(main_account(&[], None, None), None);
    }
}
