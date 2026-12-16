//! Voices copied between one user's own computers (#ARC-19):
//! deleting one deletes it everywhere. Pure: the records and the decisions; backend-arc's
//! `voices` module moves the bytes.
//!
//! The user's device-registry space (`docs/registry.md`: one signed eNet
//! records space per user, only the user's current devices let in) carries
//! one record per voice, key `voice/<id>`, JSON:
//!
//! - live: `{"v":1,"meta":{…Meta},"blob":"<blake3 hex>"}`; the clip itself is
//!   an eNet blob (BLAKE3-verified), fetched from the record's author;
//! - deleted: `{"v":1,"id":"<id>","deleted":<unix s>}`.
//!
//! Rules ([`decide`]):
//! - a tombstone wins over everything and sticks: the voice is deleted
//!   here, and a live record for a deleted id is answered by writing the
//!   tombstone back (as revocations heal in the registry);
//! - between live copies the newer `meta.updated` wins (a rename); the
//!   clip never changes under an id;
//! - only a record whose author is a current device of the user counts
//!   (the caller checks the registry).

use serde::{Deserialize, Serialize};

use crate::store::{valid_id, Meta, Store, StoreError};

pub const PREFIX: &str = "voice/";
/// The record format's version.
pub const VERSION: u32 = 1;

pub fn key(id: &str) -> String {
    format!("{PREFIX}{id}")
}

/// One `voice/<id>` record's value.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum VoiceRecord {
    Live { v: u32, meta: Meta, blob: String },
    Deleted { v: u32, id: String, deleted: u64 },
}

impl VoiceRecord {
    pub fn live(meta: Meta, blob: [u8; 32]) -> Self {
        VoiceRecord::Live {
            v: VERSION,
            meta,
            blob: blob.iter().map(|b| format!("{b:02x}")).collect(),
        }
    }

    pub fn deleted(id: &str, at: u64) -> Self {
        VoiceRecord::Deleted {
            v: VERSION,
            id: id.to_string(),
            deleted: at,
        }
    }

    pub fn id(&self) -> &str {
        match self {
            VoiceRecord::Live { meta, .. } => &meta.id,
            VoiceRecord::Deleted { id, .. } => id,
        }
    }

    pub fn encode(&self) -> Vec<u8> {
        serde_json::to_vec(self).expect("json")
    }

    /// Parses `value` under `key`; `None` for anything malformed, another
    /// version, or a key that doesn't match the id.
    pub fn parse(key: &str, value: &[u8]) -> Option<Self> {
        let id = key.strip_prefix(PREFIX)?;
        let r: VoiceRecord = serde_json::from_slice(value).ok()?;
        let v = match &r {
            VoiceRecord::Live { v, blob, .. } => {
                if blob.len() != 64 || !blob.bytes().all(|b| b.is_ascii_hexdigit()) {
                    return None;
                }
                *v
            }
            VoiceRecord::Deleted { v, .. } => *v,
        };
        (v == VERSION && r.id() == id && valid_id(id)).then_some(r)
    }

    /// The blob hash of a live record.
    pub fn blob(&self) -> Option<[u8; 32]> {
        let VoiceRecord::Live { blob, .. } = self else {
            return None;
        };
        let mut out = [0u8; 32];
        for (i, o) in out.iter_mut().enumerate() {
            *o = u8::from_str_radix(blob.get(i * 2..i * 2 + 2)?, 16).ok()?;
        }
        Some(out)
    }
}

/// What to do about a record from the space.
#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    /// Nothing new.
    None,
    /// Delete the voice here (and keep the tombstone).
    Delete { id: String, at: u64 },
    /// Write our tombstone back over a live record of a deleted voice.
    Heal(VoiceRecord),
    /// A newer name or metadata for a voice held here.
    Update(Meta),
    /// A voice not here yet: fetch its clip (`blob` from the author), then
    /// [`Store::put`].
    Fetch { meta: Meta, blob: [u8; 32] },
}

/// The rules (module docs) for `record` against what `store` holds.
pub fn decide(store: &Store, record: &VoiceRecord) -> Action {
    let deleted = store.deleted();
    match record {
        VoiceRecord::Deleted { id, deleted: at, .. } => {
            if deleted.contains_key(id) {
                Action::None
            } else {
                Action::Delete {
                    id: id.clone(),
                    at: *at,
                }
            }
        }
        VoiceRecord::Live { meta, .. } => {
            if let Some(at) = deleted.get(&meta.id) {
                return Action::Heal(VoiceRecord::deleted(&meta.id, *at));
            }
            match store.get(&meta.id) {
                Ok(held) if held.meta.clip.sha256 == meta.clip.sha256 => {
                    if meta.updated > held.meta.updated {
                        Action::Update(meta.clone())
                    } else {
                        Action::None
                    }
                }
                // Another clip under a held id: never replaced.
                Ok(_) => Action::None,
                Err(_) => match record.blob() {
                    Some(blob) => Action::Fetch {
                        meta: meta.clone(),
                        blob,
                    },
                    None => Action::None,
                },
            }
        }
    }
}

/// Applies a decided action that needs no bytes from the network.
pub fn apply(store: &Store, action: &Action) -> Result<bool, StoreError> {
    match action {
        Action::Delete { id, at } => store.delete(id, *at),
        Action::Update(meta) => store.update_meta(meta),
        Action::None | Action::Heal(_) | Action::Fetch { .. } => Ok(false),
    }
}

/// What this computer must (re)write to the space, given the space's
/// current `voice/` records: a tombstone for every voice deleted here that
/// the space doesn't show deleted, and the ids of the live voices whose
/// record is missing or older (the caller adds the blob and writes
/// [`VoiceRecord::live`]).
pub fn to_publish(store: &Store, space: &[(String, Vec<u8>)]) -> (Vec<VoiceRecord>, Vec<String>) {
    let held: std::collections::HashMap<String, VoiceRecord> = space
        .iter()
        .filter_map(|(k, v)| VoiceRecord::parse(k, v).map(|r| (r.id().to_string(), r)))
        .collect();
    let tombstones = store
        .deleted()
        .into_iter()
        .filter(|(id, _)| !matches!(held.get(id), Some(VoiceRecord::Deleted { .. })))
        .map(|(id, at)| VoiceRecord::deleted(&id, at))
        .collect();
    let live = store
        .list()
        .into_iter()
        .filter(|v| match held.get(&v.meta.id) {
            Some(VoiceRecord::Live { meta, .. }) => meta.updated < v.meta.updated,
            Some(VoiceRecord::Deleted { .. }) => false,
            None => true,
        })
        .map(|v| v.meta.id)
        .collect();
    (tombstones, live)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lang::Lang;
    use crate::store::tests::{temp_dir, tone_wav};

    #[test]
    fn two_computers_converge_and_deletes_stick() {
        let a = Store::new(temp_dir("sync-a"));
        let b = Store::new(temp_dir("sync-b"));
        let clip = tone_wav(4.0, 180.0);
        let v = a
            .add("Robo", Lang::En, "One two three.", &clip, false, "wizard", 10)
            .unwrap();

        // A publishes; B sees the record and fetches.
        let (tomb, live) = to_publish(&a, &[]);
        assert!(tomb.is_empty());
        assert_eq!(live, [v.meta.id.clone()]);
        let rec = VoiceRecord::live(v.meta.clone(), [7; 32]);
        let (k, val) = (key(&v.meta.id), rec.encode());
        let parsed = VoiceRecord::parse(&k, &val).unwrap();
        assert_eq!(parsed.blob(), Some([7; 32]));
        match decide(&b, &parsed) {
            Action::Fetch { meta, blob } => {
                assert_eq!(blob, [7; 32]);
                assert!(b.put(&meta, &clip).unwrap());
            }
            other => panic!("{other:?}"),
        }
        assert_eq!(decide(&b, &parsed), Action::None);
        // Nothing to publish from A once the space has it.
        assert!(to_publish(&a, &[(k.clone(), val.clone())]).1.is_empty());

        // A rename on B wins on A.
        let renamed = b.rename(&v.meta.id, "Robot", 11).unwrap();
        let rec2 = VoiceRecord::live(renamed.meta.clone(), [7; 32]);
        assert_eq!(to_publish(&b, &[(k.clone(), val.clone())]).1, [v.meta.id.clone()]);
        let act = decide(&a, &rec2);
        assert_eq!(act, Action::Update(renamed.meta.clone()));
        assert!(apply(&a, &act).unwrap());
        assert_eq!(a.get(&v.meta.id).unwrap().meta.name, "Robot");

        // Deleted on A: B deletes it, and a stale live copy is healed.
        a.delete(&v.meta.id, 20).unwrap();
        let (tomb, live) = to_publish(&a, &[(k.clone(), rec2.encode())]);
        assert!(live.is_empty());
        assert_eq!(tomb, [VoiceRecord::deleted(&v.meta.id, 20)]);
        let act = decide(&b, &tomb[0]);
        assert_eq!(
            act,
            Action::Delete {
                id: v.meta.id.clone(),
                at: 20
            }
        );
        assert!(apply(&b, &act).unwrap());
        assert!(b.list().is_empty());
        assert_eq!(decide(&b, &rec2), Action::Heal(VoiceRecord::deleted(&v.meta.id, 20)));
        assert!(matches!(b.put(&renamed.meta, &clip), Err(StoreError::Deleted(_))));
    }

    #[test]
    fn malformed_records_are_ignored() {
        let id = "0123456789abcdef";
        assert!(VoiceRecord::parse(&key(id), b"{}").is_none());
        assert!(VoiceRecord::parse(&key(id), b"not json").is_none());
        let other = VoiceRecord::deleted("fedcba9876543210", 1).encode();
        assert!(VoiceRecord::parse(&key(id), &other).is_none(), "key and id differ");
        let v2 = br#"{"v":2,"id":"0123456789abcdef","deleted":1}"#;
        assert!(VoiceRecord::parse(&key(id), v2).is_none());
        let ok = VoiceRecord::deleted(id, 1).encode();
        assert!(VoiceRecord::parse(&key(id), &ok).is_some());
        assert!(VoiceRecord::parse("cert/00", &ok).is_none());
    }
}
