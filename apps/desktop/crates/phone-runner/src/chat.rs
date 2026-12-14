//! The one shape every model speaks: a [`Chat`] (system prompt, the tools the
//! run may call, the conversation) in, a [`ModelReply`] (text and tool calls)
//! out. llama.cpp renders it into its model's prompt format ([`crate::prompt`]);
//! a platform model (Apple Foundation Models, Gemini Nano) maps it onto its
//! own session and tool API. Both sit behind [`ChatModel`].

use std::sync::atomic::AtomicBool;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::tools::ToolSpec;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    User,
    Assistant,
    /// A tool's result, answering the assistant's call before it.
    Tool,
}

/// One call the model asked for: the hub's full tool name
/// (`<server>__<tool>`) and its arguments.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ToolCall {
    pub name: String,
    #[serde(default)]
    pub arguments: Map<String, Value>,
}

/// One line of the conversation.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Message {
    pub role: Role,
    pub content: String,
    /// The calls an assistant line made (empty otherwise).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tool_calls: Vec<ToolCall>,
}

impl Message {
    pub fn user(content: impl Into<String>) -> Message {
        Message {
            role: Role::User,
            content: content.into(),
            tool_calls: Vec::new(),
        }
    }

    pub fn assistant(content: impl Into<String>, tool_calls: Vec<ToolCall>) -> Message {
        Message {
            role: Role::Assistant,
            content: content.into(),
            tool_calls,
        }
    }

    pub fn tool(content: impl Into<String>) -> Message {
        Message {
            role: Role::Tool,
            content: content.into(),
            tool_calls: Vec::new(),
        }
    }
}

/// What a model is asked: the system prompt, the tools it may call and the
/// conversation so far (ending with the person's line or a tool's result).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Chat {
    pub system: String,
    #[serde(default)]
    pub tools: Vec<ToolSpec>,
    pub messages: Vec<Message>,
}

/// A model's answer to one [`Chat`]: what it said and what it wants called.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ModelReply {
    pub text: String,
    #[serde(default)]
    pub tool_calls: Vec<ToolCall>,
}

/// An on-device model: llama.cpp ([`crate::llama`]), a platform model through
/// the FFI, or a test double.
pub trait ChatModel: Send + Sync {
    /// Which model this is (a catalog id, `apple-foundation`, …).
    fn id(&self) -> String;

    /// Answer `chat`, handing each piece of the text a person should see or
    /// hear to `emit` as it comes (never the tool-call markup). Return early
    /// once `stop` is set. `Err` = the model failed (its message).
    fn respond(&self, chat: &Chat, emit: &mut dyn FnMut(&str), stop: &AtomicBool) -> Result<ModelReply, String>;
}
