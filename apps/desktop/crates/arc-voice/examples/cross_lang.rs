//! #ARC-19's first check: does ONE cloned voice speak both languages?
//!
//! Two synthetic voices only (never a person's):
//! - `synth-de`: etalk's built-in German clip (Qwen3-TTS CustomVoice output,
//!   see etalk-engine's `assets/README.md`), a German reference;
//! - `synth-en-hi`: etalk's built-in English clip played 1.19× faster
//!   (about three semitones up, another timbre), an English reference.
//!
//! Each voice speaks two English and two German lines through the pinned
//! Qwen3-TTS 0.6B Base (zero-shot), exactly as etalk's worker does
//! (`StreamingTts::set_voice(ref, text, target)`, streamed synthesis). The
//! automatic check is a speech-to-text round trip with the pinned Parakeet
//! v3: word error rate per line, and the detector (`arc_voice::detect`) on
//! the transcript must name the target language. A pitch estimate (median
//! F0) per clip tells whether a voice keeps its own pitch in the other
//! language. Voice identity beyond that is judged by ear.
//!
//! ```sh
//! cargo run -p arc-voice --features engine --release --example cross_lang -- \
//!   --talk ~/.local/share/exponential/talk --out /tmp/cross-lang
//! ```
//! `--talk` = a dir with `crispasr-0.8.55/` (`-vulkan` on AMD/Intel Linux), `models/` and `voices/`
//! (`builtin-de.wav`, `builtin-en.wav`), i.e. etalk's own data dir.

use std::path::{Path, PathBuf};
use std::time::Instant;

use arc_voice::{detect, wav, Lang};
use etalk_crispasr::{models, Device, Runtime};

const BUILTIN_DE: &str = "Guten Morgen. Ich habe mir die Änderungen angesehen, und die Tests laufen jetzt sauber durch. Sag mir einfach, was du als Nächstes brauchst.";
const BUILTIN_EN: &str = "Good morning. I've looked through the changes, and the tests are passing cleanly now. Just tell me what you need next.";

const LINES: &[(Lang, &str)] = &[
    (Lang::En, "Good afternoon. The build finished and all the tests passed."),
    (
        Lang::En,
        "I moved the meeting to Thursday afternoon and sent everyone a short note.",
    ),
    (Lang::De, "Guten Abend. Der Build ist fertig und alle Tests sind grün."),
    (
        Lang::De,
        "Ich habe das Treffen auf Donnerstag verschoben und allen kurz Bescheid gegeben.",
    ),
];

/// The pass mark per line: word error rate of the round trip.
const MAX_WER: f32 = 0.25;

fn arg(args: &[String], name: &str) -> Option<String> {
    args.iter()
        .position(|a| a == name)
        .and_then(|i| args.get(i + 1).cloned())
}

fn words(text: &str) -> Vec<String> {
    text.to_lowercase()
        .split(|c: char| !(c.is_alphanumeric() || c == '\''))
        .filter(|w| !w.is_empty())
        .map(str::to_string)
        .collect()
}

fn wer(want: &str, got: &str) -> f32 {
    let (a, b) = (words(want), words(got));
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for i in 1..=a.len() {
        let mut prev = row[0];
        row[0] = i;
        for j in 1..=b.len() {
            let cur = row[j];
            row[j] = (row[j] + 1)
                .min(row[j - 1] + 1)
                .min(prev + usize::from(a[i - 1] != b[j - 1]));
            prev = cur;
        }
    }
    row[b.len()] as f32 / a.len().max(1) as f32
}

/// Median F0 (Hz) of the voiced 40 ms frames of 16 kHz `pcm`
/// (autocorrelation, 70–400 Hz).
fn median_f0(pcm: &[f32]) -> Option<f32> {
    const RATE: usize = 16_000;
    const FRAME: usize = 640;
    let (lo, hi) = (RATE / 400, RATE / 70);
    let mut f0s = Vec::new();
    for frame in pcm.chunks_exact(FRAME / 2).collect::<Vec<_>>().windows(2) {
        let x: Vec<f32> = frame.concat();
        let energy: f32 = x.iter().map(|v| v * v).sum();
        if energy / (x.len() as f32) < 1e-4 {
            continue;
        }
        let (mut best, mut lag) = (0.0f32, 0);
        for l in lo..=hi.min(x.len() - 1) {
            let r: f32 = x[..x.len() - l].iter().zip(&x[l..]).map(|(a, b)| a * b).sum();
            if r > best {
                best = r;
                lag = l;
            }
        }
        if lag > 0 && best / energy > 0.45 {
            f0s.push(RATE as f32 / lag as f32);
        }
    }
    if f0s.is_empty() {
        return None;
    }
    f0s.sort_by(|a, b| a.total_cmp(b));
    Some(f0s[f0s.len() / 2])
}

struct Voice {
    id: &'static str,
    lang: Lang,
    wav: PathBuf,
    text: &'static str,
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let home = std::env::var("HOME").unwrap_or_default();
    let talk = PathBuf::from(arg(&args, "--talk").unwrap_or(format!("{home}/.local/share/exponential/talk")));
    let out = PathBuf::from(arg(&args, "--out").unwrap_or_else(|| "cross-lang".into()));
    std::fs::create_dir_all(&out).unwrap();
    let report = run(&talk, &out);
    std::fs::write(out.join("report.json"), serde_json::to_string_pretty(&report).unwrap()).unwrap();
    let failed = report["failed"].as_u64().unwrap_or(1);
    println!("{}", serde_json::to_string_pretty(&report["summary"]).unwrap());
    std::process::exit(if failed == 0 { 0 } else { 1 });
}

fn run(talk: &Path, out: &Path) -> serde_json::Value {
    // The two synthetic references.
    let de = talk.join("voices/builtin-de.wav");
    let en = wav::decode(&std::fs::read(talk.join("voices/builtin-en.wav")).expect("builtin-en.wav")).unwrap();
    let hi = wav::resample(&en.samples, (en.rate as f32 * 1.19) as u32, en.rate);
    let hi_path = out.join("ref-synth-en-hi.wav");
    std::fs::write(&hi_path, wav::encode(en.rate, &hi)).unwrap();
    std::fs::copy(&de, out.join("ref-synth-de.wav")).unwrap();
    let voices = [
        Voice {
            id: "synth-de",
            lang: Lang::De,
            wav: de.clone(),
            text: BUILTIN_DE,
        },
        Voice {
            id: "synth-en-hi",
            lang: Lang::En,
            wav: hi_path.clone(),
            text: BUILTIN_EN,
        },
    ];

    let t = Instant::now();
    let runtime = Runtime::load(&talk.join(etalk_crispasr::platform::gpu_build().expect("a GPU driver").dir)).expect("runtime");
    let load_runtime_ms = t.elapsed().as_millis();
    let m = talk.join(models::MODELS_DIR);
    let t = Instant::now();
    let mut tts = runtime
        .open_streaming_tts(
            &m.join(models::QWEN3_TTS_0_6B_BASE.keep[0].1),
            &m.join(models::QWEN3_TTS_CODEC.keep[0].1),
            Device::Gpu,
        )
        .expect("qwen3-tts");
    let load_tts_ms = t.elapsed().as_millis();
    let t = Instant::now();
    let mut asr = runtime
        .open_asr("parakeet", &m.join(models::PARAKEET_TDT_0_6B_V3.keep[0].1), Device::Gpu)
        .expect("parakeet");
    let load_asr_ms = t.elapsed().as_millis();

    let mut ref_f0 = serde_json::Map::new();
    for v in &voices {
        let clip = wav::decode(&std::fs::read(&v.wav).unwrap()).unwrap();
        let f0 = median_f0(&wav::resample(&clip.samples, clip.rate, 16_000));
        ref_f0.insert(v.id.into(), serde_json::json!(f0));
    }

    // Warm-up (the first synthesis pays CUDA's graph setup).
    tts.set_voice(&voices[0].wav, voices[0].text, "en").unwrap();
    tts.synthesize("Hello.", 8, &mut |_| {}).unwrap();

    let mut cases = Vec::new();
    let mut failed = 0;
    for v in &voices {
        for (n, (lang, line)) in LINES.iter().enumerate() {
            let t = Instant::now();
            tts.set_voice(&v.wav, v.text, lang.code()).unwrap();
            let set_voice_ms = t.elapsed().as_millis();
            tts.set_seed(7);
            let mut pcm: Vec<f32> = Vec::new();
            let mut first_ms = None;
            let t = Instant::now();
            tts.synthesize(line, 8, &mut |chunk| {
                first_ms.get_or_insert(t.elapsed().as_millis());
                pcm.extend_from_slice(chunk);
            })
            .unwrap();
            let synth_ms = t.elapsed().as_millis();
            let rate = etalk_crispasr::QWEN3_TTS_RATE;
            let name = format!("{}-to-{}-{}.wav", v.id, lang.code(), n % 2 + 1);
            std::fs::write(out.join(&name), wav::encode(rate, &pcm)).unwrap();
            let pcm16 = wav::resample(&pcm, rate, 16_000);
            let t = Instant::now();
            let heard = asr.transcribe(&pcm16, lang.code()).unwrap_or_default();
            let asr_ms = t.elapsed().as_millis();
            let other = if *lang == Lang::De { Lang::En } else { Lang::De };
            let heard_other_hint = asr.transcribe(&pcm16, other.code()).unwrap_or_default();
            let w = wer(line, &heard);
            let guess = detect(&heard);
            let cross = v.lang != *lang;
            let ok = w <= MAX_WER && guess.lang == Some(*lang);
            failed += usize::from(!ok);
            let secs = pcm.len() as f32 / rate as f32;
            cases.push(serde_json::json!({
                "voice": v.id, "reference": v.lang.code(), "target": lang.code(), "cross": cross,
                "file": name, "line": line, "heard": heard.trim(), "wer": w,
                "detected": guess.lang.map(Lang::code), "points": {"de": guess.de, "en": guess.en},
                "heard_with_wrong_hint": heard_other_hint.trim(),
                "wer_with_wrong_hint": wer(line, &heard_other_hint),
                "f0": median_f0(&pcm16),
                "seconds": secs, "set_voice_ms": set_voice_ms, "first_audio_ms": first_ms,
                "synth_ms": synth_ms, "rtf": synth_ms as f32 / 1000.0 / secs.max(0.01), "asr_ms": asr_ms,
                "pass": ok,
            }));
            println!(
                "{:<12} {}→{} wer {:.2} det {:?} f0 {:?} first {:?} ms synth {} ms ({:.1}s) asr {} ms  {}",
                v.id,
                v.lang.code(),
                lang.code(),
                w,
                guess.lang,
                median_f0(&pcm16).map(|f| f.round()),
                first_ms,
                synth_ms,
                secs,
                asr_ms,
                heard.trim()
            );
        }
    }
    let cross: Vec<&serde_json::Value> = cases.iter().filter(|c| c["cross"] == true).collect();
    let mean = |xs: &[&serde_json::Value], k: &str| {
        xs.iter().filter_map(|c| c[k].as_f64()).sum::<f64>() / xs.len().max(1) as f64
    };
    serde_json::json!({
        "summary": {
            "failed": failed, "cases": cases.len(),
            "cross_language_mean_wer": mean(&cross, "wer"),
            "same_language_mean_wer": mean(&cases.iter().filter(|c| c["cross"] == false).collect::<Vec<_>>(), "wer"),
            "reference_f0": ref_f0,
            "load_ms": {"runtime": load_runtime_ms, "tts": load_tts_ms, "asr": load_asr_ms},
            "mean_first_audio_ms": mean(&cases.iter().collect::<Vec<_>>(), "first_audio_ms"),
            "mean_rtf": mean(&cases.iter().collect::<Vec<_>>(), "rtf"),
            "mean_set_voice_ms": mean(&cases.iter().collect::<Vec<_>>(), "set_voice_ms"),
            "mean_asr_ms": mean(&cases.iter().collect::<Vec<_>>(), "asr_ms"),
        },
        "failed": failed,
        "cases": cases,
    })
}
