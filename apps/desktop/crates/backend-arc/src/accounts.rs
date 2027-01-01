//! Which login and model the agent runs on (#EXP-2806): picked per ARC
//! backend (`arcd agent use`, kept as `agent.json` in its store) from
//! Exponential's account store on this computer
//! (`eagent::accounts::AccountStore`). The pick is the one Exponential's own
//! sessions take: the chosen login, unless it is signed out or out of quota,
//! then the next healthy one. A computer without Exponential has no store:
//! the agent then runs on its CLI's own login.

use std::path::{Path, PathBuf};

use arc_voice::Lang;
use chrono::Utc;
use eagent::accounts::pick::{spent_window, Window};
use eagent::accounts::{profiles, AccountStore, Health, ProfileUsage};
use eagent::agent::{claude_model_pick, CodingAgent};
use eagent::local::LocalAgent;
use serde::{Deserialize, Serialize};

use crate::answers::{choose, chosen, Who};
use crate::kind::Settings;
use crate::store::Store;
use crate::trouble::until;
use crate::voice_cli::{backend_of, no_flags, take};

/// The choice's file in the backend's store.
pub const FILE: &str = "agent.json";

/// The agent an ARC talks to. No account = the login last used on this
/// computer; no model = the CLI's own.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Choice {
    pub agent: CodingAgent,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
}

impl Choice {
    /// The choice in `file`, else `agent` with nothing picked.
    pub fn load(file: &Path, agent: CodingAgent) -> Choice {
        let none = Choice {
            agent,
            account: None,
            model: None,
        };
        let Ok(raw) = std::fs::read(file) else { return none };
        serde_json::from_slice(&raw).unwrap_or_else(|e| {
            log::warn!("arc: {}: {e}; no agent account picked", file.display());
            none
        })
    }

    /// What is picked for `agent` in the backend's `store`: nothing while
    /// the other CLI is the picked one.
    pub fn of(store: &Store, agent: CodingAgent) -> Choice {
        let picked = Choice::load(&store.file(FILE), agent);
        if picked.agent == agent {
            return picked;
        }
        Choice {
            agent,
            account: None,
            model: None,
        }
    }
}

/// This computer's account store. A worker's own data dir is its backend's,
/// the logins are the machine's ([`runner_core::backends::Scope`]).
pub fn machine_store() -> Option<AccountStore> {
    runner_core::backends::current()
        .map(|scope| scope.machine_dir.clone())
        .or_else(AccountStore::default_dir)
        .map(AccountStore::new)
}

/// `agent`'s CLI, on `accounts` when they hold a login of it.
pub fn local(agent: CodingAgent, program: Option<&str>, accounts: Option<&AccountStore>) -> LocalAgent {
    let local = match program {
        Some(program) => LocalAgent::with_program(agent, program),
        None => LocalAgent::new(agent),
    };
    match accounts.filter(|s| !profiles::list(s.dir(), agent).is_empty()) {
        Some(store) => local.with_store(store.clone()),
        None => local,
    }
}

/// What a fresh run starts on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Login {
    /// The store's login; `None` = the CLI's own (no store here).
    pub account: Option<String>,
    /// The chosen login could not be used.
    pub moved: Option<Moved>,
}

/// A run on another login than the chosen one. It is said on the ARC and in
/// the feed, so it names neither login: an address never goes there
/// (amendments 24).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Moved {
    pub agent: CodingAgent,
    pub why: Why,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    SignedOut,
    /// Until then (unix ms), when known.
    OutOfQuota(Option<i64>),
}

impl Moved {
    pub fn say(&self, lang: Lang) -> String {
        self.say_at(lang, &chrono::Local::now())
    }

    /// [`Self::say`] at `now`, in its time zone.
    fn say_at<Tz: chrono::TimeZone>(&self, lang: Lang, now: &chrono::DateTime<Tz>) -> String {
        let name = crate::agent::spoken(self.agent);
        let german = lang == Lang::De;
        match (self.why, german) {
            (Why::SignedOut, false) => format!("Your {name} account is signed out, so I'm using another one."),
            (Why::SignedOut, true) => format!("Dein {name}-Konto ist abgemeldet, ich nutze ein anderes."),
            (Why::OutOfQuota(resets_at), false) => {
                let until = until(resets_at, now, german).map_or(String::new(), |t| format!(" until {t}"));
                format!("Your {name} account has reached its limit{until}, so I'm using another one.")
            }
            (Why::OutOfQuota(resets_at), true) => {
                let until = until(resets_at, now, german).map_or(String::new(), |t| format!(" bis {t}"));
                format!("Dein {name}-Konto hat sein Limit{until} erreicht, ich nutze ein anderes.")
            }
        }
    }
}

/// The login a fresh run of `choice` spends; `None` = every login is out.
/// Asks the CLI whether the login is signed in: takes a moment.
pub fn pick(local: &LocalAgent, choice: &Choice) -> Option<Login> {
    let Some(store) = local.store() else {
        return Some(Login {
            account: None,
            moved: None,
        });
    };
    let model = choice.model.as_deref();
    let pick = local.pick_account(choice.account.as_deref(), model);
    let account = pick.account?;
    let moved = pick.moved.map(|m| {
        // By their ids: `m.message` names them by their addresses.
        log::info!("arc: the {} login {} can't be used now; {} takes over", choice.agent, m.from, m.to);
        let now = Utc::now().timestamp_millis();
        let from = store
            .usage(choice.agent)
            .into_iter()
            .find(|login| login.profile_id == m.from);
        Moved {
            why: match &from {
                Some(f) if !f.broken() && f.spent_for(model, now) => {
                    Why::OutOfQuota(spent_window(f, model, now).1.and_then(|w| w.resets_at))
                }
                _ => Why::SignedOut,
            },
            agent: choice.agent,
        }
    });
    Some(Login {
        account: Some(account),
        moved,
    })
}

/// Whether the login `account` can reopen the conversation `id`: its CLI
/// keeps it. Claude logins share one conversation folder, codex logins each
/// have their own; the CLI's own login (`None`) keeps it in the CLI's home.
/// One that is not there would be refused at every question: a new one starts.
pub fn can_resume(local: &LocalAgent, account: Option<&str>, id: &str) -> bool {
    let home = match (local.store(), account) {
        (Some(store), Some(account)) => profiles::profile_dir(store.dir(), local.agent(), account),
        _ => profiles::cli_home(local.agent()),
    };
    let Some(home) = home else {
        return false;
    };
    match local.agent() {
        CodingAgent::Claude => subdirs(&home.join("projects")).any(|p| p.join(format!("{id}.jsonl")).is_file()),
        CodingAgent::Codex => {
            let end = format!("{id}.jsonl");
            subdirs(&home.join("sessions"))
                .flat_map(|year| subdirs(&year))
                .flat_map(|month| subdirs(&month))
                .flat_map(|day| entries(&day))
                .any(|f| f.file_name().is_some_and(|n| n.to_string_lossy().ends_with(&end)))
        }
    }
}

fn entries(dir: &Path) -> impl Iterator<Item = PathBuf> {
    std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path())
}

fn subdirs(dir: &Path) -> impl Iterator<Item = PathBuf> {
    entries(dir).filter(|p| p.is_dir())
}

/// `agent` answers from the next turn on, on the login `account` (its id)
/// and `model`: what `arcd agent use` and the phone's `agent.use` (amendments
/// 24) both store. One left out stays as it was picked for `agent`. An `Err`
/// for an unknown login or model comes before anything is changed.
pub fn use_login(
    store: &Store,
    accounts: Option<&AccountStore>,
    agent: CodingAgent,
    account: Option<&str>,
    model: Option<&str>,
) -> Result<(), String> {
    if let Some(id) = account {
        if accounts.and_then(|s| profiles::get(s.dir(), agent, id)).is_none() {
            return Err(format!("no {agent} login with this id on this computer"));
        }
    }
    if let Some(model) = model {
        let known = agent.model_values().contains(&model)
            || (agent == CodingAgent::Claude && claude_model_pick(model).is_some());
        if !known {
            return Err(format!("model `{model}`: {}", agent.model_values().join(", ")));
        }
    }
    let kept = Choice::of(store, agent);
    let choice = Choice {
        agent,
        account: account.map(|id| id.trim().to_string()).or(kept.account),
        model: model.map(str::to_string).or(kept.model),
    };
    store
        .save_choice(&choice)
        .map_err(|e| format!("save the agent's account: {e}"))?;
    choose(store, Some(Who::of(agent))).map_err(|e| format!("save who answers: {e}"))
}

// --- `arcd agent` ------------------------------------------------------------

pub const USAGE: &str = "  arcd agent [list]                 the logins your ARC's agent can run on, with their usage
  arcd agent use exponential        your Assistant in Exponential answers
  arcd agent use <claude|codex> <account> <model>
                                    pick one (account: id or email); the next turn runs on it
                                    (both take --backend <id> when several ARCs are paired)";

/// `arcd agent …`.
pub fn cli(data_dir: &Path, args: &[String]) -> Result<String, String> {
    let mut rest = args.to_vec();
    let backend = take(&mut rest, "--backend")?;
    no_flags(&rest)?;
    let s = Settings::of(&backend_of(data_dir, backend.as_deref())?, data_dir)?;
    let accounts = machine_store().ok_or("no data folder on this computer")?;
    run(&s.store, s.agent, &accounts, &rest)
}

/// [`cli`] for the backend kept in `store`, whose CLI is `agent` until one
/// is picked.
fn run(store: &Store, agent: CodingAgent, accounts: &AccountStore, args: &[String]) -> Result<String, String> {
    let words: Vec<&str> = args.iter().map(String::as_str).collect();
    match words.as_slice() {
        [] | ["list"] => {
            let choice = Choice::load(&store.file(FILE), agent);
            let assistant = chosen(store, agent) == Some(Who::Exponential);
            Ok(list(accounts, &choice, assistant, Utc::now().timestamp_millis()))
        }
        ["use", "exponential"] => {
            choose(store, Some(Who::Exponential)).map_err(|e| format!("save who answers: {e}"))?;
            Ok("Your Assistant in Exponential answers your ARC, from its next turn.".into())
        }
        ["use", agent, account, model] => {
            let agent = crate::kind::parse_agent(agent)?;
            let logins = accounts.usage(agent);
            let login = find(&logins, agent, account)?;
            let model = model.trim();
            use_login(store, Some(accounts), agent, Some(&login.profile_id), Some(model))?;
            Ok(format!(
                "Your ARC talks to {agent} as {} on {model}, from its next turn.",
                login.name
            ))
        }
        _ => Err(format!("arcd agent:\n{USAGE}")),
    }
}

fn find<'a>(logins: &'a [ProfileUsage], agent: CodingAgent, account: &str) -> Result<&'a ProfileUsage, String> {
    let hits: Vec<_> = logins
        .iter()
        .filter(|l| l.profile_id == account || l.name.eq_ignore_ascii_case(account))
        .collect();
    let names = |of: &[&ProfileUsage]| {
        of.iter()
            .map(|l| format!("{} ({})", l.profile_id, l.name))
            .collect::<Vec<_>>()
            .join(", ")
    };
    match hits.as_slice() {
        [one] => Ok(one),
        [] if logins.is_empty() => Err(format!("no {agent} login in Exponential on this computer")),
        [] => Err(format!(
            "no {agent} login `{account}`; there are {}",
            names(&logins.iter().collect::<Vec<_>>())
        )),
        _ => Err(format!(
            "`{account}` names several logins, use the id: {}",
            names(&hits)
        )),
    }
}

/// `assistant`: the person's Assistant answers, on none of these logins.
fn list(accounts: &AccountStore, choice: &Choice, assistant: bool, now_ms: i64) -> String {
    let logins: Vec<_> = CodingAgent::ALL.into_iter().flat_map(|a| accounts.usage(a)).collect();
    let width = logins.iter().map(|l| l.name.chars().count()).max().unwrap_or(0);
    let mut out: Vec<String> = logins
        .iter()
        .map(|l| {
            let picked = !assistant && choice.agent == l.agent && choice.account.as_ref() == Some(&l.profile_id);
            let model = match &choice.model {
                Some(model) if picked => format!("  [{model}]"),
                _ => String::new(),
            };
            format!(
                "{} {:<6}  {}  {:<width$}  {:<15}  {}{model}",
                if picked { "*" } else { " " },
                l.agent.id(),
                l.profile_id,
                l.name,
                health(l),
                usage(l, now_ms),
            )
        })
        .collect();
    if assistant {
        out.push("Your Assistant in Exponential answers your ARC (`arcd agent use` changes it).".into());
        return out.join("\n");
    }
    if out.is_empty() {
        return format!(
            "No Exponential logins on this computer: your ARC talks to {} as its own login.",
            choice.agent
        );
    }
    if choice.account.is_none() {
        out.push(format!(
            "None picked: your ARC talks to {} as the login last used here (`arcd agent use`).",
            choice.agent
        ));
    }
    out.join("\n")
}

fn health(l: &ProfileUsage) -> &'static str {
    match l.health {
        Health::Ok => "ok",
        Health::NeedsRelogin => "needs re-login",
        Health::SignedOut => "signed out",
        Health::Unknown => "not checked yet",
    }
}

fn usage(l: &ProfileUsage, now_ms: i64) -> String {
    let w = &l.windows;
    let part = |name: &str, window: &Window| {
        let percent = window.effective_percent(now_ms);
        let resets = window
            .spent(now_ms)
            .then(|| until(window.resets_at, &chrono::Local::now(), false))
            .flatten()
            .map(|t| format!(" until {t}"))
            .unwrap_or_default();
        format!("{name} {percent} %{resets}")
    };
    let parts: Vec<String> = [("5h", &w.session), ("weekly", &w.weekly)]
        .into_iter()
        .filter_map(|(name, window)| Some(part(name, window.as_ref()?)))
        .chain(w.model.iter().map(|(name, window)| part(name, window)))
        .collect();
    if parts.is_empty() {
        "usage unknown".into()
    } else {
        parts.join(", ")
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use serde_json::{json, Value};

    /// A scratch dir with an account store of claude logins: id, email,
    /// signed in, weekly percent.
    pub(crate) fn logins(name: &str, rows: &[(&str, &str, bool, u8)]) -> (PathBuf, AccountStore) {
        let dir = std::env::temp_dir().join(format!("arcd-accounts-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let root = dir.join("agents/claude");
        let mut cache = serde_json::Map::new();
        for (id, email, signed_in, weekly) in rows {
            std::fs::create_dir_all(root.join(id)).unwrap();
            cache.insert(
                format!("claude:{id}"),
                json!({
                    "account": { "signedIn": signed_in, "email": email },
                    "health": if *signed_in { "ok" } else { "signed_out" },
                    "usage": { "windows": [{ "key": "weekly", "label": "weekly", "percent": weekly,
                        "resetsAt": "2999-01-01T00:00:00Z" }] },
                }),
            );
        }
        let ids: Vec<Value> = rows.iter().map(|r| json!({ "id": r.0 })).collect();
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join("profiles.json"), json!({ "profiles": ids }).to_string()).unwrap();
        std::fs::write(dir.join("agent-usage.json"), Value::Object(cache).to_string()).unwrap();
        (dir.clone(), AccountStore::new(dir))
    }

    #[test]
    fn agent_use_and_list() {
        let rows = [
            ("0000000a", "a@x.at", true, 45),
            ("0000000b", "b@x.at", true, 100),
            ("0000000c", "c@x.at", false, 0),
        ];
        let (dir, accounts) = logins("cli", &rows);
        let store = Store::new(dir.join("arc"));
        let arcd = |line: &str| {
            let args: Vec<String> = line.split_whitespace().map(str::to_string).collect();
            run(&store, CodingAgent::Claude, &accounts, &args)
        };
        assert!(arcd("list").unwrap().contains("None picked"));
        assert_eq!(
            arcd("use claude A@x.at opus").unwrap(),
            "Your ARC talks to claude as a@x.at on opus, from its next turn."
        );
        let picked = Choice {
            agent: CodingAgent::Claude,
            account: Some("0000000a".into()),
            model: Some("opus".into()),
        };
        assert_eq!(Choice::load(&store.file(FILE), CodingAgent::Codex), picked);
        let out = arcd("").unwrap();
        let lines: Vec<&str> = out.lines().collect();
        assert_eq!(
            lines[0],
            "* claude  0000000a  a@x.at  ok               weekly 45 %  [opus]"
        );
        assert!(lines[1].starts_with("  claude  0000000b  b@x.at  ok               weekly 100 % until "));
        assert!(lines[2].contains("c@x.at  signed out"));
        assert_eq!(lines.len(), 3);

        assert!(arcd("use claude d@x.at opus")
            .unwrap_err()
            .contains("0000000a (a@x.at)"));
        assert!(arcd("use claude 0000000b gpt-5").unwrap_err().contains("fable, opus"));
        assert!(arcd("use codex a@x.at gpt-6-sol")
            .unwrap_err()
            .contains("no codex login"));
        assert!(arcd("use claude").is_err());
        assert_eq!(Choice::load(&store.file(FILE), CodingAgent::Claude), picked, "kept");

        arcd("use exponential").unwrap();
        let out = arcd("list").unwrap();
        assert!(!out.contains('*') && !out.contains("None picked"), "{out}");
        assert!(out.lines().last().unwrap().starts_with("Your Assistant in Exponential answers"));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn what_is_left_out_stays_picked() {
        let rows = [("0000000a", "a@x.at", true, 0), ("0000000b", "b@x.at", true, 0)];
        let (dir, accounts) = logins("use-login", &rows);
        let store = Store::new(dir.join("arc"));
        let pick = |agent, account, model| use_login(&store, Some(&accounts), agent, account, model);
        let stored = || {
            let c = Choice::load(&store.file(FILE), CodingAgent::Claude);
            (c.agent, c.account, c.model)
        };
        let of = |agent, account: Option<&str>, model: Option<&str>| {
            (agent, account.map(str::to_string), model.map(str::to_string))
        };
        use CodingAgent::{Claude, Codex};
        pick(Claude, Some("0000000a"), Some("opus")).unwrap();
        pick(Claude, Some("0000000b"), None).unwrap();
        assert_eq!(stored(), of(Claude, Some("0000000b"), Some("opus")));
        pick(Claude, None, Some("sonnet")).unwrap();
        assert_eq!(stored(), of(Claude, Some("0000000b"), Some("sonnet")));
        // Unknown: nothing changes, not even the half that is known.
        choose(&store, Some(Who::Exponential)).unwrap();
        assert!(pick(Claude, Some("0000000c"), Some("opus")).is_err());
        assert!(pick(Claude, Some("0000000a"), Some("gpt-6-sol")).is_err());
        assert!(pick(Codex, Some("0000000a"), None).is_err(), "a Claude login");
        assert!(use_login(&store, None, Claude, Some("0000000a"), None).is_err());
        assert_eq!(stored(), of(Claude, Some("0000000b"), Some("sonnet")));
        assert_eq!(chosen(&store, Claude), Some(Who::Exponential));
        // The other CLI starts with nothing of the first one's.
        pick(Codex, None, Some("gpt-6-sol")).unwrap();
        assert_eq!(stored(), of(Codex, None, Some("gpt-6-sol")));
        assert_eq!(chosen(&store, Claude), Some(Who::Codex));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_conversation_goes_on_only_where_its_login_keeps_it() {
        let (dir, accounts) = logins("resume", &[("0000000a", "a@x.at", true, 0)]);
        std::fs::create_dir_all(dir.join("agents/claude/0000000a/projects/-home")).unwrap();
        std::fs::write(dir.join("agents/claude/0000000a/projects/-home/c1.jsonl"), "").unwrap();
        let day = dir.join("agents/codex/0000000d/sessions/2026/12/15");
        std::fs::create_dir_all(&day).unwrap();
        std::fs::write(day.join("rollout-2026-12-15T00-02-19-c2.jsonl"), "").unwrap();
        std::fs::write(
            dir.join("agents/codex/profiles.json"),
            json!({ "profiles": [{ "id": "0000000d" }] }).to_string(),
        )
        .unwrap();
        let on = |agent, account, id| can_resume(&local(agent, Some("none"), Some(&accounts)), account, id);
        assert!(on(CodingAgent::Claude, Some("0000000a"), "c1"));
        assert!(!on(CodingAgent::Claude, Some("0000000a"), "c2"));
        assert!(on(CodingAgent::Codex, Some("0000000d"), "c2"));
        assert!(!on(CodingAgent::Codex, Some("0000000d"), "c1"));
        // The CLI's own login: its own home, with and without logins of ours.
        profiles::set_test_cli_homes(Some(&dir.join("own")));
        let own = dir.join("own/CLAUDE_CONFIG_DIR/projects/-home");
        std::fs::create_dir_all(&own).unwrap();
        std::fs::write(own.join("c3.jsonl"), "").unwrap();
        for accounts in [Some(&accounts), None] {
            let own = local(CodingAgent::Claude, Some("none"), accounts);
            assert!(can_resume(&own, None, "c3"));
            assert!(!can_resume(&own, None, "c9"), "gone: a new conversation");
        }
        profiles::set_test_cli_homes(None);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_move_in_plain_words() {
        use chrono::{FixedOffset, TimeZone};
        let now = FixedOffset::east_opt(3600).unwrap().with_ymd_and_hms(2026, 12, 22, 16, 40, 0).unwrap();
        let at_20 = Some(now.timestamp_millis() + 200 * 60_000);
        let say = |agent, why, lang| Moved { agent, why }.say_at(lang, &now);
        use CodingAgent::{Claude, Codex};
        for (agent, why, en, de) in [
            (
                Claude,
                Why::SignedOut,
                "Your Claude account is signed out, so I'm using another one.",
                "Dein Claude-Konto ist abgemeldet, ich nutze ein anderes.",
            ),
            (
                Claude,
                Why::OutOfQuota(at_20),
                "Your Claude account has reached its limit until 20:00, so I'm using another one.",
                "Dein Claude-Konto hat sein Limit bis 20:00 Uhr erreicht, ich nutze ein anderes.",
            ),
            (
                Codex,
                Why::OutOfQuota(None),
                "Your Codex account has reached its limit, so I'm using another one.",
                "Dein Codex-Konto hat sein Limit erreicht, ich nutze ein anderes.",
            ),
        ] {
            assert_eq!(say(agent, why, Lang::En), en);
            assert_eq!(say(agent, why, Lang::De), de);
        }
    }

    /// A real move between two logins with addresses says none of them.
    #[cfg(unix)]
    #[test]
    fn a_move_says_no_address() {
        use std::os::unix::fs::PermissionsExt;
        let rows = [
            ("0000000a", "a@x.at", true, 0),
            ("0000000b", "b@x.at", true, 100),
            ("0000000c", "c@x.at", false, 0),
        ];
        let (dir, store) = logins("no-address", &rows);
        let program = dir.join("claude");
        std::fs::write(&program, "#!/bin/sh\necho '{\"loggedIn\":true}'\n").unwrap();
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
        let local = local(CodingAgent::Claude, program.to_str(), Some(&store));
        let moved = |account: &str| {
            let choice = Choice {
                agent: CodingAgent::Claude,
                account: Some(account.into()),
                model: None,
            };
            let login = pick(&local, &choice).unwrap();
            assert_eq!(login.account.as_deref(), Some("0000000a"));
            login.moved.unwrap()
        };
        let (spent, out) = (moved("0000000b"), moved("0000000c"));
        assert!(matches!(spent.why, Why::OutOfQuota(Some(_))));
        assert_eq!(out.why, Why::SignedOut);
        for moved in [spent, out] {
            for said in [moved.say(Lang::En), moved.say(Lang::De), format!("{moved:?}")] {
                assert!(!said.contains('@') && !said.contains("x.at"), "{said}");
            }
        }
        std::fs::remove_dir_all(dir).unwrap();
    }
}
