//! #ARC-46: what a start may leave out because it passed here before. The
//! models process leaves after a quiet while, and the next question waits for
//! its return: hashing the models and testing the voice are most of that.
//! Only for model files, which are data; the runtime's libraries are hashed
//! every time ([`crate::runtime`]).

use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use etalk_crispasr::artifact::{self, Artifact};

/// A part's note: what passed. It is taken off the disk before the part loads
/// and only comes back once the part has worked, so a part that fails, also
/// with the whole process, is checked in full the next time.
pub(crate) struct Checked {
    path: PathBuf,
    /// `None` = the files can't be told apart: checked every time.
    state: Option<String>,
}

impl Checked {
    /// `models` of `dir`, and `with` what else they were tested (the card).
    pub(crate) fn new(data_dir: &Path, part: &str, dir: &Path, models: &[Artifact], with: &str) -> Self {
        Checked { path: data_dir.join("talk").join(format!("checked-{part}.txt")), state: state(dir, models, with) }
    }

    /// Whether exactly this passed before; the note is gone then.
    pub(crate) fn take(&self) -> bool {
        let passed = self.state.is_some() && std::fs::read_to_string(&self.path).ok() == self.state;
        std::fs::remove_file(&self.path).map_or_else(|err| err.kind() == std::io::ErrorKind::NotFound, |()| true) && passed
    }

    /// It worked.
    pub(crate) fn keep(self) {
        let Some(state) = self.state else { return };
        let fresh = self.path.with_extension(format!("{}.new", std::process::id()));
        if let Err(err) = std::fs::write(&fresh, state).and_then(|()| std::fs::rename(&fresh, &self.path)) {
            eprintln!("could not note what was checked: {err}");
        }
    }
}

/// Each file's path, size, times of its last change, number and pinned hash.
fn state(dir: &Path, models: &[Artifact], with: &str) -> Option<String> {
    let mut state = format!("{with}\n");
    for model in models {
        if !artifact::is_ready(dir, model) {
            return None;
        }
        for (_, name) in model.keep {
            let path = dir.join(name);
            let about = std::fs::symlink_metadata(&path).ok().filter(|about| about.is_file())?;
            let changed = about.modified().ok()?.duration_since(UNIX_EPOCH).ok()?.as_nanos();
            // The time of a file's change can be set; the system's own can't.
            #[cfg(unix)]
            let (file, known) = {
                use std::os::unix::fs::MetadataExt;
                (about.ino(), format!("{}.{:09}", about.ctime(), about.ctime_nsec()))
            };
            #[cfg(not(unix))]
            let (file, known) = (0, "-");
            state += &format!("{} | {} | {changed} | {known} | {file} | {}\n", path.display(), about.len(), model.sha256);
        }
    }
    Some(state)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_what_worked_is_left_out_the_next_time() {
        let data = std::env::temp_dir().join(format!("speech-checked-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&data);
        let dir = data.join("talk");
        std::fs::create_dir_all(&dir).unwrap();
        let checked = |state: &str| Checked { path: dir.join("checked-x.txt"), state: Some(state.into()) };
        assert!(!checked("a").take(), "never checked");
        checked("a").keep();
        assert!(checked("a").take());
        assert!(!checked("a").take(), "it is in use, or that failed");
        checked("a").keep();
        assert!(!checked("b").take(), "another card, or another file");
        assert!(!checked("a").take());
        Checked { path: dir.join("checked-x.txt"), state: None }.keep();
        assert!(!Checked { path: dir.join("checked-x.txt"), state: None }.take());
        // Not downloaded: nothing to go by.
        assert_eq!(state(&dir, &crate::listener::MODELS, ""), None);
        std::fs::remove_dir_all(&data).unwrap();
    }
}
