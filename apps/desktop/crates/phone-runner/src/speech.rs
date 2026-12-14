//! Speech lives in the apps (on-device STT: Apple SpeechAnalyzer, Android's
//! on-device recognizer; TTS: the system voices). The shared part is what
//! a voice should say: a reply without the markup a small model still
//! sometimes writes.

/// `text` as a system voice should read it: no markdown emphasis (`*`), code
/// ticks, headings, bullets or link targets; one space between words.
pub fn speakable(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for line in text.lines() {
        let line = line.trim_start();
        let line = line.trim_start_matches('#').trim_start();
        let line = line
            .strip_prefix("- ")
            .or_else(|| line.strip_prefix("* "))
            .or_else(|| line.strip_prefix("• "))
            .unwrap_or(line);
        let mut chars = line.chars().peekable();
        while let Some(c) = chars.next() {
            match c {
                '*' | '`' => {}
                // [label](target) → label
                ']' if chars.peek() == Some(&'(') => {
                    for skipped in chars.by_ref() {
                        if skipped == ')' {
                            break;
                        }
                    }
                }
                '[' => {}
                _ => out.push(c),
            }
        }
        out.push(' ');
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn markup_is_not_read_aloud() {
        assert_eq!(speakable("**It is** `noon`."), "It is noon.");
        assert_eq!(speakable("## Plan\n- one\n- two"), "Plan one two");
        assert_eq!(speakable("See [the docs](https://x.y/z) now."), "See the docs now.");
        assert_eq!(speakable("snake_case stays"), "snake_case stays");
        assert_eq!(speakable(""), "");
    }
}
