#![cfg(unix)]
//! A computer that can't hear, with the real speech worker: the download
//! fails, the person sees why, tries again, and it hears.
//!
//! By hand, without a network and with the library and models at hand (a
//! data dir on which `exponential arc voice check` ran):
//!
//!   EXP_SPEECH_EXE=<exponential> EXP_SPEECH_READY=<data dir> unshare -rn \
//!     cargo test -p backend-arc --test speech_real -- --ignored --nocapture
//!
//! On macOS `exponential` refuses to be started as the worker by a test:
//! there EXP_SPEECH_EXE is etalk-engine's example `worker`.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use arc_display::Display;
use backend_arc::agent::Agent;
use backend_arc::answers::Voice;
use backend_arc::doctor;
use backend_arc::hub::{Hub, Input, FINAL_WAIT, LOAD_HOLD, SETTLE};
use backend_arc::modules::Modules;
use backend_arc::session::{Me, Trust};
use backend_arc::speech::{EtalkSpeech, SpeakAs, Speech, SpeechEvent};
use arc_proto::noise::HandshakePayload;

struct NoAgent;

impl Agent for NoAgent {
    fn prompt(&mut self, _turn: u32, _text: &str) {}
    fn answer(&mut self, _ask: &str, _option: u32) {}
    fn refuse(&mut self, _ask: &str) {}
    fn interrupt(&mut self) {}
}

struct Nobody;

impl Trust for Nobody {
    fn check(&self, _: &HandshakePayload) -> Result<(), String> {
        Err("no ARC here".into())
    }
    fn is_phone(&self, _: &str) -> bool {
        false
    }
}

#[test]
#[ignore = "needs the real `exponential`, its models and no network"]
fn a_failed_download_is_told_and_tried_again() {
    let of = |name: &str| PathBuf::from(std::env::var_os(name).unwrap_or_else(|| panic!("{name} is not set")));
    let (exe, ready) = (of("EXP_SPEECH_EXE"), of("EXP_SPEECH_READY"));
    let data = std::env::temp_dir().join(format!("speech-real-{}", std::process::id()));
    let store = data.join("arc");
    std::fs::create_dir_all(&store).unwrap();
    let (tx, rx) = flume::unbounded::<SpeechEvent>();
    let first = SpeakAs { lang: arc_voice::Lang::En, voice: None };
    let emit = Arc::new(move |event| {
        let _ = tx.send(event);
    });
    let speech = EtalkSpeech::new(exe, data.clone(), &store, &first, emit);
    let modules = Arc::new(Mutex::new(Modules::new(None)));
    let mut hub = Hub::new(Me::new([7; 32], None), Arc::new(Nobody), Box::new(speech), Box::new(NoAgent), Display::new(None), modules);

    let now = || std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs();
    let mut until = |what: &str, wanted: Voice, listening: bool| {
        let (from, mut heard) = (Instant::now(), false);
        while doctor::voice(&data, &store, now()) != wanted || heard != listening {
            assert!(from.elapsed() < Duration::from_secs(60), "not {what} after a minute");
            if let Ok(event) = rx.recv_timeout(Duration::from_millis(50)) {
                heard |= matches!(event, SpeechEvent::Listening { .. });
                hub.handle(Input::Speech(event), Instant::now());
            }
            hub.handle(Input::Tick, Instant::now());
        }
        println!("{what} after {:.1} s", from.elapsed().as_secs_f64());
        from.elapsed()
    };
    assert_eq!(doctor::voice(&data, &store, now()), Voice::Loading(None));
    let told = until("deaf", Voice::Deaf, false);
    assert!(told >= Duration::from_secs(5), "tried twice first");
    let why = doctor::deaf(&store).unwrap();
    assert!(why.contains("download"), "{why}");

    // What it needs is there now, and the person tries again.
    let _ = std::fs::remove_dir_all(data.join("talk"));
    std::os::unix::fs::symlink(ready.join("talk"), data.join("talk")).unwrap();
    doctor::hear_again(&store);
    until("hearing", Voice::Ready, true);
    drop(hub);
    std::fs::remove_dir_all(&data).unwrap();
}

/// A question with a pause in it, held until the recognizer has loaded, is
/// heard whole: the hub closes it SETTLE after what was said last.
#[test]
#[ignore = "needs the real `exponential` and its models"]
fn a_held_question_is_heard_whole() {
    let of = |name: &str| PathBuf::from(std::env::var_os(name).unwrap_or_else(|| panic!("{name} is not set")));
    let (exe, data) = (of("EXP_SPEECH_EXE"), of("EXP_SPEECH_READY"));
    let (tx, rx) = flume::unbounded::<SpeechEvent>();
    let first = SpeakAs { lang: arc_voice::Lang::En, voice: None };
    let emit = Arc::new(move |event| {
        let _ = tx.send(event);
    });
    let mut speech = EtalkSpeech::new(exe, data.clone(), &data.join("arc"), &first, emit);
    let wav = include_bytes!("../../etalk-engine/assets/builtin-en.wav");
    let at = wav.windows(4).position(|w| w == b"data").unwrap() + 8;
    let sound: Vec<i16> = wav[at..].chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]])).collect();
    let rate = u32::from_le_bytes(wav[24..28].try_into().unwrap()) as usize;
    let phrase: Vec<i16> = (0..sound.len() * 16_000 / rate).map(|i| sound[i * rate / 16_000]).collect();

    let begun = Instant::now();
    speech.begin(1, arc_voice::Lang::En);
    speech.audio(1, &phrase);
    speech.audio(1, &vec![0; 16_000 * 3]);
    speech.audio(1, &phrase);
    speech.finish(1);
    let (mut listens, mut said, mut open) = (None, None::<Instant>, false);
    let mut words = String::new();
    loop {
        // As the hub waits.
        let wait = match (listens, said, open) {
            (None, ..) => Duration::from_secs(60),
            (_, _, true) => LOAD_HOLD,
            (_, None, _) => FINAL_WAIT,
            _ => SETTLE,
        };
        let from = Instant::now();
        let Ok(event) = rx.recv_timeout(wait) else { break };
        println!("{:.2} s (+{} ms of {}): {event:?}", begun.elapsed().as_secs_f64(), from.elapsed().as_millis(), wait.as_millis());
        match event {
            SpeechEvent::Listening { turn: 1 } => {
                listens = Some(Instant::now());
                speech.listening(1);
            }
            SpeechEvent::Open { .. } => open = true,
            SpeechEvent::Heard { text, .. } => {
                (said, open) = (Some(Instant::now()), false);
                words += &text;
            }
            SpeechEvent::Unavailable { deaf: true, reason } => panic!("{reason}"),
            _ => {}
        }
    }
    let half = words.len() / 2;
    println!("{words}");
    assert!(half > 10 && words.is_char_boundary(half));
    let last = words[half..].split_whitespace().last().unwrap().to_string();
    assert_eq!(words.matches(&last).count(), 2, "both halves");
}

/// A first start on a computer with a graphics card, WITH a network: it hears
/// while the voice still downloads (2.2 GB), and speaks once that is done.
///
///   EXP_SPEECH_EXE=<exponential> EXP_SPEECH_NEW=<empty data dir> \
///     cargo test -p backend-arc --test speech_real -- --ignored --nocapture the_voice
#[test]
#[ignore = "needs the real `exponential`, a graphics card and 2.9 GB of downloads"]
fn the_voice_follows_once_it_hears() {
    let of = |name: &str| PathBuf::from(std::env::var_os(name).unwrap_or_else(|| panic!("{name} is not set")));
    let (exe, data) = (of("EXP_SPEECH_EXE"), of("EXP_SPEECH_NEW"));
    let store = data.join("arc");
    std::fs::create_dir_all(&store).unwrap();
    let (tx, rx) = flume::unbounded::<SpeechEvent>();
    let how = SpeakAs { lang: arc_voice::Lang::En, voice: None };
    let emit = Arc::new(move |event| {
        let _ = tx.send(event);
    });
    let mut speech = EtalkSpeech::new(exe, data.clone(), &store, &how, emit);
    let started = Instant::now();
    let next = |what: &str, wanted: &dyn Fn(&SpeechEvent) -> bool| loop {
        let event = rx.recv_timeout(Duration::from_secs(600)).unwrap_or_else(|_| panic!("not {what}"));
        assert!(!matches!(event, SpeechEvent::Unavailable { .. }), "{event:?}");
        if wanted(&event) {
            println!("{what} after {:.1} s", started.elapsed().as_secs_f64());
            return event;
        }
    };
    let listens = |turn: u32| move |event: &SpeechEvent| matches!(event, SpeechEvent::Listening { turn: of } if *of == turn);
    let answers = |event: &SpeechEvent| matches!(event, SpeechEvent::Audio { .. } | SpeechEvent::Spoken { .. });
    let now = || std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs();

    speech.begin(1, arc_voice::Lang::En);
    next("hearing", &listens(1));
    assert!(!etalk_crispasr::voice_on_disk(&data), "it waited for the voice");
    assert_eq!(doctor::voice(&data, &store, now()), Voice::Ready);
    speech.listening(1);
    speech.speak(1, "Hello.", &how);
    assert!(matches!(next("an answer as text", &answers), SpeechEvent::Spoken { turn: 1 }));
    speech.end(1);
    // The next question hears too, in the middle of that download.
    speech.begin(2, arc_voice::Lang::En);
    next("hearing again", &listens(2));
    assert!(!etalk_crispasr::voice_on_disk(&data));
    speech.listening(2);
    speech.end(2);
    while !etalk_crispasr::voice_on_disk(&data) {
        assert!(started.elapsed() < Duration::from_secs(1200), "no voice");
        std::thread::sleep(Duration::from_millis(200));
    }
    println!("the voice is here after {:.1} s", started.elapsed().as_secs_f64());
    speech.begin(3, arc_voice::Lang::En);
    let loads = Instant::now();
    next("hearing while it loads", &listens(3));
    assert!(loads.elapsed() < Duration::from_secs(5));
    speech.listening(3);
    speech.speak(3, "Hello, this is the voice.", &how);
    assert!(matches!(next("a spoken answer", &answers), SpeechEvent::Audio { turn: 3, .. }));
}

/// A voice that ends the speech worker whenever it is brought up (a virtual
/// graphics card, a hosted Mac's): after two crashes it is left alone, and
/// the next question is heard and answered as text.
///
///   EXP_SPEECH_EXE=<exponential> EXP_SPEECH_NEW=<data dir> \
///     cargo test -p backend-arc --test speech_real -- --ignored --nocapture a_crashing
#[test]
#[ignore = "needs the real `exponential`, up to 2.9 GB of downloads and a graphics card the voice crashes on"]
fn a_crashing_voice_leaves_hearing_alone() {
    let of = |name: &str| PathBuf::from(std::env::var_os(name).unwrap_or_else(|| panic!("{name} is not set")));
    let (exe, data) = (of("EXP_SPEECH_EXE"), of("EXP_SPEECH_NEW"));
    let store = data.join("arc");
    std::fs::create_dir_all(&store).unwrap();
    let (tx, rx) = flume::unbounded::<SpeechEvent>();
    let how = SpeakAs { lang: arc_voice::Lang::En, voice: None };
    let emit = Arc::new(move |event| {
        let _ = tx.send(event);
    });
    let mut speech = EtalkSpeech::new(exe, data, &store, &how, emit);
    let started = Instant::now();
    let next = |what: &str, wait: u64, wanted: &dyn Fn(&SpeechEvent) -> bool| {
        let until = Instant::now() + Duration::from_secs(wait);
        while let Ok(event) = rx.recv_deadline(until) {
            if wanted(&event) {
                println!("{what} after {:.1} s: {event:?}", started.elapsed().as_secs_f64());
                return Some(event);
            }
        }
        None
    };
    let ended = |event: &SpeechEvent| matches!(event, SpeechEvent::Unavailable { deaf: true, .. });
    // The daemon asks again after a worker's end, as this does.
    let (mut turn, mut crashes) = (0, 0);
    while crashes < 2 {
        turn += 1;
        speech.begin(turn, arc_voice::Lang::En);
        let heard = next("hearing", 600, &|event| matches!(event, SpeechEvent::Listening { turn: of } if *of == turn) || ended(event));
        if matches!(heard, Some(SpeechEvent::Listening { .. })) {
            speech.listening(turn);
            assert!(next("the crash", 900, &ended).is_some(), "the voice came up here: nothing to test");
        }
        crashes += 1;
    }
    turn += 1;
    speech.begin(turn, arc_voice::Lang::En);
    assert!(next("hearing without the voice", 60, &|event| matches!(event, SpeechEvent::Listening { turn: of } if *of == turn)).is_some());
    speech.listening(turn);
    assert!(next("another crash", 20, &ended).is_none(), "the voice wasn't left alone");
    speech.speak(turn, "Hello.", &how);
    assert!(next("the answer as text", 5, &|event| matches!(event, SpeechEvent::Spoken { turn: of } | SpeechEvent::Unspoken { turn: of, .. } if *of == turn)).is_some());
}
