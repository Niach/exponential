//! #AOS-5: the `mail` port of the Email extension. The mail itself is the
//! services' (`ede-connectors`, the person-only domain `mail`); this turns
//! its snapshot into what the app's screens bind (`mail:<name>` sources) and
//! carries the screens' calls (`mail_<call>`) back. Only the package the
//! store installed under [`EMAIL`] gets it ([`crate::engine::EngineApp::gets_mail`]).
//! Nothing of a mail is logged or stored here, and no answer ever has a
//! password in it.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use eui_core::host::ParsedSource;
use eui_gpui::runtime::Emit;
use gpui::App;
use serde_json::{json, Map, Value};

/// The one package that gets the mail.
pub const EMAIL: &str = "at-exponential-email";

/// Calls the mail domain and says how it went, later.
pub type Service = Rc<dyn Fn(&str, Value, Answered)>;
pub type Answered = Box<dyn FnOnce(Result<Value, String>, &mut App)>;
/// Opens one of the app's screens, if its window is open.
pub type Go = Rc<dyn Fn(&str, Map<String, Value>)>;
/// Says something outside the app: an error or not, the words.
pub type Say = Rc<dyn Fn(bool, &str, &mut App)>;

/// What a `mail:` source asks for.
#[derive(Clone, Debug, PartialEq)]
enum Ask {
    /// The list, the accounts and what is in the way.
    Inbox,
    /// One mail, opened (and so read).
    Mail(String),
    /// What the page for a new mail starts with.
    Draft { out: String },
    /// What the box for an answer starts with.
    Answer,
    /// How sending goes.
    Sending,
    /// The page that adds an account, or signs in to this one again.
    Setup(String),
    /// The servers that page starts with.
    Servers,
    /// The link the person is asked about.
    Link,
}

impl Ask {
    fn of(source: &ParsedSource) -> Option<Ask> {
        let param = |k: &str| source.params.get(k).cloned().unwrap_or_default();
        Some(match source.name.as_str() {
            "inbox" => Ask::Inbox,
            "mail" => Ask::Mail(param("id")),
            "draft" => Ask::Draft { out: param("out") },
            "answer" => Ask::Answer,
            "sending" => Ask::Sending,
            "setup" => Ask::Setup(param("account")),
            "servers" => Ask::Servers,
            "link" => Ask::Link,
            _ => return None,
        })
    }
}

struct Bound {
    id: u64,
    ask: Ask,
    emit: Emit,
    sent: Value,
}

/// A mail that is being sent from a screen.
#[derive(Default)]
struct Sending {
    /// Its id in the outbox, once it has one.
    out: String,
    busy: bool,
    error: String,
    /// Which press of Send it is: the page may show another mail by the time
    /// that one is answered.
    turn: u64,
}

/// What was typed and not sent, until Send or Cancel, while the shell runs.
#[derive(Default)]
struct Typed {
    /// New mails. The page has the last one, or begins one after it.
    new: Vec<Value>,
    begins: bool,
    /// Mails that did not go and were changed since, by their id in the outbox.
    out: HashMap<String, Value>,
    /// Answers by the mail they answer: the text, and its id in the outbox
    /// once it has one.
    answers: HashMap<String, (String, String)>,
}

impl Typed {
    /// The new mail on the page.
    fn page(&self) -> Option<&Value> {
        self.new.last().filter(|_| !self.begins)
    }

    fn keep(&mut self, out: &str, mail: Value) {
        if !out.is_empty() {
            self.out.insert(out.into(), mail);
            return;
        }
        let empty = ["to", "subject", "text"].iter().all(|k| mail[k].as_str().unwrap_or_default().trim().is_empty());
        if !std::mem::take(&mut self.begins) {
            self.new.pop();
        }
        if empty {
            // Another one may be left: that is not the one on the page.
            self.begins = true;
        } else {
            self.new.push(mail);
        }
    }

    /// The mail on the page is sent or let go of.
    fn done(&mut self, out: &str) {
        if out.is_empty() {
            if !std::mem::replace(&mut self.begins, true) {
                self.new.pop();
            }
        } else {
            self.out.remove(out);
            self.answers.retain(|_, (_, of)| of != out);
        }
    }
}

#[derive(Default)]
struct Setup {
    /// What the services know about the address typed (`find`).
    found: Value,
    address: String,
    error: String,
}

pub struct Mailbox {
    snap: Value,
    bound: Vec<Bound>,
    next: u64,
    /// The mails that are open, by id.
    opened: HashMap<String, Value>,
    drafts: HashMap<String, Value>,
    typed: Typed,
    sending: Sending,
    turns: u64,
    /// The mail being answered, and how often that was begun.
    answering: (String, u64),
    setup: Setup,
    link: String,
    /// What a `mailto:` link starts a new mail with.
    begin: Map<String, Value>,
    /// The notices of the last snapshot: what was said already.
    said: Vec<Value>,
    service: Service,
    say: Say,
    go: Option<Go>,
    /// Email on the ARC, while it shows there.
    pub screen: Option<crate::mail_arc::Screen>,
    numbers: u64,
}

pub type Shared = Rc<RefCell<Mailbox>>;

/// The shell's: each call off the main loop, on a connection of its own to
/// the services. Not through the shell's other calls: those are logged.
pub fn service(cx: &mut App) -> Service {
    let (tx, rx) = flume::unbounded::<(String, Value, Answered)>();
    cx.spawn(async move |cx| {
        while let Ok((action, args, done)) = rx.recv_async().await {
            cx.spawn(async move |cx| {
                let result = ask(action, args).await;
                cx.update(|cx| done(result, cx));
            })
            .detach();
        }
    })
    .detach();
    Rc::new(move |action, args, done| {
        let _ = tx.send((action.into(), args, done));
    })
}

/// One call to the mail domain.
pub async fn ask(action: String, args: Value) -> Result<Value, String> {
    let call = json!({"op": "call", "domain": "mail", "action": action, "args": args});
    blocking::unblock(move || crate::control::services().and_then(|mut c| c.call(call))).await
}

impl Mailbox {
    pub fn new(service: Service) -> Shared {
        Rc::new(RefCell::new(Mailbox {
            snap: Value::Null,
            bound: Vec::new(),
            next: 0,
            opened: HashMap::new(),
            drafts: HashMap::new(),
            typed: Typed::default(),
            sending: Sending::default(),
            turns: 0,
            answering: (String::new(), 0),
            setup: Setup::default(),
            link: String::new(),
            begin: Map::new(),
            said: Vec::new(),
            service,
            say: Rc::new(|_, _, _| {}),
            go: None,
            screen: None,
            numbers: 0,
        }))
    }

    /// Who says what is said outside the app.
    pub fn says(&mut self, say: Say) {
        self.say = say;
    }

    pub fn service(&self) -> Service {
        self.service.clone()
    }

    /// For one screen on the ARC: none has it twice.
    pub fn number(&mut self) -> u64 {
        self.numbers += 1;
        self.numbers
    }

    /// The ARC gets what moved.
    pub fn draw_screen(&mut self) {
        if let Some(screen) = &mut self.screen {
            screen.draw(&self.snap);
        }
    }

    /// The accounts there are, by id; none while the services don't say.
    pub fn accounts(&self) -> Option<Vec<String>> {
        Some(self.snap["accounts"].as_array()?.iter().filter_map(|a| Some(a["id"].as_str()?.to_string())).collect())
    }

    fn value(&self, ask: &Ask) -> Value {
        match ask {
            Ask::Inbox => inbox(&self.snap, self.answers_here()),
            Ask::Mail(id) => {
                let listed = list(&self.snap["mails"]).iter().find(|m| m["id"] == id.as_str());
                match (listed, self.opened.get(id)) {
                    (Some(listed), Some(mail)) => opened(mail, listed, &self.snap),
                    (Some(listed), None) => json!({"id": listed["id"], "loading": true}),
                    _ => json!({"id": "", "loading": false}),
                }
            }
            Ask::Draft { out } => {
                let first = list(&self.snap["accounts"]).first().map_or(Value::Null, |a| a["id"].clone());
                let none = json!({"out": "", "from": first.clone(), "to": "", "subject": "", "text": ""});
                let typed = if out.is_empty() { self.typed.page() } else { self.typed.out.get(out) };
                let mut draft = typed.or_else(|| self.drafts.get(out)).cloned().unwrap_or(none);
                if out.is_empty() {
                    // What a pressed address brought along.
                    draft.as_object_mut().into_iter().for_each(|d| d.extend(self.begin.clone()));
                }
                // Its account may be gone since.
                if out.is_empty() && !list(&self.snap["accounts"]).iter().any(|a| a["id"] == draft["from"]) {
                    draft["from"] = first;
                }
                draft
            }
            Ask::Answer => json!({"to": self.answering.0, "text": self.typed.answers.get(&self.answering.0).map_or("", |(text, _)| text), "time": self.answering.1}),
            Ask::Sending => {
                let out = list(&self.snap["outbox"]).iter().find(|o| o["id"] == self.sending.out.as_str());
                let own = Some(self.sending.error.clone()).filter(|e| !e.is_empty());
                let error = own.or_else(|| out.map(unsent)).unwrap_or_default();
                json!({"busy": self.sending.busy, "error": error, "label": if out.is_some() && !self.sending.busy { "Send again" } else { "Send" }, "answering": self.answering.0})
            }
            Ask::Setup(account) => self.setup_page(account),
            Ask::Servers => {
                let of = |k: &str| self.setup.found["servers"][k].as_str().filter(|_| self.setup.found["kind"] == "guess").unwrap_or_default();
                json!({"imap": of("imap"), "smtp": of("smtp")})
            }
            Ask::Link => json!({"url": whole(&self.link), "open": !self.link.is_empty()}),
        }
    }

    fn setup_page(&self, account: &str) -> Value {
        let known = list(&self.snap["accounts"]).iter().find(|a| a["id"] == account);
        let (now, found) = (&self.snap["setup"], &self.setup.found);
        let kind = found["kind"].as_str().unwrap_or_default();
        let guess = kind == "guess" && known.is_none();
        let provider = found["provider"].as_str().unwrap_or_default();
        let failed = (now["state"] == "failed").then(|| setup_trouble(&now["trouble"], guess));
        let error = match (self.setup.error.as_str(), failed) {
            ("", _) if kind == "unsupported" => format!("{provider} isn't supported yet, so use another account."),
            ("", Some(why)) => why.to_string(),
            (own, _) => own.to_string(),
        };
        json!({
            "title": if known.is_some() { "Sign in" } else { "Add account" },
            "known": known.is_some(),
            "account": account,
            "address": known.map_or("", |a| a["address"].as_str().unwrap_or_default()),
            "appPassword": kind == "appPassword",
            "hint": if kind == "appPassword" { format!("{provider} requires an app password.") } else { String::new() },
            "link": found["link"].as_str().unwrap_or_default(),
            "servers": guess,
            "unsupported": kind == "unsupported",
            "busy": now["state"] == "checking",
            "error": error,
        })
    }

    /// The mail that didn't go and whose answer box says so on this page.
    fn answers_here(&self) -> &str {
        let to = &self.answering.0;
        let open = !to.is_empty() && self.shows(|a| matches!(a, Ask::Mail(id) if id == to)) && list(&self.snap["mails"]).iter().any(|m| m["id"] == to.as_str());
        if open { &self.sending.out } else { "" }
    }

    /// How many sources follow the mail.
    #[cfg(test)]
    pub fn followed(&self) -> usize {
        self.bound.len()
    }

    /// Every source whose value moved hears it.
    fn emit(&mut self) {
        for i in 0..self.bound.len() {
            let now = self.value(&self.bound[i].ask);
            // A page being filled in is not written over by what it began with.
            let b = &mut self.bound[i];
            let begun = match b.ask {
                Ask::Draft { .. } => b.sent["from"].is_string() && b.sent["out"] == now["out"],
                Ask::Answer => b.sent["to"] == now["to"] && b.sent["time"] == now["time"],
                _ => false,
            };
            if now != b.sent && !begun {
                b.sent = now.clone();
                (b.emit)(now);
            }
        }
        self.draw_screen();
    }

    fn shows(&self, what: impl Fn(&Ask) -> bool) -> bool {
        self.bound.iter().any(|b| what(&b.ask))
    }
}

/// The services' snapshot of the domain moved.
pub fn snapshot(mailbox: &Shared, snap: Value, cx: &mut App) {
    let (notices, sent, added, go) = {
        let mut m = mailbox.borrow_mut();
        let was_checking = m.snap["setup"]["state"] == "checking";
        m.snap = snap;
        let here: Vec<String> = list(&m.snap["mails"]).iter().filter_map(|x| Some(x["id"].as_str()?.to_string())).collect();
        m.opened.retain(|id, _| here.contains(id));
        let gone: Vec<String> = list(&m.snap["sent"]).iter().filter_map(|id| Some(id.as_str()?.to_string())).collect();
        m.typed.out.retain(|out, _| !gone.contains(out));
        m.typed.answers.retain(|_, (_, out)| !gone.contains(out));
        let went = list(&m.snap["sent"]).iter().any(|id| id == m.sending.out.as_str());
        let sent = went && !m.sending.out.is_empty();
        if sent {
            m.sending = Sending::default();
            m.answering.0.clear();
        } else if list(&m.snap["outbox"]).iter().any(|o| o["id"] == m.sending.out.as_str() && matches!(o["state"].as_str(), Some("failed" | "unsure"))) {
            m.sending.busy = false;
        }
        let added = was_checking && m.snap["setup"]["state"] == "done";
        m.emit();
        let writing = m.shows(|a| matches!(a, Ask::Draft { .. }));
        let adding = m.shows(|a| matches!(a, Ask::Setup(_)));
        let notices = list(&m.snap["notices"]).to_vec();
        let before = std::mem::replace(&mut m.said, notices.iter().map(|n| n["id"].clone()).collect());
        let notices: Vec<Value> = notices.into_iter().filter(|n| !before.contains(&n["id"])).collect();
        (notices, sent && writing, added && adding, m.go.clone())
    };
    if let Some(go) = go.filter(|_| sent || added) {
        go("inbox", Map::new());
    }
    for notice in notices {
        let (service, say) = (mailbox.borrow().service.clone(), mailbox.borrow().say.clone());
        // Without the file's name: it is the mail's, and what is said here stays in a list.
        let (bad, words) = match notice["kind"].as_str() {
            Some("saved") => (false, "The attachment is in your Downloads."),
            Some("notSaved") => (true, "The attachment wasn't saved. Try again."),
            Some("notArchived") => (true, "The email wasn't archived. Try again."),
            Some("notMarked") => (true, "The email wasn't marked. Try again."),
            Some("notFiled") => (true, "The email went out, but there's no copy in Sent."),
            _ => continue,
        };
        say(bad, words, cx);
        service("dismiss", json!({"notice": notice["id"]}), Box::new(|_, _| {}));
    }
}

pub fn bind(mailbox: &Shared, source: &ParsedSource, emit: Emit, go: Go) -> Option<u64> {
    let ask = Ask::of(source)?;
    let (id, fetch) = {
        let mut m = mailbox.borrow_mut();
        m.go = Some(go);
        match &ask {
            Ask::Setup(_) => m.setup = Setup::default(),
            Ask::Draft { out, .. } => {
                m.sending = Sending { out: out.clone(), ..Default::default() };
                if out.is_empty() {
                    m.typed.begins = m.typed.new.is_empty() || !m.begin.is_empty();
                }
                m.answering.0.clear();
            }
            _ => {}
        }
        let sent = m.value(&ask);
        emit(sent.clone());
        m.next += 1;
        let id = m.next;
        m.bound.push(Bound { id, ask: ask.clone(), emit, sent });
        // What was set above shows in the sources bound before.
        m.emit();
        (id, m.service.clone())
    };
    match ask {
        Ask::Mail(mail) if !mail.is_empty() => {
            let to = Rc::downgrade(mailbox);
            fetch("open", json!({"mail": mail}), Box::new(move |done, _| {
                let (Some(mailbox), Ok(opened)) = (to.upgrade(), done) else { return };
                let mut m = mailbox.borrow_mut();
                if m.shows(|a| *a == Ask::Mail(mail.clone())) {
                    m.opened.insert(mail, opened);
                    m.emit();
                }
            }));
        }
        Ask::Draft { out, .. } if !out.is_empty() => {
            let to = Rc::downgrade(mailbox);
            fetch("open_out", json!({"out": out}), Box::new(move |done, _| {
                let (Some(mailbox), Ok(answer)) = (to.upgrade(), done) else { return };
                let mut m = mailbox.borrow_mut();
                let from = list(&m.snap["outbox"]).iter().find(|o| o["id"] == out.as_str()).map_or(Value::Null, |o| o["account"].clone());
                let d = &answer["draft"];
                let people = list(&d["to"]).iter().chain(list(&d["cc"])).filter_map(Value::as_str).collect::<Vec<_>>().join(", ");
                let draft = json!({"out": out, "from": from, "to": people, "subject": d["subject"], "text": d["text"]});
                m.drafts.insert(out, draft);
                m.emit();
            }));
        }
        _ => {}
    }
    Some(id)
}

pub fn unbind(mailbox: &Shared, id: u64) {
    let mut m = mailbox.borrow_mut();
    m.bound.retain(|b| b.id != id);
    // What no screen shows is not kept.
    let open: Vec<String> = m.bound.iter().filter_map(|b| match &b.ask { Ask::Mail(id) => Some(id.clone()), _ => None }).collect();
    m.opened.retain(|id, _| open.contains(id));
    if !m.shows(|a| matches!(a, Ask::Draft { .. })) {
        m.drafts.clear();
        m.begin.clear();
    }
    m.emit();
}

/// The calls of the screens, each `mail_<call>`. Nothing else of the domain
/// is within an app's reach.
pub fn call(mailbox: &Shared, name: &str, args: &Value, cx: &mut App) -> Result<(), String> {
    let text = |k: &str| args[k].as_str().unwrap_or_default().trim().to_string();
    let service = mailbox.borrow().service.clone();
    let (action, args) = match name {
        "mark" => ("mark", json!({"mail": text("id"), "seen": args["seen"] == true})),
        "archive" => ("archive", json!({"mail": text("id")})),
        "save" => {
            let folder = crate::menu_files::downloads().ok_or("There is no Downloads folder.")?;
            ("save_attachment", json!({"mail": text("id"), "attachment": args["index"], "folder": folder}))
        }
        "keep" => {
            let mut m = mailbox.borrow_mut();
            let raw = |k: &str| args[k].as_str().unwrap_or_default();
            if args["answer"] != true {
                // It is on its way, as it was.
                if m.sending.busy {
                    return Ok(());
                }
                let out = m.sending.out.clone();
                let mail = json!({"out": out, "from": raw("from"), "to": raw("to"), "subject": raw("subject"), "text": raw("text")});
                m.typed.keep(&out, mail);
            } else if !m.answering.0.is_empty() {
                let to = m.answering.0.clone();
                m.typed.answers.entry(to).or_default().0 = raw("text").into();
            }
            return Ok(());
        }
        "beginAnswer" => {
            let mut m = mailbox.borrow_mut();
            m.answering = (text("id"), m.answering.1 + 1);
            m.sending = Sending::default();
            m.emit();
            return Ok(());
        }
        "send" | "reply" => return send(mailbox, name == "reply", args),
        "discard" => {
            // Cancel on a mail that didn't go: the person lets go of it.
            let out = std::mem::take(&mut mailbox.borrow_mut().sending).out;
            let go = mailbox.borrow().go.clone();
            {
                let mut m = mailbox.borrow_mut();
                let answered = std::mem::take(&mut m.answering.0);
                if answered.is_empty() || !out.is_empty() {
                    m.typed.done(&out);
                }
                m.typed.answers.remove(&answered);
                m.emit();
            }
            if args["stay"] != true {
                if let Some(go) = go {
                    go("inbox", Map::new());
                }
            }
            if out.is_empty() {
                return Ok(());
            }
            ("discard", json!({"out": out}))
        }
        "find" => {
            let address = text("address");
            let typing = args["typing"] == true;
            // Asked for by Connect, whose trouble counts unless servers can be guessed.
            let why = text("why");
            let to = Rc::downgrade(mailbox);
            {
                let mut m = mailbox.borrow_mut();
                if m.setup.address != address {
                    m.setup.error.clear();
                    m.setup.address = address.clone();
                }
            }
            service("find", json!({"address": address}), Box::new(move |done, _| {
                let (Some(mailbox), Ok(found)) = (to.upgrade(), done) else { return };
                let mut m = mailbox.borrow_mut();
                // Typed on meanwhile; or a guess before the address is whole.
                if m.setup.address != address || (typing && matches!(found["kind"].as_str(), Some("guess" | "notAnAddress")) && m.setup.found["kind"] != "unsupported") {
                    return;
                }
                if !why.is_empty() && found["kind"] != "guess" {
                    m.setup.error = why;
                }
                m.setup.found = found;
                m.emit();
            }));
            return Ok(());
        }
        "connect" => return connect(mailbox, args),
        "cancel" => {
            let go = mailbox.borrow().go.clone();
            if let Some(go) = go {
                go(if list(&mailbox.borrow().snap["accounts"]).is_empty() { "inbox" } else { "accounts" }, Map::new());
            }
            ("cancel", json!({}))
        }
        "remove" => ("remove", json!({"account": text("account")})),
        "check" => ("check", json!({})),
        "openLink" => {
            let link = std::mem::take(&mut mailbox.borrow_mut().link);
            mailbox.borrow_mut().emit();
            if args["open"] == true && !link.is_empty() {
                cx.open_url(&link);
            }
            return Ok(());
        }
        _ => return Err(format!("no call {name}")),
    };
    let say = mailbox.borrow().say.clone();
    service(action, args, Box::new(move |done, cx| {
        if let Err(why) = done {
            say(true, &why, cx);
        }
    }));
    Ok(())
}

fn send(mailbox: &Shared, answer: bool, args: &Value) -> Result<(), String> {
    let text = |k: &str| args[k].as_str().unwrap_or_default().to_string();
    let mut m = mailbox.borrow_mut();
    if m.sending.busy {
        return Ok(());
    }
    let mut mail = json!({"text": text("text")});
    if answer {
        let Some(to) = m.opened.get(&m.answering.0).filter(|_| !m.answering.0.is_empty()) else { return Ok(()) };
        mail["to"] = json!([answers_to(to)]);
        mail["subject"] = json!(answer_subject(to["subject"].as_str().unwrap_or_default()));
        mail["account"] = to["account"].clone();
        mail["mail"] = json!(m.answering.0);
    } else {
        mail["to"] = json!(addresses(&text("to")));
        mail["subject"] = json!(text("subject"));
        mail["account"] = json!(text("from"));
    }
    // The one it replaces: no answer about that one counts from here on.
    let old = std::mem::take(&mut m.sending.out);
    let answered = if answer { m.answering.0.clone() } else { String::new() };
    if !old.is_empty() {
        mail["out"] = json!(old);
    }
    let kept = json!({"out": old, "from": text("from"), "to": text("to"), "subject": text("subject"), "text": text("text")});
    if !answer {
        m.typed.done(&old);
    }
    m.turns += 1;
    let turn = m.turns;
    m.sending = Sending { busy: true, turn, ..Default::default() };
    m.emit();
    let (service, to) = (m.service.clone(), Rc::downgrade(mailbox));
    drop(m);
    service("send", mail, Box::new(move |done, cx| {
        let Some(mailbox) = to.upgrade() else { return };
        {
            let mut m = mailbox.borrow_mut();
            let here = m.sending.turn == turn;
            match &done {
                Ok(out) => {
                    // The outbox has it from here on; an answer's box may
                    // stay open until it went.
                    let id = out["id"].as_str().unwrap_or_default().to_string();
                    if let Some((_, of)) = m.typed.answers.get_mut(&answered) {
                        *of = id.clone();
                    }
                    if here {
                        m.sending.out = id;
                    }
                }
                Err(why) => {
                    if answered.is_empty() {
                        if here || !old.is_empty() {
                            m.typed.keep(&old, kept);
                        } else {
                            // Not in the way of the one on the page.
                            m.typed.new.insert(0, kept);
                        }
                    }
                    if here {
                        m.sending = Sending { out: old, error: why.clone(), ..Default::default() };
                    } else {
                        let say = m.say.clone();
                        drop(m);
                        say(true, why, cx);
                    }
                }
            }
        }
        // It may have gone, or failed, before its id was known here.
        let snap = mailbox.borrow().snap.clone();
        snapshot(&mailbox, snap, cx);
    }));
    Ok(())
}

fn connect(mailbox: &Shared, args: &Value) -> Result<(), String> {
    // Enter in a field, while the last press is still being tried.
    if mailbox.borrow().snap["setup"]["state"] == "checking" {
        return Ok(());
    }
    let text = |k: &str| args[k].as_str().unwrap_or_default().trim().to_string();
    let (service, to) = (mailbox.borrow().service.clone(), Rc::downgrade(mailbox));
    let password = args["password"].as_str().unwrap_or_default();
    let account = text("account");
    let mut guessed = false;
    let (action, asked) = if account.is_empty() {
        let mut add = json!({"address": text("address"), "password": password});
        let m = mailbox.borrow();
        if m.setup.found["kind"] == "guess" && m.setup.address == text("address") {
            let mut servers = m.setup.found["servers"].clone();
            for (key, port) in [("imap", "imapPort"), ("smtp", "smtpPort")] {
                // `mail.example.org:1993` names its port too.
                let typed = text(key);
                let (host, own) = typed.split_once(':').map_or((typed.as_str(), None), |(h, p)| (h, p.parse::<u16>().ok()));
                servers[key] = json!(host);
                if let Some(own) = own {
                    servers[port] = json!(own);
                }
            }
            add["servers"] = servers;
            guessed = true;
        }
        ("add", add)
    } else {
        ("sign_in", json!({"account": account, "password": password}))
    };
    mailbox.borrow_mut().setup.error.clear();
    let address = text("address");
    service(action, asked, Box::new(move |done, cx| {
        let Some(mailbox) = to.upgrade() else { return };
        if let Err(why) = done {
            let mut m = mailbox.borrow_mut();
            // An address typed and connected in one go: its servers first.
            if !guessed && account.is_empty() && (m.setup.found.is_null() || m.setup.found["kind"] == "guess") {
                drop(m);
                let _ = call(&mailbox, "find", &json!({"address": address, "why": why}), cx);
                return;
            }
            m.setup.error = why;
            m.emit();
        }
    }));
    Ok(())
}

/// A press on a link in a mail: asked about, with its whole address. One to
/// an email address starts a mail. The link to a provider's own page for app
/// passwords is ours.
pub fn link(mailbox: &Shared, url: &str, cx: &mut App) {
    let mut m = mailbox.borrow_mut();
    if m.setup.found["link"] == url {
        drop(m);
        cx.open_url(url);
        return;
    }
    if let Some(rest) = url.get(..7).filter(|s| s.eq_ignore_ascii_case("mailto:")).map(|_| &url[7..]) {
        m.begin = mailto(rest);
        let go = m.go.clone();
        drop(m);
        if let Some(go) = go {
            go("write", Map::new());
        }
        return;
    }
    m.link = url.to_string();
    m.emit();
}

/// What a `mailto:` link fills in. Everyone it names is in the field the
/// person sees; its blind copies are left out.
fn mailto(rest: &str) -> Map<String, Value> {
    let (path, query) = rest.split_once('?').unwrap_or((rest, ""));
    let (mut to, mut out) = (vec![decoded(path)], Map::new());
    for (key, value) in query.split('&').filter_map(|pair| pair.split_once('=')) {
        match key.to_ascii_lowercase().as_str() {
            "to" | "cc" => to.push(decoded(value)),
            "subject" => drop(out.insert("subject".into(), json!(decoded(value).replace(['\r', '\n'], " ")))),
            "body" => drop(out.insert("text".into(), json!(decoded(value).replace("\r\n", "\n")))),
            _ => {}
        }
    }
    out.insert("to".into(), json!(to.iter().flat_map(|t| addresses(t)).collect::<Vec<_>>().join(", ")));
    out
}

/// `%40` is `@`; what is no such code stays.
fn decoded(text: &str) -> String {
    let (bytes, mut out, mut at) = (text.as_bytes(), Vec::new(), 0);
    while at < bytes.len() {
        let code = (bytes[at] == b'%').then(|| text.get(at + 1..at + 3)).flatten().filter(|c| c.bytes().all(|b| b.is_ascii_hexdigit())).and_then(|c| u8::from_str_radix(c, 16).ok());
        out.push(code.unwrap_or(bytes[at]));
        at += if code.is_some() { 3 } else { 1 };
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Who an answer goes to: the address the mail asks for, or its sender.
fn answers_to(mail: &Value) -> &str {
    let of = |k: &str| mail[k]["address"].as_str().filter(|a| !a.is_empty());
    of("replyTo").or_else(|| of("from")).unwrap_or_default()
}

fn list(v: &Value) -> &[Value] {
    v.as_array().map_or(&[], Vec::as_slice)
}

fn addresses(typed: &str) -> Vec<String> {
    typed.split([',', ';', '\n']).map(str::trim).filter(|a| !a.is_empty()).map(String::from).collect()
}

fn answer_subject(subject: &str) -> String {
    let already = subject.get(..3).is_some_and(|s| s.eq_ignore_ascii_case("re:"));
    if already { subject.to_string() } else { format!("Re: {subject}") }
}

fn name_of(person: &Value) -> String {
    let of = |k: &str| person[k].as_str().filter(|t| !t.is_empty()).map(String::from);
    of("name").or_else(|| of("address")).unwrap_or_else(|| "Unknown sender".into())
}

/// As runs, a word longer than the line breaks at its end and isn't cut off.
fn whole(text: &str) -> Value {
    json!([{"text": text}])
}

pub fn subject_of(mail: &Value) -> String {
    if mail["unreadable"] == true {
        return "This email couldn't be read".into();
    }
    mail["subject"].as_str().filter(|s| !s.is_empty()).unwrap_or("No subject").into()
}

/// The inbox page: rows, accounts, and what is in the way of new mail.
/// `here` = the mail whose trouble the open answer box shows already.
fn inbox(snap: &Value, here: &str) -> Value {
    let accounts = list(&snap["accounts"]);
    let several = accounts.len() > 1;
    let address = |id: &Value| accounts.iter().find(|a| a["id"] == *id).and_then(|a| a["address"].as_str()).unwrap_or_default();
    let rows: Vec<Value> = list(&snap["mails"])
        .iter()
        .map(|m| {
            json!({
                "id": m["id"], "from": name_of(&m["from"]), "subject": subject_of(m),
                "when": when(m["at"].as_i64().unwrap_or(0)), "unread": m["seen"] != true, "files": m["attachments"].as_u64().unwrap_or(0) > 0,
                "account": if several { address(&m["account"]) } else { "" },
            })
        })
        .collect();
    let unread = snap["unread"].as_u64().unwrap_or(0);
    // Nothing of the services yet, or the first mail is still coming.
    let loading = snap.is_null() || (rows.is_empty() && accounts.iter().any(|a| a["synced"].is_null() && a["trouble"].is_null()));
    json!({
        "state": match () {
            _ if snap["available"] == false => "gone",
            _ if loading => "loading",
            _ if accounts.is_empty() => "none",
            _ if rows.is_empty() => "empty",
            _ => "mails",
        },
        "caption": if rows.is_empty() { String::new() } else if unread > 0 { format!("Inbox · {unread} unread") } else { "Inbox".into() },
        "rows": rows,
        "accounts": accounts.iter().map(|a| json!({"id": a["id"], "value": a["id"], "label": a["address"], "address": a["address"], "trouble": a["trouble"] == "refused" || a["trouble"] == "noSignIn"})).collect::<Vec<_>>(),
        "several": several,
        "banners": banners(snap, here),
    })
}

/// What the person should know or do, the mails that didn't go first.
fn banners(snap: &Value, here: &str) -> Vec<Value> {
    let accounts = list(&snap["accounts"]);
    let mut out: Vec<Value> = list(&snap["outbox"])
        .iter()
        .filter(|o| (o["state"] == "failed" || o["state"] == "unsure") && o["id"] != here)
        .map(|o| json!({"id": o["id"], "icon": "ui-send", "text": if o["state"] == "unsure" { "An email may not have been sent." } else { "An email wasn't sent." }, "label": "Open", "screen": "write", "params": {"out": o["id"]}}))
        .collect();
    let has = |t: &str| accounts.iter().filter(|a| a["trouble"] == t).collect::<Vec<_>>();
    for a in has("refused").into_iter().chain(has("noSignIn")) {
        out.push(json!({"id": a["id"], "icon": "ui-mail", "text": format!("Sign-in failed for {}, so enter your password again.", a["address"].as_str().unwrap_or_default()), "label": "Sign in", "screen": "add", "params": {"account": a["id"]}}));
    }
    let mut retry = |id: &str, icon: &str, text: String| out.push(json!({"id": id, "icon": icon, "text": text, "label": "Retry", "screen": "", "params": {}}));
    if !has("keyringLocked").is_empty() {
        retry("keyring", "ede-lock", "Unlock your computer's keyring to read the saved password.".into());
    }
    if !has("noKeyring").is_empty() {
        retry("keyring", "ede-lock", "Email can't read the saved password, because this computer's keyring doesn't answer.".into());
    }
    if !has("certificate").is_empty() {
        retry("certificate", "ede-lock", "The server's certificate isn't valid, so Email didn't connect.".into());
    }
    if !has("disk").is_empty() {
        retry("disk", "ui-mail", "Email can't save new mail on this computer. Check that the disk isn't full.".into());
    }
    let away = has("offline");
    if away.len() == accounts.len() && !away.is_empty() {
        retry("offline", "ui-offline", "You're offline, so reconnect to get new mail.".into());
    } else {
        for a in away.into_iter().chain(has("server")) {
            retry(a["id"].as_str().unwrap_or_default(), "ui-offline", format!("The server of {} isn't answering, so there's no new mail from it.", a["address"].as_str().unwrap_or_default()));
        }
    }
    out
}

/// One mail as its page shows it.
fn opened(mail: &Value, listed: &Value, snap: &Value) -> Value {
    let accounts = list(&snap["accounts"]);
    let to = accounts.iter().find(|a| a["id"] == mail["account"]).filter(|_| accounts.len() > 1).map_or(String::new(), |a| format!("To {}", a["address"].as_str().unwrap_or_default()));
    let files: Vec<Value> = list(&mail["attachments"]).iter().enumerate().map(|(n, f)| json!({"id": n.to_string(), "index": n, "name": f["name"], "size": size(f["size"].as_u64().unwrap_or(0))})).collect();
    let name = name_of(&mail["from"]);
    let address = mail["from"]["address"].as_str().unwrap_or_default();
    json!({
        "id": mail["id"], "loading": false, "subject": whole(&subject_of(mail)), "when": when(mail["at"].as_i64().unwrap_or(0)), "seen": listed["seen"],
        "sender": [{"text": name, "weight": "semibold"}, {"text": if address == name { String::new() } else { format!("  {address}") }, "tone": "neutral"}], "to": to,
        "blocks": blocks(list(&mail["text"])), "files": files,
        "note": match () {
            _ if mail["unreadable"] == true => "This email couldn't be read. Open it on your email provider's website.",
            _ if mail["cut"] == true => "This email is longer. Open it on your email provider's website to read the rest.",
            _ => "",
        },
        // An answer that goes somewhere else than to the sender says where.
        "reply": format!("Reply to {}", if answers_to(mail) == address { &name } else { answers_to(mail) }), "canReply": !answers_to(mail).is_empty(),
    })
}

/// The text by paragraphs: one long text would be laid out anew each time.
fn blocks(runs: &[Value]) -> Vec<Value> {
    let mut out: Vec<Vec<Value>> = vec![Vec::new()];
    for run in runs {
        let text = run["text"].as_str().unwrap_or_default();
        for (n, part) in text.split("\n\n").enumerate() {
            if n > 0 {
                out.push(Vec::new());
            }
            // More than one empty line is one.
            let fresh = out.last().is_some_and(Vec::is_empty);
            let part = if fresh { part.trim_start_matches('\n') } else { part };
            if part.is_empty() {
                continue;
            }
            let mut piece = json!({"text": part});
            if let Some(url) = run["url"].as_str() {
                piece["link"] = json!(url);
            }
            if let Some(block) = out.last_mut() {
                block.push(piece);
            }
        }
    }
    out.into_iter().filter(|b| !b.is_empty()).enumerate().map(|(n, runs)| json!({"id": n.to_string(), "runs": runs})).collect()
}

fn size(bytes: u64) -> String {
    match bytes {
        0..1000 => format!("{bytes} B"),
        1000..1_000_000 => format!("{} KB", bytes / 1000),
        _ => format!("{}.{} MB", bytes / 1_000_000, bytes % 1_000_000 / 100_000),
    }
}

/// Why a mail didn't go, and what to do about it.
fn unsent(out: &Value) -> String {
    if out["state"] == "unsure" {
        return "This email may already have been sent. Check with the recipient before you send it again.".into();
    }
    if out["state"] != "failed" {
        return String::new();
    }
    match out["trouble"].as_str().unwrap_or_default() {
        "offline" => "You're offline. Send this email when you're connected again.".into(),
        "interrupted" => "This email wasn't sent, because the computer shut down first. Send it again.".into(),
        "recipient" => match out["refused"].as_str() {
            Some(who) => format!("The server refused {who}. Check the address and send it again."),
            None => "The server refused this email. Check the address and send it again.".into(),
        },
        "tooLarge" => "This email is too large for the server. Shorten it and send it again.".into(),
        "limit" => "Your account has reached its sending limit. Send this email again later.".into(),
        "later" => "The server can't take this email right now. Send it again in a few minutes.".into(),
        "refused" | "noSignIn" => "The server refused your password. Sign in again, then send this email.".into(),
        "keyringLocked" => "Unlock your computer's keyring, then send this email again.".into(),
        "noKeyring" => "This computer's keyring doesn't answer, so Email couldn't sign in. Send this email again later.".into(),
        "certificate" => "The server's certificate isn't valid, so Email didn't connect.".into(),
        "server" => "The server isn't answering as it should. Send this email again later.".into(),
        _ => "The server refused this email. Check the address and send it again.".into(),
    }
}

fn setup_trouble(trouble: &Value, guess: bool) -> &'static str {
    match trouble.as_str().unwrap_or_default() {
        "refused" => "The server refused this password, so check it and try again.",
        "offline" if guess => "The server doesn't answer, so check its name and your connection.",
        "offline" => "The server doesn't answer, so check your connection and try again.",
        "certificate" if guess => "The server's certificate isn't valid, so Email didn't connect. Check the server's name.",
        "certificate" => "The server's certificate isn't valid, so Email didn't connect.",
        "keyringLocked" => "Unlock your computer's keyring to save this password.",
        "noKeyring" => "This computer's keyring doesn't answer, so the password can't be saved.",
        "disk" => "The account couldn't be saved on this computer. Check that the disk isn't full.",
        _ => "The server isn't answering as it should, so try again later.",
    }
}

/// `10:24` today, then `Yesterday`, the weekday, the date.
fn when(at: i64) -> String {
    use chrono::{Datelike as _, Local, TimeZone as _};
    let Some(then) = Local.timestamp_opt(at, 0).single() else { return String::new() };
    let (day, today) = (then.date_naive(), Local::now().date_naive());
    match (today - day).num_days() {
        ..=0 => uicore_data::clock::time_at(at),
        1 => "Yesterday".into(),
        2..=6 => day.weekday().to_string(),
        _ if day.year() == today.year() => then.format("%-d %b").to_string(),
        _ => then.format("%-d %b %Y").to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    fn snap() -> Value {
        json!({
            "available": true, "unread": 1,
            "accounts": [{"id": "a1", "address": "lea@example.com", "synced": 5, "trouble": null}],
            "mails": [{"id": "a1-7-1", "account": "a1", "from": {"name": "Mira Lane", "address": "mira@example.org"}, "subject": "Keys", "at": 5, "seen": false, "attachments": 1}],
            "outbox": [], "sent": [], "notices": [], "setup": null,
        })
    }

    fn opened_mail() -> Value {
        json!({"id": "a1-7-1", "account": "a1", "from": {"name": "Mira Lane", "address": "mira@example.org"}, "replyTo": {"name": "", "address": "studio@example.org"}, "subject": "Keys", "at": 5, "text": [{"text": "Hi Lea,\n\n\nsee "}, {"text": "here", "url": "https://example.org/a"}, {"text": ".\nMira"}], "attachments": [{"name": "a.pdf", "size": 184_200}]})
    }

    type Calls = Rc<RefCell<Vec<(String, Value, Option<Answered>)>>>;

    fn mailbox() -> (Shared, Calls, Rc<RefCell<Vec<String>>>) {
        let (calls, said): (Calls, Rc<RefCell<Vec<String>>>) = Default::default();
        let (c, s) = (calls.clone(), said.clone());
        let m = Mailbox::new(Rc::new(move |action, args, done| c.borrow_mut().push((action.into(), args, Some(done)))));
        m.borrow_mut().says(Rc::new(move |_, words, _| s.borrow_mut().push(words.into())));
        (m, calls, said)
    }

    fn follow(m: &Shared, source: &str) -> Arc<Mutex<Vec<Value>>> {
        let (seen, gone): (Arc<Mutex<Vec<Value>>>, Rc<RefCell<Vec<String>>>) = Default::default();
        let to = seen.clone();
        bind(m, &eui_core::host::parse_source(source).unwrap(), Arc::new(move |v| to.lock().unwrap().push(v)), Rc::new(move |screen, _| gone.borrow_mut().push(screen.into()))).unwrap();
        seen
    }

    fn last(seen: &Arc<Mutex<Vec<Value>>>) -> Value {
        seen.lock().unwrap().last().unwrap().clone()
    }

    fn answer(calls: &Calls, n: usize, with: Result<Value, String>, cx: &mut App) -> (String, Value) {
        let (action, args, done) = { let mut c = calls.borrow_mut(); (c[n].0.clone(), c[n].1.clone(), c[n].2.take()) };
        done.unwrap()(with, cx);
        (action, args)
    }

    #[gpui::test]
    fn a_mail_is_read_answered_and_sent(cx: &mut gpui::TestAppContext) {
        cx.update(|cx| {
            let (m, calls, _) = mailbox();
            let list = follow(&m, "mail:inbox");
            assert_eq!(last(&list)["state"], "loading");
            snapshot(&m, snap(), cx);
            assert_eq!((&last(&list)["caption"], &last(&list)["rows"][0]["account"]), (&json!("Inbox · 1 unread"), &json!("")), "one account needs no name");
            let (mail, sending) = (follow(&m, "mail:mail?id=a1-7-1"), follow(&m, "mail:sending"));
            let asked = answer(&calls, 0, Ok(opened_mail()), cx);
            assert_eq!(asked, ("open".into(), json!({"mail": "a1-7-1"})));
            assert_eq!(last(&mail)["blocks"], json!([{"id": "0", "runs": [{"text": "Hi Lea,"}]}, {"id": "1", "runs": [{"text": "see "}, {"text": "here", "link": "https://example.org/a"}, {"text": ".\nMira"}]}]));
            assert_eq!((&last(&mail)["files"][0]["size"], &last(&mail)["to"], &last(&mail)["reply"]), (&json!("184 KB"), &json!(""), &json!("Reply to studio@example.org")));

            call(&m, "beginAnswer", &json!({"id": "a1-7-1"}), cx).unwrap();
            assert_eq!(last(&sending)["answering"], "a1-7-1");
            call(&m, "reply", &json!({"text": "Yes"}), cx).unwrap();
            call(&m, "reply", &json!({"text": "Yes"}), cx).unwrap();
            assert_eq!(calls.borrow().len(), 2, "pressed twice, sent once");
            let (action, sent) = answer(&calls, 1, Ok(json!({"id": "o1"})), cx);
            assert_eq!((action.as_str(), &sent), ("send", &json!({"account": "a1", "mail": "a1-7-1", "to": ["studio@example.org"], "subject": "Re: Keys", "text": "Yes"})));
            let mut now = snap();
            now["outbox"] = json!([{"id": "o1", "account": "a1", "state": "failed", "trouble": "offline"}]);
            snapshot(&m, now.clone(), cx);
            assert_eq!((&last(&sending)["busy"], &last(&sending)["label"], &last(&sending)["error"]), (&json!(false), &json!("Send again"), &json!("You're offline. Send this email when you're connected again.")));
            assert_eq!(last(&list)["banners"], json!([]), "the answer box says it");
            let page = m.borrow().bound.iter().find(|b| matches!(b.ask, Ask::Mail(_))).unwrap().id;
            unbind(&m, page);
            assert_eq!(last(&list)["banners"][0]["params"], json!({"out": "o1"}));
            let mail = follow(&m, "mail:mail?id=a1-7-1");
            answer(&calls, 2, Ok(opened_mail()), cx);
            assert_eq!(last(&list)["banners"], json!([]));
            call(&m, "reply", &json!({"text": "Yes!"}), cx).unwrap();
            assert_eq!(calls.borrow()[3].1["out"], "o1", "instead of the one that didn't go");
            // Gone before its id is known here.
            now["outbox"] = json!([]);
            now["sent"] = json!(["o2"]);
            snapshot(&m, now, cx);
            assert_eq!(last(&sending)["busy"], true);
            answer(&calls, 3, Ok(json!({"id": "o2"})), cx);
            assert_eq!((&last(&sending)["busy"], &last(&sending)["answering"]), (&json!(false), &json!("")));
            // Archived elsewhere: its page is empty.
            let mut now = snap();
            now["mails"] = json!([]);
            snapshot(&m, now, cx);
            assert_eq!(last(&mail)["id"], "");
            assert!(m.borrow().opened.is_empty());
        });
    }

    #[gpui::test]
    fn a_page_being_written_is_not_written_over(cx: &mut gpui::TestAppContext) {
        cx.update(|cx| {
            let (m, calls, _) = mailbox();
            let mut now = snap();
            now["outbox"] = json!([{"id": "o1", "account": "a1", "state": "unsure"}]);
            snapshot(&m, now.clone(), cx);
            link(&m, "mailto:jon@example.org?CC=x%40example.org,y@example.org&bcc=z@example.org&subject=50%25%20off&body=a%0D%0Ab", cx);
            let fresh = follow(&m, "mail:draft");
            now["accounts"][0]["synced"] = json!(6);
            snapshot(&m, now.clone(), cx);
            assert_eq!(*fresh.lock().unwrap(), [json!({"out": "", "from": "a1", "to": "jon@example.org, x@example.org, y@example.org", "subject": "50% off", "text": "a\nb"})]);
            let (kept, sending) = (follow(&m, "mail:draft?out=o1"), follow(&m, "mail:sending"));
            answer(&calls, 0, Ok(json!({"draft": {"to": ["a@example.org"], "cc": ["b@example.org"], "subject": "S", "text": "T"}})), cx);
            assert_eq!(last(&kept), json!({"out": "o1", "from": "a1", "to": "a@example.org, b@example.org", "subject": "S", "text": "T"}));
            assert!(last(&sending)["error"].as_str().unwrap().starts_with("This email may already have been sent."));
            call(&m, "send", &json!({"from": "a1", "to": "a@example.org; b@example.org", "subject": "S", "text": "T"}), cx).unwrap();
            assert_eq!(calls.borrow()[1].1["to"], json!(["a@example.org", "b@example.org"]));
            answer(&calls, 1, Err("x isn't an email address.".into()), cx);
            assert_eq!(last(&sending)["busy"], false);
        });
    }

    #[gpui::test]
    fn an_account_is_added_with_the_servers_it_shows(cx: &mut gpui::TestAppContext) {
        cx.update(|cx| {
            let (m, calls, _) = mailbox();
            let (page, servers) = (follow(&m, "mail:setup?account="), follow(&m, "mail:servers"));
            call(&m, "find", &json!({"address": "lea@gmail.com", "typing": true}), cx).unwrap();
            answer(&calls, 0, Ok(json!({"kind": "appPassword", "provider": "Gmail", "link": "https://myaccount.google.com/apppasswords"})), cx);
            assert_eq!(last(&page)["hint"], "Gmail requires an app password.");
            let guess = json!({"kind": "guess", "servers": {"imap": "imap.example.com", "imapPort": 993, "smtp": "smtp.example.com", "smtpPort": 465, "user": "lea@example.com"}});
            call(&m, "find", &json!({"address": "lea@example.com", "typing": true}), cx).unwrap();
            answer(&calls, 1, Ok(guess.clone()), cx);
            assert_eq!(last(&page)["servers"], false, "still typing");
            call(&m, "find", &json!({"address": "lea@example.com"}), cx).unwrap();
            answer(&calls, 2, Ok(guess), cx);
            assert_eq!((&last(&page)["servers"], &last(&servers)["imap"]), (&json!(true), &json!("imap.example.com")));
            call(&m, "connect", &json!({"address": "lea@example.com", "password": " pw", "imap": "mail.example.com", "smtp": "mail.example.com:587"}), cx).unwrap();
            let (action, sent) = (calls.borrow()[3].0.clone(), calls.borrow()[3].1.clone());
            assert_eq!((action.as_str(), &sent["password"], &sent["servers"]), ("add", &json!(" pw"), &json!({"imap": "mail.example.com", "imapPort": 993, "smtp": "mail.example.com", "smtpPort": 587, "user": "lea@example.com"})));
            let mut now = snap();
            now["setup"] = json!({"state": "failed", "trouble": "refused"});
            snapshot(&m, now, cx);
            assert_eq!(last(&page)["error"], "The server refused this password, so check it and try again.");
            assert!(!last(&page).to_string().contains("pw"));

            // Connected before anything is known of the address.
            let (m, calls, _) = mailbox();
            let page = follow(&m, "mail:setup?account=");
            call(&m, "connect", &json!({"address": "lea", "password": "pw"}), cx).unwrap();
            answer(&calls, 0, Err("This isn't an email address.".into()), cx);
            answer(&calls, 1, Ok(json!({"kind": "notAnAddress"})), cx);
            assert_eq!(last(&page)["error"], "This isn't an email address.");
            call(&m, "find", &json!({"address": "lea"}), cx).unwrap();
            answer(&calls, 2, Ok(json!({"kind": "notAnAddress"})), cx);
            assert_eq!(last(&page)["error"], "This isn't an email address.", "leaving the field says nothing new");
        });
    }

    /// Back, or a closed window, loses nothing that was typed.
    #[gpui::test]
    fn what_was_typed_is_there_again_until_it_is_sent_or_let_go(cx: &mut gpui::TestAppContext) {
        cx.update(|cx| {
            let (m, calls, _) = mailbox();
            let mut now = snap();
            now["outbox"] = json!([{"id": "o1", "account": "a1", "state": "failed", "trouble": "offline"}]);
            snapshot(&m, now.clone(), cx);
            let page = |source: &str| { let seen = follow(&m, source); let id = m.borrow().bound.last().unwrap().id; (last(&seen), id) };
            let mail = |text: &str| json!({"from": "a1", "to": "jon@example.org", "subject": "", "text": text, "answer": false});

            let (empty, id) = page("mail:draft");
            call(&m, "keep", &mail("Hi J"), cx).unwrap();
            call(&m, "keep", &mail("Hi Jon "), cx).unwrap();
            unbind(&m, id);
            // An address pressed meanwhile begins one of its own.
            link(&m, "mailto:mira@example.org", cx);
            let (other, id) = page("mail:draft");
            assert_eq!((&other["to"], &other["text"]), (&json!("mira@example.org"), &json!("")));
            call(&m, "keep", &json!({"from": "a1", "to": "mira@example.org", "subject": "", "text": "Mira", "answer": false}), cx).unwrap();
            unbind(&m, id);
            let (there, id) = page("mail:draft");
            assert_eq!(there["text"], "Mira");
            call(&m, "discard", &json!({"stay": false}), cx).unwrap();
            unbind(&m, id);
            let (there, id) = page("mail:draft");
            assert_eq!((&there["to"], &there["text"]), (&json!("jon@example.org"), &json!("Hi Jon ")));
            call(&m, "send", &mail("Hi Jon "), cx).unwrap();
            answer(&calls, 0, Ok(json!({"id": "o2"})), cx);
            unbind(&m, id);
            let (there, id) = page("mail:draft");
            assert_eq!(there, empty, "the outbox has it now");
            unbind(&m, id);

            // One that didn't go, changed and left.
            let (_, id) = page("mail:draft?out=o1");
            call(&m, "keep", &mail("Changed"), cx).unwrap();
            unbind(&m, id);
            let (there, id) = page("mail:draft?out=o1");
            assert_eq!((&there["out"], &there["text"]), (&json!("o1"), &json!("Changed")));
            unbind(&m, id);

            // An answer.
            call(&m, "beginAnswer", &json!({"id": "a1-7-1"}), cx).unwrap();
            call(&m, "keep", &json!({"from": "", "to": "", "subject": "", "text": "Yes", "answer": true}), cx).unwrap();
            let (_, id) = page("mail:draft");
            unbind(&m, id);
            let (there, _) = page("mail:answer");
            assert_eq!((&there["to"], &there["text"]), (&json!(""), &json!("")));
            call(&m, "beginAnswer", &json!({"id": "a1-7-1"}), cx).unwrap();
            assert_eq!(page("mail:answer").0["text"], "Yes");
            call(&m, "discard", &json!({"stay": true}), cx).unwrap();
            call(&m, "beginAnswer", &json!({"id": "a1-7-1"}), cx).unwrap();
            assert_eq!(page("mail:answer").0["text"], "");

            now["sent"] = json!(["o1"]);
            snapshot(&m, now, cx);
            assert!(m.borrow().typed.out.is_empty());
        });
    }

    #[gpui::test]
    fn a_link_is_shown_before_it_opens(cx: &mut gpui::TestAppContext) {
        cx.update(|cx| {
            let (m, _, said) = mailbox();
            let asked = follow(&m, "mail:link");
            link(&m, "https://evil.example/x", cx);
            assert_eq!(last(&asked), json!({"url": [{"text": "https://evil.example/x"}], "open": true}));
            call(&m, "openLink", &json!({"open": false}), cx).unwrap();
            assert_eq!(last(&asked)["open"], false);
            link(&m, "mailto:jon@example.org?cc=x@example.org", cx);
            assert_eq!(last(&asked)["open"], false, "a mail, not a browser");
            let mut now = snap();
            now["notices"] = json!([{"id": 3, "kind": "saved", "file": "/home/lea/Downloads/Secret plan.pdf"}]);
            snapshot(&m, now.clone(), cx);
            assert_eq!(*said.borrow(), ["The attachment is in your Downloads."]);
            snapshot(&m, now.clone(), cx);
            assert_eq!(said.borrow().len(), 1, "once, however late the dismissal is through");
            now["notices"][0]["id"] = json!(4);
            snapshot(&m, now, cx);
            assert_eq!(said.borrow().len(), 2, "the next one");
        });
    }

    #[test]
    fn what_is_in_the_way_is_said_once() {
        let mut two = snap();
        two["accounts"] = json!([{"id": "a1", "address": "lea@example.com", "trouble": "offline"}, {"id": "a2", "address": "studio@example.org", "trouble": null, "synced": 1}]);
        let texts = |s: &Value| banners(s, "").iter().map(|b| b["text"].as_str().unwrap().to_string()).collect::<Vec<_>>();
        assert_eq!(texts(&two), ["The server of lea@example.com isn't answering, so there's no new mail from it."]);
        assert_eq!(inbox(&two, "")["rows"][0]["account"], "lea@example.com");
        two["accounts"][1]["trouble"] = json!("offline");
        assert_eq!(texts(&two), ["You're offline, so reconnect to get new mail."]);
        two["accounts"][1]["trouble"] = json!("refused");
        assert_eq!(banners(&two, "")[0]["params"], json!({"account": "a2"}));
        assert_eq!(size(999), "999 B");
        assert_eq!(size(2_350_000), "2.3 MB");
    }
}
