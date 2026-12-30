//! #ARC-46: how much memory the graphics card has free. A game or another big
//! program may use the card at the same time; the speech models only stay out
//! of it while there is too little room for them.

/// The most the models process had on the card (an RTX 4090, CUDA, CrispASR
/// 0.8.55, 2026-12-30), its 0.4 GB for CUDA itself included. The voice: 4020
/// MiB while it loads and in its longest sentences, 3280 MiB between them.
pub(crate) const VOICE: u64 = 4_220_000_000;
/// The recognizer: 1670 MiB over 36 s of sound (1298 over 9 s, 2166 over 73 s).
/// Both together: 4520 MiB over the same 36 s.
pub(crate) const RECOGNIZER: u64 = 1_760_000_000;
/// What another program may take after this one looked.
pub(crate) const RESERVE: u64 = 500_000_000;

/// Whether the card has room for `most` bytes: `Err` = what to tell the
/// person. A card that can't be asked has (its driver says no by itself).
pub(crate) fn room_for(most: u64) -> Result<(), String> {
    check(most, imp::free())
}

/// The same with the `free` bytes known.
pub(crate) fn check(most: u64, free: Option<u64>) -> Result<(), String> {
    match free {
        Some(free) if free < most + RESERVE => Err(format!("only {} of graphics memory is free, it needs {}", gb(free), gb(most + RESERVE))),
        _ => Ok(()),
    }
}

/// The free memory, for the log.
pub(crate) fn free() -> String {
    imp::free().map_or_else(|| "unknown".into(), gb)
}

fn gb(bytes: u64) -> String {
    format!("{:.1} GB", bytes as f64 / 1e9)
}

#[cfg(any(target_os = "linux", windows))]
mod imp {
    use std::ffi::{c_int, c_uint, c_void};
    use std::sync::OnceLock;

    /// The NVIDIA driver's own library: unlike CUDA it takes no memory on the
    /// card to ask.
    #[cfg(target_os = "linux")]
    const LIBRARY: &str = "libnvidia-ml.so.1";
    #[cfg(windows)]
    const LIBRARY: &str = "nvml.dll";

    /// `nvmlMemory_t`.
    #[repr(C)]
    #[derive(Default)]
    struct Memory {
        total: u64,
        free: u64,
        used: u64,
    }

    type Device = *mut c_void;

    struct Nvml {
        count: unsafe extern "C" fn(*mut c_uint) -> c_int,
        device: unsafe extern "C" fn(c_uint, *mut Device) -> c_int,
        memory: unsafe extern "C" fn(Device, *mut Memory) -> c_int,
        _library: libloading::Library,
    }

    #[cfg(target_os = "linux")]
    fn open() -> Option<libloading::Library> {
        // SAFETY: the driver's library, which has no side effects on loading.
        unsafe { libloading::Library::new(LIBRARY) }.ok()
    }

    #[cfg(windows)]
    fn open() -> Option<libloading::Library> {
        use libloading::os::windows::{Library, LOAD_LIBRARY_SEARCH_SYSTEM32};
        // SAFETY: as on Linux; only the system's own directory is searched.
        unsafe { Library::load_with_flags(LIBRARY, LOAD_LIBRARY_SEARCH_SYSTEM32) }.ok().map(Into::into)
    }

    fn nvml() -> Option<&'static Nvml> {
        static NVML: OnceLock<Option<Nvml>> = OnceLock::new();
        NVML.get_or_init(|| {
            let library = open()?;
            // SAFETY: the signatures are nvml.h's.
            unsafe {
                let init: unsafe extern "C" fn() -> c_int = *library.get(b"nvmlInit_v2\0").ok()?;
                let nvml = Nvml {
                    count: *library.get(b"nvmlDeviceGetCount_v2\0").ok()?,
                    device: *library.get(b"nvmlDeviceGetHandleByIndex_v2\0").ok()?,
                    memory: *library.get(b"nvmlDeviceGetMemoryInfo\0").ok()?,
                    _library: library,
                };
                (init() == 0).then_some(nvml)
            }
        })
        .as_ref()
    }

    /// Of the card with the most: the one the voice takes.
    pub fn free() -> Option<u64> {
        let nvml = nvml()?;
        let mut cards = 0;
        // SAFETY: each call only writes what it is given.
        unsafe {
            if (nvml.count)(&mut cards) != 0 {
                return None;
            }
            (0..cards)
                .filter_map(|card| {
                    let (mut device, mut memory) = (std::ptr::null_mut(), Memory::default());
                    ((nvml.device)(card, &mut device) == 0 && (nvml.memory)(device, &mut memory) == 0).then_some(memory.free)
                })
                .max()
        }
    }
}

#[cfg(not(any(target_os = "linux", windows)))]
mod imp {
    pub fn free() -> Option<u64> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_too_little_memory_keeps_the_models_away() {
        const GB: u64 = 1_000_000_000;
        assert_eq!(check(2 * GB, Some(3 * GB)), Ok(()), "whoever has the rest");
        assert_eq!(check(2 * GB, Some(GB)), Err("only 1.0 GB of graphics memory is free, it needs 2.5 GB".into()));
        assert_eq!(check(2 * GB, None), Ok(()), "a card that can't be asked");
    }
}
