//! Email over IMAP and SMTP: the inboxes of the person's accounts as one
//! list, the last [`DAYS`] days and at most [`MOST`] mails of each.
//!
//! - One thread per account talks to its server; an action only notes what
//!   is wanted (on disk, where it matters) and wakes it, so reading,
//!   and archiving work offline and are caught up with later.
//! - A mail goes out when the person says so, never later by itself: one
//!   that could not go stays as they wrote it until they send it again.
//! - A refused sign-in stops the account until the person signs in again:
//!   a wrong password is never tried over and over.
//! - A mail whose sending ended unclear is not sent again by itself
//!   ([`smtp::Unsent::Unsure`]).
//! - Removing an account takes its sign-in and every file with it. All
//!   files are written under the account's lock, so none comes back after.

pub mod imap;
pub mod read;
pub mod servers;
pub mod smtp;
pub mod tls;

use std::collections::{BTreeMap, BTreeSet};
use std::io::Write as _;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::accounts::{Account, Accounts};
use crate::keyring::{Keyring, KeyringError};
use crate::{files, Trouble};
use imap::{Fetched, Imap};
use read::{Attachment, Headers, Person, Run};
use servers::{Found, Servers};
use smtp::{Draft, Unsent};
use tls::Trust;

/// How far back the inbox is kept here.
pub const DAYS: i64 = 30;
/// The most mails of one account kept here, the newest ones.
pub const MOST: usize = 500;
/// The largest attachment that is saved.
pub const ATTACHMENT: u64 = 50 * 1024 * 1024;

const CONNECTOR: &str = "mail";
const POLL: Duration = Duration::from_secs(120);
const AGAIN: [u64; 4] = [30, 60, 120, 300];
/// Mails asked about at once.
const CHUNK: usize = 20;
/// The most answers to one such question may hold.
const HEADS: usize = 16 * 1024 * 1024;
/// New connections in one pass after the server lost the thread of one.
const RECONNECTS: usize = 4;
/// Mails in a row that could not be read before the server itself is in doubt.
const DOUBTS: usize = 3;
/// When a mail the server didn't give is asked for again: twice as long
/// each time, a day at most.
const RETRY: i64 = 600;
const RETRIES: usize = 20;
/// How often a sign-in left in the keyring is tried again by itself.
const FORGET: Duration = Duration::from_secs(300);
const NOTICES: usize = 20;
const TEXT_TYPED: usize = 1024 * 1024;
const RECIPIENTS: usize = 100;

/// A mail as it is kept: `<uid>.json`. In memory without its `runs`.
#[derive(Clone, Debug, Serialize, Deserialize)]
struct Kept {
    uid: u32,
    seen: bool,
    /// When it arrived, in seconds.
    at: i64,
    headers: Headers,
    preview: String,
    attachments: Vec<Attachment>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    runs: Vec<Run>,
    /// The text goes on at the server.
    #[serde(default)]
    cut: bool,
    /// The server gave nothing of it that made sense: there is nothing to show.
    #[serde(default)]
    unreadable: bool,
    /// The server gave only a part of it, or nothing: it is asked again.
    #[serde(default)]
    missing: bool,
}

/// What the person did that the server doesn't know yet.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
struct Pending {
    #[serde(default)]
    seen: Option<bool>,
    #[serde(default)]
    archive: bool,
}

/// `box.json`.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct Inbox {
    /// The server's UIDVALIDITY: another one and every uid means another mail.
    validity: u32,
    #[serde(default)]
    pending: BTreeMap<u32, Pending>,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
enum Stage {
    /// The account's thread is about to send it.
    Queued,
    Sending,
    /// Nobody has it. The person sends it again, or not.
    Failed,
    /// The server may have it. The person decides.
    Unsure,
    /// Sent; its copy for the Sent folder isn't there yet.
    Filing,
}

/// A mail on its way out: `out/<id>.json`.
#[derive(Clone, Debug, Serialize, Deserialize)]
struct Out {
    id: String,
    stage: Stage,
    draft: Draft,
    /// Its bytes, made once: sent again it is the same mail.
    mail: String,
    at: i64,
    /// A [`Trouble`], what the server had against it ([`smtp::Why`]), or
    /// `interrupted`: this computer ended first.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    trouble: Option<String>,
    /// The recipient the server refused.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    refused: Option<String>,
}

struct Save {
    uid: u32,
    attachment: Attachment,
    folder: PathBuf,
}

struct State {
    account: Account,
    servers: Servers,
    dir: PathBuf,
    inbox: Inbox,
    mails: BTreeMap<u32, Kept>,
    out: BTreeMap<String, Out>,
    saves: Vec<Save>,
    trouble: Option<Trouble>,
    synced: Option<i64>,
}

fn disk(e: std::io::Error) -> Trouble {
    tracing::warn!(kind = ?e.kind(), "mail: a file could not be written");
    Trouble::Disk
}

impl State {
    fn open(account: Account, dir: PathBuf) -> Result<State, Trouble> {
        let servers: Servers = serde_json::from_value(account.settings.clone()).map_err(|_| Trouble::Server)?;
        files::private_dir(&dir.join("out")).map_err(disk)?;
        let inbox: Inbox = files::read_json(&dir.join("box.json")).ok().flatten().unwrap_or_default();
        let mut state = State { account, servers, inbox, mails: BTreeMap::new(), out: BTreeMap::new(), saves: Vec::new(), trouble: None, synced: None, dir };
        for path in json_files(&state.dir) {
            let Some(uid) = path.file_stem().and_then(|s| s.to_str()).and_then(|s| s.parse::<u32>().ok()) else { continue };
            match files::read_json::<Kept>(&path) {
                Ok(Some(mut kept)) if kept.uid == uid => {
                    kept.runs.clear();
                    state.mails.insert(uid, kept);
                }
                // Not one of ours any more: it is fetched again.
                _ => drop(files::remove(&path)),
            }
        }
        for path in json_files(&state.dir.join("out")) {
            let Ok(Some(mut out)) = files::read_json::<Out>(&path) else { continue };
            if !files::is_id(&out.id) {
                continue;
            }
            match out.stage {
                // We ended in the middle of it.
                Stage::Sending => {
                    out.stage = Stage::Unsure;
                    state.put_out(out)?;
                }
                Stage::Queued => state.fail(out, "interrupted", None)?,
                _ => drop(state.out.insert(out.id.clone(), out)),
            }
        }
        Ok(state)
    }

    fn path(&self, uid: u32) -> PathBuf {
        self.dir.join(format!("{uid}.json"))
    }

    fn write_inbox(&self) -> Result<(), Trouble> {
        files::write_json(&self.dir.join("box.json"), &self.inbox).map_err(disk)
    }

    fn put(&mut self, mut kept: Kept) -> Result<(), Trouble> {
        files::write_json(&self.path(kept.uid), &kept).map_err(disk)?;
        kept.runs.clear();
        self.mails.insert(kept.uid, kept);
        Ok(())
    }

    fn drop_mail(&mut self, uid: u32) -> Result<(), Trouble> {
        files::remove(&self.path(uid)).map_err(disk)?;
        self.mails.remove(&uid);
        Ok(())
    }

    fn set_seen(&mut self, uid: u32, seen: bool) -> Result<(), Trouble> {
        if self.mails.get(&uid).is_none_or(|k| k.seen == seen) {
            return Ok(());
        }
        let Ok(Some(mut kept)) = files::read_json::<Kept>(&self.path(uid)) else { return self.drop_mail(uid) };
        kept.seen = seen;
        self.put(kept)
    }

    /// Changes what is pending for `uid`, on disk first.
    fn pend(&mut self, uid: u32, change: impl FnOnce(&mut Pending)) -> Result<(), Trouble> {
        let before = self.inbox.clone();
        let pending = self.inbox.pending.entry(uid).or_default();
        change(pending);
        if *pending == Pending::default() {
            self.inbox.pending.remove(&uid);
        }
        self.write_inbox().inspect_err(|_| self.inbox = before)
    }

    fn put_out(&mut self, out: Out) -> Result<(), Trouble> {
        files::write_json(&self.dir.join("out").join(format!("{}.json", out.id)), &out).map_err(disk)?;
        self.out.insert(out.id.clone(), out);
        Ok(())
    }

    fn fail(&mut self, mut out: Out, trouble: &str, refused: Option<String>) -> Result<(), Trouble> {
        (out.stage, out.trouble, out.refused) = (Stage::Failed, Some(trouble.into()), refused);
        self.put_out(out)
    }

    /// Nothing is about to be sent any more.
    fn fail_queued(&mut self, trouble: Trouble) -> Result<(), Trouble> {
        for out in self.out.values().filter(|o| o.stage == Stage::Queued).cloned().collect::<Vec<_>>() {
            self.fail(out, &named(trouble), None)?;
        }
        Ok(())
    }

    fn drop_out(&mut self, id: &str) -> Result<(), Trouble> {
        files::remove(&self.dir.join("out").join(format!("{id}.json"))).map_err(disk)?;
        self.out.remove(id);
        Ok(())
    }

    fn shown(&self) -> impl Iterator<Item = &Kept> {
        self.mails.values().filter(|k| !self.inbox.pending.get(&k.uid).is_some_and(|p| p.archive))
    }

    fn id(&self, uid: u32) -> String {
        format!("{}-{}-{uid}", self.account.id, self.inbox.validity)
    }

    fn stopped(&self) -> bool {
        matches!(self.trouble, Some(Trouble::Refused | Trouble::NoSignIn))
    }
}

/// A trouble as the snapshot names it.
fn named(t: impl Serialize) -> String {
    json!(t).as_str().unwrap_or_default().to_string()
}

fn json_files(dir: &Path) -> Vec<PathBuf> {
    std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "json")).collect()
}

/// One account, shared by its thread and the actions.
struct Post {
    id: String,
    /// `None` = removed. Every file of the account is written under it.
    state: Mutex<Option<State>>,
    wake: Mutex<Sender<()>>,
}

impl Post {
    fn with<T>(&self, run: impl FnOnce(&mut State) -> T) -> Option<T> {
        lock(&self.state).as_mut().map(run)
    }

    fn wake(&self) {
        let _ = lock(&self.wake).send(());
    }
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|p| p.into_inner())
}

/// The sign-in being tried: a new account, or an account's new password.
#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct Setup {
    #[serde(skip)]
    run: u64,
    address: String,
    /// The account it is for, when it is there already or just became.
    #[serde(skip_serializing_if = "Option::is_none")]
    account: Option<String>,
    /// `checking`, `failed` or `done`.
    state: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    trouble: Option<Trouble>,
    /// Which server it was: `imap` or `smtp`.
    #[serde(skip_serializing_if = "Option::is_none")]
    side: Option<&'static str>,
}

#[derive(Clone, Serialize)]
struct Notice {
    id: u64,
    account: String,
    /// `saved`, `notSaved`, `notArchived`, `notMarked`, `notFiled`.
    kind: &'static str,
    /// The file it is about.
    #[serde(skip_serializing_if = "Option::is_none")]
    file: Option<String>,
}

struct Shared {
    dir: PathBuf,
    keyring: Arc<dyn Keyring>,
    trust: Trust,
    /// `None` until started, or when the list cannot be read.
    accounts: Mutex<Option<Accounts>>,
    posts: Mutex<BTreeMap<String, Arc<Post>>>,
    setup: Mutex<Option<Setup>>,
    notices: Mutex<Vec<Notice>>,
    /// The last mails that went out, by their id in the outbox.
    sent: Mutex<Vec<String>>,
    /// Accounts that are gone and whose sign-in may still be in the keyring
    /// (`forget.json`).
    forgotten: Mutex<Vec<String>>,
    count: AtomicU64,
    changed: OnceLock<Box<dyn Fn() + Send + Sync>>,
}

impl Shared {
    fn changed(&self) {
        if let Some(changed) = self.changed.get() {
            changed();
        }
    }

    fn next(&self) -> u64 {
        self.count.fetch_add(1, Ordering::Relaxed) + 1
    }

    fn notice(&self, account: &str, kind: &'static str, file: Option<String>) {
        let id = self.next();
        let mut notices = lock(&self.notices);
        notices.push(Notice { id, account: account.into(), kind, file });
        let over = notices.len().saturating_sub(NOTICES);
        notices.drain(..over);
    }

    fn account_dir(&self, id: &str) -> PathBuf {
        self.dir.join(CONNECTOR).join(id)
    }

    fn forget_path(&self) -> PathBuf {
        self.dir.join("forget.json")
    }

    /// The account is going and its sign-in couldn't be deleted: later, then.
    fn left_behind(self: &Arc<Self>, id: &str) -> Result<(), Trouble> {
        let mut forgotten = lock(&self.forgotten);
        let first = forgotten.is_empty();
        if !forgotten.iter().any(|f| f == id) {
            let mut ids = forgotten.clone();
            ids.push(id.into());
            files::write_json(&self.forget_path(), &ids).map_err(disk)?;
            *forgotten = ids;
        }
        drop(forgotten);
        if first {
            self.keep_forgetting();
        }
        Ok(())
    }

    /// Deletes what was left behind; called whenever the keyring has just
    /// worked. True when nothing is left.
    fn forget(&self) -> bool {
        let mut forgotten = lock(&self.forgotten);
        if forgotten.is_empty() {
            return true;
        }
        let here: Vec<String> = lock(&self.accounts).as_ref().map(|a| a.of(CONNECTOR).into_iter().map(|a| a.id).collect()).unwrap_or_default();
        let before = forgotten.len();
        // Still on the list: its removal didn't go through, so it stays usable.
        forgotten.retain(|id| here.contains(id) || self.keyring.delete(id).is_err());
        if forgotten.is_empty() {
            let _ = files::remove(&self.forget_path()).map_err(disk);
        } else if forgotten.len() != before {
            let _ = files::write_json(&self.forget_path(), &*forgotten).map_err(disk);
        }
        forgotten.is_empty()
    }

    /// Without an account nothing else would ask the keyring again.
    fn keep_forgetting(self: &Arc<Self>) {
        let shared = self.clone();
        let _ = std::thread::Builder::new().name(THREADS[2].into()).spawn(move || {
            while !shared.forget() {
                std::thread::sleep(FORGET);
            }
        });
    }

    /// Starts an account's thread.
    fn take_up(self: &Arc<Self>, account: Account) -> Result<(), Trouble> {
        let id = account.id.clone();
        let state = State::open(account, self.account_dir(&id))?;
        let (wake, woken) = channel();
        let post = Arc::new(Post { id: id.clone(), state: Mutex::new(Some(state)), wake: Mutex::new(wake) });
        lock(&self.posts).insert(id, post.clone());
        let mut worker = Worker { shared: self.clone(), post, imap: None, archive: None, reconnects: 0, doubt: Vec::new(), later: Vec::new(), tried: BTreeMap::new() };
        std::thread::Builder::new().name(THREADS[0].into()).spawn(move || worker.run(&woken)).map(drop).map_err(disk)
    }
}

const THREADS: [&str; 3] = ["mail", "mail-setup", "mail-forget"];

/// A panic's own words can quote what it was working on (a slice that cuts
/// a character shows the text), and they go to the log and to whoever reads
/// error reports. Of these threads only the place is told.
fn quiet_panics() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        let others = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            if std::thread::current().name().is_some_and(|n| THREADS.contains(&n)) {
                let at = info.location().map(ToString::to_string).unwrap_or_default();
                tracing::error!(at, "mail: a panic");
            } else {
                others(info);
            }
        }));
    });
}

fn now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}

struct Worker {
    shared: Arc<Shared>,
    post: Arc<Post>,
    imap: Option<Imap>,
    archive: Option<String>,
    /// New connections left in this pass.
    reconnects: usize,
    /// Mails the server didn't give, the last ones in a row: their fault or
    /// its own? Nothing is kept of them until that is known.
    doubt: Vec<Kept>,
    /// The mails that were in doubt when a pass ended: the others go first.
    later: Vec<u32>,
    /// Mails kept with something missing: how often asked for, when next.
    tried: BTreeMap<u32, (u32, i64)>,
}

impl Worker {
    fn run(&mut self, woken: &Receiver<()>) {
        let mut failed = 0;
        loop {
            let outcome = catch_unwind(AssertUnwindSafe(|| self.pass())).unwrap_or_else(|_| {
                tracing::error!(account = self.post.id, "mail: a pass broke off");
                Err(Trouble::Server)
            });
            if outcome.is_err() {
                self.imap = None;
            }
            let known = self.post.with(|s| {
                let moved = s.trouble != outcome.err();
                s.trouble = outcome.err();
                if outcome.is_ok() {
                    s.synced = Some(now());
                }
                moved
            });
            let Some(moved) = known else { return };
            if let (Err(trouble), true) = (outcome, moved) {
                tracing::info!(account = self.post.id, ?trouble, "mail");
            }
            self.shared.changed();
            failed = if outcome.is_ok() { 0 } else { failed + 1 };
            let wait = if failed == 0 { POLL } else { Duration::from_secs(AGAIN[(failed - 1).min(AGAIN.len() - 1)]) };
            loop {
                let stopped = self.post.with(|s| s.stopped());
                let Some(stopped) = stopped else { return };
                let got = if stopped { woken.recv().map_err(|_| RecvTimeoutError::Disconnected) } else { woken.recv_timeout(wait) };
                while woken.try_recv().is_ok() {}
                match got {
                    Err(RecvTimeoutError::Disconnected) => return,
                    // Woken by something else than a new sign-in.
                    Ok(()) if self.post.with(|s| s.stopped()).unwrap_or(false) => {
                        let _ = self.post.with(|s| s.fail_queued(s.trouble.unwrap_or(Trouble::Refused)));
                        self.shared.changed();
                    }
                    _ => break,
                }
            }
            if self.post.with(|_| ()).is_none() {
                return;
            }
        }
    }

    /// Runs on the account; gone is the same as an end.
    fn with<T>(&self, run: impl FnOnce(&mut State) -> T) -> Result<T, Trouble> {
        self.post.with(run).ok_or(Trouble::Offline)
    }

    fn password(&self) -> Result<String, Trouble> {
        let password = self.shared.keyring.get(&self.post.id)?;
        self.shared.forget();
        password.ok_or(Trouble::NoSignIn)
    }

    fn pass(&mut self) -> Result<(), Trouble> {
        self.reconnects = RECONNECTS;
        let reused = self.imap.is_some();
        match self.talk() {
            // A connection kept since the last time may have ended since.
            Err(Trouble::Offline) if reused => {
                self.imap = None;
                self.talk()
            }
            other => other,
        }
    }

    fn imap(&mut self) -> Result<&mut Imap, Trouble> {
        if self.imap.is_none() {
            let servers = self.with(|s| s.servers.clone())?;
            let password = self.password()?;
            self.imap = Some(Imap::open(&self.shared.trust, &servers.imap, servers.imap_port, servers.imap_user(), &password)?);
        }
        self.imap.as_mut().ok_or(Trouble::Offline)
    }

    /// After a no or an answer that made no sense: goes on, over a new
    /// connection where the old one's talk is lost. Not without end: each of
    /// them is a sign-in.
    fn mend(&mut self, trouble: Trouble) -> Result<(), Trouble> {
        if self.imap.as_ref().is_some_and(|i| i.settled) {
            return Ok(());
        }
        self.imap = None;
        self.reconnects = self.reconnects.checked_sub(1).ok_or(trouble)?;
        let validity = self.imap()?.select_inbox()?;
        if self.with(|s| s.inbox.validity)? != validity {
            return Err(Trouble::Server);
        }
        Ok(())
    }

    fn talk(&mut self) -> Result<(), Trouble> {
        self.send()?;
        let validity = self.imap()?.select_inbox()?;
        let other = self.with(|s| -> Result<bool, Trouble> {
            let other = s.inbox.validity != validity;
            if other {
                for uid in s.mails.keys().copied().collect::<Vec<_>>() {
                    s.drop_mail(uid)?;
                }
                s.saves.clear();
                s.inbox = Inbox { validity, pending: BTreeMap::new() };
                s.write_inbox()?;
            }
            Ok(other)
        })??;
        if other {
            self.doubt.clear();
            self.later.clear();
            self.tried.clear();
        }
        self.wishes()?;
        self.sync()
    }

    /// What the person asked for, sending aside.
    fn wishes(&mut self) -> Result<(), Trouble> {
        self.settle()?;
        self.save()?;
        self.file_sent()
    }

    /// One wish the server answered with a no: it is told, dropped, and the
    /// rest goes on.
    fn give_up(&mut self, kind: &'static str, file: Option<String>) -> Result<(), Trouble> {
        self.shared.notice(&self.post.id, kind, file);
        self.mend(Trouble::Server)
    }

    fn settle(&mut self) -> Result<(), Trouble> {
        for (uid, wish) in self.with(|s| s.inbox.pending.clone())? {
            if let Some(seen) = wish.seen.filter(|_| !wish.archive || wish.seen == Some(true)) {
                let done = self.imap()?.mark_seen(uid, seen);
                if done == Err(Trouble::Offline) {
                    return done;
                }
                // Unless the person changed it meanwhile.
                self.with(|s| s.pend(uid, |p| if p.seen == Some(seen) { p.seen = None }))??;
                if done.is_err() {
                    self.give_up("notMarked", None)?;
                }
            }
            if wish.archive {
                let done = self.to_archive(uid);
                if done == Err(Trouble::Offline) {
                    return done;
                }
                self.with(|s| {
                    s.inbox.pending.remove(&uid);
                    if done.is_ok() {
                        s.drop_mail(uid)?;
                    }
                    s.write_inbox()
                })??;
                if done.is_err() {
                    self.archive = None;
                    self.give_up("notArchived", None)?;
                }
            }
        }
        Ok(())
    }

    fn to_archive(&mut self, uid: u32) -> Result<(), Trouble> {
        if self.archive.is_none() {
            let imap = self.imap()?;
            let folders = imap.folders()?;
            self.archive = Some(match imap::archive_of(&folders) {
                Some(folder) => folder.name.clone(),
                None => {
                    imap.create("Archive")?;
                    "Archive".into()
                }
            });
        }
        let folder = self.archive.clone().unwrap_or_default();
        self.imap()?.move_to(uid, &folder)
    }

    fn save(&mut self) -> Result<(), Trouble> {
        while let Some((uid, attachment, folder)) = self.with(|s| s.saves.first().map(|w| (w.uid, w.attachment.clone(), w.folder.clone())))? {
            const MOST: usize = (ATTACHMENT as usize) / 2 * 3;
            let raw = self.imap()?.part(uid, &attachment.section, MOST);
            if raw.as_ref().err() == Some(&Trouble::Offline) {
                return Err(Trouble::Offline);
            }
            self.with(|s| if !s.saves.is_empty() { drop(s.saves.remove(0)) })?;
            let whole = raw.as_ref().is_ok_and(|raw| raw.len() < MOST && (!raw.is_empty() || attachment.size == 0));
            let saved = raw.as_ref().ok().filter(|_| whole).and_then(|raw| {
                let (mut file, path) = files::create_beside(&folder, &attachment.name).map_err(disk).ok()?;
                match file.write_all(&read::decode(raw, &attachment.encoding)).and_then(|()| file.sync_data()) {
                    Ok(()) => Some(path),
                    Err(e) => {
                        disk(e);
                        let _ = files::remove(&path);
                        None
                    }
                }
            });
            match saved {
                Some(path) => self.shared.notice(&self.post.id, "saved", Some(path.to_string_lossy().into_owned())),
                None if raw.is_err() => self.give_up("notSaved", Some(attachment.name))?,
                None => self.shared.notice(&self.post.id, "notSaved", Some(attachment.name)),
            }
            self.shared.changed();
        }
        Ok(())
    }

    fn staged(&self, stage: Stage) -> Result<Vec<Out>, Trouble> {
        self.with(|s| {
            let mut all: Vec<Out> = s.out.values().filter(|o| o.stage == stage).cloned().collect();
            all.sort_by_key(|o| o.at);
            all
        })
    }

    fn send(&mut self) -> Result<(), Trouble> {
        for mut out in self.staged(Stage::Queued)? {
            let password = match self.password() {
                Ok(password) => password,
                Err(trouble) => {
                    self.with(|s| s.fail_queued(trouble))??;
                    return Err(trouble);
                }
            };
            // Taken back meanwhile, or the disk is full: then it stays here.
            out.stage = Stage::Sending;
            let taken = self.with(|s| if s.out.get(&out.id).is_some_and(|o| o.stage == Stage::Queued) { s.put_out(out.clone()).map(|()| true) } else { Ok(false) })??;
            if !taken {
                continue;
            }
            self.shared.changed();
            let (servers, from) = self.with(|s| (s.servers.clone(), s.account.address.clone()))?;
            let sent = smtp::send(&self.shared.trust, &servers, &password, &from, &out.draft, out.mail.as_bytes());
            if sent.is_ok() {
                let mut all = lock(&self.shared.sent);
                all.push(out.id.clone());
                let over = all.len().saturating_sub(NOTICES);
                all.drain(..over);
            }
            self.with(|s| match sent {
                Ok(()) if servers.keeps_sent => s.drop_out(&out.id),
                Ok(()) => {
                    out.stage = Stage::Filing;
                    s.put_out(out)
                }
                Err(Unsent::Not(trouble)) => s.fail(out, &named(trouble), None),
                Err(Unsent::Refused(why, who)) => s.fail(out, &named(why), who),
                Err(Unsent::Unsure) => {
                    out.stage = Stage::Unsure;
                    s.put_out(out)
                }
            })??;
            self.shared.changed();
        }
        Ok(())
    }

    fn file_sent(&mut self) -> Result<(), Trouble> {
        let all = self.staged(Stage::Filing)?;
        if all.is_empty() {
            return Ok(());
        }
        let folders = self.imap()?.folders()?;
        for out in all {
            let filed = match imap::sent_of(&folders) {
                Some(sent) => self.imap()?.append(&sent.name, out.mail.as_bytes()),
                None => Ok(()),
            };
            if filed == Err(Trouble::Offline) {
                return filed;
            }
            self.with(|s| s.drop_out(&out.id))??;
            if filed.is_err() {
                self.give_up("notFiled", None)?;
            }
        }
        Ok(())
    }

    fn sync(&mut self) -> Result<(), Trouble> {
        let day = read::search_day(now() - DAYS * 86_400);
        let mut there = self.imap()?.since(&day)?;
        there.sort_unstable_by(|a, b| b.cmp(a));
        there.dedup();
        there.truncate(MOST);
        let set: BTreeSet<u32> = there.iter().copied().collect();
        let (known, missing) = self.with(|s| -> Result<(Vec<u32>, Vec<u32>), Trouble> {
            for uid in s.mails.keys().copied().filter(|u| !set.contains(u)).collect::<Vec<_>>() {
                s.drop_mail(uid)?;
            }
            let before = s.inbox.pending.len();
            s.inbox.pending.retain(|uid, _| set.contains(uid));
            if s.inbox.pending.len() != before {
                s.write_inbox()?;
            }
            Ok((s.mails.keys().copied().collect(), s.mails.values().filter(|k| k.missing).map(|k| k.uid).collect()))
        })??;
        for mail in self.imap()?.fetch(&known, "UID FLAGS", HEADS)? {
            self.with(|s| if s.inbox.pending.get(&mail.uid).is_some_and(|p| p.seen.is_some()) { Ok(()) } else { s.set_seen(mail.uid, mail.flag("\\Seen")) })??;
        }
        self.shared.changed();
        // In doubt when the last pass ended: this time the others go first.
        let doubted: Vec<u32> = self.doubt.drain(..).map(|k| k.uid).collect();
        self.later.retain(|u| !doubted.contains(u));
        self.later.extend(doubted);
        let (later, mut new): (Vec<u32>, Vec<u32>) = there.into_iter().filter(|u| !known.contains(u)).partition(|u| self.later.contains(u));
        self.later.retain(|u| later.contains(u));
        while !new.is_empty() {
            let chunk: Vec<u32> = new.drain(..CHUNK.min(new.len())).collect();
            self.take(&chunk)?;
            self.between()?;
        }
        for uid in self.later.clone() {
            self.take(&[uid])?;
            self.between()?;
        }
        self.decide()?;
        self.later.clear();
        self.tried.retain(|uid, _| missing.contains(uid) || !known.contains(uid));
        let due: Vec<u32> = missing.into_iter().filter(|u| self.tried.get(u).is_none_or(|(_, next)| *next <= now())).take(RETRIES).collect();
        for uid in due {
            self.take_again(uid)?;
            self.between()?;
        }
        Ok(())
    }

    /// What the person does while a long list comes in is not last in line.
    fn between(&mut self) -> Result<(), Trouble> {
        self.shared.changed();
        self.send()?;
        self.wishes()
    }

    fn heads(&mut self, uids: &[u32]) -> Result<Vec<Fetched>, Trouble> {
        self.imap()?.fetch(uids, &format!("UID FLAGS INTERNALDATE BODYSTRUCTURE BODY.PEEK[HEADER.FIELDS ({})]", read::FIELDS), HEADS)
    }

    /// The mail of `head` with its text, and what was in the way of that.
    fn with_text(&mut self, head: Option<&Fetched>, uid: u32) -> Result<(Kept, Option<Trouble>), Trouble> {
        let Some((mut mail, part)) = head.and_then(|h| catch_unwind(|| kept(h)).ok()) else {
            let blank = Kept { uid, seen: true, at: now(), headers: Headers::default(), preview: String::new(), attachments: Vec::new(), runs: Vec::new(), cut: false, unreadable: true, missing: true };
            return Ok((blank, None));
        };
        let Some(part) = part else { return Ok((mail, None)) };
        match self.imap()?.part(uid, &part.section, read::TEXT) {
            Ok(raw) => {
                mail.cut = raw.len() >= read::TEXT;
                mail.runs = catch_unwind(|| read::text(&raw, &part)).unwrap_or_default();
                mail.preview = read::preview(&mail.runs);
                Ok((mail, None))
            }
            Err(t @ (Trouble::Server | Trouble::Offline)) => {
                (mail.cut, mail.missing) = (true, true);
                Ok((mail, Some(t)))
            }
            Err(t) => Err(t),
        }
    }

    fn keep_mail(&self, mut mail: Kept) -> Result<(), Trouble> {
        self.with(|s| {
            if let Some(seen) = s.inbox.pending.get(&mail.uid).and_then(|p| p.seen) {
                mail.seen = seen;
            }
            s.put(mail)
        })?
    }

    /// Fetches new mails. One the server doesn't give is in doubt until
    /// another one comes after it ([`Worker::decide`]).
    fn take(&mut self, uids: &[u32]) -> Result<(), Trouble> {
        let heads = match self.heads(uids) {
            Err(t @ (Trouble::Server | Trouble::Offline)) if uids.len() > 1 => {
                // One by one, to find the mail it was about.
                self.mend(t)?;
                return uids.iter().try_for_each(|uid| self.take(&[*uid]));
            }
            Err(t @ (Trouble::Server | Trouble::Offline)) => {
                let (blank, _) = self.with_text(None, uids[0])?;
                self.doubt.push(blank);
                self.mend(t)?;
                return if self.doubt.len() >= DOUBTS { self.decide() } else { Ok(()) };
            }
            other => other?,
        };
        for &uid in uids {
            let (mail, trouble) = self.with_text(heads.iter().find(|h| h.uid == uid), uid)?;
            if !mail.missing {
                self.keep_mail(mail)?;
                self.blame()?;
                continue;
            }
            self.doubt.push(mail);
            if let Some(trouble) = trouble {
                self.mend(trouble)?;
            }
            if self.doubt.len() >= DOUBTS {
                self.decide()?;
            }
        }
        Ok(())
    }

    /// The mails in doubt, or the server? A mail that came before says: if it
    /// doesn't come now, it is the server, and the account waits. Nothing is
    /// lost then.
    fn decide(&mut self) -> Result<(), Trouble> {
        if self.doubt.is_empty() {
            return Ok(());
        }
        let proof = self.with(|s| s.mails.values().filter(|k| !k.missing).max_by_key(|k| (!k.preview.is_empty(), k.uid)).map(|k| k.uid))?.ok_or(Trouble::Server)?;
        let heads = self.heads(&[proof])?;
        match self.with_text(heads.iter().find(|h| h.uid == proof), proof)? {
            (mail, _) if mail.missing => Err(Trouble::Server),
            _ => self.blame(),
        }
    }

    /// It was the mails: they are kept as far as they came, so that they hold
    /// up no other, and asked for again later.
    fn blame(&mut self) -> Result<(), Trouble> {
        for mail in std::mem::take(&mut self.doubt) {
            self.tried.insert(mail.uid, (1, now() + RETRY));
            self.keep_mail(mail)?;
        }
        Ok(())
    }

    /// A mail that is here with something missing.
    fn take_again(&mut self, uid: u32) -> Result<(), Trouble> {
        let (times, _) = self.tried.get(&uid).copied().unwrap_or_default();
        self.tried.insert(uid, (times + 1, now() + (RETRY << times.min(8)).min(86_400)));
        let heads = match self.heads(&[uid]) {
            Err(t @ (Trouble::Server | Trouble::Offline)) => return self.mend(t),
            other => other?,
        };
        let (mail, trouble) = self.with_text(heads.iter().find(|h| h.uid == uid), uid)?;
        if !mail.missing {
            self.tried.remove(&uid);
        }
        if !mail.unreadable {
            self.keep_mail(mail)?;
        }
        trouble.map_or(Ok(()), |t| self.mend(t))
    }
}

fn kept(head: &Fetched) -> (Kept, Option<read::TextPart>) {
    let headers = read::headers(head.body().unwrap_or_default());
    let (part, attachments) = head.get("BODYSTRUCTURE").map(read::structure).unwrap_or_default();
    let at = head.get("INTERNALDATE").and_then(imap::Value::text).and_then(|d| read::internal_date(&d)).unwrap_or(headers.date);
    (Kept { uid: head.uid, seen: head.flag("\\Seen"), at, headers, preview: String::new(), attachments, runs: Vec::new(), cut: false, unreadable: false, missing: false }, part)
}

/// The mail connector.
pub struct Mail {
    shared: Arc<Shared>,
    /// One [`Mail::send`] at a time: it alone may hold two accounts' locks.
    sending: Mutex<()>,
}

/// What an action that could not write says.
fn told(t: Trouble) -> String {
    match t {
        Trouble::KeyringLocked => "The keyring is locked.",
        Trouble::NoKeyring => "There is no keyring.",
        _ => "It couldn't be saved on this computer.",
    }
    .into()
}

const GONE: &str = "This mail isn't here any more.";
const NO_ACCOUNT: &str = "This account isn't here any more.";

fn arg<'a>(args: &'a Value, name: &str) -> Result<&'a str, String> {
    args[name].as_str().ok_or_else(|| format!("{name} is not a text"))
}

impl Mail {
    /// Does nothing until [`Mail::start`].
    pub fn new(dir: PathBuf, keyring: Arc<dyn Keyring>, trust: Trust) -> Self {
        Mail {
            shared: Arc::new(Shared {
                dir,
                keyring,
                trust,
                accounts: Mutex::new(None),
                posts: Mutex::new(BTreeMap::new()),
                setup: Mutex::new(None),
                notices: Mutex::new(Vec::new()),
                sent: Mutex::new(Vec::new()),
                forgotten: Mutex::new(Vec::new()),
                count: AtomicU64::new(0),
                changed: OnceLock::new(),
            }),
            sending: Mutex::new(()),
        }
    }

    /// Takes up every account; `changed` is told when a snapshot moved.
    pub fn start(&self, changed: Box<dyn Fn() + Send + Sync>) {
        let shared = &self.shared;
        if shared.changed.set(changed).is_err() {
            return;
        }
        quiet_panics();
        let accounts = match Accounts::open(&shared.dir) {
            Ok(accounts) => accounts,
            Err(e) => {
                // Left as it is: written over, every account would be lost.
                tracing::error!(kind = ?e.kind(), "mail: the accounts can't be read");
                return;
            }
        };
        let all = accounts.of(CONNECTOR);
        *lock(&shared.accounts) = Some(accounts);
        for account in all {
            let id = account.id.clone();
            if let Err(trouble) = shared.take_up(account) {
                tracing::error!(account = id, ?trouble, "mail: an account can't be opened");
            }
        }
        let left = files::read_json::<Vec<String>>(&shared.forget_path()).ok().flatten().unwrap_or_default();
        if !left.is_empty() {
            *lock(&shared.forgotten) = left;
            shared.keep_forgetting();
        }
    }

    fn post(&self, id: &str) -> Result<Arc<Post>, String> {
        lock(&self.shared.posts).get(id).cloned().ok_or_else(|| NO_ACCOUNT.into())
    }

    /// Runs on the account and mail `args.mail` names, if it is shown.
    fn on_mail<T>(&self, args: &Value, run: impl FnOnce(&mut State, u32) -> Result<T, String>) -> Result<(Arc<Post>, T), String> {
        let mut parts = arg(args, "mail")?.split('-');
        let (Some(account), Some(validity), Some(uid), None) = (parts.next(), parts.next(), parts.next(), parts.next()) else { return Err(GONE.into()) };
        let (Ok(validity), Ok(uid)) = (validity.parse::<u32>(), uid.parse::<u32>()) else { return Err(GONE.into()) };
        let post = self.post(account)?;
        let out = post.with(|s| if s.inbox.validity == validity && s.shown().any(|k| k.uid == uid) { run(s, uid) } else { Err(GONE.into()) }).ok_or(NO_ACCOUNT)??;
        Ok((post, out))
    }

    pub fn snapshot(&self) -> Value {
        if lock(&self.shared.accounts).is_none() {
            return json!({"available": false, "reason": "The accounts can't be read."});
        }
        let posts: Vec<Arc<Post>> = lock(&self.shared.posts).values().cloned().collect();
        let (mut accounts, mut mails, mut outs) = (Vec::new(), Vec::new(), Vec::new());
        let mut unread = 0;
        for post in &posts {
            post.with(|s| {
                let mine = s.shown().filter(|k| !k.seen).count();
                unread += mine;
                accounts.push(json!({"id": s.account.id, "address": s.account.address, "name": s.account.name, "trouble": s.trouble, "synced": s.synced, "unread": mine}));
                for k in s.shown() {
                    mails.push((k.at, k.uid, json!({
                        "id": s.id(k.uid), "account": s.account.id, "from": k.headers.from, "subject": k.headers.subject, "preview": k.preview,
                        "at": k.at, "seen": k.seen, "attachments": k.attachments.len(), "unreadable": k.unreadable,
                    })));
                }
                for o in s.out.values().filter(|o| o.stage != Stage::Filing) {
                    outs.push((o.at, json!({"id": o.id, "account": s.account.id, "to": o.draft.to, "subject": o.draft.subject, "state": o.stage, "trouble": o.trouble, "refused": o.refused, "at": o.at})));
                }
            });
        }
        accounts.sort_by(|a, b| a["address"].as_str().cmp(&b["address"].as_str()));
        mails.sort_by(|a, b| (b.0, b.1).cmp(&(a.0, a.1)));
        outs.sort_by_key(|o| o.0);
        json!({
            "available": true,
            "accounts": accounts,
            "mails": mails.into_iter().map(|m| m.2).collect::<Vec<_>>(),
            "unread": unread,
            "outbox": outs.into_iter().map(|o| o.1).collect::<Vec<_>>(),
            "setup": *lock(&self.shared.setup),
            "notices": *lock(&self.shared.notices),
            "sent": *lock(&self.shared.sent),
        })
    }

    pub fn call(&self, action: &str, args: &Value) -> Result<Value, String> {
        let out = match action {
            "find" => self.find(args),
            "add" => self.add(args),
            "sign_in" => self.sign_in(args),
            "cancel" => {
                *lock(&self.shared.setup) = None;
                Ok(Value::Null)
            }
            "remove" => self.remove(args),
            "open" => self.open(args),
            "mark" => {
                let seen = args["seen"].as_bool().ok_or("seen is not true or false")?;
                let (post, ()) = self.on_mail(args, |s, uid| s.pend(uid, |p| p.seen = Some(seen)).and_then(|()| s.set_seen(uid, seen)).map_err(told))?;
                post.wake();
                Ok(Value::Null)
            }
            "archive" => {
                let (post, ()) = self.on_mail(args, |s, uid| s.pend(uid, |p| p.archive = true).map_err(told))?;
                post.wake();
                Ok(Value::Null)
            }
            "save_attachment" => self.save_attachment(args),
            "send" => self.send(args),
            "open_out" => self.on_out(args, |_, out| Ok(json!({"draft": out.draft}))).map(|(_, v)| v),
            "send_again" => {
                let (post, ()) = self.on_out(args, |s, mut out| {
                    if !matches!(out.stage, Stage::Failed | Stage::Unsure) {
                        return Err("This mail is on its way.".into());
                    }
                    (out.stage, out.trouble, out.refused) = (Stage::Queued, None, None);
                    s.put_out(out).map_err(told)
                })?;
                post.wake();
                Ok(Value::Null)
            }
            "discard" => self.on_out(args, |s, out| if matches!(out.stage, Stage::Sending | Stage::Filing) { Err("This mail is on its way.".into()) } else { s.drop_out(&out.id).map_err(told) }).map(|_| Value::Null),
            "check" => {
                lock(&self.shared.posts).values().for_each(|p| p.wake());
                Ok(Value::Null)
            }
            "dismiss" => {
                lock(&self.shared.notices).retain(|n| Some(n.id) != args["notice"].as_u64());
                Ok(Value::Null)
            }
            _ => Err(format!("no action {action}")),
        };
        self.shared.changed();
        out
    }

    fn find(&self, args: &Value) -> Result<Value, String> {
        Ok(servers::find(arg(args, "address")?).map_or(json!({"kind": "notAnAddress"}), |f| json!(f)))
    }

    fn add(&self, args: &Value) -> Result<Value, String> {
        let typed = arg(args, "address")?;
        let (address, _) = servers::address(typed).ok_or("This isn't an email address.")?;
        let mut password = arg(args, "password")?.to_string();
        let servers = match (args.get("servers").filter(|s| !s.is_null()), servers::find(typed)) {
            (Some(own), _) => serde_json::from_value(own.clone()).map_err(|_| "The servers are not complete.")?,
            (None, Some(Found::AppPassword { servers, .. })) => {
                // Shown in groups, and meant without the spaces.
                password.retain(|c| !c.is_whitespace());
                servers
            }
            (None, Some(Found::Password { servers })) => servers,
            // The password would go to whoever has the domain, a mistyped one
            // too: the person sees the servers first.
            (None, Some(Found::Guess { .. })) => return Err("The servers are not complete.".into()),
            (None, Some(Found::Unsupported { provider })) => return Err(format!("{provider} isn't supported yet.")),
            (None, None) => return Err("This isn't an email address.".into()),
        };
        if !servers::host_ok(&servers.imap) || !servers::host_ok(&servers.smtp) || servers.user.is_empty() || servers.imap_port == 0 || servers.smtp_port == 0 {
            return Err("The servers are not complete.".into());
        }
        let here = |accounts: &Option<Accounts>| accounts.as_ref().map(|a| a.of(CONNECTOR).iter().any(|a| a.address.eq_ignore_ascii_case(&address)));
        match here(&lock(&self.shared.accounts)) {
            Some(false) => {}
            Some(true) => return Err("This account is already here.".into()),
            None => return Err("The accounts can't be read.".into()),
        }
        let id = files::random_id().map_err(|e| told(disk(e)))?;
        let account = Account { id, connector: CONNECTOR.into(), address, name: args["name"].as_str().unwrap_or_default().trim().to_string(), settings: json!(servers) };
        self.try_sign_in(account, servers, password, true)
    }

    fn sign_in(&self, args: &Value) -> Result<Value, String> {
        let (account, servers) = self.post(arg(args, "account")?)?.with(|s| (s.account.clone(), s.servers.clone())).ok_or(NO_ACCOUNT)?;
        let mut password = arg(args, "password")?.to_string();
        if matches!(servers::find(&account.address), Some(Found::AppPassword { .. })) {
            password.retain(|c| !c.is_whitespace());
        }
        self.try_sign_in(account, servers, password, false)
    }

    /// Tries both servers on a thread of its own; only a sign-in that works
    /// is kept. A newer one, or a cancel, makes it count for nothing.
    fn try_sign_in(&self, mut account: Account, mut servers: Servers, password: String, new: bool) -> Result<Value, String> {
        if password.is_empty() || password.len() > 1000 || password.contains(['\r', '\n', '\0']) {
            return Err("This isn't a password.".into());
        }
        let shared = self.shared.clone();
        let run = shared.next();
        *lock(&shared.setup) = Some(Setup { run, address: account.address.clone(), account: (!new).then(|| account.id.clone()), state: "checking", trouble: None, side: None });
        let spawned = std::thread::Builder::new().name(THREADS[1].into()).spawn(move || {
            let tried = catch_unwind(AssertUnwindSafe(|| {
                let open = |servers: &Servers| Imap::open(&shared.trust, &servers.imap, servers.imap_port, servers.imap_user(), &password).map(Imap::bye);
                let mut inbox = open(&servers);
                if new && inbox == Err(Trouble::Refused) && servers.imap_user.take().is_some() {
                    inbox = open(&servers);
                    account.settings = json!(servers);
                }
                inbox.map_err(|t| (t, Some("imap")))?;
                smtp::check(&shared.trust, &servers, &password).map_err(|t| (t, Some("smtp")))
            }))
            .unwrap_or(Err((Trouble::Server, None)));
            let id = account.id.clone();
            // From here on a cancel waits until it is through.
            let mut setup = lock(&shared.setup);
            let Some(mine) = setup.as_mut().filter(|s| s.run == run) else { return };
            let done = tried.and_then(|()| keep(&shared, account, &password, new).map_err(|t| (t, None)));
            match done {
                Ok(()) => (mine.state, mine.account) = ("done", Some(id)),
                Err((trouble, side)) => {
                    tracing::info!(?trouble, ?side, "mail: a sign-in failed");
                    (mine.state, mine.trouble, mine.side) = ("failed", Some(trouble), side);
                }
            }
            drop(setup);
            shared.changed();
        });
        spawned.map(|_| Value::Null).map_err(|e| told(disk(e)))
    }

    fn remove(&self, args: &Value) -> Result<Value, String> {
        let id = arg(args, "account")?;
        let post = self.post(id)?;
        // Under the lock: nothing writes a file of it or its sign-in from
        // here on (a new password may be being tried).
        let mut state = lock(&post.state);
        // The sign-in first: what stays behind must never be that.
        match self.shared.keyring.delete(id) {
            Ok(()) => {}
            Err(KeyringError::Locked) => return Err("The keyring is locked. Unlock it, then remove the account.".into()),
            Err(KeyringError::Missing) => self.shared.left_behind(id).map_err(told)?,
        }
        if let Some(accounts) = lock(&self.shared.accounts).as_mut() {
            accounts.remove(id).map_err(|e| told(disk(e)))?;
        }
        *state = None;
        lock(&self.shared.posts).remove(id);
        let gone = files::remove_dir(&self.shared.account_dir(id));
        drop(state);
        post.wake();
        lock(&self.shared.setup).take_if(|s| s.account.as_deref() == Some(id));
        lock(&self.shared.notices).retain(|n| n.account != id);
        gone.map(|()| Value::Null).map_err(|e| {
            disk(e);
            "The account is removed, but some of its mail couldn't be deleted from this computer.".into()
        })
    }

    fn open(&self, args: &Value) -> Result<Value, String> {
        let (post, mail) = self.on_mail(args, |s, uid| {
            let kept = files::read_json::<Kept>(&s.path(uid)).ok().flatten().ok_or(GONE)?;
            if !kept.seen {
                s.pend(uid, |p| p.seen = Some(true)).and_then(|()| s.set_seen(uid, true)).map_err(told)?;
            }
            let h = &kept.headers;
            let files: Vec<Value> = kept.attachments.iter().map(|a| json!({"name": a.name, "mime": a.mime, "size": a.size})).collect();
            Ok(json!({
                "id": s.id(uid), "account": s.account.id, "from": h.from, "replyTo": h.reply_to, "to": h.to, "cc": h.cc, "subject": h.subject, "at": kept.at,
                "text": kept.runs, "cut": kept.cut, "unreadable": kept.unreadable, "attachments": files,
            }))
        })?;
        post.wake();
        Ok(mail)
    }

    fn save_attachment(&self, args: &Value) -> Result<Value, String> {
        let folder = PathBuf::from(arg(args, "folder")?);
        if !folder.is_absolute() || !folder.is_dir() {
            return Err("This folder isn't there.".into());
        }
        let index = args["attachment"].as_u64().ok_or("attachment is not a number")? as usize;
        let (post, ()) = self.on_mail(args, |s, uid| {
            let attachment = s.mails.get(&uid).and_then(|k| k.attachments.get(index)).cloned().ok_or(GONE)?;
            if attachment.size > ATTACHMENT {
                return Err("This attachment is larger than 50 MB.".into());
            }
            s.saves.push(Save { uid, attachment, folder });
            Ok(())
        })?;
        post.wake();
        Ok(Value::Null)
    }

    fn send(&self, args: &Value) -> Result<Value, String> {
        let list = |name: &str| -> Result<Vec<String>, String> {
            match &args[name] {
                Value::Null => Ok(Vec::new()),
                Value::Array(all) => all.iter().map(|a| a.as_str().map(|a| a.trim().to_string()).ok_or_else(|| format!("{name} is not a list of addresses"))).collect(),
                _ => Err(format!("{name} is not a list of addresses")),
            }
        };
        let mut draft = Draft { to: list("to")?, cc: list("cc")?, subject: args["subject"].as_str().unwrap_or_default().into(), text: arg(args, "text")?.into(), ..Draft::default() };
        if draft.to.is_empty() {
            return Err("Who is it for?".into());
        }
        if draft.to.len() + draft.cc.len() > RECIPIENTS {
            return Err(format!("A mail goes to at most {RECIPIENTS} people."));
        }
        if draft.text.len() > TEXT_TYPED || draft.subject.len() > 2000 {
            return Err("This mail is too long.".into());
        }
        if let Some(wrong) = smtp::wrong_address(&draft) {
            return Err(format!("{wrong} isn't an email address."));
        }
        if args.get("mail").is_some_and(|m| !m.is_null()) {
            let (_, ids) = self.on_mail(args, |s, uid| Ok(s.mails.get(&uid).map(|k| (k.headers.message_id.clone(), k.headers.references.clone())).unwrap_or_default()))?;
            (draft.in_reply_to, draft.references) = ids;
        }
        let post = self.post(arg(args, "account")?)?;
        let id = files::random_id().map_err(|e| told(disk(e)))?;
        let _one = lock(&self.sending);
        // The mail this one replaces may be another account's: the person
        // changed who it is from.
        let old = args["out"].as_str().unwrap_or_default();
        let posts: Vec<Arc<Post>> = lock(&self.shared.posts).values().filter(|p| p.id != post.id).cloned().collect();
        let elsewhere = posts.iter().find(|p| p.with(|s| s.out.contains_key(old)).unwrap_or(false));
        let mut elsewhere = elsewhere.map(|p| lock(&p.state));
        post.with(|s| {
            let elsewhere = elsewhere.as_mut().and_then(|o| o.as_mut());
            let before = elsewhere.as_ref().map_or(&s.out, |o| &o.out).get(old);
            if before.is_some_and(|o| !matches!(o.stage, Stage::Failed | Stage::Unsure)) {
                return Err("This mail is on its way.".to_string());
            }
            if let Some(o) = before.filter(|_| draft.in_reply_to.is_empty()) {
                // It stays the answer it was.
                (draft.in_reply_to, draft.references) = (o.draft.in_reply_to.clone(), o.draft.references.clone());
            }
            let replaces = before.is_some();
            let from = Person { name: s.account.name.clone(), address: s.account.address.clone() };
            let mail = smtp::compose(&from, &draft, SystemTime::now()).and_then(|m| String::from_utf8(m).ok()).ok_or("This mail can't be written.")?;
            s.put_out(Out { id: id.clone(), stage: Stage::Queued, draft, mail, at: now(), trouble: None, refused: None }).map_err(told)?;
            if replaces { elsewhere.unwrap_or(s).drop_out(old).map_err(told) } else { Ok(()) }
        })
        .ok_or(NO_ACCOUNT)??;
        post.wake();
        Ok(json!({"id": id}))
    }

    fn on_out<T>(&self, args: &Value, run: impl FnOnce(&mut State, Out) -> Result<T, String>) -> Result<(Arc<Post>, T), String> {
        let id = arg(args, "out")?;
        let posts: Vec<Arc<Post>> = lock(&self.shared.posts).values().cloned().collect();
        let post = posts.into_iter().find(|p| p.with(|s| s.out.contains_key(id)).unwrap_or(false)).ok_or(GONE)?;
        let out = post.with(|s| s.out.get(id).cloned().ok_or(GONE.to_string()).and_then(|o| run(s, o))).ok_or(NO_ACCOUNT)??;
        Ok((post, out))
    }
}

/// Keeps a sign-in that works, and a new account with it.
fn keep(shared: &Arc<Shared>, account: Account, password: &str, new: bool) -> Result<(), Trouble> {
    let id = account.id.clone();
    if !new {
        let post = lock(&shared.posts).get(&id).cloned().ok_or(Trouble::NoSignIn)?;
        // Under the account's lock: a removal meanwhile leaves nothing behind.
        post.with(|s| {
            shared.keyring.set(&id, &label(&account), password)?;
            s.trouble = None;
            Ok::<_, Trouble>(())
        })
        .ok_or(Trouble::NoSignIn)??;
        shared.forget();
        post.wake();
        return Ok(());
    }
    shared.keyring.set(&id, &label(&account), password)?;
    let listed = match lock(&shared.accounts).as_mut() {
        Some(accounts) => accounts.add(account.clone()).map_err(disk),
        None => Err(Trouble::Disk),
    };
    if listed.is_err() {
        if shared.keyring.delete(&id).is_err() {
            let _ = shared.left_behind(&id);
        }
        return listed;
    }
    shared.forget();
    shared.take_up(account)
}

/// What the person's keyring app lists the sign-in as.
fn label(account: &Account) -> String {
    format!("Email: {}", account.address)
}
