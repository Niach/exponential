//! #EXP-2524, #AOS-4: `generate_ui`, the ONE code path for every host (a
//! coding session's loopback server here, the ARC's tools in
//! `backend-arc::genui`, the two CLIs' hand calls). It draws with the
//! INTERFACE job of this computer's setting ([`crate::model_jobs`],
//! `fixtures/model-jobs.json`), then with the Emergency fallback; the tool
//! itself (name, schema, prompt line, retries, texts) is genui-model.json's.
//!
//! While the job is not Off, every run gets ONE loopback MCP server
//! (`tool.server`) with ONE tool (`tool.name`) and one line in its prompt
//! ([`crate::skill::genui_line`]). Off = neither. The server is the twin of
//! screen memory's (`epilot_screen`): Streamable HTTP on loopback via
//! [`emcp::Server`], one listener per process, each run admitted by its own
//! bearer token ([`grant`] / [`revoke`]) behind [`TOKEN_ENV`] in the run's
//! config ([`crate::mcp_servers::attach_genui`]).
//!
//! [`draw`] walks the job's chain ([`domain::model_jobs::chain`]): per LOCAL
//! model a draft of the computer's llama-server ([`genui_local::weights`]),
//! then (#EXP-2717) ONE critique pass over a valid draft
//! ([`critique_pass`]); per ACCOUNT model ONE print-mode call of that login's
//! claude CLI ([`crate::search_translate::run_capped`]: no tools, no MCP, no
//! session) with eui-core's Express prompt as the system prompt and the
//! request (+ data, + the block to change) on stdin. The answer's first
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
use std::time::{Duration, Instant};

use domain::genui_model::{self as model, Failure};
use domain::model_jobs::{self as jobs, AgentLogin, Availability, LocalHere, ModelChain, ModelJob, ModelRun};
use genui_local::local::Pass;
use serde_json::{json, Value};

use crate::agent::CodingAgent;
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

/// One call of a claude login: (its email, `None` = whichever this computer
/// uses; the model; the prompt) → the answer's text, or why there is none.
pub type Ask = Arc<dyn Fn(Option<&str>, &str, &str) -> Result<String, String> + Send + Sync>;

/// [`Ask`] as the walk calls it.
pub type AskFn<'a> = dyn Fn(Option<&str>, &str, &str) -> Result<String, String> + 'a;

/// #EXP-2302: one LOCAL completion: (model id, the tool's arguments, the pass: a draft's attempt (0 = first) or #EXP-2717's critique
/// of a valid draft) → the raw answer (the training prompt format and the
/// grammar are the callee's: [`genui_local::weights::complete`]).
pub type LocalAsk = Arc<dyn Fn(&str, &Value, Pass<'_>) -> Result<String, String> + Send + Sync>;

/// [`LocalAsk`] as the walk calls it.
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
    chain: ModelChain,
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
            Some(run) => call(&run.chain, run.ask.as_ref(), run.local.as_ref(), name, &arguments),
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

/// Admit `session_id` to `generate_ui`, its calls walking `chain` with
/// `ask`. A second grant replaces the first (a resume).
pub fn grant(session_id: &str, label: &str, chain: ModelChain, ask: Ask, local: LocalAsk) -> Result<Grant, String> {
    let id = emcp::SessionId::new(session_id).map_err(|err| err.to_string())?;
    let server = live()?;
    RUNS.lock()
        .unwrap_or_else(|e| e.into_inner())
        .get_or_insert_with(HashMap::new)
        .insert(session_id.to_string(), Arc::new(Run { chain, ask, local }));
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

/// A signed-in claude login and how it is called.
#[derive(Clone, Debug)]
pub struct Login {
    pub email: Option<String>,
    pub runner: Translator,
}

/// The claude logins the doctor found signed in, the one a fresh launch
/// would run on first.
pub fn logins(report: &DoctorReport, settings: &Settings, data_dir: &Path) -> Vec<Login> {
    let check = &report.claude;
    if !check.ok {
        return Vec::new();
    }
    let mut found: Vec<_> = check
        .profiles
        .iter()
        .filter(|probe| probe.account.signed_in)
        .filter(|probe| crate::agent_profiles::backend_allows(data_dir, CodingAgent::Claude, &probe.id))
        .collect();
    found.sort_by_key(|probe| Some(&probe.id) != check.signed_in_profile.as_ref());
    found
        .into_iter()
        .map(|probe| Login {
            email: probe
                .account
                .email
                .clone()
                .or_else(|| crate::agent_profiles::known_email(data_dir, CodingAgent::Claude, &probe.id)),
            runner: Translator::on(settings, data_dir, &probe.id, SCRATCH_DIR),
        })
        .collect()
}

/// The local models this computer has our adapter for.
pub fn locals(data_dir: &Path) -> Vec<LocalHere> {
    genui_local::weights::list(data_dir).into_iter().map(|(id, installed)| LocalHere { id, installed }).collect()
}

/// What this computer can draw with: `accounts` and the local models.
pub fn availability(accounts: Vec<AgentLogin>, data_dir: &Path) -> Availability {
    Availability {
        accounts,
        locals: locals(data_dir),
        local_runtime: genui_local::runtime::is_ready(data_dir),
        ram_mb: genui_local::local::ram_mb(),
    }
}

/// The Interface job's chain on `logins` and this computer's models.
fn chain_here(logins: &[Login], data_dir: &Path) -> ModelChain {
    let accounts = logins
        .iter()
        .map(|login| AgentLogin { agent: CodingAgent::Claude.id().to_string(), email: login.email.clone(), signed_in: true })
        .collect();
    jobs::chain(&crate::model_jobs::current(data_dir), ModelJob::Interface, &availability(accounts, data_dir))
}

/// #EXP-2302: how long a local model stays loaded after its last answer.
pub fn local_warm() -> Duration {
    Duration::from_secs(model::tool()["localWarmMinutes"].as_u64().unwrap_or(2) * 60)
}

/// This process ends: the llama-server it started, if any, ends with it
/// (on Linux alone it would anyway).
pub fn shutdown() {
    genui_local::server::shutdown();
}

/// #EXP-2302: the real local call: the machine's llama-server.
pub fn local_ask(data_dir: &Path) -> LocalAsk {
    let data_dir = data_dir.to_path_buf();
    Arc::new(move |id: &str, arguments: &Value, pass: Pass<'_>| {
        genui_local::weights::complete(&data_dir, id, arguments, pass, timeout(), local_warm())
    })
}

/// #EXP-2302: one `generate_ui` call outside a run (`exponential models
/// generate`, the hand check): this computer's setting, its doctor's logins,
/// its local models, the same chain and checks a run's tool walks.
pub fn generate_here(settings: &Settings, data_dir: &Path, arguments: &Value) -> (ModelChain, Result<(String, ModelRun), String>) {
    let logins = logins(&crate::doctor::run_doctor(settings, data_dir), settings, data_dir);
    let chain = chain_here(&logins, data_dir);
    if !chain.on {
        return (chain, Err("Interface is Off on this computer.".into()));
    }
    let result = draw(&chain, claude_ask(logins).as_ref(), local_ask(data_dir).as_ref(), arguments);
    (chain, result)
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

/// ONE print-mode run of `runner`'s claude, ended after `limit`.
pub fn ask_claude(runner: &Translator, model: &str, prompt: &str, limit: Duration) -> Result<String, String> {
    // Opus is always 5.6 (Fable 5.2): the pinned id, never the CLI's alias.
    let args = crate::search_translate::args(system_prompt()?, &crate::agent::claude_cli_model(model));
    crate::search_translate::run_capped(runner, &args, prompt, &Cancel::new(), limit, MAX_OUTPUT_BYTES)
}

/// The real call on `logins`: the one named by its email, else each in turn
/// until one answers (the first may be out of quota), for one deadline.
pub fn claude_ask(logins: Vec<Login>) -> Ask {
    Arc::new(move |email: Option<&str>, model: &str, prompt: &str| {
        let started = Instant::now();
        let mut answer = Err(model::copy("errors.reasons.noLogin").to_string());
        for login in &logins {
            if email.is_none() || domain::agent_accounts::same_email(login.email.as_deref(), email) {
                answer = ask_claude(&login.runner, model, prompt, timeout());
                if email.is_some() || answer.is_ok() || started.elapsed() >= timeout() {
                    break;
                }
            }
        }
        answer
    })
}

/// #EXP-2524: wire `generate_ui` into this launch while the Interface job is
/// not Off (`logins` = [`logins`]). Off = nothing (no server, no prompt
/// line). On with nothing usable still wires it: the tool then answers why
/// (never silent). A failed bind launches without, with a warning. Returns
/// whether the run got it.
pub fn attach(logins: Vec<Login>, data_dir: &Path, team_mcp: &mut ResolvedMcp, session_id: &str, label: &str) -> bool {
    let chain = chain_here(&logins, data_dir);
    chain.on && attach_with(chain, claude_ask(logins), local_ask(data_dir), team_mcp, session_id, label)
}

pub(crate) fn attach_with(chain: ModelChain, ask: Ask, local: LocalAsk, team_mcp: &mut ResolvedMcp, session_id: &str, label: &str) -> bool {
    match grant(session_id, label, chain, ask, local) {
        Ok(grant) => {
            crate::mcp_servers::attach_genui(team_mcp, &grant);
            true
        }
        Err(reason) => {
            log::warn!("coding: Interface is on but its server is unavailable, launching without it: {reason}");
            false
        }
    }
}

fn error_result(text: String) -> Value {
    json!({ "content": [{ "type": "text", "text": text }], "isError": true })
}

/// One `tools/call` as an MCP call result.
pub fn call(chain: &ModelChain, ask: &AskFn<'_>, local: &LocalFn<'_>, name: &str, arguments: &Value) -> Value {
    if name != tool_name() {
        return error_result(format!("Unknown tool: {name}"));
    }
    match draw(chain, ask, local, arguments) {
        Ok((block, _)) => json!({ "content": [{ "type": "text", "text": block }] }),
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

/// Walk the chain: `Ok` = the checked block wrapped in `<a2ui>` tags and the
/// model that drew it, `Err` = the tool's error text.
pub fn draw(chain: &ModelChain, ask: &AskFn<'_>, local: &LocalFn<'_>, arguments: &Value) -> Result<(String, ModelRun), String> {
    let prompt = request_prompt(arguments)?;
    let mut parts: Vec<Failure> = chain
        .skipped
        .iter()
        .map(|skipped| Failure { model: skipped.label(), reason: skipped.reason.id().into(), message: None })
        .collect();
    for (i, run) in chain.chain.iter().enumerate() {
        let drawn = match run {
            ModelRun::Local { id } => draw_local(id, i + 1 == chain.chain.len(), local, arguments),
            ModelRun::Account { email, model, .. } => draw_account(&|prompt| ask(email.as_deref(), model, prompt), &prompt),
        };
        match drawn {
            Ok(block) => return Ok((format!("<a2ui>\n{block}\n</a2ui>"), run.clone())),
            Err((reason, message)) => parts.push(Failure { model: run.label(), reason: reason.into(), message: Some(message) }),
        }
    }
    Err(model::unavailable_message(&parts))
}

/// Why a model drew nothing: the reason's key, the message.
type NotDrawn = (&'static str, String);

/// #EXP-2302: a local model answers in its training format under the
/// grammar; a retry is the same prompt hotter (as it was benched), and its
/// stage-A flavour is normalised before the core compile.
fn draw_local(id: &str, last: bool, local: &LocalFn<'_>, arguments: &Value) -> Result<String, NotDrawn> {
    let mut failed = String::new();
    for attempt in 0..=retries() as u32 {
        let answer = local(id, arguments, Pass::Draft { attempt, last }).map_err(|message| ("failedCall", message))?;
        match check(&genui_local::flavour::normalize(&answer)) {
            Ok(block) => return Ok(critique_pass(id, arguments, &answer, block, local)),
            Err(message) => failed = message,
        }
    }
    Err(("failedChecks", failed))
}

fn draw_account(ask: &dyn Fn(&str) -> Result<String, String>, prompt: &str) -> Result<String, NotDrawn> {
    let mut asked = prompt.to_string();
    let mut last = String::new();
    for _ in 0..=retries() {
        let answer = ask(&asked).map_err(|message| ("failedCall", message))?;
        match check(&answer) {
            Ok(block) => return Ok(block),
            Err(message) => {
                asked = format!(
                    "{prompt}\n\nYour last answer failed the checks: {message}\nIt was:\n{}\nAnswer again with one corrected <a2ui> block.",
                    answer.trim()
                );
                last = message;
            }
        }
    }
    Err(("failedChecks", last))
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

    fn account(model: &str) -> ModelRun {
        ModelRun::Account { agent: "claude".into(), email: None, model: model.into() }
    }

    fn walk(chain: Vec<ModelRun>) -> ModelChain {
        ModelChain { on: true, chain, skipped: vec![] }
    }

    fn on(model: &str, fallback: &str) -> ModelChain {
        walk(vec![account(model), account(fallback)])
    }

    fn local_only() -> ModelChain {
        walk(vec![ModelRun::Local { id: "qwen3.5-4b".into() }])
    }

    fn generate(chain: &ModelChain, ask: &AskFn<'_>, local: &LocalFn<'_>, arguments: &Value) -> Result<String, String> {
        draw(chain, ask, local, arguments).map(|(block, _)| block)
    }

    /// A fake runner answering from a script; records (model, prompt).
    fn scripted(answers: Vec<Result<&'static str, &'static str>>) -> (impl Fn(Option<&str>, &str, &str) -> Result<String, String>, Arc<Mutex<Vec<(String, String)>>>) {
        let seen = Arc::new(Mutex::new(Vec::new()));
        let next = AtomicUsize::new(0);
        let log = seen.clone();
        let ask = move |_: Option<&str>, alias: &str, prompt: &str| {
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
            Failure { model: "Claude Opus".into(), reason: "failedChecks".into(), message: Some(check(BAD).unwrap_err()) },
            Failure { model: "Claude Haiku".into(), reason: "failedCall".into(), message: Some("claude exited with exit status: 1".into()) },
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
        let effective = walk(vec![ModelRun::Local { id: "qwen3.5-4b".into() }, account("haiku")]);
        let attempts = Mutex::new(Vec::new());
        let local = |id: &str, arguments: &Value, pass: Pass<'_>| -> Result<String, String> {
            let Pass::Draft { attempt, .. } = pass else { panic!("no critique of an invalid draft") };
            attempts.lock().unwrap().push((id.to_string(), arguments["request"].as_str().unwrap_or_default().to_string(), attempt));
            Ok(BAD.to_string())
        };
        let (ask, calls) = scripted(vec![Ok(GOOD)]);
        let got = generate(&effective, &ask, &local, &json!({ "request": "Hi" })).unwrap();
        assert_eq!(got, format!("<a2ui>\n{}\n</a2ui>", check(GOOD).unwrap()));
        assert_eq!(*attempts.lock().unwrap(), vec![("qwen3.5-4b".to_string(), "Hi".to_string(), 0), ("qwen3.5-4b".into(), "Hi".into(), 1), ("qwen3.5-4b".into(), "Hi".into(), 2)]);
        assert_eq!(calls.lock().unwrap().len(), 1);
        // A failed local CALL (the runtime killed) goes straight to the fallback.
        let dead = |_: &str, _: &Value, _: Pass<'_>| -> Result<String, String> { Err("llama-server exited".into()) };
        let (ask, _) = scripted(vec![Ok(GOOD)]);
        assert!(generate(&effective, &ask, &dead, &json!({ "request": "Hi" })).is_ok());
        let (ask, _) = scripted(vec![Ok(BAD), Ok(BAD), Ok(BAD)]);
        let err = generate(&effective, &ask, &dead, &json!({ "request": "Hi" })).unwrap_err();
        assert!(err.starts_with("genUI model unavailable: Qwen3.5 4B: the call failed (llama-server exited); Claude Haiku: failed the checks"), "{err}");
    }

    /// Only the last model of the chain may start on a full card.
    #[test]
    fn a_local_model_knows_whether_another_one_follows() {
        let four = || ModelRun::Local { id: "qwen3.5-4b".into() };
        let two = || ModelRun::Local { id: "qwen3.5-2b".into() };
        for (chain, want) in [(vec![four(), two()], vec![false, true]), (vec![four(), account("haiku")], vec![false]), (vec![four()], vec![true])] {
            let seen = Mutex::new(Vec::new());
            let local = |_: &str, _: &Value, pass: Pass<'_>| -> Result<String, String> {
                let Pass::Draft { last, .. } = pass else { panic!("nothing was drawn") };
                seen.lock().unwrap().push(last);
                Err("only 3.0 GB of graphics memory is free".into())
            };
            let (ask, _) = scripted(vec![Ok(GOOD)]);
            let _ = generate(&walk(chain), &ask, &local, &json!({ "request": "Hi" }));
            assert_eq!(seen.into_inner().unwrap(), want);
        }
    }

    /// #EXP-2717: the critique pass over a valid local draft.
    const DRAFT: &str = "<a2ui>\ntheme(base=\"light\")\nroot = Text(text=\"Hello\")\n</a2ui>";
    const IMPROVED: &str = "<critique>\n- The greeting misses the name.\n</critique>\n<a2ui>\ntheme(base=\"light\")\nroot = Text(text=\"Hello, Ada\")\n</a2ui>";

    fn checked(answer: &str) -> String {
        format!("<a2ui>\n{}\n</a2ui>", check(&genui_local::flavour::normalize(answer)).unwrap())
    }

    /// Runs the walk with a local model that drafts DRAFT, then answers the
    /// critique with `critique`; returns the result and the passes seen.
    fn with_critique(critique: Result<&'static str, &'static str>) -> (Result<String, String>, Vec<(String, Option<String>)>) {
        let seen = Mutex::new(Vec::new());
        let local = |id: &str, arguments: &Value, pass: Pass<'_>| -> Result<String, String> {
            assert_eq!((id, arguments["request"].as_str()), ("qwen3.5-4b", Some("Greet Ada")));
            match pass {
                Pass::Draft { attempt, .. } => {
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

    /// Without a login in the pick the next one answers when one fails (out
    /// of quota); a login picked by hand stays that login.
    #[cfg(unix)]
    #[test]
    fn a_pick_without_a_login_tries_each_in_turn() {
        use std::os::unix::fs::PermissionsExt;
        let dir = crate::test_support::temp_dir("genui-each-login");
        let login = |name: &str, script: &str| {
            let program = dir.0.join(name);
            std::fs::write(&program, format!("#!/bin/sh\ncat >/dev/null\necho {name} >> {}/asked\n{script}\n", dir.0.display())).unwrap();
            std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
            let runner = Translator { program: program.display().to_string(), login: vec![], path_env: None, scratch: dir.0.join("scratch") };
            Login { email: Some(format!("{name}@example.com")), runner }
        };
        let ask = claude_ask(vec![login("empty", "exit 1"), login("second", "echo drawn"), login("third", "echo never")]);
        assert_eq!(ask(None, "haiku", "x").unwrap().trim(), "drawn");
        assert!(ask(Some("empty@example.com"), "haiku", "x").unwrap_err().contains("exited with"));
        assert_eq!(std::fs::read_to_string(dir.0.join("asked")).unwrap(), "empty\nsecond\nempty\n");
    }

    /// A pick names its login; without one all are asked.
    #[test]
    fn a_call_runs_on_the_login_the_pick_names() {
        let missing = |email: &str| Login {
            email: Some(email.into()),
            runner: Translator {
                program: format!("/nowhere/{email}"),
                login: vec![],
                path_env: None,
                scratch: std::env::temp_dir().join("genui-logins"),
            },
        };
        let ask = claude_ask(vec![missing("first@example.com"), missing("second@example.com")]);
        // Neither CLI exists: the scratch dir and the spawn are all that runs.
        assert!(ask(None, "opus", "x").unwrap_err().contains("did not start"));
        assert!(ask(Some("Second@Example.com"), "opus", "x").unwrap_err().contains("did not start"));
        assert_eq!(ask(Some("other@example.com"), "opus", "x").unwrap_err(), model::copy("errors.reasons.noLogin"));
    }

    fn ask_never() -> impl Fn(Option<&str>, &str, &str) -> Result<String, String> {
        |_: Option<&str>, _: &str, _: &str| -> Result<String, String> { panic!("never asked") }
    }

    #[test]
    fn no_login_names_the_skipped_models_without_a_call() {
        let setting = jobs::clamp(&json!({ "interface": { "kind": "account", "agent": "claude", "model": "haiku" }, "fallback": { "kind": "off" } }));
        let effective = jobs::chain(&setting, ModelJob::Interface, &Availability::default());
        assert!(effective.on && effective.chain.is_empty());
        let result = call(&effective, &ask_never(), &no_local, "generate_ui", &json!({ "request": "Hi" }));
        assert_eq!(result["isError"], true);
        let expect = model::unavailable_message(&[Failure { model: "Claude Haiku".into(), reason: "noLogin".into(), message: None }]);
        assert_eq!(result["content"][0]["text"], expect);
    }

    #[test]
    fn off_attaches_nothing() {
        let mut resolved = ResolvedMcp::default();
        let dir = crate::test_support::temp_dir("genui-off");
        assert!(!attach(vec![], &dir.0, &mut resolved, "genui-off", "off"));
        assert_eq!(resolved, ResolvedMcp::default());
    }

    #[test]
    fn on_attaches_the_server_and_its_endpoint_serves_the_run() {
        let mut resolved = ResolvedMcp::default();
        let dir = crate::test_support::temp_dir("genui-on");
        let haiku = jobs::ModelPick::Account { agent: "claude".into(), email: None, model: "haiku".into() };
        crate::model_jobs::set(&dir.0, ModelJob::Interface, haiku).unwrap();
        // No login: still wired, the tool says why.
        assert!(attach(vec![], &dir.0, &mut resolved, "genui-on", "on"));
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
        let ask: Ask = Arc::new(|_: Option<&str>, _: &str, _: &str| -> Result<String, String> { Ok(GOOD.to_string()) });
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
            login: vec![("CLAUDE_CONFIG_DIR".into(), config)],
            path_env: None,
            scratch: scratch.clone(),
        };
        let ask = claude_ask(vec![Login { email: None, runner: login }]);
        let started = std::time::Instant::now();
        let out = generate(&walk(vec![account("haiku")]), ask.as_ref(), &no_local, &serde_json::json!({"request": "A login card with email, password and a sign-in button"}));
        eprintln!("live generate_ui took {:?}: {}", started.elapsed(), out.as_ref().map(|s| s.len().to_string()).unwrap_or_else(|e| e.clone()));
        let _ = std::fs::remove_dir_all(&scratch);
        let block = out.expect("a checked block");
        assert!(block.starts_with("<a2ui>") && block.contains("root"), "{block}");
        eprintln!("{block}");
    }
}
