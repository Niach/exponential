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
/// The first TTS stream id.
pub const TTS_STREAM_BASE: u8 = 0x80;

/// The mic of one turn: Opus packets in, 16 kHz PCM out.
pub struct MicIn {
    uplink: etalk_codec::Uplink,
    /// The last `seq` seen, for gap concealment.
    last: Option<u16>,
    pub frames: u32,
}

impl MicIn {
    pub fn new() -> Result<Self, String> {
        Ok(MicIn {
            uplink: etalk_codec::Uplink::new(RATE)?,
            last: None,
            frames: 0,
        })
    }

    /// One AUDIO packet; returns its PCM (with silence for a longer gap
    /// than the codec conceals, so the recognizer keeps the timing).
    pub fn push(&mut self, seq: u16, packet: &[u8]) -> Vec<i16> {
        let mut out = Vec::new();
        if let Some(last) = self.last {
            let gap = seq.wrapping_sub(last).wrapping_sub(1);
            // One lost packet the codec conceals itself (`Uplink`); more
            // are silence (capped: a wild seq is not 20 minutes of it).
            if (2..=50).contains(&gap) {
                out.resize(gap as usize * FRAME, 0);
            }
        }
        self.last = Some(seq);
        self.frames += 1;
        out.extend(self.uplink.push(seq, packet));
        out
    }
}

/// Linear resampling of mono PCM (the voice speaks at 24 kHz).
pub fn resample(pcm: &[i16], from: u32, to: u32) -> Vec<i16> {
    if from == to || pcm.is_empty() {
        return pcm.to_vec();
    }
    let n = (pcm.len() as u64 * to as u64 / from as u64) as usize;
    (0..n)
        .map(|i| {
            let pos = i as f64 * from as f64 / to as f64;
            let at = pos.floor() as usize;
            let frac = pos - at as f64;
            let a = pcm[at.min(pcm.len() - 1)] as f64;
            let b = pcm[(at + 1).min(pcm.len() - 1)] as f64;
            (a + (b - a) * frac).round() as i16
        })
        .collect()
}

/// The level a spoken reply is brought to: RMS of its speech (the 20 ms
/// blocks above [`ACTIVE_DBFS`]), dBFS. Unadjusted, a reply plays at about
/// −24.5 dBFS RMS (−21 over speech): too quiet on the ARC's speaker.
pub const TTS_TARGET_DBFS: f32 = -14.0;
/// The ceiling no sample goes over after the gain, dBFS (−1.5 dBFS of sample
/// peak keeps the 16 kHz signal's true peak near −1 dBTP).
pub const TTS_CEILING_DBFS: f32 = -1.5;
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

/// Loudness of one TTS utterance, streaming: its speech is measured
/// (cumulatively, from [`LEVEL_PRIME`] held back at the start) and brought to
/// [`TTS_TARGET_DBFS`]; a limiter (instant attack, ~50 ms release) keeps every
/// sample under [`TTS_CEILING_DBFS`].
pub struct Leveler {
    hp: Biquad,
    held: Vec<f32>,
    primed: bool,
    /// Sum of squares and count of the speech samples measured so far.
    sum: f64,
    n: u64,
    /// Smoothed gain (linear) and the limiter's gain.
    gain: f32,
    limit: f32,
    block: Vec<f32>,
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
            sum: 0.0,
            n: 0,
            gain: 1.0,
            limit: 1.0,
            block: Vec::new(),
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
        self.drain()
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
                out.push(self.limited(x * g));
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
        if self.n == 0 {
            return self.gain;
        }
        let rms = (self.sum / self.n as f64).sqrt() as f32;
        (32768.0 * db(TTS_TARGET_DBFS) / rms).clamp(db(MIN_GAIN_DB), db(MAX_GAIN_DB))
    }

    fn limited(&mut self, y: f32) -> i16 {
        const RELEASE: f32 = 1.0 / (0.050 * RATE as f32);
        let ceiling = 32768.0 * db(TTS_CEILING_DBFS);
        self.limit += (1.0 - self.limit) * RELEASE;
        if y.abs() * self.limit > ceiling {
            self.limit = ceiling / y.abs();
        }
        (y * self.limit).round().clamp(-32768.0, 32767.0) as i16
    }
}

/// One TTS utterance toward the ARC: PCM in (any rate), levelled
/// ([`Leveler`]), sealed AUDIO messages out at a real-time pace.
pub struct TtsOut {
    stream: u8,
    encoder: etalk_codec::Encoder,
    level: Leveler,
    pending: Vec<i16>,
    /// Encoded, not yet sent.
    queue: VecDeque<Sealed>,
    seq: u16,
    started: Option<Instant>,
    /// Audio handed out so far.
    sent: Duration,
    ended: bool,
}

impl TtsOut {
    pub fn new(stream: u8) -> Result<Self, String> {
        Ok(TtsOut {
            stream,
            encoder: etalk_codec::Encoder::new(RATE, TTS_BITRATE, None)?,
            level: Leveler::new(),
            pending: Vec::new(),
            queue: VecDeque::new(),
            seq: 0,
            started: None,
            sent: Duration::ZERO,
            ended: false,
        })
    }

    pub fn stream(&self) -> u8 {
        self.stream
    }

    /// Speech audio at `rate`.
    pub fn push(&mut self, pcm: &[i16], rate: u32) {
        let levelled = self.level.push(&resample(pcm, rate, RATE));
        self.pending.extend(levelled);
        self.frame_out();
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
        let tail = self.level.flush();
        self.pending.extend(tail);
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
        let started = *self.started.get_or_insert(now);
        let budget = now.saturating_duration_since(started) + TTS_LEAD;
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
        out
    }

    /// Some speech came in (a voice that produced nothing ends without audio).
    pub fn has_audio(&self) -> bool {
        self.seq > 0 || !self.pending.is_empty() || !self.level.held.is_empty()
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
    pending: Vec<i16>,
    seq: u16,
}

impl MicOut {
    pub fn new(stream: u8) -> Result<Self, String> {
        Ok(MicOut {
            stream,
            encoder: etalk_codec::Encoder::new(RATE, MIC_BITRATE, None)?,
            pending: Vec::new(),
            seq: 0,
        })
    }

    /// Mic audio at `rate`; the whole 20 ms packets it makes.
    pub fn push(&mut self, pcm: &[i16], rate: u32) -> Vec<Sealed> {
        self.pending.extend(resample(pcm, rate, RATE));
        let mut out = Vec::new();
        while self.pending.len() >= FRAME {
            let frame: Vec<i16> = self.pending.drain(..FRAME).collect();
            out.extend(self.encode(&frame));
        }
        out
    }

    /// The tail (padded) and AUDIO_END.
    pub fn end(&mut self) -> Vec<Sealed> {
        let mut out = Vec::new();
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
        let rest = out.due(t0 + Duration::from_secs(20));
        assert_eq!(
            rest.last(),
            Some(&Sealed::AudioEnd {
                stream: 0x80,
                frames: 500
            })
        );
        assert!(out.done());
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
        // The real watch's level: about −21 dBFS over speech.
        let quiet = bursts(32768.0 * db(-21.0) * std::f32::consts::SQRT_2, 4);
        assert!((speech_dbfs(&quiet) - -21.0).abs() < 0.5);
        let out = level(&quiet, 480);
        assert_eq!(out.len(), quiet.len(), "nothing lost or added");
        assert!(
            (speech_dbfs(&out) - TTS_TARGET_DBFS).abs() < 0.7,
            "{} dBFS",
            speech_dbfs(&out)
        );
        assert!(peak_dbfs(&out) <= TTS_CEILING_DBFS + 0.01);
        // The pauses stay silent.
        assert!(out[RATE as usize * 400 / 1000..RATE as usize * 450 / 1000]
            .iter()
            .all(|&s| s == 0));
    }

    #[test]
    fn a_hot_voice_is_brought_down_and_never_clips() {
        let mut hot = bursts(32000.0, 3);
        hot[5000] = i16::MAX; // a spike
        let out = level(&hot, 4000);
        assert!(
            (speech_dbfs(&out) - TTS_TARGET_DBFS).abs() < 0.7,
            "{} dBFS",
            speech_dbfs(&out)
        );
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
}
