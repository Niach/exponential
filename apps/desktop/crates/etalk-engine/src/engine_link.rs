//! #ARC-46: the speech models live in ONE process per computer
//! ([`crate::engine_host`]), shared by every speech worker of the person
//! (one per paired ARC, the desktop app's, a voice check's). A worker keeps
//! what belongs to its host alone (the microphone and its permission, the
//! output, the VAD, the wake word) and asks for the rest over [`Link`].
//!
//! Whoever needs the models first starts the process and holds its stdin:
//! it ends with its starter, and after a while without speech (that is how
//! the graphics memory is freed). Either way the next request starts a new
//! one, so nobody has to know whether the models are loaded.
//!
//! The way there is a socket on 127.0.0.1. Its port and a secret are in a
//! file only the person can read; both sides prove that they know the
//! secret before anything is said ([`proof`]). On a Mac there is no file
//! ([`SHARED`]): a worker only uses the process it started itself, which
//! tells it both over its stdout.

use std::io::{BufRead, BufReader, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{ChildStdin, Command, Stdio};
use std::sync::{mpsc, Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use etalk::{Event, VoiceChoice};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// Workers and models processes of different builds only meet when they say
/// the same; raise it with every change to [`Ask`] or [`Answer`].
const PROTOCOL: u32 = 1;

/// Worker → models process, one JSON object per line, answered in order.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "t", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub(crate) enum Ask {
    /// Download what listening needs.
    Fetch,
    /// Load the recognizer (its files are there).
    Hear,
    /// `again` = the process ended over it: on the processor.
    Transcribe { pcm: String, language: String, again: bool },
    /// Bring the voice up (a download included). `failures` = how often it
    /// failed for this worker; `now` = the owner asked: skip the backoff.
    Voice { failures: u32, now: bool },
    /// One synthesis call in `voice`; the same `seed` says it the same way.
    /// `again` = it broke off, maybe for lack of graphics memory.
    Say { voice: VoiceChoice, text: String, seed: u64, again: bool },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "t", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub(crate) enum Answer {
    /// The request is being worked on: from here on the process stays until
    /// it is answered.
    Got,
    Progress { received: u64, total: u64 },
    Audio { pcm: String },
    // The last answer to a request is one of these.
    Done,
    /// The recognizer is loaded; `partials` = fast enough for them.
    Hears { partials: bool },
    Text { text: String },
    Speaks { rate: u32, streams: bool },
    /// No usable GPU; tested again in `retry_ms`, if ever.
    NoGpu { reason: String, retry_ms: Option<u64> },
    /// The voice is not up, tried again in `in_ms`; `slow` = nothing failed,
    /// the warm-up was too slow.
    Later { why: String, in_ms: u64, failures: u32, slow: bool },
    /// Other programs leave too little room on the graphics card
    /// ([`crate::gpu_memory`]).
    Busy { why: String },
    Failed { error: String },
}

impl Answer {
    fn is_last(&self) -> bool {
        !matches!(self, Answer::Got | Answer::Progress { .. } | Answer::Audio { .. })
    }
}

pub(crate) fn encode(samples: &[f32]) -> String {
    use base64::Engine as _;
    let bytes: Vec<u8> = samples.iter().flat_map(|sample| sample.to_le_bytes()).collect();
    base64::engine::general_purpose::STANDARD.encode(bytes)
}

pub(crate) fn decode(pcm: &str) -> Result<Vec<f32>, String> {
    use base64::Engine as _;
    let bytes = base64::engine::general_purpose::STANDARD.decode(pcm).map_err(|err| err.to_string())?;
    let (samples, rest) = bytes.as_chunks::<4>();
    if rest.is_empty() { Ok(samples.iter().map(|sample| f32::from_le_bytes(*sample)).collect()) } else { Err("half a sample".into()) }
}

/// Whether the workers of a computer share one models process. Not on a Mac:
/// there the microphone is allowed per app, so what one app hears stays with
/// the processes it started.
pub(crate) const SHARED: bool = cfg!(not(target_os = "macos"));

/// Where a models process of this build can be reached.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct Meeting {
    pub port: u16,
    pub secret: String,
}

/// The [`Meeting`]'s file. Its name carries what two builds must share to
/// use one process: the protocol, the runtime and the models.
pub(crate) fn meeting_path(data_dir: &Path) -> PathBuf {
    let mut hash = Sha256::new();
    if let Some(build) = etalk_crispasr::Build::for_this_machine() {
        hash.update(etalk_crispasr::runtime_dir_of(data_dir, build).to_string_lossy().as_bytes());
    }
    for model in crate::listener::MODELS.iter().chain(&crate::VOICE_MODELS) {
        hash.update(model.sha256.as_bytes());
    }
    let key = hex(&hash.finalize()[..6]);
    etalk::voice_data_dir(data_dir).join(format!("engine-{PROTOCOL}-{key}.json"))
}

impl Meeting {
    pub(crate) fn new(port: u16) -> Self {
        Meeting { port, secret: nonce() }
    }

    fn read(path: &Path) -> Option<Self> {
        serde_json::from_slice(&std::fs::read(path).ok()?).ok()
    }

    /// Readable by the person alone, and never seen half written.
    pub(crate) fn write(&self, path: &Path) -> std::io::Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let fresh = path.with_extension(format!("{}.new", std::process::id()));
        let _ = std::fs::remove_file(&fresh);
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        options.open(&fresh)?.write_all(&serde_json::to_vec(self)?)?;
        std::fs::rename(&fresh, path)
    }

    /// Remove the file, unless it is another process's by now.
    pub(crate) fn remove(&self, path: &Path) {
        if Meeting::read(path).is_some_and(|there| there.secret == self.secret) {
            let _ = std::fs::remove_file(path);
        }
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// 244 random bits.
fn nonce() -> String {
    format!("{}{}", uuid::Uuid::new_v4().simple(), uuid::Uuid::new_v4().simple())
}

/// What `side` answers to show that it knows the secret, for these nonces
/// only.
fn proof(secret: &str, side: &str, asked: &str, answered: &str) -> String {
    hex(&Sha256::digest(format!("exponential speech engine\n{side}\n{secret}\n{asked}\n{answered}")))
}

fn same(one: &str, other: &str) -> bool {
    one.len() == other.len() && one.bytes().zip(other.bytes()).fold(0, |all, (a, b)| all | (a ^ b)) == 0
}

/// How long the other side may take to show who it is, all in all.
const GREETING: Duration = Duration::from_secs(5);
/// The longest line of a greeting: nobody unknown gets more.
const GREETING_LINE: usize = 256;
/// A worker takes its sound at once ([`Link::say`]). One that hangs this long
/// is given up: the voice is everybody's.
const TAKES: Duration = Duration::from_secs(5);

/// Both ends of a connection.
pub(crate) struct Conn {
    reader: BufReader<TcpStream>,
    writer: TcpStream,
    /// The greeting's end.
    until: Instant,
}

impl Conn {
    fn new(stream: TcpStream) -> std::io::Result<Self> {
        stream.set_nodelay(true)?;
        Ok(Conn { reader: BufReader::new(stream.try_clone()?), writer: stream, until: Instant::now() + GREETING })
    }

    fn greeting(&mut self) -> std::io::Result<Vec<String>> {
        let mut line = Vec::new();
        loop {
            let left = self.until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err(std::io::ErrorKind::TimedOut.into());
            }
            self.writer.set_read_timeout(Some(left))?;
            let there = self.reader.fill_buf()?;
            let end = there.iter().position(|byte| *byte == b'\n');
            let taken = end.map_or(there.len(), |end| end + 1);
            line.extend_from_slice(&there[..taken]);
            self.reader.consume(taken);
            if taken == 0 || line.len() > GREETING_LINE {
                return Err(std::io::ErrorKind::InvalidData.into());
            }
            if end.is_some() {
                return Ok(String::from_utf8_lossy(&line).split_whitespace().map(str::to_string).collect());
            }
        }
    }

    fn known(self) -> std::io::Result<Self> {
        self.writer.set_read_timeout(None)?;
        Ok(self)
    }

    /// The worker's side. The process proves itself first: whoever took a
    /// dead one's port gets nothing.
    pub(crate) fn join(meeting: &Meeting) -> std::io::Result<Self> {
        let refused = || std::io::Error::other("not our speech engine");
        let address = SocketAddr::from((Ipv4Addr::LOCALHOST, meeting.port));
        let mut conn = Conn::new(TcpStream::connect_timeout(&address, GREETING)?)?;
        let asked = nonce();
        writeln!(conn.writer, "{asked}")?;
        let line = conn.greeting()?;
        let [answered, theirs] = line.as_slice() else { return Err(refused()) };
        if !same(theirs, &proof(&meeting.secret, "engine", &asked, answered)) {
            return Err(refused());
        }
        writeln!(conn.writer, "{}", proof(&meeting.secret, "worker", &asked, answered))?;
        conn.known()
    }

    /// The models process's side; `None` = a stranger.
    pub(crate) fn accept(stream: TcpStream, meeting: &Meeting) -> Option<Self> {
        let mut conn = Conn::new(stream).ok()?;
        let line = conn.greeting().ok()?;
        let [asked] = line.as_slice() else { return None };
        let answered = nonce();
        writeln!(conn.writer, "{answered} {}", proof(&meeting.secret, "engine", asked, &answered)).ok()?;
        let line = conn.greeting().ok()?;
        let [theirs] = line.as_slice() else { return None };
        if !same(theirs, &proof(&meeting.secret, "worker", asked, &answered)) {
            return None;
        }
        conn.writer.set_write_timeout(Some(TAKES)).ok()?;
        conn.known().ok()
    }

    pub(crate) fn send<T: Serialize>(&mut self, line: &T) -> std::io::Result<()> {
        let mut bytes = serde_json::to_vec(line)?;
        bytes.push(b'\n');
        self.writer.write_all(&bytes)
    }

    /// The next line; `None` = the other side is gone.
    pub(crate) fn next<T: for<'a> Deserialize<'a>>(&mut self) -> Option<T> {
        let mut line = String::new();
        match self.reader.read_line(&mut line) {
            Ok(read) if read > 0 => serde_json::from_str(&line).ok(),
            _ => None,
        }
    }
}

/// How a request ended without an answer.
enum Lost {
    /// Before the process took it: it had just left.
    Early,
    /// While it was worked on: the process crashed or was ended.
    Midway,
}

/// Starts a models process and says where it is.
pub(crate) type Start = Arc<dyn Fn(&Path) -> Result<Meeting, String> + Send + Sync>;

/// What comes before a sentence's end.
enum Part {
    Audio(Vec<f32>),
    Progress(u64, u64),
}

/// A worker's way to the models: one connection, one request at a time.
pub(crate) struct Link {
    data_dir: PathBuf,
    start: Start,
    shared: bool,
    /// The models process this worker started last.
    mine: Arc<Mutex<Option<Meeting>>>,
    conn: Option<Conn>,
}

/// How long a worker waits for another one's start of the process.
const START_TURN: Duration = Duration::from_secs(30);

impl Link {
    pub(crate) fn new(data_dir: PathBuf) -> Self {
        static MINE: OnceLock<Arc<Mutex<Option<Meeting>>>> = OnceLock::new();
        Self::with(data_dir, Arc::new(start_process), SHARED, MINE.get_or_init(Arc::default).clone())
    }

    pub(crate) fn with(data_dir: PathBuf, start: Start, shared: bool, mine: Arc<Mutex<Option<Meeting>>>) -> Self {
        Link { data_dir, start, shared, mine, conn: None }
    }

    fn connect(&self) -> Result<Conn, String> {
        // One start at a time; whoever waited finds the other's process.
        let mut mine = self.mine.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        let _turn = if self.shared {
            let path = meeting_path(&self.data_dir);
            let join = || Meeting::read(&path).and_then(|meeting| Conn::join(&meeting).ok());
            if let Some(conn) = join() {
                return Ok(conn);
            }
            let talk = etalk::voice_data_dir(&self.data_dir);
            let _ = std::fs::create_dir_all(&talk);
            let turn = crate::turn(&talk.join("engine.lock"), START_TURN);
            if let Some(conn) = join() {
                return Ok(conn);
            }
            turn
        } else {
            if let Some(conn) = mine.as_ref().and_then(|meeting| Conn::join(meeting).ok()) {
                return Ok(conn);
            }
            None
        };
        let meeting = mine.insert((self.start)(&self.data_dir)?);
        Conn::join(meeting).map_err(|err| format!("the speech engine did not answer: {err}"))
    }

    fn once(&mut self, ask: &Ask, each: &mut dyn FnMut(Answer)) -> Result<Answer, Result<Lost, String>> {
        if self.conn.is_none() {
            self.conn = Some(self.connect().map_err(Err)?);
        }
        let conn = self.conn.as_mut().expect("connected above");
        if conn.send(ask).is_err() {
            return Err(Ok(Lost::Early));
        }
        let mut got = false;
        loop {
            match conn.next::<Answer>() {
                Some(Answer::Got) => got = true,
                Some(answer) if answer.is_last() => return Ok(answer),
                Some(answer) => each(answer),
                None => return Err(Ok(if got { Lost::Midway } else { Lost::Early })),
            }
        }
    }

    /// Ask, starting the process when there is none; `each` gets what comes
    /// before the last answer. A process that left meanwhile is replaced
    /// unnoticed. One that ended over the request itself is an error, except
    /// for a transcription, which can be lost to what another worker asked:
    /// once more, on the processor. (A process that fell back to the processor
    /// by itself and ended there has it asked twice there, never more.)
    pub(crate) fn ask(&mut self, ask: &Ask, each: &mut dyn FnMut(Answer)) -> Result<Answer, String> {
        let mut second = None;
        for _ in 0..3 {
            match self.once(second.as_ref().unwrap_or(ask), each) {
                Ok(answer) => return Ok(answer),
                Err(Err(err)) => return Err(err),
                Err(Ok(lost)) => {
                    self.conn = None;
                    if matches!(lost, Lost::Midway) {
                        match ask {
                            Ask::Transcribe { pcm, language, .. } if second.is_none() => {
                                second = Some(Ask::Transcribe { pcm: pcm.clone(), language: language.clone(), again: true });
                            }
                            _ => break,
                        }
                    }
                }
            }
        }
        Err("the speech engine ended".into())
    }

    /// [`Ask::Say`], and once more when it breaks off, also with the whole
    /// process (the runtime aborts when the graphics memory runs out): it is
    /// said the same way, so what `on_audio` had is left out and it goes on
    /// where it was.
    ///
    /// `on_audio` may take as long as the sound plays. The process must not
    /// wait for that, as it speaks for the others too: what it makes is taken
    /// at once and kept here, a sentence at most.
    pub(crate) fn say(&mut self, voice: &VoiceChoice, text: &str, on_audio: &mut dyn FnMut(&[f32]), progress: &mut dyn FnMut(u64, u64)) -> Result<(), String> {
        let (taken, parts) = mpsc::channel();
        std::thread::scope(|scope| {
            let saying = std::thread::Builder::new()
                .name("speech-taken".into())
                .spawn_scoped(scope, move || self.take(voice, text, &taken))
                .map_err(|err| err.to_string())?;
            for part in parts {
                match part {
                    Part::Audio(pcm) => on_audio(&pcm),
                    Part::Progress(received, total) => progress(received, total),
                }
            }
            saying.join().unwrap_or_else(|_| Err("the speech engine's answer was lost".into()))
        })
    }

    fn take(&mut self, voice: &VoiceChoice, text: &str, to: &mpsc::Sender<Part>) -> Result<(), String> {
        let seed = uuid::Uuid::new_v4().as_u64_pair().0;
        let mut heard = 0usize;
        for again in [false, true] {
            let ask = Ask::Say { voice: voice.clone(), text: text.into(), seed, again };
            let (mut at, mut unreadable) = (0, None);
            let last = self.ask(&ask, &mut |answer| match answer {
                Answer::Audio { pcm } => match decode(&pcm) {
                    Ok(mut pcm) => {
                        let known = heard.saturating_sub(at).min(pcm.len());
                        at += pcm.len();
                        heard = heard.max(at);
                        if known < pcm.len() {
                            pcm.drain(..known);
                            let _ = to.send(Part::Audio(pcm));
                        }
                    }
                    Err(err) => unreadable = Some(err),
                },
                Answer::Progress { received, total } => _ = to.send(Part::Progress(received, total)),
                _ => {}
            });
            let why = match (last, unreadable) {
                (_, Some(err)) => return Err(err),
                (Ok(Answer::Done), None) => return Ok(()),
                // The voice isn't up, and that has its own time to try again.
                (Ok(Answer::Later { why, .. } | Answer::NoGpu { reason: why, .. } | Answer::Busy { why }), _) => return Err(why),
                (Ok(Answer::Failed { error: why }) | Err(why), _) => why,
                (Ok(other), _) => return Err(format!("an unexpected answer: {other:?}")),
            };
            if again {
                return Err(why);
            }
            eprintln!("a sentence broke off, once more: {}", crate::scrub(&why, text));
        }
        unreachable!("the second time returns")
    }
}

/// The models process this one started, held by its stdin: it ends when
/// this closes, so also with this process, however that ends.
static STARTED: Mutex<Option<ChildStdin>> = Mutex::new(None);

/// What `CUDA_VISIBLE_DEVICES` was before [`hide_gpu`].
static CUDA_DEVICES: OnceLock<Option<std::ffi::OsString>> = OnceLock::new();
const CUDA_ENV: &str = "CUDA_VISIBLE_DEVICES";

/// A worker runs only the VAD, on the CPU: its CUDA runtime must not even
/// open the card, which alone would take some hundred MB there. Called
/// before the worker's first thread.
pub(crate) fn hide_gpu() {
    CUDA_DEVICES.get_or_init(|| std::env::var_os(CUDA_ENV));
    // SAFETY: no other thread runs yet.
    unsafe { std::env::set_var(CUDA_ENV, "-1") };
}

/// How long a new process may take until it can be asked (it loads nothing
/// before).
const START: Duration = Duration::from_secs(20);

fn start_process(data_dir: &Path) -> Result<Meeting, String> {
    let failed = |err: std::io::Error| format!("the speech engine did not start: {err}");
    // Linux: this very program, also when an update replaced its file.
    let exe = if cfg!(target_os = "linux") { PathBuf::from("/proc/self/exe") } else { std::env::current_exe().map_err(failed)? };
    let mut command = Command::new(exe);
    match CUDA_DEVICES.get() {
        Some(Some(devices)) => _ = command.env(CUDA_ENV, devices),
        Some(None) => _ = command.env_remove(CUDA_ENV),
        None => {}
    }
    let mut child = command
        .arg(etalk::ENGINE_MARKER)
        .arg(etalk::DATA_DIR_FLAG)
        .arg(data_dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .map_err(failed)?;
    let stdin = child.stdin.take();
    let stdout = child.stdout.take().expect("piped");
    let (up, is_up) = mpsc::channel();
    std::thread::Builder::new()
        .name("speech-engine".into())
        .spawn(move || {
            for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                if let Ok(meeting) = serde_json::from_str::<Meeting>(&line) {
                    let _ = up.send(meeting);
                } else if let Ok(event @ Event::Panicked { .. }) = serde_json::from_str(&line) {
                    // Its panics are this worker's to report.
                    crate::emit(&event);
                }
            }
            match child.wait() {
                Ok(status) if status.success() => {}
                Ok(status) => eprintln!("the speech engine ended: {status}"),
                Err(err) => eprintln!("the speech engine ended: {err}"),
            }
        })
        .map_err(failed)?;
    *STARTED.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = stdin;
    let started = Instant::now();
    let meeting = is_up.recv_timeout(START).map_err(|_| "the speech engine did not start".to_string())?;
    eprintln!("speech engine started in {} ms", started.elapsed().as_millis());
    Ok(meeting)
}
