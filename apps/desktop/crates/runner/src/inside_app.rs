//! #EXP-2939: the desktop app's own program as this computer's service.
//! The app brings the service with it: nothing to download, the app's
//! signature (macOS asks for the screen once, for Exponential), and one
//! update for both. `exp-desktop daemon` is `exponential daemon` in every
//! other way.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use runner_core::host;
use updater::install::{classify, Install, LaunchEnv, NotTheUsers};

use crate::self_update::{BinaryStamp, UpdateCheck};

static VERSION: OnceLock<&str> = OnceLock::new();
/// The program this process started from: the open app updates it too.
static STARTED: OnceLock<BinaryStamp> = OnceLock::new();

/// Which program [`crate::background`]'s service is when the app brought it
/// (`exponential daemon install` removes it: the service is the CLI then).
const PROGRAM_FILE: &str = "service-program";

/// This process is the desktop app's program, at `version`. First thing in
/// its `main`; the staging app never says so (the service is one per user).
pub fn enter(version: &'static str) {
    let _ = VERSION.set(version);
    host::enter_app();
    // An AppImage's own binary is in a mount that ends with the process.
    if let Install::AppImage(image) = classify(&LaunchEnv::current()) {
        host::set_program(image);
    }
    let _ = STARTED.set(BinaryStamp::now());
}

/// This process is an app that never is this computer's service: a staging
/// build beside the released one. The service and its switch are the other's.
pub fn stay_out() {
    STAY_OUT.store(true, std::sync::atomic::Ordering::SeqCst);
}

/// Whether this computer's service is none of this process's business.
pub(crate) fn stays_out() -> bool {
    api::data_dir_override().is_some() || STAY_OUT.load(std::sync::atomic::Ordering::SeqCst)
}

static STAY_OUT: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// What the service has to know before it looks for an update itself: the
/// app already installed one, or it is open and will.
pub fn update_by_app() -> Option<UpdateCheck> {
    let version = version()?;
    if STARTED.get().is_some_and(BinaryStamp::replaced) {
        return Some(UpdateCheck::Available { version: "the app's new version".to_string() });
    }
    crate::background::any_open(&api::default_data_dir()).then(|| UpdateCheck::UpToDate { latest: version.to_string() })
}

/// The app's version when this process is its program.
pub fn version() -> Option<&'static str> {
    VERSION.get().copied()
}

/// The path the system can start this app's program from later; `None` = it
/// can't be the service (a dev build, a test instance, a disk image).
pub fn program() -> Option<PathBuf> {
    version()?;
    program_of(&LaunchEnv::current())
}

fn program_of(env: &LaunchEnv) -> Option<PathBuf> {
    match classify(env) {
        Install::AppImage(program) | Install::Binary(program) => Some(program),
        // Only Linux has fixed install paths.
        Install::NotTheUsers(NotTheUsers::OutsideInstallPaths) if !cfg!(target_os = "linux") => {
            env.exe.clone().filter(|exe| stays(exe))
        }
        Install::NotTheUsers(_) => None,
    }
}

/// macOS runs an app opened from its disk image or straight from Downloads
/// at a path that is gone later. On Windows the app is one file, put
/// anywhere: only where no other user of the computer can replace it.
fn stays(exe: &Path) -> bool {
    if cfg!(windows) {
        let folders = ["USERPROFILE", "ProgramFiles", "ProgramW6432", "ProgramFiles(x86)"];
        let folders: Vec<String> = folders.iter().filter_map(|name| std::env::var(name).ok()).collect();
        return inside_one_of(&exe.to_string_lossy(), &folders);
    }
    let bundled = exe.ancestors().any(|dir| dir.extension().is_some_and(|ext| ext == "app"));
    !cfg!(target_os = "macos") || (bundled && !exe.starts_with("/Volumes") && !exe.components().any(|part| part.as_os_str() == "AppTranslocation"))
}

/// Is the Windows path `file` below one of `folders`?
fn inside_one_of(file: &str, folders: &[String]) -> bool {
    let parts = |path: &str| -> Vec<String> {
        let path = path.strip_prefix(r"\\?\").unwrap_or(path);
        path.split(['\\', '/']).filter(|part| !part.is_empty()).map(str::to_lowercase).collect()
    };
    let file = parts(file);
    let below = |folder: &String| {
        let folder = parts(folder);
        // More than a drive.
        folder.len() > 1 && file.len() > folder.len() && file.starts_with(&folder)
    };
    !file.iter().any(|part| part == "..") && folders.iter().any(below)
}

/// Whether the service the app brought has to follow it to `program`: the
/// app was moved.
pub fn moved(data_dir: &Path, program: &Path) -> bool {
    let brought = std::fs::read_to_string(data_dir.join(PROGRAM_FILE)).ok();
    brought.is_some_and(|brought| Path::new(&brought) != program && !Path::new(&brought).exists())
}

/// Remembers whose program the service is.
pub fn note_program(data_dir: &Path, program: &Path) {
    let file = data_dir.join(PROGRAM_FILE);
    let noted = if version().is_some() {
        std::fs::write(&file, program.to_string_lossy().as_bytes())
    } else {
        std::fs::remove_file(&file).or_else(|err| if err.kind() == std::io::ErrorKind::NotFound { Ok(()) } else { Err(err) })
    };
    if let Err(err) = noted {
        log::warn!("{}: {err}", file.display());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env(exe: &str) -> LaunchEnv {
        LaunchEnv { exe: Some(exe.into()), ..Default::default() }
    }

    #[test]
    fn only_an_installed_app_is_the_service() {
        if cfg!(target_os = "macos") {
            let inside = "Exponential.app/Contents/MacOS/exp-desktop";
            assert!(program_of(&env(&format!("/Applications/{inside}"))).is_some());
            assert_eq!(program_of(&env(&format!("/Volumes/Exponential/{inside}"))), None);
            assert_eq!(program_of(&env(&format!("/private/var/folders/x/AppTranslocation/ID/d/{inside}"))), None);
            assert_eq!(program_of(&env("/src/target/release/exp-desktop")), None);
        }
        if cfg!(target_os = "linux") {
            let image = PathBuf::from("/home/a/Exponential.AppImage");
            let mounted = LaunchEnv { appimage: Some(image.clone()), appdir: Some("/tmp/.mount_x".into()), ..env("/tmp/.mount_x/usr/bin/exp-desktop") };
            assert_eq!(program_of(&mounted), Some(image));
            assert_eq!(program_of(&env("/src/target/release/exp-desktop")), None);
        }
        let installed = env("/Applications/Exponential.app/Contents/MacOS/exp-desktop");
        assert_eq!(program_of(&LaunchEnv { debug_build: true, ..installed.clone() }), None);
        assert_eq!(program_of(&LaunchEnv { data_dir_override: Some("/tmp/x".into()), ..installed }), None);
    }

    #[test]
    fn on_windows_only_where_no_other_user_can_replace_it() {
        let folders = [r"C:\Users\ann".to_string(), r"C:\Program Files".to_string(), String::new(), r"D:\".to_string()];
        let ok = |file: &str| inside_one_of(file, &folders);
        assert!(ok(r"C:\Users\ann\Downloads\Exponential.exe"));
        assert!(ok(r"\\?\c:\users\Ann\AppData\Local\Exponential.exe"));
        assert!(ok(r"C:\Program Files\Exponential\Exponential.exe"));
        assert!(!ok(r"C:\Users\Public\Exponential.exe"));
        assert!(!ok(r"C:\Users\anna\Exponential.exe"));
        assert!(!ok(r"C:\Users\ann\..\Public\Exponential.exe"));
        assert!(!ok(r"C:\Tools\Exponential.exe"));
        assert!(!ok(r"D:\Exponential.exe"));
    }

    #[test]
    fn a_moved_app_takes_its_service_along() {
        let dir = std::env::temp_dir().join(format!("exp-inside-app-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (old, new) = (dir.join("old"), dir.join("new"));
        std::fs::write(&old, "").unwrap();
        assert!(!moved(&dir, &new), "the CLI's service stays the CLI's");
        std::fs::write(dir.join(PROGRAM_FILE), old.to_str().unwrap()).unwrap();
        assert!(!moved(&dir, &old));
        assert!(!moved(&dir, &new), "a second copy of the app takes nothing over");
        std::fs::remove_file(&old).unwrap();
        assert!(moved(&dir, &new));
        std::fs::remove_dir_all(dir).unwrap();
    }
}
