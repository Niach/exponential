//! `keepassxc-cli merge`'s change list, read strictly (measured on 2.8.0
//! with `LC_ALL=C LANGUAGE=en`, `tests/data/keepassxc-2.8.0-*.txt`). One
//! record per change, on stdout:
//!
//! ```text
//! \tAdded: '/Root/Group'/'Title' [{00000000-0000-0000-0000-000000000015}]
//! \tModified: '/Root'/'E1' [{…}] (Username, Password, History (Add new modifications to existing entry))
//! \tMoved: '/Root/G'/'M' [{…}] (Previous location: Root)
//! \tModified: '/Root/G renamed' [{…}] (Group name, Modification time)
//! \tAdded: '/Root/NewG' [{…}] (Number of entries in group: 1)
//! ```
//!
//! then `Successfully merged <source> into <target>.` or `Database was not
//! modified by merge operation.` (a dry run always says the latter). An
//! entry's location is `'<group path>'/'<title>'`, a group's `'<group
//! path>'`; nothing is escaped, so a title or group name with a quote, a
//! slash or a line break makes the text ambiguous and a record can span
//! lines. This module only splits the output into records; which entry a
//! record names is decided against the files' own titles and groups
//! (`super::report`), and a record that matches none is reported as
//! unparsed, never dropped.

/// What a record says happened.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Added,
    Modified,
    Moved,
    Deleted,
    Metadata,
}

impl Kind {
    const ALL: [Kind; 5] = [Kind::Added, Kind::Modified, Kind::Moved, Kind::Deleted, Kind::Metadata];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Added => "Added",
            Self::Modified => "Modified",
            Self::Moved => "Moved",
            Self::Deleted => "Deleted",
            Self::Metadata => "Metadata",
        }
    }
}

/// One record.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Change {
    pub kind: Kind,
    /// As printed, quotes included: `'/Root/G'/'Title'` or `'/Root/G'`.
    pub location: String,
    /// Lower-case, dashed, no braces.
    pub uuid: String,
    /// What is inside the trailing parentheses, if any.
    pub details: Option<String>,
    /// The record's whole text, for an unparsed report.
    pub raw: String,
}

/// How the output ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Trailer {
    Merged,
    NotModified,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Output {
    pub changes: Vec<Change>,
    pub trailer: Option<Trailer>,
    /// Lines (or records) that are none of the above.
    pub unparsed: Vec<String>,
}

const NOT_MODIFIED: &str = "Database was not modified by merge operation.";

fn record_start(line: &str) -> Option<(Kind, &str)> {
    let rest = line.strip_prefix('\t')?;
    Kind::ALL.into_iter().find_map(|kind| rest.strip_prefix(kind.as_str()).and_then(|r| r.strip_prefix(": ")).map(|body| (kind, body)))
}

fn trailer(line: &str) -> Option<Trailer> {
    if line == NOT_MODIFIED {
        Some(Trailer::NotModified)
    } else if line.starts_with("Successfully merged ") && line.ends_with('.') && line.contains(" into ") {
        Some(Trailer::Merged)
    } else {
        None
    }
}

/// `{xxxxxxxx-xxxx-xxxx-xxxx-xxxxxxxxxxxx}` at the start of `s`.
fn uuid_at(s: &str) -> Option<&str> {
    let inner = s.strip_prefix('{')?.get(..36)?;
    if !s[1..].get(36..)?.starts_with('}') {
        return None;
    }
    let ok = inner.char_indices().all(|(i, c)| if [8, 13, 18, 23].contains(&i) { c == '-' } else { c.is_ascii_hexdigit() && !c.is_ascii_uppercase() });
    ok.then_some(inner)
}

/// A record's body (after `<Kind>: `) split into location, UUID and
/// details; `None` while it is not complete. The first ` [{uuid}]` after
/// which the text ends, or continues with ` (…)` to its end, closes it.
fn split_body(body: &str) -> Option<(&str, &str, Option<&str>)> {
    let mut from = 0;
    while let Some(at) = body[from..].find(" [{").map(|i| i + from) {
        from = at + 1;
        let Some(uuid) = uuid_at(&body[at + 2..]) else { continue };
        let Some(rest) = body[at + 2 + 38..].strip_prefix(']') else { continue };
        let location = &body[..at];
        if !(location.len() >= 3 && location.starts_with("'/") && location.ends_with('\'')) {
            continue;
        }
        if rest.is_empty() {
            return Some((location, uuid, None));
        }
        if let Some(details) = rest.strip_prefix(" (").and_then(|d| d.strip_suffix(')')) {
            return Some((location, uuid, Some(details)));
        }
    }
    None
}

/// Splits stdout into records. Lines after an incomplete record belong to
/// it (a line break in a title or group name); a line after a complete
/// record that starts none is unparsed.
pub fn parse(stdout: &str) -> Output {
    let mut out = Output::default();
    let mut open: Option<(Kind, String)> = None;
    let close = |out: &mut Output, open: &mut Option<(Kind, String)>| {
        if let Some((kind, body)) = open.take() {
            let raw = format!("\t{}: {body}", kind.as_str());
            match split_body(&body) {
                Some((location, uuid, details)) => out.changes.push(Change { kind, location: location.into(), uuid: uuid.into(), details: details.map(Into::into), raw }),
                None => out.unparsed.push(raw),
            }
        }
    };
    let text = stdout.strip_suffix('\n').unwrap_or(stdout);
    if text.is_empty() {
        return out;
    }
    for line in text.split('\n') {
        if out.trailer.is_some() {
            out.unparsed.push(line.into());
            continue;
        }
        if let Some((kind, body)) = record_start(line) {
            close(&mut out, &mut open);
            open = Some((kind, body.into()));
            continue;
        }
        if let Some(t) = trailer(line) {
            close(&mut out, &mut open);
            out.trailer = Some(t);
            continue;
        }
        match open.as_mut() {
            Some((_, body)) if split_body(body).is_none() => {
                body.push('\n');
                body.push_str(line);
            }
            _ => {
                close(&mut out, &mut open);
                out.unparsed.push(line.into());
            }
        }
    }
    close(&mut out, &mut open);
    out
}

/// How a location prints for an entry (`title` set) or a group.
pub fn render(group: &[String], title: Option<&str>) -> String {
    let mut s = format!("'/{}'", group.join("/"));
    if let Some(title) = title {
        s.push_str(&format!("/'{title}'"));
    }
    s
}
