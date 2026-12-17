//! #EDE-120 SIGN-OUT (`chat-store.json` `signOut`): only a DELIBERATE
//! sign-out deletes the account's store files (the store holds chats
//! decrypted), after the caller stopped the store. A session expiry / lost
//! token or an account switch keeps them for the next sign-in. Pure: the
//! caller lists the files.

use serde::{Deserialize, Serialize};

/// Why the account is left.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LeaveReason {
    /// The person's Sign out (desktop, web, the CLI's `logout`).
    SignOut,
    /// A session expiry or a lost token, without a sign-out.
    Expired,
    /// Another account became the active one.
    Switch,
}

/// The files leaving deletes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LeavePlan {
    pub delete: Vec<String>,
}

/// The desktop store's own file names (beside the account's sync store).
pub const DESKTOP_STORE_FILES: [&str; 4] =
    ["chat-store.sqlite", "chat-store.sqlite-wal", "chat-store.sqlite-shm", "chat-store.sqlite-journal"];

/// Whether `account` is one safe path segment: 1 to 255 of `[A-Za-z0-9._-]`,
/// never all dots (`.`, `..`), never a separator. Real desktop account dirs
/// are `<host>--<userId>` (`app.exponential.at--8Jk3…`, api `account_id_for`),
/// so the dot is allowed.
pub fn safe_account(account: &str) -> bool {
    (1..=255).contains(&account.len())
        && account.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-' || b == b'.')
        && !account.bytes().all(|b| b == b'.')
}

/// Whether `path` (relative to the data dir or the OPFS root, `/`-separated)
/// is one of `account`'s chat store files.
pub fn is_store_file(account: &str, path: &str) -> bool {
    if !safe_account(account) {
        return false;
    }
    let parts: Vec<&str> = path.split('/').collect();
    let [dir, owner, name] = parts.as_slice() else { return false };
    if *owner != account || name.is_empty() {
        return false;
    }
    match *dir {
        "accounts" => DESKTOP_STORE_FILES.contains(name),
        "chat-store" => true,
        _ => false,
    }
}

/// SIGN-OUT: what leaving `account` does, given the files there are.
pub fn plan(reason: LeaveReason, account: &str, files: &[String]) -> LeavePlan {
    let delete = match reason {
        LeaveReason::SignOut => files.iter().filter(|path| is_store_file(account, path)).cloned().collect(),
        LeaveReason::Expired | LeaveReason::Switch => Vec::new(),
    };
    LeavePlan { delete }
}

/// WEB OPEN (`chat-store.json` `webOpen`): the files opening `account`'s
/// store on the web deletes: every other account's logs under `chat-store/`.
pub fn web_open_plan(account: &str, files: &[String]) -> LeavePlan {
    if !safe_account(account) {
        return LeavePlan { delete: Vec::new() };
    }
    let delete = files
        .iter()
        .filter(|path| {
            let parts: Vec<&str> = path.split('/').collect();
            matches!(parts.as_slice(), ["chat-store", owner, name] if *owner != account && safe_account(owner) && !name.is_empty())
        })
        .cloned()
        .collect();
    LeavePlan { delete }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixture::{from, spec};

    #[test]
    fn sign_out_cases() {
        for case in spec()["signOut"]["cases"].as_array().unwrap() {
            let got = plan(from(&case["reason"]), case["account"].as_str().unwrap(), &from::<Vec<String>>(&case["files"]));
            assert_eq!(serde_json::to_value(got).unwrap(), case["expect"], "{}", case["name"]);
        }
    }

    #[test]
    fn web_open_cases() {
        for case in spec()["webOpen"]["cases"].as_array().unwrap() {
            let got = web_open_plan(case["account"].as_str().unwrap(), &from::<Vec<String>>(&case["files"]));
            assert_eq!(serde_json::to_value(got).unwrap(), case["expect"], "{}", case["name"]);
        }
    }
}
