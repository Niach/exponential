//! #EXP-2818: screen memory lives in the desktop app's memory only
//! (`epilot-screen`). A build before that kept the last ten minutes of the
//! screen as plain files under the data dir (`screen/`, `screen.sqlite` and
//! its side files), which every agent run on the machine could read. They
//! are deleted first thing when the app or the background service starts:
//! not from the voice tray, which a start without a speaker or a host never
//! reaches, and which the service does not have at all.

use std::path::Path;

/// What the log and the doctor say while some of the old files remain.
pub const NOT_REMOVED: &str = "Old screen memory files could not be removed";

/// Delete the old plain store under `data_dir`. `false` = some of it is
/// still there (the crate logged each file it could not delete).
pub fn purge(data_dir: &Path) -> bool {
    if !epilot_screen::leftover(data_dir) {
        return true;
    }
    epilot_screen::purge(data_dir);
    let gone = !epilot_screen::leftover(data_dir);
    if gone {
        log::info!("the plain screen memory files of an older version were deleted");
    } else {
        log::warn!("{NOT_REMOVED}: {} (screen, screen.sqlite*)", data_dir.display());
    }
    gone
}

/// The doctor's line while any old file remains (it tries once more first).
pub fn doctor_line(data_dir: &Path) -> Option<String> {
    (!purge(data_dir)).then(|| format!("{NOT_REMOVED}: delete `screen` and `screen.sqlite*` in {} by hand.", data_dir.display()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    /// A fresh directory under the system temp dir, removed on drop.
    struct Scratch(std::path::PathBuf);

    impl Scratch {
        fn new(tag: &str) -> Scratch {
            let dir = std::env::temp_dir().join(format!("exp-old-screen-{tag}-{}", uuid::Uuid::new_v4().simple()));
            fs::create_dir_all(&dir).unwrap();
            Scratch(dir)
        }

        fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn old_store(dir: &Path) {
        let hour = dir.join("screen").join("20261028-10");
        fs::create_dir_all(&hour).unwrap();
        fs::write(hour.join("1793181620000-1.webp"), b"RIFF an old frame").unwrap();
        for suffix in ["", "-wal", "-shm", "-journal"] {
            fs::write(dir.join(format!("screen.sqlite{suffix}")), b"a window title").unwrap();
        }
    }

    fn names(dir: &Path) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(dir).unwrap().flatten().map(|entry| entry.file_name().to_string_lossy().into_owned()).collect();
        names.sort();
        names
    }

    /// The start of the app or the service, with no speaker, no host, no
    /// tray and the switch never read: the old store is gone, the rest of
    /// the data dir stays, and the doctor has nothing to say.
    #[test]
    fn the_old_store_is_gone_after_a_start_without_a_speaker_or_a_host() {
        let dir = Scratch::new("start");
        fs::write(dir.path().join("voice-tray.json"), b"{}").unwrap();
        old_store(dir.path());
        assert!(purge(dir.path()));
        assert_eq!(names(dir.path()), ["voice-tray.json"]);
        assert_eq!(doctor_line(dir.path()), None);
        // Nothing there: nothing to do.
        assert!(purge(dir.path()));
    }

    /// A file that cannot be deleted is said, once in the doctor, until it
    /// is gone.
    #[cfg(unix)]
    #[test]
    fn the_doctor_says_so_while_an_old_file_remains() {
        use std::os::unix::fs::PermissionsExt;
        let dir = Scratch::new("locked");
        old_store(dir.path());
        let hour = dir.path().join("screen").join("20261028-10");
        fs::set_permissions(&hour, fs::Permissions::from_mode(0o500)).unwrap();
        let line = doctor_line(dir.path());
        // Root deletes it anyway: nothing to say then.
        if hour.exists() {
            let line = line.expect("a line while the frame remains");
            assert!(line.starts_with(NOT_REMOVED), "{line}");
            assert!(!line.contains("webp") && !line.contains("title"), "names the place, never content: {line}");
            fs::set_permissions(&hour, fs::Permissions::from_mode(0o700)).unwrap();
        }
        assert_eq!(doctor_line(dir.path()), None);
        assert!(!dir.path().join("screen").exists());
    }
}
