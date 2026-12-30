//! #ARC-46: the ONE process per computer that has the speech models (see
//! [`crate::engine_link`]): the recognizer and the voice, each loaded when
//! first asked for.
//!
//! Its memory on the graphics card is freed by ending it: [`Limits::idle`]
//! after the last request, and with the worker that started it. A request
//! that was taken is always answered first.
//!
//! A game beside it is fine. Only while the card has too little room
//! ([`crate::gpu_memory`]) the recognizer loads on the processor. The voice
//! can't keep up there, so replies stay text ([`Answer::Busy`]). When the
//! memory runs out in the middle of a reply, what these models hold is given
//! back and the voice loads once more, to go on where it broke off.

use std::net::{Ipv4Addr, TcpListener};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use etalk::{Event, VoiceChoice};
use etalk_crispasr::Device;

use crate::engine_link::{decode, encode, meeting_path, Answer, Ask, Conn, Meeting};
use crate::listen::Transcriber as _;
use crate::listener::Engines;
use crate::{bring_up, install_voice, retry_after, Loaded, NotUp, MIN_GPU_BYTES, TOO_SLOW_RETEST, VOICE_MODELS};

/// Answers requests: [`Loads`] here, a fake in the tests.
pub(crate) trait Models: Send + Sync {
    /// `say` takes what comes before the last answer.
    fn answer(&self, ask: Ask, say: &mut dyn FnMut(Answer)) -> Answer;
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct Limits {
    /// The models go this long after the last request.
    pub idle: Duration,
    /// How long the starter's end waits for what is being answered.
    pub grace: Duration,
    pub look: Duration,
}

const LIMITS: Limits =
    Limits { idle: Duration::from_secs(600), grace: Duration::from_secs(10), look: Duration::from_secs(3) };

/// What is being answered, and whether anything more is taken.
struct Work {
    running: u32,
    last: Instant,
    leaving: bool,
}

struct Desk(Mutex<Work>);

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

impl Desk {
    /// Take a request; `None` = this process is leaving.
    fn take(&self) -> Option<Taken<'_>> {
        let mut work = lock(&self.0);
        if work.leaving {
            return None;
        }
        work.running += 1;
        Some(Taken(self))
    }

    /// Whether it is time to leave; from then on nothing is taken.
    fn leaves(&self, limits: &Limits, starter_gone: bool) -> Option<String> {
        let (running, idle) = {
            let work = lock(&self.0);
            (work.running, work.last.elapsed())
        };
        let why = if running > 0 {
            return None;
        } else if starter_gone {
            "its starter ended".to_string()
        } else if idle >= limits.idle {
            format!("nobody spoke for {} s", limits.idle.as_secs())
        } else {
            return None;
        };
        let mut work = lock(&self.0);
        // Asked for something while we looked?
        if work.running > 0 || work.last.elapsed() < idle {
            return None;
        }
        work.leaving = true;
        Some(why)
    }
}

struct Taken<'a>(&'a Desk);

impl Drop for Taken<'_> {
    fn drop(&mut self) {
        let mut work = lock(&self.0 .0);
        work.running -= 1;
        work.last = Instant::now();
    }
}

/// Answer one worker until it hangs up or this process leaves.
fn attend(mut conn: Conn, desk: &Desk, models: &dyn Models) {
    while let Some(ask) = conn.next::<Ask>() {
        let Some(_taken) = desk.take() else { return };
        if conn.send(&Answer::Got).is_err() {
            return;
        }
        let mut here = true;
        let last = models.answer(ask, &mut |answer| here = here && conn.send(&answer).is_ok());
        if !here || conn.send(&last).is_err() {
            return;
        }
    }
}

/// Serve until it is time to leave, and say why. `up` runs once workers can
/// come. When this returns, everything taken is answered.
pub(crate) fn serve(data_dir: &Path, models: Arc<dyn Models>, limits: Limits, starter_gone: &AtomicBool, up: impl FnOnce()) -> Result<String, String> {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).map_err(|err| err.to_string())?;
    let meeting = Meeting::new(listener.local_addr().map_err(|err| err.to_string())?.port());
    let path = meeting_path(data_dir);
    let desk = Arc::new(Desk(Mutex::new(Work { running: 0, last: Instant::now(), leaving: false })));
    let (door, known) = (desk.clone(), meeting.clone());
    let asked = models.clone();
    std::thread::Builder::new()
        .name("speech-door".into())
        .spawn(move || {
            for stream in listener.incoming() {
                if lock(&door.0).leaving {
                    return;
                }
                let Ok(stream) = stream else {
                    // Out of files, say: not in a circle.
                    std::thread::sleep(Duration::from_millis(100));
                    continue;
                };
                let (door, known, asked) = (door.clone(), known.clone(), asked.clone());
                let attended = std::thread::Builder::new().name("speech-worker".into()).spawn(move || {
                    // A panic in here ends the process, as in a worker: a
                    // model it left half used must not answer the next one.
                    let _ends = crate::EndsWorker;
                    if let Some(conn) = Conn::accept(stream, &known) {
                        attend(conn, &door, &*asked);
                    }
                });
                if let Err(err) = attended {
                    eprintln!("speech engine: no thread for a worker: {err}");
                }
            }
        })
        .map_err(|err| err.to_string())?;
    meeting.write(&path).map_err(|err| format!("{}: {err}", path.display()))?;
    up();
    let mut gone_since = None;
    let why = loop {
        let gone = starter_gone.load(Ordering::SeqCst);
        if let Some(why) = desk.leaves(&limits, gone) {
            break why;
        }
        if gone && gone_since.get_or_insert_with(Instant::now).elapsed() >= limits.grace {
            break "its starter ended while it was busy".into();
        }
        // The starter's end is seen at once.
        let next = Instant::now() + limits.look;
        loop {
            std::thread::sleep(Duration::from_millis(50));
            if gone || starter_gone.load(Ordering::SeqCst) || Instant::now() >= next {
                break;
            }
        }
    };
    meeting.remove(&path);
    Ok(why)
}

/// The whole models process (`<exe> __speech-engine --data-dir <dir>`).
pub(crate) fn run(data_dir: PathBuf) -> ! {
    let gone = Arc::new(AtomicBool::new(false));
    let starter = gone.clone();
    std::thread::spawn(move || {
        let _ = std::io::copy(&mut std::io::stdin().lock(), &mut std::io::sink());
        // #NEW-80: a download (GBs) is not waited out.
        etalk_crispasr::artifact::cancel_downloads();
        starter.store(true, Ordering::SeqCst);
    });
    let models = Arc::new(Loads::new(data_dir.clone()));
    let served = serve(&data_dir, models, LIMITS, &gone, || crate::emit(&Event::Ready { protocol: etalk::PROTOCOL }));
    let code = match served {
        Ok(why) => {
            eprintln!("speech models unloaded: {why}");
            0
        }
        Err(err) => {
            eprintln!("speech engine: {err}");
            1
        }
    };
    // At once: the runtime's own exit handlers don't expect the threads that
    // still run (as in `EndsWorker`), and the system frees everything.
    // SAFETY: `_exit` only ends the process.
    #[cfg(unix)]
    unsafe {
        libc::_exit(code)
    }
    #[cfg(not(unix))]
    std::process::exit(code)
}

/// The recognizer, and whether it is on the processor only for lack of room on
/// the card.
struct Recognizer {
    engines: Engines,
    made_do: bool,
}

/// The voice: up, or why not and until when.
#[derive(Default)]
struct Voice {
    loaded: Option<Loaded>,
    failures: u32,
    /// The last failed bring-up; it holds until then (`None` = for good).
    not_up: Option<(Answer, Option<Instant>)>,
}

/// The real [`Models`].
struct Loads {
    data_dir: PathBuf,
    recognizer: Mutex<Option<Recognizer>>,
    voice: Mutex<Voice>,
}

fn millis(duration: Duration) -> u64 {
    duration.as_millis() as u64
}

/// A failure told again later: what is left of its wait.
fn still(answer: &Answer, left: Duration) -> Answer {
    let mut answer = answer.clone();
    match &mut answer {
        Answer::Later { in_ms, .. } => *in_ms = millis(left),
        Answer::NoGpu { retry_ms: Some(retry_ms), .. } => *retry_ms = millis(left),
        _ => {}
    }
    answer
}

impl Voice {
    /// The verdict that still stands at `now`, if any.
    fn stands(&self, now: Instant) -> Option<Answer> {
        let (answer, until) = self.not_up.as_ref()?;
        match until {
            Some(until) if now >= *until => None,
            Some(until) => Some(still(answer, *until - now)),
            None => Some(answer.clone()),
        }
    }

    fn failed(&mut self, why: NotUp, before: u32, now: Instant) -> Answer {
        self.failures = self.failures.max(before);
        let (answer, wait) = match why {
            NotUp::Busy(why) => return Answer::Busy { why },
            NotUp::NoGpu(reason) => (Answer::NoGpu { reason, retry_ms: None }, None),
            NotUp::TooSlow(reason) => (Answer::NoGpu { reason, retry_ms: Some(millis(TOO_SLOW_RETEST)) }, Some(TOO_SLOW_RETEST)),
            NotUp::Slow(why) => (self.later(why, true), Some(retry_after(self.failures))),
            NotUp::Failed(why) => (self.later(why, false), Some(retry_after(self.failures))),
        };
        self.not_up = Some((answer.clone(), wait.map(|wait| now + wait)));
        answer
    }

    fn later(&mut self, why: String, slow: bool) -> Answer {
        self.failures += 1;
        Answer::Later { why, in_ms: millis(retry_after(self.failures)), failures: self.failures, slow }
    }
}

impl Loads {
    fn new(data_dir: PathBuf) -> Self {
        Loads { data_dir, recognizer: Mutex::default(), voice: Mutex::default() }
    }

    fn hear<T>(&self, then: impl FnOnce(&mut Engines) -> Result<T, String>) -> Result<T, String> {
        let mut recognizer = lock(&self.recognizer);
        if recognizer.is_none() {
            let short = crate::gpu_memory::room_for(RECOGNIZER);
            if let Err(why) = &short {
                eprintln!("listening on the processor: {why}");
            }
            let engines = Engines::load(&self.data_dir, short.is_err())?;
            let made_do = short.is_err() && engines.device() == Device::Cpu;
            *recognizer = Some(Recognizer { engines, made_do });
        }
        then(&mut recognizer.as_mut().expect("loaded above").engines)
    }

    /// The voice, brought up when it is not; `Err` = why it isn't. `again` =
    /// a reply broke off and waits for it.
    fn voice<'a>(&self, voice: &'a mut Voice, before: u32, now: bool, again: bool, say: &mut dyn FnMut(Answer)) -> Result<&'a mut Loaded, Answer> {
        if voice.loaded.is_none() {
            if let Some(stands) = voice.stands(Instant::now()).filter(|_| !now && !again) {
                return Err(stands);
            }
            let up = crate::gpu_memory::room_for(VOICE_MODELS.iter().map(|model| model.size).sum())
                .map_err(NotUp::Busy)
                .and_then(|()| bring_up(&self.data_dir, again, &mut |received, total| say(Answer::Progress { received, total })));
            match up {
                Ok(loaded) => *voice = Voice { loaded: Some(loaded), ..Default::default() },
                Err(why) => return Err(voice.failed(why, before, Instant::now())),
            }
        }
        Ok(voice.loaded.as_mut().expect("brought up above"))
    }

    fn say(&self, choice: &VoiceChoice, text: &str, say: &mut dyn FnMut(Answer)) -> Result<(), Answer> {
        let mut voice = lock(&self.voice);
        twice(uuid::Uuid::new_v4().as_u64_pair().0, say, &mut |again, seed, say| {
            if again {
                // All these models hold goes back first.
                voice.loaded = None;
                lock(&self.recognizer).take_if(|there| there.engines.device() != Device::Cpu);
            }
            let loaded = self.voice(&mut voice, 0, false, again, say)?;
            if loaded.voice.as_ref() != Some(choice) {
                if let Err(err) = install_voice(&self.data_dir, loaded, choice) {
                    eprintln!("{err}");
                }
            }
            loaded.session.synthesize(text, seed, &mut |pcm| say(Answer::Audio { pcm: encode(pcm) })).map_err(|error| Answer::Failed { error })
        })
    }
}

/// What the recognizer takes on the card.
const RECOGNIZER: u64 = etalk_crispasr::models::PARAKEET_TDT_0_6B_V3.size;

/// One reply's sentence, and once more when it fails (the graphics memory ran
/// out, say): with the same seed it is said the same way, so what was heard is
/// left out and it goes on where it broke off.
fn twice(seed: u64, say: &mut dyn FnMut(Answer), synthesize: &mut Synthesis<'_>) -> Result<(), Answer> {
    let mut heard = 0usize;
    for again in [false, true] {
        let mut at = 0;
        let made = synthesize(again, seed, &mut |answer| match answer {
            Answer::Audio { pcm } => {
                let Ok(pcm) = decode(&pcm) else { return };
                let known = heard.saturating_sub(at).min(pcm.len());
                at += pcm.len();
                if known < pcm.len() {
                    heard = at;
                    say(Answer::Audio { pcm: encode(&pcm[known..]) });
                }
            }
            answer => say(answer),
        });
        match made {
            Err(Answer::Failed { error }) if !again => eprintln!("a sentence broke off, once more: {error}"),
            made => return made,
        }
    }
    unreachable!("the second time returns")
}

type Synthesis<'a> = dyn FnMut(bool, u64, &mut dyn FnMut(Answer)) -> Result<(), Answer> + 'a;

impl Models for Loads {
    fn answer(&self, ask: Ask, say: &mut dyn FnMut(Answer)) -> Answer {
        let failed = |error| Answer::Failed { error };
        match ask {
            Ask::Fetch => Engines::download(&self.data_dir, |received, total| say(Answer::Progress { received, total })).map_or_else(failed, |()| Answer::Done),
            Ask::Hear => {
                {
                    // There is room again: off the processor.
                    let mut recognizer = lock(&self.recognizer);
                    if recognizer.as_ref().is_some_and(|there| there.made_do) && crate::gpu_memory::room_for(MIN_GPU_BYTES).is_ok() {
                        *recognizer = None;
                    }
                }
                self.hear(|engines| Ok(engines.partials())).map_or_else(failed, |partials| Answer::Hears { partials })
            }
            Ask::Transcribe { pcm, language } => match decode(&pcm) {
                Ok(pcm) => self.hear(|engines| engines.transcribe(&pcm, &language)).map_or_else(failed, |text| Answer::Text { text }),
                Err(err) => failed(err),
            },
            Ask::Voice { failures, now } => {
                let mut voice = lock(&self.voice);
                match self.voice(&mut voice, failures, now, false, say) {
                    Ok(loaded) => Answer::Speaks { rate: loaded.sample_rate, streams: loaded.session.streams() },
                    Err(why) => why,
                }
            }
            Ask::Say { voice, text } => self.say(&voice, &text, say).map_or_else(|why| why, |()| Answer::Done),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::AtomicU32;

    use super::*;
    use crate::engine_link::Link;

    const QUICK: Limits = Limits {
        idle: Duration::from_millis(400),
        grace: Duration::from_secs(5),
        look: Duration::from_millis(50),
    };

    #[derive(Default)]
    struct Fake {
        asked: AtomicU32,
        together: AtomicU32,
    }

    impl Models for Fake {
        fn answer(&self, ask: Ask, say: &mut dyn FnMut(Answer)) -> Answer {
            self.asked.fetch_add(1, Ordering::SeqCst);
            match ask {
                Ask::Transcribe { pcm, language } => Answer::Text { text: format!("{language} {}", decode(&pcm).unwrap().len()) },
                Ask::Say { text, .. } => {
                    self.together.fetch_add(1, Ordering::SeqCst);
                    for _ in 0..3 {
                        say(Answer::Audio { pcm: encode(&[0.5, -0.25]) });
                        std::thread::sleep(Duration::from_millis(100));
                    }
                    if text == "fail" { Answer::Failed { error: "no".into() } } else { Answer::Done }
                }
                _ => Answer::Hears { partials: true },
            }
        }
    }

    /// A computer whose models process runs in this one.
    struct Computer {
        dir: PathBuf,
        models: Arc<Fake>,
        gone: Arc<AtomicBool>,
        starts: Arc<AtomicU32>,
        left: Arc<Mutex<Vec<String>>>,
        limits: Limits,
    }

    impl Computer {
        fn new(name: &str, limits: Limits) -> Self {
            let dir = std::env::temp_dir().join(format!("speech-engine-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            Computer { dir, models: Arc::default(), gone: Arc::default(), starts: Arc::default(), left: Arc::default(), limits }
        }

        fn link(&self) -> Link {
            let (models, gone, starts, left, limits) = (self.models.clone(), self.gone.clone(), self.starts.clone(), self.left.clone(), self.limits);
            Link::with(
                self.dir.clone(),
                Arc::new(move |dir| {
                    starts.fetch_add(1, Ordering::SeqCst);
                    gone.store(false, Ordering::SeqCst);
                    let (dir, models, gone, left) = (dir.to_path_buf(), models.clone(), gone.clone(), left.clone());
                    let (up, is_up) = std::sync::mpsc::channel();
                    std::thread::spawn(move || {
                        let why = serve(&dir, models, limits, &gone, || up.send(()).unwrap()).unwrap();
                        lock(&left).push(why);
                    });
                    is_up.recv().map_err(|err| err.to_string())
                }),
            )
        }

        fn wait_until_left(&self, times: usize) -> Vec<String> {
            let started = Instant::now();
            while lock(&self.left).len() < times {
                assert!(started.elapsed() < Duration::from_secs(10), "it never left");
                std::thread::sleep(Duration::from_millis(10));
            }
            lock(&self.left).clone()
        }
    }

    impl Drop for Computer {
        fn drop(&mut self) {
            self.gone.store(true, Ordering::SeqCst);
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    fn hears(link: &mut Link) {
        let ask = Ask::Transcribe { pcm: encode(&[0.0; 7]), language: "de".into() };
        assert_eq!(link.ask(&ask, &mut |_| {}), Ok(Answer::Text { text: "de 7".into() }));
    }

    #[test]
    fn many_workers_share_one_process() {
        let computer = Computer::new("share", Limits { idle: Duration::from_secs(60), ..QUICK });
        let workers: Vec<_> = (0..6).map(|_| computer.link()).map(|mut link| std::thread::spawn(move || (0..5).for_each(|_| hears(&mut link)))).collect();
        workers.into_iter().for_each(|worker| worker.join().unwrap());
        assert_eq!(computer.starts.load(Ordering::SeqCst), 1);
        assert_eq!(computer.models.asked.load(Ordering::SeqCst), 30);
    }

    #[test]
    fn it_leaves_after_a_quiet_while_and_the_next_word_starts_it_again() {
        let computer = Computer::new("idle", QUICK);
        let mut link = computer.link();
        hears(&mut link);
        assert_eq!(computer.wait_until_left(1), ["nobody spoke for 0 s"]);
        assert!(!meeting_path(&computer.dir).exists());
        hears(&mut link);
        assert_eq!(computer.starts.load(Ordering::SeqCst), 2);
    }

    #[test]
    fn it_never_leaves_in_the_middle() {
        let computer = Computer::new("middle", Limits { idle: Duration::from_millis(100), ..QUICK });
        let mut audio = Vec::new();
        let ask = Ask::Say { voice: VoiceChoice::default(), text: "long".into() };
        // Longer than `idle`.
        let last = computer.link().ask(&ask, &mut |answer| {
            if let Answer::Audio { pcm } = answer {
                audio.extend(decode(&pcm).unwrap());
            }
        });
        assert_eq!(last, Ok(Answer::Done));
        assert_eq!(audio, [0.5, -0.25].repeat(3));
        assert_eq!(computer.wait_until_left(1), ["nobody spoke for 0 s"]);
    }

    #[test]
    fn it_ends_with_its_starter_and_the_others_start_the_next() {
        let computer = Computer::new("starter", Limits { idle: Duration::from_secs(60), ..QUICK });
        let (mut one, mut other) = (computer.link(), computer.link());
        hears(&mut one);
        hears(&mut other);
        let speaking = std::thread::spawn(move || one.ask(&Ask::Say { voice: VoiceChoice::default(), text: "x".into() }, &mut |_| {}));
        while computer.models.together.load(Ordering::SeqCst) == 0 {
            std::thread::sleep(Duration::from_millis(5));
        }
        computer.gone.store(true, Ordering::SeqCst);
        assert_eq!(speaking.join().unwrap(), Ok(Answer::Done), "what was taken is answered first");
        computer.wait_until_left(1);
        hears(&mut other);
        assert_eq!(computer.starts.load(Ordering::SeqCst), 2);
    }

    #[test]
    fn a_stranger_gets_nothing_from_either_side() {
        let computer = Computer::new("stranger", Limits { idle: Duration::from_secs(60), ..QUICK });
        hears(&mut computer.link());
        let path = meeting_path(&computer.dir);
        let mut meeting: Meeting = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        #[cfg(unix)]
        assert_eq!(std::os::unix::fs::PermissionsExt::mode(&std::fs::metadata(&path).unwrap().permissions()) & 0o777, 0o600);
        // Somebody who has the port, not the secret.
        use std::io::{Read as _, Write as _};
        let mut stranger = std::net::TcpStream::connect((Ipv4Addr::LOCALHOST, meeting.port)).unwrap();
        stranger.write_all(b"hello\nwrong\n{\"t\":\"hear\"}\n").unwrap();
        let mut answer = String::new();
        let _ = stranger.read_to_string(&mut answer);
        assert!(!answer.contains("hears"), "{answer}");
        assert_eq!(computer.models.asked.load(Ordering::SeqCst), 1);
        // A worker that finds somebody else on the port starts its own.
        meeting.secret = "other".into();
        std::fs::write(&path, serde_json::to_vec(&meeting).unwrap()).unwrap();
        hears(&mut computer.link());
        assert_eq!(computer.starts.load(Ordering::SeqCst), 2);
    }

    /// The memory runs out in the middle of a sentence: it goes on where it
    /// broke off. Twice, and the reply fails.
    #[test]
    fn a_sentence_that_breaks_off_goes_on_once() {
        let say = |fails: usize| {
            let (mut heard, mut seeds) = (Vec::new(), Vec::new());
            let made = twice(
                7,
                &mut |answer| match answer {
                    Answer::Audio { pcm } => heard.extend(decode(&pcm).unwrap()),
                    other => panic!("{other:?}"),
                },
                &mut |again, seed, say| {
                    seeds.push((again, seed));
                    // Pieces of another size the second time.
                    let all: Vec<f32> = (0..10).map(|n| n as f32).collect();
                    let breaks = seeds.len() <= fails;
                    for piece in all[..if breaks { 6 } else { 10 }].chunks(if again { 4 } else { 3 }) {
                        say(Answer::Audio { pcm: encode(piece) });
                    }
                    if breaks { Err(Answer::Failed { error: "out of memory".into() }) } else { Ok(()) }
                },
            );
            (made, heard, seeds)
        };
        let all: Vec<f32> = (0..10).map(|n| n as f32).collect();
        assert_eq!(say(0), (Ok(()), all.clone(), vec![(false, 7)]));
        assert_eq!(say(1), (Ok(()), all.clone(), vec![(false, 7), (true, 7)]));
        let (made, heard, seeds) = say(2);
        assert_eq!((made, heard, seeds.len()), (Err(Answer::Failed { error: "out of memory".into() }), all[..6].to_vec(), 2));
    }

    #[test]
    fn a_failed_voice_is_not_tried_again_by_every_worker() {
        let now = Instant::now();
        let mut voice = Voice::default();
        let Answer::Later { in_ms: 60_000, failures: 1, slow: false, .. } = voice.failed(NotUp::Failed("x".into()), 0, now) else { panic!() };
        let Some(Answer::Later { in_ms: 20_000, .. }) = voice.stands(now + Duration::from_secs(40)) else { panic!() };
        assert_eq!(voice.stands(now + Duration::from_secs(60)), None);
        // A new process hears from the worker how often it failed before.
        let Answer::Later { in_ms: 480_000, failures: 4, .. } = Voice::default().failed(NotUp::Slow("x".into()), 3, now) else { panic!() };
        // Too little room is no failure: tried again whenever somebody asks.
        assert_eq!(voice.failed(NotUp::Busy("full".into()), 0, now), Answer::Busy { why: "full".into() });
        assert_eq!(voice.failures, 1);
        let mut none = Voice::default();
        none.failed(NotUp::NoGpu("none".into()), 0, now);
        assert_eq!(none.stands(now + Duration::from_secs(1 << 30)), Some(Answer::NoGpu { reason: "none".into(), retry_ms: None }));
    }
}
