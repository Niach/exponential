//! A mail taken apart into what a screen shows: plain text with its links,
//! and a list of what is attached. Nothing in a mail is loaded, run or
//! followed; a link is the address it really goes to, beside its words.

use base64::{alphabet, engine::general_purpose::GeneralPurposeConfig, engine::DecodePaddingMode, engine::GeneralPurpose, Engine};
use mail_parser::{decoders::charsets::map::charset_decoder, decoders::html::add_html_token, DateTime, HeaderValue, MessageParser, MimeHeaders};
use serde::{Deserialize, Serialize};

use super::imap::Value;

/// The most of a mail's text that is fetched and kept.
pub const TEXT: usize = 256 * 1024;
/// The header fields [`headers`] reads.
pub const FIELDS: &str = "FROM REPLY-TO TO CC SUBJECT DATE MESSAGE-ID REFERENCES";

const LINKS: usize = 2000;
const PEOPLE: usize = 200;
const ATTACHMENTS: usize = 50;
const PREVIEW: usize = 140;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Person {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
    pub address: String,
}

/// A piece of a mail's text; with `url`, the words of a link.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Run {
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Attachment {
    /// Where it is in the mail (`2.1`).
    pub section: String,
    pub name: String,
    pub mime: String,
    /// About how many bytes.
    pub size: u64,
    pub encoding: String,
}

/// The part that is shown as the mail's text.
#[derive(Clone, Debug, PartialEq)]
pub struct TextPart {
    pub section: String,
    pub html: bool,
    pub charset: String,
    pub encoding: String,
    pub size: u64,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Headers {
    pub from: Person,
    #[serde(default)]
    pub reply_to: Vec<Person>,
    #[serde(default)]
    pub to: Vec<Person>,
    #[serde(default)]
    pub cc: Vec<Person>,
    pub subject: String,
    /// The sender's own claim, in seconds.
    pub date: i64,
    #[serde(default)]
    pub message_id: String,
    #[serde(default)]
    pub references: Vec<String>,
}

/// `text` without what cannot be seen or turns the reading direction around:
/// control characters (line breaks and tabs stay), bidi embeddings and
/// overrides, and characters without a width that only pad.
pub fn visible(text: &str) -> String {
    text.chars()
        .filter(|c| match c {
            '\n' | '\t' => true,
            '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{200b}' | '\u{2060}' | '\u{feff}' | '\u{34f}' | '\u{ad}' | '\u{2028}' | '\u{2029}' => false,
            c => !c.is_control(),
        })
        .collect()
}

/// One line of at most `most` characters.
fn line(text: &str, most: usize) -> String {
    let words = visible(text);
    let mut out = String::new();
    for (n, c) in words.split_whitespace().flat_map(|w| std::iter::once(' ').chain(w.chars())).skip(1).enumerate() {
        if n == most {
            out.push('…');
            break;
        }
        out.push(c);
    }
    out
}

/// An address a link may go to, written out as it is: the web or a new mail,
/// a foreign script's host in its ASCII form, nothing before an `@` that
/// could be taken for the host.
pub fn link(url: &str) -> Option<String> {
    let mut url = url::Url::parse(url.trim()).ok()?;
    match url.scheme() {
        "http" | "https" => {
            url.host_str().filter(|h| !h.is_empty())?;
            url.set_username("").ok()?;
            url.set_password(None).ok()?;
        }
        "mailto" => {}
        _ => return None,
    }
    let url = url.to_string();
    (url.len() <= 4000).then_some(url)
}

fn people(value: Option<&mail_parser::Address<'_>>) -> Vec<Person> {
    let one = |a: &mail_parser::Addr<'_>| {
        let address = line(a.address()?, 320);
        let name = line(a.name().unwrap_or_default(), 200);
        (!address.is_empty()).then(|| Person { name: if name == address { String::new() } else { name }, address })
    };
    value.map(|v| v.iter().filter_map(one).take(PEOPLE).collect()).unwrap_or_default()
}

/// A message id as it may go into a reply's headers.
fn id(text: &str) -> Option<String> {
    let id = text.trim().trim_start_matches('<').trim_end_matches('>');
    (!id.is_empty() && id.len() <= 500 && id.bytes().all(|b| (0x21..0x7f).contains(&b) && b != b'<' && b != b'>')).then(|| id.to_string())
}

pub fn headers(raw: &[u8]) -> Headers {
    let Some(m) = MessageParser::default().parse_headers(raw) else { return Headers::default() };
    let references = match m.references() {
        HeaderValue::Text(t) => id(t).into_iter().collect(),
        HeaderValue::TextList(l) => l.iter().filter_map(|t| id(t)).collect::<Vec<_>>(),
        _ => Vec::new(),
    };
    Headers {
        from: people(m.from()).into_iter().next().unwrap_or_default(),
        reply_to: people(m.reply_to()),
        to: people(m.to()),
        cc: people(m.cc()),
        subject: line(m.subject().unwrap_or_default(), 400),
        date: m.date().filter(|d| d.is_valid()).map_or(0, DateTime::to_timestamp),
        message_id: m.message_id().and_then(id).unwrap_or_default(),
        references: references.into_iter().rev().take(20).rev().collect(),
    }
}

/// `17-Jul-2026 02:44:25 +0200` in seconds.
pub fn internal_date(text: &str) -> Option<i64> {
    let date = DateTime::parse_rfc822(&text.trim().replacen('-', " ", 2))?;
    date.is_valid().then(|| date.to_timestamp())
}

/// The day of `seconds` as SEARCH wants it (`1-Jan-2027`).
pub fn search_day(seconds: i64) -> String {
    const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    let d = DateTime::from_timestamp(seconds);
    format!("{}-{}-{}", d.day, MONTHS[(usize::from(d.month).max(1) - 1) % 12], d.year)
}

/// A leaf of a mail's structure.
struct Leaf {
    section: String,
    mime: String,
    params: Vec<(String, String)>,
    named: bool,
    attached: bool,
    has_id: bool,
    encoding: String,
    size: u64,
}

fn params(value: Option<&Value>) -> Vec<(String, String)> {
    let list = value.and_then(Value::list).unwrap_or_default();
    list.chunks_exact(2).filter_map(|p| Some((p[0].text()?.to_ascii_lowercase(), p[1].text()?))).collect()
}

fn leaves(part: &[Value], section: &str, out: &mut Vec<Leaf>) {
    if matches!(part.first(), Some(Value::List(_))) {
        for (n, child) in part.iter().map_while(Value::list).enumerate() {
            let under = if section.is_empty() { format!("{}", n + 1) } else { format!("{section}.{}", n + 1) };
            leaves(child, &under, out);
        }
        return;
    }
    let text = |n: usize| part.get(n).and_then(Value::text).unwrap_or_default();
    let mime = format!("{}/{}", text(0), text(1)).to_ascii_lowercase();
    let disposition_at = match mime.as_str() {
        "message/rfc822" | "message/global" => 11,
        m if m.starts_with("text/") => 9,
        _ => 8,
    };
    let disposition = part.get(disposition_at).and_then(Value::list).unwrap_or_default();
    let mut all = params(part.get(2));
    let named_by = |k: &str| k.starts_with("filename") || k.starts_with("name");
    let of_disposition = params(disposition.get(1));
    let named = all.iter().chain(&of_disposition).any(|(k, _)| named_by(k));
    all.extend(of_disposition);
    out.push(Leaf {
        section: if section.is_empty() { "1".into() } else { section.into() },
        mime,
        named,
        attached: disposition.first().and_then(Value::text).is_some_and(|d| d.eq_ignore_ascii_case("attachment")),
        has_id: matches!(part.get(3), Some(Value::Text(_))),
        encoding: text(5).to_ascii_lowercase(),
        size: part.get(6).and_then(Value::number).unwrap_or(0),
        params: all,
    });
}

/// The name among a part's parameters, encoded in any of the ways there are.
fn name(params: &[(String, String)]) -> String {
    let mut mail = b"Content-Type: application/octet-stream\r\nContent-Disposition: attachment".to_vec();
    let disposition = params.iter().any(|(k, _)| k.starts_with("filename"));
    for (k, v) in params {
        let Some(rest) = k.strip_prefix(if disposition { "filename" } else { "name" }) else { continue };
        if !rest.bytes().all(|b| b.is_ascii_digit() || b == b'*') || v.len() > 2000 {
            continue;
        }
        let v: String = v.chars().filter(|c| !c.is_control()).collect();
        // `filename*=utf-8''…` is never quoted.
        let v = if rest.ends_with('*') { v.replace([' ', ';', '"'], "") } else { format!("\"{}\"", v.replace('\\', "\\\\").replace('"', "\\\"")) };
        mail.extend(format!(";\r\n filename{rest}={v}").as_bytes());
    }
    mail.extend(b"\r\n\r\n");
    let name = MessageParser::default().parse(&mail).and_then(|m| m.parts.first().and_then(|p| p.attachment_name().map(str::to_string)));
    crate::files::safe_name(&name.unwrap_or_default())
}

/// What a BODYSTRUCTURE holds: the text to show (plain before HTML) and the
/// attachments.
pub fn structure(value: &Value) -> (Option<TextPart>, Vec<Attachment>) {
    let mut all = Vec::new();
    leaves(value.list().unwrap_or_default(), "", &mut all);
    let is_text = |l: &Leaf| matches!(l.mime.as_str(), "text/plain" | "text/html") && !l.attached && !l.named;
    let text = ["text/plain", "text/html"].iter().find_map(|m| all.iter().find(|l| l.mime == *m && is_text(l))).map(|l| TextPart {
        section: l.section.clone(),
        html: l.mime == "text/html",
        charset: l.params.iter().find(|(k, _)| k == "charset").map(|(_, v)| v.clone()).unwrap_or_default(),
        encoding: l.encoding.clone(),
        size: l.size,
    });
    let attachments = all
        .iter()
        // A picture the HTML places is part of the text we don't show.
        .filter(|l| !is_text(l) && (l.attached || l.named || !(l.has_id && l.mime.starts_with("image/"))))
        .take(ATTACHMENTS)
        .map(|l| Attachment { section: l.section.clone(), name: name(&l.params), mime: line(&l.mime, 100), size: if l.encoding == "base64" { l.size / 4 * 3 } else { l.size }, encoding: l.encoding.clone() })
        .collect();
    (text, attachments)
}

/// A part's bytes; what is cut off or broken ends or is left out.
pub fn decode(raw: &[u8], encoding: &str) -> Vec<u8> {
    match encoding {
        "base64" => {
            const LENIENT: GeneralPurpose = GeneralPurpose::new(&alphabet::STANDARD, GeneralPurposeConfig::new().with_decode_padding_mode(DecodePaddingMode::Indifferent).with_decode_allow_trailing_bits(true));
            let mut clean: Vec<u8> = raw.iter().copied().take_while(|b| *b != b'=').filter(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'/')).collect();
            if clean.len() % 4 == 1 {
                clean.pop();
            }
            LENIENT.decode(clean).unwrap_or_default()
        }
        "quoted-printable" => {
            let hex = |b: Option<&u8>| b.and_then(|b| (*b as char).to_digit(16)).map(|d| d as u8);
            let mut out = Vec::with_capacity(raw.len());
            let mut at = 0;
            while let Some(&b) = raw.get(at) {
                at += 1;
                if b != b'=' {
                    out.push(b);
                } else if let (Some(high), Some(low)) = (hex(raw.get(at)), hex(raw.get(at + 1))) {
                    out.push(high << 4 | low);
                    at += 2;
                } else if raw[at..].starts_with(b"\r\n") {
                    at += 2;
                } else if raw.get(at) == Some(&b'\n') {
                    at += 1;
                } else if at < raw.len() {
                    out.push(b);
                }
            }
            out
        }
        _ => raw.to_vec(),
    }
}

/// The text of a part's raw bytes as runs.
pub fn text(raw: &[u8], part: &TextPart) -> Vec<Run> {
    let bytes = decode(raw, &part.encoding);
    let text = match charset_decoder(part.charset.trim().as_bytes()).filter(|_| !part.charset.trim().is_empty() && !part.charset.eq_ignore_ascii_case("utf-8")) {
        Some(decode) => decode(&bytes),
        None => String::from_utf8_lossy(&bytes).into_owned(),
    };
    let mut text = text.replace("\r\n", "\n");
    if text.len() > TEXT {
        let end = (0..=TEXT).rev().find(|n| text.is_char_boundary(*n)).unwrap_or(0);
        text.truncate(end);
    }
    let mut page = Page::default();
    if part.html {
        page.html(&text);
    } else {
        page.plain(&text);
    }
    page.done()
}

/// The first words of a mail's text, on one line.
pub fn preview(runs: &[Run]) -> String {
    let mut start = String::new();
    for run in runs {
        start.push_str(&run.text);
        if start.len() > 4 * 1024 {
            break;
        }
    }
    line(&start, PREVIEW)
}

/// Where the first web or mail address starts. Looks no further than that:
/// a mail can hold thousands of them.
fn address_at(text: &str) -> Option<usize> {
    text.match_indices(':').find_map(|(colon, _)| {
        let (before, after) = (&text[..colon], &text[colon + 1..]);
        let scheme = match after.starts_with("//") {
            true => ["https", "http"].into_iter().find(|s| before.ends_with(s)),
            false => None,
        };
        scheme.or_else(|| before.ends_with("mailto").then_some("mailto")).map(|s| colon - s.len())
    })
}

#[derive(Default)]
struct Page {
    runs: Vec<Run>,
    links: usize,
    /// Of HTML: whether white space came since the last word, how many line
    /// breaks the text ends with, and where the words link to.
    space: bool,
    breaks: usize,
    started: bool,
    url: Option<String>,
}

impl Page {
    fn push(&mut self, text: &str, url: Option<&str>) {
        if text.is_empty() {
            return;
        }
        match self.runs.last_mut() {
            Some(last) if last.url.as_deref() == url => last.text.push_str(text),
            _ => {
                self.links += usize::from(url.is_some());
                self.runs.push(Run { text: text.into(), url: url.map(str::to_string) });
            }
        }
    }

    /// Text whose web addresses are links.
    fn plain(&mut self, text: &str) {
        let text = visible(text);
        let mut rest = text.as_str();
        while let Some(at) = address_at(rest) {
            let end = rest[at..].find(|c: char| c.is_whitespace() || matches!(c, '<' | '>' | '"' | '“' | '”')).map_or(rest.len(), |n| at + n);
            let mut url = rest[at..end].trim_end_matches(['.', ',', ';', ':', '!', '?', '\'', '*', '_']);
            // A bracket around the address is not the address's.
            // Counted once: a mail can be one address of nothing but brackets.
            let mut over = [('(', ')'), ('[', ']')].map(|(o, c)| (c, url.matches(c).count().saturating_sub(url.matches(o).count())));
            while let Some((shorter, n)) = over.iter_mut().find_map(|(c, n)| Some((url.strip_suffix(*c).filter(|_| *n > 0)?, n))) {
                *n -= 1;
                url = shorter.trim_end_matches(['.', ',', ';', ':', '!', '?']);
            }
            let whole = at + url.len();
            self.push(&rest[..at], None);
            match link(url).filter(|_| self.links < LINKS) {
                Some(target) => self.push(url, Some(&target)),
                None => self.push(url, None),
            }
            // At least the scheme was taken, so this ends.
            let next = if whole > at { whole } else { end };
            rest = &rest[next..];
        }
        self.push(rest, None);
    }

    fn breaks(&mut self, n: usize) {
        self.space = false;
        if self.started && self.breaks < n {
            let more = "\n".repeat(n - self.breaks);
            self.push(&more, None);
            self.breaks = n;
        }
    }

    fn words(&mut self, text: &str) {
        let text = visible(&entities(text));
        for (n, word) in text.split(|c: char| c.is_whitespace()).enumerate() {
            self.space |= n > 0;
            if word.is_empty() {
                continue;
            }
            let url = self.url.clone();
            if self.space && self.started && self.breaks == 0 {
                // Between two words of one link it is the link's.
                let inside = url.is_some() && self.runs.last().is_some_and(|r| r.url == url);
                self.push(" ", url.as_deref().filter(|_| inside));
            }
            self.push(word, url.as_deref());
            (self.space, self.started, self.breaks) = (false, true, 0);
        }
    }

    fn html(&mut self, html: &str) {
        // ASCII only: the places stay the same.
        let lower = html.to_ascii_lowercase();
        let mut at = 0;
        while let Some(open) = lower[at..].find('<').map(|n| at + n) {
            self.words(&html[at..open]);
            if lower[open..].starts_with("<!--") {
                let Some(end) = lower[open + 4..].find("-->") else { return };
                at = open + 4 + end + 3;
                continue;
            }
            let close = lower[open + 1..].starts_with('/');
            let start = open + 1 + usize::from(close);
            if !lower[start..].starts_with(|c: char| c.is_ascii_alphabetic() || matches!(c, '!' | '?')) {
                self.words("&lt;");
                at = open + 1;
                continue;
            }
            let Some(end) = tag_end(&lower[start..]).map(|n| start + n) else { return };
            let name_end = lower[start..end].find(|c: char| !c.is_ascii_alphanumeric()).map_or(end, |n| start + n);
            let name = &lower[start..name_end];
            at = end + 1;
            if !close && matches!(name, "script" | "style" | "title" | "template" | "textarea") {
                let Some(stop) = lower[at..].find(&format!("</{name}")) else { return };
                at += stop;
                continue;
            }
            match name {
                "a" if close => self.url = None,
                "a" => self.url = attribute(&html[name_end..end], "href").and_then(|h| link(&h)).filter(|_| self.links < LINKS),
                "img" => {
                    if let Some(alt) = attribute(&html[name_end..end], "alt") {
                        self.words(&alt.replace('&', "&amp;"));
                    }
                }
                "br" => {
                    let n = self.breaks + 1;
                    self.breaks(n.min(2));
                }
                "li" if !close => {
                    self.breaks(1);
                    self.words("•");
                    self.space = true;
                }
                "p" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "blockquote" | "ul" | "ol" => self.breaks(2),
                "div" | "tr" | "table" | "li" | "hr" | "pre" | "section" | "article" | "header" | "footer" | "center" => self.breaks(1),
                "td" | "th" => self.space = true,
                _ => {}
            }
        }
        self.words(&html[at..]);
    }

    fn done(mut self) -> Vec<Run> {
        if let Some(last) = self.runs.last_mut() {
            last.text.truncate(last.text.trim_end().len());
        }
        if let Some(first) = self.runs.first_mut() {
            first.text = first.text.trim_start_matches('\n').to_string();
        }
        self.runs.retain(|r| !r.text.is_empty());
        self.runs
    }
}

/// Where a tag's `>` is, those in quoted values passed over.
fn tag_end(tag: &str) -> Option<usize> {
    let mut quote = None;
    let mut before = ' ';
    for (n, c) in tag.char_indices() {
        match quote {
            Some(q) if c == q => quote = None,
            Some(_) => {}
            None if c == '>' => return Some(n),
            None if matches!(c, '"' | '\'') && before == '=' => quote = Some(c),
            None => {}
        }
        if !c.is_whitespace() {
            before = c;
        }
    }
    None
}

/// An attribute's value, its entities decoded.
fn attribute(tag: &str, wanted: &str) -> Option<String> {
    let mut rest = tag;
    loop {
        rest = rest.trim_start_matches(|c: char| c.is_whitespace() || c == '/');
        if rest.is_empty() {
            return None;
        }
        let end = rest.find(|c: char| c.is_whitespace() || c == '=' || c == '/').unwrap_or(rest.len());
        let name = &rest[..end];
        rest = rest[end..].trim_start();
        let Some(value) = rest.strip_prefix('=') else {
            if name.is_empty() {
                return None;
            }
            continue;
        };
        let value = value.trim_start();
        let (value, after) = match value.chars().next() {
            Some(q @ ('"' | '\'')) => value[1..].split_once(q).unwrap_or((&value[1..], "")),
            _ => value.split_at(value.find(char::is_whitespace).unwrap_or(value.len())),
        };
        if name.eq_ignore_ascii_case(wanted) {
            return Some(entities(value));
        }
        rest = after;
    }
}

fn entities(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let end = rest.bytes().take(34).position(|b| b == b';');
        match end.filter(|n| *n > 1 && rest.as_bytes()[1..*n].iter().all(|b| b.is_ascii_alphanumeric() || *b == b'#')) {
            Some(n) => {
                add_html_token(&mut out, &rest.as_bytes()[..=n], false);
                rest = &rest[n + 1..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn a(text: &str) -> Value {
        Value::Atom(text.into())
    }
    fn t(text: &str) -> Value {
        Value::Text(text.as_bytes().to_vec())
    }
    fn l(list: &[Value]) -> Value {
        Value::List(list.to_vec())
    }
    fn runs(html: bool, text_: &str) -> Vec<(String, Option<String>)> {
        text(text_.as_bytes(), &TextPart { section: "1".into(), html, charset: "utf-8".into(), encoding: "8bit".into(), size: 0 }).into_iter().map(|r| (r.text, r.url)).collect()
    }
    fn words(html: &str) -> String {
        runs(true, html).into_iter().map(|r| r.0).collect()
    }

    #[test]
    fn headers_are_read_and_cleaned() {
        let h = headers("From: =?utf-8?Q?J=C3=B6rg_=E2=80=AEx?= <joerg@example.org>\r\nTo: a@example.org, \"B, C\" <b@example.org>\r\nSubject: =?iso-8859-1?Q?Gr=FC=DFe?=\r\n\tund mehr\r\nDate: Fri, 01 Jan 2027 10:00:00 +0100\r\nMessage-ID: <1@example.org>\r\nReferences: <0@example.org> <bad id\r\n\r\n".as_bytes());
        assert_eq!(h.from, Person { name: "Jörg x".into(), address: "joerg@example.org".into() });
        assert_eq!(h.to.iter().map(|p| (p.name.as_str(), p.address.as_str())).collect::<Vec<_>>(), [("", "a@example.org"), ("B, C", "b@example.org")]);
        assert_eq!((h.subject.as_str(), h.date, h.message_id.as_str()), ("Grüße und mehr", 1_798_794_000, "1@example.org"));
        assert_eq!(h.references.first().map(String::as_str), Some("0@example.org"));
        assert_eq!(headers(b""), Headers::default());
    }

    #[test]
    fn days_go_both_ways() {
        assert_eq!(internal_date(" 1-Jan-2027 10:00:00 +0100"), Some(1_798_794_000));
        assert_eq!(search_day(1_798_794_000), "1-Jan-2027");
        assert_eq!(internal_date("x"), None);
    }

    #[test]
    fn the_plain_text_is_shown_and_files_are_listed() {
        let plain = l(&[t("text"), t("plain"), l(&[t("charset"), t("iso-8859-1")]), Value::Nil, Value::Nil, t("quoted-printable"), a("10"), a("1")]);
        let html = l(&[t("TEXT"), t("HTML"), Value::Nil, Value::Nil, Value::Nil, t("7bit"), a("10"), a("1")]);
        let logo = l(&[t("image"), t("png"), Value::Nil, t("<logo@x>"), Value::Nil, t("base64"), a("400")]);
        let pdf = l(&[t("application"), t("pdf"), l(&[t("name"), t("x.pdf")]), Value::Nil, Value::Nil, t("BASE64"), a("400"), Value::Nil, l(&[t("attachment"), l(&[t("filename*"), t("utf-8''Gr%C3%BC%C3%9Fe%2F1.pdf")])])]);
        let mail = l(&[l(&[html.clone(), plain.clone(), t("alternative")]), logo, pdf, l(&[t("message"), t("rfc822"), Value::Nil, Value::Nil, Value::Nil, t("7bit"), a("99"), Value::Nil, l(&[]), a("3")]), t("mixed")]);
        let (text, files) = structure(&mail);
        let text = text.unwrap();
        assert_eq!((text.section.as_str(), text.html, text.charset.as_str()), ("1.2", false, "iso-8859-1"));
        let files: Vec<_> = files.iter().map(|f| (f.section.as_str(), f.name.as_str(), f.size)).collect();
        assert_eq!(files, [("3", "Grüße_1.pdf", 300), ("4", "attachment", 99)]);
        assert_eq!(structure(&html).0.map(|t| (t.section, t.html)), Some(("1".into(), true)));
        assert_eq!(structure(&l(&[])), (None, vec![Attachment { section: "1".into(), name: "attachment".into(), mime: "/".into(), size: 0, encoding: String::new() }]));
    }

    #[test]
    fn names_come_in_every_encoding() {
        let of = |p: &[(&str, &str)]| name(&p.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect::<Vec<_>>());
        assert_eq!(of(&[("filename", "a \"b\".pdf")]), "a \"b\".pdf");
        assert_eq!(of(&[("name", "=?utf-8?B?w6QucGRm?=")]), "ä.pdf");
        assert_eq!(of(&[("filename*0", "long "), ("filename*1", "name.pdf")]), "long name.pdf");
        assert_eq!(of(&[("filename", "x\r\nContent-Type: text/html")]), "xContent-Type_ text_html");
    }

    #[test]
    fn broken_encodings_give_what_is_there() {
        assert_eq!(decode(b"aGVs\r\nbG8=", "base64"), b"hello");
        assert_eq!(decode(b"aGVsbG", "base64"), b"hell");
        assert_eq!(decode(b"a=C3=A4=\r\nb=zz=", "quoted-printable"), "aäb=zz".as_bytes());
    }

    #[test]
    fn plain_text_has_its_links() {
        let got = runs(false, "See https://example.org/a(b). (http://x.org/)\nftp://x mailto:a@example.org\u{202e}!");
        let links: Vec<_> = got.iter().filter_map(|(t, u)| Some((t.as_str(), u.as_deref()?))).collect();
        assert_eq!(links, [("https://example.org/a(b)", "https://example.org/a(b)"), ("http://x.org/", "http://x.org/"), ("mailto:a@example.org", "mailto:a@example.org")]);
        assert_eq!(got.iter().map(|r| r.0.as_str()).collect::<String>(), "See https://example.org/a(b). (http://x.org/)\nftp://x mailto:a@example.org!");
    }

    #[test]
    fn html_becomes_text_with_the_real_addresses() {
        let html = "<html><head><title>no</title><style>p{}</style></head><body><!-- <b>no</b> --><p>Hello&nbsp;&amp;\n <b>wel</b>come</p><p><a class=x HREF='https://evil.example/?a=1&amp;b=2'>https://bank.example</a> now</p><script>if (a<b) x()</script><ul><li>one<li>two</ul>3 < 4<img src=\"https://t.example/p.gif\" alt=\"Logo\"></body></html>";
        let got = runs(true, html);
        assert_eq!(got.iter().map(|r| r.0.as_str()).collect::<String>(), "Hello & welcome\n\nhttps://bank.example now\n\n• one\n• two\n\n3 < 4Logo");
        assert_eq!(got.iter().filter_map(|(t, u)| Some((t.as_str(), u.as_deref()?))).collect::<Vec<_>>(), [("https://bank.example", "https://evil.example/?a=1&b=2")]);
    }

    #[test]
    fn a_link_goes_only_where_it_says() {
        assert_eq!(link("https://bank.example@evil.example/x").as_deref(), Some("https://evil.example/x"));
        assert_eq!(link("https://аpple.com/").as_deref(), Some("https://xn--pple-43d.com/"));
        for bad in ["javascript:alert(1)", "file:///etc/passwd", "data:text/html,x", "/x", "exp://x", ""] {
            assert_eq!(link(bad), None, "{bad}");
        }
        assert_eq!(runs(true, "<a href='javascript:x()'>go</a>"), [("go".to_string(), None)]);
    }

    /// Cut anywhere, HTML is read to where it makes sense.
    #[test]
    fn broken_html_is_only_short() {
        let html = "<p title='ä>'>ö &auml;&#x1F600;&#xD800;&bogus; <a href=\"https://x.example/ü\">ü</a><style>x</style><!-- y --></p>";
        for cut in (0..html.len()).filter(|n| html.is_char_boundary(*n)) {
            words(&html[..cut]);
            words(&html[cut..]);
        }
        assert!(words(html).starts_with("ö ä😀"));
        let started = std::time::Instant::now();
        for hard in ["<a href='".repeat(30_000), "<".repeat(250_000), "&".repeat(250_000), "<!--".repeat(60_000), "<p>".repeat(80_000), "https://".repeat(30_000), format!("https://x{}", ")".repeat(250_000)), format!("https://x{}", ".)]".repeat(80_000)), "https:// ".repeat(28_000), "http://x ".repeat(28_000)] {
            words(&hard);
            runs(false, &hard);
        }
        assert!(started.elapsed().as_secs() < 20, "{:?}", started.elapsed());
    }

    #[test]
    fn a_preview_is_one_short_line() {
        let long = runs(false, &format!("Hello\n\n  there {}", "ä ".repeat(300))).into_iter().map(|(text, url)| Run { text, url }).collect::<Vec<_>>();
        let p = preview(&long);
        assert!(p.starts_with("Hello there ä ä") && p.ends_with('…') && p.chars().count() == PREVIEW + 1, "{p}");
    }
}
