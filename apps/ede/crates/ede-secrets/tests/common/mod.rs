//! Shared by the tests: random bytes (no real KDBX in this slice) and a
//! temporary tree with a synced folder and a backup root beside it.
#![allow(dead_code)]

use std::{
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
    time::{SystemTime, UNIX_EPOCH},
};

use sha2::{Digest, Sha256};

pub mod kdbx;

pub fn random_bytes(len: usize) -> Vec<u8> {
    static N: AtomicU64 = AtomicU64::new(0);
    let seed = format!("{:?}:{}", SystemTime::now().duration_since(UNIX_EPOCH).unwrap(), N.fetch_add(1, Ordering::Relaxed));
    let mut out = Vec::with_capacity(len + 32);
    let mut block = Sha256::digest(seed.as_bytes());
    while out.len() < len {
        out.extend_from_slice(&block);
        block = Sha256::digest(block);
    }
    out.truncate(len);
    out
}

pub struct Tree {
    pub tmp: tempfile::TempDir,
    pub synced: PathBuf,
    pub backups: PathBuf,
}

impl Tree {
    pub fn new() -> Self {
        let tmp = tempfile::tempdir().unwrap();
        let synced = tmp.path().canonicalize().unwrap().join("Sync");
        std::fs::create_dir(&synced).unwrap();
        let backups = tmp.path().canonicalize().unwrap().join("backups");
        Self { tmp, synced, backups }
    }

    pub fn write(&self, name: &str, len: usize) -> PathBuf {
        let path = self.synced.join(name);
        std::fs::write(&path, random_bytes(len)).unwrap();
        path
    }
}

/// Every file under `dir` with its bytes, sorted by path.
pub fn snapshot(dir: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    let mut out = Vec::new();
    let mut entries: Vec<_> = std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().path()).collect();
    entries.sort();
    for path in entries {
        if path.is_dir() {
            out.extend(snapshot(&path));
        } else {
            out.push((path.clone(), std::fs::read(&path).unwrap()));
        }
    }
    out
}
