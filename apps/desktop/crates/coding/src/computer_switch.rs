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
//! - an update to a build that holds the switch asks once: a Mac that had
//!   it on has no record yet, so its first start asks for the password
//!   (nothing a server or a file says can stand in for it).
//!
//! The device pushes only the EFFECTIVE value up ([`push_value`]): a local
//! "on" nobody confirmed never reaches the server as if a person had set it.
//!
//! macOS holds the record in a root-owned folder the person may delete from
//! but not create in ([`macos`]); Exponential Desktop holds root's WITHDRAW
//! record behind the same [`HeldStore`] (`ede`: no record = on, so an
//! update leaves the switch on; the compositor's own screen question at each
//! daemon start is separate). Elsewhere nothing is held and the asked value
//! is the switch, as before.

use std::sync::atomic::Ordering;
use std::time::{Duration, SystemTime};

/// Whether this build holds the switch: macOS or Linux, built with the
/// `held-computer-switch` feature (a BUILD-TIME choice nothing at run time
/// can change; off until the per-run yes ships in the same release). Every
/// other build keeps today's switch. On Linux only Exponential Desktop holds
/// it ([`enforced`]).
pub const ENFORCED: bool = cfg!(any(target_os = "macos", target_os = "linux")) && cfg!(feature = "held-computer-switch");

/// Whether the switch is held HERE: an [`ENFORCED`] build whose machine has
/// a store that holds it (on Linux, Exponential Desktop's helper).
pub fn enforced() -> bool {
    ENFORCED && store().enforced()
}

/// The switch as it works on this device.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Switch {
    Off,
    On,
    /// Asked for, not confirmed on this machine yet ("Confirm on this Mac").
    NeedsConfirm,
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
    /// Whether this store holds the switch at all ([`NotHeld`]: no).
    fn enforced(&self) -> bool {
        true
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
pub fn state_of(enforced: bool, asked: bool, held: bool) -> Switch {
    if !asked {
        Switch::Off
    } else if !enforced || held {
        Switch::On
    } else {
        Switch::NeedsConfirm
    }
}

/// [`state_of`] before this process's first defaults reconcile
/// (`reconciled` false): nothing is on yet, so a server off still pending
/// is applied (and drops the record) before any grant reads the switch.
pub fn current_of(enforced: bool, reconciled: bool, asked: bool, held: bool) -> Switch {
    if enforced && !reconciled {
        return if asked { Switch::NeedsConfirm } else { Switch::Off };
    }
    state_of(enforced, asked, held)
}

/// The value this device pushes as its row's `computerUse` (pure): the
/// effective switch. `None` = not decidable yet (before this process's
/// first reconcile): the push waits a beat.
pub fn push_value(enforced: bool, reconciled: bool, asked: bool, held: bool) -> Option<bool> {
    match current_of(enforced, reconciled, asked, held) {
        Switch::On => Some(true),
        Switch::Off => Some(false),
        Switch::NeedsConfirm if enforced && !reconciled => None,
        Switch::NeedsConfirm => Some(false),
    }
}

// ---------------------------------------------------------------------------
// The process's view (the store, the first reconcile)
// ---------------------------------------------------------------------------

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

/// This machine's store: macOS's root-owned record; Exponential Desktop's
/// root-held withdraw where its helper is installed; elsewhere none (the
/// switch is not held there).
pub fn store() -> &'static dyn HeldStore {
    #[cfg(target_os = "macos")]
    {
        static STORE: std::sync::LazyLock<macos::AclStore> = std::sync::LazyLock::new(macos::AclStore::current);
        &*STORE
    }
    #[cfg(target_os = "linux")]
    {
        static STORE: std::sync::LazyLock<Option<ede::RootRecord>> = std::sync::LazyLock::new(ede::RootRecord::installed);
        match &*STORE {
            Some(store) => store,
            None => &NotHeld,
        }
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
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
    fn enforced(&self) -> bool {
        false
    }
}

/// The switch on this device for the asked value `asked`.
pub fn current(asked: bool) -> Switch {
    let enforced = enforced();
    let held = enforced && asked && store().held();
    current_of(enforced, reconciled(), asked, held)
}

/// THE check every grant decision makes: is Computer use on here?
pub fn effective(asked: bool) -> bool {
    current(asked) == Switch::On
}

/// The `computerUse` this device pushes for the asked value ([`push_value`]).
pub fn local_push_value(asked: bool) -> Option<bool> {
    let enforced = enforced();
    let held = enforced && asked && store().held();
    push_value(enforced, reconciled(), asked, held)
}

/// Every host's half of an off, on each look at the asked value: an off
/// drops a held record, whoever wrote the off. `held` = the store's answer
/// now. `true` = the record must be cleared.
pub fn observe_asked(asked: bool, held: bool) -> bool {
    !asked && held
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
    if !enforced() {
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
/// edge, never before this process's first reconcile, and after a no only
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
    /// `ready` = this process's first reconcile ran ([`reconciled`]).
    pub fn tick(&mut self, asked: bool, held: bool, ready: bool, clicked: bool, now: SystemTime) -> Step {
        if !asked {
            self.edge_handled = false;
            return if held { Step::Clear } else { Step::Nothing };
        }
        if state_of(true, asked, held) == Switch::On {
            self.edge_handled = false;
            return Step::Nothing;
        }
        if self.asking || !ready {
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

// eDE's store persists nothing under test.
#[cfg_attr(all(test, not(target_os = "macos")), allow(dead_code))]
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

// ---------------------------------------------------------------------------
// Exponential Desktop: root's withdraw record
// ---------------------------------------------------------------------------

/// #EXP-2805 (c) on Exponential Desktop: the person's OFF, held by root
/// (#EDE-327, `ede_protocol::screen`). The record means WITHDRAWN, so the
/// confirmation is held while there is none: an install that never switched
/// off (an update included) stays on; the compositor still asks for the
/// screen at each daemon start (#EDE-327). `clear` = `pkexec …
/// withdraw` (no password for the active session), `request_on` = `pkexec …
/// restore` (the administrator's password on the polkit prompt, every time).
/// The compositor reads the same record: a withdrawn daemon is refused there
/// whatever this process believes.
#[cfg(target_os = "linux")]
pub mod ede {
    use super::*;
    use std::path::{Path, PathBuf};
    use std::sync::Mutex;

    pub struct RootRecord {
        dir: PathBuf,
        uid: u32,
        /// A withdraw failed: the switch reads off until one succeeds (no
        /// record would otherwise read on), in memory and in the local
        /// state file ([`super::LocalState::clear_due`]).
        clear_due: Mutex<bool>,
    }

    impl RootRecord {
        /// The store, where Exponential Desktop's helper is installed.
        pub fn installed() -> Option<RootRecord> {
            Path::new(ede_protocol::screen::HELPER).exists().then(|| {
                let due = local_state_path().is_some_and(|path| load_local(&path).clear_due);
                RootRecord {
                    dir: PathBuf::from(ede_protocol::screen::DIR),
                    // SAFETY: getuid cannot fail.
                    uid: unsafe { libc::getuid() },
                    clear_due: Mutex::new(due),
                }
            })
        }

        /// A test's store over its own directory (nothing persisted).
        #[cfg(test)]
        pub fn at(dir: &Path, uid: u32) -> RootRecord {
            RootRecord { dir: dir.to_path_buf(), uid, clear_due: Mutex::new(false) }
        }

        fn due(&self) -> bool {
            *self.clear_due.lock().unwrap_or_else(|p| p.into_inner())
        }

        fn set_due(&self, due: bool) {
            let mut clear_due = self.clear_due.lock().unwrap_or_else(|p| p.into_inner());
            if *clear_due != due {
                *clear_due = due;
                #[cfg(not(test))]
                set_clear_due(due);
            }
        }

        /// [`HeldStore::clear`] with the helper's result (a test's stand-in).
        pub(crate) fn cleared(&self, outcome: Result<(), String>) -> Result<(), String> {
            self.set_due(outcome.is_err());
            outcome
        }
    }

    impl HeldStore for RootRecord {
        /// No record = held; a record, a directory that cannot be trusted
        /// (fails closed) or a withdraw still due = not.
        fn held(&self) -> bool {
            !self.due() && !ede_protocol::screen::withdrawn_in(&self.dir, self.uid).unwrap_or(true)
        }

        fn clear(&self) -> Result<(), String> {
            self.cleared(ede_protocol::screen::withdraw())
        }

        fn clear_pending(&self) -> bool {
            self.due()
        }

        fn request_on(&self) -> Result<(), Refused> {
            ede_protocol::screen::restore().map_err(|why| refused(&why))?;
            self.set_due(false);
            // A restore that returned with the record still there is no yes.
            match self.held() {
                true => Ok(()),
                false => Err(Refused::Failed("the withdraw record is still there".to_string())),
            }
        }
    }

    /// Whether this process runs inside one of Exponential Desktop's agent
    /// spaces: polkit refuses a withdraw and a restore from there.
    pub fn in_agent_space() -> bool {
        std::fs::read_to_string("/proc/self/cgroup").is_ok_and(|cgroup| in_spaces_cgroup(&cgroup))
    }

    /// A cgroup under any of the compositor's agent-space slices: a space's
    /// own (`app-exponential_p<c>-s<n>.slice`) or their parent
    /// (`app-exponential_p<c>.slice`, `ede_protocol::process::spaces_slice`).
    pub fn in_spaces_cgroup(cgroup: &str) -> bool {
        ede_protocol::process::space_in_cgroup(cgroup).is_some()
            || cgroup.lines().flat_map(|line| line.rsplit(':').next().unwrap_or(line).split('/')).any(|unit| {
                unit.strip_prefix("app-exponential_p").and_then(|rest| rest.strip_suffix(".slice")).is_some_and(|id| !id.is_empty() && id.bytes().all(|b| b.is_ascii_digit()))
            })
    }

    /// pkexec's exit 126 (the prompt dismissed: `run_helper` reads it
    /// "dismissed", before #298's last round "not authorized") is the
    /// person's no; anything else failed. Either way the switch reverts to
    /// off with the backoff. eDE 0.2.48's own dialog reports its Cancel as
    /// 127, so there it reads Failed (the VM run, 2026-12-16).
    pub fn refused(why: &str) -> Refused {
        match why.ends_with("dismissed") || why.ends_with(": not authorized") {
            true => Refused::Declined,
            false => Refused::Failed(why.to_string()),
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
        for held in [false, true] {
            assert_eq!(state_of(true, false, held), Switch::Off, "an asked off is off, from any source");
            assert_eq!(state_of(false, true, held), Switch::On, "a platform that does not hold the switch: as asked");
        }
        assert_eq!(state_of(true, true, true), Switch::On);
        assert_eq!(state_of(true, true, false), Switch::NeedsConfirm, "an update to a holding build asks once");
    }

    /// #EXP-2805 (c) review: before this process's first reconcile a record
    /// alone grants nothing (a server off may still be on its way).
    #[test]
    fn nothing_is_on_before_the_first_reconcile() {
        assert_eq!(current_of(true, false, true, true), Switch::NeedsConfirm, "a local record alone, no reconcile yet");
        assert_eq!(current_of(true, false, false, true), Switch::Off);
        assert_eq!(current_of(true, true, true, true), Switch::On);
        assert_eq!(current_of(false, false, true, false), Switch::On, "unchanged where the switch is not held");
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
        let now = SystemTime::now();
        let mut c = Controller::new();
        assert_eq!(c.tick(true, false, true, false, now), Step::Prompt);
        c.answered(&Err(Refused::Declined), now);
        let mut restarted = Controller::with_backoff(c.backoff());
        assert_eq!(restarted.tick(true, false, true, false, now), Step::Revert, "a restart does not reset the backoff");
        assert_eq!(restarted.tick(true, false, true, true, now), Step::Prompt, "the person's click still asks");
    }

    #[test]
    fn only_the_effective_switch_is_pushed() {
        assert_eq!(push_value(true, true, true, false), Some(false), "a local on nobody confirmed is pushed as off");
        assert_eq!(push_value(true, false, true, true), None, "before the first reconcile: no push of an on");
        assert_eq!(push_value(true, false, false, false), Some(false), "off is always pushed");
        assert_eq!(push_value(true, true, true, true), Some(true));
        assert_eq!(push_value(false, false, true, false), Some(true), "unchanged where the switch is not held");
    }

    #[test]
    fn an_off_drops_the_record() {
        assert!(!observe_asked(true, true), "on: nothing to drop");
        assert!(observe_asked(false, true), "off with a record: drop it");
        assert!(!observe_asked(false, false));
    }

    #[test]
    fn the_controller_asks_once_per_on_edge_and_backs_off_after_a_no() {
        let now = SystemTime::now();
        let mut c = Controller::new();
        assert_eq!(c.tick(true, false, false, false, now), Step::Nothing, "never before the first reconcile");
        assert_eq!(c.tick(true, false, true, false, now), Step::Prompt, "the update's one question");
        assert!(c.asking());
        assert_eq!(c.tick(true, false, true, false, now), Step::Nothing, "one prompt at a time");
        assert_eq!(c.answered(&Err(Refused::Declined), now), Step::Revert, "a no reverts the asked value");
        assert_eq!(c.tick(false, false, true, false, now), Step::Nothing);
        assert_eq!(c.tick(true, false, true, false, now), Step::Revert, "a new edge inside the backoff: no prompt");
        assert_eq!(c.tick(true, false, true, false, now), Step::Nothing, "and only once per edge");
        assert_eq!(c.tick(true, false, true, true, now), Step::Prompt, "the person's own click asks even in the backoff");
        assert_eq!(c.answered(&Err(Refused::Declined), now), Step::Revert);
        let later = now + BACKOFF_FIRST + Duration::from_secs(1); // past the first wait, inside the doubled one
        assert_eq!(c.tick(false, false, true, false, later), Step::Nothing);
        assert_eq!(c.tick(true, false, true, false, later), Step::Revert, "the backoff doubled");
        let much_later = later + BACKOFF_MAX;
        assert_eq!(c.tick(false, false, true, false, much_later), Step::Nothing);
        assert_eq!(c.tick(true, false, true, false, much_later), Step::Prompt);
        assert_eq!(c.answered(&Ok(()), much_later), Step::Nothing);
        assert_eq!(c.tick(true, true, true, false, much_later), Step::Nothing, "held: on");
        assert_eq!(c.tick(false, true, true, false, much_later), Step::Clear, "off drops the record");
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

    #[cfg(target_os = "linux")]
    #[test]
    fn ede_holds_the_switch_while_root_has_no_withdraw_record() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("exp-ede-switch-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let store = ede::RootRecord::at(&dir, UID);
        assert!(store.enforced());
        assert!(store.held(), "not installed: nothing was ever withdrawn, on stays on");
        std::fs::create_dir(&dir).unwrap();
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert!(store.held(), "no record for this uid");
        std::fs::write(dir.join(UID.to_string()), b"").unwrap();
        assert!(!store.held(), "withdrawn");
        std::fs::remove_file(dir.join(UID.to_string())).unwrap();
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o777)).unwrap();
        assert!(!store.held(), "a directory others may write is not trusted: withdrawn");
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert!(store.cleared(Err("withdraw: the helper is not installed".to_string())).is_err());
        assert!(store.clear_pending() && !store.held(), "a failed withdraw reads off until one succeeds");
        assert!(store.cleared(Ok(())).is_ok());
        assert!(!store.clear_pending() && store.held());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_dismissed_polkit_prompt_is_the_persons_no() {
        assert_eq!(ede::refused("restore: not authorized"), Refused::Declined);
        assert_eq!(ede::refused("restore: dismissed"), Refused::Declined);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn an_agent_space_is_told_by_its_slice() {
        assert!(ede::in_spaces_cgroup("0::/user.slice/user-1000.slice/user@1000.service/app.slice/app-exponential_p999.slice/run-u7.scope"));
        assert!(ede::in_spaces_cgroup("0::/user.slice/user-1000.slice/user@1000.service/app.slice/app-exponential_p41.slice/app-exponential_p41-s3.slice/exponential-p41-s3-2.scope"));
        assert!(!ede::in_spaces_cgroup("0::/user.slice/user-1000.slice/user@1000.service/app.slice/exponential-cli-daemon.service"));
        assert!(!ede::in_spaces_cgroup("0::/user.slice/user-1000.slice/session-2.scope"));
        assert!(matches!(ede::refused("restore: not authorized, or the helper could not run"), Refused::Failed(_)));
        assert!(matches!(ede::refused("restore: the helper is not installed"), Refused::Failed(_)));
    }
}
