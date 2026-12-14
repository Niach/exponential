//! [`LocalRunner`]: the phone's on-device model and one local conversation
//! per session. Taken from arc's `arc-mobile-ffi` runner facade (#ARC-9),
//! keyed by session: the model loads once and every conversation shares it
//! (one turn at a time, [`crate::pickup`]).

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};

use phone_runner::{catalog, ChatModel, ModelState, ModelStore, PhoneRunner, RunnerConfig, RunnerEvent};

use crate::RunnerError;

#[derive(Debug, Clone, PartialEq, uniffi::Enum)]
pub enum ModelStatus {
    Absent,
    /// A download stopped part-way.
    Partial { bytes: u64 },
    Ready,
}

/// One downloadable model.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct LocalModelInfo {
    /// The catalog id (`qwen3.5-2b`): a session's `model`.
    pub id: String,
    pub name: String,
    pub licence: String,
    /// Download size.
    pub bytes: u64,
    pub status: ModelStatus,
    /// A person agreed to download it.
    pub consented: bool,
    /// The one to offer on this phone (by its RAM).
    pub recommended: bool,
}

/// A turn as the app sees it.
#[derive(Debug, Clone, PartialEq, uniffi::Enum)]
pub enum TurnEvent {
    Started,
    /// More of the answer's text.
    Text { text: String },
    Tool { id: String, name: String, detail: Option<String> },
    ToolDone { id: String, ok: bool, output: String },
    Error { message: String },
    /// The turn ended: `reply` = the session's reply.
    Ended { reply: String },
}

impl From<RunnerEvent> for TurnEvent {
    fn from(event: RunnerEvent) -> Self {
        match event {
            RunnerEvent::Started => TurnEvent::Started,
            RunnerEvent::Text(text) => TurnEvent::Text { text },
            RunnerEvent::Tool { id, name, detail } => TurnEvent::Tool { id, name, detail },
            RunnerEvent::ToolDone { id, ok, output } => TurnEvent::ToolDone { id, ok, output },
            RunnerEvent::Error(message) => TurnEvent::Error { message },
            RunnerEvent::Ended { reply } => TurnEvent::Ended { reply },
        }
    }
}

/// One earlier line of a session (a conversation this process has not
/// held yet: the app restarted, the session moved here).
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct EarlierLine {
    /// A person's line (else the agent's).
    pub from_person: bool,
    pub text: String,
}

/// Gets a turn's events (on the model's thread).
#[uniffi::export(with_foreign)]
pub trait TurnObserver: Send + Sync {
    fn on_event(&self, event: TurnEvent);
}

/// A download's progress; `false` cancels (the part stays for a resume).
#[uniffi::export(with_foreign)]
pub trait DownloadObserver: Send + Sync {
    fn on_progress(&self, done: u64, total: u64) -> bool;
}

/// A platform model in place of the downloaded one (a test double, Apple
/// Foundation Models, Gemini Nano): the chat as JSON in (`{system, tools,
/// messages}`), the reply as JSON out (`{text, tool_calls: [{name,
/// arguments}]}`).
#[uniffi::export(with_foreign)]
pub trait PlatformModel: Send + Sync {
    fn id(&self) -> String;
    fn respond(&self, chat_json: String) -> Result<String, RunnerError>;
}

struct Platform(Arc<dyn PlatformModel>);

impl ChatModel for Platform {
    fn id(&self) -> String {
        self.0.id()
    }

    fn respond(
        &self,
        chat: &phone_runner::Chat,
        emit: &mut dyn FnMut(&str),
        _stop: &AtomicBool,
    ) -> Result<phone_runner::ModelReply, String> {
        let chat = serde_json::to_string(chat).map_err(|err| err.to_string())?;
        let reply = self.0.respond(chat).map_err(|err| err.to_string())?;
        let reply: phone_runner::ModelReply =
            serde_json::from_str(&reply).map_err(|err| format!("the platform model's reply: {err}"))?;
        emit(&reply.text);
        Ok(reply)
    }
}

struct Observer(Arc<dyn TurnObserver>);

impl phone_runner::TurnListener for Observer {
    fn on_event(&self, event: RunnerEvent) {
        self.0.on_event(event.into());
    }
}

fn now_unix() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// The conversation's session id at the runner (`<backend>:<id>`, #EXP-2751).
fn runner_session(session_id: &str) -> String {
    format!("exponential:{session_id}")
}

/// The system prompt of a conversation this process starts mid-way: the
/// session's own, then what was said before.
pub fn system_with_earlier(system: &str, earlier: &[EarlierLine]) -> String {
    if earlier.is_empty() {
        return system.to_string();
    }
    let lines = earlier
        .iter()
        .map(|line| format!("{}: {}", if line.from_person { "Person" } else { "You" }, line.text.trim()))
        .collect::<Vec<_>>()
        .join("\n");
    format!("{system}\n\nEarlier in this conversation:\n{lines}")
}

/// The phone's local agent: its models and its sessions' conversations.
#[derive(uniffi::Object)]
pub struct LocalRunner {
    data_dir: PathBuf,
    store: ModelStore,
    model: Mutex<Option<Arc<dyn ChatModel>>>,
    conversations: Mutex<HashMap<String, Arc<PhoneRunner>>>,
}

impl LocalRunner {
    fn spec(id: &str) -> Result<&'static catalog::ModelSpec, RunnerError> {
        catalog::find(id).ok_or_else(|| RunnerError::from(format!("no model `{id}`")))
    }

    fn set_model(&self, model: Option<Arc<dyn ChatModel>>) {
        for conversation in self.conversations.lock().unwrap().values() {
            conversation.set_model(model.clone());
        }
        *self.model.lock().unwrap() = model;
    }
}

#[uniffi::export]
impl LocalRunner {
    /// `data_dir`: the app's own (models and consent live under it).
    #[uniffi::constructor]
    pub fn new(data_dir: String) -> Arc<Self> {
        let data_dir = PathBuf::from(data_dir);
        Arc::new(LocalRunner {
            store: ModelStore::new(&data_dir),
            data_dir,
            model: Mutex::new(None),
            conversations: Mutex::new(HashMap::new()),
        })
    }

    /// The catalog with this phone's state; `ram_bytes` picks the
    /// recommended one.
    pub fn models(&self, ram_bytes: u64) -> Vec<LocalModelInfo> {
        let recommended = catalog::recommended(ram_bytes).id;
        catalog::MODELS
            .iter()
            .map(|spec| LocalModelInfo {
                id: spec.id.to_string(),
                name: spec.name.to_string(),
                licence: spec.licence.to_string(),
                bytes: spec.total_bytes(),
                status: match self.store.state(spec) {
                    ModelState::Absent => ModelStatus::Absent,
                    ModelState::Partial(bytes) => ModelStatus::Partial { bytes },
                    ModelState::Ready => ModelStatus::Ready,
                },
                consented: self.store.consented(spec),
                recommended: spec.id == recommended,
            })
            .collect()
    }

    /// A person agreed to download `model_id` (the consent dialog's button).
    pub fn accept(&self, model_id: String) -> Result<(), RunnerError> {
        Ok(self.store.accept(Self::spec(&model_id)?, now_unix())?)
    }

    /// Download (or resume) and verify. Blocks. Refuses without consent.
    pub fn download(&self, model_id: String, observer: Arc<dyn DownloadObserver>) -> Result<(), RunnerError> {
        // An interrupted download keeps its part for the next try (#ARC-13).
        self.store
            .download(Self::spec(&model_id)?, &mut |done, total| observer.on_progress(done, total))
            .map_err(|err| RunnerError::from(String::from(err)))
    }

    /// Delete the model and its consent (unloads it when loaded).
    pub fn remove(&self, model_id: String) -> Result<(), RunnerError> {
        if self.loaded_model().as_deref() == Some(model_id.as_str()) {
            self.set_model(None);
        }
        Ok(self.store.remove(Self::spec(&model_id)?)?)
    }

    /// Load a downloaded model (a no-op when it is the loaded one). Blocks
    /// (seconds).
    pub fn load(&self, model_id: String) -> Result<(), RunnerError> {
        if self.loaded_model().as_deref() == Some(model_id.as_str()) {
            return Ok(());
        }
        let spec = Self::spec(&model_id)?;
        if self.store.state(spec) != ModelState::Ready {
            return Err(format!("{} is not downloaded", spec.name).into());
        }
        #[cfg(feature = "llama")]
        {
            let model = phone_runner::llama::Llama::load(spec, &self.store.path(spec))?;
            self.set_model(Some(Arc::new(model)));
            Ok(())
        }
        #[cfg(not(feature = "llama"))]
        Err("this build has no on-device runtime".to_string().into())
    }

    pub fn loaded_model(&self) -> Option<String> {
        self.model.lock().unwrap().as_ref().map(|model| model.id())
    }

    /// Run on a platform model instead (`None` unloads).
    pub fn use_platform_model(&self, model: Option<Arc<dyn PlatformModel>>) {
        self.set_model(model.map(|model| Arc::new(Platform(model)) as Arc<dyn ChatModel>));
    }

    /// Start a turn of `session_id` on `text`; its events reach `observer`.
    /// `system` (the session's brief) and `earlier` (its conversation so
    /// far) only seed a conversation this process does not hold yet.
    pub fn send(
        &self,
        session_id: String,
        system: String,
        earlier: Vec<EarlierLine>,
        text: String,
        observer: Arc<dyn TurnObserver>,
    ) -> Result<(), RunnerError> {
        let conversation = {
            let mut conversations = self.conversations.lock().unwrap();
            match conversations.get(&session_id) {
                Some(conversation) => conversation.clone(),
                None => {
                    let conversation = Arc::new(PhoneRunner::new(RunnerConfig {
                        data_dir: self.data_dir.clone(),
                        session_id: runner_session(&session_id),
                        system: Some(system_with_earlier(&system, &earlier)),
                    })?);
                    conversation.set_model(self.model.lock().unwrap().clone());
                    conversations.insert(session_id, conversation.clone());
                    conversation
                }
            }
        };
        Ok(conversation.send(&text, Arc::new(Observer(observer)))?)
    }

    /// Stop the session's running turn (it still ends with `Ended`).
    pub fn stop(&self, session_id: String) {
        if let Some(conversation) = self.conversations.lock().unwrap().get(&session_id) {
            conversation.stop();
        }
    }

    /// A turn runs in any session.
    pub fn busy(&self) -> bool {
        self.conversations.lock().unwrap().values().any(|conversation| conversation.busy())
    }

    /// Whether this process holds the session's conversation.
    pub fn holds(&self, session_id: String) -> bool {
        self.conversations.lock().unwrap().contains_key(&session_id)
    }

    /// Drop the session's conversation (it ended, it moved away).
    pub fn forget(&self, session_id: String) {
        if let Some(conversation) = self.conversations.lock().unwrap().remove(&session_id) {
            conversation.stop();
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use super::*;

    /// Answers with the last person's line, after reading the system prompt.
    struct Echo;

    impl PlatformModel for Echo {
        fn id(&self) -> String {
            "echo".to_string()
        }

        fn respond(&self, chat_json: String) -> Result<String, RunnerError> {
            let chat: serde_json::Value = serde_json::from_str(&chat_json).unwrap();
            let last = chat["messages"].as_array().unwrap().last().unwrap()["content"]
                .as_str()
                .unwrap()
                .to_string();
            let earlier = chat["system"].as_str().unwrap().contains("Person: before");
            Ok(serde_json::json!({ "text": format!("{last} ({earlier})") }).to_string())
        }
    }

    #[derive(Default)]
    struct Events(Mutex<Vec<TurnEvent>>);

    impl TurnObserver for Events {
        fn on_event(&self, event: TurnEvent) {
            self.0.lock().unwrap().push(event);
        }
    }

    impl Events {
        fn reply(&self) -> String {
            let deadline = Instant::now() + Duration::from_secs(10);
            loop {
                if let Some(TurnEvent::Ended { reply }) = self.0.lock().unwrap().last() {
                    return reply.clone();
                }
                assert!(Instant::now() < deadline, "no end");
                std::thread::sleep(Duration::from_millis(5));
            }
        }
    }

    fn runner(name: &str) -> (Arc<LocalRunner>, PathBuf) {
        let dir = std::env::temp_dir().join(format!("phone-runner-ffi-{name}-{}", std::process::id()));
        (LocalRunner::new(dir.to_string_lossy().into_owned()), dir)
    }

    #[test]
    fn each_session_is_its_own_conversation_on_one_model() {
        let (runner, dir) = runner("sessions");
        assert!(runner.send("s1".into(), "sys".into(), vec![], "hi".into(), Arc::new(Events::default())).is_err());
        runner.use_platform_model(Some(Arc::new(Echo)));
        assert_eq!(runner.loaded_model().as_deref(), Some("echo"));

        let first = Arc::new(Events::default());
        runner.send("s1".into(), "sys".into(), vec![], "hello".into(), first.clone()).unwrap();
        assert_eq!(first.reply(), "hello (false)");
        assert!(runner.holds("s1".into()) && !runner.holds("s2".into()));

        let earlier = vec![EarlierLine {
            from_person: true,
            text: "before".into(),
        }];
        let second = Arc::new(Events::default());
        runner.send("s2".into(), "sys".into(), earlier, "again".into(), second.clone()).unwrap();
        assert_eq!(second.reply(), "again (true)");
        assert!(!runner.busy());

        runner.forget("s1".into());
        assert!(!runner.holds("s1".into()));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn models_need_consent_and_a_download() {
        let (runner, dir) = runner("models");
        let models = runner.models(8 << 30);
        assert!(models.iter().all(|model| model.status == ModelStatus::Absent && !model.consented));
        assert_eq!(models.iter().filter(|model| model.recommended).count(), 1);
        struct Never;
        impl DownloadObserver for Never {
            fn on_progress(&self, _done: u64, _total: u64) -> bool {
                false
            }
        }
        assert!(runner.download(models[0].id.clone(), Arc::new(Never)).is_err(), "no consent");
        assert!(runner.load(models[0].id.clone()).is_err(), "not downloaded");
        runner.accept(models[0].id.clone()).unwrap();
        assert!(runner.models(8 << 30)[0].consented);
        assert!(runner.accept("nope".into()).is_err());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn earlier_lines_follow_the_system_prompt() {
        assert_eq!(system_with_earlier("S", &[]), "S");
        let earlier = [
            EarlierLine {
                from_person: true,
                text: " q ".into(),
            },
            EarlierLine {
                from_person: false,
                text: "a".into(),
            },
        ];
        assert_eq!(
            system_with_earlier("S", &earlier),
            "S\n\nEarlier in this conversation:\nPerson: q\nYou: a"
        );
    }
}
