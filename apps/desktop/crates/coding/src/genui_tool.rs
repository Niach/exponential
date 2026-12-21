//! #EXP-2524 — THE DEVICE side of the genUI model
//! (`packages/domain-contract/fixtures/genui-model.json`, `$comment` "THE
//! DEVICE"; the pure half is [`domain::genui_model`]): while the device's
//! genUI model is not Off, every run gets ONE loopback MCP server
//! (`tool.server`) with ONE tool (`tool.name`, `generate_ui`) and one line in
//! its prompt ([`crate::skill::genui_line`]). Off = neither.
//!
//! The server is the twin of screen memory's (`epilot_screen`): Streamable
//! HTTP on loopback via [`emcp::Server`], one listener per process, each run
//! admitted by its own bearer token ([`grant`] / [`revoke`]), the token
//! behind [`TOKEN_ENV`] in the run's config ([`crate::mcp_servers::attach_genui`]).
//!
//! A call walks the run's chain ([`domain::genui_model::effective_genui_model`]):
//! per LOCAL model a draft of the device's llama-server, then (#EXP-2717)
//! ONE critique pass over a valid draft whose improved block replaces it
//! only when it passes the same checks ([`critique_pass`]); per hosted
//! model ONE print-mode call of the device's own claude CLI
//! ([`crate::search_translate::run_capped`]: `--model <alias>`, no tools, no
//! MCP, no session) with eui-core's Express prompt as the system prompt and
//! the request (+ data, + the block to change) on stdin. The answer's first
//! `<a2ui>` block (or the whole answer) must compile over the core catalog;
//! a failed check retries up to `tool.retries` more times with the
//! compiler's message appended; a failed CALL (no start, non-zero exit, the
//! deadline) goes straight to the next model (another try of a CLI that just
//! failed or hung for `timeoutSeconds` costs minutes and rarely answers).
//! Nothing left = an error result with [`domain::genui_model::unavailable_message`].
//!
//! The provider runs on emcp's blocking pool (`spawn_blocking`), never on an
//! async runtime thread, so the blocking CLI call is fine there.

use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use domain::genui_model::{self as model, Availability, Effective, Failure, GenuiSettings};
use genui_local::local::Pass;
use serde_json::{json, Value};

use crate::doctor::DoctorReport;
use crate::mcp_servers::ResolvedMcp;
use crate::search_translate::{Cancel, Translator};
use crate::settings::Settings;

/// The env var the run's token rides in (`Bearer ${EXP_GENUI_TOKEN}`).
pub const TOKEN_ENV: &str = "EXP_GENUI_TOKEN";

/// The surface id statements before any `surface("…")` line compile to.
pub const SURFACE_ID: &str = "genui";

/// How much of one answer is read (a view is a few KB; the cap only stops
/// a runaway answer).
pub const MAX_OUTPUT_BYTES: u64 = 256 * 1024;

/// The calls' working directory under the data dir: empty, so the CLI finds
/// no project memory and no project settings.
const SCRATCH_DIR: &str = "genui-model";

/// What the system prompt adds after the Express prompt.
pub const ANSWER_RULE: &str = "Answer with exactly one <a2ui> block that builds the requested view, and nothing else: \
no prose, no code fence.";

fn tool_str(key: &str) -> &'static str {
    model::tool()[key].as_str().unwrap_or_default()
}

/// `tool.server`: the server's name and its config key.
pub fn server_name() -> &'static str {
    tool_str("server")
}

/// `tool.name`.
pub fn tool_name() -> &'static str {
    tool_str("name")
}

/// `tool.retries`: more attempts per model after a failed check.
pub fn retries() -> u64 {
    model::tool()["retries"].as_u64().unwrap_or(0)
}

/// `tool.timeoutSeconds`: one call's deadline.
pub fn timeout() -> Duration {
    Duration::from_secs(model::tool()["timeoutSeconds"].as_u64().unwrap_or(120))
}

/// The `tools/list` answer: the one tool off the fixture.
pub fn tools() -> Vec<Value> {
    vec![json!({
        "name": tool_name(),
        "description": tool_str("description"),
        "inputSchema": model::tool()["inputSchema"].clone(),
    })]
}

/// One model call: (model alias, prompt) → the answer's text, or why there
/// is none.
pub type Ask = Arc<dyn Fn(&str, &str) -> Result<String, String> + Send + Sync>;

/// #EXP-2302: one LOCAL completion: (model id, the tool's arguments, the
/// pass: a draft's attempt (0 = first) or #EXP-2717's critique of a valid
/// draft) → the raw answer (the training prompt format and the grammar are
/// the callee's: `genui_local::local::complete`).
pub type LocalAsk = Arc<dyn Fn(&str, &Value, Pass<'_>) -> Result<String, String> + Send + Sync>;

/// The local completion as the walk calls it.
pub type LocalFn<'a> = dyn Fn(&str, &Value, Pass<'_>) -> Result<String, String> + 'a;

/// What a run reaches the endpoint with.
#[derive(Clone, PartialEq, Eq)]
pub struct Grant {
    pub url: String,
    pub token: String,
}

impl std::fmt::Debug for Grant {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Grant({}, <redacted>)", self.url)
    }
}

/// One admitted run: its chain as the launch found it, and how it calls.
struct Run {
    effective: Effective,
    ask: Ask,
    local: LocalAsk,
}

static RUNS: Mutex<Option<HashMap<String, Arc<Run>>>> = Mutex::new(None);

fn run_of(session_id: &str) -> Option<Arc<Run>> {
    RUNS.lock().unwrap_or_else(|e| e.into_inner()).as_ref()?.get(session_id).cloned()
}

struct Provider;

impl emcp::ToolProvider for Provider {
    fn tools(&self) -> Result<Vec<Value>, String> {
        Ok(tools())
    }

    fn call(&self, caller: &emcp::Caller, name: &str, arguments: Value) -> Value {
        match run_of(caller.session_id.as_str()) {
            Some(run) => call(&run.effective, run.ask.as_ref(), run.local.as_ref(), name, &arguments),
            // Revoked between the token check and here.
            None => error_result(model::unavailable_message(&[])),
        }
    }
}

/// The process-wide endpoint, started on the first grant; an `Err` (no
/// free port) is remembered.
static LIVE: OnceLock<Result<emcp::Server, String>> = OnceLock::new();

fn live() -> Result<&'static emcp::Server, String> {
    LIVE.get_or_init(|| {
        let info = emcp::ServerInfo { name: server_name().into(), version: env!("CARGO_PKG_VERSION").into(), instructions: None };
        let server = emcp::Server::serve(info, Arc::new(Provider)).map_err(|err| format!("Could not start the genUI server: {err}"))?;
        log::info!("[genui] serving generate_ui on {}", server.url());
        Ok(server)
    })
    .as_ref()
    .map_err(Clone::clone)
}

/// Admit `session_id` to `generate_ui`, its calls walking `effective` with
/// `ask`. A second grant replaces the first (a resume).
pub fn grant(session_id: &str, label: &str, effective: Effective, ask: Ask, local: LocalAsk) -> Result<Grant, String> {
    let id = emcp::SessionId::new(session_id).map_err(|err| err.to_string())?;
    let server = live()?;
    RUNS.lock()
        .unwrap_or_else(|e| e.into_inner())
        .get_or_insert_with(HashMap::new)
        .insert(session_id.to_string(), Arc::new(Run { effective, ask, local }));
    Ok(Grant { url: server.url().to_string(), token: server.grant(&id, label).into() })
}

/// The run ended: its token is dead and its chain forgotten.
pub fn revoke(session_id: &str) {
    if let Some(runs) = RUNS.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
        runs.remove(session_id);
    }
    // An id that breaks the id rule was never granted.
    if let (Some(Ok(server)), Ok(id)) = (LIVE.get(), emcp::SessionId::new(session_id)) {
        server.revoke(&id);
    }
}

/// What this device can run: the claude login (the one a fresh launch would
/// run on, [`Translator::resolve`]) and (#EXP-2302) the imported `ui` models
/// with the UI runtime downloaded.
pub fn availability(translator: Option<&Translator>, data_dir: &Path) -> Availability {
    let (installed, local_runtime, ram_mb) = genui_local::local::availability(data_dir);
    Availability { claude_signed_in: translator.is_some(), installed, local_runtime, ram_mb }
}

/// #EXP-2302: how long a local model stays loaded after its last answer.
pub fn local_warm() -> Duration {
    Duration::from_secs(model::tool()["localWarmMinutes"].as_u64().unwrap_or(10) * 60)
}

/// #EXP-2302: the real local call: the machine's llama-server.
pub fn local_ask(data_dir: &Path) -> LocalAsk {
    let data_dir = data_dir.to_path_buf();
    Arc::new(move |id: &str, arguments: &Value, pass: Pass<'_>| {
        genui_local::local::complete(&data_dir, id, arguments, pass, timeout(), local_warm())
    })
}

/// #EXP-2302: one `generate_ui` call outside a run (`exponential models
/// generate`, the hand check): the device's settings, its doctor's login,
/// its local models, the same chain and checks a run's tool walks.
pub fn generate_here(settings: &Settings, data_dir: &Path, arguments: &Value) -> (Effective, Result<(String, String), String>) {
    let genui = settings.genui_settings();
    genui_local::local::set_genui_model(model::clamp(&genui).genui_model.as_deref());
    let report = crate::doctor::run_doctor(settings, data_dir);
    let login = resolve_login(&report, settings, data_dir);
    let effective = model::effective_genui_model(&genui, &availability(login.as_ref(), data_dir));
    if !effective.on {
        return (effective, Err("The genUI model is Off on this device.".into()));
    }
    let ask: Ask = match login {
        Some(login) => claude_ask(login),
        None => Arc::new(|_: &str, _: &str| -> Result<String, String> { Err(model::copy("errors.reasons.noLogin").to_string()) }),
    };
    let local = local_ask(data_dir);
    let result = generate_by(&effective, ask.as_ref(), local.as_ref(), arguments);
    (effective, result)
}

/// The doctor's claude login as the calls' runner (its own scratch dir).
pub fn resolve_login(report: &DoctorReport, settings: &Settings, data_dir: &Path) -> Option<Translator> {
    Translator::resolve(report, settings, data_dir).map(|login| Translator { scratch: data_dir.join(SCRATCH_DIR), ..login })
}

/// The Express prompt plus [`ANSWER_RULE`], built once per process.
fn system_prompt() -> Result<&'static str, String> {
    static PROMPT: OnceLock<Result<String, String>> = OnceLock::new();
    PROMPT
        .get_or_init(|| {
            eui_core::express::express_prompt()
                .map(|prompt| format!("{}\n\n{ANSWER_RULE}\n", prompt.trim_end()))
                .map_err(|err| err.to_string())
        })
        .as_deref()
        .map_err(Clone::clone)
}

/// The real call: ONE print-mode run of `login`'s claude per attempt.
pub fn claude_ask(login: Translator) -> Ask {
    Arc::new(move |alias: &str, prompt: &str| {
        let system = system_prompt()?;
        // Opus is always 5.6 (Fable 5.2): the pinned id, never the CLI's alias.
        let args = crate::search_translate::args(system, &crate::agent::claude_cli_model(alias));
        crate::search_translate::run_capped(&login, &args, prompt, &Cancel::new(), timeout(), MAX_OUTPUT_BYTES)
    })
}

/// #EXP-2524: wire `generate_ui` into this launch when the device's genUI
/// model is on (`settings`, `login` = the claude login the doctor found).
/// Off = nothing (no server, no prompt line). On with nothing usable still
/// wires it: the tool then answers why (never silent). A failed bind
/// launches without, with a warning. Returns whether the run got it.
pub fn attach(
    settings: &GenuiSettings,
    login: Option<Translator>,
    data_dir: &Path,
    team_mcp: &mut ResolvedMcp,
    session_id: &str,
    label: &str,
) -> bool {
    genui_local::local::set_genui_model(model::clamp(settings).genui_model.as_deref());
    let effective = model::effective_genui_model(settings, &availability(login.as_ref(), data_dir));
    if !effective.on {
        return false;
    }
    let ask: Ask = match login {
        Some(login) => claude_ask(login),
        // The chain holds no hosted model then; never called.
        None => Arc::new(|_: &str, _: &str| -> Result<String, String> { Err(model::copy("errors.reasons.noLogin").to_string()) }),
    };
    attach_with(effective, ask, local_ask(data_dir), team_mcp, session_id, label)
}

pub(crate) fn attach_with(effective: Effective, ask: Ask, local: LocalAsk, team_mcp: &mut ResolvedMcp, session_id: &str, label: &str) -> bool {
    match grant(session_id, label, effective, ask, local) {
        Ok(grant) => {
            crate::mcp_servers::attach_genui(team_mcp, &grant);
            true
        }
        Err(reason) => {
            log::warn!("coding: the genUI model is on but its server is unavailable, launching without it: {reason}");
            false
        }
    }
}

fn error_result(text: String) -> Value {
    json!({ "content": [{ "type": "text", "text": text }], "isError": true })
}

/// One `tools/call` as an MCP call result.
pub fn call(effective: &Effective, ask: &dyn Fn(&str, &str) -> Result<String, String>, local: &LocalFn<'_>, name: &str, arguments: &Value) -> Value {
    if name != tool_name() {
        return error_result(format!("Unknown tool: {name}"));
    }
    match generate(effective, ask, local, arguments) {
        Ok(block) => json!({ "content": [{ "type": "text", "text": block }] }),
        Err(message) => error_result(message),
    }
}

/// The request as the model reads it: the request, the data as JSON, the
/// block to change.
pub fn request_prompt(arguments: &Value) -> Result<String, String> {
    let request = arguments["request"].as_str().map(str::trim).filter(|r| !r.is_empty());
    let Some(request) = request else {
        return Err("generate_ui needs a request: what the view shows and does.".to_string());
    };
    let mut prompt = request.to_string();
    let data = &arguments["data"];
    if !data.is_null() {
        let json = serde_json::to_string_pretty(data).unwrap_or_default();
        prompt.push_str(&format!("\n\nThe data it shows (JSON):\n{json}"));
    }
    if let Some(current) = arguments["current"].as_str().map(str::trim).filter(|c| !c.is_empty()) {
        prompt.push_str(&format!("\n\nChange this block instead of writing a new one:\n{current}"));
    }
    Ok(prompt)
}

/// The answer's first `<a2ui>` block (or the whole answer), compiled over
/// the core catalog: `Ok(block)` without tags, `Err(compiler message)`.
pub fn check(answer: &str) -> Result<String, String> {
    let block = eui_core::express::unwrap(answer)
        .into_iter()
        .find_map(|part| match part {
            eui_core::express::RawPart::Block { a2ui_raw, .. } => Some(a2ui_raw),
            eui_core::express::RawPart::Text { .. } => None,
        })
        .unwrap_or_else(|| answer.to_string());
    let block = block.trim();
    if block.is_empty() {
        return Err("the answer holds no <a2ui> block".to_string());
    }
    let messages = eui_core::express::compile(block, SURFACE_ID).map_err(|err| err.to_string())?;
    if messages.is_empty() {
        return Err("the block builds nothing".to_string());
    }
    Ok(block.to_string())
}

/// Walk the chain: `Ok` = the checked block wrapped in `<a2ui>` tags, `Err`
/// = the tool's error text.
pub fn generate(
    effective: &Effective,
    ask: &dyn Fn(&str, &str) -> Result<String, String>,
    local: &LocalFn<'_>,
    arguments: &Value,
) -> Result<String, String> {
    generate_by(effective, ask, local, arguments).map(|(block, _)| block)
}

/// [`generate`] plus the model that answered (the chain entry).
pub fn generate_by(
    effective: &Effective,
    ask: &dyn Fn(&str, &str) -> Result<String, String>,
    local: &LocalFn<'_>,
    arguments: &Value,
) -> Result<(String, String), String> {
    let prompt = request_prompt(arguments)?;
    let mut parts: Vec<Failure> = effective
        .skipped
        .iter()
        .map(|s| Failure { model: s.model.clone(), reason: s.reason.clone(), message: None })
        .collect();
    for alias in &effective.chain {
        let mut last: Option<(String, String)> = None;
        let mut failure = None;
        // #EXP-2302: a local model answers in its training format under the
        // grammar; a retry is the same prompt hotter (as it was benched), and
        // its stage-A flavour is normalised before the core compile.
        if let Some(id) = alias.strip_prefix(model::local_prefix()) {
            for attempt in 0..=retries() as u32 {
                match local(id, arguments, Pass::Draft { attempt }) {
                    Ok(answer) => match check(&genui_local::flavour::normalize(&answer)) {
                        Ok(block) => {
                            let block = critique_pass(id, arguments, &answer, block, local);
                            return Ok((format!("<a2ui>\n{block}\n</a2ui>"), alias.clone()));
                        }
                        Err(message) => failure = Some(Failure { model: alias.clone(), reason: "failedChecks".into(), message: Some(message) }),
                    },
                    Err(message) => {
                        failure = Some(Failure { model: alias.clone(), reason: "failedCall".into(), message: Some(message) });
                        break;
                    }
                }
            }
            parts.extend(failure);
            continue;
        }
        for _ in 0..=retries() {
            let asked = match &last {
                None => prompt.clone(),
                Some((answer, message)) => format!(
                    "{prompt}\n\nYour last answer failed the checks: {message}\nIt was:\n{}\nAnswer again with one corrected <a2ui> block.",
                    answer.trim()
                ),
            };
            let answer = match ask(alias.as_str(), &asked) {
                Ok(answer) => answer,
                Err(message) => {
                    failure = Some(Failure { model: alias.clone(), reason: "failedCall".into(), message: Some(message) });
                    break;
                }
            };
            match check(&answer) {
                Ok(block) => return Ok((format!("<a2ui>\n{block}\n</a2ui>"), alias.clone())),
                Err(message) => {
                    failure = Some(Failure { model: alias.clone(), reason: "failedChecks".into(), message: Some(message.clone()) });
                    last = Some((answer, message));
                }
            }
        }
        parts.extend(failure);
    }
    Err(model::unavailable_message(&parts))
}

/// #EXP-2717: round 8's critique pass over a VALID local draft (`answer`
/// as the model wrote it, `checked` its checked core block): the same model
/// once more; its `<a2ui>` block replaces the draft only when it
/// normalises and passes [`check`]. No block, a failed check, a failed
/// call or the deadline keep the draft: the pass never makes a valid answer
/// invalid. Returns the block without tags.
pub fn critique_pass(id: &str, arguments: &Value, answer: &str, checked: String, local: &LocalFn<'_>) -> String {
    let draft = genui_local::flavour::first_block(answer).unwrap_or_else(|| answer.trim().to_string());
    let improved = local(id, arguments, Pass::Critique { draft: &draft }).and_then(|critique| {
        let block = genui_local::local::critique_block(&critique).ok_or_else(|| "the critique holds no <a2ui> block".to_string())?;
        check(&genui_local::flavour::normalize(&block))
    });
    match improved {
        Ok(block) => block,
        Err(why) => {
            log::info!("[genui] {id}: the critique pass keeps the draft ({why})");
            checked
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    const GOOD: &str = "<a2ui>\nroot = Text(text=\"Hello\")\n</a2ui>";
    const BAD: &str = "<a2ui>\nroot = Sparkle(text=\"hi\")\n</a2ui>";

    fn on(model: &str, fallback: &str) -> Effective {
        model::effective_genui_model(
            &GenuiSettings { genui_model: Some(model.into()), genui_fallback: Some(fallback.into()) },
            &Availability { claude_signed_in: true, ..Availability::default() },
        )
    }

    /// A fake runner answering from a script; records (model, prompt).
    fn scripted(answers: Vec<Result<&'static str, &'static str>>) -> (impl Fn(&str, &str) -> Result<String, String>, Arc<Mutex<Vec<(String, String)>>>) {
        let seen = Arc::new(Mutex::new(Vec::new()));
        let next = AtomicUsize::new(0);
        let log = seen.clone();
        let ask = move |alias: &str, prompt: &str| {
            log.lock().unwrap().push((alias.to_string(), prompt.to_string()));
            let i = next.fetch_add(1, Ordering::SeqCst);
            answers.get(i).cloned().expect("asked too often").map(str::to_string).map_err(str::to_string)
        };
        (ask, seen)
    }

    #[test]
    fn the_tool_comes_off_the_fixture() {
        let tools = tools();
        assert_eq!(tools.len(), 1);
        assert_eq!(tools[0]["name"], "generate_ui");
        assert_eq!(tools[0]["description"], model::tool()["description"]);
        assert_eq!(tools[0]["inputSchema"], model::tool()["inputSchema"]);
        assert_eq!(tools[0]["inputSchema"]["required"], json!(["request"]));
        assert_eq!(server_name(), "genui");
        assert_eq!(retries(), 2);
        assert_eq!(timeout(), Duration::from_secs(model::tool()["timeoutSeconds"].as_u64().unwrap()));
    }

    #[test]
    fn the_checks_take_the_first_block_or_the_whole_answer() {
        assert!(check(&format!("Here you go:\n{GOOD}\n{BAD}")).is_ok());
        assert_eq!(check("root = Text(text=\"Hi\")").unwrap(), "root = Text(text=\"Hi\")");
        assert!(check(BAD).is_err());
        assert!(check("").is_err());
    }

    #[test]
    fn the_prompt_carries_the_request_the_data_and_the_current_block() {
        let prompt = request_prompt(&json!({ "request": "A list", "data": { "a": 1 }, "current": GOOD })).unwrap();
        assert!(prompt.starts_with("A list\n\nThe data it shows (JSON):\n{\n  \"a\": 1\n}"), "{prompt}");
        assert!(prompt.ends_with(GOOD), "{prompt}");
        assert_eq!(request_prompt(&json!({ "request": "Bare" })).unwrap(), "Bare");
        assert!(request_prompt(&json!({ "request": "  " })).is_err());
    }

    #[test]
    fn a_bad_block_retries_with_the_compiler_message_then_succeeds() {
        let (ask, seen) = scripted(vec![Ok(BAD), Ok(GOOD)]);
        let got = generate(&on("opus", "haiku"), &ask, &no_local, &json!({ "request": "Hi" })).unwrap();
        assert_eq!(got, GOOD);
        let seen = seen.lock().unwrap();
        assert_eq!(seen.len(), 2);
        assert_eq!((seen[0].0.as_str(), seen[0].1.as_str()), ("opus", "Hi"));
        let message = check(BAD).unwrap_err();
        assert_eq!(seen[1].0, "opus");
        assert!(seen[1].1.starts_with("Hi\n\nYour last answer failed the checks: ") && seen[1].1.contains(&message), "{}", seen[1].1);
    }

    #[test]
    fn three_bad_blocks_fall_back_to_the_next_model() {
        let (ask, seen) = scripted(vec![Ok(BAD), Ok(BAD), Ok(BAD), Ok(GOOD)]);
        assert!(generate(&on("opus", "haiku"), &ask, &no_local, &json!({ "request": "Hi" })).is_ok());
        let models: Vec<String> = seen.lock().unwrap().iter().map(|(m, _)| m.clone()).collect();
        assert_eq!(models, ["opus", "opus", "opus", "haiku"]);
    }

    #[test]
    fn a_failed_call_goes_straight_to_the_next_model() {
        let (ask, seen) = scripted(vec![Err("no answer within 120 s"), Ok(GOOD)]);
        assert!(generate(&on("opus", "haiku"), &ask, &no_local, &json!({ "request": "Hi" })).is_ok());
        let models: Vec<String> = seen.lock().unwrap().iter().map(|(m, _)| m.clone()).collect();
        assert_eq!(models, ["opus", "haiku"]);
    }

    #[test]
    fn nothing_left_is_the_unavailable_message() {
        let (ask, _) = scripted(vec![Ok(BAD), Ok(BAD), Ok(BAD), Err("claude exited with exit status: 1")]);
        let effective = on("opus", "haiku");
        let err = generate(&effective, &ask, &no_local, &json!({ "request": "Hi" })).unwrap_err();
        let expect = model::unavailable_message(&[
            Failure { model: "opus".into(), reason: "failedChecks".into(), message: Some(check(BAD).unwrap_err()) },
            Failure { model: "haiku".into(), reason: "failedCall".into(), message: Some("claude exited with exit status: 1".into()) },
        ]);
        assert_eq!(err, expect);
        let result = call(&effective, &ask_never(), &no_local, "generate_ui", &json!({}));
        assert_eq!(result["isError"], true);
    }

    fn no_local(_: &str, _: &Value, _: Pass<'_>) -> Result<String, String> {
        panic!("no local model in this chain")
    }

    /// #EXP-2302: a local model answers in its own format, retries hotter,
    /// then falls back to the hosted model.
    #[test]
    fn a_local_model_retries_then_falls_back_to_the_hosted_one() {
        let effective = Effective {
            on: true,
            model: "local:r9-4b".into(),
            chain: vec!["local:r9-4b".into(), "haiku".into()],
            skipped: vec![],
        };
        let attempts = Mutex::new(Vec::new());
        let local = |id: &str, arguments: &Value, pass: Pass<'_>| -> Result<String, String> {
            let Pass::Draft { attempt } = pass else { panic!("no critique of an invalid draft") };
            attempts.lock().unwrap().push((id.to_string(), arguments["request"].as_str().unwrap_or_default().to_string(), attempt));
            Ok(BAD.to_string())
        };
        let (ask, calls) = scripted(vec![Ok(GOOD)]);
        let got = generate(&effective, &ask, &local, &json!({ "request": "Hi" })).unwrap();
        assert_eq!(got, format!("<a2ui>\n{}\n</a2ui>", check(GOOD).unwrap()));
        assert_eq!(*attempts.lock().unwrap(), vec![("r9-4b".to_string(), "Hi".to_string(), 0), ("r9-4b".into(), "Hi".into(), 1), ("r9-4b".into(), "Hi".into(), 2)]);
        assert_eq!(calls.lock().unwrap().len(), 1);
        // A failed local CALL (the runtime killed) goes straight to the fallback.
        let dead = |_: &str, _: &Value, _: Pass<'_>| -> Result<String, String> { Err("llama-server exited".into()) };
        let (ask, _) = scripted(vec![Ok(GOOD)]);
        assert!(generate(&effective, &ask, &dead, &json!({ "request": "Hi" })).is_ok());
        let (ask, _) = scripted(vec![Ok(BAD), Ok(BAD), Ok(BAD)]);
        let err = generate(&effective, &ask, &dead, &json!({ "request": "Hi" })).unwrap_err();
        assert!(err.starts_with("genUI model unavailable: r9-4b: the call failed (llama-server exited); Claude Haiku: failed the checks"), "{err}");
    }

    /// #EXP-2717: the critique pass over a valid local draft.
    const DRAFT: &str = "<a2ui>\ntheme(base=\"light\")\nroot = Text(text=\"Hello\")\n</a2ui>";
    const IMPROVED: &str = "<critique>\n- The greeting misses the name.\n</critique>\n<a2ui>\ntheme(base=\"light\")\nroot = Text(text=\"Hello, Ada\")\n</a2ui>";

    fn local_only() -> Effective {
        Effective { on: true, model: "local:r9-4b".into(), chain: vec!["local:r9-4b".into()], skipped: vec![] }
    }

    fn checked(answer: &str) -> String {
        format!("<a2ui>\n{}\n</a2ui>", check(&genui_local::flavour::normalize(answer)).unwrap())
    }

    /// Runs the walk with a local model that drafts DRAFT, then answers the
    /// critique with `critique`; returns the result and the passes seen.
    fn with_critique(critique: Result<&'static str, &'static str>) -> (Result<String, String>, Vec<(String, Option<String>)>) {
        let seen = Mutex::new(Vec::new());
        let local = |id: &str, arguments: &Value, pass: Pass<'_>| -> Result<String, String> {
            assert_eq!((id, arguments["request"].as_str()), ("r9-4b", Some("Greet Ada")));
            match pass {
                Pass::Draft { attempt } => {
                    seen.lock().unwrap().push((format!("draft {attempt}"), None));
                    Ok(DRAFT.to_string())
                }
                Pass::Critique { draft } => {
                    seen.lock().unwrap().push(("critique".into(), Some(draft.to_string())));
                    critique.map(str::to_string).map_err(str::to_string)
                }
            }
        };
        let got = generate(&local_only(), &ask_never(), &local, &json!({ "request": "Greet Ada" }));
        (got, seen.into_inner().unwrap())
    }

    #[test]
    fn a_valid_draft_gets_one_critique_pass_whose_valid_block_wins() {
        let (got, seen) = with_critique(Ok(IMPROVED));
        assert_eq!(got.unwrap(), checked(IMPROVED));
        // The draft goes in as the model wrote it (the trained flavour, no tags).
        assert_eq!(seen, vec![("draft 0".to_string(), None), ("critique".into(), Some("theme(base=\"light\")\nroot = Text(text=\"Hello\")".into()))]);
    }

    #[test]
    fn an_invalid_rewrite_keeps_the_draft() {
        let bad = "<critique>\n- Use a sparkle.\n</critique>\n<a2ui>\ntheme(base=\"light\")\nroot = Sparkle(text=\"hi\")\n</a2ui>";
        let (got, seen) = with_critique(Ok(bad));
        assert_eq!(got.unwrap(), checked(DRAFT));
        assert_eq!(seen.len(), 2, "one critique, never a retry of it");
    }

    #[test]
    fn a_critique_without_a_block_keeps_the_draft() {
        let (got, _) = with_critique(Ok("<critique>\n- Meets the request.\n</critique>\n"));
        assert_eq!(got.unwrap(), checked(DRAFT));
    }

    #[test]
    fn a_critique_that_times_out_keeps_the_draft() {
        let (got, _) = with_critique(Err("no answer within 120 s"));
        assert_eq!(got.unwrap(), checked(DRAFT));
    }

    #[test]
    fn the_critique_prompt_is_the_fixtures() {
        assert_eq!(model::tool()["localCritique"]["system"], genui_local::local::CRITIQUE_SYSTEM);
        assert_eq!(model::tool()["localCritique"]["ask"], genui_local::local::CRITIQUE_ASK);
    }

    #[test]
    fn the_default_and_the_low_ram_model() {
        assert_eq!(model::local_default(), "r9-4b");
        assert_eq!(model::local_low_ram(), ("r8-2b", 12288));
        let settings = GenuiSettings { genui_model: Some("local".into()), genui_fallback: None };
        let at = |ram_mb| Availability {
            claude_signed_in: true,
            installed: vec!["r8-2b".into(), "r9-4b".into()],
            local_runtime: true,
            ram_mb,
        };
        assert_eq!(model::effective_genui_model(&settings, &at(Some(8 * 1024))).model, "local:r8-2b");
        assert_eq!(model::effective_genui_model(&settings, &at(Some(16 * 1024))).model, "local:r9-4b");
        assert_eq!(model::effective_genui_model(&settings, &at(None)).model, "local:r9-4b");
    }

    fn ask_never() -> impl Fn(&str, &str) -> Result<String, String> {
        |_: &str, _: &str| -> Result<String, String> { panic!("never asked") }
    }

    #[test]
    fn no_login_names_the_skipped_models_without_a_call() {
        let effective = model::effective_genui_model(
            &GenuiSettings { genui_model: Some("haiku".into()), genui_fallback: None },
            &Availability::default(),
        );
        assert!(effective.on && effective.chain.is_empty());
        let result = call(&effective, &ask_never(), &no_local, "generate_ui", &json!({ "request": "Hi" }));
        assert_eq!(result["isError"], true);
        let expect = model::unavailable_message(&[Failure { model: "haiku".into(), reason: "noLogin".into(), message: None }]);
        assert_eq!(result["content"][0]["text"], expect);
    }

    #[test]
    fn off_attaches_nothing() {
        let mut resolved = ResolvedMcp::default();
        assert!(!attach(&GenuiSettings::default(), None, &std::env::temp_dir().join("genui-off-none"), &mut resolved, "genui-off", "off"));
        assert_eq!(resolved, ResolvedMcp::default());
    }

    #[test]
    fn on_attaches_the_server_and_its_endpoint_serves_the_run() {
        let mut resolved = ResolvedMcp::default();
        let settings = GenuiSettings { genui_model: Some("haiku".into()), genui_fallback: None };
        // No login: still wired, the tool says why.
        assert!(attach(&settings, None, &std::env::temp_dir().join("genui-on-none"), &mut resolved, "genui-on", "on"));
        let wire = &resolved.servers[0];
        assert_eq!(wire.name, "genui");
        assert_eq!(wire.headers, vec![("Authorization".to_string(), "Bearer ${EXP_GENUI_TOKEN}".to_string())]);
        assert_eq!(resolved.env[0].0, TOKEN_ENV);
        let crate::argv::McpWireTransport::Http { url } = &wire.transport else { panic!("http") };

        let upstream = emcp::Upstream {
            name: "genui".into(),
            url: url.clone(),
            headers: vec![("Authorization".into(), emcp::ecore::bearer_header(&resolved.env[0].1))],
        };
        let client = emcp::Client::connect(&upstream, "test", Duration::from_secs(10)).unwrap();
        let names: Vec<String> =
            client.list_tools(Duration::from_secs(10)).unwrap().iter().map(|t| t["name"].as_str().unwrap().to_string()).collect();
        assert_eq!(names, ["generate_ui"]);
        let result = client.call("generate_ui", json!({ "request": "Hi" }), Duration::from_secs(10)).unwrap();
        assert_eq!(result["isError"], true);
        assert!(result["content"][0]["text"].as_str().unwrap().contains("Claude Haiku"), "{result}");

        // A fake runner on a second run answers through the same endpoint.
        let mut second = ResolvedMcp::default();
        let ask: Ask = Arc::new(|_: &str, _: &str| -> Result<String, String> { Ok(GOOD.to_string()) });
        assert!(attach_with(on("opus", "haiku"), ask, Arc::new(no_local), &mut second, "genui-on-2", "on"));
        let upstream = emcp::Upstream {
            headers: vec![("Authorization".into(), emcp::ecore::bearer_header(&second.env[0].1))],
            ..upstream
        };
        let client = emcp::Client::connect(&upstream, "test", Duration::from_secs(10)).unwrap();
        let result = client.call("generate_ui", json!({ "request": "Hi" }), Duration::from_secs(10)).unwrap();
        assert_eq!(result["content"][0]["text"], GOOD);

        revoke("genui-on-2");
        assert!(matches!(emcp::Client::connect(&upstream, "test", Duration::from_secs(10)), Err(emcp::ClientError::Unauthorized)));
        revoke("genui-on");
    }

    /// #EXP-2524: one REAL call through this machine's claude CLI (Haiku):
    /// the hosted path end to end. Ignored by default (it costs a call);
    /// run with `GENUI_LIVE_CLAUDE_CONFIG=<config dir> cargo test -p coding live_generate -- --ignored`.
    #[test]
    #[ignore]
    fn live_generate_with_haiku() {
        let Ok(config) = std::env::var("GENUI_LIVE_CLAUDE_CONFIG") else { return };
        let scratch = std::env::temp_dir().join(format!("genui-live-{}", std::process::id()));
        std::fs::create_dir_all(&scratch).unwrap();
        let login = Translator {
            program: std::env::var("GENUI_LIVE_CLAUDE").unwrap_or_else(|_| "claude".into()),
            path_env: std::env::var("PATH").unwrap_or_default(),
            config_dir: std::path::PathBuf::from(config),
            token: None,
            scratch: scratch.clone(),
        };
        let ask = claude_ask(login);
        let started = std::time::Instant::now();
        let out = generate(&on("haiku", "off"), &|m, p| ask(m, p), &no_local, &serde_json::json!({"request": "A login card with email, password and a sign-in button"}));
        eprintln!("live generate_ui took {:?}: {}", started.elapsed(), out.as_ref().map(|s| s.len().to_string()).unwrap_or_else(|e| e.clone()));
        let _ = std::fs::remove_dir_all(&scratch);
        let block = out.expect("a checked block");
        assert!(block.starts_with("<a2ui>") && block.contains("root"), "{block}");
        eprintln!("{block}");
    }
}
