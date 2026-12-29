//! #ARC-27: `generate_ui` on arcd. The agent of a voice turn gets
//! Exponential's genUI tool (genui-model.json `tool`) beside the ARC's own
//! tools ([`crate::tools`]): it writes an `<a2ui>` Express block, checked by
//! eui-core's compiler.
//!
//! The chain is the genUI model contract's (`effective_genui_model`):
//!
//! - **Local first:** a private genUI model the owner imported on this
//!   machine (`arcd genui import`, genui-local's store under arcd's data
//!   dir), run by genui-local's pinned `llama-server` on the machine's GPU:
//!   a draft under the Express grammar, then ONE critique pass whose block
//!   replaces the draft only when it passes the same checks (#EXP-2717).
//!   The default pick is `local` = the contract's `localDefault` (r9-4b, the
//!   best private model; a machine under `localLowRam.belowRamMb` runs
//!   `localLowRam.model` when it holds it).
//! - **Hosted fallback:** the machine's own claude CLI, print mode
//!   (`--model haiku` by default), when no local model is there, the
//!   runtime is missing, or the local model fails.
//!
//! The weights never leave the machine: nothing here downloads, uploads or
//! offers a model (genui-local only downloads its pinned runtime).
//!
//! Settings live in `<data>/genui.json` (`{"genuiModel", "genuiFallback"}`,
//! clamped as the contract says); absent = `local` + the default fallback.

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use domain::genui_model::{self as model, Availability, Effective, Failure, GenuiSettings};
use eagent::agent::CodingAgent;
use genui_local::local::Pass;
use serde_json::{json, Value};

use crate::accounts::{self, Choice};

/// The settings file under arcd's data dir.
pub const SETTINGS_FILE: &str = "genui.json";

/// The surface id statements before any `surface("…")` line compile to.
const SURFACE_ID: &str = "genui";

/// What the hosted call's system prompt adds after the Express prompt.
const ANSWER_RULE: &str =
    "Answer with exactly one <a2ui> block that builds the requested view, and nothing else: no prose, no code fence.";

/// How much of a hosted answer is read (a view is a few KB).
const MAX_OUTPUT_BYTES: usize = 256 * 1024;

/// How long a claude login check is trusted.
const LOGIN_TTL: Duration = Duration::from_secs(300);

/// One hosted call: (model alias, prompt) → the answer's text.
pub type Ask = Arc<dyn Fn(&str, &str) -> Result<String, String> + Send + Sync>;
/// One local completion: (model id, the tool's arguments, the pass).
pub type LocalAsk = Arc<dyn Fn(&str, &Value, Pass<'_>) -> Result<String, String> + Send + Sync>;
/// What the machine can run right now.
pub type Probe = Arc<dyn Fn() -> Availability + Send + Sync>;

/// `tool.name` (`generate_ui`).
pub fn tool_name() -> &'static str {
    model::tool()["name"].as_str().unwrap_or("generate_ui")
}

fn tool_u64(key: &str, default: u64) -> u64 {
    model::tool()[key].as_u64().unwrap_or(default)
}

/// `tool.timeoutSeconds`: one call's deadline.
pub fn timeout() -> Duration {
    Duration::from_secs(tool_u64("timeoutSeconds", 120))
}

/// `tool.localWarmMinutes`: how long the local model stays loaded.
pub fn local_warm() -> Duration {
    Duration::from_secs(tool_u64("localWarmMinutes", 10) * 60)
}

/// The `tools/list` entry, off the contract.
pub fn tool_spec() -> Value {
    let tool = model::tool();
    json!({
        "name": tool_name(),
        "title": "Generate a UI",
        "description": tool["description"].clone(),
        "inputSchema": tool["inputSchema"].clone(),
    })
}

// --- settings ------------------------------------------------------------

fn settings_path(data_dir: &Path) -> PathBuf {
    data_dir.join(SETTINGS_FILE)
}

/// The machine's genUI settings, clamped (absent file = `local`).
pub fn load_settings(data_dir: &Path) -> GenuiSettings {
    let stored = std::fs::read_to_string(settings_path(data_dir))
        .ok()
        .and_then(|text| serde_json::from_str::<GenuiSettings>(&text).ok())
        .unwrap_or_else(|| GenuiSettings {
            genui_model: Some("local".into()),
            genui_fallback: None,
        });
    model::clamp(&retired_read_as_successor(stored))
}

/// A retired hosted pick (`sonnet`) reads as its successor (`opus`) before
/// the clamp, as the server's migration rewrote stored rows.
fn retired_read_as_successor(settings: GenuiSettings) -> GenuiSettings {
    GenuiSettings {
        genui_model: coding::settings::fold_retired_genui(settings.genui_model),
        genui_fallback: coding::settings::fold_retired_genui(settings.genui_fallback),
    }
}

/// `arcd genui use <model> [--fallback <f>]`.
pub fn save_settings(data_dir: &Path, settings: &GenuiSettings) -> Result<GenuiSettings, String> {
    let clamped = model::clamp(&retired_read_as_successor(settings.clone()));
    std::fs::create_dir_all(data_dir).map_err(|e| e.to_string())?;
    let text = serde_json::to_string_pretty(&json!({
        // Off is never stored by the contract; arcd keeps it explicit so an
        // absent file can mean the default.
        "genuiModel": clamped.genui_model.clone().unwrap_or_else(|| model::off().to_string()),
        "genuiFallback": clamped.genui_fallback,
    }))
    .map_err(|e| e.to_string())?;
    std::fs::write(settings_path(data_dir), text).map_err(|e| e.to_string())?;
    Ok(clamped)
}

/// #AOS-4: hand what this ARC draws with to the computer's ONE model per
/// job, once. A file never written means `local`, then the default fallback:
/// that is what it drew with. The desktop app's own choice goes first.
fn convert(data_dir: &Path, choice: &Path) -> std::io::Result<()> {
    use coding::model_jobs::{self, Source};
    model_jobs::convert_settings(data_dir)?;
    let settings = load_settings(data_dir);
    let old = domain::model_jobs::Legacy {
        genui_model: Some(model::model_value(&settings)),
        genui_fallback: Some(model::fallback_value(&settings)),
        computer_use_model: None,
    };
    let picked = Choice::load(choice, CodingAgent::Claude);
    let login = picked.account.filter(|_| picked.agent == CodingAgent::Claude);
    model_jobs::convert(data_dir, Source::Genui, &old, login.as_deref())
}

// --- the tool ------------------------------------------------------------

/// arcd's `generate_ui`: the settings, how to probe, how to call.
pub struct Genui {
    settings: GenuiSettings,
    probe: Probe,
    ask: Ask,
    local: LocalAsk,
}

impl std::fmt::Debug for Genui {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Genui({:?})", self.settings)
    }
}

impl Genui {
    pub fn new(settings: GenuiSettings, probe: Probe, ask: Ask, local: LocalAsk) -> Self {
        Genui {
            settings: model::clamp(&settings),
            probe,
            ask,
            local,
        }
    }

    /// The real one: genui-local under `data_dir`, the machine's claude.
    /// on the login of the agent picked in `choice` (#EXP-2806).
    /// `None` when the settings say Off.
    pub fn for_machine(data_dir: &Path, choice: Option<PathBuf>) -> Option<Arc<Genui>> {
        let settings = load_settings(data_dir);
        if settings.genui_model.is_none() {
            return None;
        }
        genui_local::local::set_genui_model(settings.genui_model.as_deref());
        let claude = Arc::new(ClaudeCli {
            choice,
            login: Mutex::default(),
        });
        let probe: Probe = {
            let (data_dir, claude) = (data_dir.to_path_buf(), claude.clone());
            Arc::new(move || {
                let (installed, local_runtime, ram_mb) = genui_local::local::availability(&data_dir);
                Availability {
                    claude_signed_in: claude.signed_in(),
                    installed,
                    local_runtime,
                    ram_mb,
                }
            })
        };
        let ask: Ask = Arc::new(move |alias: &str, prompt: &str| claude.ask(alias, prompt));
        let local: LocalAsk = {
            let data_dir = data_dir.to_path_buf();
            Arc::new(move |id: &str, arguments: &Value, pass: Pass<'_>| {
                genui_local::local::complete(&data_dir, id, arguments, pass, timeout(), local_warm())
            })
        };
        Some(Arc::new(Genui::new(settings, probe, ask, local)))
    }

    /// [`Self::for_machine`] for a worker: also fetches the pinned runtime
    /// now (in the background) when a model is imported, not at the first
    /// call.
    pub fn start(data_dir: &Path, choice: PathBuf) -> Option<Arc<Genui>> {
        if let Err(err) = convert(data_dir, &choice) {
            log::warn!("genui: converting {SETTINGS_FILE}: {err}");
        }
        let genui = Self::for_machine(data_dir, Some(choice))?;
        if !genui_local::store::list(data_dir).is_empty() {
            genui_local::local::ensure_runtime_async(data_dir, false);
        }
        log::info!("genui: generate_ui on, chain {:?}", genui.effective().chain);
        Some(genui)
    }

    /// The chain a call walks now.
    pub fn effective(&self) -> Effective {
        model::effective_genui_model(&self.settings, &(self.probe)())
    }

    /// One `tools/call` as an MCP result.
    pub fn call(&self, arguments: &Value) -> Value {
        let started = Instant::now();
        let effective = self.effective();
        match generate(&effective, self.ask.as_ref(), self.local.as_ref(), arguments) {
            Ok((block, by)) => {
                log::info!("genui: {by} answered in {} ms", started.elapsed().as_millis());
                json!({ "content": [{ "type": "text", "text": block }], "isError": false })
            }
            Err(message) => {
                log::warn!("genui: {message}");
                json!({ "content": [{ "type": "text", "text": message }], "isError": true })
            }
        }
    }
}

/// The request as a hosted model reads it.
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
        prompt.push_str(&format!(
            "\n\nChange this block instead of writing a new one:\n{current}"
        ));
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

/// Walk the chain: `Ok((block in <a2ui> tags, the model that answered))`,
/// `Err` = the contract's unavailable message.
pub fn generate(
    effective: &Effective,
    ask: &dyn Fn(&str, &str) -> Result<String, String>,
    local: &dyn Fn(&str, &Value, Pass<'_>) -> Result<String, String>,
    arguments: &Value,
) -> Result<(String, String), String> {
    let prompt = request_prompt(arguments)?;
    let retries = tool_u64("retries", 2) as u32;
    let mut parts: Vec<Failure> = effective
        .skipped
        .iter()
        .map(|s| Failure {
            model: s.model.clone(),
            reason: s.reason.clone(),
            message: None,
        })
        .collect();
    let failed = |alias: &str, reason: &str, message: String| Failure {
        model: alias.to_string(),
        reason: reason.to_string(),
        message: Some(message),
    };
    for alias in &effective.chain {
        let mut failure = None;
        if let Some(id) = alias.strip_prefix(model::local_prefix()) {
            // The training format under the grammar; a retry is the same
            // prompt hotter (as benched). A failed call goes straight on.
            for attempt in 0..=retries {
                match local(id, arguments, Pass::Draft { attempt }) {
                    Ok(answer) => match check(&genui_local::flavour::normalize(&answer)) {
                        Ok(block) => {
                            let block = critique_pass(id, arguments, &answer, block, local);
                            return Ok((format!("<a2ui>\n{block}\n</a2ui>"), alias.clone()));
                        }
                        Err(message) => failure = Some(failed(alias, "failedChecks", message)),
                    },
                    Err(message) => {
                        failure = Some(failed(alias, "failedCall", message));
                        break;
                    }
                }
            }
            parts.extend(failure);
            continue;
        }
        let mut last: Option<(String, String)> = None;
        for _ in 0..=retries {
            let asked = match &last {
                None => prompt.clone(),
                Some((answer, message)) => format!(
                    "{prompt}\n\nYour last answer failed the checks: {message}\nIt was:\n{}\nAnswer again with one corrected <a2ui> block.",
                    answer.trim()
                ),
            };
            let answer = match ask(alias, &asked) {
                Ok(answer) => answer,
                Err(message) => {
                    failure = Some(failed(alias, "failedCall", message));
                    break;
                }
            };
            match check(&answer) {
                Ok(block) => return Ok((format!("<a2ui>\n{block}\n</a2ui>"), alias.clone())),
                Err(message) => {
                    failure = Some(failed(alias, "failedChecks", message.clone()));
                    last = Some((answer, message));
                }
            }
        }
        parts.extend(failure);
    }
    Err(model::unavailable_message(&parts))
}

/// #EXP-2717's critique pass over a valid local draft: its block replaces
/// the draft only when it normalises and passes [`check`]; anything else
/// keeps the draft. Returns the block without tags.
fn critique_pass(
    id: &str,
    arguments: &Value,
    answer: &str,
    checked: String,
    local: &dyn Fn(&str, &Value, Pass<'_>) -> Result<String, String>,
) -> String {
    let draft = genui_local::flavour::first_block(answer).unwrap_or_else(|| answer.trim().to_string());
    let improved = local(id, arguments, Pass::Critique { draft: &draft }).and_then(|critique| {
        let block = genui_local::local::critique_block(&critique)
            .ok_or_else(|| "the critique holds no <a2ui> block".to_string())?;
        check(&genui_local::flavour::normalize(&block))
    });
    improved.unwrap_or_else(|why| {
        log::info!("genui: {id}: the critique pass keeps the draft ({why})");
        checked
    })
}

// --- the hosted fallback: the machine's claude ---------------------------

/// The machine's claude CLI in print mode: no tools, no MCP, no session.
#[derive(Default)]
pub struct ClaudeCli {
    /// The backend's pick ([`crate::accounts::Choice`]): its claude login is
    /// spent here too.
    choice: Option<PathBuf>,
    login: Mutex<Option<(Instant, bool)>>,
}

impl ClaudeCli {
    /// The login to spend on `model`.
    fn choice(&self, model: Option<&str>) -> Choice {
        let picked = self.choice.as_deref().map(|f| Choice::load(f, CodingAgent::Claude));
        Choice {
            agent: CodingAgent::Claude,
            account: picked
                .filter(|c| c.agent == CodingAgent::Claude)
                .and_then(|c| c.account),
            model: model.map(str::to_string),
        }
    }

    /// Signed in (checked at most every [`LOGIN_TTL`]).
    pub fn signed_in(&self) -> bool {
        let mut login = self.login.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((at, ok)) = *login {
            if at.elapsed() < LOGIN_TTL {
                return ok;
            }
        }
        let ok = crate::agent::ready(&self.choice(None), accounts::machine_store().as_ref()).0 == Some(true);
        *login = Some((Instant::now(), ok));
        ok
    }

    /// The Express prompt plus the answer rule, built once.
    fn system() -> Result<&'static str, String> {
        static PROMPT: std::sync::OnceLock<Result<String, String>> = std::sync::OnceLock::new();
        PROMPT
            .get_or_init(|| {
                eui_core::express::express_prompt()
                    .map(|p| format!("{}\n\n{ANSWER_RULE}\n", p.trim_end()))
                    .map_err(|e| e.to_string())
            })
            .as_deref()
            .map_err(Clone::clone)
    }

    pub fn ask(&self, alias: &str, prompt: &str) -> Result<String, String> {
        // Opus is always 5.6 (Fable 5.2): the pinned id, never the CLI's alias.
        let args = hosted_args(Self::system()?, &eagent::agent::claude_cli_model(alias));
        let store = accounts::machine_store();
        let local = accounts::local(CodingAgent::Claude, None, store.as_ref());
        let login = accounts::pick(&local, &self.choice(Some(alias))).ok_or("claude is signed out")?;
        let env = login
            .account
            .and_then(|id| local.store()?.launch_env(CodingAgent::Claude, &id))
            .unwrap_or_default();
        run_capped(local.program(), &args, env, prompt, timeout())
    }
}

/// The print-mode flags of one hosted call.
pub fn hosted_args(system: &str, alias: &str) -> Vec<String> {
    [
        "-p",
        "--model",
        alias,
        "--max-turns",
        "1",
        "--tools",
        "",
        "--system-prompt",
        system,
        "--strict-mcp-config",
        "--setting-sources",
        "",
        "--no-session-persistence",
    ]
    .into_iter()
    .map(str::to_string)
    .collect()
}

/// Run `program args` with `stdin`, at most `limit` long; its stdout.
fn run_capped(
    program: &str,
    args: &[String],
    env: Vec<(String, String)>,
    stdin: &str,
    limit: Duration,
) -> Result<String, String> {
    use std::io::{Read, Write};
    // An empty scratch dir: no project memory, no project settings.
    let scratch = std::env::temp_dir().join(format!("arcd-genui-{}", std::process::id()));
    let _ = std::fs::create_dir_all(&scratch);
    let mut child = eagent::process::background_command(program)
        .args(args)
        .envs(env)
        .current_dir(&scratch)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("{program}: {e}"))?;
    if let Some(mut input) = child.stdin.take() {
        let _ = input.write_all(stdin.as_bytes());
    }
    let mut stdout = child.stdout.take().ok_or("no stdout")?;
    let reader = std::thread::spawn(move || {
        let mut out = Vec::new();
        let _ = (&mut stdout).take(MAX_OUTPUT_BYTES as u64).read_to_end(&mut out);
        out
    });
    let deadline = Instant::now() + limit;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(50)),
            Ok(None) => {
                // Our own child only, by its handle.
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!("no answer within {} s", limit.as_secs()));
            }
            Err(e) => return Err(e.to_string()),
        }
    };
    let out = reader.join().unwrap_or_default();
    if !status.success() {
        return Err(format!("claude exited with {status}"));
    }
    Ok(String::from_utf8_lossy(&out).into_owned())
}

// --- `arcd genui` ----------------------------------------------------------

/// The one ARC backend's pick, for a call by hand.
fn choice_file(data_dir: &Path) -> Option<PathBuf> {
    let entry = crate::voice_cli::backend_of(data_dir, None).ok()?;
    let store = crate::store::Store::of(data_dir, entry.config_str("device")?);
    Some(store.file(accounts::FILE))
}

pub const USAGE: &str = "  arcd genui                        the genUI model: setting, chain, imported models
  arcd genui import <file.gguf> --id <id> --name <name>
                                    import a private genUI model (stays on this machine)
  arcd genui remove <id>            remove an imported model
  arcd genui use <local[:id]|haiku|opus|off> [--fallback <haiku|opus|off>]
  arcd genui generate <request> [--data <json>] [--current <block>]";

fn take(args: &mut Vec<String>, flag: &str) -> Result<Option<String>, String> {
    match args.iter().position(|a| a == flag) {
        None => Ok(None),
        Some(i) if i + 1 < args.len() => {
            let v = args.remove(i + 1);
            args.remove(i);
            Ok(Some(v))
        }
        Some(_) => Err(format!("{flag} needs a value")),
    }
}

fn no_flags(args: &[String]) -> Result<(), String> {
    match args.iter().find(|a| a.starts_with("--")) {
        Some(flag) => Err(format!("unknown flag {flag}")),
        None => Ok(()),
    }
}

/// `arcd genui …`: what to print, or why not.
pub fn cli(data_dir: &Path, args: &[String]) -> Result<String, String> {
    let mut rest: Vec<String> = args.get(1..).unwrap_or_default().to_vec();
    match args.first().map(String::as_str) {
        None | Some("status") => Ok(status(data_dir)),
        Some("import") => {
            let id = take(&mut rest, "--id")?.ok_or("name the model's id (--id), e.g. r9-4b")?;
            let name = take(&mut rest, "--name")?.unwrap_or_else(|| id.clone());
            let version = take(&mut rest, "--version")?;
            let quant = take(&mut rest, "--quant")?;
            no_flags(&rest)?;
            let [file] = rest.as_slice() else {
                return Err("name one GGUF file".into());
            };
            let spec = genui_local::store::ImportSpec {
                id,
                name,
                version,
                quant,
            };
            let m = genui_local::store::import(data_dir, Path::new(file), &spec, |_| {})?;
            ensure_runtime(data_dir)?;
            Ok(format!(
                "Imported {} ({}) · {} bytes · sha256 {}\nIt stays on this machine; a running arcd uses it from the next call.",
                m.name, m.id, m.bytes, m.sha256
            ))
        }
        Some("remove") => {
            no_flags(&rest)?;
            let [id] = rest.as_slice() else {
                return Err("name one model id".into());
            };
            let m = genui_local::store::remove(data_dir, id)?;
            Ok(format!("Removed {} ({}).", m.name, m.id))
        }
        Some("use") => {
            let fallback = take(&mut rest, "--fallback")?;
            no_flags(&rest)?;
            let [pick] = rest.as_slice() else {
                return Err("name one model: local, local:<id>, haiku, opus or off".into());
            };
            let current = load_settings(data_dir);
            let saved = save_settings(
                data_dir,
                &GenuiSettings {
                    genui_model: Some(pick.clone()),
                    genui_fallback: fallback.or(current.genui_fallback),
                },
            )?;
            if pick != model::off() && saved.genui_model.is_none() {
                return Err(format!(
                    "`{pick}` is not a genUI model (local, local:<id>, haiku, opus, off)"
                ));
            }
            Ok(format!(
                "{}\nRestart arcd (or the service) to apply it.",
                status(data_dir)
            ))
        }
        Some("generate") => {
            let data = take(&mut rest, "--data")?;
            let current = take(&mut rest, "--current")?;
            no_flags(&rest)?;
            let mut arguments = json!({ "request": rest.join(" ") });
            if let Some(data) = data {
                arguments["data"] = serde_json::from_str(&data).map_err(|e| format!("--data is not JSON: {e}"))?;
            }
            if let Some(current) = current {
                arguments["current"] = Value::String(current);
            }
            if !genui_local::store::list(data_dir).is_empty() {
                ensure_runtime(data_dir)?;
            }
            let genui = Genui::for_machine(data_dir, choice_file(data_dir))
                .ok_or("the genUI model is off (`arcd genui use local`)")?;
            let effective = genui.effective();
            let started = Instant::now();
            let result = generate(&effective, genui.ask.as_ref(), genui.local.as_ref(), &arguments);
            genui_local::server::shutdown();
            let (block, by) = result?;
            eprintln!("answered by {by} in {} ms", started.elapsed().as_millis());
            Ok(block)
        }
        Some(other) => Err(format!("unknown `genui {other}`\n{USAGE}")),
    }
}

fn ensure_runtime(data_dir: &Path) -> Result<(), String> {
    if genui_local::runtime::supported() && !genui_local::runtime::is_ready(data_dir) {
        eprintln!(
            "Downloading llama.cpp {} ({})…",
            genui_local::runtime::VERSION,
            genui_local::runtime::BACKEND
        );
        genui_local::runtime::ensure(data_dir, |_, _| {})?;
    }
    Ok(())
}

/// The setting, the chain it gives here, the imported models.
pub fn status(data_dir: &Path) -> String {
    let settings = load_settings(data_dir);
    let mut out = format!(
        "genUI model: {} · fallback: {}\n",
        model::model_label(&model::model_value(&settings)),
        model::model_label(&model::fallback_value(&settings))
    );
    if let Some(genui) = Genui::for_machine(data_dir, choice_file(data_dir)) {
        let e = genui.effective();
        let chain: Vec<String> = e.chain.iter().map(|m| model::model_label(m)).collect();
        out.push_str(&format!(
            "chain: {}\n",
            if chain.is_empty() {
                "none".to_string()
            } else {
                chain.join(" → ")
            }
        ));
        for s in &e.skipped {
            out.push_str(&format!("skipped: {} ({})\n", model::model_label(&s.model), s.reason));
        }
    }
    let runtime = if !genui_local::runtime::supported() {
        "not available on this platform".to_string()
    } else if genui_local::runtime::is_ready(data_dir) {
        format!(
            "llama.cpp {} ({})",
            genui_local::runtime::VERSION,
            genui_local::runtime::BACKEND
        )
    } else {
        "not downloaded (comes with the first imported model)".to_string()
    };
    out.push_str(&format!("runtime: {runtime}\n"));
    let models = genui_local::store::list(data_dir);
    if models.is_empty() {
        out.push_str("models: none imported (`arcd genui import`)");
    }
    for m in models {
        out.push_str(&format!("model: {} · {} · {} bytes\n", m.id, m.name, m.bytes));
    }
    out.trim_end().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    const GOOD: &str = "<a2ui>\nroot = Text(text=\"Hello\")\n</a2ui>";
    const BETTER: &str = "<a2ui>\nroot = Text(text=\"Hello there\")\n</a2ui>";
    const BAD: &str = "<a2ui>\nroot = Sparkle(text=\"hi\")\n</a2ui>";

    fn availability(installed: &[&str], runtime: bool, claude: bool) -> Availability {
        Availability {
            claude_signed_in: claude,
            installed: installed.iter().map(|s| s.to_string()).collect(),
            local_runtime: runtime,
            ram_mb: Some(65536),
        }
    }

    fn genui(a: Availability, ask: Ask, local: LocalAsk) -> Genui {
        let settings = GenuiSettings {
            genui_model: Some("local".into()),
            genui_fallback: None,
        };
        Genui::new(settings, Arc::new(move || a.clone()), ask, local)
    }

    /// A local answer as the tool returns it (normalised, checked, tagged).
    fn local_out(answer: &str) -> String {
        format!(
            "<a2ui>\n{}\n</a2ui>",
            check(&genui_local::flavour::normalize(answer)).unwrap()
        )
    }

    fn text(result: &Value) -> &str {
        result["content"][0]["text"].as_str().unwrap()
    }

    fn never_local() -> LocalAsk {
        Arc::new(|_: &str, _: &Value, _: Pass<'_>| -> Result<String, String> { panic!("no local call expected") })
    }

    /// An ARC whose genui.json was never written goes on drawing: the 4B
    /// with our adapter, then Haiku. Switched off by hand stays off.
    #[test]
    fn the_first_start_converts_what_the_arc_drew_with() {
        for (tag, file, want) in [
            (
                "never",
                None,
                json!({
                    "interface": { "kind": "local", "id": "qwen3.5-4b" },
                    "fallback": { "kind": "account", "agent": "claude", "model": "haiku" },
                }),
            ),
            ("off", Some(r#"{"genuiModel":"off","genuiFallback":null}"#), json!({ "interface": { "kind": "off" } })),
        ] {
            let dir = std::env::temp_dir().join(format!("arc-genui-convert-{tag}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            if let Some(file) = file {
                std::fs::write(settings_path(&dir), file).unwrap();
            }
            convert(&dir, &dir.join("agent.json")).unwrap();
            assert_eq!(serde_json::to_value(coding::model_jobs::load(&dir)).unwrap(), want, "{tag}");
            let _ = std::fs::remove_dir_all(&dir);
        }
    }

    #[test]
    fn the_default_is_the_best_local_model_then_haiku() {
        let dir = std::env::temp_dir().join(format!("arc-genui-settings-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let s = load_settings(&dir);
        assert_eq!(model::model_value(&s), format!("local:{}", model::local_default()));
        assert_eq!(model::local_default(), "r9-4b");
        assert_eq!(model::fallback_value(&s), "haiku");
        // Off stays off; nonsense is dropped (= off), never an error.
        save_settings(
            &dir,
            &GenuiSettings {
                genui_model: Some("off".into()),
                genui_fallback: None,
            },
        )
        .unwrap();
        assert_eq!(load_settings(&dir).genui_model, None);
        save_settings(
            &dir,
            &GenuiSettings {
                genui_model: Some("opus".into()),
                genui_fallback: Some("off".into()),
            },
        )
        .unwrap();
        let s = load_settings(&dir);
        assert_eq!(
            (model::model_value(&s), model::fallback_value(&s)),
            ("opus".into(), "off".into())
        );
        // A retired `sonnet` (a pick or a file from before) reads as Opus.
        save_settings(
            &dir,
            &GenuiSettings {
                genui_model: Some("sonnet".into()),
                genui_fallback: Some("sonnet".into()),
            },
        )
        .unwrap();
        let s = load_settings(&dir);
        assert_eq!(
            (model::model_value(&s), model::fallback_value(&s)),
            ("opus".into(), "opus".into())
        );
        std::fs::write(settings_path(&dir), r#"{"genuiModel":"sonnet","genuiFallback":"haiku"}"#).unwrap();
        assert_eq!(model::model_value(&load_settings(&dir)), "opus");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn no_local_model_falls_back_to_the_hosted_one() {
        let seen = Arc::new(Mutex::new(Vec::new()));
        let log = seen.clone();
        let ask: Ask = Arc::new(move |alias: &str, prompt: &str| {
            log.lock().unwrap().push((alias.to_string(), prompt.to_string()));
            Ok(GOOD.to_string())
        });
        let g = genui(availability(&[], false, true), ask, never_local());
        let e = g.effective();
        assert_eq!(e.chain, ["haiku"]);
        assert_eq!(e.skipped[0].reason, "notDownloaded");
        let result = g.call(&json!({"request": "A greeting", "data": {"name": "Ada"}}));
        assert_eq!(result["isError"], false);
        assert_eq!(text(&result), "<a2ui>\nroot = Text(text=\"Hello\")\n</a2ui>");
        let seen = seen.lock().unwrap();
        assert_eq!(seen[0].0, "haiku");
        assert!(
            seen[0].1.starts_with("A greeting\n\nThe data it shows (JSON):\n"),
            "{}",
            seen[0].1
        );
    }

    #[test]
    fn the_local_model_drafts_and_its_critique_replaces_a_valid_draft() {
        let passes = Arc::new(Mutex::new(Vec::new()));
        let log = passes.clone();
        let local: LocalAsk = Arc::new(move |id: &str, _: &Value, pass: Pass<'_>| {
            log.lock().unwrap().push(format!("{id}:{pass:?}"));
            Ok(match pass {
                Pass::Draft { .. } => GOOD.to_string(),
                Pass::Critique { .. } => format!("<critique>\n- Greet warmly.\n</critique>\n{BETTER}"),
            })
        });
        let ask: Ask = Arc::new(|_: &str, _: &str| -> Result<String, String> { panic!("no hosted call expected") });
        let g = genui(availability(&["r9-4b"], true, true), ask, local);
        assert_eq!(g.effective().chain, ["local:r9-4b", "haiku"]);
        let result = g.call(&json!({"request": "A greeting"}));
        assert_eq!(text(&result), local_out(BETTER));
        assert_ne!(local_out(BETTER), local_out(GOOD));
        let passes = passes.lock().unwrap();
        assert_eq!(passes.len(), 2);
        assert!(passes[0].starts_with("r9-4b:Draft { attempt: 0 }"));
        assert!(passes[1].starts_with("r9-4b:Critique"));
    }

    #[test]
    fn a_bad_critique_keeps_the_draft_and_a_failing_local_model_hands_over() {
        let local: LocalAsk = Arc::new(|_: &str, _: &Value, pass: Pass<'_>| {
            Ok(match pass {
                Pass::Draft { .. } => GOOD.to_string(),
                Pass::Critique { .. } => format!("<critique>\n- x\n</critique>\n{BAD}"),
            })
        });
        let ask: Ask = Arc::new(|_: &str, _: &str| -> Result<String, String> { panic!("no hosted call expected") });
        let g = genui(availability(&["r9-4b"], true, false), ask, local);
        assert_eq!(text(&g.call(&json!({"request": "x"}))), local_out(GOOD));

        // A local model that never passes the checks: retried, then haiku.
        let drafts = Arc::new(AtomicUsize::new(0));
        let n = drafts.clone();
        let local: LocalAsk = Arc::new(move |_: &str, _: &Value, _: Pass<'_>| {
            n.fetch_add(1, Ordering::SeqCst);
            Ok(BAD.to_string())
        });
        let ask: Ask = Arc::new(|_: &str, _: &str| Ok(GOOD.to_string()));
        let g = genui(availability(&["r9-4b"], true, true), ask, local);
        assert_eq!(text(&g.call(&json!({"request": "x"}))), GOOD);
        assert_eq!(drafts.load(Ordering::SeqCst), 1 + tool_u64("retries", 2) as usize);
    }

    #[test]
    fn nothing_usable_answers_why() {
        let ask: Ask = Arc::new(|_: &str, _: &str| -> Result<String, String> { panic!("not signed in") });
        let g = genui(availability(&["r9-4b"], false, false), ask, never_local());
        let result = g.call(&json!({"request": "x"}));
        assert_eq!(result["isError"], true);
        assert_eq!(
            text(&result),
            "genUI model unavailable: r9-4b: no local runtime on this device yet; Claude Haiku: no signed-in Claude login on this device"
        );
        let result = g.call(&json!({}));
        assert!(text(&result).contains("needs a request"), "{result}");
    }

    #[test]
    fn a_hosted_answer_that_fails_the_checks_is_retried_with_the_message() {
        let n = Arc::new(AtomicUsize::new(0));
        let prompts = Arc::new(Mutex::new(Vec::new()));
        let (count, log) = (n.clone(), prompts.clone());
        let ask: Ask = Arc::new(move |_: &str, prompt: &str| {
            log.lock().unwrap().push(prompt.to_string());
            Ok(if count.fetch_add(1, Ordering::SeqCst) == 0 {
                BAD
            } else {
                GOOD
            }
            .to_string())
        });
        let g = genui(availability(&[], false, true), ask, never_local());
        assert_eq!(text(&g.call(&json!({"request": "x"}))), GOOD);
        let prompts = prompts.lock().unwrap();
        assert!(
            prompts[1].contains("Your last answer failed the checks"),
            "{}",
            prompts[1]
        );
    }

    #[test]
    fn the_tool_is_the_contracts() {
        let spec = tool_spec();
        assert_eq!(spec["name"], "generate_ui");
        assert_eq!(spec["inputSchema"]["required"], json!(["request"]));
        let args = hosted_args("SYS", "haiku");
        assert_eq!(&args[..3], ["-p", "--model", "haiku"]);
        assert!(args.contains(&"--strict-mcp-config".to_string()));
    }

    #[test]
    fn the_cli_imports_lists_and_removes_a_private_model() {
        let dir = std::env::temp_dir().join(format!("arc-genui-cli-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let use_off = |d: &Path| cli(d, &["use".into(), "off".into()]).unwrap();
        use_off(&dir);
        assert!(status(&dir).starts_with("genUI model: Off"), "{}", status(&dir));
        assert!(cli(&dir, &["use".into(), "gpt".into()]).is_err());
        let not_gguf = dir.join("x.bin");
        std::fs::write(&not_gguf, b"nope").unwrap();
        let import = |f: &Path| {
            genui_local::store::import(
                &dir,
                f,
                &genui_local::store::ImportSpec {
                    id: "r9-4b".into(),
                    name: "Express 4B".into(),
                    ..Default::default()
                },
                |_| {},
            )
        };
        assert!(import(&not_gguf).is_err());
        let gguf = dir.join("m.gguf");
        std::fs::write(&gguf, b"GGUFweights").unwrap();
        import(&gguf).unwrap();
        assert!(status(&dir).contains("model: r9-4b · Express 4B"), "{}", status(&dir));
        assert_eq!(
            cli(&dir, &["remove".into(), "r9-4b".into()]).unwrap(),
            "Removed Express 4B (r9-4b)."
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
