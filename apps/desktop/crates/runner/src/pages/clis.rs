//! #AOS-1: `settings:coding-clis`, the agents on this computer. #AOS-2: ONE
//! document for the Settings page and the setup's Agent step, which shows
//! it: a list (Claude Code, Codex, Dots and Duet coming, Exponential; an ARC
//! under Remote), each row opening its view. A CLI's view is its Section
//! (its logins, the CLI's own linked in place, then model, effort and, for
//! Claude Code, the program path) with its sign-in; Exponential's is a
//! sign-in in the browser that, once someone signed in, asks whether this
//! computer joins (Import) or stays local (Keep local: nothing is written);
//! the ARC's shows the pairing's code (the cli sets [`super::ArcPairing`]).

use std::{
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc, Arc, Mutex, OnceLock,
    },
    time::{Duration, Instant},
};

use api::bus::DocEvent;
use coding::{choices, CodingAgent};
use domain::agent_accounts::{self as accounts, Health};
use runner_core::backends::Kinds;
use serde_json::{json, Value};

use super::{edit_settings, options, picked, ArcStep, Page, PhoneSignIn, Shared};

pub const KEY: &str = "settings:coding-clis";
pub const SURFACE: &str = "settings-agents";

/// How long a CLI's installed check holds (it spawns `--version`).
const CHECK_EVERY: Duration = Duration::from_secs(60);

pub struct Clis {
    dir: PathBuf,
    installed: Arc<Mutex<Installed>>,
    view: View,
    cli: Option<CliSignIn>,
    exp: Arc<Mutex<Exp>>,
    exp_stop: Arc<AtomicBool>,
    arc: Arc<Mutex<ArcState>>,
    /// The current pairing: its generation (a run whose generation is no
    /// longer current writes nothing) and its stop, dropped when it ends.
    arc_gen: Arc<AtomicU64>,
    arc_stop: Arc<Mutex<Option<(u64, mpsc::Sender<()>)>>>,
    /// A failed action's toast (title, detail), raised with the next build.
    failure: Arc<Mutex<Option<(String, String)>>>,
    /// This computer's name, as the join question shows it unmatched.
    computer: OnceLock<String>,
    /// The instance typed on Exponential's view.
    instance: String,
    /// Claude Code's authorization code as typed.
    typed_code: String,
    /// How an ARC pairs here (none: no ARC row).
    pairing: Option<Arc<dyn super::ArcPairing>>,
    kinds: Kinds,
    signing_out: Arc<AtomicBool>,
    /// The phone "Disconnect" was pressed beside, asked once more.
    disconnect: Option<usize>,
    disconnecting: Arc<AtomicBool>,
}

/// What the document shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum View {
    List,
    Agent(CodingAgent),
    Exponential,
    Arc,
    /// Someone signed in to Exponential: does this computer join?
    Join,
}

/// A CLI's sign-in, run on a thread of its own.
struct CliSignIn {
    agent: CodingAgent,
    state: Arc<Mutex<CliState>>,
    stop: Arc<AtomicBool>,
    code: mpsc::Sender<String>,
}

#[derive(Clone, Debug, Default)]
struct CliState {
    installing: bool,
    url: Option<String>,
    code: Option<String>,
    done: Option<Result<(), String>>,
}

/// Exponential's sign-in. Nothing is written before Import: the token and
/// the person's own computers stay in memory.
#[derive(Default)]
enum Exp {
    #[default]
    Idle,
    Starting,
    Waiting { url: String, code: String },
    Found { instance: String, token: String, user: api::login::AuthUser, mine: Result<Vec<api::devices::MyDevice>, String> },
}

/// An ARC's pairing.
#[derive(Default)]
enum ArcState {
    #[default]
    Idle,
    Starting,
    Code(String),
    Scanned(String),
    Compare { code: String, answer: Option<Box<dyn FnOnce(bool) + Send>> },
}

/// How long a sign-in may wait for the browser.
const SIGN_IN_FOR: Duration = Duration::from_secs(15 * 60);

/// The CLIs' installed checks: the last result and when it was taken
/// (`None` = due), and whether a check runs now.
#[derive(Default)]
struct Installed {
    known: Option<Vec<bool>>,
    at: Option<Instant>,
    checking: bool,
}

impl Clis {
    pub fn new(dir: &Path) -> Clis {
        let instance = api::login::default_instance();
        Clis {
            dir: dir.to_path_buf(),
            installed: Arc::default(),
            view: View::List,
            cli: None,
            exp: Arc::default(),
            exp_stop: Arc::new(AtomicBool::new(false)),
            arc: Arc::default(),
            arc_gen: Arc::default(),
            arc_stop: Arc::default(),
            failure: Arc::default(),
            computer: OnceLock::new(),
            instance,
            typed_code: String::new(),
            pairing: super::arc_pairing(),
            kinds: Kinds::default(),
            signing_out: Arc::default(),
            disconnect: None,
            disconnecting: Arc::default(),
        }
    }

    /// The host's backend kinds: a sign-in registers its backend.
    pub fn with_kinds(mut self, kinds: Kinds) -> Clis {
        self.kinds = kinds;
        self
    }

    /// Its ARC pairing given (a demo, a test).
    pub fn with_pairing(mut self, pairing: Arc<dyn super::ArcPairing>) -> Clis {
        self.pairing = Some(pairing);
        self
    }

    /// Its CLIs' installed checks given (a demo, a test): never spawned.
    pub fn with_installed(self, installed: Vec<bool>) -> Clis {
        *self.installed.lock().expect("installed") = Installed { known: Some(installed), at: Some(Instant::now() + Duration::from_secs(365 * 24 * 3600)), checking: false };
        self
    }

    /// The last checks; a due one runs on a thread of its own (it spawns
    /// each CLI's `--version`), never on the host loop that builds the
    /// page: its result lands with the next refresh. Before the first, a
    /// CLI counts as installed ("Not signed in").
    fn installed(&mut self) -> Vec<bool> {
        let Ok(mut state) = self.installed.lock() else { return vec![true; CodingAgent::ALL.len()] };
        let due = state.at.is_none_or(|at| at.elapsed() >= CHECK_EVERY);
        if due && !state.checking {
            state.checking = true;
            let (dir, shared) = (self.dir.clone(), Arc::clone(&self.installed));
            let spawned = std::thread::Builder::new().name("pages-cli-check".into()).spawn(move || {
                let path_env = eagent::spawn::login_path();
                let settings = coding::Settings::load(&coding::Settings::default_path(&dir));
                let installed: Vec<bool> = CodingAgent::ALL
                    .into_iter()
                    .map(|agent| eagent::detect::check_tool(eagent::detect::Tool::for_agent(agent), &settings.resolved_path_for(agent), &path_env).ok)
                    .collect();
                if let Ok(mut state) = shared.lock() {
                    *state = Installed { known: Some(installed), at: Some(Instant::now()), checking: false };
                }
            });
            if spawned.is_err() {
                state.checking = false;
            }
        }
        state.known.clone().unwrap_or_else(|| vec![true; CodingAgent::ALL.len()])
    }
}

/// The wire key of an agent's data (`/claude`, `/codex`).
fn slot(agent: CodingAgent) -> &'static str {
    agent.id()
}

/// Its logins as the Section's rows bind them.
fn logins(dir: &Path, agent: CodingAgent) -> Vec<Value> {
    let store = coding::agent_profiles::store(dir);
    store
        .usage(agent)
        .into_iter()
        .map(|login| {
            let health = Health::parse(login.health.as_str());
            let status = accounts::status(health, false);
            let linked = coding::agent_profiles::is_linked(dir, agent, &login.profile_id);
            let label = Some(login.name.trim()).filter(|name| !name.is_empty()).map(str::to_string).unwrap_or_else(|| agent.label().to_string());
            // The address it signed in as (the join question matches on it).
            let email = eagent::accounts::profiles::known_email(store.dir(), agent, &login.profile_id).or_else(|| label.contains('@').then(|| label.clone()));
            json!({
                "key": login.profile_id,
                "label": label,
                "email": email,
                "status": status.map(|status| status.text()).unwrap_or_default(),
                "linked": linked,
            })
        })
        .collect()
}

impl Page for Clis {
    fn surface(&self) -> &'static str {
        SURFACE
    }

    fn build(&mut self, _shared: &Shared) -> (Value, Value) {
        // The phone signed this computer in while a browser did, too: the
        // first one counts.
        if !matches!(*self.exp.lock().expect("exp"), Exp::Idle) && self.account().is_some() {
            self.stop_exponential();
        }
        // A finished Exponential sign-in asks the join question.
        if self.view == View::Exponential && matches!(*self.exp.lock().expect("exp"), Exp::Found { .. }) {
            self.view = View::Join;
        }
        let settings = coding::Settings::load(&coding::Settings::default_path(&self.dir));
        let installed = self.installed();
        let mut data = serde_json::Map::new();
        let mut found = Vec::new();
        for (agent, installed) in CodingAgent::ALL.into_iter().zip(installed) {
            let logins = logins(&self.dir, agent);
            let (model, effort) = match agent {
                CodingAgent::Claude => (&settings.claude_model, &settings.claude_effort),
                CodingAgent::Codex => (&settings.codex_model, &settings.codex_effort),
            };
            // What the Section says when it has no login row to show.
            let empty = match installed {
                false => "Not installed",
                true => "Not signed in",
            };
            found.push((agent, installed, logins.clone()));
            data.insert(
                slot(agent).into(),
                json!({
                    "logins": logins,
                    "hasLogins": !logins.is_empty(),
                    "empty": empty,
                    "noLogins": logins.is_empty(),
                    "model": model,
                    "effort": effort,
                    "models": options(choices::model_choices_for(agent)),
                    "efforts": options(choices::effort_choices_for(agent)),
                    "path": settings.claude_path,
                    "pathPlaceholder": coding::settings::DEFAULT_CLAUDE_PATH,
                }),
            );
        }
        data.insert("instance".into(), json!(self.instance));
        data.insert("typedCode".into(), json!(self.typed_code));
        let body = match self.view {
            View::List => self.list(&found),
            View::Agent(agent) => self.agent_view(agent),
            View::Exponential => self.exponential_view(),
            View::Arc => self.arc_view(),
            View::Join => self.join_view(&found),
        };
        let root = json!({"id": "agents", "component": "Box", "style": {"display": "flex", "flexDirection": "column", "gap": 16, "width": "100%", "minWidth": 0}, "children": body});
        (root, Value::Object(data))
    }

    fn toast(&mut self) -> Option<(String, String)> {
        self.failure.lock().ok()?.take()
    }

    fn event(&mut self, event: DocEvent, _shared: &Shared) -> Result<(), String> {
        if let DocEvent::Input { name, value, commit, .. } = &event {
            let text = value.as_str().unwrap_or_default();
            match name.as_str() {
                "instance" => self.instance = text.trim().to_string(),
                "claudeCode" => self.typed_code = text.trim().to_string(),
                "cliPath" if *commit => {
                    let path = Some(text.trim()).filter(|path| !path.is_empty()).unwrap_or(coding::settings::DEFAULT_CLAUDE_PATH).to_string();
                    if let Ok(mut state) = self.installed.lock() {
                        state.at = None;
                    }
                    return edit_settings(&self.dir, |settings| settings.claude_path = path);
                }
                _ => {}
            }
            return Ok(());
        }
        let DocEvent::Action { name, context, .. } = &event else { return Ok(()) };
        match name.as_str() {
            "open" => {
                self.view = match context.get("view").and_then(Value::as_str).unwrap_or_default() {
                    "claude" => View::Agent(CodingAgent::Claude),
                    "codex" => View::Agent(CodingAgent::Codex),
                    "exponential" => View::Exponential,
                    "arc" if self.pairing.is_some() => View::Arc,
                    _ => View::List,
                };
                Ok(())
            }
            "back" => {
                self.stop_sign_ins();
                self.disconnect = None;
                self.view = View::List;
                Ok(())
            }
            "signIn" => {
                if let View::Agent(agent) = self.view {
                    self.start_cli(agent);
                }
                Ok(())
            }
            "enterCode" => {
                if let Some(cli) = &self.cli {
                    if !self.typed_code.is_empty() {
                        let _ = cli.code.send(std::mem::take(&mut self.typed_code));
                    }
                }
                Ok(())
            }
            "signInHere" => {
                self.view = View::Exponential;
                self.start_exponential();
                Ok(())
            }
            "connect" => {
                self.start_exponential();
                Ok(())
            }
            "keepLocal" => {
                self.end_found();
                self.view = View::List;
                Ok(())
            }
            "signOut" => {
                self.sign_out();
                Ok(())
            }
            "disconnect" => {
                self.disconnect = context.get("phone").and_then(Value::as_u64).map(|phone| phone as usize);
                Ok(())
            }
            "keepPhone" => {
                self.disconnect = None;
                Ok(())
            }
            "disconnectPhone" => {
                self.disconnect_phone(context.get("signOut").and_then(Value::as_bool).unwrap_or(false));
                Ok(())
            }
            "import" => self.import(),
            "pair" => {
                self.start_arc();
                Ok(())
            }
            "compare" => {
                let same = context.get("same").and_then(Value::as_bool).unwrap_or(false);
                if let ArcState::Compare { answer, .. } = &mut *self.arc.lock().expect("arc") {
                    if let Some(answer) = answer.take() {
                        answer(same);
                    }
                }
                Ok(())
            }
            "pick" => self.pick(&event),
            _ => Ok(()),
        }
    }
}

impl Clis {
    fn pick(&self, event: &DocEvent) -> Result<(), String> {
        let Some(("pick", context, value)) = picked(event) else { return Ok(()) };
        let Some(value) = value.as_str().map(str::to_string) else { return Ok(()) };
        let field = context.get("field").and_then(Value::as_str).unwrap_or_default().to_string();
        let allowed = |agent: CodingAgent, list: fn(CodingAgent) -> &'static [(&'static str, &'static str)]| list(agent).iter().any(|(_, choice)| *choice == value);
        let ok = match field.as_str() {
            "claudeModel" => allowed(CodingAgent::Claude, choices::model_choices_for),
            "claudeEffort" => allowed(CodingAgent::Claude, choices::effort_choices_for),
            "codexModel" => allowed(CodingAgent::Codex, choices::model_choices_for),
            "codexEffort" => allowed(CodingAgent::Codex, choices::effort_choices_for),
            _ => false,
        };
        if !ok {
            return Ok(());
        }
        edit_settings(&self.dir, |settings| match field.as_str() {
            "claudeModel" => settings.claude_model = value,
            "claudeEffort" => settings.claude_effort = value,
            "codexModel" => settings.codex_model = value,
            _ => settings.codex_effort = value,
        })
    }

    /// Leaving a view stops what it started (an Exponential sign-in that
    /// found someone keeps it until Import or Keep local).
    fn stop_sign_ins(&mut self) {
        if let Some(cli) = self.cli.take() {
            cli.stop.store(true, Ordering::SeqCst);
        }
        self.stop_browser();
        self.stop_arc();
    }

    /// The browser sign-in running ends (one that found someone stays).
    fn stop_browser(&mut self) {
        let mut exp = self.exp.lock().expect("exp");
        self.exp_stop.store(true, Ordering::SeqCst);
        if matches!(*exp, Exp::Starting | Exp::Waiting { .. }) {
            *exp = Exp::Idle;
        }
    }

    /// Somebody is signed in here: no browser sign-in goes on.
    fn stop_exponential(&mut self) {
        self.stop_browser();
        self.end_found();
        if self.view == View::Join {
            self.view = View::Exponential;
        }
    }

    /// Signs this computer out of Exponential, off the host loop.
    fn sign_out(&mut self) {
        let Some(account) = self.account() else { return };
        if self.signing_out.swap(true, Ordering::SeqCst) {
            return;
        }
        let (dir, failure, running) = (self.dir.clone(), Arc::clone(&self.failure), Arc::clone(&self.signing_out));
        let spawned = std::thread::Builder::new().name("pages-exp-sign-out".into()).spawn(move || {
            let failed = sign_out(&dir, &account.id);
            if failed.is_some() {
                *failure.lock().expect("failure") = failed;
            }
            running.store(false, Ordering::SeqCst);
        });
        if spawned.is_err() {
            self.signing_out.store(false, Ordering::SeqCst);
        }
    }

    /// Ends the pairing, off the host loop; `leave` = the account goes too.
    fn disconnect_phone(&mut self, leave: bool) {
        let Some(pairing) = self.pairing.clone().filter(|_| self.disconnect.take().is_some()) else { return };
        if self.disconnecting.swap(true, Ordering::SeqCst) {
            return;
        }
        let account = self.account().filter(|_| leave);
        let (dir, failure, running) = (self.dir.clone(), Arc::clone(&self.failure), Arc::clone(&self.disconnecting));
        let spawned = std::thread::Builder::new().name("pages-arc-disconnect".into()).spawn(move || {
            let mut failed = pairing.disconnect(&dir).err().map(|err| ("Couldn't disconnect the phone".to_string(), err));
            // After the pairing: no phone can sign it in again. Also when that
            // failed: it was asked for.
            if let Some(account) = account {
                failed = failed.or(sign_out(&dir, &account.id));
            }
            if failed.is_some() {
                *failure.lock().expect("failure") = failed;
            }
            running.store(false, Ordering::SeqCst);
        });
        if spawned.is_err() {
            self.disconnecting.store(false, Ordering::SeqCst);
        }
    }

    /// Who may use this computer, each with its way out: the phones, then
    /// the Exponential account that is signed in here.
    fn connected(&self) -> Vec<Value> {
        let phones = self.pairing.as_ref().map(|pairing| pairing.phones(&self.dir)).unwrap_or_default();
        let leaving = self.disconnecting.load(Ordering::SeqCst);
        let account = self.account();
        let mut rows = Vec::new();
        for (n, name) in phones.iter().enumerate() {
            rows.push(way_out(&format!("arc_phone_{n}"), name, "Phone", "smartphone", "Disconnect", leaving, json!({"event": {"name": "disconnect", "context": {"phone": n}}})));
            if self.disconnect == Some(n) {
                let line = if phones.len() > 1 { "Your other phones and your ARC lose this computer too." } else { "Your ARC no longer gets answers from this computer." };
                let mut ask = vec![text("arc_disconnect_title", &format!("Disconnect {name}?"), "label"), text("arc_disconnect_line", line, "muted")];
                // The account doesn't go with the phone: said, and offered.
                let mut choices = vec![("arc_disconnect_yes", "Disconnect", false)];
                if let Some(account) = &account {
                    ask.push(text("arc_disconnect_account", &format!("Exponential stays signed in as {}.", account.email), "muted"));
                    choices = vec![("arc_disconnect_out", "Disconnect and sign out", true), ("arc_disconnect_yes", "Disconnect only", false)];
                    if !self.pairing.as_ref().is_some_and(|pairing| pairing.scan_account(&self.dir, &account.id)) {
                        choices.reverse();
                    }
                }
                let mut buttons: Vec<Value> = choices
                    .into_iter()
                    .enumerate()
                    .map(|(at, (id, label, leave))| button(id, label, if at == 0 { "default" } else { "secondary" }, json!({"event": {"name": "disconnectPhone", "context": {"signOut": leave}}})))
                    .collect();
                buttons.push(button("arc_disconnect_no", "Cancel", "ghost", json!({"event": {"name": "keepPhone"}})));
                ask.push(json!({"id": "arc_disconnect_choice", "component": "Box", "style": {"display": "flex", "flexWrap": "wrap", "gap": 8}, "children": buttons}));
                rows.push(json!({"id": "arc_disconnect", "component": "Box", "style": {"display": "flex", "flexDirection": "column", "gap": 8}, "children": ask}));
            }
        }
        // Also once no phone is connected any more.
        if let Some(account) = account {
            let leaving = self.signing_out.load(Ordering::SeqCst);
            rows.push(way_out("arc_account", "Exponential", &account.email, "brand-exponential", "Sign out", leaving, json!({"event": {"name": "signOut"}})));
        }
        rows
    }

    /// Whether to show "Confirm on your phone".
    fn on_the_phone(&self) -> bool {
        self.account().is_none() && self.pairing.as_ref().is_some_and(|pairing| pairing.phone_sign_in(&self.dir) == PhoneSignIn::Confirm)
    }

    /// The pairing running ends (its writes after this are dropped).
    fn stop_arc(&mut self) {
        let mut arc = self.arc.lock().expect("arc");
        self.arc_gen.fetch_add(1, Ordering::SeqCst);
        if let Some((_, stop)) = self.arc_stop.lock().expect("arc stop").take() {
            let _ = stop.send(());
        }
        *arc = ArcState::Idle;
    }

    /// The Exponential account this computer is signed in to, if any.
    fn account(&self) -> Option<api::accounts::Account> {
        api::accounts::AuthStore::load(self.dir.clone()).signed_in_accounts().into_iter().find(|account| !account.is_local())
    }

    fn list(&self, found: &[(CodingAgent, bool, Vec<Value>)]) -> Vec<Value> {
        let mut rows = Vec::new();
        for (agent, installed, logins) in found {
            let value = match (logins.first(), installed) {
                (Some(login), _) if login["linked"] == true && logins.len() == 1 => "Found on this computer".to_string(),
                (Some(login), _) => login["label"].as_str().unwrap_or_default().to_string(),
                (None, false) => "Install".to_string(),
                (None, true) => "Sign in".to_string(),
            };
            rows.push(list_row(slot(*agent), agent.label(), Lead::Icon(agent_icon(*agent)), &value, true));
        }
        // #AOS-6 connects Dots; Duet has no bridge yet.
        rows.push(list_row("dots", "Dots", DOTS, "Coming soon", false));
        rows.push(list_row("duet", "Duet", DUET, "Coming soon", false));
        let exponential = self.account().map(|account| account.email).unwrap_or_else(|| match self.on_the_phone() {
            true => "Confirm on your phone".to_string(),
            false => "Sign in".to_string(),
        });
        rows.push(list_row("exponential", "Exponential", Lead::Icon("brand-exponential"), &exponential, true));
        let mut children = vec![json!({"id": "agents_list", "component": "Box", "style": {"display": "flex", "flexDirection": "column", "gap": 8}, "children": rows})];
        if let Some(pairing) = &self.pairing {
            let value = pairing.paired(&self.dir).unwrap_or_else(|| "Pair".to_string());
            children.push(json!({"id": "remote", "component": "Box", "style": {"display": "flex", "flexDirection": "column", "gap": 8}, "children": [
                {"id": "remote_title", "component": "Text", "props": {"text": "Remote", "variant": "label"}},
                list_row("arc", "ARC", ARC, &value, true),
            ]}));
        }
        children
    }

    fn agent_view(&mut self, agent: CodingAgent) -> Vec<Value> {
        let mut children = vec![back()];
        children.push(section(agent));
        let state = self.cli.as_ref().filter(|cli| cli.agent == agent).map(|cli| cli.state.lock().expect("cli").clone());
        let mut sign_in = Vec::new();
        match state {
            Some(CliState { done: Some(Ok(())), .. }) => {
                self.cli = None;
                sign_in.push(button("sign_in", "Sign in again", "secondary", json!({"event": {"name": "signIn"}})));
            }
            Some(CliState { done: Some(Err(_)), .. }) => {
                // Its toast is raised; the sign-in starts over.
                self.cli = None;
                sign_in.push(button("sign_in", "Try again", "default", json!({"event": {"name": "signIn"}})));
            }
            Some(CliState { installing: true, url: None, .. }) => sign_in.push(text("sign_in_wait", &format!("Installing {}…", agent.label()), "muted")),
            Some(CliState { url: None, .. }) => sign_in.push(text("sign_in_wait", "Starting the sign-in…", "muted")),
            Some(CliState { url: Some(url), code, .. }) => {
                if let Some(code) = code {
                    sign_in.push(text("device_code_label", "Device code", "label"));
                    sign_in.push(text("device_code", &code, "title"));
                }
                sign_in.push(json!({"id": "open_browser", "component": "Button", "props": {"label": "Open browser", "href": url}}));
                if agent == CodingAgent::Claude {
                    sign_in.push(json!({"id": "claude_code", "component": "Input",
                        "props": {"variant": "row", "label": "Code", "name": "claudeCode", "value": {"@path": "/typedCode"}, "placeholder": "Paste the code from the browser"}}));
                    sign_in.push(button("enter_code", "Continue", "secondary", json!({"event": {"name": "enterCode"}})));
                }
            }
            None => {
                let label = if logins(&self.dir, agent).is_empty() { "Sign in" } else { "Add login" };
                sign_in.push(button("sign_in", label, "default", json!({"event": {"name": "signIn"}})));
            }
        }
        children.push(json!({"id": "sign_in_box", "component": "Box", "style": {"display": "flex", "flexDirection": "column", "gap": 8, "alignItems": "flex-start"}, "children": sign_in}));
        children
    }

    fn exponential_view(&self) -> Vec<Value> {
        let mut children = vec![back(), json!({"id": "exp_title", "component": "Text", "props": {"text": "Exponential", "variant": "title"}})];
        if let Some(account) = self.account() {
            children.push(json!({"id": "exp_account", "component": "Row", "props": {"title": account.email, "meta": account.instance_url, "icon": "brand-exponential", "surface": "card"}}));
            let leaving = self.signing_out.load(Ordering::SeqCst);
            children.push(json!({"id": "exp_sign_out_box", "component": "Box", "children": [
                {"id": "exp_sign_out", "component": "Button", "props": {"label": "Sign out", "variant": "secondary", "disabled": leaving, "loading": leaving},
                    "on": {"press": {"event": {"name": "signOut"}}}},
            ]}));
            return children;
        }
        let idle = matches!(*self.exp.lock().expect("exp"), Exp::Idle);
        if idle && self.on_the_phone() {
            children.extend(confirm_on_phone(json!({"event": {"name": "connect"}})));
            return children;
        }
        match &*self.exp.lock().expect("exp") {
            Exp::Idle | Exp::Found { .. } => {
                children.push(json!({"id": "exp_instance", "component": "Input", "props": {"variant": "row", "label": "Instance", "name": "instance", "value": {"@path": "/instance"}}}));
                children.push(button("exp_connect", "Continue in browser", "default", json!({"event": {"name": "connect"}})));
            }
            Exp::Starting => children.push(text("exp_wait", "Starting the sign-in…", "muted")),
            Exp::Waiting { url, code } => {
                children.push(text("exp_code_label", "Code", "label"));
                children.push(text("exp_code", code, "title"));
                children.push(json!({"id": "exp_open", "component": "Button", "props": {"label": "Open browser", "href": url}}));
            }
        }
        children
    }

    fn arc_view(&self) -> Vec<Value> {
        let paired = self.pairing.as_ref().is_some_and(|pairing| pairing.paired(&self.dir).is_some());
        let title = if paired { "ARC" } else { "Pair an ARC" };
        let mut children = vec![back(), json!({"id": "arc_title", "component": "Text", "props": {"text": title, "variant": "title"}})];
        let state = self.arc.lock().expect("arc");
        let connected = if matches!(*state, ArcState::Idle) { self.connected() } else { Vec::new() };
        if !connected.is_empty() {
            children.push(json!({"id": "arc_connected", "component": "Box", "style": {"display": "flex", "flexDirection": "column", "gap": 8}, "children": connected}));
        }
        match &*state {
            ArcState::Idle if self.on_the_phone() => {
                // The browser sign-in is on Exponential's view.
                children.extend(confirm_on_phone(json!({"event": {"name": "signInHere"}})));
            }
            ArcState::Idle => {
                let label = if paired { "Pair another" } else { "Pair" };
                children.push(button("arc_pair", label, "default", json!({"event": {"name": "pair"}})));
            }
            ArcState::Starting => children.push(text("arc_wait", "Starting…", "muted")),
            ArcState::Code(link) => {
                children.push(json!({"id": "arc_qr", "component": "QrCode", "props": {"value": link, "size": 200}}));
            }
            ArcState::Scanned(phone) => children.push(text("arc_scanned", &format!("{phone} scanned the code…"), "muted")),
            ArcState::Compare { code, .. } => {
                children.push(text("arc_compare_hint", "Does your ARC show this code?", "body"));
                children.push(text("arc_compare_code", code, "title"));
                children.push(json!({"id": "arc_compare", "component": "Box", "style": {"display": "flex", "gap": 8}, "children": [
                    button("arc_same", "Same code", "default", json!({"event": {"name": "compare", "context": {"same": true}}})),
                    button("arc_other", "Different", "secondary", json!({"event": {"name": "compare", "context": {"same": false}}})),
                ]}));
            }
        }
        children
    }

    /// The join question: what is new on this computer, what Exponential
    /// already knows of it (its key, its logins' addresses).
    fn join_view(&self, found: &[(CodingAgent, bool, Vec<Value>)]) -> Vec<Value> {
        let exp = self.exp.lock().expect("exp");
        let Exp::Found { mine, .. } = &*exp else { return vec![back()] };
        let mine = mine.as_ref().map(Vec::as_slice).unwrap_or_default();
        // The key the daemon proves (a backend dir's older one first), read
        // only: Keep local writes nothing.
        let key = api::device_identity::machine_public_key(&self.dir, &runner_core::backends::machine_dir(&self.dir));
        let (mut new, mut matched) = (Vec::new(), Vec::new());
        match mine.iter().find(|device| key.is_some() && device.public_key.as_deref().is_some_and(|k| Some(k.to_ascii_lowercase()) == key)) {
            Some(device) => matched.push(join_row("computer", "This computer", "monitor", &device.label, true)),
            None => new.push(join_row("computer", "This computer", "monitor", self.computer.get_or_init(api::users::hostname), false)),
        }
        for (agent, _, logins) in found {
            for (i, login) in logins.iter().enumerate() {
                let label = login["label"].as_str().unwrap_or_default();
                let known = login["email"].as_str().is_some_and(|email| mine.iter().any(|device| known_email(&device.agent_accounts, *agent, email)));
                let row = join_row(&format!("{}_{i}", slot(*agent)), agent.label(), agent_icon(*agent), label, known);
                if known { matched.push(row) } else { new.push(row) }
            }
        }
        let count = new.len();
        let mut children = vec![json!({"id": "join_title", "component": "Text", "props": {"text": "Import into Exponential?", "variant": "title"}})];
        if !new.is_empty() {
            children.push(group("join_new", "New on this computer", new));
        }
        if !matched.is_empty() {
            children.push(group("join_matched", "Already in Exponential", matched));
        }
        let import = if count > 0 { format!("Import {count}") } else { "Import".to_string() };
        children.push(json!({"id": "join_actions", "component": "Box", "style": {"display": "flex", "gap": 8, "justifyContent": "flex-end"}, "children": [
            button("keep_local", "Keep local", "ghost", json!({"event": {"name": "keepLocal"}})),
            button("import", &import, "default", json!({"event": {"name": "import"}})),
        ]}));
        children
    }

    fn start_cli(&mut self, agent: CodingAgent) {
        if let Some(cli) = self.cli.take() {
            cli.stop.store(true, Ordering::SeqCst);
        }
        let state = Arc::new(Mutex::new(CliState::default()));
        let stop = Arc::new(AtomicBool::new(false));
        let (code, codes) = mpsc::channel();
        let (dir, shared, stopped, failure) = (self.dir.clone(), Arc::clone(&state), Arc::clone(&stop), Arc::clone(&self.failure));
        let spawned = std::thread::Builder::new().name("pages-cli-sign-in".into()).spawn(move || {
            let result = sign_in_cli(&dir, agent, &shared, &stopped, &codes);
            if stopped.load(Ordering::SeqCst) {
                return;
            }
            if let Err(err) = &result {
                *failure.lock().expect("failure") = Some((format!("Couldn't sign in to {}", agent.label()), err.clone()));
            }
            shared.lock().expect("cli").done = Some(result);
        });
        if spawned.is_err() {
            *self.failure.lock().expect("failure") = Some((format!("Couldn't sign in to {}", agent.label()), "Couldn't start the sign-in.".into()));
            state.lock().expect("cli").done = Some(Err(String::new()));
        }
        if let Ok(mut installed) = self.installed.lock() {
            installed.at = None;
        }
        self.cli = Some(CliSignIn { agent, state, stop, code });
    }

    fn start_exponential(&mut self) {
        self.exp_stop.store(true, Ordering::SeqCst);
        let stop = Arc::new(AtomicBool::new(false));
        self.exp_stop = Arc::clone(&stop);
        *self.exp.lock().expect("exp") = Exp::Starting;
        let instance = api::login::normalize_instance_url(if self.instance.is_empty() { api::login::DEFAULT_INSTANCE } else { &self.instance });
        let (exp, failure) = (Arc::clone(&self.exp), Arc::clone(&self.failure));
        let _ = std::thread::Builder::new().name("pages-exp-sign-in".into()).spawn(move || {
            let found = sign_in_exponential(&instance, &exp, &stop).map(|(token, user)| {
                // The person's computers, fetched before the state is locked:
                // every build takes that lock.
                let provider = { let token = token.clone(); Arc::new(move || Some(token.clone())) };
                let trpc = api::trpc::TrpcClient::new(&instance, provider);
                let mine = api::devices::mine(&trpc).map_err(|err| err.to_string());
                Exp::Found { instance: instance.clone(), token, user, mine }
            });
            // Checked under the lock: a stopped run writes nothing.
            let mut shown = exp.lock().expect("exp");
            if stop.load(Ordering::SeqCst) {
                if let Ok(Exp::Found { instance, token, .. }) = found {
                    drop(shown);
                    let _ = api::login::AuthClient::new().sign_out(&instance, &token);
                }
                return;
            }
            *shown = match found {
                Ok(found) => found,
                Err(err) => {
                    *failure.lock().expect("failure") = Some(("Couldn't sign in to Exponential".into(), err));
                    Exp::Idle
                }
            };
        });
    }

    /// Whoever the browser found doesn't join: that session ends.
    fn end_found(&mut self) {
        if let Exp::Found { instance, token, .. } = std::mem::take(&mut *self.exp.lock().expect("exp")) {
            let _ = std::thread::Builder::new().name("pages-exp-sign-out".into()).spawn(move || {
                let _ = api::login::AuthClient::new().sign_out(&instance, &token);
            });
        }
    }

    /// Import: this computer signs in to the account; the daemon then adopts
    /// it and registers the computer with its logins (every login: #AOS-2
    /// mirrors them all) and its ARC.
    /// Off the host loop (the personal key asks the server); a sign-in that
    /// fails signs the browser's session out and says so.
    fn import(&mut self) -> Result<(), String> {
        let Exp::Found { instance, token, user, .. } = std::mem::take(&mut *self.exp.lock().expect("exp")) else { return Ok(()) };
        self.view = View::List;
        let (dir, failure, kinds) = (self.dir.clone(), Arc::clone(&self.failure), self.kinds.clone());
        std::thread::Builder::new()
            .name("pages-exp-import".into())
            .spawn(move || {
                use api::accounts::{AuthStore, First};
                match AuthStore::sign_in_first(&dir, &instance, &token, &user, &|| false) {
                    // The phone was first: its account stays.
                    Ok(First::Taken | First::Stopped) => {
                        let _ = api::login::AuthClient::new().sign_out(&instance, &token);
                    }
                    Ok(First::SignedIn(auth, account)) => {
                        let trpc = api::trpc::TrpcClient::new(&instance, auth.token_provider(&account.id));
                        if let Err(err) = api::users::ensure_personal_key(&trpc, auth.token_store(), &account.id) {
                            log::warn!("pages: the personal key waits: {err}");
                        }
                        // Beside an ARC the host doesn't look for it itself.
                        if let Err(err) = crate::machine::adopt_sign_in(&dir, &kinds) {
                            *failure.lock().expect("failure") = Some(("Couldn't import this computer".into(), err));
                        }
                    }
                    Err(err) => {
                        let _ = api::login::AuthClient::new().sign_out(&instance, &token);
                        *failure.lock().expect("failure") = Some(("Couldn't import this computer".into(), err.to_string()));
                    }
                }
            })
            .map(drop)
            .map_err(|err| format!("Couldn't import this computer: {err}"))
    }

    fn start_arc(&mut self) {
        let Some(pairing) = self.pairing.clone() else { return };
        self.stop_arc();
        let (stop, stopped) = mpsc::channel();
        let run = {
            let mut arc = self.arc.lock().expect("arc");
            *arc = ArcState::Starting;
            let run = self.arc_gen.load(Ordering::SeqCst);
            *self.arc_stop.lock().expect("arc stop") = Some((run, stop));
            run
        };
        let (dir, arc, generation, stops, failure) = (self.dir.clone(), Arc::clone(&self.arc), Arc::clone(&self.arc_gen), Arc::clone(&self.arc_stop), Arc::clone(&self.failure));
        let _ = std::thread::Builder::new().name("pages-arc-pair".into()).spawn(move || {
            // Only the current run writes (checked under the state's lock).
            let write = |state: ArcState| {
                let mut shown = arc.lock().expect("arc");
                let current = generation.load(Ordering::SeqCst) == run;
                if current {
                    *shown = state;
                }
                current
            };
            let mut on_step = |step: ArcStep| {
                write(match step {
                    ArcStep::Code(link) => ArcState::Code(link),
                    ArcStep::Scanned(phone) => ArcState::Scanned(phone),
                    ArcStep::Compare { code, answer } => ArcState::Compare { code, answer: Some(answer) },
                });
            };
            let result = pairing.pair(&dir, stopped, &mut on_step);
            if write(ArcState::Idle) {
                // Ended: its stop goes, so the pairing's waiter ends too.
                let mut stops = stops.lock().expect("arc stop");
                if stops.as_ref().is_some_and(|(at, _)| *at == run) {
                    *stops = None;
                }
                if let Err(err) = result {
                    *failure.lock().expect("failure") = Some(("Couldn't pair the ARC".into(), err));
                }
            }
        });
    }
}

/// A CLI's sign-in with its program installed first when it is missing:
/// the link (and Codex's device code) shows on the page, Claude Code's
/// authorization code comes back through `codes`. It lands in this
/// computer's logins.
fn sign_in_cli(dir: &Path, agent: CodingAgent, state: &Mutex<CliState>, stop: &AtomicBool, codes: &mpsc::Receiver<String>) -> Result<(), String> {
    let settings = coding::Settings::load(&coding::Settings::default_path(dir));
    coding::managed_codex::ensure_for(&settings, dir, agent)?;
    let path = eagent::spawn::login_path();
    let mut program = settings.resolved_path_for(agent);
    if !eagent::detect::check_tool(eagent::detect::Tool::for_agent(agent), &program, &path).ok {
        state.lock().expect("cli").installing = true;
        eagent::install::install(agent, &path)?;
        program = eagent::install::resolve_program(agent, &path);
    }
    let (staging, env) = coding::agent_login::begin_login(dir, agent)?;
    let signed_in = (|| {
        // The browser is the person's: the page shows the link.
        let mut command = eagent::login::login_command(agent, program, true);
        command.env.push(env);
        let mut login = eagent::login::LocalLogin::spawn(agent, &command, &path).map_err(|err| err.to_string())?;
        let started = Instant::now();
        loop {
            if let Some(progress) = login.poll() {
                let mut shown = state.lock().expect("cli");
                match progress.phase {
                    eagent::login::LoginPhase::Url => {
                        shown.url = progress.url;
                        shown.code = progress.code;
                    }
                    eagent::login::LoginPhase::Failed => return Err(progress.message.unwrap_or_else(|| "The sign-in failed.".into())),
                }
            }
            if let Ok(code) = codes.try_recv() {
                login.enter_code(&code).map_err(|err| err.to_string())?;
            }
            if let Some(done) = login.try_wait().map_err(|err| err.to_string())? {
                return done.then_some(()).ok_or_else(|| "The sign-in ended without an account.".to_string());
            }
            if stop.load(Ordering::SeqCst) {
                return Err("stopped".to_string());
            }
            if started.elapsed() > SIGN_IN_FOR {
                return Err("The sign-in timed out.".to_string());
            }
            std::thread::sleep(Duration::from_millis(200));
        }
    })();
    match signed_in {
        Ok(()) => coding::agent_login::commit_login(&settings, dir, agent, &staging, None).map(drop),
        Err(err) => {
            coding::agent_login::abandon_login(agent, &staging);
            Err(err)
        }
    }
}

/// The phone signs this computer in; `here` = the browser sign-in instead.
fn confirm_on_phone(here: Value) -> Vec<Value> {
    vec![
        json!({"id": "phone_confirm", "component": "Box", "style": {"display": "flex", "alignItems": "center", "gap": 8}, "children": [
            {"id": "phone_wait", "component": "Spinner", "props": {"size": "sm"}},
            text("phone_title", "Confirm on your phone", "body"),
        ]}),
        json!({"id": "phone_here_box", "component": "Box", "children": [button("phone_here", "Sign in here instead", "secondary", here)]}),
    ]
}

/// Exponential's sign-in in the browser (the device code flow): the token
/// and who it is, written nowhere.
fn sign_in_exponential(instance: &str, exp: &Mutex<Exp>, stop: &AtomicBool) -> Result<(String, api::login::AuthUser), String> {
    let client = api::login::AuthClient::new();
    let grant = client.request_device_code(instance).map_err(|err| format!("Couldn't start the sign-in: {err}"))?;
    let url = grant.verification_uri_complete.clone().unwrap_or_else(|| grant.verification_uri.clone());
    {
        let mut shown = exp.lock().expect("exp");
        if stop.load(Ordering::SeqCst) {
            return Err("stopped".into());
        }
        *shown = Exp::Waiting { url, code: grant.user_code.clone() };
    }
    use api::login::DeviceSignInError as Why;
    let token = client.wait_for_device(instance, &grant, &|| stop.load(Ordering::SeqCst)).map_err(|why| match why {
        Why::Expired => "The sign-in page expired.",
        Why::Denied => "Declined in the browser.",
        _ => "The server refused the sign-in.",
    })?;
    let user = client.fetch_session(instance, &token).map_err(|err| err.to_string())?.ok_or("The sign-in did not resolve to an account.")?;
    Ok((token, user))
}

/// Whether a computer's `agentAccounts` knows `email` for `agent`.
fn known_email(accounts: &serde_json::Map<String, Value>, agent: CodingAgent, email: &str) -> bool {
    let Some(entry) = accounts.get(slot(agent)) else { return false };
    let profiles = entry["profiles"].as_array().into_iter().flatten().map(|profile| &profile["email"]);
    std::iter::once(&entry["email"]).chain(profiles).filter_map(Value::as_str).any(|known| accounts::same_email(Some(known), Some(email)))
}

fn agent_icon(agent: CodingAgent) -> &'static str {
    match agent {
        CodingAgent::Claude => "brand-claude",
        CodingAgent::Codex => "brand-codex",
    }
}

/// What a row of the list leads with: a glyph of the registry, or a picture
/// (`assets/arcos-icons`, sources beside them): icons.json holds one-colour
/// glyphs only.
#[derive(Clone, Copy)]
enum Lead {
    Icon(&'static str),
    Picture { mime: &'static str, bytes: &'static [u8], round: bool },
}

const DOTS: Lead = Lead::Picture { mime: "image/png", bytes: include_bytes!("../../../../assets/arcos-icons/dots.png"), round: false };
/// A square, opaque file: its corners are rounded here.
const DUET: Lead = Lead::Picture { mime: "image/png", bytes: include_bytes!("../../../../assets/arcos-icons/duet.png"), round: true };
const ARC: Lead = Lead::Picture { mime: "image/svg+xml", bytes: include_bytes!("../../../../assets/arcos-icons/arc-face.svg"), round: false };

/// The side of a row's lead, the same for glyphs and pictures so the titles
/// line up. 24 = the ARC face's own grid, one point per pixel of it.
const LEAD: u32 = 24;

fn lead(id: &str, lead: Lead) -> Value {
    let child = match lead {
        Lead::Icon(name) => json!({"id": format!("lead_{id}"), "component": "Icon", "props": {"name": name, "size": "sm"}}),
        Lead::Picture { mime, bytes, round } => {
            use base64::Engine as _;
            let src = format!("data:{mime};base64,{}", base64::engine::general_purpose::STANDARD.encode(bytes));
            let mut props = json!({"src": src, "alt": "", "fit": "contain", "width": LEAD, "height": LEAD, "loading": "eager"});
            if round {
                props["style"] = json!({"borderRadius": 6});
            }
            json!({"id": format!("lead_{id}"), "component": "Image", "props": props})
        }
    };
    json!({"id": format!("lead_box_{id}"), "component": "Box",
        "style": {"display": "flex", "alignItems": "center", "justifyContent": "center", "width": LEAD, "height": LEAD, "flexShrink": 0}, "children": [child]})
}

/// A row of the list; a row that is not `open` is greyed and does nothing.
fn list_row(id: &str, title: &str, icon: Lead, value: &str, open: bool) -> Value {
    let row = json!({"id": format!("row_{id}"), "component": "Row",
        "props": {"title": title, "value": value, "surface": "card", "chevron": if open { "right" } else { "none" }, "pressable": open},
        "slots": {"leading": lead(id, icon)},
        "on": if open { json!({"press": {"event": {"name": "open", "context": {"view": id}}}}) } else { json!({}) }});
    if open {
        row
    } else {
        json!({"id": format!("dim_{id}"), "component": "Box", "style": {"display": "flex", "flexDirection": "column", "width": "100%", "opacity": 0.5}, "children": [row]})
    }
}

/// A row of the join question: `matched` = Exponential knows it already.
fn join_row(id: &str, title: &str, icon: &str, meta: &str, matched: bool) -> Value {
    let mut props = json!({"title": title, "icon": icon, "meta": meta, "surface": "card"});
    if matched {
        props["value"] = json!("Matched");
    }
    json!({"id": format!("join_{id}"), "component": "Row", "props": props})
}

fn group(id: &str, title: &str, rows: Vec<Value>) -> Value {
    let mut children = vec![json!({"id": format!("{id}_title"), "component": "Text", "props": {"text": title, "variant": "label"}})];
    children.extend(rows);
    json!({"id": id, "component": "Box", "style": {"display": "flex", "flexDirection": "column", "gap": 8}, "children": children})
}

/// Signs `account` out; the toast when something of it stays.
fn sign_out(dir: &Path, account: &str) -> Option<(String, String)> {
    match crate::machine::sign_out(dir, account) {
        Ok(true) => None,
        Ok(false) => Some((api::users::KEY_LEFT.0.into(), api::users::KEY_LEFT.1.into())),
        Err(err) => Some(("Couldn't sign out".into(), err)),
    }
}

/// A row for whoever may use this computer, with the button that ends it.
fn way_out(id: &str, title: &str, detail: &str, icon: &str, label: &str, leaving: bool, press: Value) -> Value {
    json!({"id": id, "component": "Row", "props": {"title": title, "subtitle": detail, "icon": icon, "surface": "card"}, "slots": {"trailing":
        {"id": format!("{id}_out"), "component": "Button", "props": {"label": label, "variant": "secondary", "size": "sm", "disabled": leaving, "loading": leaving}, "on": {"press": press}}}})
}

fn back() -> Value {
    json!({"id": "back_box", "component": "Box", "children": [button("back", "Back", "ghost", json!({"event": {"name": "back"}}))]})
}

fn button(id: &str, label: &str, variant: &str, press: Value) -> Value {
    json!({"id": id, "component": "Button", "props": {"label": label, "variant": variant}, "on": {"press": press}})
}

fn text(id: &str, text: &str, variant: &str) -> Value {
    json!({"id": id, "component": "Text", "props": {"text": text, "variant": variant}})
}

/// One connection's Section.
fn section(agent: CodingAgent) -> Value {
    let id = slot(agent);
    let at = |path: &str| json!({"@path": format!("/{id}/{path}")});
    let field = |what: &str| format!("{id}{what}");
    let select = |what: &str, label: &str, value: &str, list: &str| {
        json!({"id": format!("{id}_{what}"), "component": "Select",
            "props": {"label": label, "name": format!("{id}_{what}"), "triggerVariant": "row", "value": at(value), "options": at(list)},
            "on": {"change": {"event": {"name": "pick", "context": {"field": field(&format!("{}{}", what[..1].to_uppercase(), &what[1..]))}}}}})
    };
    let effort_label = match agent {
        CodingAgent::Claude => "Effort",
        CodingAgent::Codex => "Reasoning",
    };
    let mut children = vec![
        json!({"id": format!("{id}_empty"), "component": "Row", "visible": at("noLogins"), "props": {"title": at("empty"), "density": "compact"}}),
        json!({"id": format!("{id}_logins"), "component": "List", "visible": at("hasLogins"), "props": {"gap": "none"},
            "template": {"component": format!("{id}_login"), "path": format!("/{id}/logins"), "key": "key"},
            "children": [{"id": format!("{id}_login"), "component": "Row",
                "props": {"title": {"@path": "label"}, "meta": {"@path": "status"}, "icon": "user", "density": "compact"}}]}),
        select("model", "Model", "model", "models"),
        select("effort", effort_label, "effort", "efforts"),
    ];
    if agent == CodingAgent::Claude {
        children.push(json!({"id": "cli_path", "component": "Input",
            "props": {"variant": "row", "label": "CLI path", "name": "cliPath", "value": at("path"), "placeholder": at("pathPlaceholder")}}));
    }
    let icon = match agent {
        CodingAgent::Claude => "brand-claude",
        CodingAgent::Codex => "brand-codex",
    };
    json!({"id": format!("{id}_section"), "component": "Section", "props": {"title": agent.label(), "icon": icon}, "children": children})
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp() -> PathBuf {
        let dir = std::env::temp_dir().join(format!("runner-pages-clis-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn press(page: &mut Clis, name: &str, context: Value) {
        let event = DocEvent::Action { name: name.into(), event: "press".into(), component_id: String::new(), context, payload: None };
        page.event(event, &Shared::default()).unwrap();
    }

    fn ids(node: &Value, out: &mut Vec<String>) {
        if let Some(id) = node["id"].as_str() {
            out.push(id.to_string());
        }
        for child in node["children"].as_array().into_iter().flatten() {
            ids(child, out);
        }
    }

    /// The list: the CLIs, Dots and Duet coming (greyed, no press),
    /// Exponential, and the ARC under Remote when it can pair here; a row
    /// opens its view, Back the list again.
    #[test]
    fn the_list_opens_each_connection() {
        let dir = temp();
        eagent::accounts::profiles::set_test_cli_homes(Some(&dir.join("cli")));
        let store = coding::agent_profiles::store(&dir);
        eagent::accounts::profiles::link_found(store.dir(), CodingAgent::Claude, Some("me@x.at"), "now").unwrap().unwrap();
        let mut page = Clis::new(&dir).with_installed(vec![true, false]);
        let (root, data) = page.build(&Shared::default());
        let mut found = Vec::new();
        ids(&root, &mut found);
        for id in ["row_claude", "row_codex", "row_dots", "row_duet", "row_exponential"] {
            assert!(found.contains(&id.to_string()), "{id}: {found:?}");
        }
        assert!(!found.contains(&"row_arc".to_string()), "no ARC row without its pairing");
        let text = root.to_string();
        assert!(text.contains(r#""value":"Found on this computer""#), "{text}");
        assert!(text.contains(r#""value":"Install""#), "Codex is not installed");
        assert_eq!(data["claude"]["logins"][0]["label"], "me@x.at");
        press(&mut page, "open", json!({"view": "claude"}));
        let (root, _) = page.build(&Shared::default());
        let mut found = Vec::new();
        ids(&root, &mut found);
        assert!(found.contains(&"claude_section".to_string()) && found.contains(&"sign_in".to_string()), "{found:?}");
        press(&mut page, "open", json!({"view": "dots"}));
        assert_eq!(page.view, View::List, "Dots opens nothing yet");
        press(&mut page, "open", json!({"view": "codex"}));
        press(&mut page, "back", json!({}));
        assert_eq!(page.view, View::List);
        eagent::accounts::profiles::set_test_cli_homes(None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A login Exponential knows already (its address on one of the
    /// person's computers, any case) is matched; another is new.
    #[test]
    fn a_known_address_is_matched() {
        let accounts = json!({"claude": {"signedIn": true, "profiles": [{"id": "a", "email": "Me@X.at"}]}, "codex": {"email": "dev@x.at"}});
        let accounts = accounts.as_object().unwrap();
        assert!(known_email(accounts, CodingAgent::Claude, "me@x.at"));
        assert!(known_email(accounts, CodingAgent::Codex, "dev@x.at"));
        assert!(!known_email(accounts, CodingAgent::Codex, "me@x.at"));
        assert!(!known_email(&serde_json::Map::new(), CodingAgent::Claude, "me@x.at"));
    }

    /// Someone signed in: the join question; Keep local writes nothing.
    #[test]
    fn keep_local_writes_nothing() {
        let dir = temp();
        let mut page = Clis::new(&dir).with_installed(vec![true, true]);
        page.view = View::Exponential;
        let user: api::login::AuthUser = serde_json::from_value(json!({"id": "u1", "email": "me@x.at"})).unwrap();
        *page.exp.lock().unwrap() = Exp::Found { instance: "http://127.0.0.1:9".into(), token: "t".into(), user, mine: Ok(Vec::new()) };
        let (root, _) = page.build(&Shared::default());
        assert_eq!(page.view, View::Join);
        let text = root.to_string();
        assert!(text.contains("Import into Exponential?") && text.contains("Keep local"), "{text}");
        // Exponential knows no computer of this key: it is new here.
        assert!(text.contains("join_new") && text.contains("join_computer") && !text.contains("join_matched"), "{text}");
        press(&mut page, "keepLocal", json!({}));
        assert_eq!(page.view, View::List);
        assert!(api::accounts::AuthStore::load(dir.clone()).signed_in_accounts().is_empty());
        assert!(!dir.join("cli-device-key").exists(), "no key minted");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The phone signs this computer in while the flag says so.
    struct Phone(Arc<AtomicBool>);

    impl crate::pages::ArcPairing for Phone {
        fn paired(&self, _dir: &Path) -> Option<String> {
            Some("ARC".into())
        }

        fn pair(&self, _dir: &Path, _stop: mpsc::Receiver<()>, _on_step: &mut dyn FnMut(ArcStep)) -> Result<String, String> {
            Err("paired".into())
        }

        fn phone_sign_in(&self, _dir: &Path) -> PhoneSignIn {
            if self.0.load(Ordering::SeqCst) { PhoneSignIn::Confirm } else { PhoneSignIn::None }
        }
    }

    fn shown(page: &mut Clis) -> String {
        page.build(&Shared::default()).0.to_string()
    }

    /// While the phone signs this computer in, every view says so and offers
    /// the browser; when it ends, the page is back at its choices by itself.
    #[test]
    fn the_phone_confirms_or_the_browser_does() {
        let dir = temp();
        let asks = Arc::new(AtomicBool::new(true));
        let mut page = Clis::new(&dir).with_installed(vec![true, true]).with_pairing(Arc::new(Phone(Arc::clone(&asks))));
        assert!(shown(&mut page).contains("Confirm on your phone"));
        for (view, choice) in [("arc", "arc_pair"), ("exponential", "exp_connect")] {
            press(&mut page, "open", json!({"view": view}));
            let text = shown(&mut page);
            assert!(text.contains("Confirm on your phone") && text.contains("Sign in here instead") && !text.contains(choice), "{view}: {text}");
            asks.store(false, Ordering::SeqCst);
            let text = shown(&mut page);
            assert!(!text.contains("Confirm on your phone") && text.contains(choice), "{view}: {text}");
            asks.store(true, Ordering::SeqCst);
        }
        // Here instead, at any time (nobody answers on that port).
        page.instance = "http://127.0.0.1:9".into();
        press(&mut page, "open", json!({"view": "arc"}));
        press(&mut page, "signInHere", json!({}));
        assert_eq!(page.view, View::Exponential);
        // The phone was first: its account shows, with a way out, and the
        // browser's is dropped.
        let user: api::login::AuthUser = serde_json::from_value(json!({"id": "u1", "email": "me@x.at"})).unwrap();
        api::accounts::AuthStore::load(dir.clone()).sign_in("http://127.0.0.1:9", "t", &user).unwrap();
        *page.exp.lock().unwrap() = Exp::Found { instance: "http://127.0.0.1:9".into(), token: "u".into(), user, mine: Ok(Vec::new()) };
        let text = shown(&mut page);
        assert!(text.contains("me@x.at") && text.contains("Sign out") && !text.contains("Import"), "{text}");
        assert!(matches!(*page.exp.lock().unwrap(), Exp::Idle));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Two phones until somebody disconnects, which fails the first time.
    #[derive(Default)]
    struct Phones(Mutex<(usize, bool)>);

    impl crate::pages::ArcPairing for Phones {
        fn paired(&self, _dir: &Path) -> Option<String> {
            (!self.0.lock().unwrap().1).then(|| "desk".into())
        }

        fn pair(&self, _dir: &Path, _stop: mpsc::Receiver<()>, _on_step: &mut dyn FnMut(ArcStep)) -> Result<String, String> {
            Err("paired".into())
        }

        fn phones(&self, _dir: &Path) -> Vec<String> {
            if self.0.lock().unwrap().1 { Vec::new() } else { vec!["Anna's iPhone".into(), "{\"@path\": \"/x\"}".into()] }
        }

        fn scan_account(&self, _dir: &Path, _account: &str) -> bool {
            self.0.lock().unwrap().0 == 0
        }

        fn disconnect(&self, _dir: &Path) -> Result<(), String> {
            let mut state = self.0.lock().unwrap();
            state.0 += 1;
            state.1 = state.0 > 1;
            if state.1 { Ok(()) } else { Err("the list can't be written".into()) }
        }
    }

    /// The phones and the account that is signed in, each with its way out.
    #[test]
    fn who_is_connected_can_be_sent_away() {
        let dir = temp();
        let phones = Arc::new(Phones::default());
        let mut page = Clis::new(&dir).with_installed(vec![true, true]).with_pairing(phones.clone());
        press(&mut page, "open", json!({"view": "arc"}));
        let text = shown(&mut page);
        assert!(text.contains("Anna's iPhone") && text.contains("Disconnect") && !text.contains("Sign out"), "{text}");
        let user: api::login::AuthUser = serde_json::from_value(json!({"id": "u1", "email": "me@x.at"})).unwrap();
        api::accounts::AuthStore::load(dir.clone()).sign_in("http://127.0.0.1:9", "t", &user).unwrap();
        let root = page.build(&Shared::default()).0;
        let rows = root["children"].as_array().unwrap().iter().find(|node| node["id"] == "arc_connected").unwrap()["children"].clone();
        let row = |n: usize| (rows[n]["props"]["title"].as_str().unwrap(), rows[n]["props"]["subtitle"].as_str().unwrap(), rows[n]["slots"]["trailing"]["props"]["label"].as_str().unwrap());
        assert_eq!(row(0), ("Anna's iPhone", "Phone", "Disconnect"));
        assert_eq!(row(1).0, "{\"@path\": \"/x\"}", "a name stays text");
        assert_eq!(row(2), ("Exponential", "me@x.at", "Sign out"));

        // Nothing goes before the second press.
        press(&mut page, "disconnectPhone", json!({}));
        press(&mut page, "disconnect", json!({"phone": 0}));
        let text = shown(&mut page);
        assert!(text.contains("Disconnect Anna's iPhone?") && text.contains("Exponential stays signed in as me@x.at."), "{text}");
        let order = |text: &str| text.find("Disconnect and sign out").unwrap() < text.find("Disconnect only").unwrap();
        assert!(order(&text), "the phone's scan signed it in");
        press(&mut page, "keepPhone", json!({}));
        assert!(!shown(&mut page).contains("Disconnect Anna's iPhone?"));
        assert_eq!(phones.0.lock().unwrap().0, 0);

        let away = |page: &mut Clis| {
            press(page, "disconnect", json!({"phone": 0}));
            // The fake says so after the first try.
            assert_eq!(order(&shown(page)), phones.0.lock().unwrap().0 == 0);
            press(page, "disconnectPhone", json!({"signOut": false}));
            while page.disconnecting.load(Ordering::SeqCst) {
                std::thread::sleep(Duration::from_millis(5));
            }
            shown(page)
        };
        assert!(away(&mut page).contains("Anna's iPhone"));
        assert_eq!(page.toast().unwrap().0, "Couldn't disconnect the phone");
        let text = away(&mut page);
        assert!(!text.contains("Anna's iPhone") && text.contains("Pair an ARC"), "{text}");
        assert!(text.contains("me@x.at") && text.contains("Sign out"), "still signed in, and a way out: {text}");
        assert!(page.toast().is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// An ARC is paired and runs; Import on that computer: the running host
    /// finds Exponential on its next look, and the ARC's entry (its worker)
    /// stays as it was.
    #[test]
    fn an_import_beside_an_arc_is_picked_up_by_the_running_host() {
        use crate::machine::{layout, Layout};
        use runner_core::backends::{Entry, Kind, Registry, Worker};
        struct ArcKind;
        impl Kind for ArcKind {
            fn name(&self) -> &'static str { "arc" }
            fn usage(&self) -> &'static str { "" }
            fn configure(&self, _: &Path, _: &[String]) -> Result<Value, String> { Ok(json!({})) }
            fn suggest_id(&self, _: &Value) -> String { "arc".into() }
            fn describe(&self, _: &Entry) -> String { String::new() }
            fn run(&self, _: Worker) -> Result<u8, String> { Ok(0) }
        }
        let dir = temp();
        let kinds = Kinds::new(vec![Arc::new(crate::exponential_kind::ExponentialKind), Arc::new(ArcKind), Arc::new(crate::local_kind::LocalKind::default())]);
        let registry: Registry = serde_json::from_value(json!({"backends": [{"id": "arc", "kind": "arc", "config": {"device": "d1"}}]})).unwrap();
        registry.save(&dir).unwrap();
        let hosted = || match layout(&dir, &kinds) {
            Ok(Layout::Supervised(hosted)) => hosted,
            other => panic!("{other:?}"),
        };
        let before = hosted();
        assert_eq!(before.ids(), ["arc", "local"]);
        let mut page = Clis::new(&dir).with_installed(vec![true, true]).with_kinds(kinds.clone());
        let user: api::login::AuthUser = serde_json::from_value(json!({"id": "u1", "email": "me@x.at"})).unwrap();
        *page.exp.lock().unwrap() = Exp::Found { instance: "http://127.0.0.1:9".into(), token: "t".into(), user, mine: Ok(Vec::new()) };
        press(&mut page, "import", json!({}));
        let at = Instant::now();
        while hosted().ids().len() < 3 && at.elapsed() < Duration::from_secs(60) {
            std::thread::sleep(Duration::from_millis(50));
        }
        let after = hosted();
        assert_eq!(after.ids(), ["arc", "exponential", "local"], "Exponential runs beside the ARC");
        assert_eq!(after.get("arc"), before.get("arc"), "the ARC's worker stays");
        assert!(page.toast().is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Pairs until stopped, then fails.
    struct Stuck(Arc<AtomicBool>);

    impl crate::pages::ArcPairing for Stuck {
        fn paired(&self, _dir: &Path) -> Option<String> {
            None
        }

        fn pair(&self, _dir: &Path, stop: mpsc::Receiver<()>, on_step: &mut dyn FnMut(ArcStep)) -> Result<String, String> {
            on_step(ArcStep::Code("arc://pair".into()));
            self.0.store(true, Ordering::SeqCst);
            let _ = stop.recv();
            on_step(ArcStep::Scanned("late".into()));
            Err("stopped".into())
        }
    }

    /// Back stops the pairing; what it says after that is dropped (no
    /// state, no toast).
    #[test]
    fn a_stopped_pairing_writes_nothing() {
        let dir = temp();
        let started = Arc::new(AtomicBool::new(false));
        let mut page = Clis::new(&dir).with_installed(vec![true, true]).with_pairing(Arc::new(Stuck(Arc::clone(&started))));
        press(&mut page, "open", json!({"view": "arc"}));
        press(&mut page, "pair", json!({}));
        let at = Instant::now();
        while !started.load(Ordering::SeqCst) && at.elapsed() < Duration::from_secs(5) {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(matches!(*page.arc.lock().unwrap(), ArcState::Code(_)));
        press(&mut page, "back", json!({}));
        std::thread::sleep(Duration::from_millis(200));
        assert!(matches!(*page.arc.lock().unwrap(), ArcState::Idle));
        assert!(page.toast().is_none());
        assert!(page.arc_stop.lock().unwrap().is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
