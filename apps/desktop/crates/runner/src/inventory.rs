//! EXP-481: the worktree inventory report (`devices.reportWorktrees`), for
//! both hosts: every worktree under the repos root, with the branches a
//! live run holds marked busy, sent only when its fingerprint moved.

use std::collections::HashSet;
use std::path::Path;

/// Scan `repos_root` and report it unless it matches `last_fp`; the
/// fingerprint to keep (unchanged when the report failed, so the next
/// trigger retries).
pub fn report_worktrees(
    trpc: &api::TrpcClient,
    device_id: &str,
    repos_root: &Path,
    held_branches: &HashSet<String>,
    last_fp: Option<u64>,
) -> Option<u64> {
    let inventory = coding::scan_inventory(repos_root);
    let fp = coding::inventory_fingerprint(&inventory, held_branches);
    if last_fp == Some(fp) {
        return last_fp;
    }
    let agent_ids: Vec<Vec<String>> = inventory
        .iter()
        .map(|entry| {
            entry
                .agents
                .as_ref()
                .map(|agents| agents.iter().map(|agent| agent.id().to_string()).collect())
                .unwrap_or_default()
        })
        .collect();
    let rows: Vec<api::devices::WorktreeReportEntry> = inventory
        .iter()
        .zip(agent_ids.iter())
        .map(|(entry, ids)| api::devices::WorktreeReportEntry {
            repo_full_name: &entry.repo,
            branch: &entry.branch,
            issue_identifier: entry.issue_identifier(),
            agents: entry.agents.as_ref().map(|_| ids.as_slice()),
            dirty: entry.dirty_wire(),
            busy: held_branches.contains(&entry.branch),
        })
        .collect();
    match api::devices::report_worktrees(trpc, device_id, &rows) {
        Ok(()) => Some(fp),
        // Older server / offline: retried on the next trigger.
        Err(err) => {
            log::debug!("reportWorktrees failed: {err}");
            last_fp
        }
    }
}
