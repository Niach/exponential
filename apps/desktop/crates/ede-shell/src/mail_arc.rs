//! #AOS-5: Email's screen on the person's ARC. The ARC service asks the
//! compositor for it (`open_email_screen`); this makes it: how many emails are
//! unread, the newest five of them by sender and subject, and one of those
//! opened, to mark it read or archive it. It never has a mail's text, an
//! address or an id of the mail domain: what a button does is a random name
//! that counts while its page shows. Nothing of it is logged or kept.
//!
//! Over the connection go lines of JSON: `{"messages", "inner"}` to the
//! service (the whole screen, as A2UI messages; `inner` = Back leads to
//! another page), and back `{"press": <name>}` or `{"back": true}`.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::Shutdown;
use std::os::unix::net::UnixStream;
use std::rc::Rc;
use std::time::Duration;

use gpui::App;
use serde_json::{json, Value};

use crate::mailbox::{self, Shared};

/// The newest unread ones it shows, and how many at once: nothing scrolls on
/// a screen a computer draws on the ARC. Beside "More" there is room for one
/// less.
const NEWEST: usize = 5;
const AT_ONCE: usize = 3;
/// Of a name and a subject: more than the ARC has room for.
const MAX_NAME: usize = 60;
const MAX_SUBJECT: usize = 200;
/// A line from the service is a name of ours.
const MAX_LINE: u64 = 1024;
/// The service takes a screen within this, or it is gone.
const PATIENCE: Duration = Duration::from_secs(10);

#[derive(Clone, Debug, PartialEq)]
enum Does {
    Open(String),
    More,
    Read(String),
    Archive(String),
}

/// The screen of one connection; it ends when this is dropped.
pub struct Screen {
    number: u64,
    out: flume::Sender<Value>,
    /// The mail that is open.
    open: Option<String>,
    /// It was marked or archived: back to the list once the mail says so.
    leaves: bool,
    /// The second part of the list shows.
    more: bool,
    names: Vec<(String, Does)>,
    sent: Value,
}

impl Screen {
    fn new(number: u64, out: flume::Sender<Value>) -> Screen {
        Screen { number, out, open: None, leaves: false, more: false, names: Vec::new(), sent: Value::Null }
    }

    /// The name of what a press on this page does.
    fn name(&mut self, does: Does) -> Value {
        if let Some((name, _)) = self.names.iter().find(|(_, d)| *d == does) {
            return json!(name);
        }
        let name = uuid::Uuid::new_v4().simple().to_string();
        self.names.push((name.clone(), does));
        json!(name)
    }

    /// Another page: the names of the last one are over.
    fn turn(&mut self, open: Option<String>, more: bool) {
        (self.open, self.more, self.leaves) = (open, more, false);
        self.names.clear();
    }

    /// Sends the screen where it isn't what the service has.
    pub fn draw(&mut self, snap: &Value) {
        let listed = self.open.as_ref().map(|id| list(&snap["mails"]).iter().find(|m| m["id"] == id.as_str()));
        if let Some(mail) = listed {
            if mail.is_none_or(|m| self.leaves && m["seen"] == true) {
                self.turn(None, self.more);
            }
        }
        let now = json!({"messages": self.page(snap), "inner": self.open.is_some() || self.more});
        if now != self.sent {
            self.sent = now.clone();
            let _ = self.out.send(now);
        }
    }

    fn page(&mut self, snap: &Value) -> Value {
        let open = self.open.clone().and_then(|id| list(&snap["mails"]).iter().find(|m| m["id"] == id.as_str()));
        if let Some(mail) = open {
            return self.mail(mail);
        }
        let accounts = list(&snap["accounts"]);
        let unread: Vec<&Value> = list(&snap["mails"]).iter().filter(|m| m["seen"] != true).take(NEWEST).collect();
        let coming = accounts.iter().any(|a| a["synced"].is_null() && a["trouble"].is_null());
        match () {
            _ if snap["available"] == false => says(None, "Email isn't available", None),
            _ if snap.is_null() => says(None, "Loading…", None),
            _ if accounts.is_empty() => says(Some("mail"), "No accounts", None),
            _ if accounts.iter().all(|a| a["trouble"] == "refused" || a["trouble"] == "noSignIn") => says(None, "Sign-in failed", Some("Sign in again on your computer.")),
            _ if unread.is_empty() && coming => says(None, "Loading…", None),
            // Nothing ever came, so nobody knows whether there is any.
            _ if unread.is_empty() && accounts.iter().all(|a| a["synced"].is_null()) => says(None, "Can't get mail", Some("Check Email on your computer.")),
            _ if unread.is_empty() => says(Some("mail-open"), "No unread mail", None),
            _ => self.inbox(&unread, snap["unread"].as_u64().unwrap_or(0)),
        }
    }

    fn inbox(&mut self, unread: &[&Value], count: u64) -> Value {
        if unread.len() <= AT_ONCE {
            self.more = false;
        }
        let goes_on = unread.len() > AT_ONCE && !self.more;
        let part = match () {
            _ if self.more => &unread[AT_ONCE - 1..],
            _ if goes_on => &unread[..AT_ONCE - 1],
            _ => unread,
        };
        let mut all = vec![
            json!({"id": "title", "component": "Text", "variant": "label", "text": format!("{} unread", count.max(unread.len() as u64))}),
            json!({"id": "mails", "component": "Stack", "gap": "none", "style": {"width": "100%"}, "children": (0..part.len()).map(|n| format!("m{n}")).collect::<Vec<_>>()}),
        ];
        let mut ids = vec!["title", "mails"];
        for (n, mail) in part.iter().enumerate() {
            let name = self.name(Does::Open(mail["id"].as_str().unwrap_or_default().into()));
// Three of a List's Rows and "More" are taller than the round screen.
            let (who, what, words, go) = (format!("who{n}"), format!("what{n}"), format!("words{n}"), format!("go{n}"));
            all.extend([
                json!({"id": format!("m{n}"), "component": "Stack", "direction": "horizontal", "gap": "none", "align": "center", "justify": "between", "style": {"width": "100%", "paddingTop": 2, "paddingBottom": 2}, "children": [words, go], "on": press(name)}),
                json!({"id": words, "component": "Stack", "gap": "none", "align": "start", "style": {"flexGrow": 1, "flexShrink": 1, "minWidth": 0}, "children": [who, what]}),
                json!({"id": who, "component": "Text", "variant": "label", "lines": 1, "style": {"fontSize": 14, "lineHeight": 18, "fontWeight": 600}, "text": sender(mail)}),
                json!({"id": what, "component": "Text", "variant": "muted", "lines": 1, "style": {"fontSize": 12, "lineHeight": 16}, "text": subject(mail)}),
                json!({"id": go, "component": "Icon", "name": "chevron-right", "size": "sm"}),
            ]);
        }
        if goes_on {
            ids.push("more");
            let name = self.name(Does::More);
            all.push(json!({"id": "more", "component": "Button", "variant": "ghost", "size": "sm", "label": "More", "style": {"width": "100%", "height": 38}, "on": press(name)}));
        }
        surface(ids, "xs", all)
    }

    fn mail(&mut self, mail: &Value) -> Value {
        let id = mail["id"].as_str().unwrap_or_default().to_string();
        let mut all = vec![
            json!({"id": "from", "component": "Text", "variant": "muted", "align": "center", "lines": 1, "text": sender(mail)}),
            json!({"id": "subject", "component": "Text", "variant": "title", "align": "center", "lines": 2, "text": subject(mail)}),
        ];
        let mut ids = vec!["from", "subject"];
        if mail["seen"] != true {
            ids.push("read");
            let name = self.name(Does::Read(id.clone()));
            all.push(json!({"id": "read", "component": "Button", "variant": "secondary", "label": "Mark read", "style": {"width": 140}, "on": press(name)}));
        }
        ids.push("archive");
        let name = self.name(Does::Archive(id));
        all.push(json!({"id": "archive", "component": "Button", "variant": "default", "label": "Archive", "style": {"width": 140}, "on": press(name)}));
        surface(ids, "xs", all)
    }
}

fn list(v: &Value) -> &[Value] {
    v.as_array().map_or(&[], Vec::as_slice)
}

fn press(name: Value) -> Value {
    json!({"press": {"event": {"name": name}}})
}

fn surface(ids: Vec<&str>, gap: &str, mut components: Vec<Value>) -> Value {
    components.insert(0, json!({"id": "root", "component": "Stack", "gap": gap, "align": "center", "justify": "center", "children": ids}));
    json!([{"version": "1.0", "updateComponents": {"surfaceId": "app", "components": components}}])
}

/// A page with nothing to press.
fn says(icon: Option<&str>, title: &str, text: Option<&str>) -> Value {
    let mut all = Vec::new();
    let mut ids = Vec::new();
    if let Some(icon) = icon {
        ids.push("icon");
        all.push(json!({"id": "icon", "component": "Icon", "name": icon, "size": "lg"}));
    }
    ids.push("title");
    let mut line = json!({"id": "title", "component": "Text", "variant": "title", "align": "center", "text": title});
    if text.is_some() {
        line["tone"] = json!("warning");
    }
    all.push(line);
    if let Some(text) = text {
        ids.push("text");
        all.push(json!({"id": "text", "component": "Text", "variant": "muted", "align": "center", "text": text}));
    }
    surface(ids, "sm", all)
}

fn short(text: &str, most: usize) -> String {
    let words = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if words.chars().count() <= most {
        return words;
    }
    format!("{}…", words.chars().take(most - 1).collect::<String>().trim_end())
}

/// Never the address, also where a mail gives it as the name.
fn sender(mail: &Value) -> String {
    let name = short(mail["from"]["name"].as_str().unwrap_or_default(), MAX_NAME);
    if name.is_empty() || name.contains('@') { "Unknown sender".into() } else { name }
}

fn subject(mail: &Value) -> String {
    short(&mailbox::subject_of(mail), MAX_SUBJECT)
}

/// The compositor says the service asked. `has_mail` = the store's Email is
/// installed; without it the connection ends here.
pub fn asked(mailbox: &Shared, has_mail: impl Fn() -> bool + 'static, cx: &mut App) {
    let to = Rc::downgrade(mailbox);
    cx.spawn(async move |cx| {
        let taken = blocking::unblock(|| crate::control::connect().and_then(|mut c| c.take_email_screen())).await;
        let stream = match taken {
            Ok(fd) => UnixStream::from(fd),
            Err(e) => return tracing::warn!("Email's screen for the ARC: {e}"),
        };
        cx.update(|cx| {
            if let Some(mailbox) = to.upgrade().filter(|_| has_mail()) {
                start(&mailbox, stream, cx);
            }
        });
    })
    .detach();
}

/// Email is gone, or no longer the store's: so is its screen.
pub fn stop(mailbox: &Shared) {
    mailbox.borrow_mut().screen = None;
}

/// Shows the screen over `stream`, in place of the one before.
fn start(mailbox: &Shared, stream: UnixStream, cx: &mut App) {
    let (out, screens) = flume::unbounded::<Value>();
    let (tx, lines) = flume::unbounded::<Value>();
    let (Ok(reads), Ok(())) = (stream.try_clone(), stream.set_write_timeout(Some(PATIENCE))) else { return };
    let writes = move || {
        let mut stream = stream;
        while let Ok(screen) = screens.recv() {
            if stream.write_all(format!("{screen}\n").as_bytes()).is_err() {
                break;
            }
        }
        let _ = stream.shutdown(Shutdown::Both);
    };
    let reads = move || {
        let mut from = BufReader::new(reads);
        loop {
            let mut line = Vec::new();
            match from.by_ref().take(MAX_LINE).read_until(b'\n', &mut line) {
                Ok(_) if line.ends_with(b"\n") => {}
                _ => return,
            }
            let Ok(said) = serde_json::from_slice(&line) else { return };
            if tx.send(said).is_err() {
                return;
            }
        }
    };
    let thread = |name: &str, run: Box<dyn FnOnce() + Send>| std::thread::Builder::new().name(name.into()).spawn(run).is_ok();
    if !thread("ede-shell-arc-out", Box::new(writes)) || !thread("ede-shell-arc-in", Box::new(reads)) {
        return;
    }
    let number = {
        let mut m = mailbox.borrow_mut();
        let number = m.number();
        m.screen = Some(Screen::new(number, out));
        m.draw_screen();
        number
    };
    let to = Rc::downgrade(mailbox);
    cx.spawn(async move |cx| {
        while let Ok(said) = lines.recv_async().await {
            let Some(mailbox) = to.upgrade() else { return };
            cx.update(|_| heard(&mailbox, number, &said));
        }
        // The service is gone.
        if let Some(mailbox) = to.upgrade() {
            let mut m = mailbox.borrow_mut();
            if m.screen.as_ref().is_some_and(|s| s.number == number) {
                m.screen = None;
            }
        }
    })
    .detach();
}

/// What the service says the person did. Anything that isn't on the page
/// does nothing.
fn heard(mailbox: &Shared, number: u64, said: &Value) {
    let asks = {
        let mut m = mailbox.borrow_mut();
        let Some(screen) = m.screen.as_mut().filter(|s| s.number == number) else { return };
        let does = said["press"].as_str().and_then(|name| screen.names.iter().find(|(n, _)| n == name)).map(|(_, does)| does.clone());
        let asks = match does {
            Some(Does::Open(mail)) => {
                let more = screen.more;
                screen.turn(Some(mail), more);
                None
            }
            Some(Does::More) => {
                screen.turn(None, true);
                None
            }
            // One press of the two counts.
            Some(Does::Read(_) | Does::Archive(_)) if screen.leaves => None,
            Some(Does::Read(mail)) => Some(("mark", json!({"mail": mail, "seen": true}))),
            Some(Does::Archive(mail)) => Some(("archive", json!({"mail": mail}))),
            None if said["back"] == true => {
                let more = screen.more && screen.open.is_some();
                screen.turn(None, more);
                // The ARC left the page: it needs this one even if it is the same.
                screen.sent = Value::Null;
                None
            }
            None => None,
        };
        screen.leaves |= asks.is_some();
        m.draw_screen();
        asks.map(|(action, args)| (m.service(), action, args))
    };
    let Some((service, action, args)) = asks else { return };
    let to = Rc::downgrade(mailbox);
    service(action, args, Box::new(move |done, _| {
        // It didn't work: the mail stays open, and can be pressed again.
        if let (Err(_), Some(mailbox)) = (done, to.upgrade()) {
            if let Some(screen) = mailbox.borrow_mut().screen.as_mut().filter(|s| s.number == number) {
                screen.leaves = false;
            }
        }
    }));
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    type Calls = Rc<RefCell<Vec<(String, Value, Option<mailbox::Answered>)>>>;

    fn mail(n: usize, seen: bool) -> Value {
        json!({"id": format!("a1-7-{n}"), "account": "a1", "from": {"name": format!("Sender {n}"), "address": format!("s{n}@example.org")}, "subject": format!("Subject {n}"), "preview": "secret words", "at": 9 - n, "seen": seen, "attachments": 0})
    }

    fn snap(mails: Vec<Value>) -> Value {
        let unread = mails.iter().filter(|m| m["seen"] != true).count();
        json!({"available": true, "unread": unread, "accounts": [{"id": "a1", "address": "lea@example.com", "synced": 5, "trouble": null}], "mails": mails, "outbox": [], "sent": [], "notices": [], "setup": null})
    }

    struct Arc {
        mailbox: Shared,
        calls: Calls,
        screens: flume::Receiver<Value>,
    }

    /// The mailbox with a screen on it, without the threads.
    fn arc() -> Arc {
        let calls: Calls = Default::default();
        let c = calls.clone();
        let mailbox = mailbox::Mailbox::new(Rc::new(move |action, args, done| c.borrow_mut().push((action.into(), args, Some(done)))));
        let (out, screens) = flume::unbounded();
        mailbox.borrow_mut().screen = Some(Screen::new(1, out));
        Arc { mailbox, calls, screens }
    }

    impl Arc {
        /// The last screen: its texts, and the name behind each of its presses.
        fn last(&self) -> (Vec<String>, Vec<String>, Value) {
            let screen = self.screens.try_iter().last().expect("a new screen");
            let parts = screen["messages"][0]["updateComponents"]["components"].as_array().unwrap().clone();
            let texts = parts.iter().flat_map(|p| ["text", "title", "subtitle", "label"].map(|k| p[k].as_str().map(String::from))).flatten().collect();
            let names = parts.iter().filter_map(|p| Some(p["on"]["press"]["event"]["name"].as_str()?.to_string())).collect();
            (texts, names, screen)
        }

        fn press(&self, name: &str) {
            heard(&self.mailbox, 1, &json!({"press": name}));
        }
    }

    #[gpui::test]
    fn the_newest_five_by_sender_and_subject(cx: &mut gpui::TestAppContext) {
        cx.update(|cx| {
            let a = arc();
            let mut mails: Vec<Value> = (1..8).map(|n| mail(n, n == 2)).collect();
            mails[0]["from"]["name"] = json!("");
            mails[2]["from"]["name"] = json!("s3@example.org");
            mailbox::snapshot(&a.mailbox, snap(mails.clone()), cx);
            let (texts, names, screen) = a.last();
            assert_eq!(texts, ["6 unread", "Unknown sender", "Subject 1", "Unknown sender", "Subject 3", "More"]);
            assert_eq!(screen["inner"], false);
            // No text, address, or id of the mail; and no name twice.
            for not in ["secret", "@", "a1-7"] {
                assert!(!screen.to_string().contains(not), "{not}");
            }
            a.press(&names[2]);
            let (texts, second, screen) = a.last();
            assert_eq!(texts, ["6 unread", "Sender 4", "Subject 4", "Sender 5", "Subject 5", "Sender 6", "Subject 6"]);
            assert_eq!(screen["inner"], true);
            assert!(second.iter().all(|n| !names.contains(n)));
            // The names of the page before are over.
            a.press(&names[0]);
            assert!(a.screens.is_empty() && a.calls.borrow().is_empty());
            // The same page keeps its names when the mail moves.
            mails[6]["subject"] = json!("Other");
            mailbox::snapshot(&a.mailbox, snap(mails), cx);
            assert!(a.screens.is_empty());
            heard(&a.mailbox, 1, &json!({"back": true}));
            assert_eq!(a.last().0[2], "Subject 1");
        });
    }

    #[gpui::test]
    fn a_mail_is_marked_or_archived_from_its_page(cx: &mut gpui::TestAppContext) {
        cx.update(|cx| {
            let a = arc();
            mailbox::snapshot(&a.mailbox, snap(vec![mail(1, false), mail(2, false)]), cx);
            let names = a.last().1;
            a.press(&names[0]);
            let (texts, page, _) = a.last();
            assert_eq!(texts, ["Sender 1", "Subject 1", "Mark read", "Archive"]);
            assert!(a.calls.borrow().is_empty(), "opening it on the ARC neither reads it nor marks it");
            a.press(&page[0]);
            a.press(&page[1]);
            let asked: Vec<_> = a.calls.borrow().iter().map(|(action, args, _)| (action.clone(), args.clone())).collect();
            assert_eq!(asked, [("mark".to_string(), json!({"mail": "a1-7-1", "seen": true}))], "one press counts");
            // It failed: pressed again, now the other one.
            let done = a.calls.borrow_mut()[0].2.take().unwrap();
            done(Err("no".into()), cx);
            a.press(&page[1]);
            assert_eq!(a.calls.borrow()[1].0, "archive");
            mailbox::snapshot(&a.mailbox, snap(vec![mail(2, false)]), cx);
            assert_eq!(a.last().0, ["1 unread", "Sender 2", "Subject 2"]);
            // Nothing else of the mail is within reach, whatever is asked.
            for said in [json!({"press": "a1-7-2"}), json!({"press": "archive"}), json!({"open": "a1-7-2"}), json!(7)] {
                heard(&a.mailbox, 1, &said);
            }
            heard(&a.mailbox, 2, &json!({"back": true}));
            assert!(a.calls.borrow().len() == 2 && a.screens.is_empty());
        });
    }

    #[gpui::test]
    fn what_is_in_the_way_is_said(cx: &mut gpui::TestAppContext) {
        cx.update(|cx| {
            let a = arc();
            let mut says = |snap: Value| {
                mailbox::snapshot(&a.mailbox, snap, cx);
                a.last().0
            };
            assert_eq!(says(json!({"available": false})), ["Email isn't available"]);
            let mut none = snap(vec![mail(1, true)]);
            assert_eq!(says(none.clone()), ["No unread mail"]);
            none["accounts"][0]["trouble"] = json!("refused");
            assert_eq!(says(none.clone()), ["Sign-in failed", "Sign in again on your computer."]);
            // One that works is enough.
            none["accounts"].as_array_mut().unwrap().push(json!({"id": "a2", "address": "x@example.com", "synced": 5, "trouble": null}));
            assert_eq!(says(none.clone()), ["No unread mail"]);
            // Never any mail from either, and one of them can sign in.
            for trouble in ["server", "offline", "certificate"] {
                none["accounts"][0]["synced"] = json!(null);
                none["accounts"][1]["synced"] = json!(null);
                none["accounts"][1]["trouble"] = json!(trouble);
                mailbox::snapshot(&a.mailbox, json!({"available": false}), cx);
                mailbox::snapshot(&a.mailbox, none.clone(), cx);
                assert_eq!(a.last().0, ["Can't get mail", "Check Email on your computer."], "{trouble}");
            }
            // There was some before: what is known counts.
            none["accounts"][1]["synced"] = json!(5);
            mailbox::snapshot(&a.mailbox, none.clone(), cx);
            assert_eq!(a.last().0, ["No unread mail"]);
            none["accounts"] = json!([]);
            mailbox::snapshot(&a.mailbox, none, cx);
            assert_eq!(a.last().0, ["No accounts"]);
        });
    }

    /// Every page fits the round screen, with the longest words too.
    #[gpui::test]
    fn every_page_fits_the_arc(cx: &mut gpui::TestAppContext) {
        cx.update(|cx| {
            let a = arc();
            let fits = |screen: &Value| {
                let messages = screen["messages"].as_array().unwrap();
                let surface = arc_core::a2ui::surface_from_messages(messages).unwrap().unwrap();
                // Long words end in "…"; nothing is taller than the screen.
                if let Err(e) = arc_display::Display::check_drawing(&surface) {
                    assert!(!e.contains("px tall") && !e.contains("px wide"), "{e}");
                }
            };
            let mut mails: Vec<Value> = (1..7).map(|n| mail(n, false)).collect();
            for m in &mut mails[..5] {
                m["from"]["name"] = json!("Maximiliane Wolfeschlegelsteinhausen-Bergerdorff of the Long Names");
                m["subject"] = json!("Your invoice for December and a few words on what changes in January, as it is a long one ".repeat(4));
            }
            let mut long = snap(mails);
            long["unread"] = json!(1234);
            mailbox::snapshot(&a.mailbox, long, cx);
            let (_, names, screen) = a.last();
            fits(&screen);
            a.press(&names[2]);
            let (_, names, screen) = a.last();
            fits(&screen);
            a.press(&names[0]);
            fits(&a.last().2);
            for state in [json!({"available": false}), snap(vec![]), json!({"accounts": []}), json!({"accounts": [{"trouble": "refused"}]}), json!({"accounts": [{"trouble": "server"}]})] {
                mailbox::snapshot(&a.mailbox, state, cx);
                fits(&a.last().2);
            }
        });
    }

    /// The real connection: it says the screen, hears a press, and ends with
    /// Email.
    #[gpui::test]
    async fn the_connection_ends_with_email(cx: &mut gpui::TestAppContext) {
        cx.executor().allow_parking();
        let (ours, theirs) = UnixStream::pair().unwrap();
        theirs.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
        let mailbox = mailbox::Mailbox::new(Rc::new(|_, _, _| {}));
        cx.update(|cx| {
            mailbox::snapshot(&mailbox, snap(vec![mail(1, false)]), cx);
            start(&mailbox, ours, cx);
        });
        let mut lines = BufReader::new(theirs.try_clone().unwrap());
        let mut line = String::new();
        lines.read_line(&mut line).unwrap();
        let screen: Value = serde_json::from_str(&line).unwrap();
        assert!(line.contains("Sender 1") && screen["inner"] == false);
        let name = screen["messages"][0]["updateComponents"]["components"].as_array().unwrap().iter().find_map(|p| p["on"]["press"]["event"]["name"].as_str()).unwrap().to_string();
        (&theirs).write_all(format!("{}\n", json!({"press": name})).as_bytes()).unwrap();
        for _ in 0..500 {
            cx.run_until_parked();
            if mailbox.borrow().screen.as_ref().unwrap().open.is_some() {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        line.clear();
        lines.read_line(&mut line).unwrap();
        assert!(line.contains("Mark read"));
        stop(&mailbox);
        line.clear();
        assert_eq!(lines.read_line(&mut line).unwrap(), 0);
    }
}
