//! NEW-78: the ONE CrispASR runtime of the worker, shared by the speaker and
//! the transcriber (both builds name their libraries alike, so a process
//! loads one). Downloaded and verified on first use, then kept until exit.

use std::path::Path;
use std::sync::{Mutex, TryLockError};

use etalk_crispasr::artifact::{Artifact, Pack};
use etalk_crispasr::{artifact, Build, Runtime};

static LOADED: Mutex<Option<&'static Runtime>> = Mutex::new(None);
/// Serializes downloads (the speaker and the transcriber may both fetch the
/// same files); [`LOADED`] is never held across one, so `loaded()` and a
/// Listen's readiness check never wait on the network.
static FETCHING: Mutex<()> = Mutex::new(());

/// #NEW-80: run a model download under the runtime's lock: the speaker's
/// and the transcriber's downloads (`artifact::ensure_all` into the same
/// `talk/models` dir) never run at once.
pub fn fetching<T>(download: impl FnOnce() -> T) -> T {
    let _fetching = FETCHING.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    download()
}

/// What stays free after a download.
const SPARE: u64 = 500_000_000;

/// Whether what is still missing of `wanted` (each in its dir, all on one
/// disk) fits there; nobody's disk is filled up first. A disk that can't be
/// read is no reason to stop.
pub fn room_for(wanted: &[(&Path, &[Artifact])]) -> Result<(), String> {
    fits(wanted, wanted.first().and_then(|(dir, _)| crate::device_models::free_bytes(dir)))
}

fn fits(wanted: &[(&Path, &[Artifact])], free: Option<u64>) -> Result<(), String> {
    // An archive lies beside what is unpacked from it.
    let takes = |artifact: &Artifact| artifact.size * if artifact.pack == Pack::File { 1 } else { 4 };
    let missing: u64 = wanted.iter().flat_map(|(dir, artifacts)| artifacts.iter().filter(|artifact| !artifact::is_ready(dir, artifact))).map(takes).sum();
    match free {
        Some(free) if missing > 0 && free < missing + SPARE => Err(etalk::no_room(missing + SPARE, free)),
        _ => Ok(()),
    }
}

/// The runtime already loaded, if any.
pub fn loaded() -> Option<&'static Runtime> {
    *LOADED.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Whether `build`'s files are on disk and verified by their manifests.
pub fn is_ready(data_dir: &Path, build: Build) -> bool {
    let dir = etalk_crispasr::runtime_dir_of(data_dir, build);
    build.artifacts().iter().all(|artifact| artifact::is_ready(&dir, artifact))
}

/// Download (`progress(received, total)` over the runtime's bytes) and
/// load `build`, or return the runtime already loaded when it IS `build`.
pub fn get(data_dir: &Path, build: Build, progress: impl FnMut(u64, u64)) -> Result<&'static Runtime, String> {
    if let Some(runtime) = loaded() {
        return same_build(runtime, build);
    }
    // Before a download that would be for nothing.
    if let Some(missing) = etalk_crispasr::windows_parts::missing() {
        return Err(missing.why());
    }
    let dir = etalk_crispasr::runtime_dir_of(data_dir, build);
    // With its files here it needn't wait for a download of the voice's.
    let fetching = match FETCHING.try_lock() {
        Err(TryLockError::WouldBlock) if is_ready(data_dir, build) => None,
        Ok(fetching) => Some(fetching),
        Err(_) => Some(FETCHING.lock().unwrap_or_else(|poisoned| poisoned.into_inner())),
    };
    if let Some(_fetching) = fetching {
        // #EXP-2311: an earlier pin's files move over or go first.
        etalk_crispasr::retire_old_runtimes(data_dir, build);
        room_for(&[(&dir, build.artifacts())])?;
        artifact::ensure_all(&dir, build.artifacts(), progress).map_err(|err| err.to_string())?;
    }
    // Loading stays under the lock: a process loads ONE runtime.
    let mut loaded = LOADED.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    if let Some(runtime) = *loaded {
        return same_build(runtime, build);
    }
    // Verified again inside `load_build` (every file re-hashed before dlopen).
    let runtime: &'static Runtime = Box::leak(Box::new(Runtime::load_build(&dir, build)?));
    *loaded = Some(runtime);
    Ok(runtime)
}

fn same_build(runtime: &'static Runtime, build: Build) -> Result<&'static Runtime, String> {
    if runtime.build() == build {
        Ok(runtime)
    } else {
        Err(format!("the {:?} runtime is loaded, not the {build:?} one", runtime.build()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use etalk_crispasr::models::{PARAKEET_TDT_0_6B_V3, SILERO_VAD_V6_2};

    #[test]
    fn a_download_needs_its_room_and_some_to_spare() {
        let dir = std::env::temp_dir().join(format!("room-{}", std::process::id()));
        let models = [PARAKEET_TDT_0_6B_V3, SILERO_VAD_V6_2];
        let needed = models.iter().map(|model| model.size).sum::<u64>() + SPARE;
        assert_eq!(fits(&[(&dir, &models)], Some(needed)), Ok(()));
        assert_eq!(etalk::room_needed(&fits(&[(&dir, &models)], Some(needed - 1)).unwrap_err()), Some("1.2 GB"));
        assert_eq!(fits(&[(&dir, &models)], None), Ok(()));
        assert_eq!(fits(&[(&dir, &[])], Some(0)), Ok(()), "nothing to fetch");
        // The library and the models together.
        assert!(fits(&[(&dir, &models[..1]), (&dir, &models[1..])], Some(needed - 1)).is_err());
        let archive = Artifact { pack: Pack::TarGz, ..SILERO_VAD_V6_2 };
        assert!(fits(&[(&dir, &[archive])], Some(SPARE + 2 * archive.size)).is_err());
    }
}
