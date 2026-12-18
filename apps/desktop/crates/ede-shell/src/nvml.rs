//! #EDE-314: NVIDIA readings through the driver's own library (NVML,
//! `libnvidia-ml.so.1`, loaded at run time) instead of a `nvidia-smi`
//! process every tick: the same numbers, no fork. Without the library (no
//! NVIDIA driver) the sampler keeps to `nvidia-smi` if installed, else none.

use std::ffi::{c_char, c_int, c_uint, c_void, CStr};

use ede_widgets::gpu::{GpuReading, GpuVendor};

type Device = *mut c_void;

#[repr(C)]
#[derive(Default)]
struct Utilization {
    gpu: c_uint,
    memory: c_uint,
}

#[repr(C)]
#[derive(Default)]
struct Memory {
    total: u64,
    free: u64,
    used: u64,
}

const SUCCESS: c_int = 0;
/// `NVML_TEMPERATURE_GPU`.
const TEMPERATURE_GPU: c_int = 0;

/// The loaded library, initialised once, for the sampler thread's life.
pub struct Nvml {
    count: unsafe extern "C" fn(*mut c_uint) -> c_int,
    handle: unsafe extern "C" fn(c_uint, *mut Device) -> c_int,
    name: unsafe extern "C" fn(Device, *mut c_char, c_uint) -> c_int,
    utilization: unsafe extern "C" fn(Device, *mut Utilization) -> c_int,
    memory: unsafe extern "C" fn(Device, *mut Memory) -> c_int,
    temperature: unsafe extern "C" fn(Device, c_int, *mut c_uint) -> c_int,
    _lib: libloading::Library,
}

impl Nvml {
    /// `None` without the NVIDIA driver's library or when it does not start.
    pub fn load() -> Option<Self> {
        // Safety: libnvidia-ml is the driver's C library; each symbol is
        // read with the signature NVML documents (nvml.h, the _v2 entry
        // points), and the function pointers live no longer than `_lib`.
        unsafe {
            let lib = libloading::Library::new("libnvidia-ml.so.1").ok()?;
            let init: libloading::Symbol<unsafe extern "C" fn() -> c_int> = lib.get(b"nvmlInit_v2\0").ok()?;
            if init() != SUCCESS {
                return None;
            }
            let nvml = Nvml {
                count: *lib.get(b"nvmlDeviceGetCount_v2\0").ok()?,
                handle: *lib.get(b"nvmlDeviceGetHandleByIndex_v2\0").ok()?,
                name: *lib.get(b"nvmlDeviceGetName\0").ok()?,
                utilization: *lib.get(b"nvmlDeviceGetUtilizationRates\0").ok()?,
                memory: *lib.get(b"nvmlDeviceGetMemoryInfo\0").ok()?,
                temperature: *lib.get(b"nvmlDeviceGetTemperature\0").ok()?,
                _lib: lib,
            };
            Some(nvml)
        }
    }

    /// One reading a GPU, as `nvidia-smi`'s (ids `nvidia<index>`).
    pub fn read(&self) -> Vec<GpuReading> {
        let mut out = Vec::new();
        // Safety: see `load`; every out-parameter is a live local of the
        // type NVML writes, and a failed call leaves its reading `None`.
        unsafe {
            let mut count: c_uint = 0;
            if (self.count)(&mut count) != SUCCESS {
                return out;
            }
            for index in 0..count {
                let mut device: Device = std::ptr::null_mut();
                if (self.handle)(index, &mut device) != SUCCESS {
                    continue;
                }
                let mut name = [0 as c_char; 96];
                let name = if (self.name)(device, name.as_mut_ptr(), name.len() as c_uint) == SUCCESS { CStr::from_ptr(name.as_ptr()).to_string_lossy().into_owned() } else { "NVIDIA GPU".into() };
                let mut util = Utilization::default();
                let load = ((self.utilization)(device, &mut util) == SUCCESS).then(|| (util.gpu as f32).clamp(0.0, 100.0));
                let mut mem = Memory::default();
                let mem_ok = (self.memory)(device, &mut mem) == SUCCESS && mem.total > 0;
                let mut celsius: c_uint = 0;
                let celsius = ((self.temperature)(device, TEMPERATURE_GPU, &mut celsius) == SUCCESS).then_some(celsius as f32).filter(|c| (ede_widgets::temp::MIN_CELSIUS..=ede_widgets::temp::MAX_CELSIUS).contains(c));
                out.push(GpuReading {
                    id: format!("nvidia{index}"),
                    name,
                    vendor: GpuVendor::Nvidia,
                    load,
                    vram_used: mem_ok.then_some(mem.used),
                    vram_total: mem_ok.then_some(mem.total),
                    celsius,
                    freq_mhz: None,
                });
            }
        }
        out
    }
}
