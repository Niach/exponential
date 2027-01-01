//! The accounts the person signed in with, of every connector: one list
//! (`accounts.json`) without secrets.

use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::files;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Account {
    /// Random; names the account in the keyring, the files and the logs.
    pub id: String,
    /// Whose it is: `mail`.
    pub connector: String,
    /// What the person knows it by: the mail address.
    pub address: String,
    /// The person's own name, as their mails carry it.
    #[serde(default)]
    pub name: String,
    /// The connector's own: a mail account's servers.
    #[serde(default)]
    pub settings: Value,
}

/// The list on disk; every change is written before it counts.
pub struct Accounts {
    path: PathBuf,
    list: Vec<Account>,
}

impl Accounts {
    pub fn open(dir: &Path) -> io::Result<Self> {
        let path = dir.join("accounts.json");
        let list = files::read_json::<Vec<Account>>(&path)?.unwrap_or_default();
        Ok(Accounts { path, list: list.into_iter().filter(|a| files::is_id(&a.id)).collect() })
    }

    pub fn of(&self, connector: &str) -> Vec<Account> {
        self.list.iter().filter(|a| a.connector == connector).cloned().collect()
    }

    fn write(&mut self, list: Vec<Account>) -> io::Result<()> {
        if let Some(dir) = self.path.parent() {
            files::private_dir(dir)?;
        }
        files::write_json(&self.path, &list)?;
        self.list = list;
        Ok(())
    }

    pub fn add(&mut self, account: Account) -> io::Result<()> {
        let mut list = self.list.clone();
        list.push(account);
        self.write(list)
    }

    pub fn remove(&mut self, id: &str) -> io::Result<()> {
        self.write(self.list.iter().filter(|a| a.id != id).cloned().collect())
    }
}
