//! The history: every space's copies, pinned first, then recent; the shell
//! keeps it (and writes it to disk), the compositor keeps only each desk's
//! current selection.

use serde::{Deserialize, Serialize};

use crate::content::Content;
use crate::secret::Admitted;

/// The desk a copy was made on (#EDE-126): the person's own or an agent
/// space's. The shell names them; the feed shows the name on every entry.
pub type SpaceId = String;

/// How much the history keeps; set in Settings → Privacy.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Retention {
    /// Unpinned entries kept per space (so a busy agent space cannot push
    /// the person's own copies out), [`Retention::MIN_ENTRIES`] to
    /// [`Retention::MAX_ENTRIES`].
    pub max_entries: usize,
    /// Unpinned entries older than this are dropped; `None` = kept until
    /// pushed out.
    pub max_age_ms: Option<u64>,
    /// A longer text is not kept.
    pub max_text_bytes: usize,
}

impl Retention {
    pub const MIN_ENTRIES: usize = 5;
    pub const MAX_ENTRIES: usize = 1000;

    fn clamped(self) -> Self {
        Retention { max_entries: self.max_entries.clamp(Self::MIN_ENTRIES, Self::MAX_ENTRIES), ..self }
    }
}

impl Default for Retention {
    fn default() -> Self {
        Retention { max_entries: 100, max_age_ms: None, max_text_bytes: 256 << 10 }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Entry {
    pub id: u64,
    pub content: Content,
    pub space: SpaceId,
    pub pinned: bool,
    /// When it was last copied, ms since the epoch.
    pub copied_at: u64,
}

/// What Clear all removes (asked before, with these counts) or removed.
/// `spaces` = every space whose backing history (its desk's selection,
/// #EDE-126) the shell must reset too, so nothing comes back.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ClearReport {
    pub entries: usize,
    pub pinned: usize,
    pub spaces: Vec<SpaceId>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct History {
    entries: Vec<Entry>,
    next_id: u64,
    retention: Retention,
}

impl History {
    pub fn new(retention: Retention) -> Self {
        History { entries: Vec::new(), next_id: 1, retention: retention.clamped() }
    }

    pub fn retention(&self) -> Retention {
        self.retention
    }

    /// A smaller limit drops what no longer fits at once; the dropped ids.
    pub fn set_retention(&mut self, retention: Retention, now: u64) -> Vec<u64> {
        self.retention = retention.clamped();
        self.prune(now)
    }

    /// Takes a copy [`crate::admit`] let through. The same content copied
    /// again on the same space moves to the top and keeps its id and pin.
    /// Returns its id.
    pub fn ingest(&mut self, admitted: Admitted, space: &str, now: u64) -> u64 {
        let id = match self.entries.iter_mut().find(|e| e.space == space && e.content == admitted.content) {
            Some(entry) => {
                entry.copied_at = now;
                entry.id
            }
            None => {
                let id = self.next_id.max(1);
                self.next_id = id + 1;
                self.entries.push(Entry { id, content: admitted.content, space: space.to_string(), pinned: false, copied_at: now });
                id
            }
        };
        self.prune(now);
        id
    }

    /// Drops unpinned entries past the age limit and, per space, past the
    /// count (oldest first); the dropped ids.
    pub fn prune(&mut self, now: u64) -> Vec<u64> {
        let retention = self.retention;
        let mut dropped = Vec::new();
        if let Some(age) = retention.max_age_ms {
            self.entries.retain(|e| {
                let keep = e.pinned || now.saturating_sub(e.copied_at) <= age;
                if !keep {
                    dropped.push(e.id);
                }
                keep
            });
        }
        let mut spaces: Vec<SpaceId> = self.entries.iter().map(|e| e.space.clone()).collect();
        spaces.sort();
        spaces.dedup();
        for space in spaces {
            let mut unpinned: Vec<(u64, u64)> = self.entries.iter().filter(|e| e.space == space && !e.pinned).map(|e| (e.copied_at, e.id)).collect();
            if unpinned.len() <= retention.max_entries {
                continue;
            }
            unpinned.sort();
            let excess: Vec<u64> = unpinned[..unpinned.len() - retention.max_entries].iter().map(|(_, id)| *id).collect();
            self.entries.retain(|e| !excess.contains(&e.id));
            dropped.extend(excess);
        }
        dropped
    }

    pub fn get(&self, id: u64) -> Option<&Entry> {
        self.entries.iter().find(|e| e.id == id)
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Pinned, then recent, each newest first; only `space` when given,
    /// only matches of `query` (case-insensitive; blank = all).
    pub fn list(&self, space: Option<&str>, query: &str) -> (Vec<&Entry>, Vec<&Entry>) {
        let needle = query.trim().to_lowercase();
        let mut shown: Vec<&Entry> = self.entries.iter().filter(|e| space.is_none_or(|s| e.space == s)).filter(|e| needle.is_empty() || e.content.matches(&needle)).collect();
        shown.sort_by(|a, b| b.copied_at.cmp(&a.copied_at).then(b.id.cmp(&a.id)));
        shown.into_iter().partition(|e| e.pinned)
    }

    /// The ids of [`History::list`] in the order drawn.
    pub fn ordered_ids(&self, space: Option<&str>, query: &str) -> Vec<u64> {
        let (pinned, recent) = self.list(space, query);
        pinned.into_iter().chain(recent).map(|e| e.id).collect()
    }

    pub fn set_pinned(&mut self, id: u64, pinned: bool) -> bool {
        self.entries.iter_mut().find(|e| e.id == id).map(|e| e.pinned = pinned).is_some()
    }

    pub fn delete(&mut self, id: u64) -> Option<Entry> {
        let at = self.entries.iter().position(|e| e.id == id)?;
        Some(self.entries.remove(at))
    }

    /// What [`History::clear_all`] would remove: the confirmation's counts.
    pub fn clear_counts(&self) -> ClearReport {
        let mut spaces: Vec<SpaceId> = self.entries.iter().map(|e| e.space.clone()).collect();
        spaces.sort();
        spaces.dedup();
        ClearReport { entries: self.entries.len(), pinned: self.entries.iter().filter(|e| e.pinned).count(), spaces }
    }

    /// Everything, in every space, pins included. `known_spaces` = the
    /// spaces open now: their selections are reset too even when the
    /// history holds nothing of them.
    pub fn clear_all(&mut self, known_spaces: &[SpaceId]) -> ClearReport {
        let mut report = self.clear_counts();
        for space in known_spaces {
            if !report.spaces.contains(space) {
                report.spaces.push(space.clone());
            }
        }
        report.spaces.sort();
        self.entries.clear();
        report
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(t: &str) -> Admitted {
        Admitted { content: Content::Text { text: t.into() } }
    }

    #[test]
    fn pinned_then_recent_newest_first() {
        let mut h = History::new(Retention::default());
        let a = h.ingest(text("a"), "personal", 1);
        let b = h.ingest(text("b"), "studio", 2);
        let c = h.ingest(text("c"), "personal", 3);
        h.set_pinned(a, true);
        assert_eq!(h.ordered_ids(None, ""), vec![a, c, b]);
        assert_eq!(h.ordered_ids(Some("studio"), ""), vec![b]);
    }

    #[test]
    fn a_copy_again_moves_up_and_keeps_its_pin() {
        let mut h = History::new(Retention::default());
        let a = h.ingest(text("a"), "personal", 1);
        h.ingest(text("b"), "personal", 2);
        h.set_pinned(a, true);
        assert_eq!(h.ingest(text("a"), "personal", 3), a);
        assert_eq!(h.len(), 2);
        assert!(h.get(a).unwrap().pinned);
        // Another space's identical copy is its own entry.
        assert_ne!(h.ingest(text("a"), "studio", 4), a);
    }

    #[test]
    fn retention_per_space_keeps_pins() {
        let mut h = History::new(Retention { max_entries: 5, ..Retention::default() });
        let pin = h.ingest(text("keep"), "personal", 0);
        h.set_pinned(pin, true);
        for i in 0..20 {
            h.ingest(text(&format!("agent {i}")), "research", 10 + i);
        }
        let mine = h.ingest(text("mine"), "personal", 100);
        let (_, research) = h.list(Some("research"), "");
        assert_eq!(research.len(), 5);
        assert_eq!(research[4].content, Content::Text { text: "agent 15".into() });
        assert!(h.get(pin).is_some() && h.get(mine).is_some());
        // A limit below the floor is the floor.
        h.set_retention(Retention { max_entries: 1, ..Retention::default() }, 100);
        assert_eq!(h.retention().max_entries, Retention::MIN_ENTRIES);
    }

    #[test]
    fn age_limit() {
        let mut h = History::new(Retention { max_age_ms: Some(1000), ..Retention::default() });
        let old = h.ingest(text("old"), "personal", 0);
        let pinned = h.ingest(text("pinned"), "personal", 0);
        h.set_pinned(pinned, true);
        let new = h.ingest(text("new"), "personal", 1500);
        assert_eq!(h.ordered_ids(None, ""), vec![pinned, new]);
        assert!(h.get(old).is_none());
    }

    #[test]
    fn search_and_delete() {
        let mut h = History::new(Retention::default());
        let a = h.ingest(text("Design review"), "personal", 1);
        h.ingest(text("Meeting at 14:30"), "research", 2);
        assert_eq!(h.ordered_ids(None, "  REVIEW "), vec![a]);
        assert!(h.delete(a).is_some());
        assert!(h.delete(a).is_none());
        assert!(h.ordered_ids(None, "review").is_empty());
    }

    #[test]
    fn clear_all_clears_every_space_and_pin() {
        let mut h = History::new(Retention::default());
        let a = h.ingest(text("a"), "personal", 1);
        h.ingest(text("b"), "studio", 2);
        h.set_pinned(a, true);
        let counts = h.clear_counts();
        assert_eq!((counts.entries, counts.pinned), (2, 1));
        let report = h.clear_all(&["personal".into(), "research".into()]);
        assert_eq!(report.spaces, vec!["personal".to_string(), "research".into(), "studio".into()]);
        assert!(h.is_empty());
        assert_eq!(h.list(None, "").0.len() + h.list(None, "").1.len(), 0);
    }

    #[test]
    fn persists() {
        let mut h = History::new(Retention::default());
        h.ingest(text("a"), "personal", 1);
        let back: History = serde_json::from_str(&serde_json::to_string(&h).unwrap()).unwrap();
        assert_eq!(back, h);
    }
}
