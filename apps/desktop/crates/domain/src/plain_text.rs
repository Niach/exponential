//! #EXP-2547 (P6a of #EXP-2408): the list's text rules as plain scanners.
//!
//! The Chats list's preview line (`chats::plain_line`), an ask's first plan
//! block, a title line's image markers (`session_title::title_line`) and
//! the Express gate (`chat_express::has_express_block`, `plain_prose`) were
//! regexes. The phones link `crates/domain` through `domain-ffi`, and the
//! `regex` crate alone cost them ~1.2 MB (README of domain-ffi): nothing an
//! export reaches may use it. These are the same patterns, hand-scanned,
//! with the same leftmost-first, non-overlapping replacement; the tests
//! below run the old regexes beside them over generated text.
//!
//! `\s` is Unicode White_Space (`char::is_whitespace`, as the regex crate),
//! `\d` an ASCII digit (as JavaScript, the TS reference).

/// `\s`.
fn ws(c: char) -> bool {
    c.is_whitespace()
}

/// `!\[[^\]]*\]\([^)]*\)` at the start of `s`: its byte length.
fn image_at(s: &str) -> Option<usize> {
    let rest = s.strip_prefix('!')?;
    link_at(rest).map(|len| len + 1)
}

/// `\[([^\]]*)\]\([^)]*\)` at the start of `s`: (its byte length, the
/// label's end).
fn link_parts(s: &str) -> Option<(usize, usize)> {
    let inner = s.strip_prefix('[')?;
    let close = inner.find(']')?;
    let after = &inner[close + 1..];
    let target = after.strip_prefix('(')?;
    let end = target.find(')')?;
    Some((1 + close + 1 + 1 + end + 1, 1 + close))
}

fn link_at(s: &str) -> Option<usize> {
    link_parts(s).map(|(len, _)| len)
}

/// `pattern` replaced everywhere (leftmost first, never overlapping): `at`
/// tries a match at the start of its slice and returns its length and what
/// stands for it.
fn replace_all(text: &str, mut at: impl FnMut(&str, usize) -> Option<(usize, String)>) -> String {
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    while i < text.len() {
        if let Some((len, with)) = at(&text[i..], i) {
            out.push_str(&with);
            // An empty match never happens here (every pattern consumes).
            i += len.max(1);
            continue;
        }
        let c = text[i..].chars().next().expect("in bounds");
        out.push(c);
        i += c.len_utf8();
    }
    out
}

/// `^\s*(?:#{1,6}\s+|>\s?|[-*+]\s+|\d+[.)]\s+)`: the length of a line's
/// markdown prefix (0 = none).
fn line_prefix(line: &str) -> usize {
    let start = line.len() - line.trim_start_matches(ws).len();
    let rest = &line[start..];
    let spaces = |s: &str| s.len() - s.trim_start_matches(ws).len();
    let mut chars = rest.chars();
    let Some(first) = chars.next() else { return 0 };
    let after = &rest[first.len_utf8()..];
    match first {
        '#' => {
            let hashes = 1 + after.len() - after.trim_start_matches('#').len();
            // `#{1,6}` then at least one space; seven or more never match.
            if hashes > 6 {
                return 0;
            }
            let tail = &rest[hashes..];
            match spaces(tail) {
                0 => 0,
                n => start + hashes + n,
            }
        }
        '>' => start + 1 + after.chars().next().filter(|c| ws(*c)).map_or(0, char::len_utf8),
        '-' | '*' | '+' => match spaces(after) {
            0 => 0,
            n => start + 1 + n,
        },
        '0'..='9' => {
            let digits = rest.len() - rest.trim_start_matches(|c: char| c.is_ascii_digit()).len();
            let tail = &rest[digits..];
            let Some(mark) = tail.chars().next().filter(|c| matches!(c, '.' | ')')) else { return 0 };
            match spaces(&tail[mark.len_utf8()..]) {
                0 => 0,
                n => start + digits + 1 + n,
            }
        }
        _ => 0,
    }
}

/// Markdown → one plain line (chats.json `plainCases`): images out, links
/// to their labels, each line's prefix (heading, quote, bullet, number)
/// out, the marks (`**`, `__`, `~~`, `` ` ``) out, a lone `*`/`_` at a
/// word's edge out, whitespace runs to one space, trimmed.
pub fn plain_line(markdown: &str) -> String {
    let text = replace_all(markdown, |s, _| image_at(s).map(|len| (len, " ".to_string())));
    let text = replace_all(&text, |s, _| link_parts(s).map(|(len, label)| (len, s[1..label].to_string())));
    let mut joined = String::with_capacity(text.len());
    for (i, line) in text.split('\n').enumerate() {
        if i > 0 {
            joined.push(' ');
        }
        joined.push_str(&line[line_prefix(line)..]);
    }
    let text = replace_all(&joined, |s, _| {
        ["**", "__", "~~", "`"].into_iter().find(|mark| s.starts_with(mark)).map(|mark| (mark.len(), String::new()))
    });
    // `(^|\s)[*_](\S)` → `$1$2`.
    let em = |c: char| c == '*' || c == '_';
    let text = replace_all(&text, |s, at| {
        let mut chars = s.chars();
        let first = chars.next()?;
        if at == 0 && em(first) {
            if let Some(next) = chars.clone().next().filter(|c| !ws(*c)) {
                return Some((first.len_utf8() + next.len_utf8(), next.to_string()));
            }
        }
        if !ws(first) {
            return None;
        }
        let mark = chars.next().filter(|c| em(*c))?;
        let next = chars.next().filter(|c| !ws(*c))?;
        Some((first.len_utf8() + mark.len_utf8() + next.len_utf8(), format!("{first}{next}")))
    });
    // `(\S)[*_](\s|$)` → `$1$2`.
    let text = replace_all(&text, |s, _| {
        let mut chars = s.chars();
        let first = chars.next().filter(|c| !ws(*c))?;
        let mark = chars.next().filter(|c| em(*c))?;
        let head = first.len_utf8() + mark.len_utf8();
        match chars.next() {
            None => Some((head, first.to_string())),
            Some(space) if ws(space) => Some((head + space.len_utf8(), format!("{first}{space}"))),
            Some(_) => None,
        }
    });
    let mut out = String::with_capacity(text.len());
    for word in text.split(ws).filter(|word| !word.is_empty()) {
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(word);
    }
    out
}

/// The text before the first blank line (`\n\s*\n`): the whole text when
/// there is none.
pub fn before_blank_line(text: &str) -> &str {
    for (i, _) in text.match_indices('\n') {
        let run = &text[i + 1..];
        let run = &run[..run.len() - run.trim_start_matches(ws).len()];
        if run.contains('\n') {
            return &text[..i];
        }
    }
    text
}

/// `[ \t]*(?:\[Image #[0-9]+\][ \t]*)+` replaced by one space (`None` = no
/// marker in the line).
pub fn without_image_markers(line: &str) -> Option<String> {
    fn marker(s: &str) -> Option<usize> {
        let digits = s.strip_prefix("[Image #")?;
        let n = digits.len() - digits.trim_start_matches(|c: char| c.is_ascii_digit()).len();
        if n == 0 {
            return None;
        }
        digits[n..].strip_prefix(']')?;
        Some("[Image #".len() + n + 1)
    }
    let blanks = |s: &str| s.len() - s.trim_start_matches([' ', '\t']).len();
    let mut found = false;
    let out = replace_all(line, |s, _| {
        let mut len = blanks(s);
        let mut any = false;
        while let Some(m) = marker(&s[len..]) {
            any = true;
            len += m;
            len += blanks(&s[len..]);
        }
        any.then(|| {
            found = true;
            (len, " ".to_string())
        })
    });
    found.then_some(out)
}

/// chat-express.json `gate` on ONE line (`^[ \t]*<a2ui(?:[ \t][^>\n]*)?>`):
/// the byte length of the open tag's match (`None` = not an open-tag line).
pub fn express_open_tag(line: &str) -> Option<usize> {
    let start = line.len() - line.trim_start_matches([' ', '\t']).len();
    let rest = line[start..].strip_prefix("<a2ui")?;
    let head = start + "<a2ui".len();
    if rest.starts_with('>') {
        return Some(head + 1);
    }
    if !rest.starts_with([' ', '\t']) {
        return None;
    }
    // `[^>\n]*>`: up to the first `>` before a newline.
    let attrs = &rest[1..];
    let end = attrs.find(['>', '\n']).filter(|&at| attrs.as_bytes()[at] == b'>')?;
    Some(head + 1 + end + 1)
}

/// The gate over a whole text (multi-line: any line).
pub fn has_express_open_line(text: &str) -> bool {
    text.split('\n').any(|line| express_open_tag(line).is_some())
}

/// `^[ \t]*(```|~~~)[\w-]*[ \t]*$` on one line.
pub fn is_fence_line(line: &str) -> bool {
    let rest = line.trim_start_matches([' ', '\t']);
    let Some(rest) = rest.strip_prefix("```").or_else(|| rest.strip_prefix("~~~")) else { return false };
    let rest = rest.trim_start_matches(|c: char| c.is_alphanumeric() || c == '_' || c == '-');
    rest.trim_start_matches([' ', '\t']).is_empty()
}

/// `^[ \t]*</a2ui>[ \t]*$` on one line.
pub fn is_close_line(line: &str) -> bool {
    line.trim_matches([' ', '\t']) == "</a2ui>"
}

#[cfg(test)]
mod tests {
    use super::*;
    use regex::Regex;

    /// The patterns as they were (the regexes these scanners replace).
    fn plain_line_regex(markdown: &str) -> String {
        let image = Regex::new(r"!\[[^\]]*\]\([^)]*\)").unwrap();
        let link = Regex::new(r"\[([^\]]*)\]\([^)]*\)").unwrap();
        let prefix = Regex::new(r"^\s*(?:#{1,6}\s+|>\s?|[-*+]\s+|[0-9]+[.)]\s+)").unwrap();
        let marks = Regex::new(r"\*\*|__|~~|`").unwrap();
        let em_open = Regex::new(r"(^|\s)[*_](\S)").unwrap();
        let em_close = Regex::new(r"(\S)[*_](\s|$)").unwrap();
        let space = Regex::new(r"\s+").unwrap();
        let text = image.replace_all(markdown, " ");
        let text = link.replace_all(&text, "$1");
        let text = text.split('\n').map(|line| prefix.replace(line, "").into_owned()).collect::<Vec<_>>().join(" ");
        let text = marks.replace_all(&text, "");
        let text = em_open.replace_all(&text, "$1$2");
        let text = em_close.replace_all(&text, "$1$2");
        space.replace_all(&text, " ").trim().to_string()
    }

    /// A small deterministic generator over the characters these rules read.
    fn corpus() -> Vec<String> {
        const ALPHABET: &[&str] = &[
            "a", "b", "Z", "1", "23", " ", "  ", "\t", "\n", "\n\n", " \n ", "\u{a0}", "#", "##", "######", "#######", ">",
            "-", "+", "*", "**", "_", "__", "~~", "`", "!", "[", "]", "(", ")", "![x](y)", "[l](u)", "[Image #1]",
            "[Image #]", "<a2ui>", "<a2ui ", "</a2ui>", "```", "~~~", "js", ".", ")", "é", "日本", "\r",
        ];
        let mut seed: u64 = 0x2547;
        let mut next = || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        (0..20_000)
            .map(|_| {
                let len = (next() % 12) as usize;
                (0..len).map(|_| ALPHABET[(next() % ALPHABET.len() as u64) as usize]).collect()
            })
            .collect()
    }

    #[test]
    fn plain_line_equals_the_regexes() {
        for text in corpus() {
            assert_eq!(plain_line(&text), plain_line_regex(&text), "{text:?}");
        }
    }

    #[test]
    fn blank_line_equals_the_regex() {
        let re = Regex::new(r"\n\s*\n").unwrap();
        for text in corpus() {
            assert_eq!(before_blank_line(&text), re.split(&text).next().unwrap_or_default(), "{text:?}");
        }
    }

    #[test]
    fn image_markers_equal_the_regex() {
        let re = Regex::new(r"[ \t]*(?:\[Image #[0-9]+\][ \t]*)+").unwrap();
        for text in corpus() {
            let want = match re.replace_all(&text, " ") {
                std::borrow::Cow::Borrowed(_) => None,
                std::borrow::Cow::Owned(out) => Some(out),
            };
            assert_eq!(without_image_markers(&text), want, "{text:?}");
        }
    }

    #[test]
    fn express_lines_equal_the_regexes() {
        let gate = crate::chat_express::CHAT_EXPRESS.gate.clone();
        // The scanner is THE fixture's gate: a changed gate fails here.
        assert_eq!(gate, r"^[ \t]*<a2ui(?:[ \t][^>\n]*)?>");
        let open = Regex::new(&gate).unwrap();
        let multi = Regex::new(&format!("(?m){gate}")).unwrap();
        let fence = Regex::new(r"^[ \t]*(```|~~~)[\w-]*[ \t]*$").unwrap();
        let close = Regex::new(r"^[ \t]*</a2ui>[ \t]*$").unwrap();
        for text in corpus() {
            assert_eq!(has_express_open_line(&text), multi.is_match(&text), "{text:?}");
            for line in text.split('\n') {
                assert_eq!(express_open_tag(line), open.find(line).map(|m| m.end()), "{line:?}");
                assert_eq!(is_fence_line(line), fence.is_match(line), "{line:?}");
                assert_eq!(is_close_line(line), close.is_match(line), "{line:?}");
            }
        }
    }
}
