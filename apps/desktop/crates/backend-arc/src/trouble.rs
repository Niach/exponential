//! Why the agent could not answer a turn (#ARC-40), in the plain words the
//! ARC shows and speaks.

use arc_voice::Lang;
use chrono::{DateTime, Datelike, Local, TimeZone, Weekday};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Trouble {
    /// The account's usage is used up, until `resets_at` (unix ms).
    OutOfQuota {
        agent: &'static str,
        resets_at: Option<i64>,
    },
    SignedOut {
        agent: &'static str,
    },
    /// The person isn't signed in to Exponential on this computer (#ARC-63).
    ExponentialSignIn,
    /// Exponential waits for the person to approve this computer.
    ExponentialApprove,
    /// Nothing of Exponential runs on this computer.
    ExponentialOff,
    /// The Assistant has no Claude or Codex to run on.
    AssistantSignIn,
    /// The message is certainly not in the chat.
    NotArrived,
    /// The chat could not be read, so nobody knows.
    MaybeArrived,
    /// It is in the chat, but the Assistant hasn't taken it.
    AssistantAway,
    /// It works on it, longer than the ARC waits.
    StillWorking,
    /// It finished and said nothing.
    NoWords,
    /// It asks for something the ARC can't show.
    AssistantAsks,
    /// Anything else: no connection, no sign of life, the CLI ended.
    Unreachable,
}

impl Trouble {
    pub fn say(&self, lang: Lang) -> String {
        self.say_at(lang, &Local::now())
    }

    /// [`Self::say`] at `now`, in its time zone.
    pub fn say_at<Tz: TimeZone>(&self, lang: Lang, now: &DateTime<Tz>) -> String {
        let german = lang == Lang::De;
        let both = |en: &str, de: &str| if german { de.to_string() } else { en.to_string() };
        match *self {
            Trouble::OutOfQuota { agent, resets_at } => match (german, until(resets_at, now, german)) {
                (false, Some(t)) => format!("{agent} is out of quota until {t}."),
                (false, None) => format!("{agent} is out of quota."),
                (true, Some(t)) => format!("Das Kontingent von {agent} ist bis {t} aufgebraucht."),
                (true, None) => format!("Das Kontingent von {agent} ist aufgebraucht."),
            },
            Trouble::SignedOut { agent } if german => format!("{agent} ist auf deinem Computer abgemeldet."),
            Trouble::SignedOut { agent } => format!("{agent} is signed out on your computer."),
            Trouble::ExponentialSignIn => both(
                "Sign in to Exponential on your computer, then ask again.",
                "Melde dich auf deinem Computer bei Exponential an und frag dann noch einmal.",
            ),
            Trouble::ExponentialApprove => both(
                "Exponential hasn't approved your computer yet. Approve it on a device you already use, then ask again.",
                "Exponential hat deinen Computer noch nicht freigegeben. Gib ihn auf einem Gerät frei, das du schon nutzt, und frag dann noch einmal.",
            ),
            Trouble::ExponentialOff => both(
                "Exponential isn't running on your computer. Open it there, then ask again.",
                "Exponential läuft auf deinem Computer nicht. Öffne es dort und frag dann noch einmal.",
            ),
            Trouble::AssistantSignIn => both(
                "Your Assistant needs Claude or ChatGPT. Sign in on your computer, then ask again.",
                "Dein Assistant braucht Claude oder ChatGPT. Melde dich auf deinem Computer an und frag dann noch einmal.",
            ),
            Trouble::NotArrived => both(
                "Your message didn't arrive. Please ask again.",
                "Deine Nachricht ist nicht angekommen. Frag bitte noch einmal.",
            ),
            Trouble::MaybeArrived => both(
                "I couldn't check whether your message arrived. Look in Exponential before you ask again.",
                "Ich konnte nicht prüfen, ob deine Nachricht angekommen ist. Schau in Exponential nach, bevor du noch einmal fragst.",
            ),
            Trouble::AssistantAway => both(
                "Your Assistant's computer isn't answering. Your message waits in Exponential.",
                "Der Computer deines Assistants antwortet nicht. Deine Nachricht wartet in Exponential.",
            ),
            Trouble::StillWorking => both(
                "Your Assistant is still working on it. You'll find the answer in Exponential.",
                "Dein Assistant arbeitet noch daran. Die Antwort findest du in Exponential.",
            ),
            Trouble::NoWords => both(
                "Your Assistant finished without an answer. Have a look in Exponential.",
                "Dein Assistant ist fertig, hat aber nichts geantwortet. Sieh in Exponential nach.",
            ),
            Trouble::AssistantAsks => both(
                "Your Assistant needs your decision. Answer it in Exponential.",
                "Dein Assistant braucht deine Entscheidung. Antworte in Exponential.",
            ),
            Trouble::Unreachable if german => "Der Agent ist nicht erreichbar.".into(),
            Trouble::Unreachable => "Couldn't reach the agent.".into(),
        }
    }
}

/// When `resets_at` (unix ms) is, seen from `now`: "20:00" today, "Thursday,
/// 20:00" within a week, else with the date. `None` = unknown or over.
pub(crate) fn until<Tz: TimeZone>(resets_at: Option<i64>, now: &DateTime<Tz>, german: bool) -> Option<String> {
    let at = DateTime::from_timestamp_millis(resets_at?)?.with_timezone(&now.timezone());
    if at <= *now {
        return None;
    }
    let time = at.naive_local().format("%H:%M").to_string();
    let days = (at.date_naive() - now.date_naive()).num_days();
    let day = match at.weekday() {
        Weekday::Mon => ["Monday", "Montag"],
        Weekday::Tue => ["Tuesday", "Dienstag"],
        Weekday::Wed => ["Wednesday", "Mittwoch"],
        Weekday::Thu => ["Thursday", "Donnerstag"],
        Weekday::Fri => ["Friday", "Freitag"],
        Weekday::Sat => ["Saturday", "Samstag"],
        Weekday::Sun => ["Sunday", "Sonntag"],
    }[usize::from(german)];
    let time = if german { format!("{time} Uhr") } else { time };
    Some(match days {
        0 => time,
        1..=6 => format!("{day}, {time}"),
        _ if german => format!("{}.{}., {time}", at.day(), at.month()),
        _ => format!("{}, {time}", at.naive_local().format("%B %-d")),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::FixedOffset;

    #[test]
    fn plain_words_with_the_reset_time() {
        let now = FixedOffset::east_opt(3600)
            .unwrap()
            .with_ymd_and_hms(2026, 12, 15, 16, 40, 0)
            .unwrap();
        let quota = |h: i64| Trouble::OutOfQuota {
            agent: "Claude",
            resets_at: Some(now.timestamp_millis() + h * 3_600_000 + 20 * 60_000),
        };
        let say = |t: Trouble, lang| t.say_at(lang, &now);
        assert_eq!(say(quota(3), Lang::En), "Claude is out of quota until 20:00.");
        assert_eq!(
            say(quota(3), Lang::De),
            "Das Kontingent von Claude ist bis 20:00 Uhr aufgebraucht."
        );
        assert_eq!(
            say(quota(51), Lang::En),
            "Claude is out of quota until Thursday, 20:00."
        );
        assert_eq!(
            say(quota(240), Lang::En),
            "Claude is out of quota until December 25, 17:00."
        );
        // A reset that is over, or none named: no time.
        assert_eq!(say(quota(-5), Lang::En), "Claude is out of quota.");
        assert_eq!(
            say(Trouble::SignedOut { agent: "Codex" }, Lang::En),
            "Codex is signed out on your computer."
        );
        assert_eq!(say(Trouble::Unreachable, Lang::En), "Couldn't reach the agent.");
    }
}
