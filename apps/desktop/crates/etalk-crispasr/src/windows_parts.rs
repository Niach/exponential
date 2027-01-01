//! What the pinned Windows libraries need that a fresh Windows may lack.
//! ARC-Setup.exe puts Microsoft's four Visual C++ files beside the program;
//! everybody else needs Microsoft's own installer once.

use std::path::Path;

/// A part of Windows without which no speech library loads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Missing {
    /// Microsoft's Visual C++ runtime.
    VisualCpp,
    /// Media Foundation: the "N" editions of Windows come without it.
    MediaFeatures,
}

impl Missing {
    /// Why nothing loads, for a log and a doctor.
    pub fn why(self) -> String {
        match self {
            Missing::VisualCpp => format!("Microsoft's Visual C++ runtime is missing, install it from {}", self.link()),
            Missing::MediaFeatures => "Windows' Media Feature Pack is missing, add it in Windows' settings under Optional features".into(),
        }
    }

    /// Where the person gets it.
    pub fn link(self) -> &'static str {
        match self {
            Missing::VisualCpp => "https://aka.ms/vs/17/release/vc_redist.x64.exe",
            Missing::MediaFeatures => "ms-settings:optionalfeatures",
        }
    }
}

/// Each needs only the ones before it.
#[cfg_attr(not(windows), allow(dead_code))]
const VISUAL_CPP: [&str; 4] = ["vcruntime140.dll", "vcruntime140_1.dll", "msvcp140.dll", "vcomp140.dll"];
#[cfg_attr(not(windows), allow(dead_code))]
const MEDIA: [&str; 2] = ["mfplat.dll", "mfreadwrite.dll"];

#[cfg_attr(not(windows), allow(dead_code))]
fn all_in(dir: &Path, names: &[&str]) -> bool {
    names.iter().all(|name| dir.join(name).is_file())
}

/// Of the program's folder and System32.
#[cfg_attr(not(windows), allow(dead_code))]
fn missing_in(program: Option<&Path>, system: &Path) -> Option<Missing> {
    if !all_in(system, &VISUAL_CPP) && !program.is_some_and(|dir| all_in(dir, &VISUAL_CPP)) {
        Some(Missing::VisualCpp)
    } else if !all_in(system, &MEDIA) {
        Some(Missing::MediaFeatures)
    } else {
        None
    }
}

/// The folder of the running program.
#[cfg(windows)]
fn program_dir() -> Option<std::path::PathBuf> {
    Some(std::env::current_exe().ok()?.parent()?.to_path_buf())
}

/// What is missing right now; nothing outside Windows.
pub fn missing() -> Option<Missing> {
    #[cfg(windows)]
    {
        let system = std::path::PathBuf::from(std::env::var_os("SystemRoot")?).join("System32");
        missing_in(program_dir().as_deref(), &system)
    }
    #[cfg(not(windows))]
    None
}

/// Loads the four files beside the program, when all are there: Windows looks
/// for what a library needs in the library's folder, in System32 and then in
/// the PATH, never in the program's, but takes what is loaded already.
#[cfg(windows)]
pub(crate) fn load_own() {
    use libloading::os::windows::{Library, LOAD_WITH_ALTERED_SEARCH_PATH};
    static ONCE: std::sync::Once = std::sync::Once::new();
    let Some(dir) = program_dir().filter(|dir| all_in(dir, &VISUAL_CPP)) else { return };
    ONCE.call_once(|| {
        for name in VISUAL_CPP {
            // SAFETY: Microsoft's runtime, by full path from the folder the
            // running program itself came from.
            match unsafe { Library::load_with_flags(dir.join(name), LOAD_WITH_ALTERED_SEARCH_PATH) } {
                // For as long as the program runs.
                Ok(library) => std::mem::forget(library),
                Err(err) => eprintln!("load {name} beside the program: {err}"),
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fresh_windows_lacks_the_visual_cpp_runtime() {
        let root = std::env::temp_dir().join(format!("windows-parts-{}", std::process::id()));
        let (program, system) = (root.join("program"), root.join("system"));
        std::fs::create_dir_all(&program).unwrap();
        std::fs::create_dir_all(&system).unwrap();
        let put = |dir: &Path, names: &[&str]| names.iter().for_each(|name| std::fs::write(dir.join(name), "").unwrap());
        let now = || missing_in(Some(&program), &system);

        put(&system, &MEDIA);
        put(&system, &VISUAL_CPP[..3]);
        assert_eq!(now(), Some(Missing::VisualCpp), "one file short");
        put(&program, &VISUAL_CPP[..3]);
        assert_eq!(now(), Some(Missing::VisualCpp), "one set has to be whole");
        put(&program, &VISUAL_CPP);
        assert_eq!(now(), None, "ARC-Setup.exe put them beside the program");
        assert_eq!(missing_in(None, &system), Some(Missing::VisualCpp));
        put(&system, &VISUAL_CPP);
        assert_eq!(missing_in(None, &system), None, "Microsoft's installer ran");
        std::fs::remove_file(system.join(MEDIA[0])).unwrap();
        assert_eq!(now(), Some(Missing::MediaFeatures), "an N edition");
        std::fs::remove_dir_all(&root).unwrap();
        #[cfg(not(windows))]
        assert_eq!(missing(), None);
    }
}
