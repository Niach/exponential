//! The voice wizard's endpoint side (#ARC-20): the lines to read, the check
//! of each take, and the reference clip made from the takes. The ARC (or the
//! app) shows the lines and records them; the endpoint keeps the takes in
//! memory only, so a cancelled wizard leaves nothing behind.

use crate::lang::Lang;
use crate::wav;

/// The takes' rate: the ARC's mic (Opus 16 kHz mono, #ARC-12).
pub const RATE: u32 = 16_000;

/// Six short lines per language, read one by one. Plain everyday words with
/// most of each language's sounds (ä ö ü ß ch, th w r…).
pub fn lines(lang: Lang) -> &'static [&'static str] {
    match lang {
        Lang::En => &[
            "Hi, it's me. I'm reading a few lines so you can sound like me.",
            "The quick brown fox jumps over the lazy dog by the river.",
            "Could you check whether the build passed and tell me what changed?",
            "I like fresh bread, warm coffee and a quiet Sunday morning.",
            "Let's meet on Thursday at half past three, if that works for you.",
            "Thanks a lot, that sounds great. See you soon!",
        ],
        Lang::De => &[
            "Hallo, ich bin's. Ich lese ein paar Sätze vor, damit du wie ich klingst.",
            "Zwölf Boxkämpfer jagen Viktor quer über den großen Sylter Deich.",
            "Kannst du nachsehen, ob der Build durch ist, und mir sagen, was neu ist?",
            "Ich mag frisches Brot, warmen Kaffee und einen ruhigen Sonntagmorgen.",
            "Lass uns am Donnerstag um halb vier treffen, wenn es dir passt.",
            "Vielen Dank, das klingt super. Bis bald!",
        ],
    }
}

/// Why a take won't do (`voice.take` `reason`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reject {
    /// Nothing but silence.
    Empty,
    /// Speech, but too faint.
    Quiet,
    /// Clipped.
    Loud,
    Short,
    Long,
}

impl Reject {
    pub fn code(self) -> &'static str {
        match self {
            Reject::Empty => "empty",
            Reject::Quiet => "quiet",
            Reject::Loud => "loud",
            Reject::Short => "short",
            Reject::Long => "long",
        }
    }
}

const MIN_TAKE_S: f32 = 1.0;
const MAX_TAKE_S: f32 = 15.0;
/// The reference clip's length (Qwen3-TTS clones best from 5–20 s).
const MAX_CLIP_S: f32 = 20.0;
const GAP_S: f32 = 0.3;
const PAD_S: f32 = 0.15;

fn frame_rms(pcm: &[i16]) -> Vec<f32> {
    pcm.chunks(320)
        .map(|f| (f.iter().map(|s| (*s as f32 / 32768.0).powi(2)).sum::<f32>() / f.len() as f32).sqrt())
        .collect()
}

/// Checks one take (16 kHz mono).
pub fn check(pcm: &[i16]) -> Result<(), Reject> {
    let peak = pcm.iter().map(|s| (*s as i32).abs()).max().unwrap_or(0) as f32 / 32768.0;
    let voiced = frame_rms(pcm).iter().filter(|r| **r > 0.01).count();
    let speech_s = voiced as f32 * 0.02;
    if peak < 0.01 || voiced == 0 {
        return Err(Reject::Empty);
    }
    let clipped = pcm.iter().filter(|s| s.unsigned_abs() >= 32_000).count();
    if clipped * 200 > pcm.len() {
        return Err(Reject::Loud);
    }
    if peak < 0.06 {
        return Err(Reject::Quiet);
    }
    let seconds = pcm.len() as f32 / RATE as f32;
    if speech_s < MIN_TAKE_S * 0.5 || seconds < MIN_TAKE_S {
        return Err(Reject::Short);
    }
    if seconds > MAX_TAKE_S {
        return Err(Reject::Long);
    }
    Ok(())
}

/// The take without its leading and trailing silence (a little kept).
fn trim(pcm: &[i16]) -> &[i16] {
    let rms = frame_rms(pcm);
    let (Some(first), Some(last)) = (rms.iter().position(|r| *r > 0.01), rms.iter().rposition(|r| *r > 0.01)) else {
        return &pcm[..0];
    };
    let pad = (PAD_S * RATE as f32) as usize;
    let start = (first * 320).saturating_sub(pad);
    let end = ((last + 1) * 320 + pad).min(pcm.len());
    &pcm[start..end]
}

/// The reference clip (WAV) and its exact words from the good takes, in
/// line order, up to [`MAX_CLIP_S`]; `None` when fewer than three lines
/// are good.
pub fn assemble(lines: &[&str], takes: &[Option<Vec<i16>>]) -> Option<(Vec<u8>, String)> {
    let gap = vec![0f32; (GAP_S * RATE as f32) as usize];
    let mut pcm: Vec<f32> = Vec::new();
    let mut words: Vec<&str> = Vec::new();
    for (line, take) in lines.iter().zip(takes) {
        let Some(take) = take.as_deref().filter(|t| check(t).is_ok()) else {
            continue;
        };
        let t = trim(take);
        let extra = t.len() + if pcm.is_empty() { 0 } else { gap.len() };
        if (pcm.len() + extra) as f32 / RATE as f32 > MAX_CLIP_S && words.len() >= 3 {
            break;
        }
        if !pcm.is_empty() {
            pcm.extend_from_slice(&gap);
        }
        pcm.extend(t.iter().map(|s| *s as f32 / 32768.0));
        words.push(line);
    }
    if words.len() < 3 {
        return None;
    }
    // Level the clip to a calm -3 dBFS peak.
    let peak = pcm.iter().fold(0f32, |m, s| m.max(s.abs()));
    if peak > 0.0 {
        let g = 0.7 / peak;
        pcm.iter_mut().for_each(|s| *s *= g);
    }
    Some((wav::encode(RATE, &pcm), words.join(" ")))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::lang::detect;

    /// A synthetic "spoken" take: a buzzy tone with syllable-like bursts.
    pub fn take(seconds: f32, level: f32) -> Vec<i16> {
        let n = (seconds * RATE as f32) as usize;
        (0..n)
            .map(|i| {
                let t = i as f32 / RATE as f32;
                let env = if t < 0.3 || t > seconds - 0.3 {
                    0.0
                } else {
                    (t * 4.0 * std::f32::consts::PI).sin().abs()
                };
                (level * env * (2.0 * std::f32::consts::PI * 150.0 * t).sin() * 32767.0) as i16
            })
            .collect()
    }

    #[test]
    fn lines_are_short_and_in_their_language() {
        for lang in Lang::ALL {
            assert_eq!(lines(lang).len(), 6);
            for l in lines(lang) {
                assert!(l.len() <= 120, "{l}");
                assert_eq!(detect(l).lang, Some(lang), "{l}");
            }
        }
    }

    #[test]
    fn takes_are_checked() {
        assert_eq!(check(&take(3.0, 0.5)), Ok(()));
        assert_eq!(check(&vec![0; 32_000]), Err(Reject::Empty));
        assert_eq!(check(&take(3.0, 0.03)), Err(Reject::Quiet));
        assert_eq!(check(&take(0.8, 0.5)), Err(Reject::Short));
        assert_eq!(check(&take(16.0, 0.5)), Err(Reject::Long));
        let loud: Vec<i16> = take(3.0, 3.0).iter().map(|s| s.saturating_mul(1)).collect();
        assert_eq!(check(&loud), Err(Reject::Loud));
    }

    #[test]
    fn assembles_good_takes_in_order() {
        let l = lines(Lang::En);
        let mut takes: Vec<Option<Vec<i16>>> = vec![Some(take(3.0, 0.5)); 6];
        takes[1] = Some(take(3.0, 0.02)); // too quiet: skipped
        let (wav_bytes, text) = assemble(l, &takes).unwrap();
        let clip = wav::decode(&wav_bytes).unwrap();
        assert!(clip.seconds() <= MAX_CLIP_S + 0.01, "{}", clip.seconds());
        assert!(text.starts_with(l[0]));
        assert!(!text.contains(l[1]));
        assert!(crate::store::check_clip(&wav_bytes).is_ok());
        // Fewer than three good takes: no voice.
        assert!(assemble(l, &[Some(take(3.0, 0.5)), None, Some(take(3.0, 0.5))]).is_none());
    }
}
