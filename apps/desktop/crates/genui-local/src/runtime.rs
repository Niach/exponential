//! #EXP-2302: THE UI runtime (device-models.json `runtime.genui`): a pinned
//! upstream llama.cpp release's `llama-server` for this platform (MIT, its
//! own release assets, sha256 = GitHub's published asset digest), fetched
//! and verified through etalk-crispasr's [`artifact`] machinery (verified
//! before it is unpacked, only the listed regular files kept, every kept
//! file re-hashed before a start). Open source, so a public URL is fine;
//! the MODELS never travel this way.
//!
//! - Linux x86_64 and Windows x86_64: the Vulkan build (any vendor's GPU
//!   through its Vulkan driver; ggml loads its CPU backend itself when no
//!   Vulkan device is there, so one build is GPU first, CPU otherwise).
//! - macOS arm64: the Metal build.
//! - Anything else: no runtime (`localRuntime` false, the chain falls back).

use std::path::{Path, PathBuf};

use etalk_crispasr::artifact::{self, Artifact, Pack};

/// The llama.cpp release pinned.
pub const VERSION: &str = "b13056";
/// The directory under `{data_dir}/models/` the runtime unpacks into.
pub const RUNTIME_DIR: &str = "llama-b13056";
/// device-models.json item id.
pub const ITEM_ID: &str = "runtime.genui";

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
mod imp {
    use super::*;
    pub const BACKEND: &str = "Vulkan";
    pub const SERVER: &str = "llama-server";
    pub const ARTIFACTS: &[Artifact] = &[Artifact {
        id: "llama-b13056-bin-ubuntu-vulkan-x64",
        url: "https://github.com/ggml-org/llama.cpp/releases/download/b13056/llama-b13056-bin-ubuntu-vulkan-x64.tar.gz",
        sha256: "8ae0a8c0fade506ed1a33785a7de10662dc323a23b7d61be66a5f01f79e5b186",
        size: 36_637_199,
        pack: Pack::TarGz,
        keep: &[
            ("llama-b13056/llama-server", "llama-server"),
            ("llama-b13056/libllama-server-impl.so", "libllama-server-impl.so"),
            ("llama-b13056/libllama-common.so.1.1.1", "libllama-common.so.1"),
            ("llama-b13056/libmtmd.so.1.1.1", "libmtmd.so.1"),
            ("llama-b13056/libllama.so.1.1.1", "libllama.so.1"),
            ("llama-b13056/libggml.so.1.2.0", "libggml.so.1"),
            ("llama-b13056/libggml-base.so.1.2.0", "libggml-base.so.1"),
            ("llama-b13056/libggml-vulkan.so", "libggml-vulkan.so"),
            ("llama-b13056/libggml-cpu-x64.so", "libggml-cpu-x64.so"),
            ("llama-b13056/libggml-cpu-sse42.so", "libggml-cpu-sse42.so"),
            ("llama-b13056/libggml-cpu-sandybridge.so", "libggml-cpu-sandybridge.so"),
            ("llama-b13056/libggml-cpu-ivybridge.so", "libggml-cpu-ivybridge.so"),
            ("llama-b13056/libggml-cpu-piledriver.so", "libggml-cpu-piledriver.so"),
            ("llama-b13056/libggml-cpu-haswell.so", "libggml-cpu-haswell.so"),
            ("llama-b13056/libggml-cpu-skylakex.so", "libggml-cpu-skylakex.so"),
            ("llama-b13056/libggml-cpu-cannonlake.so", "libggml-cpu-cannonlake.so"),
            ("llama-b13056/libggml-cpu-cascadelake.so", "libggml-cpu-cascadelake.so"),
            ("llama-b13056/libggml-cpu-icelake.so", "libggml-cpu-icelake.so"),
            ("llama-b13056/libggml-cpu-cooperlake.so", "libggml-cpu-cooperlake.so"),
            ("llama-b13056/libggml-cpu-zen4.so", "libggml-cpu-zen4.so"),
            ("llama-b13056/libggml-cpu-alderlake.so", "libggml-cpu-alderlake.so"),
            ("llama-b13056/libggml-cpu-sapphirerapids.so", "libggml-cpu-sapphirerapids.so"),
            ("llama-b13056/LICENSE", "LICENSE"),
        ],
    }];
}

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
mod imp {
    use super::*;
    pub const BACKEND: &str = "Metal";
    pub const SERVER: &str = "llama-server";
    pub const ARTIFACTS: &[Artifact] = &[Artifact {
        id: "llama-b13056-bin-macos-arm64",
        url: "https://github.com/ggml-org/llama.cpp/releases/download/b13056/llama-b13056-bin-macos-arm64.tar.gz",
        sha256: "e85d607fc55a8bc051df0238c930c7432756f93bf31623ad06a346dea1fc86b1",
        size: 17_197_683,
        pack: Pack::TarGz,
        // The install names the binaries load (`@rpath/…`, rpath
        // `@loader_path`), each a real file under that name.
        keep: &[
            ("llama-b13056/llama-server", "llama-server"),
            ("llama-b13056/libllama-server-impl.dylib", "libllama-server-impl.dylib"),
            ("llama-b13056/libllama-common.1.1.1.dylib", "libllama-common.1.dylib"),
            ("llama-b13056/libmtmd.1.1.1.dylib", "libmtmd.1.dylib"),
            ("llama-b13056/libllama.1.1.1.dylib", "libllama.1.dylib"),
            ("llama-b13056/libggml.1.2.0.dylib", "libggml.1.dylib"),
            ("llama-b13056/libggml-base.1.2.0.dylib", "libggml-base.1.dylib"),
            ("llama-b13056/libggml-cpu.1.2.0.dylib", "libggml-cpu.1.dylib"),
            ("llama-b13056/libggml-blas.1.2.0.dylib", "libggml-blas.1.dylib"),
            ("llama-b13056/libggml-metal.1.2.0.dylib", "libggml-metal.1.dylib"),
            ("llama-b13056/libggml-rpc.1.2.0.dylib", "libggml-rpc.1.dylib"),
            ("llama-b13056/LICENSE", "LICENSE"),
        ],
    }];
}

#[cfg(all(target_os = "windows", target_arch = "x86_64"))]
mod imp {
    use super::*;
    pub const BACKEND: &str = "Vulkan";
    pub const SERVER: &str = "llama-server.exe";
    pub const ARTIFACTS: &[Artifact] = &[Artifact {
        id: "llama-b13056-bin-win-vulkan-x64",
        url: "https://github.com/ggml-org/llama.cpp/releases/download/b13056/llama-b13056-bin-win-vulkan-x64.zip",
        sha256: "c969971b327c8d7b64f28a7d685fda22a94edaeb67e2710d5ff70937adcb20c5",
        size: 38_717_198,
        pack: Pack::Zip,
        keep: &[
            ("llama-server.exe", "llama-server.exe"),
            ("llama-server-impl.dll", "llama-server-impl.dll"),
            ("llama-common.dll", "llama-common.dll"),
            ("mtmd.dll", "mtmd.dll"),
            ("llama.dll", "llama.dll"),
            ("ggml.dll", "ggml.dll"),
            ("ggml-base.dll", "ggml-base.dll"),
            ("ggml-rpc.dll", "ggml-rpc.dll"),
            ("ggml-vulkan.dll", "ggml-vulkan.dll"),
            ("libomp.dll", "libomp.dll"),
            ("ggml-cpu-x64.dll", "ggml-cpu-x64.dll"),
            ("ggml-cpu-sse42.dll", "ggml-cpu-sse42.dll"),
            ("ggml-cpu-sandybridge.dll", "ggml-cpu-sandybridge.dll"),
            ("ggml-cpu-ivybridge.dll", "ggml-cpu-ivybridge.dll"),
            ("ggml-cpu-piledriver.dll", "ggml-cpu-piledriver.dll"),
            ("ggml-cpu-haswell.dll", "ggml-cpu-haswell.dll"),
            ("ggml-cpu-skylakex.dll", "ggml-cpu-skylakex.dll"),
            ("ggml-cpu-cannonlake.dll", "ggml-cpu-cannonlake.dll"),
            ("ggml-cpu-cascadelake.dll", "ggml-cpu-cascadelake.dll"),
            ("ggml-cpu-icelake.dll", "ggml-cpu-icelake.dll"),
            ("ggml-cpu-cooperlake.dll", "ggml-cpu-cooperlake.dll"),
            ("ggml-cpu-zen4.dll", "ggml-cpu-zen4.dll"),
            ("ggml-cpu-alderlake.dll", "ggml-cpu-alderlake.dll"),
            ("ggml-cpu-sapphirerapids.dll", "ggml-cpu-sapphirerapids.dll"),
            ("LICENSE-LLVM-OpenMP", "LICENSE-LLVM-OpenMP"),
        ],
    }];
}

#[cfg(not(any(
    all(target_os = "linux", target_arch = "x86_64"),
    all(target_os = "macos", target_arch = "aarch64"),
    all(target_os = "windows", target_arch = "x86_64")
)))]
mod imp {
    use super::*;
    pub const BACKEND: &str = "";
    pub const SERVER: &str = "llama-server";
    pub const ARTIFACTS: &[Artifact] = &[];
}

pub use imp::{ARTIFACTS, BACKEND};

/// This build carries a runtime for this platform.
pub fn supported() -> bool {
    !ARTIFACTS.is_empty()
}

/// `{data_dir}/models/llama-<version>`.
pub fn dir(data_dir: &Path) -> PathBuf {
    data_dir.join("models").join(RUNTIME_DIR)
}

/// The server binary.
pub fn server_path(data_dir: &Path) -> PathBuf {
    dir(data_dir).join(imp::SERVER)
}

/// Downloaded and verified per its manifest (cheap: no re-hash).
pub fn is_ready(data_dir: &Path) -> bool {
    supported() && ARTIFACTS.iter().all(|artifact| artifact::is_ready(&dir(data_dir), artifact))
}

/// The sum of the downloads (the row's size).
pub fn bytes() -> u64 {
    ARTIFACTS.iter().map(|artifact| artifact.size).sum()
}

/// Download, verify and unpack it (blocking; `progress(received, total)`).
pub fn ensure(data_dir: &Path, progress: impl FnMut(u64, u64)) -> Result<(), String> {
    if !supported() {
        return Err("No local runtime for this platform.".into());
    }
    let dir = dir(data_dir);
    artifact::ensure_all(&dir, ARTIFACTS, progress).map_err(|err| err.to_string())?;
    make_executable(&server_path(data_dir))
}

/// Re-hash every kept file before a start (a changed file is deleted and
/// fetched again by the next [`ensure`]).
pub fn verify(data_dir: &Path) -> Result<(), String> {
    for artifact in ARTIFACTS {
        artifact::verify(&dir(data_dir), artifact).map_err(|err| err.to_string())?;
    }
    make_executable(&server_path(data_dir))
}

#[cfg(unix)]
fn make_executable(path: &Path) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).map_err(|err| format!("chmod {}: {err}", path.display()))
}

#[cfg(not(unix))]
fn make_executable(_: &Path) -> Result<(), String> {
    Ok(())
}

/// Remove it (no `ui` model is left).
pub fn remove(data_dir: &Path) {
    let _ = std::fs::remove_dir_all(dir(data_dir));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_pin_is_a_full_digest_and_keeps_the_server() {
        for artifact in ARTIFACTS {
            assert_eq!(artifact.sha256.len(), 64, "{}", artifact.id);
            assert!(artifact.url.starts_with("https://github.com/ggml-org/llama.cpp/releases/download/b13056/"));
            assert!(artifact.keep.iter().any(|(_, name)| *name == imp::SERVER), "{}", artifact.id);
            assert!(artifact.id.contains(VERSION));
        }
    }
}
