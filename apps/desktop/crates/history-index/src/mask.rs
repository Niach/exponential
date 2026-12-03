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
    r"sk-ant-[A-Za-z0-9_\-]{8,}",
    r"\bxox[abposr]-[A-Za-z0-9\-]{8,}",
    r"\bAIza[0-9A-Za-z_\-]{30,}",
    r"\bglpat-[A-Za-z0-9_\-]{16,}",
    r"\bnpm_[A-Za-z0-9]{30,}",
    r"\beyJ[A-Za-z0-9_\-]{8,}\.[A-Za-z0-9_\-]{8,}\.[A-Za-z0-9_\-]{4,}",
];

const URL_CREDENTIALS: &str = r#"(://[^/\s:@"\\]{1,64}:)[^/\s@"\\]{3,128}(@)"#;
const KEY_VALUE: &str = r#"(?i)((?:password|passwd|pwd|secret|token|api[_-]?key|apikey|client[_-]?secret|private[_-]?key|access[_-]?key|seed|passphrase)["']?\s*[:=]\s*\\?["']?)([^\s"'\\,;&]{6,})"#;
const EMAIL_RE: &str = r"\b[A-Za-z0-9._%+\-]+@[A-Za-z0-9.\-]+\.[A-Za-z]{2,}\b";
const CANDIDATE: &str = r"[A-Za-z0-9+/_=\-]{32,}";

pub struct Masker {
    redactor: Redactor,
    whole: Vec<Regex>,
    url_credentials: Regex,
    key_value: Regex,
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
            url_credentials: compile(URL_CREDENTIALS),
            key_value: compile(KEY_VALUE),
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
            .url_credentials
            .replace_all(&out, |c: &Captures| format!("{}{SECRET}{}", &c[1], &c[2]))
            .into_owned();
        out = self
            .key_value
            .replace_all(&out, |c: &Captures| {
                let value = &c[2];
                if value.starts_with('$')
                    || value.starts_with('<')
                    || value.starts_with("[redacted")
                    || value.chars().all(|ch| ch.is_ascii_digit())
                {
                    c[0].to_string()
                } else {
                    format!("{}{SECRET}", &c[1])
                }
            })
            .into_owned();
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
