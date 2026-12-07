//! #EXP-2562 (P7 of #EXP-2408): the issue search's pool, held in Rust.
//! An `IssueIndex` keeps every synced issue a search ranks, each row
//! lowercased, word-split and its timestamps parsed ONCE when it arrives
//! (`domain::issue_search::HeldRow`); the view model feeds it only the rows
//! that changed ([`issue_index_apply`]) and a keystroke is ONE call that
//! sends the query and gets back the ranked rows' tags
//! ([`issue_index_rank`]).
//!
//! The rule is `domain::issue_search::rank_held`, the same order as
//! `rank_at` (issue-search.json replays through both; `domain` tests hold
//! them equal over a generated corpus).
//!
//! A row carries a `tag`, the caller's own number for it (stable while the
//! row is held): the answer names rows by tag, so no id crosses back.
//!
//! The index is a HANDLE (an `i64`), like `session_index`: top-level exports
//! ride `DcFast` on Android.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, LazyLock, Mutex};

use domain::issue_search::{self as s, HeldRow, SearchRow};

use crate::{guard, DcError, DcResult};

/// One issue as the search ranks it.
#[derive(Clone, Debug, Default, PartialEq, Eq, uniffi::Record)]
pub struct DcSearchIssue {
    /// The caller's number for this row (answers name rows by it).
    pub tag: i32,
    pub id: String,
    pub identifier: String,
    pub title: String,
    pub description: Option<String>,
    pub created_at: Option<String>,
    pub updated_at: Option<String>,
    /// The builtin status anchor (`issues.status`).
    pub status: Option<String>,
    /// The team status row's name (`status:`).
    pub status_name: Option<String>,
    /// Who filed it: the member's name and email, the agent's name (`by:`).
    pub creator_name: Option<String>,
    pub creator_email: Option<String>,
    pub creator_agent_name: Option<String>,
}

/// What changed since the index's last call. A removal of an id the index
/// does not hold fails WHOLE with [`DcError::Stale`] (nothing applied): the
/// caller resends every row with `reset`.
#[derive(Clone, Debug, Default, PartialEq, Eq, uniffi::Record)]
pub struct DcSearchIssuesPatch {
    /// The pool is exactly `rows` (everything held before goes).
    pub reset: bool,
    /// The new and the changed rows.
    pub rows: Vec<DcSearchIssue>,
    /// The ids that left the pool.
    pub removed: Vec<String>,
}

/// A keystroke's question.
#[derive(Clone, Debug, Default, PartialEq, Eq, uniffi::Record)]
pub struct DcIssueRankQuery {
    pub query: String,
    /// The cap (`<= 0` = uncapped).
    pub limit: i32,
    /// Ids that never appear.
    pub exclude: Vec<String>,
    /// The clock relative `created:` / `updated:` ranges count back from.
    pub now_ms: i64,
}

#[derive(Default)]
struct Held {
    rows: Vec<(i32, HeldRow)>,
    at: HashMap<String, usize>,
}

impl Held {
    fn apply(&mut self, patch: DcSearchIssuesPatch) -> DcResult<()> {
        if patch.reset {
            self.rows.clear();
            self.at.clear();
        } else if let Some(id) = patch.removed.iter().find(|id| !self.at.contains_key(id.as_str())) {
            return Err(DcError::Stale { reason: format!("no issue {id}") });
        }
        for id in &patch.removed {
            let Some(i) = self.at.remove(id) else { continue };
            self.rows.swap_remove(i);
            if let Some((_, moved)) = self.rows.get(i) {
                self.at.insert(moved.id().to_string(), i);
            }
        }
        for row in patch.rows {
            let view = SearchRow::new(&row.id, &row.identifier, &row.title)
                .with_description(row.description.as_deref())
                .with_times(row.created_at.as_deref(), row.updated_at.as_deref())
                .with_status(row.status.as_deref())
                .with_status_name(row.status_name.as_deref())
                .with_creator(row.creator_name.as_deref(), row.creator_email.as_deref(), row.creator_agent_name.as_deref());
            let held = (row.tag, HeldRow::new(&view));
            match self.at.get(&row.id) {
                Some(&i) => self.rows[i] = held,
                None => {
                    self.at.insert(row.id.clone(), self.rows.len());
                    self.rows.push(held);
                }
            }
        }
        Ok(())
    }

    fn rank(&self, query: DcIssueRankQuery) -> Vec<i32> {
        // The rule ranks a slice of rows; the tags ride beside it.
        let rows: Vec<&HeldRow> = self.rows.iter().map(|(_, row)| row).collect();
        let exclude: HashSet<String> = query.exclude.into_iter().collect();
        let limit = usize::try_from(query.limit).ok().filter(|&n| n > 0).unwrap_or(usize::MAX);
        s::rank_held(&rows, &query.query, limit, &exclude, query.now_ms)
            .into_iter()
            .map(|i| self.rows[i].0)
            .collect()
    }
}

// ── the handles ──────────────────────────────────────────────────────────

static INDEXES: LazyLock<Mutex<(i64, HashMap<i64, Arc<Mutex<Held>>>)>> = LazyLock::new(Mutex::default);

fn with<R>(handle: i64, f: impl FnOnce(&mut Held) -> DcResult<R>) -> DcResult<R> {
    guard(|| {
        let index = INDEXES
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .1
            .get(&handle)
            .cloned()
            .ok_or_else(|| DcError::Stale { reason: format!("no issue index {handle}") })?;
        let mut held = index.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        f(&mut held)
    })
}

/// A new, empty index: its handle (never 0).
#[uniffi::export]
pub fn issue_index_new() -> DcResult<i64> {
    guard(|| {
        let mut indexes = INDEXES.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        indexes.0 += 1;
        let handle = indexes.0;
        indexes.1.insert(handle, Arc::default());
        Ok(handle)
    })
}

/// Frees the index: whether it held one.
#[uniffi::export]
pub fn issue_index_drop(handle: i64) -> DcResult<bool> {
    guard(|| Ok(INDEXES.lock().unwrap_or_else(std::sync::PoisonError::into_inner).1.remove(&handle).is_some()))
}

/// Applies the rows that changed since the last call: how many rows the
/// index holds now.
#[uniffi::export]
pub fn issue_index_apply(handle: i64, patch: DcSearchIssuesPatch) -> DcResult<i64> {
    with(handle, |held| {
        held.apply(patch)?;
        Ok(crate::int(held.rows.len()))
    })
}

/// The ranked rows for a query (Android `IssueSearch.rank`), as tags.
#[uniffi::export]
pub fn issue_index_rank(handle: i64, query: DcIssueRankQuery) -> DcResult<Vec<i32>> {
    with(handle, |held| Ok(held.rank(query)))
}
