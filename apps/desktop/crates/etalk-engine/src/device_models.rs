//! #EXP-2248: THE report of `devices.models` (fixtures/device-models.json),
//! for both hosts of the speech worker (the IDE and the CLI daemon).
//!
//! BUNDLED PINS ONLY: every model this build can hold is a pinned
//! [`Artifact`] compiled in (etalk-crispasr's models and platform runtimes,
//! etalk-wakeword's front end and classifiers); a logical item sums its
//! files. The state comes from the disk (a verified manifest = installed; a
//! `<id>.part` under a held download lock = downloading, its bytes so far
//! = received) and the host's [`Live`] (in use, the last failure, no GPU).
//! `received` moves in whole percent steps, so a download changes the
//! report (and with it the heartbeat) at most a hundred times.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use etalk::device_models::{abbreviate_home, failure_sentence, DeviceModels, Hardware, Live, ModelItem, Needs};
use etalk_crispasr::artifact::{self, Artifact};
use etalk_crispasr::{models, platform, Build};

/// What the speech needs of a GPU, in the unit the fixture writes as GB: the
/// voice's 4.7 GB ([`crate::MIN_CARD_BYTES`]; a Mac's 4.0), so that every
/// place names the same number, and the transcriber's own measured peak.
const TTS_VRAM_MB: u64 = if cfg!(target_os = "macos") { 4096 } else { 4813 };
const STT_VRAM_MB: u64 = 1638;

/// The file the worker writes the GPU it found into (the hardware line).
const GPU_FILE: &str = "gpu.txt";

/// The worker found `description` with `total_bytes` (the hardware line).
pub(crate) fn remember_gpu(data_dir: &Path, description: &str, total_bytes: u64) {
    let path = etalk::voice_data_dir(data_dir).join(GPU_FILE);
    let text = format!("{}\n{total_bytes}\n", description.replace('\n', " "));
    if std::fs::read_to_string(&path).ok().as_deref() != Some(text.as_str()) {
        let _ = std::fs::write(&path, text);
    }
}

fn remembered_gpu(talk: &Path) -> Option<(String, u64)> {
    let text = std::fs::read_to_string(talk.join(GPU_FILE)).ok()?;
    let mut lines = text.lines();
    let name = lines.next()?.trim().to_string();
    let bytes = lines.next()?.trim().parse().ok()?;
    (!name.is_empty()).then_some((name, bytes))
}

/// The platform probes, once per process (loading the GPU driver's library
/// runs its initialisers: never on every beat).
struct Probes {
    build: Option<Build>,
    gpu_runtime: bool,
    ram_mb: Option<u64>,
}

fn probes() -> &'static Probes {
    static PROBES: OnceLock<Probes> = OnceLock::new();
    PROBES.get_or_init(|| Probes {
        build: Build::for_this_machine(),
        gpu_runtime: platform::supported() && platform::gpu_driver_present(),
        ram_mb: ram_mb(),
    })
}

#[cfg(target_os = "linux")]
fn ram_mb() -> Option<u64> {
    let text = std::fs::read_to_string("/proc/meminfo").ok()?;
    let line = text.lines().find(|line| line.starts_with("MemTotal:"))?;
    let kb: u64 = line.split_whitespace().nth(1)?.parse().ok()?;
    Some(kb / 1024)
}

#[cfg(target_os = "macos")]
fn ram_mb() -> Option<u64> {
    let mut bytes: u64 = 0;
    let mut size = std::mem::size_of::<u64>();
    // SAFETY: hw.memsize is a u64; `size` says how much room `bytes` has.
    let ok = unsafe {
        libc::sysctlbyname(c"hw.memsize".as_ptr(), (&mut bytes as *mut u64).cast(), &mut size, std::ptr::null_mut(), 0)
    } == 0;
    ok.then_some(bytes / (1024 * 1024))
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
fn ram_mb() -> Option<u64> {
    None
}

/// Free bytes on the volume holding `path` (its nearest existing ancestor).
pub(crate) fn free_bytes(path: &Path) -> Option<u64> {
    let mut probe = path;
    while !probe.exists() {
        probe = probe.parent()?;
    }
    free_bytes_at(probe)
}

#[cfg(unix)]
fn free_bytes_at(path: &Path) -> Option<u64> {
    use std::os::unix::ffi::OsStrExt;
    let path = std::ffi::CString::new(path.as_os_str().as_bytes()).ok()?;
    // SAFETY: a NUL-terminated path and a zeroed out-parameter statvfs fills.
    let mut stat: libc::statvfs = unsafe { std::mem::zeroed() };
    if unsafe { libc::statvfs(path.as_ptr(), &mut stat) } != 0 {
        return None;
    }
    #[allow(clippy::unnecessary_cast)]
    Some((stat.f_bavail as u64).saturating_mul(stat.f_frsize as u64))
}

#[cfg(windows)]
fn free_bytes_at(path: &Path) -> Option<u64> {
    use std::os::windows::ffi::OsStrExt;
    let wide: Vec<u16> = path.as_os_str().encode_wide().chain(std::iter::once(0)).collect();
    let mut available: u64 = 0;
    // SAFETY: a NUL-terminated UTF-16 path, a valid u64, and two optional
    // out-parameters left out.
    let ok = unsafe {
        windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW(wide.as_ptr(), &mut available, std::ptr::null_mut(), std::ptr::null_mut())
    };
    (ok != 0).then_some(available)
}

#[cfg(not(any(unix, windows)))]
fn free_bytes_at(_path: &Path) -> Option<u64> {
    None
}

fn home() -> Option<PathBuf> {
    std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).filter(|home| !home.is_empty()).map(PathBuf::from)
}

/// The wake word's files: the front end, then every shipped classifier.
fn wake_artifacts() -> &'static [Artifact] {
    static ALL: OnceLock<Vec<Artifact>> = OnceLock::new();
    ALL.get_or_init(|| {
        let mut all = vec![
            crate::wake_model::artifact(etalk_wakeword::models::MELSPECTROGRAM),
            crate::wake_model::artifact(etalk_wakeword::models::EMBEDDING),
        ];
        all.extend(etalk_wakeword::models::MODELS.iter().filter(|model| model.published()).map(|model| crate::wake_model::artifact(model.classifier)));
        all
    })
}

/// One logical model: its files and what it says about itself.
struct Spec {
    id: &'static str,
    kind: &'static str,
    role: &'static str,
    name: &'static str,
    version: Option<String>,
    quant: Option<String>,
    files: Vec<(PathBuf, Artifact)>,
    needs: Option<Needs>,
    active: Option<bool>,
}

/// What the disk says of a spec's files.
#[derive(Debug, Default, PartialEq, Eq)]
struct OnDisk {
    ready: bool,
    /// Bytes so far when one of its files downloads right now.
    downloading: Option<u64>,
}

/// A download lock someone holds right now (a `.part` without one is a
/// leftover the hosts sweep).
fn lock_held(dir: &Path) -> bool {
    let Ok(lock) = std::fs::File::open(dir.join(artifact::LOCK_FILE)) else { return false };
    matches!(lock.try_lock(), Err(std::fs::TryLockError::WouldBlock))
}

fn on_disk(files: &[(PathBuf, Artifact)]) -> OnDisk {
    let mut received = 0u64;
    let mut ready = true;
    let mut running = false;
    for (dir, file) in files {
        if artifact::is_ready(dir, file) {
            received += file.size;
            continue;
        }
        ready = false;
        let part = dir.join(format!("{}.part", file.id));
        if let Ok(meta) = std::fs::metadata(&part) {
            if lock_held(dir) {
                running = true;
                received += meta.len().min(file.size);
            }
        }
    }
    OnDisk { ready, downloading: (!ready && running).then_some(received) }
}

/// `received` in whole percent steps of `total` (the report's throttle).
fn whole_percent(received: u64, total: u64) -> u64 {
    if total == 0 {
        return 0;
    }
    let percent = (u128::from(received.min(total)) * 100 / u128::from(total)) as u64;
    (u128::from(total) * u128::from(percent) / 100) as u64
}

fn runtime_quant(build: Build) -> &'static str {
    match (build, platform::gpu_backend()) {
        (Build::Cpu, _) => "CPU",
        (_, "cuda") => "CUDA",
        (_, "vulkan") => "Vulkan",
        (_, "metal") => "Metal",
        _ => "CPU",
    }
}

fn runtime_version() -> Option<String> {
    Some(platform::VERSION.to_string())
}

/// The runtime shipped inside the app bundle (macOS): its libraries' size.
fn bundled_bytes(dir: &Path) -> u64 {
    std::fs::read_dir(dir)
        .map(|entries| {
            entries
                .flatten()
                .filter(|entry| {
                    let name = entry.file_name();
                    let name = name.to_string_lossy();
                    name.starts_with("libcrispasr") || name.starts_with("libggml")
                })
                .filter_map(|entry| entry.metadata().ok())
                .filter(|meta| meta.is_file())
                .map(|meta| meta.len())
                .sum()
        })
        .unwrap_or(0)
}

fn specs(data_dir: &Path, live: &Live, build: Option<Build>) -> Vec<Spec> {
    let models_dir = etalk::voice_data_dir(data_dir).join(models::MODELS_DIR);
    let in_models = |files: &[Artifact]| files.iter().map(|file| (models_dir.clone(), *file)).collect::<Vec<_>>();
    let wake_dir = crate::wake_model::dir(data_dir);
    let runtime_files = build
        .map(|build| {
            let dir = etalk_crispasr::runtime_dir_of(data_dir, build);
            build.artifacts().iter().map(|file| (dir.clone(), *file)).collect()
        })
        .unwrap_or_default();
    vec![
        Spec {
            id: "voice.stt",
            kind: "voice",
            role: "stt",
            name: "Parakeet TDT 0.6B v3",
            version: None,
            quant: Some("Q8_0".into()),
            files: in_models(&[models::PARAKEET_TDT_0_6B_V3]),
            needs: Some(Needs { vram_mb: Some(STT_VRAM_MB), ram_mb: None }),
            active: Some(live.voice),
        },
        Spec {
            id: "voice.vad",
            kind: "voice",
            role: "vad",
            name: "Silero VAD",
            version: Some("6.2".into()),
            quant: None,
            files: in_models(&[models::SILERO_VAD_V6_2]),
            needs: None,
            active: Some(live.voice),
        },
        Spec {
            id: "voice.tts",
            kind: "voice",
            role: "tts",
            name: "Qwen3-TTS 0.6B",
            version: None,
            quant: Some("F16".into()),
            files: in_models(&[models::QWEN3_TTS_0_6B_BASE, models::QWEN3_TTS_CODEC]),
            needs: Some(Needs { vram_mb: Some(TTS_VRAM_MB), ram_mb: None }),
            active: Some(live.voice),
        },
        Spec {
            id: "voice.wake",
            kind: "voice",
            role: "wake",
            name: "openWakeWord",
            version: Some("0.5.1".into()),
            quant: None,
            files: wake_artifacts().iter().map(|file| (wake_dir.clone(), *file)).collect(),
            needs: None,
            active: Some(live.wake),
        },
        Spec {
            id: "runtime.speech",
            kind: "runtime",
            role: "runtime",
            name: "CrispASR",
            version: runtime_version(),
            quant: build.map(runtime_quant).map(str::to_string),
            files: runtime_files,
            needs: None,
            active: None,
        },
    ]
}

/// The inputs of [`report_from`] that are not on disk.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Machine {
    /// The runtime build this machine loads (None = none pinned here).
    pub build: Option<Build>,
    /// The runtime ships in the app bundle (macOS), there.
    pub bundled: Option<PathBuf>,
    /// The GPU speech can run on at all (a runtime + its driver).
    pub gpu_runtime: bool,
    pub ram_mb: Option<u64>,
    pub home: Option<PathBuf>,
}

/// THE report of this device now: the disk, the host's [`Live`] state and
/// the platform probes.
pub fn report(data_dir: &Path) -> DeviceModels {
    let probes = probes();
    let machine = Machine {
        build: probes.build,
        bundled: platform::bundled_dir(),
        gpu_runtime: probes.gpu_runtime,
        ram_mb: probes.ram_mb,
        home: home(),
    };
    let mut report = report_from(data_dir, &etalk::device_models::live(), &machine);
    // #EXP-2302: the owner's imported UI generation models + their runtime.
    report.items.extend(genui_local::local::report_items(data_dir));
    report
}

/// #EXP-2302: the owner's command on one model of [`report`]: a `ui` model
/// or the UI runtime runs through `genui_local`, everything else through
/// etalk's rules. `Ok(sentence)` done, `Err(sentence)` refused or failed.
pub fn run(data_dir: &Path, action: &str, model_id: &str, report: &DeviceModels) -> Result<String, String> {
    let kind = report.items.iter().find(|item| item.id == model_id).map(|item| item.kind.as_str());
    if genui_local::local::owns(model_id, kind) {
        return genui_local::local::run(data_dir, action, model_id);
    }
    etalk::device_models::run(action, model_id, report)
}

/// [`report`] with every input given (tests).
pub fn report_from(data_dir: &Path, live: &Live, machine: &Machine) -> DeviceModels {
    let talk = etalk::voice_data_dir(data_dir);
    let specs = specs(data_dir, live, machine.build);
    let disk: Vec<OnDisk> = specs.iter().map(|spec| on_disk(&spec.files)).collect();
    let any_downloading = disk.iter().any(|disk| disk.downloading.is_some());
    // The speech's "too slow" verdict (no-gpu.txt) or the worker's word.
    let no_gpu = !machine.gpu_runtime || live.no_gpu || talk.join("no-gpu.txt").is_file();
    let failure = live.failure.as_deref().map(failure_sentence);
    let items = specs
        .into_iter()
        .zip(disk)
        .map(|(spec, disk)| {
            let bytes: u64 = spec.files.iter().map(|(_, file)| file.size).sum();
            let mut item = ModelItem {
                id: spec.id.into(),
                kind: spec.kind.into(),
                role: spec.role.into(),
                name: spec.name.into(),
                version: spec.version,
                quant: spec.quant,
                bytes,
                state: String::new(),
                received: None,
                error: None,
                active: spec.active,
                needs: spec.needs,
                sha256: None,
            };
            // The wake word downloads quietly on its own (its phrase falls
            // back to the transcript): never failed, never queued.
            let wanted = spec.active == Some(true) || (spec.kind == "runtime" && live.voice);
            let quiet = spec.role == "wake";
            item.state = if spec.kind == "runtime" && machine.bundled.is_some() {
                item.bytes = machine.bundled.as_deref().map(bundled_bytes).unwrap_or(0);
                "bundled"
            } else if spec.kind == "runtime" && machine.build.is_none() {
                "unsupported"
            } else if disk.ready {
                "installed"
            } else if let Some(received) = disk.downloading {
                item.received = Some(whole_percent(received, bytes));
                "downloading"
            } else if spec.role == "tts" && no_gpu {
                "unsupported"
            } else if wanted && !quiet && failure.is_some() {
                item.error = failure.clone();
                "failed"
            } else if wanted && any_downloading {
                "queued"
            } else {
                "absent"
            }
            .into();
            item
        })
        .collect();
    let gpu = remembered_gpu(&talk);
    let hardware = Hardware {
        gpu: gpu.as_ref().map(|(name, _)| name.clone()),
        vram_mb: gpu.as_ref().map(|(_, bytes)| bytes / (1024 * 1024)).filter(|mb| *mb > 0),
        ram_mb: machine.ram_mb,
    };
    let none = hardware.gpu.is_none() && hardware.ram_mb.is_none();
    DeviceModels {
        dir: abbreviate_home(&talk, machine.home.as_deref()),
        free_bytes: free_bytes(&talk),
        hardware: (!none).then_some(hardware),
        items,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("exp-device-models-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn linux_gpu() -> Machine {
        Machine { build: Some(Build::Gpu), bundled: None, gpu_runtime: true, ram_mb: Some(65536), home: None }
    }

    fn state<'a>(report: &'a DeviceModels, id: &str) -> &'a ModelItem {
        report.items.iter().find(|item| item.id == id).unwrap()
    }

    /// A verified file as `artifact::ensure` leaves it: the kept files and
    /// the manifest (the pin, then each file's sha).
    fn install(dir: &Path, file: &Artifact) {
        std::fs::create_dir_all(dir).unwrap();
        let mut manifest = format!("{}\n", file.sha256);
        for (_, name) in file.keep {
            std::fs::write(dir.join(name), b"x").unwrap();
            manifest.push_str(&format!("00  {name}\n"));
        }
        std::fs::write(dir.join(format!(".{}.sha256", file.id)), manifest).unwrap();
    }

    #[test]
    fn nothing_on_disk_reads_absent_in_fixture_order() {
        let data = temp("absent");
        let report = report_from(&data, &Live::default(), &linux_gpu());
        let ids: Vec<&str> = report.items.iter().map(|item| item.id.as_str()).collect();
        assert_eq!(ids, ["voice.stt", "voice.vad", "voice.tts", "voice.wake", "runtime.speech"]);
        assert!(report.items.iter().all(|item| item.state == "absent"), "{report:?}");
        assert_eq!(state(&report, "voice.tts").bytes, 1_834_817_248 + 358_453_280);
        assert_eq!(state(&report, "voice.stt").needs, Some(Needs { vram_mb: Some(1638), ram_mb: None }));
        assert_eq!(state(&report, "voice.stt").active, Some(false));
        assert_eq!(state(&report, "runtime.speech").active, None);
        assert_eq!(state(&report, "runtime.speech").version.as_deref(), Some("0.8.55"));
        assert!(report.dir.ends_with("talk"));
        assert_eq!(report.hardware, Some(Hardware { gpu: None, vram_mb: None, ram_mb: Some(65536) }));
        let _ = std::fs::remove_dir_all(&data);
    }

    #[test]
    fn verified_files_are_installed_and_the_wake_word_sums_its_files() {
        let data = temp("installed");
        let models_dir = data.join("talk").join(models::MODELS_DIR);
        install(&models_dir, &models::SILERO_VAD_V6_2);
        for file in wake_artifacts() {
            install(&crate::wake_model::dir(&data), file);
        }
        let live = Live { voice: true, wake: true, ..Default::default() };
        let report = report_from(&data, &live, &linux_gpu());
        assert_eq!(state(&report, "voice.vad").state, "installed");
        assert_eq!(state(&report, "voice.vad").active, Some(true));
        let wake = state(&report, "voice.wake");
        assert_eq!((wake.state.as_str(), wake.bytes), ("installed", wake_artifacts().iter().map(|file| file.size).sum()));
        assert_eq!(state(&report, "voice.stt").state, "absent", "nothing downloads: not queued");
        let _ = std::fs::remove_dir_all(&data);
    }

    #[test]
    fn a_held_part_downloads_in_whole_percent_and_the_rest_waits() {
        let data = temp("downloading");
        let models_dir = data.join("talk").join(models::MODELS_DIR);
        std::fs::create_dir_all(&models_dir).unwrap();
        install(&models_dir, &models::QWEN3_TTS_CODEC);
        let part = models_dir.join(format!("{}.part", models::QWEN3_TTS_0_6B_BASE.id));
        std::fs::File::create(&part).unwrap().set_len(941_000_000).unwrap();
        let live = Live { voice: true, ..Default::default() };
        // A leftover part (no lock held) is no download.
        let report = report_from(&data, &live, &linux_gpu());
        assert_eq!(state(&report, "voice.tts").state, "absent");
        let lock = std::fs::OpenOptions::new().create(true).truncate(false).write(true).open(models_dir.join(artifact::LOCK_FILE)).unwrap();
        lock.lock().unwrap();
        let held = std::thread::spawn(move || report_from(&data, &live, &linux_gpu())).join().unwrap();
        let tts = state(&held, "voice.tts");
        assert_eq!(tts.state, "downloading");
        let total = tts.bytes;
        let received = 358_453_280 + 941_000_000;
        let percent = received * 100 / total;
        assert_eq!(tts.received, Some(total * percent / 100));
        assert_eq!(state(&held, "voice.stt").state, "queued");
        assert_eq!(state(&held, "voice.wake").state, "absent", "the wake word is off here");
        drop(lock);
    }

    #[test]
    fn a_failure_marks_what_is_wanted_and_missing() {
        let data = temp("failed");
        let live = Live { voice: true, failure: Some("parakeet failed verification (sha256 00)".into()), ..Default::default() };
        let report = report_from(&data, &live, &linux_gpu());
        let stt = state(&report, "voice.stt");
        assert_eq!((stt.state.as_str(), stt.error.as_deref()), ("failed", Some("Checksum mismatch: the file was discarded.")));
        assert_eq!(state(&report, "runtime.speech").state, "failed");
        assert_eq!(state(&report, "voice.wake").state, "absent");
        let off = report_from(&data, &Live { voice: false, ..live }, &linux_gpu());
        assert_eq!(state(&off, "voice.stt").state, "absent", "not the voice device: nothing failed");
        let _ = std::fs::remove_dir_all(&data);
    }

    #[test]
    fn no_gpu_makes_the_speech_unsupported_and_no_runtime_too() {
        let data = temp("nogpu");
        let cpu = Machine { build: Some(Build::Cpu), gpu_runtime: false, ..linux_gpu() };
        let report = report_from(&data, &Live { voice: true, ..Default::default() }, &cpu);
        assert_eq!(state(&report, "voice.tts").state, "unsupported");
        assert_eq!(state(&report, "voice.stt").state, "absent");
        assert_eq!(state(&report, "runtime.speech").quant.as_deref(), Some("CPU"));
        let none = Machine { build: None, gpu_runtime: false, ..linux_gpu() };
        assert_eq!(state(&report_from(&data, &Live::default(), &none), "runtime.speech").state, "unsupported");
        let slow = report_from(&data, &Live { no_gpu: true, ..Default::default() }, &linux_gpu());
        assert_eq!(state(&slow, "voice.tts").state, "unsupported");
        let _ = std::fs::remove_dir_all(&data);
    }

    #[test]
    fn a_bundled_runtime_and_the_remembered_gpu() {
        let data = temp("bundled");
        let bundle = data.join("Frameworks");
        std::fs::create_dir_all(&bundle).unwrap();
        std::fs::write(bundle.join("libcrispasr.1.dylib"), vec![0u8; 30]).unwrap();
        std::fs::write(bundle.join("libggml.0.dylib"), vec![0u8; 12]).unwrap();
        std::fs::write(bundle.join("Other.framework"), vec![0u8; 99]).unwrap();
        std::fs::create_dir_all(data.join("talk")).unwrap();
        remember_gpu(&data, "Apple M2", 17_179_869_184);
        let mac = Machine { bundled: Some(bundle), home: Some(data.clone()), ..linux_gpu() };
        let report = report_from(&data, &Live::default(), &mac);
        let runtime = state(&report, "runtime.speech");
        assert_eq!((runtime.state.as_str(), runtime.bytes), ("bundled", 42));
        assert_eq!(report.hardware, Some(Hardware { gpu: Some("Apple M2".into()), vram_mb: Some(16384), ram_mb: Some(65536) }));
        assert_eq!(report.dir, "~/talk");
        let _ = std::fs::remove_dir_all(&data);
    }

    #[test]
    fn whole_percent_steps() {
        assert_eq!(whole_percent(0, 0), 0);
        assert_eq!(whole_percent(5, 1000), 0);
        assert_eq!(whole_percent(19, 1000), 10);
        assert_eq!(whole_percent(2000, 1000), 1000);
    }
}
