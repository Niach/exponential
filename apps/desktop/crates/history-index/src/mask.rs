//! MASKING (`history-index.json` `mask.cases`): every text the index stores
//! passes [`Masker::mask`]; the raw files never do.
//!
//! eagent's [`Redactor`] first (the patterns every published string already
//! passes), then the extra patterns the eval corpus needed, emails, and the
//! entropy rule for the secrets no pattern knows.

use std::collections::HashMap;

use eagent::wire::Redactor;
use regex::{Captures, Regex};

pub const SECRET: &str = "[redacted]";
pub const EMAIL: &str = "[redacted email]";
pub const BLOB: &str = "[redacted blob]";

/// Emails that are never personal (commit trailers).
pub const KEEP_EMAILS: &[&str] = &["noreply@anthropic.com"];

pub const ENTROPY_MIN_LEN: usize = 32;
pub const ENTROPY_MIN_BITS: f64 = 4.2;
pub const PATH_MAX_BITS: f64 = 5.0;
pub const BLOB_MIN_LEN: usize = 200;

/// Patterns masked whole, on top of the Redactor's.
const WHOLE: &[&str] = &[
    // A header whose END never came (a cut output): the header and the
    // base64 body after it.
    r"-----BEGIN [A-Z ]*PRIVATE KEY-----[A-Za-z0-9+/=\s\\]*",
];

/// Token shapes, masked where they start a word OR follow a JSON escape
/// (`\n`, `\t`, `\r`) or an ANSI colour (`ESC[31m`): the Redactor's `\b`
/// misses `\nghp_…` in an escaped string and `[31msk-ant-…` in coloured
/// terminal output, so every prefix is repeated here escape-aware.
const TOKENS: &[&str] = &[
    r"sk-ant-[A-Za-z0-9_\-]{8,}",
    r"sk-(?:proj-)?[A-Za-z0-9_\-]{20,}",
    r"(?:ghp|gho|ghu|ghs|ghr)_[A-Za-z0-9]{20,}",
    r"github_pat_[A-Za-z0-9_]{20,}",
    r"(?:AKIA|ASIA)[0-9A-Z]{16}",
    r"xox[abposr]-[A-Za-z0-9\-]{8,}",
    r"AIza[0-9A-Za-z_\-]{30,}",
    r"glpat-[A-Za-z0-9_\-]{16,}",
    r"npm_[A-Za-z0-9]{30,}",
    r"(?:sk|rk|pk)_(?:live|test)_[A-Za-z0-9]{16,}",
    r"exp[uw]_[A-Za-z0-9]{16,}",
    r"eyJ[A-Za-z0-9_\-]{8,}\.[A-Za-z0-9_\-]{8,}\.[A-Za-z0-9_\-]{4,}",
];

const URL_CREDENTIALS: &str = r#"(://[^/\s:@"\\]{1,64}:)[^/\s@"\\]{1,128}(@)"#;
// A two-word key may be joined by a SPACE too (`Secret key:` / `Access
// key:` in an S3 key listing).
const KEY_VALUE: &str = r#"(?i)((?:password|passwd|pwd|secret[_\- ]?key|secret|token|api[_\- ]?key|apikey|client[_\- ]?secret|private[_\- ]?key|access[_\- ]?key|seed|passphrase)\\*["']?\s*[:=]\s*\\*["']?)([^\s"'\\,;&]{6,})"#;
/// Secret CLI flags, after a space or `=` (`--token v`, `--api-key=v`).
const FLAG: &str = r#"(?i)(--(?:[a-z0-9]+-)*(?:token|password|passwd|secret|api-?key|access-key|secret-key)(?:=|\s+)\\*["']?)([^\s"'\\]{6,})"#;
/// A bare `key=` in a URL or query string (16+ chars).
const QUERY_KEY: &str = r#"(?i)((?:^|[?&#;])key=)([^&#\s"'\\]{16,})"#;
/// `curl --user name:password` / `-u name:password`: the user stays.
const BASIC_AUTH: &str = r#"((?:^|\s)(?:--user|-u)(?:=|\s+)\\*["']?[^\s:"'\\]+:)([^\s"'\\]+)"#;
/// A quoted default given to a secret-ish name: `X_SECRET ||= '…'`,
/// `X_TOKEN ??= "…"`, `= process.env.X_SECRET || `…``.
const DEFAULT_LITERAL: &str = r#"(?i)([A-Za-z0-9_.]*(?:secret|token|password|passwd|api_?key|private_?key)[A-Za-z0-9_]*(?:\s*(?:\|\||\?\?)=|(?:[^\n;\\]|\\[^n]){0,80}?(?:\|\||\?\?))\s*\\*['"`])([^'"`\n\\]{6,})"#;
/// 32+ hex digits (an optional `0x`) ending a word, within 8 non-alphanumeric
/// chars after a key word (or a `_`-joined name holding one).
const KEYED_HEX: &str = r"(?i)((?:secret|key|token|password|passwd|private)(?:_[A-Za-z0-9]+)*[^A-Za-z0-9\n]{1,8})((?:0x)?[0-9a-f]{32,})\b";
const EMAIL_RE: &str = r"\b[A-Za-z0-9._%+\-]+@[A-Za-z0-9.\-]+\.[A-Za-z]{2,}\b";
const CANDIDATE: &str = r"[A-Za-z0-9+/_=\-]{32,}";

pub struct Masker {
    redactor: Redactor,
    whole: Vec<Regex>,
    tokens: Regex,
    url_credentials: Regex,
    key_value: Regex,
    /// Masked like `key_value`: the flags, the query key, basic auth and
    /// default literals (group 1 kept, group 2 masked).
    keyed: Vec<Regex>,
    keyed_hex: Regex,
    email: Regex,
    candidate: Regex,
}

impl Default for Masker {
    fn default() -> Self {
        Self::new(Vec::new())
    }
}

impl Masker {
    /// `exact` = secrets known by value (a host's own keys); empty is fine.
    pub fn new(exact: Vec<String>) -> Self {
        let compile = |p: &str| Regex::new(&format!("(?s){p}")).expect("static pattern");
        Self {
            redactor: Redactor::new(exact),
            whole: WHOLE.iter().map(|p| compile(p)).collect(),
            tokens: compile(&format!(r"(\\[nrt]|\[[0-9;]*m)?(?:{})", TOKENS.join("|"))),
            url_credentials: compile(URL_CREDENTIALS),
            key_value: compile(KEY_VALUE),
            keyed: [FLAG, QUERY_KEY, BASIC_AUTH, DEFAULT_LITERAL].iter().map(|p| compile(p)).collect(),
            keyed_hex: compile(KEYED_HEX),
            email: compile(EMAIL_RE),
            candidate: compile(CANDIDATE),
        }
    }

    pub fn mask(&self, input: &str) -> String {
        let mut out = self.redactor.redact(input);
        for re in &self.whole {
            if re.is_match(&out) {
                out = re.replace_all(&out, SECRET).into_owned();
            }
        }
        out = self
            .tokens
            .replace_all(&out, |c: &Captures| {
                let whole = c.get(0).expect("match");
                if let Some(escape) = c.get(1) {
                    return format!("{}{SECRET}", escape.as_str());
                }
                let starts_word = out[..whole.start()]
                    .chars()
                    .next_back()
                    .is_none_or(|prev| !(prev.is_ascii_alphanumeric() || prev == '_'));
                if starts_word { SECRET.to_string() } else { whole.as_str().to_string() }
            })
            .into_owned();
        out = self
            .url_credentials
            .replace_all(&out, |c: &Captures| format!("{}{SECRET}{}", &c[1], &c[2]))
            .into_owned();
        // The narrow rules before the generic `key = value`: that one may
        // take a secret-ish NAME as a value (`"SECRET":"X_KEY = '0x…'"`) and
        // leave the narrow rule nothing to anchor on.
        out = self
            .keyed_hex
            .replace_all(&out, |c: &Captures| format!("{}{SECRET}", &c[1]))
            .into_owned();
        for re in &self.keyed {
            out = mask_key_values(re, &out, false);
        }
        out = mask_key_values(&self.key_value, &out, true);
        out = self
            .email
            .replace_all(&out, |c: &Captures| {
                let email = &c[0];
                if KEEP_EMAILS.iter().any(|keep| keep.eq_ignore_ascii_case(email)) {
                    email.to_string()
                } else {
                    EMAIL.to_string()
                }
            })
            .into_owned();
        self.candidate
            .replace_all(&out, |c: &Captures| entropy_mask(&c[0]))
            .into_owned()
    }
}

/// `key = value` secrets (group 1 kept, group 2 = the value). Hand-rolled
/// over the matches: a "value" that itself holds the next key
/// (`"SECRET":"FOO_TOKEN=\"v\""` reads `FOO_TOKEN=` as SECRET's value) is
/// not masked; the scan resumes inside it so the inner key's real value is.
/// (`nested`; the narrow rules' values are never keys). A value starting
/// with `$`, `<`, `-` or `[redacted`, or all digits, stays.
fn mask_key_values(re: &Regex, text: &str, nested: bool) -> String {
    let mut out = String::with_capacity(text.len());
    let (mut pos, mut last) = (0usize, 0usize);
    while let Some(c) = re.captures_at(text, pos) {
        let whole = c.get(0).expect("match");
        let value = c.get(2).expect("value group");
        if nested && re.find_at(text, value.start()).is_some_and(|inner| inner.start() < value.end()) {
            pos = value.start();
            continue;
        }
        pos = whole.end();
        let v = value.as_str();
        if v.starts_with('$') || v.starts_with('<') || v.starts_with('-') || v.starts_with("[redacted") || v.chars().all(|ch| ch.is_ascii_digit()) {
            continue;
        }
        out.push_str(&text[last..value.start()]);
        out.push_str(SECRET);
        last = value.end();
    }
    out.push_str(&text[last..]);
    out
}

fn entropy_mask(token: &str) -> String {
    if token.chars().all(|c| c.is_ascii_hexdigit() || c == '-') {
        return token.to_string();
    }
    let bits = shannon_bits(token);
    if token.matches('/').count() >= 3 && bits < PATH_MAX_BITS {
        return token.to_string();
    }
    let lower = token.bytes().any(|b| b.is_ascii_lowercase());
    let upper = token.bytes().any(|b| b.is_ascii_uppercase());
    let digit = token.bytes().any(|b| b.is_ascii_digit());
    if lower && upper && digit && bits >= ENTROPY_MIN_BITS {
        if token.len() > BLOB_MIN_LEN { BLOB } else { SECRET }.to_string()
    } else {
        token.to_string()
    }
}

/// Shannon entropy in bits per char.
pub fn shannon_bits(s: &str) -> f64 {
    let mut counts: HashMap<char, usize> = HashMap::new();
    let mut n = 0usize;
    for c in s.chars() {
        *counts.entry(c).or_default() += 1;
        n += 1;
    }
    if n == 0 {
        return 0.0;
    }
    let n = n as f64;
    -counts.values().map(|&v| {
        let p = v as f64 / n;
        p * p.log2()
    }).sum::<f64>()
}
