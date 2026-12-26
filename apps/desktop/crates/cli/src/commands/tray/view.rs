//! What the tray app shows for the state this computer is in: which of its
//! screens (`ui/package.json`) and the words in it. Pure.

use backend_arc::answers::{Info, State, Voice, Who};
use serde_json::{json, Value};

/// Where the setup window is.
#[derive(Debug, Clone, PartialEq)]
pub enum Setup {
    /// The code on the screen: its web link and the ticket to copy.
    /// `replaces`: a phone is connected already and loses this computer.
    Scan { link: String, ticket: String, replaces: bool },
    Compare { code: String },
    Connecting { title: String },
    /// Whatever the one who answers still needs; `offered` = only Claude and
    /// Codex are to choose from (the phone said: this computer).
    Steps { offered: Offered, browser: Option<Browser> },
    /// Since then (unix s) an answer means it works.
    Hello { since: u64 },
    Works,
    /// Nothing went through: what. `connect`: trying again starts over.
    Trouble { title: String, line: &'static str, connect: bool },
    Remove,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Offered {
    All,
    Clis,
}

/// The phone that scanned signs this computer in to Exponential (#ARC-44).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Phone {
    /// It doesn't: the person signs in here.
    #[default]
    None,
    /// It scanned a moment ago and may be about to.
    Soon,
    /// The person confirms it there.
    Confirm,
    /// It didn't work.
    Failed,
}

/// A sign-in that runs in the browser.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Browser {
    Exponential,
    /// `installing`: the program comes first.
    Agent { who: Who, installing: bool },
}

pub fn name(who: Who) -> &'static str {
    match who {
        Who::Exponential => "Exponential",
        Who::Claude => "Claude",
        Who::Codex => "Codex",
    }
}

/// The account's name, where [`name`] is the program's.
fn account(who: Who) -> &'static str {
    match who {
        Who::Codex => "ChatGPT",
        who => name(who),
    }
}

fn icon(who: Who) -> &'static str {
    match who {
        Who::Exponential => "logo",
        Who::Claude => "brand-claude",
        Who::Codex => "brand-codex",
    }
}

pub fn state(info: &Info, who: Who) -> &State {
    info.options.iter().find(|(w, _)| *w == who).map_or(&State::SignIn, |(_, state)| state)
}

/// What a row says about its state.
fn word(state: &State) -> &'static str {
    match state {
        State::Ready => "",
        State::Starting => "Starting…",
        State::SignIn | State::AgentSignIn => "Sign in",
        State::Approve(_) => "Approve",
    }
}

fn screen(name: &str, data: Value) -> Value {
    json!({"screen": name, "data": data})
}

fn connecting(title: &str) -> Value {
    screen("connecting", json!({"title": title}))
}

/// The setup window; `None` from [`Info`] = not known yet.
pub fn setup(setup: &Setup, info: Option<&Info>, phone: Phone) -> Value {
    match setup {
        Setup::Scan { link, ticket, replaces } => screen(
            "scan",
            json!({"link": link, "ticket": ticket, "title": if *replaces { "Scan this with your new phone" } else { "Scan this with your phone" }, "replaces": replaces}),
        ),
        Setup::Compare { code } => screen("compare", json!({"code": code})),
        Setup::Connecting { title } => connecting(title),
        Setup::Steps { offered, browser } => match info {
            Some(info) => step(info, *offered, *browser, phone),
            None => connecting("One moment…"),
        },
        Setup::Hello { .. } => screen("hello", json!({})),
        Setup::Works => screen("works", json!({})),
        Setup::Trouble { title, line, .. } => screen(
            "trouble",
            json!({"title": title, "line": line, "button": "Try again", "later": "Later"}),
        ),
        Setup::Remove => screen(
            "trouble",
            json!({"title": "Remove this computer?", "line": "Your ARC no longer gets answers from it.", "button": "Remove", "later": "Cancel"}),
        ),
    }
}

fn step(info: &Info, offered: Offered, browser: Option<Browser>, phone: Phone) -> Value {
    let Some(who) = info.who else {
        return match offered {
            Offered::Clis if Who::ALL[1..].iter().all(|who| state(info, *who) != &State::Ready) => agents(browser),
            Offered::Clis => choose(info, &[Who::Claude, Who::Codex]),
            Offered::All => choose(info, &Who::ALL),
        };
    };
    match state(info, who) {
        State::Starting => connecting(&format!("Starting {}…", name(who))),
        State::Approve(code) => screen("approve", json!({"code": code})),
        State::SignIn if who == Who::Exponential => {
            let running = browser == Some(Browser::Exponential);
            let (title, line, button) = match phone {
                _ if running => (SIGN_IN, "Finish in your browser, then come back here.", "Open again"),
                Phone::Soon => return connecting("One moment…"),
                Phone::Confirm => ("Confirm on your phone", "This computer then signs in by itself.", "Sign in here instead"),
                Phone::Failed => (SIGN_IN, "That didn’t work on your phone. You can sign in here instead.", "Sign in"),
                Phone::None => (SIGN_IN, "Your browser opens. Come back here when you’re done.", "Sign in"),
            };
            let waits = !running && phone == Phone::Confirm;
            screen("exponential", json!({"title": title, "line": line, "waits": waits, "button": button, "asks": !waits}))
        }
        State::SignIn | State::AgentSignIn => agents(browser),
        State::Ready => voice(info.voice),
    }
}

/// Whether everything the one who answers needs is there.
pub fn ready(info: &Info) -> bool {
    info.who.is_some_and(|who| state(info, who) == &State::Ready) && !matches!(info.voice, Voice::Loading(_))
}

const SIGN_IN: &str = "Sign in to Exponential";

fn voice(voice: Voice) -> Value {
    let percent = if let Voice::Loading(percent) = voice { percent } else { None };
    let text = percent.map_or_else(|| "Getting voice ready…".to_string(), |percent| format!("Getting voice ready… {percent}%"));
    screen("voice", json!({"percent": percent.unwrap_or(0), "text": text}))
}

fn agents(browser: Option<Browser>) -> Value {
    let word = |row: Who| match browser {
        Some(Browser::Agent { who, installing: true }) if who == row => "Installing…",
        Some(Browser::Agent { who, installing: false }) if who == row => "In your browser…",
        _ => "Sign in",
    };
    screen(
        "agent",
        json!({"title": "Sign in to Claude or ChatGPT", "claude": word(Who::Claude), "codex": word(Who::Codex)}),
    )
}

fn choose(info: &Info, offered: &[Who]) -> Value {
    let options: Vec<Value> = offered
        .iter()
        .map(|who| json!({"who": who.id(), "title": name(*who), "detail": "", "value": word(state(info, *who)), "icon": icon(*who)}))
        .collect();
    screen("choose", json!({"options": options}))
}

/// What the popup says besides [`Info`].
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Computer {
    pub name: String,
    pub version: String,
    /// An ARC was connected here.
    pub paired: bool,
    /// The service runs.
    pub running: bool,
    /// Name, and the phone it comes through while it is connected.
    pub arcs: Vec<(String, Option<String>)>,
    /// Name, and whether it was here a moment ago.
    pub phones: Vec<(String, bool)>,
    /// The signed-in addresses, by [`Who::id`].
    pub emails: std::collections::BTreeMap<String, String>,
    pub auto_update: bool,
}

/// What stands between the person and an answer.
struct Need {
    title: String,
    line: &'static str,
    button: String,
}

fn need(computer: &Computer, info: Option<&Info>) -> Option<Need> {
    let need = |title: &str, line, button: &str| Some(Need { title: title.into(), line, button: button.into() });
    if !computer.paired {
        return None;
    }
    if !computer.running {
        return need("ARC isn’t running", "Your ARC can’t answer until it runs.", "Start");
    }
    let info = info?;
    let Some(who) = info.who else { return need("Who should answer?", "", "Choose") };
    match state(info, who) {
        State::Ready | State::Starting => None,
        State::Approve(_) => need("Approve this computer", "Exponential waits for it.", "Show the code"),
        State::AgentSignIn => need("Claude and ChatGPT are signed out", "Exponential needs one of them to answer.", "Sign in"),
        State::SignIn => need(&format!("{} is signed out", account(who)), "Your ARC can’t answer until you sign in.", &format!("Sign in to {}", account(who))),
    }
}

pub fn tray(computer: &Computer, info: Option<&Info>) -> Value {
    let need = need(computer, info);
    let status = match (computer.paired, &need, info) {
        (false, ..) => "No ARC yet",
        (_, Some(_), _) => "Needs you",
        (_, None, None) => "Starting…",
        (_, None, Some(info)) if ready(info) => "Ready",
        _ => "Getting ready",
    };
    let email = |who: &str| computer.emails.get(who).cloned().unwrap_or_default();
    let options: Vec<Value> = info.map_or_else(Vec::new, |info| {
        let row = |(who, state): &(Who, State)| {
            let id = who.id();
            json!({"id": id, "title": name(*who), "detail": email(id), "value": word(state), "icon": icon(*who), "selected": info.who == Some(*who)})
        };
        info.options.iter().map(row).collect()
    });
    let arcs: Vec<Value> = computer
        .arcs
        .iter()
        .map(|(name, via)| {
            let detail = via.as_ref().map(|phone| format!("Through {phone}")).unwrap_or_default();
            json!({"id": name, "title": name, "detail": detail, "value": if via.is_some() { "Connected" } else { "Not here" }, "icon": "ui-circle"})
        })
        .collect();
    let phones: Vec<Value> = computer
        .phones
        .iter()
        .map(|(name, here)| json!({"id": name, "title": name, "detail": "", "value": if *here { "Online" } else { "Offline" }, "icon": "smartphone"}))
        .collect();
    let exponential = email(Who::Exponential.id());
    let accounts = !computer.paired && !exponential.is_empty();
    let mood = if !computer.paired || (computer.paired && !computer.running) { "asleep" } else { "idle" };
    // Not signed in = no row, rather than an empty one nobody sees.
    let accounts: Vec<Value> = if accounts {
        vec![json!({"id": "exponential", "title": "Exponential", "detail": exponential, "value": if computer.running { "Running" } else { "" }, "icon": "logo"})]
    } else {
        Vec::new()
    };
    json!({
        "pip": format!("asset:pip-{mood}"),
        "name": computer.name,
        "status": status,
        "need": {
            "show": need.is_some(),
            "title": need.as_ref().map(|need| need.title.as_str()).unwrap_or_default(),
            "hasLine": need.as_ref().is_some_and(|need| !need.line.is_empty()),
            "line": need.as_ref().map(|need| need.line).unwrap_or_default(),
            "button": need.as_ref().map(|need| need.button.as_str()).unwrap_or_default(),
        },
        "noArc": !computer.paired,
        "hasArc": computer.paired,
        "hasArcs": !arcs.is_empty(),
        "arcs": arcs,
        "hasPhones": !phones.is_empty(),
        "phones": phones,
        "hasOptions": !options.is_empty(),
        "options": options,
        "hasAccounts": !accounts.is_empty(),
        "accounts": accounts,
    })
}

pub fn settings(computer: &Computer, info: Option<&Info>) -> Value {
    let voice = match info.map(|info| info.voice) {
        Some(Voice::Ready) => "Ready".to_string(),
        Some(Voice::Loading(Some(percent))) => format!("{percent}%"),
        Some(Voice::Loading(None)) => "Getting ready".to_string(),
        Some(Voice::Unavailable) => "Off".to_string(),
        None => "—".to_string(),
    };
    let email = computer.emails.get(Who::Exponential.id()).cloned().unwrap_or_default();
    json!({"autoUpdate": computer.auto_update, "version": computer.version, "voice": voice, "paired": computer.paired, "signedIn": !email.is_empty(), "email": email})
}

#[cfg(test)]
mod tests {
    use super::*;

    fn info(who: Option<Who>, states: [State; 3]) -> Info {
        Info { who, voice: Voice::Ready, options: Who::ALL.into_iter().zip(states).collect(), picked: None, key: None }
    }

    fn shown(info: &Info, offered: Offered) -> String {
        setup(&Setup::Steps { offered, browser: None }, Some(info), Phone::None)["screen"].as_str().unwrap().to_string()
    }

    #[test]
    fn the_steps_follow_whoever_was_chosen() {
        use State::*;
        let exponential = |state| info(Some(Who::Exponential), [state, SignIn, SignIn]);
        assert_eq!(shown(&exponential(SignIn), Offered::All), "exponential");
        assert_eq!(shown(&exponential(Starting), Offered::All), "connecting");
        assert_eq!(shown(&exponential(Approve("AB".into())), Offered::All), "approve");
        assert_eq!(shown(&exponential(AgentSignIn), Offered::All), "agent");
        assert_eq!(shown(&exponential(Ready), Offered::All), "voice");
        assert_eq!(shown(&info(Some(Who::Codex), [SignIn, Ready, SignIn]), Offered::All), "agent");
        assert_eq!(shown(&info(Some(Who::Claude), [SignIn, Ready, SignIn]), Offered::All), "voice");
    }

    #[test]
    fn the_phone_signs_in_or_the_browser_does() {
        use State::*;
        let shown = |state, browser, phone| {
            let info = info(Some(Who::Exponential), [state, SignIn, Ready]);
            let shown = setup(&Setup::Steps { offered: Offered::All, browser }, Some(&info), phone);
            (shown["screen"].as_str().unwrap().to_string(), shown["data"]["title"].as_str().unwrap_or_default().to_string(), shown["data"]["button"].as_str().unwrap_or_default().to_string())
        };
        let is = |screen: &str, title: &str, button: &str| (screen.to_string(), title.to_string(), button.to_string());
        assert_eq!(shown(SignIn, None, Phone::Soon), is("connecting", "One moment…", ""));
        assert_eq!(shown(SignIn, None, Phone::Confirm), is("exponential", "Confirm on your phone", "Sign in here instead"));
        // An app too old never asks; one that fails leaves today's way.
        for phone in [Phone::None, Phone::Failed] {
            assert_eq!(shown(SignIn, None, phone), is("exponential", SIGN_IN, "Sign in"));
        }
        assert_eq!(shown(SignIn, Some(Browser::Exponential), Phone::Confirm), is("exponential", SIGN_IN, "Open again"));
        assert_eq!(shown(Ready, None, Phone::Confirm).0, "voice");
    }

    #[test]
    fn a_new_phone_is_told_what_it_replaces() {
        let scan = |replaces| setup(&Setup::Scan { link: "l".into(), ticket: "t".into(), replaces }, None, Phone::None)["data"]["replaces"].clone();
        assert_eq!((scan(true), scan(false)), (json!(true), json!(false)));
    }

    #[test]
    fn nobody_chosen_yet() {
        use State::*;
        let none = info(None, [SignIn, SignIn, SignIn]);
        // "This computer" on the phone, nobody signed in here: sign in first.
        assert_eq!(shown(&none, Offered::Clis), "agent");
        let options = |info: &Info, offered| setup(&Setup::Steps { offered, browser: None }, Some(info), Phone::None)["data"]["options"].as_array().unwrap().len();
        assert_eq!(options(&none, Offered::All), 3);
        assert_eq!(options(&info(None, [SignIn, Ready, Ready]), Offered::Clis), 2);
    }

    #[test]
    fn ready_needs_the_voice_too() {
        use State::*;
        let mut there = info(Some(Who::Claude), [SignIn, Ready, SignIn]);
        assert!(ready(&there));
        there.voice = Voice::Loading(Some(42));
        assert!(!ready(&there));
        assert_eq!(setup(&Setup::Steps { offered: Offered::All, browser: None }, Some(&there), Phone::None)["data"]["text"], "Getting voice ready… 42%");
        there.voice = Voice::Unavailable;
        assert!(ready(&there), "the ARC shows the answer as text");
    }

    #[test]
    fn the_popup_asks_only_for_what_the_chosen_one_needs() {
        use State::*;
        let computer = Computer { paired: true, running: true, ..Default::default() };
        let claude_out = info(Some(Who::Exponential), [Ready, SignIn, Ready]);
        assert_eq!(tray(&computer, Some(&claude_out))["need"]["show"], false);
        let shown = tray(&computer, Some(&info(Some(Who::Exponential), [AgentSignIn, SignIn, SignIn])));
        assert_eq!((shown["status"].as_str(), shown["need"]["line"].as_str()), (Some("Needs you"), Some("Exponential needs one of them to answer.")));
        let codex = tray(&computer, Some(&info(Some(Who::Codex), [Ready, Ready, SignIn])));
        assert_eq!(codex["need"]["button"], "Sign in to ChatGPT");
        let stopped = tray(&Computer { running: false, ..computer.clone() }, None);
        assert_eq!(stopped["need"]["button"], "Start");
    }

    #[test]
    fn exponential_is_there_once() {
        let emails = [("exponential".to_string(), "anna@example.com".to_string())].into();
        let alone = Computer { emails, running: true, ..Default::default() };
        let shown = tray(&alone, None);
        assert_eq!((shown["noArc"].as_bool(), shown["hasAccounts"].as_bool()), (Some(true), Some(true)));
        let paired = tray(&Computer { paired: true, ..alone }, None);
        assert_eq!(paired["hasAccounts"], false);
    }
}
