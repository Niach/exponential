//! The KeePassXC adapter (design v3 §4.2, slice 3 of #EDE-316): the running
//! KeePassXC's browser-integration protocol, spoken straight to its socket.
//! KeePassXC stays the only writer of the `.kdbx` files; values (passwords,
//! TOTP codes, passkey assertions) cross the socket sealed and go to the
//! broker's [`Sink`], so [`Adapter::value_channel`] is
//! [`ValueChannel::Sealed`]. Read and use only: no `put`, `edit`, `merge`,
//! `unlock` or `sign`, and none of the protocol's writes (`set-login`,
//! `passkeys-register`, `lock-database`, …) is ever sent.
//!
//! **Backends.** One [`BackendId`] per KeePass database, so the Keys window
//! and the permissions name a file; all of them share one [`Connection`] to
//! the one running KeePassXC. Each database has its own [`Association`],
//! kept by the broker through an [`AssociationStore`]; the association's
//! database hash says which backend is the active tab.
//!
//! **What the protocol allows, and the limits that follow:**
//! - A connection is confirmed (`test-associate`) only with the key of the
//!   database in the ACTIVE tab, so every request first asks for the active
//!   database's hash and confirms with that database's association. If the
//!   active database has none, nothing is answered
//!   ([`REASON_ACTIVE_UNKNOWN`]).
//! - `list` (`get-database-entries`, KeePassXC 2.8.0, behind the setting
//!   "Allow limited access to all entries") covers the active database only.
//!   An inactive backend has no [`Capability::List`] and its state is
//!   [`BackendState::NeedsAttention`] ([`REASON_INACTIVE`]): a partial list
//!   is never passed off as complete. The active hash is checked before and
//!   after the list, so a tab switch in between fails the list instead of
//!   labelling one database's entries as another's. The setting off (or an
//!   older KeePassXC) also drops `list` and says so.
//! - **A backend uses only its own entries.** `use:login` and `use:totp`
//!   answer only for a UUID the backend knows as its own, from a list of
//!   ITS database taken while that database was in front; any other UUID is
//!   refused before anything is sent to KeePassXC ([`REASON_UNKNOWN`]). A
//!   grant on one file must never reach another, and `get-totp` is not tied
//!   to any association key. So the uses need the list, and with it the
//!   setting, and each database must have been in front once.
//! - `use:login`: the protocol finds logins by URL, not by UUID. The adapter
//!   takes the entry's URL from the list, asks `get-logins` for that URL
//!   with only this database's key (KeePassXC searches only databases whose
//!   key is in `keys[]`; a database not in front only with "search in all
//!   opened databases" on, else it answers 15, [`REASON_NOT_FOUND_INACTIVE`])
//!   and picks the entry by UUID; if it is not found again, the use is
//!   refused. **An entry without a URL cannot be used through the protocol**
//!   ([`REASON_NO_URL`]).
//! - `use:totp`: `get-totp {uuid}` returns the current code. It reaches a
//!   database not in front only with "search in all opened databases" on;
//!   otherwise, like for an entry without TOTP, the code comes back empty
//!   ([`REASON_NO_TOTP`]). KeePassXC looks the UUID up in every open
//!   database, so a UUID listed in two backends (a copied database) is
//!   refused ([`REASON_AMBIGUOUS`]).
//! - `use:passkey`: `passkeys-get` with the request's `publicKey` options,
//!   its `origin` and only this database's key in `keys[]`, the same
//!   mechanism `get-logins` uses to choose its databases (measured for
//!   `get-logins`, not yet for `passkeys-get`). KeePassXC picks the
//!   credential from the request; its answer does not say which entry or
//!   database produced it, so the adapter cannot check the item id against
//!   it and guarantees only what it sent (measured on 2.8.0: another
//!   database's credential is never returned). **Every passkey use shows
//!   KeePassXC's own confirmation dialog** (its default button is Cancel;
//!   "always allow access" does not cover it). An error KeePassXC puts
//!   inside the answer (`{"response": {"errorCode": …}}`) never reaches the
//!   sink: 15 = no credential matched (`NotFound`), 22 = the person
//!   cancelled (`Backend(Refused)`).
//! - A locked database answers error 1 and hides which database is in
//!   front (a click on a locked tab cannot be seen). Only when one database
//!   is associated is that [`BackendState::Locked`]; with more, every
//!   backend is `NeedsAttention` ([`REASON_FRONT_LOCKED`]).
//! - Whether an inactive database is open at all is not in the protocol;
//!   its uses answer or fail when tried.
//!
//! Any failure drops the session (socket, keys, confirmation), so the next
//! call starts with a new key exchange. Nothing here reads the environment,
//! writes a file or runs on its own.

mod association;
mod messages;
mod session;
mod transport;

use std::{
    collections::BTreeMap,
    fmt,
    sync::{Arc, Mutex, MutexGuard},
    time::Duration,
};

use base64::{engine::general_purpose::STANDARD as B64, Engine as _};
use serde::Deserialize;
use zeroize::Zeroizing;

pub use association::{Association, AssociationStore, MemoryStore, StoreError};
pub use session::{increment_nonce, Entropy, OsEntropy, NONCE_LEN};
#[cfg(unix)]
pub use transport::UnixSocket;
pub use transport::{first_message, Transport, MAX_MESSAGE};

use crate::adapter::{Adapter, AdapterError, AdapterInfo, Attention, BackendFailure, BackendId, BackendKind, BackendState, Capabilities, Capability, Field, Handover, ItemId, ItemKind, ItemMeta, Secret, Signature, Sink, UseOp, ValueChannel};
use crate::policy::ClearedAction;
use messages::*;
use session::{Fail, Plain, Session};

// `NeedsAttention` carries a closed [`Attention`] and `Backend` a closed
// [`BackendFailure`] (#EDE-316, no text a backend could put a value into):
// these texts no longer travel with a state or an error; the Keys window
// may show them as hints for the matching `Attention`.

/// The setting a list needs, by its name in KeePassXC.
pub const LIST_SETTING: &str = "Allow limited access to all entries";
pub const REASON_LIST_SETTING: &str = "turn on \"Allow limited access to all entries\" in KeePassXC's browser integration settings to list this database";
pub const REASON_LIST_VERSION: &str = "listing a database needs KeePassXC 2.8.0 or later";
pub const REASON_INACTIVE: &str = "only the active database in KeePassXC can be listed: bring this one to the front";
pub const REASON_NOT_ASSOCIATED: &str = "not connected to KeePassXC yet: connect it while its file is the active tab";
pub const REASON_ACTIVE_UNKNOWN: &str = "the active database in KeePassXC is not connected to eDE: bring a connected one to the front";
pub const REASON_REFUSED: &str = "KeePassXC no longer accepts eDE's connection to the active database: connect it again";
pub const REASON_NO_URL: &str = "the entry has no URL: KeePassXC's browser protocol finds logins by URL only";
pub const REASON_UNKNOWN: &str = "the entry is not known as this database's yet: list this database once while it is the active tab";
pub const REASON_NO_TOTP: &str = "no code available: the entry has no TOTP, or its database is not in front and \"search in all opened databases\" is off";
pub const REASON_NOT_FOUND_INACTIVE: &str = "KeePassXC did not find the entry: it is gone, or its database is not in front and \"search in all opened databases\" is off";
pub const REASON_AMBIGUOUS: &str = "the entry's UUID is in more than one database: KeePassXC's TOTP lookup cannot tell them apart";
pub const REASON_CANCELLED: &str = "the person cancelled in KeePassXC";
pub const REASON_FRONT_LOCKED: &str = "the database in front in KeePassXC is locked: unlock it or bring this one to the front";

/// How long to wait for KeePassXC.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Timeouts {
    /// An answer KeePassXC gives on its own.
    pub answer: Duration,
    /// An answer that waits for the person (`associate`, `passkeys-get`).
    pub person: Duration,
}

impl Default for Timeouts {
    fn default() -> Self {
        Self { answer: Duration::from_secs(10), person: Duration::from_secs(300) }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ListAccess {
    Allowed,
    Off,
    TooOld,
}

/// The one connection to the one running KeePassXC, shared by the adapters
/// of all its databases.
pub struct Connection {
    inner: Mutex<Inner>,
}

impl fmt::Debug for Connection {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Connection")
    }
}

struct Inner {
    transport: Box<dyn Transport>,
    entropy: Box<dyn Entropy>,
    store: Box<dyn AssociationStore>,
    timeouts: Timeouts,
    session: Option<Session>,
    /// The backend whose association confirmed this session.
    confirmed: Option<BackendId>,
    /// What the last `get-database-entries` said; survives a dropped session.
    list: Option<ListAccess>,
    /// Per backend: entry UUID → URL, from its last list (metadata only).
    urls: BTreeMap<BackendId, BTreeMap<String, String>>,
}

fn parse<'a, T: Deserialize<'a>>(plain: &'a Plain) -> Result<T, Fail> {
    serde_json::from_slice(plain).map_err(|_| Fail::Protocol("KeePassXC's answer has an unexpected shape"))
}

impl Inner {
    fn drop_session(&mut self) {
        self.transport.reset();
        self.session = None;
        self.confirmed = None;
    }

    /// Runs one step; any failure drops the session.
    fn run<T>(&mut self, step: impl FnOnce(&mut Self) -> Result<T, Fail>) -> Result<T, Fail> {
        let out = step(self);
        if out.is_err() {
            self.drop_session();
        }
        out
    }

    fn session(&mut self) -> Result<&Session, Fail> {
        if self.session.is_none() {
            self.transport.reset();
            self.session = Some(Session::open(&mut *self.transport, &mut *self.entropy, self.timeouts.answer)?);
        }
        Ok(self.session.as_ref().expect("opened above"))
    }

    fn call(&mut self, action: &str, message: &impl serde::Serialize, wait: Duration) -> Result<Plain, Fail> {
        self.session()?;
        let session = self.session.as_ref().expect("opened above");
        session.call(&mut *self.transport, &mut *self.entropy, action, message, wait)
    }

    fn association(&self, backend: &BackendId) -> Result<Association, Fail> {
        let all = self.store.load().map_err(|e| Fail::Store(e.0))?;
        all.into_iter().find(|(b, _)| b == backend).map(|(_, a)| a).ok_or(Fail::NoAssociation)
    }

    /// The active database's hash; a locked one answers 1.
    fn active_hash(&mut self) -> Result<String, Fail> {
        let plain = self.call(DATABASE_HASH, &Action { action: DATABASE_HASH }, self.timeouts.answer)?;
        Ok(parse::<Hash>(&plain)?.hash)
    }

    /// Whether a lock answer (error 1) is this backend's own: only when it
    /// is the one associated database. With more, the answer cannot say
    /// which is in front (a click on a locked tab is not seen).
    fn locked_is(&self, backend: &BackendId) -> bool {
        self.store.load().is_ok_and(|all| all.len() == 1 && all[0].0 == *backend)
    }

    /// The URL of an entry this backend listed as its own; anything else is
    /// refused here, before KeePassXC is asked.
    fn own(&self, backend: &BackendId, id: &ItemId) -> Result<String, Fail> {
        self.urls.get(backend).and_then(|u| u.get(&id.0)).cloned().ok_or(Fail::Unknown)
    }

    /// Confirms the session with the active database's association; the
    /// backend it belongs to.
    fn confirm(&mut self) -> Result<BackendId, Fail> {
        if let Some(backend) = &self.confirmed {
            return Ok(backend.clone());
        }
        let hash = self.active_hash()?;
        let all = self.store.load().map_err(|e| Fail::Store(e.0))?;
        if all.is_empty() {
            return Err(Fail::NoAssociation);
        }
        let (backend, association) = all.into_iter().find(|(_, a)| a.hash == hash).ok_or(Fail::ActiveUnknown)?;
        let plain = self.call(TEST_ASSOCIATE, &TestAssociate { action: TEST_ASSOCIATE, id: &association.id, key: SecretText(&association.key) }, self.timeouts.answer)?;
        if parse::<Associated>(&plain)?.id != association.id {
            return Err(Fail::Protocol("KeePassXC confirmed another association"));
        }
        self.confirmed = Some(backend.clone());
        Ok(backend)
    }

    /// `get-database-entries` for the active database; records whether the
    /// setting lets it answer.
    fn entries(&mut self) -> Result<Entries, Fail> {
        match self.call(DATABASE_ENTRIES, &Action { action: DATABASE_ENTRIES }, self.timeouts.answer) {
            Ok(plain) => {
                self.list = Some(ListAccess::Allowed);
                parse(&plain)
            }
            Err(Fail::Answer(12)) => {
                self.list = Some(ListAccess::TooOld);
                Err(Fail::ListTooOld)
            }
            Err(Fail::Answer(19)) => {
                self.list = Some(ListAccess::Off);
                Err(Fail::ListOff)
            }
            Err(e) => Err(e),
        }
    }

    fn list(&mut self, backend: &BackendId) -> Result<Vec<ItemMeta>, Fail> {
        let confirmed = self.confirm()?;
        let association = self.association(backend)?;
        if self.active_hash()? != association.hash {
            return Err(Fail::Inactive);
        }
        // Brought to the front since the session was confirmed: confirm
        // again, with this database's own association.
        if confirmed != *backend {
            self.confirmed = None;
            if self.confirm()? != *backend {
                return Err(Fail::Inactive);
            }
        }
        let entries = self.entries()?;
        if self.active_hash()? != association.hash {
            return Err(Fail::Inactive);
        }
        let mut urls = BTreeMap::new();
        let items = entries
            .entries
            .into_iter()
            .map(|e| {
                urls.insert(e.uuid.clone(), e.url.clone());
                ItemMeta { id: ItemId(e.uuid), name: e.title, kind: ItemKind::Login, folder: Vec::new(), hosts: host(&e.url).into_iter().collect(), user: None }
            })
            .collect();
        self.urls.insert(backend.clone(), urls);
        Ok(items)
    }

    fn use_login(&mut self, backend: &BackendId, id: &ItemId, sink: &mut dyn Sink) -> Result<(), Fail> {
        let association = self.association(backend)?;
        let url = self.own(backend, id)?;
        if url.trim().is_empty() {
            return Err(Fail::NoUrl);
        }
        let in_front = self.confirm()? == *backend;
        let not_found = if in_front { Fail::NotFound } else { Fail::NotFoundInactive };
        let url = if url.contains("://") { url } else { format!("https://{url}") };
        let keys = vec![Key { id: &association.id, key: SecretText(&association.key) }];
        let plain = match self.call(GET_LOGINS, &GetLogins { action: GET_LOGINS, url: &url, keys }, self.timeouts.answer) {
            Err(Fail::Answer(15)) => return Err(not_found),
            other => other?,
        };
        let logins: Logins = parse(&plain)?;
        let login = logins.entries.into_iter().find(|l| l.uuid == id.0).ok_or(not_found)?;
        sink.accept(Field::Password, login.password).map_err(Fail::Sink)
    }

    fn use_totp(&mut self, backend: &BackendId, id: &ItemId, sink: &mut dyn Sink) -> Result<(), Fail> {
        self.association(backend)?;
        self.own(backend, id)?;
        if self.urls.iter().any(|(b, u)| b != backend && u.contains_key(&id.0)) {
            return Err(Fail::Ambiguous);
        }
        self.confirm()?;
        let plain = self.call(GET_TOTP, &GetTotp { action: GET_TOTP, uuid: &id.0 }, self.timeouts.answer)?;
        let totp: Totp = parse(&plain)?;
        if totp.totp.is_empty() {
            return Err(Fail::NoTotp);
        }
        sink.accept(Field::TotpCode, totp.totp).map_err(Fail::Sink)
    }

    fn use_passkey(&mut self, backend: &BackendId, request: &[u8], sink: &mut dyn Sink) -> Result<(), Fail> {
        let request: PasskeyRequest = serde_json::from_slice(request).map_err(|_| Fail::BadRequest("a passkey request is {\"publicKey\": {...}, \"origin\": \"...\"}"))?;
        let in_front = self.confirm()? == *backend;
        let association = self.association(backend)?;
        let keys = vec![Key { id: &association.id, key: SecretText(&association.key) }];
        let message = PasskeysGet { action: PASSKEYS_GET, public_key: request.public_key, origin: &request.origin, keys };
        let not_found = if in_front { Fail::NotFound } else { Fail::NotFoundInactive };
        let plain = match self.call(PASSKEYS_GET, &message, self.timeouts.person) {
            Err(Fail::Answer(15)) => return Err(not_found),
            Err(Fail::Answer(22)) => return Err(Fail::Cancelled),
            other => other?,
        };
        let assertion: Assertion = parse(&plain)?;
        // KeePassXC also answers its errors inside a successful message.
        let refused: PasskeyError = serde_json::from_str(assertion.response.get()).map_err(|_| Fail::Protocol("KeePassXC's passkey answer has an unexpected shape"))?;
        match refused.error_code.as_ref().map(session::error_code) {
            None => {}
            Some(15) => return Err(not_found),
            Some(22) => return Err(Fail::Cancelled),
            Some(code) => return Err(Fail::Answer(code)),
        }
        sink.accept(Field::PasskeyAssertion, Secret::new(assertion.response.get().as_bytes().to_vec())).map_err(Fail::Sink)
    }

    fn associate(&mut self, backend: &BackendId) -> Result<(), Fail> {
        let public = self.session()?.public_key().to_owned();
        let mut raw = Zeroizing::new([0u8; 32]);
        self.entropy.fill(&mut raw[..]);
        let key = Secret::new(B64.encode(&raw[..]).into_bytes());
        let plain = self.call(ASSOCIATE, &Associate { action: ASSOCIATE, key: &public, id_key: SecretText(&key) }, self.timeouts.person)?;
        let answer: Associated = parse(&plain)?;
        let all = self.store.load().map_err(|e| Fail::Store(e.0))?;
        if let Some((other, _)) = all.into_iter().find(|(b, a)| a.hash == answer.hash && b != backend) {
            return Err(Fail::AlreadyAssociated(other));
        }
        self.store.save(backend, Association { id: answer.id, key, hash: answer.hash }).map_err(|e| Fail::Store(e.0))?;
        self.confirmed = None;
        Ok(())
    }
}

/// A URL's host (no scheme, user, port or path).
fn host(url: &str) -> Option<String> {
    let rest = url.split_once("://").map_or(url, |(_, r)| r);
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    let authority = authority.rsplit_once('@').map_or(authority, |(_, h)| h);
    let host = if authority.starts_with('[') { authority.split_inclusive(']').next().unwrap_or("") } else { authority.split(':').next().unwrap_or("") };
    (!host.is_empty()).then(|| host.to_ascii_lowercase())
}

/// `locked_is_ours`: whether a lock answer means this backend is locked
/// ([`Inner::locked_is`]) or only that another database in front is.
fn error(fail: Fail, id: Option<&ItemId>, locked_is_ours: bool) -> AdapterError {
    let attention = |reason: Attention| AdapterError::Unavailable(BackendState::NeedsAttention { reason });
    match fail {
        Fail::NotRunning => AdapterError::Unavailable(BackendState::NotRunning),
        Fail::Answer(1) if locked_is_ours => AdapterError::Unavailable(BackendState::Locked),
        Fail::Answer(1) => attention(Attention::Other),
        Fail::Answer(8) => attention(Attention::Association),
        Fail::Answer(15) | Fail::NotFound => match id {
            Some(id) => AdapterError::NotFound(id.clone()),
            None => AdapterError::Backend(BackendFailure::Failed),
        },
        Fail::NoAssociation => attention(Attention::Association),
        Fail::ActiveUnknown => attention(Attention::Other),
        Fail::Inactive => attention(Attention::Other),
        Fail::ListOff | Fail::ListTooOld => AdapterError::Unsupported(Capability::List),
        // `Backend` is a closed list: the REASON_* texts stay out of errors.
        Fail::NotFoundInactive | Fail::NoTotp => AdapterError::Backend(BackendFailure::Failed),
        Fail::Unknown | Fail::Cancelled | Fail::Ambiguous | Fail::NoUrl => AdapterError::Backend(BackendFailure::Refused),
        Fail::Sink(e) => AdapterError::Sink(e),
        Fail::BadRequest(_) | Fail::Protocol(_) => AdapterError::Backend(BackendFailure::Protocol),
        Fail::Io(std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock) => AdapterError::Backend(BackendFailure::TimedOut),
        Fail::Io(_) | Fail::Answer(_) | Fail::Store(_) => AdapterError::Backend(BackendFailure::Failed),
        Fail::AlreadyAssociated(_) => AdapterError::Backend(BackendFailure::Refused),
    }
}

impl Connection {
    /// A connection with the OS's randomness and the default timeouts.
    pub fn new(transport: Box<dyn Transport>, store: Box<dyn AssociationStore>) -> Arc<Self> {
        Self::with(transport, store, Box::new(OsEntropy), Timeouts::default())
    }

    pub fn with(transport: Box<dyn Transport>, store: Box<dyn AssociationStore>, entropy: Box<dyn Entropy>, timeouts: Timeouts) -> Arc<Self> {
        let inner = Inner { transport, entropy, store, timeouts, session: None, confirmed: None, list: None, urls: BTreeMap::new() };
        Arc::new(Self { inner: Mutex::new(inner) })
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The adapter of one database.
    pub fn adapter(self: &Arc<Self>, backend: BackendId, name: impl Into<String>) -> KeepassAdapter {
        KeepassAdapter { connection: Arc::clone(self), backend, name: name.into() }
    }

    /// The hash of the database in KeePassXC's active tab (`get-databasehash`
    /// needs no association): which database an [`Association`] belongs to.
    pub fn active_database(&self) -> Result<String, AdapterError> {
        self.lock().run(|i| i.active_hash()).map_err(|f| error(f, None, true))
    }

    /// Associates the database in KeePassXC's ACTIVE tab as `backend`:
    /// KeePassXC asks the person to confirm and name eDE, and this call
    /// waits for that (up to [`Timeouts::person`]). The new association goes
    /// to the store; a database already associated as another backend is
    /// refused.
    pub fn associate(&self, backend: &BackendId) -> Result<(), AdapterError> {
        self.lock().run(|i| i.associate(backend)).map_err(|f| error(f, None, true))
    }
}

/// One KeePass database, served through the shared [`Connection`].
#[derive(Debug)]
pub struct KeepassAdapter {
    connection: Arc<Connection>,
    backend: BackendId,
    name: String,
}

const USES: [Capability; 3] = [Capability::UseLogin, Capability::UseTotp, Capability::UsePasskey];

impl Adapter for KeepassAdapter {
    fn info(&self) -> AdapterInfo {
        AdapterInfo { backend: self.backend.clone(), kind: BackendKind::Keepass, name: self.name.clone() }
    }

    /// The uses always; `list` only while this database is the active one
    /// and KeePassXC answers `get-database-entries`.
    fn capabilities(&self) -> Capabilities {
        let mut caps: Capabilities = USES.into_iter().collect();
        let mut inner = self.connection.lock();
        if inner.confirmed.is_none() || inner.list.is_none() {
            let _ = inner.run(|i| {
                i.confirm()?;
                if i.list.is_none() {
                    i.entries()?;
                }
                Ok(())
            });
        }
        if inner.confirmed.as_ref() == Some(&self.backend) && inner.list == Some(ListAccess::Allowed) {
            caps.insert(Capability::List);
        }
        caps
    }

    fn value_channel(&self) -> ValueChannel {
        ValueChannel::Sealed
    }

    /// Asks KeePassXC now. `NeedsAttention` names what to do; a database
    /// that only cannot be listed (inactive, the setting off) still answers
    /// its uses.
    fn state(&self) -> BackendState {
        let mut inner = self.connection.lock();
        let associated = inner.association(&self.backend).is_ok();
        let attention = |reason: Attention| BackendState::NeedsAttention { reason };
        inner.confirmed = None;
        let active = inner.run(|i| i.confirm());
        match active {
            Err(Fail::NotRunning) => BackendState::NotRunning,
            Err(Fail::Answer(1)) if inner.locked_is(&self.backend) => BackendState::Locked,
            Err(Fail::Answer(1)) => attention(Attention::Other),
            _ if !associated => attention(Attention::Association),
            Ok(active) if active != self.backend => attention(Attention::Other),
            Ok(_) => {
                let _ = inner.run(|i| i.entries().map(drop));
                match inner.list {
                    Some(ListAccess::Allowed) => BackendState::Open,
                    Some(ListAccess::Off) => attention(Attention::Setting),
                    Some(ListAccess::TooOld) => attention(Attention::Version),
                    None => attention(Attention::Other),
                }
            }
            Err(fail) => match error(fail, None, false) {
                AdapterError::Unavailable(state) => state,
                _ => attention(Attention::Other),
            },
        }
    }

    fn list(&self) -> Result<Vec<ItemMeta>, AdapterError> {
        let mut inner = self.connection.lock();
        let out = inner.run(|i| i.list(&self.backend));
        out.map_err(|f| error(f, None, inner.locked_is(&self.backend)))
    }

    /// #EDE-316 (#237): only a redeemed use of this backend's own item.
    fn use_item(&self, handover: Handover, sink: &mut dyn Sink) -> Result<(), AdapterError> {
        if *handover.backend() != self.backend {
            return Err(AdapterError::NotFound(handover.item().clone()));
        }
        let ClearedAction::Use(op) = handover.action() else {
            return Err(AdapterError::Unsupported(Capability::Sign));
        };
        let id = handover.item();
        let mut inner = self.connection.lock();
        let out = match op {
            UseOp::Login => inner.run(|i| i.use_login(&self.backend, id, sink)),
            UseOp::Totp => inner.run(|i| i.use_totp(&self.backend, id, sink)),
            UseOp::Passkey { request } => inner.run(|i| i.use_passkey(&self.backend, request, sink)),
        };
        out.map_err(|f| error(f, Some(id), inner.locked_is(&self.backend)))
    }

    fn sign(&self, _: Handover) -> Result<Signature, AdapterError> {
        Err(AdapterError::Unsupported(Capability::Sign))
    }
}
