//! The pinned CrispASR runtime per platform: CrispASR v0.8.55's own release
//! assets (sha256 = GitHub's published asset digest), loaded at runtime.
//!
//! - Linux x86_64, two GPU builds, downloaded, ONE picked per machine
//!   ([`gpu_build`]):
//!   - NVIDIA: the CUDA build. It links `libcudart.so.12` and
//!     `libcublas.so.12`, which only a CUDA toolkit install has, so NVIDIA's
//!     own redistributable wheels (PyPI, NVIDIA's EULA; fetched by this
//!     machine, never shipped by us) land in the same directory, where the
//!     library's `$ORIGIN` runpath finds them first. Needs the NVIDIA driver
//!     (`libcuda.so.1`).
//!   - #EXP-2311: AMD and Intel: the Vulkan build, where `libcuda.so.1` is
//!     missing, the Vulkan loader (`libvulkan.so.1`) loads and the machine
//!     has an AMD or Intel display controller ([`crate::gpu_probe`]).
//! - Linux arm64: the CPU build only, downloaded.
//! - macOS arm64: the Metal build. The desktop app SHIPS it inside its signed
//!   bundle (`Contents/Frameworks`, put there by `scripts/build-macos-app.sh`,
//!   which pins it); loaded by absolute path from the bundle of the running
//!   executable ([`bundled_dir`]). Every other program (the CLI, ARC.app's
//!   runner) downloads it: the same six libraries, signed by us and published
//!   ONCE per version (a signature changes the bytes, the sha256 is pinned
//!   here), because a program with the hardened runtime only loads what its
//!   own team signed. A program's own download carries no quarantine flag.
//! - Windows x86_64: the Vulkan build, downloaded. Needs a Vulkan driver.
//! - Anything else: no GPU runtime.
//!
//! NEW-78: the transcriber also runs WITHOUT a GPU driver, so Linux and
//! Windows pin the same release's CPU-only build too ([`CPU_ARTIFACTS`],
//! OpenBLAS on Linux). The builds share their library names, so a process
//! loads ONE of them: the GPU build where the driver exists (its sessions
//! run on the CPU just as well), else the CPU build. On macOS the
//! Metal build is the CPU build too.

use std::sync::OnceLock;

// `Pack` is only used where the runtime is downloaded (Linux, Windows).
#[allow(unused_imports)]
use crate::artifact::{Artifact, Pack};

/// The pinned CrispASR release.
pub const VERSION: &str = "0.8.55";

/// The directory under `{data_dir}/talk/` the CUDA (Linux), Metal (macOS)
/// or Vulkan (Windows) runtime unpacks into.
pub const RUNTIME_DIR: &str = "crispasr-0.8.55";

/// #EXP-2311: runtime dirs of earlier pins, under `{data_dir}/talk/`: what
/// they hold that the current pin still uses (the NVIDIA wheels) moves over,
/// the rest is deleted ([`crate::retire_old_runtimes`]).
pub const PREVIOUS_DIRS: &[&str] = &["crispasr-0.8.45", "crispasr-0.8.45-cpu"];

/// One pinned GPU build of the runtime.
#[derive(Debug, PartialEq, Eq)]
pub struct GpuBuild {
    /// The GPU backend CrispASR is asked for (`crispasr_set_gpu_backend`).
    pub backend: &'static str,
    /// Its directory under `{data_dir}/talk/`.
    pub dir: &'static str,
    /// The library opened (by absolute path, inside the runtime dir).
    pub library: &'static str,
    /// ggml's library (already loaded as a dependency; device enumeration).
    pub ggml: &'static str,
    /// Its downloaded files, every one pinned (not needed where the running
    /// app ships the runtime, [`bundled_dir`]).
    pub artifacts: &'static [Artifact],
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
mod imp {
    use super::*;

    pub const GGML_BASE: &str = "libggml-base.so.0";

    pub static CUDA: GpuBuild = GpuBuild {
        backend: "cuda",
        dir: RUNTIME_DIR,
        library: "libcrispasr.so.1",
        ggml: "libggml.so.0",
        artifacts: &[
            Artifact {
                id: "libcrispasr-linux-x86_64-cuda",
                url: "https://github.com/CrispStrobe/CrispASR/releases/download/v0.8.55/libcrispasr-linux-x86_64-cuda.tar.gz",
                sha256: "c02b45755f744dbf575674634a3460129b144f045e97c09fb9450bdf6101932b",
                size: 197_527_592,
                pack: Pack::TarGz,
                keep: &[
                    ("libcrispasr-linux-x86_64-cuda/lib/libcrispasr.so.0.8.55", "libcrispasr.so.1"),
                    ("libcrispasr-linux-x86_64-cuda/lib/libggml.so.0.26.0", "libggml.so.0"),
                    ("libcrispasr-linux-x86_64-cuda/lib/libggml-base.so.0.26.0", "libggml-base.so.0"),
                    ("libcrispasr-linux-x86_64-cuda/lib/libggml-cpu.so.0.26.0", "libggml-cpu.so.0"),
                    ("libcrispasr-linux-x86_64-cuda/lib/libggml-cuda.so.0.26.0", "libggml-cuda.so.0"),
                    ("libcrispasr-linux-x86_64-cuda/lib/libgomp.so.1", "libgomp.so.1"),
                    ("libcrispasr-linux-x86_64-cuda/lib/libblas.so.3", "libblas.so.3"),
                    ("libcrispasr-linux-x86_64-cuda/LICENSE", "LICENSE"),
                    ("libcrispasr-linux-x86_64-cuda/THIRD_PARTY_NOTICES.txt", "THIRD_PARTY_NOTICES.txt"),
                ],
            },
            Artifact {
                id: "nvidia-cuda-runtime-cu12",
                url: "https://files.pythonhosted.org/packages/bc/46/a92db19b8309581092a3add7e6fceb4c301a3fd233969856a8cbf042cd3c/nvidia_cuda_runtime_cu12-12.9.79-py3-none-manylinux2014_x86_64.manylinux_2_17_x86_64.whl",
                sha256: "25bba2dfb01d48a9b59ca474a1ac43c6ebf7011f1b0b8cc44f54eb6ac48a96c3",
                size: 3_493_179,
                pack: Pack::Zip,
                keep: &[
                    ("nvidia/cuda_runtime/lib/libcudart.so.12", "libcudart.so.12"),
                    ("nvidia_cuda_runtime_cu12-12.9.79.dist-info/licenses/License.txt", "NVIDIA-CUDA-RUNTIME-LICENSE.txt"),
                ],
            },
            Artifact {
                id: "nvidia-cublas-cu12",
                url: "https://files.pythonhosted.org/packages/cb/c0/0a517bfe63ccd3b92eb254d264e28fca3c7cab75d07daea315250fb1bf73/nvidia_cublas_cu12-12.9.2.10-py3-none-manylinux_2_27_x86_64.whl",
                sha256: "e4f53a8ca8c5d6e8c492d0d0a3d565ecb59a751b19cfdaa4f6da0ab2104c1702",
                size: 581_240_110,
                pack: Pack::Zip,
                keep: &[
                    ("nvidia/cublas/lib/libcublas.so.12", "libcublas.so.12"),
                    ("nvidia/cublas/lib/libcublasLt.so.12", "libcublasLt.so.12"),
                    ("nvidia_cublas_cu12-12.9.2.10.dist-info/licenses/License.txt", "NVIDIA-CUBLAS-LICENSE.txt"),
                ],
            },
        ],
    };

    /// #EXP-2311: AMD and Intel GPUs. Links the system's Vulkan loader.
    pub static VULKAN: GpuBuild = GpuBuild {
        backend: "vulkan",
        dir: "crispasr-0.8.55-vulkan",
        library: "libcrispasr.so.1",
        ggml: "libggml.so.0",
        artifacts: &[Artifact {
            id: "libcrispasr-linux-x86_64-vulkan",
            url: "https://github.com/CrispStrobe/CrispASR/releases/download/v0.8.55/libcrispasr-linux-x86_64-vulkan.tar.gz",
            sha256: "fa8a51547693daf2484ec01772eba1f0965a93ac65e98c8ec61e632f601ba96e",
            size: 26_169_772,
            pack: Pack::TarGz,
            keep: &[
                ("libcrispasr-linux-x86_64-vulkan/lib/libcrispasr.so.0.8.55", "libcrispasr.so.1"),
                ("libcrispasr-linux-x86_64-vulkan/lib/libggml.so.0.26.0", "libggml.so.0"),
                ("libcrispasr-linux-x86_64-vulkan/lib/libggml-base.so.0.26.0", "libggml-base.so.0"),
                ("libcrispasr-linux-x86_64-vulkan/lib/libggml-cpu.so.0.26.0", "libggml-cpu.so.0"),
                ("libcrispasr-linux-x86_64-vulkan/lib/libggml-vulkan.so.0.26.0", "libggml-vulkan.so.0"),
                ("libcrispasr-linux-x86_64-vulkan/lib/libgomp.so.1", "libgomp.so.1"),
                ("libcrispasr-linux-x86_64-vulkan/lib/libblas.so.3", "libblas.so.3"),
                ("libcrispasr-linux-x86_64-vulkan/LICENSE", "LICENSE"),
                ("libcrispasr-linux-x86_64-vulkan/THIRD_PARTY_NOTICES.txt", "THIRD_PARTY_NOTICES.txt"),
            ],
        }],
    };

    pub static GPU_BUILDS: &[&GpuBuild] = &[&CUDA, &VULKAN];

    pub const CPU_RUNTIME_DIR: &str = "crispasr-0.8.55-cpu";
    pub const CPU_LIBRARY: &str = "libcrispasr.so.1";
    pub const CPU_GGML: &str = "libggml.so.0";

    pub const CPU_ARTIFACTS: &[Artifact] = &[Artifact {
        id: "libcrispasr-linux-x86_64",
        url: "https://github.com/CrispStrobe/CrispASR/releases/download/v0.8.55/libcrispasr-linux-x86_64.tar.gz",
        sha256: "e074e210a448efd305e67ea281d10864501d4640e2d0a4a7ec0937deb4626436",
        size: 23_733_386,
        pack: Pack::TarGz,
        keep: &[
            ("libcrispasr-linux-x86_64/lib/libcrispasr.so.0.8.55", "libcrispasr.so.1"),
            ("libcrispasr-linux-x86_64/lib/libggml.so.0.26.0", "libggml.so.0"),
            ("libcrispasr-linux-x86_64/lib/libggml-base.so.0.26.0", "libggml-base.so.0"),
            ("libcrispasr-linux-x86_64/lib/libggml-cpu.so.0.26.0", "libggml-cpu.so.0"),
            ("libcrispasr-linux-x86_64/lib/libgomp.so.1", "libgomp.so.1"),
            ("libcrispasr-linux-x86_64/lib/libopenblas.so.0", "libopenblas.so.0"),
            ("libcrispasr-linux-x86_64/lib/libgfortran.so.5", "libgfortran.so.5"),
            ("libcrispasr-linux-x86_64/lib/libquadmath.so.0", "libquadmath.so.0"),
            ("libcrispasr-linux-x86_64/LICENSE", "LICENSE"),
            ("libcrispasr-linux-x86_64/THIRD_PARTY_NOTICES.txt", "THIRD_PARTY_NOTICES.txt"),
        ],
    }];

    /// A system library loads (its initialisers run, nothing else).
    fn loads(name: &str) -> bool {
        // SAFETY: loading a driver's user-space library runs its initialisers only.
        unsafe { libloading::Library::new(name) }.is_ok()
    }

    /// The NVIDIA driver (`libcuda.so.1`) picks the CUDA build; without it,
    /// the Vulkan loader plus an AMD or Intel GPU picks the Vulkan build.
    pub fn select() -> Option<&'static GpuBuild> {
        if loads("libcuda.so.1") {
            return Some(&CUDA);
        }
        let amd_or_intel = crate::gpu_probe::found_gpus().iter().any(|gpu| gpu.vendor.runs_vulkan());
        (amd_or_intel && vulkan_loads()).then_some(&VULKAN)
    }

    pub fn vulkan_loads() -> bool {
        loads("libvulkan.so.1")
    }

    /// The driver's version (a cache key): CUDA's `cuDriverGetVersion`
    /// (e.g. `cuda 12080`); for Vulkan, a proxy: the installed ICDs
    /// (`icd.d` manifests' names, sizes and times, which a Mesa or driver
    /// update rewrites).
    pub fn driver_version(build: &GpuBuild) -> Option<String> {
        if build.backend == "vulkan" {
            return vulkan_icds();
        }
        // SAFETY: cuDriverGetVersion(int*) needs no cuInit and only writes the int.
        unsafe {
            let cuda = libloading::Library::new("libcuda.so.1").ok()?;
            let get: libloading::Symbol<unsafe extern "C" fn(*mut std::ffi::c_int) -> std::ffi::c_int> =
                cuda.get(b"cuDriverGetVersion\0").ok()?;
            let mut version: std::ffi::c_int = 0;
            (get(&mut version) == 0).then(|| format!("cuda {version}"))
        }
    }

    fn vulkan_icds() -> Option<String> {
        let mut icds = Vec::new();
        for dir in ["/usr/share/vulkan/icd.d", "/etc/vulkan/icd.d", "/usr/local/share/vulkan/icd.d"] {
            let Ok(entries) = std::fs::read_dir(dir) else { continue };
            for entry in entries.flatten() {
                let Ok(meta) = entry.metadata() else { continue };
                let modified = meta.modified().ok().and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |time| time.as_secs());
                icds.push(format!("{}:{}:{modified}", entry.file_name().to_string_lossy(), meta.len()));
            }
        }
        icds.sort();
        (!icds.is_empty()).then(|| format!("vulkan {}", icds.join(" ")))
    }

    pub fn bundled_dir() -> Option<std::path::PathBuf> {
        None
    }
}

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
mod imp {
    use super::*;

    pub const GGML_BASE: &str = "libggml-base.0.dylib";

    pub static METAL: GpuBuild = GpuBuild {
        backend: "metal",
        dir: RUNTIME_DIR,
        library: "libcrispasr.1.dylib",
        ggml: "libggml.0.dylib",
        artifacts: &[Artifact {
            id: "crispasr-macos-arm64",
            url: "https://github.com/Niach/exponential/releases/download/speech-runtime-macos-v0.8.55/crispasr-0.8.55-macos-arm64.tar.gz",
            sha256: "e08e75eee1f72be8e8643399f08ad87f5f4affcf0f01c0766f8d590570149fb4",
            size: 10_137_857,
            pack: Pack::TarGz,
            keep: &[
                ("crispasr-0.8.55-macos-arm64/lib/libcrispasr.1.dylib", "libcrispasr.1.dylib"),
                ("crispasr-0.8.55-macos-arm64/lib/libggml.0.dylib", "libggml.0.dylib"),
                ("crispasr-0.8.55-macos-arm64/lib/libggml-base.0.dylib", "libggml-base.0.dylib"),
                ("crispasr-0.8.55-macos-arm64/lib/libggml-blas.0.dylib", "libggml-blas.0.dylib"),
                ("crispasr-0.8.55-macos-arm64/lib/libggml-cpu.0.dylib", "libggml-cpu.0.dylib"),
                ("crispasr-0.8.55-macos-arm64/lib/libggml-metal.0.dylib", "libggml-metal.0.dylib"),
                ("crispasr-0.8.55-macos-arm64/LICENSE", "LICENSE"),
                ("crispasr-0.8.55-macos-arm64/THIRD_PARTY_NOTICES.txt", "THIRD_PARTY_NOTICES.txt"),
            ],
        }],
    };

    pub static GPU_BUILDS: &[&GpuBuild] = &[&METAL];

    /// The Metal build runs CPU sessions too.
    pub const CPU_RUNTIME_DIR: &str = RUNTIME_DIR;
    pub const CPU_LIBRARY: &str = "libcrispasr.1.dylib";
    pub const CPU_GGML: &str = "libggml.0.dylib";
    pub const CPU_ARTIFACTS: &[Artifact] = &[];

    /// Every Apple Silicon Mac has a Metal GPU.
    pub fn select() -> Option<&'static GpuBuild> {
        Some(&METAL)
    }

    pub fn vulkan_loads() -> bool {
        false
    }

    /// Metal ships with the OS: its version (`ProductBuildVersion`).
    pub fn driver_version(_build: &GpuBuild) -> Option<String> {
        let plist = std::fs::read_to_string("/System/Library/CoreServices/SystemVersion.plist").ok()?;
        let after = plist.split("<key>ProductBuildVersion</key>").nth(1)?;
        let value = after.split("<string>").nth(1)?.split("</string>").next()?;
        Some(format!("macos {value}"))
    }

    /// `<bundle>.app/Contents/Frameworks` of the RUNNING executable
    /// (`Contents/MacOS/exp-desktop`), when it holds the runtime.
    pub fn bundled_dir() -> Option<std::path::PathBuf> {
        let exe = std::env::current_exe().ok()?.canonicalize().ok()?;
        let macos = exe.parent()?;
        if macos.file_name()? != "MacOS" {
            return None;
        }
        let frameworks = macos.parent()?.join("Frameworks");
        frameworks.join(METAL.library).is_file().then_some(frameworks)
    }
}

#[cfg(all(target_os = "windows", target_arch = "x86_64"))]
mod imp {
    use super::*;

    pub const GGML_BASE: &str = "ggml-base.dll";

    pub static VULKAN: GpuBuild = GpuBuild {
        backend: "vulkan",
        dir: RUNTIME_DIR,
        library: "crispasr.dll",
        ggml: "ggml.dll",
        artifacts: &[Artifact {
            id: "libcrispasr-windows-x86_64-vulkan",
            url: "https://github.com/CrispStrobe/CrispASR/releases/download/v0.8.55/libcrispasr-windows-x86_64-vulkan.tar.gz",
            sha256: "f66c738da9f03eb86ae1fdb150413c02b084638418f0b7ccb1ff0935ebaedd5a",
            size: 91_751_085,
            pack: Pack::TarGz,
            keep: &[
                ("libcrispasr-windows-x86_64-vulkan/bin/crispasr.dll", "crispasr.dll"),
                ("libcrispasr-windows-x86_64-vulkan/bin/ggml.dll", "ggml.dll"),
                ("libcrispasr-windows-x86_64-vulkan/bin/ggml-base.dll", "ggml-base.dll"),
                ("libcrispasr-windows-x86_64-vulkan/bin/ggml-cpu.dll", "ggml-cpu.dll"),
                ("libcrispasr-windows-x86_64-vulkan/bin/ggml-vulkan.dll", "ggml-vulkan.dll"),
                ("libcrispasr-windows-x86_64-vulkan/LICENSE", "LICENSE"),
                ("libcrispasr-windows-x86_64-vulkan/THIRD_PARTY_NOTICES.txt", "THIRD_PARTY_NOTICES.txt"),
            ],
        }],
    };

    pub static GPU_BUILDS: &[&GpuBuild] = &[&VULKAN];

    pub const CPU_RUNTIME_DIR: &str = "crispasr-0.8.55-cpu";
    pub const CPU_LIBRARY: &str = "crispasr.dll";
    pub const CPU_GGML: &str = "ggml.dll";

    pub const CPU_ARTIFACTS: &[Artifact] = &[Artifact {
        id: "libcrispasr-windows-x86_64",
        url: "https://github.com/CrispStrobe/CrispASR/releases/download/v0.8.55/libcrispasr-windows-x86_64.tar.gz",
        sha256: "c85bb082e8c1d3f57427f6e614738f702d237bb10b91d1ce216781399e0466da",
        size: 63_403_638,
        pack: Pack::TarGz,
        keep: &[
            ("libcrispasr-windows-x86_64/bin/crispasr.dll", "crispasr.dll"),
            ("libcrispasr-windows-x86_64/bin/ggml.dll", "ggml.dll"),
            ("libcrispasr-windows-x86_64/bin/ggml-base.dll", "ggml-base.dll"),
            ("libcrispasr-windows-x86_64/bin/ggml-cpu.dll", "ggml-cpu.dll"),
            ("libcrispasr-windows-x86_64/LICENSE", "LICENSE"),
            ("libcrispasr-windows-x86_64/THIRD_PARTY_NOTICES.txt", "THIRD_PARTY_NOTICES.txt"),
        ],
    }];

    /// A Vulkan driver is installed (the loader library loads).
    pub fn select() -> Option<&'static GpuBuild> {
        vulkan_loads().then_some(&VULKAN)
    }

    pub fn vulkan_loads() -> bool {
        // System32 only, never the DLL search path (a planted vulkan-1.dll
        // next to the app or in the working directory is not loaded).
        use libloading::os::windows::{Library, LOAD_LIBRARY_SEARCH_SYSTEM32};
        // SAFETY: loading the Vulkan loader runs its initialisers only.
        unsafe { Library::load_with_flags("vulkan-1.dll", LOAD_LIBRARY_SEARCH_SYSTEM32) }.is_ok()
    }

    /// A proxy for the Vulkan driver's version: the size and modification
    /// time of System32's `vulkan-1.dll`, which every driver install updates.
    pub fn driver_version(_build: &GpuBuild) -> Option<String> {
        let root = std::env::var_os("SystemRoot")?;
        let meta = std::fs::metadata(std::path::Path::new(&root).join("System32").join("vulkan-1.dll")).ok()?;
        let modified = meta.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?.as_secs();
        Some(format!("vulkan-1.dll {} {modified}", meta.len()))
    }

    pub fn bundled_dir() -> Option<std::path::PathBuf> {
        None
    }
}

#[cfg(all(target_os = "linux", target_arch = "aarch64"))]
mod imp {
    use super::*;

    pub const GGML_BASE: &str = "libggml-base.so.0";
    /// The release's arm64 GPU build is for NVIDIA's own boards only.
    pub static GPU_BUILDS: &[&GpuBuild] = &[];

    pub const CPU_RUNTIME_DIR: &str = "crispasr-0.8.55-cpu";
    pub const CPU_LIBRARY: &str = "libcrispasr.so.1";
    pub const CPU_GGML: &str = "libggml.so.0";

    pub const CPU_ARTIFACTS: &[Artifact] = &[Artifact {
        id: "libcrispasr-linux-arm64",
        url: "https://github.com/CrispStrobe/CrispASR/releases/download/v0.8.55/libcrispasr-linux-arm64.tar.gz",
        sha256: "d3b0b54e4521de5991dd4b6f6f6ef4e24c61acb03a64cab2b4cc5193fe9a2753",
        size: 18_215_141,
        pack: Pack::TarGz,
        keep: &[
            ("libcrispasr-linux-arm64/lib/libcrispasr.so.0.8.55", "libcrispasr.so.1"),
            ("libcrispasr-linux-arm64/lib/libggml.so.0.26.0", "libggml.so.0"),
            ("libcrispasr-linux-arm64/lib/libggml-base.so.0.26.0", "libggml-base.so.0"),
            ("libcrispasr-linux-arm64/lib/libggml-cpu.so.0.26.0", "libggml-cpu.so.0"),
            ("libcrispasr-linux-arm64/lib/libgomp.so.1", "libgomp.so.1"),
            ("libcrispasr-linux-arm64/lib/libopenblas.so.0", "libopenblas.so.0"),
            ("libcrispasr-linux-arm64/lib/libgfortran.so.5", "libgfortran.so.5"),
            ("libcrispasr-linux-arm64/LICENSE", "LICENSE"),
            ("libcrispasr-linux-arm64/THIRD_PARTY_NOTICES.txt", "THIRD_PARTY_NOTICES.txt"),
        ],
    }];

    pub fn select() -> Option<&'static GpuBuild> {
        None
    }

    pub fn vulkan_loads() -> bool {
        false
    }

    pub fn driver_version(_build: &GpuBuild) -> Option<String> {
        None
    }

    pub fn bundled_dir() -> Option<std::path::PathBuf> {
        None
    }
}

#[cfg(not(any(
    all(target_os = "linux", target_arch = "x86_64"),
    all(target_os = "linux", target_arch = "aarch64"),
    all(target_os = "macos", target_arch = "aarch64"),
    all(target_os = "windows", target_arch = "x86_64"),
)))]
mod imp {
    use super::*;

    pub const GGML_BASE: &str = "";
    pub static GPU_BUILDS: &[&GpuBuild] = &[];
    pub const CPU_RUNTIME_DIR: &str = "";
    pub const CPU_LIBRARY: &str = "";
    pub const CPU_GGML: &str = "";
    pub const CPU_ARTIFACTS: &[Artifact] = &[];

    pub fn select() -> Option<&'static GpuBuild> {
        None
    }

    pub fn vulkan_loads() -> bool {
        false
    }

    pub fn driver_version(_build: &GpuBuild) -> Option<String> {
        None
    }

    pub fn bundled_dir() -> Option<std::path::PathBuf> {
        None
    }
}

/// Every GPU build this platform pins (one is picked per machine).
pub use imp::GPU_BUILDS;
/// The runtime inside the running app's bundle (macOS), if any.
pub use imp::bundled_dir;
/// The ggml base library (every build): the `ggml_backend_dev_*` getters
/// live in it. Device pass 2026-11-03: Windows' GetProcAddress, unlike
/// dlsym, never searches a DLL's dependencies, so they are resolved here.
pub use imp::GGML_BASE;
/// NEW-78: the CPU-only runtime: its directory under `{data_dir}/talk/`,
/// its files (every one pinned) and the libraries opened.
pub use imp::{CPU_ARTIFACTS, CPU_GGML, CPU_LIBRARY, CPU_RUNTIME_DIR};

/// The GPU build this machine's driver runs, picked once per process (the
/// cheap check BEFORE any download: loading a driver's library runs its
/// initialisers, and the pick names the dir every caller uses); `None` =
/// no GPU driver for any of this platform's builds.
pub fn gpu_build() -> Option<&'static GpuBuild> {
    static PICKED: OnceLock<Option<&'static GpuBuild>> = OnceLock::new();
    *PICKED.get_or_init(imp::select)
}

/// The picked GPU build, or the platform's first where no driver picks one:
/// what `Build::Gpu` names its files by. Without a driver it must not read as
/// a build with no files, which would count as installed. Whether a GPU build
/// can run here is [`gpu_driver_present`]'s answer alone.
pub fn gpu_build_or_first() -> Option<&'static GpuBuild> {
    gpu_build().or_else(|| GPU_BUILDS.first().copied())
}

/// The platform's GPU driver exists ([`gpu_build`] picked one).
pub fn gpu_driver_present() -> bool {
    gpu_build().is_some()
}

/// The GPU backend CrispASR is asked for (`crispasr_set_gpu_backend`):
/// the picked build's, `cpu` when there is none.
pub fn gpu_backend() -> &'static str {
    gpu_build().map_or("cpu", |build| build.backend)
}

/// The GPU driver's version where the platform tells it (a cache key).
pub fn driver_version() -> Option<String> {
    imp::driver_version(gpu_build()?)
}

/// #EXP-2308: why there is no GPU voice when [`gpu_driver_present`] is
/// false, naming what this machine has (the doctor's `speech` detail).
pub fn no_driver_reason() -> String {
    if cfg!(target_os = "linux") {
        crate::gpu_probe::linux_no_driver_reason(&crate::gpu_probe::found_gpus(), imp::vulkan_loads())
    } else if cfg!(target_os = "windows") {
        "no Vulkan driver (vulkan-1.dll does not load)".to_string()
    } else {
        "no GPU driver".to_string()
    }
}

/// #EXP-2308: why this build has no GPU runtime at all ([`supported`] is
/// false).
pub fn unsupported_reason() -> String {
    format!("no GPU voice for {} {}", std::env::consts::OS, std::env::consts::ARCH)
}

/// Whether this platform has a pinned GPU runtime at all.
pub fn supported() -> bool {
    GPU_BUILDS.iter().any(|build| !build.artifacts.is_empty()) || bundled_dir().is_some()
}

/// NEW-78: whether this platform has a pinned runtime that runs on the CPU.
pub fn cpu_supported() -> bool {
    !CPU_ARTIFACTS.is_empty()
}

/// Whether there is a runtime for this kind of computer at all; without one
/// (an Intel Mac) it can never hear. Loads no driver.
pub fn any_runtime() -> bool {
    supported() || cpu_supported()
}
