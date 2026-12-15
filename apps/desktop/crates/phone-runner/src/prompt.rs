//! A [`Chat`] as a llama.cpp prompt, and the model's raw output back as a
//! [`ModelReply`]. llama.cpp's own `llama_chat_apply_template` knows no tools,
//! so the catalog's models' templates are rendered here, byte for byte as
//! their Jinja templates do (Qwen 3.5: ChatML, tools listed in the system
//! turn, calls as `<tool_call><function=…><parameter=…>` blocks, thinking
//! off). The parser also takes Hermes-style JSON calls
//! (`<tool_call>{"name":…,"arguments":…}</tool_call>`), which small models
//! fall back to.

use serde_json::{Map, Value};

use crate::chat::{Chat, ModelReply, Role, ToolCall};

/// A model family's prompt format.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dialect {
    /// Qwen 3.5's template (ChatML + XML function calls).
    Qwen35,
}

const TOOLS_INTRO: &str = "# Tools\n\nYou have access to the following functions:\n\n<tools>";
const TOOLS_RULES: &str = "\n\nIf you choose to call a function ONLY reply in the following format with NO suffix:\n\n<tool_call>\n<function=example_function_name>\n<parameter=example_parameter_1>\nvalue_1\n</parameter>\n<parameter=example_parameter_2>\nThis is the value for the second parameter\nthat can span\nmultiple lines\n</parameter>\n</function>\n</tool_call>\n\n<IMPORTANT>\nReminder:\n- Function calls MUST follow the specified format: an inner <function=...></function> block must be nested within <tool_call></tool_call> XML tags\n- Required parameters MUST be specified\n- You may provide optional reasoning for your function call in natural language BEFORE the function call, but NOT after\n- If there is no function call available, answer the question like normal with your current knowledge and do not tell the user about function calls\n</IMPORTANT>";

/// A rendered chat.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Prompt {
    pub text: String,
    /// Where a later prompt most likely still agrees with this one, as byte
    /// offsets, ascending: after the system turn (a moved history window, a
    /// new conversation) and after the person's last line (the template
    /// writes the answers behind it differently once a newer line follows).
    /// Each sits between two control tokens, so the parts tokenize on their
    /// own exactly as the whole.
    pub cuts: Vec<usize>,
}

impl Prompt {
    /// The text split at the cuts.
    pub fn parts(&self) -> impl Iterator<Item = &str> {
        let starts = std::iter::once(0).chain(self.cuts.iter().copied());
        let ends = self.cuts.iter().copied().chain(std::iter::once(self.text.len()));
        starts.zip(ends).map(|(start, end)| &self.text[start..end])
    }
}

/// The prompt for `chat`, ending with the assistant's open turn.
pub fn render(dialect: Dialect, chat: &Chat) -> Prompt {
    match dialect {
        Dialect::Qwen35 => render_qwen35(chat),
    }
}

fn render_qwen35(chat: &Chat) -> Prompt {
    let mut out = String::new();
    let system = chat.system.trim();
    if !chat.tools.is_empty() {
        out.push_str("<|im_start|>system\n");
        out.push_str(TOOLS_INTRO);
        for tool in &chat.tools {
            let schema = serde_json::json!({
                "type": "function",
                "function": {
                    "name": tool.full_name(),
                    "description": tool.description,
                    "parameters": tool.parameters,
                }
            });
            out.push('\n');
            out.push_str(&schema.to_string());
        }
        out.push_str("\n</tools>");
        out.push_str(TOOLS_RULES);
        if !system.is_empty() {
            out.push_str("\n\n");
            out.push_str(system);
        }
        out.push_str("<|im_end|>\n");
    } else if !system.is_empty() {
        out.push_str(&format!("<|im_start|>system\n{system}<|im_end|>\n"));
    }
    let mut cuts = Vec::new();
    if !out.is_empty() {
        cuts.push(out.len());
    }
    // Lines after the person's last own line carry the (empty) thinking block.
    let last_query = chat
        .messages
        .iter()
        .rposition(|message| message.role == Role::User)
        .unwrap_or(0);
    let mut index = 0;
    while index < chat.messages.len() {
        let message = &chat.messages[index];
        let content = message.content.trim();
        match message.role {
            Role::User => {
                out.push_str(&format!("<|im_start|>user\n{content}<|im_end|>\n"));
                if index == last_query {
                    cuts.push(out.len());
                }
            }
            Role::Assistant => {
                out.push_str("<|im_start|>assistant\n");
                if index > last_query {
                    out.push_str("<think>\n\n</think>\n\n");
                }
                out.push_str(content);
                for (n, call) in message.tool_calls.iter().enumerate() {
                    if n > 0 {
                        out.push('\n');
                    } else if !content.is_empty() {
                        out.push_str("\n\n");
                    }
                    out.push_str(&format!("<tool_call>\n<function={}>\n", call.name));
                    for (key, value) in &call.arguments {
                        let value = match value {
                            Value::String(text) => text.clone(),
                            Value::Object(_) | Value::Array(_) => value.to_string(),
                            other => other.to_string(),
                        };
                        out.push_str(&format!("<parameter={key}>\n{value}\n</parameter>\n"));
                    }
                    out.push_str("</function>\n</tool_call>");
                }
                out.push_str("<|im_end|>\n");
            }
            Role::Tool => {
                out.push_str("<|im_start|>user");
                while index < chat.messages.len() && chat.messages[index].role == Role::Tool {
                    out.push_str(&format!(
                        "\n<tool_response>\n{}\n</tool_response>",
                        chat.messages[index].content.trim()
                    ));
                    index += 1;
                }
                out.push_str("<|im_end|>\n");
                continue;
            }
        }
        index += 1;
    }
    out.push_str("<|im_start|>assistant\n<think>\n\n</think>\n\n");
    Prompt { text: out, cuts }
}

/// The model's raw output as text + calls. Thinking and call markup never
/// reach the text.
pub fn parse_reply(raw: &str) -> ModelReply {
    let raw = strip_thinking(raw);
    let mut text = String::new();
    let mut tool_calls = Vec::new();
    let mut rest = raw.as_str();
    loop {
        match rest.find("<tool_call>") {
            Some(start) => {
                text.push_str(&rest[..start]);
                let body_start = start + "<tool_call>".len();
                let (body, next) = match rest[body_start..].find("</tool_call>") {
                    Some(end) => (
                        &rest[body_start..body_start + end],
                        &rest[body_start + end + "</tool_call>".len()..],
                    ),
                    None => (&rest[body_start..], ""),
                };
                if let Some(call) = parse_call(body) {
                    tool_calls.push(call);
                }
                rest = next;
            }
            None => {
                text.push_str(rest);
                break;
            }
        }
    }
    ModelReply {
        text: text.trim().to_string(),
        tool_calls,
    }
}

fn strip_thinking(raw: &str) -> String {
    let mut out = String::new();
    let mut rest = raw;
    while let Some(start) = rest.find("<think>") {
        out.push_str(&rest[..start]);
        match rest[start..].find("</think>") {
            Some(end) => rest = &rest[start + end + "</think>".len()..],
            None => return out,
        }
    }
    // A template that pre-opened the block leaves a bare closing tag.
    match rest.find("</think>") {
        Some(end) if out.is_empty() => out.push_str(&rest[end + "</think>".len()..]),
        _ => out.push_str(rest),
    }
    out
}

fn parse_call(body: &str) -> Option<ToolCall> {
    let body = body.trim();
    if body.starts_with('{') {
        let value: Value = serde_json::from_str(body).ok()?;
        let name = value.get("name")?.as_str()?.to_string();
        let arguments = match value.get("arguments") {
            Some(Value::Object(map)) => map.clone(),
            Some(Value::String(text)) => serde_json::from_str(text).unwrap_or_default(),
            _ => Map::new(),
        };
        return Some(ToolCall { name, arguments });
    }
    let start = body.find("<function=")? + "<function=".len();
    let name_end = start + body[start..].find('>')?;
    let name = body[start..name_end].trim().to_string();
    let mut arguments = Map::new();
    let mut rest = &body[name_end + 1..];
    while let Some(open) = rest.find("<parameter=") {
        let key_start = open + "<parameter=".len();
        let Some(key_end) = rest[key_start..].find('>').map(|end| key_start + end) else {
            break;
        };
        let key = rest[key_start..key_end].trim().to_string();
        let value_start = key_end + 1;
        let value_end = rest[value_start..]
            .find("</parameter>")
            .map_or(rest.len(), |end| value_start + end);
        let raw = rest[value_start..value_end].trim_matches('\n');
        arguments.insert(key, parameter_value(raw));
        rest = rest.get(value_end + "</parameter>".len()..).unwrap_or("");
    }
    (!name.is_empty()).then_some(ToolCall { name, arguments })
}

/// A parameter's text as the template wrote it: JSON when it parses as an
/// object, array, number or boolean, else the string.
fn parameter_value(raw: &str) -> Value {
    match serde_json::from_str::<Value>(raw) {
        Ok(value @ (Value::Object(_) | Value::Array(_) | Value::Number(_) | Value::Bool(_))) => value,
        _ => Value::String(raw.to_string()),
    }
}

/// Streams the model's raw pieces as the text a person sees: holds back
/// anything that may be the start of a `<think>` or `<tool_call>` tag, drops
/// thinking, and goes quiet at the first call.
#[derive(Default)]
pub struct VisibleText {
    pending: String,
    thinking: bool,
    calling: bool,
}

const TAGS: [&str; 3] = ["<think>", "</think>", "<tool_call>"];

impl VisibleText {
    pub fn new() -> VisibleText {
        VisibleText::default()
    }

    /// Feed one raw piece; the visible part comes back.
    pub fn push(&mut self, piece: &str) -> String {
        if self.calling {
            return String::new();
        }
        self.pending.push_str(piece);
        let mut out = String::new();
        loop {
            if self.thinking {
                match self.pending.find("</think>") {
                    Some(end) => {
                        self.pending.drain(..end + "</think>".len());
                        self.thinking = false;
                    }
                    None => {
                        let keep = held_suffix(&self.pending, "</think>");
                        self.pending.drain(..self.pending.len() - keep);
                        return out;
                    }
                }
            }
            let next = TAGS
                .iter()
                .filter_map(|tag| self.pending.find(tag).map(|at| (at, *tag)))
                .min();
            match next {
                Some((at, tag)) => {
                    out.push_str(&self.pending[..at]);
                    self.pending.drain(..at + tag.len());
                    match tag {
                        "<think>" => self.thinking = true,
                        "<tool_call>" => {
                            self.calling = true;
                            self.pending.clear();
                            return out;
                        }
                        _ => {}
                    }
                }
                None => {
                    let keep = TAGS
                        .iter()
                        .map(|tag| held_suffix(&self.pending, tag))
                        .max()
                        .unwrap_or(0);
                    let cut = self.pending.len() - keep;
                    out.push_str(&self.pending[..cut]);
                    self.pending.drain(..cut);
                    return out;
                }
            }
        }
    }

    /// The end of the output: whatever was held back and is plain text.
    pub fn finish(&mut self) -> String {
        if self.thinking || self.calling {
            self.pending.clear();
            return String::new();
        }
        std::mem::take(&mut self.pending)
    }
}

/// The longest suffix of `text` that is a proper prefix of `tag`.
fn held_suffix(text: &str, tag: &str) -> usize {
    (1..tag.len().min(text.len() + 1))
        .rev()
        .find(|&n| text.is_char_boundary(text.len() - n) && text.ends_with(&tag[..n]))
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chat::Message;
    use crate::tools::ToolSpec;

    fn clock() -> ToolSpec {
        ToolSpec {
            server: "clock".to_string(),
            name: "now".to_string(),
            description: "The time.".to_string(),
            parameters: serde_json::json!({ "type": "object", "properties": {} }),
            write: false,
        }
    }

    #[test]
    fn a_plain_chat_is_chatml_with_thinking_off() {
        let chat = Chat {
            system: "Be brief.".to_string(),
            tools: vec![],
            messages: vec![Message::user("Hi")],
        };
        assert_eq!(
            render(Dialect::Qwen35, &chat).text,
            "<|im_start|>system\nBe brief.<|im_end|>\n<|im_start|>user\nHi<|im_end|>\n<|im_start|>assistant\n<think>\n\n</think>\n\n"
        );
    }

    #[test]
    fn tools_and_a_finished_call_render_like_the_template() {
        let mut arguments = Map::new();
        arguments.insert("zone".to_string(), Value::String("UTC".to_string()));
        let chat = Chat {
            system: "Be brief.".to_string(),
            tools: vec![clock()],
            messages: vec![
                Message::user("Time?"),
                Message::assistant(
                    "",
                    vec![ToolCall {
                        name: "clock__now".to_string(),
                        arguments,
                    }],
                ),
                Message::tool("2026-12-13T12:00:00Z"),
            ],
        };
        let prompt = render(Dialect::Qwen35, &chat).text;
        assert!(prompt
            .starts_with("<|im_start|>system\n# Tools\n\nYou have access to the following functions:\n\n<tools>\n{"));
        assert!(prompt.contains("\"name\":\"clock__now\""));
        assert!(prompt.contains("</IMPORTANT>\n\nBe brief.<|im_end|>\n<|im_start|>user\nTime?<|im_end|>\n"));
        assert!(prompt.contains(
            "<|im_start|>assistant\n<think>\n\n</think>\n\n<tool_call>\n<function=clock__now>\n<parameter=zone>\nUTC\n</parameter>\n</function>\n</tool_call><|im_end|>\n"
        ));
        assert!(prompt.ends_with(
            "<|im_start|>user\n<tool_response>\n2026-12-13T12:00:00Z\n</tool_response><|im_end|>\n<|im_start|>assistant\n<think>\n\n</think>\n\n"
        ));
    }

    #[test]
    fn the_next_prompt_agrees_up_to_the_cuts() {
        let call = ToolCall {
            name: "clock__now".to_string(),
            arguments: Map::new(),
        };
        let mut chat = Chat {
            system: "Be brief.".to_string(),
            tools: vec![clock()],
            messages: vec![Message::user("Time?")],
        };
        let first = render(Dialect::Qwen35, &chat);
        assert_eq!(first.parts().collect::<String>(), first.text);
        let parts: Vec<&str> = first.parts().collect();
        assert_eq!(parts.len(), 3);
        assert!(parts[0].ends_with("Be brief.<|im_end|>\n"));
        assert_eq!(parts[1], "<|im_start|>user\nTime?<|im_end|>\n");

        // The tool's result continues the prompt and what the model wrote.
        let wrote = "<tool_call>\n<function=clock__now>\n</function>\n</tool_call><|im_end|>";
        chat.messages.push(Message::assistant("", vec![call]));
        chat.messages.push(Message::tool("noon"));
        let second = render(Dialect::Qwen35, &chat);
        assert!(second.text.starts_with(&format!("{}{wrote}", first.text)));
        assert_eq!(second.cuts, first.cuts);

        // The next turn agrees up to the last line's cut.
        chat.messages.push(Message::assistant("Noon.", vec![]));
        chat.messages.push(Message::user("Thanks"));
        let third = render(Dialect::Qwen35, &chat);
        assert!(third.text.starts_with(&first.text[..first.cuts[1]]));
        assert_eq!(third.cuts[0], first.cuts[0]);
    }

    #[test]
    fn xml_and_json_calls_parse() {
        let reply = parse_reply(
            "Checking.\n\n<tool_call>\n<function=tasks__add>\n<parameter=title>\nBuy milk\n</parameter>\n<parameter=due>\n3\n</parameter>\n</function>\n</tool_call>",
        );
        assert_eq!(reply.text, "Checking.");
        assert_eq!(reply.tool_calls.len(), 1);
        assert_eq!(reply.tool_calls[0].name, "tasks__add");
        assert_eq!(reply.tool_calls[0].arguments["title"], "Buy milk");
        assert_eq!(reply.tool_calls[0].arguments["due"], 3);

        let reply = parse_reply("<tool_call>\n{\"name\": \"clock__now\", \"arguments\": {}}\n</tool_call>");
        assert_eq!(reply.text, "");
        assert_eq!(reply.tool_calls[0].name, "clock__now");
    }

    #[test]
    fn thinking_never_reaches_the_text() {
        assert_eq!(parse_reply("<think>\nhm\n</think>\n\nIt is noon.").text, "It is noon.");
        assert_eq!(parse_reply("hm</think>It is noon.").text, "It is noon.");
        assert_eq!(parse_reply("It is noon.").text, "It is noon.");
    }

    #[test]
    fn the_stream_holds_back_tags_split_across_pieces() {
        let mut visible = VisibleText::new();
        let pieces = [
            "It is",
            " noon",
            ". <thi",
            "nk>secret</th",
            "ink> Bye <tool",
            "_call>\n<function=x>",
        ];
        let shown: String = pieces.iter().map(|piece| visible.push(piece)).collect::<String>() + &visible.finish();
        assert_eq!(shown, "It is noon.  Bye ");
        let mut visible = VisibleText::new();
        assert_eq!(visible.push("a <"), "a ");
        assert_eq!(visible.finish(), "<");
    }
}
