//! The connectors' files: folders only the person's user may open (0700),
//! files only it may read (0600), each written whole or not at all.

use std::fs;
use std::io::{self, Read, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

use serde::{de::DeserializeOwned, Serialize};

/// `$XDG_DATA_HOME/arcos/connectors`.
pub fn default_dir() -> Option<PathBuf> {
    let absolute = |name: &str| std::env::var_os(name).map(PathBuf::from).filter(|p| p.is_absolute());
    let data = absolute("XDG_DATA_HOME").or_else(|| absolute("HOME").map(|h| h.join(".local").join("share")))?;
    Some(data.join("arcos").join("connectors"))
}

/// Makes `dir` (and what is missing above it), closed to everyone else.
pub fn private_dir(dir: &Path) -> io::Result<()> {
    fs::DirBuilder::new().recursive(true).mode(0o700).create(dir)?;
    fs::set_permissions(dir, fs::Permissions::from_mode(0o700))
}

pub fn write_json(path: &Path, value: &impl Serialize) -> io::Result<()> {
    let bytes = serde_json::to_vec(value)?;
    let staging = path.with_extension("tmp");
    let _ = fs::remove_file(&staging);
    let mut file = fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&staging)?;
    file.write_all(&bytes)?;
    file.sync_data()?;
    fs::rename(&staging, path)
}

/// `Ok(None)` = there is no such file.
pub fn read_json<T: DeserializeOwned>(path: &Path) -> io::Result<Option<T>> {
    match fs::read(path) {
        Ok(bytes) => Ok(Some(serde_json::from_slice(&bytes)?)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

pub fn remove(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

pub fn remove_dir(dir: &Path) -> io::Result<()> {
    match fs::remove_dir_all(dir) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

/// 32 random hex digits.
pub fn random_id() -> io::Result<String> {
    let mut bytes = [0u8; 16];
    fs::File::open("/dev/urandom")?.read_exact(&mut bytes)?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

/// Is `id` one of [`random_id`]'s (and so a safe file name)?
pub fn is_id(id: &str) -> bool {
    id.len() == 32 && id.bytes().all(|b| b.is_ascii_hexdigit())
}

/// A file name out of someone else's mail: no folders, no hidden file,
/// nothing a terminal or a list could be fooled with.
pub fn safe_name(name: &str) -> String {
    let name: String = crate::mail::read::visible(name).chars().map(|c| if matches!(c, '/' | '\\' | '\n' | '\t' | ':') { '_' } else { c }).collect();
    let name = name.trim().trim_start_matches('.').trim();
    let mut out = String::new();
    for c in name.chars() {
        if out.len() + c.len_utf8() > 200 {
            break;
        }
        out.push(c);
    }
    if out.is_empty() { "attachment".into() } else { out }
}

/// Creates a new file called `name` in `folder`, "name (2)" when it is
/// taken: nothing there is replaced, and no link is followed.
pub fn create_beside(folder: &Path, name: &str) -> io::Result<(fs::File, PathBuf)> {
    let name = safe_name(name);
    let (stem, ext) = match name.rsplit_once('.') {
        Some((stem, ext)) if !stem.is_empty() && ext.len() <= 10 => (stem.to_string(), format!(".{ext}")),
        _ => (name.clone(), String::new()),
    };
    for n in 1..1000 {
        let path = folder.join(if n == 1 { name.clone() } else { format!("{stem} ({n}){ext}") });
        match fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&path) {
            Ok(file) => return Ok((file, path)),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e),
        }
    }
    Err(io::ErrorKind::AlreadyExists.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_are_the_persons_alone() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join("a").join("b");
        private_dir(&dir).unwrap();
        write_json(&dir.join("x.json"), &1).unwrap();
        let mode = |p: &Path| fs::metadata(p).unwrap().permissions().mode() & 0o777;
        assert_eq!((mode(&dir), mode(&root.path().join("a")), mode(&dir.join("x.json"))), (0o700, 0o700, 0o600));
        assert_eq!(read_json::<i32>(&dir.join("x.json")).unwrap(), Some(1));
        assert_eq!(read_json::<i32>(&dir.join("y.json")).unwrap(), None);
    }

    #[test]
    fn a_saved_file_keeps_to_its_folder_and_replaces_nothing() {
        let dir = tempfile::tempdir().unwrap();
        for (name, safe) in [("../../.bashrc", "_.._.bashrc"), (".profile", "profile"), ("", "attachment"), ("a\u{202e}gpj.exe", "agpj.exe"), ("a\u{0}b\n", "ab_")] {
            assert_eq!(safe_name(name), safe);
        }
        assert!(safe_name(&"ä".repeat(500)).len() <= 200);
        std::os::unix::fs::symlink("/nonexistent/target", dir.path().join("plan.pdf")).unwrap();
        let (_, first) = create_beside(dir.path(), "plan.pdf").unwrap();
        let (_, second) = create_beside(dir.path(), "plan.pdf").unwrap();
        assert_eq!((first, second), (dir.path().join("plan (2).pdf"), dir.path().join("plan (3).pdf")));
    }

    #[test]
    fn ids_are_file_names() {
        let id = random_id().unwrap();
        assert!(is_id(&id) && id != random_id().unwrap());
        assert!(!is_id("../etc/passwd") && !is_id(""));
    }
}
