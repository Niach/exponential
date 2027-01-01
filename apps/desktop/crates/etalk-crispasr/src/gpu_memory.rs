//! What the graphics card has free right now, asked of NVIDIA's driver: for
//! the speech models (`etalk-engine`) and the interface model
//! (`genui-local`), which share the card with games and other big programs.

/// Bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Card {
    pub total: u64,
    pub free: u64,
}

/// The card with the most free; `None` = none that can be asked.
pub fn card() -> Option<Card> {
    imp::card()
}

/// Whether `free` covers `needs`: `Err` = what to tell the person. A card
/// that can't be asked does (its driver says no by itself).
pub fn check(needs: u64, free: Option<u64>) -> Result<(), String> {
    match free {
        Some(free) if free < needs => Err(format!("only {} of graphics memory is free, it needs {}", gb(free), gb(needs))),
        _ => Ok(()),
    }
}

pub fn gb(bytes: u64) -> String {
    format!("{:.1} GB", bytes as f64 / 1e9)
}

#[cfg(any(target_os = "linux", windows))]
mod imp {
    use std::ffi::{c_int, c_uint, c_void};
    use std::sync::OnceLock;

    use super::Card;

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

    pub fn card() -> Option<Card> {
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
                    ((nvml.device)(card, &mut device) == 0 && (nvml.memory)(device, &mut memory) == 0)
                        .then_some(Card { total: memory.total, free: memory.free })
                })
                .max_by_key(|card| card.free)
        }
    }
}

#[cfg(not(any(target_os = "linux", windows)))]
mod imp {
    pub fn card() -> Option<super::Card> {
        None
    }
}
