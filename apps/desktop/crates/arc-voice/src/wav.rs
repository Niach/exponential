//! The WAV a voice keeps as its reference clip: RIFF PCM 16-bit (or 32-bit
//! float), any rate, mono or stereo (mixed down). Enough to check an
//! imported clip and to write the cross-language check's output.

/// A decoded clip: mono samples in [-1, 1] at `rate` Hz.
#[derive(Debug, Clone, PartialEq)]
pub struct Clip {
    pub rate: u32,
    pub samples: Vec<f32>,
}

impl Clip {
    pub fn seconds(&self) -> f32 {
        if self.rate == 0 {
            0.0
        } else {
            self.samples.len() as f32 / self.rate as f32
        }
    }
}

fn u16_at(b: &[u8], i: usize) -> Option<u16> {
    Some(u16::from_le_bytes(b.get(i..i + 2)?.try_into().ok()?))
}

fn u32_at(b: &[u8], i: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(i..i + 4)?.try_into().ok()?))
}

/// Decode a WAV file's bytes.
pub fn decode(bytes: &[u8]) -> Result<Clip, String> {
    if bytes.len() < 12 || &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
        return Err("not a WAV file".into());
    }
    let mut at = 12;
    let mut fmt: Option<(u16, u16, u32, u16)> = None;
    while at + 8 <= bytes.len() {
        let id = &bytes[at..at + 4];
        let len = u32_at(bytes, at + 4).ok_or("truncated chunk")? as usize;
        let body = at + 8;
        let end = body.checked_add(len).ok_or("bad chunk length")?.min(bytes.len());
        if id == b"fmt " {
            let format = u16_at(bytes, body).ok_or("truncated fmt")?;
            let channels = u16_at(bytes, body + 2).ok_or("truncated fmt")?;
            let rate = u32_at(bytes, body + 4).ok_or("truncated fmt")?;
            let bits = u16_at(bytes, body + 14).ok_or("truncated fmt")?;
            // WAVE_FORMAT_EXTENSIBLE: the sub-format's first two bytes.
            let format = if format == 0xFFFE {
                u16_at(bytes, body + 24).ok_or("truncated fmt")?
            } else {
                format
            };
            fmt = Some((format, channels, rate, bits));
        } else if id == b"data" {
            let (format, channels, rate, bits) = fmt.ok_or("data before fmt")?;
            if channels == 0 || rate == 0 {
                return Err("no channels or no rate".into());
            }
            let data = &bytes[body..end];
            let frames: Vec<f32> = match (format, bits) {
                (1, 16) => data
                    .chunks_exact(2)
                    .map(|c| i16::from_le_bytes([c[0], c[1]]) as f32 / 32768.0)
                    .collect(),
                (3, 32) => data
                    .chunks_exact(4)
                    .map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]]))
                    .collect(),
                _ => return Err(format!("unsupported WAV encoding (format {format}, {bits} bit)")),
            };
            let channels = channels as usize;
            let samples = frames
                .chunks_exact(channels)
                .map(|f| f.iter().sum::<f32>() / channels as f32)
                .collect();
            return Ok(Clip { rate, samples });
        }
        at = body + len + (len & 1);
    }
    Err("no audio data".into())
}

/// Encode mono `samples` at `rate` as 16-bit PCM WAV.
pub fn encode(rate: u32, samples: &[f32]) -> Vec<u8> {
    let data_len = (samples.len() * 2) as u32;
    let mut out = Vec::with_capacity(44 + data_len as usize);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data_len).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&rate.to_le_bytes());
    out.extend_from_slice(&(rate * 2).to_le_bytes());
    out.extend_from_slice(&2u16.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_len.to_le_bytes());
    for s in samples {
        out.extend_from_slice(&((s.clamp(-1.0, 1.0) * 32767.0).round() as i16).to_le_bytes());
    }
    out
}

/// Resample by linear interpolation after a windowed-sinc low-pass at the
/// lower Nyquist (good enough for a recognizer and a pitch estimate).
pub fn resample(samples: &[f32], from: u32, to: u32) -> Vec<f32> {
    if from == to || samples.is_empty() {
        return samples.to_vec();
    }
    let filtered = if to < from {
        let cutoff = 0.5 * to as f32 / from as f32 * 0.9;
        const HALF: isize = 16;
        let taps: Vec<f32> = (-HALF..=HALF)
            .map(|n| {
                let x = n as f32;
                let sinc = if n == 0 {
                    2.0 * cutoff
                } else {
                    (2.0 * std::f32::consts::PI * cutoff * x).sin() / (std::f32::consts::PI * x)
                };
                let w = 0.5 + 0.5 * (std::f32::consts::PI * x / (HALF as f32 + 1.0)).cos();
                sinc * w
            })
            .collect();
        (0..samples.len() as isize)
            .map(|i| {
                taps.iter()
                    .enumerate()
                    .map(|(k, t)| {
                        let j = i + k as isize - HALF;
                        if j < 0 || j >= samples.len() as isize {
                            0.0
                        } else {
                            samples[j as usize] * t
                        }
                    })
                    .sum()
            })
            .collect()
    } else {
        samples.to_vec()
    };
    let step = from as f64 / to as f64;
    let n = ((samples.len() as f64) / step).floor() as usize;
    (0..n)
        .map(|i| {
            let x = i as f64 * step;
            let j = x.floor() as usize;
            let f = (x - j as f64) as f32;
            let a = filtered[j];
            let b = *filtered.get(j + 1).unwrap_or(&a);
            a + (b - a) * f
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip() {
        let samples: Vec<f32> = (0..2400).map(|i| (i as f32 * 0.05).sin() * 0.5).collect();
        let clip = decode(&encode(24_000, &samples)).unwrap();
        assert_eq!(clip.rate, 24_000);
        assert_eq!(clip.samples.len(), samples.len());
        assert!(clip.samples.iter().zip(&samples).all(|(a, b)| (a - b).abs() < 1e-4));
        assert!((clip.seconds() - 0.1).abs() < 1e-6);
    }

    #[test]
    fn rejects_other_files() {
        assert!(decode(b"ID3\x03 not a wav").is_err());
        assert!(decode(b"RIFF\0\0\0\0WAVE").is_err());
    }

    #[test]
    fn resample_keeps_duration() {
        let samples = vec![0.25; 24_000];
        let out = resample(&samples, 24_000, 16_000);
        assert_eq!(out.len(), 16_000);
        assert!((out[8000] - 0.25).abs() < 0.01);
    }
}
