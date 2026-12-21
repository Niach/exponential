//! The server-free facade (EXP-1426 part 5): ONE local account, ONE live run
//! at a time, no Exponential server — what spezl builds on.
//!
//! ```no_run
//! use eagent::agent::CodingAgent;
//! use eagent::local::{LocalAgent, RunRequest};
//! use eagent::wire::{ActivityEvent, TurnState};
//!
//! let agent = LocalAgent::new(CodingAgent::Claude);
//! if agent.signed_in() != Some(true) {
//!     println!("sign in first: {}", agent.login_command_line());
//!     return;
//! }
//! let run = agent
//!     .start(RunRequest::new(std::env::current_dir().unwrap()).prompt("reply with the word ok"))
//!     .unwrap();
//! for event in run.events().unwrap().iter() {
//!     match event {
//!         ActivityEvent::Narration { text, .. } => print!("{text}"),
//!         ActivityEvent::Turn { state: TurnState::Ended, .. } => break,
//!         _ => {}
//!     }
//! }
//! run.stop();
//! for past in agent.sessions(None, Some(5)) {
//!     println!("{}  {}", past.id, past.title);
//! }
//! ```
//!
//! - **Detect / login.** [`LocalAgent::check`] (`<cli> --version`),
//!   [`LocalAgent::signed_in`] (the CLI's own `auth status` / `login status`),
//!   [`LocalAgent::login`] (the CLI's own sign-in in a PTY,
//!   [`crate::login::LocalLogin`]). Always the CLI's DEFAULT home: no
//!   config-dir variable is set, no credential is read, copied or refreshed.
//! - **Accounts** (#EXP-2806). With [`LocalAgent::with_store`], a run spends
//!   one of Exponential's logins on this machine ([`crate::accounts`]):
//!   [`LocalAgent::pick_account`] settles which, as Exponential's own
//!   sessions do (a signed-out or walled login falls back to the next healthy
//!   one), and [`RunRequest::account`] runs on it: the profile's config dir
//!   (and its long-lived token) in the spawn env, nothing copied.
//! - **Run.** [`LocalAgent::start`] spawns the user's own `claude` / `codex`
//!   over ACP in a cwd ([`RunRequest`]: seed prompt, native resume id, extra
//!   MCP servers, a system prompt append) behind [`NoBackend`]. The
//!   [`LocalRun`] sends, answers a question or permission card, interrupts
//!   and stops; events arrive on a channel ([`LocalRun::events`]) or in the
//!   caller's own [`EventSink`] ([`RunRequest::sink`]).
//! - **History.** [`LocalAgent::sessions`] = the CLI's own past
//!   conversations with their own names ([`history`]); resume one with
//!   [`RunRequest::resume`].
//!
//! The `AccountEnv` seam of the README, locally: the spawn env is PATH (the
//! login shell's, [`crate::spawn::login_path`]), the picked login's
//! ([`crate::accounts::profiles::launch_env`]) and the caller's
//! [`RunRequest::env`]. No account = the CLI's own home.

pub mod history;

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

pub use history::PastSession;

use crate::accounts::{AccountPick, AccountStore};
use crate::agent::CodingAgent;
use crate::detect::{Tool, ToolCheck};
use crate::engine::adapters::{AdapterKind, LaunchSpec};
use crate::engine::context_layout::ContextLayers;
use crate::engine::{
    ChildExitLink, EngineError, EngineExit, EngineSession, EventSink, NoBackend, ResumeHandle,
    RunOptions, SessionSpec,
};
use crate::login::{LocalLogin, LoginCommand};
use crate::mcp::{AgentMcp, McpServerWire};
use crate::wire::{ActivityEvent, RemoteAnswer};

/// One agent CLI on this machine, as the user installed and signed it in.
#[derive(Clone, Debug)]
pub struct LocalAgent {
    agent: CodingAgent,
    program: String,
    path_env: String,
    store: Option<AccountStore>,
}

impl LocalAgent {
    /// `agent`'s default binary (`claude` / `codex`) on the login shell's PATH.
    pub fn new(agent: CodingAgent) -> LocalAgent {
        LocalAgent::with_program(agent, agent.default_binary())
    }

    /// An explicit binary (a name on PATH or an absolute path).
    pub fn with_program(agent: CodingAgent, program: impl Into<String>) -> LocalAgent {
        LocalAgent { agent, program: program.into(), path_env: crate::spawn::login_path(), store: None }
    }

    /// Runs spend logins of Exponential's account `store` on this machine
    /// ([`RunRequest::account`]).
    pub fn with_store(mut self, store: AccountStore) -> LocalAgent {
        self.store = Some(store);
        self
    }

    pub fn store(&self) -> Option<&AccountStore> {
        self.store.as_ref()
    }

    /// The login a run on `model` spends when the host asks for `account`
    /// (`None` = the machine's last used one): [`AccountStore::pick`], with
    /// the CLI itself asked whether the pick is signed in. No store = no
    /// login.
    pub fn pick_account(&self, account: Option<&str>, model: Option<&str>) -> AccountPick {
        let Some(store) = &self.store else {
            return AccountPick { account: None, moved: None };
        };
        store.pick(self.agent, account, model, |id| self.account_signed_in(id) == Some(false))
    }

    /// Whether the login `id` of the store is signed in, as the CLI says
    /// against its config dir; `None` = unknown (no such login, no answer).
    pub fn account_signed_in(&self, id: &str) -> Option<bool> {
        let store = self.store.as_ref()?.dir();
        crate::accounts::profiles::profile_dir(store, self.agent, id)?;
        let root = crate::accounts::profiles::config_root(store, self.agent, id);
        crate::accounts::profiles::probe_signed_in(self.agent, &self.program, &self.path_env, root.as_deref())
    }

    pub fn agent(&self) -> CodingAgent {
        self.agent
    }

    pub fn program(&self) -> &str {
        &self.program
    }

    /// `<cli> --version`: installed, and which version.
    pub fn check(&self) -> ToolCheck {
        crate::detect::check_tool(Tool::for_agent(self.agent), &self.program, &self.path_env)
    }

    /// The CLI's own sign-in status; `None` when it could not say (not
    /// installed, timed out).
    pub fn signed_in(&self) -> Option<bool> {
        crate::detect::is_signed_in(self.agent, &self.program, &self.path_env)
    }

    /// The sign-in the CLI would run ([`Self::login`] runs exactly this).
    pub fn login_command(&self, remote: bool) -> LoginCommand {
        crate::login::login_command(self.agent, self.program.clone(), remote)
    }

    /// [`Self::login_command`] as a line a person types (`claude auth login --claudeai`).
    pub fn login_command_line(&self) -> String {
        let command = self.login_command(false);
        std::iter::once(command.program).chain(command.args).collect::<Vec<_>>().join(" ")
    }

    /// Start the CLI's own sign-in in a PTY: poll it for the URL / device
    /// code, then [`Self::signed_in`]. `remote` = never open a browser here.
    pub fn login(&self, remote: bool) -> std::io::Result<LocalLogin> {
        LocalLogin::start(self.agent, &self.program, &self.path_env, remote)
    }

    /// The CLI's own sign-out.
    pub fn logout(&self) -> Result<(), String> {
        crate::login::logout(self.agent, &self.program, &self.path_env)
    }

    /// Past conversations, newest first ([`history`]); `cwd` keeps those of
    /// that directory, `limit` caps the count.
    pub fn sessions(&self, cwd: Option<&Path>, limit: Option<usize>) -> Vec<PastSession> {
        history::list_sessions(self.agent, cwd, limit)
    }

    /// Start (or, with [`RunRequest::resume`], reopen) ONE run. Non-blocking:
    /// a handshake failure ends the run ([`LocalRun::wait`]'s `error`).
    pub fn start(&self, request: RunRequest) -> Result<LocalRun, EngineError> {
        let RunRequest { cwd, prompt, resume, servers, env, system_append, mut options, account, sink, runtime } =
            request;
        // #EXP-2806: the login's env first, so the caller's own pairs win.
        let account_env = match account.as_deref().map(str::trim).filter(|id| !id.is_empty()) {
            None => Vec::new(),
            Some(id) => {
                let store = self.store.as_ref().ok_or_else(|| {
                    EngineError::Spawn(std::io::Error::other("an account needs the agent's account store"))
                })?;
                let pairs = store.launch_env(self.agent, id).ok_or_else(|| {
                    EngineError::Spawn(std::io::Error::other(format!("no {} login {id} on this machine", self.agent.label())))
                })?;
                options.account_profile = id.to_string();
                pairs
            }
        };
        // #PERF-12: no runtime of the caller's = the process's shared one,
        // never one per run.
        let runtime = match runtime {
            Some(handle) => handle,
            None => crate::engine::runtime::shared()
                .ok_or_else(|| EngineError::Spawn(std::io::Error::other("the engine runtime failed to start")))?
                .handle()
                .clone(),
        };
        let (sink, events): (Arc<dyn EventSink>, _) = match sink {
            Some(sink) => (sink, None),
            None => {
                let (tx, rx) = flume::unbounded();
                (Arc::new(ChannelSink(tx)), Some(rx))
            }
        };
        let mut spawn = crate::spawn::SpawnSpec::new(self.program.clone())
            .cwd(cwd.clone())
            .env("PATH", self.path_env.clone());
        if self.agent == CodingAgent::Claude {
            // Fable is always 5.2 and Opus 5.6, as at every claude spawn of Exponential's.
            spawn = spawn
                .env(crate::agent::CLAUDE_FABLE_MODEL_ENV, crate::agent::CLAUDE_FABLE_MODEL)
                .env(crate::agent::CLAUDE_OPUS_MODEL_ENV, crate::agent::CLAUDE_OPUS_MODEL);
        }
        for (key, value) in account_env.into_iter().chain(env) {
            spawn = spawn.env(key, value);
        }
        let launch = LaunchSpec {
            kind: AdapterKind::from_agent(self.agent),
            agent: self.agent,
            spawn,
            options,
            mcp: AgentMcp::ServersOnly,
            servers,
            cwd,
            session_id: uuid::Uuid::new_v4().to_string(),
            prompt,
            resume: resume.map(ResumeHandle::Native),
            replay: false,
            personal_key: None,
            reaper_settings_path: None,
            system_append,
            context_layers: ContextLayers::default(),
            // The CLI names the conversation itself: that name is the Chats row.
            name_conversation: true,
            aside: false,
            // A local (server-free) run has no team skills.
            skills_dir: None,
            exit: ChildExitLink::new(),
        };
        let mut session = SessionSpec::for_launch(&launch, runtime);
        session.sink = Some(sink);
        let session = crate::engine::start(launch, session, Arc::new(NoBackend::new()))?;
        Ok(LocalRun { session, events })
    }
}

/// What to run: built with [`RunRequest::new`] and the setters.
pub struct RunRequest {
    pub cwd: PathBuf,
    /// The first message, sent once the agent is up.
    pub prompt: Option<String>,
    /// A [`PastSession::id`] to reopen instead of starting fresh.
    pub resume: Option<String>,
    /// MCP servers beside the ones the user configured for the CLI.
    /// Credentials stay out of them: a value is a `${VAR}` reference into
    /// [`Self::env`].
    pub servers: Vec<McpServerWire>,
    /// Extra spawn env (the servers' `${VAR}` values).
    pub env: Vec<(String, String)>,
    /// Appended to the agent's system prompt, on start and resume.
    pub system_append: String,
    /// Model / effort picks; blank = the CLI's own default.
    pub options: RunOptions,
    /// #EXP-2806: the login of the agent's account store the run spends
    /// ([`LocalAgent::pick_account`]); `None` = the CLI's own home.
    pub account: Option<String>,
    /// Where events go instead of [`LocalRun::events`].
    pub sink: Option<Arc<dyn EventSink>>,
    /// The tokio runtime to drive the connection on; `None` = the process's
    /// shared engine runtime ([`crate::engine::runtime::shared`]).
    pub runtime: Option<tokio::runtime::Handle>,
}

impl RunRequest {
    pub fn new(cwd: impl Into<PathBuf>) -> RunRequest {
        RunRequest {
            cwd: cwd.into(),
            prompt: None,
            resume: None,
            servers: Vec::new(),
            env: Vec::new(),
            system_append: String::new(),
            options: RunOptions::default(),
            account: None,
            sink: None,
            runtime: None,
        }
    }

    pub fn prompt(mut self, prompt: impl Into<String>) -> Self {
        self.prompt = Some(prompt.into());
        self
    }

    pub fn resume(mut self, session_id: impl Into<String>) -> Self {
        self.resume = Some(session_id.into());
        self
    }

    pub fn mcp_server(mut self, server: McpServerWire) -> Self {
        self.servers.push(server);
        self
    }

    pub fn env(mut self, key: impl Into<String>, value: impl Into<String>) -> Self {
        self.env.push((key.into(), value.into()));
        self
    }

    pub fn system_append(mut self, text: impl Into<String>) -> Self {
        self.system_append = text.into();
        self
    }

    /// Run on the login `id` of the agent's account store.
    pub fn account(mut self, id: impl Into<String>) -> Self {
        self.account = Some(id.into());
        self
    }

    /// The model, as Exponential's pickers name it (`opus`, `fable`,
    /// `gpt-5.5`); blank = the CLI's own default.
    pub fn model(mut self, model: impl Into<String>) -> Self {
        self.options.model = model.into().trim().to_string();
        self
    }

    /// The effort / reasoning level; blank = omit.
    pub fn effort(mut self, effort: impl Into<String>) -> Self {
        self.options.effort = effort.into().trim().to_string();
        self
    }

    pub fn sink(mut self, sink: Arc<dyn EventSink>) -> Self {
        self.sink = Some(sink);
        self
    }

    pub fn runtime(mut self, handle: tokio::runtime::Handle) -> Self {
        self.runtime = Some(handle);
        self
    }
}

/// The ONE live run. Dropping it does not stop the agent: call [`Self::stop`].
pub struct LocalRun {
    session: EngineSession,
    events: Option<flume::Receiver<ActivityEvent>>,
}

impl LocalRun {
    /// The run's events, in order; `None` when [`RunRequest::sink`] took them.
    /// A question or permission card is an [`ActivityEvent::Question`]:
    /// answer it with [`Self::answer`].
    pub fn events(&self) -> Option<&flume::Receiver<ActivityEvent>> {
        self.events.as_ref()
    }

    /// The CLI's own id for this conversation (resume it with this), once
    /// the agent reported it.
    pub fn native_session_id(&self) -> Option<String> {
        self.session.agent_native_session_id()
    }

    /// The name the CLI gave the conversation, once it did.
    pub fn title(&self) -> Option<String> {
        self.session.agent_title()
    }

    /// A message: between turns it starts one, during one it is queued.
    pub fn send(&self, text: impl Into<String>) {
        self.session.send_prompt(text.into());
    }

    /// Answer the card `question_id` with the option keys picked (and the
    /// typed reply of a free-text option).
    pub fn answer(&self, question_id: impl Into<String>, keys: Vec<String>, text: Option<String>) {
        self.session.answer(RemoteAnswer { question_id: question_id.into(), ask_id: None, keys, text });
    }

    /// Stop the running turn; the run stays up for the next message.
    pub fn interrupt(&self) {
        self.session.cancel_turn();
    }

    /// Is the agent between turns?
    pub fn idle(&self) -> bool {
        self.session.turn_signal().is_idle()
    }

    /// End the run and wait (bounded) for the agent to exit.
    pub fn stop(&self) -> Option<EngineExit> {
        self.session.kill("killed");
        self.session.wait_timeout(Duration::from_secs(10))
    }

    pub fn is_done(&self) -> bool {
        self.session.is_done()
    }

    /// Block until the run ends on its own (the agent exited or never connected).
    pub fn wait(&self) -> EngineExit {
        self.session.wait()
    }

    /// Everything else the core session offers (mode, config, unqueue, …).
    pub fn session(&self) -> &EngineSession {
        &self.session
    }
}

/// The default sink: every event onto a channel.
struct ChannelSink(flume::Sender<ActivityEvent>);

impl EventSink for ChannelSink {
    fn send(&self, event: ActivityEvent) {
        let _ = self.0.send(event);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mcp::McpWireTransport;

    fn server() -> McpServerWire {
        McpServerWire {
            id: "s1".to_string(),
            name: "notes".to_string(),
            transport: McpWireTransport::Http { url: "http://127.0.0.1:9/mcp".to_string() },
            headers: vec![("Authorization".to_string(), "Bearer ${NOTES_TOKEN}".to_string())],
            token_env: Some("NOTES_TOKEN".to_string()),
            env: Vec::new(),
            actor: None,
        }
    }

    /// `ServersOnly` renders the run's own servers and never `exponential`.
    #[test]
    fn a_local_run_wires_only_its_own_mcp_servers() {
        let claude: serde_json::Value = serde_json::from_str(
            &crate::engine::adapters::claude_wire::servers_mcp_config(&[server()]),
        )
        .unwrap();
        let servers = claude["mcpServers"].as_object().unwrap();
        assert_eq!(servers.keys().collect::<Vec<_>>(), ["notes"]);
        assert_eq!(servers["notes"]["headers"]["Authorization"], "Bearer ${NOTES_TOKEN}");

        let entries = crate::mcp::codex_server_entries(&[server()]);
        let table = crate::engine::adapters::codex_wire::mcp_servers_table(&entries);
        assert_eq!(table.as_object().unwrap().keys().collect::<Vec<_>>(), ["notes"]);
        assert_eq!(table["notes"]["bearer_token_env_var"], "NOTES_TOKEN");
    }

    /// #EXP-2806: a run on a login is refused before anything spawns when
    /// the agent has no store or the store no such login.
    #[test]
    fn an_account_needs_the_store_and_a_login_in_it() {
        let dir = std::env::temp_dir().join(format!("eagent-local-account-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let agent = LocalAgent::with_program(CodingAgent::Claude, "/nonexistent/claude");
        let request = || RunRequest::new(&dir).account("0000000a").model(" opus ");
        assert_eq!(request().options.model, "opus");
        let no_store = agent.start(request()).err().unwrap().to_string();
        assert!(no_store.contains("account store"), "{no_store}");
        let agent = agent.with_store(AccountStore::new(&dir));
        let unknown = agent.start(request()).err().unwrap().to_string();
        assert!(unknown.contains("login 0000000a on this machine"), "{unknown}");
        assert_eq!(agent.pick_account(None, None), AccountPick { account: None, moved: None });
        assert_eq!(agent.account_signed_in("0000000a"), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_login_line_is_the_clis_own_sign_in() {
        assert_eq!(
            LocalAgent::with_program(CodingAgent::Claude, "claude").login_command_line(),
            "claude auth login --claudeai"
        );
        assert_eq!(
            LocalAgent::with_program(CodingAgent::Codex, "codex").login_command_line(),
            "codex login --device-auth"
        );
    }
}
