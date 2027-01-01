//! #EXP-2549 (Danny 2026-12-07, draft v2): SETTINGS IS ONE DIALOG ×4. The
//! spec is `fixtures/settings-nav.json` `dialog` (its `$comment`); the tables
//! are generated (`settings_dialog_tables`), the rules here mirror the TS
//! reference `packages/domain-contract/src/settings-dialog.ts` and replay
//! `dialogCases`, `linkCases`, `searchCases` and `headCases`.

use unicode_normalization::char::is_combining_mark;
use unicode_normalization::UnicodeNormalization;

pub use crate::settings_dialog_tables as tables;
use crate::settings_dialog_tables::{IndexRow, Page, GROUPS, INDEX, PAGES, PHONE_GROUPS};

/// The viewer the nav is drawn for.
#[derive(Clone, Debug, Default)]
pub struct Viewer<'a> {
    /// `web` | `web-mobile` | `desktop` | `ios` | `android`.
    pub platform: &'a str,
    pub is_owner: bool,
    pub is_cloud: bool,
    /// THIS device (id, name), desktop only.
    pub device: Option<(&'a str, &'a str)>,
    /// The viewer's own devices (id, name), in the devices list's order.
    pub devices: Vec<(&'a str, &'a str)>,
    /// The viewer's teams (slugs).
    pub teams: Vec<&'a str>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Group {
    pub id: &'static str,
    /// The caption (`{device}` filled); None = no caption.
    pub label: Option<String>,
    /// Page ids; a remote device = `device:<id>`.
    pub items: Vec<String>,
}

pub fn is_phone(platform: &str) -> bool {
    matches!(platform, "ios" | "android" | "web-mobile")
}

pub fn page(id: &str) -> Option<&'static Page> {
    PAGES.iter().find(|page| page.id == id)
}

pub fn device_page_id(device_id: &str) -> String {
    format!("device:{device_id}")
}

/// The device id of a `device:<id>` page.
pub fn device_page_device(page: &str) -> Option<&str> {
    page.strip_prefix("device:")
}

/// `visible` + `platforms` for a viewer.
pub fn page_visible(id: &str, platform: &str, is_owner: bool, is_cloud: bool) -> bool {
    let Some(page) = page(id) else { return false };
    if page.platforms.is_some_and(|platforms| !platforms.contains(&platform)) {
        return false;
    }
    match page.visible {
        "all" => true,
        "owner" => is_owner,
        "ownerCloud" => is_owner && is_cloud,
        _ => false,
    }
}

/// THE nav: the groups a viewer sees, in order (an empty group is dropped).
pub fn groups(viewer: &Viewer<'_>) -> Vec<Group> {
    let phone = is_phone(viewer.platform);
    let specs = if phone { PHONE_GROUPS } else { GROUPS };
    let mut out = Vec::new();
    for spec in specs {
        if spec.platforms.is_some_and(|platforms| !platforms.contains(&viewer.platform)) {
            continue;
        }
        if spec.id == "team" && viewer.teams.is_empty() {
            continue;
        }
        let mut items = Vec::new();
        for &item in spec.items {
            if item == "@devices" {
                for &(id, _) in &viewer.devices {
                    if viewer.device.map(|(this, _)| this) != Some(id) {
                        items.push(device_page_id(id));
                    }
                }
                continue;
            }
            if phone && viewer.platform != "web-mobile" && tables::PHONE_WEB_ONLY.contains(&item) {
                continue;
            }
            if page_visible(item, viewer.platform, viewer.is_owner, viewer.is_cloud) {
                items.push(item.to_string());
            }
        }
        if items.is_empty() {
            continue;
        }
        let label = spec.label.map(|label| match viewer.device {
            Some((_, name)) => label.replace("{device}", name),
            None => label.to_string(),
        });
        out.push(Group { id: spec.id, label, items });
    }
    out
}

/// A page's head (`headCases`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Head {
    pub title: String,
    /// The muted line (personal pages and About), else empty.
    pub description: String,
    /// The team or device the page changes; None = none, or not synced yet.
    pub scope: Option<String>,
    /// The scope's icon concept; a remote device's page: the device's.
    pub icon: Option<&'static str>,
    /// The whole head as one line.
    pub heading: String,
}

/// `text` in at most `max` characters, a longer one clipped with `…`.
pub fn clip_text(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_string();
    }
    let kept: String = text.chars().take(max - 1).collect();
    format!("{}…", kept.trim_end())
}

/// A page's head: whose setting it is, then its label.
pub fn page_head(id: &str, team: Option<&str>, device: Option<&str>, device_name: Option<&str>) -> Head {
    use tables::head as spec;
    if device_page_device(id).is_some() {
        let name = device_name.unwrap_or_default().to_string();
        return Head { title: name.clone(), icon: Some(spec::DEVICE_ICON), heading: name, ..Head::default() };
    }
    let Some(page) = page(id) else { return Head::default() };
    let title = page.label.to_string();
    let scope = match page.scope {
        Some("team") => team.map(|name| (name, spec::TEAM_ICON)),
        Some("device") => device.map(|name| (name, spec::DEVICE_ICON)),
        _ => None,
    };
    match scope.filter(|(name, _)| !name.is_empty()) {
        Some((name, icon)) => Head {
            heading: format!("{} {} {title}", clip_text(name, spec::SCOPE_MAX), spec::SEPARATOR),
            title,
            description: String::new(),
            scope: Some(name.to_string()),
            icon: Some(icon),
        },
        None => Head { heading: title.clone(), title, description: page.description.to_string(), ..Head::default() },
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Target {
    /// None = the phones' list.
    pub page: Option<String>,
    /// The team slug in the switcher.
    pub team: Option<String>,
    /// A page's own sub-page.
    pub sub: Option<String>,
}

const PERSONAL: &[&str] = &["account", "assistant", "notifications", "security", "about"];

fn group_items(id: &str) -> &'static [&'static str] {
    GROUPS.iter().find(|group| group.id == id).map(|group| group.items).unwrap_or(&[])
}

fn first_visible(items: &[&str], platform: &str, is_owner: bool, is_cloud: bool) -> Option<String> {
    items.iter().find(|id| page_visible(id, platform, is_owner, is_cloud)).map(|id| id.to_string())
}

fn alias<'a>(table: &'a [(&'a str, &'a str)], id: &'a str) -> &'a str {
    table.iter().find(|(from, _)| *from == id).map(|(_, to)| *to).unwrap_or(id)
}

fn decode(segment: &str) -> String {
    let bytes = segment.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Ok(byte) = u8::from_str_radix(&segment[i + 1..i + 3], 16) {
                out.push(byte);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8(out).unwrap_or_else(|_| segment.to_string())
}

/// DEEP LINKS (`linkCases`): a settings URL → the page the dialog opens on.
/// None = not a settings link.
pub fn link_target(
    path: &str,
    platform: &str,
    is_owner: bool,
    is_cloud: bool,
    current_team: Option<&str>,
    this_device: Option<&str>,
) -> Option<Target> {
    let phone = is_phone(platform);
    let clean = path.trim();
    let clean = clean.split(['?', '#']).next().unwrap_or_default().trim_end_matches('/');
    if let Some(rest) = clean.strip_prefix("/devices/") {
        if let Some(id) = rest.strip_suffix("/settings").filter(|id| !id.is_empty() && !id.contains('/')) {
            let id = decode(id);
            let own = platform == "desktop" && this_device == Some(id.as_str());
            return Some(Target {
                page: Some(if own { "device".to_string() } else { device_page_id(&id) }),
                team: current_team.map(str::to_string),
                sub: None,
            });
        }
        return None;
    }
    let (team, rest, team_index) = if clean == "~/settings" || clean.starts_with("~/settings/") {
        (current_team.map(str::to_string), &clean["~/settings".len()..], false)
    } else if clean == "/settings" || clean.starts_with("/settings/") {
        (current_team.map(str::to_string), &clean["/settings".len()..], false)
    } else if let Some(after) = clean.strip_prefix("/t/") {
        let (slug, tail) = after.split_once('/')?;
        let rest = if tail == "settings" {
            ""
        } else {
            tail.strip_prefix("settings/")?
        };
        (Some(decode(slug)), rest, true)
    } else {
        return None;
    };
    let segments: Vec<&str> = rest.split('/').filter(|s| !s.is_empty()).collect();
    if segments.is_empty() {
        if phone {
            return Some(Target { page: None, team, sub: None });
        }
        let page = if team_index {
            first_visible(group_items("team"), platform, is_owner, is_cloud)
        } else {
            Some("account".to_string())
        };
        return Some(Target { page, team, sub: None });
    }
    let mut id = alias(tables::ALIASES, segments[0]).to_string();
    if phone {
        id = alias(tables::PHONE_ALIASES, &id).to_string();
    }
    let mut sub = (segments.len() > 1).then(|| segments[1..].join("/"));
    if !page_visible(&id, platform, is_owner, is_cloud) {
        let personal = PERSONAL.contains(&id.as_str()) || group_items("this-device").contains(&id.as_str());
        let items = group_items(if personal { "personal" } else { "team" });
        id = first_visible(items, platform, is_owner, is_cloud).unwrap_or_else(|| "account".to_string());
        sub = None;
    }
    Some(Target { page: Some(id), team, sub })
}

/// Case- and diacritic-folded, as the search compares.
pub fn fold(text: &str) -> String {
    text.nfkd().filter(|c| !is_combining_mark(*c)).collect::<String>().to_lowercase()
}

/// The query's words (empty = no search).
pub fn search_words(query: &str) -> Vec<String> {
    fold(query).split_whitespace().map(str::to_string).collect()
}

/// Whether ONE row matches: every word in its label, description or page label.
pub fn row_matches(words: &[String], label: &str, description: Option<&str>, page_label: &str) -> bool {
    if words.is_empty() {
        return false;
    }
    let haystack = fold(&format!("{label} {} {page_label}", description.unwrap_or_default()));
    words.iter().all(|word| haystack.contains(word.as_str()))
}

pub fn index(page: &str) -> &'static [IndexRow] {
    INDEX.iter().find(|(id, _)| *id == page).map(|(_, rows)| *rows).unwrap_or(&[])
}

/// THE results over the index (`searchCases`): pages with matching rows, in
/// nav order (remote devices excluded), each with its rows in page order.
pub fn search(query: &str, viewer: &Viewer<'_>) -> Vec<(String, Vec<&'static IndexRow>)> {
    let words = search_words(query);
    if words.is_empty() {
        return Vec::new();
    }
    let mut out = Vec::new();
    for group in groups(viewer) {
        for page_id in group.items {
            if device_page_device(&page_id).is_some() {
                continue;
            }
            let label = page(&page_id).map(|page| page.label).unwrap_or_default();
            let rows: Vec<&'static IndexRow> =
                index(&page_id).iter().filter(|row| row_matches(&words, row.label, row.description, label)).collect();
            if !rows.is_empty() {
                out.push((page_id, rows));
            }
        }
    }
    out
}

/// The results head: (`Results for “q”`, `4 settings on 2 pages`).
pub fn search_head(query: &str, rows: usize, pages: usize) -> (String, String) {
    use tables::search::*;
    let caption = CAPTION
        .replace("{rows}", &rows.to_string())
        .replace("{rowsWord}", if rows == 1 { ROWS_ONE } else { ROWS_OTHER })
        .replace("{pages}", &pages.to_string())
        .replace("{pagesWord}", if pages == 1 { PAGES_ONE } else { PAGES_OTHER });
    (TITLE.replace("{query}", query.trim()), caption)
}

/// One band of the results pane (`searchCases[].view.sections`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchSection {
    pub page: String,
    /// The band's caption: the page's label.
    pub title: String,
    /// The band's action (`search.open`): opens the page, clears the search.
    pub action: &'static str,
    /// The band's node id (`testIds.resultGroup`-<page>).
    pub id: String,
    /// `page` = the PAGE ITSELF in filter mode (its matching rows, live
    /// controls and all), never index rows.
    pub render: &'static str,
}

/// THE results pane (`searchCases[].view`); `None` = no search.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchView {
    pub title: String,
    /// The muted count line (empty when nothing matches).
    pub caption: String,
    pub sections: Vec<SearchSection>,
    /// The EmptyState title when nothing matches.
    pub empty: Option<String>,
}

/// THE results pane: head, then one band per page with matches (nav order)
/// holding the page in filter mode. Counts are the index's; the renderer
/// re-counts what its filtered pages really show.
pub fn search_view(query: &str, viewer: &Viewer<'_>) -> Option<SearchView> {
    if search_words(query).is_empty() {
        return None;
    }
    let groups = search(query, viewer);
    let rows: usize = groups.iter().map(|(_, rows)| rows.len()).sum();
    let (title, caption) = search_head(query, rows, groups.len());
    let none = groups.is_empty();
    Some(SearchView {
        title,
        caption: if none { String::new() } else { caption },
        sections: groups
            .into_iter()
            .map(|(page_id, _)| SearchSection {
                title: page(&page_id).map(|p| p.label.to_string()).unwrap_or_else(|| page_id.clone()),
                action: tables::search::OPEN,
                id: format!(
                    "{}-{}",
                    tables::test_ids::RESULT_GROUP,
                    page_id.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '_' }).collect::<String>()
                ),
                render: tables::search::RENDER,
                page: page_id,
            })
            .collect(),
        empty: none.then(|| tables::search::EMPTY.replace("{query}", query.trim())),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    fn fixture() -> Value {
        let all: Value = serde_json::from_str(include_str!("../../../../../packages/domain-contract/fixtures/settings-nav.json"))
            .expect("settings-nav.json parses");
        all["dialog"].clone()
    }

    fn s(value: &Value) -> Option<&str> {
        value.as_str()
    }

    fn viewer(case: &Value) -> Viewer<'_> {
        Viewer {
            platform: case["platform"].as_str().unwrap(),
            is_owner: case["role"] == "owner",
            is_cloud: case["cloud"].as_bool().unwrap_or(false),
            device: case["device"].as_object().map(|d| (d["id"].as_str().unwrap(), d["name"].as_str().unwrap())),
            devices: case["devices"]
                .as_array()
                .map(|all| all.iter().map(|d| (d["id"].as_str().unwrap(), d["name"].as_str().unwrap())).collect())
                .unwrap_or_default(),
            teams: case["teams"].as_array().map(|all| all.iter().filter_map(Value::as_str).collect()).unwrap_or_default(),
        }
    }

    #[test]
    fn settings_dialog_replays_dialog_cases() {
        let fixture = fixture();
        for case in fixture["dialogCases"].as_array().unwrap() {
            let got: Vec<Value> = groups(&viewer(case))
                .into_iter()
                .map(|g| serde_json::json!({ "id": g.id, "label": g.label, "items": g.items }))
                .collect();
            assert_eq!(Value::Array(got), case["expected"], "{}", case["name"]);
        }
    }

    #[test]
    fn settings_dialog_replays_link_cases() {
        let fixture = fixture();
        for case in fixture["linkCases"].as_array().unwrap() {
            let got = link_target(
                case["path"].as_str().unwrap(),
                case["platform"].as_str().unwrap(),
                case["role"] == "owner",
                case["cloud"].as_bool().unwrap_or(false),
                s(&case["currentTeam"]),
                s(&case["thisDevice"]),
            )
            .map(|t| serde_json::json!({ "page": t.page, "team": t.team, "sub": t.sub }))
            .unwrap_or(Value::Null);
            assert_eq!(got, case["expected"], "{}", case["name"]);
        }
    }

    #[test]
    fn settings_dialog_replays_search_cases() {
        let fixture = fixture();
        for case in fixture["searchCases"].as_array().unwrap() {
            let got: Vec<Value> = search(case["query"].as_str().unwrap(), &viewer(case))
                .into_iter()
                .map(|(page, rows)| serde_json::json!({ "page": page, "rows": rows.iter().map(|r| r.label).collect::<Vec<_>>() }))
                .collect();
            assert_eq!(Value::Array(got), case["expected"], "{}", case["name"]);
            let view = search_view(case["query"].as_str().unwrap(), &viewer(case)).map(|view| {
                serde_json::json!({
                    "title": view.title,
                    "caption": view.caption,
                    "sections": view.sections.iter().map(|s| serde_json::json!({
                        "page": s.page, "title": s.title, "action": s.action, "id": s.id, "render": s.render,
                    })).collect::<Vec<_>>(),
                    "empty": view.empty,
                })
            });
            assert_eq!(view.unwrap_or(Value::Null), case["view"], "view: {}", case["name"]);
        }
    }

    #[test]
    fn settings_dialog_replays_head_cases() {
        let fixture = fixture();
        for case in fixture["headCases"].as_array().unwrap() {
            let head =
                page_head(case["page"].as_str().unwrap(), s(&case["team"]), s(&case["device"]), s(&case["deviceName"]));
            let got = serde_json::json!({ "title": head.title, "description": head.description, "scope": head.scope, "icon": head.icon, "heading": head.heading });
            assert_eq!(got, case["expected"], "{}", case["name"]);
        }
        assert_eq!(search_head(" digest ", 3, 2), ("Results for “digest”".to_string(), "3 settings on 2 pages".to_string()));
        assert_eq!(search_head("x", 1, 1).1, "1 setting on 1 page");
    }
}
