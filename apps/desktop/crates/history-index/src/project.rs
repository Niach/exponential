//! PROJECTION (`history-index.json` `project.cases`): one raw file's lines
//! in order → the rows the index stores, masked, cut to a head, results
//! deduped by hash, each with a pointer back to its raw line.

use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};

use crate::mask::Masker;
use crate::repair::repair_line;

pub const HEAD_BYTES: usize = 2048;
pub const MASK_SLACK_BYTES: usize = 256;
pub const HASH_HEX_CHARS: usize = 16;

/// Which raw store a file belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Agent {
    Claude,
    Codex,
    Journal,
}

impl Agent {
    pub fn as_str(self) -> &'static str {
        match self {
            Agent::Claude => "claude",
            Agent::Codex => "codex",
            Agent::Journal => "journal",
        }
    }

    pub fn parse(s: &str) -> Option<Agent> {
        Some(match s {
            "claude" => Agent::Claude,
            "codex" => Agent::Codex,
            "journal" => Agent::Journal,
            _ => return None,
        })
    }
}

/// Where a row came from: the raw line it points at.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pointer {
    pub line: u64,
    pub start: u64,
    pub len: u64,
}

/// One projected row.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum Row {
    #[serde(rename_all = "camelCase")]
    Turn {
        #[serde(flatten)]
        at_line: Pointer,
        at: Option<i64>,
        role: String,
        kind: String,
        text: String,
        truncated: bool,
    },
    #[serde(rename_all = "camelCase")]
    Call {
        #[serde(flatten)]
        at_line: Pointer,
        at: Option<i64>,
        call_id: String,
        name: String,
        input: String,
        truncated: bool,
    },
    #[serde(rename_all = "camelCase")]
    Result {
        #[serde(flatten)]
        at_line: Pointer,
        at: Option<i64>,
        call_id: String,
        text: Option<String>,
        truncated: bool,
        hash: String,
        dup_of: Option<String>,
    },
}

/// What a file says about itself.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Meta {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub native_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cwd: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Stats {
    pub repaired: u64,
    pub skipped: u64,
}

/// Mask the head of `text`: the first `HEAD_BYTES + MASK_SLACK_BYTES` bytes
/// (backed up to the last separator, so no token is cut in half) are
/// masked, then cut to `HEAD_BYTES` on a char boundary.
pub fn masked_head(masker: &Masker, text: &str) -> (String, bool) {
    let mut slice = cut(text, HEAD_BYTES + MASK_SLACK_BYTES);
    if slice.len() < text.len() {
        // Never end the slice inside a token: a secret or an email cut in
        // half matches no pattern. Back up to the last separator.
        if let Some(at) = slice.rfind(|c: char| c.is_whitespace() || matches!(c, '"' | ',' | ';' | '<' | '>' | '(' | ')')) {
            if at >= HEAD_BYTES / 2 {
                slice = &slice[..at];
            }
        }
    }
    let masked = masker.mask(slice);
    let cut_head = cut(&masked, HEAD_BYTES);
    let truncated = slice.len() < text.len() || cut_head.len() < masked.len();
    // Masking can shrink the text, so the head may end on what was past the
    // slice: a secret or an email the slice cut in half. Mask the head again
    // (masked spans stay as they are) and cut once more.
    let remasked = masker.mask(cut_head);
    (cut(&remasked, HEAD_BYTES).to_string(), truncated)
}

fn cut(text: &str, max: usize) -> &str {
    if text.len() <= max {
        return text;
    }
    let mut end = max;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}

pub fn result_hash(text: &str) -> String {
    let digest = Sha256::digest(text.as_bytes());
    let mut hex = String::with_capacity(HASH_HEX_CHARS);
    for byte in digest.iter() {
        if hex.len() >= HASH_HEX_CHARS {
            break;
        }
        hex.push_str(&format!("{byte:02x}"));
    }
    hex.truncate(HASH_HEX_CHARS);
    hex
}

/// RFC 3339 (`2026-11-02T10:00:01.000Z`, `+01:00` offsets) → Unix ms.
pub fn parse_rfc3339_ms(s: &str) -> Option<i64> {
    let b = s.as_bytes();
    if b.len() < 19 || b[4] != b'-' || b[7] != b'-' || !(b[10] == b'T' || b[10] == b' ') {
        return None;
    }
    let num = |from: usize, to: usize| -> Option<i64> { s.get(from..to)?.parse::<i64>().ok() };
    let (year, month, day) = (num(0, 4)?, num(5, 7)?, num(8, 10)?);
    let (hour, minute, second) = (num(11, 13)?, num(14, 16)?, num(17, 19)?);
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) || hour > 23 || minute > 59 || second > 60 {
        return None;
    }
    let mut rest = &s[19..];
    let mut millis = 0i64;
    if let Some(frac) = rest.strip_prefix('.') {
        let digits = frac.bytes().take_while(u8::is_ascii_digit).count();
        if digits == 0 {
            return None;
        }
        let mut ms = 0i64;
        for (i, c) in frac[..digits].bytes().take(3).enumerate() {
            ms += i64::from(c - b'0') * [100, 10, 1][i];
        }
        millis = ms;
        rest = &frac[digits..];
    }
    let offset_secs = match rest {
        "Z" | "z" | "" => 0,
        _ => {
            let sign = match rest.as_bytes()[0] {
                b'+' => 1,
                b'-' => -1,
                _ => return None,
            };
            let hh = rest.get(1..3)?.parse::<i64>().ok()?;
            let mm = rest.get(rest.len() - 2..)?.parse::<i64>().ok()?;
            sign * (hh * 3600 + mm * 60)
        }
    };
    // Days from the civil date (Howard Hinnant's algorithm).
    let y = if month <= 2 { year - 1 } else { year };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = (month + 9) % 12;
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    let secs = days * 86_400 + hour * 3600 + minute * 60 + second - offset_secs;
    Some(secs * 1000 + millis)
}

/// One raw file's projection state; resumable from the store.
pub struct Projector {
    pub agent: Agent,
    pub meta: Meta,
    pub stats: Stats,
    /// The first call id per result hash.
    first_by_hash: HashMap<String, String>,
    /// The last stored hash per call.
    hash_by_call: HashMap<String, String>,
    /// Journal: the `tool` ids already seen (the first wins).
    calls: HashSet<String>,
}

impl Projector {
    pub fn new(agent: Agent) -> Self {
        Self {
            agent,
            meta: Meta::default(),
            stats: Stats::default(),
            first_by_hash: HashMap::new(),
            hash_by_call: HashMap::new(),
            calls: HashSet::new(),
        }
    }

    /// Resume: a call already stored, with its result's hash if any (in
    /// store order, so the first call per hash stays first).
    pub fn seed_call(&mut self, call_id: &str, hash: Option<&str>) {
        self.calls.insert(call_id.to_string());
        if let Some(hash) = hash {
            self.hash_by_call.insert(call_id.to_string(), hash.to_string());
            self.first_by_hash.entry(hash.to_string()).or_insert_with(|| call_id.to_string());
        }
    }

    /// One raw line (without its newline) at `pointer` → its rows.
    pub fn line(&mut self, masker: &Masker, pointer: Pointer, raw: &[u8]) -> Vec<Row> {
        let repaired = repair_line(raw);
        if repaired.repaired {
            self.stats.repaired += 1;
        }
        if repaired.skipped {
            self.stats.skipped += 1;
        }
        let mut rows = Vec::new();
        for record in &repaired.records {
            match self.agent {
                Agent::Claude => self.claude(masker, pointer, record, &mut rows),
                Agent::Codex => self.codex(masker, pointer, record, &mut rows),
                Agent::Journal => self.journal(masker, pointer, record, &mut rows),
            }
        }
        rows
    }

    fn turn(&self, masker: &Masker, p: Pointer, at: Option<i64>, role: &str, kind: &str, text: &str) -> Option<Row> {
        if text.trim().is_empty() {
            return None;
        }
        let (text, truncated) = masked_head(masker, text);
        Some(Row::Turn { at_line: p, at, role: role.to_string(), kind: kind.to_string(), text, truncated })
    }

    fn call(&mut self, masker: &Masker, p: Pointer, at: Option<i64>, id: &str, name: &str, input: &str) -> Option<Row> {
        self.calls.insert(id.to_string());
        let (input, truncated) = masked_head(masker, input);
        Some(Row::Call { at_line: p, at, call_id: id.to_string(), name: name.to_string(), input, truncated })
    }

    fn result(&mut self, masker: &Masker, p: Pointer, at: Option<i64>, id: &str, full: &str) -> Option<Row> {
        let hash = result_hash(full);
        if self.hash_by_call.get(id) == Some(&hash) {
            return None;
        }
        self.hash_by_call.insert(id.to_string(), hash.clone());
        let dup_of = self.first_by_hash.get(&hash).filter(|first| first.as_str() != id).cloned();
        if dup_of.is_none() {
            self.first_by_hash.entry(hash.clone()).or_insert_with(|| id.to_string());
        }
        let (text, truncated) = match dup_of {
            Some(_) => (None, false),
            None => {
                let (text, truncated) = masked_head(masker, full);
                (Some(text), truncated)
            }
        };
        Some(Row::Result { at_line: p, at, call_id: id.to_string(), text, truncated, hash, dup_of })
    }

    fn claude(&mut self, masker: &Masker, p: Pointer, o: &Value, rows: &mut Vec<Row>) {
        let kind = o.get("type").and_then(Value::as_str).unwrap_or_default();
        if kind != "user" && kind != "assistant" {
            return;
        }
        fill(&mut self.meta.native_id, o.get("sessionId"));
        fill(&mut self.meta.cwd, o.get("cwd"));
        fill(&mut self.meta.branch, o.get("gitBranch"));
        if o.get("isMeta").and_then(Value::as_bool) == Some(true) {
            return;
        }
        let at = o.get("timestamp").and_then(Value::as_str).and_then(parse_rfc3339_ms);
        let content = o.get("message").and_then(|m| m.get("content"));
        if o.get("isCompactSummary").and_then(Value::as_bool) == Some(true) {
            let text = match content {
                Some(Value::String(s)) => s.clone(),
                Some(Value::Array(blocks)) => blocks
                    .iter()
                    .filter(|b| b.get("type").and_then(Value::as_str) == Some("text"))
                    .filter_map(|b| b.get("text").and_then(Value::as_str))
                    .collect::<Vec<_>>()
                    .join("\n"),
                _ => String::new(),
            };
            rows.extend(self.turn(masker, p, at, kind, "summary", &text));
            return;
        }
        match content {
            Some(Value::String(s)) => rows.extend(self.turn(masker, p, at, kind, "prose", s)),
            Some(Value::Array(blocks)) => {
                for block in blocks {
                    match block.get("type").and_then(Value::as_str) {
                        Some("text") => {
                            let text = block.get("text").and_then(Value::as_str).unwrap_or_default();
                            rows.extend(self.turn(masker, p, at, kind, "prose", text));
                        }
                        Some("tool_use") => {
                            let id = block.get("id").and_then(Value::as_str).unwrap_or_default();
                            let name = block.get("name").and_then(Value::as_str).unwrap_or_default();
                            let input = block.get("input").map(compact).unwrap_or_default();
                            rows.extend(self.call(masker, p, at, id, name, &input));
                        }
                        Some("tool_result") => {
                            let id = block.get("tool_use_id").and_then(Value::as_str).unwrap_or_default();
                            let text = match block.get("content") {
                                Some(Value::String(s)) => s.clone(),
                                Some(Value::Array(parts)) => parts
                                    .iter()
                                    .map(|part| match part.get("type").and_then(Value::as_str) {
                                        Some("text") => part.get("text").and_then(Value::as_str).unwrap_or_default().to_string(),
                                        _ => "[image]".to_string(),
                                    })
                                    .collect::<Vec<_>>()
                                    .join("\n"),
                                Some(Value::Null) | None => String::new(),
                                Some(other) => compact(other),
                            };
                            rows.extend(self.result(masker, p, at, id, &text));
                        }
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }

    fn codex(&mut self, masker: &Masker, p: Pointer, o: &Value, rows: &mut Vec<Row>) {
        let at = o.get("timestamp").and_then(Value::as_str).and_then(parse_rfc3339_ms);
        let payload = o.get("payload").unwrap_or(&Value::Null);
        match o.get("type").and_then(Value::as_str) {
            Some("session_meta") => {
                fill(&mut self.meta.native_id, payload.get("id"));
                fill(&mut self.meta.cwd, payload.get("cwd"));
                fill(&mut self.meta.branch, payload.get("git").and_then(|g| g.get("branch")));
            }
            Some("response_item") => match payload.get("type").and_then(Value::as_str) {
                Some("message") => {
                    let role = payload.get("role").and_then(Value::as_str).unwrap_or_default();
                    if role != "user" && role != "assistant" {
                        return;
                    }
                    let Some(blocks) = payload.get("content").and_then(Value::as_array) else { return };
                    for block in blocks {
                        let kind = block.get("type").and_then(Value::as_str).unwrap_or_default();
                        if kind != "input_text" && kind != "output_text" {
                            continue;
                        }
                        let text = block.get("text").and_then(Value::as_str).unwrap_or_default();
                        let trimmed = text.trim();
                        if role == "user" && trimmed.starts_with('<') && trimmed.ends_with('>') {
                            continue;
                        }
                        rows.extend(self.turn(masker, p, at, role, "prose", text));
                    }
                }
                Some("function_call") | Some("custom_tool_call") => {
                    let id = payload.get("call_id").and_then(Value::as_str).unwrap_or_default();
                    let name = payload.get("name").and_then(Value::as_str).unwrap_or_default();
                    let input = payload.get("arguments").or_else(|| payload.get("input")).map(as_text).unwrap_or_default();
                    rows.extend(self.call(masker, p, at, id, name, &input));
                }
                Some("function_call_output") | Some("custom_tool_call_output") => {
                    let id = payload.get("call_id").and_then(Value::as_str).unwrap_or_default();
                    let output = match payload.get("output") {
                        Some(Value::String(s)) => s.clone(),
                        Some(obj @ Value::Object(_)) => obj
                            .get("output")
                            .or_else(|| obj.get("content"))
                            .and_then(Value::as_str)
                            .map(str::to_string)
                            .unwrap_or_else(|| compact(obj)),
                        Some(other) => compact(other),
                        None => String::new(),
                    };
                    rows.extend(self.result(masker, p, at, id, &output));
                }
                _ => {}
            },
            _ => {}
        }
    }

    fn journal(&mut self, masker: &Masker, p: Pointer, o: &Value, rows: &mut Vec<Row>) {
        let at = o.get("at").and_then(Value::as_i64);
        let text = |key: &str| o.get(key).and_then(Value::as_str).unwrap_or_default();
        match o.get("kind").and_then(Value::as_str) {
            Some("user_message") => rows.extend(self.turn(masker, p, at, "user", "prose", text("text"))),
            Some("narration") => rows.extend(self.turn(masker, p, at, "assistant", "prose", text("text"))),
            Some("tool") => {
                let id = text("id");
                if id.is_empty() || self.calls.contains(id) {
                    return;
                }
                rows.extend(self.call(masker, p, at, id, text("name"), text("detail")));
            }
            Some("tool_update") => {
                let id = text("id");
                let output = o.get("output").and_then(Value::as_str).or_else(|| o.get("diff").and_then(Value::as_str));
                if let (false, Some(output)) = (id.is_empty(), output) {
                    rows.extend(self.result(masker, p, at, id, output));
                }
            }
            _ => {}
        }
    }
}

fn fill(slot: &mut Option<String>, value: Option<&Value>) {
    if slot.is_none() {
        if let Some(s) = value.and_then(Value::as_str).filter(|s| !s.is_empty()) {
            *slot = Some(s.to_string());
        }
    }
}

fn compact(value: &Value) -> String {
    serde_json::to_string(value).unwrap_or_default()
}

fn as_text(value: &Value) -> String {
    match value {
        Value::String(s) => s.clone(),
        other => compact(other),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rfc3339_forms() {
        assert_eq!(parse_rfc3339_ms("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(parse_rfc3339_ms("2026-11-02T10:00:01.000Z"), Some(1_793_613_601_000));
        assert_eq!(parse_rfc3339_ms("2026-11-02T11:00:01.5+01:00"), Some(1_793_613_601_500));
        assert_eq!(parse_rfc3339_ms("garbage"), None);
    }

    #[test]
    fn heads_cut_on_a_char_boundary() {
        let masker = Masker::default();
        let crabs = "\u{1F980}".repeat(1000);
        let (head, truncated) = masked_head(&masker, &crabs);
        assert!(truncated);
        assert!(head.len() <= HEAD_BYTES);
        assert_eq!(head.len() % 4, 0);
    }

    #[test]
    fn a_secret_cut_by_the_slice_is_masked_in_the_head() {
        // Masking shrinks the slice (a long token → `[redacted]`), so the head
        // reaches past it, where the slice cut an email in half.
        let masker = Masker::default();
        let token = format!("sk-{}", "a1B2c3D4e5".repeat(30));
        let filler = "x ".repeat((HEAD_BYTES + MASK_SLACK_BYTES - token.len() - 1 - 12) / 2);
        let text = format!("{token} {filler}someone@example.org and more");
        let (head, truncated) = masked_head(&masker, &text);
        assert!(truncated || head.len() < text.len());
        assert!(!head.contains("someone@"), "the email half survived");
    }
}
