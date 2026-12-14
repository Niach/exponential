//! The phone's model files: a person's consent first, then a resumable
//! download that only becomes a model once its SHA-256 matches the catalog
//! pin. A catalog entry is a bundle (#ARC-27): the base model plus its LoRA
//! adapters, one consent and one download unit, every file pinned on its
//! own; the bundle is ready once every file is. Layout under the store's dir:
//!
//! - `models/<file>.part`: a download in progress (resumed by Range).
//! - `models/<file>` + `models/<file>.verified` (its hash): a ready file.
//!
//! A host that downloads by itself (iOS's background `URLSession`, which
//! keeps going after the app is closed) hands each finished file to
//! [`ModelStore::install_file`]: the same pin check, the same layout.
//! - `consent.json`: which models a person agreed to download, and when.

use std::collections::BTreeMap;
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

use crate::catalog::{FilePin, ModelSpec};

/// Where a model stands on this phone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ModelState {
    Absent,
    /// A download stopped part-way (bytes of the whole bundle so far).
    Partial(u64),
    /// Every file of the bundle is here and verified.
    Ready,
}

/// Why a download did not end in a model.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DownloadError {
    /// The network, the disk or a stop: what arrived stays for a resume, so
    /// try again later.
    Interrupted(String),
    /// Trying again does not help: no consent, an unknown model, or bytes
    /// that do not match the pin (those are deleted).
    Failed(String),
}

impl DownloadError {
    pub fn message(&self) -> &str {
        match self {
            DownloadError::Interrupted(message) | DownloadError::Failed(message) => message,
        }
    }
}

impl std::fmt::Display for DownloadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.message())
    }
}

impl std::error::Error for DownloadError {}

impl From<DownloadError> for String {
    fn from(err: DownloadError) -> String {
        err.message().to_string()
    }
}

/// A response body to read from `from` on.
pub struct Body {
    pub reader: Box<dyn Read + Send>,
    /// The server honoured the Range (else the body starts at byte 0).
    pub resumed: bool,
}

/// How bytes come in (HTTPS in the apps, a fake in tests).
pub trait Fetch: Send + Sync {
    fn get(&self, url: &str, from: u64) -> Result<Body, String>;
}

/// HTTPS through ureq (rustls, webpki roots).
pub struct Https;

impl Fetch for Https {
    fn get(&self, url: &str, from: u64) -> Result<Body, String> {
        let mut request = ureq::get(url);
        if from > 0 {
            request = request.header("Range", &format!("bytes={from}-"));
        }
        let response = request.call().map_err(|err| format!("download failed: {err}"))?;
        let resumed = response.status().as_u16() == 206;
        Ok(Body {
            reader: Box::new(response.into_body().into_reader()),
            resumed,
        })
    }
}

pub struct ModelStore {
    dir: PathBuf,
    fetch: Box<dyn Fetch>,
}

impl ModelStore {
    pub fn new(dir: impl Into<PathBuf>) -> ModelStore {
        ModelStore::with_fetch(dir, Box::new(Https))
    }

    pub fn with_fetch(dir: impl Into<PathBuf>, fetch: Box<dyn Fetch>) -> ModelStore {
        ModelStore { dir: dir.into(), fetch }
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// The base model file (exists once [`ModelState::Ready`]).
    pub fn path(&self, spec: &ModelSpec) -> PathBuf {
        self.file_path(spec.file)
    }

    /// An adapter's file in `spec`'s bundle (exists once the bundle is ready).
    pub fn adapter_path(&self, spec: &ModelSpec, adapter_id: &str) -> Option<PathBuf> {
        spec.adapter(adapter_id).map(|a| self.file_path(a.file))
    }

    fn file_path(&self, file: &str) -> PathBuf {
        self.dir.join("models").join(file)
    }

    fn part(&self, pin: &FilePin) -> PathBuf {
        self.dir.join("models").join(format!("{}.part", pin.file))
    }

    fn marker(&self, pin: &FilePin) -> PathBuf {
        self.dir.join("models").join(format!("{}.verified", pin.file))
    }

    /// One file of a bundle is here and matches its pin.
    pub fn file_ready(&self, pin: &FilePin) -> bool {
        fs::metadata(self.file_path(pin.file)).is_ok_and(|meta| meta.len() == pin.bytes)
            && fs::read_to_string(self.marker(pin)).is_ok_and(|hash| hash.trim() == pin.sha256)
    }

    /// Bytes of `pin` already here (the whole file, or its `.part`).
    fn file_done(&self, pin: &FilePin) -> u64 {
        if self.file_ready(pin) {
            return pin.bytes;
        }
        fs::metadata(self.part(pin)).map_or(0, |meta| meta.len().min(pin.bytes))
    }

    pub fn state(&self, spec: &ModelSpec) -> ModelState {
        let files = spec.files();
        if files.iter().all(|pin| self.file_ready(pin)) {
            return ModelState::Ready;
        }
        let started = files.iter().any(|pin| self.file_ready(pin) || self.part(pin).exists());
        if started {
            ModelState::Partial(files.iter().map(|pin| self.file_done(pin)).sum())
        } else {
            ModelState::Absent
        }
    }

    // --- consent -----------------------------------------------------------

    fn consents(&self) -> BTreeMap<String, u64> {
        fs::read_to_string(self.dir.join("consent.json"))
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default()
    }

    fn write_consents(&self, consents: &BTreeMap<String, u64>) -> Result<(), String> {
        fs::create_dir_all(&self.dir).map_err(|err| err.to_string())?;
        let tmp = self.dir.join("consent.json.tmp");
        fs::write(&tmp, serde_json::to_vec(consents).map_err(|err| err.to_string())?).map_err(|err| err.to_string())?;
        fs::rename(&tmp, self.dir.join("consent.json")).map_err(|err| err.to_string())
    }

    /// A person agreed to download (and run) `spec`.
    pub fn accept(&self, spec: &ModelSpec, at_unix: u64) -> Result<(), String> {
        let mut consents = self.consents();
        consents.insert(spec.id.to_string(), at_unix);
        self.write_consents(&consents)
    }

    pub fn consented(&self, spec: &ModelSpec) -> bool {
        self.consents().contains_key(spec.id)
    }

    /// Take the consent back and delete the bundle's files.
    pub fn remove(&self, spec: &ModelSpec) -> Result<(), String> {
        let paths = spec
            .files()
            .iter()
            .flat_map(|pin| [self.file_path(pin.file), self.part(pin), self.marker(pin)])
            .collect::<Vec<_>>();
        for path in paths {
            match fs::remove_file(&path) {
                Ok(()) => {}
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
                Err(err) => return Err(format!("could not delete {}: {err}", path.display())),
            }
        }
        let mut consents = self.consents();
        consents.remove(spec.id);
        self.write_consents(&consents)
    }

    // --- download ----------------------------------------------------------

    /// Download `spec`'s bundle (each file resuming its `.part`), verify
    /// every pin, then make each file ready. `progress(done, total)` after
    /// each chunk, over the whole bundle; `false` = cancel (the `.part`
    /// stays for a resume). Needs the person's [`Self::accept`].
    pub fn download(&self, spec: &ModelSpec, progress: &mut dyn FnMut(u64, u64) -> bool) -> Result<(), DownloadError> {
        if !self.consented(spec) {
            return Err(DownloadError::Failed(format!("no consent to download {}", spec.name)));
        }
        let total = spec.total_bytes();
        let files = spec.files();
        let mut before = 0;
        for (i, pin) in files.iter().enumerate() {
            if !self.file_ready(pin) {
                // The files after this one count what they already hold.
                let after: u64 = files[i + 1..].iter().map(|p| self.file_done(p)).sum();
                self.download_file(spec, pin, &mut |done| progress(before + done + after, total))?;
            }
            before += pin.bytes;
        }
        progress(total, total);
        Ok(())
    }

    /// One pinned file: resume its `.part`, check the hash, make it ready.
    fn download_file(
        &self,
        spec: &ModelSpec,
        pin: &FilePin,
        progress: &mut dyn FnMut(u64) -> bool,
    ) -> Result<(), DownloadError> {
        use DownloadError::Interrupted;
        fs::create_dir_all(self.dir.join("models")).map_err(|err| Interrupted(err.to_string()))?;
        let part = self.part(pin);
        let mut hasher = Sha256::new();
        let mut done = match fs::metadata(&part) {
            Ok(meta) if meta.len() <= pin.bytes => meta.len(),
            _ => 0,
        };
        if done > 0 {
            // Hash what is already here; the server may still restart us.
            let mut file = File::open(&part).map_err(|err| Interrupted(err.to_string()))?;
            copy_hashing(&mut file, &mut hasher, None, &mut |_| true).map_err(Interrupted)?;
        }
        let body = self.fetch.get(pin.url, done).map_err(Interrupted)?;
        if done > 0 && !body.resumed {
            hasher = Sha256::new();
            done = 0;
        }
        let mut out = OpenOptions::new()
            .create(true)
            .write(true)
            .append(done > 0)
            .truncate(done == 0)
            .open(&part)
            .map_err(|err| Interrupted(err.to_string()))?;
        let mut reader = body.reader.take(pin.bytes - done);
        let mut cancelled = false;
        let copied = copy_hashing(&mut reader, &mut hasher, Some(&mut out), &mut |chunk| {
            done += chunk;
            let go_on = progress(done);
            cancelled = !go_on;
            go_on
        });
        // Keep what arrived, also when the connection dropped part-way.
        out.sync_all().map_err(|err| Interrupted(err.to_string()))?;
        drop(out);
        copied.map_err(Interrupted)?;
        if cancelled {
            return Err(Interrupted("download cancelled".to_string()));
        }
        if done != pin.bytes {
            return Err(Interrupted(format!(
                "download ended early ({done} of {} bytes)",
                pin.bytes
            )));
        }
        let hash = hex(&hasher.finalize());
        if hash != pin.sha256 {
            let _ = fs::remove_file(&part);
            return Err(mismatch(spec));
        }
        self.make_ready(pin, &part, &hash)
    }

    /// Make the whole file at `from` (downloaded by the host) the bundle's
    /// base model once its size and SHA-256 match the pin
    /// ([`Self::install_file`] for the base).
    pub fn install(&self, spec: &ModelSpec, from: &Path) -> Result<(), DownloadError> {
        self.install_file(spec, spec.file, from)
    }

    /// Make the whole file at `from` (downloaded by the host) the bundle's
    /// `file` once its size and SHA-256 match that file's pin; `from` is
    /// moved (it should be on the store's volume) or, when it does not
    /// match, deleted. The bundle is ready once every file is installed.
    pub fn install_file(&self, spec: &ModelSpec, file: &str, from: &Path) -> Result<(), DownloadError> {
        use DownloadError::Interrupted;
        if !self.consented(spec) {
            let _ = fs::remove_file(from);
            return Err(DownloadError::Failed(format!("no consent to download {}", spec.name)));
        }
        let Some(pin) = spec.files().into_iter().find(|pin| pin.file == file) else {
            let _ = fs::remove_file(from);
            return Err(DownloadError::Failed(format!("{} has no file {file}", spec.name)));
        };
        let mut handle = File::open(from).map_err(|err| Interrupted(err.to_string()))?;
        let bytes = handle.metadata().map_err(|err| Interrupted(err.to_string()))?.len();
        let mut hasher = Sha256::new();
        if bytes == pin.bytes {
            copy_hashing(&mut handle, &mut hasher, None, &mut |_| true).map_err(Interrupted)?;
        }
        drop(handle);
        if bytes != pin.bytes || hex(&hasher.finalize()) != pin.sha256 {
            let _ = fs::remove_file(from);
            return Err(mismatch(spec));
        }
        fs::create_dir_all(self.dir.join("models")).map_err(|err| Interrupted(err.to_string()))?;
        // A `.part` of an earlier in-process download is stale now.
        let _ = fs::remove_file(self.part(&pin));
        self.make_ready(&pin, from, pin.sha256)
    }

    fn make_ready(&self, pin: &FilePin, from: &Path, hash: &str) -> Result<(), DownloadError> {
        let io = |err: std::io::Error| DownloadError::Interrupted(format!("could not keep the model: {err}"));
        fs::rename(from, self.file_path(pin.file)).map_err(io)?;
        fs::write(self.marker(pin), hash).map_err(io)?;
        Ok(())
    }
}

fn mismatch(spec: &ModelSpec) -> DownloadError {
    DownloadError::Failed(format!("{} does not match its pinned hash", spec.name))
}

/// Copy `from` into the hasher (and `to`), reporting each chunk's size;
/// `on_chunk` returning `false` stops early.
fn copy_hashing(
    from: &mut dyn Read,
    hasher: &mut Sha256,
    mut to: Option<&mut File>,
    on_chunk: &mut dyn FnMut(u64) -> bool,
) -> Result<(), String> {
    let mut buf = vec![0u8; 1 << 20];
    loop {
        let n = match from.read(&mut buf) {
            Ok(0) => return Ok(()),
            Ok(n) => n,
            Err(err) if err.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(err) => return Err(format!("download failed: {err}")),
        };
        hasher.update(&buf[..n]);
        if let Some(to) = to.as_deref_mut() {
            to.write_all(&buf[..n])
                .map_err(|err| format!("could not write the model: {err}"))?;
        }
        if !on_chunk(n as u64) {
            return Ok(());
        }
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use super::*;
    use crate::prompt::Dialect;

    const DATA: &[u8] = b"a tiny model that is not a gguf at all";

    fn spec(sha256: &'static str) -> ModelSpec {
        ModelSpec {
            id: "tiny",
            name: "Tiny",
            file: "tiny.gguf",
            url: "https://example.invalid/tiny.gguf",
            sha256,
            bytes: DATA.len() as u64,
            licence: "MIT",
            dialect: Dialect::Qwen35,
            context: 512,
            min_ram: 0,
            adapters: &[],
        }
    }

    fn data_sha() -> &'static str {
        Box::leak(hex(&Sha256::digest(DATA)).into_boxed_str())
    }

    /// Serves DATA, honouring Range when asked to; records each `from`.
    /// `drop_at`: the first response's connection drops at that byte.
    struct Fake {
        ranges: bool,
        seen: Arc<Mutex<Vec<u64>>>,
        drop_at: Option<usize>,
    }

    impl Fetch for Fake {
        fn get(&self, _url: &str, from: u64) -> Result<Body, String> {
            let mut seen = self.seen.lock().unwrap();
            seen.push(from);
            let start = if self.ranges { from as usize } else { 0 };
            let reader: Box<dyn Read + Send> = match self.drop_at {
                Some(at) if seen.len() == 1 => Box::new(Dropping(std::io::Cursor::new(DATA[start..at].to_vec()))),
                _ => Box::new(std::io::Cursor::new(DATA[start..].to_vec())),
            };
            Ok(Body {
                reader,
                resumed: self.ranges && from > 0,
            })
        }
    }

    /// Its bytes, then a reset connection.
    struct Dropping(std::io::Cursor<Vec<u8>>);

    impl Read for Dropping {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            match self.0.read(buf)? {
                0 => Err(std::io::ErrorKind::ConnectionReset.into()),
                n => Ok(n),
            }
        }
    }

    fn store(dir: &Path, ranges: bool) -> (ModelStore, Arc<Mutex<Vec<u64>>>) {
        dropping_store(dir, ranges, None)
    }

    fn dropping_store(dir: &Path, ranges: bool, drop_at: Option<usize>) -> (ModelStore, Arc<Mutex<Vec<u64>>>) {
        let seen = Arc::new(Mutex::new(Vec::new()));
        (
            ModelStore::with_fetch(
                dir,
                Box::new(Fake {
                    ranges,
                    seen: seen.clone(),
                    drop_at,
                }),
            ),
            seen,
        )
    }

    fn tempdir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("phone-runner-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn no_download_without_consent() {
        let dir = tempdir("consent");
        let (store, seen) = store(&dir, true);
        let spec = spec(data_sha());
        let err = store.download(&spec, &mut |_, _| true).unwrap_err();
        assert!(
            matches!(&err, DownloadError::Failed(m) if m.contains("consent")),
            "{err:?}"
        );
        assert!(seen.lock().unwrap().is_empty(), "nothing fetched");
        store.accept(&spec, 1).unwrap();
        assert!(store.consented(&spec));
        store.download(&spec, &mut |_, _| true).unwrap();
        assert_eq!(store.state(&spec), ModelState::Ready);
        assert_eq!(fs::read(store.path(&spec)).unwrap(), DATA);
        store.remove(&spec).unwrap();
        assert_eq!(store.state(&spec), ModelState::Absent);
        assert!(!store.consented(&spec));
    }

    #[test]
    fn a_cancelled_download_resumes_where_it_stopped() {
        let dir = tempdir("resume");
        let (store, seen) = store(&dir, true);
        let spec = spec(data_sha());
        store.accept(&spec, 1).unwrap();
        // Stop after the first chunk: Cursor hands the whole body in one, so
        // fake a partial file instead.
        fs::create_dir_all(dir.join("models")).unwrap();
        fs::write(dir.join("models/tiny.gguf.part"), &DATA[..10]).unwrap();
        assert_eq!(store.state(&spec), ModelState::Partial(10));
        let mut last = 0;
        store
            .download(&spec, &mut |done, _| {
                last = done;
                true
            })
            .unwrap();
        assert_eq!(*seen.lock().unwrap(), [10]);
        assert_eq!(last, DATA.len() as u64);
        assert_eq!(store.state(&spec), ModelState::Ready);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_server_without_ranges_restarts_cleanly() {
        let dir = tempdir("restart");
        let (store, _) = store(&dir, false);
        let spec = spec(data_sha());
        store.accept(&spec, 1).unwrap();
        fs::create_dir_all(dir.join("models")).unwrap();
        fs::write(dir.join("models/tiny.gguf.part"), b"garbage!!!").unwrap();
        store.download(&spec, &mut |_, _| true).unwrap();
        assert_eq!(fs::read(store.path(&spec)).unwrap(), DATA);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_wrong_hash_never_becomes_a_model() {
        let dir = tempdir("hash");
        let (store, _) = store(&dir, true);
        let spec = spec("0000000000000000000000000000000000000000000000000000000000000000");
        store.accept(&spec, 1).unwrap();
        let err = store.download(&spec, &mut |_, _| true).unwrap_err();
        // Not worth a retry: the bytes behind a pinned URL never change.
        assert!(
            matches!(&err, DownloadError::Failed(m) if m.contains("pinned hash")),
            "{err:?}"
        );
        assert_eq!(store.state(&spec), ModelState::Absent);
        assert!(!store.path(&spec).exists());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn cancel_keeps_the_part() {
        let dir = tempdir("cancel");
        let (store, _) = store(&dir, true);
        let spec = spec(data_sha());
        store.accept(&spec, 1).unwrap();
        assert_eq!(
            store.download(&spec, &mut |_, _| false).unwrap_err(),
            DownloadError::Interrupted("download cancelled".to_string())
        );
        assert!(matches!(store.state(&spec), ModelState::Partial(_)));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_dropped_connection_keeps_what_arrived_and_resumes_by_range() {
        let dir = tempdir("dropped");
        let (store, seen) = dropping_store(&dir, true, Some(17));
        let spec = spec(data_sha());
        store.accept(&spec, 1).unwrap();
        let err = store.download(&spec, &mut |_, _| true).unwrap_err();
        assert!(matches!(err, DownloadError::Interrupted(_)), "{err:?}");
        assert_eq!(store.state(&spec), ModelState::Partial(17));
        // The next run (a new process after a kill or a reboot) asks for the rest.
        let mut first = None;
        store
            .download(&spec, &mut |done, _| {
                first.get_or_insert(done);
                true
            })
            .unwrap();
        assert_eq!(*seen.lock().unwrap(), [0, 17]);
        assert!(first.unwrap() > 17, "progress counts the bytes already here");
        assert_eq!(store.state(&spec), ModelState::Ready);
        assert_eq!(fs::read(store.path(&spec)).unwrap(), DATA);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn install_takes_a_host_download_that_matches_the_pin() {
        let dir = tempdir("install");
        let (store, seen) = store(&dir, true);
        let spec = spec(data_sha());
        let file = dir.join("finished.download");
        fs::create_dir_all(&dir).unwrap();
        fs::write(&file, DATA).unwrap();
        let err = store.install(&spec, &file).unwrap_err();
        assert!(
            matches!(&err, DownloadError::Failed(m) if m.contains("consent")),
            "{err:?}"
        );
        assert!(!file.exists(), "no consent: the file is not kept");

        store.accept(&spec, 1).unwrap();
        fs::create_dir_all(dir.join("models")).unwrap();
        fs::write(dir.join("models/tiny.gguf.part"), &DATA[..5]).unwrap();
        fs::write(&file, DATA).unwrap();
        store.install(&spec, &file).unwrap();
        assert_eq!(store.state(&spec), ModelState::Ready);
        assert_eq!(fs::read(store.path(&spec)).unwrap(), DATA);
        assert!(!file.exists());
        assert!(!dir.join("models/tiny.gguf.part").exists(), "the stale part is gone");
        assert!(seen.lock().unwrap().is_empty(), "nothing fetched");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn install_never_keeps_a_file_that_does_not_match() {
        let dir = tempdir("install-mismatch");
        let (store, _) = store(&dir, true);
        let spec = spec(data_sha());
        store.accept(&spec, 1).unwrap();
        fs::create_dir_all(&dir).unwrap();
        let file = dir.join("finished.download");
        // Same size, other bytes; then a short file.
        let mut other = DATA.to_vec();
        other[3] ^= 1;
        for bytes in [other, DATA[..9].to_vec()] {
            fs::write(&file, &bytes).unwrap();
            let err = store.install(&spec, &file).unwrap_err();
            assert!(
                matches!(&err, DownloadError::Failed(m) if m.contains("pinned hash")),
                "{err:?}"
            );
            assert!(!file.exists());
            assert_eq!(store.state(&spec), ModelState::Absent);
        }
        let _ = fs::remove_dir_all(&dir);
    }

    // --- bundles (#ARC-27) ---------------------------------------------------

    const ADAPTER: &[u8] = b"a tiny adapter";

    /// Serves each URL's bytes with Range; records (url, from).
    struct Files {
        seen: Arc<Mutex<Vec<(String, u64)>>>,
    }

    impl Fetch for Files {
        fn get(&self, url: &str, from: u64) -> Result<Body, String> {
            self.seen.lock().unwrap().push((url.to_string(), from));
            let data = if url.ends_with("tiny-a2ui.gguf") { ADAPTER } else { DATA };
            Ok(Body {
                reader: Box::new(std::io::Cursor::new(data[from as usize..].to_vec())),
                resumed: from > 0,
            })
        }
    }

    fn bundle(adapter_sha: &'static str) -> ModelSpec {
        let adapters: &'static [crate::catalog::AdapterSpec] = Box::leak(Box::new([crate::catalog::AdapterSpec {
            id: "a2ui",
            file: "tiny-a2ui.gguf",
            url: "https://example.invalid/tiny-a2ui.gguf",
            sha256: adapter_sha,
            bytes: ADAPTER.len() as u64,
            licence: "MIT",
        }]));
        ModelSpec {
            adapters,
            ..spec(data_sha())
        }
    }

    fn adapter_sha() -> &'static str {
        Box::leak(hex(&Sha256::digest(ADAPTER)).into_boxed_str())
    }

    fn files_store(dir: &Path) -> (ModelStore, Arc<Mutex<Vec<(String, u64)>>>) {
        let seen = Arc::new(Mutex::new(Vec::new()));
        (
            ModelStore::with_fetch(dir, Box::new(Files { seen: seen.clone() })),
            seen,
        )
    }

    #[test]
    fn a_bundle_is_one_download_under_one_consent() {
        let dir = tempdir("bundle");
        let (store, seen) = files_store(&dir);
        let spec = bundle(adapter_sha());
        let total = (DATA.len() + ADAPTER.len()) as u64;
        assert_eq!(spec.total_bytes(), total);
        assert!(matches!(
            store.download(&spec, &mut |_, _| true),
            Err(DownloadError::Failed(_))
        ));
        assert!(seen.lock().unwrap().is_empty(), "no consent, nothing fetched");
        store.accept(&spec, 1).unwrap();
        let mut steps = Vec::new();
        store
            .download(&spec, &mut |done, all| {
                steps.push((done, all));
                true
            })
            .unwrap();
        assert!(steps.iter().all(|&(_, all)| all == total), "{steps:?}");
        assert!(
            steps.windows(2).all(|w| w[0].0 <= w[1].0),
            "progress only grows: {steps:?}"
        );
        assert_eq!(steps.last(), Some(&(total, total)));
        assert_eq!(store.state(&spec), ModelState::Ready);
        assert_eq!(fs::read(store.path(&spec)).unwrap(), DATA);
        assert_eq!(fs::read(store.adapter_path(&spec, "a2ui").unwrap()).unwrap(), ADAPTER);
        assert_eq!(store.adapter_path(&spec, "nope"), None);
        // Ready: a second download fetches nothing.
        let fetched = seen.lock().unwrap().len();
        store.download(&spec, &mut |_, _| true).unwrap();
        assert_eq!(seen.lock().unwrap().len(), fetched);
        // Remove takes the whole bundle and the consent.
        store.remove(&spec).unwrap();
        assert_eq!(store.state(&spec), ModelState::Absent);
        assert!(!store.adapter_path(&spec, "a2ui").unwrap().exists());
        assert!(!store.consented(&spec));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_bundle_resumes_the_file_it_stopped_in() {
        let dir = tempdir("bundle-resume");
        let (store, seen) = files_store(&dir);
        let spec = bundle(adapter_sha());
        store.accept(&spec, 1).unwrap();
        // The base is in, the adapter stopped after 4 bytes.
        let base = ModelSpec {
            adapters: &[],
            ..spec.clone()
        };
        store.download(&base, &mut |_, _| true).unwrap();
        fs::write(dir.join("models/tiny-a2ui.gguf.part"), &ADAPTER[..4]).unwrap();
        assert_eq!(store.state(&spec), ModelState::Partial(DATA.len() as u64 + 4));
        seen.lock().unwrap().clear();
        let mut first = None;
        store
            .download(&spec, &mut |done, _| {
                first.get_or_insert(done);
                true
            })
            .unwrap();
        assert_eq!(
            *seen.lock().unwrap(),
            [("https://example.invalid/tiny-a2ui.gguf".to_string(), 4)]
        );
        assert!(first.unwrap() > DATA.len() as u64 + 4, "progress counts what is here");
        assert_eq!(store.state(&spec), ModelState::Ready);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_bundle_with_a_bad_adapter_is_never_ready() {
        let dir = tempdir("bundle-bad");
        let (store, _) = files_store(&dir);
        let spec = bundle("0000000000000000000000000000000000000000000000000000000000000000");
        store.accept(&spec, 1).unwrap();
        let err = store.download(&spec, &mut |_, _| true).unwrap_err();
        assert!(
            matches!(&err, DownloadError::Failed(m) if m.contains("pinned hash")),
            "{err:?}"
        );
        // The verified base stays for the next try; the bundle is not ready.
        assert_eq!(store.state(&spec), ModelState::Partial(DATA.len() as u64));
        assert!(!dir.join("models/tiny-a2ui.gguf").exists());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_host_installs_a_bundle_file_by_file() {
        let dir = tempdir("bundle-install");
        let (store, seen) = files_store(&dir);
        let spec = bundle(adapter_sha());
        store.accept(&spec, 1).unwrap();
        fs::create_dir_all(&dir).unwrap();
        let file = dir.join("finished.download");
        fs::write(&file, ADAPTER).unwrap();
        // The wrong file name for these bytes: not kept.
        assert!(matches!(
            store.install_file(&spec, "other.gguf", &file),
            Err(DownloadError::Failed(_))
        ));
        assert!(!file.exists());
        fs::write(&file, ADAPTER).unwrap();
        store.install_file(&spec, "tiny-a2ui.gguf", &file).unwrap();
        assert_eq!(store.state(&spec), ModelState::Partial(ADAPTER.len() as u64));
        fs::write(&file, DATA).unwrap();
        store.install(&spec, &file).unwrap();
        assert_eq!(store.state(&spec), ModelState::Ready);
        assert!(seen.lock().unwrap().is_empty(), "nothing fetched");
        let _ = fs::remove_dir_all(&dir);
    }
}
