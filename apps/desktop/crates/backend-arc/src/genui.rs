//! #ARC-27, #AOS-4: `generate_ui` on arcd. The agent of a voice turn gets
//! Exponential's genUI tool (genui-model.json `tool`) beside the ARC's own
//! tools ([`crate::tools`]). It is `coding`'s tool ([`coding::genui_tool`]:
//! the walk, the prompts, the checks) on this computer's setting
//! (`models.json`, [`coding::model_jobs`]): the Interface job, then the
//! Emergency fallback. Here is only what the ARC decides itself: which
//! claude login a call spends ([`Claude`]), and `arcd genui`.
//!
//! The setting is read on every call: a pick made in the app or on the
//! phone counts from the next one.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use coding::genui_tool::{self as tool, Ask, LocalAsk};
use coding::model_jobs;
use coding::search_translate::Translator;
use domain::genui_model::{self as model, GenuiSettings};
use domain::model_jobs::{self as jobs, AgentLogin, Availability, ModelChain, ModelJob, ModelJobs, ModelPick, ModelRun};
use eagent::accounts::profiles;
use eagent::agent::CodingAgent;
use serde_json::{json, Value};

use crate::accounts::{self, Choice};

/// Where arcd kept its own setting before #AOS-4; read once, never written.
pub const OLD_FILE: &str = "genui.json";

/// How long a claude login check is trusted.
const LOGIN_TTL: Duration = Duration::from_secs(300);

/// How long a model may take for one screen. Somebody stands in front of the
/// ARC, and the agent's own CLI gives the tool up after about 90 s: then it
/// never hears why. Haiku takes a few seconds.
const CALL: Duration = Duration::from_secs(45);

/// The computer's setting as it is now.
pub type Setting = Arc<dyn Fn() -> ModelJobs + Send + Sync>;
/// What the computer can draw with now, of what the setting names.
pub type Probe = Arc<dyn Fn(&ModelJobs) -> Availability + Send + Sync>;

pub fn tool_name() -> &'static str {
    tool::tool_name()
}

/// The `tools/list` entry, off the contract.
pub fn tool_spec() -> Value {
    let mut spec = tool::tools().remove(0);
    spec["title"] = "Generate a UI".into();
    spec
}

// --- the setting before #AOS-4 ---------------------------------------------

/// `genui.json`, clamped. A file never written = what this ARC draws with:
/// `local` where our adapter is, the default account model where it isn't.
fn old_settings(data_dir: &Path) -> GenuiSettings {
    let file = data_dir.join(OLD_FILE);
    let bare = !file.exists() && genui_local::weights::list(data_dir).is_empty();
    let stored = std::fs::read_to_string(&file)
        .ok()
        .and_then(|text| serde_json::from_str::<GenuiSettings>(&text).ok())
        .unwrap_or_else(|| GenuiSettings {
            genui_model: Some(if bare { model::fallback_default() } else { "local" }.into()),
            genui_fallback: None,
        });
    // A retired pick (`sonnet`) reads as its successor before the clamp.
    model::clamp(&GenuiSettings {
        genui_model: coding::settings::fold_retired_genui(stored.genui_model),
        genui_fallback: coding::settings::fold_retired_genui(stored.genui_fallback),
    })
}

/// Hand what this ARC drew with to the computer's setting, once. The desktop
/// app's own choice goes first.
fn convert(data_dir: &Path) -> std::io::Result<()> {
    model_jobs::convert_settings(data_dir)?;
    let settings = old_settings(data_dir);
    let old = jobs::Legacy {
        genui_model: Some(model::model_value(&settings)),
        genui_fallback: Some(model::fallback_value(&settings)),
        computer_use_model: None,
    };
    model_jobs::convert(data_dir, model_jobs::Source::Genui, &old)
}

// --- the tool ------------------------------------------------------------

/// arcd's `generate_ui`: the setting, how to probe, how to call.
pub struct Genui {
    setting: Setting,
    probe: Probe,
    ask: Ask,
    local: LocalAsk,
}

impl std::fmt::Debug for Genui {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Genui({:?})", (self.setting)().interface)
    }
}

impl Genui {
    pub fn new(setting: Setting, probe: Probe, ask: Ask, local: LocalAsk) -> Self {
        Genui {
            setting,
            probe,
            ask,
            local,
        }
    }

    /// The real one: the models under `data_dir` and the machine's claude,
    /// on the login of the agent picked in `choice` (#EXP-2806) unless the
    /// setting names another.
    pub fn for_machine(data_dir: &Path, choice: Option<PathBuf>) -> Genui {
        let claude = Arc::new(Claude {
            choice,
            checked: Mutex::default(),
        });
        let dir = data_dir.to_path_buf();
        let setting: Setting = Arc::new(move || model_jobs::load(&dir));
        let (dir, asked) = (data_dir.to_path_buf(), claude.clone());
        let probe: Probe = Arc::new(move |jobs| tool::availability(asked.logins(jobs), &dir));
        let ask: Ask = Arc::new(move |email: Option<&str>, model: &str, prompt: &str| claude.ask(email, model, prompt));
        Genui::new(setting, probe, ask, tool::local_ask(data_dir))
    }

    /// [`Self::for_machine`] for a worker: also converts the old setting and
    /// fetches the pinned runtime now (in the background) when a model is
    /// there, not at the first call.
    pub fn start(data_dir: &Path, choice: PathBuf) -> Arc<Genui> {
        if let Err(err) = convert(data_dir) {
            log::warn!("genui: converting {OLD_FILE}: {err}");
        }
        if !genui_local::store::list(data_dir).is_empty() {
            genui_local::local::ensure_runtime_async(data_dir, false);
        }
        let genui = Arc::new(Self::for_machine(data_dir, Some(choice)));
        log::info!("genui: {genui:?}");
        genui
    }

    /// The Interface job isn't Off.
    pub fn on(&self) -> bool {
        (self.setting)().pick(ModelJob::Interface) != ModelPick::Off
    }

    /// The chain a call walks now.
    pub fn chain(&self) -> ModelChain {
        let setting = (self.setting)();
        if setting.pick(ModelJob::Interface) == ModelPick::Off {
            return ModelChain::default();
        }
        jobs::chain(&setting, ModelJob::Interface, &(self.probe)(&setting))
    }

    fn draw(&self, arguments: &Value) -> Result<(String, ModelRun), String> {
        tool::draw(&self.chain(), self.ask.as_ref(), self.local.as_ref(), arguments)
    }

    /// One `tools/call` as an MCP result.
    pub fn call(&self, arguments: &Value) -> Value {
        let started = Instant::now();
        match self.draw(arguments) {
            Ok((block, by)) => {
                log::info!("genui: {} answered in {} ms", by.label(), started.elapsed().as_millis());
                json!({ "content": [{ "type": "text", "text": block }], "isError": false })
            }
            Err(message) => {
                log::warn!("genui: {message}");
                json!({ "content": [{ "type": "text", "text": message }], "isError": true })
            }
        }
    }
}

// --- the machine's claude --------------------------------------------------

/// The logins a call can spend: the one the setting names, else the
/// backend's pick ([`crate::accounts::Choice`]), which moves on to the next
/// healthy one as a voice turn does.
struct Claude {
    choice: Option<PathBuf>,
    /// Per email: when it was last checked, and whether it can be used.
    checked: Mutex<HashMap<Option<String>, (Instant, bool)>>,
}

impl Claude {
    /// The login for `email`; `None` = no such login here.
    fn choice(&self, email: Option<&str>, model: Option<&str>) -> Option<Choice> {
        let account = match email {
            Some(email) => {
                let store = accounts::machine_store()?;
                let known = |id: &str| profiles::known_email(store.dir(), CodingAgent::Claude, id);
                let mut all = profiles::list(store.dir(), CodingAgent::Claude).into_iter();
                Some(all.find(|p| domain::agent_accounts::same_email(known(&p.id).as_deref(), Some(email)))?.id)
            }
            None => self
                .choice
                .as_deref()
                .map(|file| Choice::load(file, CodingAgent::Claude))
                .filter(|picked| picked.agent == CodingAgent::Claude)
                .and_then(|picked| picked.account),
        };
        Some(Choice {
            agent: CodingAgent::Claude,
            account,
            model: model.map(str::to_string),
        })
    }

    /// Whether `email`'s login can be used (checked at most every
    /// [`LOGIN_TTL`]).
    fn usable(&self, email: Option<&str>) -> bool {
        let key = email.map(|email| email.trim().to_lowercase());
        let mut checked = self.checked.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((_, ok)) = checked.get(&key).filter(|(at, _)| at.elapsed() < LOGIN_TTL) {
            return *ok;
        }
        let ok = self.choice(email, None).is_some_and(|choice| {
            let (ready, used) = crate::agent::ready(&choice, accounts::machine_store().as_ref());
            // A named login is that one or none.
            ready == Some(true) && (email.is_none() || used == choice.account)
        });
        checked.insert(key, (Instant::now(), ok));
        ok
    }

    /// The logins `jobs` can draw with.
    fn logins(&self, jobs: &ModelJobs) -> Vec<AgentLogin> {
        let mut out: Vec<AgentLogin> = Vec::new();
        for job in [ModelJob::Interface, ModelJob::Fallback] {
            if let ModelPick::Account { agent, email, .. } = jobs.pick(job) {
                if agent == CodingAgent::Claude.id() && !out.iter().any(|login| login.email == email) {
                    let signed_in = self.usable(email.as_deref());
                    out.push(AgentLogin { agent, email, signed_in });
                }
            }
        }
        out
    }

    fn ask(&self, email: Option<&str>, model: &str, prompt: &str) -> Result<String, String> {
        let gone = || model::copy("errors.reasons.noLogin").to_string();
        let choice = self.choice(email, Some(model)).ok_or_else(gone)?;
        let store = accounts::machine_store();
        let local = accounts::local(CodingAgent::Claude, None, store.as_ref());
        let login = accounts::pick(&local, &choice).ok_or_else(gone)?;
        if email.is_some() && login.account != choice.account {
            return Err("that account is signed out or out of quota".into());
        }
        let runner = Translator {
            program: local.program().to_string(),
            login: login
                .account
                .and_then(|id| local.store()?.launch_env(CodingAgent::Claude, &id))
                .unwrap_or_default(),
            // As the agent itself is found: a service's own PATH may lack it.
            path_env: Some(eagent::spawn::login_path()),
            scratch: std::env::temp_dir().join(format!("arcd-genui-{}", std::process::id())),
        };
        tool::ask_claude(&runner, model, prompt, CALL)
    }
}

// --- `arcd genui` ----------------------------------------------------------

/// The one ARC backend's pick, for a call by hand.
fn choice_file(data_dir: &Path) -> Option<PathBuf> {
    let entry = crate::voice_cli::backend_of(data_dir, None).ok()?;
    let store = crate::store::Store::of(data_dir, entry.config_str("device")?);
    Some(store.file(accounts::FILE))
}

pub const USAGE: &str = "  arcd genui                        the Interface and fallback models, the imported ones
  arcd genui import <file.gguf> --id <id> --name <name>
                                    import a private genUI model (stays on this machine)
  arcd genui import <file.gguf> --id <id> --adapter
                                    import our adapter for an imported model
  arcd genui remove <id>            remove an imported model and its adapter
  arcd genui use <model> [--fallback <model>]
                                    a model: qwen3.5-4b, qwen3.5-2b, fable, opus, haiku or off
  arcd genui generate <request> [--data <json>] [--current <block>]";

/// What `arcd genui use` takes.
const MODELS: &str = "qwen3.5-4b, qwen3.5-2b, fable, opus, haiku or off";

fn pick_of(name: &str) -> Result<ModelPick, String> {
    let picks = [
        json!({ "kind": name }),
        json!({ "kind": "local", "id": name }),
        json!({ "kind": "account", "agent": "claude", "model": name }),
    ];
    picks
        .iter()
        .find_map(|pick| jobs::clamp(&json!({ "interface": pick })).interface)
        .ok_or_else(|| format!("`{name}` is not one of {MODELS}"))
}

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
    // Before the service first ran: show and change what it would start on.
    if let Some(Err(err)) = choice_file(data_dir).map(|_| convert(data_dir)) {
        log::warn!("genui: converting {OLD_FILE}: {err}");
    }
    match args.first().map(String::as_str) {
        None | Some("status") => Ok(status(data_dir)),
        Some("import") => {
            let id = take(&mut rest, "--id")?.ok_or("name the model's id (--id), e.g. qwen3.5-4b")?;
            if let Some(at) = rest.iter().position(|arg| arg == "--adapter") {
                rest.remove(at);
                no_flags(&rest)?;
                let [file] = rest.as_slice() else {
                    return Err("name one GGUF file".into());
                };
                genui_local::store::import_adapter(data_dir, Path::new(file), &id)?;
                return Ok(format!("Imported the adapter for {id}. It stays on this machine."));
            }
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
            let [name] = rest.as_slice() else {
                return Err(format!("name one model: {MODELS}"));
            };
            let interface = pick_of(name)?;
            let fallback = fallback.as_deref().map(pick_of).transpose()?;
            let set = |job, pick| model_jobs::set(data_dir, job, pick).map_err(|e| e.to_string());
            set(ModelJob::Interface, interface)?;
            if let Some(fallback) = fallback {
                set(ModelJob::Fallback, fallback)?;
            }
            Ok(status(data_dir))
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
            let genui = Genui::for_machine(data_dir, choice_file(data_dir));
            if !genui.on() {
                return Err("Interface is off (`arcd genui use opus`)".into());
            }
            let started = Instant::now();
            let result = genui.draw(&arguments);
            genui_local::server::shutdown();
            let (block, by) = result?;
            eprintln!("answered by {} in {} ms", by.label(), started.elapsed().as_millis());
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
    let setting = model_jobs::load(data_dir);
    let mut out = format!(
        "Interface: {} · Emergency fallback: {}\n",
        setting.pick(ModelJob::Interface).label(),
        setting.pick(ModelJob::Fallback).label()
    );
    let genui = Genui::for_machine(data_dir, choice_file(data_dir));
    if genui.on() {
        let chain = genui.chain();
        let runs: Vec<String> = chain.chain.iter().map(ModelRun::label).collect();
        let runs = if runs.is_empty() { "none".to_string() } else { runs.join(" → ") };
        out.push_str(&format!("chain: {runs}\n"));
        for skipped in &chain.skipped {
            out.push_str(&format!("skipped: {} ({})\n", skipped.label(), skipped.reason.id()));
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
        let adapter = if genui_local::weights::has_adapter(data_dir, &m.id) { " · with adapter" } else { "" };
        out.push_str(&format!("model: {} · {} · {} bytes{adapter}\n", m.id, m.name, m.bytes));
    }
    out.trim_end().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    const GOOD: &str = "<a2ui>\nroot = Text(text=\"Hello\")\n</a2ui>";

    fn setting(value: Value) -> Setting {
        let jobs = jobs::clamp(&value);
        Arc::new(move || jobs.clone())
    }

    fn login(email: Option<&str>) -> AgentLogin {
        AgentLogin { agent: "claude".into(), email: email.map(str::to_string), signed_in: true }
    }

    fn never_local() -> LocalAsk {
        Arc::new(|_, _, _| panic!("no local call expected"))
    }

    /// An ARC whose genui.json was never written goes on drawing: the 4B
    /// then Haiku where our adapter is, Haiku alone where it isn't. Switched
    /// off by hand stays off.
    #[test]
    fn the_first_start_converts_what_the_arc_drew_with() {
        for (tag, file, adapter, want) in [
            (
                "never",
                None,
                false,
                json!({ "interface": { "kind": "account", "agent": "claude", "model": "haiku" } }),
            ),
            (
                "never-adapter",
                None,
                true,
                json!({
                    "interface": { "kind": "local", "id": "qwen3.5-4b" },
                    "fallback": { "kind": "account", "agent": "claude", "model": "haiku" },
                }),
            ),
            ("off", Some(r#"{"genuiModel":"off","genuiFallback":null}"#), true, json!({ "interface": { "kind": "off" } })),
        ] {
            let dir = std::env::temp_dir().join(format!("arc-genui-convert-{tag}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            if let Some(file) = file {
                std::fs::write(dir.join(OLD_FILE), file).unwrap();
            }
            if adapter {
                let model = genui_local::store::model_dir(&dir, "qwen3.5-4b").unwrap();
                std::fs::create_dir_all(&model).unwrap();
                std::fs::write(model.join(genui_local::weights::ADAPTER_FILE), "GGUF").unwrap();
            }
            convert(&dir).unwrap();
            assert_eq!(serde_json::to_value(coding::model_jobs::load(&dir)).unwrap(), want, "{tag}");
            let _ = std::fs::remove_dir_all(&dir);
        }
    }

    #[test]
    fn a_retired_sonnet_converts_as_opus() {
        let dir = std::env::temp_dir().join(format!("arc-genui-sonnet-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(OLD_FILE), r#"{"genuiModel":"sonnet","genuiFallback":"off"}"#).unwrap();
        let old = old_settings(&dir);
        assert_eq!((model::model_value(&old), model::fallback_value(&old)), ("opus".into(), "off".into()));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The named login is asked, then the fallback's; Off and on again count
    /// from the next call, without a restart.
    #[test]
    fn a_call_reads_the_setting_as_it_is_now() {
        let now = Arc::new(Mutex::new(json!({
            "interface": { "kind": "account", "agent": "claude", "email": "sam@example.com", "model": "opus" },
            "fallback": { "kind": "account", "agent": "claude", "model": "haiku" },
        })));
        let read = now.clone();
        let asked = Arc::new(Mutex::new(Vec::new()));
        let log = asked.clone();
        let genui = Genui::new(
            Arc::new(move || jobs::clamp(&read.lock().unwrap())),
            Arc::new(|_| Availability { accounts: vec![login(Some("sam@example.com"))], ..Default::default() }),
            Arc::new(move |email, model, _| {
                log.lock().unwrap().push((email.map(str::to_string), model.to_string()));
                if model == "opus" { Err("no answer within 120 s".into()) } else { Ok(GOOD.into()) }
            }),
            never_local(),
        );
        let result = genui.call(&json!({ "request": "A greeting" }));
        assert_eq!((&result["isError"], result["content"][0]["text"].as_str()), (&json!(false), Some(GOOD)));
        let want = [(Some("sam@example.com".to_string()), "opus".to_string()), (None, "haiku".to_string())];
        assert_eq!(*asked.lock().unwrap(), want);

        *now.lock().unwrap() = json!({ "interface": { "kind": "off" } });
        assert!(!genui.on() && genui.chain() == ModelChain::default());
        *now.lock().unwrap() = json!({ "interface": { "kind": "account", "agent": "claude", "model": "fable" } });
        assert!(genui.on());
        genui.call(&json!({ "request": "Again" }));
        assert_eq!(asked.lock().unwrap().last().unwrap().1, "fable");
    }

    #[test]
    fn nothing_usable_answers_why() {
        let genui = Genui::new(
            setting(json!({ "interface": { "kind": "local", "id": "qwen3.5-4b" }, "fallback": { "kind": "account", "agent": "claude", "model": "haiku" } })),
            Arc::new(|_| Availability::default()),
            Arc::new(|_, _, _| panic!("not signed in")),
            never_local(),
        );
        let result = genui.call(&json!({ "request": "x" }));
        assert_eq!(result["isError"], true);
        assert_eq!(
            result["content"][0]["text"],
            "genUI model unavailable: Qwen3.5 4B: no adapter for it on this device; Claude Haiku: no signed-in Claude login on this device"
        );
    }

    #[test]
    fn the_tool_is_the_contracts() {
        let spec = tool_spec();
        assert_eq!((&spec["name"], &spec["title"]), (&json!("generate_ui"), &json!("Generate a UI")));
        assert_eq!(spec["inputSchema"]["required"], json!(["request"]));
    }

    #[test]
    fn use_takes_each_model_by_name() {
        let kind = |name: &str| serde_json::to_value(pick_of(name).unwrap()).unwrap()["kind"].clone();
        assert_eq!((kind("off"), kind("qwen3.5-2b"), kind("fable")), (json!("off"), json!("local"), json!("account")));
        assert!(pick_of("gpt").is_err() && pick_of("local").is_err() && pick_of("account").is_err());
    }

    #[test]
    fn the_cli_imports_lists_and_removes_a_private_model() {
        let dir = std::env::temp_dir().join(format!("arc-genui-cli-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let use_off = |d: &Path| cli(d, &["use".into(), "off".into()]).unwrap();
        use_off(&dir);
        assert!(status(&dir).starts_with("Interface: Off · Emergency fallback: Qwen3.5 4B"), "{}", status(&dir));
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
