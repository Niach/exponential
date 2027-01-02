//! The `arc` backend kind (`runner_core::backends::Kind`, #EXP-2751): how
//! `backends add arc` pairs this machine with the user's phone, and how a
//! host runs, describes and removes an ARC backend. The `exponential` CLI
//! (also started as `arcd`) links it beside its own.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use eagent::agent::CodingAgent;
use enet_core::{NetConfig, Node, RelayChoice};
use runner_core::backends::{Entry, Kind, Registry, Worker, EXIT_OK, EXIT_RESTART};
use serde_json::{json, Value};

use device_registry::Answer;

use crate::pair::{pair_until, qr, Progress};
use crate::session::hex;
use crate::store::Store;
use crate::worker::{self, WorkerConfig};

/// How long `backends add arc` waits for the phone.
pub const PAIR_TIMEOUT: Duration = Duration::from_secs(600);

/// The kind. `speech_exe` = the binary that answers `__speech-worker`
/// (`None` = this build has no speech: replies are text on the ARC).
#[derive(Clone, Default)]
pub struct ArcKind {
    pub speech_exe: Option<PathBuf>,
    /// Extra stop condition (the host's signal handler).
    pub stop: Option<Arc<dyn Fn() -> bool + Send + Sync>>,
    /// Whether another build of this binary is installed now: an idle worker
    /// then ends with `EXIT_RESTART`.
    pub renew: Option<Arc<dyn Fn() -> bool + Send + Sync>>,
    /// Told whether an answer runs: the machine data dir, the backend's id
    /// and yes or no, again and again.
    pub working: Option<Arc<dyn Fn(&Path, &str, bool) + Send + Sync>>,
    /// What the host does once the phone signed this computer in (#ARC-44).
    pub signed_in: Option<crate::link::SignedIn>,
    /// Signs this computer in to Claude or Codex for a phone. `None` = the
    /// phone hears that it didn't work.
    pub agent_sign_in: Option<Arc<dyn crate::sign_in::AgentSignIn>>,
}

impl std::fmt::Debug for ArcKind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ArcKind")
            .field("speech_exe", &self.speech_exe)
            .finish_non_exhaustive()
    }
}

/// The parsed flags of `backends add arc`.
#[derive(Clone, Debug, PartialEq)]
pub struct AddArgs {
    pub name: String,
    pub agent: CodingAgent,
    pub cwd: PathBuf,
    pub language: String,
    pub speech: bool,
    /// Direct addresses on localhost only (tests).
    pub local: bool,
    pub timeout: Duration,
}

pub const USAGE: &str = "[--name <label>] [--agent claude|codex] [--cwd <dir>] [--language auto|de|en] [--no-speech]";

fn default_name() -> String {
    std::env::var("HOSTNAME")
        .ok()
        .or_else(|| std::fs::read_to_string("/etc/hostname").ok())
        .map(|h| h.trim().to_string())
        .filter(|h| !h.is_empty())
        .unwrap_or_else(|| "arcd".into())
}

pub fn parse_agent(s: &str) -> Result<CodingAgent, String> {
    match s {
        "claude" => Ok(CodingAgent::Claude),
        "codex" => Ok(CodingAgent::Codex),
        other => Err(format!("--agent `{other}`: claude or codex")),
    }
}

fn agent_name(a: CodingAgent) -> &'static str {
    match a {
        CodingAgent::Codex => "codex",
        _ => "claude",
    }
}

impl AddArgs {
    pub fn parse(args: &[String]) -> Result<Self, String> {
        let mut a = AddArgs {
            name: default_name(),
            agent: CodingAgent::Claude,
            cwd: dirs_home(),
            language: arc_voice::Setting::Auto.code().into(),
            speech: true,
            local: false,
            timeout: PAIR_TIMEOUT,
        };
        let mut it = args.iter();
        while let Some(flag) = it.next() {
            let mut value = || it.next().cloned().ok_or_else(|| format!("{flag} needs a value"));
            match flag.as_str() {
                "--name" => a.name = value()?,
                "--agent" => a.agent = parse_agent(&value()?)?,
                "--cwd" => a.cwd = PathBuf::from(value()?),
                "--language" => {
                    a.language = value()?;
                    if arc_voice::Setting::parse(&a.language).is_none() {
                        return Err("--language: auto, de or en".into());
                    }
                }
                "--no-speech" => a.speech = false,
                "--local" => a.local = true,
                "--timeout" => {
                    a.timeout = Duration::from_secs(value()?.parse().map_err(|_| "--timeout: seconds".to_string())?)
                }
                other => return Err(format!("unknown flag {other} (arc: {USAGE})")),
            }
        }
        Ok(a)
    }
}

/// `HOME` on Linux and macOS; Windows has none and says it itself.
fn dirs_home() -> PathBuf {
    dirs::home_dir().unwrap_or_else(|| PathBuf::from("."))
}

/// The eNet config of a backend (`local` = tests).
pub fn net_config(local: bool) -> NetConfig {
    if local {
        NetConfig::local_only()
    } else {
        NetConfig {
            relay: RelayChoice::default(),
            ..NetConfig::default()
        }
    }
}

/// An entry's settings.
#[derive(Clone, Debug)]
pub struct Settings {
    pub store: Store,
    pub device: String,
    pub user: String,
    pub name: String,
    pub agent: CodingAgent,
    pub cwd: PathBuf,
    pub language: String,
    pub speech: bool,
    pub local: bool,
    /// The phone that scanned this computer's code.
    pub scanned: Option<String>,
}

/// A phone that may use this computer, for its screens.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Connected {
    /// Its device key; empty = not known.
    pub id: String,
    /// [`device_registry::shown_name`].
    pub name: String,
    /// When it last said it is there (unix s).
    pub seen: u64,
}

impl Settings {
    pub fn of(entry: &Entry, data_dir: &Path) -> Result<Self, String> {
        let device = entry.config_str("device").ok_or("config has no device")?.to_string();
        Ok(Settings {
            store: Store::of(data_dir, &device),
            device,
            user: entry.config_str("user").unwrap_or_default().to_string(),
            name: entry.config_str("name").unwrap_or_default().to_string(),
            agent: parse_agent(entry.config_str("agent").unwrap_or("claude"))?,
            // `.` was written where no home folder was found: it is wherever
            // the service started, so no folder.
            cwd: entry.config_str("cwd").filter(|cwd| *cwd != ".").map(PathBuf::from).unwrap_or_else(dirs_home),
            language: entry
                .config_str("language")
                .unwrap_or(arc_voice::Setting::Auto.code())
                .to_string(),
            speech: entry.config.get("speech").and_then(Value::as_bool).unwrap_or(true),
            local: entry.config.get("local").and_then(Value::as_bool).unwrap_or(false),
            scanned: entry.config_str("phone").map(str::to_string),
        })
    }

    /// The phones that may use this computer, the one that scanned its code
    /// first. Never empty: a pairing whose list says nothing shows, too.
    pub fn phones(&self) -> Vec<Connected> {
        let devices = self.store.load().map(|paired| paired.registry.devices(crate::here::unix_now())).unwrap_or_default();
        let mut phones: Vec<Connected> = devices
            .into_iter()
            .filter(|device| device.status == device_registry::Status::Current && device.cert.kind == device_registry::DeviceKind::Phone)
            .map(|device| Connected {
                id: hex(&device.cert.device),
                name: device_registry::shown_name(&device.cert.name, "Phone"),
                seen: device.presence.map_or(0, |presence| presence.seen_ms / 1000),
            })
            .collect();
        phones.sort_by_key(|phone| self.scanned.as_ref() != Some(&phone.id));
        if phones.is_empty() {
            phones.push(Connected { id: String::new(), name: "Phone".into(), seen: 0 });
        }
        phones
    }
}

/// Whether the pairing of `device` is gone from this computer's backends
/// ("Disconnect"): its worker ends by itself, before the host looks. A list
/// that isn't there or can't be read says nothing.
pub fn disconnected(data_dir: &Path, device: &str) -> bool {
    let here = |entry: &Entry| entry.kind == "arc" && entry.config_str("device") == Some(device);
    matches!(Registry::load(data_dir), Ok(Some(registry)) if !registry.backends.iter().any(here))
}

/// Pairs a new runner identity under `data_dir`; prints the QR code and the
/// pairing code to stderr. Returns the entry's config.
pub fn add(data_dir: &Path, a: &AddArgs) -> Result<Value, String> {
    let (config, _) = pair_new(data_dir, a, std::future::pending(), |progress| match progress {
        Progress::Waiting(w) => {
            eprintln!("{}", qr(&w.link));
            eprintln!("Connect this computer in the ARC app: scan the code above, or paste this one.\n");
            eprintln!("  {}\n", w.ticket);
            eprintln!("Waiting for the phone…");
        }
        Progress::Scanned { phone } => eprintln!("{phone} scanned the code."),
        Progress::Compare { code, same } => {
            std::thread::spawn(move || same.send(ask_same(&code)));
        }
    })?;
    let of = |key: &str| config[key].as_str().unwrap_or_default().to_string();
    eprintln!("Paired with the user {}… as `{}`.", &of("user")[..8], of("name"));
    Ok(config)
}

/// [`pair_new`]'s error when the relay can't be reached, for the person.
pub const OFFLINE: &str = "Can’t reach ARC’s service. Check the internet connection. A company network may be blocking it.";
/// How long the relay may take.
const ONLINE_WAIT: Duration = Duration::from_secs(10);

/// Pairs a new runner identity under `data_dir` and keeps who should answer
/// ([`crate::answers`]). `on_progress` hears what the screen must show;
/// `stop` ends the wait. Returns the entry's config and the phone's answer.
pub fn pair_new(data_dir: &Path, a: &AddArgs, stop: impl std::future::Future<Output = ()>, on_progress: impl FnMut(Progress)) -> Result<(Value, Answer), String> {
    let mut seed = [0u8; 32];
    getrandom::fill(&mut seed).map_err(|e| e.to_string())?;
    let device = hex(&arc_proto::identity::ed25519_pk(&seed));
    let store = Store::of(data_dir, &device);
    store.save_seed(&seed).map_err(|e| format!("save the identity: {e}"))?;
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .map_err(|e| e.to_string())?;
    let result = rt.block_on(async {
        // Through the relay only: on a Mac anything sent into the local
        // network brings macOS's question over the code, and until its yes
        // the answers to a phone in the same Wi-Fi are lost.
        let net = NetConfig { relay_only: !a.local, ..net_config(a.local) };
        let node = Arc::new(
            Node::start(net, enet_core::Identity::from_bytes(seed))
                .await
                .map_err(|e| e.to_string())?,
        );
        // Without the relay no phone gets here: no code then.
        if let Err(e) = node.online(ONLINE_WAIT).await {
            log::warn!("arc pairing: {e}");
            let _ = node.shutdown().await;
            return Err(OFFLINE.to_string());
        }
        let paired = pair_until(node.clone(), seed, &a.name, a.timeout, stop, on_progress).await.map_err(|e| e.to_string());
        let _ = node.shutdown().await;
        paired
    });
    let saved = result.and_then(|p| {
        store.save_paired(&p.paired).map_err(|e| format!("save the pairing: {e}"))?;
        crate::answers::from_pairing(&store, p.answer.byte()).map_err(|e| format!("save who answers: {e}"))?;
        if let Some(phone) = &p.scanned {
            // Without it the person signs in at the computer.
            if let Err(e) = crate::link::remember(&store, phone) {
                log::warn!("arc: the phone can't sign this computer in: {e}");
            }
        }
        Ok((p.paired, p.answer, p.scanned))
    });
    let (paired, answer, scanned) = match saved {
        Ok(p) => p,
        Err(e) => {
            let _ = store.remove();
            return Err(e);
        }
    };
    let mut config = json!({
        "device": device,
        "user": hex(&paired.cert.user.0),
        "name": paired.cert.name,
        "agent": agent_name(a.agent),
        "cwd": a.cwd,
        "language": a.language,
        "speech": a.speech,
        "local": a.local,
    });
    if let Some(phone) = &scanned {
        config["phone"] = json!(hex(phone));
    }
    Ok((config, answer))
}

/// Asks at the terminal whether the phone shows `code` too (stdin may be a
/// script's pipe). Without a terminal nobody can say so: no.
fn ask_same(code: &str) -> bool {
    use std::io::{BufRead as _, BufReader, Write as _};
    let device = if cfg!(windows) { "CONIN$" } else { "/dev/tty" };
    let Ok(terminal) = std::fs::File::open(device) else {
        eprintln!("A phone wants to connect, but there is no terminal to compare its code on: scan the code instead.");
        return false;
    };
    eprint!("Does your phone show the code {code}? [y/N] ");
    let _ = std::io::stderr().flush();
    let mut line = String::new();
    BufReader::new(terminal).read_line(&mut line).is_ok()
        && matches!(line.trim().to_lowercase().as_str(), "y" | "yes")
}

impl Kind for ArcKind {
    fn name(&self) -> &'static str {
        "arc"
    }

    fn usage(&self) -> &'static str {
        USAGE
    }

    fn configure(&self, data_dir: &Path, args: &[String]) -> Result<Value, String> {
        add(data_dir, &AddArgs::parse(args)?)
    }

    fn suggest_id(&self, _config: &Value) -> String {
        "arc".into()
    }

    /// One backend per user: a second pairing for the same user is the same
    /// backend.
    fn same(&self, a: &Value, b: &Value) -> bool {
        a.get("user").is_some() && a.get("user") == b.get("user")
    }

    fn describe(&self, entry: &Entry) -> String {
        let user = entry.config_str("user").unwrap_or("?");
        format!(
            "ARC of user {}…, runner {} ({}), agent {}",
            &user[..user.len().min(8)],
            entry.config_str("name").unwrap_or("?"),
            entry
                .config_str("device")
                .map(|d| device_registry::pairing_code(&unhex32(d)))
                .unwrap_or_default(),
            entry.config_str("agent").unwrap_or("claude"),
        )
    }

    fn run(&self, worker: Worker) -> Result<u8, String> {
        let s = Settings::of(&worker.entry, &worker.data_dir)?;
        let pidfile = worker.pidfile();
        // Two with the same key would take the ARC from each other.
        if let Some(pid) = runner_core::host::live_pid(&pidfile).filter(|pid| *pid != std::process::id()) {
            return Err(format!("A worker for this ARC is already running (pid {pid})."));
        }
        if let Some(parent) = pidfile.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let _ = std::fs::write(&pidfile, std::process::id().to_string());
        let choice = s.store.file(crate::accounts::FILE);
        let cfg = WorkerConfig {
            store: s.store,
            machine_dir: worker.data_dir.clone(),
            agent: s.agent,
            cwd: s.cwd,
            language: s.language,
            speech_exe: if s.speech { self.speech_exe.clone() } else { None },
            net: net_config(s.local),
            genui: Some(crate::genui::Genui::start(&worker.data_dir, choice)),
            sign_in: Arc::new(crate::link::ComputerSignIn {
                machine_dir: worker.data_dir.clone(),
                instance: api::login::default_instance(),
                signed_in: self.signed_in.clone(),
            }),
            agent_sign_in: self.agent_sign_in.clone(),
            disconnected: {
                let (data_dir, device) = (worker.data_dir.clone(), s.device);
                worker::Disconnected(Arc::new(move || disconnected(&data_dir, &device)))
            },
        };
        let extra = self.stop.clone();
        let renew = self.renew.clone();
        let working = |works| {
            if let Some(told) = &self.working {
                told(&worker.data_dir, &worker.entry.id, works);
            }
        };
        let result = worker::run(
            cfg,
            &|| worker.stop_requested() || extra.as_ref().is_some_and(|f| f()),
            &|| renew.as_ref().is_some_and(|f| f()),
            &working,
        );
        working(false);
        let _ = std::fs::remove_file(&pidfile);
        result.map(|ended| match ended {
            worker::Ended::Stopped => EXIT_OK,
            worker::Ended::Renew => EXIT_RESTART,
        })
    }

    /// The same phone paired again: the phone holds the new pairing, so it
    /// replaces the old one, with the old one's agent, voices and who
    /// answers (#ARC-72).
    fn configured_again(&self, data_dir: &Path, old: &Entry, new: &Entry) -> bool {
        keep_settings(data_dir, old, new);
        true
    }

    fn removed(&self, entry: &Entry, data_dir: &Path) {
        if let Ok(s) = Settings::of(entry, data_dir) {
            if let Err(e) = s.store.remove() {
                log::warn!("arc: forget {}: {e}", s.store.dir().display());
            }
        }
    }
}

/// What a pairing's store keeps when the same phone pairs again: the
/// agent, who answers, the user's voices and the task list. The identity,
/// certificate, device list and screen belong to the old pairing.
pub const KEPT_ON_REPAIR: [&str; 4] = [crate::accounts::FILE, crate::answers::FILE, "voices", "modules.json"];

/// The phone of `old` paired again as `new`: [`KEPT_ON_REPAIR`] goes on with
/// the new pairing (#ARC-72). Best effort.
pub fn keep_settings(data_dir: &Path, old: &Entry, new: &Entry) {
    let (Ok(old), Ok(new)) = (Settings::of(old, data_dir), Settings::of(new, data_dir)) else {
        return;
    };
    if old.store == new.store {
        return;
    }
    for name in KEPT_ON_REPAIR {
        if let Err(e) = copy_all(&old.store.file(name), &new.store.file(name)) {
            log::warn!("arc: keep {name} for the new pairing: {e}");
        }
    }
}

/// Nothing when `from` isn't there. Copies keep their mode.
fn copy_all(from: &Path, to: &Path) -> std::io::Result<()> {
    if from.is_dir() {
        std::fs::create_dir_all(to)?;
        for entry in std::fs::read_dir(from)? {
            let entry = entry?;
            copy_all(&entry.path(), &to.join(entry.file_name()))?;
        }
    } else if from.is_file() {
        if let Some(parent) = to.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::copy(from, to)?;
    }
    Ok(())
}

pub(crate) fn unhex32(s: &str) -> [u8; 32] {
    let mut out = [0u8; 32];
    for (i, b) in out.iter_mut().enumerate() {
        *b = s
            .get(i * 2..i * 2 + 2)
            .and_then(|h| u8::from_str_radix(h, 16).ok())
            .unwrap_or(0);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The ARC's sessions work there: never wherever the service started.
    #[test]
    fn without_a_folder_it_is_the_persons_home() {
        let cwd = AddArgs::parse(&[]).unwrap().cwd;
        assert!(cwd.is_absolute() && cwd.is_dir(), "{}", cwd.display());
        let read = |config: Value| {
            let entry: Entry = serde_json::from_value(json!({"id": "arc", "kind": "arc", "config": config})).unwrap();
            Settings::of(&entry, Path::new("/nowhere")).unwrap().cwd
        };
        assert_eq!(read(json!({"device": "00"})), cwd);
        // An older pairing's.
        assert_eq!(read(json!({"device": "00", "cwd": "."})), cwd);
        for kept in ["..", "./here", "/srv"] {
            assert_eq!(read(json!({"device": "00", "cwd": kept})), Path::new(kept));
        }
    }

    #[test]
    fn add_args() {
        let a = AddArgs::parse(&[
            "--name".into(),
            "desk".into(),
            "--agent".into(),
            "codex".into(),
            "--no-speech".into(),
        ])
        .unwrap();
        assert_eq!(
            (a.name.as_str(), a.agent, a.speech),
            ("desk", CodingAgent::Codex, false)
        );
        assert!(AddArgs::parse(&["--agent".into(), "gpt".into()]).is_err());
        assert!(AddArgs::parse(&["--bogus".into()]).is_err());
        assert!(AddArgs::parse(&["--language".into(), "fr".into()]).is_err());
    }

    #[test]
    fn one_backend_per_user() {
        let k = ArcKind::default();
        assert!(k.same(
            &json!({"user": "aa", "device": "1"}),
            &json!({"user": "aa", "device": "2"})
        ));
        assert!(!k.same(&json!({"user": "aa"}), &json!({"user": "bb"})));
    }
}
