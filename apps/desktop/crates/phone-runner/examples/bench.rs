//! What prompt reuse saves: the same two voice turns (a tool call and its
//! answer, then a follow-up), once reading every prompt whole, once on the
//! living context:
//!   cargo run --release -p phone-runner --features llama --example bench -- <model id> <gguf file>
//! The answers are greedy, so both runs should also say the same.

use std::path::Path;
use std::sync::atomic::AtomicBool;
use std::time::Duration;

use phone_runner::llama::{CallStats, Llama};
use phone_runner::{catalog, Chat, ChatModel, Message, ToolSpec};

fn tool(server: &str, name: &str, description: &str, properties: serde_json::Value) -> ToolSpec {
    ToolSpec {
        server: server.to_string(),
        name: name.to_string(),
        description: description.to_string(),
        parameters: serde_json::json!({ "type": "object", "properties": properties }),
        write: false,
    }
}

fn tools() -> Vec<ToolSpec> {
    let text = serde_json::json!({ "type": "string" });
    vec![
        tool("clock", "now", "The current date and time on this phone.", serde_json::json!({})),
        tool("tasks", "list", "The person's open tasks.", serde_json::json!({})),
        tool(
            "tasks",
            "add",
            "Add a task to the person's list.",
            serde_json::json!({ "title": text, "due": text }),
        ),
        tool(
            "timer",
            "start",
            "Start a countdown timer.",
            serde_json::json!({ "minutes": { "type": "number" }, "label": text }),
        ),
        tool("weather", "today", "Today's weather at a place.", serde_json::json!({ "place": text })),
    ]
}

/// Two turns; every model call's cost and what was said.
fn turns(model: &Llama, fresh: bool) -> Result<Vec<(CallStats, String)>, String> {
    let stop = AtomicBool::new(false);
    let mut chat = Chat {
        system: phone_runner::runner::DEFAULT_SYSTEM.to_string(),
        tools: tools(),
        messages: Vec::new(),
    };
    let mut calls = Vec::new();
    model.forget();
    for line in ["What time is it right now?", "And which tasks are still open?"] {
        chat.messages.push(Message::user(line));
        for _ in 0..3 {
            if fresh {
                model.forget();
            }
            let reply = model.respond(&chat, &mut |_| {}, &stop)?;
            calls.push((model.last_call(), format!("{reply:?}")));
            chat.messages
                .push(Message::assistant(reply.text, reply.tool_calls.clone()));
            if reply.tool_calls.is_empty() {
                break;
            }
            for call in &reply.tool_calls {
                chat.messages.push(Message::tool(match call.name.as_str() {
                    "clock__now" => "2026-12-15T09:41:00+01:00 (Tuesday)",
                    "tasks__list" => "1. Buy milk\n2. Call the dentist",
                    _ => "done",
                }));
            }
        }
    }
    Ok(calls)
}

fn main() -> Result<(), String> {
    let mut args = std::env::args().skip(1);
    let (Some(id), Some(file)) = (args.next(), args.next()) else {
        return Err("usage: bench <model id> <gguf file>".to_string());
    };
    let spec = catalog::find(&id).ok_or_else(|| format!("no model `{id}`"))?;
    let model = Llama::load(spec, Path::new(&file))?.greedy();
    println!("{} on {} threads", spec.name, model.threads());
    // Page the file in, so the first run does not pay for the disk.
    turns(&model, true)?;
    let mut said = Vec::new();
    for (label, fresh) in [("before (fresh context)", true), ("after (reuse)", false)] {
        println!("\n{label}");
        let calls = turns(&model, fresh)?;
        let (mut tokens, mut prefill, mut generate) = (0, Duration::ZERO, Duration::ZERO);
        for (n, (call, _)) in calls.iter().enumerate() {
            println!(
                "  call {}: prompt {:4}, reused {:4}, prefilled {:4} in {:5} ms, generated {:3} in {:5} ms",
                n + 1,
                call.prompt,
                call.reused,
                call.prefilled,
                call.prefill_time.as_millis(),
                call.generated,
                call.generate_time.as_millis()
            );
            tokens += call.prefilled;
            prefill += call.prefill_time;
            generate += call.generate_time;
        }
        println!(
            "  total: prefilled {tokens} in {} ms, generated in {} ms",
            prefill.as_millis(),
            generate.as_millis()
        );
        said.push(calls.into_iter().map(|(_, reply)| reply).collect::<Vec<_>>());
    }
    println!("\nsame answers: {}", said[0] == said[1]);
    for reply in &said[1] {
        println!("  {reply}");
    }
    Ok(())
}
