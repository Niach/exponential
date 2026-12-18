//! #EDE-327: the signed proof of the CLI release on disk. eDE's compositor
//! grants the daemon the screen without a prompt when the running binary's
//! hash is named by a release's `SHA256SUMS.txt` whose `.minisig` verifies
//! with the pinned updater key; it verifies everything itself, so the files
//! live in user-writable storage:
//!
//! `<data_dir>/cli-release/<version>/{SHA256SUMS.txt,SHA256SUMS.txt.minisig}`
//!
//! the exact bytes downloaded, each written atomically (0644, dirs 0755);
//! at most [`KEEP`] versions, the running one always among them.

use std::io::Write as _;
use std::path::{Path, PathBuf};

use anyhow::{bail, Context as _};
use sha2::Digest as _;

/// The manifests' root under the data dir.
pub const DIR: &str = "cli-release";
/// Versions kept (the running one always among them).
pub const KEEP: usize = 3;

const TAG_PREFIX: &str = "cli-v";

/// `<data_dir>/cli-release/<version>`.
pub fn manifest_dir(data_dir: &Path, version: &str) -> PathBuf {
    data_dir.join(DIR).join(version)
}

/// Keep a verified release's sums + signature for `version`, then prune to
/// [`KEEP`] (never `running`). `Ok(false)` = no signature: nothing proves
/// it, nothing is stored.
pub fn store(
    data_dir: &Path,
    version: &str,
    sums: &str,
    signature: Option<&str>,
    running: &str,
) -> anyhow::Result<bool> {
    let Some(signature) = signature else {
        return Ok(false);
    };
    if !valid_version(version) {
        bail!("not a release version: {version:?}");
    }
    let dir = manifest_dir(data_dir, version);
    create_dirs(&dir)?;
    write_atomic(&dir.join(updater::SUMS_ASSET), sums.as_bytes())?;
    write_atomic(&dir.join(updater::SIG_ASSET), signature.as_bytes())?;
    prune(&data_dir.join(DIR), running, KEEP);
    Ok(true)
}

/// Whether `sums` lists `asset` with `sha256` (hex, any case; `sha256sum`
/// format, a leading `*` = binary mode).
pub fn names(sums: &str, asset: &str, sha256: &str) -> bool {
    sums.lines().any(|line| {
        let Some((hex, name)) = line.trim().split_once(char::is_whitespace) else {
            return false;
        };
        name.trim_start().trim_start_matches('*') == asset && hex.eq_ignore_ascii_case(sha256)
    })
}

/// Whether the kept manifest of `version` (both files present) names
/// `asset` with `sha256`.
pub fn kept_names(data_dir: &Path, version: &str, asset: &str, sha256: &str) -> bool {
    let dir = manifest_dir(data_dir, version);
    if !dir.join(updater::SIG_ASSET).is_file() {
        return false;
    }
    std::fs::read_to_string(dir.join(updater::SUMS_ASSET)).is_ok_and(|sums| names(&sums, asset, sha256))
}

/// Write `bytes` to `path` via a temp file in the same dir + rename, 0644.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> anyhow::Result<()> {
    let dir = path.parent().context("no parent dir")?;
    let name = path.file_name().context("no file name")?.to_string_lossy();
    let temp = dir.join(format!(".{name}.{}.tmp", std::process::id()));
    let written = (|| -> std::io::Result<()> {
        let mut file = std::fs::File::create(&temp)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        set_mode(&temp, 0o644)?;
        std::fs::rename(&temp, path)
    })();
    if written.is_err() {
        let _ = std::fs::remove_file(&temp);
    }
    written.with_context(|| format!("write {}", path.display()))
}

/// Drop all but the `keep` newest version dirs under `root` (by numeric
/// version), `running` always kept and counted.
pub fn prune(root: &Path, running: &str, keep: usize) {
    let Ok(entries) = std::fs::read_dir(root) else { return };
    let mut versions: Vec<String> = entries
        .filter_map(Result::ok)
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
        .filter_map(|entry| entry.file_name().into_string().ok())
        .filter(|name| valid_version(name))
        .collect();
    versions.sort_by_key(|version| std::cmp::Reverse(version_key(version)));
    let mut room = keep.saturating_sub(usize::from(versions.iter().any(|version| version == running)));
    for version in versions {
        if version == running {
            continue;
        }
        if room > 0 {
            room -= 1;
            continue;
        }
        if let Err(err) = std::fs::remove_dir_all(root.join(&version)) {
            log::warn!("release manifest: prune {version}: {err}");
        }
    }
}

/// After [`crate::self_update::check_and_install`] installed `version`:
/// keep its manifest (best effort; unsigned = nothing to keep).
pub fn store_installed(version: &str, sums: &str, signature: Option<&str>) {
    match store(&crate::context::data_dir(), version, sums, signature, crate::cli_version()) {
        Ok(true) => log::info!("release manifest: kept cli-v{version}"),
        Ok(false) => {}
        Err(err) => log::warn!("release manifest: keep cli-v{version}: {err:#}"),
    }
}

/// The running binary's manifest on disk, fetched when missing: a signed
/// build (pinned key) of a real version whose kept sums do not already name
/// this executable's hash. Best effort: logs, never fails.
pub fn ensure_release_manifest() {
    if let Err(err) = ensure() {
        log::warn!("release manifest: {err:#}");
    }
}

fn ensure() -> anyhow::Result<()> {
    if updater::pinned_pubkey().is_none() {
        return Ok(());
    }
    let version = crate::cli_version();
    if version == "0.0.0" || !valid_version(version) {
        return Ok(());
    }
    let data_dir = crate::context::data_dir();
    let asset = updater::cli_asset_name();
    let hash = running_sha256().context("hash the running binary")?;
    if kept_names(&data_dir, version, &asset, &hash) {
        return Ok(());
    }
    let tag = format!("{TAG_PREFIX}{version}");
    let (sums, signature) = updater::fetch_verified_sums_and_signature(
        &updater::feed::asset_url(&tag, updater::SUMS_ASSET),
        Some(&updater::feed::asset_url(&tag, updater::SIG_ASSET)),
    )
    .with_context(|| format!("fetch {tag}'s signed {}", updater::SUMS_ASSET))?;
    if !names(&sums, &asset, &hash) {
        bail!("{tag}'s {} does not name this binary ({asset} {hash})", updater::SUMS_ASSET);
    }
    if store(&data_dir, version, &sums, signature.as_deref(), version)? {
        log::info!("release manifest: kept {tag}");
    }
    Ok(())
}

/// SHA-256 (hex) of the running executable's content: `/proc/self/exe`
/// on Linux (the image that runs, even after an update replaced the path).
fn running_sha256() -> anyhow::Result<String> {
    #[cfg(target_os = "linux")]
    let exe = PathBuf::from("/proc/self/exe");
    #[cfg(not(target_os = "linux"))]
    let exe = std::env::current_exe()?;
    let mut hasher = sha2::Sha256::new();
    std::io::copy(&mut std::fs::File::open(&exe)?, &mut hasher)?;
    Ok(hasher.finalize().iter().map(|byte| format!("{byte:02x}")).collect())
}

/// A dir-safe release version: digits first, then `[0-9A-Za-z.+-]`.
fn valid_version(version: &str) -> bool {
    version.starts_with(|c: char| c.is_ascii_digit())
        && version.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '+'))
}

/// Numeric `major.minor.patch`; suffixes ignored.
fn version_key(version: &str) -> (u64, u64, u64) {
    let core = version.split(['-', '+']).next().unwrap_or("");
    let mut parts = core.split('.').map(|part| part.parse::<u64>().unwrap_or(0));
    (parts.next().unwrap_or(0), parts.next().unwrap_or(0), parts.next().unwrap_or(0))
}

fn create_dirs(dir: &Path) -> anyhow::Result<()> {
    std::fs::create_dir_all(dir).with_context(|| format!("create {}", dir.display()))?;
    // The root and the version dir; the data dir above keeps its own mode.
    for each in [dir.parent(), Some(dir)].into_iter().flatten() {
        set_mode(each, 0o755).with_context(|| format!("chmod {}", each.display()))?;
    }
    Ok(())
}

#[cfg(unix)]
fn set_mode(path: &Path, mode: u32) -> std::io::Result<()> {
    use std::os::unix::fs::PermissionsExt as _;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode))
}

#[cfg(not(unix))]
fn set_mode(_path: &Path, _mode: u32) -> std::io::Result<()> {
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const ASSET: &str = "exponential-x86_64-unknown-linux-gnu";
    const HASH: &str = "ab12cd34";

    fn temp_dir(tag: &str) -> PathBuf {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("exp-release-manifest-{tag}-{}-{nanos}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn kept(data_dir: &Path) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(data_dir.join(DIR))
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort_by_key(|version| version_key(version));
        names
    }

    #[test]
    fn the_sums_name_us_only_with_our_asset_and_hash() {
        let sums = format!("ffff  other-asset\nAB12CD34  {ASSET}\n");
        assert!(names(&sums, ASSET, HASH));
        assert!(names(&format!("{HASH} *{ASSET}\n"), ASSET, HASH));
        assert!(!names(&sums, ASSET, "ffff"));
        assert!(!names(&sums, "exponential-aarch64-apple-darwin", HASH));
        assert!(!names(&format!("{HASH}  {ASSET}.sig\n"), ASSET, HASH));
        assert!(!names("", ASSET, HASH));
    }

    #[test]
    fn store_writes_the_exact_files_and_prunes_to_three() {
        let data_dir = temp_dir("store");
        let sums = format!("{HASH}  {ASSET}\n");
        for version in ["0.14.9", "0.14.10", "0.14.200", "0.14.11"] {
            assert!(store(&data_dir, version, &sums, Some("sig text\n"), "0.14.9").unwrap());
        }
        // Numeric order (0.14.200 > 0.14.11 > 0.14.10), the running 0.14.9 kept.
        assert_eq!(kept(&data_dir), ["0.14.9", "0.14.11", "0.14.200"]);
        let dir = manifest_dir(&data_dir, "0.14.200");
        assert_eq!(std::fs::read_to_string(dir.join(updater::SUMS_ASSET)).unwrap(), sums);
        assert_eq!(std::fs::read_to_string(dir.join(updater::SIG_ASSET)).unwrap(), "sig text\n");
        assert!(kept_names(&data_dir, "0.14.200", ASSET, HASH));
        assert!(!kept_names(&data_dir, "0.14.200", ASSET, "ffff"));
        assert!(!kept_names(&data_dir, "0.14.10", ASSET, HASH));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let mode = |path: &Path| std::fs::metadata(path).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode(&dir.join(updater::SUMS_ASSET)), 0o644);
            assert_eq!(mode(&dir.join(updater::SIG_ASSET)), 0o644);
            assert_eq!(mode(&dir), 0o755);
            assert_eq!(mode(&data_dir.join(DIR)), 0o755);
        }

        // A running version newer than the rest: still three in all.
        prune(&data_dir.join(DIR), "0.15.0", KEEP);
        assert_eq!(kept(&data_dir), ["0.14.9", "0.14.11", "0.14.200"]);
        std::fs::create_dir_all(manifest_dir(&data_dir, "0.15.0")).unwrap();
        prune(&data_dir.join(DIR), "0.15.0", KEEP);
        assert_eq!(kept(&data_dir), ["0.14.11", "0.14.200", "0.15.0"]);
        let _ = std::fs::remove_dir_all(&data_dir);
    }

    #[test]
    fn an_unsigned_fetch_is_not_stored() {
        let data_dir = temp_dir("unsigned");
        assert!(!store(&data_dir, "0.14.210", &format!("{HASH}  {ASSET}\n"), None, "0.14.210").unwrap());
        assert!(!data_dir.join(DIR).exists());
        assert!(!kept_names(&data_dir, "0.14.210", ASSET, HASH));
        // Nor a version that is no dir name.
        assert!(store(&data_dir, "../x", "", Some("sig"), "0.14.210").is_err());
        let _ = std::fs::remove_dir_all(&data_dir);
    }

    #[test]
    fn the_atomic_write_replaces_whole_and_leaves_no_temp() {
        let dir = temp_dir("atomic");
        let path = dir.join(updater::SUMS_ASSET);
        write_atomic(&path, b"first").unwrap();
        write_atomic(&path, b"second, longer").unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"second, longer");
        let names: Vec<_> = std::fs::read_dir(&dir).unwrap().map(|entry| entry.unwrap().file_name()).collect();
        assert_eq!(names, [std::ffi::OsString::from(updater::SUMS_ASSET)]);
        // A missing dir fails without leaving anything behind.
        assert!(write_atomic(&dir.join("missing").join("x"), b"x").is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
