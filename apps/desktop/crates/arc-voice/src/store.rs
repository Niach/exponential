//! The voices one user owns on this computer (#ARC-20): each a reference
//! clip, the exact words spoken in it, and a little metadata. The speech
//! worker clones a voice from its clip zero-shot (Qwen3-TTS), so nothing is
//! trained and a voice is just these files.
//!
//! ```text
//! <dir>/                       (backend-arc: <data>/arc/<runner>/voices/, one user's)
//!   <id>/voice.json            Meta
//!   <id>/ref.wav               the reference clip
//!   deleted.json               {id: deleted_at}: tombstones, kept forever
//!   default                    the default voice id on this computer
//! ```
//!
//! Rules:
//! - a deleted id stays deleted: a copy arriving later is refused, and a
//!   voice made again gets a new id ([`Store::delete`], [`Store::put`]);
//! - a clip is checked on the way in ([`check_clip`]): WAV, 3–30 s, under
//!   [`MAX_CLIP_BYTES`], not silent;
//! - `private` marks a real person's voice imported by hand: it is never
//!   exported, offered as anyone else's default or used in a demo; it is
//!   copied only to the same user's own computers, like every voice here.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::lang::Lang;
use crate::wav;

/// The voice every user has: etalk's built-in synthetic clip of the
/// spoken language. Not stored; listed first.
pub const BUILTIN_ID: &str = "builtin";
pub const BUILTIN_NAME: &str = "Standard";

/// The largest reference clip kept (etalk's own cap).
pub const MAX_CLIP_BYTES: u64 = 10 * 1024 * 1024;
pub const MIN_CLIP_SECONDS: f32 = 3.0;
pub const MAX_CLIP_SECONDS: f32 = 30.0;
/// The caps on a voice's name and reference text (bytes).
pub const MAX_NAME: usize = 40;
pub const MAX_TEXT: usize = 1000;

/// What a voice is.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Meta {
    pub id: String,
    pub name: String,
    /// The language spoken in the clip (the voice speaks both).
    pub lang: Lang,
    /// The clip's exact words.
    pub text: String,
    /// Unix seconds.
    pub created: u64,
    /// Unix seconds of the last change (rename); the newer copy wins.
    pub updated: u64,
    /// A real person's voice imported by hand (see the module rules).
    #[serde(default)]
    pub private: bool,
    /// `wizard` | `import`.
    pub source: String,
    pub clip: ClipInfo,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ClipInfo {
    /// Hex SHA-256 of `ref.wav`.
    pub sha256: String,
    pub bytes: u64,
    pub seconds: f32,
}

/// A voice on disk.
#[derive(Debug, Clone, PartialEq)]
pub struct Voice {
    pub meta: Meta,
    pub wav: PathBuf,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StoreError {
    NotFound(String),
    Deleted(String),
    BadClip(String),
    BadInput(String),
    Io(String),
}

impl std::fmt::Display for StoreError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            StoreError::NotFound(id) => write!(f, "no voice `{id}`"),
            StoreError::Deleted(id) => write!(f, "voice `{id}` was deleted"),
            StoreError::BadClip(why) => write!(f, "the clip won't do: {why}"),
            StoreError::BadInput(why) => write!(f, "{why}"),
            StoreError::Io(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for StoreError {}

fn io(e: impl std::fmt::Display) -> StoreError {
    StoreError::Io(e.to_string())
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
}

/// Checks a reference clip; its info on success.
pub fn check_clip(bytes: &[u8]) -> Result<ClipInfo, StoreError> {
    if bytes.len() as u64 > MAX_CLIP_BYTES {
        return Err(StoreError::BadClip("larger than 10 MB".into()));
    }
    let clip = wav::decode(bytes).map_err(StoreError::BadClip)?;
    let seconds = clip.seconds();
    if seconds < MIN_CLIP_SECONDS {
        return Err(StoreError::BadClip(format!(
            "{seconds:.1} s is too short (3 s at least)"
        )));
    }
    if seconds > MAX_CLIP_SECONDS {
        return Err(StoreError::BadClip(format!(
            "{seconds:.1} s is too long (30 s at most)"
        )));
    }
    let peak = clip.samples.iter().fold(0f32, |m, s| m.max(s.abs()));
    if peak < 0.01 {
        return Err(StoreError::BadClip("it is silent".into()));
    }
    Ok(ClipInfo {
        sha256: sha256_hex(bytes),
        bytes: bytes.len() as u64,
        seconds: (seconds * 100.0).round() / 100.0,
    })
}

/// A voice id: 16 lowercase hex characters.
pub fn valid_id(id: &str) -> bool {
    id.len() == 16 && id.bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}

pub fn new_id() -> String {
    let mut b = [0u8; 8];
    getrandom::fill(&mut b).expect("random");
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn check_name(name: &str) -> Result<String, StoreError> {
    let name = name.trim();
    if name.is_empty() || name.len() > MAX_NAME || name.chars().any(char::is_control) {
        return Err(StoreError::BadInput(format!("a name is 1–{MAX_NAME} bytes, one line")));
    }
    Ok(name.to_string())
}

/// One user's voices on this computer.
#[derive(Debug, Clone)]
pub struct Store {
    dir: PathBuf,
}

impl Store {
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        Store { dir: dir.into() }
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    fn voice_dir(&self, id: &str) -> PathBuf {
        self.dir.join(id)
    }

    fn write_atomic(&self, path: &Path, bytes: &[u8]) -> Result<(), StoreError> {
        let parent = path.parent().ok_or_else(|| io("no parent dir"))?;
        std::fs::create_dir_all(parent).map_err(io)?;
        let tmp = parent.join(format!(
            ".{}.tmp",
            path.file_name().and_then(|n| n.to_str()).unwrap_or("x")
        ));
        {
            use std::io::Write;
            let mut opts = std::fs::OpenOptions::new();
            opts.write(true).create(true).truncate(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt;
                // A voice is personal: only the user reads it.
                opts.mode(0o600);
            }
            let mut f = opts.open(&tmp).map_err(io)?;
            f.write_all(bytes).map_err(io)?;
            f.sync_all().map_err(io)?;
        }
        std::fs::rename(&tmp, path).map_err(io)
    }

    /// Every voice, by name.
    pub fn list(&self) -> Vec<Voice> {
        let mut out = Vec::new();
        let Ok(entries) = std::fs::read_dir(&self.dir) else {
            return out;
        };
        let deleted = self.deleted();
        for e in entries.flatten() {
            let id = e.file_name().to_string_lossy().to_string();
            if !valid_id(&id) || deleted.contains_key(&id) {
                continue;
            }
            if let Ok(v) = self.get(&id) {
                out.push(v);
            }
        }
        out.sort_by(|a, b| (a.meta.name.to_lowercase(), &a.meta.id).cmp(&(b.meta.name.to_lowercase(), &b.meta.id)));
        out
    }

    pub fn get(&self, id: &str) -> Result<Voice, StoreError> {
        if !valid_id(id) {
            return Err(StoreError::NotFound(id.into()));
        }
        if self.deleted().contains_key(id) {
            return Err(StoreError::Deleted(id.into()));
        }
        let dir = self.voice_dir(id);
        let raw = std::fs::read(dir.join("voice.json")).map_err(|_| StoreError::NotFound(id.into()))?;
        let meta: Meta = serde_json::from_slice(&raw).map_err(io)?;
        let wav = dir.join("ref.wav");
        if meta.id != id || !wav.is_file() {
            return Err(StoreError::NotFound(id.into()));
        }
        Ok(Voice { meta, wav })
    }

    /// Finds a voice by id, or by name (case-insensitive) when exactly one
    /// has it.
    pub fn find(&self, id_or_name: &str) -> Result<Voice, StoreError> {
        if let Ok(v) = self.get(id_or_name) {
            return Ok(v);
        }
        let all = self.list();
        let mut hits = all
            .iter()
            .filter(|v| v.meta.name.eq_ignore_ascii_case(id_or_name.trim()));
        match (hits.next(), hits.next()) {
            (Some(v), None) => Ok(v.clone()),
            (Some(_), Some(_)) => Err(StoreError::BadInput(format!(
                "several voices are called `{id_or_name}`: use the id"
            ))),
            _ => Err(StoreError::NotFound(id_or_name.into())),
        }
    }

    /// Adds a new voice from a clip and its words.
    pub fn add(
        &self,
        name: &str,
        lang: Lang,
        text: &str,
        clip: &[u8],
        private: bool,
        source: &str,
        now: u64,
    ) -> Result<Voice, StoreError> {
        let text = text.trim();
        if text.is_empty() || text.len() > MAX_TEXT {
            return Err(StoreError::BadInput(format!(
                "the words spoken in the clip are 1–{MAX_TEXT} bytes"
            )));
        }
        let meta = Meta {
            id: new_id(),
            name: check_name(name)?,
            lang,
            text: text.to_string(),
            created: now,
            updated: now,
            private,
            source: source.to_string(),
            clip: check_clip(clip)?,
        };
        self.put(&meta, clip)?;
        self.get(&meta.id)
    }

    /// Stores `meta` with its clip (a new voice, or a copy from another of
    /// the user's computers). A deleted id is refused; an existing copy is
    /// replaced only by a newer `updated`.
    pub fn put(&self, meta: &Meta, clip: &[u8]) -> Result<bool, StoreError> {
        if !valid_id(&meta.id) {
            return Err(StoreError::BadInput(format!("bad voice id `{}`", meta.id)));
        }
        if self.deleted().contains_key(&meta.id) {
            return Err(StoreError::Deleted(meta.id.clone()));
        }
        let info = check_clip(clip)?;
        if info.sha256 != meta.clip.sha256 {
            return Err(StoreError::BadClip("the clip is not the one described".into()));
        }
        check_name(&meta.name)?;
        if let Ok(held) = self.get(&meta.id) {
            if held.meta.updated >= meta.updated {
                return Ok(false);
            }
        }
        let dir = self.voice_dir(&meta.id);
        self.write_atomic(&dir.join("ref.wav"), clip)?;
        self.write_atomic(&dir.join("voice.json"), &serde_json::to_vec_pretty(meta).map_err(io)?)?;
        Ok(true)
    }

    /// Changes only the name and metadata (a newer copy's rename): the clip
    /// must be the held one.
    pub fn update_meta(&self, meta: &Meta) -> Result<bool, StoreError> {
        let held = self.get(&meta.id)?;
        if held.meta.clip.sha256 != meta.clip.sha256 {
            return Err(StoreError::BadClip("a different clip under the same id".into()));
        }
        if held.meta.updated >= meta.updated {
            return Ok(false);
        }
        check_name(&meta.name)?;
        let dir = self.voice_dir(&meta.id);
        self.write_atomic(&dir.join("voice.json"), &serde_json::to_vec_pretty(meta).map_err(io)?)?;
        Ok(true)
    }

    pub fn rename(&self, id: &str, name: &str, now: u64) -> Result<Voice, StoreError> {
        let mut v = self.get(id)?;
        v.meta.name = check_name(name)?;
        v.meta.updated = now.max(v.meta.updated + 1);
        self.write_atomic(
            &self.voice_dir(id).join("voice.json"),
            &serde_json::to_vec_pretty(&v.meta).map_err(io)?,
        )?;
        Ok(v)
    }

    /// The tombstones: id → unix seconds deleted.
    pub fn deleted(&self) -> BTreeMap<String, u64> {
        std::fs::read(self.dir.join("deleted.json"))
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }

    /// Deletes a voice here and remembers that it was deleted (so a copy on
    /// another computer is deleted there and never comes back). `Ok(false)`
    /// = already deleted.
    pub fn delete(&self, id: &str, now: u64) -> Result<bool, StoreError> {
        if !valid_id(id) {
            return Err(StoreError::NotFound(id.into()));
        }
        let mut deleted = self.deleted();
        let fresh = !deleted.contains_key(id);
        deleted.entry(id.to_string()).or_insert(now);
        self.write_atomic(
            &self.dir.join("deleted.json"),
            &serde_json::to_vec_pretty(&deleted).map_err(io)?,
        )?;
        match std::fs::remove_dir_all(self.voice_dir(id)) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(io(e)),
            _ => {}
        }
        if self.default_id().as_deref() == Some(id) {
            let _ = std::fs::remove_file(self.dir.join("default"));
        }
        Ok(fresh)
    }

    /// This computer's default voice (`None` = [`BUILTIN_ID`]).
    pub fn default_id(&self) -> Option<String> {
        let id = std::fs::read_to_string(self.dir.join("default")).ok()?;
        let id = id.trim();
        self.get(id).ok().map(|_| id.to_string())
    }

    /// Sets the default voice; [`BUILTIN_ID`] goes back to the built-in one.
    pub fn set_default(&self, id: &str) -> Result<(), StoreError> {
        if id == BUILTIN_ID {
            return match std::fs::remove_file(self.dir.join("default")) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(io(e)),
                _ => Ok(()),
            };
        }
        self.get(id)?;
        self.write_atomic(&self.dir.join("default"), id.as_bytes())
    }

    /// The voice to speak with for an ARC whose `voice` setting is
    /// `wanted`: that voice when it is here, else this computer's default,
    /// else `None` (the built-in voice).
    pub fn resolve(&self, wanted: Option<&str>) -> Option<Voice> {
        wanted
            .filter(|w| *w != BUILTIN_ID)
            .and_then(|w| self.get(w).ok())
            .or_else(|| {
                if wanted == Some(BUILTIN_ID) {
                    None
                } else {
                    self.default_id().and_then(|d| self.get(&d).ok())
                }
            })
    }

    /// A name not taken yet: `base`, then `base 2`, `base 3`…
    pub fn free_name(&self, base: &str) -> String {
        let taken: Vec<String> = self.list().into_iter().map(|v| v.meta.name.to_lowercase()).collect();
        if !taken.contains(&base.to_lowercase()) {
            return base.to_string();
        }
        (2..)
            .map(|n| format!("{base} {n}"))
            .find(|n| !taken.contains(&n.to_lowercase()))
            .expect("a free name")
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A synthetic clip: `seconds` of a gliding tone with an envelope (no
    /// voice of anyone).
    pub fn tone_wav(seconds: f32, hz: f32) -> Vec<u8> {
        let rate = 16_000;
        let n = (seconds * rate as f32) as usize;
        let samples: Vec<f32> = (0..n)
            .map(|i| {
                let t = i as f32 / rate as f32;
                let f = hz * (1.0 + 0.1 * (t * 3.0).sin());
                0.3 * (2.0 * std::f32::consts::PI * f * t).sin() * (0.5 + 0.5 * (t * 5.0).sin().abs())
            })
            .collect();
        wav::encode(rate, &samples)
    }

    pub fn temp_dir(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("arc-voice-{tag}-{}-{}", std::process::id(), new_id()));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn add_list_rename_default_delete() {
        let s = Store::new(temp_dir("store"));
        assert!(s.list().is_empty());
        let a = s
            .add(
                "Robo",
                Lang::En,
                "One two three.",
                &tone_wav(4.0, 180.0),
                false,
                "import",
                100,
            )
            .unwrap();
        let b = s
            .add(
                "Kling",
                Lang::De,
                "Eins zwei drei.",
                &tone_wav(5.0, 220.0),
                false,
                "wizard",
                101,
            )
            .unwrap();
        assert_eq!(
            s.list().iter().map(|v| v.meta.name.as_str()).collect::<Vec<_>>(),
            ["Kling", "Robo"]
        );
        assert_eq!(s.find("robo").unwrap().meta.id, a.meta.id);
        assert_eq!(s.free_name("Robo"), "Robo 2");
        assert_eq!(s.free_name("My voice"), "My voice");

        let r = s.rename(&a.meta.id, "Robot", 100).unwrap();
        assert_eq!(r.meta.name, "Robot");
        assert!(r.meta.updated > a.meta.updated);

        assert_eq!(s.resolve(None), None);
        s.set_default(&b.meta.id).unwrap();
        assert_eq!(s.resolve(None).unwrap().meta.id, b.meta.id);
        assert_eq!(s.resolve(Some(&a.meta.id)).unwrap().meta.id, a.meta.id);
        assert_eq!(s.resolve(Some(BUILTIN_ID)), None);
        assert_eq!(s.resolve(Some("0000000000000000")).unwrap().meta.id, b.meta.id);

        assert!(s.delete(&b.meta.id, 200).unwrap());
        assert!(!s.delete(&b.meta.id, 201).unwrap());
        assert_eq!(s.default_id(), None);
        assert_eq!(s.get(&b.meta.id), Err(StoreError::Deleted(b.meta.id.clone())));
        // A copy of a deleted voice never comes back.
        let clip = std::fs::read(&a.wav).unwrap();
        let mut ghost = a.meta.clone();
        ghost.id = b.meta.id.clone();
        assert_eq!(s.put(&ghost, &clip), Err(StoreError::Deleted(b.meta.id.clone())));
        assert_eq!(s.list().len(), 1);
    }

    #[test]
    fn clips_are_checked() {
        let s = Store::new(temp_dir("clips"));
        let short = s.add("x", Lang::En, "hi", &tone_wav(1.0, 200.0), false, "import", 1);
        assert!(matches!(short, Err(StoreError::BadClip(_))), "{short:?}");
        let silent = wav::encode(16_000, &vec![0.0; 16_000 * 4]);
        assert!(matches!(
            s.add("x", Lang::En, "hi", &silent, false, "import", 1),
            Err(StoreError::BadClip(_))
        ));
        assert!(matches!(
            s.add("x", Lang::En, "hi", b"not a wav", false, "import", 1),
            Err(StoreError::BadClip(_))
        ));
        assert!(matches!(
            s.add("", Lang::En, "hi", &tone_wav(4.0, 200.0), false, "import", 1),
            Err(StoreError::BadInput(_))
        ));
        // A copy must carry the clip it describes.
        let v = s
            .add("ok", Lang::En, "hi", &tone_wav(4.0, 200.0), false, "import", 1)
            .unwrap();
        let mut newer = v.meta.clone();
        newer.updated += 1;
        assert!(matches!(
            s.put(&newer, &tone_wav(4.0, 300.0)),
            Err(StoreError::BadClip(_))
        ));
    }

    #[cfg(unix)]
    #[test]
    fn files_are_private() {
        use std::os::unix::fs::PermissionsExt;
        let s = Store::new(temp_dir("perm"));
        let v = s
            .add("p", Lang::En, "hi", &tone_wav(4.0, 200.0), true, "import", 1)
            .unwrap();
        assert_eq!(std::fs::metadata(&v.wav).unwrap().permissions().mode() & 0o777, 0o600);
        assert!(v.meta.private);
    }
}
