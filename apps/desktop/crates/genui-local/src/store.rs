//! #EXP-2302: the owner's imported `ui` models on this machine
//! (device-models.json PRIVATE UI MODELS). One directory per model under
//! `{data_dir}/models/ui/<id>/`: the GGUF (`model.gguf`) and its manifest
//! (`manifest.json`: id, name, version, quant, bytes, sha256). A model is
//! INSTALLED only with a manifest whose file is there at that size; the
//! sha256 is the one taken while the bytes were copied in (an import) or
//! checked after a pull (a peer download), never trusted from elsewhere.
//!
//! Private: nothing here uploads, publishes or bundles a model. The files
//! leave this machine only through a model-mode transfer to an install of
//! the same person (crates/steer `file_transfer.rs`).

use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// The model file inside a model's directory.
pub const MODEL_FILE: &str = "model.gguf";
/// The manifest inside a model's directory.
pub const MANIFEST_FILE: &str = "manifest.json";
/// A staging directory's prefix (an import or a pull in progress; swept).
pub const STAGING_PREFIX: &str = ".staging-";

/// genui-model.json `localIdPattern`: `^[a-z0-9][a-z0-9._-]{0,63}$`.
pub fn valid_id(id: &str) -> bool {
    let bytes = id.as_bytes();
    !bytes.is_empty()
        && bytes.len() <= 64
        && (bytes[0].is_ascii_lowercase() || bytes[0].is_ascii_digit())
        && bytes.iter().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'.' | b'_' | b'-'))
        // Never a path component of its own.
        && id != "." && id != ".."
}

/// What an installed model is (the manifest on disk).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Manifest {
    pub id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quant: Option<String>,
    pub bytes: u64,
    pub sha256: String,
}

impl Manifest {
    /// What it needs of the RAM to run (the file mmapped plus the context),
    /// rounded up to whole GiB: device-models.json `needs.ramMb`.
    pub fn ram_mb(&self) -> u64 {
        let mb = self.bytes / (1024 * 1024);
        let need = mb + mb / 4 + 512;
        need.div_ceil(1024) * 1024
    }
}

/// `{data_dir}/models/ui`.
pub fn ui_dir(data_dir: &Path) -> PathBuf {
    data_dir.join("models").join("ui")
}

/// One model's directory (the id checked first).
pub fn model_dir(data_dir: &Path, id: &str) -> Result<PathBuf, String> {
    if !valid_id(id) {
        return Err(format!("{id:?} is not a model id: lowercase letters, digits, '.', '_' or '-', at most 64."));
    }
    Ok(ui_dir(data_dir).join(id))
}

/// The installed model's GGUF.
pub fn model_file(data_dir: &Path, id: &str) -> Result<PathBuf, String> {
    Ok(model_dir(data_dir, id)?.join(MODEL_FILE))
}

fn read_manifest(dir: &Path) -> Option<Manifest> {
    let text = fs::read_to_string(dir.join(MANIFEST_FILE)).ok()?;
    let manifest: Manifest = serde_json::from_str(&text).ok()?;
    let id = dir.file_name()?.to_str()?;
    if manifest.id != id || !valid_id(id) || manifest.sha256.len() != 64 {
        return None;
    }
    // The file is there, a regular file, at the manifest's size.
    let meta = fs::symlink_metadata(dir.join(MODEL_FILE)).ok()?;
    (meta.file_type().is_file() && meta.len() == manifest.bytes).then_some(manifest)
}

/// The installed manifest of `id`, if it is installed.
pub fn installed(data_dir: &Path, id: &str) -> Option<Manifest> {
    read_manifest(&model_dir(data_dir, id).ok()?)
}

/// Every installed model, by id.
pub fn list(data_dir: &Path) -> Vec<Manifest> {
    let Ok(entries) = fs::read_dir(ui_dir(data_dir)) else { return Vec::new() };
    let mut out: Vec<Manifest> = entries
        .flatten()
        .filter(|entry| entry.file_type().is_ok_and(|t| t.is_dir()))
        .filter_map(|entry| read_manifest(&entry.path()))
        .collect();
    out.sort_by(|a, b| a.id.cmp(&b.id));
    out
}

fn hex(digest: impl AsRef<[u8]>) -> String {
    digest.as_ref().iter().map(|byte| format!("{byte:02x}")).collect()
}

#[cfg(test)]
pub(crate) fn tests_sha256(bytes: &[u8]) -> String {
    hex(Sha256::digest(bytes))
}

/// Copy `reader` into `path`, hashing; returns (bytes, sha256).
fn copy_hashed(reader: &mut impl Read, path: &Path, mut progress: impl FnMut(u64)) -> io::Result<(u64, String)> {
    let mut out = File::create(path)?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0u8; 1024 * 1024];
    let mut total = 0u64;
    loop {
        let read = reader.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
        out.write_all(&buffer[..read])?;
        total += read as u64;
        progress(total);
    }
    out.sync_all()?;
    Ok((total, hex(hasher.finalize())))
}

/// The sha256 of a file (a regular file only).
pub fn file_sha256(path: &Path) -> io::Result<String> {
    if !fs::symlink_metadata(path)?.file_type().is_file() {
        return Err(io::Error::other(format!("{} is not a regular file", path.display())));
    }
    let mut file = File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0u8; 1024 * 1024];
    loop {
        let read = file.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    Ok(hex(hasher.finalize()))
}

/// One import or pull at a time per process (two never race on a dir).
static WRITE: Mutex<()> = Mutex::new(());

/// What `exponential models import` names.
#[derive(Clone, Debug, Default)]
pub struct ImportSpec {
    pub id: String,
    pub name: String,
    pub version: Option<String>,
    pub quant: Option<String>,
}

/// A staging directory for `id` (fresh).
pub fn staging_dir(data_dir: &Path, id: &str) -> Result<PathBuf, String> {
    model_dir(data_dir, id)?;
    let dir = ui_dir(data_dir).join(format!("{STAGING_PREFIX}{id}"));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).map_err(|err| format!("create {}: {err}", dir.display()))?;
    Ok(dir)
}

/// Whether a model's directory holds our adapter and nothing else.
fn only_adapter(dir: &Path) -> bool {
    let Ok(entries) = fs::read_dir(dir) else { return false };
    let names: Vec<_> = entries.flatten().map(|entry| entry.file_name()).collect();
    names.len() == 1 && names[0] == crate::weights::ADAPTER_FILE
}

/// Move a verified staging dir into place under `manifest.id`.
pub fn install_staged(data_dir: &Path, staging: &Path, manifest: &Manifest) -> Result<(), String> {
    let target = model_dir(data_dir, &manifest.id)?;
    let json = serde_json::to_string_pretty(manifest).map_err(|err| err.to_string())?;
    fs::write(staging.join(MANIFEST_FILE), json).map_err(|err| format!("write the manifest: {err}"))?;
    if only_adapter(&target) {
        let file = crate::weights::ADAPTER_FILE;
        fs::rename(target.join(file), staging.join(file)).and_then(|()| fs::remove_dir(&target)).map_err(|err| format!("install {}: {err}", manifest.id))?;
    }
    if target.exists() {
        return Err(format!("{} is already installed.", manifest.id));
    }
    fs::rename(staging, &target).map_err(|err| format!("install {}: {err}", manifest.id))
}

/// Open a GGUF and say whether it is an adapter (`general.type`, among its
/// first keys).
fn open_gguf(source: &Path) -> Result<(File, bool), String> {
    let failed = |err: io::Error| format!("{}: {err}", source.display());
    if !fs::metadata(source).map_err(failed)?.is_file() {
        return Err(format!("{} is not a file.", source.display()));
    }
    let mut head = Vec::new();
    File::open(source).and_then(|file| file.take(4096).read_to_end(&mut head)).map_err(failed)?;
    if !head.starts_with(b"GGUF") {
        return Err(format!("{} is not a GGUF file.", source.display()));
    }
    // The key, the string type (8, u32), its length (u64), the string.
    let adapter = b"general.type\x08\0\0\0\x07\0\0\0\0\0\0\0adapter";
    let is_adapter = head.windows(adapter.len()).any(|bytes| bytes == adapter);
    Ok((File::open(source).map_err(failed)?, is_adapter))
}

/// #AOS-4: copy our adapter for the installed model `id` in beside it (an
/// earlier one is replaced); a base model's may come before the model, whose
/// Download is offered from then on. Only ever from a file on this computer: nothing
/// sends it on or fetches it. The source file is left as is.
pub fn import_adapter(data_dir: &Path, source: &Path, id: &str) -> Result<(), String> {
    let _guard = WRITE.lock().unwrap_or_else(|e| e.into_inner());
    if installed(data_dir, id).is_none() && crate::base::find(id).is_none() {
        return Err(format!("This device has no model {id}: import it first."));
    }
    let (mut reader, is_adapter) = open_gguf(source)?;
    if !is_adapter {
        return Err(format!("{} is a model, not an adapter.", source.display()));
    }
    let staging = staging_dir(data_dir, id)?;
    let staged = staging.join(crate::weights::ADAPTER_FILE);
    let result = copy_hashed(&mut reader, &staged, |_| {})
        .and_then(|_| {
            let dir = model_dir(data_dir, id).map_err(io::Error::other)?;
            fs::create_dir_all(&dir)?;
            fs::rename(&staged, dir.join(crate::weights::ADAPTER_FILE))
        })
        .map_err(|err| format!("copy {}: {err}", source.display()));
    let _ = fs::remove_dir_all(&staging);
    result
}

/// `exponential models import <file>`: copy the GGUF in (hashed while
/// copied), write the manifest, install. The source file is left as is.
pub fn import(data_dir: &Path, source: &Path, spec: &ImportSpec, progress: impl FnMut(u64)) -> Result<Manifest, String> {
    let _guard = WRITE.lock().unwrap_or_else(|e| e.into_inner());
    if spec.name.trim().is_empty() {
        return Err("Name the model (--name).".into());
    }
    let dir = model_dir(data_dir, &spec.id)?;
    if dir.exists() && !only_adapter(&dir) {
        return Err(format!("{} is already installed: remove it first.", spec.id));
    }
    let (mut reader, is_adapter) = open_gguf(source)?;
    if is_adapter {
        return Err(format!("{} is an adapter: import it with --adapter.", source.display()));
    }
    let staging = staging_dir(data_dir, &spec.id)?;
    let result = copy_hashed(&mut reader, &staging.join(MODEL_FILE), progress)
        .map_err(|err| format!("copy {}: {err}", source.display()))
        .and_then(|(bytes, sha256)| {
            let manifest = Manifest {
                id: spec.id.clone(),
                name: spec.name.trim().to_string(),
                version: spec.version.clone().filter(|v| !v.trim().is_empty()),
                quant: spec.quant.clone().filter(|q| !q.trim().is_empty()),
                bytes,
                sha256,
            };
            install_staged(data_dir, &staging, &manifest).map(|()| manifest)
        });
    if result.is_err() {
        let _ = fs::remove_dir_all(&staging);
    }
    result
}

/// Check a pulled staging dir against the manifest the SERVER recorded
/// (never a hash the source sends) and install it. A mismatch discards the
/// staging dir and answers the checksum sentence.
pub fn install_pulled(data_dir: &Path, staging: &Path, expected: &Manifest) -> Result<(), String> {
    let _guard = WRITE.lock().unwrap_or_else(|e| e.into_inner());
    let file = staging.join(MODEL_FILE);
    let check = (|| {
        let meta = fs::symlink_metadata(&file).map_err(|err| format!("the pulled model is missing: {err}"))?;
        if !meta.file_type().is_file() || meta.len() != expected.bytes {
            return Err(CHECKSUM_SENTENCE.to_string());
        }
        let actual = file_sha256(&file).map_err(|err| format!("read the pulled model: {err}"))?;
        if actual != expected.sha256 {
            return Err(CHECKSUM_SENTENCE.to_string());
        }
        // Only the model file may be in a pulled dir.
        for entry in fs::read_dir(staging).map_err(|err| err.to_string())?.flatten() {
            if entry.file_name() != MODEL_FILE {
                let _ = fs::remove_file(entry.path());
            }
        }
        install_staged(data_dir, staging, expected)
    })();
    if check.is_err() {
        let _ = fs::remove_dir_all(staging);
    }
    check
}

/// etalk's `failure_sentence` for a checksum mismatch, word for word.
pub const CHECKSUM_SENTENCE: &str = "Checksum mismatch: the file was discarded.";

/// Remove an installed model (its whole directory). A base model's adapter
/// stays, so its Download is offered again.
pub fn remove(data_dir: &Path, id: &str) -> Result<Manifest, String> {
    let _guard = WRITE.lock().unwrap_or_else(|e| e.into_inner());
    let manifest = installed(data_dir, id).ok_or_else(|| format!("This device has no model {id}."))?;
    let dir = model_dir(data_dir, id)?;
    if crate::base::find(id).is_some() && crate::weights::has_adapter(data_dir, id) {
        fs::remove_file(dir.join(MANIFEST_FILE)).and_then(|()| fs::remove_file(dir.join(MODEL_FILE)))
    } else {
        fs::remove_dir_all(dir)
    }
    .map_err(|err| format!("remove {id}: {err}"))?;
    Ok(manifest)
}

/// Staging dirs left by a crash (an import or a pull that never ended).
pub fn sweep_staging(data_dir: &Path) {
    let Ok(entries) = fs::read_dir(ui_dir(data_dir)) else { return };
    for entry in entries.flatten() {
        if entry.file_name().to_string_lossy().starts_with(STAGING_PREFIX) {
            let _ = fs::remove_dir_all(entry.path());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("genui-store-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn gguf(dir: &Path, body: &[u8]) -> PathBuf {
        let path = dir.join("in.gguf");
        let mut bytes = b"GGUF".to_vec();
        bytes.extend_from_slice(body);
        fs::write(&path, bytes).unwrap();
        path
    }

    fn spec(id: &str) -> ImportSpec {
        ImportSpec { id: id.into(), name: "Express 2B".into(), version: Some("r6".into()), quant: Some("Q4_K_M".into()) }
    }

    #[test]
    fn ids_follow_the_fixture_pattern() {
        let fixture: serde_json::Value =
            serde_json::from_str(include_str!("../../../../../packages/domain-contract/fixtures/genui-model.json")).unwrap();
        assert_eq!(fixture["localIdPattern"], "^[a-z0-9][a-z0-9._-]{0,63}$");
        for ok in ["r6-2b", "ui.2b", "0", "a_b"] {
            assert!(valid_id(ok), "{ok}");
        }
        for bad in ["", "R6", "-x", ".x", "a/b", "a b", &"a".repeat(65)] {
            assert!(!valid_id(bad), "{bad}");
        }
    }

    #[test]
    fn an_import_copies_hashes_and_installs() {
        let data = temp("import");
        let source = gguf(&data, b"weights");
        let manifest = import(&data, &source, &spec("r6-2b"), |_| {}).unwrap();
        assert_eq!(manifest.bytes, 11);
        assert_eq!(manifest.sha256, file_sha256(&source).unwrap());
        assert_eq!(installed(&data, "r6-2b"), Some(manifest.clone()));
        assert_eq!(list(&data), vec![manifest]);
        assert!(source.exists(), "the source stays");
        assert!(import(&data, &source, &spec("r6-2b"), |_| {}).unwrap_err().contains("already installed"));
        remove(&data, "r6-2b").unwrap();
        assert!(list(&data).is_empty());
    }

    #[test]
    fn an_import_refuses_what_is_not_a_gguf() {
        let data = temp("notgguf");
        let path = data.join("x.bin");
        fs::write(&path, b"nope").unwrap();
        assert!(import(&data, &path, &spec("x"), |_| {}).unwrap_err().contains("not a GGUF"));
        assert!(import(&data, &gguf(&data, b""), &spec("Bad Id"), |_| {}).is_err());
        assert!(list(&data).is_empty());
    }

    #[test]
    fn an_adapter_goes_beside_its_model_and_leaves_with_it() {
        let data = temp("adapter");
        let kind = |kind: &str| {
            let mut head = b"\x03\0\0\0general.type\x08\0\0\0".to_vec();
            head.extend((kind.len() as u64).to_le_bytes());
            head.extend(kind.as_bytes());
            head
        };
        let adapter = data.join("adapter.gguf");
        fs::copy(gguf(&data, &kind("adapter")), &adapter).unwrap();
        let model = gguf(&data, &kind("model"));
        assert!(import_adapter(&data, &adapter, "m").unwrap_err().contains("import it first"));
        assert!(import(&data, &adapter, &spec("m"), |_| {}).unwrap_err().contains("--adapter"));
        let manifest = import(&data, &model, &spec("m"), |_| {}).unwrap();
        assert!(import_adapter(&data, &model, "m").unwrap_err().contains("not an adapter"));
        assert_eq!(crate::weights::list(&data), [("m".to_string(), false)]);
        import_adapter(&data, &adapter, "m").unwrap();
        import_adapter(&data, &adapter, "m").unwrap();
        assert_eq!(crate::weights::list(&data), [("m".to_string(), true)]);
        assert_eq!(list(&data), [manifest], "the model is as it was, no staging is left");
        assert_eq!(fs::read_dir(ui_dir(&data)).unwrap().count(), 1);
        remove(&data, "m").unwrap();
        assert!(!model_dir(&data, "m").unwrap().exists());
    }

    #[test]
    fn a_changed_file_is_not_installed() {
        let data = temp("changed");
        import(&data, &gguf(&data, b"weights"), &spec("m"), |_| {}).unwrap();
        fs::write(model_file(&data, "m").unwrap(), b"GGUFlonger weights").unwrap();
        assert_eq!(installed(&data, "m"), None);
    }

    #[test]
    fn a_pull_installs_only_with_the_recorded_hash() {
        let data = temp("pull");
        let expected = Manifest {
            id: "r6-2b".into(),
            name: "Express 2B".into(),
            version: None,
            quant: None,
            bytes: 11,
            sha256: hex(Sha256::digest(b"GGUFweights")),
        };
        let staging = staging_dir(&data, "r6-2b").unwrap();
        fs::write(staging.join(MODEL_FILE), b"GGUFweightz").unwrap();
        assert_eq!(install_pulled(&data, &staging, &expected), Err(CHECKSUM_SENTENCE.into()));
        assert!(!staging.exists(), "a mismatch discards the staging dir");
        assert_eq!(installed(&data, "r6-2b"), None);
        let staging = staging_dir(&data, "r6-2b").unwrap();
        fs::write(staging.join(MODEL_FILE), b"GGUFweights").unwrap();
        install_pulled(&data, &staging, &expected).unwrap();
        assert_eq!(installed(&data, "r6-2b"), Some(expected));
    }

    #[test]
    fn ram_rounds_up_to_whole_gib() {
        let m = |bytes| Manifest { id: "m".into(), name: "m".into(), version: None, quant: None, bytes, sha256: String::new() };
        assert_eq!(m(1_285_207_968).ram_mb(), 2048);
        assert_eq!(m(2_741_241_984).ram_mb(), 4096);
        assert_eq!(m(534_702_016).ram_mb(), 2048);
    }
}
