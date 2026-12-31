//! The sealing half of `sealed-file.json` (fixed keys exist only in here),
//! chunking, and what paths leave behind. The whole fixture is replayed
//! through the facade: `exponential-net-ffi/tests/sealed_file_fixture.rs`.

use std::fs;
use std::path::PathBuf;

use serde_json::Value;
use sha2::{Digest, Sha256};

use super::*;

fn fixture() -> Value {
    serde_json::from_str(include_str!("../../../../../packages/domain-contract/fixtures/sealed-file.json")).unwrap()
}

fn content(size: usize) -> Vec<u8> {
    (0..size).map(|i| (i * 31 + (i >> 8) + 7) as u8).collect()
}

fn hex(bytes: &[u8]) -> String {
    data_encoding::HEXLOWER.encode(bytes)
}

fn seal(mut sealer: FileSealer, plain: &[u8], chunk: usize) -> (FileEntry, Vec<u8>) {
    let mut out = Vec::new();
    for part in plain.chunks(chunk) {
        sealer.update(part, &mut out).unwrap();
    }
    (sealer.finish(&mut out).unwrap(), out)
}

fn open(entry: &FileEntry, stored: &[u8], chunk: usize) -> Result<Vec<u8>, FileError> {
    let mut opener = FileOpener::new(entry, stored.len() as u64)?;
    let mut out = Vec::new();
    for part in stored.chunks(chunk) {
        opener.update(part, &mut out)?;
    }
    opener.finish().map(|()| out)
}

struct Folder(PathBuf);

impl Folder {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!("exp-sealed-file-{}", hex(&random_bytes::<8>())));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
    fn names(&self) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(&self.0).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
        names.sort();
        names
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn seals_every_fixture_file_byte_for_byte() {
    let folder = Folder::new();
    let fx = fixture();
    let cases = fx["fileCases"].as_array().unwrap();
    assert!(!cases.is_empty());
    for case in cases {
        let name = case["name"].as_str().unwrap();
        let bytes = |field: &str| b64url_decode(case[field].as_str().unwrap()).unwrap();
        let sealer = || FileSealer::with(bytes("key").try_into().unwrap(), bytes("fileId").try_into().unwrap());
        let plain = content(case["size"].as_u64().unwrap() as usize);
        let check = |entry: FileEntry, sealed: &[u8]| {
            assert_eq!(sealed.len() as u64, case["sealedBytes"].as_u64().unwrap(), "{name}");
            assert_eq!(sealed.len() as u64, sealed_file_bytes(entry.size), "{name}");
            assert_eq!(hex(&Sha256::digest(sealed)), case["sealedSha256"].as_str().unwrap(), "{name}");
            if let Some(short) = case.get("sealed") {
                assert_eq!(hex(sealed), short.as_str().unwrap(), "{name}");
            }
            assert_eq!(entry.key, case["key"].as_str().unwrap());
            assert_eq!(entry.file_id, case["fileId"].as_str().unwrap());
            assert_eq!(entry.size, plain.len() as u64);
        };
        for chunk in [1021, FILE_BLOCK_BYTES - 1, FILE_BLOCK_BYTES, FILE_BLOCK_BYTES + 1, usize::MAX] {
            let (entry, sealed) = seal(sealer(), &plain, chunk);
            check(entry, &sealed);
        }
        let (source, target) = (folder.0.join("plain"), folder.0.join("sealed"));
        fs::write(&source, &plain).unwrap();
        let entry = paths::seal_file_with(sealer(), &source, &target).unwrap();
        check(entry, &fs::read(&target).unwrap());
    }
}

#[test]
fn chunks_of_any_size_give_the_same_file() {
    for size in [0, 1, FILE_BLOCK_BYTES, FILE_BLOCK_BYTES + 1, 2 * FILE_BLOCK_BYTES] {
        let plain = content(size);
        let (entry, sealed) = seal(FileSealer::new(), &plain, 40_000);
        for chunk in [997, FILE_HEADER_BYTES, FILE_BLOCK_BYTES + FILE_TAG_BYTES, usize::MAX] {
            assert_eq!(open(&entry, &sealed, chunk).as_deref(), Ok(&plain[..]), "{size} in {chunk}");
        }
    }
    // Empty chunks change nothing.
    let mut out = Vec::new();
    let mut sealer = FileSealer::new();
    for part in [&b""[..], b"a", b"", b"b", b""] {
        sealer.update(part, &mut out).unwrap();
    }
    let entry = sealer.finish(&mut out).unwrap();
    assert_eq!(open(&entry, &out, 1).as_deref(), Ok(&b"ab"[..]));
}

#[test]
fn every_sealing_has_its_own_key_and_id() {
    let (a, sealed_a) = seal(FileSealer::new(), b"same", 9);
    let (b, sealed_b) = seal(FileSealer::new(), b"same", 9);
    assert_ne!(a.key, b.key);
    assert_ne!(a.file_id, b.file_id);
    assert_ne!(sealed_a, sealed_b);
    assert_eq!(open(&a, &sealed_b, 9), Err(FileError::WrongFile));
}

#[test]
fn a_refused_opener_stays_refused_and_opens_nothing_early() {
    let (entry, sealed) = seal(FileSealer::new(), &content(100), 100);
    let mut changed = sealed.clone();
    changed[30] ^= 1;
    let mut opener = FileOpener::new(&entry, changed.len() as u64).unwrap();
    let mut out = Vec::new();
    assert_eq!(opener.update(&changed, &mut out), Err(FileError::Refused));
    assert_eq!(opener.update(&sealed, &mut out), Err(FileError::Refused));
    assert!(out.is_empty());
    assert_eq!(opener.finish(), Err(FileError::Refused));

    // The length is compared before a block is opened.
    let mut opener = FileOpener::new(&entry, sealed.len() as u64 + 1).unwrap();
    assert_eq!(opener.update(&sealed, &mut out), Err(FileError::Length));
    assert!(out.is_empty());
    // Fewer or more bytes than announced.
    let mut opener = FileOpener::new(&entry, sealed.len() as u64).unwrap();
    opener.update(&sealed[..sealed.len() - 1], &mut out).unwrap();
    assert!(out.is_empty());
    assert_eq!(opener.finish(), Err(FileError::Length));
    let mut opener = FileOpener::new(&entry, sealed.len() as u64).unwrap();
    opener.update(&sealed, &mut out).unwrap();
    assert_eq!(opener.update(&[0], &mut out), Err(FileError::Length));
    // Nothing at all.
    assert_eq!(FileOpener::new(&entry, 0).unwrap().finish(), Err(FileError::Malformed));
}

#[test]
fn a_file_above_the_limit_is_not_sealed() {
    let mut sealer = FileSealer::new();
    sealer.size = MAX_FILE_BYTES - 1;
    let mut out = Vec::new();
    sealer.update(b"a", &mut out).unwrap();
    assert_eq!(sealer.update(b"b", &mut out), Err(FileError::TooLarge));
    assert_eq!(sealer.update(b"", &mut out), Err(FileError::TooLarge));
    assert_eq!(sealer.finish(&mut out), Err(FileError::TooLarge));

    let folder = Folder::new();
    let source = folder.0.join("big");
    fs::File::create(&source).unwrap().set_len(MAX_FILE_BYTES + 1).unwrap();
    assert_eq!(seal_file(&source, &folder.0.join("sealed")), Err(FileError::TooLarge));
    assert_eq!(folder.names(), ["big"]);
}

#[test]
fn a_path_holds_the_whole_file_or_what_it_held_before() {
    let folder = Folder::new();
    let at = |name: &str| folder.0.join(name);
    fs::write(at("plain"), content(FILE_BLOCK_BYTES + 9)).unwrap();
    let entry = seal_file(&at("plain"), &at("sealed")).unwrap();
    open_file(&entry, &at("sealed"), &at("opened")).unwrap();
    assert_eq!(fs::read(at("opened")).unwrap(), content(FILE_BLOCK_BYTES + 9));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(fs::metadata(at("opened")).unwrap().permissions().mode() & 0o777, 0o600);
    }

    // The last block fails after the first one opened: no new file, the old one stays.
    let mut changed = fs::read(at("sealed")).unwrap();
    *changed.last_mut().unwrap() ^= 1;
    fs::write(at("changed"), &changed).unwrap();
    assert_eq!(open_file(&entry, &at("changed"), &at("never")), Err(FileError::Refused));
    fs::write(at("old"), b"old").unwrap();
    assert_eq!(open_file(&entry, &at("changed"), &at("old")), Err(FileError::Refused));
    assert_eq!(fs::read(at("old")).unwrap(), b"old");
    open_file(&entry, &at("sealed"), &at("old")).unwrap();
    assert_eq!(fs::read(at("old")).unwrap(), content(FILE_BLOCK_BYTES + 9));

    // A target that cannot be written, a source that is not there, one path for both.
    fs::create_dir(at("folder")).unwrap();
    assert!(matches!(open_file(&entry, &at("sealed"), &at("folder")), Err(FileError::Io(_))));
    assert!(matches!(open_file(&entry, &at("sealed"), &at("missing").join("a")), Err(FileError::Io(_))));
    assert!(matches!(seal_file(&at("missing"), &at("never")), Err(FileError::Io(_))));
    assert!(matches!(seal_file(&at("plain"), &at("plain")), Err(FileError::Io(_))));
    assert_eq!(fs::read(at("plain")).unwrap(), content(FILE_BLOCK_BYTES + 9));
    assert_eq!(folder.names(), ["changed", "folder", "old", "opened", "plain", "sealed"]);
}

#[test]
fn no_text_shows_a_key() {
    let (entry, _) = seal(FileSealer::new(), b"x", 1);
    let shown = format!("{entry:?} {entry:#?}");
    assert!(shown.contains(&entry.file_id) && !shown.contains(&entry.key));
    let bad = FileEntry { key: "secret-but-short".into(), ..entry };
    let refused = FileOpener::new(&bad, 42).err().unwrap();
    assert_eq!(refused, FileError::Malformed);
    assert!(!format!("{refused} {refused:?}").contains("secret"));
}
