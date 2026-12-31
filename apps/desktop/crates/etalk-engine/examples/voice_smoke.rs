//! #EXP-2311: does the pinned voice engine WORK on this machine: load it,
//! turn one recording into text, speak one short reply, and exit non-zero if
//! any of it fails. No microphone, no speaker, no GPU needed (without one the
//! reply is made on the CPU, which the app itself never does: it is slow, and
//! here only proves the engine's speech half runs).
//!
//!   cargo run --release -p etalk-engine --example voice_smoke -- <data-dir> [--worker <app exe>]
//!
//! 1. This process: the runtime build this machine picks, transcription of
//!    the built-in English clip, then a reply that is transcribed again (so
//!    noise or silence fails, not only an error).
//! 2. `--worker`: the packaged app's own `__speech-worker` on the same data
//!    dir: the clip streamed as a remote call's audio must come back as text,
//!    and Prepare must end in a voice or in "no usable GPU", never in a
//!    failed download or load.
//!
//! Downloads ~2.9 GB into the data dir on first use. CI:
//! `.github/workflows/smoke-voice-windows.yml`.

use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use etalk::Event;
use etalk_crispasr::{artifact, models, Build, Device};
use etalk_engine::builtin::{materialize, BUILTIN};
use etalk_engine::capture::{read_wav, Resampler};
use etalk_engine::listen::{Transcriber, RATE};
use etalk_engine::listener::Engines;

/// Words of the built-in clip a working transcriber hears.
const CLIP_WORDS: &[&str] = &["morning", "changes", "tests"];
const REPLY: &str = "Good morning, the tests are passing.";
const REPLY_WORDS: &[&str] = &["morning", "tests"];
/// What the app's voice needs of a GPU (`MIN_CARD_BYTES`).
const VOICE_GPU_BYTES: u64 = 4_720_000_000;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (data_dir, worker) = match args.as_slice() {
        [data_dir] => (PathBuf::from(data_dir), None),
        [data_dir, flag, exe] if flag == "--worker" => (PathBuf::from(data_dir), Some(PathBuf::from(exe))),
        _ => {
            eprintln!("usage: voice_smoke <data-dir> [--worker <app exe>]");
            std::process::exit(2);
        }
    };
    let result = engine(&data_dir).and_then(|()| worker.map_or(Ok(()), |exe| packaged(&data_dir, exe)));
    if let Err(err) = result {
        println!("FAILED: {err}");
        std::process::exit(1);
    }
    println!("voice smoke: OK");
}

/// `text` holds every one of `words`.
fn expect_words(what: &str, text: &str, words: &[&str]) -> Result<(), String> {
    let heard = text.to_lowercase();
    match words.iter().find(|word| !heard.contains(**word)) {
        None => Ok(()),
        Some(missing) => Err(format!("{what}: no \"{missing}\" in {text:?}")),
    }
}

fn engine(data_dir: &Path) -> Result<(), String> {
    let build = Build::for_this_machine().ok_or("no pinned runtime for this platform")?;
    println!("runtime: CrispASR {} {build:?} ({})", etalk_crispasr::platform::VERSION, etalk_crispasr::platform::gpu_backend());
    Engines::download(data_dir, |_, _| {})?;
    let started = Instant::now();
    let mut engines = Engines::load(data_dir, false)?;
    println!("engine loaded in {} ms, transcribing on the {:?}", started.elapsed().as_millis(), engines.device());
    let started = Instant::now();
    let text = engines.transcribe(&read_wav(BUILTIN[0].wav)?, "en")?;
    println!("recording -> text in {} ms: {text:?}", started.elapsed().as_millis());
    expect_words("the recording", &text, CLIP_WORDS)?;

    let models_dir = data_dir.join("talk").join(models::MODELS_DIR);
    let files = [models::QWEN3_TTS_0_6B_BASE, models::QWEN3_TTS_CODEC];
    artifact::ensure_all(&models_dir, &files, |_, _| {}).map_err(|err| err.to_string())?;
    for file in &files {
        artifact::verify(&models_dir, file).map_err(|err| err.to_string())?;
    }
    let runtime = etalk_engine::runtime::get(data_dir, build, |_, _| {})?;
    let gpus = runtime.gpus();
    println!("GPUs: {gpus:?}");
    let device = if gpus.iter().any(|gpu| gpu.total_bytes >= VOICE_GPU_BYTES) { Device::Gpu } else { Device::Cpu };
    let [model, codec] = files.map(|file| models_dir.join(file.keep[0].1));
    let started = Instant::now();
    let mut voice = runtime.open_tts("qwen3-tts", &model, &codec, device)?;
    let clip = materialize(&data_dir.join("talk").join("voices"), &BUILTIN[0])?;
    voice.set_voice(&clip, BUILTIN[0].transcript, BUILTIN[0].language)?;
    println!("voice loaded on the {device:?} in {} ms", started.elapsed().as_millis());
    let started = Instant::now();
    let pcm = voice.synthesize(REPLY)?;
    let seconds = pcm.len() as f64 / f64::from(voice.sample_rate());
    println!("text -> {seconds:.1} s of speech in {} ms", started.elapsed().as_millis());
    if !(0.8..20.0).contains(&seconds) {
        return Err(format!("the reply is {seconds:.1} s long"));
    }
    let mut mono = Vec::new();
    Resampler::new(voice.sample_rate(), RATE as u32).process(&pcm, &mut mono);
    let heard = engines.transcribe(&mono, "en")?;
    println!("the reply, transcribed: {heard:?}");
    expect_words("the reply", &heard, REPLY_WORDS)
}

fn packaged(data_dir: &Path, exe: PathBuf) -> Result<(), String> {
    println!("== the packaged worker: {}", exe.display());
    let (tx, rx) = mpsc::channel();
    let client = etalk::SpeechClient::new(exe, data_dir.into(), move |event| {
        let _ = tx.send(event);
    });
    let wait = |what: &str, limit: u64, done: &mut dyn FnMut(&Event) -> bool| -> Result<(), String> {
        let end = Instant::now() + Duration::from_secs(limit);
        loop {
            let left = end.saturating_duration_since(Instant::now());
            let event = rx.recv_timeout(left).map_err(|_| format!("{what}: nothing after {limit} s"))?;
            if !matches!(event, Event::Level { .. } | Event::Downloading { .. }) {
                println!("  {event:?}");
            }
            if matches!(
                event,
                Event::Exited { .. } | Event::DownloadFailed { .. } | Event::ListenFailed { .. } | Event::Failed { .. }
            ) {
                return Err(format!("{what}: {event:?}"));
            }
            if done(&event) {
                return Ok(());
            }
        }
    };
    client.call("smoke", "en", true, 0);
    wait("the call", 180, &mut |event| matches!(event, Event::CallListening { .. }))?;
    // 20 ms chunks at the caller's pace, then the silence that ends an utterance.
    let mut samples: Vec<i16> = read_wav(BUILTIN[0].wav)?.iter().map(|sample| (sample.clamp(-1.0, 1.0) * 32767.0) as i16).collect();
    samples.resize(samples.len() + RATE * 3, 0);
    for chunk in samples.chunks(RATE / 50) {
        client.call_audio("smoke", chunk);
        std::thread::sleep(Duration::from_millis(20));
    }
    // One Said per utterance: the clip's pauses may split it.
    let mut said = String::new();
    let outcome = wait("the call's text", 120, &mut |event| {
        if let Event::Said { text, .. } = event {
            said.push_str(text);
            said.push(' ');
        }
        expect_words("the call", &said, CLIP_WORDS).is_ok()
    });
    outcome.map_err(|err| format!("{err} (heard {said:?})"))?;
    client.hangup("smoke");
    client.prepare(etalk::VoiceChoice { language: "en".into(), ..Default::default() });
    wait("the voice", 600, &mut |event| matches!(event, Event::ModelReady | Event::NoGpu { .. } | Event::VoiceRetry { .. }))?;
    client.shutdown();
    Ok(())
}
