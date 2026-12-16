//! The KeePassXC associations in the keyring (#EDE-316): an
//! [`AssociationStore`] over the Secret Service API
//! (`org.freedesktop.secrets` on the session bus, gnome-keyring in eDE), so
//! the identity keys, which open a database to whoever holds them, live in
//! the keyring and never in a file of this process. One item per KeePass
//! database, attributes `application` = [`APPLICATION`], `backend`, `id`
//! (the name the person gave eDE in KeePassXC) and `hash`; the secret is
//! the key.
//!
//! The session is `plain` (the key crosses the person's session bus in the
//! clear, as for most Secret Service clients; the bus is the person's).
//! A locked keyring is an error, never a prompt from here.

use std::collections::HashMap;

use ede_secrets::{
    adapter::{BackendId, Secret},
    keepassxc::{Association, AssociationStore, StoreError},
};
use zbus::{
    blocking::Connection,
    zvariant::{ObjectPath, OwnedObjectPath, OwnedValue, Value},
};

pub const APPLICATION: &str = "exponential-desktop-secrets";
const DEST: &str = "org.freedesktop.secrets";
const PATH: &str = "/org/freedesktop/secrets";
const SERVICE: &str = "org.freedesktop.Secret.Service";
const DEFAULT_COLLECTION: &str = "/org/freedesktop/secrets/aliases/default";

fn err(what: &str) -> impl Fn(zbus::Error) -> StoreError + '_ {
    move |e| StoreError(format!("{what}: {e}"))
}

/// The keyring on one bus.
pub struct KeyringStore {
    conn: Connection,
}

/// One secret as the Secret Service carries it: (session, parameters, value, content type).
type WireSecret = (OwnedObjectPath, Vec<u8>, Vec<u8>, String);

impl KeyringStore {
    /// The person's session bus (the process's `DBUS_SESSION_BUS_ADDRESS`).
    pub fn session() -> Result<Self, StoreError> {
        Ok(Self { conn: Connection::session().map_err(err("no session bus"))? })
    }

    /// The bus at `address` (tests: a private bus).
    pub fn at(address: &str) -> Result<Self, StoreError> {
        let conn = zbus::blocking::connection::Builder::address(address).and_then(|b| b.build()).map_err(err("no bus"))?;
        Ok(Self { conn })
    }

    fn open_session(&self) -> Result<OwnedObjectPath, StoreError> {
        let reply = self.conn.call_method(Some(DEST), PATH, Some(SERVICE), "OpenSession", &("plain", Value::from(""))).map_err(err("the keyring"))?;
        let (_, session): (OwnedValue, OwnedObjectPath) = reply.body().deserialize().map_err(|e| StoreError(format!("the keyring's session: {e}")))?;
        Ok(session)
    }

    fn close_session(&self, session: &OwnedObjectPath) {
        let _ = self.conn.call_method(Some(DEST), session.as_str(), Some("org.freedesktop.Secret.Session"), "Close", &());
    }

    fn attributes(&self, item: &OwnedObjectPath) -> Result<HashMap<String, String>, StoreError> {
        let reply = self.conn.call_method(Some(DEST), item.as_str(), Some("org.freedesktop.DBus.Properties"), "Get", &("org.freedesktop.Secret.Item", "Attributes")).map_err(err("an item's attributes"))?;
        let value: OwnedValue = reply.body().deserialize().map_err(|e| StoreError(format!("an item's attributes: {e}")))?;
        HashMap::<String, String>::try_from(value).map_err(|e| StoreError(format!("an item's attributes: {e}")))
    }

    fn load_in(&self, session: &OwnedObjectPath) -> Result<Vec<(BackendId, Association)>, StoreError> {
        let query: HashMap<&str, &str> = HashMap::from([("application", APPLICATION)]);
        let reply = self.conn.call_method(Some(DEST), PATH, Some(SERVICE), "SearchItems", &(query,)).map_err(err("the keyring's search"))?;
        let (unlocked, locked): (Vec<OwnedObjectPath>, Vec<OwnedObjectPath>) = reply.body().deserialize().map_err(|e| StoreError(format!("the keyring's search: {e}")))?;
        if !locked.is_empty() {
            return Err(StoreError("the keyring is locked".into()));
        }
        if unlocked.is_empty() {
            return Ok(Vec::new());
        }
        let reply = self.conn.call_method(Some(DEST), PATH, Some(SERVICE), "GetSecrets", &(&unlocked, session)).map_err(err("the keyring's secrets"))?;
        let mut secrets: HashMap<OwnedObjectPath, WireSecret> = reply.body().deserialize().map_err(|e| StoreError(format!("the keyring's secrets: {e}")))?;
        let mut out = Vec::new();
        for item in &unlocked {
            let attrs = self.attributes(item)?;
            let (Some(backend), Some(id), Some(hash)) = (attrs.get("backend"), attrs.get("id"), attrs.get("hash")) else { continue };
            let Some((_, _, value, _)) = secrets.remove(item) else { continue };
            out.push((BackendId(backend.clone()), Association { id: id.clone(), key: Secret::new(value), hash: hash.clone() }));
        }
        // Whatever was not taken is zeroed before it drops.
        for (_, (_, _, value, _)) in secrets.drain() {
            drop(Secret::new(value));
        }
        out.sort_by(|a, b| a.0.cmp(&b.0));
        Ok(out)
    }

    fn save_in(&self, session: &OwnedObjectPath, backend: &BackendId, association: &Association) -> Result<(), StoreError> {
        let attrs: HashMap<String, String> = HashMap::from([("application".into(), APPLICATION.into()), ("backend".into(), backend.0.clone()), ("id".into(), association.id.clone()), ("hash".into(), association.hash.clone())]);
        let props: HashMap<&str, Value> = HashMap::from([("org.freedesktop.Secret.Item.Label", Value::from(format!("Exponential Desktop: KeePassXC connection ({})", backend.0))), ("org.freedesktop.Secret.Item.Attributes", Value::from(attrs))]);
        let session_path: ObjectPath = session.as_ref();
        let secret = Secret::new(association.key.expose().to_vec());
        let body = (props, (session_path, Vec::<u8>::new(), secret.expose(), "text/plain"), true);
        let reply = self.conn.call_method(Some(DEST), DEFAULT_COLLECTION, Some("org.freedesktop.Secret.Collection"), "CreateItem", &body).map_err(err("the keyring's new item"))?;
        let (_, prompt): (OwnedObjectPath, OwnedObjectPath) = reply.body().deserialize().map_err(|e| StoreError(format!("the keyring's new item: {e}")))?;
        if prompt.as_str() != "/" {
            return Err(StoreError("the keyring asks to be unlocked first".into()));
        }
        Ok(())
    }
}

impl AssociationStore for KeyringStore {
    fn load(&self) -> Result<Vec<(BackendId, Association)>, StoreError> {
        let session = self.open_session()?;
        let out = self.load_in(&session);
        self.close_session(&session);
        out
    }

    fn save(&mut self, backend: &BackendId, association: Association) -> Result<(), StoreError> {
        let session = self.open_session()?;
        let out = self.save_in(&session, backend, &association);
        self.close_session(&session);
        out
    }
}
