//! The sign-ins: one item per account in the Secret Service's default
//! collection (gnome-keyring on arcOS), attributes `application` =
//! [`APPLICATION`] and `account`. The session is `plain`, as for most of its
//! clients: the value crosses the person's own session bus.
//!
//! A locked keyring is an error, never a prompt from here, and there is no
//! other place a sign-in could go to.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::Duration;

use zbus::blocking::{Connection, Proxy};
use zbus::zvariant::{OwnedObjectPath, OwnedValue, Value};

pub const APPLICATION: &str = "arcos-connectors";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyringError {
    Locked,
    /// No Secret Service, or one that does not answer.
    Missing,
}

pub trait Keyring: Send + Sync {
    fn get(&self, account: &str) -> Result<Option<String>, KeyringError>;
    /// `label` is what the person's keyring app lists it as.
    fn set(&self, account: &str, label: &str, value: &str) -> Result<(), KeyringError>;
    fn delete(&self, account: &str) -> Result<(), KeyringError>;
}

const DEST: &str = "org.freedesktop.secrets";
const PATH: &str = "/org/freedesktop/secrets";
const SERVICE: &str = "org.freedesktop.Secret.Service";
const COLLECTION: &str = "org.freedesktop.Secret.Collection";
const ITEM: &str = "org.freedesktop.Secret.Item";
const DEFAULT: &str = "/org/freedesktop/secrets/aliases/default";

/// (session, parameters, value, content type).
type WireSecret = (OwnedObjectPath, Vec<u8>, Vec<u8>, String);

struct Session {
    conn: Connection,
    path: OwnedObjectPath,
}

/// The Secret Service on one bus.
pub struct SecretService {
    /// The bus's address (tests: a private one), else the session's.
    address: Option<String>,
    session: Mutex<Option<Session>>,
}

/// What a call that went through says: done, or the keyring is locked.
enum Answer<T> {
    Done(T),
    Locked,
}

impl SecretService {
    pub fn session() -> Self {
        SecretService { address: None, session: Mutex::new(None) }
    }

    pub fn at(address: &str) -> Self {
        SecretService { address: Some(address.into()), session: Mutex::new(None) }
    }

    fn open(&self) -> zbus::Result<Session> {
        let builder = match &self.address {
            Some(address) => zbus::blocking::connection::Builder::address(address.as_str())?,
            None => zbus::blocking::connection::Builder::session()?,
        };
        let conn = builder.method_timeout(Duration::from_secs(10)).build()?;
        let (_, path): (OwnedValue, OwnedObjectPath) = Proxy::new(&conn, DEST, PATH, SERVICE)?.call("OpenSession", &("plain", Value::from("")))?;
        Ok(Session { conn, path })
    }

    fn with<T>(&self, run: impl Fn(&Session) -> zbus::Result<Answer<T>>) -> Result<T, KeyringError> {
        let mut session = self.session.lock().unwrap_or_else(|p| p.into_inner());
        // The keyring may have been started again since the last call.
        for _ in 0..2 {
            if session.is_none() {
                *session = Some(self.open().map_err(missing)?);
            }
            match session.as_ref().map(&run) {
                Some(Ok(Answer::Done(out))) => return Ok(out),
                Some(Ok(Answer::Locked)) => return Err(KeyringError::Locked),
                Some(Err(e)) if is_locked(&e) => return Err(KeyringError::Locked),
                Some(Err(e)) => {
                    missing(e);
                    *session = None;
                }
                None => {}
            }
        }
        Err(KeyringError::Missing)
    }

    /// The account's items: (unlocked, whether there are locked ones).
    fn items(&self, s: &Session, account: &str) -> zbus::Result<(Vec<OwnedObjectPath>, bool)> {
        let attributes = HashMap::from([("application", APPLICATION), ("account", account)]);
        let (unlocked, locked): (Vec<OwnedObjectPath>, Vec<OwnedObjectPath>) = Proxy::new(&s.conn, DEST, PATH, SERVICE)?.call("SearchItems", &(attributes,))?;
        Ok((unlocked, !locked.is_empty()))
    }
}

fn is_locked(e: &zbus::Error) -> bool {
    matches!(e, zbus::Error::MethodError(name, _, _) if name.as_str().ends_with(".IsLocked"))
}

/// The error's name alone: its text could quote an attribute.
fn missing(e: zbus::Error) -> KeyringError {
    match &e {
        zbus::Error::MethodError(name, _, _) => tracing::info!(error = name.as_str(), "the keyring"),
        _ => tracing::info!("the keyring does not answer"),
    }
    KeyringError::Missing
}

impl Keyring for SecretService {
    fn get(&self, account: &str) -> Result<Option<String>, KeyringError> {
        self.with(|s| {
            let (items, locked) = self.items(s, account)?;
            let Some(item) = items.into_iter().next() else {
                return Ok(if locked { Answer::Locked } else { Answer::Done(None) });
            };
            let secret: WireSecret = Proxy::new(&s.conn, DEST, item, ITEM)?.call("GetSecret", &(&s.path,))?;
            Ok(Answer::Done(String::from_utf8(secret.2).ok()))
        })
    }

    fn set(&self, account: &str, label: &str, value: &str) -> Result<(), KeyringError> {
        self.with(|s| {
            let collection = Proxy::new(&s.conn, DEST, DEFAULT, COLLECTION)?;
            if collection.get_property::<bool>("Locked")? {
                return Ok(Answer::Locked);
            }
            let attributes = HashMap::from([("application", APPLICATION), ("account", account)]);
            let properties = HashMap::from([("org.freedesktop.Secret.Item.Label", Value::from(label)), ("org.freedesktop.Secret.Item.Attributes", Value::from(attributes))]);
            let secret: WireSecret = (s.path.clone(), Vec::new(), value.as_bytes().to_vec(), "text/plain".into());
            let (_, prompt): (OwnedObjectPath, OwnedObjectPath) = collection.call("CreateItem", &(properties, secret, true))?;
            Ok(if prompt.as_str() == "/" { Answer::Done(()) } else { Answer::Locked })
        })
    }

    fn delete(&self, account: &str) -> Result<(), KeyringError> {
        self.with(|s| {
            let (items, locked) = self.items(s, account)?;
            if locked {
                return Ok(Answer::Locked);
            }
            for item in items {
                let prompt: OwnedObjectPath = Proxy::new(&s.conn, DEST, item, ITEM)?.call("Delete", &())?;
                if prompt.as_str() != "/" {
                    return Ok(Answer::Locked);
                }
            }
            Ok(Answer::Done(()))
        })
    }
}

/// A keyring in memory, for tests.
#[derive(Default)]
pub struct MemoryKeyring {
    values: Mutex<HashMap<String, String>>,
    trouble: Mutex<Option<KeyringError>>,
}

impl MemoryKeyring {
    /// From now on every call answers this (`None`: it works again).
    pub fn fail(&self, trouble: Option<KeyringError>) {
        *self.trouble.lock().unwrap() = trouble;
    }

    pub fn len(&self) -> usize {
        self.values.lock().unwrap().len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    fn check(&self) -> Result<(), KeyringError> {
        self.trouble.lock().unwrap().map_or(Ok(()), Err)
    }
}

impl Keyring for MemoryKeyring {
    fn get(&self, account: &str) -> Result<Option<String>, KeyringError> {
        self.check()?;
        Ok(self.values.lock().unwrap().get(account).cloned())
    }

    fn set(&self, account: &str, _: &str, value: &str) -> Result<(), KeyringError> {
        self.check()?;
        self.values.lock().unwrap().insert(account.into(), value.into());
        Ok(())
    }

    fn delete(&self, account: &str) -> Result<(), KeyringError> {
        self.check()?;
        self.values.lock().unwrap().remove(account);
        Ok(())
    }
}
