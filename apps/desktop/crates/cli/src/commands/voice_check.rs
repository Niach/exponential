//! `exponential arc voice check`: whether this computer can hear, without a
//! phone or an ARC. It starts the speech worker the daemon starts, fetches
//! what listening needs and turns a built-in recording into text. The release
//! run does it with every finished package.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};

use etalk::Event;
use etalk_engine::builtin::BUILTIN;
use etalk_engine::capture::read_wav;
use etalk_engine::listen::RATE;

/// Words of the recording that a working recognizer hears.
const WORDS: &[&str] = &["morning", "changes", "tests"];
/// The longest without any news, a slow download included.
const QUIET: Duration = Duration::from_secs(180);
const CALL: &str = "check";

fn next(events: &Receiver<Event>, percent: &mut Option<u64>) -> Result<Event, String> {
    let event = events.recv_timeout(QUIET).map_err(|_| format!("nothing happened for {} s", QUIET.as_secs()))?;
    match &event {
        Event::Downloading { received, total } if *total > 0 => {
            let now = received * 10 / total * 10;
            if percent.replace(now) != Some(now) {
                println!("Getting voice ready… {now}%");
            }
        }
        Event::DownloadFailed { error } => return Err(error.clone()),
        Event::ListenFailed { detail, .. } => return Err(detail.clone()),
        Event::Exited { code, signal } => return Err(format!("the speech worker ended ({})", etalk::crash_cause(*code, *signal))),
        _ => {}
    }
    Ok(event)
}

/// What it heard, and how long that took after the recording ended.
pub fn run(exe: PathBuf, data_dir: &Path) -> Result<String, String> {
    let recording: Vec<i16> = read_wav(BUILTIN[0].wav)?.iter().map(|sample| (sample.clamp(-1.0, 1.0) * 32767.0) as i16).collect();
    let (tx, events) = mpsc::channel();
    let client = etalk::SpeechClient::new(exe, data_dir.into(), move |event| {
        let _ = tx.send(event);
    });
    let result = hear(&client, &events, &recording);
    client.shutdown();
    result
}

fn hear(client: &etalk::SpeechClient, events: &Receiver<Event>, recording: &[i16]) -> Result<String, String> {
    let mut percent = None;
    let started = Instant::now();
    // Only what hearing needs: not the 2.2 GB of the answers' voice.
    client.hear(CALL, "en");
    while !matches!(next(events, &mut percent)?, Event::CallListening { .. }) {}
    println!("Voice is ready after {:.1} s.", started.elapsed().as_secs_f64());
    // At the pace of someone speaking, then the silence that ends it.
    let chunk = RATE / 50;
    for chunk in recording.chunks(chunk) {
        client.call_audio(CALL, chunk);
        std::thread::sleep(Duration::from_millis(20));
    }
    let ended = Instant::now();
    client.call_audio(CALL, &vec![0; RATE]);
    let mut said = String::new();
    while let Some(missing) = missing(&said) {
        if let Event::Said { text, .. } = next(events, &mut percent).map_err(|err| format!("{err}; \"{missing}\" was not heard in \"{}\"", said.trim()))? {
            said.push_str(&text);
            said.push(' ');
        }
    }
    client.hangup(CALL);
    Ok(format!("Heard after {:.1} s: \"{}\"", ended.elapsed().as_secs_f64(), said.trim()))
}

/// The first of [`WORDS`] that `said` lacks.
fn missing(said: &str) -> Option<&'static str> {
    let said = said.to_lowercase();
    WORDS.iter().copied().find(|word| !said.contains(word))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_failure_ends_the_check() {
        let news = |event| {
            let (tx, rx) = mpsc::channel();
            tx.send(event).unwrap();
            next(&rx, &mut None)
        };
        assert_eq!(news(Event::DownloadFailed { error: "no network".into() }), Err("no network".into()));
        assert!(news(Event::Exited { code: Some(1), signal: None }).is_err());
        assert!(news(Event::ModelReady).is_ok());
        // Noise that became some words isn't hearing.
        assert_eq!(missing("Good morning"), Some("changes"));
        assert_eq!(missing("Morning. The CHANGES pass the tests."), None);
    }
}
