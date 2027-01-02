//! The agent a voice turn talks to: the user's own `claude` or `codex`, on
//! the login and model picked for the ARC ([`crate::accounts`]), run through eagent's server-free facade
//! (`eagent::local`). One conversation per backend, resumed across
//! restarts; the ARC's tools (show, tasks, ci) are an MCP server beside the
//! user's own ([`crate::tools`]).

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

use eagent::accounts::AccountStore;
use eagent::agent::CodingAgent;
use eagent::local::{LocalRun, RunRequest};
use eagent::mcp::{McpServerWire, McpWireTransport};
use eagent::wire::activity::{ID_MAX, QUESTION_HEADER_MAX};
use eagent::wire::frames::QuestionOption;
use eagent::wire::{ActivityEvent, TurnState};

use crate::accounts::{self, Choice, Moved};
use crate::speech::Emit;
use crate::trouble::Trouble;

/// What the hub asks of the agent. Calls never block.
pub trait Agent: Send {
    /// The user said `text` in `turn`.
    fn prompt(&mut self, turn: u32, text: &str);
    /// The user picked `option` of the ask `ask`.
    fn answer(&mut self, ask: &str, option: u32);
    /// The ARC can't show all of the ask `ask`, so nobody was asked: it is
    /// declined, never approved, and the agent told why, or left to where the
    /// person can read it. Nothing may keep waiting for it.
    fn refuse(&mut self, ask: &str);
    /// Stop the running turn (a cancel).
    fn interrupt(&mut self);
    /// Give the run up: nothing more comes of it, and the next prompt starts
    /// a fresh one in the same conversation (with the login as it is then).
    fn reset(&mut self) {}
}

/// What the agent answers.
#[derive(Debug, Clone, PartialEq)]
pub enum AgentEvent {
    /// Live activity (the publisher's feed).
    Activity(ActivityEvent),
    /// It is at work (a sign of life, without any words).
    Working,
    /// A needs-you question: `options` by label.
    Ask {
        ask: String,
        text: String,
        options: Vec<String>,
        /// What is said about each option, empty for nothing: only an ARC that
        /// shows every question in full has a place for it.
        about: Vec<String>,
        /// There is more to it than this, which the ARC has no place for.
        partial: bool,
    },
    /// That question needs no answer any more: it was answered elsewhere, or
    /// withdrawn.
    AskDone { ask: String },
    /// The run spends another login than the chosen one: said once, with the
    /// next answer.
    Moved(Moved),
    /// #ARC-66: a screen the answer drew, already checked for the round ARC
    /// (`arc_display::Display::check_drawing_from`): shown as the `show` tool does,
    /// before the turn's [`AgentEvent::Reply`].
    Show(arc_core::bridge::Surface),
    /// `turn`'s answer, whole.
    Reply { turn: u32, text: String },
    /// `turn` could not run; `error` is for the log.
    Failed { turn: u32, trouble: Trouble, error: String },
}

/// Appended to the agent's system prompt, with the drawing guide behind it
/// ([`voice_prompt`]).
const VOICE_PROMPT: &str = "You are answering by voice through ARC, a small remote with a speaker and a small round screen. \
Every reply is read aloud: answer in one or two short spoken sentences, the answer first, no markdown, no lists, no code blocks, no emoji. \
Say numbers and times the way people say them. If there is more to tell, say what matters and offer the rest. \
Ask before anything that costs money, sends something to someone, deletes something or can't be undone. \
To show something on the ARC's screen, call the `show` tool of the `arc` MCP server with target `arc`. Show only what is better seen than heard: a number, a short list, a status, a choice. \
Don't put the spoken sentence on the screen and don't read the screen aloud. It stays until the next `show`, so show only what stays true for a while. \
When the user taps something you showed, you get a message that says what; answer it with another `show`, since text alone does not appear on the screen then. \
Use its `tasks_*` tools for the user's task list. \
Ask questions in your reply; the user answers by voice. \
Your question tool works only for very short ones: at most 30 characters, one choice out of two or three options of at most 15 characters, \
the header a word of the question and no descriptions.";

fn voice_prompt() -> String {
    format!("{VOICE_PROMPT}\n\n{}", arc_core::skill::DRAWING)
}

/// Where the ARC's tools are, for the run's MCP config.
#[derive(Clone, Debug)]
pub struct ToolsEndpoint {
    pub url: String,
    pub token: String,
}

/// The settings of an [`EagentAgent`].
#[derive(Clone, Debug)]
pub struct AgentConfig {
    /// The CLI until one is picked.
    pub agent: CodingAgent,
    /// The picked CLI, login and model ([`Choice`]), read before every
    /// prompt: a new pick is on from the next turn.
    pub choice_file: PathBuf,
    /// Exponential's logins on this computer.
    pub accounts: Option<AccountStore>,
    /// The CLI's binary (`None` = `claude` / `codex` on the PATH).
    pub program: Option<String>,
    /// The working directory of the conversation.
    pub cwd: PathBuf,
    /// Where the conversation id is kept (resume after a restart).
    pub state_file: PathBuf,
    pub tools: Option<ToolsEndpoint>,
}

#[derive(Default)]
struct Turn {
    turn: u32,
    text: String,
    /// The questions asked, for [`Agent::answer`] and [`Agent::refuse`].
    asks: Vec<Asked>,
    /// The agent opened a turn since the last prompt. eagent seeds a fresh
    /// run with an `ended` turn before the first prompt is even sent: taken
    /// as the reply, it answered the ARC's first turn with an empty "Done."
    /// and the real answer arrived after the turn was over, unspoken.
    started: bool,
    /// What the agent reported since the last prompt that kept it from
    /// answering, and its words.
    trouble: Option<(Trouble, String)>,
    /// The forms of which a question was asked.
    forms: Vec<String>,
    /// A question was dismissed, and the agent hears of it in a message of its
    /// own: that one is answered next, so a turn that ends without words
    /// because of the dismissal isn't the answer.
    told: bool,
    /// Counts the resets ([`Agent::reset`]): nothing from before one is
    /// emitted or run.
    epoch: u64,
    /// The live run's number: nothing an earlier run says is emitted.
    run: u64,
}

impl Turn {
    fn is(&self, epoch: u64, run: u64) -> bool {
        (self.epoch, self.run) == (epoch, run)
    }
}

struct Asked {
    id: String,
    /// The keys of the options the ARC got.
    keys: Vec<String>,
    /// Its free-text row takes words instead of an option.
    words: Option<String>,
    /// The form it belongs to.
    form: Option<String>,
}

enum Job {
    /// A prompt, and the epoch it belongs to.
    Prompt {
        epoch: u64,
        turn: u32,
        text: String,
    },
    Answer {
        ask: String,
        option: u32,
    },
    Refuse {
        ask: String,
    },
    Interrupt,
    /// The epoch changed: stop the run.
    Reset,
}

/// The user's claude/codex through eagent. A thread of its own does the
/// work: picking a login asks the CLI, which takes a moment, and the hub
/// must not wait.
pub struct EagentAgent {
    jobs: Option<flume::Sender<Job>>,
    thread: Option<JoinHandle<()>>,
    current: Arc<Mutex<Turn>>,
}

impl EagentAgent {
    pub fn new(config: AgentConfig, emit: Emit<AgentEvent>) -> Self {
        let (jobs, rx) = flume::unbounded();
        let current = Arc::<Mutex<Turn>>::default();
        let mut runner = Runner {
            config,
            emit,
            run: None,
            current: current.clone(),
            told: None,
        };
        let thread = std::thread::Builder::new()
            .name("arc-agent-run".into())
            .spawn(move || {
                for job in rx.iter() {
                    runner.job(job);
                }
                if let Some(live) = runner.run.take() {
                    live.run.stop();
                }
            })
            .map_err(|e| log::error!("arc: the agent's thread: {e}"))
            .ok();
        EagentAgent {
            jobs: Some(jobs),
            thread,
            current,
        }
    }

    fn send(&self, job: Job) {
        if let Some(jobs) = &self.jobs {
            let _ = jobs.send(job);
        }
    }
}

/// Whether `choice`'s CLI is installed and signed in on the login a run
/// would spend (`None` = unknown), and that login's id.
pub fn ready(choice: &Choice, store: Option<&AccountStore>) -> (Option<bool>, Option<String>) {
    let local = accounts::local(choice.agent, None, store);
    if !local.check().ok {
        return (Some(false), None);
    }
    if local.store().is_none() {
        return (local.signed_in(), None);
    }
    match accounts::pick(&local, choice).and_then(|login| login.account) {
        Some(id) => (local.account_signed_in(&id), Some(id)),
        None => (Some(false), None),
    }
}

/// The live run, and what it was started with.
struct Live {
    run: Arc<LocalRun>,
    choice: Choice,
    epoch: u64,
}

struct Runner {
    config: AgentConfig,
    emit: Emit<AgentEvent>,
    run: Option<Live>,
    current: Arc<Mutex<Turn>>,
    /// The last [`Moved`] told (the picked login and the one in use), so a move is said once.
    told: Option<(Option<String>, Option<String>)>,
}

impl Runner {
    fn job(&mut self, job: Job) {
        match job {
            Job::Prompt { epoch, turn, text } => self.prompt(epoch, turn, &text),
            Job::Answer { ask, option } => {
                let keys = {
                    let t = self.current.lock().unwrap();
                    t.asks
                        .iter()
                        .find(|a| a.id == ask)
                        .and_then(|a| a.keys.get(option as usize).cloned())
                };
                if let (Some(live), Some(key)) = (&self.run, keys) {
                    live.run.answer(ask, vec![key], None);
                }
            }
            Job::Refuse { ask } => {
                let words = {
                    let mut t = self.current.lock().unwrap();
                    let Some(at) = t.asks.iter().position(|a| a.id == ask) else { return };
                    // Declined for good: no tap answers it any more.
                    let words = t.asks.remove(at).words;
                    t.told |= words.is_none();
                    words
                };
                let Some(live) = &self.run else { return };
                match words {
                    Some(key) => live.run.answer(ask, vec![key], Some(arc_core::whole::NOT_SEEN.into())),
                    None => {
                        live.run.session().answer_card(&ask, &serde_json::json!({ "dismissed": true }));
                        live.run.send(arc_core::whole::NOT_SEEN);
                    }
                }
            }
            Job::Interrupt => {
                if let Some(live) = &self.run {
                    live.run.interrupt();
                }
            }
            Job::Reset => self.stop(),
        }
    }

    /// Stopping waits for the CLI; the next prompt does not.
    fn stop(&mut self) {
        if let Some(live) = self.run.take() {
            std::thread::spawn(move || live.run.stop());
        }
    }

    fn prompt(&mut self, epoch: u64, turn: u32, text: &str) {
        if self.current.lock().unwrap().epoch != epoch {
            return;
        }
        let choice = Choice::load(&self.config.choice_file, self.config.agent);
        if let Some(live) = &self.run {
            if live.epoch == epoch && live.choice == choice && !live.run.is_done() {
                live.run.send(text);
                return;
            }
            // Another login or model was picked, or the run is over.
            self.current.lock().unwrap().run += 1;
            self.stop();
        }
        if let Err((trouble, error)) = self.start(epoch, choice, text) {
            if self.current.lock().unwrap().epoch == epoch {
                (self.emit)(AgentEvent::Failed { turn, trouble, error });
            }
        }
    }

    fn start(&mut self, epoch: u64, choice: Choice, first: &str) -> Result<(), (Trouble, String)> {
        let unreachable = |error: String| (Trouble::Unreachable, error);
        let name = spoken(choice.agent);
        let local = accounts::local(
            choice.agent,
            self.config.program.as_deref(),
            self.config.accounts.as_ref(),
        );
        let login = accounts::pick(&local, &choice)
            .ok_or_else(|| (Trouble::SignedOut { agent: name }, "no usable login".to_string()))?;
        // Given up while the CLI was asked.
        if self.current.lock().unwrap().epoch != epoch {
            return Ok(());
        }
        let mut req = RunRequest::new(self.config.cwd.clone())
            .prompt(first)
            .system_append(voice_prompt());
        if let Some(account) = &login.account {
            req = req.account(account);
        }
        if let Some(model) = &choice.model {
            req = req.model(model);
        }
        // The conversation goes on, where this login can reopen it.
        let resume = std::fs::read_to_string(&self.config.state_file).unwrap_or_default();
        let resume = resume.trim();
        let resumed = !resume.is_empty() && accounts::can_resume(&local, login.account.as_deref(), resume);
        if resumed {
            req = req.resume(resume);
        }
        log::info!(
            "arc: {} starts on {}, model {}, {}",
            choice.agent,
            login
                .account
                .as_deref()
                .map_or("the CLI's own login".into(), |id| format!("account {id}")),
            choice.model.as_deref().unwrap_or("the CLI's own"),
            if resumed {
                "conversation resumed"
            } else {
                "new conversation"
            },
        );
        match login.moved {
            Some(moved) => {
                let hop = (choice.account.clone(), login.account.clone());
                if self.told.as_ref() != Some(&hop) {
                    self.told = Some(hop);
                    (self.emit)(AgentEvent::Moved(moved));
                }
            }
            None => self.told = None,
        }
        // The worker's EXP_DATA_DIR is its backend's dir: an `exponential`
        // the agent runs works on the machine's.
        if let Some(scope) = runner_core::backends::current() {
            req = req.env("EXP_DATA_DIR", scope.machine_dir.display().to_string());
        }
        if let Some(tools) = &self.config.tools {
            req = req
                .mcp_server(McpServerWire {
                    id: "arc".into(),
                    name: "arc".into(),
                    transport: McpWireTransport::Http { url: tools.url.clone() },
                    headers: vec![("Authorization".into(), "Bearer ${ARC_MCP_TOKEN}".into())],
                    token_env: Some("ARC_MCP_TOKEN".into()),
                    env: vec![],
                    actor: None,
                })
                .env("ARC_MCP_TOKEN", tools.token.clone());
        }
        let number = {
            let mut t = self.current.lock().unwrap();
            t.run += 1;
            t.run
        };
        let run = Arc::new(local.start(req).map_err(|e| unreachable(e.to_string()))?);
        let events = run
            .events()
            .ok_or_else(|| unreachable("the run has no event channel".into()))?
            .clone();
        let (emit, current, state_file, weak) = (
            self.emit.clone(),
            self.current.clone(),
            self.config.state_file.clone(),
            Arc::downgrade(&run),
        );
        std::thread::Builder::new()
            .name("arc-agent".into())
            .spawn(move || {
                let mut saved = false;
                loop {
                    let event = match events.recv_timeout(Duration::from_millis(250)) {
                        Ok(event) => event,
                        // A CLI that died keeps its channel open.
                        Err(flume::RecvTimeoutError::Timeout) => match weak.upgrade() {
                            Some(run) if !run.is_done() => continue,
                            _ => break,
                        },
                        Err(flume::RecvTimeoutError::Disconnected) => break,
                    };
                    if !current.lock().unwrap().is(epoch, number) {
                        return;
                    }
                    if !saved {
                        if let Some(id) = weak.upgrade().and_then(|r| r.native_session_id()) {
                            let _ = std::fs::write(&state_file, id);
                            saved = true;
                        }
                    }
                    let signed_out = || weak.upgrade().is_some_and(|r| r.session().signed_out());
                    let submit = submits(&event, &current.lock().unwrap().forms);
                    if let Some((id, key)) = submit {
                        if let Some(run) = weak.upgrade() {
                            run.answer(id, vec![key], None);
                        }
                        continue;
                    }
                    on_event(&emit, &current, event, name, &signed_out);
                }
                let mut t = current.lock().unwrap();
                if t.is(epoch, number) {
                    let (turn, trouble) = (t.turn, t.trouble.take());
                    drop(t);
                    let (trouble, error) = trouble.unwrap_or((Trouble::Unreachable, "the agent ended".into()));
                    emit(AgentEvent::Failed { turn, trouble, error });
                }
            })
            .map_err(|e| unreachable(e.to_string()))?;
        self.run = Some(Live { run, choice, epoch });
        Ok(())
    }
}

pub(crate) fn spoken(agent: CodingAgent) -> &'static str {
    match agent {
        CodingAgent::Codex => "Codex",
        _ => "Claude",
    }
}

/// The end of a form whose every question was asked and answered by itself
/// (`forms`: those of which one was): its id and the option that hands it in.
/// Nothing in it is new, so it goes in like in Exponential's own chat.
fn submits(event: &ActivityEvent, forms: &[String]) -> Option<(String, String)> {
    match event {
        ActivityEvent::Question {
            id,
            options,
            ask_id: Some(form),
            index: None,
            ..
        } if forms.contains(form) => Some((id.clone(), options.first()?.key.clone())),
        _ => None,
    }
}

/// The question as the ARC gets it, and whether something is missing there
/// beside what is said about its options. Its free-text row is no loss: words
/// can be said.
fn shown(event: &ActivityEvent) -> (String, bool) {
    let ActivityEvent::Question {
        text,
        options,
        multi_select,
        plan_mode,
        id,
        ask_id,
        index,
        header,
        ..
    } = event
    else {
        return (String::new(), true);
    };
    let (text, header) = (text.trim(), header.as_deref().unwrap_or_default().trim());
    let text = if text.to_lowercase().contains(&header.to_lowercase()) {
        text.to_string()
    } else if header.ends_with(['?', '.', '!', ':']) {
        format!("{header} {text}")
    } else {
        format!("{header}: {text}")
    };
    // Cut on the way here without a mark: a header, and a key, which is what the
    // agent gets for an answer.
    let cut = |s: &str, max: usize| s.len() + 3 >= max;
    let cut = cut(header, QUESTION_HEADER_MAX) || options.iter().any(|o| cut(&o.key, ID_MAX));
    // A tool server's form: its fields are only in Exponential's card.
    let form = id.ends_with("#submit");
    // An approval's card names the kind of thing, not all it is about; the end
    // of a form of which nothing was asked says nothing at all.
    let bare = ask_id.is_none() || index.is_none();
    let partial = cut || form || bare || *multi_select == Some(true) || *plan_mode == Some(true);
    (text, partial)
}

/// An option as an ARC shows it: `label: what is said about it`.
pub(crate) fn option_row(label: &str, about: &str) -> String {
    arc_core::whole::plain_spaces(&match about.trim() {
        "" => label.to_string(),
        about => format!("{label}: {about}"),
    })
}

/// What `option` says beside its label.
fn about(option: &QuestionOption) -> String {
    let words = option.description.as_deref().unwrap_or_default().trim();
    if words == option.label.trim() { String::new() } else { words.into() }
}

fn on_event(
    emit: &Emit<AgentEvent>,
    current: &Mutex<Turn>,
    event: ActivityEvent,
    name: &'static str,
    signed_out: &dyn Fn() -> bool,
) {
    match &event {
        // The CLI gave up on a request (its own retries are over).
        ActivityEvent::ApiError {
            message,
            error_type,
            subagent_id: None,
            ..
        } => {
            let trouble = match error_type.as_deref() {
                Some(t) if t.contains("auth") => Trouble::SignedOut { agent: name },
                _ => Trouble::Unreachable,
            };
            current.lock().unwrap().trouble = Some((trouble, message.clone()));
        }
        // Only a refusal counts, not the warning near the limit.
        ActivityEvent::RateLimit {
            status,
            resets_at,
            message,
            ..
        } => {
            let mut t = current.lock().unwrap();
            if eagent::wire::frames::rate_limit_is_wall(status, message.as_deref()) {
                let words = message.clone().unwrap_or_else(|| status.clone());
                t.trouble = Some((
                    Trouble::OutOfQuota {
                        agent: name,
                        resets_at: *resets_at,
                    },
                    words,
                ));
            } else if matches!(t.trouble, Some((Trouble::OutOfQuota { .. }, _))) {
                t.trouble = None;
            }
        }
        ActivityEvent::Narration {
            text,
            subagent_id: None,
            ..
        } => {
            let mut t = current.lock().unwrap();
            if !t.text.is_empty() && !t.text.ends_with(char::is_whitespace) {
                t.text.push(' ');
            }
            t.text.push_str(text.trim());
        }
        ActivityEvent::Question { id, options, ask_id, .. } => {
            let (text, partial) = shown(&event);
            let choices = || options.iter().filter(|o| !o.free_text);
            let mut t = current.lock().unwrap();
            t.asks.retain(|a| a.id != *id);
            if let Some(form) = ask_id.as_ref().filter(|form| !t.forms.contains(form)) {
                t.forms.push(form.clone());
            }
            t.asks.push(Asked {
                id: id.clone(),
                keys: choices().map(|o| o.key.clone()).collect(),
                words: options.iter().find(|o| o.free_text).map(|o| o.key.clone()),
                form: ask_id.clone(),
            });
            drop(t);
            emit(AgentEvent::Ask {
                ask: id.clone(),
                text,
                options: choices().map(|o| o.label.clone()).collect(),
                about: choices().map(about).collect(),
                partial,
            });
        }
        // Without an id: every question of that form.
        ActivityEvent::QuestionResolved { id, ask_id, .. } => {
            let over = |a: &Asked| match id {
                Some(id) => a.id == *id,
                None => a.form.is_some() && a.form == *ask_id,
            };
            let mut t = current.lock().unwrap();
            let (done, open) = std::mem::take(&mut t.asks).into_iter().partition::<Vec<_>, _>(over);
            t.asks = open;
            drop(t);
            for a in done {
                emit(AgentEvent::AskDone { ask: a.id });
            }
        }
        ActivityEvent::Turn {
            state: TurnState::Started,
            ..
        } => current.lock().unwrap().started = true,
        ActivityEvent::Turn {
            state: TurnState::Ended,
            ..
        } => {
            let reply = {
                let mut t = current.lock().unwrap();
                let ended = std::mem::take(&mut t.started);
                let told = ended && std::mem::take(&mut t.told);
                let waits = told && t.text.trim().is_empty() && t.trouble.is_none() && !signed_out();
                (ended && !waits).then(|| (t.turn, std::mem::take(&mut t.text), t.trouble.take()))
            };
            if let Some((turn, text, trouble)) = reply {
                let trouble = if signed_out() {
                    Some((Trouble::SignedOut { agent: name }, "signed out".to_string()))
                } else {
                    trouble.filter(|_| text.trim().is_empty())
                };
                emit(match trouble {
                    Some((trouble, error)) => AgentEvent::Failed { turn, trouble, error },
                    None => AgentEvent::Reply { turn, text },
                });
            }
        }
        _ => {}
    }
    emit(AgentEvent::Activity(event));
}

impl Agent for EagentAgent {
    fn prompt(&mut self, turn: u32, text: &str) {
        let epoch = {
            let mut t = self.current.lock().unwrap();
            t.turn = turn;
            t.text.clear();
            t.started = false;
            t.told = false;
            t.trouble = None;
            t.epoch
        };
        self.send(Job::Prompt {
            epoch,
            turn,
            text: text.into(),
        });
    }

    fn answer(&mut self, ask: &str, option: u32) {
        self.send(Job::Answer {
            ask: ask.into(),
            option,
        });
    }

    fn refuse(&mut self, ask: &str) {
        self.send(Job::Refuse { ask: ask.into() });
    }

    fn interrupt(&mut self) {
        self.send(Job::Interrupt);
    }

    fn reset(&mut self) {
        let mut t = self.current.lock().unwrap();
        *t = Turn {
            epoch: t.epoch + 1,
            run: t.run,
            ..Turn::default()
        };
        drop(t);
        self.send(Job::Reset);
    }
}

impl Drop for EagentAgent {
    fn drop(&mut self) {
        // The thread ends with its queue, the run with the thread.
        self.jobs = None;
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn narration(text: &str) -> ActivityEvent {
        ActivityEvent::Narration {
            text: text.into(),
            before_question_id: None,
            message_id: None,
            subagent_id: None,
            at: None,
        }
    }

    /// What one prompted turn of `events` comes to.
    fn outcome(events: Vec<ActivityEvent>, signed_out: bool) -> Vec<AgentEvent> {
        let got = Arc::new(Mutex::new(Vec::new()));
        let sink = got.clone();
        let emit: Emit<AgentEvent> = Arc::new(move |e| {
            if !matches!(e, AgentEvent::Activity(_)) {
                sink.lock().unwrap().push(e);
            }
        });
        let current = Mutex::new(Turn {
            turn: 2,
            ..Turn::default()
        });
        on_event(
            &emit,
            &current,
            ActivityEvent::turn(TurnState::Started),
            "Claude",
            &|| false,
        );
        for e in events {
            on_event(&emit, &current, e, "Claude", &|| signed_out);
        }
        on_event(
            &emit,
            &current,
            ActivityEvent::turn(TurnState::Ended),
            "Claude",
            &|| signed_out,
        );
        let got = got.lock().unwrap().clone();
        got
    }

    fn question(id: &str, header: &str, text: &str, options: &[(&str, &str)]) -> ActivityEvent {
        let mut options: Vec<_> = options
            .iter()
            .map(|(label, about)| {
                json!({ "label": label, "key": label.to_lowercase(), "description": about, "freeText": false })
            })
            .collect();
        options.push(json!({ "label": "Type something.", "key": "text", "freeText": true }));
        serde_json::from_value(json!({
            "kind": "question", "id": id, "askId": "a", "index": 1, "total": 1,
            "header": header, "text": text, "options": options,
        }))
        .unwrap()
    }

    /// #ARC-135: what the CLI's question says beside its text and options
    /// goes to the ARC too, or is known to be missing there.
    #[test]
    fn nothing_of_a_question_is_left_out_silently() {
        let plain = question("a#0", "Drink", "Tea or coffee?", &[("Tea", ""), ("Coffee", "Coffee")]);
        assert_eq!(shown(&plain), ("Drink: Tea or coffee?".into(), false));
        let asked = outcome(vec![plain], false).remove(0);
        let AgentEvent::Ask { options, about, partial, .. } = asked else { panic!("{asked:?}") };
        assert_eq!((options, partial), (vec!["Tea".to_string(), "Coffee".into()], false), "words can be said");
        assert_eq!(about, ["", ""]);
        let within = question("a#0", "drink", "Which drink?", &[("Tea", "")]);
        assert_eq!(shown(&within).0, "Which drink?");
        // Codex puts the question into the header.
        let codex = question("a#0", "Which drink?", "Drink of the day", &[("Tea", "")]);
        assert_eq!(shown(&codex).0, "Which drink? Drink of the day");

        let described = question("a#0", "", "Go on?", &[("Yes", " Deletes the branch "), ("No", "")]);
        let asked = outcome(vec![described], false).remove(0);
        let AgentEvent::Ask { options, about, partial, .. } = asked else { panic!("{asked:?}") };
        assert_eq!((options, partial), (vec!["Yes".to_string(), "No".into()], false));
        assert_eq!(about, ["Deletes the branch", ""]);
        let long = "x".repeat(ID_MAX);
        assert!(shown(&question("a#0", "", "Go on?", &[(&long, "")])).1, "its key may be cut");
        assert!(shown(&question("a#0", &"x".repeat(QUESTION_HEADER_MAX), "Go on?", &[("Yes", "")])).1);
        assert!(shown(&question("a#submit", "", "Go on?", &[("Submit", "")])).1, "a form");
        for (field, on) in [("multiSelect", true), ("planMode", true)] {
            let mut v = serde_json::to_value(question("a#0", "", "Go on?", &[("Yes", "")])).unwrap();
            v[field] = json!(on);
            assert!(shown(&serde_json::from_value(v).unwrap()).1, "{field}");
        }
    }

    /// #ARC-135: it goes away on the ARC too, by itself or with its form.
    #[test]
    fn a_question_that_is_over_is_told() {
        let question = |id: &str, form: Option<&str>| {
            serde_json::from_value::<ActivityEvent>(
                json!({ "kind": "question", "id": id, "askId": form, "text": "Which?", "options": [{ "label": "A", "key": "a", "freeText": false }] }),
            )
            .unwrap()
        };
        let over = |id: Option<&str>, form: Option<&str>| {
            let events = [question("f#0", Some("f")), question("f#1", Some("f")), question("g", None)];
            let done = serde_json::from_value(json!({ "kind": "question_resolved", "id": id, "askId": form })).unwrap();
            let told = outcome(events.into_iter().chain([done]).collect(), false).into_iter();
            told.filter_map(|e| match e {
                AgentEvent::AskDone { ask } => Some(ask),
                _ => None,
            })
            .collect::<Vec<_>>()
        };
        assert_eq!(over(Some("f#1"), Some("f")), ["f#1"]);
        assert_eq!(over(None, Some("f")), ["f#0", "f#1"]);
        assert!(over(Some("x"), None).is_empty() && over(None, None).is_empty());
    }

    /// Only the end of a form goes in by itself, never a question.
    #[test]
    fn only_an_answered_form_is_handed_in() {
        let one = question("a#0", "", "Go on?", &[("Yes", "")]);
        let forms = ["a".to_string()];
        assert_eq!(submits(&one, &forms), None);
        let end = |ask: Option<&str>| {
            let mut v = json!({ "kind": "question", "id": "a#submit", "text": "Go on?",
                "options": [{ "label": "Submit", "key": "submit", "freeText": false }] });
            if let Some(ask) = ask {
                v["askId"] = json!(ask);
            }
            serde_json::from_value::<ActivityEvent>(v).unwrap()
        };
        assert_eq!(submits(&end(Some("a")), &forms), Some(("a#submit".into(), "submit".into())));
        assert_eq!(submits(&end(Some("a")), &[]), None, "nothing of it was asked");
        assert!(shown(&end(Some("a"))).1);
        assert_eq!(submits(&end(None), &forms), None, "an approval");
        assert!(shown(&end(None)).1, "an approval says too little on the ARC");
    }

    /// A dismissed question can end the turn before the agent hears why: the
    /// ARC then waits for what it says to that, and never gets "Done.".
    #[test]
    fn a_turn_that_ended_by_a_dismissal_is_not_the_answer() {
        let replies = |told: bool, first: &[&str]| {
            let got = Arc::new(Mutex::new(Vec::new()));
            let sink = got.clone();
            let emit: Emit<AgentEvent> = Arc::new(move |e| {
                if let AgentEvent::Reply { text, .. } = e {
                    sink.lock().unwrap().push(text);
                }
            });
            let current = Mutex::new(Turn { told, ..Turn::default() });
            for words in [first, &["Shall I?"]] {
                let mut turn = vec![ActivityEvent::turn(TurnState::Started)];
                turn.extend(words.iter().map(|w| narration(w)));
                turn.push(ActivityEvent::turn(TurnState::Ended));
                for e in turn {
                    on_event(&emit, &current, e, "Codex", &|| false);
                }
            }
            let got = got.lock().unwrap().clone();
            got
        };
        assert_eq!(replies(true, &[]), ["Shall I?"]);
        assert_eq!(replies(false, &[]), ["", "Shall I?"]);
        assert_eq!(replies(true, &["Then not."]), ["Then not.", "Shall I?"]);
    }

    /// #ARC-40: a turn the agent could not answer says why, never "Done.".
    #[test]
    fn a_turn_the_agent_could_not_answer_fails_with_the_reason() {
        let failed = |trouble, error: &str| {
            vec![AgentEvent::Failed {
                turn: 2,
                trouble,
                error: error.into(),
            }]
        };
        let refused = "API Error: Connection refused";
        assert_eq!(
            outcome(
                vec![ActivityEvent::api_error(refused, Some("server_error".into()))],
                false
            ),
            failed(Trouble::Unreachable, refused)
        );
        let quota = Trouble::OutOfQuota {
            agent: "Claude",
            resets_at: Some(1_797_361_200_000),
        };
        assert_eq!(
            outcome(
                vec![ActivityEvent::rate_limit("rejected", Some(1_797_361_200_000), None)],
                false
            ),
            failed(quota, "rejected")
        );
        assert_eq!(
            outcome(vec![], true),
            failed(Trouble::SignedOut { agent: "Claude" }, "signed out")
        );
        // A warning near the limit, or an error it got over: the answer counts.
        let answered = vec![AgentEvent::Reply {
            turn: 2,
            text: "It is four.".into(),
        }];
        assert_eq!(
            outcome(
                vec![
                    ActivityEvent::rate_limit("allowed_warning", Some(1_797_361_200_000), None),
                    ActivityEvent::api_error(refused, Some("server_error".into())),
                    narration("It is four."),
                ],
                false
            ),
            answered
        );
    }

    #[test]
    fn the_seeded_ended_turn_is_not_a_reply() {
        let got = Arc::new(Mutex::new(Vec::new()));
        let sink = got.clone();
        let emit: Emit<AgentEvent> = Arc::new(move |e| {
            if let AgentEvent::Reply { turn, text } = e {
                sink.lock().unwrap().push((turn, text));
            }
        });
        let current = Mutex::new(Turn {
            turn: 2,
            ..Turn::default()
        });
        // A fresh run: the seed, then the prompt's turn.
        on_event(
            &emit,
            &current,
            ActivityEvent::turn(TurnState::Ended),
            "Claude",
            &|| false,
        );
        on_event(
            &emit,
            &current,
            ActivityEvent::turn(TurnState::Started),
            "Claude",
            &|| false,
        );
        on_event(
            &emit,
            &current,
            narration("Your task list is empty."),
            "Claude",
            &|| false,
        );
        on_event(
            &emit,
            &current,
            ActivityEvent::turn(TurnState::Ended),
            "Claude",
            &|| false,
        );
        // A repeated end says nothing new.
        on_event(
            &emit,
            &current,
            ActivityEvent::turn(TurnState::Ended),
            "Claude",
            &|| false,
        );
        assert_eq!(*got.lock().unwrap(), vec![(2, "Your task list is empty.".to_string())]);
    }

    /// #EXP-2806: each run starts on the picked login and model, a new pick
    /// counts from the next prompt, and a walled login moves once, said once.
    #[cfg(unix)]
    #[test]
    fn a_run_starts_on_the_picked_login_and_model() {
        use std::os::unix::fs::PermissionsExt;
        let rows = [("0000000a", "a@x.at", true, 45), ("0000000b", "b@x.at", true, 100)];
        let (dir, store) = crate::accounts::tests::logins("run", &rows);
        // A claude that is signed in, notes how it was started and ends.
        let (program, log) = (dir.join("claude"), dir.join("log"));
        let script = format!(
            "#!/bin/sh\ncase \"$*\" in *auth*status*) echo '{{\"loggedIn\":true}}'; exit 0;; esac\n\
             echo \"$CLAUDE_CONFIG_DIR $*\" | tr '\\n' ' ' >> '{0}'; echo >> '{0}'\n",
            log.display()
        );
        std::fs::write(&program, script).unwrap();
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
        // a's conversation; b's folder does not have it.
        let projects = dir.join("agents/claude/0000000a/projects/-home");
        std::fs::create_dir_all(&projects).unwrap();
        std::fs::write(projects.join("conv-1.jsonl"), "").unwrap();
        std::fs::write(dir.join("agent-session"), "conv-1").unwrap();

        let choice_file = dir.join("agent.json");
        let choose = |account: &str, model: &str| {
            let choice = Choice {
                agent: CodingAgent::Claude,
                account: Some(account.into()),
                model: Some(model.into()),
            };
            std::fs::write(&choice_file, serde_json::to_vec(&choice).unwrap()).unwrap();
        };
        let (tx, rx) = flume::unbounded();
        let mut agent = EagentAgent::new(
            AgentConfig {
                agent: CodingAgent::Codex,
                choice_file: choice_file.clone(),
                accounts: Some(store),
                program: Some(program.display().to_string()),
                cwd: dir.clone(),
                state_file: dir.join("agent-session"),
                tools: None,
            },
            Arc::new(move |e| {
                if !matches!(e, AgentEvent::Activity(_)) {
                    let _ = tx.send(e);
                }
            }),
        );
        // The moves told up to the fake's end, and its last start.
        let mut turn = 0;
        let mut prompt = || {
            turn += 1;
            agent.prompt(turn, "hi");
            let mut moves = vec![];
            loop {
                let e = rx.recv_timeout(Duration::from_secs(30)).expect("the run ends");
                let end = matches!(&e, AgentEvent::Failed { turn: t, .. } if *t == turn);
                if let AgentEvent::Moved(moved) = e {
                    moves.push(moved);
                }
                if end {
                    break;
                }
            }
            agent.reset(); // as the hub does
            let started = std::fs::read_to_string(&log).unwrap();
            (moves, started.lines().last().unwrap().to_string())
        };
        let on_a = dir.join("agents/claude/0000000a").display().to_string();

        choose("0000000a", "opus");
        let (moves, started) = prompt();
        assert_eq!(moves, vec![]);
        assert!(started.starts_with(&on_a), "{started}");
        assert!(started.contains("opus") && started.contains("conv-1"), "{started}");

        choose("0000000b", "haiku");
        let (moves, started) = prompt();
        let [moved] = moves.as_slice() else { panic!("{moves:?}") };
        assert_eq!(moved.agent, CodingAgent::Claude);
        assert!(matches!(moved.why, crate::accounts::Why::OutOfQuota(Some(_))));
        assert!(started.starts_with(&on_a) && started.contains("haiku"), "{started}");
        assert_eq!(prompt().0, vec![], "said once");
        drop(agent);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
