//! A voice turn's audio (`docs/proto.md` "Sealed plaintext", the #ARC-12
//! audio profile).
//!
//! - **Mic (ARC → endpoint), stream 0x00:** Opus, 16 kHz mono, 20 ms per
//!   packet, `seq` from 0 per turn; a gap is lost packets (concealed).
//! - **TTS (endpoint → ARC), streams 0x80–0xFF:** Opus 16 kHz mono, 20 ms
//!   packets, ≤ 24 kbps, `seq` from 0, `AUDIO_END {stream, frames}` at the
//!   end. Paced at real time plus a lead the ARC buffers (it holds 10 s).

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use arc_proto::sealed::Sealed;

/// The rate both directions code at.
pub const RATE: u32 = 16_000;
/// Samples per 20 ms packet.
pub const FRAME: usize = (RATE * etalk_codec::FRAME_MS / 1000) as usize;
/// TTS bitrate (the BLE budget through the phone: ≤ 24 kbps).
pub const TTS_BITRATE: i32 = 24_000;
/// How far ahead of real time TTS is sent (the ARC buffers 10 s).
pub const TTS_LEAD: Duration = Duration::from_secs(3);
/// #ARC-46: when speech is made too slowly, it is gathered before the ARC goes
/// on: one longer pause instead of many. At least and at most this much of it,
/// twice as much after each time the ARC ran dry.
pub const MIN_HEAD: Duration = Duration::from_millis(600);
pub const MAX_HEAD: Duration = Duration::from_millis(2400);
/// But no longer than this, however slowly it comes.
const LONGEST_HOLD: Duration = Duration::from_secs(4);
/// The fade of an answer that breaks off.
const FADE: usize = RATE as usize * 60 / 1000;
/// The first TTS stream id.
pub const TTS_STREAM_BASE: u8 = 0x80;

/// A turn that lacks more packets than this in one piece (500 ms), or more
/// than [`MAX_MISSING`] in all (1 s), isn't used: "don't merge" could have
/// become "merge" (#ARC-94).
pub const MAX_HOLE: u16 = 25;
pub const MAX_MISSING: u32 = 50;
/// A packet up to this far behind is late, or here twice. Further behind, the
/// count started over: what came first was left over from the last turn.
const LATE: i16 = 50;
/// More packets than this in the last second (which holds 50) were held back
/// on the way and came in one go: how long it was quiet then tells nothing.
const RUSH: usize = 75;

/// The mic of one turn: Opus packets in, 16 kHz PCM out.
pub struct MicIn {
    uplink: etalk_codec::Uplink,
    /// The packet that is due. All before it came, or are `missing`.
    next: u16,
    pub frames: u32,
    /// Packets that did not come: the longest run of them, and all.
    hole: u16,
    missing: u32,
    /// How many there are, once AUDIO_END said so.
    end: Option<u16>,
    /// The same from `talk.end`, which names its turn.
    count: Option<u16>,
    /// When `talk.start`, the last [`RUSH`] + 1 packets and `talk.end` came.
    began: Option<Instant>,
    came: VecDeque<Instant>,
    over: Option<Instant>,
}

impl MicIn {
    pub fn new() -> Result<Self, String> {
        Ok(MicIn {
            uplink: etalk_codec::Uplink::new(RATE)?,
            next: 0,
            frames: 0,
            hole: 0,
            missing: 0,
            end: None,
            count: None,
            began: None,
            came: VecDeque::new(),
            over: None,
        })
    }

    /// One AUDIO packet; returns its PCM (with silence for a longer gap
    /// than the codec conceals, so the recognizer keeps the timing). A late
    /// one gives none: the silence in its place is out already.
    pub fn push(&mut self, seq: u16, packet: &[u8]) -> Vec<i16> {
        let mut ahead = seq.wrapping_sub(self.next);
        if (ahead as i16) < 0 {
            if (ahead as i16) >= -LATE {
                return Vec::new();
            }
            (self.frames, self.hole, self.missing, self.end) = (0, 0, 0, None);
            ahead = seq;
        }
        self.hole = self.hole.max(ahead);
        self.missing += ahead as u32;
        let mut out = Vec::new();
        // One lost packet the codec conceals itself (`Uplink`); more are
        // silence (capped: a wild seq is not 20 minutes of it).
        if self.frames > 0 && (2..=50).contains(&ahead) {
            out.resize(ahead as usize * FRAME, 0);
        }
        self.next = seq.wrapping_add(1);
        self.frames += 1;
        out.extend(self.uplink.push(seq, packet));
        out
    }

    /// `talk.start` came.
    pub fn begin(&mut self, now: Instant) {
        self.began = Some(now);
    }

    /// [`Self::push`] of a talk turn, whose packets come as datagrams.
    pub fn push_at(&mut self, seq: u16, packet: &[u8], now: Instant) -> Vec<i16> {
        if self.came.len() > RUSH {
            self.came.pop_front();
        }
        self.came.push_back(now);
        self.push(seq, packet)
    }

    /// AUDIO_END `{frames}`: how many packets there are. Before the first one
    /// it is the last turn's.
    pub fn end(&mut self, frames: u16) {
        if self.frames > 0 || frames == 0 {
            self.end = Some(frames);
        }
    }

    /// `talk.end {frames}`: how many packets there are. It wins over
    /// AUDIO_END and the times (amendments 28).
    pub fn count(&mut self, frames: u16) {
        self.count = Some(frames);
    }

    /// `talk.end` came.
    pub fn over(&mut self, now: Instant) {
        self.over = Some(now);
    }

    /// Whether too much is missing to use the turn, now that it is over: at
    /// its beginning, in it or at its end. AUDIO_END can be lost too; then
    /// the time tells: from the last packet to `talk.end`, and from
    /// `talk.start` to it, which the packets should fill.
    pub fn is_torn(&self) -> bool {
        let left = |all: u16| all.wrapping_sub(self.next) as i16;
        // An AUDIO_END of fewer packets than came is the last turn's.
        let end = self
            .count
            .map(|all| left(all).max(0))
            .or(self.end.map(left).filter(|tail| *tail >= 0));
        let tail = match (end, self.over) {
            (Some(tail), _) => tail as u16,
            // `push`: nothing gets lost on that way.
            (None, None) => 0,
            (None, Some(over)) => {
                let Some(last) = self.came.back() else { return true };
                let rushed = self.came.len() > RUSH && self.came[0] + Duration::from_secs(1) > over;
                if rushed {
                    return true;
                }
                let packets = |since: Instant| {
                    let ms = over.saturating_duration_since(since).as_millis();
                    (ms / etalk_codec::FRAME_MS as u128).min(u16::MAX as u128) as u16
                };
                let all = self.began.map_or(0, packets);
                packets(*last).max(all.saturating_sub(self.next))
            }
        };
        self.hole.max(tail) > MAX_HOLE || self.missing + tail as u32 > MAX_MISSING
    }
}

/// A whole piece of mono PCM at another rate. Sound that arrives in pieces
/// goes through one [`Resampler`] instead: this starts over on every call.
pub fn resample(pcm: &[i16], from: u32, to: u32) -> Vec<i16> {
    let mut r = Resampler::new(from, to);
    let mut out = r.push(pcm);
    out.extend(r.flush());
    out
}

/// The resampler's filter passes everything up to this share of the lower
/// rate's Nyquist frequency (7.4 kHz of 8) and stops everything from that
/// frequency on.
const PASS: f64 = 0.925;
/// How far down the filter's stop band is, dB.
const STOP_DB: f64 = 80.0;
/// The most filter phases kept. Every usual rate needs fewer (22,050 Hz →
/// 16 kHz: 320); an odd one gets the nearest phase.
const MAX_PHASES: u64 = 1024;

/// Mono PCM from one rate to another, streaming: a windowed-sinc low-pass
/// (Kaiser) read at the output's exact positions. The position and the last
/// samples are kept between pushes, so how the sound is cut up makes no
/// difference. The output isn't shifted against the input, but it waits for
/// half a filter of input to come: 4.2 ms when the lower rate is 16 kHz.
/// Equal rates pass through unchanged.
pub struct Resampler {
    from: u32,
    to: u32,
    /// `from / to` in lowest terms: input samples per output sample.
    step: u64,
    per: u64,
    /// `phases + 1` filters of `taps` each, for positions 0 to 1 between two
    /// input samples.
    phases: u64,
    taps: usize,
    filters: Vec<f32>,
    /// The input still needed. The next output is the filter at `at`, with
    /// its centre `frac / per` of a sample on.
    buf: Vec<f32>,
    at: usize,
    frac: u64,
}

impl Resampler {
    pub fn new(from: u32, to: u32) -> Self {
        let (from, to) = (from.max(1), to.max(1));
        let (mut g, mut r) = (from, to);
        while r != 0 {
            (g, r) = (r, g % r);
        }
        let (step, per) = ((from / g) as u64, (to / g) as u64);
        let phases = per.min(MAX_PHASES);
        let mut out = Resampler {
            from,
            to,
            step,
            per,
            phases,
            taps: 0,
            filters: Vec::new(),
            buf: Vec::new(),
            at: 0,
            frac: 0,
        };
        if from == to {
            return out;
        }
        // Kaiser's formulas for the length and the window's shape; all
        // frequencies are in shares of the input rate.
        let nyquist = from.min(to) as f64 / 2.0 / from as f64;
        let width = nyquist * (1.0 - PASS);
        let cutoff = nyquist * (1.0 + PASS) / 2.0;
        let half = ((STOP_DB - 7.95) / (14.36 * width) / 2.0).ceil() as usize;
        let beta = 0.1102 * (STOP_DB - 8.7);
        out.taps = 2 * half;
        out.filters.reserve((phases as usize + 1) * out.taps);
        for p in 0..=phases {
            let centre = (half - 1) as f64 + p as f64 / phases as f64;
            let filter: Vec<f64> = (0..out.taps)
                .map(|i| {
                    let t = i as f64 - centre;
                    let w = (1.0 - (t / half as f64).powi(2)).max(0.0).sqrt();
                    let x = std::f64::consts::TAU * cutoff * t;
                    let sinc = if x == 0.0 { 1.0 } else { x.sin() / x };
                    sinc * bessel_i0(beta * w)
                })
                .collect();
            // Each phase at gain 1, so the level stays as it was.
            let sum: f64 = filter.iter().sum();
            out.filters.extend(filter.iter().map(|c| (c / sum) as f32));
        }
        out.rewind();
        out
    }

    /// The next `from`-rate samples in; the `to`-rate ones that are ready.
    pub fn push(&mut self, pcm: &[i16]) -> Vec<i16> {
        if self.from == self.to {
            return pcm.to_vec();
        }
        self.buf.extend(pcm.iter().map(|&s| s as f32));
        self.drain()
    }

    /// The sound ended: the rest of it. The next push starts a new one.
    pub fn flush(&mut self) -> Vec<i16> {
        if self.from == self.to {
            return Vec::new();
        }
        self.buf.resize(self.buf.len() + self.taps / 2, 0.0);
        let out = self.drain();
        self.rewind();
        out
    }

    /// Silence before the first sample, which is the first output's centre.
    fn rewind(&mut self) {
        self.buf.clear();
        self.buf.resize(self.taps / 2 - 1, 0.0);
        self.at = 0;
        self.frac = 0;
    }

    fn drain(&mut self) -> Vec<i16> {
        let mut out = Vec::new();
        while let Some(x) = self.buf.get(self.at..self.at + self.taps) {
            let p = ((self.frac * self.phases + self.per / 2) / self.per) as usize;
            let y = dot(x, &self.filters[p * self.taps..][..self.taps]);
            out.push(y.round().clamp(-32768.0, 32767.0) as i16);
            self.frac += self.step;
            self.at += (self.frac / self.per) as usize;
            self.frac %= self.per;
        }
        let used = self.at.min(self.buf.len());
        self.buf.drain(..used);
        self.at -= used;
        out
    }
}

/// The sum of products, in eight lanes so the compiler can use SIMD.
fn dot(a: &[f32], b: &[f32]) -> f32 {
    let (a8, b8) = (a.chunks_exact(8), b.chunks_exact(8));
    let rest: f32 = a8.remainder().iter().zip(b8.remainder()).map(|(x, y)| x * y).sum();
    let mut lanes = [0f32; 8];
    for (x, y) in a8.zip(b8) {
        for i in 0..8 {
            lanes[i] += x[i] * y[i];
        }
    }
    lanes.iter().sum::<f32>() + rest
}

/// The modified Bessel function I0 (the Kaiser window's), by its series.
fn bessel_i0(x: f64) -> f64 {
    let (mut sum, mut term, mut k) = (1.0, 1.0, 1.0);
    while term > sum * 1e-12 {
        term *= (x / 2.0 / k).powi(2);
        sum += term;
        k += 1.0;
    }
    sum
}

/// One stream's sound to [`RATE`]: `r` is made by the first samples, and
/// again if their rate changes.
fn to_rate(r: &mut Option<Resampler>, pcm: &[i16], rate: u32) -> Vec<i16> {
    if pcm.is_empty() {
        return Vec::new();
    }
    let mut out = Vec::new();
    if r.as_ref().is_some_and(|r| r.from != rate.max(1)) {
        out = r.take().map(|mut r| r.flush()).unwrap_or_default();
    }
    out.extend(r.get_or_insert_with(|| Resampler::new(rate, RATE)).push(pcm));
    out
}

/// The level a spoken reply is brought to: RMS of its speech (the 20 ms
/// blocks above [`ACTIVE_DBFS`]), dBFS. Unadjusted, a reply plays at about
/// −24.5 dBFS RMS (−21 over speech): too quiet on the ARC's speaker. Measured
/// (18 sentences): the loudest at which the limiter leaves every sentence
/// 25 dB over its own distortion.
pub const TTS_TARGET_DBFS: f32 = -19.0;
/// The ceiling no sample goes over after the gain, dBFS. It is this low
/// because the ARC adds 3.5 dB after its decoder (at 100 % volume it writes
/// 0xC6 to the codec's volume register, 0 dB is 0xBF) and has no limiter: all
/// over −3.5 dBFS clips there. Opus adds up to another 1 dB to a peak.
pub const TTS_CEILING_DBFS: f32 = -5.0;
/// The usual level of a voice over speech, dBFS. One second of it counts
/// along in the measurement: a quiet first word is not the voice's level.
const USUAL_DBFS: f32 = -23.0;
/// A 20 ms block counts as speech above this RMS, dBFS.
pub const ACTIVE_DBFS: f32 = -45.0;
/// Audio held before the first packet, to measure the voice's level first.
pub const LEVEL_PRIME: Duration = Duration::from_millis(400);
/// Below this the ARC's small speaker gives no sound, only distortion: the
/// voice is high-passed here (2nd order) before it is levelled, so the
/// loudness goes where the speaker can play it.
pub const TTS_HIGHPASS_HZ: f32 = 350.0;
/// The gain stays within this, dB (a whisper is not made a shout).
const MAX_GAIN_DB: f32 = 18.0;
const MIN_GAIN_DB: f32 = -24.0;

fn db(x: f32) -> f32 {
    10f32.powf(x / 20.0)
}

fn to_db(x: f32) -> f32 {
    20.0 * x.max(1e-6).log10()
}

/// A biquad (RBJ cookbook), direct form I.
struct Biquad {
    b: [f32; 3],
    a: [f32; 2],
    x: [f32; 2],
    y: [f32; 2],
}

impl Biquad {
    fn highpass(hz: f32, rate: f32) -> Self {
        let w = std::f32::consts::TAU * hz / rate;
        let alpha = w.sin() / (2.0 * std::f32::consts::FRAC_1_SQRT_2);
        let a0 = 1.0 + alpha;
        let c = w.cos();
        Biquad {
            b: [(1.0 + c) / 2.0 / a0, -(1.0 + c) / a0, (1.0 + c) / 2.0 / a0],
            a: [-2.0 * c / a0, (1.0 - alpha) / a0],
            x: [0.0; 2],
            y: [0.0; 2],
        }
    }

    fn run(&mut self, x: f32) -> f32 {
        let y = self.b[0] * x + self.b[1] * self.x[0] + self.b[2] * self.x[1]
            - self.a[0] * self.y[0]
            - self.a[1] * self.y[1];
        self.x = [x, self.x[0]];
        self.y = [y, self.y[0]];
        y
    }
}

/// Keeps every sample under [`TTS_CEILING_DBFS`] without a step in the gain:
/// it sees a peak [`Limiter::AHEAD`] samples before it goes out, comes down
/// for it along a smooth curve and goes back up the same way.
struct Limiter {
    /// Samples waiting to go out.
    wait: VecDeque<f32>,
    /// The gain each of the last samples needs, and the lowest within reach.
    need: VecDeque<f32>,
    low: VecDeque<f32>,
    curve: Vec<f32>,
    /// Samples since the last one that needed less than 1.
    calm: usize,
    /// The lowest gain and the highest sample so far, for the log.
    least: f32,
    peak: f32,
}

impl Limiter {
    /// 10 ms.
    const AHEAD: usize = RATE as usize / 100;

    fn new() -> Self {
        let n = Self::AHEAD + 1;
        let curve = (1..=n).map(|i| 1.0 - (std::f32::consts::TAU * i as f32 / (n + 1) as f32).cos());
        let sum: f32 = curve.clone().sum();
        Limiter {
            wait: VecDeque::with_capacity(n),
            need: vec![1.0; n].into(),
            low: vec![1.0; n].into(),
            curve: curve.map(|c| c / sum).collect(),
            calm: 2 * n,
            least: 1.0,
            peak: 0.0,
        }
    }

    /// One sample in, the one from [`Limiter::AHEAD`] before out.
    fn push(&mut self, y: f32) -> Option<f32> {
        let ceiling = 32768.0 * db(TTS_CEILING_DBFS);
        let need = if y.abs() > ceiling { ceiling / y.abs() } else { 1.0 };
        self.calm = if need < 1.0 { 0 } else { self.calm.saturating_add(1) };
        let calm = self.calm >= 2 * self.need.len();
        self.need.pop_front();
        self.need.push_back(need);
        self.low.pop_front();
        self.low.push_back(if calm { 1.0 } else { self.need.iter().copied().fold(1.0, f32::min) });
        self.wait.push_back(y);
        if self.wait.len() <= Self::AHEAD {
            return None;
        }
        let y = self.wait.pop_front()?;
        let gain = if calm { 1.0 } else { self.low.iter().zip(&self.curve).map(|(l, c)| l * c).sum() };
        self.least = self.least.min(gain);
        let y = (y * gain).clamp(-ceiling, ceiling);
        self.peak = self.peak.max(y.abs());
        Some(y)
    }

    /// The samples still waiting.
    fn flush(&mut self) -> Vec<f32> {
        let left = self.wait.len();
        let mut out: Vec<f32> = (0..Self::AHEAD).filter_map(|_| self.push(0.0)).collect();
        self.wait.clear();
        out.split_off(out.len() - left)
    }
}

/// Loudness of one TTS utterance, streaming: its speech is measured
/// (cumulatively, from [`LEVEL_PRIME`] held back at the start) and brought to
/// [`TTS_TARGET_DBFS`]; the [`Limiter`] holds back the peaks.
pub struct Leveler {
    hp: Biquad,
    held: Vec<f32>,
    primed: bool,
    /// Sum of squares and count of the speech samples measured so far.
    sum: f64,
    n: u64,
    /// Smoothed gain (linear).
    gain: f32,
    limiter: Limiter,
}

impl Default for Leveler {
    fn default() -> Self {
        Self::new()
    }
}

impl Leveler {
    pub fn new() -> Self {
        Leveler {
            hp: Biquad::highpass(TTS_HIGHPASS_HZ, RATE as f32),
            held: Vec::new(),
            primed: false,
            sum: f64::from(RATE) * f64::from(32768.0 * db(USUAL_DBFS)).powi(2),
            n: u64::from(RATE),
            gain: 1.0,
            limiter: Limiter::new(),
        }
    }

    /// 16 kHz PCM in; the levelled PCM that is ready (none while priming).
    pub fn push(&mut self, pcm: &[i16]) -> Vec<i16> {
        let hp = &mut self.hp;
        self.held.extend(pcm.iter().map(|&s| hp.run(s as f32)));
        let prime = (RATE as u128 * LEVEL_PRIME.as_millis() / 1000) as usize;
        if !self.primed && self.held.len() < prime {
            return Vec::new();
        }
        self.drain()
    }

    /// The utterance ended: everything still held.
    pub fn flush(&mut self) -> Vec<i16> {
        let mut out = self.drain();
        out.extend(self.limiter.flush().into_iter().map(sample));
        out
    }

    fn drain(&mut self) -> Vec<i16> {
        let held = std::mem::take(&mut self.held);
        if !self.primed {
            // The first gain is the held audio's own: no ramp from 0 dB.
            for b in held.chunks(FRAME) {
                self.measure(b);
            }
            self.gain = self.target();
            self.primed = true;
        }
        let mut out = Vec::with_capacity(held.len());
        for b in held.chunks(FRAME) {
            self.measure(b);
            let (from, to) = (self.gain, self.gain + (self.target() - self.gain) * 0.2);
            self.gain = to;
            let n = b.len() as f32;
            for (i, &x) in b.iter().enumerate() {
                let g = from + (to - from) * (i as f32 / n);
                out.extend(self.limiter.push(x * g).map(sample));
            }
        }
        out
    }

    fn measure(&mut self, b: &[f32]) {
        let ss: f64 = b.iter().map(|&x| (x as f64) * (x as f64)).sum();
        let rms = (ss / b.len().max(1) as f64).sqrt() as f32;
        if rms > 32768.0 * db(ACTIVE_DBFS) {
            self.sum += ss;
            self.n += b.len() as u64;
        }
    }

    fn target(&self) -> f32 {
        let rms = (self.sum / self.n as f64).sqrt() as f32;
        (32768.0 * db(TTS_TARGET_DBFS) / rms).clamp(db(MIN_GAIN_DB), db(MAX_GAIN_DB))
    }
}

fn sample(y: f32) -> i16 {
    y.round() as i16
}

/// One TTS utterance toward the ARC: PCM in (any rate), levelled
/// ([`Leveler`]), sealed AUDIO messages out at a real-time pace.
pub struct TtsOut {
    stream: u8,
    encoder: etalk_codec::Encoder,
    resampler: Option<Resampler>,
    level: Leveler,
    pending: Vec<i16>,
    /// Encoded, not yet sent.
    queue: VecDeque<Sealed>,
    seq: u16,
    /// When the ARC began to play: the first audio handed out, moved on by
    /// every pause of the voice in which the ARC ran dry.
    first: Option<Instant>,
    /// Audio handed out so far.
    sent: Duration,
    ended: bool,
    /// Gathered before playing starts, or starts again; since when it is.
    head: Duration,
    holds: Option<Instant>,
    /// The last [`FADE`] samples, for an end that must not click.
    tail: Vec<i16>,
    /// For the log: times the ARC ran dry while the voice still had more
    /// to say, how long in all, and the most it was ahead.
    gaps: u32,
    dry: Duration,
    max_lead: Duration,
}

/// How an utterance went out ([`TtsOut::stats`]).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TtsStats {
    pub packets: u16,
    pub audio: Duration,
    pub gaps: u32,
    pub dry: Duration,
    pub max_lead: Duration,
    /// The gain on the voice in the end and the most the limiter took off
    /// again, dB; the highest sample sent, dBFS.
    pub gain: f32,
    pub limited: f32,
    pub peak: f32,
}

impl TtsOut {
    pub fn new(stream: u8) -> Result<Self, String> {
        Ok(TtsOut {
            stream,
            encoder: etalk_codec::Encoder::new(RATE, TTS_BITRATE, None)?,
            resampler: None,
            level: Leveler::new(),
            pending: Vec::new(),
            queue: VecDeque::new(),
            seq: 0,
            first: None,
            sent: Duration::ZERO,
            ended: false,
            head: Duration::ZERO,
            holds: None,
            tail: Vec::new(),
            gaps: 0,
            dry: Duration::ZERO,
            max_lead: Duration::ZERO,
        })
    }

    pub fn stream(&self) -> u8 {
        self.stream
    }

    /// Gather `head` of speech before it plays ([`TtsOut::next_head`] of the
    /// answer before).
    pub fn with_head(mut self, head: Duration) -> Self {
        self.head = head.min(MAX_HEAD);
        self
    }

    /// What the next answer should gather: as much as this one had to in the
    /// end, or half of it when the ARC never ran dry.
    pub fn next_head(&self) -> Duration {
        let head = if self.gaps > 0 { self.head } else { self.head / 2 };
        if head < MIN_HEAD { Duration::ZERO } else { head }
    }

    /// Speech audio at `rate` (after the end it is dropped: nothing may
    /// follow AUDIO_END).
    pub fn push(&mut self, pcm: &[i16], rate: u32) {
        if self.ended {
            return;
        }
        let levelled = self.level.push(&to_rate(&mut self.resampler, pcm, rate));
        self.add(&levelled);
        self.frame_out();
    }

    fn add(&mut self, levelled: &[i16]) {
        self.pending.extend_from_slice(levelled);
        self.tail.extend_from_slice(&levelled[levelled.len().saturating_sub(FADE)..]);
        self.tail.drain(..self.tail.len().saturating_sub(FADE));
    }

    fn frame_out(&mut self) {
        while self.pending.len() >= FRAME {
            let frame: Vec<i16> = self.pending.drain(..FRAME).collect();
            self.encode(&frame);
        }
    }

    fn encode(&mut self, frame: &[i16]) {
        let mut packet = [0u8; 400];
        match self.encoder.encode(frame, &mut packet) {
            Ok(n) => {
                self.queue.push_back(Sealed::Audio {
                    stream: self.stream,
                    seq: self.seq,
                    opus: packet[..n].to_vec(),
                });
                self.seq = self.seq.wrapping_add(1);
            }
            Err(err) => log::warn!("arc: tts opus encode failed: {err}"),
        }
    }

    /// The utterance is complete: the tail (padded) and AUDIO_END follow.
    pub fn end(&mut self) {
        if self.ended {
            return;
        }
        self.flush();
        self.close();
    }

    /// The voice broke off in the middle: what there is of it fades out.
    pub fn cut(&mut self) {
        if self.ended {
            return;
        }
        self.flush();
        // Backwards from where it broke off, so that nothing jumps.
        let all = self.tail.len() as i32;
        let fade: Vec<i16> = self.tail.iter().rev().zip(1..).map(|(s, i)| (i32::from(*s) * (all - i) / all) as i16).collect();
        self.pending.extend(fade);
        self.close();
    }

    fn flush(&mut self) {
        if let Some(mut r) = self.resampler.take() {
            let last = self.level.push(&r.flush());
            self.add(&last);
        }
        let last = self.level.flush();
        self.add(&last);
    }

    fn close(&mut self) {
        self.frame_out();
        if !self.pending.is_empty() {
            let mut frame = std::mem::take(&mut self.pending);
            frame.resize(FRAME, 0);
            self.encode(&frame);
        }
        self.queue.push_back(Sealed::AudioEnd {
            stream: self.stream,
            frames: self.seq,
        });
        self.ended = true;
    }

    /// What may go out at `now` (real time + [`TTS_LEAD`]).
    pub fn due(&mut self, now: Instant) -> Vec<Sealed> {
        // Time the ARC had nothing to play is no lead: the clock waits for audio.
        if matches!(self.queue.front(), Some(Sealed::Audio { .. })) {
            let frame = Duration::from_millis(etalk_codec::FRAME_MS as u64);
            let dry = now.checked_sub(self.sent).unwrap_or(now);
            // How long the ARC has had nothing to play; `None` = it never had.
            let gap = self.first.map(|t| dry.saturating_duration_since(t));
            if gap.is_none_or(|gap| gap >= frame) {
                if gap.is_some() && self.holds.is_none() {
                    self.gaps += 1;
                    self.head = (self.head * 2).clamp(MIN_HEAD, MAX_HEAD);
                }
                let since = *self.holds.get_or_insert(now);
                let ready = frame * self.queue.len() as u32;
                if ready < self.head && !self.ended && now.saturating_duration_since(since) < LONGEST_HOLD {
                    return Vec::new();
                }
                self.holds = None;
            }
            self.dry += gap.unwrap_or_default();
            self.first = Some(self.first.map_or(now, |t| t.max(dry)));
        }
        let budget = self.first.map_or(Duration::ZERO, |t| now.saturating_duration_since(t)) + TTS_LEAD;
        let mut out = Vec::new();
        while let Some(front) = self.queue.front() {
            let is_audio = matches!(front, Sealed::Audio { .. });
            if is_audio && self.sent >= budget {
                break;
            }
            if is_audio {
                self.sent += Duration::from_millis(etalk_codec::FRAME_MS as u64);
            }
            out.push(self.queue.pop_front().expect("front"));
        }
        if let Some(t) = self.first {
            let played = now.saturating_duration_since(t);
            self.max_lead = self.max_lead.max(self.sent.saturating_sub(played));
        }
        out
    }

    /// How it went out so far, for the log.
    pub fn stats(&self) -> TtsStats {
        TtsStats {
            packets: self.seq,
            audio: self.sent,
            gaps: self.gaps,
            dry: self.dry,
            max_lead: self.max_lead,
            gain: to_db(self.level.gain),
            limited: -to_db(self.level.limiter.least),
            peak: to_db(self.level.limiter.peak / 32768.0),
        }
    }

    /// Some speech came in (a voice that produced nothing ends without audio).
    pub fn has_audio(&self) -> bool {
        self.seq > 0 || self.resampler.is_some()
    }

    /// All the speech there is was handed out, and within `margin` the ARC
    /// has played it.
    pub fn runs_dry(&self, now: Instant, margin: Duration) -> bool {
        self.queue.is_empty() && self.first.is_none_or(|t| now + margin >= t + self.sent)
    }

    /// Everything was handed out, AUDIO_END included.
    pub fn done(&self) -> bool {
        self.ended && self.queue.is_empty()
    }
}

/// The mic bitrate of [`MicOut`]: a take is cloned from, so above TTS's.
pub const MIC_BITRATE: i32 = 32_000;

/// A mic toward an endpoint (#ARC-21, the phone app's voice wizard on
/// stream 0x01): PCM in (any rate), AUDIO packets out with `seq` from 0,
/// AUDIO_END at the end. Not levelled: the endpoint checks each take as it
/// was recorded.
pub struct MicOut {
    stream: u8,
    encoder: etalk_codec::Encoder,
    resampler: Option<Resampler>,
    pending: Vec<i16>,
    seq: u16,
}

impl MicOut {
    pub fn new(stream: u8) -> Result<Self, String> {
        Ok(MicOut {
            stream,
            encoder: etalk_codec::Encoder::new(RATE, MIC_BITRATE, None)?,
            resampler: None,
            pending: Vec::new(),
            seq: 0,
        })
    }

    /// Mic audio at `rate`; the whole 20 ms packets it makes.
    pub fn push(&mut self, pcm: &[i16], rate: u32) -> Vec<Sealed> {
        let pcm = to_rate(&mut self.resampler, pcm, rate);
        self.packets(&pcm)
    }

    fn packets(&mut self, pcm: &[i16]) -> Vec<Sealed> {
        self.pending.extend(pcm);
        let mut out = Vec::new();
        while self.pending.len() >= FRAME {
            let frame: Vec<i16> = self.pending.drain(..FRAME).collect();
            out.extend(self.encode(&frame));
        }
        out
    }

    /// The tail (padded) and AUDIO_END.
    pub fn end(&mut self) -> Vec<Sealed> {
        let tail = self.resampler.take().map(|mut r| r.flush()).unwrap_or_default();
        let mut out = self.packets(&tail);
        if !self.pending.is_empty() {
            let mut frame = std::mem::take(&mut self.pending);
            frame.resize(FRAME, 0);
            out.extend(self.encode(&frame));
        }
        out.push(Sealed::AudioEnd {
            stream: self.stream,
            frames: self.seq,
        });
        out
    }

    fn encode(&mut self, frame: &[i16]) -> Option<Sealed> {
        let mut packet = [0u8; 400];
        match self.encoder.encode(frame, &mut packet) {
            Ok(n) => {
                let a = Sealed::Audio {
                    stream: self.stream,
                    seq: self.seq,
                    opus: packet[..n].to_vec(),
                };
                self.seq = self.seq.wrapping_add(1);
                Some(a)
            }
            Err(err) => {
                log::warn!("arc: mic opus encode failed: {err}");
                None
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(rate: u32, len: usize) -> Vec<i16> {
        (0..len)
            .map(|i| ((i as f32 * 440.0 * std::f32::consts::TAU / rate as f32).sin() * 8000.0) as i16)
            .collect()
    }

    #[test]
    fn tts_round_trips_through_the_mic_path_and_paces() {
        let mut out = TtsOut::new(0x80).unwrap();
        // 10 s at the voice's 24 kHz.
        out.push(&tone(24_000, 240_000), 24_000);
        out.end();
        let t0 = Instant::now();
        let first = out.due(t0);
        // 3 s of lead = 150 packets, no AUDIO_END yet.
        assert_eq!(first.len(), 150);
        let mut mic = MicIn::new().unwrap();
        let (mut pcm, mut bytes) = (0, 0);
        for m in &first {
            let Sealed::Audio {
                stream,
                seq,
                opus: frame,
            } = m
            else {
                panic!()
            };
            assert_eq!(*stream, 0x80);
            // VBR: single packets may run over, the average stays in budget.
            bytes += frame.len();
            pcm += mic.push(*seq, frame).len();
        }
        assert!(
            bytes / first.len() <= 24_000 / 8 / 50 + 10,
            "{} B/packet",
            bytes / first.len()
        );
        assert_eq!(pcm, 150 * FRAME);
        // Each call before the ARC runs dry, as the app's every 20 ms.
        let rest: Vec<_> = [2, 4, 7].map(|s| out.due(t0 + Duration::from_secs(s))).concat();
        assert_eq!(rest.len(), 351);
        assert_eq!(
            rest.last(),
            Some(&Sealed::AudioEnd {
                stream: 0x80,
                frames: 500
            })
        );
        assert!(out.done());
    }

    /// #ARC-59: the time a slow voice took became lead, and past the 10 s the
    /// ARC holds it dropped speech.
    #[test]
    fn a_slow_voice_gets_no_extra_lead() {
        let mut out = TtsOut::new(0x80).unwrap();
        let t0 = Instant::now();
        // Asked while the voice still works on it.
        for s in 0..=10 {
            assert!(out.due(t0 + Duration::from_secs(s)).is_empty());
        }
        out.push(&tone(24_000, 480_000), 24_000);
        let t1 = t0 + Duration::from_secs(10);
        assert_eq!(out.due(t1).len(), 150);
        assert_eq!(out.due(t1 + Duration::from_secs(1)).len(), 50);
    }

    #[test]
    fn a_pause_of_the_voice_is_no_extra_lead() {
        let mut out = TtsOut::new(0x80).unwrap();
        let t0 = Instant::now();
        // At 16 kHz: the resampler holds nothing back over the pause.
        out.push(&tone(RATE, 80_000), RATE);
        assert_eq!(out.due(t0).len(), 150);
        // The limiter keeps the last 10 ms until more sound (or the end) comes.
        assert_eq!(out.due(t0 + Duration::from_secs(2)).len(), 99);
        assert!(out.runs_dry(t0 + Duration::from_secs(5), Duration::ZERO));
        let back = t0 + Duration::from_secs(20);
        out.push(&tone(RATE, 320_000), RATE);
        assert_eq!(out.due(back).len(), 150);
        assert!(!out.runs_dry(back, Duration::ZERO));
        assert_eq!(out.due(back + Duration::from_secs(1)).len(), 50);
    }

    /// The log's numbers: one pause of the voice in which the ARC ran dry
    /// is one gap of that length; the lead never passes TTS_LEAD.
    #[test]
    fn stats_count_the_gaps() {
        let mut out = TtsOut::new(0x80).unwrap();
        let t0 = Instant::now();
        out.push(&tone(24_000, 120_000), 24_000);
        out.due(t0);
        out.due(t0 + Duration::from_secs(2));
        // The streaming resampler keeps the last frame until more sound (or
        // the end) comes: 249 of the 250.
        let s = out.stats();
        assert_eq!((s.packets, s.gaps, s.dry), (249, 0, Duration::ZERO));
        assert_eq!(s.max_lead, TTS_LEAD);
        out.push(&tone(24_000, 48_000), 24_000);
        out.due(t0 + Duration::from_secs(20));
        let s = out.stats();
        assert_eq!(s.gaps, 1);
        assert_eq!(s.dry, Duration::from_millis(15_020));
        assert_eq!(s.audio, Duration::from_millis(6_980));
        assert_eq!(s.max_lead, TTS_LEAD);
    }

    /// #ARC-46: a voice slower than real time (a game on the same card): a few
    /// longer pauses instead of one after every piece, and the next answer
    /// starts with a head.
    #[test]
    fn a_slow_voice_is_gathered() {
        let run = |mut out: TtsOut, slow: f32| {
            let t0 = Instant::now();
            let ms = |n: u64| t0 + Duration::from_millis(n);
            // Pieces of 0.64 s, each made in 0.64 s * slow.
            let piece = tone(RATE, RATE as usize * 64 / 100);
            let every = (640.0 * slow) as u64;
            for n in 0..30u64 {
                out.push(&piece, RATE);
                (0..every / 50).for_each(|i| drop(out.due(ms(n * every + i * 50))));
            }
            out.end();
            (0..400).for_each(|i| drop(out.due(ms(30 * every + i * 50))));
            assert!(out.done());
            out
        };
        let slow = run(TtsOut::new(0x80).unwrap(), 1.25);
        assert!((1..=4).contains(&slow.stats().gaps), "{:?}", slow.stats());
        let head = slow.next_head();
        assert!(head >= MIN_HEAD * 2);
        let again = run(TtsOut::new(0x81).unwrap().with_head(head), 1.25);
        assert!(again.stats().gaps < slow.stats().gaps, "{:?}", again.stats());

        let fast = run(TtsOut::new(0x82).unwrap(), 0.3);
        assert_eq!((fast.stats().gaps, fast.next_head()), (0, Duration::ZERO));
        let calm = run(TtsOut::new(0x83).unwrap().with_head(MAX_HEAD), 0.3);
        assert_eq!((calm.stats().gaps, calm.next_head()), (0, MAX_HEAD / 2));
    }

    /// The head is waited for only so long, and never after the end.
    #[test]
    fn a_short_answer_does_not_wait_for_the_head() {
        let t0 = Instant::now();
        let mut out = TtsOut::new(0x80).unwrap().with_head(MAX_HEAD);
        out.push(&tone(RATE, RATE as usize), RATE);
        assert!(out.due(t0).is_empty());
        out.end();
        assert_eq!(out.due(t0).len(), 51, "1 s and its end");
        let mut out = TtsOut::new(0x80).unwrap().with_head(MAX_HEAD);
        out.push(&tone(RATE, RATE as usize), RATE);
        assert!(out.due(t0).is_empty());
        assert!(!out.due(t0 + LONGEST_HOLD).is_empty());
    }

    #[test]
    fn a_voice_that_breaks_off_fades_out() {
        let end_of = |cut: bool| {
            let mut out = TtsOut::new(0x80).unwrap();
            // Broken off at the top of the wave.
            out.push(&vec![8000; RATE as usize], RATE);
            out.push(&tone(RATE, RATE as usize / 2), RATE);
            if cut { out.cut() } else { out.end() }
            let mut decoder = MicIn::new().unwrap();
            let mut pcm = Vec::new();
            for sealed in out.due(Instant::now()) {
                if let Sealed::Audio { seq, opus, .. } = sealed {
                    pcm.extend(decoder.push(seq, &opus));
                }
            }
            pcm
        };
        let (plain, faded) = (end_of(false), end_of(true));
        assert!(faded.len() > plain.len());
        let loud = |pcm: &[i16]| pcm.iter().map(|s| s.unsigned_abs()).max().unwrap();
        let body = loud(&faded[faded.len() / 2..]);
        assert!(loud(&faded[faded.len() - 160..]) < body / 4, "it ends quietly");
    }

    #[test]
    fn mic_gaps_keep_the_timing() {
        let mut enc = etalk_codec::Encoder::new(RATE, 24_000, None).unwrap();
        let mut mic = MicIn::new().unwrap();
        let mut packet = [0u8; 400];
        let n = enc.encode(&tone(RATE, FRAME), &mut packet).unwrap();
        assert_eq!(mic.push(0, &packet[..n]).len(), FRAME);
        // seq 1..=4 lost: 4 frames of silence, then the packet.
        assert_eq!(mic.push(5, &packet[..n]).len(), 5 * FRAME);
    }

    /// A turn of `n` packets without those in `lost`, AUDIO_END heard: its
    /// length in packets, and whether it is torn.
    fn torn(n: u16, lost: impl Fn(u16) -> bool) -> (usize, bool) {
        let mut enc = etalk_codec::Encoder::new(RATE, 24_000, None).unwrap();
        let mut mic = MicIn::new().unwrap();
        let mut packet = [0u8; 400];
        let mut len = 0;
        for (seq, c) in tone(RATE, FRAME * n as usize).chunks(FRAME).enumerate() {
            let size = enc.encode(c, &mut packet).unwrap();
            if !lost(seq as u16) {
                len += mic.push(seq as u16, &packet[..size]).len();
            }
        }
        mic.end(n);
        mic.over(Instant::now());
        (len / FRAME, mic.is_torn())
    }

    #[test]
    fn a_turn_with_a_piece_missing_is_torn() {
        assert_eq!(torn(200, |_| false), (200, false));
        // In the middle; the silence is as long as what is missing.
        assert_eq!(torn(200, |s| (50..75).contains(&s)), (200, false));
        assert_eq!(torn(200, |s| (50..76).contains(&s)), (200, true));
        // The beginning.
        assert_eq!(torn(200, |s| s < 25), (175, false));
        assert_eq!(torn(200, |s| s < 26), (174, true));
        // The end.
        assert_eq!(torn(200, |s| s >= 175), (175, false));
        assert_eq!(torn(200, |s| s >= 174), (174, true));
        // Many tiny holes.
        assert_eq!(torn(200, |s| s % 4 == 1 && s < 200), (200, false));
        assert_eq!(torn(204, |s| s % 4 == 1), (204, true));
        assert_eq!(torn(200, |s| s % 6 < 2 && (1..150).contains(&s)).1, false);
        assert_eq!(torn(200, |s| s % 6 < 2 && (1..160).contains(&s)).1, true);
        // All of it.
        assert_eq!(torn(30, |_| true), (0, true));
    }

    /// A turn without its own AUDIO_END: `n` packets come `every` ms, then
    /// `talk.end` after `quiet` ms. `left` = the last turn's AUDIO_END, and
    /// after how many packets it came.
    fn torn_unended(n: u16, every: u64, quiet: u64, left: Option<(u16, u16)>) -> bool {
        let mut enc = etalk_codec::Encoder::new(RATE, 24_000, None).unwrap();
        let mut packet = [0u8; 400];
        let size = enc.encode(&tone(RATE, FRAME), &mut packet).unwrap();
        let mut mic = MicIn::new().unwrap();
        let mut now = Instant::now();
        mic.begin(now);
        for seq in 0..n {
            if let Some((frames, _)) = left.filter(|(_, at)| *at == seq) {
                mic.end(frames);
            }
            now += Duration::from_millis(every);
            mic.push_at(seq, &packet[..size], now);
        }
        mic.over(now + Duration::from_millis(quiet));
        mic.is_torn()
    }

    #[test]
    fn without_audio_end_the_time_tells() {
        assert!(!torn_unended(200, 20, 519, None));
        assert!(torn_unended(200, 20, 520, None));
        // Held back on the way, then all at once: the end may be missing.
        assert!(torn_unended(150, 0, 0, None));
        assert!(!torn_unended(200, 14, 0, None));
        assert!(torn_unended(200, 12, 0, None));
        // Held back shorter than that: the packets don't fill the turn.
        let mut mic = MicIn::new().unwrap();
        let (now, ms) = (Instant::now(), Duration::from_millis);
        mic.begin(now);
        for seq in 0..160u64 {
            // The last 30 of 190 are lost.
            mic.push_at(seq as u16, &[0xf8, 0xff, 0xfe], now + ms(if seq < 100 { seq * 20 } else { 3800 }));
        }
        mic.over(now + ms(3800));
        assert!(mic.is_torn());
        // Too short to tell, and whole.
        assert!(!torn_unended(60, 0, 0, None));
        // Nothing came at all.
        assert!(torn_unended(0, 20, 0, None));
    }

    #[test]
    fn the_last_turns_audio_end_counts_for_nothing() {
        for left in [(60, 0), (60, 3), (120, 0)] {
            assert!(torn_unended(100, 20, 2000, Some(left)), "{left:?}");
            assert!(!torn_unended(100, 20, 20, Some(left)), "{left:?}");
        }
        // Nor for a count that started over.
        let mut enc = etalk_codec::Encoder::new(RATE, 24_000, None).unwrap();
        let mut packet = [0u8; 400];
        let size = enc.encode(&tone(RATE, FRAME), &mut packet).unwrap();
        let mut mic = MicIn::new().unwrap();
        let now = Instant::now();
        mic.push_at(400, &packet[..size], now);
        mic.end(401);
        for seq in 0..10 {
            mic.push_at(seq, &packet[..size], now);
        }
        mic.over(now);
        assert!(!mic.is_torn());
    }

    /// Datagrams overtake each other, and `talk.start` overtakes them.
    #[test]
    fn late_packets_are_no_holes_of_their_own() {
        let mut enc = etalk_codec::Encoder::new(RATE, 24_000, None).unwrap();
        let mut packet = [0u8; 400];
        let n = enc.encode(&tone(RATE, FRAME), &mut packet).unwrap();
        let mut mic = MicIn::new().unwrap();
        let mut push = |seq| mic.push(seq, &packet[..n]).len() / FRAME;
        // Left over from the last turn, then this one's.
        assert_eq!(push(400), 1);
        assert_eq!((0..10).map(&mut push).sum::<usize>(), 10);
        assert_eq!([12, 10, 11, 12, 13].map(push), [3, 0, 0, 0, 1]);
        mic.end(14);
        assert!(!mic.is_torn());
        assert_eq!((mic.hole, mic.missing, mic.frames), (2, 2, 12));
    }

    /// "Speech": 300 ms bursts of a tone at `amp`, 200 ms pauses.
    fn bursts(amp: f32, secs: usize) -> Vec<i16> {
        (0..RATE as usize * secs)
            .map(|i| {
                let on = (i * 1000 / RATE as usize) % 500 < 300;
                if on {
                    ((i as f32 * 1000.0 * std::f32::consts::TAU / RATE as f32).sin() * amp) as i16
                } else {
                    0
                }
            })
            .collect()
    }

    fn speech_dbfs(pcm: &[i16]) -> f32 {
        let (mut ss, mut n) = (0f64, 0u64);
        for b in pcm.chunks(FRAME) {
            let s: f64 = b.iter().map(|&x| (x as f64).powi(2)).sum();
            if ((s / b.len() as f64).sqrt() as f32) > 32768.0 * db(ACTIVE_DBFS) {
                ss += s;
                n += b.len() as u64;
            }
        }
        20.0 * ((ss / n as f64).sqrt() as f32 / 32768.0).log10()
    }

    fn peak_dbfs(pcm: &[i16]) -> f32 {
        let p = pcm.iter().map(|&x| (x as i32).abs()).max().unwrap() as f32;
        20.0 * (p / 32768.0).log10()
    }

    fn level(pcm: &[i16], chunk: usize) -> Vec<i16> {
        let mut l = Leveler::new();
        let mut out = Vec::new();
        for c in pcm.chunks(chunk) {
            out.extend(l.push(c));
        }
        out.extend(l.flush());
        out
    }

    #[test]
    fn a_quiet_voice_is_brought_up_to_the_target() {
        let quiet = bursts(32768.0 * db(-27.0) * std::f32::consts::SQRT_2, 20);
        assert!((speech_dbfs(&quiet) - -27.0).abs() < 0.5);
        let out = level(&quiet, 480);
        assert_eq!(out.len(), quiet.len(), "nothing lost or added");
        let late = speech_dbfs(&out[out.len() / 2..]);
        assert!((late - TTS_TARGET_DBFS).abs() < 1.0, "{late} dBFS");
        assert!(peak_dbfs(&out) <= TTS_CEILING_DBFS + 0.01);
        // The pauses stay silent.
        assert!(out[RATE as usize * 400 / 1000..RATE as usize * 450 / 1000]
            .iter()
            .all(|&s| s == 0));
    }

    #[test]
    fn a_hot_voice_is_brought_down_and_never_clips() {
        let mut hot = bursts(32000.0, 12);
        hot[5000] = i16::MAX; // a spike
        let out = level(&hot, 4000);
        let late = speech_dbfs(&out[out.len() / 2..]);
        assert!((late - TTS_TARGET_DBFS).abs() < 1.0, "{late} dBFS");
        assert!(peak_dbfs(&out) <= TTS_CEILING_DBFS + 0.01);
    }

    #[test]
    fn peaks_over_the_ceiling_are_limited() {
        // Speech level on target, but with a crest factor that would clip.
        let mut v = bursts(32768.0 * db(TTS_TARGET_DBFS) * std::f32::consts::SQRT_2, 2);
        for i in (0..v.len()).step_by(1600) {
            if v[i] != 0 {
                v[i] = 32000;
            }
        }
        let out = level(&v, 320);
        assert!(peak_dbfs(&out) <= TTS_CEILING_DBFS + 0.01, "{} dBFS", peak_dbfs(&out));
    }

    /// #ARC-46: the gain comes down before the peak and goes back up without
    /// a step: a step is what sounds overdriven.
    #[test]
    fn the_limiter_moves_smoothly() {
        let ceiling = 32768.0 * db(TTS_CEILING_DBFS);
        let y: Vec<f32> = (0..3000).map(|i| if (1000..1005).contains(&i) { 60_000.0 } else { 9_000.0 }).collect();
        let mut l = Limiter::new();
        let mut out: Vec<f32> = y.iter().filter_map(|&y| l.push(y)).collect();
        out.extend(l.flush());
        assert_eq!(out.len(), y.len());
        assert!(out.iter().all(|&o| o <= ceiling));
        let gain: Vec<f32> = out.iter().zip(&y).map(|(o, y)| o / y).collect();
        assert!(gain.windows(2).all(|g| (g[0] - g[1]).abs() < 0.01));
        assert!(gain[1000 - 200..1000 + 200].iter().any(|&g| g < 0.4));
        assert!(gain[..800].iter().chain(&gain[1200..]).all(|&g| g == 1.0));
        assert!((l.least - ceiling / 60_000.0).abs() < 0.01);
    }

    /// #ARC-46: a quiet first word does not make the rest too loud.
    #[test]
    fn a_quiet_first_word_is_not_the_level() {
        let word = |dbfs: f32, secs| bursts(32768.0 * db(dbfs) * std::f32::consts::SQRT_2, secs);
        let mut v = word(-35.0, 1);
        v.extend(word(-21.0, 2));
        let out = level(&v, 480);
        let next = speech_dbfs(&out[RATE as usize..RATE as usize * 3 / 2]);
        assert!(next < TTS_TARGET_DBFS + 4.0, "{next} dBFS");
    }

    #[test]
    fn a_reply_shorter_than_the_prime_still_plays() {
        let mut out = TtsOut::new(0x80).unwrap();
        out.push(&tone(24_000, 2_400), 24_000); // 100 ms
        assert!(out.has_audio());
        out.end();
        let sent = out.due(Instant::now());
        assert_eq!(sent.iter().filter(|m| matches!(m, Sealed::Audio { .. })).count(), 5);
        assert!(out.done());
    }

    #[test]
    fn it_runs_dry_when_the_arc_has_played_it_all_and_nothing_follows_the_end() {
        let mut out = TtsOut::new(0x80).unwrap();
        let (t0, margin) = (Instant::now(), Duration::from_millis(500));
        out.push(&tone(16_000, 5 * 16_000), 16_000);
        out.due(t0);
        assert!(!out.runs_dry(t0 + Duration::from_secs(9), margin), "2 s are still here");
        out.due(t0 + Duration::from_secs(2));
        assert!(!out.runs_dry(t0 + Duration::from_secs(4), margin));
        assert!(out.runs_dry(t0 + Duration::from_millis(4_500), margin));
        out.end();
        out.push(&tone(16_000, 16_000), 16_000);
        let last = out.due(t0 + Duration::from_secs(20));
        assert!(matches!(last[..], [Sealed::Audio { .. }, Sealed::AudioEnd { frames: 250, .. }]), "{last:?}");
    }

    #[test]
    fn tts_reaches_the_arc_at_the_target_level() {
        let quiet = bursts(32768.0 * db(-24.0) * std::f32::consts::SQRT_2, 3);
        let mut out = TtsOut::new(0x80).unwrap();
        for c in quiet.chunks(1920) {
            out.push(c, RATE);
        }
        out.end();
        let mut mic = MicIn::new().unwrap();
        let mut pcm = Vec::new();
        for m in out.due(Instant::now() + Duration::from_secs(10)) {
            if let Sealed::Audio { seq, opus, .. } = m {
                pcm.extend(mic.push(seq, &opus));
            }
        }
        // Through Opus: on target within a dB, the peak within a dB of the ceiling.
        assert!(
            (speech_dbfs(&pcm) - TTS_TARGET_DBFS).abs() < 1.0,
            "{} dBFS",
            speech_dbfs(&pcm)
        );
        assert!(peak_dbfs(&pcm) <= TTS_CEILING_DBFS + 1.0, "{} dBFS", peak_dbfs(&pcm));
    }

    #[test]
    fn rumble_the_speaker_cannot_play_is_cut() {
        let tone_at = |hz: f32| -> Vec<i16> {
            (0..RATE as usize)
                .map(|i| ((i as f32 * hz * std::f32::consts::TAU / RATE as f32).sin() * 8000.0) as i16)
                .collect()
        };
        let mut hp = Biquad::highpass(TTS_HIGHPASS_HZ, RATE as f32);
        let low: Vec<i16> = tone_at(100.0).iter().map(|&s| hp.run(s as f32) as i16).collect();
        let mut hp = Biquad::highpass(TTS_HIGHPASS_HZ, RATE as f32);
        let mid: Vec<i16> = tone_at(1000.0).iter().map(|&s| hp.run(s as f32) as i16).collect();
        let tail = RATE as usize / 2..;
        assert!(peak_dbfs(&low[tail.clone()]) < peak_dbfs(&mid[tail.clone()]) - 18.0);
        assert!(peak_dbfs(&mid[tail]) > 20.0 * (8000.0f32 / 32768.0).log10() - 1.0);
    }

    #[test]
    fn resample_lengths() {
        assert_eq!(resample(&[0; 480], 24_000, 16_000).len(), 320);
        assert_eq!(resample(&[7; 10], 16_000, 16_000), vec![7; 10]);
    }

    /// Through one stream's resampler in pieces of `sizes`, over and over.
    fn in_pieces(pcm: &[i16], rate: u32, sizes: &[usize]) -> Vec<i16> {
        let (mut r, mut out, mut at) = (None, Vec::new(), 0);
        for &n in sizes.iter().cycle() {
            if at == pcm.len() {
                break;
            }
            let to = (at + n).min(pcm.len());
            out.extend(to_rate(&mut r, &pcm[at..to], rate));
            at = to;
        }
        out.extend(r.unwrap().flush());
        out
    }

    const AMP: f64 = 16_000.0;

    /// `secs` of a tone at [`AMP`].
    fn sine(hz: f64, rate: u32, secs: f64) -> Vec<i16> {
        (0..(rate as f64 * secs).round() as usize)
            .map(|i| ((i as f64 * hz * std::f64::consts::TAU / rate as f64).sin() * AMP).round() as i16)
            .collect()
    }

    /// The tone at `hz` in 16 kHz PCM, and all the rest of it together, both
    /// in dB against a tone at [`AMP`]. The ends are left out.
    fn tone_and_rest(pcm: &[i16], hz: f64) -> (f64, f64) {
        let pcm = &pcm[800..pcm.len() - 800];
        let n = pcm.len() as f64;
        let wave = |i: usize| (i as f64 * hz * std::f64::consts::TAU / RATE as f64).sin_cos();
        let (mut a, mut b) = (0.0, 0.0);
        for (i, &x) in pcm.iter().enumerate() {
            let (sin, cos) = wave(i);
            a += x as f64 * sin * 2.0 / n;
            b += x as f64 * cos * 2.0 / n;
        }
        let rest: f64 = pcm
            .iter()
            .enumerate()
            .map(|(i, &x)| {
                let (sin, cos) = wave(i);
                (x as f64 - a * sin - b * cos).powi(2)
            })
            .sum();
        let db = |amp: f64| 20.0 * (amp / AMP).max(1e-9).log10();
        (db(a.hypot(b)), db((rest / n * 2.0).sqrt()))
    }

    #[test]
    fn the_pieces_a_voice_comes_in_make_no_difference() {
        for rate in [8_000, 22_050, 24_000, 44_100, 48_000] {
            let pcm = sine(1_000.0, rate, 1.0);
            let whole = resample(&pcm, rate, RATE);
            assert_eq!(whole.len(), RATE as usize, "{rate}");
            assert!(in_pieces(&pcm, rate, &[256]) == whole, "{rate}");
            assert!(in_pieces(&pcm, rate, &[1, 7, 333, 2, 1_021, 64, 3]) == whole, "{rate}");
        }
        let pcm = sine(1_000.0, RATE, 1.0);
        assert!(in_pieces(&pcm, RATE, &[256, 1, 77]) == pcm, "16 kHz is left alone");
    }

    #[test]
    fn a_tone_stays_one_tone_at_its_level() {
        for rate in [22_050, 24_000] {
            for hz in [300.0, 1_000.0, 3_000.0, 5_000.0, 7_000.0] {
                let out = in_pieces(&sine(hz, rate, 1.1), rate, &[256]);
                let (tone, rest) = tone_and_rest(&out, hz);
                println!("{rate} Hz, {hz} Hz: tone {tone:.2} dB, false {rest:.1} dB");
                assert!(tone.abs() < 0.05, "{rate} Hz, {hz} Hz: level {tone:.2} dB");
                assert!(rest < -70.0, "{rate} Hz, {hz} Hz: false tones {rest:.1} dB");
            }
        }
    }

    #[test]
    fn a_tone_the_arc_cannot_play_does_not_come_back_as_another() {
        for rate in [22_050, 24_000, 48_000] {
            for hz in [8_010.0, 8_100.0, 8_500.0, 9_000.0, 10_000.0, 11_000.0] {
                let out = in_pieces(&sine(hz, rate, 1.1), rate, &[256]);
                let (tone, rest) = tone_and_rest(&out, RATE as f64 - hz);
                println!("{rate} Hz, {hz} Hz: {tone:.1} dB, rest {rest:.1} dB");
                assert!(tone.max(rest) < -70.0, "{rate} Hz, {hz} Hz: {tone:.1}, {rest:.1} dB");
            }
        }
    }

    #[test]
    fn a_full_scale_square_does_not_wrap() {
        let pcm: Vec<i16> = (0..22_050).map(|i| if i / 50 % 2 == 0 { i16::MAX } else { i16::MIN }).collect();
        let out = resample(&pcm, 22_050, RATE);
        // The middle of each half wave.
        for i in 0..440 {
            let at = ((i * 50 + 25) as f64 * RATE as f64 / 22_050.0) as usize;
            assert_eq!(out[at] > 0, i % 2 == 0, "half wave {i}");
        }
    }

    #[test]
    fn a_reply_lasts_as_long_as_the_voice_spoke() {
        let pcm = sine(440.0, 22_050, 12.37);
        let mut out = TtsOut::new(0x80).unwrap();
        let mut mic = MicOut::new(1).unwrap();
        let mut sent = Vec::new();
        for c in pcm.chunks(256) {
            out.push(c, 22_050);
            sent.extend(mic.push(c, 22_050));
        }
        out.end();
        sent.extend(mic.end());
        // 618.5 packets.
        assert_eq!(out.queue.back(), Some(&Sealed::AudioEnd { stream: 0x80, frames: 619 }));
        assert_eq!(sent.last(), Some(&Sealed::AudioEnd { stream: 1, frames: 619 }));
        // And a take is the same packets as in one go.
        let mut mic = MicOut::new(1).unwrap();
        let mut whole = mic.push(&pcm, 22_050);
        whole.extend(mic.end());
        assert!(sent == whole);
    }

    #[test]
    fn a_voice_that_changes_its_rate_loses_nothing() {
        let mut out = TtsOut::new(0x80).unwrap();
        out.push(&[], 22_050);
        assert!(!out.has_audio());
        out.push(&[0; 10], 22_050);
        assert!(out.has_audio(), "even while the filter holds it all");
        out.push(&[0; 22_040], 22_050);
        out.push(&[0; 24_000], 24_000);
        out.end();
        let last = out.due(Instant::now()).pop(); // all within the lead
        assert_eq!(last, Some(Sealed::AudioEnd { stream: 0x80, frames: 100 }));
    }
}
