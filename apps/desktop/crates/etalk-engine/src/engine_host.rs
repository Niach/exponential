//! #ARC-46: the ONE process per computer that has the speech models (see
//! [`crate::engine_link`]): the recognizer and the voice, each loaded when
//! first asked for.
//!
//! Its memory on the graphics card is freed by ending it: [`Limits::idle`]
//! after the last request, and with the worker that started it, though not
//! between two sentences of another one's reply ([`Limits::linger`]). A
//! request that was taken is always answered first.
//!
//! A game beside it is fine. Only while the card has too little room
//! ([`crate::gpu_memory`]) the recognizer loads on the processor. The voice
//! can't keep up there, so replies stay text ([`Answer::Busy`]). When the
//! memory runs out in the middle of a reply, what these models hold is given
//! back and the voice loads once more, to go on where it broke off.

use std::net::{Ipv4Addr, TcpListener};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use etalk::VoiceChoice;
use etalk_crispasr::{Build, Device};

use crate::engine_link::{decode, encode, meeting_path, Answer, Ask, Conn, Meeting, SHARED};
use crate::listen::Transcriber as _;
use crate::listener::Engines;
use crate::{bring_up, install_voice, retry_after, Loaded, NotUp, NO_CARD_RETRY, TOO_SLOW_RETEST};

/// Answers requests: [`Loads`] here, a fake in the tests.
pub(crate) trait Models: Send + Sync {
    /// `say` takes what comes before the last answer.
    fn answer(&self, ask: Ask, say: &mut dyn FnMut(Answer)) -> Answer;

    /// The graphics driver is there and shows no card. What a process was
    /// shown once stays so until it ends: only the next one may find it.
    fn sees_no_card(&self) -> bool {
        false
    }
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct Limits {
    /// The models go this long after the last request.
    pub idle: Duration,
    /// The same for a process that sees no card.
    pub idle_without_card: Duration,
    /// Once the starter ended: this long after the last request.
    pub linger: Duration,
    /// Nothing more is taken this long after the starter's end, and as long
    /// again what is being answered is waited for.
    pub grace: Duration,
    pub look: Duration,
}

const LIMITS: Limits = Limits {
    idle: Duration::from_secs(600),
    idle_without_card: Duration::from_secs(30),
    linger: Duration::from_secs(if SHARED { 3 } else { 0 }),
    grace: Duration::from_secs(10),
    look: Duration::from_secs(3),
};

/// So many connections may still have to show who they are; more are hung up
/// on.
const STRANGERS: u32 = 32;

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
    fn leaves(&self, limits: &Limits, starter_gone: bool, no_card: bool) -> Option<String> {
        let mut work = lock(&self.0);
        let idle = work.last.elapsed();
        let why = if work.running > 0 {
            return None;
        } else if work.leaving || starter_gone && idle >= limits.linger {
            "its starter ended".to_string()
        } else if no_card && idle >= limits.idle_without_card {
            "it sees no graphics card, the next one looks again".to_string()
        } else if idle >= limits.idle {
            format!("nobody spoke for {} s", limits.idle.as_secs())
        } else {
            return None;
        };
        work.leaving = true;
        Some(why)
    }

    /// Take nothing more: whoever asks now starts the next process.
    fn close(&self) {
        lock(&self.0).leaving = true;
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
/// come; when not `shared`, only it is told where. When this returns,
/// everything taken is answered.
pub(crate) fn serve(data_dir: &Path, models: Arc<dyn Models>, limits: Limits, shared: bool, starter_gone: &AtomicBool, up: impl FnOnce(&Meeting)) -> Result<String, String> {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).map_err(|err| err.to_string())?;
    let meeting = Meeting::new(listener.local_addr().map_err(|err| err.to_string())?.port());
    let path = meeting_path(data_dir);
    let desk = Arc::new(Desk(Mutex::new(Work { running: 0, last: Instant::now(), leaving: false })));
    let (door, known) = (desk.clone(), meeting.clone());
    let (asked, looks) = (models.clone(), models);
    let strangers = Arc::new(AtomicU32::new(0));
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
                if strangers.load(Ordering::SeqCst) >= STRANGERS {
                    continue;
                }
                strangers.fetch_add(1, Ordering::SeqCst);
                let (door, known, asked, unknown) = (door.clone(), known.clone(), asked.clone(), strangers.clone());
                let attended = std::thread::Builder::new().name("speech-worker".into()).spawn(move || {
                    // A panic in here ends the process, as in a worker: a
                    // model it left half used must not answer the next one.
                    let _ends = crate::EndsWorker;
                    let conn = Conn::accept(stream, &known);
                    unknown.fetch_sub(1, Ordering::SeqCst);
                    if let Some(conn) = conn {
                        attend(conn, &door, &*asked);
                    }
                });
                if let Err(err) = attended {
                    strangers.fetch_sub(1, Ordering::SeqCst);
                    eprintln!("speech engine: no thread for a worker: {err}");
                }
            }
        })
        .map_err(|err| err.to_string())?;
    if shared {
        meeting.write(&path).map_err(|err| format!("{}: {err}", path.display()))?;
    }
    up(&meeting);
    let mut gone_since = None;
    let why = loop {
        let gone = starter_gone.load(Ordering::SeqCst);
        if let Some(why) = desk.leaves(&limits, gone, looks.sees_no_card()) {
            break why;
        }
        if gone {
            let since = gone_since.get_or_insert_with(Instant::now).elapsed();
            if since >= limits.grace {
                desk.close();
            }
            if since >= 2 * limits.grace {
                break "its starter ended while it was busy".into();
            }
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
    if shared {
        meeting.remove(&path);
    }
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
    let served = serve(&data_dir, models, LIMITS, SHARED, &gone, |meeting| {
        // The starter's pipe; what the secret opens is in the link's docs.
        println!("{}", serde_json::to_string(meeting).expect("a port and a string"));
    });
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
struct Recognizer<R = Engines> {
    engines: R,
    made_do: bool,
    since: Instant,
}

/// How long the processor listens before the card gets another try: one that
/// fails although it has room costs a load only this often.
const CARD_AGAIN: Duration = Duration::from_secs(60);

/// What [`recognize`] needs of [`Engines`].
trait Recognizes: crate::listen::Transcriber + Sized {
    /// On the card if that works, else (or with `cpu`) on the processor.
    fn load(data_dir: &Path, cpu: bool) -> Result<Self, String>;
    fn on_card(&self) -> bool;
    /// Whether the computer has a card it could be on.
    fn has_card(&self) -> bool;
}

impl Recognizes for Engines {
    fn load(data_dir: &Path, cpu: bool) -> Result<Self, String> {
        Engines::load(data_dir, cpu)
    }

    fn on_card(&self) -> bool {
        self.device() != Device::Cpu
    }

    fn has_card(&self) -> bool {
        Engines::has_card(self)
    }
}

/// The recognizer, loaded when it isn't: on the processor when `short` says
/// what the card has too little room for, or when it fails there.
fn recognizer<'a, R: Recognizes>(there: &'a mut Option<Recognizer<R>>, data_dir: &Path, short: impl FnOnce() -> Result<(), String>) -> Result<&'a mut Recognizer<R>, String> {
    if there.is_none() {
        let engines = short().and_then(|()| R::load(data_dir, false)).or_else(|why| {
            eprintln!("listening on the processor: {why}");
            R::load(data_dir, true)
        })?;
        let made_do = !engines.on_card() && engines.has_card();
        *there = Some(Recognizer { engines, made_do, since: Instant::now() });
    }
    Ok(there.as_mut().expect("loaded above"))
}

/// Off the processor when it only made do and the card has room again.
fn back_to_card<R>(there: &mut Option<Recognizer<R>>, now: Instant, room: impl FnOnce() -> bool) {
    if there.as_ref().is_some_and(|there| there.made_do && now.duration_since(there.since) >= CARD_AGAIN) && room() {
        *there = None;
    }
}

/// What was said. The card may run out of memory over it: then the processor
/// hears the same sound, and nobody has to say it twice. `again` = that ended
/// the whole process: the processor straight away.
fn recognize<R: Recognizes>(there: &mut Option<Recognizer<R>>, data_dir: &Path, again: bool, short: impl FnOnce() -> Result<(), String>, pcm: &[f32], language: &str) -> Result<String, String> {
    if again {
        there.take_if(|there| there.engines.on_card());
    }
    let on = recognizer(there, data_dir, || if again { Err("the speech engine ended over it".into()) } else { short() })?;
    match on.engines.transcribe(pcm, language) {
        Err(why) if on.engines.on_card() => {
            // What it holds on the card goes back first.
            *there = None;
            recognizer(there, data_dir, || Err(why))?.engines.transcribe(pcm, language)
        }
        heard => heard,
    }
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
            NotUp::NoCard(reason) => (Answer::NoGpu { reason, retry_ms: Some(millis(NO_CARD_RETRY)) }, Some(NO_CARD_RETRY)),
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

    /// The voice, brought up when it is not; `Err` = why it isn't. `again` =
    /// a reply broke off and waits for it.
    fn voice<'a>(&self, voice: &'a mut Voice, before: u32, now: bool, again: bool, say: &mut dyn FnMut(Answer)) -> Result<&'a mut Loaded, Answer> {
        if voice.loaded.is_none() {
            if let Some(stands) = voice.stands(Instant::now()).filter(|_| !now && !again) {
                return Err(stands);
            }
            let up = crate::gpu_memory::room_for(crate::gpu_memory::VOICE)
                .map_err(NotUp::Busy)
                .and_then(|()| bring_up(&self.data_dir, again, &mut |received, total| say(Answer::Progress { received, total })));
            match up {
                Ok(loaded) => *voice = Voice { loaded: Some(loaded), ..Default::default() },
                Err(why) => return Err(voice.failed(why, before, Instant::now())),
            }
        }
        Ok(voice.loaded.as_mut().expect("brought up above"))
    }

    fn say(&self, choice: &VoiceChoice, text: &str, seed: u64, again: bool, say: &mut dyn FnMut(Answer)) -> Result<(), Answer> {
        let mut voice = lock(&self.voice);
        if again {
            // All these models hold goes back first.
            voice.loaded = None;
            lock(&self.recognizer).take_if(|there| there.engines.on_card());
        }
        let loaded = self.voice(&mut voice, 0, false, again, say)?;
        if loaded.voice.as_ref() != Some(choice) {
            if let Err(err) = install_voice(&self.data_dir, loaded, choice) {
                eprintln!("{err}");
            }
        }
        let unproven = loaded.unproven.take();
        let mut sound = false;
        let mut out = |pcm: &[f32]| {
            sound |= !pcm.is_empty();
            say(Answer::Audio { pcm: encode(pcm) })
        };
        loaded.session.synthesize(text, seed, &mut out).map_err(|error| Answer::Failed { error })?;
        // Only a voice that was heard counts as working.
        match unproven {
            Some(checked) if sound => checked.keep(),
            silent => loaded.unproven = silent,
        }
        Ok(())
    }
}

fn recognizer_fits() -> Result<(), String> {
    crate::gpu_memory::room_for(crate::gpu_memory::RECOGNIZER)
}

impl Models for Loads {
    fn sees_no_card(&self) -> bool {
        crate::runtime::loaded().is_some_and(|runtime| runtime.build() == Build::Gpu && runtime.gpus().is_empty())
    }

    fn answer(&self, ask: Ask, say: &mut dyn FnMut(Answer)) -> Answer {
        let failed = |error| Answer::Failed { error };
        match ask {
            Ask::Fetch => Engines::download(&self.data_dir, |received, total| say(Answer::Progress { received, total })).map_or_else(failed, |()| Answer::Done),
            Ask::Hear => {
                let mut there = lock(&self.recognizer);
                back_to_card(&mut there, Instant::now(), || recognizer_fits().is_ok());
                recognizer(&mut there, &self.data_dir, recognizer_fits).map(|on| on.engines.partials()).map_or_else(failed, |partials| Answer::Hears { partials })
            }
            Ask::Transcribe { pcm, language, again } => match decode(&pcm) {
                Ok(pcm) => recognize(&mut lock(&self.recognizer), &self.data_dir, again, recognizer_fits, &pcm, &language).map_or_else(failed, |text| Answer::Text { text }),
                Err(err) => failed(err),
            },
            Ask::Voice { failures, now } => {
                let mut voice = lock(&self.voice);
                match self.voice(&mut voice, failures, now, false, say) {
                    Ok(loaded) => Answer::Speaks { rate: loaded.sample_rate, streams: loaded.session.streams() },
                    Err(why) => why,
                }
            }
            Ask::Say { voice, text, seed, again } => self.say(&voice, &text, seed, again, say).map_or_else(|why| why, |()| Answer::Done),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine_link::Link;

    const QUICK: Limits = Limits {
        idle: Duration::from_millis(400),
        idle_without_card: Duration::from_millis(100),
        linger: Duration::ZERO,
        grace: Duration::from_secs(5),
        look: Duration::from_millis(50),
    };

    #[derive(Default)]
    struct Fake {
        asked: AtomicU32,
        together: AtomicU32,
        seeds: Mutex<Vec<u64>>,
        voice: Mutex<()>,
        no_card: AtomicBool,
    }

    /// More than the system keeps between two processes.
    const MUCH: (usize, usize) = (100, 100_000);

    impl Models for Fake {
        fn sees_no_card(&self) -> bool {
            self.no_card.load(Ordering::SeqCst)
        }

        fn answer(&self, ask: Ask, say: &mut dyn FnMut(Answer)) -> Answer {
            self.asked.fetch_add(1, Ordering::SeqCst);
            match ask {
                Ask::Transcribe { pcm, language, again } => Answer::Text { text: format!("{language} {}{}", decode(&pcm).unwrap().len(), if again { " again" } else { "" }) },
                Ask::Say { text, .. } if text == "much" => {
                    let _voice = lock(&self.voice);
                    self.together.fetch_add(1, Ordering::SeqCst);
                    let pcm = encode(&vec![0.5; MUCH.1]);
                    (0..MUCH.0).for_each(|_| say(Answer::Audio { pcm: pcm.clone() }));
                    Answer::Done
                }
                Ask::Say { text, seed, again, .. } => {
                    let _voice = lock(&self.voice);
                    self.together.fetch_add(1, Ordering::SeqCst);
                    lock(&self.seeds).push(seed);
                    let breaks = text == "breaks twice" || text == "breaks once" && !again;
                    for piece in 0..3 {
                        if breaks && piece == 2 {
                            return Answer::Failed { error: "out of memory".into() };
                        }
                        say(Answer::Audio { pcm: encode(&[0.5, -0.25]) });
                        std::thread::sleep(Duration::from_millis(100));
                    }
                    Answer::Done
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
        shared: bool,
    }

    impl Computer {
        fn new(name: &str, limits: Limits) -> Self {
            let dir = std::env::temp_dir().join(format!("speech-engine-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            Computer { dir, models: Arc::default(), gone: Arc::default(), starts: Arc::default(), left: Arc::default(), limits, shared: true }
        }

        /// A worker with one link.
        fn link(&self) -> Link {
            self.link_of(&Arc::default())
        }

        fn link_of(&self, worker: &Arc<Mutex<Option<Meeting>>>) -> Link {
            let shared = self.shared;
            let (models, gone, starts, left, limits) = (self.models.clone(), self.gone.clone(), self.starts.clone(), self.left.clone(), self.limits);
            Link::with(
                self.dir.clone(),
                Arc::new(move |dir| {
                    starts.fetch_add(1, Ordering::SeqCst);
                    gone.store(false, Ordering::SeqCst);
                    let (dir, models, gone, left) = (dir.to_path_buf(), models.clone(), gone.clone(), left.clone());
                    let (up, is_up) = std::sync::mpsc::channel();
                    std::thread::spawn(move || {
                        let why = serve(&dir, models, limits, shared, &gone, |meeting| up.send(meeting.clone()).unwrap()).unwrap();
                        lock(&left).push(why);
                    });
                    is_up.recv().map_err(|err| err.to_string())
                }),
                shared,
                worker.clone(),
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
        let ask = Ask::Transcribe { pcm: encode(&[0.0; 7]), language: "de".into(), again: false };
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
    fn without_a_card_it_soon_leaves_and_the_next_one_looks_again() {
        let computer = Computer::new("card", Limits { idle: Duration::from_secs(60), ..QUICK });
        computer.models.no_card.store(true, Ordering::SeqCst);
        let mut link = computer.link();
        assert_eq!(link.ask(&Ask::Hear, &mut |_| {}), Ok(Answer::Hears { partials: true }));
        assert_eq!(computer.wait_until_left(1), ["it sees no graphics card, the next one looks again"]);
        assert_eq!(link.ask(&Ask::Hear, &mut |_| {}), Ok(Answer::Hears { partials: true }));
        assert_eq!(computer.starts.load(Ordering::SeqCst), 2);
    }

    #[test]
    fn it_never_leaves_in_the_middle() {
        let computer = Computer::new("middle", Limits { idle: Duration::from_millis(100), ..QUICK });
        let mut audio = Vec::new();
        let ask = Ask::Say { voice: VoiceChoice::default(), text: "long".into(), seed: 1, again: false };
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
        let speaking = std::thread::spawn(move || one.ask(&Ask::Say { voice: VoiceChoice::default(), text: "x".into(), seed: 1, again: false }, &mut |_| {}));
        while computer.models.together.load(Ordering::SeqCst) == 0 {
            std::thread::sleep(Duration::from_millis(5));
        }
        computer.gone.store(true, Ordering::SeqCst);
        assert_eq!(speaking.join().unwrap(), Ok(Answer::Done), "what was taken is answered first");
        computer.wait_until_left(1);
        hears(&mut other);
        assert_eq!(computer.starts.load(Ordering::SeqCst), 2);
    }

    /// Another one's reply goes on over the starter's end; whoever never stops
    /// asking gets the next process.
    #[test]
    fn it_does_not_leave_between_two_sentences() {
        let limits = Limits { idle: Duration::from_secs(60), linger: Duration::from_millis(600), grace: Duration::from_millis(1500), ..QUICK };
        let computer = Computer::new("linger", limits);
        let mut link = computer.link();
        hears(&mut link);
        computer.gone.store(true, Ordering::SeqCst);
        std::thread::sleep(Duration::from_millis(300));
        hears(&mut link);
        assert_eq!(computer.starts.load(Ordering::SeqCst), 1);
        let since = Instant::now();
        while computer.starts.load(Ordering::SeqCst) == 1 {
            assert!(since.elapsed() < Duration::from_secs(5), "it stays without its starter");
            hears(&mut link);
            std::thread::sleep(Duration::from_millis(50));
        }
        assert_eq!(computer.wait_until_left(1), ["its starter ended"]);
    }

    /// A Mac: the links of a worker share its process, another worker has its
    /// own, and no file says where either is.
    #[test]
    fn unshared_a_worker_only_uses_what_it_started() {
        let mut computer = Computer::new("unshared", Limits { idle: Duration::from_secs(60), ..QUICK });
        computer.shared = false;
        let path = meeting_path(&computer.dir);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        // Somebody who would like to be asked.
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        listener.set_nonblocking(true).unwrap();
        let planted = serde_json::to_vec(&Meeting::new(listener.local_addr().unwrap().port())).unwrap();
        std::fs::write(&path, &planted).unwrap();
        let worker = Arc::default();
        hears(&mut computer.link_of(&worker));
        hears(&mut computer.link_of(&worker));
        assert_eq!(computer.starts.load(Ordering::SeqCst), 1);
        hears(&mut computer.link());
        assert_eq!(computer.starts.load(Ordering::SeqCst), 2);
        assert_eq!(listener.accept().unwrap_err().kind(), std::io::ErrorKind::WouldBlock, "nobody came");
        assert_eq!(std::fs::read(&path).unwrap(), planted);
    }

    /// The voice is everybody's: one worker plays its sentence out in its own
    /// time, another gets its own meanwhile.
    #[test]
    fn a_slow_listener_holds_nobody_up() {
        let computer = Computer::new("slow", Limits { idle: Duration::from_secs(60), ..QUICK });
        let (mut slow, mut other) = (computer.link(), computer.link());
        let (go_on, plays) = std::sync::mpsc::channel::<()>();
        let slow = std::thread::spawn(move || {
            let mut heard = 0;
            let said = slow.say(&VoiceChoice::default(), "much", &mut |pcm| {
                if heard == 0 {
                    plays.recv_timeout(Duration::from_secs(20)).expect("the other one spoke");
                }
                heard += pcm.len();
            }, &mut |_, _| {});
            (said, heard)
        });
        while computer.models.together.load(Ordering::SeqCst) == 0 {
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(say(&mut other, "x"), (Ok(()), [0.5, -0.25].repeat(3)));
        go_on.send(()).unwrap();
        assert_eq!(slow.join().unwrap(), (Ok(()), MUCH.0 * MUCH.1));
    }

    /// A worker that hangs altogether is given up.
    #[test]
    fn a_worker_that_hangs_loses_the_voice() {
        let computer = Computer::new("hangs", Limits { idle: Duration::from_secs(60), ..QUICK });
        hears(&mut computer.link());
        let meeting = serde_json::from_slice(&std::fs::read(meeting_path(&computer.dir)).unwrap()).unwrap();
        let mut hangs = Conn::join(&meeting).unwrap();
        hangs.send(&Ask::Say { voice: VoiceChoice::default(), text: "much".into(), seed: 1, again: false }).unwrap();
        while computer.models.together.load(Ordering::SeqCst) == 0 {
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(say(&mut computer.link(), "x"), (Ok(()), [0.5, -0.25].repeat(3)));
        assert_eq!(computer.starts.load(Ordering::SeqCst), 1);
    }

    /// A recognizer whose card runs out of memory over a long sound.
    struct Hears {
        cpu: bool,
        card: bool,
    }

    impl crate::listen::Transcriber for Hears {
        fn transcribe(&mut self, pcm: &[f32], _: &str) -> Result<String, String> {
            if self.cpu || pcm.len() < 10 { Ok(format!("{} {}", if self.cpu { "processor" } else { "card" }, pcm.len())) } else { Err("out of memory".into()) }
        }

        fn partials(&self) -> bool {
            !self.cpu
        }
    }

    impl Recognizes for Hears {
        fn load(data_dir: &Path, cpu: bool) -> Result<Self, String> {
            // Like the real one: a card that fails is no error.
            Ok(Hears { cpu: cpu || data_dir != Path::new(""), card: data_dir != Path::new("none") })
        }

        fn on_card(&self) -> bool {
            !self.cpu
        }

        fn has_card(&self) -> bool {
            self.card
        }
    }

    /// What was said is never lost to a full card, and the recognizer may go
    /// back there later.
    #[test]
    fn the_processor_hears_what_the_card_could_not() {
        let mut there = None::<Recognizer<Hears>>;
        let mut hear = |dir: &str, short: Result<(), String>, samples: usize| {
            let heard = recognize(&mut there, Path::new(dir), false, || short, &vec![0.0; samples], "en").unwrap();
            (heard, there.as_ref().unwrap().made_do)
        };
        assert_eq!(hear("", Ok(()), 5), ("card 5".into(), false));
        assert_eq!(hear("", Ok(()), 50), ("processor 50".into(), true));
        assert_eq!(hear("", Ok(()), 5), ("processor 5".into(), true));
        // It doesn't even load there: another try later, once there is room.
        let mut there = None::<Recognizer<Hears>>;
        assert_eq!(recognize(&mut there, Path::new("full"), false, || Ok(()), &[0.0; 5], "en"), Ok("processor 5".into()));
        let loaded = there.as_ref().unwrap().since;
        back_to_card(&mut there, loaded + CARD_AGAIN / 2, || true);
        back_to_card(&mut there, loaded + CARD_AGAIN, || false);
        assert!(there.is_some());
        back_to_card(&mut there, loaded + CARD_AGAIN, || true);
        assert!(there.is_none());
        assert_eq!(recognize(&mut there, Path::new(""), false, || Ok(()), &[0.0; 5], "en"), Ok("card 5".into()));
        // No card at all: it stays where it is.
        let mut there = None::<Recognizer<Hears>>;
        assert_eq!(recognize(&mut there, Path::new("none"), false, || Ok(()), &[0.0; 5], "en"), Ok("processor 5".into()));
        let loaded = there.as_ref().unwrap().since;
        back_to_card(&mut there, loaded + CARD_AGAIN, || true);
        assert!(there.is_some());
        let mut there = None::<Recognizer<Hears>>;
        assert_eq!(recognize(&mut there, Path::new(""), false, || Err("a game".into()), &[0.0; 5], "en"), Ok("processor 5".into()));
        assert!(there.unwrap().made_do);
        // It ended the process: not on the card, also where another worker
        // has it there by now.
        let mut there = None::<Recognizer<Hears>>;
        assert_eq!(recognize(&mut there, Path::new(""), false, || Ok(()), &[0.0; 5], "en"), Ok("card 5".into()));
        assert_eq!(recognize(&mut there, Path::new(""), true, || Ok(()), &[0.0; 5], "en"), Ok("processor 5".into()));
        assert!(there.unwrap().made_do);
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

    fn say(link: &mut Link, text: &str) -> (Result<(), String>, Vec<f32>) {
        let mut heard = Vec::new();
        let said = link.say(&VoiceChoice::default(), text, &mut |pcm| heard.extend_from_slice(pcm), &mut |_, _| {});
        (said, heard)
    }

    /// The memory runs out in the middle of a sentence: it goes on where it
    /// broke off. Twice, and the reply fails.
    #[test]
    fn a_sentence_that_breaks_off_goes_on_once() {
        let computer = Computer::new("breaks", Limits { idle: Duration::from_secs(60), ..QUICK });
        let mut link = computer.link();
        assert_eq!(say(&mut link, "breaks once"), (Ok(()), [0.5, -0.25].repeat(3)));
        assert_eq!(say(&mut link, "breaks twice"), (Err("out of memory".into()), [0.5, -0.25].repeat(2)));
        let seeds = lock(&computer.models.seeds).clone();
        assert!(seeds.len() == 4 && seeds[0] == seeds[1] && seeds[1] != seeds[2], "{seeds:?}");
    }

    /// The same when the whole process goes with it.
    #[test]
    fn a_sentence_outlives_the_process() {
        let computer = Computer::new("aborts", Limits { idle: Duration::from_secs(60), ..QUICK });
        let path = meeting_path(&computer.dir);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let meeting = Meeting::new(listener.local_addr().unwrap().port());
        meeting.write(&path).unwrap();
        let aborts = std::thread::spawn(move || {
            let mut conn = Conn::accept(listener.accept().unwrap().0, &meeting).unwrap();
            assert!(matches!(conn.next(), Some(Ask::Say { again: false, .. })));
            conn.send(&Answer::Got).unwrap();
            conn.send(&Answer::Audio { pcm: encode(&[0.5, -0.25, 0.5]) }).unwrap();
        });
        assert_eq!(say(&mut computer.link(), "x"), (Ok(()), [0.5, -0.25].repeat(3)));
        aborts.join().unwrap();
        assert_eq!(computer.starts.load(Ordering::SeqCst), 1);
    }

    /// One worker's question ends the process in the middle of another one's
    /// sentence: the sentence goes on, the question is heard on the processor.
    /// When that ends a process too, it fails.
    #[test]
    fn a_question_that_ends_the_process_is_heard_and_the_others_go_on() {
        let computer = Computer::new("both", Limits { idle: Duration::from_secs(60), ..QUICK });
        let path = meeting_path(&computer.dir);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let ask = Ask::Transcribe { pcm: encode(&[0.0; 7]), language: "de".into(), again: false };
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let meeting = Meeting::new(listener.local_addr().unwrap().port());
        meeting.write(&path).unwrap();
        let (told, speaks) = std::sync::mpsc::channel();
        let aborts = std::thread::spawn(move || {
            let mut speaking = Conn::accept(listener.accept().unwrap().0, &meeting).unwrap();
            assert!(matches!(speaking.next(), Some(Ask::Say { again: false, .. })));
            speaking.send(&Answer::Got).unwrap();
            speaking.send(&Answer::Audio { pcm: encode(&[0.5, -0.25, 0.5]) }).unwrap();
            told.send(()).unwrap();
            let mut hearing = Conn::accept(listener.accept().unwrap().0, &meeting).unwrap();
            assert!(matches!(hearing.next(), Some(Ask::Transcribe { again: false, .. })));
            hearing.send(&Answer::Got).unwrap();
        });
        let (mut one, mut other) = (computer.link(), computer.link());
        let sentence = std::thread::spawn(move || say(&mut one, "x"));
        speaks.recv().unwrap();
        assert_eq!(other.ask(&ask, &mut |_| {}), Ok(Answer::Text { text: "de 7 again".into() }));
        assert_eq!(sentence.join().unwrap(), (Ok(()), [0.5, -0.25].repeat(3)));
        aborts.join().unwrap();
        assert_eq!(computer.starts.load(Ordering::SeqCst), 1);

        // Every process ends over it.
        let starts = Arc::new(AtomicU32::new(0));
        let started = starts.clone();
        let mut never = Link::with(
            computer.dir.join("never"),
            Arc::new(move |_| {
                let first = started.fetch_add(1, Ordering::SeqCst) == 0;
                let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
                let meeting = Meeting::new(listener.local_addr().unwrap().port());
                let known = meeting.clone();
                std::thread::spawn(move || {
                    let mut conn = Conn::accept(listener.accept().unwrap().0, &known).unwrap();
                    assert!(matches!(conn.next(), Some(Ask::Transcribe { again, .. }) if again != first));
                    conn.send(&Answer::Got).unwrap();
                });
                Ok(meeting)
            }),
            false,
            Arc::default(),
        );
        assert_eq!(never.ask(&ask, &mut |_| {}), Err("the speech engine ended".into()));
        assert_eq!(starts.load(Ordering::SeqCst), 2, "no third try");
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
        // A card that isn't there now may come back; a driver doesn't.
        let mut gone = Voice::default();
        gone.failed(NotUp::NoCard("gone".into()), 0, now);
        assert_eq!(gone.stands(now), Some(Answer::NoGpu { reason: "gone".into(), retry_ms: Some(millis(NO_CARD_RETRY)) }));
        assert_eq!(gone.stands(now + NO_CARD_RETRY), None);
        let mut none = Voice::default();
        none.failed(NotUp::NoGpu("none".into()), 0, now);
        assert_eq!(none.stands(now + Duration::from_secs(1 << 30)), Some(Answer::NoGpu { reason: "none".into(), retry_ms: None }));
    }
}
