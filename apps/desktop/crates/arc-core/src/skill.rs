//! How an agent uses the ARC (#ARC-66): one text for every agent. The bridge
//! serves it as an MCP skill and puts it in the ChatGPT plugin; arcd adds
//! [`DRAWING`] to its agent's instructions. arc-display's tests draw every
//! example in it.

/// The skill's name.
pub const NAME: &str = "arc";
/// `SKILL.md`: when to speak, show and ask, with the bridge's tool names.
pub const SKILL: &str = include_str!("../skill/SKILL.md");
/// `references/drawing.md`: the screen, the components and the examples. It
/// names no tool.
pub const DRAWING: &str = include_str!("../skill/references/drawing.md");

/// The skill's files by their path in its folder.
pub const FILES: [(&str, &str); 2] = [("SKILL.md", SKILL), ("references/drawing.md", DRAWING)];

/// A field of `SKILL.md`'s front matter.
pub fn front_matter(field: &str) -> Option<&'static str> {
    SKILL
        .strip_prefix("---\n")?
        .split("\n---\n")
        .next()?
        .lines()
        .find_map(|l| l.strip_prefix(field)?.strip_prefix(": "))
}

/// The example surfaces in [`DRAWING`], as JSON.
pub fn examples() -> impl Iterator<Item = &'static str> {
    DRAWING
        .split("```json\n")
        .skip(1)
        .filter_map(|s| s.split("\n```").next())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_skill_is_whole() {
        assert_eq!(front_matter("name"), Some(NAME));
        // The Agent Skills limit.
        assert!((1..=1024).contains(&front_matter("description").unwrap().len()));
        assert!(SKILL.contains("(references/drawing.md)"));
        assert!(examples().count() >= 5);
    }
}
