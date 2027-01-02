//! Reading mail: the part of IMAP4rev1 (RFC 3501, with MOVE, UIDPLUS and
//! SPECIAL-USE where the server has them) an inbox needs. What the server
//! says is not trusted: every answer has a size and a depth it may not pass,
//! and every text of ours goes out quoted or counted, never as it is.

use std::io::{BufRead, BufReader, Read, Write};

use base64::{engine::general_purpose::STANDARD, Engine};

use super::tls::{self, Stream, Trust};
use crate::Trouble;

/// The most one answer may hold, its literals included, unless a call asks
/// for more.
const ANSWER: usize = 4 * 1024 * 1024;
/// How deep a server may nest lists (a mail in a mail in a mail).
const DEPTH: usize = 40;
/// The values in the answers about mails to one command: a list takes two
/// bytes on the wire and many more here.
const VALUES: usize = 200_000;
/// Untagged answers to one command.
const ANSWERS: usize = 20_000;

/// A value of an answer.
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Atom(String),
    Text(Vec<u8>),
    List(Vec<Value>),
    Nil,
}

impl Value {
    pub fn text(&self) -> Option<String> {
        match self {
            Value::Atom(a) => Some(a.clone()),
            Value::Text(t) => Some(String::from_utf8_lossy(t).into_owned()),
            _ => None,
        }
    }

    pub fn list(&self) -> Option<&[Value]> {
        match self {
            Value::List(l) => Some(l),
            _ => None,
        }
    }

    pub fn number(&self) -> Option<u64> {
        match self {
            Value::Atom(a) => a.parse().ok(),
            _ => None,
        }
    }
}

/// The values of one answer (its bytes, literals in place).
fn values(raw: &[u8], left: &mut usize) -> Option<Vec<Value>> {
    let mut at = 0;
    let out = list(raw, &mut at, 0, left)?;
    (at == raw.len()).then_some(out)
}

fn list(raw: &[u8], at: &mut usize, depth: usize, left: &mut usize) -> Option<Vec<Value>> {
    if depth > DEPTH {
        return None;
    }
    let mut out = Vec::new();
    while let Some(&b) = raw.get(*at) {
        if !matches!(b, b' ' | b'\r' | b'\n' | b')') {
            *left = left.checked_sub(1)?;
        }
        match b {
            b' ' | b'\r' | b'\n' => *at += 1,
            b')' if depth > 0 => {
                *at += 1;
                return Some(out);
            }
            b'(' => {
                *at += 1;
                out.push(Value::List(list(raw, at, depth + 1, left)?));
            }
            b'"' => {
                *at += 1;
                let mut text = Vec::new();
                loop {
                    match raw.get(*at)? {
                        b'"' => break,
                        b'\\' => {
                            *at += 1;
                            text.push(*raw.get(*at)?);
                        }
                        b => text.push(*b),
                    }
                    *at += 1;
                }
                *at += 1;
                out.push(Value::Text(text));
            }
            b'{' => {
                let end = *at + raw[*at..].iter().position(|b| *b == b'}')?;
                let n: usize = std::str::from_utf8(&raw[*at + 1..end]).ok()?.parse().ok()?;
                let start = end.checked_add(3)?;
                let stop = start.checked_add(n)?;
                out.push(Value::Text(raw.get(start..stop)?.to_vec()));
                *at = stop;
            }
            _ => {
                // `BODY[HEADER.FIELDS (FROM TO)]` is one atom.
                let start = *at;
                let mut brackets = 0usize;
                while let Some(&b) = raw.get(*at) {
                    match b {
                        b'[' => brackets += 1,
                        b']' => brackets = brackets.saturating_sub(1),
                        b' ' | b'(' | b')' if brackets == 0 => break,
                        b'\r' | b'\n' => break,
                        _ => {}
                    }
                    *at += 1;
                }
                if *at == start {
                    return None;
                }
                let atom = String::from_utf8_lossy(&raw[start..*at]).into_owned();
                out.push(if atom.eq_ignore_ascii_case("NIL") { Value::Nil } else { Value::Atom(atom) });
            }
        }
    }
    (depth == 0).then_some(out)
}

/// A name or a password as a command carries it.
enum Word {
    Quoted(String),
    Literal(Vec<u8>),
}

fn word(text: &str) -> Word {
    if text.bytes().all(|b| (0x20..0x7f).contains(&b)) {
        Word::Quoted(format!("\"{}\"", text.replace('\\', "\\\\").replace('"', "\\\"")))
    } else {
        Word::Literal(text.as_bytes().to_vec())
    }
}

/// How a command ended.
enum Ended {
    Ok,
    /// `NO` or `BAD`, with the server's words.
    No(String),
}

fn is_body(name: &str) -> bool {
    name.len() >= 5 && name.as_bytes()[..5].eq_ignore_ascii_case(b"BODY[")
}

/// A fetched mail's values by name.
pub struct Fetched {
    pub uid: u32,
    values: Vec<(String, Value)>,
}

impl Fetched {
    pub fn get(&self, name: &str) -> Option<&Value> {
        self.values.iter().find(|(n, _)| n.eq_ignore_ascii_case(name)).map(|(_, v)| v)
    }

    /// The one `BODY[…]` asked for.
    pub fn body(&self) -> Option<&[u8]> {
        self.values.iter().find(|(n, _)| is_body(n)).and_then(|(_, v)| match v {
            Value::Text(t) => Some(t.as_slice()),
            Value::Atom(a) => Some(a.as_bytes()),
            _ => None,
        })
    }

    fn into_body(self) -> Option<Vec<u8>> {
        self.values.into_iter().find(|(n, _)| is_body(n)).and_then(|(_, v)| match v {
            Value::Text(t) => Some(t),
            Value::Atom(a) => Some(a.into_bytes()),
            _ => None,
        })
    }

    pub fn flag(&self, flag: &str) -> bool {
        self.get("FLAGS").and_then(Value::list).is_some_and(|l| l.iter().any(|f| matches!(f, Value::Atom(a) if a.eq_ignore_ascii_case(flag))))
    }
}

fn fetched(values: Vec<Value>) -> Option<Fetched> {
    // `12 FETCH (UID 5 FLAGS (\Seen) …)`
    let Ok([Value::Atom(_), Value::Atom(what), Value::List(items)]) = <[Value; 3]>::try_from(values) else { return None };
    if !what.eq_ignore_ascii_case("FETCH") {
        return None;
    }
    let mut out = Vec::new();
    let mut items = items.into_iter();
    while let (Some(name), Some(value)) = (items.next(), items.next()) {
        // `BODY[1]<0>` is `BODY[1]` from its start.
        let Value::Atom(name) = name else { return None };
        out.push((name, value));
    }
    let uid = out.iter().find(|(n, _)| n.eq_ignore_ascii_case("UID")).and_then(|(_, v)| v.number())?;
    Some(Fetched { uid: u32::try_from(uid).ok()?, values: out })
}

/// A folder the server lists.
#[derive(Clone, Debug, PartialEq)]
pub struct Folder {
    /// As the server wrote it (modified UTF-7): only ever sent back.
    pub name: String,
    pub flags: Vec<String>,
}

impl Folder {
    fn is(&self, flag: &str) -> bool {
        self.flags.iter().any(|f| f.eq_ignore_ascii_case(flag))
    }
}

/// Where archived mail goes: the folder marked so, else the one with every
/// mail (Gmail's), else one called Archive.
pub fn archive_of(folders: &[Folder]) -> Option<&Folder> {
    let open = || folders.iter().filter(|f| !f.is("\\Noselect") && !f.is("\\NonExistent"));
    open().find(|f| f.is("\\Archive")).or_else(|| open().find(|f| f.is("\\All"))).or_else(|| open().find(|f| last(&f.name, "Archive") || last(&f.name, "Archiv")))
}

pub fn sent_of(folders: &[Folder]) -> Option<&Folder> {
    let open = || folders.iter().filter(|f| !f.is("\\Noselect") && !f.is("\\NonExistent"));
    open().find(|f| f.is("\\Sent")).or_else(|| open().find(|f| last(&f.name, "Sent")))
}

/// Is `name` the folder `wanted`, at the top or under INBOX?
fn last(name: &str, wanted: &str) -> bool {
    name.eq_ignore_ascii_case(wanted) || (name.len() == wanted.len() + 6 && name.as_bytes()[..5].eq_ignore_ascii_case(b"INBOX") && name.as_bytes()[6..].eq_ignore_ascii_case(wanted.as_bytes()))
}

pub struct Imap<S: Read + Write = Stream> {
    stream: BufReader<S>,
    tag: u32,
    capabilities: Vec<String>,
    /// The last command has had its end, a no included: the next one's
    /// answers are its own. Else the place in the talk is unknown.
    pub settled: bool,
}

impl Imap<Stream> {
    /// Connects and signs in.
    pub fn open(trust: &Trust, host: &str, port: u16, user: &str, password: &str) -> Result<Self, Trouble> {
        Imap::start(trust.connect(host, port)?, user, password)
    }
}

impl<S: Read + Write> Imap<S> {
    pub fn start(stream: S, user: &str, password: &str) -> Result<Self, Trouble> {
        let mut imap = Imap { stream: BufReader::new(stream), tag: 0, capabilities: Vec::new(), settled: false };
        let greeting = imap.answer(&mut { ANSWER })?;
        if !greeting.starts_with(b"* OK") {
            // `BYE`: not now. `PREAUTH` would be somebody else's sign-in.
            return Err(if greeting.starts_with(b"* BYE") { Trouble::Offline } else { Trouble::Server });
        }
        imap.ask_capabilities()?;
        imap.sign_in(user, password)?;
        imap.ask_capabilities()?;
        Ok(imap)
    }

    fn can(&self, what: &str) -> bool {
        self.capabilities.iter().any(|c| c.eq_ignore_ascii_case(what))
    }

    fn write(&mut self, bytes: &[u8]) -> Result<(), Trouble> {
        let stream = self.stream.get_mut();
        stream.write_all(bytes).and_then(|()| stream.flush()).map_err(|e| tls::trouble_of(&e))
    }

    /// One answer with its literals, without its last line break.
    fn answer(&mut self, left: &mut usize) -> Result<Vec<u8>, Trouble> {
        let mut out: Vec<u8> = Vec::new();
        loop {
            let start = out.len();
            let n = self.stream.by_ref().take(*left as u64).read_until(b'\n', &mut out).map_err(|e| tls::trouble_of(&e))?;
            if n == 0 {
                return Err(if *left == 0 { Trouble::Server } else { Trouble::Offline });
            }
            *left -= n;
            if !out.ends_with(b"\r\n") {
                return Err(if *left == 0 { Trouble::Server } else { Trouble::Offline });
            }
            let line = &out[start..out.len() - 2];
            let literal = line.ends_with(b"}").then(|| line.iter().rposition(|b| *b == b'{')).flatten().and_then(|at| std::str::from_utf8(&line[at + 1..line.len() - 1]).ok()?.parse::<usize>().ok());
            let Some(n) = literal else {
                out.truncate(out.len() - 2);
                return Ok(out);
            };
            if n > *left {
                return Err(Trouble::Server);
            }
            *left -= n;
            let at = out.len();
            out.resize(at + n, 0);
            self.stream.read_exact(&mut out[at..]).map_err(|e| tls::trouble_of(&e))?;
        }
    }

    fn send(&mut self, command: &[u8]) -> Result<String, Trouble> {
        self.tag += 1;
        self.settled = false;
        let tag = format!("a{}", self.tag);
        self.write(&[tag.as_bytes(), b" ", command].concat())?;
        Ok(tag)
    }

    /// The answers up to the command's end, or to a `+` (`None`) when one may come.
    fn until(&mut self, tag: &str, goes_on: bool, most: usize, out: &mut Vec<Vec<u8>>) -> Result<Option<Ended>, Trouble> {
        let mut left = most;
        loop {
            let answer = self.answer(&mut left)?;
            if let Some(rest) = answer.strip_prefix(tag.as_bytes()).and_then(|r| r.strip_prefix(b" ")) {
                self.settled = true;
                let rest = String::from_utf8_lossy(rest).into_owned();
                let (word, words) = rest.split_once(' ').unwrap_or((&rest, ""));
                return Ok(Some(if word.eq_ignore_ascii_case("OK") { Ended::Ok } else { Ended::No(words.into()) }));
            }
            if answer.starts_with(b"+") {
                if goes_on {
                    return Ok(None);
                }
                return Err(Trouble::Server);
            }
            let Some(rest) = answer.strip_prefix(b"* ") else { return Err(Trouble::Server) };
            if out.len() >= ANSWERS {
                return Err(Trouble::Server);
            }
            out.push(rest.to_vec());
        }
    }

    /// A command of our own words.
    fn run(&mut self, command: &str, most: usize) -> Result<(Vec<Vec<u8>>, Ended), Trouble> {
        debug_assert!(!command.contains(['\r', '\n']));
        let tag = self.send(format!("{command}\r\n").as_bytes())?;
        let mut out = Vec::new();
        let ended = self.until(&tag, false, most, &mut out)?.ok_or(Trouble::Server)?;
        Ok((out, ended))
    }

    /// The same, where anything but OK is trouble.
    fn must(&mut self, command: &str, most: usize) -> Result<Vec<Vec<u8>>, Trouble> {
        match self.run(command, most)? {
            (out, Ended::Ok) => Ok(out),
            _ => Err(Trouble::Server),
        }
    }

    fn ask_capabilities(&mut self) -> Result<(), Trouble> {
        let answers = self.must("CAPABILITY", ANSWER)?;
        self.capabilities = answers.iter().filter_map(|a| a.strip_prefix(b"CAPABILITY ")).flat_map(|a| String::from_utf8_lossy(a).split(' ').map(str::to_string).collect::<Vec<_>>()).collect();
        Ok(())
    }

    fn sign_in(&mut self, user: &str, password: &str) -> Result<(), Trouble> {
        let mut out = Vec::new();
        let ended = if self.can("AUTH=PLAIN") {
            let tag = self.send(b"AUTHENTICATE PLAIN\r\n")?;
            match self.until(&tag, true, ANSWER, &mut out)? {
                Some(ended) => Some(ended),
                None => {
                    let line = STANDARD.encode(format!("\0{user}\0{password}"));
                    self.write(format!("{line}\r\n").as_bytes())?;
                    self.until(&tag, false, ANSWER, &mut out)?
                }
            }
        } else if self.can("LOGINDISABLED") {
            return Err(Trouble::Server);
        } else {
            self.login(user, password, &mut out)?
        };
        match ended {
            Some(Ended::Ok) => Ok(()),
            // The server's own trouble, not the password's.
            Some(Ended::No(words)) if ["[UNAVAILABLE]", "[INUSE]", "[LIMIT]", "[SERVERBUG]"].iter().any(|c| words.to_ascii_uppercase().starts_with(c)) => Err(Trouble::Offline),
            Some(Ended::No(_)) => Err(Trouble::Refused),
            None => Err(Trouble::Server),
        }
    }

    fn login(&mut self, user: &str, password: &str, out: &mut Vec<Vec<u8>>) -> Result<Option<Ended>, Trouble> {
        self.tag += 1;
        let tag = format!("a{}", self.tag);
        let mut line = format!("{tag} LOGIN").into_bytes();
        for text in [user, password] {
            line.push(b' ');
            match word(text) {
                Word::Quoted(q) => line.extend(q.as_bytes()),
                Word::Literal(bytes) => {
                    line.extend(format!("{{{}}}\r\n", bytes.len()).as_bytes());
                    self.write(&line)?;
                    if let Some(ended) = self.until(&tag, true, ANSWER, out)? {
                        return Ok(Some(ended));
                    }
                    line = bytes;
                }
            }
        }
        line.extend(b"\r\n");
        self.write(&line)?;
        self.until(&tag, false, ANSWER, out)
    }

    /// Opens the inbox; its UIDVALIDITY.
    pub fn select_inbox(&mut self) -> Result<u32, Trouble> {
        let answers = self.must("SELECT INBOX", ANSWER)?;
        let validity = answers.iter().find_map(|a| {
            let a = String::from_utf8_lossy(a).to_ascii_uppercase();
            a.strip_prefix("OK [UIDVALIDITY ")?.split(']').next()?.trim().parse().ok()
        });
        validity.ok_or(Trouble::Server)
    }

    /// The UIDs of the inbox's mails since a day (`1-Jan-2027`).
    pub fn since(&mut self, day: &str) -> Result<Vec<u32>, Trouble> {
        let answers = self.must(&format!("UID SEARCH SINCE {day} UNDELETED"), ANSWER)?;
        Ok(answers.iter().filter_map(|a| a.strip_prefix(b"SEARCH")).flat_map(|a| String::from_utf8_lossy(a).split_whitespace().filter_map(|n| n.parse().ok()).collect::<Vec<u32>>()).collect())
    }

    /// `what` of each of `uids`; an answer about another mail is left out.
    pub fn fetch(&mut self, uids: &[u32], what: &str, most: usize) -> Result<Vec<Fetched>, Trouble> {
        if uids.is_empty() {
            return Ok(Vec::new());
        }
        let set = uids.iter().map(u32::to_string).collect::<Vec<_>>().join(",");
        let answers = self.must(&format!("UID FETCH {set} ({what})"), most)?;
        let mut left = VALUES;
        // Each answer goes as soon as it is taken apart.
        let got = answers.into_iter().filter_map(|a| fetched(values(&a, &mut left)?)).filter(|f| uids.contains(&f.uid)).collect();
        // One mail must not use up what its neighbours need: asked for alone,
        // each has all of it.
        if left == 0 && uids.len() > 1 {
            return Err(Trouble::Server);
        }
        Ok(got)
    }

    /// At most `most` bytes of one part of a mail.
    pub fn part(&mut self, uid: u32, section: &str, most: usize) -> Result<Vec<u8>, Trouble> {
        debug_assert!(section.bytes().all(|b| b.is_ascii_digit() || b == b'.'));
        let got = self.fetch(&[uid], &format!("UID BODY.PEEK[{section}]<0.{most}>"), most.saturating_add(64 * 1024))?;
        Ok(got.into_iter().find_map(Fetched::into_body).unwrap_or_default())
    }

    pub fn mark_seen(&mut self, uid: u32, seen: bool) -> Result<(), Trouble> {
        self.must(&format!("UID STORE {uid} {}FLAGS.SILENT (\\Seen)", if seen { '+' } else { '-' }), ANSWER).map(|_| ())
    }

    pub fn folders(&mut self) -> Result<Vec<Folder>, Trouble> {
        let special = if self.can("SPECIAL-USE") && self.can("LIST-EXTENDED") { " RETURN (SPECIAL-USE)" } else { "" };
        let answers = self.must(&format!("LIST \"\" \"*\"{special}"), ANSWER)?;
        Ok(answers
            .iter()
            .filter_map(|a| match values(a.strip_prefix(b"LIST ")?, &mut { VALUES })?.as_slice() {
                [Value::List(flags), _, name] => Some(Folder { name: name.text()?, flags: flags.iter().filter_map(Value::text).collect() }),
                _ => None,
            })
            .collect())
    }

    /// A folder's name as a command carries it; the server's own names are
    /// plain ASCII (modified UTF-7).
    fn folder(name: &str) -> Result<String, Trouble> {
        match word(name) {
            Word::Quoted(q) => Ok(q),
            Word::Literal(_) => Err(Trouble::Server),
        }
    }

    pub fn create(&mut self, name: &str) -> Result<(), Trouble> {
        let name = Self::folder(name)?;
        self.must(&format!("CREATE {name}"), ANSWER).map(|_| ())
    }

    /// Moves a mail out of the inbox. Without MOVE it is copied and marked
    /// deleted; only that one mail is ever expunged.
    pub fn move_to(&mut self, uid: u32, folder: &str) -> Result<(), Trouble> {
        let folder = Self::folder(folder)?;
        if self.can("MOVE") {
            return self.must(&format!("UID MOVE {uid} {folder}"), ANSWER).map(|_| ());
        }
        self.must(&format!("UID COPY {uid} {folder}"), ANSWER)?;
        self.must(&format!("UID STORE {uid} +FLAGS.SILENT (\\Deleted)"), ANSWER)?;
        if self.can("UIDPLUS") {
            self.must(&format!("UID EXPUNGE {uid}"), ANSWER)?;
        }
        Ok(())
    }

    /// Puts a mail, already read, into a folder.
    pub fn append(&mut self, folder: &str, mail: &[u8]) -> Result<(), Trouble> {
        let folder = Self::folder(folder)?;
        let tag = self.send(format!("APPEND {folder} (\\Seen) {{{}}}\r\n", mail.len()).as_bytes())?;
        let mut out = Vec::new();
        if self.until(&tag, true, ANSWER, &mut out)?.is_some() {
            return Err(Trouble::Server);
        }
        self.write(mail)?;
        self.write(b"\r\n")?;
        match self.until(&tag, false, ANSWER, &mut out)? {
            Some(Ended::Ok) => Ok(()),
            _ => Err(Trouble::Server),
        }
    }

    pub fn bye(mut self) {
        let _ = self.run("LOGOUT", ANSWER);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io;

    /// A server that has said everything already; what we say is kept.
    struct Script {
        says: io::Cursor<Vec<u8>>,
        heard: std::rc::Rc<std::cell::RefCell<Vec<u8>>>,
    }

    impl Read for Script {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            self.says.read(buf)
        }
    }

    impl Write for Script {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            self.heard.borrow_mut().extend(buf);
            Ok(buf.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    fn script(says: &[u8]) -> (Imap<Script>, std::rc::Rc<std::cell::RefCell<Vec<u8>>>) {
        let heard = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        (Imap { stream: BufReader::new(Script { says: io::Cursor::new(says.to_vec()), heard: heard.clone() }), tag: 0, capabilities: Vec::new(), settled: false }, heard)
    }

    #[test]
    fn values_are_taken_apart() {
        let got = values(b"12 FETCH (UID 5 FLAGS (\\Seen $x) BODY[HEADER.FIELDS (FROM TO)] {5}\r\na)\"\r\n X \"q\\\"\\\\\" Y NIL)", &mut 100).unwrap();
        let f = fetched(got).unwrap();
        assert_eq!((f.uid, f.flag("\\SEEN"), f.flag("\\Deleted")), (5, true, false));
        assert_eq!(f.body(), Some(b"a)\"\r\n".as_slice()));
        assert_eq!((f.get("x"), f.get("Y")), (Some(&Value::Text(b"q\"\\".to_vec())), Some(&Value::Nil)));
        for bad in [&b"(a"[..], b"a)", b"\"a", b"{9}\r\nab", b"{99999999999999999999}\r\n", b"{18446744073709551615}\r\n", b"{x}\r\n", b"\"\\"] {
            assert_eq!(values(bad, &mut 100), None, "{:?}", String::from_utf8_lossy(bad));
        }
        assert_eq!(values("(".repeat(100_000).as_bytes(), &mut { VALUES }), None, "too deep");
        assert_eq!(values("()".repeat(VALUES + 1).as_bytes(), &mut { VALUES }), None, "too many");
    }

    /// Cut anywhere, or with any byte changed, an answer is refused or read;
    /// it never brings the program down.
    #[test]
    fn a_broken_answer_is_only_refused() {
        let whole = b"1 FETCH (UID 7 FLAGS () BODYSTRUCTURE ((\"text\" \"plain\" (\"charset\" \"utf-8\") NIL NIL \"7bit\" 5 1)(\"image\" \"png\" NIL NIL NIL \"base64\" 9) \"mixed\") BODY[1]<0> {5}\r\nhello)";
        for cut in 0..whole.len() {
            let _ = values(&whole[..cut], &mut 100).and_then(fetched);
            for b in [b'(', b')', b'"', b'{', b'}', b'\\', b'[', b']', b'9', 0, 0xff] {
                let mut changed = whole.to_vec();
                changed[cut] = b;
                let _ = values(&changed, &mut 100).and_then(fetched);
            }
        }
    }

    #[test]
    fn an_answer_has_a_size() {
        let (mut imap, _) = script(b"* 1 FETCH (UID 1 BODY[1] {4000000000}\r\n");
        assert_eq!(imap.fetch(&[1], "UID BODY.PEEK[1]", 1000).err(), Some(Trouble::Server));
        let (mut imap, _) = script("x".repeat(5000).as_bytes());
        assert_eq!(imap.fetch(&[1], "UID", 1000).err(), Some(Trouble::Server));
        let (mut imap, _) = script(b"* 1 FETCH (UID 1)\r\n");
        assert_eq!(imap.fetch(&[1], "UID", 1000).err(), Some(Trouble::Offline), "cut off");
    }

    #[test]
    fn a_password_goes_out_quoted_or_counted() {
        let (mut imap, heard) = script(b"a1 OK in\r\n");
        imap.login("anna", "a \"b\\", &mut Vec::new()).unwrap();
        assert_eq!(heard.borrow().as_slice(), b"a1 LOGIN \"anna\" \"a \\\"b\\\\\"\r\n");
        let (mut imap, heard) = script(b"+ go\r\na1 OK in\r\n");
        imap.login("anna", "pä\r\na2 DELETE INBOX", &mut Vec::new()).unwrap();
        assert_eq!(heard.borrow().as_slice(), "a1 LOGIN \"anna\" {20}\r\npä\r\na2 DELETE INBOX\r\n".as_bytes());
    }

    #[test]
    fn a_sign_in_is_refused_or_later() {
        for (answer, trouble) in [("NO [AUTHENTICATIONFAILED] no", Trouble::Refused), ("NO [UNAVAILABLE] later", Trouble::Offline), ("BAD what", Trouble::Refused)] {
            let (mut imap, _) = script(format!("a1 {answer}\r\n").as_bytes());
            assert_eq!(imap.sign_in("anna", "x"), Err(trouble), "{answer}");
        }
        let (mut imap, heard) = script(b"");
        imap.capabilities = vec!["LOGINDISABLED".into()];
        assert_eq!(imap.sign_in("anna", "x"), Err(Trouble::Server));
        assert!(heard.borrow().is_empty(), "the password stays here");
    }

    #[test]
    fn the_archive_is_found() {
        let f = |name: &str, flags: &[&str]| Folder { name: name.into(), flags: flags.iter().map(|f| f.to_string()).collect() };
        let marked = [f("Archive", &[]), f("Alt", &["\\Archive"]), f("[Gmail]/All Mail", &["\\All"]), f("Gesendet", &["\\Sent"])];
        assert_eq!(archive_of(&marked).unwrap().name, "Alt");
        assert_eq!(archive_of(&[marked[0].clone(), marked[2].clone()]).unwrap().name, "[Gmail]/All Mail");
        assert_eq!(archive_of(&[f("INBOX.Archive", &[])]).unwrap().name, "INBOX.Archive");
        assert_eq!(archive_of(&[f("Archive", &["\\Noselect"])]), None);
        assert_eq!(sent_of(&marked).unwrap().name, "Gesendet");
        assert!(!last("ÄÄÄÄÄÄ", "Archive"));
    }

    #[test]
    fn a_mail_is_never_expunged_with_others() {
        let (mut imap, heard) = script(b"a1 OK\r\na2 OK\r\n");
        imap.move_to(7, "Old \"mail\"").unwrap();
        assert_eq!(heard.borrow().as_slice(), b"a1 UID COPY 7 \"Old \\\"mail\\\"\"\r\na2 UID STORE 7 +FLAGS.SILENT (\\Deleted)\r\n");
    }
}
