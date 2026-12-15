//! The sealed messages, as KeePassXC's browser protocol spells them. A
//! request puts its association keys last, so the exactly-sized buffer it
//! is written into ([`super::session::to_plain`]) is never reallocated around
//! a key. An answer is parsed straight from the decrypted buffer into these
//! types; a value only ever lands in a [`Secret`].

use std::fmt;

use serde::{
    de::{self, Visitor},
    Deserialize, Deserializer, Serialize, Serializer,
};
use serde_json::value::RawValue;

use crate::adapter::Secret;

pub(crate) const ASSOCIATE: &str = "associate";
pub(crate) const TEST_ASSOCIATE: &str = "test-associate";
pub(crate) const DATABASE_HASH: &str = "get-databasehash";
pub(crate) const DATABASE_ENTRIES: &str = "get-database-entries";
pub(crate) const GET_LOGINS: &str = "get-logins";
pub(crate) const GET_TOTP: &str = "get-totp";
pub(crate) const PASSKEYS_GET: &str = "passkeys-get";

/// A [`Secret`] written as the JSON string it holds.
pub(crate) struct SecretText<'a>(pub &'a Secret);

impl Serialize for SecretText<'_> {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let text = std::str::from_utf8(self.0.expose()).map_err(|_| serde::ser::Error::custom("a key is not text"))?;
        s.serialize_str(text)
    }
}

#[derive(Serialize)]
pub(crate) struct Action<'a> {
    pub action: &'a str,
}

#[derive(Serialize)]
pub(crate) struct Associate<'a> {
    pub action: &'a str,
    pub key: &'a str,
    #[serde(rename = "idKey")]
    pub id_key: SecretText<'a>,
}

#[derive(Serialize)]
pub(crate) struct TestAssociate<'a> {
    pub action: &'a str,
    pub id: &'a str,
    pub key: SecretText<'a>,
}

#[derive(Serialize)]
pub(crate) struct Key<'a> {
    pub id: &'a str,
    pub key: SecretText<'a>,
}

#[derive(Serialize)]
pub(crate) struct GetLogins<'a> {
    pub action: &'a str,
    pub url: &'a str,
    pub keys: Vec<Key<'a>>,
}

#[derive(Serialize)]
pub(crate) struct GetTotp<'a> {
    pub action: &'a str,
    pub uuid: &'a str,
}

#[derive(Serialize)]
pub(crate) struct PasskeysGet<'a> {
    pub action: &'a str,
    #[serde(rename = "publicKey")]
    pub public_key: &'a RawValue,
    pub origin: &'a str,
    pub keys: Vec<Key<'a>>,
}

/// What [`crate::adapter::UseOp::Passkey`]'s `request` holds: the WebAuthn
/// `publicKey` options the relying party sent and the page's origin, as one
/// JSON object `{"publicKey": {...}, "origin": "https://..."}`.
#[derive(Deserialize)]
pub(crate) struct PasskeyRequest<'a> {
    #[serde(borrow, rename = "publicKey")]
    pub public_key: &'a RawValue,
    pub origin: String,
}

#[derive(Deserialize)]
pub(crate) struct Associated {
    pub id: String,
    pub hash: String,
}

#[derive(Deserialize)]
pub(crate) struct Hash {
    pub hash: String,
}

#[derive(Deserialize)]
pub(crate) struct Entries {
    #[serde(default)]
    pub entries: Vec<EntryMeta>,
}

#[derive(Deserialize)]
pub(crate) struct EntryMeta {
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub url: String,
    pub uuid: String,
}

#[derive(Deserialize)]
pub(crate) struct Logins {
    #[serde(default)]
    pub entries: Vec<Login>,
}

/// One `get-logins` entry; every field it does not name (`stringFields`,
/// `totp`, …) is skipped unread.
#[derive(Deserialize)]
pub(crate) struct Login {
    pub uuid: String,
    #[serde(deserialize_with = "secret")]
    pub password: Secret,
}

#[derive(Deserialize)]
pub(crate) struct Totp {
    #[serde(deserialize_with = "secret")]
    pub totp: Secret,
}

#[derive(Deserialize)]
pub(crate) struct Assertion<'a> {
    #[serde(borrow)]
    pub response: &'a RawValue,
}

/// An assertion's `response` that is an error instead (only its code read;
/// an assertion has no `errorCode`).
#[derive(Deserialize)]
pub(crate) struct PasskeyError {
    #[serde(default, rename = "errorCode")]
    pub error_code: Option<serde_json::Value>,
}

/// A JSON string straight into a [`Secret`]: borrowed text is copied once
/// into the secret, owned text moves in. (An escaped character makes
/// serde_json unescape through its scratch buffer first, which it does not
/// zero.)
fn secret<'de, D: Deserializer<'de>>(d: D) -> Result<Secret, D::Error> {
    struct V;
    impl<'de> Visitor<'de> for V {
        type Value = Secret;
        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("a string")
        }
        fn visit_str<E: de::Error>(self, v: &str) -> Result<Secret, E> {
            Ok(Secret::new(v.as_bytes().to_vec()))
        }
        fn visit_string<E: de::Error>(self, v: String) -> Result<Secret, E> {
            Ok(Secret::new(v.into_bytes()))
        }
    }
    d.deserialize_str(V)
}
