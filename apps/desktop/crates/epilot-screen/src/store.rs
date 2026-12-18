//! STORE + RETENTION (#EXP-2818): the kept frames (cut + fitted,
//! `crate::shrink`, lossy WebP) with their app and window title live in
//! THIS PROCESS'S MEMORY and nowhere else: no file, no index on disk. Every
//! agent run on the machine has a shell as the same user, so a file of the
//! person's screen is a file every run reads; the buffer leaves the process
//! only through the tool. The sweep drops frames older than `retentionMs`;
//! over `store.maxBytes` the oldest go first. A stop, a quit or a crash
//! forgets everything.
//!
//! What an older build left on disk (`<data dir>/screen/` and
//! `<data dir>/screen.sqlite` with its WAL, SHM and journal) is deleted by
//! [`purge_files`]: at every start, and by the host at start-up.

use std::collections::VecDeque;
use std::fs;
use std::path::Path;

use crate::{fixture, ring};

/// What an older build kept under the data dir.
pub(crate) const OLD_FRAMES_DIR: &str = "screen";
pub(crate) const OLD_INDEX_FILE: &str = "screen.sqlite";
const OLD_INDEX_SUFFIXES: [&str; 4] = ["", "-wal", "-shm", "-journal"];

/// A rect within the frame, physical pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Rect {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

/// One kept frame, without its picture ([`Store::picture`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Row {
    /// Unix ms.
    pub at: i64,
    /// 1-based, the epilot crate's display order.
    pub display: u32,
    pub app: String,
    pub title: String,
    /// 16 lowercase hex digits.
    pub hash: String,
    /// The captured frame's size (the display's physical pixels); the
    /// picture is cut to `focus` and fitted to `tool.maxEdge`.
    pub width: u32,
    pub height: u32,
    /// The focused window's rect within the frame when it lies on this
    /// display.
    pub focus: Option<Rect>,
}

/// Bytes that are in no core dump: a same-user program can crash this
/// process with a signal and read the core, so on Linux the frame, its app
/// and its title sit in a mapping of their own marked `MADV_DONTDUMP`
/// (a mapping that cannot be made or marked = the frame is not kept).
/// macOS and Windows write no core of a crashed app by default: plain
/// memory there.
struct Sealed {
    #[cfg(target_os = "linux")]
    start: std::ptr::NonNull<u8>,
    #[cfg(target_os = "linux")]
    mapped: usize,
    #[cfg(target_os = "linux")]
    len: usize,
    #[cfg(not(target_os = "linux"))]
    bytes: Vec<u8>,
}

// SAFETY: the mapping is this value's alone, read-only after `new`.
#[cfg(target_os = "linux")]
unsafe impl Send for Sealed {}
#[cfg(target_os = "linux")]
unsafe impl Sync for Sealed {}

impl Sealed {
    #[cfg(target_os = "linux")]
    fn new(parts: &[&[u8]]) -> Result<Sealed, String> {
        let len: usize = parts.iter().map(|part| part.len()).sum();
        // SAFETY: a plain query.
        let page = usize::try_from(unsafe { libc::sysconf(libc::_SC_PAGESIZE) }).ok().filter(|page| *page > 0).unwrap_or(4096);
        let mapped = len.max(1).div_ceil(page) * page;
        // SAFETY: a new anonymous private mapping, checked below.
        let start = unsafe { libc::mmap(std::ptr::null_mut(), mapped, libc::PROT_READ | libc::PROT_WRITE, libc::MAP_PRIVATE | libc::MAP_ANONYMOUS, -1, 0) };
        if start == libc::MAP_FAILED {
            return Err(format!("screen memory: no memory for a frame: {}", std::io::Error::last_os_error()));
        }
        let Some(start) = std::ptr::NonNull::new(start.cast::<u8>()) else {
            return Err("screen memory: no memory for a frame".to_string());
        };
        let sealed = Sealed { start, mapped, len };
        // SAFETY: the mapping made above, whole. Before any byte is copied
        // in: a frame is never in memory that a core would carry.
        if unsafe { libc::madvise(start.as_ptr().cast(), mapped, libc::MADV_DONTDUMP) } != 0 {
            return Err(format!("screen memory: a frame could not be kept out of core dumps: {}", std::io::Error::last_os_error()));
        }
        let mut at = 0;
        for part in parts {
            // SAFETY: `at + part.len() <= len <= mapped`, and the mapping
            // overlaps no slice of the caller's.
            unsafe { std::ptr::copy_nonoverlapping(part.as_ptr(), start.as_ptr().add(at), part.len()) };
            at += part.len();
        }
        Ok(sealed)
    }

    #[cfg(not(target_os = "linux"))]
    fn new(parts: &[&[u8]]) -> Result<Sealed, String> {
        Ok(Sealed { bytes: parts.concat() })
    }

    fn bytes(&self) -> &[u8] {
        #[cfg(target_os = "linux")]
        // SAFETY: `len` bytes of the mapping were written in `new`; it
        // lives as long as `self`.
        return unsafe { std::slice::from_raw_parts(self.start.as_ptr(), self.len) };
        #[cfg(not(target_os = "linux"))]
        &self.bytes
    }
}

#[cfg(target_os = "linux")]
impl Drop for Sealed {
    fn drop(&mut self) {
        // SAFETY: the mapping `new` made, unmapped once.
        unsafe { libc::munmap(self.start.as_ptr().cast(), self.mapped) };
    }
}

/// One kept frame: its numbers, and app + title + WebP in [`Sealed`].
struct Kept {
    at: i64,
    display: u32,
    hash: String,
    width: u32,
    height: u32,
    focus: Option<Rect>,
    /// `app`, then `title`, then the WebP.
    sealed: Sealed,
    app: usize,
    title: usize,
}

impl Kept {
    fn text(&self, from: usize, len: usize) -> String {
        String::from_utf8_lossy(&self.sealed.bytes()[from..from + len]).into_owned()
    }

    fn row(&self) -> Row {
        Row {
            at: self.at,
            display: self.display,
            app: self.text(0, self.app),
            title: self.text(self.app, self.title),
            hash: self.hash.clone(),
            width: self.width,
            height: self.height,
            focus: self.focus,
        }
    }

    fn picture(&self) -> &[u8] {
        &self.sealed.bytes()[self.app + self.title..]
    }

    fn size(&self) -> usize {
        self.sealed.bytes().len()
    }
}

pub(crate) struct Store {
    /// In the order they were kept.
    kept: VecDeque<Kept>,
    /// What `kept` holds: app + title + WebP of every frame.
    bytes: usize,
    max_bytes: usize,
    /// #EXP-2818: no frame captured at or before this is kept
    /// ([`Store::clear`]).
    floor: Option<i64>,
}

impl Store {
    pub(crate) fn new() -> Store {
        Store::holding(fixture::max_store_bytes())
    }

    /// A store of at most `max_bytes`.
    pub(crate) fn holding(max_bytes: usize) -> Store {
        Store { kept: VecDeque::new(), bytes: 0, max_bytes, floor: None }
    }

    /// Keep the frame (one per `at` + display: a second replaces the
    /// first). CAP: while the store holds more than `store.maxBytes` the
    /// oldest frame goes; a frame over the cap by itself is not kept.
    pub(crate) fn insert(&mut self, row: &Row, webp: &[u8]) -> Result<(), String> {
        // Captured before the store was cleared (the encode worker was
        // still on it): it was forgotten with the rest.
        if self.floor.is_some_and(|floor| row.at <= floor) {
            return Ok(());
        }
        self.remove(|kept| kept.at == row.at && kept.display == row.display);
        let sealed = Sealed::new(&[row.app.as_bytes(), row.title.as_bytes(), webp])?;
        let kept = Kept {
            at: row.at,
            display: row.display,
            hash: row.hash.clone(),
            width: row.width,
            height: row.height,
            focus: row.focus,
            sealed,
            app: row.app.len(),
            title: row.title.len(),
        };
        if kept.size() > self.max_bytes {
            return Err("screen memory: a frame larger than the whole buffer was dropped".to_string());
        }
        self.bytes += kept.size();
        self.kept.push_back(kept);
        while self.bytes > self.max_bytes {
            let Some(oldest) = self.kept.iter().map(|kept| kept.at).min() else { break };
            self.remove(|kept| kept.at == oldest);
        }
        Ok(())
    }

    fn remove(&mut self, gone: impl Fn(&Kept) -> bool) -> usize {
        let before = self.kept.len();
        self.kept.retain(|kept| !gone(kept));
        self.bytes = self.kept.iter().map(Kept::size).sum();
        before - self.kept.len()
    }

    /// The frames with from <= at <= to, by time.
    pub(crate) fn frames(&self, from: i64, to: i64) -> Vec<Row> {
        let mut rows: Vec<Row> = self.kept.iter().filter(|kept| from <= kept.at && kept.at <= to).map(Kept::row).collect();
        rows.sort_by_key(|row| (row.at, row.display));
        rows
    }

    /// The frame's stored WebP; `None` once it went.
    pub(crate) fn picture(&self, row: &Row) -> Option<Vec<u8>> {
        self.kept.iter().find(|kept| kept.at == row.at && kept.display == row.display).map(|kept| kept.picture().to_vec())
    }

    /// What the store holds now, in bytes.
    #[cfg(test)]
    pub(crate) fn bytes(&self) -> usize {
        self.bytes
    }

    /// #EXP-2818: forget every frame, and every one captured up to `now`
    /// that arrives later (reading was withdrawn or never allowed, or the
    /// Work screen became Agent space only).
    pub(crate) fn clear(&mut self, now: i64) {
        self.remove(|_| true);
        self.floor = Some(self.floor.map_or(now, |floor| floor.max(now)));
    }

    /// RETENTION: frames with at < now - `retentionMs` go. Returns how many
    /// went.
    pub(crate) fn sweep(&mut self, now: i64) -> usize {
        let cutoff = ring::cutoff(now);
        self.remove(|kept| kept.at < cutoff)
    }
}

/// Whether `data_dir` still holds an older build's plain store.
pub(crate) fn old_files(data_dir: &Path) -> bool {
    // `symlink_metadata`: a dangling link in the way counts too.
    fs::symlink_metadata(data_dir.join(OLD_FRAMES_DIR)).is_ok()
        || OLD_INDEX_SUFFIXES.iter().any(|suffix| fs::symlink_metadata(data_dir.join(format!("{OLD_INDEX_FILE}{suffix}"))).is_ok())
}

/// Delete an older build's plain store under `data_dir`: the frames and
/// the index with its WAL, SHM and journal. A link in their place is
/// removed, never followed. Each one that could not be deleted is logged
/// (its name, never its content); [`old_files`] then still says so.
pub(crate) fn purge_files(data_dir: &Path) {
    let failed = |name: &str, err: std::io::Error| {
        if err.kind() != std::io::ErrorKind::NotFound {
            log::warn!("[screen] old screen memory files could not be removed: {name}: {err}");
        }
    };
    let frames = data_dir.join(OLD_FRAMES_DIR);
    match fs::symlink_metadata(&frames) {
        Ok(found) if found.is_dir() => {
            if let Err(err) = fs::remove_dir_all(&frames) {
                failed(OLD_FRAMES_DIR, err);
            }
        }
        Ok(_) => {
            if let Err(err) = fs::remove_file(&frames) {
                failed(OLD_FRAMES_DIR, err);
            }
        }
        Err(_) => {}
    }
    for suffix in OLD_INDEX_SUFFIXES {
        let name = format!("{OLD_INDEX_FILE}{suffix}");
        if let Err(err) = fs::remove_file(data_dir.join(&name)) {
            failed(&name, err);
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::fixture::fixture;
    use std::path::PathBuf;

    /// A fresh data dir under the system temp dir, removed on drop.
    pub(crate) struct TempDir(pub PathBuf);

    impl TempDir {
        pub(crate) fn new() -> TempDir {
            let dir = std::env::temp_dir().join(format!("exp-screen-test-{}", uuid::Uuid::new_v4().simple()));
            fs::create_dir_all(&dir).unwrap();
            TempDir(dir)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    /// Every file under `dir`, with its bytes.
    pub(crate) fn files(dir: &Path) -> Vec<(PathBuf, Vec<u8>)> {
        let mut found = Vec::new();
        for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
            let path = entry.path();
            if path.is_dir() {
                found.extend(files(&path));
            } else {
                found.push((path.clone(), fs::read(&path).unwrap_or_default()));
            }
        }
        found
    }

    /// What an older build left: a frame file in an hour directory and the
    /// index with its side files.
    pub(crate) fn old_store(dir: &Path) {
        let hour = dir.join(OLD_FRAMES_DIR).join("20261028-10");
        fs::create_dir_all(&hour).unwrap();
        fs::write(hour.join("1793181620000-1.webp"), b"RIFF an old frame").unwrap();
        for suffix in OLD_INDEX_SUFFIXES {
            fs::write(dir.join(format!("{OLD_INDEX_FILE}{suffix}")), b"SQLite format 3 with a window title").unwrap();
        }
    }

    pub(crate) fn row(at: i64, display: u32) -> Row {
        Row {
            at,
            display,
            app: "Zed".into(),
            title: "main.rs".into(),
            hash: "0f0f0f0f0f0f0f0f".into(),
            width: 4,
            height: 2,
            focus: Some(Rect { x: 1, y: 0, width: 2, height: 2 }),
        }
    }

    #[test]
    fn a_frame_comes_back_as_it_was_kept() {
        let mut store = Store::new();
        let at = 1_793_181_620_000;
        let mut kept = row(at, 1);
        kept.title = "Übersicht — 日本".into();
        store.insert(&kept, b"webp").unwrap();
        store.insert(&row(at - 1, 2), b"").unwrap();
        assert_eq!(store.frames(i64::MIN, i64::MAX), vec![row(at - 1, 2), kept.clone()]);
        assert_eq!(store.picture(&kept).unwrap(), b"webp");
        assert_eq!(store.picture(&row(at - 1, 2)).unwrap(), b"");
        assert_eq!(store.picture(&row(at, 2)), None);
        // A second frame of the same moment and display replaces the first.
        store.insert(&kept, b"w").unwrap();
        assert_eq!(store.picture(&kept).unwrap(), b"w");
        assert_eq!(store.frames(at, at).len(), 1);
        assert_eq!(store.bytes(), kept.app.len() + kept.title.len() + 1 + "Zed".len() + "main.rs".len());
    }

    #[test]
    fn the_sweep_replays_the_retention_cases() {
        for case in fixture()["retentionCases"].as_array().unwrap() {
            let mut store = Store::new();
            let now = case["now"].as_i64().unwrap();
            let ats: Vec<i64> = case["frames"].as_array().unwrap().iter().map(|at| at.as_i64().unwrap()).collect();
            for at in &ats {
                store.insert(&row(*at, 1), b"webp").unwrap();
            }
            store.sweep(now);
            let left: Vec<i64> = store.frames(i64::MIN, i64::MAX).iter().map(|row| row.at).collect();
            let expect: Vec<i64> = ats
                .iter()
                .zip(case["kept"].as_array().unwrap())
                .filter(|(_, kept)| kept.as_bool().unwrap())
                .map(|(at, _)| *at)
                .collect();
            assert_eq!(left, expect, "{}", case["name"]);
            for at in &ats {
                assert_eq!(store.picture(&row(*at, 1)).is_some(), expect.contains(at), "{} picture {at}", case["name"]);
            }
        }
    }

    /// CAP (`capCases`): over the cap the oldest frames go first, whatever
    /// order they were kept in; a frame over the cap by itself is dropped
    /// and takes nothing with it.
    #[test]
    fn the_cap_replays_the_cap_cases() {
        for case in fixture()["capCases"].as_array().unwrap() {
            let mut store = Store::holding(case["maxBytes"].as_u64().unwrap() as usize);
            let frames = case["frames"].as_array().unwrap();
            for frame in frames {
                let mut kept = row(frame["at"].as_i64().unwrap(), 1);
                (kept.app, kept.title) = (String::new(), String::new());
                let _ = store.insert(&kept, &vec![7; frame["bytes"].as_u64().unwrap() as usize]);
                assert!(store.bytes() <= store.max_bytes, "{}", case["name"]);
            }
            let left: Vec<i64> = store.frames(i64::MIN, i64::MAX).iter().map(|row| row.at).collect();
            let mut expect: Vec<i64> = frames
                .iter()
                .zip(case["kept"].as_array().unwrap())
                .filter(|(_, kept)| kept.as_bool().unwrap())
                .map(|(frame, _)| frame["at"].as_i64().unwrap())
                .collect();
            expect.sort_unstable();
            assert_eq!(left, expect, "{}", case["name"]);
        }
        assert_eq!(fixture::max_store_bytes(), 134_217_728);
    }

    /// ATTACK (#EXP-2818): a same-user program crashes the app and reads
    /// the core. The frame, its app and its title are in a mapping the
    /// kernel leaves out of core dumps (`dd` in its VmFlags).
    #[cfg(target_os = "linux")]
    #[test]
    fn a_kept_frame_is_in_no_core_dump() {
        let mut store = Store::new();
        let mut kept = row(1_793_181_620_000, 1);
        kept.title = "a title only this frame has".into();
        store.insert(&kept, &vec![0xA5; 300_000]).unwrap();
        let (start, len) = {
            let bytes = store.kept[0].sealed.bytes();
            (bytes.as_ptr() as usize, bytes.len())
        };
        assert_eq!(len, "Zed".len() + kept.title.len() + 300_000);
        let smaps = fs::read_to_string("/proc/self/smaps").unwrap();
        let mut inside = false;
        let mut flags = None;
        for line in smaps.lines() {
            let range = line.split_whitespace().next().and_then(|range| range.split_once('-')).and_then(|(from, to)| {
                Some((usize::from_str_radix(from, 16).ok()?, usize::from_str_radix(to, 16).ok()?))
            });
            if let Some((from, to)) = range {
                inside = from <= start && start + len <= to;
            } else if inside && line.starts_with("VmFlags:") {
                flags = Some(line.to_string());
            }
        }
        let flags = flags.expect("the frame's mapping is in /proc/self/smaps");
        assert!(flags.split_whitespace().any(|flag| flag == "dd"), "{flags}");
    }

    /// MIGRATION (#EXP-2818): an older build's plain store goes whole: the
    /// frames, the index and its WAL, SHM and journal; what else lives in
    /// the data dir stays. A link in the frames' place is removed, and
    /// what it points at is not touched.
    #[test]
    fn an_older_builds_plain_store_is_deleted_whole() {
        let dir = TempDir::new();
        assert!(!old_files(&dir.0));
        old_store(&dir.0);
        fs::write(dir.0.join("voice-tray.json"), b"{}").unwrap();
        fs::write(dir.0.join("screencast-restore-token"), b"token").unwrap();
        assert!(old_files(&dir.0));
        purge_files(&dir.0);
        assert!(!old_files(&dir.0));
        let mut left: Vec<String> = files(&dir.0).iter().map(|(path, _)| path.file_name().unwrap().to_string_lossy().into_owned()).collect();
        left.sort();
        assert_eq!(left, ["screencast-restore-token", "voice-tray.json"]);
        // Only a side file left (the index itself already gone) counts too.
        fs::write(dir.0.join(format!("{OLD_INDEX_FILE}-wal")), b"a title").unwrap();
        assert!(old_files(&dir.0));
        purge_files(&dir.0);
        assert!(!old_files(&dir.0));
        // A file that cannot be deleted (its directory is read-only) is
        // still reported; once it can be, it goes.
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let locked = TempDir::new();
            old_store(&locked.0);
            let hour = locked.0.join(OLD_FRAMES_DIR).join("20261028-10");
            fs::set_permissions(&hour, fs::Permissions::from_mode(0o500)).unwrap();
            purge_files(&locked.0);
            // Root deletes it anyway: nothing to report then.
            let kept = hour.join("1793181620000-1.webp").exists();
            assert_eq!(old_files(&locked.0), kept);
            fs::set_permissions(&hour, fs::Permissions::from_mode(0o700)).ok();
            purge_files(&locked.0);
            assert!(!old_files(&locked.0));
        }
        #[cfg(unix)]
        {
            let elsewhere = TempDir::new();
            fs::write(elsewhere.0.join("keep"), b"keep").unwrap();
            std::os::unix::fs::symlink(&elsewhere.0, dir.0.join(OLD_FRAMES_DIR)).unwrap();
            assert!(old_files(&dir.0));
            purge_files(&dir.0);
            assert!(!old_files(&dir.0));
            assert_eq!(fs::read(elsewhere.0.join("keep")).unwrap(), b"keep");
        }
    }
}
