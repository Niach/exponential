//! NEW-74: CrispASR for exponentialTalk, shared by the speaker (NEW-74) and
//! the transcriber (NEW-54). Runs ONLY inside the speech worker.
//!
//! - [`artifact`]: pinned downloads, verified before they are unpacked or
//!   loaded.
//! - [`platform`]: the pinned prebuilt runtime per platform and the cheap
//!   GPU-driver check that runs before any download.
//! - [`Runtime`]: the loaded library (`libloading`, by absolute path after
//!   [`artifact::verify`]), its GPU devices, and sessions on the GPU or the
//!   CPU ([`Device`]).
//! - [`models`]: the pinned model files (Qwen3-TTS 0.6B Base F16 and its
//!   12 Hz codec; NEW-78: Parakeet TDT 0.6B v3 and Silero VAD).
//! - NEW-78: [`AsrSession`] (speech to text) and [`VadStream`] (speech
//!   probability per 32 ms frame, streaming) for the transcriber.
//! - NEW-91: [`StreamingTts`], Qwen3-TTS on its own streaming entry point
//!   (audio every few codec frames, watermarked here), where the build
//!   exports it ([`Runtime::streams_tts`]).

pub mod artifact;
pub mod gpu_memory;
pub mod gpu_probe;
pub mod models;
pub mod platform;
pub mod windows_parts;

use std::ffi::{c_char, c_int, c_void, CStr, CString};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use artifact::Artifact;

/// Where the runtime lives: inside the app bundle where it ships there
/// (macOS), else the download dir `{data_dir}/talk/crispasr-<version>/`.
pub fn runtime_dir(data_dir: &Path) -> PathBuf {
    runtime_dir_of(data_dir, Build::Gpu)
}

/// NEW-78: where `build` lives: the GPU build in the app bundle where it
/// ships there (macOS), else under `{data_dir}/talk/`.
pub fn runtime_dir_of(data_dir: &Path, build: Build) -> PathBuf {
    match build {
        Build::Gpu => platform::bundled_dir().unwrap_or_else(|| data_dir.join("talk").join(build.dir_name())),
        Build::Cpu => data_dir.join("talk").join(build.dir_name()),
    }
}

/// #EXP-2311: retire the runtime dirs of earlier pins
/// ([`platform::PREVIOUS_DIRS`]) before `build` is fetched into its dir:
/// whatever of `build`'s artifacts an old dir already holds, verified by its
/// manifest (the NVIDIA wheels, unchanged across pins), moves over; then
/// the old dir is deleted. Run under the runtime's download lock.
pub fn retire_old_runtimes(data_dir: &Path, build: Build) {
    if build == Build::Gpu && platform::bundled_dir().is_some() {
        return;
    }
    retire_old_runtimes_into(data_dir, &runtime_dir_of(data_dir, build), build.artifacts());
}

fn retire_old_runtimes_into(data_dir: &Path, dir: &Path, artifacts: &[Artifact]) {
    for old in platform::PREVIOUS_DIRS {
        let old = data_dir.join("talk").join(old);
        if !old.is_dir() {
            continue;
        }
        for artifact in artifacts {
            artifact::adopt(&old, dir, artifact);
        }
        if let Err(err) = std::fs::remove_dir_all(&old) {
            log::warn!("remove {}: {err}", old.display());
        }
    }
}

/// Whether what listening needs (a runtime, the recognizer and the VAD) is
/// on disk, by the manifests. For a process that is not the speech worker: it
/// loads no driver, so ANY runtime build of this platform counts.
pub fn hearing_on_disk(data_dir: &Path) -> bool {
    let talk = data_dir.join("talk");
    let all = |dir: &Path, artifacts: &[Artifact]| artifacts.iter().all(|artifact| artifact::is_ready(dir, artifact));
    let build = |dir: &str, artifacts: &[Artifact]| !artifacts.is_empty() && all(&talk.join(dir), artifacts);
    let runtime = platform::bundled_dir().is_some()
        || platform::GPU_BUILDS.iter().any(|gpu| build(gpu.dir, gpu.artifacts))
        || build(platform::CPU_RUNTIME_DIR, platform::CPU_ARTIFACTS);
    runtime && all(&talk.join(models::MODELS_DIR), &[models::PARAKEET_TDT_0_6B_V3, models::SILERO_VAD_V6_2])
}

/// Whether the voice's models are on disk, by the manifests.
pub fn voice_on_disk(data_dir: &Path) -> bool {
    let dir = data_dir.join("talk").join(models::MODELS_DIR);
    [models::QWEN3_TTS_0_6B_BASE, models::QWEN3_TTS_CODEC].iter().all(|artifact| artifact::is_ready(&dir, artifact))
}

/// NEW-78: which pinned runtime build a process loads (ONE per process:
/// both builds name their libraries alike).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Build {
    /// The GPU build this machine's driver runs ([`platform::gpu_build`]);
    /// its sessions also run on the CPU. Needs the platform's GPU driver.
    Gpu,
    /// The CPU-only build ([`platform::CPU_ARTIFACTS`]).
    Cpu,
}

impl Build {
    /// The build this machine can load: the GPU build where the driver
    /// exists, else the CPU build; `None` = no pinned runtime here.
    pub fn for_this_machine() -> Option<Build> {
        if platform::supported() && platform::gpu_driver_present() {
            Some(Build::Gpu)
        } else if platform::cpu_supported() {
            Some(Build::Cpu)
        } else {
            None
        }
    }

    pub fn artifacts(self) -> &'static [Artifact] {
        match self {
            // The running app ships it: nothing to fetch, the OS checks it.
            Build::Gpu if platform::bundled_dir().is_some() => &[],
            Build::Gpu => platform::gpu_build_or_first().map_or(&[], |gpu| gpu.artifacts),
            Build::Cpu => platform::CPU_ARTIFACTS,
        }
    }

    fn dir_name(self) -> &'static str {
        match self {
            Build::Gpu => platform::gpu_build_or_first().map_or(platform::RUNTIME_DIR, |gpu| gpu.dir),
            Build::Cpu => platform::CPU_RUNTIME_DIR,
        }
    }

    fn libraries(self) -> (&'static str, &'static str) {
        match self {
            Build::Gpu => platform::gpu_build_or_first().map_or(("", ""), |gpu| (gpu.library, gpu.ggml)),
            Build::Cpu => (platform::CPU_LIBRARY, platform::CPU_GGML),
        }
    }
}

/// Where a session runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Device {
    /// The picked GPU build's backend ([`platform::gpu_backend`]).
    Gpu,
    Cpu,
}

/// One GPU ggml sees (`ggml_backend_dev_*`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Gpu {
    pub description: String,
    /// Shares system memory (an integrated GPU).
    pub integrated: bool,
    pub total_bytes: u64,
    pub free_bytes: u64,
}

type SessionPtr = *mut c_void;
type ResultPtr = *mut c_void;
type VadPtr = *mut c_void;

/// `whisper_vad_context_params` (crispasr.h).
#[repr(C)]
#[derive(Clone, Copy)]
struct VadContextParams {
    n_threads: c_int,
    use_gpu: bool,
    gpu_device: c_int,
}

type LogCallback = unsafe extern "C" fn(c_int, *const c_char, *mut c_void);

struct Fns {
    set_gpu_backend: unsafe extern "C" fn(*const c_char),
    open_explicit: unsafe extern "C" fn(*const c_char, *const c_char, c_int) -> SessionPtr,
    close: unsafe extern "C" fn(SessionPtr),
    set_codec_path: unsafe extern "C" fn(SessionPtr, *const c_char) -> c_int,
    set_voice: unsafe extern "C" fn(SessionPtr, *const c_char, *const c_char) -> c_int,
    set_target_language: unsafe extern "C" fn(SessionPtr, *const c_char) -> c_int,
    set_reference_language: unsafe extern "C" fn(SessionPtr, *const c_char) -> c_int,
    synthesize: unsafe extern "C" fn(SessionPtr, *const c_char, *mut c_int) -> *mut f32,
    pcm_free: unsafe extern "C" fn(*mut f32),
    output_sample_rate: unsafe extern "C" fn(SessionPtr) -> c_int,
    last_synth_error: unsafe extern "C" fn(SessionPtr) -> *const c_char,
    dev_count: unsafe extern "C" fn() -> usize,
    dev_get: unsafe extern "C" fn(usize) -> *mut c_void,
    dev_type: unsafe extern "C" fn(*mut c_void) -> c_int,
    dev_memory: unsafe extern "C" fn(*mut c_void, *mut usize, *mut usize),
    dev_description: unsafe extern "C" fn(*mut c_void) -> *const c_char,
    // NEW-78: speech to text and the VAD.
    transcribe_lang: unsafe extern "C" fn(SessionPtr, *const f32, c_int, *const c_char) -> ResultPtr,
    result_n_segments: unsafe extern "C" fn(ResultPtr) -> c_int,
    result_segment_text: unsafe extern "C" fn(ResultPtr, c_int) -> *const c_char,
    result_free: unsafe extern "C" fn(ResultPtr),
    vad_default_context_params: unsafe extern "C" fn() -> VadContextParams,
    vad_init: unsafe extern "C" fn(*const c_char, VadContextParams) -> VadPtr,
    vad_detect: unsafe extern "C" fn(VadPtr, *const f32, c_int) -> bool,
    vad_detect_continue: unsafe extern "C" fn(VadPtr, *const f32, c_int) -> bool,
    vad_n_probs: unsafe extern "C" fn(VadPtr) -> c_int,
    vad_probs: unsafe extern "C" fn(VadPtr) -> *mut f32,
    vad_free: unsafe extern "C" fn(VadPtr),
    // NEW-91: Qwen3-TTS's own entry points (`src/qwen3_tts.h` of v0.8.55),
    // exported by the Linux and macOS builds; the Windows DLL exports only
    // the session ABI, so they are optional.
    qwen3: Option<Qwen3Fns>,
}

type Qwen3Ptr = *mut c_void;

/// `qwen3_tts_context_params` (qwen3_tts.h, v0.8.55).
#[repr(C)]
#[derive(Clone, Copy)]
struct Qwen3Params {
    n_threads: c_int,
    verbosity: c_int,
    use_gpu: bool,
    temperature: f32,
    seed: u64,
    max_codec_steps: c_int,
    flash_attn: bool,
}

type Qwen3PcmCallback = unsafe extern "C" fn(*const f32, c_int, c_int, *mut c_void);

struct Qwen3Fns {
    default_params: unsafe extern "C" fn() -> Qwen3Params,
    init: unsafe extern "C" fn(*const c_char, Qwen3Params) -> Qwen3Ptr,
    free: unsafe extern "C" fn(Qwen3Ptr),
    set_codec_path: unsafe extern "C" fn(Qwen3Ptr, *const c_char) -> c_int,
    set_voice: unsafe extern "C" fn(Qwen3Ptr, *const c_char, *const c_char) -> c_int,
    set_language: unsafe extern "C" fn(Qwen3Ptr, *const c_char) -> c_int,
    set_seed: unsafe extern "C" fn(Qwen3Ptr, u64),
    synthesize: unsafe extern "C" fn(Qwen3Ptr, *const c_char, *mut c_int) -> *mut f32,
    synthesize_streaming:
        unsafe extern "C" fn(Qwen3Ptr, *const c_char, c_int, c_int, Option<Qwen3PcmCallback>, *mut c_void, *mut c_int) -> *mut f32,
    pcm_free: unsafe extern "C" fn(*mut f32),
    /// `crispasr_watermark_embed`: the mark `crispasr_session_synthesize`
    /// puts on every clip (alpha < 0 = its default strength).
    watermark_embed: unsafe extern "C" fn(*mut f32, c_int, f32),
    watermark_detect: unsafe extern "C" fn(*const f32, c_int) -> f32,
}

/// The loaded CrispASR library. Every session borrows it.
pub struct Runtime {
    fns: Fns,
    build: Build,
    /// CrispASR's GPU preference is process-global and read when a session
    /// opens: setting it and opening happen under this lock (the speaker
    /// and the transcriber open from different threads).
    open_lock: Mutex<()>,
    // Dropped last (after `fns`, whose pointers point into them).
    _ggml: libloading::Library,
    _ggml_base: libloading::Library,
    _library: libloading::Library,
}

const GGML_DEVICE_GPU: c_int = 1;
const GGML_DEVICE_IGPU: c_int = 2;

fn open_library(path: &Path) -> Result<libloading::Library, String> {
    // Right after `artifact::verify`: still the regular file it hashed, never
    // a symlink swapped in since.
    if !std::fs::symlink_metadata(path).is_ok_and(|meta| meta.file_type().is_file()) {
        return Err(format!("{} is not a regular file", path.display()));
    }
    #[cfg(windows)]
    let library = {
        // The DLL's own directory resolves its dependencies (ggml*.dll).
        use libloading::os::windows::{Library, LOAD_WITH_ALTERED_SEARCH_PATH};
        // SAFETY: a verified CrispASR/ggml library; its initialisers are inert.
        unsafe { Library::load_with_flags(path, LOAD_WITH_ALTERED_SEARCH_PATH) }.map(libloading::Library::from)
    };
    #[cfg(not(windows))]
    // SAFETY: a verified CrispASR/ggml library; its initialisers are inert.
    let library = unsafe { libloading::Library::new(path) };
    library.map_err(|err| format!("load {}: {err}", path.display()))
}

macro_rules! symbol {
    ($library:expr, $name:literal) => {
        // SAFETY: the signature matches CrispASR v0.8.55's header
        // (crispasr_session.h / crispasr.h / ggml-backend.h).
        *unsafe { $library.get(concat!($name, "\0").as_bytes()) }
            .map_err(|err| format!("{}: {err}", $name))?
    };
}

impl Runtime {
    /// Load the runtime from `dir` ([`runtime_dir`]), by absolute path. Every
    /// downloaded file is re-hashed first; a mismatch deletes it and fails
    /// (the next download replaces it). A bundled runtime is the signed
    /// bundle's (the OS checks its signature on load).
    pub fn load(dir: &Path) -> Result<Runtime, String> {
        Runtime::load_build(dir, Build::Gpu)
    }

    /// NEW-78: load `build` from `dir` (verified like [`Runtime::load`]).
    pub fn load_build(dir: &Path, build: Build) -> Result<Runtime, String> {
        let available = match build {
            Build::Gpu => platform::supported() && platform::gpu_driver_present(),
            Build::Cpu => platform::cpu_supported(),
        };
        if !available {
            return Err(format!("no {build:?} runtime for this platform"));
        }
        for artifact in build.artifacts() {
            artifact::verify(dir, artifact).map_err(|err| err.to_string())?;
        }
        #[cfg(windows)]
        windows_parts::load_own();
        let (library_name, ggml_name) = build.libraries();
        let library = open_library(&dir.join(library_name))?;
        let ggml = open_library(&dir.join(ggml_name))?;
        let ggml_base = open_library(&dir.join(platform::GGML_BASE))?;
        let fns = Fns {
            set_gpu_backend: symbol!(library, "crispasr_set_gpu_backend"),
            open_explicit: symbol!(library, "crispasr_session_open_explicit"),
            close: symbol!(library, "crispasr_session_close"),
            set_codec_path: symbol!(library, "crispasr_session_set_codec_path"),
            set_voice: symbol!(library, "crispasr_session_set_voice"),
            set_target_language: symbol!(library, "crispasr_session_set_target_language"),
            set_reference_language: symbol!(library, "crispasr_session_set_tts_reference_language"),
            synthesize: symbol!(library, "crispasr_session_synthesize"),
            pcm_free: symbol!(library, "crispasr_pcm_free"),
            output_sample_rate: symbol!(library, "crispasr_session_output_sample_rate"),
            last_synth_error: symbol!(library, "crispasr_session_last_synth_error"),
            dev_count: symbol!(ggml, "ggml_backend_dev_count"),
            dev_get: symbol!(ggml, "ggml_backend_dev_get"),
            dev_type: symbol!(ggml_base, "ggml_backend_dev_type"),
            dev_memory: symbol!(ggml_base, "ggml_backend_dev_memory"),
            dev_description: symbol!(ggml_base, "ggml_backend_dev_description"),
            transcribe_lang: symbol!(library, "crispasr_session_transcribe_lang"),
            result_n_segments: symbol!(library, "crispasr_session_result_n_segments"),
            result_segment_text: symbol!(library, "crispasr_session_result_segment_text"),
            result_free: symbol!(library, "crispasr_session_result_free"),
            vad_default_context_params: symbol!(library, "whisper_vad_default_context_params"),
            vad_init: symbol!(library, "whisper_vad_init_from_file_with_params"),
            vad_detect: symbol!(library, "whisper_vad_detect_speech"),
            vad_detect_continue: symbol!(library, "whisper_vad_detect_speech_continue"),
            vad_n_probs: symbol!(library, "whisper_vad_n_probs"),
            vad_probs: symbol!(library, "whisper_vad_probs"),
            vad_free: symbol!(library, "whisper_vad_free"),
            qwen3: qwen3_fns(&library),
        };
        // NEW-78: CrispASR logs every VAD call and every decode at INFO; the
        // worker's stderr is the IDE's log, so only warnings and errors pass.
        // SAFETY: `whisper_log_set(ggml_log_callback, void*)` (crispasr.h);
        // a static callback that only reads the message.
        unsafe {
            if let Ok(log_set) = library.get::<LogSet>(b"whisper_log_set\0") {
                log_set(Some(log_warnings), std::ptr::null_mut());
            }
        }
        Ok(Runtime { fns, build, open_lock: Mutex::new(()), _ggml_base: ggml_base, _ggml: ggml, _library: library })
    }

    /// NEW-91: whether this build exports Qwen3-TTS's streaming entry point
    /// ([`Runtime::open_streaming_tts`]).
    pub fn streams_tts(&self) -> bool {
        self.fns.qwen3.is_some()
    }

    /// NEW-91: CrispASR's watermark detector on `pcm` (its score; the same
    /// detector for session and streamed output).
    pub fn watermark_score(&self, pcm: &[f32]) -> Option<f32> {
        let qwen3 = self.fns.qwen3.as_ref()?;
        // SAFETY: a valid slice, read only.
        Some(unsafe { (qwen3.watermark_detect)(pcm.as_ptr(), pcm.len() as c_int) })
    }

    /// NEW-91: open Qwen3-TTS (`model` + its `codec`) on its own streaming
    /// entry point, opened like a `qwen3-tts` session (same threads, GPU
    /// preference and flash attention). Err where the build lacks it.
    pub fn open_streaming_tts(&self, model: &Path, codec: &Path, device: Device) -> Result<StreamingTts<'_>, String> {
        let qwen3 = self.fns.qwen3.as_ref().ok_or("this CrispASR build has no qwen3-tts streaming")?;
        let backend_name = CString::new(match device {
            Device::Gpu => platform::gpu_backend(),
            Device::Cpu => "cpu",
        })
        .expect("static");
        let model_path = path_c(model)?;
        let codec_path = path_c(codec)?;
        let ctx = {
            let _open = self.open_lock.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
            // SAFETY: a by-value struct, valid C strings; the pointer is checked.
            unsafe {
                (self.fns.set_gpu_backend)(backend_name.as_ptr());
                let mut params = (qwen3.default_params)();
                params.n_threads = default_threads();
                params.verbosity = 0;
                params.use_gpu = device == Device::Gpu;
                params.flash_attn = true;
                // #EXP-2016: one call never runs to the KV ceiling.
                params.max_codec_steps = MAX_CODEC_STEPS;
                (qwen3.init)(model_path.as_ptr(), params)
            }
        };
        if ctx.is_null() {
            return Err(format!("qwen3-tts failed to open {}", model.display()));
        }
        let tts = StreamingTts { qwen3, ctx };
        // SAFETY: a live context and a valid C string.
        if unsafe { (qwen3.set_codec_path)(ctx, codec_path.as_ptr()) } != 0 {
            return Err(format!("qwen3-tts failed to load the codec {}", codec.display()));
        }
        Ok(tts)
    }

    /// NEW-78: the build this runtime was loaded from.
    pub fn build(&self) -> Build {
        self.build
    }

    /// Open `backend` on `model` on `device` with `threads` CPU threads (the
    /// preference is set and the session opened under [`Runtime::open_lock`]).
    fn open(&self, backend: &str, model: &Path, device: Device, threads: c_int) -> Result<SessionPtr, String> {
        let backend_name = CString::new(match device {
            Device::Gpu => platform::gpu_backend(),
            Device::Cpu => "cpu",
        })
        .expect("static");
        let model_path = path_c(model)?;
        let backend_c = CString::new(backend).map_err(|err| err.to_string())?;
        let _open = self.open_lock.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        // SAFETY: valid C strings; the session pointer is checked.
        let session = unsafe {
            (self.fns.set_gpu_backend)(backend_name.as_ptr());
            (self.fns.open_explicit)(model_path.as_ptr(), backend_c.as_ptr(), threads)
        };
        if session.is_null() {
            return Err(format!("{backend} failed to open {}", model.display()));
        }
        Ok(session)
    }

    /// NEW-78: open a speech-to-text session: `backend` (e.g. `parakeet`)
    /// on `model`, on `device`. #NEW-56: on the CPU with [`CPU_ASR_THREADS`].
    pub fn open_asr(&self, backend: &str, model: &Path, device: Device) -> Result<AsrSession<'_>, String> {
        let threads = match device {
            Device::Cpu => CPU_ASR_THREADS,
            Device::Gpu => default_threads(),
        };
        let session = self.open(backend, model, device, threads)?;
        Ok(AsrSession { runtime: self, session, device })
    }

    /// NEW-78: open a streaming Silero VAD on `model` (one thread, on the
    /// CPU: the graph is tiny and CrispASR runs it there regardless).
    pub fn open_vad(&self, model: &Path) -> Result<VadStream<'_>, String> {
        let model_path = path_c(model)?;
        // SAFETY: a by-value struct; a valid C string; the pointer is checked.
        let vad = unsafe {
            let mut params = (self.fns.vad_default_context_params)();
            params.n_threads = 1;
            params.use_gpu = false;
            (self.fns.vad_init)(model_path.as_ptr(), params)
        };
        if vad.is_null() {
            return Err(format!("the VAD failed to open {}", model.display()));
        }
        Ok(VadStream { runtime: self, vad, pending: Vec::new(), started: false })
    }

    /// The GPUs ggml's backends found (dedicated and integrated).
    pub fn gpus(&self) -> Vec<Gpu> {
        let mut gpus = Vec::new();
        // SAFETY: ggml's device registry; indices below its count are valid.
        unsafe {
            for index in 0..(self.fns.dev_count)() {
                let device = (self.fns.dev_get)(index);
                if device.is_null() {
                    continue;
                }
                let kind = (self.fns.dev_type)(device);
                if kind != GGML_DEVICE_GPU && kind != GGML_DEVICE_IGPU {
                    continue;
                }
                let (mut free, mut total) = (0usize, 0usize);
                (self.fns.dev_memory)(device, &mut free, &mut total);
                gpus.push(Gpu {
                    description: c_text((self.fns.dev_description)(device)),
                    integrated: kind == GGML_DEVICE_IGPU,
                    total_bytes: total as u64,
                    free_bytes: free as u64,
                });
            }
        }
        gpus
    }

    /// Open a text-to-speech session: `backend` (e.g. `qwen3-tts`) on
    /// `model`, with its `codec` companion, on `device`.
    pub fn open_tts(&self, backend: &str, model: &Path, codec: &Path, device: Device) -> Result<TtsSession<'_>, String> {
        let session = TtsSession { runtime: self, session: self.open(backend, model, device, default_threads())? };
        let codec_path = path_c(codec)?;
        // SAFETY: a live session and a valid C string.
        if unsafe { (self.fns.set_codec_path)(session.session, codec_path.as_ptr()) } != 0 {
            return Err(format!("{backend} failed to load the codec {}", codec.display()));
        }
        Ok(session)
    }
}

fn qwen3_fns(library: &libloading::Library) -> Option<Qwen3Fns> {
    macro_rules! optional {
        ($name:literal) => {
            // SAFETY: the signature matches CrispASR v0.8.55's qwen3_tts.h /
            // crispasr.h.
            *unsafe { library.get(concat!($name, "\0").as_bytes()) }.ok()?
        };
    }
    Some(Qwen3Fns {
        default_params: optional!("qwen3_tts_context_default_params"),
        init: optional!("qwen3_tts_init_from_file"),
        free: optional!("qwen3_tts_free"),
        set_codec_path: optional!("qwen3_tts_set_codec_path"),
        set_voice: optional!("qwen3_tts_set_voice_prompt_with_text"),
        set_language: optional!("qwen3_tts_set_language_by_name"),
        set_seed: optional!("qwen3_tts_set_seed"),
        synthesize: optional!("qwen3_tts_synthesize"),
        synthesize_streaming: optional!("qwen3_tts_synthesize_streaming"),
        pcm_free: optional!("qwen3_tts_pcm_free"),
        watermark_embed: optional!("crispasr_watermark_embed"),
        watermark_detect: optional!("crispasr_watermark_detect"),
    })
}

type LogSet = unsafe extern "C" fn(Option<LogCallback>, *mut c_void);

/// ggml's log levels (`GGML_LOG_LEVEL_WARN` / `_ERROR`).
const GGML_LOG_WARN: c_int = 3;
const GGML_LOG_ERROR: c_int = 4;

unsafe extern "C" fn log_warnings(level: c_int, text: *const c_char, _user: *mut c_void) {
    if level == GGML_LOG_WARN || level == GGML_LOG_ERROR {
        let line = c_text(text);
        let line = line.trim_end();
        if !line.is_empty() {
            use std::io::Write as _;
            // Not `eprintln!`: a panic in here would end the process.
            let _ = writeln!(std::io::stderr(), "crispasr: {line}");
        }
    }
}

fn c_text(text: *const c_char) -> String {
    if text.is_null() {
        return String::new();
    }
    // SAFETY: CrispASR/ggml return NUL-terminated strings they own.
    unsafe { CStr::from_ptr(text) }.to_string_lossy().into_owned()
}

fn path_c(path: &Path) -> Result<CString, String> {
    CString::new(path.to_string_lossy().as_bytes()).map_err(|_| format!("{} is not a valid path", path.display()))
}

/// The CPU threads a session gets by default: the machine's, at most 8.
fn default_threads() -> c_int {
    std::thread::available_parallelism().map(|n| n.get().clamp(1, 8) as c_int).unwrap_or(4)
}

/// #NEW-56: Parakeet's threads on a CPU-only box. ggml's workers spin, so
/// 8 threads cost ~0.76 CPU-s per 2 s wake check against ~0.42 on 2 (measured
/// on mint, 2026-10-27); the wake word checks every speech segment, push to
/// talk pays ~70 ms more per segment.
pub const CPU_ASR_THREADS: c_int = 2;

/// One open TTS session (a resident model). One thread at a time.
pub struct TtsSession<'a> {
    runtime: &'a Runtime,
    session: SessionPtr,
}

// SAFETY: as [`AsrSession`].
unsafe impl Send for TtsSession<'_> {}

impl TtsSession<'_> {
    /// Clone the voice of `wav` (its transcript `ref_text`), spoken in
    /// `language`; the next utterances speak `language` in that voice.
    pub fn set_voice(&mut self, wav: &Path, ref_text: &str, language: &str) -> Result<(), String> {
        let wav_c = path_c(wav)?;
        let text_c = CString::new(ref_text).map_err(|_| "the transcript has a NUL byte".to_string())?;
        let language_c = CString::new(language).map_err(|err| err.to_string())?;
        let fns = &self.runtime.fns;
        // SAFETY: a live session and valid C strings.
        unsafe {
            (fns.set_target_language)(self.session, language_c.as_ptr());
            (fns.set_reference_language)(self.session, language_c.as_ptr());
            if (fns.set_voice)(self.session, wav_c.as_ptr(), text_c.as_ptr()) != 0 {
                return Err(format!("the voice {} failed to load", wav.display()));
            }
        }
        Ok(())
    }

    /// Synthesize `text` (one sentence or more) into mono PCM at
    /// [`TtsSession::sample_rate`]. CrispASR watermarks every clip.
    pub fn synthesize(&mut self, text: &str) -> Result<Vec<f32>, String> {
        let text_c = CString::new(text).map_err(|_| "the text has a NUL byte".to_string())?;
        let fns = &self.runtime.fns;
        let mut samples: c_int = 0;
        // SAFETY: a live session; the returned buffer is ours until pcm_free.
        unsafe {
            let pcm = (fns.synthesize)(self.session, text_c.as_ptr(), &mut samples);
            if pcm.is_null() {
                let error = c_text((fns.last_synth_error)(self.session));
                return Err(if error.is_empty() { "synthesis failed".into() } else { error });
            }
            let out = std::slice::from_raw_parts(pcm, samples.max(0) as usize).to_vec();
            (fns.pcm_free)(pcm);
            Ok(out)
        }
    }

    pub fn sample_rate(&self) -> u32 {
        // SAFETY: a live session.
        let rate = unsafe { (self.runtime.fns.output_sample_rate)(self.session) };
        if rate > 0 { rate as u32 } else { 24_000 }
    }
}

impl Drop for TtsSession<'_> {
    fn drop(&mut self) {
        // SAFETY: closed exactly once.
        unsafe { (self.runtime.fns.close)(self.session) };
    }
}

/// NEW-91: Qwen3-TTS on its own streaming entry point: the same model,
/// voice prompt and sampling as a `qwen3-tts` [`TtsSession`], but the audio
/// arrives every `chunk_frames` codec frames (12.5 per second) while the
/// talker still generates. The codec decodes each window with 96 frames of
/// left context, so the chunks join into the whole-clip decode. Every chunk
/// is watermarked here (`crispasr_watermark_embed`, the mark the session
/// puts on its clips). Output at 24 kHz. One thread at a time.
pub struct StreamingTts<'a> {
    qwen3: &'a Qwen3Fns,
    ctx: Qwen3Ptr,
}

// SAFETY: as [`AsrSession`].
unsafe impl Send for StreamingTts<'_> {}

/// The codec's output rate.
pub const QWEN3_TTS_RATE: u32 = 24_000;

/// #EXP-2016: the most codec frames (12.5 a second) one streamed synthesis
/// runs: 60 s of audio. Unset, Qwen3-TTS runs to its KV ceiling (4096
/// frames, minutes of compute) on a trajectory that never ends (hundreds
/// of consonants read aloud); a spoken sentence is far shorter.
pub const MAX_CODEC_STEPS: c_int = 750;

impl StreamingTts<'_> {
    /// Clone the voice of `wav` (its transcript `ref_text`), spoken in
    /// `language` (ISO 639-1, as a session's target language).
    pub fn set_voice(&mut self, wav: &Path, ref_text: &str, language: &str) -> Result<(), String> {
        let wav_c = path_c(wav)?;
        let text_c = CString::new(ref_text).map_err(|_| "the transcript has a NUL byte".to_string())?;
        let name = CString::new(qwen3_language(language)).map_err(|err| err.to_string())?;
        // SAFETY: a live context and valid C strings.
        unsafe {
            if (self.qwen3.set_voice)(self.ctx, wav_c.as_ptr(), text_c.as_ptr()) != 0 {
                return Err(format!("the voice {} failed to load", wav.display()));
            }
            (self.qwen3.set_language)(self.ctx, name.as_ptr());
        }
        Ok(())
    }

    /// Synthesize `text`, handing each watermarked chunk to `on_chunk` as it
    /// is decoded (the first after `chunk_frames` frames).
    pub fn synthesize(&mut self, text: &str, chunk_frames: u32, on_chunk: &mut dyn FnMut(&[f32])) -> Result<(), String> {
        struct Hook<'h> {
            embed: unsafe extern "C" fn(*mut f32, c_int, f32),
            on_chunk: &'h mut dyn FnMut(&[f32]),
            panicked: bool,
        }
        unsafe extern "C" fn trampoline(pcm: *const f32, samples: c_int, _final: c_int, user: *mut c_void) {
            // SAFETY: `user` is the `Hook` below, alive for the call.
            let hook = unsafe { &mut *(user as *mut Hook<'_>) };
            if pcm.is_null() || samples <= 0 || hook.panicked {
                return;
            }
            // SAFETY: CrispASR's chunk, valid for the callback.
            let mut chunk = unsafe { std::slice::from_raw_parts(pcm, samples as usize) }.to_vec();
            // SAFETY: our own buffer.
            unsafe { (hook.embed)(chunk.as_mut_ptr(), chunk.len() as c_int, -1.0) };
            let on_chunk = &mut hook.on_chunk;
            // Never unwind into C.
            if std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| on_chunk(&chunk))).is_err() {
                hook.panicked = true;
            }
        }
        let text_c = CString::new(text).map_err(|_| "the text has a NUL byte".to_string())?;
        let mut hook = Hook { embed: self.qwen3.watermark_embed, on_chunk, panicked: false };
        let mut samples: c_int = 0;
        // SAFETY: a live context; `hook` outlives the call; the returned
        // buffer (the whole clip) is freed at once.
        let pcm = unsafe {
            (self.qwen3.synthesize_streaming)(
                self.ctx,
                text_c.as_ptr(),
                chunk_frames.max(1) as c_int,
                -1,
                Some(trampoline),
                &mut hook as *mut Hook<'_> as *mut c_void,
                &mut samples,
            )
        };
        if pcm.is_null() {
            return Err("synthesis failed".into());
        }
        // SAFETY: the clip CrispASR returned, freed exactly once.
        unsafe { (self.qwen3.pcm_free)(pcm) };
        if hook.panicked {
            return Err("the audio sink panicked".into());
        }
        Ok(())
    }

    /// The whole clip at once (unmarked; for comparing with the stream).
    pub fn synthesize_unmarked(&mut self, text: &str) -> Result<Vec<f32>, String> {
        let text_c = CString::new(text).map_err(|_| "the text has a NUL byte".to_string())?;
        let mut samples: c_int = 0;
        // SAFETY: a live context; the buffer is copied and freed once.
        unsafe {
            let pcm = (self.qwen3.synthesize)(self.ctx, text_c.as_ptr(), &mut samples);
            if pcm.is_null() {
                return Err("synthesis failed".into());
            }
            let out = std::slice::from_raw_parts(pcm, samples.max(0) as usize).to_vec();
            (self.qwen3.pcm_free)(pcm);
            Ok(out)
        }
    }

    /// The sampler's seed (the next synthesis starts from it).
    pub fn set_seed(&mut self, seed: u64) {
        // SAFETY: a live context.
        unsafe { (self.qwen3.set_seed)(self.ctx, seed) };
    }
}

impl Drop for StreamingTts<'_> {
    fn drop(&mut self) {
        // SAFETY: freed exactly once.
        unsafe { (self.qwen3.free)(self.ctx) };
    }
}

/// qwen3-tts names its languages in English (`German`), as the session's
/// `ca_iso_to_english_lang` maps a target language (the engine speaks
/// `en` and `de`).
fn qwen3_language(language: &str) -> &str {
    match language {
        "en" => "English",
        "de" => "German",
        other => other,
    }
}

/// NEW-78: one open speech-to-text session (a resident model). One thread at
/// a time.
pub struct AsrSession<'a> {
    runtime: &'a Runtime,
    session: SessionPtr,
    device: Device,
}

/// The shortest clip a transcription says anything about (one 25 ms window).
const ASR_WINDOW: usize = 400;

// SAFETY: the libraries keep per thread only scratch buffers and what an open
// call reads (their TLS symbols), nothing of an open session; and every call
// takes `&mut self`.
unsafe impl Send for AsrSession<'_> {}

impl AsrSession<'_> {
    /// Transcribe mono 16 kHz `pcm` spoken in `language` (an ISO-639-1
    /// hint); the segments' text joined by spaces, untrimmed.
    pub fn transcribe(&mut self, pcm: &[f32], language: &str) -> Result<String, String> {
        let language_c = CString::new(language).map_err(|err| err.to_string())?;
        let samples = c_int::try_from(pcm.len()).map_err(|_| "the clip is too long".to_string())?;
        let fns = &self.runtime.fns;
        // SAFETY: a live session; the result is ours until result_free.
        unsafe {
            let result = (fns.transcribe_lang)(self.session, pcm.as_ptr(), samples, language_c.as_ptr());
            if result.is_null() {
                return Err("transcription failed".into());
            }
            let mut text = String::new();
            let segments = (fns.result_n_segments)(result).max(0);
            // #ARC-46: a card without memory for the encoder is no error to
            // CrispASR 0.8.55. Silence is one segment without a word.
            if segments == 0 && self.device != Device::Cpu && pcm.len() >= ASR_WINDOW {
                (fns.result_free)(result);
                return Err("the graphics card heard nothing at all (out of memory?)".into());
            }
            for index in 0..segments {
                if !text.is_empty() {
                    text.push(' ');
                }
                text.push_str(&c_text((fns.result_segment_text)(result, index)));
            }
            (fns.result_free)(result);
            Ok(text)
        }
    }
}

impl Drop for AsrSession<'_> {
    fn drop(&mut self) {
        // SAFETY: closed exactly once.
        unsafe { (self.runtime.fns.close)(self.session) };
    }
}

/// NEW-78: Silero's frame: 512 samples = 32 ms at 16 kHz.
pub const VAD_FRAME: usize = 512;

/// NEW-78: a streaming Silero VAD: the recurrent state carries across
/// [`VadStream::push`] calls, so a stream is scored one chunk at a time.
pub struct VadStream<'a> {
    runtime: &'a Runtime,
    vad: VadPtr,
    /// Samples short of a whole frame, scored with the next push.
    pending: Vec<f32>,
    /// The first call RESETS the recurrent state: a fresh context's state
    /// is uncleared memory, which scored seconds of speech as silence.
    started: bool,
}

impl VadStream<'_> {
    /// Score `samples` (mono 16 kHz, any length): one speech probability
    /// per whole [`VAD_FRAME`] completed by them, in order.
    pub fn push(&mut self, samples: &[f32]) -> Result<Vec<f32>, String> {
        self.pending.extend_from_slice(samples);
        let whole = self.pending.len() / VAD_FRAME * VAD_FRAME;
        if whole == 0 {
            return Ok(Vec::new());
        }
        let fns = &self.runtime.fns;
        // SAFETY: a live VAD context; `whole` samples are initialised; the
        // probabilities are read before the next call replaces them.
        let probs = unsafe {
            let detect = if self.started { fns.vad_detect_continue } else { fns.vad_detect };
            if !detect(self.vad, self.pending.as_ptr(), whole as c_int) {
                return Err("the VAD failed".into());
            }
            let count = (fns.vad_n_probs)(self.vad).max(0) as usize;
            let probs = (fns.vad_probs)(self.vad);
            if probs.is_null() { Vec::new() } else { std::slice::from_raw_parts(probs, count).to_vec() }
        };
        self.pending.drain(..whole);
        self.started = true;
        Ok(probs)
    }
}

impl Drop for VadStream<'_> {
    fn drop(&mut self) {
        // SAFETY: freed exactly once.
        unsafe { (self.runtime.fns.vad_free)(self.vad) };
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn qwen3_params_match_the_c_layout() {
        // qwen3_tts_context_params (v0.8.55): int, int, bool, float, uint64_t, int, bool.
        assert_eq!(std::mem::size_of::<super::Qwen3Params>(), 32);
        assert_eq!(std::mem::align_of::<super::Qwen3Params>(), 8);
    }

    /// Device pass 2026-11-03: every downloaded runtime keeps the ggml base
    /// library the device getters are resolved from (Windows: never through
    /// ggml.dll).
    #[test]
    fn every_runtime_keeps_the_ggml_base_library() {
        use super::platform;
        let gpu = platform::GPU_BUILDS.iter().map(|build| build.artifacts);
        for artifacts in gpu.chain([platform::CPU_ARTIFACTS]) {
            if artifacts.is_empty() {
                continue;
            }
            let kept: Vec<&str> = artifacts.iter().flat_map(|artifact| artifact.keep.iter().map(|(_, name)| *name)).collect();
            assert!(kept.contains(&platform::GGML_BASE), "{kept:?}");
        }
    }

    /// #EXP-2311: every GPU build of a platform unpacks into its own dir
    /// (they share library names), apart from the CPU build and the old pins.
    #[test]
    fn every_build_has_its_own_dir() {
        use super::platform;
        let mut dirs: Vec<&str> = platform::GPU_BUILDS.iter().map(|build| build.dir).collect();
        if platform::cpu_supported() {
            dirs.push(platform::CPU_RUNTIME_DIR);
        }
        let unique: std::collections::BTreeSet<&str> = dirs.iter().copied().collect();
        assert_eq!(unique.len(), dirs.len(), "{dirs:?}");
        assert!(dirs.iter().all(|dir| !platform::PREVIOUS_DIRS.contains(dir)), "{dirs:?}");
        assert!(dirs.iter().all(|dir| dir.contains(platform::VERSION)), "{dirs:?}");
    }

    /// #EXP-2311: what an old pin downloaded and the new one still pins (the
    /// NVIDIA wheels) moves over; the old dir goes.
    #[test]
    fn an_old_runtime_dir_is_retired() {
        use super::artifact::{self, Artifact, Pack};
        let data = std::env::temp_dir().join(format!("crispasr-retire-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&data);
        let talk = data.join("talk");
        let old = talk.join("crispasr-0.8.45");
        std::fs::create_dir_all(&old).unwrap();
        static KEPT: Artifact =
            Artifact { id: "wheel", url: "", sha256: "pin", size: 1, pack: Pack::File, keep: &[("x", "libkept.so.12")] };
        std::fs::write(old.join("libkept.so.12"), "wheel").unwrap();
        std::fs::write(old.join(".wheel.sha256"), "pin\nabc  libkept.so.12\n").unwrap();
        std::fs::write(old.join("libcrispasr.so.1"), "old").unwrap();
        let new = talk.join("crispasr-0.8.55");

        super::retire_old_runtimes_into(&data, &new, &[KEPT]);
        assert!(artifact::is_ready(&new, &KEPT));
        assert!(!old.exists());
        // Nothing left to retire: a no-op.
        super::retire_old_runtimes_into(&data, &new, &[KEPT]);
        assert!(artifact::is_ready(&new, &KEPT));
        let _ = std::fs::remove_dir_all(&data);
    }

    #[test]
    fn qwen3_names_languages_in_english() {
        assert_eq!(super::qwen3_language("de"), "German");
        assert_eq!(super::qwen3_language("en"), "English");
    }
}
