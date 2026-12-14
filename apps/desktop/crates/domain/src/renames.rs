//! #EXP-2767 + FEED-390 (fixtures/renames.json): renaming a team's URL slug
//! and a board's slug and prefix; the old ones stay aliases. The pure rules,
//! replayed ×4 (TS reference packages/domain-contract/src/renames.ts).

use std::sync::LazyLock;

use serde::Deserialize;
use unicode_normalization::UnicodeNormalization;

const RENAMES_JSON: &str = include_str!("../../../../../packages/domain-contract/fixtures/renames.json");

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RenamesCopy {
    pub slug_label: String,
    pub prefix_label: String,
    pub slug_invalid: String,
    pub slug_taken: String,
    pub prefix_invalid: String,
    pub prefix_taken: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Fixture {
    copy: RenamesCopy,
    slug_max: usize,
    reserved_slugs: Vec<String>,
}

static FIXTURE: LazyLock<Fixture> = LazyLock::new(|| serde_json::from_str(RENAMES_JSON).expect("renames.json"));

/// The copy (labels, inline errors), byte-identical ×4.
pub fn copy() -> &'static RenamesCopy {
    &FIXTURE.copy
}

/// The longest slug.
pub fn slug_max() -> usize {
    FIXTURE.slug_max
}

/// The slug a name suggests (`suggestCases`); empty when it has none.
pub fn slug_suggestion(name: &str) -> String {
    let lower: String = name.to_lowercase().nfkd().filter(|c| !('\u{300}'..='\u{36f}').contains(c)).collect();
    let mut out = String::new();
    let mut dash = false;
    for c in lower.chars() {
        if c.is_ascii_lowercase() || c.is_ascii_digit() {
            if dash && !out.is_empty() {
                out.push('-');
            }
            dash = false;
            out.push(c);
        } else {
            dash = true;
        }
    }
    let cut: String = out.chars().take(FIXTURE.slug_max).collect();
    cut.trim_end_matches('-').to_string()
}

/// The URL row's draft (`draftCases`): a hand-edited slug stays; a name
/// typed that differs from the saved one suggests its slug (empty = the
/// saved slug); else the saved slug.
pub fn slug_draft(saved_name: &str, saved_slug: &str, name: &str, slug: &str, edited: bool) -> String {
    if edited {
        return slug.to_string();
    }
    if name.trim() == saved_name.trim() {
        return saved_slug.to_string();
    }
    let suggested = slug_suggestion(name);
    if suggested.is_empty() { saved_slug.to_string() } else { suggested }
}

/// A slug teams and boards may take (`slugCases`).
pub fn valid_slug(slug: &str) -> bool {
    !slug.is_empty()
        && slug.len() <= FIXTURE.slug_max
        && slug.split('-').all(|run| !run.is_empty() && run.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit()))
        && !FIXTURE.reserved_slugs.iter().any(|reserved| reserved == slug)
}

/// The stored form of a typed prefix, `None` = invalid (`prefixCases`).
pub fn normalize_prefix(input: &str) -> Option<String> {
    let prefix = input.trim().to_uppercase();
    let mut chars = prefix.chars();
    let first = chars.next()?;
    (first.is_ascii_uppercase() && prefix.len() <= 4 && chars.all(|c| c.is_ascii_uppercase() || c.is_ascii_digit())).then_some(prefix)
}

/// The board a link's slug names: the one holding it now, else the first
/// that held it before (`boardSlugCases`). `boards` = `(id, slug, previous)`.
pub fn board_for_slug<'a>(slug: &str, boards: &[(&'a str, &str, &[String])]) -> Option<&'a str> {
    boards
        .iter()
        .find(|(_, current, _)| *current == slug)
        .or_else(|| boards.iter().find(|(_, _, previous)| previous.iter().any(|old| old == slug)))
        .map(|(id, _, _)| *id)
}

/// An identifier as the boards of ONE team read it today (`identifierCases`):
/// `boards` = `(prefix, previous prefixes)`. Always UPPERCASED.
pub fn current_identifier(identifier: &str, boards: &[(&str, &[String])]) -> String {
    let upper = identifier.to_uppercase();
    let Some((prefix, number)) = upper.split_once('-') else { return upper };
    let mut head = prefix.chars();
    let prefix_ok = head.next().is_some_and(|c| c.is_ascii_uppercase()) && head.all(|c| c.is_ascii_uppercase() || c.is_ascii_digit());
    if !prefix_ok || number.is_empty() || !number.chars().all(|c| c.is_ascii_digit()) {
        return upper;
    }
    if boards.iter().any(|(current, _)| *current == prefix) {
        return upper;
    }
    match boards.iter().find(|(_, previous)| previous.iter().any(|old| old == prefix)) {
        Some((current, _)) => format!("{current}-{number}"),
        None => upper,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    fn fixture() -> Value {
        serde_json::from_str(RENAMES_JSON).unwrap()
    }

    fn strings(value: &Value) -> Vec<String> {
        value.as_array().map(|list| list.iter().map(|v| v.as_str().unwrap().to_string()).collect()).unwrap_or_default()
    }

    #[test]
    fn replays_every_case_list() {
        let f = fixture();
        for c in f["suggestCases"].as_array().unwrap() {
            assert_eq!(slug_suggestion(c["input"].as_str().unwrap()), c["slug"].as_str().unwrap(), "suggest: {}", c["name"]);
        }
        for c in f["draftCases"].as_array().unwrap() {
            let i = &c["input"];
            let got = slug_draft(
                i["savedName"].as_str().unwrap(),
                i["savedSlug"].as_str().unwrap(),
                i["name"].as_str().unwrap(),
                i["slug"].as_str().unwrap(),
                i["edited"].as_bool().unwrap(),
            );
            assert_eq!(got, c["draft"].as_str().unwrap(), "draft: {}", c["name"]);
        }
        for c in f["slugCases"].as_array().unwrap() {
            assert_eq!(valid_slug(c["input"].as_str().unwrap()), c["valid"].as_bool().unwrap(), "slug: {}", c["name"]);
        }
        for c in f["prefixCases"].as_array().unwrap() {
            assert_eq!(normalize_prefix(c["input"].as_str().unwrap()).as_deref(), c["prefix"].as_str(), "prefix: {}", c["name"]);
        }
        for c in f["boardSlugCases"].as_array().unwrap() {
            let rows: Vec<(String, String, Vec<String>)> = c["boards"]
                .as_array()
                .unwrap()
                .iter()
                .map(|b| (b["id"].as_str().unwrap().to_string(), b["slug"].as_str().unwrap().to_string(), strings(&b["previousSlugs"])))
                .collect();
            let boards: Vec<(&str, &str, &[String])> = rows.iter().map(|(id, slug, prev)| (id.as_str(), slug.as_str(), prev.as_slice())).collect();
            assert_eq!(board_for_slug(c["slug"].as_str().unwrap(), &boards), c["board"].as_str(), "board slug: {}", c["name"]);
        }
        for c in f["identifierCases"].as_array().unwrap() {
            let rows: Vec<(String, Vec<String>)> = c["boards"]
                .as_array()
                .unwrap()
                .iter()
                .map(|b| (b["prefix"].as_str().unwrap().to_string(), strings(&b["previousPrefixes"])))
                .collect();
            let boards: Vec<(&str, &[String])> = rows.iter().map(|(prefix, prev)| (prefix.as_str(), prev.as_slice())).collect();
            assert_eq!(current_identifier(c["identifier"].as_str().unwrap(), &boards), c["current"].as_str().unwrap(), "identifier: {}", c["name"]);
        }
    }
}
