//! [`PhoneRunner`]: what a phone app holds. One conversation, one turn at a
//! time, started through eagent's provider seam (`Providers` →
//! `LocalModel`), its events mapped to the few a phone UI (or the ARC link)
//! needs.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use eagent::engine::EventSink;
use eagent::provider::{Brief, HubGrant, HubLevel, LocalModel, Providers, RunHandle, SessionId, Token};
use eagent::wire::frames::ToolUpdateStatus;
use eagent::wire::{ActivityEvent, TurnState};
use sha2::{Digest, Sha256};

use crate::catalog::{self, ModelSpec};
use crate::chat::{ChatModel, Message, Role};
use crate::store::{DownloadError, ModelState, ModelStore};
use crate::tools::{Clock, LocalHub, LocalTool};
use crate::turn::{ToolLoop, TurnScope};

/// The system prompt when the host gives none: product-neutral, written for
/// answers that are read aloud.
pub const DEFAULT_SYSTEM: &str = "You are a voice assistant running entirely on this phone. You know nothing about the present moment or the person's own data except what your tools return, so call a tool whenever one can answer. Answer in one to three short, plain sentences that sound natural when read aloud: no lists, no markdown, no emoji.";

/// The most conversation lines a turn sees (older ones drop off, whole
/// exchanges, [`HISTORY_STEP`] at a time).
pub const HISTORY_LINES: usize = 16;

/// The window moves in steps, not with every turn: while it stands still, a
/// prompt continues the one before and the model rereads none of it
/// ([`crate::reuse`]).
const HISTORY_STEP: usize = 8;

/// Where the in-process hub "answers" (nothing listens: the grant only names
/// it, the [`crate::tools::LocalHub`] serves it in process).
pub const LOCAL_HUB: &str = "http://127.0.0.1/local-hub";

/// A turn as a phone UI sees it.
#[derive(Clone, Debug, PartialEq)]
pub enum RunnerEvent {
    Started,
    /// More of the answer's text.
    Text(String),
    /// A tool call began (`detail` = its arguments as JSON).
    Tool {
        id: String,
        name: String,
        detail: Option<String>,
    },
    ToolDone {
        id: String,
        ok: bool,
        output: String,
    },
    Error(String),
    /// The turn ended; `reply` = the final answer (what to speak).
    Ended {
        reply: String,
    },
}

pub trait TurnListener: Send + Sync {
    fn on_event(&self, event: RunnerEvent);
}

/// One downloadable model and where it stands here.
#[derive(Clone, Debug, PartialEq)]
pub struct ModelInfo {
    pub spec: &'static ModelSpec,
    pub state: ModelState,
    pub consented: bool,
}

pub struct RunnerConfig {
    /// The runner's own dir (models, consent).
    pub data_dir: PathBuf,
    /// The session the conversation is (a backend namespaces it later:
    /// `<backend>:<id>`).
    pub session_id: String,
    pub system: Option<String>,
}

pub struct PhoneRunner {
    store: ModelStore,
    hub: Arc<LocalHub>,
    generator: Arc<ToolLoop>,
    providers: Providers,
    session: SessionId,
    system: Mutex<String>,
    conversation: Arc<Mutex<Vec<Message>>>,
    active: Mutex<Option<RunHandle>>,
}

impl PhoneRunner {
    pub fn new(config: RunnerConfig) -> Result<PhoneRunner, String> {
        PhoneRunner::with_store(ModelStore::new(&config.data_dir), config)
    }

    pub fn with_store(store: ModelStore, config: RunnerConfig) -> Result<PhoneRunner, String> {
        let session = SessionId::new(config.session_id.clone())
            .map_err(|_| format!("`{}` is not a session id", config.session_id))?;
        let hub = Arc::new(LocalHub::new());
        hub.add(Arc::new(Clock))?;
        let generator = Arc::new(ToolLoop::new(hub.clone()));
        // The no-spawn provider set: the in-process model. A host adds
        // eagent's `RemoteSession` here to forward to a computer (#EXP-2746).
        let providers = Providers::new().with(Arc::new(LocalModel::new(generator.clone())));
        Ok(PhoneRunner {
            store,
            hub,
            generator,
            providers,
            session,
            system: Mutex::new(config.system.unwrap_or_else(|| DEFAULT_SYSTEM.to_string())),
            conversation: Arc::new(Mutex::new(Vec::new())),
            active: Mutex::new(None),
        })
    }

    pub fn store(&self) -> &ModelStore {
        &self.store
    }

    // --- models ------------------------------------------------------------

    pub fn models(&self) -> Vec<ModelInfo> {
        catalog::MODELS
            .iter()
            .map(|spec| ModelInfo {
                spec,
                state: self.store.state(spec),
                consented: self.store.consented(spec),
            })
            .collect()
    }

    fn spec(id: &str) -> Result<&'static ModelSpec, String> {
        catalog::find(id).ok_or_else(|| format!("no model `{id}`"))
    }

    /// Why this phone cannot run the on-device model
    /// ([`crate::support::TOO_OLD`]; `None` = it can): show this instead of
    /// the models. [`Self::download`] and [`Self::load`] refuse with it too.
    pub fn unsupported(&self) -> Option<&'static str> {
        crate::support::unsupported()
    }

    pub fn accept(&self, model_id: &str, at_unix: u64) -> Result<(), String> {
        self.store.accept(Self::spec(model_id)?, at_unix)
    }

    pub fn download(&self, model_id: &str, progress: &mut dyn FnMut(u64, u64) -> bool) -> Result<(), DownloadError> {
        if let Some(reason) = self.unsupported() {
            return Err(DownloadError::Failed(reason.to_string()));
        }
        let spec = Self::spec(model_id).map_err(DownloadError::Failed)?;
        self.store.download(spec, progress)
    }

    /// The host downloaded the model itself (iOS's background session):
    /// verify the file at `path` and make it the model.
    pub fn install(&self, model_id: &str, path: &std::path::Path) -> Result<(), DownloadError> {
        let spec = Self::spec(model_id).map_err(DownloadError::Failed)?;
        self.store.install(spec, path)
    }

    /// #ARC-27: one file of the model's bundle (the base or an adapter),
    /// downloaded by the host: verify it against its pin and keep it.
    pub fn install_file(&self, model_id: &str, file: &str, path: &std::path::Path) -> Result<(), DownloadError> {
        let spec = Self::spec(model_id).map_err(DownloadError::Failed)?;
        self.store.install_file(spec, file, path)
    }

    /// Delete a model (and its consent); unloads it when loaded.
    pub fn remove(&self, model_id: &str) -> Result<(), String> {
        if self.loaded_model().as_deref() == Some(model_id) {
            self.generator.set_model(None);
        }
        self.store.remove(Self::spec(model_id)?)
    }

    /// Load a downloaded catalog model (blocks while llama.cpp reads it).
    #[cfg(feature = "llama")]
    pub fn load(&self, model_id: &str) -> Result<(), String> {
        let spec = Self::spec(model_id)?;
        if self.store.state(spec) != ModelState::Ready {
            return Err(format!("{} is not downloaded", spec.name));
        }
        let model = crate::llama::Llama::load(spec, &self.store.path(spec))?;
        self.generator.set_model(Some(Arc::new(model)));
        Ok(())
    }

    /// Run on another model (a platform one, a test double); `None` unloads.
    pub fn set_model(&self, model: Option<Arc<dyn ChatModel>>) {
        self.generator.set_model(model);
    }

    pub fn loaded_model(&self) -> Option<String> {
        self.generator.model_id()
    }

    // --- tools -------------------------------------------------------------

    pub fn add_tool(&self, tool: Arc<dyn LocalTool>) -> Result<(), String> {
        self.hub.add(tool)
    }

    pub fn remove_tools(&self, server: &str) {
        self.hub.remove_server(server);
    }

    /// This phone's own grant: every local module, read and write (it is
    /// the person's phone; a backend's grant narrows it later).
    fn grant(&self) -> HubGrant {
        let seed = format!(
            "{:?}{:?}{}",
            std::time::SystemTime::now(),
            std::thread::current().id(),
            std::process::id()
        );
        let token = Sha256::digest(seed.as_bytes())
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>();
        let token = Token::new(token).expect("64 hex chars");
        self.hub
            .servers()
            .into_iter()
            .fold(HubGrant::new(LOCAL_HUB, token), |grant, server| {
                grant.server(server, HubLevel::Write)
            })
    }

    // --- turns -------------------------------------------------------------

    pub fn set_system(&self, system: impl Into<String>) {
        *self.system.lock().unwrap() = system.into();
    }

    pub fn busy(&self) -> bool {
        self.active.lock().unwrap().as_ref().is_some_and(|run| !run.is_done())
    }

    /// Start a turn on `text`. Returns once it started; everything else
    /// reaches `listener` (from the model's thread).
    pub fn send(&self, text: &str, listener: Arc<dyn TurnListener>) -> Result<(), String> {
        let text = text.trim();
        if text.is_empty() {
            return Err("nothing to send".to_string());
        }
        let mut active = self.active.lock().unwrap();
        if active.as_ref().is_some_and(|run| !run.is_done()) {
            return Err("a turn is still running".to_string());
        }
        let reply = Arc::new(Mutex::new(String::new()));
        let sink: Arc<dyn EventSink> = Arc::new(ListenerSink {
            listener,
            reply: reply.clone(),
        });
        let conversation = self.conversation.clone();
        let history = recent(&conversation.lock().unwrap());
        self.generator.prepare(TurnScope {
            history,
            sink: sink.clone(),
            done: Box::new(move |turn| {
                if let Some(answer) = turn.iter().rev().find(|line| line.role == Role::Assistant) {
                    *reply.lock().unwrap() = answer.content.clone();
                }
                conversation.lock().unwrap().extend(turn);
            }),
        });
        let brief = Brief::new(self.session.clone(), text).system_append(self.system.lock().unwrap().clone());
        let run = self
            .providers
            .start(Some(LocalModel::ID), brief, self.grant(), sink)
            .map_err(|failure| failure.message)?;
        *active = Some(run);
        Ok(())
    }

    /// Stop the running turn (it still ends with [`RunnerEvent::Ended`]).
    pub fn stop(&self) {
        if let Some(run) = self.active.lock().unwrap().as_ref() {
            run.stop();
        }
    }

    /// Forget the conversation.
    pub fn reset(&self) {
        self.conversation.lock().unwrap().clear();
    }

    pub fn conversation(&self) -> Vec<Message> {
        self.conversation.lock().unwrap().clone()
    }
}

/// At most the last [`HISTORY_LINES`], cut at a person's line so no exchange starts
/// half-way.
fn recent(conversation: &[Message]) -> Vec<Message> {
    let from = conversation
        .len()
        .saturating_sub(HISTORY_LINES)
        .next_multiple_of(HISTORY_STEP);
    let start = conversation[from..]
        .iter()
        .position(|line| line.role == Role::User)
        .map_or(conversation.len(), |at| from + at);
    conversation[start..].to_vec()
}

struct ListenerSink {
    listener: Arc<dyn TurnListener>,
    reply: Arc<Mutex<String>>,
}

impl EventSink for ListenerSink {
    fn send(&self, event: ActivityEvent) {
        let event = match event {
            ActivityEvent::Turn {
                state: TurnState::Started,
                ..
            } => RunnerEvent::Started,
            ActivityEvent::Turn {
                state: TurnState::Ended,
                ..
            } => RunnerEvent::Ended {
                reply: self.reply.lock().unwrap().clone(),
            },
            ActivityEvent::Narration { text, .. } => RunnerEvent::Text(text),
            ActivityEvent::Tool { name, detail, id, .. } => RunnerEvent::Tool {
                id: id.unwrap_or_default(),
                name,
                detail,
            },
            ActivityEvent::ToolUpdate { id, status, output, .. } => RunnerEvent::ToolDone {
                id,
                ok: status != Some(ToolUpdateStatus::Failed),
                output: output.unwrap_or_default(),
            },
            ActivityEvent::ApiError { message, .. } => RunnerEvent::Error(message),
            _ => return,
        };
        self.listener.on_event(event);
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use super::*;
    use crate::turn::tests::{call, say, Scripted};

    #[derive(Default)]
    struct Recorder(Mutex<Vec<RunnerEvent>>);

    impl TurnListener for Recorder {
        fn on_event(&self, event: RunnerEvent) {
            self.0.lock().unwrap().push(event);
        }
    }

    impl Recorder {
        fn wait_ended(&self) -> Vec<RunnerEvent> {
            let deadline = Instant::now() + Duration::from_secs(10);
            while Instant::now() < deadline {
                let events = self.0.lock().unwrap().clone();
                if matches!(events.last(), Some(RunnerEvent::Ended { .. })) {
                    return events;
                }
                std::thread::sleep(Duration::from_millis(5));
            }
            panic!("the turn never ended: {:?}", self.0.lock().unwrap());
        }
    }

    fn runner(name: &str) -> PhoneRunner {
        let dir = std::env::temp_dir().join(format!("phone-runner-runner-{name}-{}", std::process::id()));
        PhoneRunner::new(RunnerConfig {
            data_dir: dir,
            session_id: "local:phone".to_string(),
            system: None,
        })
        .unwrap()
    }

    #[test]
    fn a_turn_streams_calls_a_tool_and_ends_with_the_answer() {
        let runner = runner("turn");
        let model = Arc::new(Scripted::new(vec![
            call("clock__now"),
            say("It is noon."),
            say("You're welcome."),
        ]));
        runner.set_model(Some(model.clone()));
        assert_eq!(runner.loaded_model().as_deref(), Some("scripted"));

        let first = Arc::new(Recorder::default());
        runner.send("What time is it?", first.clone()).unwrap();
        let events = first.wait_ended();
        assert_eq!(events[0], RunnerEvent::Started);
        assert!(matches!(&events[1], RunnerEvent::Tool { name, .. } if name == "clock__now"));
        assert!(matches!(&events[2], RunnerEvent::ToolDone { ok: true, .. }));
        assert_eq!(events[3], RunnerEvent::Text("It is noon.".to_string()));
        assert_eq!(
            events[4],
            RunnerEvent::Ended {
                reply: "It is noon.".to_string()
            }
        );
        assert_eq!(model.seen.lock().unwrap()[0].system, DEFAULT_SYSTEM);

        // The next turn sees the first one.
        let second = Arc::new(Recorder::default());
        runner.send("Thanks", second.clone()).unwrap();
        second.wait_ended();
        let seen = model.seen.lock().unwrap();
        assert_eq!(seen[2].messages.len(), 5);
        assert_eq!(runner.conversation().len(), 6);
        runner.reset();
        assert!(runner.conversation().is_empty());
    }

    #[test]
    fn without_a_model_a_turn_does_not_start() {
        let runner = runner("nomodel");
        let err = runner.send("Hi", Arc::new(Recorder::default())).unwrap_err();
        assert!(err.contains("not available"), "{err}");
        assert!(runner.send("  ", Arc::new(Recorder::default())).is_err());
    }

    #[test]
    fn a_failing_model_is_an_error_then_an_end() {
        let runner = runner("fail");
        runner.set_model(Some(Arc::new(Scripted::new(vec![]))));
        let recorder = Arc::new(Recorder::default());
        runner.send("Hi", recorder.clone()).unwrap();
        let events = recorder.wait_ended();
        assert_eq!(events[1], RunnerEvent::Error("out of script".to_string()));
        assert_eq!(events[2], RunnerEvent::Ended { reply: String::new() });
    }

    #[test]
    fn history_keeps_whole_exchanges() {
        let mut lines = Vec::new();
        for n in 0..10 {
            lines.push(Message::user(format!("q{n}")));
            lines.push(Message::assistant("", vec![]));
            lines.push(Message::tool("r"));
            lines.push(Message::assistant(format!("a{n}"), vec![]));
        }
        let kept = recent(&lines);
        assert!(kept.len() <= HISTORY_LINES);
        assert_eq!(kept[0].role, Role::User);
        assert_eq!(kept.last().unwrap().content, "a9");
    }

    #[test]
    fn the_catalog_is_listed_with_its_state() {
        let runner = runner("models");
        let models = runner.models();
        assert_eq!(models.len(), catalog::MODELS.len());
        assert!(models
            .iter()
            .all(|info| info.state == ModelState::Absent && !info.consented));
        assert!(runner.accept("nope", 1).is_err());
    }
}
