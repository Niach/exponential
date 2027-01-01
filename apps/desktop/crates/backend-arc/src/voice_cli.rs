//! `arcd voice …` (#ARC-19, #ARC-20): the user's voices on this computer,
//! by hand. A running arcd copies every change to the user's other
//! computers within [`crate::voices::ROUND`] (a deletion too).
//!
//! The voices belong to the ARC backend's user (`<data>/arc/<runner>/voices/`):
//! one paired backend is picked by itself, several need `--backend <id>`.

use std::path::{Path, PathBuf};
use std::time::Duration;

use arc_voice::store::{Store, Voice, BUILTIN_ID, BUILTIN_NAME};
use arc_voice::{detect, Lang};
use runner_core::backends::{Entry, Registry};

pub const USAGE: &str = "  arcd voice [list]                 your voices (copied to your other computers)
  arcd voice import <ref.wav> (--text <words> | --text-file <ref.txt>) [--name <name>]
        [--lang de|en] [--private] [--default]
                                    add a voice from a clip of 3–30 s and its exact words
  arcd voice rename <voice> <name>
  arcd voice preview <voice> [--lang de|en] [--text <words>] [--out <file.wav>]
  arcd voice delete <voice>         delete it here and on your other computers
  arcd voice default <voice|builtin>
                                    (all take --backend <id> when several ARCs are paired)";

/// Preview lines, one per language.
pub fn preview_line(lang: Lang) -> &'static str {
    match lang {
        Lang::De => "Hallo! So klinge ich, wenn ich dir antworte.",
        Lang::En => "Hi! This is how I sound when I answer you.",
    }
}

pub(crate) fn take(args: &mut Vec<String>, flag: &str) -> Result<Option<String>, String> {
    match args.iter().position(|a| a == flag) {
        None => Ok(None),
        Some(i) if i + 1 < args.len() => {
            let v = args.remove(i + 1);
            args.remove(i);
            Ok(Some(v))
        }
        Some(_) => Err(format!("{flag} needs a value")),
    }
}

fn take_flag(args: &mut Vec<String>, flag: &str) -> bool {
    match args.iter().position(|a| a == flag) {
        Some(i) => {
            args.remove(i);
            true
        }
        None => false,
    }
}

pub(crate) fn no_flags(args: &[String]) -> Result<(), String> {
    match args.iter().find(|a| a.starts_with("--")) {
        Some(f) => Err(format!("unknown flag {f}")),
        None => Ok(()),
    }
}

fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// `--backend <id>`, or the one ARC backend.
pub fn backend_of(data_dir: &Path, backend: Option<&str>) -> Result<Entry, String> {
    let registry = Registry::load(data_dir)?.unwrap_or_default();
    let arcs: Vec<_> = registry.backends.iter().filter(|e| e.kind == "arc").collect();
    match backend {
        Some(id) => arcs
            .iter()
            .find(|e| e.id == id)
            .map(|e| (*e).clone())
            .ok_or_else(|| format!("no ARC backend `{id}`")),
        None => match arcs.as_slice() {
            [one] => Ok((*one).clone()),
            [] => Err("pair this computer with your phone first (`arcd pair`)".into()),
            _ => Err(format!(
                "several ARCs are paired: add --backend <{}>",
                arcs.iter().map(|e| e.id.as_str()).collect::<Vec<_>>().join("|")
            )),
        },
    }
}

/// The voices of `--backend <id>`, or of the one ARC backend.
pub fn store_of(data_dir: &Path, backend: Option<&str>) -> Result<Store, String> {
    let entry = backend_of(data_dir, backend)?;
    let device = entry.config_str("device").ok_or("the backend has no device")?;
    Ok(crate::store::Store::of(data_dir, device).voices())
}

fn line(v: &Voice, default: bool) -> String {
    format!(
        "{} {:<16}  {:<24} {}  {:>5.1} s{}",
        if default { "*" } else { " " },
        v.meta.id,
        v.meta.name,
        v.meta.lang.code(),
        v.meta.clip.seconds,
        if v.meta.private { "  private" } else { "" }
    )
}

/// `arcd voice …`; `speak` previews (arcd passes its speech worker; `None`
/// = this build has no speech).
pub fn cli(
    data_dir: &Path,
    args: &[String],
    speak: Option<&dyn Fn(&Preview) -> Result<String, String>>,
) -> Result<String, String> {
    let mut rest: Vec<String> = args.get(1..).unwrap_or_default().to_vec();
    let backend = take(&mut rest, "--backend")?;
    let store = || store_of(data_dir, backend.as_deref());
    match args.first().map(String::as_str) {
        None | Some("list") => {
            no_flags(&rest)?;
            let s = store()?;
            let default = s.default_id();
            let mut out = vec![format!(
                "{} {:<16}  {:<24} de+en  (built in)",
                if default.is_none() { "*" } else { " " },
                BUILTIN_ID,
                BUILTIN_NAME
            )];
            out.extend(
                s.list()
                    .iter()
                    .map(|v| line(v, default.as_deref() == Some(v.meta.id.as_str()))),
            );
            Ok(out.join("\n"))
        }
        Some("import") => {
            let text = match (take(&mut rest, "--text")?, take(&mut rest, "--text-file")?) {
                (Some(t), None) => t,
                (None, Some(f)) => std::fs::read_to_string(&f).map_err(|e| format!("{f}: {e}"))?,
                _ => return Err("give the clip's exact words: --text or --text-file".into()),
            };
            let name = take(&mut rest, "--name")?;
            let lang = match take(&mut rest, "--lang")? {
                Some(l) => Some(Lang::parse(&l).ok_or("--lang: de or en")?),
                None => None,
            };
            let private = take_flag(&mut rest, "--private");
            let default = take_flag(&mut rest, "--default");
            no_flags(&rest)?;
            let [file] = rest.as_slice() else {
                return Err("name one WAV file".into());
            };
            let clip = std::fs::read(file).map_err(|e| format!("{file}: {e}"))?;
            let s = store()?;
            let lang = lang.or(detect(&text).lang).unwrap_or(Lang::En);
            let name = match name {
                Some(n) => n,
                None => s.free_name(
                    Path::new(file)
                        .file_stem()
                        .and_then(|n| n.to_str())
                        .filter(|n| *n != "ref")
                        .unwrap_or("My voice"),
                ),
            };
            let v = s
                .add(&name, lang, &text, &clip, private, "import", now())
                .map_err(|e| e.to_string())?;
            if default {
                s.set_default(&v.meta.id).map_err(|e| e.to_string())?;
            }
            Ok(format!(
                "Added `{}` ({}, {}, {:.1} s){}{}. A running arcd copies it to your other computers.",
                v.meta.name,
                v.meta.id,
                v.meta.lang.code(),
                v.meta.clip.seconds,
                if v.meta.private { ", private" } else { "" },
                if default { ", now the default" } else { "" }
            ))
        }
        Some("rename") => {
            no_flags(&rest)?;
            let [voice, name @ ..] = rest.as_slice() else {
                return Err("arcd voice rename <voice> <name>".into());
            };
            if name.is_empty() {
                return Err("arcd voice rename <voice> <name>".into());
            }
            let s = store()?;
            let v = s.find(voice).map_err(|e| e.to_string())?;
            let r = s
                .rename(&v.meta.id, &name.join(" "), now())
                .map_err(|e| e.to_string())?;
            Ok(format!("Renamed to `{}`.", r.meta.name))
        }
        Some("delete") => {
            no_flags(&rest)?;
            let [voice] = rest.as_slice() else {
                return Err("arcd voice delete <voice>".into());
            };
            let s = store()?;
            let v = s.find(voice).map_err(|e| e.to_string())?;
            s.delete(&v.meta.id, now()).map_err(|e| e.to_string())?;
            Ok(format!(
                "Deleted `{}`. A running arcd deletes it on your other computers too.",
                v.meta.name
            ))
        }
        Some("default") => {
            no_flags(&rest)?;
            let [voice] = rest.as_slice() else {
                return Err("arcd voice default <voice|builtin>".into());
            };
            let s = store()?;
            if voice == BUILTIN_ID || voice.eq_ignore_ascii_case(BUILTIN_NAME) {
                s.set_default(BUILTIN_ID).map_err(|e| e.to_string())?;
                return Ok(format!("The default is the built-in voice ({BUILTIN_NAME})."));
            }
            let v = s.find(voice).map_err(|e| e.to_string())?;
            s.set_default(&v.meta.id).map_err(|e| e.to_string())?;
            Ok(format!("The default on this computer is `{}`.", v.meta.name))
        }
        Some("preview") => {
            let lang = match take(&mut rest, "--lang")? {
                Some(l) => Some(Lang::parse(&l).ok_or("--lang: de or en")?),
                None => None,
            };
            let text = take(&mut rest, "--text")?;
            let out = take(&mut rest, "--out")?.map(PathBuf::from);
            no_flags(&rest)?;
            let [voice] = rest.as_slice() else {
                return Err("arcd voice preview <voice>".into());
            };
            let s = store()?;
            let v = if voice == BUILTIN_ID || voice.eq_ignore_ascii_case(BUILTIN_NAME) {
                None
            } else {
                Some(s.find(voice).map_err(|e| e.to_string())?)
            };
            let lang = lang.or(v.as_ref().map(|v| v.meta.lang)).unwrap_or(Lang::En);
            let speak = speak.ok_or("this arcd has no speech (built without it)")?;
            speak(&Preview {
                machine_dir: data_dir.to_path_buf(),
                store: s.dir().parent().unwrap_or(s.dir()).to_path_buf(),
                how: crate::speech::SpeakAs {
                    lang,
                    voice: v.map(|v| crate::speech::VoiceRef {
                        wav: v.wav,
                        text: v.meta.text,
                    }),
                },
                text: text.unwrap_or_else(|| preview_line(lang).to_string()),
                out,
            })
        }
        Some(other) => Err(format!("unknown `voice {other}`\n{USAGE}")),
    }
}

/// One preview: say `text` as `how`, into `out` (a WAV) or out loud here.
pub struct Preview {
    /// The machine data dir (the speech models).
    pub machine_dir: PathBuf,
    /// The backend's store (the download's progress).
    pub store: PathBuf,
    pub how: crate::speech::SpeakAs,
    pub text: String,
    pub out: Option<PathBuf>,
}

/// How long a preview may take (a first one loads the models; a missing
/// download takes longer, `arcd doctor` shows it).
pub const PREVIEW_TIMEOUT: Duration = Duration::from_secs(180);

/// A preview through etalk's speech worker (`exe __speech-worker`).
pub fn preview_with_worker(exe: PathBuf, p: &Preview) -> Result<String, String> {
    use crate::speech::{EtalkSpeech, Speech, SpeechEvent};
    let (tx, rx) = flume::unbounded::<SpeechEvent>();
    let mut speech = EtalkSpeech::new(
        exe,
        p.machine_dir.clone(),
        &p.store,
        &p.how,
        std::sync::Arc::new(move |e| {
            let _ = tx.send(e);
        }),
    );
    // A remote call: the reply streams back as audio (nothing plays here
    // unless asked), exactly as an ARC hears it.
    const TURN: u32 = 1;
    speech.begin(TURN, p.how.lang);
    let started = std::time::Instant::now();
    const AGAIN: Duration = Duration::from_secs(2);
    let (mut spoken, mut waits) = (false, false);
    let mut pcm: Vec<i16> = Vec::new();
    let mut rate = 24_000;
    while started.elapsed() < PREVIEW_TIMEOUT {
        match rx.recv_timeout(Duration::from_millis(200)) {
            Ok(SpeechEvent::Listening { .. }) if !spoken => {
                spoken = true;
                speech.speak(TURN, &p.text, &p.how);
            }
            Ok(SpeechEvent::Audio {
                pcm: chunk, rate: r, ..
            }) => {
                rate = r;
                pcm.extend(chunk);
            }
            // Without a sound: the voice's files are still on their way.
            Ok(SpeechEvent::Spoken { .. }) if spoken && pcm.is_empty() => {
                if !waits {
                    waits = true;
                    eprintln!("Waiting for the voice to download…");
                }
                std::thread::sleep(AGAIN);
                speech.speak(TURN, &p.text, &p.how);
            }
            Ok(SpeechEvent::Spoken { .. }) if spoken => break,
            Ok(SpeechEvent::Unspoken { why, .. }) => return Err(why),
            Ok(SpeechEvent::Unavailable { reason, .. }) => return Err(format!("speech is unavailable: {reason}")),
            _ => {}
        }
    }
    speech.end(TURN);
    drop(speech);
    if pcm.is_empty() {
        return Err(if waits { "the voice isn't here yet: try again in a few minutes" } else { "no audio came back (see `arcd doctor`)" }.into());
    }
    let samples: Vec<f32> = pcm.iter().map(|s| *s as f32 / 32768.0).collect();
    let wav = arc_voice::wav::encode(rate, &samples);
    let seconds = samples.len() as f32 / rate as f32;
    match &p.out {
        Some(out) => {
            std::fs::write(out, wav).map_err(|e| format!("{}: {e}", out.display()))?;
            Ok(format!("Wrote {} ({seconds:.1} s).", out.display()))
        }
        None => {
            let tmp = std::env::temp_dir().join(format!("arcd-preview-{}.wav", std::process::id()));
            std::fs::write(&tmp, wav).map_err(|e| e.to_string())?;
            let played = ["pw-play", "paplay", "afplay", "aplay"].iter().any(|p| {
                eagent::process::background_command(p)
                    .arg(&tmp)
                    .status()
                    .is_ok_and(|s| s.success())
            });
            let _ = std::fs::remove_file(&tmp);
            if played {
                Ok(format!("Played {seconds:.1} s."))
            } else {
                Err("no audio player here: use --out <file.wav>".into())
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preview_lines_are_in_their_language() {
        for lang in Lang::ALL {
            assert_eq!(detect(preview_line(lang)).lang, Some(lang));
        }
    }
}
