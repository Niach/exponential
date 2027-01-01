//! The CLI's auto-update engine (EXP-403; `exponential update` is the
//! command over it, #EXP-2749). The newest
//! version comes from the instance advert (`/api/version` → `cli.latest`,
//! EXP-1761) and the files from plain `releases/download/cli-v<ver>/` URLs,
//! neither under GitHub's 60/h/IP API limit; the release list (filtered by
//! the `cli-v` tag prefix) is the fallback only. The asset is a bare binary (`exponential-<target>`)
//! verified against the (signed) SHA256SUMS.txt and swapped in with the updater's
//! atomic-rename install.
//!
//! Auto-update: ON unless opted out (EXP-1489: `exponential update --auto
//! off`, stored as `cliAutoUpdate: false` in settings.json; an install that
//! never answered the prompt, a headless server, updates too). One-shot
//! commands check at most daily and RE-EXEC themselves after an install
//! (same pid, same argv — the new binary picks the work up from the start);
//! the daemon checks every [`DAEMON_CHECK_INTERVAL_SECS`] and on the web
//! "Update" button, and restarts by its turn rule. The wait is visible
//! remotely (EXP-411): heartbeats carry the live-session count, so it
//! reads "Update queued" in the machine rows.

use anyhow::{bail, Context as _};
use serde::Deserialize;

use crate::prefs;

const RELEASES_URL: &str = "https://api.github.com/repos/Niach/exponential/releases?per_page=100";
const TAG_PREFIX: &str = "cli-v";
/// #EXP-2939: inside the desktop app ([`crate::inside_app`]) the app's own
/// release is the update.
const APP_TAG_PREFIX: &str = "desktop-v";

/// Which releases this program follows, and how it takes one.
struct Channel {
    platform: &'static str,
    tag_prefix: &'static str,
    asset: String,
    /// `None` = this install can't replace itself.
    strategy: Option<updater::Strategy>,
}

fn channel() -> anyhow::Result<Channel> {
    if crate::inside_app::version().is_some() {
        let strategy = match updater::capability() {
            updater::Capability::SelfUpdate(strategy) => Some(strategy),
            updater::Capability::BannerOnly => None,
        };
        let asset = strategy.as_ref().map(updater::expected_asset_name).unwrap_or_default();
        return Ok(Channel { platform: "desktop", tag_prefix: APP_TAG_PREFIX, asset, strategy });
    }
    // The AppImage strategy is a plain chmod-755 + atomic rename on unix —
    // exactly a bare-binary self-replace. Windows moves the running exe aside.
    let strategy = if cfg!(windows) {
        updater::Strategy::ReplaceExe
    } else {
        updater::Strategy::AppImage { appimage: running_exe().context("resolve the running binary path")? }
    };
    Ok(Channel { platform: "cli", tag_prefix: TAG_PREFIX, asset: updater::cli_asset_name(), strategy: Some(strategy) })
}

/// One-shot commands re-check at most daily; the daemon every 15 minutes
/// (EXP-1489: a release reaches every server within minutes; EXP-1761: the
/// advert and the download URLs carry no API rate limit).
pub const ONE_SHOT_CHECK_INTERVAL_SECS: u64 = 24 * 60 * 60;
pub const DAEMON_CHECK_INTERVAL_SECS: u64 = 15 * 60;

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    assets: Vec<Asset>,
}

#[derive(Deserialize)]
struct Asset {
    name: String,
    browser_download_url: String,
}

#[derive(Debug)]
pub enum UpdateOutcome {
    /// The binary on disk was replaced — the RUNNING process is still the
    /// old code; re-exec (or tell the user) to pick it up.
    Updated { version: String },
    UpToDate { latest: String },
    NoRelease,
}

/// The engine: resolve the newest cli-v* release, and when it is newer than
/// the running version, download + verify + atomically install it over the
/// current binary. Stamps the throttle timestamp on every attempt.
pub fn check_and_install() -> anyhow::Result<UpdateOutcome> {
    prefs::set_last_update_check(&crate::context::data_dir(), prefs::now_epoch());
    let current = crate::cli_version();
    let channel = channel()?;
    if let Some(check) = crate::inside_app::update_by_app() {
        return Ok(match check {
            UpdateCheck::Available { version } => UpdateOutcome::Updated { version },
            _ => UpdateOutcome::UpToDate { latest: current.to_string() },
        });
    }
    let Some(strategy) = channel.strategy.clone() else { return Ok(UpdateOutcome::NoRelease) };
    let asset_name = channel.asset.clone();
    let target = match resolve(&channel, current)? {
        Resolved::NoRelease => return Ok(UpdateOutcome::NoRelease),
        Resolved::UpToDate { latest } => return Ok(UpdateOutcome::UpToDate { latest }),
        Resolved::Install(target) => target,
    };
    let version = target.version.clone();
    log::info!("updating exponential {current} -> {version}");

    let exe = running_exe().context("resolve the running binary path")?;
    let parent = exe.parent().context("binary has no parent directory")?;
    let probe = parent.join(".exp-cli-write-probe");
    if std::fs::write(&probe, b"x").is_err() {
        bail!(
            "cannot write to {} — re-run the install script (or update with elevated permissions)",
            parent.display()
        );
    }
    let _ = std::fs::remove_file(&probe);

    let staging = updater::staging_dir().context("resolve the staging dir")?;
    let staged = staging.join(&asset_name);
    updater::download(&target.files.asset_url, &staged, |_received, _total| {})
        .context("download the release asset")?;
    // EXP-1430: a build with a pinned feed key refuses sums it cannot verify.
    let sums_text = updater::fetch_verified_sums(&target.files.sums_url, target.files.sig_url.as_deref())
        .context("fetch the signed SHA256SUMS.txt")?;
    updater::verify_sha256(&staged, &sums_text, &asset_name).context("checksum verification")?;

    updater::install(&strategy, &staged)
        .context("install the update")?;
    Ok(UpdateOutcome::Updated { version })
}

/// #EXP-2898 (#EDE-327): where the signed checksums of the releases this
/// CLI ran are kept (`<data dir>/cli-release/<version>/`): Exponential
/// Desktop tells the genuine CLI by them (its content is a line of a list
/// the release key signed) and asks the person nothing.
pub const RELEASE_SUMS_DIR: &str = "cli-release";

/// Keeps this release's signed `SHA256SUMS.txt` and its signature under
/// [`RELEASE_SUMS_DIR`], fetched once per version (a build without a pinned
/// key keeps none). Only the newest few versions stay.
pub fn keep_release_sums(data_dir: &std::path::Path) -> anyhow::Result<()> {
    let Some(key) = updater::pinned_pubkey() else { return Ok(()) };
    // The app's AppImage carries its own signed list.
    if crate::inside_app::version().is_some() {
        return Ok(());
    }
    let root = data_dir.join(RELEASE_SUMS_DIR);
    let dir = root.join(crate::cli_version());
    if dir.join(updater::SUMS_ASSET).is_file() && dir.join(updater::SIG_ASSET).is_file() {
        return Ok(());
    }
    let tag = format!("{TAG_PREFIX}{}", crate::cli_version());
    let sums = updater::fetch_bytes(&updater::feed::asset_url(&tag, updater::SUMS_ASSET))?;
    let signature = String::from_utf8(updater::fetch_bytes(&updater::feed::asset_url(&tag, updater::SIG_ASSET))?).context("the signature is not text")?;
    updater::verify_sums_signature(&sums, Some(&signature), Some(key))?;
    std::fs::create_dir_all(&dir)?;
    std::fs::write(dir.join(updater::SUMS_ASSET), &sums)?;
    std::fs::write(dir.join(updater::SIG_ASSET), signature)?;
    // The newest few stay: an older daemon may still be running.
    let mut kept: Vec<_> = std::fs::read_dir(&root)?.flatten().filter(|e| e.path().is_dir()).collect();
    kept.sort_by_key(|e| e.metadata().and_then(|m| m.modified()).ok());
    for old in kept.iter().rev().skip(3) {
        let _ = std::fs::remove_dir_all(old.path());
    }
    Ok(())
}

/// #EXP-2751: the binary file this process started from (its size and
/// modification time, and its inode on Unix), so one backend's worker sees
/// that another of the machine installed a new build over it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BinaryStamp(Option<(u64, std::time::SystemTime, u64)>);

impl BinaryStamp {
    pub fn now() -> Self {
        Self(running_exe().ok().and_then(|exe| stamp_of(&exe)))
    }

    /// Whether the file at the running binary's path is another one now
    /// (an unreadable stamp never reads as replaced).
    pub fn replaced(&self) -> bool {
        let Some(started) = &self.0 else { return false };
        running_exe().ok().and_then(|exe| stamp_of(&exe)).is_some_and(|now| &now != started)
    }
}

fn stamp_of(path: &std::path::Path) -> Option<(u64, std::time::SystemTime, u64)> {
    let meta = std::fs::metadata(path).ok()?;
    #[cfg(unix)]
    let inode = std::os::unix::fs::MetadataExt::ino(&meta);
    #[cfg(not(unix))]
    let inode = 0;
    Some((meta.len(), meta.modified().ok()?, inode))
}

/// #EXP-2751: [`check_and_install`] for one of several backends' workers:
/// one at a time per machine (a lock in `machine_dir`), and a build another
/// worker already installed over `started` is taken as this one's update.
pub fn check_and_install_shared(machine_dir: &std::path::Path, started: &BinaryStamp) -> anyhow::Result<UpdateOutcome> {
    let _lock = InstallLock::take(&machine_dir.join("cli-update.lock"));
    if started.replaced() {
        return Ok(UpdateOutcome::Updated { version: "the build another backend installed".to_string() });
    }
    check_and_install()
}

/// An exclusive lock on a file, held until dropped.
struct InstallLock(#[allow(dead_code)] Option<std::fs::File>);

impl InstallLock {
    fn take(path: &std::path::Path) -> Self {
        let Ok(file) = std::fs::OpenOptions::new().create(true).truncate(false).write(true).open(path) else {
            return Self(None);
        };
        #[cfg(unix)]
        {
            use std::os::unix::io::AsRawFd as _;
            // Blocks while another worker installs (a download: minutes).
            unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX) };
        }
        #[cfg(not(unix))]
        if file.lock().is_err() {
            return Self(None);
        }
        Self(Some(file))
    }
}

/// A newer release this machine can install, and its files.
#[derive(Debug, PartialEq, Eq)]
struct Target {
    version: String,
    files: updater::feed::ReleaseFiles,
}

#[derive(Debug, PartialEq, Eq)]
enum Resolved {
    Install(Target),
    UpToDate { latest: String },
    NoRelease,
}

/// EXP-1761: the advert first, the release list only when it can't answer.
fn resolve(channel: &Channel, current: &str) -> anyhow::Result<Resolved> {
    let (asset_name, tag_prefix) = (channel.asset.as_str(), channel.tag_prefix);
    if channel.strategy.is_none() {
        return Ok(Resolved::NoRelease);
    }
    let advertised = updater::feed::advertised_latest(channel.platform)
        .map_err(|err| log::warn!("update: advert check failed: {err:#}"))
        .ok()
        .flatten();
    let probe = |version: &str| {
        updater::feed::probe_release(&format!("{tag_prefix}{version}"), asset_name)
            .map_err(|err| log::warn!("update: release probe failed: {err:#}"))
            .ok()
            .flatten()
    };
    match resolve_advert(advertised.as_deref(), current, probe) {
        Some(resolved) => Ok(resolved),
        None => Ok(resolve_listed(&list_releases()?, tag_prefix, asset_name, current)),
    }
}

/// The advert's answer, `None` = ask the release list: no advert, or the
/// advertised release lacks this machine's binary (an older one may have it).
fn resolve_advert(
    advertised: Option<&str>,
    current: &str,
    probe: impl FnOnce(&str) -> Option<updater::feed::ReleaseFiles>,
) -> Option<Resolved> {
    let version = advertised?.trim_start_matches('v');
    if !is_newer(version, current) {
        return Some(Resolved::UpToDate { latest: version.to_string() });
    }
    let files = probe(version)?;
    Some(Resolved::Install(Target { version: version.to_string(), files }))
}

/// The release-list path: the newest `tag_prefix` release carrying `asset_name`.
fn resolve_listed(releases: &[Release], tag_prefix: &str, asset_name: &str, current: &str) -> Resolved {
    let Some((version, release)) = newest_release(releases, tag_prefix, asset_name) else {
        return Resolved::NoRelease;
    };
    if !is_newer(version, current) {
        return Resolved::UpToDate { latest: version.to_string() };
    }
    let url = |name: &str| {
        release
            .assets
            .iter()
            .find(|asset| asset.name == name)
            .map(|asset| asset.browser_download_url.clone())
    };
    let tag = &release.tag_name;
    Resolved::Install(Target {
        version: version.to_string(),
        files: updater::feed::ReleaseFiles {
            asset_url: url(asset_name).unwrap_or_else(|| updater::feed::asset_url(tag, asset_name)),
            sums_url: url(updater::SUMS_ASSET).unwrap_or_else(|| updater::feed::asset_url(tag, updater::SUMS_ASSET)),
            sig_url: url(updater::SIG_ASSET),
        },
    })
}

/// The published releases, newest-created first (`EXP_UPDATE_API` overrides
/// the feed).
fn list_releases() -> anyhow::Result<Vec<Release>> {
    let url = std::env::var("EXP_UPDATE_API")
        .ok()
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| RELEASES_URL.to_string());
    let body = updater::fetch_text(&url).context("list releases")?;
    serde_json::from_str(&body).context("decode the release list")
}

/// #EXP-1628: what an update would do here, without doing it.
#[derive(Debug, PartialEq, Eq)]
pub enum UpdateCheck {
    /// A newer build for this machine is published.
    Available { version: String },
    /// The newest published build for this machine is the running one.
    UpToDate { latest: String },
    /// No published release carries this machine's binary.
    NoRelease { asset: String },
}

/// #EXP-1628: the web Update click's answer: [`check_and_install`]'s
/// resolution alone (nothing downloaded, the throttle untouched), so
/// "nothing installable" reaches the person instead of the click's flag
/// silently clearing.
pub fn check_only() -> anyhow::Result<UpdateCheck> {
    if let Some(check) = crate::inside_app::update_by_app() {
        return Ok(check);
    }
    let channel = channel()?;
    Ok(check_of(resolve(&channel, crate::cli_version())?, &channel.asset))
}

fn check_of(resolved: Resolved, asset_name: &str) -> UpdateCheck {
    match resolved {
        Resolved::Install(target) => UpdateCheck::Available { version: target.version },
        Resolved::UpToDate { latest } => UpdateCheck::UpToDate { latest },
        Resolved::NoRelease => UpdateCheck::NoRelease { asset: asset_name.to_string() },
    }
}

#[cfg(test)]
fn resolve_check(releases: &[Release], asset_name: &str, current: &str) -> UpdateCheck {
    check_of(resolve_listed(releases, TAG_PREFIX, asset_name, current), asset_name)
}

/// #EXP-1628: the `update_check` command's completion: `(ok, message)`;
/// only an installable build is `ok` (the click's flag then applies it).
pub fn update_check_answer(check: anyhow::Result<UpdateCheck>) -> (bool, String) {
    match check {
        Ok(UpdateCheck::Available { version }) => (true, format!("Updating to {version}.")),
        Ok(UpdateCheck::UpToDate { latest }) => {
            (false, format!("Already up to date: {latest} is the newest published build for this machine."))
        }
        Ok(UpdateCheck::NoRelease { asset }) => (false, format!("No published build for this machine ({asset}).")),
        Err(err) => (false, format!("The update check failed: {err:#}")),
    }
}

/// Whether an auto-check is due (not opted out + throttle elapsed).
/// EXP-1489: an install that never chose (`None`) updates too.
pub fn auto_check_due(data_dir: &std::path::Path, interval_secs: u64) -> bool {
    if prefs::auto_update(data_dir) == Some(false) {
        return false;
    }
    match prefs::last_update_check(data_dir) {
        Some(last) => prefs::now_epoch().saturating_sub(last) >= interval_secs,
        None => true,
    }
}

/// Replace this process with the (freshly installed) binary at the same
/// path, same argv. Same pid — a daemon pidfile stays valid across it.
/// Returns when it didn't, also for a stop that came meanwhile (`systemctl
/// restart` right after an update): the new program would never hear of it,
/// and the service manager kills it after 90 s.
#[cfg(unix)]
pub fn exec_self() {
    use std::os::unix::process::CommandExt as _;
    if crate::daemon::shutdown_requested() {
        return;
    }
    let Ok(exe) = running_exe() else {
        return;
    };
    let args: Vec<String> = std::env::args().skip(1).collect();
    let err = std::process::Command::new(exe).args(args).exec();
    log::warn!("re-exec after update failed: {err}");
}

/// #EXP-2808: Windows has no exec. A supervised daemon or worker ends and is
/// started again; anything else runs the new binary as its child and ends
/// with its status. Returns only when that child did not start.
#[cfg(not(unix))]
pub fn exec_self() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if runner_service::supervised(&args) {
        std::process::exit(runner_service::EXIT_RESTART);
    }
    let Ok(exe) = running_exe() else {
        return;
    };
    // The child is the machine's daemon now, not this waiting process.
    let pidfile = runner_core::host::pidfile(&crate::context::data_dir());
    let own = std::process::id().to_string();
    let was_daemon = std::fs::read_to_string(&pidfile).is_ok_and(|pid| pid.trim() == own);
    if was_daemon {
        let _ = std::fs::remove_file(&pidfile);
    }
    match std::process::Command::new(exe).args(args).spawn() {
        Ok(mut child) => {
            let status = child.wait().ok().and_then(|status| status.code());
            std::process::exit(status.unwrap_or(1));
        }
        Err(err) => {
            log::warn!("starting the new binary failed: {err}");
            if was_daemon {
                let _ = std::fs::write(&pidfile, own);
            }
        }
    }
}

pub use runner_core::host::running_exe;

/// #FEED-186: the HIGHEST published `cli-v*` release that carries this
/// machine's binary. The API lists by creation date, not version, and a
/// tag whose build never published this target's asset must not hide an
/// older release that has it (nor fail the whole check).
fn newest_release<'a>(releases: &'a [Release], tag_prefix: &str, asset_name: &str) -> Option<(&'a str, &'a Release)> {
    releases
        .iter()
        .filter(|release| !release.draft)
        .filter(|release| release.assets.iter().any(|asset| asset.name == asset_name))
        .filter_map(|release| Some((release.tag_name.strip_prefix(tag_prefix)?, release)))
        .fold(None, |best: Option<(&str, &Release)>, (version, release)| match best {
            Some((top, _)) if !is_newer(version, top) => best,
            _ => Some((version, release)),
        })
}

/// Numeric `major.minor.patch` compare; pre-release/build suffixes ignored.
fn is_newer(candidate: &str, current: &str) -> bool {
    fn tuple(version: &str) -> (u64, u64, u64) {
        let core = version.split(['-', '+']).next().unwrap_or("");
        let mut parts = core.split('.').map(|part| part.parse::<u64>().unwrap_or(0));
        (
            parts.next().unwrap_or(0),
            parts.next().unwrap_or(0),
            parts.next().unwrap_or(0),
        )
    }
    tuple(candidate) > tuple(current)
}

#[cfg(test)]
mod tests {
    /// In a process of its own: the stop is process-wide, and without the
    /// check this one would become the program anew.
    #[cfg(unix)]
    #[test]
    fn a_stop_before_the_new_program_is_not_lost() {
        const INSIDE: &str = "EXP_TEST_STOP_BEFORE_EXEC";
        match std::env::var(INSIDE).as_deref() {
            Ok("first") => {
                crate::daemon::install_signal_handler();
                unsafe { libc::raise(libc::SIGTERM) };
                std::env::set_var(INSIDE, "anew");
                super::exec_self();
                return assert!(crate::daemon::shutdown_requested());
            }
            Ok(_) => panic!("the program started anew, the stop is lost"),
            Err(_) => {}
        }
        let out = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "self_update::tests::a_stop_before_the_new_program_is_not_lost", "--nocapture"])
            .env(INSIDE, "first")
            .output()
            .unwrap();
        let said = String::from_utf8_lossy(&out.stdout);
        assert!(out.status.success() && said.contains("1 passed"), "{said}");
    }

    use runner_core::host::heal_deleted_suffix;
    use super::{
        is_newer, newest_release, resolve_advert, resolve_check, update_check_answer, Asset, TAG_PREFIX,
        Release, Resolved, Target, UpdateCheck,
    };
    use updater::feed::ReleaseFiles;

    fn files() -> ReleaseFiles {
        ReleaseFiles {
            asset_url: "https://github.com/Niach/exponential/releases/download/cli-v0.14.144/bin".into(),
            sums_url: "https://github.com/Niach/exponential/releases/download/cli-v0.14.144/SHA256SUMS.txt".into(),
            sig_url: None,
        }
    }

    /// EXP-1761: the advert decides without the release list (the API's
    /// 60/h/IP budget); an advertised release missing this machine's binary,
    /// or no advert at all, falls back to the list.
    #[test]
    fn the_advert_resolves_without_the_release_list() {
        assert_eq!(
            resolve_advert(Some("0.14.144"), "0.14.143", |version| {
                assert_eq!(version, "0.14.144");
                Some(files())
            }),
            Some(Resolved::Install(Target { version: "0.14.144".into(), files: files() }))
        );
        for current in ["0.14.144", "0.14.145"] {
            assert_eq!(
                resolve_advert(Some("0.14.144"), current, |_| panic!("no probe when up to date")),
                Some(Resolved::UpToDate { latest: "0.14.144".into() })
            );
        }
        assert_eq!(resolve_advert(Some("0.14.144"), "0.14.143", |_| None), None);
        assert_eq!(resolve_advert(None, "0.14.143", |_| panic!("no probe")), None);
    }

    /// #EXP-1628: the Update click's answer. Only an installable build is
    /// ok; "nothing for this machine" and a failed check say why.
    #[test]
    fn the_update_check_answers_what_an_update_would_do() {
        let bin = "exponential-x86_64-unknown-linux-gnu";
        let releases = vec![
            release("cli-v0.14.101", false, &[bin]),
            release("cli-v0.14.102", false, &["exponential-aarch64-apple-darwin"]),
            release("cli-v0.14.103", true, &[bin]),
        ];
        assert_eq!(
            resolve_check(&releases, bin, "0.14.100"),
            UpdateCheck::Available { version: "0.14.101".to_string() }
        );
        assert_eq!(
            resolve_check(&releases, bin, "0.14.101"),
            UpdateCheck::UpToDate { latest: "0.14.101".to_string() }
        );
        assert_eq!(
            resolve_check(&releases, "exponential-riscv", "0.14.101"),
            UpdateCheck::NoRelease { asset: "exponential-riscv".to_string() }
        );
        assert_eq!(
            update_check_answer(Ok(UpdateCheck::Available { version: "0.14.101".into() })),
            (true, "Updating to 0.14.101.".to_string())
        );
        assert_eq!(
            update_check_answer(Ok(UpdateCheck::UpToDate { latest: "0.14.101".into() })),
            (false, "Already up to date: 0.14.101 is the newest published build for this machine.".to_string())
        );
        let (ok, message) = update_check_answer(Err(anyhow::anyhow!("list releases: 503")));
        assert!(!ok);
        assert_eq!(message, "The update check failed: list releases: 503");
    }

    fn release(tag: &str, draft: bool, assets: &[&str]) -> Release {
        Release {
            tag_name: tag.to_string(),
            draft,
            assets: assets
                .iter()
                .map(|name| Asset { name: name.to_string(), browser_download_url: String::new() })
                .collect(),
        }
    }

    #[test]
    fn the_newest_release_is_the_highest_version_carrying_this_machines_binary() {
        let bin = "exponential-x86_64-unknown-linux-gnu";
        let releases = vec![
            release("desktop-v0.14.104", false, &["Exponential.AppImage"]),
            release("cli-v0.14.99", false, &[bin]),
            release("cli-v0.14.103", true, &[bin]),
            release("cli-v0.14.102", false, &["exponential-aarch64-apple-darwin"]),
            release("cli-v0.14.101", false, &[bin]),
            release("cli-v0.14.100", false, &[bin]),
        ];
        assert_eq!(newest_release(&releases, TAG_PREFIX, bin).map(|(version, _)| version), Some("0.14.101"));
        assert!(newest_release(&releases, TAG_PREFIX, "exponential-riscv").is_none());
    }

    #[test]
    fn numeric_not_lexicographic() {
        assert!(is_newer("0.10.0", "0.9.9"));
        assert!(!is_newer("0.9.0", "0.9.0"));
        assert!(!is_newer("0.8.52", "0.9.0"));
    }

    /// EXP-1489: auto-update is on unless opted out — an install that never
    /// answered the prompt (a headless server) updates too.
    #[test]
    fn auto_update_is_on_unless_opted_out() {
        let dir = std::env::temp_dir().join(format!("exp-cli-auto-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        assert!(super::auto_check_due(&dir, 60), "never chose = on");
        crate::prefs::set_auto_update(&dir, false);
        assert!(!super::auto_check_due(&dir, 60), "opted out");
        crate::prefs::set_auto_update(&dir, true);
        crate::prefs::set_last_update_check(&dir, crate::prefs::now_epoch());
        assert!(!super::auto_check_due(&dir, 60), "throttled");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn deleted_suffix_heals_to_the_real_binary() {
        let dir = std::env::temp_dir().join(format!(
            "exp-cli-heal-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let real = dir.join("exponential");
        std::fs::write(&real, b"bin").unwrap();

        // The /proc/self/exe post-replace reading resolves to the real path.
        let suffixed = dir.join("exponential (deleted)");
        assert_eq!(heal_deleted_suffix(suffixed.clone()), real);

        // Even a literal stray `… (deleted)` file (from a pre-fix build)
        // must not win over the real sibling.
        std::fs::write(&suffixed, b"stray").unwrap();
        assert_eq!(heal_deleted_suffix(suffixed.clone()), real);

        // No real sibling → leave the path alone.
        std::fs::remove_file(&real).unwrap();
        assert_eq!(heal_deleted_suffix(suffixed.clone()), suffixed);

        // An ordinary path passes through untouched.
        assert_eq!(heal_deleted_suffix(real.clone()), real);

        let _ = std::fs::remove_dir_all(&dir);
    }
}
