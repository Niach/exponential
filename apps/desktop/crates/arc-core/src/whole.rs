//! What an ARC shows of a question in full (#ARC-63, #ARC-135). It keeps a few bytes
//! of each text and cuts the rest, without telling anybody, so a question
//! that doesn't fit is left to the apps: nobody should agree to words they
//! didn't see.

/// What an assistant gets as the reply to a question that isn't [`whole`] and
/// was declined for that. Computer and phone say the same, and any chat
/// assistant should understand it.
pub const NOT_SEEN: &str = "[ARC, not the user] The user has not seen this question and has not answered or approved anything: \
it does not fit on the ARC's small screen. \
Don't go on as if they had agreed. Ask again in your reply, in one short sentence without a list of options, and wait for the answer; \
the user answers by voice.";

/// Options on one page.
const OPTIONS: usize = 3;
/// Bytes kept of an option and of the question.
const OPTION_BYTES: usize = 27;
const TEXT_BYTES: usize = 95;
/// The question's two lines, px.
const LINE: u32 = 250;
const LINES: u32 = 2;
/// A button's straight part, px.
const BUTTON: u32 = 276;

/// Advances of the ARC's faces from the space to `~`, px: Inter Medium 30 for
/// the question, Inter Regular 20 for the options.
const HEAD: [u8; 95] = [
    8, 9, 15, 19, 19, 30, 20, 9, 11, 11, 16, 20, 9, 14, 9, 11, 19, 12, 19, 19, 20, 19, 19, 17, 19,
    19, 9, 9, 20, 20, 20, 16, 30, 21, 20, 22, 22, 18, 18, 22, 22, 8, 17, 21, 17, 27, 23, 23, 19, 23,
    19, 19, 20, 22, 21, 30, 21, 21, 19, 11, 11, 11, 14, 14, 10, 17, 19, 17, 19, 18, 11, 19, 18, 8,
    8, 17, 8, 27, 18, 18, 19, 19, 12, 16, 10, 18, 17, 25, 17, 17, 17, 13, 10, 13, 20,
];
const BODY: [u8; 95] = [
    6, 6, 9, 13, 13, 20, 13, 6, 7, 7, 10, 13, 6, 9, 6, 7, 13, 8, 12, 12, 13, 12, 12, 11, 12, 12, 6,
    6, 13, 13, 13, 10, 19, 14, 13, 15, 14, 12, 12, 15, 15, 5, 11, 13, 11, 18, 15, 15, 13, 15, 13,
    13, 13, 15, 14, 20, 14, 14, 13, 7, 7, 7, 9, 9, 6, 11, 12, 11, 12, 12, 7, 12, 12, 5, 5, 11, 5,
    18, 12, 12, 12, 12, 8, 11, 7, 12, 11, 16, 11, 11, 11, 9, 7, 9, 13,
];
/// The other characters both faces have.
const MORE: [(char, u8, u8); 19] = [
    ('°', 14, 9),
    ('·', 9, 6),
    ('Ä', 21, 14),
    ('Ö', 23, 15),
    ('×', 20, 13),
    ('Ü', 22, 15),
    ('ß', 19, 12),
    ('ä', 17, 11),
    ('ö', 18, 12),
    ('ü', 18, 12),
    ('–', 15, 10),
    ('—', 30, 20),
    ('’', 8, 5),
    ('“', 14, 9),
    ('”', 14, 9),
    ('•', 16, 11),
    ('…', 27, 17),
    ('←', 29, 19),
    ('→', 29, 19),
];

/// The larger limits (amendments 37), for an ARC that says it shows every
/// question in full (`HandshakePayload::whole_asks`).
const LONG_OPTIONS: usize = 8;
const LONG_OPTION_BYTES: usize = 200;
/// Not 1000: older computers cut a text there, so a longer one may be a part.
const LONG_TEXT_BYTES: usize = 996;

/// Whether an ARC that shows every question in full can draw `c`.
fn drawn(c: char) -> bool {
    matches!(c,
        ' '..='~' | '\u{a1}'..='\u{ac}' | '\u{ae}'..='\u{17f}' | '\u{2013}' | '\u{2014}' | '\u{2018}'..='\u{201a}'
        | '\u{201c}'..='\u{201e}' | '\u{2020}' | '\u{2022}' | '\u{2026}' | '\u{2030}' | '\u{2032}' | '\u{2033}'
        | '\u{2039}' | '\u{203a}' | '\u{20ac}' | '\u{2122}' | '\u{2190}'..='\u{2193}' | '\u{2212}' | '\u{2248}'
        | '\u{2260}' | '\u{2264}' | '\u{2265}' | '\u{2713}')
}

/// [`whole`] for an ARC that says it shows every question in full.
pub fn whole_long(text: &str, options: &[String]) -> bool {
    (1..=LONG_OPTIONS).contains(&options.len())
        && options
            .iter()
            .all(|o| !o.trim().is_empty() && o.len() <= LONG_OPTION_BYTES && o.chars().all(drawn))
        && !text.trim().is_empty()
        && text.len() <= LONG_TEXT_BYTES
        && text.chars().all(|c| c == '\n' || drawn(c))
}

/// A question's words with plain spaces for tabs and non-breaking spaces: how
/// they are checked and sent.
pub fn plain_spaces(words: &str) -> String {
    words.replace(['\t', '\u{a0}', '\u{202f}'], " ")
}

/// The advances of `c`; `None` = the ARC can't draw it.
fn advance(c: char) -> Option<(u32, u32)> {
    if let ' '..='~' = c {
        let at = c as usize - ' ' as usize;
        return Some((HEAD[at].into(), BODY[at].into()));
    }
    let (_, head, body) = MORE.iter().find(|m| m.0 == c)?;
    Some(((*head).into(), (*body).into()))
}

/// Whether the ARC shows the question `text` and all `options` whole.
pub fn whole(text: &str, options: &[String]) -> bool {
    let button = |o: &String| {
        let width: Option<u32> = o.chars().map(|c| Some(advance(c)?.1)).sum();
        !o.trim().is_empty() && o.len() <= OPTION_BYTES && width.is_some_and(|w| w <= BUTTON)
    };
    (1..=OPTIONS).contains(&options.len())
        && options.iter().all(button)
        && !text.trim().is_empty()
        && text.len() <= TEXT_BYTES
        && lines(text).is_some_and(|n| n <= LINES)
}

/// The lines `text` takes at most, broken at spaces; `None` = it has a word
/// wider than a line, or a character the ARC can't draw.
fn lines(text: &str) -> Option<u32> {
    let space = advance(' ')?.0;
    let (mut lines, mut line) = (1, 0);
    for word in text.split(' ') {
        // The space after a word counts for its line.
        let width: u32 = word.chars().map(|c| Some(advance(c)?.0)).sum::<Option<u32>>()? + space;
        if width > LINE {
            return None;
        }
        if line + width > LINE {
            (lines, line) = (lines + 1, 0);
        }
        line += width;
    }
    Some(lines)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shows(text: &str, options: &[&str]) -> bool {
        whole(text, &options.iter().map(|o| o.to_string()).collect::<Vec<_>>())
    }

    /// Just under and just over each limit. The widths were compared with
    /// the ARC's own text layout over 12000 texts: none was called whole
    /// that it cuts.
    #[test]
    fn only_what_the_arc_shows_whole() {
        let w = |n: usize| "W".repeat(n);
        for text in ["Which day?", "Message a session?", "Möchtest du das löschen?"] {
            assert!(shows(text, &["Yes", "No"]), "{text}");
        }
        // Two lines of the widest letter.
        assert!(shows(&format!("{} {}", w(8), w(8)), &["Yes"]));
        assert!(!shows(&format!("{} {} i", w(8), w(8)), &["Yes"]));
        assert!(!shows(&w(9), &["Yes"]));
        // Narrow enough for two lines: the bytes decide.
        let narrow = |n: usize| format!("{} {}{}", "’".repeat(16), "’".repeat(15), "i".repeat(n));
        assert!(narrow(1).len() == 95 && shows(&narrow(1), &["Yes"]));
        assert!(narrow(2).len() == 96 && !shows(&narrow(2), &["Yes"]));
        // A character the ARC has no picture of, a line break, nothing.
        for text in ["Löschen 🗑?", "A\nB", " ", ""] {
            assert!(!shows(text, &["Yes"]), "{text:?}");
        }
        assert!(shows("Go?", &["A", "B", "C"]));
        assert!(!shows("Go?", &["A", "B", "C", "D"]));
        assert!(!shows("Go?", &[]));
        assert!(shows("Go?", &[&"i".repeat(27)]));
        assert!(!shows("Go?", &[&"i".repeat(28)]));
        assert!(shows("Go?", &[&w(13)]));
        assert!(!shows("Go?", &[&w(14)]));
        assert!(!shows("Go?", &["Yes", ""]));
        assert!(!shows("Go?", &["Yes\nand more"]));
    }

    #[test]
    fn an_arc_that_scrolls_takes_more() {
        let shows = |text: &str, options: &[&str]| {
            whole_long(text, &options.iter().map(|o| o.to_string()).collect::<Vec<_>>())
        };
        let (i, text) = (|n: usize| "i".repeat(n), "Delete the branch?\nIt can't be undone.");
        assert!(shows(text, &["Yes", "No"]) && shows(&i(996), &["Yes"]) && !shows(&i(997), &["Yes"]));
        assert!(shows("Go?", &[&i(200)]) && !shows("Go?", &[&i(201)]));
        assert!(shows("Go?", &["A"; 8]) && !shows("Go?", &["A"; 9]) && !shows("Go?", &[]));
        assert!(!shows("Go?", &["Yes", " "]) && !shows("\n ", &["Yes"]));
        assert!(!shows("Go?", &["Yes\nand more"]), "a line break only in the question");
        for c in "¡¬®ſ–—‘‚“„†•…‰′″‹›€™←↑→↓−≈≠≤≥✓ßé".chars() {
            assert!(shows(&format!("{c}"), &[&format!("{c}")]), "{c}");
        }
        for c in "\u{7f}\u{a0}\u{ad}\u{180}\t\r🗑\u{200b}\u{202e}漢я".chars() {
            assert!(!shows(&format!("a{c}"), &["Yes"]) && !shows("Go?", &[&format!("a{c}")]), "{c:?}");
        }
        assert_eq!(plain_spaces("a\tb\u{a0}c\u{202f}d\ne"), "a b c d\ne");
    }
}
