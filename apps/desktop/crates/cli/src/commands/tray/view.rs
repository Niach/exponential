//! What the tray app shows for the state this computer is in: which of its
//! screens (`ui/package.json`) and the words in it. Pure.

use backend_arc::answers::{Info, Speaks, State, Voice, Who};
use etalk_crispasr::windows_parts::Missing;
use serde_json::{json, Value};

/// Where the setup window is.
#[derive(Debug, Clone, PartialEq)]
pub enum Setup {
    /// Before the first step where voice doesn't exist: go on for text?
    NoVoice,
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
    /// Signed out here, but not all of it on the server: what to do.
    Left(api::users::Left),
    /// "Manage connected devices"; `back` = the screen it was opened on.
    Devices { back: Box<Setup> },
    /// "Remove this computer", asked once more. `leave` = signs out as well,
    /// only once the person ticked it.
    Remove { failed: bool, leave: bool },
    /// "Disconnect" beside a phone, asked once more. `others` = more phones
    /// use this computer; `back` = where Cancel leads.
    Disconnect { phone: String, others: bool, failed: bool, leave: bool, back: Option<Box<Setup>> },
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
        Who::Exponential => "brand-exponential",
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

/// How many phones the setup window has room for; Settings lists them all.
const ROOM: usize = 2;
/// The same where nothing else is on the screen.
const DEVICES_ROOM: usize = 5;

/// A phone's name of more characters may need a second line beside its button.
const ONE_LINE: usize = 20;

/// Who may use this computer, each with its way out: the phones, then the
/// Exponential account that is signed in here.
fn connected(computer: &Computer) -> Vec<Value> {
    // A name is never cut, its end may be what tells two phones apart: a long
    // one takes the line that only says "Phone".
    let phone = |phone: &Connected| {
        let short = phone.name.chars().count() <= ONE_LINE;
        json!({"id": phone.id, "what": "phone", "title": phone.name, "detail": if short { "Phone" } else { "" }, "hasDetail": short, "icon": "smartphone", "button": "Disconnect"})
    };
    let mut rows: Vec<Value> = computer.phones.iter().map(phone).collect();
    if let Some(email) = computer.emails.get(Who::Exponential.id()).filter(|email| !email.is_empty()) {
        rows.push(json!({"id": "exponential", "what": "account", "title": "Exponential", "detail": email, "hasDetail": true, "icon": "brand-exponential", "button": "Sign out"}));
    }
    rows
}

/// `data` with [`connected`], for as many phones as there is room.
fn with_connected(mut data: Value, computer: &Computer, room: usize) -> Value {
    let computer = Computer { phones: computer.phones.iter().take(room).cloned().collect(), ..computer.clone() };
    let rows = connected(&computer);
    data["hasConnected"] = json!(!rows.is_empty());
    data["connected"] = json!(rows);
    data
}

/// The setup window; `None` from [`Info`] = not known yet. Once a phone is
/// connected, every screen says which, and which account is signed in; the
/// ones that wait for another device lead there ([`Setup::Devices`]).
pub fn setup(setup: &Setup, info: Option<&Info>, phone: Phone, computer: &Computer) -> Value {
    let mut shown = shown(setup, info, phone, computer);
    // No `_` here: a new screen has to say.
    let room = match setup {
        // No phone is connected yet, or this is about sending it away.
        Setup::NoVoice | Setup::Scan { .. } | Setup::Compare { .. } | Setup::Connecting { .. } | Setup::Remove { .. } | Setup::Disconnect { .. } => return shown,
        Setup::Steps { .. } | Setup::Hello { .. } | Setup::Works => ROOM,
        Setup::Devices { .. } => DEVICES_ROOM,
        Setup::Trouble { .. } | Setup::Left(_) => 1,
    };
    // While another device is to confirm, they are one press away: nothing beside
    // the wait ends the connection.
    if shown["data"]["waits"] == true {
        shown["data"]["manages"] = json!(!connected(computer).is_empty());
        return shown;
    }
    shown["data"] = with_connected(shown["data"].take(), computer, room);
    shown
}

fn shown(setup: &Setup, info: Option<&Info>, phone: Phone, computer: &Computer) -> Value {
    match setup {
        Setup::NoVoice => {
            let (title, line) = no_voice();
            screen("trouble", json!({"title": title, "line": line, "button": "Continue with text", "hasLater": true, "later": "Cancel"}))
        }
        Setup::Scan { link, ticket, replaces } => screen(
            "scan",
            json!({"link": link, "ticket": ticket, "title": if *replaces { "Scan this with your new phone" } else { "Scan this with your phone" }, "replaces": replaces}),
        ),
        Setup::Compare { code } => screen("compare", json!({"code": code})),
        Setup::Connecting { title } => connecting(title),
        Setup::Steps { offered, browser } => match info {
            Some(info) => step(info, *offered, *browser, phone, computer),
            None => connecting("One moment…"),
        },
        Setup::Hello { .. } => screen("hello", speaking(info)),
        Setup::Works => screen("works", speaking(info)),
        Setup::Trouble { title, line, .. } => screen(
            "trouble",
            json!({"title": title, "line": line, "button": "Try again", "hasLater": true, "later": "Later"}),
        ),
        Setup::Left((title, line)) => screen("trouble", json!({"title": title, "line": line, "button": "OK", "hasLater": false, "later": ""})),
        Setup::Devices { .. } => screen("devices", json!({})),
        Setup::Remove { failed, leave } => {
            let (title, line) = if *failed { ("Couldn’t remove this computer", "Your ARC can still get answers from it.") } else { ("Remove this computer?", STOPS) };
            question(computer, title.into(), line, ("Remove", "Remove this computer"), *leave)
        }
        Setup::Disconnect { phone, others, failed, leave, .. } => {
            let (title, line) = match (failed, others) {
                (true, _) => (format!("Couldn’t disconnect {phone}"), "It can still use this computer."),
                (_, true) => (format!("Disconnect {phone}?"), "Your other phones and your ARC lose this computer too."),
                _ => (format!("Disconnect {phone}?"), STOPS),
            };
            question(computer, title, line, ("Disconnect", "Disconnect"), *leave)
        }
    }
}

/// Why a computer that hears doesn't speak yet.
pub fn speaks(info: &Info) -> Option<String> {
    match (&info.voice, &info.speaks) {
        (Voice::Ready, Speaks::Coming { percent, bytes }) => {
            Some(format!("Your ARC speaks once its voice is here: {percent}% of {:.1}\u{a0}GB", *bytes as f64 / 1e9))
        }
        (Voice::Ready, Speaks::NoRoom(need)) => Some(format!("Your ARC needs {need} of free space to speak.")),
        _ => None,
    }
}

fn speaking(info: Option<&Info>) -> Value {
    let line = info.and_then(speaks);
    json!({"hasSpeaks": line.is_some(), "speaks": line.unwrap_or_default()})
}

const STOPS: &str = "Your ARC will stop getting answers from this computer.";
const LISTED: &str = "This computer will still appear in Exponential’s device list.";
const STAYS: &str = "Stays signed in. This account can still use this computer.";

/// Asks before a pairing ends. The account that is signed in here doesn't go
/// with it, however it came here: signing out is a tick of its own. `does` =
/// the word, and the whole button.
fn question(computer: &Computer, title: String, line: &str, does: (&str, &str), leave: bool) -> Value {
    let email = computer.emails.get(Who::Exponential.id()).filter(|email| !email.is_empty());
    let leave = leave && email.is_some();
    let button = if leave { format!("{} and sign out", does.0) } else { does.1.to_string() };
    // Also somebody else's, whose phone signed this computer in.
    let listed = if email.is_some() && !leave { STAYS } else { LISTED };
    screen(
        "disconnect",
        json!({"title": title, "line": line, "hasAccount": email.is_some(), "account": email.map_or("", String::as_str), "listed": listed, "signOut": leave, "button": button}),
    )
}

/// Where the person confirms: on the one phone there is, by its name.
fn confirm_on(computer: &Computer) -> String {
    let on = match computer.phones.as_slice() {
        [phone] => format!(" on {}", phone.name),
        _ => String::new(),
    };
    format!("Open the ARC app{on} and approve sign-in for this computer.")
}

fn step(info: &Info, offered: Offered, browser: Option<Browser>, phone: Phone, computer: &Computer) -> Value {
    let Some(who) = info.who else {
        return match offered {
            Offered::Clis if Who::ALL[1..].iter().all(|who| state(info, *who) != &State::Ready) => agents(browser),
            Offered::Clis => choose(info, &[Who::Claude, Who::Codex]),
            Offered::All => choose(info, &Who::ALL),
        };
    };
    match state(info, who) {
        State::Starting => connecting(&format!("Starting {}…", name(who))),
        State::Approve(code) => screen("approve", json!({"code": code, "waits": true, "manages": false})),
        // The account is listed already, `info` is a moment behind.
        State::SignIn if who == Who::Exponential && computer.emails.contains_key(who.id()) => connecting("One moment…"),
        State::SignIn if who == Who::Exponential => {
            let running = browser == Some(Browser::Exponential);
            let (title, line, button) = match phone {
                _ if running => (SIGN_IN, "Finish in your browser, then come back here.".into(), "Open again"),
                Phone::Soon => return connecting("One moment…"),
                Phone::Confirm => ("Confirm on your phone", confirm_on(computer), "Sign in here instead"),
                Phone::Failed => (SIGN_IN, "That didn’t work on your phone. You can sign in here instead.".into(), "Sign in"),
                Phone::None => (SIGN_IN, "Your browser opens. Come back here when you’re done.".into(), "Sign in"),
            };
            let waits = !running && phone == Phone::Confirm;
            screen("exponential", json!({"title": title, "line": line, "waits": waits, "manages": false, "button": button, "asks": !waits}))
        }
        State::SignIn | State::AgentSignIn => agents(browser),
        State::Ready => voice(info),
    }
}

/// Whether everything the one who answers needs is there.
pub fn ready(info: &Info) -> bool {
    info.who.is_some_and(|who| state(info, who) == &State::Ready) && !matches!(info.voice, Voice::Loading(_)) && !hearing_failed(info.voice, possible())
}

const SIGN_IN: &str = "Sign in to Exponential";

pub const DEAF: &str = "This computer can’t hear yet";
const CANNOT_HEAR: &str = "Can’t hear yet";
const INSTALL: &str = "Install";
const OPEN_SETTINGS: &str = "Open settings";

/// The page behind [`INSTALL`] and [`OPEN_SETTINGS`]: a part of Windows is all
/// that is missing, and only the person can install it.
pub fn get_part(info: Option<&Info>) -> Option<&'static str> {
    let info = info.filter(|info| cannot_hear(info))?;
    if let Speaks::Needs(missing) = &info.speaks { Some(missing.link()) } else { None }
}

/// Everybody is signed in, only hearing is missing.
fn cannot_hear(info: &Info) -> bool {
    hearing_failed(info.voice, possible()) && info.who.is_some_and(|who| state(info, who) == &State::Ready)
}

/// Where voice can't exist the person knew before ([`Setup::NoVoice`]): it
/// is no failure, the ARC shows text.
fn hearing_failed(voice: Voice, possible: bool) -> bool {
    voice == Voice::Deaf && possible
}

/// Whether voice exists for this kind of computer at all.
pub fn possible() -> bool {
    etalk_crispasr::platform::any_runtime()
}

/// What an ARC on a computer without voice comes to: its title and line.
pub fn no_voice() -> (String, &'static str) {
    let this = if cfg!(target_os = "macos") { "Mac" } else { "computer" };
    (format!("Talking to your ARC doesn’t work on this {this}"), "You need a Mac with Apple silicon, or a Windows or Linux computer.")
}

fn voice(info: &Info) -> Value {
    let voice = info.voice;
    if hearing_failed(voice, possible()) {
        let (line, button) = match &info.speaks {
            Speaks::NoRoom(need) => (format!("Voice needs {need} of free space. Make room, then try again."), "Try again"),
            Speaks::Needs(Missing::VisualCpp) => ("To hear you, ARC needs a free part from Microsoft (Visual C++). Install it, then come back here.".into(), INSTALL),
            Speaks::Needs(Missing::MediaFeatures) => ("To hear you, ARC needs Windows’ Media Feature Pack. Add it under Optional features, then restart this computer.".into(), OPEN_SETTINGS),
            _ => ("Voice didn’t load. Check your internet connection, then try again.".into(), "Try again"),
        };
        return screen("trouble", json!({"title": DEAF, "line": line, "button": button, "hasLater": true, "later": "Later"}));
    }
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

/// A phone that may use this computer.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Connected {
    pub id: String,
    /// Its own words, made plain (`device_registry::shown_name`).
    pub name: String,
    /// It was here a moment ago.
    pub online: bool,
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
    pub phones: Vec<Connected>,
    /// The signed-in addresses, by [`Who::id`].
    pub emails: std::collections::BTreeMap<String, String>,
    /// Signed out a moment ago, on this page.
    pub signed_out: bool,
    pub auto_update: bool,
    /// "Run in the background"; `None` = no service here yet.
    pub background: Option<bool>,
    /// Quit here also stops the service, and with it the answers to the ARC.
    pub quit_stops_arc: bool,
    /// arcOS: the service is the computer's own, with Settings of its own.
    pub arcos: bool,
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
        State::Ready if cannot_hear(info) => {
            let (line, button) = match info.speaks {
                Speaks::NoRoom(_) => ("There isn’t enough free space.", "Try again"),
                Speaks::Needs(Missing::VisualCpp) => ("A part from Microsoft is missing.", INSTALL),
                Speaks::Needs(Missing::MediaFeatures) => ("Windows’ Media Feature Pack is missing.", OPEN_SETTINGS),
                _ => ("Voice didn’t load.", "Try again"),
            };
            need(DEAF, line, button)
        }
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
        .map(|phone| json!({"id": phone.id, "title": phone.name, "detail": "", "value": if phone.online { "Online" } else { "Offline" }, "icon": "smartphone"}))
        .collect();
    let exponential = email(Who::Exponential.id());
    let accounts = !computer.paired && !exponential.is_empty();
    let mood = if !computer.paired || (computer.paired && !computer.running) { "asleep" } else { "idle" };
    // Not signed in = no row, rather than an empty one nobody sees.
    let accounts: Vec<Value> = if accounts {
        vec![json!({"id": "exponential", "title": "Exponential", "detail": exponential, "value": if computer.running { "Running" } else { "" }, "icon": "brand-exponential"})]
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
        "hasSpeaks": need.is_none() && computer.running && info.is_some_and(|info| speaks(info).is_some()),
        "speaks": info.and_then(speaks).unwrap_or_default(),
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

/// Under Quit.
const QUIT_HINT: &str = "Also stops ARC on this computer";

pub fn settings(computer: &Computer, info: Option<&Info>) -> Value {
    let voice = match info.map(|info| info.voice) {
        Some(Voice::Ready) => "Ready".to_string(),
        Some(Voice::Loading(Some(percent))) => format!("{percent}%"),
        Some(Voice::Loading(None)) => "Getting ready".to_string(),
        Some(Voice::Unavailable) => "Off".to_string(),
        Some(voice @ Voice::Deaf) if hearing_failed(voice, possible()) => CANNOT_HEAR.to_string(),
        Some(Voice::Deaf) => "Not available".to_string(),
        None => "—".to_string(),
    };
    let connected = connected(computer);
    json!({"background": computer.background.unwrap_or(false), "hasBackground": computer.background.is_some() && !computer.arcos, "hasService": !computer.arcos, "autoUpdate": computer.auto_update, "version": computer.version, "voice": voice, "paired": computer.paired, "unpaired": !computer.paired && !computer.arcos, "hasConnected": !connected.is_empty(), "connected": connected, "quitHint": if computer.quit_stops_arc { QUIT_HINT } else { "" }, "signedOut": computer.signed_out, "listed": api::users::SIGNED_OUT.1})
}

/// #EXP-2939: this computer's CI and voice agent, beside [`Computer`].
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Exponential {
    /// `None` = this computer can't run CI.
    pub ci: Option<runner::ci_switch::Ci>,
    /// What the app says of the voice agent; `Null` = not set up, `None` =
    /// no app here to have one.
    pub voice: Option<Value>,
}

const NOT_SET_UP: &str = "Not set up";

fn jobs(count: usize) -> String {
    if count == 1 { "1 job".into() } else { format!("{count} jobs") }
}

/// The tray's first page on a computer with Exponential: a row each for CI,
/// the voice agent and the ARC.
pub fn home(computer: &Computer, info: Option<&Info>, exponential: &Exponential) -> Value {
    // `on`: `None` = no switch, the row leads somewhere.
    let row = |id: &str, icon: &str, title: &str, state: String, on: Option<bool>| {
        json!({"id": id, "icon": icon, "title": title, "state": state, "hasSwitch": on.is_some(), "on": on.unwrap_or(false), "leads": on.is_none()})
    };
    let mut rows = Vec::new();
    let mut works = false;
    if let Some(ci) = exponential.ci {
        let state = match (ci.on, ci.off, ci.jobs) {
            (true, _, _) if !ci.running => "Not running".into(),
            (true, _, 0) => "Ready".into(),
            (true, _, count) => format!("Running {}", jobs(count)),
            (false, true, 0) => "Off · Checks no new pushes".into(),
            (false, true, count) => format!("Off · Finishing {}", jobs(count)),
            (false, false, _) => NOT_SET_UP.into(),
        };
        works |= (ci.on || ci.jobs > 0) && ci.running;
        rows.push(row("ci", "nav-ci", "CI runner", state, (ci.on || ci.off).then_some(ci.on)));
    }
    if let Some(voice) = &exponential.voice {
        let on = voice["on"].as_bool();
        works |= on == Some(true);
        rows.push(row("voice", "mic", "Voice agent", voice["line"].as_str().unwrap_or(NOT_SET_UP).into(), on));
    }
    let need = need(computer, info);
    let answers = computer.paired && need.is_none() && info.is_some_and(ready);
    let arc = match (&need, computer.arcs.as_slice()) {
        _ if !computer.paired => NOT_SET_UP.into(),
        (Some(need), _) => need.title.clone(),
        _ if !answers => "Getting ready".into(),
        (None, []) => "Ready".into(),
        (None, [(name, _)]) => format!("Answering {name}"),
        (None, arcs) => format!("Answering {} ARCs", arcs.len()),
    };
    works |= answers;
    rows.push(row("arc", "ui-circle", "ARC", arc, None));
    json!({"name": computer.name, "status": if works { "Running" } else { "Nothing running" }, "rows": rows})
}

/// The voice agent's page: its other switches, then what else it does; what
/// can't be used now is left out.
pub fn voice_agent(voice: &Value) -> Value {
    let rows = voice["rows"].as_array().map(Vec::as_slice).unwrap_or_default();
    let of = |switches: bool| -> Vec<Value> {
        let row = |row: &&Value| json!({"id": row["id"], "label": row["label"], "on": row["checked"] == true});
        rows.iter().filter(|row| row["enabled"] == true && row["checked"].is_boolean() == switches).map(|value| row(&value)).collect()
    };
    let (switches, actions) = (of(true), of(false));
    json!({"hasSwitches": !switches.is_empty(), "switches": switches, "hasActions": !actions.is_empty(), "actions": actions})
}

/// Whether that page has anything: not without a voice agent, nor while the
/// app it lives in is closed.
pub fn has_voice_page(voice: &Value) -> bool {
    let page = voice_agent(voice);
    page["hasSwitches"] == true || page["hasActions"] == true
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The account is there a moment before the services say so.
    #[test]
    fn a_listed_account_is_not_asked_to_sign_in() {
        let info = info(Some(Who::Exponential), [State::SignIn, State::SignIn, State::SignIn]);
        let steps = Setup::Steps { offered: Offered::All, browser: None };
        let screen = |computer: &Computer| super::setup(&steps, Some(&info), Phone::None, computer)["screen"].clone();
        let mut computer = Computer::default();
        assert_eq!(screen(&computer), "exponential");
        computer.emails.insert(Who::Exponential.id().into(), "anna@example.com".into());
        assert_eq!(screen(&computer), "connecting");
    }

    #[test]
    fn what_a_sign_out_left_is_told_once() {
        let left = setup(&Setup::Left(api::users::SERVER_MISSED), None, Phone::None);
        assert_eq!(left["screen"], "trouble");
        assert_eq!(left["data"]["title"], api::users::SERVER_MISSED.0);
        assert_eq!((&left["data"]["button"], &left["data"]["hasLater"]), (&json!("OK"), &json!(false)));
    }

    fn setup(setup: &Setup, info: Option<&Info>, phone: Phone) -> Value {
        super::setup(setup, info, phone, &Computer::default())
    }

    fn info(who: Option<Who>, states: [State; 3]) -> Info {
        Info { who, voice: Voice::Ready, speaks: Speaks::Settled, options: Who::ALL.into_iter().zip(states).collect(), picked: None, key: None }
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
    fn a_computer_that_cannot_hear_says_what_to_do() {
        use State::*;
        let mut there = info(Some(Who::Claude), [SignIn, Ready, SignIn]);
        there.voice = Voice::Deaf;
        assert!(!ready(&there));
        let steps = Setup::Steps { offered: Offered::All, browser: None };
        let shown = super::setup(&steps, Some(&there), Phone::None, &Computer::default());
        assert_eq!((&shown["screen"], &shown["data"]["title"]), (&json!("trouble"), &json!(DEAF)));
        assert!(possible(), "this kind of computer has voice");
        assert_eq!(shown["data"]["button"], "Try again");
        let computer = Computer { paired: true, running: true, ..Default::default() };
        let popup = tray(&computer, Some(&there));
        assert_eq!((&popup["need"]["title"], &popup["need"]["button"]), (&json!(DEAF), &json!("Try again")));
        assert_eq!(settings(&computer, Some(&there))["voice"], CANNOT_HEAR);
        there.speaks = Speaks::NoRoom("1.2 GB".into());
        let shown = super::setup(&steps, Some(&there), Phone::None, &Computer::default());
        assert_eq!(shown["data"]["line"], "Voice needs 1.2 GB of free space. Make room, then try again.");
        assert_eq!(tray(&computer, Some(&there))["need"]["line"], "There isn’t enough free space.");
        assert_eq!(speaks(&there), None, "hearing comes first");
        // Windows without what the speech libraries need.
        assert_eq!(get_part(Some(&there)), None);
        for (missing, button, name) in [(Missing::VisualCpp, INSTALL, "from Microsoft"), (Missing::MediaFeatures, OPEN_SETTINGS, "Media Feature Pack")] {
            there.speaks = Speaks::Needs(missing);
            let shown = super::setup(&steps, Some(&there), Phone::None, &Computer::default());
            assert_eq!((&shown["data"]["title"], &shown["data"]["button"]), (&json!(DEAF), &json!(button)));
            assert!(shown["data"]["line"].as_str().unwrap().contains(name));
            let popup = tray(&computer, Some(&there));
            assert!(popup["need"]["line"].as_str().unwrap().contains(name));
            assert_eq!(popup["need"]["button"], button);
            assert_eq!(get_part(Some(&there)), Some(missing.link()));
        }
        there.voice = Voice::Loading(None);
        assert_eq!(get_part(Some(&there)), None, "it is there now");
        there.voice = Voice::Deaf;
        // An Intel Mac: said before the setup, no failure after it.
        assert!(!hearing_failed(Voice::Deaf, false));
        let before = super::setup(&Setup::NoVoice, None, Phone::None, &Computer::default());
        assert_eq!((&before["screen"], &before["data"]["button"]), (&json!("trouble"), &json!("Continue with text")));
        // Who isn't signed in is asked for first.
        there.options[1].1 = SignIn;
        assert_eq!(tray(&computer, Some(&there))["need"]["title"], "Claude is signed out");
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
    fn a_voice_that_still_comes_is_one_line() {
        use State::*;
        let computer = Computer { paired: true, running: true, ..Default::default() };
        let mut info = info(Some(Who::Claude), [SignIn, Ready, SignIn]);
        let lines = |info: &Info| {
            let hello = super::setup(&Setup::Hello { since: 0 }, Some(info), Phone::None, &computer)["data"].clone();
            let works = super::setup(&Setup::Works, Some(info), Phone::None, &computer)["data"].clone();
            let popup = tray(&computer, Some(info));
            assert_eq!(popup["status"], "Ready", "it answers already");
            [hello, works, popup].map(|data| (data["hasSpeaks"] == true).then(|| data["speaks"].as_str().unwrap().to_string()))
        };
        assert_eq!(lines(&info), [None, None, None]);
        info.speaks = Speaks::Coming { percent: 42, bytes: 2_193_270_528 };
        let line = Some("Your ARC speaks once its voice is here: 42% of 2.2\u{a0}GB".to_string());
        assert_eq!(lines(&info), [line.clone(), line.clone(), line]);
        info.speaks = Speaks::NoRoom("2.7 GB".into());
        assert!(lines(&info)[0].as_ref().unwrap().contains("2.7 GB of free space"));
        // Known already, or no service: nothing.
        assert_eq!(super::setup(&Setup::Works, None, Phone::None, &computer)["data"]["hasSpeaks"], false);
    }

    #[test]
    fn what_connected_shows_with_its_way_out() {
        let phone = |n: usize| Connected { id: format!("p{n}"), name: format!("Phone {n}"), online: false };
        let computer = |phones: usize, email: &str| Computer {
            paired: true,
            phones: (1..=phones).map(phone).collect(),
            emails: [("exponential".to_string(), email.to_string())].into(),
            ..Default::default()
        };
        let rows = |shown: &Value| -> Vec<String> {
            assert_eq!(shown["hasConnected"], !shown["connected"].as_array().unwrap().is_empty());
            shown["connected"].as_array().unwrap().iter().map(|row| format!("{}: {}", row["button"].as_str().unwrap(), if row["what"] == "phone" { &row["title"] } else { &row["detail"] }.as_str().unwrap())).collect()
        };
        // Every screen after the pairing, in every state there is.
        let mut screens = Vec::new();
        let mut look = |setup: &Setup, info: Option<&Info>, phone: Phone| {
            let shown = |computer: &Computer| super::setup(setup, info, phone, computer)["data"].clone();
            let name = super::setup(setup, info, phone, &Computer::default())["screen"].as_str().unwrap().to_string();
            // The ones that wait for another device lead to them.
            if shown(&computer(1, ""))["waits"] == true {
                assert_eq!(shown(&computer(1, ""))["manages"], true);
                return;
            }
            assert_eq!(rows(&shown(&computer(1, "anna@example.com"))), ["Disconnect: Phone 1", "Sign out: anna@example.com"], "{name}");
            assert_eq!(rows(&shown(&computer(1, ""))), ["Disconnect: Phone 1"], "{name}: nobody signed in");
            let many = rows(&shown(&computer(9, "anna@example.com")));
            let most = if name == "devices" { 6 } else { 3 };
            assert!(many.len() <= most && many.last().unwrap().starts_with("Sign out"), "{name}: as many as fit, the account always");
            screens.push(name);
        };
        let states = [State::Ready, State::Starting, State::SignIn, State::AgentSignIn, State::Approve("AB".into())];
        let browsers = [None, Some(Browser::Exponential), Some(Browser::Agent { who: Who::Claude, installing: true })];
        for offered in [Offered::All, Offered::Clis] {
            for browser in browsers {
                let steps = Setup::Steps { offered, browser };
                look(&steps, None, Phone::None);
                for who in [None, Some(Who::Exponential), Some(Who::Claude), Some(Who::Codex)] {
                    for state in &states {
                        for phone in [Phone::None, Phone::Soon, Phone::Confirm, Phone::Failed] {
                            look(&steps, Some(&info(who, [state.clone(), state.clone(), state.clone()])), phone);
                        }
                    }
                }
            }
        }
        look(&Setup::Hello { since: 0 }, None, Phone::None);
        look(&Setup::Works, None, Phone::None);
        look(&trouble(), None, Phone::None);
        look(&Setup::Devices { back: Box::new(Setup::Works) }, None, Phone::None);
        screens.sort();
        screens.dedup();
        assert_eq!(screens, ["agent", "choose", "connecting", "devices", "exponential", "hello", "trouble", "voice", "works"]);
        assert_eq!(rows(&settings(&computer(5, "anna@example.com"), None)).len(), 6, "Settings has them all");
        assert!(rows(&settings(&Computer::default(), None)).is_empty());
    }

    fn trouble() -> Setup {
        Setup::Trouble { title: "Couldn’t sign in".into(), line: "", connect: false }
    }

    /// Signing out is asked for on its own, never ticked already: also when the
    /// phone's scan had signed this computer in.
    #[test]
    fn disconnect_tells_the_truth_about_the_account() {
        let data = |setup: &Setup, email: &str| {
            let computer = Computer { emails: [("exponential".to_string(), email.to_string())].into(), ..Default::default() };
            super::setup(setup, None, Phone::None, &computer)["data"].clone()
        };
        let listed = |setup: &Setup, email: &str| data(setup, email)["listed"].as_str().unwrap().to_string();
        let shown = |setup: &Setup, email: &str| {
            let data = data(setup, email);
            (data["button"].as_str().unwrap().to_string(), data["hasAccount"] == true, data["signOut"] == true, data["account"].as_str().unwrap().to_string())
        };
        let disconnect = |leave| Setup::Disconnect { phone: "iPhone".into(), others: false, failed: false, leave, back: None };
        let remove = |leave| Setup::Remove { failed: false, leave };
        let anna = "anna@example.com";
        for (asked, ticked, plain, both) in [
            (disconnect(false), disconnect(true), "Disconnect", "Disconnect and sign out"),
            (remove(false), remove(true), "Remove this computer", "Remove and sign out"),
        ] {
            assert_eq!(shown(&asked, anna), (plain.into(), true, false, anna.into()));
            assert_eq!(shown(&ticked, anna), (both.into(), true, true, anna.into()));
            assert_eq!((listed(&asked, anna), listed(&ticked, anna), listed(&asked, "")), (STAYS.into(), LISTED.into(), LISTED.into()));
            assert_eq!(shown(&ticked, ""), (plain.into(), false, false, String::new()), "nobody is signed in");
        }
    }

    #[test]
    fn it_says_which_phone_confirms_and_leads_to_the_phones() {
        let phone = |name: &str| Connected { id: name.into(), name: name.into(), online: true };
        let shown = |phones: &[&str]| {
            let computer = Computer { paired: true, phones: phones.iter().map(|name| phone(name)).collect(), ..Default::default() };
            let steps = Setup::Steps { offered: Offered::All, browser: None };
            super::setup(&steps, Some(&info(Some(Who::Exponential), [State::SignIn, State::SignIn, State::SignIn])), Phone::Confirm, &computer)["data"].clone()
        };
        let one = shown(&["Anna's iPhone"]);
        assert_eq!(one["line"], "Open the ARC app on Anna's iPhone and approve sign-in for this computer.");
        assert_eq!(shown(&["a", "b"])["line"], "Open the ARC app and approve sign-in for this computer.");
        assert_eq!((one["manages"].as_bool(), one["connected"].as_array()), (Some(true), None), "one press away, not beside the wait");
        assert_eq!(shown(&[])["manages"], false);
    }

    #[test]
    fn a_long_name_is_there_in_full() {
        let long = "A phone with a very long name 32";
        let phone = |name: &str| Connected { id: name.into(), name: name.into(), online: true };
        let computer = Computer { paired: true, phones: vec![phone("Anna's iPhone"), phone(long)], ..Default::default() };
        let rows = connected(&computer);
        assert_eq!((&rows[0]["detail"], &rows[0]["hasDetail"]), (&json!("Phone"), &json!(true)));
        assert_eq!((&rows[1]["title"], &rows[1]["hasDetail"]), (&json!(long), &json!(false)));
        let asked = Setup::Disconnect { phone: long.into(), others: true, failed: false, leave: false, back: None };
        assert_eq!(super::setup(&asked, None, Phone::None, &computer)["data"]["title"], format!("Disconnect {long}?"));
    }

    #[test]
    fn disconnect_asks_and_says_what_goes_too() {
        let shown = |others, failed| setup(&Setup::Disconnect { phone: "iPhone".into(), others, failed, leave: false, back: None }, None, Phone::None)["data"].clone();
        assert_eq!(shown(false, false)["title"], "Disconnect iPhone?");
        assert!(shown(true, false)["line"].as_str().unwrap().contains("other phones"));
        assert_eq!(shown(false, true)["title"], "Couldn’t disconnect iPhone");
        assert_eq!(super::setup(&Setup::Remove { failed: true, leave: false }, None, Phone::None, &Computer::default())["data"]["title"], "Couldn’t remove this computer");
    }

    /// arcOS has the service's rows elsewhere; no other system loses them.
    #[test]
    fn on_arcos_the_service_is_not_the_arcs() {
        let shown = |arcos, paired| {
            let page = settings(&Computer { paired, arcos, background: Some(true), ..Default::default() }, None);
            ["hasBackground", "hasService", "unpaired"].map(|key| page[key] == true)
        };
        assert_eq!((shown(true, true), shown(true, false)), ([false; 3], [false; 3]));
        assert_eq!((shown(false, true), shown(false, false)), ([true, true, false], [true; 3]));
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

    #[test]
    fn home_says_what_runs_and_what_is_not_set_up() {
        use runner::ci_switch::Ci;
        let arc = |arcs: &[&str]| Computer { paired: true, running: true, arcs: arcs.iter().map(|name| (name.to_string(), None)).collect(), ..Default::default() };
        let answers = info(Some(Who::Claude), [State::SignIn, State::Ready, State::SignIn]);
        let says = |computer: &Computer, info: Option<&Info>, ci: Option<Ci>, voice: Option<Value>| {
            let shown = home(computer, info, &Exponential { ci, voice });
            let rows: Vec<String> = shown["rows"].as_array().unwrap().iter().map(|row| format!("{} {} {}", row["id"].as_str().unwrap(), row["state"].as_str().unwrap(), if row["hasSwitch"] == true { row["on"].to_string() } else { "leads".into() })).collect();
            (shown["status"].as_str().unwrap().to_string(), rows)
        };
        let ci = |on, off, jobs| Some(Ci { on, off, jobs, running: true });
        let voice = |on: bool, line: &str| Some(json!({"on": on, "line": line}));
        assert_eq!(
            says(&arc(&["ARC-7F3A"]), Some(&answers), ci(true, false, 2), voice(true, "Ready · Hey Assistant")),
            ("Running".into(), vec!["ci Running 2 jobs true".into(), "voice Ready · Hey Assistant true".into(), "arc Answering ARC-7F3A leads".into()])
        );
        let none = Computer::default();
        assert_eq!(
            says(&none, None, ci(false, false, 0), Some(Value::Null)),
            ("Nothing running".into(), vec!["ci Not set up leads".into(), "voice Not set up leads".into(), "arc Not set up leads".into()])
        );
        assert_eq!(says(&none, None, ci(false, true, 1), voice(false, "Off")), ("Running".into(), vec!["ci Off · Finishing 1 job false".into(), "voice Off false".into(), "arc Not set up leads".into()]));
        assert_eq!(says(&none, None, ci(false, true, 0), None).1[0], "ci Off · Checks no new pushes false");
        // No CI and no app here: their rows are left out.
        let claude_out = info(Some(Who::Claude), [State::Ready, State::SignIn, State::Ready]);
        assert_eq!(says(&arc(&["a", "b"]), Some(&claude_out), None, None), ("Nothing running".into(), vec!["arc Claude is signed out leads".into()]));
        assert_eq!(says(&arc(&["a", "b"]), Some(&answers), None, None).1, ["arc Answering 2 ARCs leads"]);
        let stopped = Some(Ci { on: true, off: false, jobs: 0, running: false });
        assert_eq!(says(&none, None, stopped, None), ("Nothing running".into(), vec!["ci Not running true".into(), "arc Not set up leads".into()]));
    }

    #[test]
    fn the_voice_page_parts_switches_from_the_rest() {
        let row = |id: &str, checked: Value, enabled: bool| json!({"id": id, "label": id, "checked": checked, "enabled": enabled});
        let page = voice_agent(&json!({"rows": [row("call", Value::Null, true), row("wakeWord", json!(true), true), row("meeting", json!(false), false)]}));
        assert_eq!(page["switches"], json!([{"id": "wakeWord", "label": "wakeWord", "on": true}]), "what can't be used is left out");
        assert_eq!((page["actions"][0]["id"].as_str(), page["hasActions"].as_bool()), (Some("call"), Some(true)));
        assert_eq!(voice_agent(&Value::Null)["hasSwitches"], false);
        assert!(has_voice_page(&json!({"rows": [row("call", Value::Null, true)]})));
        // Set up, with the app closed, and not set up: no empty page.
        assert!(!has_voice_page(&json!({"on": false, "line": "Off", "dot": "", "rows": []})) && !has_voice_page(&Value::Null));
    }
}
