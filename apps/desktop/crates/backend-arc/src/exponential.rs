//! Exponential's Assistant as the ARC's agent (#ARC-63): what the person
//! says goes into their own Assistant chat, through the Exponential that is
//! signed in on this computer, and the chat's answer is spoken.
//!
//! Everything goes through the key holder on this computer (the desktop app
//! or the daemon), which encrypts and decrypts (`coding::client_mcp`).
//!
//! A message is never sent twice by itself: after a send that may or may not
//! have arrived, the chat is read until the message shows up in it, and
//! otherwise the ARC says that it didn't arrive.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use api::accounts::{Account, AuthStore};
use api::ApiError;
use coding::client_mcp::{running_endpoint, Endpoint};
use runner_core::backends::Registry;
use serde_json::{json, Value};

use crate::agent::{Agent, AgentEvent};
use crate::speech::Emit;
use crate::trouble::Trouble;

/// How often the chat is read for the answer, and after [`SLOW_AFTER`].
pub const POLL: Duration = Duration::from_millis(500);
pub const SLOW_POLL: Duration = Duration::from_secs(1);
pub const SLOW_AFTER: Duration = Duration::from_secs(30);
/// One call's patience.
const CALL: Duration = Duration::from_secs(15);
/// After a send with an unclear end, how long the chat is read for the
/// message: it can still land after the call was given up.
pub const CHECK: Duration = Duration::from_secs(12);
/// How long the Assistant may take to take the message. Below the hub's
/// [`crate::hub::FIRST_SIGN`], which would say less.
pub const TAKE: Duration = Duration::from_secs(40);
/// How long it may work on the answer. Below [`crate::hub::SILENCE`].
pub const WORK: Duration = Duration::from_secs(240);
/// A turn that ended without a word (the text can be a moment behind).
const WORDLESS: Duration = Duration::from_secs(5);
/// The messages read at once.
const READ: u32 = 12;

/// Where Exponential stands on this computer, from its files only: nothing
/// is asked of a server.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Standing {
    SignedOut,
    /// Signed in, its service isn't up yet.
    Starting,
    /// This computer waits for approval, with this code.
    Approve(String),
    Ready,
}

/// The person's account on this computer.
struct Found {
    auth: Arc<AuthStore>,
    account: Account,
    endpoint: Option<Endpoint>,
}

/// The signed-in account, one with a running key holder first. `machine_dir`
/// keeps the desktop app's and the first backend's accounts, the other
/// Exponential backends have dirs of their own.
fn find(machine_dir: &Path) -> Option<Found> {
    let mut dirs: Vec<PathBuf> = vec![machine_dir.to_path_buf()];
    if let Ok(Some(registry)) = Registry::load(machine_dir) {
        for entry in registry.backends.iter().filter(|e| e.kind != "arc") {
            let dir = Registry::data_dir_of(entry, machine_dir);
            if !dirs.contains(&dir) {
                dirs.push(dir);
            }
        }
    }
    let mut idle = None;
    for dir in dirs {
        let auth = AuthStore::load(dir.clone());
        for account in auth.signed_in_accounts().into_iter().filter(|a| !a.is_local()) {
            let endpoint = running_endpoint(&dir, &account.id);
            let found = Found {
                auth: auth.clone(),
                account,
                endpoint,
            };
            if found.endpoint.is_some() {
                return Some(found);
            }
            idle.get_or_insert(found);
        }
    }
    idle
}

pub fn standing(machine_dir: &Path) -> Standing {
    match find(machine_dir) {
        None => Standing::SignedOut,
        Some(Found { endpoint: None, .. }) => Standing::Starting,
        Some(Found {
            endpoint: Some(endpoint),
            ..
        }) => match endpoint.waiting {
            Some(code) => Standing::Approve(code),
            None => Standing::Ready,
        },
    }
}

/// A call that gave no result.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CallError {
    /// Certainly nothing was sent.
    NotSent { trouble: Trouble, error: String },
    /// It may have been carried out.
    Unclear(String),
}

/// Exponential as the agent needs it.
pub trait Desk: Send {
    /// One tool call through the key holder on this computer.
    fn call(&self, tool: &str, args: &Value) -> Result<Value, CallError>;
    /// The id of the person's Assistant, made if they have none yet: only
    /// once they chose Exponential to answer.
    fn assistant(&self) -> Result<Option<String>, CallError>;
}

/// The Exponential on this computer.
pub struct LocalDesk {
    pub machine_dir: PathBuf,
}

impl LocalDesk {
    fn found(&self) -> Result<(Found, Endpoint), CallError> {
        let off = |trouble, error: &str| CallError::NotSent {
            trouble,
            error: error.into(),
        };
        let found = find(&self.machine_dir).ok_or_else(|| off(Trouble::ExponentialSignIn, "no signed-in account"))?;
        let Some(endpoint) = found.endpoint.clone() else {
            return Err(off(Trouble::ExponentialOff, "no key holder runs"));
        };
        if endpoint.waiting.is_some() {
            return Err(off(Trouble::ExponentialApprove, "the install waits for approval"));
        }
        Ok((found, endpoint))
    }

    /// The signed-in account's id and a tRPC client with its sign-in (the
    /// app host's writes, #ARC-67).
    pub fn trpc(&self) -> Result<(String, api::TrpcClient), CallError> {
        let (found, _) = self.found()?;
        let trpc = api::TrpcClient::new(&found.account.instance_url, found.auth.token_provider(&found.account.id));
        Ok((found.account.user_id.clone(), trpc))
    }
}

/// What the tool's own refusal means: the key holder names every refusal
/// that came before anything left this computer.
fn refusal(message: String) -> CallError {
    let not_sent = ["Nothing was sent", "Nothing left this device", "was not sent"];
    if message.contains("waits for approval") {
        CallError::NotSent {
            trouble: Trouble::ExponentialApprove,
            error: message,
        }
    } else if not_sent.iter().any(|s| message.contains(s)) {
        CallError::NotSent {
            trouble: Trouble::NotArrived,
            error: message,
        }
    } else {
        CallError::Unclear(message)
    }
}

impl Desk for LocalDesk {
    fn call(&self, tool: &str, args: &Value) -> Result<Value, CallError> {
        let (_, endpoint) = self.found()?;
        api::mcp_tools::call_tool_at_within(&endpoint.upstream(), tool, args, CALL).map_err(|e| match e {
            ApiError::Http { message, .. } => refusal(message),
            e => CallError::Unclear(e.to_string()),
        })
    }

    fn assistant(&self) -> Result<Option<String>, CallError> {
        let (found, _) = self.found()?;
        let trpc = api::TrpcClient::new(&found.account.instance_url, found.auth.token_provider(&found.account.id));
        api::agents::ensure_assistant(&trpc, None)
            .map(|agent| agent.map(|a| a.id))
            .map_err(|e| CallError::Unclear(e.to_string()))
    }
}

/// One message of the chat.
#[derive(Debug, Clone, PartialEq)]
struct Message {
    id: String,
    /// The person's; else the Assistant's.
    mine: bool,
    body: String,
    card: Option<Value>,
    answered: bool,
    /// When the Assistant took it.
    consumed: Option<String>,
}

/// The chat as it is now.
#[derive(Debug, Clone, Default, PartialEq)]
struct Chat {
    busy: bool,
    /// When its last turn ended.
    rested: Option<String>,
    messages: Vec<Message>,
}

impl Chat {
    fn parse(v: &Value) -> Chat {
        let text = |v: &Value| v.as_str().unwrap_or_default().to_string();
        let messages = v["messages"].as_array().map(Vec::as_slice).unwrap_or_default();
        Chat {
            busy: v["root"]["busy"] == true,
            rested: v["root"]["lastTurnAt"].as_str().map(str::to_string),
            messages: messages
                .iter()
                // Another session's report in this chat is no answer.
                .filter(|m| m["authorSessionId"].is_null())
                .filter(|m| m["authorKind"] == "user" || m["authorKind"] == "agent")
                // Not decrypted yet: it isn't there yet.
                .filter(|m| m["body"] != coding::sealing::LOCKED_TEXT)
                .map(|m| Message {
                    id: text(&m["id"]),
                    mine: m["authorKind"] == "user",
                    body: text(&m["body"]),
                    card: Some(m["card"].clone()).filter(Value::is_object),
                    answered: !m["answeredAt"].is_null(),
                    consumed: m["consumedAt"].as_str().map(str::to_string),
                })
                .collect(),
        }
    }

    /// Every message as it was, to see what a turn added **or changed**: an
    /// answer to two messages is one row, older than the second of them.
    fn mark(&self) -> HashMap<String, (String, bool)> {
        self.messages
            .iter()
            .map(|m| (m.id.clone(), (m.body.clone(), m.card.is_some())))
            .collect()
    }
}

/// The turn the chat is read for.
struct Waiting {
    turn: u32,
    session: String,
    /// The person's message; `None` = its send had an unclear end.
    message: Option<String>,
    words: String,
    before: HashMap<String, (String, bool)>,
    /// The chat was at rest: this message started the Assistant's turn, so
    /// a cancel may stop it.
    ours: bool,
    began: Instant,
    sent: Instant,
    taken: Option<Instant>,
    /// The Assistant was seen at work since it took the message.
    worked: bool,
    /// When its last turn before this one ended.
    rested: Option<String>,
    /// What it wrote before it took the message: about something else, as a
    /// rule.
    aside: HashMap<String, (String, bool)>,
    first: Option<Instant>,
    /// Since when the Assistant is done and said nothing.
    done: Option<Instant>,
    /// The question told to the ARC.
    asked: Option<String>,
    last: String,
    next: Instant,
}

impl Waiting {
    /// The chat for the log when an answer is missing: ids and times, to
    /// find them in the daemon's log and on the server. Never its words.
    fn seen(&self, chat: &Chat) -> String {
        let last: Vec<String> = chat
            .messages
            .iter()
            .rev()
            .take(4)
            .map(|m| {
                let who = if m.mine { "person" } else { "agent" };
                let changed = self.before.get(&m.id) != Some(&(m.body.clone(), m.card.is_some()));
                format!(
                    "{who} {}{} {} chars, taken {}",
                    m.id,
                    if changed { " (new)" } else { "" },
                    m.body.chars().count(),
                    m.consumed.as_deref().unwrap_or("never"),
                )
            })
            .collect();
        format!(
            "session {}, message {}, busy {}, last turn ended {}, newest first: {}",
            self.session,
            self.message.as_deref().unwrap_or("unknown"),
            chat.busy,
            chat.rested.as_deref().unwrap_or("never"),
            last.join("; "),
        )
    }
}

enum Job {
    Prompt { epoch: u64, turn: u32, text: String },
    Answer { ask: String, option: u32 },
    Interrupt,
    Reset,
}

/// The person's Assistant. A thread of its own does the calls.
pub struct ExponentialAgent {
    jobs: Option<flume::Sender<Job>>,
    thread: Option<JoinHandle<()>>,
    /// Counts the resets: nothing from before one is emitted.
    epoch: Arc<Mutex<u64>>,
}

impl ExponentialAgent {
    pub fn new(desk: Box<dyn Desk>, emit: Emit<AgentEvent>) -> Self {
        let (jobs, rx) = flume::unbounded();
        let epoch = Arc::<Mutex<u64>>::default();
        let mut runner = Runner {
            desk,
            emit,
            epoch: epoch.clone(),
            mine: 0,
            assistant: None,
            waiting: None,
        };
        let thread = std::thread::Builder::new()
            .name("arc-exponential".into())
            .spawn(move || runner.run(&rx))
            .map_err(|e| log::error!("arc: the Assistant's thread: {e}"))
            .ok();
        ExponentialAgent {
            jobs: Some(jobs),
            thread,
            epoch,
        }
    }

    fn send(&self, job: Job) {
        if let Some(jobs) = &self.jobs {
            let _ = jobs.send(job);
        }
    }
}

impl Agent for ExponentialAgent {
    fn prompt(&mut self, turn: u32, text: &str) {
        let epoch = *self.epoch.lock().unwrap();
        let text = text.to_string();
        self.send(Job::Prompt { epoch, turn, text });
    }

    fn answer(&mut self, ask: &str, option: u32) {
        let ask = ask.to_string();
        self.send(Job::Answer { ask, option });
    }

    fn interrupt(&mut self) {
        self.send(Job::Interrupt);
    }

    fn reset(&mut self) {
        *self.epoch.lock().unwrap() += 1;
        self.send(Job::Reset);
    }
}

impl Drop for ExponentialAgent {
    fn drop(&mut self) {
        self.reset();
        self.jobs = None;
        // A call that runs ends by itself ([`CALL`]): don't wait for it.
        drop(self.thread.take());
    }
}

struct Runner {
    desk: Box<dyn Desk>,
    emit: Emit<AgentEvent>,
    epoch: Arc<Mutex<u64>>,
    /// The epoch of the turn at hand.
    mine: u64,
    assistant: Option<String>,
    waiting: Option<Waiting>,
}

/// Ends a turn: why the ARC gets no answer, and for the log.
type Failure = (Trouble, String);

impl Runner {
    fn run(&mut self, jobs: &flume::Receiver<Job>) {
        loop {
            let job = match &self.waiting {
                Some(w) => match jobs.recv_deadline(w.next) {
                    Ok(job) => Some(job),
                    Err(flume::RecvTimeoutError::Timeout) => None,
                    Err(flume::RecvTimeoutError::Disconnected) => return,
                },
                None => match jobs.recv() {
                    Ok(job) => Some(job),
                    Err(_) => return,
                },
            };
            match job {
                Some(Job::Prompt { epoch, turn, text }) => {
                    self.mine = epoch;
                    self.waiting = None;
                    if self.live() {
                        let sent = self.prompt(turn, &text);
                        self.settle(turn, sent);
                    }
                }
                Some(Job::Answer { ask, option }) => self.answer(&ask, option),
                Some(Job::Interrupt) => self.interrupt(),
                Some(Job::Reset) => self.waiting = None,
                None => self.look(),
            }
        }
    }

    fn live(&self) -> bool {
        *self.epoch.lock().unwrap() == self.mine
    }

    fn emit(&self, e: AgentEvent) {
        if self.live() {
            (self.emit)(e);
        }
    }

    /// A failure ends the turn.
    fn settle(&mut self, turn: u32, result: Result<(), Failure>) {
        if let Err((trouble, error)) = result {
            self.waiting = None;
            self.emit(AgentEvent::Failed { turn, trouble, error });
        }
    }

    /// A read before the send: nothing was sent whatever happens.
    fn before<T>(result: Result<T, CallError>) -> Result<T, Failure> {
        result.map_err(|e| match e {
            CallError::NotSent { trouble, error } => (trouble, error),
            CallError::Unclear(error) => (Trouble::NotArrived, error),
        })
    }

    /// The Assistant's chat, `None` before its first message.
    fn session(&self, assistant: &str) -> Result<Option<String>, CallError> {
        let agent = self
            .desk
            .call("exponential_agents", &json!({ "op": "get", "id": assistant }))?;
        Ok(agent["rootSessionId"].as_str().map(str::to_string))
    }

    fn read(&self, session: &str) -> Result<Chat, CallError> {
        let args = json!({ "op": "get", "id": session, "messages": READ });
        Ok(Chat::parse(&self.desk.call("exponential_sessions", &args)?))
    }

    fn prompt(&mut self, turn: u32, text: &str) -> Result<(), Failure> {
        let words = text.trim().to_string();
        let began = Instant::now();
        let assistant = match &self.assistant {
            Some(id) => id.clone(),
            None => Self::before(self.desk.assistant())?
                .ok_or((Trouble::ExponentialOff, "no device for an Assistant".to_string()))?,
        };
        let session = match Self::before(self.session(&assistant)) {
            Ok(session) => session,
            Err(e) => {
                // Perhaps another account's by now.
                self.assistant = None;
                return Err(e);
            }
        };
        self.assistant = Some(assistant.clone());
        let chat = match &session {
            Some(id) => Self::before(self.read(id))?,
            None => Chat::default(),
        };
        // Cancelled meanwhile.
        if !self.live() {
            return Ok(());
        }
        let sent = self.send_spoken(&assistant, &words);
        let now = Instant::now();
        let mut waiting = Waiting {
            turn,
            session: session.clone().unwrap_or_default(),
            message: None,
            words,
            before: chat.mark(),
            ours: !chat.busy,
            began,
            sent: now,
            taken: None,
            worked: false,
            rested: chat.rested.clone(),
            aside: HashMap::new(),
            first: None,
            done: None,
            asked: None,
            last: String::new(),
            next: now + POLL,
        };
        match sent {
            Ok(v) => {
                let id = |k: &str| v[k].as_str().map(str::to_string);
                let (Some(session), Some(message)) = (id("sessionId"), id("messageId")) else {
                    return Err((Trouble::MaybeArrived, "the send's answer names no message".into()));
                };
                if waiting.session != session {
                    waiting.before.clear();
                }
                (waiting.session, waiting.message) = (session, Some(message));
                log::info!(
                    "arc: turn {turn} in Exponential: sent after {} ms",
                    began.elapsed().as_millis()
                );
            }
            Err(CallError::NotSent { trouble, error }) => return Err((trouble, error)),
            Err(CallError::Unclear(error)) => {
                log::warn!("arc: turn {turn} in Exponential: the send had an unclear end ({error}); reading the chat");
                let message = self.check(&mut waiting)?;
                waiting.message = Some(message);
            }
        }
        self.waiting = Some(waiting);
        Ok(())
    }

    /// Sends the person's words marked as spoken on an ARC (#ARC-66: the
    /// Assistant gets the ARC skill for the turn). A server from before the
    /// mark refuses the field before it posts anything: then the words go
    /// once more without it, so speaking never breaks over the mark.
    fn send_spoken(&self, assistant: &str, words: &str) -> Result<Value, CallError> {
        let args = json!({ "agentId": assistant, "text": words, "via": domain::arc_skill::VIA_ARC });
        match self.desk.call("exponential_sessions_send", &args) {
            Err(e) if refuses_via(&e) => {
                log::info!("arc: the server doesn't take the ARC mark yet; sent without it");
                let args = json!({ "agentId": assistant, "text": words });
                self.desk.call("exponential_sessions_send", &args)
            }
            sent => sent,
        }
    }

    /// Reads the chat for a message whose send had an unclear end.
    fn check(&mut self, w: &mut Waiting) -> Result<String, Failure> {
        let until = Instant::now() + CHECK;
        let mut read = false;
        loop {
            if w.session.is_empty() {
                let assistant = self.assistant.clone().unwrap_or_default();
                match self.session(&assistant) {
                    Ok(Some(session)) => w.session = session,
                    // No chat, so no message in it.
                    Ok(None) => read = true,
                    Err(_) => read = false,
                }
            }
            if !w.session.is_empty() {
                match self.read(&w.session) {
                    Ok(chat) => {
                        read = true;
                        let found = chat
                            .messages
                            .iter()
                            .find(|m| m.mine && m.body.trim() == w.words && !w.before.contains_key(&m.id));
                        if let Some(m) = found {
                            log::info!("arc: turn {} in Exponential: the message is in the chat", w.turn);
                            return Ok(m.id.clone());
                        }
                    }
                    Err(_) => read = false,
                }
            }
            if Instant::now() >= until || !self.live() {
                return Err(if read {
                    (Trouble::NotArrived, "the message is not in the chat".into())
                } else {
                    (Trouble::MaybeArrived, "the chat could not be read".into())
                });
            }
            std::thread::sleep(POLL);
        }
    }

    /// Reads the chat for the answer.
    fn look(&mut self) {
        let Some(mut w) = self.waiting.take() else { return };
        if !self.live() {
            return;
        }
        let turn = w.turn;
        let chat = self.read(&w.session);
        let now = Instant::now();
        w.next = now
            + if now - w.sent > SLOW_AFTER {
                SLOW_POLL
            } else {
                POLL
            };
        let seen = chat.as_ref().map_or_else(|e| format!("the chat can't be read: {e:?}"), |c| w.seen(c));
        let result = match chat {
            Ok(chat) => self.on_chat(&mut w, &chat, now),
            // The next read may work.
            Err(e) => {
                log::debug!("arc: turn {turn} in Exponential: {e:?}");
                Ok(false)
            }
        };
        let late = match (w.asked.is_some(), w.taken) {
            // The person takes their time.
            (true, _) => None,
            (_, None) if now - w.sent > TAKE => Some((Trouble::AssistantAway, format!("nobody took the message; {seen}"))),
            (_, Some(t)) if now - t > WORK => Some((Trouble::StillWorking, format!("no answer in time; {seen}"))),
            _ => None,
        };
        match (result, late) {
            (Ok(true), _) => {}
            (Ok(false), None) => self.waiting = Some(w),
            (Ok(false), Some(failure)) | (Err(failure), _) => self.settle(turn, Err(failure)),
        }
    }

    /// Whether the turn is over.
    fn on_chat(&mut self, w: &mut Waiting, chat: &Chat, now: Instant) -> Result<bool, Failure> {
        let consumed = chat
            .messages
            .iter()
            .find(|m| Some(&m.id) == w.message.as_ref())
            .and_then(|m| m.consumed.as_ref());
        if consumed.is_some() && w.taken.is_none() {
            w.taken = Some(now);
            self.emit(AgentEvent::Working);
        }
        let new: Vec<&Message> = chat
            .messages
            .iter()
            .filter(|m| !m.mine && w.before.get(&m.id) != Some(&(m.body.clone(), m.card.is_some())))
            .collect();
        if new.iter().any(|m| coding::doctor::is_signed_out_message(&m.body)) {
            return Err((Trouble::AssistantSignIn, "the Assistant has no sign-in to run on".into()));
        }
        // A question it waits on.
        let open = new.iter().find(|m| {
            let kind = m.card.as_ref().map(|c| c["kind"].as_str().unwrap_or_default());
            !m.answered && matches!(kind, Some("question" | "plan"))
        });
        if let Some(m) = open {
            if w.asked.as_ref() == Some(&m.id) {
                return Ok(false);
            }
            let options = options(m.card.as_ref().expect("a card"));
            if options.is_empty() {
                return Err((Trouble::AssistantAsks, "a card the ARC can't show".into()));
            }
            let card = m.card.as_ref().expect("a card");
            w.asked = Some(m.id.clone());
            self.emit(AgentEvent::Ask {
                ask: m.id.clone(),
                text: plain(card["question"].as_str().unwrap_or(&m.body)),
                options,
            });
            return Ok(false);
        }
        w.asked = None;
        if consumed.is_none() {
            w.aside = chat.mark();
        }
        let is_aside = |m: &&&Message| w.aside.get(&m.id) == Some(&(m.body.clone(), m.card.is_some()));
        // Its answer can land just before the mark that it took the message.
        let only_asides = new.iter().all(|m| is_aside(&m));
        let answer: Vec<&Message> = new.iter().copied().filter(|m| only_asides || !is_aside(&m)).collect();
        let text = answer
            .iter()
            .map(|m| match (&m.card, m.body.trim()) {
                (Some(card), "") => card["title"].as_str().unwrap_or_default().trim(),
                (_, body) => body,
            })
            .filter(|t| !t.is_empty())
            .collect::<Vec<_>>()
            .join("\n\n");
        if text != w.last {
            w.last = text.clone();
            w.first.get_or_insert(now);
            self.emit(AgentEvent::Working);
        }
        // The text can still change until the turn is finished.
        w.worked |= w.taken.is_some() && chat.busy;
        // At rest is not finished: for a moment after a start the message is
        // taken and the Assistant not at work yet. Both times are the server's.
        let ended =
            w.worked || consumed.is_some_and(|at| chat.rested.as_ref() >= Some(at) && chat.rested > w.rested);
        if w.taken.is_none() || chat.busy || !ended {
            w.done = None;
            return Ok(false);
        }
        let done = *w.done.get_or_insert(now);
        if text.is_empty() {
            return if now - done < WORDLESS {
                Ok(false)
            } else {
                Err((Trouble::NoWords, format!("the turn ended without an answer; {}", w.seen(chat))))
            };
        }
        let ms = |t: Option<Instant>| t.map_or(0, |t| (t - w.began).as_millis());
        log::info!(
            "arc: turn {} in Exponential: taken after {} ms, first text after {} ms, finished after {} ms",
            w.turn,
            ms(w.taken),
            ms(w.first),
            ms(Some(done)),
        );
        // #ARC-66: the answer's screen, when it fits the round ARC.
        if let Some(surface) = drawing(&answer) {
            self.emit(AgentEvent::Show(surface));
        }
        self.emit(AgentEvent::Reply {
            turn: w.turn,
            text: plain(&text),
        });
        Ok(true)
    }

    fn answer(&mut self, ask: &str, option: u32) {
        let Some(mut w) = self.waiting.take() else { return };
        let turn = w.turn;
        let result = (|| {
            let chat = Self::before(self.read(&w.session))?;
            let card = chat.messages.iter().find(|m| m.id == ask && !m.answered);
            let label = card
                .and_then(|m| options(m.card.as_ref()?).into_iter().nth(option as usize))
                // Answered in Exponential meanwhile: its answer comes.
                .filter(|_| w.asked.as_deref() == Some(ask));
            let (before, rested) = (chat.mark(), chat.rested.clone());
            if let Some(label) = label {
                let args = json!({
                    "sessionId": w.session,
                    "answer": { "messageId": ask, "answers": [label] },
                });
                // The first answer wins: a second one changes nothing.
                match self.desk.call("exponential_sessions_send", &args) {
                    Ok(_) => {}
                    Err(CallError::NotSent { trouble, error }) => return Err((trouble, error)),
                    Err(CallError::Unclear(error)) => return Err((Trouble::MaybeArrived, error)),
                }
            }
            let now = Instant::now();
            (w.before, w.rested, w.asked, w.last) = (before, rested, None, String::new());
            (w.taken, w.worked, w.done, w.next) = (Some(now), false, None, now + POLL);
            Ok(w)
        })();
        match result {
            Ok(w) => self.waiting = Some(w),
            Err(failure) => self.settle(turn, Err(failure)),
        }
    }

    /// The person cancelled: stop the Assistant, unless it was at work on
    /// something else when they asked.
    fn interrupt(&mut self) {
        let Some(w) = self.waiting.take().filter(|w| w.ours) else {
            return;
        };
        let args = json!({ "sessionId": w.session, "stop": true });
        if let Err(e) = self.desk.call("exponential_sessions_send", &args) {
            log::debug!("arc: stop the Assistant: {e:?}");
        }
    }
}

/// Whether a send was refused for its `via` alone: a server from before
/// #ARC-66 checks its input strictly, before anything is posted.
fn refuses_via(e: &CallError) -> bool {
    let (CallError::NotSent { error: text, .. } | CallError::Unclear(text)) = e;
    text.contains("via") && ["nrecognized", "unknown", "Unknown"].iter().any(|s| text.contains(s))
}

/// #ARC-66: the newest `exponential_show` surface of the answer that the
/// round ARC can show (`Display::check_drawing`); a misfit is only spoken.
fn drawing(answer: &[&Message]) -> Option<arc_core::bridge::Surface> {
    let card = answer.iter().rev().find_map(|m| {
        let card = m.card.as_ref()?;
        (card["kind"] == "surface" && card["surface"].is_object()).then_some(card)
    })?;
    let surface = match serde_json::from_value::<arc_core::bridge::Surface>(card["surface"].clone()) {
        Ok(surface) => surface,
        Err(e) => {
            log::info!("arc: the answer's card is no surface for the ARC: {e}");
            return None;
        }
    };
    match arc_display::Display::check_drawing(&surface) {
        Ok(()) => Some(surface),
        Err(e) => {
            log::info!("arc: the answer's card doesn't fit the ARC, only its words go out: {e}");
            None
        }
    }
}

/// The labels of a question with one answer; none = the ARC can't ask it.
fn options(card: &Value) -> Vec<String> {
    if card["kind"] != "question" || card["multi"] == true {
        return vec![];
    }
    let rows = card["options"].as_array().map(Vec::as_slice).unwrap_or_default();
    rows.iter()
        .filter_map(|o| o["label"].as_str().or(o.as_str()))
        .map(str::to_string)
        .collect()
}

/// A chat message as it is shown on the ARC and said: no Markdown, links as
/// their words.
fn plain(body: &str) -> String {
    domain::chats::plain_line(body)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A chat whose Assistant does what the test says.
    #[derive(Default)]
    struct World {
        messages: Vec<Value>,
        busy: bool,
        /// The server's clock: one step per change.
        clock: u32,
        rested: Option<String>,
        chat: bool,
        sends: Vec<Value>,
        made: u32,
        /// What the next send does.
        send: Send_,
        reads_fail: bool,
        /// Reads until a late message lands.
        lands_in: Option<(u32, String)>,
    }

    #[derive(Default, Clone, Copy, PartialEq)]
    enum Send_ {
        #[default]
        Works,
        /// Lands, and the answer is lost.
        Lost,
        /// Lands only a few reads later.
        Late,
        /// Never lands.
        Gone,
        Refused,
        /// A server from before the ARC mark: refuses `via`.
        NoVia,
    }

    #[derive(Clone, Default)]
    struct Fake(Arc<Mutex<World>>);

    impl World {
        fn user(&mut self, text: &str) -> String {
            let id = format!("u{}", self.messages.len());
            self.messages.push(json!({ "id": id, "authorKind": "user", "body": text }));
            self.chat = true;
            id
        }

        fn agent(&mut self, text: &str, card: Value) {
            let id = format!("a{}", self.messages.len());
            self.messages
                .push(json!({ "id": id, "authorKind": "agent", "body": text, "card": card }));
        }

        fn now(&mut self) -> String {
            self.clock += 1;
            format!("{:04}", self.clock)
        }

        fn take(&mut self) {
            let now = self.now();
            let open = |m: &&mut Value| m["authorKind"] == "user" && m["consumedAt"].is_null();
            for m in self.messages.iter_mut().filter(open) {
                m["consumedAt"] = json!(now);
            }
        }

        fn rest(&mut self) {
            self.busy = false;
            self.rested = Some(self.now());
        }
    }

    impl Desk for Fake {
        fn call(&self, tool: &str, args: &Value) -> Result<Value, CallError> {
            let mut w = self.0.lock().unwrap();
            let lost = || CallError::Unclear("the call timed out".into());
            match tool {
                "exponential_agents" => Ok(json!({ "rootSessionId": w.chat.then_some("s") })),
                "exponential_sessions" => {
                    if w.reads_fail {
                        return Err(lost());
                    }
                    match w.lands_in.take() {
                        Some((0, text)) => drop(w.user(&text)),
                        Some((n, text)) => w.lands_in = Some((n - 1, text)),
                        None => {}
                    }
                    Ok(json!({ "root": { "busy": w.busy, "lastTurnAt": w.rested }, "messages": w.messages }))
                }
                _ => {
                    w.sends.push(args.clone());
                    if args["agentId"].is_null() {
                        return Ok(json!({}));
                    }
                    let text = args["text"].as_str().unwrap().to_string();
                    match w.send {
                        Send_::NoVia if !args["via"].is_null() => Err(refusal(
                            "MCP error -32602: Input validation error: Unrecognized key: \"via\"".into(),
                        )),
                        Send_::Works | Send_::NoVia => {
                            let id = w.user(&text);
                            Ok(json!({ "sessionId": "s", "messageId": id }))
                        }
                        Send_::Lost => {
                            w.user(&text);
                            Err(lost())
                        }
                        Send_::Late => {
                            w.chat = true;
                            w.lands_in = Some((2, text));
                            Err(lost())
                        }
                        Send_::Gone => Err(lost()),
                        Send_::Refused => Err(refusal(
                            "sessions_send was not sent: … Nothing left this device; try again in a moment.".into(),
                        )),
                    }
                }
            }
        }

        fn assistant(&self) -> Result<Option<String>, CallError> {
            self.0.lock().unwrap().made += 1;
            Ok(Some("assistant".into()))
        }
    }

    fn start(send: Send_) -> (Fake, ExponentialAgent, flume::Receiver<AgentEvent>) {
        let fake = Fake::default();
        fake.0.lock().unwrap().send = send;
        let (tx, rx) = flume::unbounded();
        let emit: Emit<AgentEvent> = Arc::new(move |e| {
            if e != AgentEvent::Working {
                let _ = tx.send(e);
            }
        });
        let agent = ExponentialAgent::new(Box::new(fake.clone()), emit);
        (fake, agent, rx)
    }

    fn wait(what: &str, ok: impl Fn() -> bool) {
        let until = Instant::now() + Duration::from_secs(20);
        while !ok() {
            assert!(Instant::now() < until, "{what}");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    fn sends(fake: &Fake) -> usize {
        fake.0.lock().unwrap().sends.len()
    }

    fn next(rx: &flume::Receiver<AgentEvent>) -> AgentEvent {
        rx.recv_timeout(Duration::from_secs(20)).expect("an event")
    }

    #[test]
    fn the_answer_is_taken_once_finished() {
        let (fake, mut agent, rx) = start(Send_::Works);
        assert_eq!(fake.0.lock().unwrap().made, 0, "no Assistant is made before the first turn");
        agent.prompt(1, "What's **next**?");
        wait("sent", || sends(&fake) == 1);
        {
            let mut w = fake.0.lock().unwrap();
            w.agent("This device is busy.", Value::Null);
        }
        std::thread::sleep(POLL * 2);
        // Taken, and not at work yet.
        fake.0.lock().unwrap().take();
        assert!(rx.recv_timeout(WORDLESS + POLL * 3).is_err(), "at rest is not finished");
        {
            let mut w = fake.0.lock().unwrap();
            w.busy = true;
            w.agent("Let me", Value::Null);
        }
        assert!(rx.recv_timeout(POLL * 3).is_err(), "half an answer is none");
        {
            let mut w = fake.0.lock().unwrap();
            w.rest();
            w.messages[2]["body"] = json!("Two things: **call** Ana, see [the plan](~/issues/A-1) at 10:30.");
        }
        let text = "Two things: call Ana, see the plan at 10:30.".to_string();
        assert_eq!(next(&rx), AgentEvent::Reply { turn: 1, text });
        // The next turn changes that row in place, as one turn of the
        // Assistant for two messages does.
        agent.prompt(2, "And then?");
        wait("sent", || sends(&fake) == 2);
        {
            let mut w = fake.0.lock().unwrap();
            w.take();
            w.messages[2]["body"] = json!("Then lunch.");
            w.rest();
        }
        let text = "Then lunch.".to_string();
        assert_eq!(next(&rx), AgentEvent::Reply { turn: 2, text });
        assert_eq!(fake.0.lock().unwrap().made, 1);
    }

    #[test]
    fn a_message_is_never_sent_twice() {
        for (send, arrives) in [
            (Send_::Lost, true),
            (Send_::Late, true),
            (Send_::Gone, false),
            (Send_::Refused, false),
        ] {
            let (fake, mut agent, rx) = start(send);
            // The same words are in the chat from before.
            {
                let mut w = fake.0.lock().unwrap();
                w.user("Yes");
                w.take();
            }
            agent.prompt(1, "Yes");
            if arrives {
                wait("landed", || fake.0.lock().unwrap().messages.len() == 2);
                let mut w = fake.0.lock().unwrap();
                w.take();
                w.agent("Good.", Value::Null);
                w.rest();
                drop(w);
                let text = "Good.".to_string();
                assert_eq!(next(&rx), AgentEvent::Reply { turn: 1, text });
            } else {
                let AgentEvent::Failed { trouble, .. } = next(&rx) else {
                    panic!()
                };
                assert_eq!(trouble, Trouble::NotArrived);
            }
            assert_eq!(sends(&fake), 1);
        }
    }

    #[test]
    fn a_chat_that_cant_be_read_is_not_called_lost() {
        let (fake, mut agent, rx) = start(Send_::Gone);
        agent.prompt(1, "Hi");
        wait("sent", || sends(&fake) == 1);
        {
            let mut w = fake.0.lock().unwrap();
            (w.chat, w.reads_fail) = (true, true);
        }
        let AgentEvent::Failed { trouble, .. } = next(&rx) else {
            panic!()
        };
        assert_eq!(trouble, Trouble::MaybeArrived);
    }

    #[test]
    fn a_question_is_asked_on_the_arc_and_a_plan_is_not() {
        let (fake, mut agent, rx) = start(Send_::Works);
        agent.prompt(1, "Book it");
        wait("sent", || sends(&fake) == 1);
        {
            let mut w = fake.0.lock().unwrap();
            w.take();
            w.agent(
                "",
                json!({ "kind": "question", "question": "Which day?", "options": [{ "label": "Monday" }, { "label": "Friday" }] }),
            );
        }
        let AgentEvent::Ask { ask, text, options } = next(&rx) else {
            panic!()
        };
        assert_eq!((text.as_str(), options.len()), ("Which day?", 2));
        agent.answer(&ask, 1);
        wait("answered", || sends(&fake) == 2);
        {
            let mut w = fake.0.lock().unwrap();
            assert_eq!(w.sends[1]["answer"], json!({ "messageId": ask, "answers": ["Friday"] }));
            w.messages[1]["answeredAt"] = json!("now");
            w.agent("Booked for Friday.", Value::Null);
            w.rest();
        }
        let text = "Booked for Friday.".to_string();
        assert_eq!(next(&rx), AgentEvent::Reply { turn: 1, text });
        agent.prompt(2, "Plan it");
        wait("sent", || sends(&fake) == 3);
        {
            let mut w = fake.0.lock().unwrap();
            w.take();
            w.agent("", json!({ "kind": "plan", "title": "A plan" }));
        }
        let AgentEvent::Failed { trouble, .. } = next(&rx) else {
            panic!()
        };
        assert_eq!(trouble, Trouble::AssistantAsks);
    }

    /// #ARC-66: what the person said goes out marked as spoken on an ARC; a
    /// server from before the mark gets it once more without, and the turn
    /// goes on as ever.
    #[test]
    fn a_spoken_turn_is_marked() {
        for send in [Send_::Works, Send_::NoVia] {
            let (fake, mut agent, rx) = start(send);
            agent.prompt(1, "What's next?");
            wait("sent", || fake.0.lock().unwrap().messages.len() == 1);
            {
                let mut w = fake.0.lock().unwrap();
                let tried: Vec<&Value> = w.sends.iter().map(|s| &s["via"]).collect();
                match send {
                    Send_::Works => assert_eq!(tried, [&json!("arc")]),
                    _ => assert_eq!(tried, [&json!("arc"), &Value::Null]),
                }
                w.take();
                w.agent("The dentist at half past four.", Value::Null);
                w.rest();
            }
            let text = "The dentist at half past four.".to_string();
            assert_eq!(next(&rx), AgentEvent::Reply { turn: 1, text });
            assert_eq!(fake.0.lock().unwrap().messages.len(), 2, "posted once");
        }
    }

    /// #ARC-66: an answer's `exponential_show` surface that fits the round
    /// ARC is shown before the words; one that doesn't is only spoken.
    #[test]
    fn a_fitting_card_is_shown_and_a_misfit_only_spoken() {
        let fits = json!({ "version": "1.0", "root": { "id": "s", "component": "Stack", "props": { "gap": "sm", "align": "center" }, "children": [
            { "id": "i", "component": "Icon", "props": { "name": "droplet", "size": "xl", "tone": "info" } },
            { "id": "t", "component": "Heading", "props": { "text": "12°", "level": "h1" } },
            { "id": "n", "component": "Text", "props": { "text": "Rain from 3 pm", "variant": "muted" } }] } });
        let rows: Vec<Value> = (0..8)
            .map(|i| json!({ "id": format!("t{i}"), "component": "Text", "props": { "text": format!("Line {i}") } }))
            .collect();
        let misfit = json!({ "version": "1.0", "root": { "id": "s", "component": "Stack", "props": { "align": "center" }, "children": rows } });
        for (surface, shown) in [(fits, true), (misfit, false)] {
            let (fake, mut agent, rx) = start(Send_::Works);
            agent.prompt(1, "Weather?");
            wait("sent", || sends(&fake) == 1);
            {
                let mut w = fake.0.lock().unwrap();
                w.take();
                w.agent("", json!({ "kind": "surface", "title": "Weather", "surface": surface }));
                w.agent("Twelve degrees, rain from three.", Value::Null);
                w.rest();
            }
            if shown {
                let AgentEvent::Show(s) = next(&rx) else { panic!("a screen first") };
                assert_eq!(serde_json::to_value(&s).unwrap(), surface);
            }
            let AgentEvent::Reply { turn: 1, text } = next(&rx) else { panic!("the words") };
            assert_eq!(text, "Weather Twelve degrees, rain from three.");
            assert!(rx.try_recv().is_err());
        }
    }

    #[test]
    fn a_turn_without_words_is_said_so() {
        let (fake, mut agent, rx) = start(Send_::Works);
        agent.prompt(1, "Hello there");
        wait("sent", || sends(&fake) == 1);
        {
            let mut w = fake.0.lock().unwrap();
            w.take();
            w.rest();
        }
        let AgentEvent::Failed { trouble, error, .. } = next(&rx) else {
            panic!()
        };
        assert_eq!(trouble, Trouble::NoWords);
        // Enough to look it up, and none of the words.
        assert!(error.contains("session s, message u0"), "{error}");
        assert!(!error.contains("Hello there"), "{error}");
    }

    #[test]
    fn a_missing_sign_in_is_no_answer() {
        let (fake, mut agent, rx) = start(Send_::Works);
        agent.prompt(1, "Hi");
        wait("sent", || sends(&fake) == 1);
        {
            let mut w = fake.0.lock().unwrap();
            w.take();
            let said = "claude is installed but not signed in. Sign in from Settings → Agents, or from the Sign in button on the failed start.";
            w.agent(said, Value::Null);
        }
        let AgentEvent::Failed { trouble, .. } = next(&rx) else {
            panic!()
        };
        assert_eq!(trouble, Trouble::AssistantSignIn);
    }

    #[test]
    fn a_cancel_stops_only_its_own_work() {
        for busy in [false, true] {
            let (fake, mut agent, rx) = start(Send_::Works);
            {
                let mut w = fake.0.lock().unwrap();
                w.user("Something long");
                w.take();
                w.busy = busy;
            }
            agent.prompt(1, "Hi");
            wait("sent", || sends(&fake) == 1);
            agent.interrupt();
            std::thread::sleep(POLL);
            let w = fake.0.lock().unwrap();
            let stops = w.sends.iter().filter(|s| s["stop"] == true).count();
            assert_eq!(stops, usize::from(!busy));
            drop(w);
            assert!(rx.try_recv().is_err());
        }
    }

    /// Against a real Exponential: `ARC_TEST_EXPONENTIAL` = the data dir of a
    /// **test** instance's daemon whose Assistant answers. Never a person's
    /// own: it writes into their chat.
    #[test]
    #[ignore = "needs an Exponential test instance"]
    fn a_real_chat_answers() {
        let machine_dir = PathBuf::from(std::env::var("ARC_TEST_EXPONENTIAL").expect("a test data dir"));
        assert_eq!(standing(&machine_dir), Standing::Ready);
        let (tx, rx) = flume::unbounded();
        let emit: Emit<AgentEvent> = Arc::new(move |e| drop(tx.send((Instant::now(), e))));
        let mut agent = ExponentialAgent::new(Box::new(LocalDesk { machine_dir }), emit);
        for turn in 0..5 {
            let began = Instant::now();
            let words = format!("Question {turn} of {}", std::process::id());
            agent.prompt(turn, &words);
            loop {
                let (at, e) = rx.recv_timeout(Duration::from_secs(90)).expect("an answer");
                match e {
                    AgentEvent::Working => {}
                    AgentEvent::Reply { turn: t, text } => {
                        println!("turn {t}: {} ms", (at - began).as_millis());
                        assert_eq!((t, text.contains(&words)), (turn, true), "{text}");
                        break;
                    }
                    e => panic!("{e:?}"),
                }
            }
        }
    }
}
