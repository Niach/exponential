//! NEW-78: the microphone, mono 16 kHz, open only while a Listen runs.
//!
//! Linux reads raw f32 PCM from the session's sound server (`pw-record`,
//! else `parec`), resampled by PipeWire/PulseAudio itself, so the build
//! needs no ALSA headers (the playback side's pattern, [`crate::sink`]).
//! macOS and Windows open the default input device with cpal, downmix it
//! and resample to 16 kHz ([`Resampler`]).
//!
//! #NEW-54 (the #1238 review): the recorder hands its chunks to the listening
//! thread (which runs the VAD and the transcriber in turn) over a BOUNDED
//! channel of [`CAPACITY`] chunks; a stalled consumer drops the newest audio
//! ([`offer`]) instead of growing memory.
//!
//! S-3 ("it does not detect my speech"): every open logs the device it
//! opened: Linux the recorder and the sound server's default source (its
//! name, mute and volume, resolved off the open's path), cpal the device's
//! name and config.

use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::time::Duration;

use etalk::ListenFailure;

use crate::listen::RATE;

/// The chunks the capture channel holds (pw-record's 4 KiB reads are 64 ms;
/// cpal's callbacks 10-20 ms): some seconds of slack before audio drops
/// (#ARC-46: the recognizer may load while the person speaks).
pub const CAPACITY: usize = 1024;

/// eTalk device pass (2026-11-03): how long a cpal open may take. CoreAudio
/// blocks the open inside the HAL while macOS asks for the microphone
/// (the consent prompt has no timeout), and a stuck driver can block it
/// too: past this the Listen / wake word / call fails instead of hanging
/// (no Heard, no Empty, and the worker never exiting on EOF). A Bluetooth
/// headset switching profile opens in 1-3 s.
pub const OPEN_TIMEOUT: Duration = Duration::from_secs(8);

/// Wait for the audio thread's open, at most `timeout`. A timeout is
/// `pending` (macOS: the permission prompt, `NotGranted`); the thread is
/// left to finish on its own (its stream drops at once: it was told
/// `done`).
#[cfg_attr(not(any(target_os = "macos", target_os = "windows")), allow(dead_code))]
fn await_open(
    ready: &Receiver<Result<(), (ListenFailure, String)>>,
    timeout: Duration,
    pending: ListenFailure,
) -> Result<(), (ListenFailure, String)> {
    match ready.recv_timeout(timeout) {
        Ok(result) => result,
        Err(RecvTimeoutError::Timeout) => {
            Err((pending, format!("the microphone did not open within {} s", timeout.as_secs())))
        }
        Err(RecvTimeoutError::Disconnected) => Err((ListenFailure::NoMicrophone, "audio thread ended".to_string())),
    }
}

/// EXP-1937: the stream's error callback (a device unplugged or failed):
/// logged, and the audio thread is told, which drops the stream and with it
/// every sender, so the listener sees `Disconnected`. cpal stops such a
/// stream but keeps it, and its senders, alive.
#[cfg_attr(not(any(target_os = "macos", target_os = "windows")), allow(dead_code))]
fn stream_lost(done: &std::sync::mpsc::Sender<()>, err: impl std::fmt::Display) {
    eprintln!("voice: microphone stream error: {err}");
    let _ = done.send(());
}

/// EXP-1937: the audio thread's wait: until the capture is closed or the
/// stream was lost ([`stream_lost`]), then the stream drops. The error
/// callback inside `stream` holds a sender of `done` too, so closing SENDS;
/// dropping the closer's sender alone would never end this.
#[cfg_attr(not(any(target_os = "macos", target_os = "windows")), allow(dead_code))]
fn hold<S>(stream: S, done: &Receiver<()>) {
    let _ = done.recv();
    drop(stream);
}

/// Hand `samples` to the listening thread without ever blocking the
/// recorder: a full channel drops them (counted in `dropped`, logged on the
/// first of a run). `false` = the listener is gone (stop recording).
pub fn offer(tx: &std::sync::mpsc::SyncSender<Vec<f32>>, samples: Vec<f32>, dropped: &mut u64) -> bool {
    match tx.try_send(samples) {
        Ok(()) => {
            if *dropped > 0 {
                eprintln!("voice: the listener caught up after {dropped} dropped audio chunks");
                *dropped = 0;
            }
            true
        }
        Err(std::sync::mpsc::TrySendError::Full(_)) => {
            if *dropped == 0 {
                eprintln!("voice: the listener is behind; dropping audio");
            }
            *dropped += 1;
            true
        }
        Err(std::sync::mpsc::TrySendError::Disconnected(_)) => false,
    }
}

/// An open microphone. Dropping it closes the device.
pub struct Capture {
    samples: Receiver<Vec<f32>>,
    _closer: platform::Closer,
}

impl Capture {
    /// The next captured samples; `Disconnected` = the device went away.
    pub fn recv_timeout(&self, timeout: Duration) -> Result<Vec<f32>, RecvTimeoutError> {
        self.samples.recv_timeout(timeout)
    }
}

/// Open the default microphone.
pub fn open() -> Result<Capture, (ListenFailure, String)> {
    let (samples, closer) = platform::open()?;
    Ok(Capture { samples, _closer: closer })
}

/// A streaming linear resampler (mono). Speech sits well below the 8 kHz
/// Nyquist limit of 16 kHz, and the transcriber is robust to the little
/// aliasing a linear interpolator lets through.
#[derive(Debug, Clone)]
pub struct Resampler {
    /// Input samples per output sample.
    step: f64,
    /// The next output's position, in input samples after `previous`.
    position: f64,
    previous: Option<f32>,
}

impl Resampler {
    pub fn new(from: u32, to: u32) -> Self {
        Resampler { step: f64::from(from) / f64::from(to), position: 0.0, previous: None }
    }

    /// Resample the next `input` samples onto `out`.
    pub fn process(&mut self, input: &[f32], out: &mut Vec<f32>) {
        if input.is_empty() {
            return;
        }
        if self.step == 1.0 {
            out.extend_from_slice(input);
            return;
        }
        let mut buffer = Vec::with_capacity(input.len() + 1);
        buffer.extend(self.previous);
        buffer.extend_from_slice(input);
        while self.position + 1.0 < buffer.len() as f64 {
            let index = self.position.floor() as usize;
            let fraction = (self.position - index as f64) as f32;
            out.push(buffer[index] * (1.0 - fraction) + buffer[index + 1] * fraction);
            self.position += self.step;
        }
        self.position -= (buffer.len() - 1) as f64;
        self.previous = buffer.last().copied();
    }
}

/// Read a WAV file (PCM 16-bit or float 32-bit, any rate and channels) as
/// mono 16 kHz samples: what the tests and the `listen` example feed in
/// place of the microphone.
pub fn read_wav(bytes: &[u8]) -> Result<Vec<f32>, String> {
    if bytes.len() < 12 || &bytes[..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
        return Err("not a RIFF/WAVE file".into());
    }
    let mut format: Option<(u16, u16, u32, u16)> = None;
    let mut offset = 12;
    while offset + 8 <= bytes.len() {
        let id = &bytes[offset..offset + 4];
        let size = u32::from_le_bytes(bytes[offset + 4..offset + 8].try_into().expect("4 bytes")) as usize;
        let body = &bytes[offset + 8..(offset + 8 + size).min(bytes.len())];
        if id == b"fmt " && body.len() >= 16 {
            let word = |at: usize| u16::from_le_bytes([body[at], body[at + 1]]);
            let rate = u32::from_le_bytes(body[4..8].try_into().expect("4 bytes"));
            format = Some((word(0), word(2), rate, word(14)));
        } else if id == b"data" {
            let (kind, channels, rate, bits) = format.ok_or("data before fmt")?;
            let samples: Vec<f32> = match (kind, bits) {
                (1, 16) => body.chunks_exact(2).map(|pair| f32::from(i16::from_le_bytes([pair[0], pair[1]])) / 32768.0).collect(),
                (3, 32) => body.chunks_exact(4).map(|quad| f32::from_le_bytes(quad.try_into().expect("4 bytes"))).collect(),
                // WAVE_FORMAT_EXTENSIBLE: the subformat decides; 16 bit = PCM, 32 = float in practice.
                (0xFFFE, 16) => body.chunks_exact(2).map(|pair| f32::from(i16::from_le_bytes([pair[0], pair[1]])) / 32768.0).collect(),
                (0xFFFE, 32) => body.chunks_exact(4).map(|quad| f32::from_le_bytes(quad.try_into().expect("4 bytes"))).collect(),
                _ => return Err(format!("unsupported WAV format {kind} at {bits} bit")),
            };
            let channels = usize::from(channels.max(1));
            let mono: Vec<f32> = samples.chunks(channels).map(|frame| frame.iter().sum::<f32>() / channels as f32).collect();
            let mut out = Vec::new();
            Resampler::new(rate, RATE as u32).process(&mono, &mut out);
            return Ok(out);
        }
        offset += 8 + size + (size & 1);
    }
    Err("no data chunk".into())
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
mod platform {
    use std::io::Read;
    use std::process::{Child, ChildStdout, Command, Stdio};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::mpsc::{self, Receiver, SyncSender};
    use std::sync::{Arc, Mutex};

    use etalk::ListenFailure;

    /// The recorder that runs now; EXP-1937: the capture thread swaps it
    /// when one hands over to the next.
    struct Recorder {
        child: Mutex<Option<Child>>,
        closed: AtomicBool,
    }

    impl Recorder {
        fn kill(&self) {
            let Some(mut child) = self.child.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).take() else { return };
            let _ = child.kill();
            let _ = child.wait();
        }
    }

    /// Kills the recorder when dropped (its reader then sees EOF).
    pub struct Closer(Arc<Recorder>);

    impl Drop for Closer {
        fn drop(&mut self) {
            self.0.closed.store(true, Ordering::SeqCst);
            self.0.kill();
        }
    }

    /// A recorder and its arguments.
    type Candidate = (&'static str, Vec<String>);
    /// How a recorder is started ([`spawn`]; the tests start fakes).
    type Spawn = dyn Fn(&str, &[String]) -> Result<Child, String> + Send;

    fn candidates() -> Vec<Candidate> {
        let rate = crate::listen::RATE.to_string();
        vec![
            (
                "pw-record",
                vec![
                    "--rate".into(),
                    rate.clone(),
                    "--channels".into(),
                    "1".into(),
                    "--format".into(),
                    "f32".into(),
                    // Small node buffers: a Level every 32 ms needs them.
                    "--latency".into(),
                    "20ms".into(),
                    "-".into(),
                ],
            ),
            (
                "parec",
                vec![
                    "--raw".into(),
                    "--format=float32le".into(),
                    format!("--rate={rate}"),
                    "--channels=1".into(),
                    "--latency-msec=20".into(),
                ],
            ),
        ]
    }

    /// Absolute, from the system dirs: never a binary the PATH plants. Its
    /// stderr is the worker's (EXP-1937: the log says why a recorder ended).
    fn spawn(program: &str, args: &[String]) -> Result<Child, String> {
        let path = etalk::system_binary(program).ok_or_else(|| format!("{program}: not in {}", etalk::SYSTEM_BIN_DIRS.join(", ")))?;
        Command::new(path)
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .map_err(|err| format!("{program}: {err}"))
    }

    /// Start the first recorder from `candidates[*next..]` that spawns.
    fn start(candidates: &[Candidate], next: &mut usize, spawn: &Spawn) -> Result<(&'static str, Child, ChildStdout), String> {
        let mut errors = Vec::new();
        while let Some((program, args)) = candidates.get(*next) {
            *next += 1;
            match spawn(program, args) {
                Ok(mut child) => {
                    let stdout = child.stdout.take().expect("piped");
                    return Ok((program, child, stdout));
                }
                Err(err) => errors.push(err),
            }
        }
        Err(format!("no recorder (needs PipeWire or PulseAudio): {}", errors.join("; ")))
    }

    pub fn open() -> Result<(Receiver<Vec<f32>>, Closer), (ListenFailure, String)> {
        open_with(candidates(), Box::new(spawn))
    }

    fn open_with(candidates: Vec<Candidate>, spawn: Box<Spawn>) -> Result<(Receiver<Vec<f32>>, Closer), (ListenFailure, String)> {
        let mut next = 0;
        let (mut program, child, mut stdout) = start(&candidates, &mut next, &*spawn).map_err(|err| (ListenFailure::NoMicrophone, err))?;
        let recorder = Arc::new(Recorder { child: Mutex::new(Some(child)), closed: AtomicBool::new(false) });
        let running = recorder.clone();
        let (tx, rx) = mpsc::sync_channel(super::CAPACITY);
        let first = program;
        let spawned = std::thread::Builder::new().name("voice-capture".into()).spawn(move || {
            // EXP-1937: a recorder that ends before its first byte REFUSED
            // (playback's rule, `crate::sink`: pw-record exists on a desktop
            // without a PipeWire audio session too, and exits at once
            // there): the next one takes over on the same channel. One that
            // delivered audio and then ends is the device going away.
            while !pump(&mut stdout, &tx) && !running.closed.load(Ordering::SeqCst) {
                running.kill();
                let (name, child, out) = match start(&candidates, &mut next, &*spawn) {
                    Ok(started) => started,
                    Err(err) => {
                        eprintln!("microphone: {program} ended before any audio; {err}");
                        return;
                    }
                };
                eprintln!("microphone: {program} ended before any audio; {name} takes over");
                (program, stdout) = (name, out);
                *running.child.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(child);
                // Closed meanwhile: the closer may have missed this one.
                if running.closed.load(Ordering::SeqCst) {
                    running.kill();
                }
            }
        });
        if let Err(err) = spawned {
            recorder.kill();
            return Err((ListenFailure::NoMicrophone, err.to_string()));
        }
        describe_default_source(first);
        Ok((rx, Closer(recorder)))
    }

    /// Hand the recorder's samples on until it ends or the listener is
    /// gone; `false` = it ended before its first byte.
    fn pump(stdout: &mut ChildStdout, tx: &SyncSender<Vec<f32>>) -> bool {
        let mut buffer = vec![0u8; 4096];
        let mut carry: Vec<u8> = Vec::new();
        let mut dropped = 0;
        let mut heard = false;
        loop {
            match stdout.read(&mut buffer) {
                Ok(0) | Err(_) => return heard,
                Ok(read) => {
                    heard = true;
                    carry.extend_from_slice(&buffer[..read]);
                    let whole = carry.len() / 4 * 4;
                    let samples: Vec<f32> =
                        carry[..whole].chunks_exact(4).map(|quad| f32::from_le_bytes(quad.try_into().expect("4 bytes"))).collect();
                    carry.drain(..whole);
                    if !super::offer(tx, samples, &mut dropped) {
                        return true;
                    }
                }
            }
        }
    }

    /// S-3: log what `recorder` records (the default source), on a thread of
    /// its own: a push-to-talk open never waits for the sound server's tools.
    fn describe_default_source(recorder: &'static str) {
        let _ = std::thread::Builder::new().name("voice-capture-info".into()).spawn(move || {
            eprintln!("microphone open: {recorder} at {} Hz mono", crate::listen::RATE);
            // #ERR-29: the source's name is the person's device (a
            // headset's address): a debug line, never in a report.
            crate::debug(&default_source());
        });
    }

    /// A system tool's trimmed stdout (C locale), if it ran and said something.
    fn tool(program: &str, args: &[&str]) -> Option<String> {
        let path = etalk::system_binary(program)?;
        let output = Command::new(path).args(args).env("LC_ALL", "C").stdin(Stdio::null()).stderr(Stdio::null()).output().ok()?;
        let text = String::from_utf8_lossy(&output.stdout).trim().to_string();
        (output.status.success() && !text.is_empty()).then_some(text)
    }

    /// The default source as the sound server names it (best effort).
    fn default_source() -> String {
        if let Some(name) = tool("pactl", &["get-default-source"]) {
            let mute = tool("pactl", &["get-source-mute", &name]).unwrap_or_else(|| "mute unknown".into());
            let volume = tool("pactl", &["get-source-volume", &name])
                .and_then(|volume| volume.lines().next().map(|line| line.split_whitespace().collect::<Vec<_>>().join(" ")))
                .unwrap_or_else(|| "volume unknown".into());
            return format!("default source {name} ({mute}; {volume})");
        }
        if let Some(inspect) = tool("wpctl", &["inspect", "@DEFAULT_AUDIO_SOURCE@"]) {
            let property = |key: &str| {
                inspect.lines().find_map(|line| {
                    let (name, value) = line.trim_start_matches([' ', '*']).split_once(" = ")?;
                    (name.trim() == key).then(|| value.trim().trim_matches('"').to_string())
                })
            };
            if let Some(name) = property("node.name") {
                return format!("default source {name} ({})", property("node.description").unwrap_or_default());
            }
        }
        "default source unknown (no pactl or wpctl)".into()
    }

    #[cfg(test)]
    mod tests {
        use std::sync::mpsc::RecvTimeoutError;
        use std::time::{Duration, Instant};

        use super::*;

        /// Fake recorders, never a microphone: each candidate's name is a
        /// `/bin/sh` script.
        fn open_fakes(scripts: &[&'static str]) -> Result<(Receiver<Vec<f32>>, Closer), (ListenFailure, String)> {
            let fake = |script: &str, _: &[String]| {
                if script == "missing" {
                    return Err("missing: not installed".to_string());
                }
                Command::new("/bin/sh").args(["-c", script]).stdin(Stdio::null()).stdout(Stdio::piped()).spawn().map_err(|err| err.to_string())
            };
            open_with(scripts.iter().map(|script| (*script, Vec::new())).collect(), Box::new(fake))
        }

        /// One second of silence, then the recorder stays open.
        const RECORDS: &str = "head -c 64000 /dev/zero; exec sleep 30";

        /// EXP-1937: pw-record on a desktop without a PipeWire session
        /// exits at once: the next recorder delivers on the same capture.
        #[test]
        fn a_recorder_that_exits_at_once_hands_over_to_the_next() {
            let (samples, closer) = open_fakes(&["exit 1", RECORDS]).unwrap();
            let heard = samples.recv_timeout(Duration::from_secs(10));
            assert!(heard.is_ok_and(|samples| !samples.is_empty()), "the second recorder's audio arrives");
            let closing = Instant::now();
            drop(closer);
            assert!(closing.elapsed() < Duration::from_secs(5), "the running recorder is killed");
            // What it wrote, then the end: no third recorder is started.
            while samples.recv_timeout(Duration::from_secs(10)).is_ok() {}
            assert_eq!(samples.recv_timeout(Duration::from_secs(10)), Err(RecvTimeoutError::Disconnected));
        }

        /// EXP-1937: when every recorder refuses the capture closes (the
        /// listener's `noMicrophone`); none installed fails the open.
        #[test]
        fn recorders_that_all_refuse_close_the_capture() {
            let (samples, _closer) = open_fakes(&["exit 1", "missing", "exit 0"]).unwrap();
            assert_eq!(samples.recv_timeout(Duration::from_secs(10)), Err(RecvTimeoutError::Disconnected));
            let err = open_fakes(&["missing", "missing"]).err().expect("no recorder");
            assert_eq!(err.0, ListenFailure::NoMicrophone);
            assert!(err.1.contains("no recorder"), "{}", err.1);
        }

        /// EXP-1937: a recorder that delivered audio and then ends is the
        /// device going away: the capture closes, nothing takes over. One
        /// that never writes stays open (the listener's clock decides) and
        /// is killed with the capture.
        #[test]
        fn a_recorder_that_ends_after_audio_closes_and_a_silent_one_stays_open() {
            let (samples, _closer) = open_fakes(&["head -c 4096 /dev/zero", "exec sleep 30"]).unwrap();
            assert!(samples.recv_timeout(Duration::from_secs(10)).is_ok());
            assert_eq!(samples.recv_timeout(Duration::from_secs(10)), Err(RecvTimeoutError::Disconnected));
            let (samples, closer) = open_fakes(&["exec sleep 30"]).unwrap();
            assert_eq!(samples.recv_timeout(Duration::from_millis(300)), Err(RecvTimeoutError::Timeout));
            let closing = Instant::now();
            drop(closer);
            assert!(closing.elapsed() < Duration::from_secs(5));
            assert_eq!(samples.recv_timeout(Duration::from_secs(10)), Err(RecvTimeoutError::Disconnected));
        }
    }
}

#[cfg(any(target_os = "macos", target_os = "windows"))]
mod platform {
    use std::sync::mpsc::{self, Receiver, Sender, SyncSender};

    use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
    use cpal::{FromSample, SizedSample};
    use etalk::ListenFailure;

    use super::Resampler;

    /// Ends the audio thread (which owns the stream: cpal's `Stream` is
    /// not `Send` on every backend) and waits for it.
    pub struct Closer {
        done: Option<Sender<()>>,
        thread: Option<std::thread::JoinHandle<()>>,
    }

    impl Drop for Closer {
        fn drop(&mut self) {
            if let Some(done) = self.done.take() {
                let _ = done.send(());
            }
            if let Some(thread) = self.thread.take() {
                let _ = thread.join();
            }
        }
    }

    pub fn open() -> Result<(Receiver<Vec<f32>>, Closer), (ListenFailure, String)> {
        let (tx, rx) = mpsc::sync_channel::<Vec<f32>>(super::CAPACITY);
        let (ready_tx, ready_rx) = mpsc::channel::<Result<(), (ListenFailure, String)>>();
        let (done_tx, done_rx) = mpsc::channel::<()>();
        let lost = done_tx.clone();
        let thread = std::thread::Builder::new()
            .name("voice-capture".into())
            .spawn(move || {
                let result = (|| {
                    let host = cpal::default_host();
                    let device =
                        host.default_input_device().ok_or((ListenFailure::NoMicrophone, "no audio input device".to_string()))?;
                    let supported = device.default_input_config().map_err(|err| (ListenFailure::NoMicrophone, err.to_string()))?;
                    let channels = usize::from(supported.channels());
                    let rate = supported.sample_rate().0;
                    // S-3: what is recorded, at every open.
                    eprintln!("microphone open: {rate} Hz, {channels} channel(s), {:?} (resampled to {} Hz mono)", supported.sample_format(), crate::listen::RATE);
                    // #ERR-29: the device's name is the person's: a debug
                    // line, never in a report.
                    crate::debug(&format!("microphone: {}", device.name().unwrap_or_else(|_| "an unnamed input".into())));
                    let config: cpal::StreamConfig = supported.config();
                    let stream = match supported.sample_format() {
                        cpal::SampleFormat::F32 => build::<f32>(&device, &config, channels, rate, tx.clone(), lost.clone()),
                        cpal::SampleFormat::I16 => build::<i16>(&device, &config, channels, rate, tx.clone(), lost.clone()),
                        cpal::SampleFormat::U16 => build::<u16>(&device, &config, channels, rate, tx.clone(), lost.clone()),
                        other => Err(format!("unsupported sample format {other:?}")),
                    }
                    .map_err(|err| (ListenFailure::NoMicrophone, err))?;
                    stream.play().map_err(|err| (ListenFailure::NoMicrophone, err.to_string()))?;
                    Ok::<_, (ListenFailure, String)>(stream)
                })();
                match result {
                    Ok(stream) => {
                        let _ = ready_tx.send(Ok(()));
                        super::hold(stream, &done_rx);
                    }
                    Err(err) => {
                        let _ = ready_tx.send(Err(err));
                    }
                }
            })
            .map_err(|err| (ListenFailure::NoMicrophone, err.to_string()))?;
        // A timed-out open is never joined: the thread is parked in the OS.
        let pending = if cfg!(target_os = "macos") { ListenFailure::NotGranted } else { ListenFailure::NoMicrophone };
        if let Err(err) = super::await_open(&ready_rx, super::OPEN_TIMEOUT, pending) {
            let _ = done_tx.send(());
            drop(thread);
            return Err(err);
        }
        Ok((rx, Closer { done: Some(done_tx), thread: Some(thread) }))
    }

    fn build<T>(
        device: &cpal::Device,
        config: &cpal::StreamConfig,
        channels: usize,
        rate: u32,
        tx: SyncSender<Vec<f32>>,
        lost: Sender<()>,
    ) -> Result<cpal::Stream, String>
    where
        T: SizedSample,
        f32: FromSample<T>,
    {
        let mut resampler = Resampler::new(rate, crate::listen::RATE as u32);
        let mut dropped = 0;
        device
            .build_input_stream(
                config,
                move |data: &[T], _| {
                    let mono: Vec<f32> = data
                        .chunks(channels.max(1))
                        .map(|frame| frame.iter().map(|sample| sample.to_sample::<f32>()).sum::<f32>() / channels.max(1) as f32)
                        .collect();
                    let mut out = Vec::with_capacity(mono.len());
                    resampler.process(&mono, &mut out);
                    // Never blocks the audio callback.
                    super::offer(&tx, out, &mut dropped);
                },
                move |err| super::stream_lost(&lost, err),
                None,
            )
            .map_err(|err| err.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_open_that_never_answers_fails_instead_of_hanging() {
        let (tx, rx) = std::sync::mpsc::channel();
        let started = std::time::Instant::now();
        let err = await_open(&rx, Duration::from_millis(50), ListenFailure::NotGranted).unwrap_err();
        assert_eq!(err.0, ListenFailure::NotGranted);
        assert!(started.elapsed() < Duration::from_secs(2));
        tx.send(Ok(())).unwrap();
        assert!(await_open(&rx, Duration::from_millis(50), ListenFailure::NotGranted).is_ok());
        tx.send(Err((ListenFailure::NoMicrophone, "gone".into()))).unwrap();
        assert_eq!(await_open(&rx, Duration::from_millis(50), ListenFailure::NotGranted).unwrap_err().0, ListenFailure::NoMicrophone);
        drop(tx);
        assert_eq!(await_open(&rx, Duration::from_millis(50), ListenFailure::NotGranted).unwrap_err().0, ListenFailure::NoMicrophone);
    }

    /// EXP-1937: a lost stream ends the capture (the listener sees
    /// `Disconnected`), and closing ends it although the stream's error
    /// callback still holds a sender. The stream here is a stand-in: what
    /// cpal's holds (the samples' sender, the callback's `done` sender).
    #[test]
    fn a_lost_stream_disconnects_the_capture() {
        for lose in [true, false] {
            let (tx, samples) = std::sync::mpsc::sync_channel::<Vec<f32>>(CAPACITY);
            let (done_tx, done_rx) = std::sync::mpsc::channel::<()>();
            let callback = done_tx.clone();
            let lost = callback.clone();
            let thread = std::thread::spawn(move || hold((tx, callback), &done_rx));
            assert_eq!(samples.recv_timeout(Duration::from_millis(100)), Err(RecvTimeoutError::Timeout), "open and silent");
            if lose {
                stream_lost(&lost, "the device is no longer available");
            } else {
                let _ = done_tx.send(());
            }
            assert_eq!(samples.recv_timeout(Duration::from_secs(10)), Err(RecvTimeoutError::Disconnected), "lost {lose}");
            thread.join().unwrap();
        }
    }

    #[test]
    fn the_resampler_keeps_time_across_chunks() {
        let input: Vec<f32> = (0..48_000).map(|index| (index as f32 / 48.0).sin()).collect();
        let mut whole = Vec::new();
        Resampler::new(48_000, 16_000).process(&input, &mut whole);
        let mut chunked = Vec::new();
        let mut resampler = Resampler::new(48_000, 16_000);
        for chunk in input.chunks(441) {
            resampler.process(chunk, &mut chunked);
        }
        assert!((whole.len() as i64 - 16_000).abs() <= 1, "{}", whole.len());
        assert_eq!(whole.len(), chunked.len());
        assert!(whole.iter().zip(&chunked).all(|(a, b)| (a - b).abs() < 1e-5));
        // 24 kHz → 16 kHz lands between source samples and interpolates.
        let mut out = Vec::new();
        Resampler::new(24_000, 16_000).process(&[0.0, 3.0, 6.0, 9.0], &mut out);
        assert_eq!(out, [0.0, 4.5]);
    }

    #[test]
    fn a_builtin_clip_reads_as_mono_16k() {
        let samples = read_wav(crate::builtin::for_language("en").wav).unwrap();
        // 9.12 s at 24 kHz.
        assert!((samples.len() as f32 / RATE as f32 - 9.12).abs() < 0.05, "{}", samples.len());
        assert!(samples.iter().any(|sample| sample.abs() > 0.1));
        assert!(read_wav(b"not a wav").is_err());
    }

    #[test]
    fn a_stalled_listener_drops_audio_instead_of_growing() {
        let (tx, rx) = std::sync::mpsc::sync_channel(2);
        let mut dropped = 0;
        for chunk in 0..5 {
            assert!(offer(&tx, vec![chunk as f32], &mut dropped));
        }
        assert_eq!(dropped, 3, "the channel holds two, the rest drop");
        assert_eq!(rx.try_iter().collect::<Vec<_>>(), [vec![0.0], vec![1.0]]);
        assert!(offer(&tx, vec![9.0], &mut dropped));
        assert_eq!(dropped, 0, "caught up");
        drop(rx);
        assert!(!offer(&tx, vec![1.0], &mut dropped), "a gone listener stops the recorder");
    }
}
