//! The model behind eagent's `LocalModel` provider: a [`ChatModel`] plus the
//! tool loop around it (ask the model, call what it asks for through the
//! run's grant, hand the results back, until it answers).
//!
//! eagent's `Generate` sees one prompt and emits text; it has no place for
//! the conversation so far or for tool rows. The runner hands both over in a
//! [`TurnScope`] right before it starts the run (one turn at a time), and the
//! loop writes its tool rows into the same sink the provider writes the
//! turn's text into, on the same thread, so the rows stay in order.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, RwLock};

use eagent::engine::EventSink;
use eagent::provider::{Generate, GenerateRequest};
use eagent::wire::frames::ToolUpdateStatus;
use eagent::wire::ActivityEvent;
use serde_json::Value;

use crate::chat::{Chat, ChatModel, Message};
use crate::tools::ToolHub;

/// At most this many model calls per turn (a model that keeps calling tools
/// ends with an error instead of looping).
pub const MAX_ROUNDS: usize = 6;

/// What a turn needs besides its prompt.
pub struct TurnScope {
    /// The conversation before this turn.
    pub history: Vec<Message>,
    /// Where the tool rows go (the run's own sink).
    pub sink: Arc<dyn EventSink>,
    /// Gets this turn's lines (the person's, the model's, the tools') once it
    /// ends, stopped or failed included.
    pub done: Box<dyn FnOnce(Vec<Message>) + Send>,
}

pub struct ToolLoop {
    model: RwLock<Option<Arc<dyn ChatModel>>>,
    hub: Arc<dyn ToolHub>,
    scope: Mutex<Option<TurnScope>>,
}

impl ToolLoop {
    pub fn new(hub: Arc<dyn ToolHub>) -> ToolLoop {
        ToolLoop {
            model: RwLock::new(None),
            hub,
            scope: Mutex::new(None),
        }
    }

    pub fn set_model(&self, model: Option<Arc<dyn ChatModel>>) {
        *self.model.write().unwrap() = model;
    }

    pub fn model_id(&self) -> Option<String> {
        self.model.read().unwrap().as_ref().map(|model| model.id())
    }

    /// The next turn's scope (taken by the turn that starts next).
    pub fn prepare(&self, scope: TurnScope) {
        *self.scope.lock().unwrap() = Some(scope);
    }

    fn run(
        &self,
        model: &dyn ChatModel,
        request: &GenerateRequest,
        history: &[Message],
        turn: &mut Vec<Message>,
        sink: Option<&dyn EventSink>,
        emit: &mut dyn FnMut(&str),
        stop: &AtomicBool,
    ) -> Result<(), String> {
        let tools = self.hub.list(&request.tools);
        // Text after a tool call starts a new paragraph (when there was text
        // before it).
        let paragraph = std::cell::Cell::new(false);
        let mut shown = false;
        let mut emit = |piece: &str| {
            if piece.is_empty() {
                return;
            }
            if paragraph.replace(false) && shown {
                emit("\n\n");
            }
            shown = true;
            emit(piece);
        };
        for round in 0..MAX_ROUNDS {
            let chat = Chat {
                system: request.system.clone(),
                tools: tools.clone(),
                messages: history.iter().chain(turn.iter()).cloned().collect(),
            };
            paragraph.set(round > 0);
            let reply = model.respond(&chat, &mut emit, stop)?;
            let calls = if stop.load(Ordering::SeqCst) {
                Vec::new()
            } else {
                reply.tool_calls.clone()
            };
            turn.push(Message::assistant(reply.text, calls.clone()));
            if calls.is_empty() {
                return Ok(());
            }
            for (index, call) in calls.iter().enumerate() {
                let id = format!("call-{round}-{index}");
                let detail = (!call.arguments.is_empty()).then(|| Value::Object(call.arguments.clone()).to_string());
                if let Some(sink) = sink {
                    sink.send(ActivityEvent::Tool {
                        name: call.name.clone(),
                        detail,
                        id: Some(id.clone()),
                        tool_kind: None,
                        subagent_id: None,
                        at: None,
                    });
                }
                let result = self.hub.call(&request.tools, &call.name, &call.arguments);
                let (status, output) = match &result {
                    Ok(output) => (ToolUpdateStatus::Completed, output.clone()),
                    Err(error) => (ToolUpdateStatus::Failed, format!("error: {error}")),
                };
                if let Some(sink) = sink {
                    sink.send(ActivityEvent::ToolUpdate {
                        id,
                        status: Some(status),
                        diff: None,
                        output: Some(output.clone()),
                        at: None,
                        preview: None,
                        script: None,
                    });
                }
                turn.push(Message::tool(output));
            }
        }
        Err(format!("the model kept calling tools ({MAX_ROUNDS} rounds)"))
    }
}

impl Generate for ToolLoop {
    fn ready(&self) -> bool {
        self.model.read().unwrap().is_some()
    }

    fn generate(&self, request: &GenerateRequest, emit: &mut dyn FnMut(&str), stop: &AtomicBool) -> Result<(), String> {
        let scope = self.scope.lock().unwrap().take();
        let (history, sink, done) = match scope {
            Some(scope) => (scope.history, Some(scope.sink), Some(scope.done)),
            None => (Vec::new(), None, None),
        };
        let model = self.model.read().unwrap().clone();
        let mut turn = vec![Message::user(request.prompt.clone())];
        let result = match model {
            Some(model) => self.run(
                model.as_ref(),
                request,
                &history,
                &mut turn,
                sink.as_deref(),
                emit,
                stop,
            ),
            None => Err("no local model is loaded".to_string()),
        };
        if let Some(done) = done {
            done(turn);
        }
        result
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use std::collections::VecDeque;

    use eagent::engine::RecordingSink;
    use eagent::provider::{HubGrant, HubLevel, Token};
    use serde_json::Map;

    use super::*;
    use crate::chat::{ModelReply, ToolCall};
    use crate::tools::{Clock, LocalHub};

    /// Answers from a script, one reply per call, and records what it saw.
    pub(crate) struct Scripted {
        pub replies: Mutex<VecDeque<ModelReply>>,
        pub seen: Mutex<Vec<Chat>>,
    }

    impl Scripted {
        pub(crate) fn new(replies: Vec<ModelReply>) -> Scripted {
            Scripted {
                replies: Mutex::new(replies.into()),
                seen: Mutex::new(Vec::new()),
            }
        }
    }

    impl ChatModel for Scripted {
        fn id(&self) -> String {
            "scripted".to_string()
        }

        fn respond(&self, chat: &Chat, emit: &mut dyn FnMut(&str), _stop: &AtomicBool) -> Result<ModelReply, String> {
            self.seen.lock().unwrap().push(chat.clone());
            let reply = self.replies.lock().unwrap().pop_front().ok_or("out of script")?;
            emit(&reply.text);
            Ok(reply)
        }
    }

    pub(crate) fn call(name: &str) -> ModelReply {
        ModelReply {
            text: String::new(),
            tool_calls: vec![ToolCall {
                name: name.to_string(),
                arguments: Map::new(),
            }],
        }
    }

    pub(crate) fn say(text: &str) -> ModelReply {
        ModelReply {
            text: text.to_string(),
            tool_calls: Vec::new(),
        }
    }

    fn request(level: HubLevel) -> GenerateRequest {
        GenerateRequest {
            system: "Be brief.".to_string(),
            prompt: "What time is it?".to_string(),
            model: String::new(),
            tools: HubGrant::new("http://127.0.0.1/local-hub", Token::new("1".repeat(64)).unwrap())
                .server("clock", level),
        }
    }

    fn tool_loop(model: Scripted) -> (ToolLoop, Arc<Scripted>) {
        let hub = Arc::new(LocalHub::new());
        hub.add(Arc::new(Clock)).unwrap();
        let generator = ToolLoop::new(hub);
        let model = Arc::new(model);
        generator.set_model(Some(model.clone()));
        (generator, model)
    }

    #[test]
    fn a_tool_call_runs_and_its_result_goes_back_to_the_model() {
        let (generator, model) = tool_loop(Scripted::new(vec![call("clock__now"), say("It is noon.")]));
        let sink = RecordingSink::new();
        let lines = Arc::new(Mutex::new(Vec::new()));
        let kept = lines.clone();
        generator.prepare(TurnScope {
            history: vec![Message::user("Hi"), Message::assistant("Hello.", vec![])],
            sink: sink.clone(),
            done: Box::new(move |turn| *kept.lock().unwrap() = turn),
        });
        let mut text = String::new();
        generator
            .generate(
                &request(HubLevel::Read),
                &mut |piece| text.push_str(piece),
                &AtomicBool::new(false),
            )
            .unwrap();
        assert_eq!(text, "It is noon.");

        let seen = model.seen.lock().unwrap();
        assert_eq!(seen.len(), 2);
        assert_eq!(seen[0].system, "Be brief.");
        assert_eq!(seen[0].tools.len(), 1);
        assert_eq!(seen[0].messages.len(), 3, "history + the prompt");
        let result = &seen[1].messages[4];
        assert_eq!(result.role, crate::chat::Role::Tool);
        assert!(result.content.ends_with("day)"), "{}", result.content);

        let events = sink.drain();
        assert!(
            matches!(&events[0], ActivityEvent::Tool { name, id: Some(id), .. } if name == "clock__now" && id == "call-0-0")
        );
        assert!(matches!(
            &events[1],
            ActivityEvent::ToolUpdate {
                status: Some(ToolUpdateStatus::Completed),
                ..
            }
        ));
        let lines = lines.lock().unwrap();
        assert_eq!(lines.len(), 4, "user, call, result, answer");
        assert_eq!(lines[3].content, "It is noon.");
    }

    #[test]
    fn an_ungranted_tool_is_invisible_and_fails() {
        let (generator, model) = tool_loop(Scripted::new(vec![call("clock__now"), say("I can't tell.")]));
        let sink = RecordingSink::new();
        generator.prepare(TurnScope {
            history: vec![],
            sink: sink.clone(),
            done: Box::new(|_| {}),
        });
        generator
            .generate(&request(HubLevel::None), &mut |_| {}, &AtomicBool::new(false))
            .unwrap();
        assert!(model.seen.lock().unwrap()[0].tools.is_empty());
        let events = sink.drain();
        assert!(matches!(
            &events[1],
            ActivityEvent::ToolUpdate {
                status: Some(ToolUpdateStatus::Failed),
                ..
            }
        ));
    }

    #[test]
    fn a_model_that_never_stops_calling_ends_with_an_error() {
        let (generator, _) = tool_loop(Scripted::new((0..MAX_ROUNDS).map(|_| call("clock__now")).collect()));
        let err = generator
            .generate(&request(HubLevel::Read), &mut |_| {}, &AtomicBool::new(false))
            .unwrap_err();
        assert!(err.contains("kept calling tools"));
    }

    #[test]
    fn no_model_is_not_ready() {
        let generator = ToolLoop::new(Arc::new(LocalHub::new()));
        assert!(!generator.ready());
        assert!(generator
            .generate(&request(HubLevel::Read), &mut |_| {}, &AtomicBool::new(false))
            .is_err());
    }
}
