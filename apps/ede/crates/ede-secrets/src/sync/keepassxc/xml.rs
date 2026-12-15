//! What the report needs from a database, read from `keepassxc-cli export
//! -f xml` on a pipe: per entry its UUID, title, group path, modification
//! and location times and its history's modification times; per group its
//! path; the deleted objects' UUIDs. An XML export holds every value in
//! the clear, so the export is never written anywhere: it streams from the
//! child's stdout through a buffer that is zeroed as it goes, and only the
//! elements above are ever decoded (an entry's strings: only the one whose
//! key is `Title`). Everything else is skipped unread.

use std::{
    collections::{BTreeMap, BTreeSet},
    io::{self, BufRead, Read},
};

use base64::Engine as _;
use quick_xml::events::Event;
use zeroize::{Zeroize, Zeroizing};

/// An entry as the report sees it. Times are seconds since 0001-01-01 UTC.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct EntryInfo {
    pub title: String,
    /// Group names, the root group first.
    pub group: Vec<String>,
    pub group_uuid: String,
    pub modified: i64,
    pub location_changed: i64,
    /// The history versions' modification times.
    pub history: Vec<i64>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Summary {
    /// By UUID (lower-case, dashed). History versions are not entries.
    pub entries: BTreeMap<String, EntryInfo>,
    /// Group paths by UUID.
    pub groups: BTreeMap<String, Vec<String>>,
    pub deleted: BTreeSet<String>,
}

/// A buffered reader whose buffer is zeroed when it drops; quick-xml reads
/// through it, so the export's bytes sit nowhere else.
struct ZeroingReader<R> {
    inner: R,
    buf: Zeroizing<Vec<u8>>,
    pos: usize,
    filled: usize,
}

impl<R: Read> Read for ZeroingReader<R> {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        let available = self.fill_buf()?;
        let n = available.len().min(out.len());
        out[..n].copy_from_slice(&available[..n]);
        self.consume(n);
        Ok(n)
    }
}

impl<R: Read> BufRead for ZeroingReader<R> {
    fn fill_buf(&mut self) -> io::Result<&[u8]> {
        if self.pos >= self.filled {
            self.buf.zeroize();
            self.buf.resize(64 * 1024, 0);
            self.filled = self.inner.read(&mut self.buf)?;
            self.pos = 0;
        }
        Ok(&self.buf[self.pos..self.filled])
    }

    fn consume(&mut self, n: usize) {
        self.pos = (self.pos + n).min(self.filled);
    }
}

#[derive(Debug)]
pub struct XmlError(pub String);

/// `AAAA…==` (16 bytes) as `xxxxxxxx-xxxx-xxxx-xxxx-xxxxxxxxxxxx`.
pub fn uuid_text(b64: &str) -> Option<String> {
    let bytes = base64::engine::general_purpose::STANDARD.decode(b64.trim()).ok()?;
    if bytes.len() != 16 {
        return None;
    }
    let hex: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
    Some(format!("{}-{}-{}-{}-{}", &hex[0..8], &hex[8..12], &hex[12..16], &hex[16..20], &hex[20..32]))
}

/// Days from 0001-01-01 to `y-m-d` (proleptic Gregorian).
fn days(y: i64, m: i64, d: i64) -> i64 {
    let (y, m) = if m <= 2 { (y - 1, m + 9) } else { (y, m - 3) };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * m + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    // 0000-03-01 is day 0 of this count; 0001-01-01 is day 306.
    era * 146_097 + doe - 306
}

/// A KDBX 4 time (base64 of little-endian seconds since 0001-01-01) or a
/// KDBX 3 one (`YYYY-MM-DDTHH:MM:SSZ`).
pub fn time(text: &str) -> Option<i64> {
    let text = text.trim();
    if text.len() == 20 && text.as_bytes()[4] == b'-' && text.ends_with('Z') {
        let n = |r: std::ops::Range<usize>| text.get(r)?.parse::<i64>().ok();
        return Some(days(n(0..4)?, n(5..7)?, n(8..10)?) * 86_400 + n(11..13)? * 3600 + n(14..16)? * 60 + n(17..19)?);
    }
    let bytes = base64::engine::general_purpose::STANDARD.decode(text).ok()?;
    Some(i64::from_le_bytes(bytes.try_into().ok()?))
}

/// Which element's text is being collected.
#[derive(Clone, Copy, PartialEq)]
enum Capture {
    GroupUuid,
    GroupName,
    EntryUuid,
    Key,
    Title,
    Modified,
    Location,
    HistoryModified,
    Deleted,
}

#[derive(Default)]
struct Group {
    uuid: String,
    name: String,
}

#[derive(Default)]
struct Entry {
    uuid: String,
    info: EntryInfo,
    key_is_title: bool,
}

/// Reads an XML export (see the module doc).
pub fn summarize(input: impl Read) -> Result<Summary, XmlError> {
    let reader = ZeroingReader { inner: input, buf: Zeroizing::new(Vec::new()), pos: 0, filled: 0 };
    let mut xml = quick_xml::Reader::from_reader(reader);
    xml.config_mut().expand_empty_elements = true;
    let mut buf = Zeroizing::new(Vec::new());
    let mut path: Vec<Vec<u8>> = Vec::new();
    let mut groups: Vec<Group> = Vec::new();
    let mut entry: Option<Entry> = None;
    let mut text = String::new();
    let mut capture: Option<Capture> = None;
    let mut summary = Summary::default();
    let bad = |what: &str| XmlError(format!("the export is not a KeePass database ({what})"));
    loop {
        buf.zeroize();
        let event = xml.read_event_into(&mut buf).map_err(|e| XmlError(format!("the export is not readable XML at byte {} ({})", xml.buffer_position(), short(&e.to_string()))))?;
        match event {
            Event::Eof => break,
            Event::Start(start) => {
                let name = start.local_name().as_ref().to_vec();
                let parent = path.last().map(Vec::as_slice);
                let in_history = path.iter().any(|p| p == b"History");
                let in_entry = entry.is_some();
                let grand = path.len().checked_sub(2).map(|i| path[i].as_slice());
                capture = match (parent, name.as_slice()) {
                    (Some(b"Group"), b"UUID") => Some(Capture::GroupUuid),
                    (Some(b"Group"), b"Name") => Some(Capture::GroupName),
                    (Some(b"Entry"), b"UUID") if in_entry && !in_history => Some(Capture::EntryUuid),
                    (Some(b"String"), b"Key") if in_entry && !in_history => Some(Capture::Key),
                    (Some(b"String"), b"Value") if in_entry && !in_history && entry.as_ref().is_some_and(|e| e.key_is_title) => Some(Capture::Title),
                    (Some(b"Times"), b"LastModificationTime") if in_entry && grand == Some(b"Entry") => Some(if in_history { Capture::HistoryModified } else { Capture::Modified }),
                    (Some(b"Times"), b"LocationChanged") if in_entry && !in_history && grand == Some(b"Entry") => Some(Capture::Location),
                    (Some(b"DeletedObject"), b"UUID") => Some(Capture::Deleted),
                    _ => None,
                };
                text.zeroize();
                match name.as_slice() {
                    b"Group" if !in_entry => groups.push(Group::default()),
                    b"Entry" if !in_history => {
                        let group = groups.last().ok_or_else(|| bad("an entry outside a group"))?;
                        entry = Some(Entry { info: EntryInfo { group: groups.iter().map(|g| g.name.clone()).collect(), group_uuid: group.uuid.clone(), ..EntryInfo::default() }, ..Entry::default() });
                    }
                    b"String" if in_entry && !in_history => {
                        if let Some(e) = entry.as_mut() {
                            e.key_is_title = false;
                        }
                    }
                    _ => {}
                }
                path.push(name);
            }
            Event::Text(t) if capture.is_some() => text.push_str(&t.xml10_content().map_err(|_| bad("text encoding"))?),
            Event::CData(t) if capture.is_some() => text.push_str(&t.decode().map_err(|_| bad("text encoding"))?),
            Event::GeneralRef(r) if capture.is_some() => {
                let c = match r.resolve_char_ref().map_err(|_| bad("a character reference"))? {
                    Some(c) => c,
                    None => match &*r {
                        b"amp" => '&',
                        b"lt" => '<',
                        b"gt" => '>',
                        b"quot" => '"',
                        b"apos" => '\'',
                        _ => return Err(bad("an unknown entity")),
                    },
                };
                text.push(c);
            }
            Event::End(end) => {
                let name = end.local_name().as_ref().to_vec();
                if let Some(what) = capture.take() {
                    let value = std::mem::take(&mut text);
                    let uuid = || uuid_text(&value).ok_or_else(|| bad("a UUID"));
                    let at = || time(&value).ok_or_else(|| bad("a time"));
                    match what {
                        Capture::GroupUuid => groups.last_mut().ok_or_else(|| bad("a group"))?.uuid = uuid()?,
                        Capture::GroupName => groups.last_mut().ok_or_else(|| bad("a group"))?.name = value.clone(),
                        Capture::EntryUuid => entry.as_mut().ok_or_else(|| bad("an entry"))?.uuid = uuid()?,
                        Capture::Key => entry.as_mut().ok_or_else(|| bad("an entry"))?.key_is_title = value == "Title",
                        Capture::Title => entry.as_mut().ok_or_else(|| bad("an entry"))?.info.title = value.clone(),
                        Capture::Modified => entry.as_mut().ok_or_else(|| bad("an entry"))?.info.modified = at()?,
                        Capture::Location => entry.as_mut().ok_or_else(|| bad("an entry"))?.info.location_changed = at()?,
                        Capture::HistoryModified => entry.as_mut().ok_or_else(|| bad("an entry"))?.info.history.push(at()?),
                        Capture::Deleted => {
                            summary.deleted.insert(uuid()?);
                        }
                    }
                    let mut value = value;
                    value.zeroize();
                }
                path.pop();
                let in_history = path.iter().any(|p| p == b"History");
                match name.as_slice() {
                    b"Entry" if !in_history && entry.is_some() => {
                        let e = entry.take().unwrap();
                        if e.uuid.is_empty() {
                            return Err(bad("an entry without a UUID"));
                        }
                        summary.entries.insert(e.uuid, e.info);
                    }
                    b"Group" if entry.is_none() => {
                        let group_path: Vec<String> = groups.iter().map(|g| g.name.clone()).collect();
                        let g = groups.pop().ok_or_else(|| bad("a group"))?;
                        summary.groups.insert(g.uuid, group_path);
                    }
                    _ => {}
                }
            }
            _ => {}
        }
    }
    text.zeroize();
    if summary.groups.is_empty() {
        return Err(bad("no root group"));
    }
    Ok(summary)
}

/// quick-xml's error text, cut: it may quote the input.
fn short(e: &str) -> String {
    e.split(':').next().unwrap_or("").chars().take(60).collect()
}
