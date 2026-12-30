//! #AOS-4: the plain base models a person can download (device-models.json
//! THE BASE MODELS): Alibaba's Qwen3.5 as unsloth's Q4_K_M conversion
//! (Apache-2.0), each pinned to one revision, size and sha256 of its public
//! Hugging Face repository. Only a person's Download starts one, never the
//! app. Nothing of ours is here: our adapter has no address.
//!
//! A base alone does not draw interfaces well enough (measured 2026-12-30),
//! so one is offered only while our adapter for it is on this computer
//! ([`offered`]).
//!
//! The app and the background service share the models dir, so a download
//! holds its directory's lock ([`artifact::LOCK_FILE`]) and either process
//! reads the other's progress off the partial file.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use etalk_crispasr::artifact::{self, Artifact, Pack};

use crate::store::{self, Manifest};

/// One base model.
pub struct Base {
    pub id: &'static str,
    pub name: &'static str,
    file: Artifact,
}

const QUANT: &str = "Q4_K_M";
const KEEP: &[(&str, &str)] = &[("", store::MODEL_FILE)];

pub const BASES: &[Base] = &[
    Base {
        id: "qwen3.5-4b",
        name: "Qwen3.5 4B",
        file: Artifact {
            id: "qwen3.5-4b",
            url: "https://huggingface.co/unsloth/Qwen3.5-4B-GGUF/resolve/e87f176479d0855a907a41277aca2f8ee7a09523/Qwen3.5-4B-Q4_K_M.gguf",
            sha256: "00fe7986ff5f6b463e62455821146049db6f9313603938a70800d1fb69ef11a4",
            size: 2_740_937_888,
            pack: Pack::File,
            keep: KEEP,
        },
    },
    Base {
        id: "qwen3.5-2b",
        name: "Qwen3.5 2B",
        file: Artifact {
            id: "qwen3.5-2b",
            url: "https://huggingface.co/unsloth/Qwen3.5-2B-GGUF/resolve/f6d5376be1edb4d416d56da11e5397a961aca8ae/Qwen3.5-2B-Q4_K_M.gguf",
            sha256: "aaf42c8b7c3cab2bf3d69c355048d4a0ee9973d48f16c731c0520ee914699223",
            size: 1_280_835_840,
            pack: Pack::File,
            keep: KEEP,
        },
    },
];

pub fn find(id: &str) -> Option<&'static Base> {
    BASES.iter().find(|base| base.id == id)
}

/// Whether `id` is listed here: a base only with our adapter for it, any
/// other model always.
pub fn offered(data_dir: &Path, id: &str) -> bool {
    find(id).is_none() || crate::weights::has_adapter(data_dir, id)
}

/// Where a base stands when it is not installed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum State {
    Absent,
    Downloading(u64),
    /// The device's sentence.
    Failed(String),
}

/// The last download of this process that failed: (data dir, id, sentence).
static FAILED: Mutex<Vec<(PathBuf, &'static str, String)>> = Mutex::new(Vec::new());

/// The downloads of this process, from the press on.
static RUNNING: Mutex<Vec<(PathBuf, &'static str)>> = Mutex::new(Vec::new());

fn running(data_dir: &Path, id: &str) -> bool {
    RUNNING.lock().unwrap_or_else(|e| e.into_inner()).iter().any(|(dir, base)| dir == data_dir && *base == id)
}

fn forget(data_dir: &Path, id: &str) {
    FAILED.lock().unwrap_or_else(|e| e.into_inner()).retain(|(dir, failed, _)| dir != data_dir || *failed != id);
}

impl Base {
    pub fn manifest(&self) -> Manifest {
        Manifest {
            id: self.id.into(),
            name: self.name.into(),
            version: None,
            quant: Some(QUANT.into()),
            bytes: self.file.size,
            sha256: self.file.sha256.into(),
        }
    }

    /// The download's directory, beside the models (no model id starts with
    /// a dot).
    fn dir(&self, data_dir: &Path) -> PathBuf {
        store::ui_dir(data_dir).join(format!(".download-{}", self.id))
    }

    pub fn state(&self, data_dir: &Path) -> State {
        let dir = self.dir(data_dir);
        if running(data_dir, self.id) || held(&dir) {
            let part = fs::metadata(dir.join(format!("{}.part", self.file.id)));
            return State::Downloading(part.map(|meta| meta.len()).unwrap_or(0).min(self.file.size));
        }
        let failed = FAILED.lock().unwrap_or_else(|e| e.into_inner());
        match failed.iter().find(|(at, id, _)| at == data_dir && *id == self.id) {
            Some((.., sentence)) => State::Failed(sentence.clone()),
            None => State::Absent,
        }
    }

    /// Download, verify and install it (blocking).
    pub fn download(&self, data_dir: &Path) -> Result<(), String> {
        if store::installed(data_dir, self.id).is_some() {
            return Err(format!("{} is already installed.", self.name));
        }
        let dir = self.dir(data_dir);
        if held(&dir) {
            return Err(format!("{} is already downloading.", self.name));
        }
        // What a crash left behind.
        let _ = fs::remove_dir_all(&dir);
        artifact::ensure(&dir, &self.file, |_| {}).map_err(|err| err.to_string())?;
        // Checks the file against the pin once more and moves it into place.
        store::install_pulled(data_dir, &dir, &self.manifest())
    }

    /// [`Self::download`] in the background; [`Self::state`] tells how it
    /// goes.
    pub fn start(&'static self, data_dir: &Path) -> Result<(), String> {
        if store::installed(data_dir, self.id).is_some() {
            return Err(format!("{} is already installed.", self.name));
        }
        if running(data_dir, self.id) || held(&self.dir(data_dir)) {
            return Err(format!("{} is already downloading.", self.name));
        }
        forget(data_dir, self.id);
        let mark = (data_dir.to_path_buf(), self.id);
        RUNNING.lock().unwrap_or_else(|e| e.into_inner()).push(mark.clone());
        let ended = move |mark: &(PathBuf, &'static str)| RUNNING.lock().unwrap_or_else(|e| e.into_inner()).retain(|running| running != mark);
        let (data_dir, failed) = (data_dir.to_path_buf(), mark.clone());
        std::thread::Builder::new()
            .name("genui-local-base".into())
            .spawn(move || {
                match self.download(&data_dir) {
                    Ok(()) => crate::local::ensure_runtime_async(&data_dir, false),
                    Err(err) => {
                        log::warn!("genui-local: the download of {} failed: {err}", self.id);
                        let sentence = etalk::device_models::failure_sentence(&err);
                        FAILED.lock().unwrap_or_else(|e| e.into_inner()).push((data_dir, self.id, sentence));
                    }
                }
                ended(&mark);
            })
            .map(|_| ())
            .map_err(|err| {
                ended(&failed);
                err.to_string()
            })
    }
}

/// Whether some process downloads into `dir` right now.
fn held(dir: &Path) -> bool {
    let Ok(lock) = fs::File::open(dir.join(artifact::LOCK_FILE)) else { return false };
    matches!(lock.try_lock(), Err(fs::TryLockError::WouldBlock))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("genui-base-{name}-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// A base of 11 bytes served once by a local server; `sha256` its pin.
    fn served(sha256: &'static str) -> &'static Base {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/m.gguf", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let _ = stream.read(&mut [0u8; 2048]);
            stream.write_all(b"HTTP/1.1 200 OK\r\ncontent-length: 11\r\nconnection: close\r\n\r\nGGUFweights").unwrap();
        });
        Box::leak(Box::new(Base {
            id: "qwen3.5-4b",
            name: "Qwen3.5 4B",
            file: Artifact { id: "qwen3.5-4b", url: url.leak(), sha256, size: 11, pack: Pack::File, keep: KEEP },
        }))
    }

    #[test]
    fn every_pin_names_one_revision_and_a_full_digest() {
        for base in BASES {
            assert!(store::valid_id(base.id));
            assert_eq!(base.file.sha256.len(), 64);
            let revision = base.file.url.strip_prefix("https://huggingface.co/unsloth/").and_then(|rest| rest.split('/').nth(2)).unwrap();
            assert!(revision.len() == 40 && revision.bytes().all(|b| b.is_ascii_hexdigit()), "{}", base.file.url);
        }
    }

    #[test]
    fn a_download_is_checked_and_installed_as_the_plain_model() {
        let data = temp("ok");
        let base = served(store::tests_sha256(b"GGUFweights").leak());
        assert_eq!(base.state(&data), State::Absent);
        base.download(&data).unwrap();
        assert_eq!(store::list(&data), [base.manifest()]);
        assert_eq!(crate::weights::list(&data), [("qwen3.5-4b".to_string(), false)]);
        assert_eq!(fs::read_dir(store::model_dir(&data, base.id).unwrap()).unwrap().count(), 2, "the model and its manifest");
        assert!(base.download(&data).unwrap_err().contains("already installed"));
        let _ = fs::remove_dir_all(&data);
    }

    #[test]
    fn a_wrong_file_is_discarded_and_told() {
        let data = temp("wrong");
        let base = served(store::tests_sha256(b"something else").leak());
        base.start(&data).unwrap();
        let until = std::time::Instant::now() + std::time::Duration::from_secs(20);
        while !matches!(base.state(&data), State::Failed(_)) && std::time::Instant::now() < until {
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        assert_eq!(base.state(&data), State::Failed(store::CHECKSUM_SENTENCE.into()));
        assert!(store::list(&data).is_empty());
        let _ = fs::remove_dir_all(&data);
    }

    /// The other process's download: its progress is read off the disk, a
    /// second one is refused.
    #[test]
    fn a_held_download_reads_its_progress_and_refuses_a_second() {
        let data = temp("held");
        let base = find("qwen3.5-2b").unwrap();
        let dir = base.dir(&data);
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("qwen3.5-2b.part"), [0u8; 700]).unwrap();
        assert_eq!(base.state(&data), State::Absent, "a crash's leftover");
        let lock = fs::File::create(dir.join(artifact::LOCK_FILE)).unwrap();
        lock.lock().unwrap();
        assert_eq!(base.state(&data), State::Downloading(700));
        assert!(base.start(&data).unwrap_err().contains("already downloading"));
        assert!(store::list(&data).is_empty());
        drop(lock);
        assert_eq!(base.state(&data), State::Absent);
        let _ = fs::remove_dir_all(&data);
    }
}
