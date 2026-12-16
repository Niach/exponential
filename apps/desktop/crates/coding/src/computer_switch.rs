//! #EXP-2805 route (c): THE Computer use switch, effectively.
//!
//! `Settings.computer_use` (settings.json, the server's
//! `launch_defaults.computerUse`) is only what was ASKED for: any program
//! running as the person can write it. Where this device holds the switch
//! ([`ENFORCED`]) it is on only while the person's confirmation is HELD
//! where such a program cannot write it ([`HeldStore`]):
//!
//! - switching OFF is free and instant, from any source: the asked value
//!   alone is off, and every host that sees it off drops the held record;
//! - switching ON, whichever source asks (the app's own switch, the server's
//!   copy, the file), needs the person's admin password in a prompt the OS
//!   draws ([`HeldStore::request_on`]), raised at most once per ON edge and
//!   backed off after a no ([`Controller`]); a no reverts the asked value;
//! - an upgrade is not an off: a device the server knew as on before this
//!   build counts as confirmed until its first off (the server-held
//!   grandfather fact, [`note_grandfathered`]; no API can set it).
//!
//! The device pushes only the EFFECTIVE value up ([`push_value`]): a local
//! "on" nobody confirmed never reaches the server as if a person had set it.
//!
//! macOS holds the record in a root-owned folder the person may delete from
//! but not create in ([`macos`]); eDE plugs its root-held record into the
//! same [`HeldStore`]. Elsewhere nothing is held and the asked value is the
//! switch, as before.

use std::sync::atomic::{AtomicU8, Ordering};
use std::time::{Duration, SystemTime};

/// Whether this build holds the switch: macOS, built with the
/// `held-computer-switch` feature (a BUILD-TIME choice nothing at run time
/// can change; off until the per-run yes ships in the same release). Every
/// other build keeps today's switch.
pub const ENFORCED: bool = cfg!(target_os = "macos") && cfg!(feature = "held-computer-switch");

/// The switch as it works on this device.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Switch {
    Off,
    On,
    /// Asked for, not confirmed on this machine yet ("Confirm on this Mac").
    NeedsConfirm,
}

/// The server's grandfather fact for this device's row, as this process
/// last heard it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Grandfather {
    /// No heartbeat answered yet: nothing is decided on it (no prompt, no
    /// push of the switch).
    Unknown,
    No,
    Yes,
}

/// Where the person's confirmation is held.
pub trait HeldStore: Send + Sync {
    /// Whether the confirmation is held (anything unreadable or out of
    /// place reads false).
    fn held(&self) -> bool;
    /// Drop it: switching off is free.
    fn clear(&self) -> Result<(), String>;
    /// Ask the person in a prompt the OS draws; blocks until they answer.
    fn request_on(&self) -> Result<(), Refused>;
    /// A [`HeldStore::clear`] failed and is still due: the switch reads off
    /// meanwhile and every look retries it ([`settle`]).
    fn clear_pending(&self) -> bool {
        false
    }
}

/// Why [`HeldStore::request_on`] did not hold the confirmation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refused {
    /// The person cancelled the prompt.
    Declined,
    /// The prompt or the write failed: why (logged, never shown raw).
    Failed(String),
}

/// The switch from its facts (pure).
pub fn state_of(enforced: bool, asked: bool, held: bool, grandfather: Grandfather) -> Switch {
    if !asked {
        Switch::Off
    } else if !enforced || held || grandfather == Grandfather::Yes {
        Switch::On
    } else {
        Switch::NeedsConfirm
    }
}

/// [`state_of`] before this process's first defaults reconcile
/// (`reconciled` false): nothing is on yet, so a server off still pending
/// is applied (and drops the record) before any grant reads the switch.
pub fn current_of(enforced: bool, reconciled: bool, asked: bool, held: bool, grandfather: Grandfather) -> Switch {
    if enforced && !reconciled {
        return if asked { Switch::NeedsConfirm } else { Switch::Off };
    }
    state_of(enforced, asked, held, grandfather)
}

/// The value this device pushes as its row's `computerUse` (pure): the
/// effective switch. `None` = not decidable yet (the grandfather fact is
/// unknown): the push waits, so an upgrade's first push never reads as an
/// off.
pub fn push_value(enforced: bool, asked: bool, held: bool, grandfather: Grandfather) -> Option<bool> {
    match state_of(enforced, asked, held, grandfather) {
        Switch::On => Some(true),
        Switch::Off => Some(false),
        Switch::NeedsConfirm if grandfather == Grandfather::Unknown => None,
        Switch::NeedsConfirm => Some(false),
    }
}

// ---------------------------------------------------------------------------
// The process's view (the store, the grandfather fact)
// ---------------------------------------------------------------------------

const GF_UNKNOWN: u8 = 0;
const GF_NO: u8 = 1;
const GF_YES: u8 = 2;
/// An off was seen in this process: no later answer brings the grandfather
/// back (the server clears it once the off reaches it).
const GF_SPENT: u8 = 3;

static GRANDFATHER: AtomicU8 = AtomicU8::new(GF_UNKNOWN);

static RECONCILED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// This process ran its first defaults reconcile (and dropped the record of
/// any off it brought): from now on the switch may read on.
pub fn note_reconciled() {
    RECONCILED.store(true, Ordering::SeqCst);
}

/// Whether [`note_reconciled`] happened in this process.
pub fn reconciled() -> bool {
    RECONCILED.load(Ordering::SeqCst)
}

/// A heartbeat's answer for this device's row (`None` = a server that does
/// not say: no grandfather).
pub fn note_grandfathered(value: Option<bool>) {
    let next = if value == Some(true) { GF_YES } else { GF_NO };
    let _ = GRANDFATHER.fetch_update(Ordering::SeqCst, Ordering::SeqCst, |now| (now != GF_SPENT).then_some(next));
}

/// The grandfather fact as this process knows it.
pub fn grandfather() -> Grandfather {
    match GRANDFATHER.load(Ordering::SeqCst) {
        GF_UNKNOWN => Grandfather::Unknown,
        GF_YES => Grandfather::Yes,
        _ => Grandfather::No,
    }
}

/// An off was seen: the grandfather is spent for this process's life.
fn spend_grandfather() {
    GRANDFATHER.store(GF_SPENT, Ordering::SeqCst);
}

/// This machine's store: macOS's root-owned record; elsewhere none (the
/// switch is not held there yet).
pub fn store() -> &'static dyn HeldStore {
    #[cfg(target_os = "macos")]
    {
        static STORE: std::sync::LazyLock<macos::AclStore> = std::sync::LazyLock::new(macos::AclStore::current);
        &*STORE
    }
    #[cfg(not(target_os = "macos"))]
    {
        &NotHeld
    }
}

/// No record anywhere (a platform that does not hold the switch).
pub struct NotHeld;

impl HeldStore for NotHeld {
    fn held(&self) -> bool {
        false
    }
    fn clear(&self) -> Result<(), String> {
        Ok(())
    }
    fn request_on(&self) -> Result<(), Refused> {
        Err(Refused::Failed("this machine cannot hold the switch".to_string()))
    }
}

/// The switch on this device for the asked value `asked`.
pub fn current(asked: bool) -> Switch {
    let held = ENFORCED && asked && store().held();
    current_of(ENFORCED, reconciled(), asked, held, grandfather())
}

/// THE check every grant decision makes: is Computer use on here?
pub fn effective(asked: bool) -> bool {
    current(asked) == Switch::On
}

/// The `computerUse` this device pushes for the asked value ([`push_value`]).
pub fn local_push_value(asked: bool) -> Option<bool> {
    if ENFORCED && asked && !reconciled() {
        return None;
    }
    let held = ENFORCED && asked && store().held();
    push_value(ENFORCED, asked, held, grandfather())
}

/// Every host's half of an off, on each look at the asked value: an off
/// spends the grandfather and drops a held record, whoever wrote the off.
/// `held` = the store's answer now. `true` = the record must be cleared.
pub fn observe_asked(asked: bool, held: bool) -> bool {
    if asked {
        return false;
    }
    spend_grandfather();
    held
}

static SWITCHED_ON_HERE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// The person switched it on in the app's own window: the next look asks
/// even inside the backoff ([`Controller::tick`]'s `clicked`).
pub fn person_switched_on() {
    SWITCHED_ON_HERE.store(true, Ordering::SeqCst);
}

/// Whether [`person_switched_on`] happened since the last look.
pub fn take_person_switched_on() -> bool {
    SWITCHED_ON_HERE.swap(false, Ordering::SeqCst)
}

/// [`observe_asked`] against this machine's store, clearing it.
pub fn settle(asked: bool) {
    if !ENFORCED {
        return;
    }
    // A clear that failed earlier (this run or a previous one) is retried
    // first, whatever is asked now.
    if store().clear_pending() {
        if let Err(err) = store().clear() {
            log::warn!("[computer] a switch-off still could not drop its confirmation: {err}");
        }
    }
    if observe_asked(asked, !asked && store().held()) {
        if let Err(err) = store().clear() {
            log::warn!("[computer] the switch is off but its confirmation could not be dropped: {err}");
        }
    }
}

// ---------------------------------------------------------------------------
// The app's controller: when to ask
// ---------------------------------------------------------------------------

/// The first wait after a no; doubled per no, up to [`BACKOFF_MAX`].
pub const BACKOFF_FIRST: Duration = Duration::from_secs(10 * 60);
pub const BACKOFF_MAX: Duration = Duration::from_secs(24 * 60 * 60);

/// What the host does after a look ([`Controller::tick`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Nothing,
    /// Drop the held record (the switch is off).
    Clear,
    /// Raise the OS prompt now ([`HeldStore::request_on`]), then report
    /// with [`Controller::answered`].
    Prompt,
    /// Set the asked value back to off (and so push off): an ON edge that
    /// may not raise a prompt now.
    Revert,
}

/// The app's half of the switch: raises the prompt at most once per ON
/// edge, never while the grandfather fact is unknown, and after a no only
/// when the person clicks the switch in the app's own window until the
/// backoff passes.
#[derive(Debug, Default)]
pub struct Controller {
    /// This ON edge was already handled (asked or reverted).
    edge_handled: bool,
    asking: bool,
    backoff: Option<(SystemTime, Duration)>,
}

impl Controller {
    pub const fn new() -> Self {
        Controller { edge_handled: false, asking: false, backoff: None }
    }

    /// A controller that keeps the backoff a previous run left
    /// ([`load_backoff`]).
    pub fn with_backoff(backoff: Option<(SystemTime, Duration)>) -> Self {
        Controller { backoff, ..Self::new() }
    }

    /// The backoff to keep across restarts ([`save_backoff`]).
    pub fn backoff(&self) -> Option<(SystemTime, Duration)> {
        self.backoff
    }

    /// One look: `asked` the asked value, `held` the store's answer,
    /// `clicked` = the person switched it on in the app's own window since
    /// the last look.
    pub fn tick(&mut self, asked: bool, held: bool, grandfather: Grandfather, clicked: bool, now: SystemTime) -> Step {
        if !asked {
            self.edge_handled = false;
            return if held { Step::Clear } else { Step::Nothing };
        }
        if state_of(true, asked, held, grandfather) == Switch::On {
            self.edge_handled = false;
            return Step::Nothing;
        }
        if self.asking || grandfather == Grandfather::Unknown {
            return Step::Nothing;
        }
        if clicked {
            self.edge_handled = true;
            self.asking = true;
            return Step::Prompt;
        }
        if self.edge_handled {
            return Step::Nothing;
        }
        self.edge_handled = true;
        if self.backoff.is_some_and(|(until, _)| now < until) {
            return Step::Revert;
        }
        self.asking = true;
        Step::Prompt
    }

    /// The prompt's outcome. `Revert` = set the asked value back to off.
    pub fn answered(&mut self, outcome: &Result<(), Refused>, now: SystemTime) -> Step {
        self.asking = false;
        match outcome {
            Ok(()) => {
                self.backoff = None;
                Step::Nothing
            }
            Err(_) => {
                let wait = self.backoff.map_or(BACKOFF_FIRST, |(_, wait)| (wait * 2).min(BACKOFF_MAX));
                self.backoff = Some((now + wait, wait));
                Step::Revert
            }
        }
    }

    /// Whether a prompt is up now.
    pub fn asking(&self) -> bool {
        self.asking
    }
}

// ---------------------------------------------------------------------------
// The local state file (best effort; only ever lowers the switch)
// ---------------------------------------------------------------------------

/// Where this macOS user's switch state lives beside the record: the
/// prompt's backoff and a clear still due. It is the person's own file, so a
/// program running as them can delete it: that resets the backoff (the
/// genuine password question may come back sooner) and forgets a clear
/// still due (the record, only root's to make, then reads as it is). It
/// never turns anything on by itself.
pub fn local_state_path() -> Option<std::path::PathBuf> {
    dirs::data_dir().map(|dir| dir.join("Exponential").join("computer-switch.json"))
}

#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct LocalState {
    /// Unix seconds until which a switch-on from elsewhere raises no prompt.
    pub backoff_until: Option<u64>,
    /// The current wait, seconds (doubles per no).
    pub backoff_wait: Option<u64>,
    /// A switch-off could not drop the record yet.
    pub clear_due: bool,
}

pub fn load_local(path: &std::path::Path) -> LocalState {
    std::fs::read_to_string(path).ok().and_then(|text| serde_json::from_str(&text).ok()).unwrap_or_default()
}

pub fn save_local(path: &std::path::Path, state: &LocalState) {
    use std::io::Write as _;
    #[cfg(unix)]
    use std::os::unix::fs::OpenOptionsExt as _;
    let Some(dir) = path.parent() else { return };
    if std::fs::create_dir_all(dir).is_err() {
        return;
    }
    let tmp = dir.join(format!(".computer-switch.{}.json", std::process::id()));
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    options.mode(0o600);
    let written = options.open(&tmp).and_then(|mut file| file.write_all(serde_json::to_string(state).unwrap_or_default().as_bytes()));
    if written.is_err() || std::fs::rename(&tmp, path).is_err() {
        let _ = std::fs::remove_file(&tmp);
        log::debug!("[computer] the switch's local state could not be saved");
    }
}

fn unix(time: SystemTime) -> u64 {
    time.duration_since(SystemTime::UNIX_EPOCH).map_or(0, |since| since.as_secs())
}

/// The backoff a previous run left (none = no file, or none due).
pub fn load_backoff() -> Option<(SystemTime, Duration)> {
    let state = load_local(&local_state_path()?);
    let until = SystemTime::UNIX_EPOCH + Duration::from_secs(state.backoff_until?);
    Some((until, Duration::from_secs(state.backoff_wait.unwrap_or(BACKOFF_FIRST.as_secs()))))
}

/// Keep the backoff across restarts.
pub fn save_backoff(backoff: Option<(SystemTime, Duration)>) {
    let Some(path) = local_state_path() else { return };
    let mut state = load_local(&path);
    state.backoff_until = backoff.map(|(until, _)| unix(until));
    state.backoff_wait = backoff.map(|(_, wait)| wait.as_secs());
    save_local(&path, &state);
}

fn set_clear_due(due: bool) {
    let Some(path) = local_state_path() else { return };
    let mut state = load_local(&path);
    if state.clear_due != due {
        state.clear_due = due;
        save_local(&path, &state);
    }
}

// ---------------------------------------------------------------------------
// macOS: the root-owned record
// ---------------------------------------------------------------------------

/// The record's folder: one per macOS user, under a root-owned tree.
pub const RECORD_BASE: &str = "/Library/Application Support/Exponential/ComputerUse";
/// The record's file name in its user's folder.
pub const RECORD_FILE: &str = "on";

/// The record of user `uid`.
pub fn record_path(uid: u32) -> std::path::PathBuf {
    std::path::Path::new(RECORD_BASE).join(uid.to_string()).join(RECORD_FILE)
}

/// One path component as `lstat` read it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Node {
    pub kind: NodeKind,
    pub uid: u32,
    pub mode: u32,
    pub nlink: u64,
    pub len: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NodeKind {
    Dir,
    File,
    /// A symlink or anything else.
    Other,
}

/// The largest record (a few bytes of JSON).
const RECORD_MAX_LEN: u64 = 256;

/// Whether `path` is a record only root could have made for `uid` (pure
/// over `lstat` and `read`): every directory from `/` down owned by root
/// and writable by nobody else, no symlink anywhere, the file a regular
/// root-owned file writable by nobody else with one link, naming `uid`.
pub fn record_ok(
    path: &std::path::Path,
    uid: u32,
    lstat: impl Fn(&std::path::Path) -> Option<Node>,
    read: impl Fn(&std::path::Path) -> Option<String>,
) -> bool {
    if !path.is_absolute() || path.components().any(|part| matches!(part, std::path::Component::ParentDir | std::path::Component::CurDir)) {
        return false;
    }
    let ancestors: Vec<&std::path::Path> = path.ancestors().skip(1).collect();
    for dir in ancestors.iter().rev() {
        match lstat(dir) {
            Some(node) if node.kind == NodeKind::Dir && node.uid == 0 && node.mode & 0o022 == 0 => {}
            _ => return false,
        }
    }
    match lstat(path) {
        Some(node)
            if node.kind == NodeKind::File && node.uid == 0 && node.mode & 0o022 == 0 && node.nlink == 1 && node.len <= RECORD_MAX_LEN => {}
        _ => return false,
    }
    read(path).is_some_and(|text| record_names(&text, uid))
}

/// The record's content names `uid` (`{"v":1,"uid":N}`).
fn record_names(text: &str, uid: u32) -> bool {
    let Ok(value) = serde_json::from_str::<serde_json::Value>(text) else { return false };
    value["v"].as_u64() == Some(1) && value["uid"].as_u64() == Some(u64::from(uid))
}

/// The root command that holds the confirmation of user `uid` (`sh`, run
/// as root by the OS prompt or by the person's own `sudo`): it takes the
/// numeric uid alone, checks it is the user at this Mac's console, derives
/// the name for the ACL itself, uses fixed system paths and a cleared
/// environment. The folders are root-owned 755; the user's own folder
/// carries ONE entry letting that user delete (never add) a file, so
/// switching off needs no password and switching on does.
pub const ROOT_SCRIPT: &str = r#"set -eu
uid="$1"
case "$uid" in ""|*[!0-9]*) echo "not a user id" >&2; exit 2;; esac
[ "$uid" -gt 0 ] || { echo "not for root" >&2; exit 2; }
name="$(/usr/bin/id -un "$uid")"
case "$name" in ""|*[!A-Za-z0-9._-]*) echo "unusable user name" >&2; exit 2;; esac
[ "$(/usr/bin/stat -f %u /dev/console)" = "$uid" ] || { echo "not the user at this Mac" >&2; exit 2; }
umask 022
for d in "/Library/Application Support/Exponential" "/Library/Application Support/Exponential/ComputerUse" "/Library/Application Support/Exponential/ComputerUse/$uid"; do
  if [ -L "$d" ]; then echo "$d is a link" >&2; exit 3; fi
  [ -d "$d" ] || /bin/mkdir -m 755 "$d"
  if [ -L "$d" ] || [ "$(/usr/bin/stat -f %u "$d")" != 0 ]; then echo "$d is not owned by root" >&2; exit 3; fi
  /usr/sbin/chown -h root:wheel "$d"
  /bin/chmod -h 755 "$d"
  /bin/chmod -N "$d"
done
dir="/Library/Application Support/Exponential/ComputerUse/$uid"
/bin/chmod +a "user:$name allow delete_child" "$dir"
tmp="$dir/.on.$$"
/bin/rm -f "$tmp"
printf "{\"v\":1,\"uid\":%s}\n" "$uid" > "$tmp"
/usr/sbin/chown root:wheel "$tmp"
/bin/chmod 644 "$tmp"
/bin/mv -f "$tmp" "$dir/on"
"#;

/// The one command line for user `uid` ([`ROOT_SCRIPT`] under a cleared
/// environment): what the OS prompt runs and what `exponential
/// computer-use on` prints for the person's own `sudo`.
pub fn root_command(uid: u32) -> String {
    debug_assert!(!ROOT_SCRIPT.contains('\''), "the script is single-quoted");
    format!("/usr/bin/env -i /bin/sh -c '{ROOT_SCRIPT}' exp-computer-use {uid}")
}

/// What the OS prompt says.
pub const PROMPT: &str = "Exponential wants to turn on Computer use on this Mac. Agent runs will be able to see and control your screen.";

/// The AppleScript that raises the prompt and runs [`root_command`].
pub fn prompt_script(uid: u32) -> String {
    format!(
        "do shell script \"{}\" with prompt \"{}\" with administrator privileges",
        applescript_escape(&root_command(uid)),
        applescript_escape(PROMPT)
    )
}

fn applescript_escape(text: &str) -> String {
    text.replace('\\', "\\\\").replace('"', "\\\"")
}

/// `osascript`'s answer: cancelled (AppleScript error -128) or not.
pub fn prompt_outcome(success: bool, stderr: &str) -> Result<(), Refused> {
    if success {
        Ok(())
    } else if stderr.contains("(-128)") || stderr.contains("User canceled") {
        Err(Refused::Declined)
    } else {
        Err(Refused::Failed(stderr.trim().chars().take(300).collect()))
    }
}

#[cfg(target_os = "macos")]
pub mod macos {
    use super::*;
    use std::os::unix::fs::{FileTypeExt as _, MetadataExt as _};
    use std::path::{Path, PathBuf};
    use std::sync::Mutex;

    /// The record of the user this process runs as.
    pub struct AclStore {
        uid: u32,
        path: PathBuf,
        /// A clear failed: the record left behind is never trusted again in
        /// this process (only a new confirmation clears this).
        distrust: Mutex<bool>,
    }

    impl AclStore {
        pub fn current() -> Self {
            // SAFETY: getuid cannot fail.
            let uid = unsafe { libc::getuid() };
            let due = local_state_path().is_some_and(|path| load_local(&path).clear_due);
            AclStore { uid, path: record_path(uid), distrust: Mutex::new(due) }
        }
    }

    /// [`record_ok`] on this disk.
    pub fn record_ok_on_disk(path: &Path, uid: u32) -> bool {
        record_ok(path, uid, lstat, read)
    }

    pub(crate) fn lstat(path: &Path) -> Option<Node> {
        let meta = std::fs::symlink_metadata(path).ok()?;
        let kind = meta.file_type();
        let kind = if kind.is_dir() {
            NodeKind::Dir
        } else if kind.is_file() && !kind.is_symlink() && !kind.is_fifo() {
            NodeKind::File
        } else {
            NodeKind::Other
        };
        Some(Node { kind, uid: meta.uid(), mode: meta.mode(), nlink: meta.nlink(), len: meta.len() })
    }

    pub(crate) fn read(path: &Path) -> Option<String> {
        use std::io::Read as _;
        use std::os::unix::fs::OpenOptionsExt as _;
        let mut file = std::fs::OpenOptions::new().read(true).custom_flags(libc::O_NOFOLLOW).open(path).ok()?;
        let mut text = String::new();
        file.by_ref().take(RECORD_MAX_LEN + 1).read_to_string(&mut text).ok()?;
        Some(text)
    }

    impl AclStore {
        /// A clear due (or done): in memory and in the local state file, so
        /// the next start retries it ([`settle`]).
        fn set_distrust(&self, due: bool) {
            let mut distrust = self.distrust.lock().unwrap_or_else(|p| p.into_inner());
            if *distrust != due {
                *distrust = due;
                set_clear_due(due);
            }
        }
    }

    impl HeldStore for AclStore {
        fn held(&self) -> bool {
            !*self.distrust.lock().unwrap_or_else(|p| p.into_inner()) && record_ok(&self.path, self.uid, lstat, read)
        }

        fn clear(&self) -> Result<(), String> {
            match std::fs::remove_file(&self.path) {
                Ok(()) => {
                    self.set_distrust(false);
                    Ok(())
                }
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                    self.set_distrust(false);
                    Ok(())
                }
                Err(err) => {
                    self.set_distrust(true);
                    Err(err.to_string())
                }
            }
        }

        fn clear_pending(&self) -> bool {
            *self.distrust.lock().unwrap_or_else(|p| p.into_inner())
        }

        fn request_on(&self) -> Result<(), Refused> {
            let output = std::process::Command::new("/usr/bin/osascript")
                .env_clear()
                .arg("-e")
                .arg(prompt_script(self.uid))
                .stdin(std::process::Stdio::null())
                .output()
                .map_err(|err| Refused::Failed(err.to_string()))?;
            prompt_outcome(output.status.success(), &String::from_utf8_lossy(&output.stderr))?;
            self.set_distrust(false);
            if self.held() {
                Ok(())
            } else {
                Err(Refused::Failed("the confirmation was written but does not read as held".to_string()))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;
    use std::path::{Path, PathBuf};

    const UID: u32 = 501;

    #[test]
    fn off_is_off_and_on_needs_the_held_confirmation() {
        use Grandfather::*;
        for grandfather in [Unknown, No, Yes] {
            for held in [false, true] {
                assert_eq!(state_of(true, false, held, grandfather), Switch::Off, "an asked off is off, from any source");
                assert_eq!(state_of(false, true, held, grandfather), Switch::On, "a platform that does not hold the switch: as asked");
            }
        }
        assert_eq!(state_of(true, true, true, No), Switch::On);
        assert_eq!(state_of(true, true, false, Yes), Switch::On, "an upgrade is not an off");
        assert_eq!(state_of(true, true, false, No), Switch::NeedsConfirm);
        assert_eq!(state_of(true, true, false, Unknown), Switch::NeedsConfirm);
    }

    /// #EXP-2805 (c) review: before this process's first reconcile a record
    /// alone grants nothing (a server off may still be on its way).
    #[test]
    fn nothing_is_on_before_the_first_reconcile() {
        use Grandfather::*;
        assert_eq!(current_of(true, false, true, true, No), Switch::NeedsConfirm, "a local record alone, no reconcile yet");
        assert_eq!(current_of(true, false, true, false, Yes), Switch::NeedsConfirm);
        assert_eq!(current_of(true, false, false, true, No), Switch::Off);
        assert_eq!(current_of(true, true, true, true, No), Switch::On);
        assert_eq!(current_of(false, false, true, false, Unknown), Switch::On, "unchanged where the switch is not held");
    }

    #[test]
    fn the_local_state_round_trips_and_a_missing_file_is_empty() {
        let dir = std::env::temp_dir().join(format!("exp-switch-state-{}", std::process::id()));
        let path = dir.join("computer-switch.json");
        assert_eq!(load_local(&path), LocalState::default());
        let state = LocalState { backoff_until: Some(1_800_000_000), backoff_wait: Some(1200), clear_due: true };
        save_local(&path, &state);
        assert_eq!(load_local(&path), state);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
        }
        std::fs::write(&path, "not json").unwrap();
        assert_eq!(load_local(&path), LocalState::default(), "unreadable = nothing due, never an on");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_restored_backoff_holds_across_a_restart() {
        use Grandfather::*;
        let now = SystemTime::now();
        let mut c = Controller::new();
        assert_eq!(c.tick(true, false, No, false, now), Step::Prompt);
        c.answered(&Err(Refused::Declined), now);
        let mut restarted = Controller::with_backoff(c.backoff());
        assert_eq!(restarted.tick(true, false, No, false, now), Step::Revert, "a restart does not reset the backoff");
        assert_eq!(restarted.tick(true, false, No, true, now), Step::Prompt, "the person's click still asks");
    }

    #[test]
    fn only_the_effective_switch_is_pushed() {
        use Grandfather::*;
        assert_eq!(push_value(true, true, false, No), Some(false), "a local on nobody confirmed is pushed as off");
        assert_eq!(push_value(true, true, false, Unknown), None, "before the grandfather is known: no push");
        assert_eq!(push_value(true, false, false, Unknown), Some(false), "off is always pushed");
        assert_eq!(push_value(true, true, true, No), Some(true));
        assert_eq!(push_value(true, true, false, Yes), Some(true));
        assert_eq!(push_value(false, true, false, Unknown), Some(true), "unchanged where the switch is not held");
    }

    #[test]
    fn an_off_drops_the_record_and_spends_the_grandfather() {
        assert!(!observe_asked(true, true), "on: nothing to drop");
        assert!(observe_asked(false, true), "off with a record: drop it");
        assert!(!observe_asked(false, false));
        note_grandfathered(Some(true));
        assert_eq!(grandfather(), Grandfather::No, "a stale beat never brings a spent grandfather back");
    }

    #[test]
    fn the_controller_asks_once_per_on_edge_and_backs_off_after_a_no() {
        use Grandfather::*;
        let now = SystemTime::now();
        let mut c = Controller::new();
        assert_eq!(c.tick(true, false, Unknown, false, now), Step::Nothing, "never before the grandfather is known");
        assert_eq!(c.tick(true, false, No, false, now), Step::Prompt);
        assert!(c.asking());
        assert_eq!(c.tick(true, false, No, false, now), Step::Nothing, "one prompt at a time");
        assert_eq!(c.answered(&Err(Refused::Declined), now), Step::Revert, "a no reverts the asked value");
        assert_eq!(c.tick(false, false, No, false, now), Step::Nothing);
        assert_eq!(c.tick(true, false, No, false, now), Step::Revert, "a new edge inside the backoff: no prompt");
        assert_eq!(c.tick(true, false, No, false, now), Step::Nothing, "and only once per edge");
        assert_eq!(c.tick(true, false, No, true, now), Step::Prompt, "the person's own click asks even in the backoff");
        assert_eq!(c.answered(&Err(Refused::Declined), now), Step::Revert);
        let later = now + BACKOFF_FIRST + Duration::from_secs(1); // past the first wait, inside the doubled one
        assert_eq!(c.tick(false, false, No, false, later), Step::Nothing);
        assert_eq!(c.tick(true, false, No, false, later), Step::Revert, "the backoff doubled");
        let much_later = later + BACKOFF_MAX;
        assert_eq!(c.tick(false, false, No, false, much_later), Step::Nothing);
        assert_eq!(c.tick(true, false, No, false, much_later), Step::Prompt);
        assert_eq!(c.answered(&Ok(()), much_later), Step::Nothing);
        assert_eq!(c.tick(true, true, No, false, much_later), Step::Nothing, "held: on");
        assert_eq!(c.tick(false, true, No, false, much_later), Step::Clear, "off drops the record");
        assert_eq!(c.tick(true, false, Yes, false, much_later), Step::Nothing, "grandfathered: on, never asked");
    }

    /// A fake file system for [`record_ok`].
    #[derive(Clone)]
    struct Fs(HashMap<PathBuf, Node>, HashMap<PathBuf, String>);

    const ROOT_DIR: Node = Node { kind: NodeKind::Dir, uid: 0, mode: 0o040755, nlink: 3, len: 0 };

    fn good() -> Fs {
        let path = record_path(UID);
        let mut nodes = HashMap::new();
        for dir in path.ancestors().skip(1) {
            nodes.insert(dir.to_path_buf(), ROOT_DIR);
        }
        nodes.insert(path.clone(), Node { kind: NodeKind::File, uid: 0, mode: 0o100644, nlink: 1, len: 18 });
        let mut texts = HashMap::new();
        texts.insert(path, format!("{{\"v\":1,\"uid\":{UID}}}\n"));
        Fs(nodes, texts)
    }

    fn ok(fs: &Fs) -> bool {
        record_ok(&record_path(UID), UID, |p: &Path| fs.0.get(p).copied(), |p: &Path| fs.1.get(p).cloned())
    }

    #[test]
    fn the_record_counts_only_when_root_made_it() {
        assert!(ok(&good()));
        let path = record_path(UID);
        let support = Path::new("/Library/Application Support").to_path_buf();
        let cases: Vec<(&str, Box<dyn Fn(&mut Fs)>)> = vec![
            ("missing", Box::new(|fs: &mut Fs| { fs.0.remove(&record_path(UID)); })),
            ("user-owned file", Box::new(|fs: &mut Fs| fs.0.get_mut(&record_path(UID)).unwrap().uid = UID)),
            ("group-writable file", Box::new(|fs: &mut Fs| fs.0.get_mut(&record_path(UID)).unwrap().mode = 0o100664)),
            ("world-writable file", Box::new(|fs: &mut Fs| fs.0.get_mut(&record_path(UID)).unwrap().mode = 0o100646)),
            ("hard link", Box::new(|fs: &mut Fs| fs.0.get_mut(&record_path(UID)).unwrap().nlink = 2)),
            ("symlink file", Box::new(|fs: &mut Fs| fs.0.get_mut(&record_path(UID)).unwrap().kind = NodeKind::Other)),
            ("oversized", Box::new(|fs: &mut Fs| fs.0.get_mut(&record_path(UID)).unwrap().len = 4096)),
            ("another uid", Box::new(|fs: &mut Fs| { fs.1.insert(record_path(UID), "{\"v\":1,\"uid\":502}".into()); })),
            ("garbage", Box::new(|fs: &mut Fs| { fs.1.insert(record_path(UID), "on".into()); })),
            ("unreadable", Box::new(|fs: &mut Fs| { fs.1.remove(&record_path(UID)); })),
        ];
        for (name, break_it) in cases {
            let mut fs = good();
            break_it(&mut fs);
            assert!(!ok(&fs), "{name}");
        }
        for dir in path.ancestors().skip(1) {
            let mut fs = good();
            fs.0.get_mut(dir).unwrap().kind = NodeKind::Other;
            assert!(!ok(&fs), "a symlink at {}", dir.display());
            let mut fs = good();
            fs.0.get_mut(dir).unwrap().uid = UID;
            assert!(!ok(&fs), "a user-owned {}", dir.display());
            let mut fs = good();
            fs.0.get_mut(dir).unwrap().mode = 0o040775;
            assert!(!ok(&fs), "a group-writable {}", dir.display());
        }
        let mut fs = good();
        fs.0.get_mut(&support).unwrap().mode = 0o040757;
        assert!(!ok(&fs), "a world-writable parent");
        assert!(!record_ok(Path::new("/Library/../tmp/on"), UID, |_| Some(ROOT_DIR), |_| None), "no .. components");
    }

    #[test]
    fn the_root_command_takes_the_uid_alone() {
        let command = root_command(UID);
        assert!(command.starts_with("/usr/bin/env -i /bin/sh -c '"), "a cleared environment");
        assert!(command.ends_with("' exp-computer-use 501"));
        assert_eq!(command.matches('\'').count(), 2, "the script is one single-quoted word");
        for line in ROOT_SCRIPT.lines() {
            for word in line.split_whitespace() {
                if word.starts_with('/') && !word.starts_with("/Library") && !word.starts_with("/dev/console") {
                    assert!(
                        ["/usr/bin/", "/bin/", "/usr/sbin/"].iter().any(|dir| word.trim_start_matches('"').starts_with(dir)),
                        "fixed system paths only: {word}"
                    );
                }
            }
        }
        assert!(!ROOT_SCRIPT.contains("$HOME") && !ROOT_SCRIPT.contains("$PATH"), "nothing from the environment");
        assert!(ROOT_SCRIPT.contains("allow delete_child") && !ROOT_SCRIPT.contains("add_file"));
        let script = prompt_script(UID);
        assert!(script.starts_with("do shell script \"/usr/bin/env -i"));
        assert!(script.contains("with administrator privileges"));
        assert!(script.contains("printf \\\"{\\\\\\\"v\\\\\\\""), "quotes and backslashes escaped for AppleScript: {script}");
    }

    /// The real `lstat`: files this test can make are never root's, so a
    /// look-alike record, a symlink to one and a path through a symlinked
    /// folder all read off; a root-owned system file is not a record
    /// either (it names no user).
    #[cfg(target_os = "macos")]
    #[test]
    fn look_alikes_on_disk_read_off() {
        use super::macos::{lstat, read};
        // Canonical (no `/var` symlink above it): what rejects is ownership.
        let dir = std::fs::canonicalize(std::env::temp_dir()).unwrap().join(format!("exp-held-switch-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let user = dir.join(UID.to_string());
        std::fs::create_dir_all(&user).unwrap();
        let fake = user.join(RECORD_FILE);
        std::fs::write(&fake, format!("{{\"v\":1,\"uid\":{UID}}}\n")).unwrap();
        assert!(!record_ok(&fake, UID, lstat, read), "a user-written look-alike");
        let link = dir.join("link");
        std::os::unix::fs::symlink(&fake, &link).unwrap();
        assert!(!record_ok(&link, UID, lstat, read), "a symlink to it");
        let through = dir.join("through");
        std::os::unix::fs::symlink(&user, &through).unwrap();
        assert!(!record_ok(&through.join(RECORD_FILE), UID, lstat, read), "a path through a symlinked folder");
        assert!(!record_ok(Path::new("/etc/hosts"), UID, lstat, read), "/etc is a symlink on macOS");
        assert!(!record_ok(Path::new("/private/etc/hosts"), UID, lstat, read), "root's file names no user");
        assert!(lstat(Path::new("/Library")).is_some_and(|node| node.kind == NodeKind::Dir && node.uid == 0));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_cancelled_prompt_is_a_no() {
        assert_eq!(prompt_outcome(true, ""), Ok(()));
        assert_eq!(prompt_outcome(false, "execution error: User canceled. (-128)"), Err(Refused::Declined));
        assert!(matches!(prompt_outcome(false, "not the user at this Mac"), Err(Refused::Failed(_))));
    }
}
