//! German or English: which language a spoken turn was in (#ARC-19).
//!
//! The ARC has one `lang` setting (amendments 12): `auto` | `de` | `en`,
//! Auto by default. On `de` or `en` the reply is spoken in that language.
//! On Auto it is spoken in the language of the user's turn, read from the
//! transcript here: function words and spelling cues of each language
//! ([`detect`]), no model, well under a millisecond.
//!
//! A turn too short or too mixed to tell ("Ok", "CI?", a name) is
//! [`Guess::lang`] `None`; then the ARC's last language holds, and before
//! there is one, English ([`spoken`]).

use serde::{Deserialize, Serialize};

/// A language the voice speaks and hears.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Lang {
    De,
    En,
}

impl Lang {
    pub const ALL: [Lang; 2] = [Lang::De, Lang::En];

    /// The ISO 639-1 code (`de` | `en`), as etalk and the wire name it.
    pub fn code(self) -> &'static str {
        match self {
            Lang::De => "de",
            Lang::En => "en",
        }
    }

    pub fn parse(code: &str) -> Option<Lang> {
        match code.trim().to_ascii_lowercase().as_str() {
            "de" => Some(Lang::De),
            "en" => Some(Lang::En),
            _ => None,
        }
    }
}

/// The ARC's `lang` setting (amendments 12).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Setting {
    #[default]
    Auto,
    De,
    En,
}

impl Setting {
    pub fn code(self) -> &'static str {
        match self {
            Setting::Auto => "auto",
            Setting::De => "de",
            Setting::En => "en",
        }
    }

    /// `auto` | `de` | `en`; anything else is `None` (the ARC ignores it).
    pub fn parse(code: &str) -> Option<Setting> {
        match code.trim().to_ascii_lowercase().as_str() {
            "auto" => Some(Setting::Auto),
            "de" => Some(Setting::De),
            "en" => Some(Setting::En),
            _ => None,
        }
    }

    /// The fixed language, `None` on Auto.
    pub fn fixed(self) -> Option<Lang> {
        match self {
            Setting::Auto => None,
            Setting::De => Some(Lang::De),
            Setting::En => Some(Lang::En),
        }
    }
}

/// What [`detect`] read from a transcript.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Guess {
    /// The language, when the evidence is clear enough.
    pub lang: Option<Lang>,
    /// The evidence for each language (points, see [`detect`]).
    pub de: u32,
    pub en: u32,
}

/// The language when nothing else tells: no setting, no last language.
pub const FALLBACK: Lang = Lang::En;

/// How many points the winner needs, and its lead over the other language.
const MIN_POINTS: u32 = 2;
const MIN_LEAD: u32 = 2;

/// Words only German uses (lowercase; umlauts and ß as they are). Words
/// both languages share in spelling (`was`, `in`, `so`, `man`, `will`,
/// `also`, `hat`, `war`, `bin`, `an`, `am`, `ok`) are in neither list.
const DE_WORDS: &[&str] = &[
    "ich",
    "du",
    "er",
    "sie",
    "es",
    "wir",
    "ihr",
    "der",
    "die",
    "das",
    "den",
    "dem",
    "des",
    "ein",
    "eine",
    "einen",
    "einem",
    "einer",
    "und",
    "oder",
    "aber",
    "nicht",
    "kein",
    "keine",
    "keinen",
    "ist",
    "sind",
    "bist",
    "sein",
    "seid",
    "habe",
    "hast",
    "haben",
    "hatte",
    "hätte",
    "mit",
    "von",
    "vom",
    "zu",
    "zum",
    "zur",
    "für",
    "auf",
    "aus",
    "bei",
    "nach",
    "über",
    "unter",
    "wie",
    "wer",
    "wo",
    "warum",
    "wann",
    "welche",
    "welcher",
    "welches",
    "dass",
    "wenn",
    "weil",
    "noch",
    "schon",
    "auch",
    "nur",
    "sehr",
    "gut",
    "ja",
    "nein",
    "danke",
    "bitte",
    "genau",
    "mal",
    "doch",
    "jetzt",
    "heute",
    "morgen",
    "gestern",
    "hier",
    "dort",
    "da",
    "mir",
    "mich",
    "dir",
    "dich",
    "uns",
    "euch",
    "mein",
    "meine",
    "meinen",
    "dein",
    "deine",
    "kannst",
    "kann",
    "können",
    "muss",
    "musst",
    "müssen",
    "soll",
    "sollen",
    "wird",
    "werden",
    "wurde",
    "mach",
    "mache",
    "machen",
    "gibt",
    "geht",
    "gehen",
    "zeig",
    "zeige",
    "sag",
    "sage",
    "alles",
    "nichts",
    "etwas",
    "viel",
    "mehr",
    "hallo",
    "tschüss",
    "servus",
    "moin",
    "klar",
    "stimmt",
    "richtig",
    "dann",
    "gerne",
    "nochmal",
    "neue",
    "neuen",
    "letzte",
    "letzten",
    "fertig",
    "erledigt",
    "aufgabe",
    "aufgaben",
    "wetter",
    "uhr",
    "läuft",
    "laufen",
    "lass",
    "lassen",
    "eins",
    "zwei",
    "drei",
    "vier",
    "fünf",
    "sechs",
    "sieben",
    "acht",
    "neun",
    "zehn",
    "bis",
    "seit",
    "gegen",
    "ohne",
    "durch",
    "um",
    "zwischen",
    "immer",
    "nie",
    "vielleicht",
    "eigentlich",
];

/// Words only English uses (lowercase). Shared spellings are left out as
/// for [`DE_WORDS`].
const EN_WORDS: &[&str] = &[
    "i",
    "you",
    "he",
    "she",
    "it",
    "we",
    "they",
    "the",
    "and",
    "or",
    "but",
    "not",
    "no",
    "is",
    "are",
    "be",
    "been",
    "have",
    "has",
    "had",
    "with",
    "from",
    "to",
    "for",
    "on",
    "of",
    "at",
    "by",
    "about",
    "what",
    "who",
    "where",
    "why",
    "when",
    "which",
    "that",
    "this",
    "these",
    "those",
    "if",
    "because",
    "still",
    "already",
    "only",
    "very",
    "good",
    "yes",
    "yeah",
    "thanks",
    "thank",
    "please",
    "just",
    "now",
    "today",
    "tomorrow",
    "yesterday",
    "here",
    "there",
    "me",
    "my",
    "your",
    "our",
    "us",
    "can",
    "could",
    "would",
    "should",
    "must",
    "do",
    "does",
    "did",
    "don't",
    "can't",
    "it's",
    "i'm",
    "let's",
    "that's",
    "what's",
    "make",
    "show",
    "tell",
    "let",
    "everything",
    "nothing",
    "something",
    "much",
    "more",
    "hello",
    "hi",
    "hey",
    "bye",
    "sure",
    "right",
    "new",
    "last",
    "done",
    "ready",
    "weather",
    "one",
    "two",
    "three",
    "four",
    "five",
    "six",
    "seven",
    "eight",
    "nine",
    "ten",
    "how",
    "any",
    "some",
    "all",
    "out",
    "up",
    "again",
    "next",
    "please",
    "maybe",
    "never",
    "always",
    "without",
    "through",
    "between",
    "since",
    "until",
    "into",
    "then",
    "running",
    "run",
    "go",
    "going",
    "get",
    "got",
];

fn points(word: &str) -> (u32, u32) {
    let mut de = 0;
    let mut en = 0;
    if DE_WORDS.contains(&word) {
        de += 2;
    }
    if EN_WORDS.contains(&word) {
        en += 2;
    }
    // Spelling: umlauts and ß are German; a few endings lean one way.
    if word.contains(['ä', 'ö', 'ü', 'ß']) {
        de += 2;
    }
    if word.len() > 4 {
        if ["ung", "keit", "heit", "lich", "chen", "ieren"]
            .iter()
            .any(|s| word.ends_with(s))
            || word.contains("sch")
        {
            de += 1;
        }
        if word.ends_with("ing") && !word.ends_with("ring") || word.ends_with("ly") || word.contains("th") {
            en += 1;
        }
    }
    (de, en)
}

/// The language of `text`: two points per word only that language uses
/// (umlauts and ß count as German words), one per telling ending. The
/// winner needs [`MIN_POINTS`] and a lead of [`MIN_LEAD`].
pub fn detect(text: &str) -> Guess {
    let lower = text.to_lowercase();
    let (mut de, mut en) = (0, 0);
    for word in lower
        .split(|c: char| !(c.is_alphabetic() || c == '\''))
        .map(|w| w.trim_matches('\''))
        .filter(|w| !w.is_empty())
    {
        let (d, e) = points(word);
        de += d;
        en += e;
    }
    let lang = if de >= MIN_POINTS && de >= en + MIN_LEAD {
        Some(Lang::De)
    } else if en >= MIN_POINTS && en >= de + MIN_LEAD {
        Some(Lang::En)
    } else {
        None
    };
    Guess { lang, de, en }
}

/// The language to speak a reply in: the setting when it is fixed; on Auto
/// the user's turn ([`detect`]), else the ARC's `last` language, else
/// [`FALLBACK`].
pub fn spoken(setting: Setting, transcript: &str, last: Option<Lang>) -> Lang {
    setting
        .fixed()
        .or_else(|| detect(transcript).lang)
        .or(last)
        .unwrap_or(FALLBACK)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn short_replies_fall_back() {
        for text in ["Ok", "okay.", "CI?", "Build", "", "  ", "Robin", "123"] {
            assert_eq!(detect(text).lang, None, "{text:?}");
        }
        assert_eq!(spoken(Setting::Auto, "Ok", Some(Lang::De)), Lang::De);
        assert_eq!(spoken(Setting::Auto, "Ok", None), Lang::En);
        assert_eq!(spoken(Setting::De, "Show me the tasks", Some(Lang::En)), Lang::De);
        assert_eq!(spoken(Setting::En, "Zeig mir die Aufgaben", None), Lang::En);
        assert_eq!(spoken(Setting::Auto, "Zeig mir die Aufgaben", Some(Lang::En)), Lang::De);
    }

    #[test]
    fn one_word_answers_tell_when_they_can() {
        assert_eq!(detect("Ja.").lang, Some(Lang::De));
        assert_eq!(detect("Nein, danke").lang, Some(Lang::De));
        assert_eq!(detect("Yes").lang, Some(Lang::En));
        assert_eq!(detect("Thanks!").lang, Some(Lang::En));
        assert_eq!(detect("Tschüss").lang, Some(Lang::De));
    }

    #[test]
    fn settings_parse() {
        assert_eq!(Setting::parse("Auto"), Some(Setting::Auto));
        assert_eq!(Setting::parse("de"), Some(Setting::De));
        assert_eq!(Setting::parse("fr"), None);
        assert_eq!(Setting::default(), Setting::Auto);
        assert_eq!(Lang::parse("EN"), Some(Lang::En));
    }
}
