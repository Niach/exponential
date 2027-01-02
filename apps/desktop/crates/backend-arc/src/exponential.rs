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
//!
//! The one thing that doesn't go through the key holder's tools is the
//! person's answer to a card ([`Desk::answer`]): it is theirs, given on their
//! ARC, so it goes to the server as the person's, as the apps send it. The
//! tools stay without a way to do that: an agent can call them, and it must
//! never answer the cards that approve its own calls.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use api::accounts::{Account, AuthStore};
use api::session_keys::RootKey;
use api::sessions::AnswerInput;
use api::ApiError;
use coding::client_mcp::{running_endpoint, Endpoint};
use coding::sealing::{keyring_path, Keyring};
use domain::plan_card::{answered_card, CardAnswerInput, CardAnswers};
use enet_core::sealed::{self, OpenStatus, TreeKey};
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
/// How much of a card's words a message quotes, in bytes.
const QUOTE: usize = 160;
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
    /// The data dir of the account.
    dir: PathBuf,
    auth: Arc<AuthStore>,
    account: Account,
    endpoint: Option<Endpoint>,
}

/// The signed-in account, one with a running key holder first.
fn find(machine_dir: &Path) -> Option<Found> {
    let mut idle = None;
    for found in signed_in(machine_dir) {
        if found.endpoint.is_some() {
            return Some(found);
        }
        idle.get_or_insert(found);
    }
    idle
}

/// Every signed-in account. `machine_dir` keeps the desktop app's and the
/// first backend's accounts, the other Exponential backends have dirs of
/// their own.
fn signed_in(machine_dir: &Path) -> impl Iterator<Item = Found> {
    let mut dirs: Vec<PathBuf> = vec![machine_dir.to_path_buf()];
    if let Ok(Some(registry)) = Registry::load(machine_dir) {
        for entry in registry.backends.iter().filter(|e| e.kind != "arc") {
            let dir = Registry::data_dir_of(entry, machine_dir);
            if !dirs.contains(&dir) {
                dirs.push(dir);
            }
        }
    }
    dirs.into_iter().flat_map(|dir| {
        let auth = AuthStore::load(dir.clone());
        let accounts = auth.signed_in_accounts().into_iter().filter(|a| !a.is_local());
        accounts
            .map(|account| Found {
                endpoint: running_endpoint(&dir, &account.id),
                dir: dir.clone(),
                auth: auth.clone(),
                account,
            })
            .collect::<Vec<_>>()
    })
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

/// The user ids signed in here, from this computer's files only: the one the
/// ARC works with first, the others in order.
pub fn signed_in_as(machine_dir: &Path) -> Vec<String> {
    let mut found: Vec<Found> = signed_in(machine_dir).collect();
    found.sort_by_key(|f| f.endpoint.is_none());
    found.into_iter().map(|f| f.account.user_id).collect()
}

/// A call that gave no result.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CallError {
    /// Certainly nothing was sent.
    NotSent { trouble: Trouble, error: String },
    /// It may have been carried out.
    Unclear(String),
}

/// What became of the person's answer to a card.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Answered {
    Taken,
    /// Somebody was first, in one of the apps: that answer counts.
    Already,
    /// The card isn't the one the ARC showed any more: nothing was sent.
    Changed,
    /// The server definitely didn't take it. Its words are for the log only.
    Refused(String),
}

/// Exponential as the agent needs it.
pub trait Desk: Send {
    /// One tool call through the key holder on this computer.
    fn call(&self, tool: &str, args: &Value) -> Result<Value, CallError>;
    /// The id of the person's Assistant, made if they have none yet: only
    /// once they chose Exponential to answer.
    fn assistant(&self) -> Result<Option<String>, CallError>;
    /// The option `label` of the question card `ask` in the chat `session`,
    /// answered as the signed-in person. Only for a choice the person made
    /// on their ARC, which showed them `shown`.
    fn answer(&self, session: &str, ask: &str, shown: &Question, label: &str) -> Result<Answered, CallError>;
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

    /// [`Desk::call`], only while `me` is the signed-in account: compared
    /// with the same sign-in the call uses.
    pub fn call_as(&self, me: &str, tool: &str, args: &Value) -> Result<Value, CallError> {
        let (found, endpoint) = self.found()?;
        if found.account.user_id != me {
            return Err(CallError::NotSent { trouble: Trouble::ExponentialSignIn, error: "another account is signed in".into() });
        }
        call_at(&endpoint, tool, args)
    }
}

/// One tool of the key holder at `endpoint`.
fn call_at(endpoint: &Endpoint, tool: &str, args: &Value) -> Result<Value, CallError> {
    api::mcp_tools::call_tool_at_within(&endpoint.upstream(), tool, args, CALL).map_err(|e| match e {
        ApiError::Http { message, .. } => refusal(message),
        e => CallError::Unclear(e.to_string()),
    })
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
        call_at(&self.found()?.1, tool, args)
    }

    fn assistant(&self) -> Result<Option<String>, CallError> {
        let (found, _) = self.found()?;
        let trpc = api::TrpcClient::new(&found.account.instance_url, found.auth.token_provider(&found.account.id));
        api::agents::ensure_assistant(&trpc, None)
            .map(|agent| agent.map(|a| a.id))
            .map_err(|e| CallError::Unclear(e.to_string()))
    }

    fn answer(&self, session: &str, ask: &str, shown: &Question, label: &str) -> Result<Answered, CallError> {
        let (found, _) = self.found()?;
        let account = &found.account;
        let trpc = api::TrpcClient::new(&account.instance_url, found.auth.token_provider(&account.id));
        // The daemon's keys and the desktop app's.
        let keyrings = [true, false].map(|daemon| Keyring::load(keyring_path(&found.dir, &account.id, daemon)));
        answer_card(&trpc, &keyrings, session, ask, shown, label)
    }
}

/// Answers a card as the person (`sessions.answer`). The card is read from
/// the server as it is stored, because the key holder opens what it hands
/// out: an encrypted card takes an encrypted answer only, and its answer
/// never leaves this computer in clear. Only the card the ARC showed is
/// answered: a card can be replaced in place under the same id.
fn answer_card(
    trpc: &api::TrpcClient,
    keyrings: &[Keyring],
    session: &str,
    ask: &str,
    shown: &Question,
    label: &str,
) -> Result<Answered, CallError> {
    // Nothing was sent and the card is still open: it waits in Exponential.
    let open = |error: String| CallError::NotSent {
        trouble: Trouble::AssistantAsks,
        error,
    };
    let signed_out = || CallError::NotSent {
        trouble: Trouble::ExponentialSignIn,
        error: "the sign-in is not accepted".into(),
    };
    let args = json!({ "op": "get", "id": session, "messages": READ });
    let chat = api::mcp_tools::call_tool(trpc, "exponential_sessions", &args).map_err(|e| match e {
        ApiError::Unauthorized => signed_out(),
        e => open(format!("the card can't be read: {e}")),
    })?;
    let messages = chat["messages"].as_array().map(Vec::as_slice).unwrap_or_default();
    let message = messages
        .iter()
        .find(|m| m["id"] == ask && m["sessionId"] == session)
        .ok_or_else(|| open("the card is not in the chat".into()))?;
    if !message["answeredAt"].is_null() {
        return Ok(Answered::Already);
    }
    let card = &message["card"];
    let mut input = AnswerInput {
        message_id: ask.into(),
        ..AnswerInput::default()
    };
    let root = chat["root"]["id"].as_str().unwrap_or(session);
    let keys = api::session_keys::public_keys(trpc, &[root.to_string()])
        .map_err(|e| open(format!("the chat's current key can't be read: {e}")))?;
    let current = keys.iter().find(|k| k.root_id == root);
    let secret = |epoch| keyrings.iter().find_map(|k| k.secret(root, epoch));
    let sealed = card.get("sealed").is_some();
    let card = if sealed {
        let opened = sealed::open_card(card, &secret);
        if opened.status != OpenStatus::Opened {
            return Err(open(format!("the encrypted card can't be opened here: {}", opened.status.as_str())));
        }
        opened.card
    } else if current.is_some() {
        // Its answer would leave in clear.
        return Err(open("a card in clear in an encrypted chat".into()));
    } else {
        card.clone()
    };
    if question(&card).as_ref() != Ok(shown) || !shown.options.iter().any(|o| o == label) {
        return Ok(Answered::Changed);
    }
    if sealed {
        let current = current.ok_or_else(|| open("the chat has no current key".into()))?;
        input.sealed_card = Some(seal_answer(&secret, current, &card, label).map_err(open)?);
    } else {
        input.answers = Some(json!([label]));
    }
    match api::sessions::answer(trpc, &input) {
        Ok(_) => Ok(Answered::Taken),
        Err(ApiError::Http { status: 409, .. }) => Ok(Answered::Already),
        Err(ApiError::Unauthorized) => Err(signed_out()),
        // Not taken, and a message would fare no better.
        Err(e @ (ApiError::UpgradeRequired | ApiError::InvalidUrl(_) | ApiError::Http { status: 429, .. })) => {
            Err(open(e.to_string()))
        }
        Err(ApiError::Http { status, message }) if (400..500).contains(&status) && status != 408 => {
            Ok(Answered::Refused(format!("{status}: {message}")))
        }
        Err(e) => Err(CallError::Unclear(e.to_string())),
    }
}

/// The opened `card` with `label` as its answer, encrypted whole with the
/// chat's `current` key, which this install must hold itself.
fn seal_answer(
    secret: &dyn Fn(u32) -> Option<[u8; 32]>,
    current: &RootKey,
    card: &Value,
    label: &str,
) -> Result<Value, String> {
    let key = secret(current.epoch)
        .map(TreeKey::from_secret)
        // Never a key only the server vouches for.
        .filter(|key| key.public_key() == current.public_key)
        .ok_or("the chat's current key is not on this computer")?;
    let input = CardAnswerInput {
        answers: Some(CardAnswers::Labels(vec![label.into()])),
        ..CardAnswerInput::default()
    };
    let answered = answered_card(card, &input).ok_or("the encrypted card asks nothing")?;
    sealed::seal_card(&key.public, current.epoch, &answered).map_err(|e| format!("the answer can't be encrypted: {e}"))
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
    fn parse(v: &Value, session: &str) -> Chat {
        let text = |v: &Value| v.as_str().unwrap_or_default().to_string();
        let messages = v["messages"].as_array().map(Vec::as_slice).unwrap_or_default();
        Chat {
            busy: v["root"]["busy"] == true,
            rested: v["root"]["lastTurnAt"].as_str().map(str::to_string),
            messages: messages
                .iter()
                // The read returns the whole tree: a child's words are no answer.
                .filter(|m| m["sessionId"] == session)
                // Nor is another session's report in this chat.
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

/// A question as the ARC shows it, word for word from its card.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Question {
    text: String,
    options: Vec<String>,
    /// What the card says about each option, empty for nothing.
    about: Vec<String>,
}

struct Asked {
    /// Its name on the ARC: the card's id, and a number after the turn's
    /// first question. An answer to a question that was replaced since names
    /// the old one and counts for nothing.
    ask: String,
    card: String,
    shown: Question,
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
    /// The question on the ARC.
    asked: Option<Asked>,
    /// How many questions this turn put on the ARC.
    asks: u32,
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
    Refuse { ask: String },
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

    fn refuse(&mut self, ask: &str) {
        self.send(Job::Refuse { ask: ask.to_string() });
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
                Some(Job::Refuse { ask }) => self.refuse(&ask),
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
        Ok(Chat::parse(&self.desk.call("exponential_sessions", &args)?, session))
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
            asks: 0,
            last: String::new(),
            next: now + POLL,
        };
        self.arrived(&mut waiting, sent)?;
        self.waiting = Some(waiting);
        Ok(())
    }

    /// The message of a send: from its answer, or after an unclear end from
    /// the chat.
    fn arrived(&mut self, w: &mut Waiting, sent: Result<Value, CallError>) -> Result<(), Failure> {
        let turn = w.turn;
        match sent {
            Ok(v) => {
                let id = |k: &str| v[k].as_str().map(str::to_string);
                let (Some(session), Some(message)) = (id("sessionId"), id("messageId")) else {
                    return Err((Trouble::MaybeArrived, "the send's answer names no message".into()));
                };
                if w.session != session {
                    w.before.clear();
                }
                (w.session, w.message) = (session, Some(message));
                log::info!(
                    "arc: turn {turn} in Exponential: sent after {} ms",
                    w.began.elapsed().as_millis()
                );
            }
            Err(CallError::NotSent { trouble, error }) => return Err((trouble, error)),
            Err(CallError::Unclear(error)) => {
                log::warn!("arc: turn {turn} in Exponential: the send had an unclear end ({error}); reading the chat");
                w.message = Some(self.check(w)?);
            }
        }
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
            let shown = question(m.card.as_ref().expect("a card")).map_err(|why| (Trouble::AssistantAsks, why))?;
            if w.asked.as_ref().is_some_and(|a| a.card == m.id && a.shown == shown) {
                return Ok(false);
            }
            let ask = match w.asks {
                0 => m.id.clone(),
                n => format!("{}.{n}", m.id),
            };
            w.asks += 1;
            if let Some(old) = w.asked.take() {
                self.emit(AgentEvent::AskDone { ask: old.ask });
            }
            self.emit(AgentEvent::Ask {
                ask: ask.clone(),
                text: plain(&shown.text),
                options: shown.options.clone(),
                about: shown.about.clone(),
                partial: false,
            });
            w.asked = Some(Asked {
                ask,
                card: m.id.clone(),
                shown,
            });
            return Ok(false);
        }
        // Answered in one of the apps: the Assistant's time starts now.
        if let Some(asked) = w.asked.take() {
            self.emit(AgentEvent::AskDone { ask: asked.ask });
            w.taken = w.taken.map(|_| now);
        }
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
        match self.choose(&mut w, ask, option) {
            Ok(()) => self.waiting = Some(w),
            Err(failure) => self.settle(w.turn, Err(failure)),
        }
    }

    /// The ARC doesn't show the question: the card stays open for the apps.
    fn refuse(&mut self, ask: &str) {
        let Some(w) = self.waiting.as_ref().filter(|w| w.asked.as_ref().is_some_and(|a| a.ask == ask)) else {
            return;
        };
        let turn = w.turn;
        self.settle(turn, Err((Trouble::AssistantAsks, "the ARC can't show the whole question".into())));
    }

    /// The person picked an option of the question at hand. The first answer
    /// to a card wins and it is sent once.
    fn choose(&mut self, w: &mut Waiting, ask: &str, option: u32) -> Result<(), Failure> {
        // Another question is at hand by now, or none.
        let Some(asked) = w.asked.take_if(|a| a.ask == ask) else {
            return Ok(());
        };
        let chat = self.read(&w.session).map_err(|e| match e {
            CallError::NotSent { trouble, error } => (trouble, error),
            CallError::Unclear(error) => (Trouble::AssistantAsks, error),
        })?;
        // Answered in Exponential meanwhile, or replaced: the next look goes
        // on, and asks again if there is something to ask.
        let same = |m: &Message| {
            let now = m.card.as_ref().and_then(|c| question(c).ok());
            m.id == asked.card && !m.answered && now.as_ref() == Some(&asked.shown)
        };
        if !chat.messages.iter().any(same) {
            w.next = Instant::now();
            w.taken = w.taken.map(|_| w.next);
            return Ok(());
        }
        let Some(label) = asked.shown.options.get(option as usize) else {
            return Err((Trouble::AssistantAsks, "the card has no such option".into()));
        };
        match self.desk.answer(&w.session, &asked.card, &asked.shown, label) {
            Ok(Answered::Taken) => {}
            Ok(Answered::Already) => log::info!("arc: turn {}: the card was already answered", w.turn),
            Ok(Answered::Changed) => {
                log::info!("arc: turn {}: the card was replaced; nothing was sent", w.turn);
                w.next = Instant::now();
                w.taken = w.taken.map(|_| w.next);
                return Ok(());
            }
            Ok(Answered::Refused(error)) => {
                log::warn!("arc: turn {}: the card's answer was refused ({error}); it goes as a message", w.turn);
                return self.say_choice(w, &chat, &asked.shown.text, label);
            }
            Err(CallError::NotSent { trouble, error }) => return Err((trouble, error)),
            Err(CallError::Unclear(error)) => {
                log::warn!("arc: turn {}: the card's answer had an unclear end ({error}); reading the card", w.turn);
                self.check_card(&w.session, &asked.card)?;
            }
        }
        let now = Instant::now();
        (w.before, w.rested, w.asked, w.last) = (chat.mark(), chat.rested, None, String::new());
        (w.taken, w.worked, w.done, w.next) = (Some(now), false, None, now + POLL);
        Ok(())
    }

    /// Reads the card until it is answered, after an answer with an unclear
    /// end. The answer is not sent again.
    fn check_card(&self, session: &str, ask: &str) -> Result<(), Failure> {
        let until = Instant::now() + CHECK;
        loop {
            let chat = self.read(session);
            let card = chat.as_ref().ok().and_then(|c| c.messages.iter().find(|m| m.id == ask));
            if card.is_some_and(|m| m.answered) {
                return Ok(());
            }
            if Instant::now() >= until || !self.live() {
                return Err(if card.is_some() {
                    (Trouble::AssistantAsks, "the card is still open".into())
                } else {
                    (Trouble::MaybeArrived, "the card could not be read".into())
                });
            }
            std::thread::sleep(POLL);
        }
    }

    /// The server refused the answer to a card: the choice goes into the
    /// chat once, as the person's ordinary message. The card stays open, so
    /// a call that waits for it stays unapproved.
    fn say_choice(&mut self, w: &mut Waiting, chat: &Chat, question: &str, label: &str) -> Result<(), Failure> {
        // Cancelled meanwhile.
        if !self.live() {
            return Ok(());
        }
        let assistant = self.assistant.clone().unwrap_or_default();
        w.words = choice(question, label);
        let sent = self.send_spoken(&assistant, &w.words);
        let now = Instant::now();
        (w.before, w.rested, w.asked, w.last) = (chat.mark(), chat.rested.clone(), None, String::new());
        (w.taken, w.worked, w.done, w.next) = (None, false, None, now + POLL);
        (w.message, w.sent, w.ours) = (None, now, !chat.busy);
        w.aside.clear();
        self.arrived(w, sent).map_err(|(trouble, error)| match trouble {
            // The question still waits, which says more.
            Trouble::NotArrived => (Trouble::AssistantAsks, error),
            trouble => (trouble, error),
        })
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

/// A choice the card itself didn't take, as a message. The question and the
/// option are an agent's words, so they are marked as quotes, on one line
/// each and short.
fn choice(question: &str, label: &str) -> String {
    let quote = |s: &str| {
        let line = plain(s).split_whitespace().collect::<Vec<_>>().join(" ").replace(['"', '“', '”'], "'");
        let short = crate::modules::clip(&line, QUOTE);
        let more = if short.len() < line.len() { "…" } else { "" };
        format!("“{short}{more}”")
    };
    format!(
        "On my ARC I picked {} on the card that asks {}.\n\n\
         The card didn't take my answer, so this is only a message. It approves nothing: \
         a call that needs my approval still waits for the card.",
        quote(label),
        quote(question),
    )
}

/// Whether a send was refused for its `via` alone: a server from before
/// #ARC-66 checks its input strictly, before anything is posted.
fn refuses_via(e: &CallError) -> bool {
    let (CallError::NotSent { error: text, .. } | CallError::Unclear(text)) = e;
    text.contains("via") && ["nrecognized", "unknown", "Unknown"].iter().any(|s| text.contains(s))
}

/// #ARC-66: the newest `exponential_show` surface of the answer that the
/// round ARC can show (`Display::check_drawing_from`); a misfit is only spoken.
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
    match arc_display::Display::check_drawing_from(&surface, arc_display::Origin::Elsewhere) {
        Ok(()) => Some(surface),
        Err(e) => {
            log::info!("arc: the answer's card doesn't fit the ARC, only its words go out: {e}");
            None
        }
    }
}

/// What a card may carry beside its question and options without the ARC
/// hiding something from the person.
const SHOWN_WHOLE: [&str; 15] = [
    "kind",
    "question",
    "options",
    // Beside their options, see `question`.
    "optionDescriptions",
    "multi",
    // Free text is possible in the apps.
    "custom",
    "questionId",
    "messageId",
    "sessionId",
    "answer",
    "answers",
    "surfaceData",
    "designSystem",
    "result",
    "story",
];

/// The question of a card with one answer, if the ARC can show all of the
/// card; else why not (for the log).
fn question(card: &Value) -> Result<Question, String> {
    fn empty(v: &Value) -> bool {
        match v {
            Value::Null | Value::Bool(false) => true,
            Value::String(s) => s.is_empty(),
            Value::Array(a) => a.iter().all(empty),
            _ => false,
        }
    }
    let fields = card.as_object().ok_or("no card")?;
    if card["kind"] != "question" || !empty(&card["multi"]) {
        return Err("not a question with one answer".into());
    }
    if let Some((name, _)) = fields.iter().find(|(k, v)| !SHOWN_WHOLE.contains(&k.as_str()) && !empty(v)) {
        return Err(format!("the ARC can't show the card's {name}"));
    }
    let text = card["question"].as_str().unwrap_or_default().to_string();
    // The ARC shows a link's words, not where it leads.
    let hides = |text: &str| text.contains("![") || text.split("](").skip(1).any(|to| !to.starts_with("~/"));
    let rows = card["options"].as_array().map(Vec::as_slice).unwrap_or_default();
    let options: Option<Vec<String>> = rows
        .iter()
        .map(|o| match o {
            Value::String(label) => Some(label.clone()),
            // Only a label: anything beside it would stay hidden.
            Value::Object(o) if o.iter().all(|(k, v)| k == "label" || empty(v)) => {
                o.get("label")?.as_str().map(str::to_string)
            }
            _ => None,
        })
        .collect();
    let options = options.ok_or("the ARC can't show the card's options")?;
    let said: Option<Vec<&str>> = match &card["optionDescriptions"] {
        Value::Null => Some(vec![]),
        Value::Array(said) if said.len() <= options.len() => {
            said.iter().map(|d| if d.is_null() { Some("") } else { d.as_str() }).collect()
        }
        _ => None,
    };
    let said = said.ok_or("the ARC can't show the card's optionDescriptions")?;
    // `plain` would say struck-out words as if they counted.
    let hides = hides(&text) || text.contains("~~") || said.iter().any(|d| hides(d));
    // Word for word, as the apps show them: no Markdown.
    let mut about: Vec<String> = said.into_iter().map(|d| d.trim().to_string()).collect();
    about.resize(options.len(), String::new());
    // As the hub sends them; what an older ARC can't show, it declines
    // ([`Agent::refuse`]).
    let rows: Vec<String> = options.iter().zip(&about).map(|(label, about)| crate::agent::option_row(label, about)).collect();
    if hides || !arc_core::whole::whole_long(&arc_core::whole::plain_spaces(&plain(&text)), &rows) {
        return Err("the ARC can't show the whole question".into());
    }
    Ok(Question { text, options, about })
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
        /// The person's answers to cards: the card and the option.
        answers: Vec<(String, String)>,
        /// What the next answer to a card does.
        card: Card,
    }

    #[derive(Default, Clone, Copy, PartialEq, Debug)]
    enum Card {
        #[default]
        Works,
        /// Answered in an app a moment before.
        Already,
        /// The server's definite no.
        Refused,
        /// Taken, and the server's word is lost.
        Lost,
        /// Never taken, and nobody knows.
        Gone,
        /// Encrypted, and its key isn't here: nothing was sent.
        Locked,
        /// Replaced between the ARC's look and the answer.
        Changed,
    }

    const SERVER_SAYS: &str = "403: Only the member whose voice conversation this is can answer its cards";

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
                    let mut messages = w.messages.clone();
                    for m in messages.iter_mut().filter(|m| m["sessionId"].is_null()) {
                        m["sessionId"] = json!("s");
                    }
                    Ok(json!({ "root": { "busy": w.busy, "lastTurnAt": w.rested }, "messages": messages }))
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

        fn answer(&self, session: &str, ask: &str, shown: &Question, label: &str) -> Result<Answered, CallError> {
            assert_eq!(session, "s");
            let mut w = self.0.lock().unwrap();
            let card = w.messages.iter().find(|m| m["id"] == ask).unwrap();
            assert_eq!(question(&card["card"]).as_ref(), Ok(shown));
            w.answers.push((ask.into(), label.into()));
            let how = w.card;
            if matches!(how, Card::Works | Card::Already | Card::Lost) {
                let card = w.messages.iter_mut().find(|m| m["id"] == ask).unwrap();
                card["answeredAt"] = json!("now");
            }
            match how {
                Card::Works => Ok(Answered::Taken),
                Card::Already => Ok(Answered::Already),
                Card::Changed => {
                    let card = w.messages.iter_mut().find(|m| m["id"] == ask).unwrap();
                    card["card"]["question"] = json!("Delete everything?");
                    Ok(Answered::Changed)
                }
                Card::Refused => Ok(Answered::Refused(SERVER_SAYS.into())),
                Card::Lost | Card::Gone => Err(CallError::Unclear("the call timed out".into())),
                Card::Locked => Err(CallError::NotSent {
                    trouble: Trouble::AssistantAsks,
                    error: "the encrypted card can't be opened here".into(),
                }),
            }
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
        let AgentEvent::Ask { ask, text, options, .. } = next(&rx) else {
            panic!()
        };
        assert_eq!((text.as_str(), options.len()), ("Which day?", 2));
        agent.answer(&ask, 1);
        wait("answered", || !fake.0.lock().unwrap().answers.is_empty());
        {
            let mut w = fake.0.lock().unwrap();
            assert_eq!(w.answers, [(ask.clone(), "Friday".to_string())]);
            w.agent("Booked for Friday.", Value::Null);
            w.rest();
        }
        let text = "Booked for Friday.".to_string();
        assert_eq!(next(&rx), AgentEvent::Reply { turn: 1, text });
        agent.prompt(2, "Plan it");
        wait("sent", || sends(&fake) == 2);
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

    /// A turn whose question is on the ARC; the card works as `card` says.
    fn asked(card: Card) -> (Fake, ExponentialAgent, flume::Receiver<AgentEvent>, String) {
        let (fake, mut agent, rx) = start(Send_::Works);
        fake.0.lock().unwrap().card = card;
        agent.prompt(1, "Delete the note");
        wait("sent", || sends(&fake) == 1);
        {
            let mut w = fake.0.lock().unwrap();
            w.take();
            w.agent(
                "",
                json!({ "kind": "question", "question": "Delete the note?", "options": ["Allow", "Deny"] }),
            );
        }
        let AgentEvent::Ask { ask, .. } = next(&rx) else { panic!() };
        (fake, agent, rx, ask)
    }

    #[test]
    fn an_answer_that_counts_is_sent_once_and_the_reply_comes() {
        for card in [Card::Works, Card::Already, Card::Lost] {
            let (fake, mut agent, rx, ask) = asked(card);
            agent.answer(&ask, 0);
            wait("answered", || !fake.0.lock().unwrap().answers.is_empty());
            {
                let mut w = fake.0.lock().unwrap();
                w.agent("Done.", Value::Null);
                w.rest();
            }
            let text = "Done.".to_string();
            assert_eq!(next(&rx), AgentEvent::Reply { turn: 1, text }, "{card:?}");
            // A second press changes nothing.
            agent.answer(&ask, 1);
            std::thread::sleep(POLL);
            let w = fake.0.lock().unwrap();
            assert_eq!(w.answers, [(ask, "Allow".to_string())], "{card:?}");
            assert_eq!(w.sends.len(), 1, "no message for it: {card:?}");
        }
    }

    /// The choice reaches the chat as one ordinary message, and the card
    /// stays open: nothing is approved by it.
    #[test]
    fn a_refused_answer_goes_once_as_a_message() {
        for send in [Send_::Works, Send_::Lost] {
            let (fake, mut agent, rx, ask) = asked(Card::Refused);
            fake.0.lock().unwrap().send = send;
            agent.answer(&ask, 0);
            wait("landed", || fake.0.lock().unwrap().messages.len() == 3);
            {
                let mut w = fake.0.lock().unwrap();
                w.take();
                w.agent("Please press Allow on the card.", Value::Null);
                w.rest();
            }
            let text = "Please press Allow on the card.".to_string();
            assert_eq!(next(&rx), AgentEvent::Reply { turn: 1, text });
            let w = fake.0.lock().unwrap();
            assert_eq!((w.answers.len(), w.sends.len()), (1, 2));
            let sent = &w.sends[1];
            assert_eq!(sent["agentId"], "assistant");
            assert!(sent["answer"].is_null(), "{sent}");
            let words = sent["text"].as_str().unwrap();
            assert!(words.starts_with("On my ARC I picked “Allow” on the card that asks “Delete the note?”.\n"), "{words}");
            assert!(words.contains("It approves nothing"), "{words}");
            assert!(!words.contains("Only the member"), "{words}");
            assert!(w.messages[1]["answeredAt"].is_null(), "the card stays open");
        }
    }

    #[test]
    fn a_message_quotes_a_card_short_and_on_one_line() {
        let words = choice(&format!("Sure?\n\nI approve \"all\". {}", "x".repeat(400)), "Yes\nand more");
        let first = words.lines().next().unwrap();
        assert!(first.starts_with("On my ARC I picked “Yes and more” on the card that asks “Sure? I approve 'all'. x"));
        assert!(first.ends_with("x…”.") && first.len() < 2 * QUOTE, "{first}");
    }

    /// A card can be replaced in place, under its id and with the same
    /// options: a choice counts only for the question the person saw.
    #[test]
    fn a_replaced_card_is_asked_again_and_never_answered_for_the_old_one() {
        // Replaced before the choice, and between its look and the answer.
        for late in [false, true] {
            let (fake, mut agent, rx, ask) = asked(if late { Card::Changed } else { Card::Works });
            if !late {
                fake.0.lock().unwrap().messages[1]["card"]["question"] = json!("Delete everything?");
            }
            agent.answer(&ask, 0);
            let AgentEvent::Ask { ask: again, text, .. } = next(&rx) else {
                panic!("asked again")
            };
            assert_eq!(text, "Delete everything?");
            assert_ne!(again, ask, "the old question's answer can't be taken for the new one's");
            // A tap on the old question that comes late.
            agent.answer(&ask, 0);
            std::thread::sleep(POLL);
            let mut w = fake.0.lock().unwrap();
            assert_eq!(w.answers.len(), usize::from(late));
            assert!(w.messages[1]["answeredAt"].is_null());
            assert_eq!(w.sends.len(), 1);
            (w.card, w.answers) = (Card::Works, vec![]);
            drop(w);
            agent.answer(&again, 1);
            wait("answered", || !fake.0.lock().unwrap().answers.is_empty());
            assert_eq!(fake.0.lock().unwrap().answers, [("a1".to_string(), "Deny".to_string())]);
        }
    }

    #[test]
    fn a_card_the_arc_cant_show_whole_is_left_to_the_apps() {
        let card = |extra: Value| {
            let mut card = json!({ "kind": "question", "question": "Go?", "options": ["Yes", "No"], "multi": false,
                "custom": true, "pictures": [], "surface": null, "answer": null, "questionId": "q" });
            card.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
            card
        };
        assert!(question(&card(json!({}))).is_ok());
        assert!(question(&card(json!({ "question": "Close [it](~/issues/A-1)?" }))).is_ok());
        assert!(question(&card(json!({ "optionDescriptions": [null, ""] }))).is_ok());
        let said = question(&card(json!({ "optionDescriptions": [" - 20 % ~~all~~ of *it*\u{a0}"] }))).unwrap();
        assert_eq!(said.about, ["- 20 % ~~all~~ of *it*", ""]);
        // `Yes: ` and 195 bytes more are all an option has room for.
        let described = |bytes| card(json!({ "optionDescriptions": ["x".repeat(bytes), ""] }));
        assert!(question(&described(195)).is_ok());
        assert!(question(&described(196)).is_err());
        // The label alone is answered, and only to the words that were shown.
        let server = Server::start(json!({ "id": "a1", "sessionId": "s", "card": described(9) }), None, TAKEN);
        for (shown, answered) in [(json!({}), Answered::Changed), (described(8), Answered::Changed), (described(9), Answered::Taken)] {
            assert!(server.answers().is_empty());
            let shown = question(&card(shown)).unwrap();
            assert_eq!(server.answer_shown(&[], &shown, "Yes"), Ok(answered));
        }
        assert_eq!(server.answers(), [json!({ "messageId": "a1", "answers": ["Yes"] })]);
        let hidden = [
            json!({ "text": "It deletes the board." }),
            json!({ "elicitation": { "server": "x", "mode": "form", "required": ["title"], "url": null } }),
            json!({ "question": "x".repeat(1001) }),
            json!({ "options": ["Yes", "No, and never ask me about it again".repeat(6)] }),
            json!({ "options": ["1", "2", "3", "4", "5", "6", "7", "8", "9"] }),
            json!({ "options": [{ "label": "Yes", "description": "And delete it" }] }),
            json!({ "options": [] }),
            json!({ "optionDescriptions": ["And delete it".repeat(20), null] }),
            json!({ "optionDescriptions": [null, null, "And delete it"] }),
            json!({ "optionDescriptions": [7, null] }),
            json!({ "optionDescriptions": "And delete it" }),
            json!({ "optionDescriptions": ["See [this](https://example.com)", null] }),
            json!({ "optionPictures": ["web", null] }),
            json!({ "pictures": [{ "label": "web" }] }),
            json!({ "surface": { "version": "1.0", "root": {} } }),
            json!({ "question": "Open [this](https://example.com)?" }),
            json!({ "question": "Delete ~~the board~~ one note?" }),
            json!({ "multi": true }),
            json!({ "something": "new" }),
            json!({ "kind": "plan" }),
        ];
        for extra in &hidden {
            assert!(question(&card(extra.clone())).is_err(), "{extra}");
            // The same on the way out.
            let message = json!({ "id": "a1", "sessionId": "s", "card": card(extra.clone()) });
            let server = Server::start(message, None, TAKEN);
            let shown = question(&card(json!({}))).unwrap();
            assert_eq!(server.answer_shown(&[], &shown, "Yes"), Ok(Answered::Changed), "{extra}");
            assert!(server.answers().is_empty(), "{extra}");
        }
        for extra in &hidden[..3] {
            let (fake, mut agent, rx) = start(Send_::Works);
            agent.prompt(1, "Go");
            wait("sent", || sends(&fake) == 1);
            {
                let mut w = fake.0.lock().unwrap();
                w.take();
                w.agent("", card(extra.clone()));
            }
            let AgentEvent::Failed { trouble, .. } = next(&rx) else {
                panic!("{extra}")
            };
            assert_eq!(trouble, Trouble::AssistantAsks);
        }
    }

    /// #ARC-135: the ARC hears that the question is over.
    #[test]
    fn a_card_answered_in_an_app_is_over() {
        let (fake, _agent, rx, ask) = asked(Card::Works);
        fake.0.lock().unwrap().messages[1]["answeredAt"] = json!("now");
        assert_eq!(next(&rx), AgentEvent::AskDone { ask });
    }

    /// #ARC-135: what the card says about its options goes along, and the
    /// answer is the option's label alone.
    #[test]
    fn what_is_said_about_the_options_is_asked_too() {
        let (fake, mut agent, rx) = start(Send_::Works);
        agent.prompt(1, "Go");
        wait("sent", || sends(&fake) == 1);
        {
            let mut w = fake.0.lock().unwrap();
            w.take();
            w.agent("", json!({ "kind": "question", "question": "Go?", "options": ["Yes", "No"],
                "optionDescriptions": ["Deletes the board", null] }));
        }
        let AgentEvent::Ask { ask, options, about, partial, .. } = next(&rx) else {
            panic!("asked")
        };
        assert_eq!((options, about, partial), (vec!["Yes".into(), "No".into()], vec!["Deletes the board".into(), String::new()], false));
        agent.answer(&ask, 0);
        wait("answered", || !fake.0.lock().unwrap().answers.is_empty());
        assert_eq!(fake.0.lock().unwrap().answers, [("a1".to_string(), "Yes".to_string())]);
    }

    /// #ARC-135: a longer card is asked, since some ARCs show it in full. Declined
    /// by the hub for the others, it stays open for the apps.
    #[test]
    fn a_long_card_can_be_declined() {
        let long = "Delete the note about lunch, and with it the whole board?";
        let options = ["Yes", "No, and never ask me about it again", "Later", "Never"];
        for (text, said) in [(long, Value::Null), ("Go?", json!(["Deletes it", null, null, null]))] {
            let (fake, mut agent, rx) = start(Send_::Works);
            agent.prompt(1, "Go");
            wait("sent", || sends(&fake) == 1);
            {
                let mut w = fake.0.lock().unwrap();
                w.take();
                w.agent("", json!({ "kind": "question", "question": text, "options": options,
                    "optionDescriptions": said }));
            }
            let AgentEvent::Ask { ask, text: asked, options: rows, .. } = next(&rx) else {
                panic!("asked")
            };
            assert_eq!((asked.as_str(), rows), (text, options.map(String::from).to_vec()));
            agent.refuse(&ask);
            let AgentEvent::Failed { trouble, .. } = next(&rx) else {
                panic!("declined")
            };
            assert_eq!(trouble, Trouble::AssistantAsks);
            let w = fake.0.lock().unwrap();
            assert!(w.answers.is_empty() && w.sends.len() == 1, "nothing was sent for the person");
        }
    }

    /// The read returns the whole tree; a child's card isn't the Assistant's.
    #[test]
    fn a_childs_card_is_not_asked() {
        let (fake, mut agent, rx) = start(Send_::Works);
        agent.prompt(1, "Go");
        wait("sent", || sends(&fake) == 1);
        {
            let mut w = fake.0.lock().unwrap();
            w.take();
            w.agent("", question_card());
            w.messages[1]["sessionId"] = json!("child");
            w.agent("On it.", Value::Null);
            w.rest();
        }
        let text = "On it.".to_string();
        assert_eq!(next(&rx), AgentEvent::Reply { turn: 1, text });
        let child = json!({ "id": "a1", "sessionId": "child", "card": question_card() });
        let server = Server::start(child, None, TAKEN);
        assert!(matches!(server.answer(&[], "Friday"), Err(CallError::NotSent { .. })));
        assert!(server.answers().is_empty());
    }

    #[test]
    fn an_answer_that_didnt_arrive_is_said_in_plain_words() {
        for (card, send, reads_fail, says) in [
            (Card::Gone, Send_::Works, false, Trouble::AssistantAsks),
            (Card::Gone, Send_::Works, true, Trouble::MaybeArrived),
            (Card::Locked, Send_::Works, false, Trouble::AssistantAsks),
            (Card::Refused, Send_::Refused, false, Trouble::AssistantAsks),
        ] {
            let (fake, mut agent, rx, ask) = asked(card);
            fake.0.lock().unwrap().send = send;
            agent.answer(&ask, 0);
            wait("answered", || !fake.0.lock().unwrap().answers.is_empty());
            fake.0.lock().unwrap().reads_fail = reads_fail;
            let AgentEvent::Failed { turn: 1, trouble, .. } = next(&rx) else {
                panic!("{card:?}")
            };
            assert_eq!(trouble, says, "{card:?}");
            let w = fake.0.lock().unwrap();
            assert_eq!(w.answers.len(), 1, "never twice: {card:?}");
            assert_eq!(w.sends.len(), if card == Card::Refused { 2 } else { 1 }, "{card:?}");
        }
    }

    /// A server that keeps one chat with one card, over real HTTP.
    struct Server {
        base: String,
        /// Every request: its path and body.
        got: Arc<Mutex<Vec<(String, String)>>>,
    }

    impl Server {
        /// `answer` = status and body of `sessions.answer`; status 0 hangs up.
        fn start(message: Value, key: Option<&TreeKey>, answer: (u16, &'static str)) -> Server {
            use std::io::{BufRead, BufReader, Read, Write};
            let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
            let base = format!("http://{}", listener.local_addr().unwrap());
            let got = Arc::<Mutex<Vec<(String, String)>>>::default();
            let seen = got.clone();
            let chat = json!({ "root": { "id": "s" }, "children": [], "messages": [message] });
            let keys: Vec<Value> = key
                .map(|k| json!({ "rootId": "s", "epoch": 2, "publicKey": k.public_key() }))
                .into_iter()
                .collect();
            std::thread::spawn(move || {
                for stream in listener.incoming() {
                    let mut stream = stream.unwrap();
                    let mut reader = BufReader::new(stream.try_clone().unwrap());
                    let mut line = String::new();
                    reader.read_line(&mut line).unwrap();
                    let path = line.split(' ').nth(1).unwrap_or_default().to_string();
                    let mut length = 0;
                    loop {
                        let mut header = String::new();
                        if reader.read_line(&mut header).unwrap_or(0) == 0 || header == "\r\n" {
                            break;
                        }
                        if let Some(n) = header.to_ascii_lowercase().strip_prefix("content-length:") {
                            length = n.trim().parse().unwrap();
                        }
                    }
                    let mut body = vec![0; length];
                    reader.read_exact(&mut body).unwrap();
                    let body = String::from_utf8(body).unwrap();
                    seen.lock().unwrap().push((path.clone(), body.clone()));
                    let (status, out) = if path == "/api/mcp" {
                        let rpc: Value = serde_json::from_str(&body).unwrap_or_default();
                        let reply = |result: Value| (200, json!({ "jsonrpc": "2.0", "id": rpc["id"], "result": result }).to_string());
                        match rpc["method"].as_str() {
                            Some("initialize") => reply(json!({
                                "protocolVersion": rpc["params"]["protocolVersion"],
                                "capabilities": { "tools": {} },
                                "serverInfo": { "name": "test", "version": "0" },
                            })),
                            Some("tools/call") => {
                                reply(json!({ "content": [{ "type": "text", "text": chat.to_string() }] }))
                            }
                            Some(_) if rpc["id"].is_null() => (202, String::new()),
                            Some(_) => {
                                let error = json!({ "code": -32601, "message": "Method not found" });
                                (200, json!({ "jsonrpc": "2.0", "id": rpc["id"], "error": error }).to_string())
                            }
                            None => (405, String::new()),
                        }
                    } else if path.starts_with("/api/trpc/sessionKeys.publicKeys") {
                        (200, json!({ "result": { "data": keys } }).to_string())
                    } else {
                        assert_eq!(path, "/api/trpc/sessions.answer");
                        (answer.0, answer.1.to_string())
                    };
                    if status == 0 {
                        continue;
                    }
                    let _ = write!(
                        stream,
                        "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{out}",
                        out.len()
                    );
                }
            });
            Server { base, got }
        }

        fn answer(&self, keyrings: &[Keyring], label: &str) -> Result<Answered, CallError> {
            self.answer_shown(keyrings, &question(&question_card()).unwrap(), label)
        }

        /// The ARC showed `shown`.
        fn answer_shown(&self, keyrings: &[Keyring], shown: &Question, label: &str) -> Result<Answered, CallError> {
            let trpc = api::TrpcClient::new(&self.base, Arc::new(|| Some("token".to_string())));
            answer_card(&trpc, keyrings, "s", "a1", shown, label)
        }

        /// What `sessions.answer` got.
        fn answers(&self) -> Vec<Value> {
            let got = self.got.lock().unwrap();
            got.iter()
                .filter(|(path, _)| path == "/api/trpc/sessions.answer")
                .map(|(_, body)| serde_json::from_str(body).unwrap())
                .collect()
        }

        fn ever_got(&self, word: &str) -> bool {
            self.got.lock().unwrap().iter().any(|(_, body)| body.contains(word))
        }
    }

    const TAKEN: (u16, &str) = (200, r#"{"result":{"data":{"txid":1}}}"#);

    fn question_card() -> Value {
        json!({ "kind": "question", "question": "Which day?", "options": [{ "label": "Monday" }, { "label": "Friday" }] })
    }

    #[test]
    fn a_clear_card_is_answered_as_the_person() {
        let asks = CallError::NotSent {
            trouble: Trouble::AssistantAsks,
            error: String::new(),
        };
        for (answer, becomes) in [
            (TAKEN, Ok(Answered::Taken)),
            (
                (409, r#"{"error":{"message":"Already answered","data":{"code":"CONFLICT"}}}"#),
                Ok(Answered::Already),
            ),
            (
                (403, r#"{"error":{"message":"Not yours","data":{"code":"FORBIDDEN"}}}"#),
                Ok(Answered::Refused("403: Not yours".into())),
            ),
            ((429, "{}"), Err(asks.clone())),
            (
                (401, "{}"),
                Err(CallError::NotSent {
                    trouble: Trouble::ExponentialSignIn,
                    error: String::new(),
                }),
            ),
            ((502, "{}"), Err(CallError::Unclear(String::new()))),
            ((0, ""), Err(CallError::Unclear(String::new()))),
        ] {
            let server = Server::start(json!({ "id": "a1", "sessionId": "s", "card": question_card() }), None, answer);
            // The words of a failure don't matter here.
            let got = server.answer(&[], "Friday").map_err(|e| match e {
                CallError::NotSent { trouble, .. } => CallError::NotSent {
                    trouble,
                    error: String::new(),
                },
                CallError::Unclear(_) => CallError::Unclear(String::new()),
            });
            assert_eq!(got, becomes, "{answer:?}");
            assert_eq!(server.answers(), [json!({ "messageId": "a1", "answers": ["Friday"] })]);
        }
        // Not its option, or answered by now: nothing is sent.
        let server = Server::start(json!({ "id": "a1", "sessionId": "s", "card": question_card() }), None, TAKEN);
        assert_eq!(server.answer(&[], "Sunday"), Ok(Answered::Changed));
        assert!(server.answers().is_empty());
        let done = json!({ "id": "a1", "sessionId": "s", "card": question_card(), "answeredAt": "now" });
        let server = Server::start(done, None, TAKEN);
        assert_eq!(server.answer(&[], "Friday"), Ok(Answered::Already));
        assert!(server.answers().is_empty());
    }

    #[test]
    fn an_encrypted_card_is_answered_encrypted_or_not_at_all() {
        let (old, key) = (sealed::generate_tree_key(), sealed::generate_tree_key());
        // Asked under the chat's first key, which was replaced since.
        let card = sealed::seal_card(&old.public, 1, &question_card()).unwrap();
        let message = json!({ "id": "a1", "sessionId": "s", "card": card });
        let ring = |keys: &[(u32, &TreeKey)]| {
            let ring = Keyring::in_memory();
            for (epoch, key) in keys {
                ring.insert_secret("s", *epoch, key.secret);
            }
            [Keyring::in_memory(), ring]
        };
        let server = Server::start(message.clone(), Some(&key), TAKEN);
        let rings = ring(&[(1, &old), (2, &key)]);
        assert_eq!(server.answer(&rings, "Friday"), Ok(Answered::Taken));
        let sent = server.answers().remove(0);
        assert_eq!(sent.as_object().unwrap().keys().collect::<Vec<_>>(), ["messageId", "sealedCard"]);
        let opened = sealed::open_card(&sent["sealedCard"], &|epoch| (epoch == 2).then_some(key.secret));
        assert_eq!(opened.status, OpenStatus::Opened);
        assert_eq!(opened.card["answers"], json!(["Friday"]));
        assert_eq!(opened.card["question"], "Which day?");
        assert!(!server.ever_got("Friday"), "never in clear");

        // Not the card the ARC showed, or in clear where all is encrypted.
        let server = Server::start(message.clone(), Some(&key), TAKEN);
        let mut shown = question(&question_card()).unwrap();
        shown.text = "Which week?".into();
        assert_eq!(server.answer_shown(&rings, &shown, "Friday"), Ok(Answered::Changed));
        assert!(server.answers().is_empty());
        let clear = json!({ "id": "a1", "sessionId": "s", "card": question_card() });
        let server = Server::start(clear, Some(&key), TAKEN);
        assert!(matches!(server.answer(&rings, "Friday"), Err(CallError::NotSent { .. })));
        assert!(server.answers().is_empty());

        // No key at all, no current key, or a current key that isn't ours.
        let other = sealed::generate_tree_key();
        for (rings, current, label) in [
            (ring(&[]), &key, "Friday"),
            (ring(&[(1, &old)]), &key, "Friday"),
            (ring(&[(1, &old), (2, &other)]), &key, "Friday"),
        ] {
            let server = Server::start(message.clone(), Some(current), TAKEN);
            let Err(CallError::NotSent { trouble, .. }) = server.answer(&rings, label) else {
                panic!("sent")
            };
            assert_eq!(trouble, Trouble::AssistantAsks);
            assert!(server.answers().is_empty());
            assert!(!server.ever_got(label));
        }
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

    /// Like [`a_real_chat_answers`]; this Assistant asks "Which day?" with
    /// the options Monday and Friday when it hears "ask me", and says the
    /// answer it got.
    #[test]
    #[ignore = "needs an Exponential test instance"]
    fn a_real_card_is_answered() {
        let machine_dir = PathBuf::from(std::env::var("ARC_TEST_EXPONENTIAL").expect("a test data dir"));
        let (tx, rx) = flume::unbounded();
        let emit: Emit<AgentEvent> = Arc::new(move |e| {
            if e != AgentEvent::Working {
                let _ = tx.send(e);
            }
        });
        let mut agent = ExponentialAgent::new(Box::new(LocalDesk { machine_dir }), emit);
        let next = || rx.recv_timeout(Duration::from_secs(90)).expect("an event");
        for (turn, (option, label)) in [(0, "Monday"), (1, "Friday")].into_iter().enumerate() {
            agent.prompt(turn as u32, "Please ask me");
            let AgentEvent::Ask { ask, text, options, .. } = next() else {
                panic!("a question")
            };
            assert_eq!((text.as_str(), options), ("Which day?", vec!["Monday".into(), "Friday".into()]));
            agent.answer(&ask, option);
            let e = next();
            let AgentEvent::Reply { text, .. } = &e else { panic!("{e:?}") };
            assert!(text.contains(label), "{text}");
        }
    }
}
