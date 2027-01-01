//! #FEED-323: inline AudioPlayer playback (the `audio` feature). gpui has
//! no media pipeline, so the painter plays an AudioPlayer `src` itself, the
//! way web, iOS and Android play it inline: the policed request (its
//! headers: `/api/attachments` auth) is read in byte ranges
//! ([`RangeReader`], a redirect re-policed per hop), symphonia decodes it
//! (AAC in MP4/M4A, MP3, WAV, FLAC, Ogg Vorbis) and the samples go to the
//! output: Linux pipes f32 PCM into the session's sound server (`pw-play`,
//! else `paplay`, as Voice does: no ALSA headers), macOS and Windows open
//! the default device through cpal.
//!
//! One engine thread per player; the painter reads a [`Snapshot`] (playing,
//! opening, position, length, failed) and a press toggles. Starting one
//! player pauses every other. A failure is a visible state
//! ([`Snapshot::failed`]: the painter shows `mediaFailed`), never silence.
//! `startMs` (#FEED-324) = where the first play starts.

use std::collections::HashMap;
use std::io::{Read, Seek, SeekFrom};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use crate::media::{AppFileSource, MediaKey};

/// What the painter draws for one player.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Snapshot {
    pub playing: bool,
    /// The source opens (the first range, the probe): the control waits.
    pub opening: bool,
    pub position_ms: u64,
    /// The item's own length, once the container told it.
    pub duration_ms: Option<u64>,
    pub failed: bool,
}

/// Where a player reads its bytes.
#[derive(Debug, Clone)]
pub enum Source {
    /// A policed http(s) request, read in ranges.
    Http(MediaKey),
    /// Bytes in hand (a `data:` url).
    Bytes(Arc<Vec<u8>>, Option<String>),
    /// A src the host reads itself, off the main thread.
    Host(AppFileSource, String),
    /// A host-allowed `file:` path.
    File(std::path::PathBuf),
}

enum Command {
    Play,
    Pause,
    Seek(u64),
    Stop,
}

#[derive(Default)]
struct Shared {
    playing: AtomicBool,
    opening: AtomicBool,
    failed: AtomicBool,
    position_ms: AtomicU64,
    /// 0 = unknown.
    duration_ms: AtomicU64,
    /// The engine thread ended (an item that played out or failed): the next
    /// play starts a fresh one.
    done: AtomicBool,
}

struct Player {
    shared: Arc<Shared>,
    tx: flume::Sender<Command>,
}

fn players() -> &'static Mutex<HashMap<String, Player>> {
    static PLAYERS: OnceLock<Mutex<HashMap<String, Player>>> = OnceLock::new();
    PLAYERS.get_or_init(Default::default)
}

/// The player `key`'s state (`None` = never started: the painter shows
/// `startMs` and the given length).
pub fn snapshot(key: &str) -> Option<Snapshot> {
    let map = players().lock().ok()?;
    let p = map.get(key)?;
    let s = &p.shared;
    let d = s.duration_ms.load(Ordering::Relaxed);
    Some(Snapshot {
        playing: s.playing.load(Ordering::Relaxed),
        opening: s.opening.load(Ordering::Relaxed),
        position_ms: s.position_ms.load(Ordering::Relaxed),
        duration_ms: (d > 0).then_some(d),
        failed: s.failed.load(Ordering::Relaxed),
    })
}

/// True while any player plays or opens (the painter's 4 Hz refresh runs).
pub fn any_active() -> bool {
    players().lock().is_ok_and(|m| m.values().any(|p| p.shared.playing.load(Ordering::Relaxed) || p.shared.opening.load(Ordering::Relaxed)))
}

/// A press: pause a playing `key`, else play it (every other player
/// pauses). A fresh player opens `source` and starts at `start_ms`.
pub fn toggle(key: &str, source: impl FnOnce() -> Option<Source>, start_ms: u64) {
    toggle_with(key, source, start_ms, open_output)
}

fn toggle_with(key: &str, source: impl FnOnce() -> Option<Source>, start_ms: u64, out: OpenOutput) {
    let Ok(mut map) = players().lock() else { return };
    for (k, p) in map.iter() {
        if k != key && p.shared.playing.load(Ordering::Relaxed) {
            let _ = p.tx.send(Command::Pause);
        }
    }
    if let Some(p) = map.get(key) {
        if !p.shared.done.load(Ordering::Relaxed) {
            let cmd = if p.shared.playing.load(Ordering::Relaxed) || p.shared.opening.load(Ordering::Relaxed) { Command::Pause } else { Command::Play };
            let _ = p.tx.send(cmd);
            return;
        }
    }
    let Some(source) = source() else { return };
    // A player that played out restarts at 0; a failed one retries where it began.
    let start = match map.get(key) {
        Some(p) if !p.shared.failed.load(Ordering::Relaxed) => 0,
        _ => start_ms,
    };
    let shared = Arc::new(Shared::default());
    shared.opening.store(true, Ordering::Relaxed);
    shared.position_ms.store(start, Ordering::Relaxed);
    let (tx, rx) = flume::unbounded();
    let _ = tx.send(Command::Play);
    let engine = shared.clone();
    let spawned = std::thread::Builder::new().name("eui-audio".into()).spawn(move || run(engine, source, start, rx, out));
    if spawned.is_err() {
        shared.opening.store(false, Ordering::Relaxed);
        shared.failed.store(true, Ordering::Relaxed);
        shared.done.store(true, Ordering::Relaxed);
    }
    if let Some(old) = map.insert(key.to_string(), Player { shared, tx }) {
        let _ = old.tx.send(Command::Stop);
    }
}

/// Seek a started player to `fraction` (0..1) of its length (`fallback_ms`
/// = the given `durationMs` while the item's own is unknown).
pub fn seek(key: &str, fraction: f32, fallback_ms: Option<u64>) {
    let Ok(map) = players().lock() else { return };
    let Some(p) = map.get(key) else { return };
    let total = match p.shared.duration_ms.load(Ordering::Relaxed) {
        0 => fallback_ms.unwrap_or(0),
        d => d,
    };
    if total == 0 || p.shared.done.load(Ordering::Relaxed) {
        return;
    }
    let to = (fraction.clamp(0.0, 1.0) as f64 * total as f64) as u64;
    p.shared.position_ms.store(to, Ordering::Relaxed);
    let _ = p.tx.send(Command::Seek(to));
}

/// Stop and forget the player `key` (its leaf left, or its src changed).
pub fn stop(key: &str) {
    if let Ok(mut map) = players().lock() {
        if let Some(p) = map.remove(key) {
            let _ = p.tx.send(Command::Stop);
        }
    }
}

/// The painter's clock: while any player plays or opens, every window
/// repaints at 4 Hz (Swift's periodic observer, Android's tick); one loop.
pub fn refresh(cx: &mut gpui::App) {
    static RUNNING: AtomicBool = AtomicBool::new(false);
    cx.refresh_windows();
    if RUNNING.swap(true, Ordering::AcqRel) {
        return;
    }
    cx.spawn(async move |cx| {
        loop {
            cx.background_executor().timer(Duration::from_millis(250)).await;
            let active = any_active();
            cx.update(|cx| cx.refresh_windows());
            if !active {
                break;
            }
        }
        RUNNING.store(false, Ordering::Release);
    })
    .detach();
}

// ---------------------------------------------------------------- reading

/// Bytes per range request.
const CHUNK: u64 = 256 * 1024;
/// Ranges kept (a probe that reads the `moov` at the end, then the data).
const KEEP: usize = 6;

/// Read + Seek over a policed http(s) request in byte ranges: each range a
/// GET with the request's headers and `Range: bytes=a-b` (redirects re-policed
/// per hop). A server that ignores Range (200) hands the whole body once.
pub struct RangeReader {
    key: MediaKey,
    pos: u64,
    len: Option<u64>,
    chunks: Vec<(u64, Vec<u8>)>,
    content_type: Option<String>,
}

impl RangeReader {
    /// Open: the first range tells the length and the content type.
    pub fn open(key: MediaKey) -> Result<Self, String> {
        let mut r = RangeReader { key, pos: 0, len: None, chunks: Vec::new(), content_type: None };
        r.fetch(0)?;
        Ok(r)
    }

    pub fn content_type(&self) -> Option<&str> {
        self.content_type.as_deref()
    }

    pub fn len(&self) -> Option<u64> {
        self.len
    }

    fn fetch(&mut self, at: u64) -> Result<(), String> {
        let start = at - at % CHUNK;
        let end = start + CHUNK - 1;
        let fetched = crate::media::fetch_range(&self.key, start, end)?;
        if self.content_type.is_none() {
            self.content_type = fetched.content_type;
        }
        match fetched.range {
            // 206: this range; the total from Content-Range.
            Some((from, total)) => {
                if total.is_some() {
                    self.len = total;
                }
                self.keep(from, fetched.body);
            }
            // 200: the whole item.
            None => {
                self.len = Some(fetched.body.len() as u64);
                self.chunks.clear();
                self.chunks.push((0, fetched.body));
            }
        }
        Ok(())
    }

    fn keep(&mut self, from: u64, body: Vec<u8>) {
        self.chunks.retain(|(s, _)| *s != from);
        self.chunks.push((from, body));
        if self.chunks.len() > KEEP {
            self.chunks.remove(0);
        }
    }

    fn cached(&self, at: u64) -> Option<&[u8]> {
        self.chunks.iter().rev().find(|(s, b)| at >= *s && at < *s + b.len() as u64).map(|(s, b)| &b[(at - s) as usize..])
    }
}

impl Read for RangeReader {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if buf.is_empty() || self.len.is_some_and(|l| self.pos >= l) {
            return Ok(0);
        }
        if self.cached(self.pos).is_none() {
            self.fetch(self.pos).map_err(std::io::Error::other)?;
        }
        let Some(bytes) = self.cached(self.pos) else { return Ok(0) };
        let n = bytes.len().min(buf.len());
        buf[..n].copy_from_slice(&bytes[..n]);
        self.pos += n as u64;
        Ok(n)
    }
}

impl Seek for RangeReader {
    fn seek(&mut self, to: SeekFrom) -> std::io::Result<u64> {
        let next = match to {
            SeekFrom::Start(n) => n as i128,
            SeekFrom::Current(d) => self.pos as i128 + d as i128,
            SeekFrom::End(d) => self.len.ok_or_else(|| std::io::Error::other("unknown length"))? as i128 + d as i128,
        };
        if next < 0 {
            return Err(std::io::Error::other("seek before the start"));
        }
        self.pos = next as u64;
        Ok(self.pos)
    }
}

impl symphonia::core::io::MediaSource for RangeReader {
    fn is_seekable(&self) -> bool {
        true
    }

    fn byte_len(&self) -> Option<u64> {
        self.len
    }
}

// ---------------------------------------------------------------- output

/// Where decoded samples go: interleaved f32 at the item's rate and
/// channels. `push` may block (a full pipe paces the decoder).
pub trait Output {
    fn push(&mut self, interleaved: &[f32]) -> Result<(), String>;
    /// Silence now and close.
    fn stop(&mut self);
}

/// Opens an output for `rate` Hz, `channels` channels.
pub type OpenOutput = fn(u32, u16) -> Result<Box<dyn Output>, String>;

#[cfg(target_os = "linux")]
fn open_output(rate: u32, channels: u16) -> Result<Box<dyn Output>, String> {
    pipe::open(rate, channels)
}

#[cfg(any(target_os = "macos", target_os = "windows"))]
fn open_output(rate: u32, channels: u16) -> Result<Box<dyn Output>, String> {
    device::open(rate, channels)
}

#[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
fn open_output(_rate: u32, _channels: u16) -> Result<Box<dyn Output>, String> {
    Err("no audio output on this platform".into())
}

#[cfg(target_os = "linux")]
mod pipe {
    use std::io::Write;
    use std::process::{Child, Command, Stdio};

    /// The sound server's player, absolute from the system dirs (never one
    /// the PATH plants).
    fn system_binary(name: &str) -> Option<std::path::PathBuf> {
        ["/usr/bin", "/bin", "/usr/local/bin"].iter().map(|d| std::path::Path::new(d).join(name)).find(|p| p.is_file())
    }

    pub struct Pipe(Child);

    pub fn open(rate: u32, channels: u16) -> Result<Box<dyn super::Output>, String> {
        let candidates: [(&str, Vec<String>); 2] = [
            ("pw-play", vec!["--format".into(), "f32".into(), "--rate".into(), rate.to_string(), "--channels".into(), channels.to_string(), "-".into()]),
            ("paplay", vec!["--raw".into(), "--format=float32le".into(), format!("--rate={rate}"), format!("--channels={channels}")]),
        ];
        let mut last = String::from("no pw-play or paplay");
        for (program, args) in candidates {
            let Some(path) = system_binary(program) else { continue };
            match Command::new(path).args(&args).stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null()).spawn() {
                Ok(child) => return Ok(Box::new(Pipe(child))),
                Err(e) => last = format!("{program}: {e}"),
            }
        }
        Err(last)
    }

    impl super::Output for Pipe {
        fn push(&mut self, interleaved: &[f32]) -> Result<(), String> {
            if let Ok(Some(status)) = self.0.try_wait() {
                return Err(format!("the player exited ({status})"));
            }
            let stdin = self.0.stdin.as_mut().ok_or("no player stdin")?;
            let bytes: Vec<u8> = interleaved.iter().flat_map(|s| s.to_le_bytes()).collect();
            stdin.write_all(&bytes).map_err(|e| e.to_string())
        }

        fn stop(&mut self) {
            drop(self.0.stdin.take());
            // Our own child, by its handle (never by name).
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    impl Drop for Pipe {
        fn drop(&mut self) {
            super::Output::stop(self);
        }
    }
}

#[cfg(any(target_os = "macos", target_os = "windows"))]
mod device {
    use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
    use std::collections::VecDeque;
    use std::sync::{Arc, Mutex};

    /// The default output device through cpal, the item's samples resampled
    /// (linear) to the device's rate and mapped to its channels.
    pub struct Device {
        _stream: cpal::Stream,
        queue: Arc<Mutex<VecDeque<f32>>>,
        from: (u32, u16),
        to: (u32, u16),
        /// The resampler's position between the last two source frames, and the last frame.
        frac: f64,
        last: Vec<f32>,
    }

    pub fn open(rate: u32, channels: u16) -> Result<Box<dyn super::Output>, String> {
        let device = cpal::default_host().default_output_device().ok_or("no output device")?;
        let config = device.default_output_config().map_err(|e| e.to_string())?;
        let to = (config.sample_rate().0, config.channels());
        let queue = Arc::new(Mutex::new(VecDeque::<f32>::new()));
        let q = queue.clone();
        let err = |e: cpal::StreamError| tracing::warn!("audio output: {e}");
        let stream = match config.sample_format() {
            cpal::SampleFormat::F32 => device.build_output_stream(&config.into(), move |out: &mut [f32], _| fill(&q, out, |s| s), err, None),
            cpal::SampleFormat::I16 => device.build_output_stream(&config.into(), move |out: &mut [i16], _| fill(&q, out, |s| (s.clamp(-1.0, 1.0) * i16::MAX as f32) as i16), err, None),
            cpal::SampleFormat::U16 => device.build_output_stream(&config.into(), move |out: &mut [u16], _| fill(&q, out, |s| ((s.clamp(-1.0, 1.0) + 1.0) * 0.5 * u16::MAX as f32) as u16), err, None),
            other => return Err(format!("output format {other:?}")),
        }
        .map_err(|e| e.to_string())?;
        stream.play().map_err(|e| e.to_string())?;
        Ok(Box::new(Device { _stream: stream, queue, from: (rate, channels), to, frac: 0.0, last: Vec::new() }))
    }

    fn fill<T: Copy>(q: &Mutex<VecDeque<f32>>, out: &mut [T], conv: impl Fn(f32) -> T) {
        let mut q = q.lock().unwrap_or_else(|e| e.into_inner());
        for o in out.iter_mut() {
            *o = conv(q.pop_front().unwrap_or(0.0));
        }
    }

    impl super::Output for Device {
        fn push(&mut self, interleaved: &[f32]) -> Result<(), String> {
            let (src_rate, src_ch) = (self.from.0 as f64, self.from.1 as usize);
            let (dst_rate, dst_ch) = (self.to.0 as f64, self.to.1 as usize);
            let frames: Vec<&[f32]> = interleaved.chunks(src_ch).collect();
            let step = src_rate / dst_rate;
            let mut out = Vec::with_capacity((frames.len() as f64 / step) as usize * dst_ch + dst_ch);
            let map = |f: &[f32], c: usize| -> f32 { if src_ch == 1 { f[0] } else if c < src_ch { f[c] } else { f[c % src_ch] } };
            let mut prev = if self.last.is_empty() { frames.first().map(|f| f.to_vec()).unwrap_or_default() } else { self.last.clone() };
            for f in &frames {
                while self.frac < 1.0 {
                    for c in 0..dst_ch {
                        let a = map(&prev, c);
                        let b = map(f, c);
                        out.push(a + (b - a) * self.frac as f32);
                    }
                    self.frac += step;
                }
                self.frac -= 1.0;
                prev = f.to_vec();
            }
            self.last = prev;
            self.queue.lock().unwrap_or_else(|e| e.into_inner()).extend(out);
            Ok(())
        }

        fn stop(&mut self) {
            self.queue.lock().unwrap_or_else(|e| e.into_inner()).clear();
        }
    }
}

// ---------------------------------------------------------------- engine

/// Decoded audio kept ahead of the clock (the pipe and the device buffer
/// hold more; a pause or seek drops it).
const AHEAD_MS: u64 = 300;

fn fail(shared: &Shared, why: &str) {
    tracing::warn!("AudioPlayer: {why}");
    shared.failed.store(true, Ordering::Relaxed);
    shared.playing.store(false, Ordering::Relaxed);
    shared.opening.store(false, Ordering::Relaxed);
    shared.done.store(true, Ordering::Relaxed);
}

fn hint_of(content_type: Option<&str>, url: &str) -> symphonia::core::probe::Hint {
    let mut hint = symphonia::core::probe::Hint::new();
    if let Some(ct) = content_type {
        hint.mime_type(ct);
    }
    let path = url.split(['?', '#']).next().unwrap_or("");
    if let Some(ext) = path.rsplit_once('.').map(|(_, e)| e).filter(|e| e.len() <= 4 && !e.contains('/')) {
        hint.with_extension(ext);
    }
    hint
}

fn run(shared: Arc<Shared>, source: Source, start_ms: u64, rx: flume::Receiver<Command>, out: OpenOutput) {
    use symphonia::core::audio::SampleBuffer;
    use symphonia::core::codecs::{DecoderOptions, CODEC_TYPE_NULL};
    use symphonia::core::formats::{FormatOptions, SeekMode, SeekTo};
    use symphonia::core::io::{MediaSourceStream, MediaSourceStreamOptions};
    use symphonia::core::meta::MetadataOptions;
    use symphonia::core::units::Time;

    let (stream, hint) = match source {
        Source::Http(key) => match RangeReader::open(key.clone()) {
            Ok(r) => {
                let hint = hint_of(r.content_type(), &key.url);
                (Box::new(r) as Box<dyn symphonia::core::io::MediaSource>, hint)
            }
            Err(e) => return fail(&shared, &format!("{}: {e}", key.url)),
        },
        Source::Bytes(bytes, mime) => (Box::new(std::io::Cursor::new(bytes.as_ref().clone())) as Box<dyn symphonia::core::io::MediaSource>, hint_of(mime.as_deref(), "")),
        Source::Host(files, src) => match files.0.read(&src) {
            Some(bytes) => (Box::new(std::io::Cursor::new(bytes)) as Box<dyn symphonia::core::io::MediaSource>, hint_of(None, "")),
            None => return fail(&shared, "the host has no such file"),
        },
        Source::File(path) => match std::fs::File::open(&path) {
            Ok(f) => (Box::new(f) as Box<dyn symphonia::core::io::MediaSource>, hint_of(None, &path.to_string_lossy())),
            Err(e) => return fail(&shared, &format!("{}: {e}", path.display())),
        },
    };
    let mss = MediaSourceStream::new(stream, MediaSourceStreamOptions::default());
    let probed = match symphonia::default::get_probe().format(&hint, mss, &FormatOptions { enable_gapless: true, ..Default::default() }, &MetadataOptions::default()) {
        Ok(p) => p,
        Err(e) => return fail(&shared, &format!("unsupported audio: {e}")),
    };
    let mut format = probed.format;
    let Some(track) = format.tracks().iter().find(|t| t.codec_params.codec != CODEC_TYPE_NULL).cloned() else {
        return fail(&shared, "no audio track");
    };
    let mut decoder = match symphonia::default::get_codecs().make(&track.codec_params, &DecoderOptions::default()) {
        Ok(d) => d,
        Err(e) => return fail(&shared, &format!("no decoder: {e}")),
    };
    let rate = track.codec_params.sample_rate.unwrap_or(44_100);
    let channels = track.codec_params.channels.map(|c| c.count() as u16).unwrap_or(1).max(1);
    if let (Some(n), Some(tb)) = (track.codec_params.n_frames, track.codec_params.time_base) {
        let t = tb.calc_time(n);
        shared.duration_ms.store(t.seconds * 1000 + (t.frac * 1000.0) as u64, Ordering::Relaxed);
    } else if let Some(n) = track.codec_params.n_frames {
        shared.duration_ms.store(n * 1000 / rate as u64, Ordering::Relaxed);
    }
    let seek_to = |format: &mut Box<dyn symphonia::core::formats::FormatReader>, ms: u64| -> u64 {
        let time = Time::new(ms / 1000, (ms % 1000) as f64 / 1000.0);
        match format.seek(SeekMode::Accurate, SeekTo::Time { time, track_id: Some(track.id) }) {
            Ok(_) => ms,
            Err(e) => {
                tracing::warn!("AudioPlayer seek to {ms} ms: {e}");
                0
            }
        }
    };
    let mut base_ms = if start_ms > 0 { seek_to(&mut format, start_ms) } else { 0 };
    shared.position_ms.store(base_ms, Ordering::Relaxed);
    shared.opening.store(false, Ordering::Relaxed);

    let mut sink: Option<Box<dyn Output>> = None;
    let mut clock: Option<Instant> = None;
    let mut pushed_frames: u64 = 0;
    let mut samples: Option<SampleBuffer<f32>> = None;
    let mut playing = false;
    let position = |clock: &Option<Instant>, base: u64, pushed: u64| -> u64 {
        let pushed_ms = pushed * 1000 / rate as u64;
        base + clock.map_or(0, |c| (c.elapsed().as_millis() as u64).min(pushed_ms))
    };
    loop {
        // Commands: block while paused, poll while playing.
        let cmd = if playing { rx.try_recv().ok() } else { rx.recv().ok().or(Some(Command::Stop)) };
        match cmd {
            Some(Command::Stop) => break,
            Some(Command::Pause) => {
                if let Some(mut s) = sink.take() {
                    s.stop();
                }
                base_ms = position(&clock, base_ms, pushed_frames);
                shared.position_ms.store(base_ms, Ordering::Relaxed);
                base_ms = seek_to(&mut format, base_ms);
                decoder.reset();
                (clock, pushed_frames, playing) = (None, 0, false);
                shared.playing.store(false, Ordering::Relaxed);
                continue;
            }
            Some(Command::Seek(ms)) => {
                if let Some(mut s) = sink.take() {
                    s.stop();
                }
                base_ms = seek_to(&mut format, ms);
                decoder.reset();
                shared.position_ms.store(base_ms, Ordering::Relaxed);
                (clock, pushed_frames) = (None, 0);
                if !playing {
                    continue;
                }
            }
            Some(Command::Play) => playing = true,
            None => {}
        }
        if !playing {
            continue;
        }
        if sink.is_none() {
            match out(rate, channels) {
                Ok(s) => sink = Some(s),
                Err(e) => return fail(&shared, &format!("audio output: {e}")),
            }
            shared.playing.store(true, Ordering::Relaxed);
        }
        shared.position_ms.store(position(&clock, base_ms, pushed_frames), Ordering::Relaxed);
        // Pace: keep at most AHEAD_MS decoded ahead of the clock.
        if let Some(c) = clock {
            if pushed_frames * 1000 / rate as u64 > c.elapsed().as_millis() as u64 + AHEAD_MS {
                std::thread::sleep(Duration::from_millis(20));
                continue;
            }
        }
        let packet = match format.next_packet() {
            Ok(p) => p,
            Err(symphonia::core::errors::Error::IoError(e)) if e.kind() == std::io::ErrorKind::UnexpectedEof => {
                // Played out: let the queued tail play, then back to the start.
                let pushed_ms = pushed_frames * 1000 / rate as u64;
                while clock.is_some_and(|c| (c.elapsed().as_millis() as u64) < pushed_ms) {
                    if let Ok(Command::Stop) = rx.recv_timeout(Duration::from_millis(50)) {
                        return;
                    }
                    shared.position_ms.store(position(&clock, base_ms, pushed_frames), Ordering::Relaxed);
                }
                if let Some(mut s) = sink.take() {
                    s.stop();
                }
                shared.playing.store(false, Ordering::Relaxed);
                shared.position_ms.store(0, Ordering::Relaxed);
                shared.done.store(true, Ordering::Relaxed);
                return;
            }
            Err(e) => return fail(&shared, &format!("read: {e}")),
        };
        if packet.track_id() != track.id {
            continue;
        }
        let decoded = match decoder.decode(&packet) {
            Ok(d) => d,
            Err(symphonia::core::errors::Error::DecodeError(e)) => {
                tracing::debug!("AudioPlayer: a bad packet ({e})");
                continue;
            }
            Err(e) => return fail(&shared, &format!("decode: {e}")),
        };
        let spec = *decoded.spec();
        let buf = samples.get_or_insert_with(|| SampleBuffer::<f32>::new(decoded.capacity() as u64, spec));
        if buf.capacity() < decoded.capacity() * spec.channels.count() {
            *buf = SampleBuffer::<f32>::new(decoded.capacity() as u64, spec);
        }
        buf.copy_interleaved_ref(decoded);
        let frames = buf.samples().len() as u64 / channels as u64;
        if let Some(s) = sink.as_mut() {
            if let Err(e) = s.push(buf.samples()) {
                return fail(&shared, &format!("audio output: {e}"));
            }
        }
        clock.get_or_insert_with(Instant::now);
        pushed_frames += frames;
    }
    if let Some(mut s) = sink.take() {
        s.stop();
    }
    shared.playing.store(false, Ordering::Relaxed);
    shared.done.store(true, Ordering::Relaxed);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpListener;
    use std::sync::Mutex as StdMutex;

    const M4A: &[u8] = include_bytes!("../tests/fixtures/tone-aac.m4a");
    const M4A_MOOV_END: &[u8] = include_bytes!("../tests/fixtures/tone-aac-moov-end.m4a");

    /// A loopback stand-in for `/api/attachments/<id>`: 401 without the
    /// bearer, a single Range = 206. Returns the base url and the requests seen.
    fn serve(bytes: &'static [u8]) -> (String, Arc<StdMutex<Vec<String>>>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let seen = Arc::new(StdMutex::new(Vec::new()));
        let log = seen.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { break };
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut line = String::new();
                let _ = reader.read_line(&mut line);
                let (mut auth, mut range) = (false, None::<(u64, Option<u64>)>);
                loop {
                    let mut h = String::new();
                    if reader.read_line(&mut h).unwrap_or(0) == 0 || h.trim().is_empty() {
                        break;
                    }
                    let lower = h.to_ascii_lowercase();
                    if lower.starts_with("authorization: bearer t0ken") {
                        auth = true;
                    }
                    if let Some(r) = lower.strip_prefix("range: bytes=") {
                        let (a, b) = r.trim().split_once('-').unwrap();
                        range = Some((a.parse().unwrap(), b.parse().ok()));
                    }
                }
                log.lock().unwrap().push(format!("{} {range:?} auth={auth}", line.trim()));
                let (status, body, extra) = if !auth {
                    ("401 Unauthorized", Vec::new(), String::new())
                } else if let Some((a, b)) = range {
                    let end = b.unwrap_or(bytes.len() as u64 - 1).min(bytes.len() as u64 - 1);
                    ("206 Partial Content", bytes[a as usize..=end as usize].to_vec(), format!("Content-Range: bytes {a}-{end}/{}\r\n", bytes.len()))
                } else {
                    ("200 OK", bytes.to_vec(), String::new())
                };
                let head = format!("HTTP/1.1 {status}\r\nContent-Type: audio/mp4\r\nAccept-Ranges: bytes\r\nContent-Length: {}\r\n{extra}Connection: close\r\n\r\n", body.len());
                let _ = stream.write_all(head.as_bytes());
                let _ = stream.write_all(&body);
            }
        });
        (base, seen)
    }

    fn key(url: String, bearer: bool) -> MediaKey {
        let options = eui_core::host::MediaOptions { allow_private: Some(vec!["127.0.0.1".into()]), schemes: Some(vec!["http".into()]), ..Default::default() };
        MediaKey { url, headers: if bearer { vec![("Authorization".into(), "Bearer t0ken".into())] } else { vec![] }, policy: serde_json::to_string(&options).unwrap(), app_file: None }
    }

    /// Captures what an engine pushes, in frames, without a sound server.
    static CAPTURED: StdMutex<Vec<(u32, u16, usize)>> = StdMutex::new(Vec::new());
    struct Capture(u32, u16);
    impl Output for Capture {
        fn push(&mut self, interleaved: &[f32]) -> Result<(), String> {
            CAPTURED.lock().unwrap().push((self.0, self.1, interleaved.len()));
            Ok(())
        }
        fn stop(&mut self) {}
    }
    fn capture(rate: u32, channels: u16) -> Result<Box<dyn Output>, String> {
        Ok(Box::new(Capture(rate, channels)))
    }

    /// The engine tests share the player registry and [`CAPTURED`]: one at a time.
    static SERIAL: StdMutex<()> = StdMutex::new(());
    fn serial() -> std::sync::MutexGuard<'static, ()> {
        SERIAL.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn wait(what: &str, secs: u64, mut done: impl FnMut() -> bool) {
        let until = Instant::now() + Duration::from_secs(secs);
        while !done() {
            if Instant::now() >= until {
                let keys: Vec<String> = players().lock().unwrap().keys().cloned().collect();
                panic!("timed out: {what}; players: {:?}", keys.iter().map(|k| (k, snapshot(k))).collect::<Vec<_>>());
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    #[test]
    fn a_range_reader_reads_an_attachment_with_the_bearer() {
        let (base, seen) = serve(M4A);
        let mut r = RangeReader::open(key(format!("{base}/api/attachments/a"), true)).unwrap();
        assert_eq!(r.len(), Some(M4A.len() as u64));
        assert_eq!(r.content_type(), Some("audio/mp4"));
        let mut all = Vec::new();
        r.read_to_end(&mut all).unwrap();
        assert_eq!(all, M4A);
        r.seek(SeekFrom::End(-8)).unwrap();
        let mut tail = [0u8; 8];
        r.read_exact(&mut tail).unwrap();
        assert_eq!(&tail, &M4A[M4A.len() - 8..]);
        assert!(seen.lock().unwrap().iter().all(|l| l.ends_with("auth=true")));
    }

    #[test]
    fn without_the_bearer_the_reader_fails_loudly() {
        let (base, _) = serve(M4A);
        let err = RangeReader::open(key(format!("{base}/api/attachments/a"), false)).err().unwrap();
        assert!(err.contains("401"), "{err}");
    }

    fn plays_to_the_end(bytes: &'static [u8], name: &str) {
        let _one = serial();
        let (base, _) = serve(bytes);
        let k = format!("test-{name}");
        CAPTURED.lock().unwrap().clear();
        toggle_with(&k, || Some(Source::Http(key(format!("{base}/api/attachments/{name}"), true))), 0, capture);
        wait("the length", 10, || snapshot(&k).and_then(|s| s.duration_ms).is_some());
        let s = snapshot(&k).unwrap();
        assert!((2_900..=3_100).contains(&s.duration_ms.unwrap()), "{s:?}");
        wait("playing", 10, || snapshot(&k).is_some_and(|s| s.playing));
        wait("played out", 15, || snapshot(&k).is_some_and(|s| !s.playing && s.position_ms == 0 && !s.failed));
        let frames: usize = CAPTURED.lock().unwrap().iter().map(|(_, c, n)| n / *c as usize).sum();
        let (rate, channels, _) = CAPTURED.lock().unwrap()[0];
        assert_eq!((rate, channels), (44_100, 1));
        assert!((frames as i64 - 3 * 44_100).abs() < 4_096, "{frames} frames");
        stop(&k);
    }

    #[test]
    fn an_m4a_attachment_plays_out_inline() {
        plays_to_the_end(M4A, "fast");
    }

    #[test]
    fn an_m4a_with_its_moov_at_the_end_plays_out_inline() {
        plays_to_the_end(M4A_MOOV_END, "moovend");
    }

    #[test]
    fn start_ms_seeks_the_first_play_and_a_pause_holds_the_position() {
        let _one = serial();
        let (base, _) = serve(M4A);
        let k = "test-start";
        toggle_with(k, || Some(Source::Http(key(format!("{base}/api/attachments/s"), true))), 2_000, capture);
        wait("playing", 10, || snapshot(k).is_some_and(|s| s.playing));
        let s = snapshot(k).unwrap();
        assert!(s.position_ms >= 1_900, "{s:?}");
        toggle_with(k, || None, 0, capture);
        wait("paused", 5, || snapshot(k).is_some_and(|s| !s.playing));
        let held = snapshot(k).unwrap().position_ms;
        assert!(held >= 1_900, "{held}");
        std::thread::sleep(Duration::from_millis(200));
        assert_eq!(snapshot(k).unwrap().position_ms, held);
        stop(k);
    }

    #[test]
    fn a_refused_source_is_a_visible_failure() {
        let _one = serial();
        let (base, _) = serve(M4A);
        let k = "test-refused";
        toggle_with(k, || Some(Source::Http(key(format!("{base}/api/attachments/x"), false))), 0, capture);
        wait("failed", 10, || snapshot(k).is_some_and(|s| s.failed));
        let s = snapshot(k).unwrap();
        assert!(!s.playing && !s.opening, "{s:?}");
        stop(k);
    }
}
