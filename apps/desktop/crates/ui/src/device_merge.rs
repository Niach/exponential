//! #EXP-2919: one computer = one device. An app that was a device of its own
//! and now stands beside the computer's service ([`crate::ede_component`])
//! asks the server to move what its former device held onto the service's
//! (`devices.merge`): sessions, agents, the Assistant, MCP servers, the
//! default flag. Shares are the owner's to decide; the empty device stays
//! until its owner removes it.
//!
//! The proof that both are this computer: one message signed by the
//! service's machine key and by this app's install key, both of which only
//! a process on it can read. The install registers under the former device
//! until then ([`leftover`]).
//!
//! `accounts/<id>/device-merge.json` keeps every list of what was about to
//! move, written BEFORE the server is let loose on it: what an undo needs.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

use api::devices::{InstallProof, MachineProof, MergeAnswer, MergeDevices};
use gpui::App;
use serde::{Deserialize, Serialize};
use steer::enet::InstallKind;

/// The former device's last beat has to age out, and the service register
/// that the app is here: both are over in a minute or two.
const RETRY: Duration = Duration::from_secs(60);
/// An unreachable or older server.
const RETRY_FAILED: Duration = Duration::from_secs(10 * 60);

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Record {
    /// Nothing is left to merge.
    done_at: Option<String>,
    /// Every answer that named something, the oldest first.
    plans: Vec<Plan>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Plan {
    from: String,
    into: String,
    planned_at: String,
    moved: serde_json::Value,
    left_out: serde_json::Value,
}

impl Record {
    /// Appended, never replaced: a merge whose answer got lost already moved
    /// the rows an earlier list names. The same list twice is one.
    fn note(&mut self, merge: &Merge, now: &str, moved: serde_json::Value, left_out: serde_json::Value) {
        if self.plans.last().is_some_and(|last| (&last.moved, &last.left_out) == (&moved, &left_out)) {
            return;
        }
        let (from, into) = (merge.from.clone(), merge.into.clone());
        self.plans.push(Plan { from, into, planned_at: now.to_string(), moved, left_out });
    }
}

fn record_path(data_dir: &Path, account_id: &str) -> PathBuf {
    data_dir.join("accounts").join(account_id).join("device-merge.json")
}

fn read_record(path: &Path) -> Record {
    std::fs::read_to_string(path).ok().and_then(|text| serde_json::from_str(&text).ok()).unwrap_or_default()
}

fn write_record(path: &Path, record: &Record) -> Result<(), String> {
    let text = serde_json::to_string_pretty(record).map_err(|err| err.to_string())?;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|err| err.to_string())?;
    }
    api::atomic_file::write_atomic(path, &format!("{text}\n")).map_err(|err| err.to_string())
}

/// The app's former device id while it still has to merge into the
/// service's; `None` = the app is the device, never was one, or is merged.
pub(crate) fn leftover(account: &api::Account, data_dir: &Path) -> Option<String> {
    crate::ede_component::service_dir()?;
    leftover_of(data_dir, &account.id)
}

fn leftover_of(data_dir: &Path, account_id: &str) -> Option<String> {
    // Never minted here: an app installed beside the service was no device.
    if !data_dir.join("device-id").is_file() || read_record(&record_path(data_dir, account_id)).done_at.is_some() {
        return None;
    }
    Some(api::device_identity::device_id(data_dir))
}

/// The app is the device again (its service was removed): a later service
/// merges anew.
pub(crate) fn reopen(account: &api::Account, data_dir: &Path) {
    let path = record_path(data_dir, &account.id);
    let mut record = read_record(&path);
    if record.done_at.take().is_some() {
        if let Err(err) = write_record(&path, &record) {
            log::warn!("{}: {err}", path.display());
        }
    }
}

/// What one try came to.
#[derive(Debug, PartialEq)]
enum Step {
    Done,
    /// Refused for good (the proof does not hold); the next start asks again.
    Refused(String),
    Later(Duration),
}

/// One computer's merge, everything it reads and signs with.
struct Merge {
    user_id: String,
    from: String,
    into: String,
    key: api::device_identity::DeviceKey,
    identity: enet_core::Identity,
    record: PathBuf,
}

impl Merge {
    /// `None` = nothing to merge, or a key is not there (yet).
    fn load(account: &api::Account, data_dir: &Path, service_dir: &Path) -> Option<Self> {
        let from = leftover_of(data_dir, &account.id)?;
        // Read, never mint: a key made here would prove nothing.
        api::device_identity::machine_public_key(service_dir, data_dir)?;
        let identity = steer::enet::identity_path(data_dir, &account.id, InstallKind::Desktop);
        if !identity.is_file() {
            return None;
        }
        Some(Self {
            user_id: account.user_id.clone(),
            from,
            into: api::device_identity::cli_device_id(service_dir),
            key: api::device_identity::machine_key(service_dir, data_dir)?,
            identity: steer::enet::load_or_create_identity(&identity).ok()?,
            record: record_path(data_dir, &account.id),
        })
    }

    fn input(&self, signed_at: &str, dry_run: bool) -> MergeDevices {
        let public_key = self.key.public_key_hex();
        let endpoint_id = steer::enet::endpoint_hex(&self.identity.endpoint_id());
        let message =
            api::devices::merge_message(&self.user_id, &self.from, &self.into, &public_key, &endpoint_id, signed_at);
        let install: String = self.identity.sign(message.as_bytes()).iter().map(|byte| format!("{byte:02x}")).collect();
        MergeDevices {
            from: self.from.clone(),
            into: self.into.clone(),
            signed_at: signed_at.to_string(),
            machine: MachineProof { signature: self.key.sign_hex(&message), public_key },
            install: InstallProof { endpoint_id, signature: install },
            dry_run,
        }
    }

    /// Ask what would move, write that down, then let it move.
    fn step(&self, now: &str, ask: &dyn Fn(&MergeDevices) -> Result<MergeAnswer, api::ApiError>) -> Step {
        let mut record = read_record(&self.record);
        for dry_run in [true, false] {
            match ask(&self.input(now, dry_run)) {
                Ok(MergeAnswer::Planned { moved, left_out }) if dry_run => {
                    record.note(self, now, moved, left_out);
                    if let Err(err) = write_record(&self.record, &record) {
                        log::warn!("device merge: {}: {err}", self.record.display());
                        return Step::Later(RETRY_FAILED);
                    }
                }
                Ok(MergeAnswer::Merged { moved, left_out }) if !dry_run => {
                    // What really moved: a row may have landed there since
                    // the list was made.
                    record.note(self, now, moved, left_out);
                    break;
                }
                Ok(MergeAnswer::Nothing) => break,
                Ok(MergeAnswer::Waiting { reason }) => {
                    log::debug!("device merge: waiting ({reason})");
                    return Step::Later(RETRY);
                }
                Ok(other) => return Step::Refused(format!("unexpected answer {other:?}")),
                Err(api::ApiError::Http { status: 403, message }) => return Step::Refused(message),
                Err(err) => {
                    log::debug!("device merge: {err}");
                    return Step::Later(RETRY_FAILED);
                }
            }
        }
        record.done_at = Some(now.to_string());
        if let Err(err) = write_record(&self.record, &record) {
            // Asked again next time: a second merge changes nothing.
            log::warn!("device merge: {}: {err}", self.record.display());
        }
        Step::Done
    }
}

/// Merges the app's former device of `account` into the service's, retried
/// until it went through; once per login and process.
pub(crate) fn start(account: &api::Account, cx: &mut App) {
    static STARTED: Mutex<BTreeSet<String>> = Mutex::new(BTreeSet::new());
    let Some(service_dir) = crate::ede_component::service_dir() else { return };
    let auth = crate::session::AuthContext::global(cx).clone();
    if leftover(account, &auth.data_dir).is_none()
        || !STARTED.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).insert(account.id.clone())
    {
        return;
    }
    let account = account.clone();
    let trpc = api::TrpcClient::new(&account.instance_url, auth.auth.token_provider(&account.id));
    let executor = cx.background_executor().clone();
    cx.background_executor()
        .spawn(async move {
            loop {
                let step = match Merge::load(&account, &auth.data_dir, &service_dir) {
                    Some(merge) => {
                        merge.step(&coding::agent_accounts::now_iso(), &|input| api::devices::merge(&trpc, input))
                    }
                    None => Step::Later(RETRY_FAILED),
                };
                match step {
                    Step::Done => {
                        log::info!("this computer is one Exponential device now");
                        return;
                    }
                    Step::Refused(reason) => {
                        log::warn!("this computer still shows as two Exponential devices: {reason}");
                        return;
                    }
                    Step::Later(wait) => executor.timer(wait).await,
                }
            }
        })
        .detach();
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    fn account() -> api::Account {
        serde_json::from_value(serde_json::json!({
            "id": "a1", "instanceUrl": "https://x.test", "userId": "u1", "email": "a@x.test",
        }))
        .expect("an account")
    }

    /// A computer whose app and service each registered a device.
    fn two_installs(dir: &Path) -> Merge {
        let account = account();
        api::device_identity::device_id(dir);
        api::device_identity::cli_device_id(dir);
        api::device_identity::machine_key(dir, dir).expect("the service's key");
        let identity = steer::enet::identity_path(dir, &account.id, InstallKind::Desktop);
        steer::enet::load_or_create_identity(&identity).expect("the app's key");
        Merge::load(&account, dir, dir).expect("two devices to merge")
    }

    #[test]
    fn two_installs_become_one_device_and_the_list_is_kept_first() {
        let home = crate::test_home::tempdir().unwrap();
        let dir = home.path();
        let merge = two_installs(dir);
        assert_eq!(merge.from, api::device_identity::device_id(dir));
        assert_eq!(merge.into, api::device_identity::cli_device_id(dir));
        let path = record_path(dir, "a1");
        let moved = serde_json::json!({ "sessions": ["s1"] });
        let asked = RefCell::new(Vec::new());
        let step = merge.step("2026-12-22T04:00:00.000Z", &|input| {
            asked.borrow_mut().push(input.dry_run);
            // Signed by both keys over the same bytes.
            let message = api::devices::merge_message(
                "u1", &input.from, &input.into, &input.machine.public_key, &input.install.endpoint_id, &input.signed_at,
            );
            assert_eq!(input.machine.signature, merge.key.sign_hex(&message));
            assert_eq!(input.install.signature.len(), 128);
            assert_ne!(input.install.signature, input.machine.signature);
            if input.dry_run {
                return Ok(MergeAnswer::Planned { moved: moved.clone(), left_out: serde_json::json!({}) });
            }
            // By now the list is on disk, and the merge is not over.
            let record = read_record(&path);
            assert_eq!(record.plans[0].moved, moved);
            assert_eq!(record.done_at, None);
            // One more landed there meanwhile.
            Ok(MergeAnswer::Merged { moved: serde_json::json!({ "sessions": ["s1", "s2"] }), left_out: serde_json::json!({}) })
        });
        assert_eq!(step, Step::Done);
        assert_eq!(read_record(&path).plans[1].moved["sessions"][1], "s2", "what really moved is kept too");
        assert_eq!(*asked.borrow(), [true, false]);
        assert_eq!(leftover_of(dir, "a1"), None, "one device from here on");
        assert!(Merge::load(&account(), dir, dir).is_none());
        // The service goes, the app is the device; the list stays.
        reopen(&account(), dir);
        assert!(leftover_of(dir, "a1").is_some());
        assert_eq!(read_record(&path).plans.len(), 2);
    }

    #[test]
    fn a_lost_answer_keeps_the_first_list_and_waiting_moves_nothing() {
        let home = crate::test_home::tempdir().unwrap();
        let merge = two_installs(home.path());
        let answer = |moved: &str| MergeAnswer::Planned { moved: serde_json::json!([moved]), left_out: serde_json::json!({}) };
        let lost = merge.step("t1", &|input| {
            if input.dry_run { Ok(answer("s1")) } else { Err(api::ApiError::Transport { message: String::new(), offline: true }) }
        });
        assert_eq!(lost, Step::Later(RETRY_FAILED));
        assert_eq!(merge.step("t2", &|_| Ok(MergeAnswer::Waiting { reason: "busy".into() })), Step::Later(RETRY));
        let refused = |_: &MergeDevices| Err(api::ApiError::Http { status: 403, message: "no".into() });
        assert_eq!(merge.step("t3", &refused), Step::Refused("no".into()));
        assert!(leftover_of(home.path(), "a1").is_some());
        // It had gone through: the second list is empty, the first one stays.
        assert_eq!(merge.step("t4", &|input| Ok(if input.dry_run { answer("none") } else {
            MergeAnswer::Merged { moved: serde_json::json!(["none"]), left_out: serde_json::json!({}) }
        })), Step::Done);
        let plans = read_record(&merge.record).plans;
        assert_eq!(plans.iter().map(|plan| plan.planned_at.as_str()).collect::<Vec<_>>(), ["t1", "t4"]);
    }

    #[test]
    fn an_app_that_never_was_a_device_has_nothing_to_merge() {
        let home = crate::test_home::tempdir().unwrap();
        api::device_identity::cli_device_id(home.path());
        assert_eq!(leftover_of(home.path(), "a1"), None);
        assert!(!home.path().join("device-id").exists(), "asking mints no second id");
        assert!(Merge::load(&account(), home.path(), home.path()).is_none());
    }
}
