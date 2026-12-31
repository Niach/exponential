//! #ARC-66: the ARC skill for a turn spoken on an ARC. arcd sends the
//! person's words into their Assistant chat with `via: "arc"`
//! (`messages.via`); the device that runs the session hands the agent this
//! text with that one input ([`with_arc_skill`]), never shown in the chat.
//!
//! The text is the arc repo's skill (`crates/arc-core/skill`, copied into
//! `arc-core/skill`), with the bridge's tools swapped for Exponential's: the
//! answer is the turn's text, a screen is an `exponential_show` surface.

/// `messages.via` of a message spoken on an ARC.
pub const VIA_ARC: &str = "arc";

/// `SKILL.md` with Exponential's tools (`arc-core/skill/exponential`).
const SKILL: &str = include_str!("../../arc-core/skill/exponential/SKILL.md");
/// The arc repo's drawing guide, as it is.
const DRAWING: &str = include_str!("../../arc-core/skill/references/drawing.md");

/// The drawing guide's lines that name the bridge's tool, and what they say
/// here.
const DRAWING_SWAPS: [(&str, &str); 3] = [
    (
        "6. If the tool answers that it doesn't fit or that an icon doesn't exist, nothing was shown: fix it and send it again.",
        "6. If it doesn't fit or an icon doesn't exist, the ARC shows nothing and only speaks your text.",
    ),
    (
        "For a plain yes or no, ask with the ask tool instead.",
        "For a plain yes or no, ask with `exponential_show` `ask` instead.",
    ),
    // A chat's screen names no files of the computer that draws it.
    (
        "- With the `show` tool of the `arc` MCP server, `src` can also be the full path of such a file on this computer.\n",
        "",
    ),
];

/// What leads the skill in the agent's input.
const LEAD: &str = "[arc] The user spoke this on their ARC. Answer it as this skill says:";

/// The skill as the agent reads it: `SKILL.md` without its front matter,
/// then the drawing guide.
pub fn skill() -> String {
    let body = SKILL
        .strip_prefix("---\n")
        .and_then(|s| s.split_once("\n---\n"))
        .map_or(SKILL, |(_, body)| body)
        .trim();
    let drawing = DRAWING_SWAPS
        .iter()
        .fold(DRAWING.to_string(), |text, (from, to)| text.replace(from, to));
    format!("{body}\n\n{}", drawing.trim())
}

/// `body` as the agent reads it: a message spoken on an ARC gets the skill
/// after a blank line; any other stays as it is.
pub fn with_arc_skill(body: &str, via: Option<&str>) -> String {
    if via != Some(VIA_ARC) {
        return body.to_string();
    }
    format!("{}\n\n{LEAD}\n\n{}", body.trim_end(), skill())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_spoken_message_carries_the_skill() {
        let text = with_arc_skill("What's next?", Some("arc"));
        assert!(text.starts_with("What's next?\n\n[arc] "), "{text}");
        assert!(text.contains("# Talking over the ARC") && text.contains("# Drawing on the ARC"));
        assert!(text.contains("exponential_show"));
        assert!(!text.contains("name: arc"), "no front matter");
    }

    #[test]
    fn any_other_message_is_unchanged() {
        assert_eq!(with_arc_skill("What's next?", None), "What's next?");
        assert_eq!(with_arc_skill("What's next?", Some("phone")), "What's next?");
    }

    /// The copy follows the arc repo's: every line it swaps is still there,
    /// and no bridge tool is left.
    #[test]
    fn no_bridge_tool_is_named() {
        for (from, _) in DRAWING_SWAPS {
            assert!(DRAWING.contains(from), "the drawing guide changed: {from}");
        }
        let text = skill();
        assert!(text.contains("**Pictures.**") && !text.contains("path of such a file"));
        for tool in ["arc.reply", "arc.ask_user", "arc.notify", "arc.show", "turnId", "askId", "inReplyTo"] {
            assert!(!text.contains(tool), "{tool}");
        }
        // Every section of the arc repo's skill is here.
        let original = include_str!("../../arc-core/skill/SKILL.md");
        for heading in original.lines().filter(|l| l.starts_with('#')) {
            assert!(SKILL.contains(heading), "{heading}");
        }
    }
}
