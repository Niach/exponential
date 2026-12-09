//! #EXP-1629: the agent pages' document pieces, shared by Settings → New
//! agent ([`super::new_agent`]) and one agent's page: the identity row
//! (genUI IconPicker / ColorPicker + the bare name), the row Selects
//! (Device, Account) with option glyphs and descriptions and the
//! Instructions field (the trigger rows = [`super::agent_triggers`]). Each piece draws today's gpui row at 0 px
//! (`settings_bench`).

use gpui::App;
use gpui_component::ActiveTheme as _;
use serde_json::{json, Value};

use domain::agent_settings::AGENT_SETTINGS;

use super::agent_detail::field_label;
use super::doc::{and, faded, hex, not, path, Ink, SM, VALUE_ALPHA, XS};

/// The colours the agent documents need beyond [`Ink`].
pub(super) struct Chrome {
    pub(super) radius: f32,
    pub(super) danger_bg: String,
    pub(super) danger_fg: String,
    pub(super) danger_hover: String,
    pub(super) danger_text: String,
    pub(super) list_hover: String,
    /// The Assistant's mark disc (`muted`).
    pub(super) disc: String,
    /// `feedback::skeleton_fill`.
    pub(super) skeleton: String,
    /// The primary `Button`: fill, hover and ink.
    pub(super) primary: String,
    pub(super) primary_hover: String,
    pub(super) primary_fg: String,
}

impl Chrome {
    pub(super) fn of(cx: &App) -> Self {
        let theme = cx.theme();
        Self {
            radius: f32::from(theme.radius),
            danger_bg: hex(theme.button_danger),
            danger_fg: hex(theme.button_danger_foreground),
            danger_hover: hex(theme.button_danger_hover),
            danger_text: hex(theme.danger),
            list_hover: hex(theme.list_hover),
            disc: hex(theme.muted),
            skeleton: hex(theme.muted_foreground.opacity(0.18)),
            primary: hex(theme.primary),
            primary_hover: hex(theme.primary_hover),
            primary_fg: hex(theme.primary_foreground),
        }
    }
}

#[cfg(test)]
impl Chrome {
    /// Plain colours for the document checks.
    pub(super) fn test() -> Self {
        let c = || "#808080".to_string();
        Self { radius: 6., danger_bg: c(), danger_fg: c(), danger_hover: c(), danger_text: c(), list_hover: c(), disc: c(), skeleton: c(), primary: c(), primary_hover: c(), primary_fg: c() }
    }
}

/// A login's brand mark as a genUI icon (#EXP-1764).
pub(super) fn agent_mark_icon(agent: coding::CodingAgent) -> &'static str {
    match agent {
        coding::CodingAgent::Claude => "brand-claude",
        coding::CodingAgent::Codex => "brand-codex",
    }
}

/// A row Select (`glass_picker_row` + the IDE's Picker): genUI's `Select`
/// with the `row` trigger over `/pane/<base>/{value,options}`.
pub(super) fn select_row(id: &str, label: &str, base: &str, action: &str, extra: Value) -> Value {
    let mut props = json!({"triggerVariant": "row", "label": label, "name": id, "value": path(&format!("/pane/{base}/value")), "options": path(&format!("/pane/{base}/options"))});
    for (k, v) in extra.as_object().expect("the extra props") {
        props[k] = v.clone();
    }
    json!({"id": id, "component": "Select", "props": props, "on": {"change": {"event": {"name": action}}}})
}

/// A picker row whose value can't be picked here: the label, then the
/// value (no chevron) — `muted`, else 70% foreground.
pub(super) fn value_row(ink: &Ink, id: &str, visible: Value, label: &str, value: Value, muted: Value) -> Value {
    let column = json!({"id": format!("{id}_text"), "component": "Box", "style": {"display": "flex", "flexDirection": "column", "flexShrink": 0}, "children": [ink.text(&format!("{id}_label"), json!(label), SM, &ink.foreground)]});
    let mut plain = faded(ink.text(&format!("{id}_value"), value.clone(), SM, &ink.value), VALUE_ALPHA);
    plain["visible"] = not(muted.clone());
    let mut dim = ink.text(&format!("{id}_value_muted"), value, SM, &ink.muted);
    dim["visible"] = muted;
    let control = json!({"id": format!("{id}_control"), "component": "Box", "style": {"display": "flex", "flexDirection": "row", "justifyContent": "flex-end", "flexGrow": 1, "minWidth": 200}, "children": [plain, dim]});
    ink.shell(id, false, visible, vec![column, control])
}

/// The identity row: the icon picker, the colour picker and the name typed
/// straight into the row — the board form's.
pub(super) fn identity(ink: &Ink) -> Value {
    let icon = json!({"id": "icon_picker", "component": "IconPicker", "props": {"value": path("/pane/icon"), "color": path("/pane/color")}, "style": {"flexShrink": 0}, "on": {"change": {"event": {"name": "icon"}}}});
    let color = json!({"id": "color_picker", "component": "ColorPicker", "props": {"value": path("/pane/color")}, "style": {"flexShrink": 0}, "on": {"change": {"event": {"name": "color"}}}});
    let name = json!({"id": "name", "component": "Input", "props": {"variant": "bare", "label": "Name", "name": "name", "placeholder": AGENT_SETTINGS.copy.name_placeholder.clone(), "value": path("/pane/fields/name")}, "style": {"flexGrow": 1, "minWidth": 0}});
    let mut row = ink.shell("identity", false, json!(true), vec![icon, color, name]);
    row["style"]["gap"] = json!(ink.r(0.5));
    row
}

/// The Device row: THE device picker (each machine by its glyph, offline
/// ones say so).
pub(super) fn device_row() -> Value {
    select_row("device", field_label("device"), "device", "device", json!({"placeholder": "Select device…", "popupMinWidth": 170}))
}

/// The Account row (THE account picker: brand mark + email), and the muted
/// "Last used" read when the machine reports no login.
pub(super) fn account_rows(ink: &Ink) -> [Value; 2] {
    let mut pick = select_row("account", field_label("account"), "account", "account", json!({"triggerIcon": true, "popupMinWidth": 170}));
    pick["visible"] = path("/pane/account/has");
    // No login reported (offline, another member's box): the launch spends
    // the machine's last used one, so the row says so, muted.
    [pick, value_row(ink, "account_none", path("/pane/account/none"), field_label("account"), json!(AGENT_SETTINGS.copy.account_last_used.clone()), json!(true))]
}

/// `row` drawn with the hairline the IDE's group rows draw above themselves
/// (`glass_group_rows`), shown with the row.
pub(super) fn divided(ink: &Ink, row: Value) -> Vec<Value> {
    let id = row["id"].as_str().unwrap_or("row").to_string();
    let shown = row.get("visible").cloned().unwrap_or(json!(true));
    vec![ink.divider(&format!("{id}_divider"), shown), row]
}

/// The Instructions field: the chrome-less Textarea (`row`, 4 rows growing
/// to 16) the card's glass group holds.
pub(super) fn instructions_field(visible: Value) -> Value {
    json!({"id": "instructions", "component": "Textarea", "visible": visible,
        "props": {"label": field_label("instructions"), "name": "instructions", "variant": "row", "rows": 4, "autosize": true, "maxRows": 16, "placeholder": AGENT_SETTINGS.copy.instructions_placeholder.clone(), "value": path("/pane/fields/instructions")}})
}

/// The Instructions caption under the card.
pub(super) fn instructions_caption(ink: &Ink) -> Value {
    let mut caption = ink.text("instructions_caption", json!(field_label("instructions")), XS, &ink.muted);
    caption["style"]["paddingHorizontal"] = json!(ink.r(0.25));
    caption
}

/// `action_error::field_error(..).px_1()`: the inline message (INVALID
/// INPUT), shown while `shown`.
pub(super) fn field_error(ink: &Ink, chrome: &Chrome, id: &str, text: Value, shown: Value) -> Value {
    json!({"id": id, "component": "Text", "visible": shown, "props": {"text": text}, "style": {"fontSize": crate::action_error::FIELD_ERROR_PX, "lineHeight": 20, "color": chrome.danger_text, "paddingHorizontal": ink.r(0.25)}})
}

/// #EXP-1847 (agent-settings.json `voice`): EVERY agent's Voice group, rows
/// in the fixture's order: Language (THE single-select Picker row), Voice
/// (the clip: its label, Built-in when none; a press picks a `.wav` and
/// uploads, a set clip trails its Remove), Transcript and Wake phrase (THE
/// input rows, saved on blur / Enter; members read them). The wake phrase's
/// placeholder names the agent (`wake_placeholder`); its error follows the
/// group, inline. #EXP-1859: then a team agent's Wake word switch.
pub(super) fn voice_rows(ink: &Ink, chrome: &Chrome, wake_placeholder: &str) -> Vec<Value> {
    use domain::agent_settings::AGENT_VOICE;
    let copy = &AGENT_VOICE.copy;
    let mut language = select_row("voice_language", &copy.language, "voiceLanguage", "voiceLanguage", json!({"popupMinWidth": 170}));
    language["props"]["disabled"] = path("/pane/member");
    let mut rows = vec![language];
    rows.extend(divided(ink, clip_row(ink, chrome)));
    for (id, label, name, placeholder) in [
        ("voice_transcript", copy.transcript.as_str(), "voiceTranscript", copy.transcript_placeholder.as_str()),
        ("voice_wake_phrase", copy.wake_phrase.as_str(), "voiceWakePhrase", wake_placeholder),
    ] {
        let input = json!({"id": id, "component": "Input", "visible": path("/pane/owner"),
            "props": {"variant": "row", "label": label, "name": name, "placeholder": placeholder, "value": path(&format!("/pane/fields/{name}"))}});
        rows.extend(divided(ink, input));
        let read = value_row(ink, &format!("{id}_read"), path("/pane/member"), label, path(&format!("/pane/voice/{name}/shown")), path(&format!("/pane/voice/{name}/empty")));
        rows.extend(divided(ink, read));
    }
    // #EXP-1859 (`voice.wake`, row `wake-word`): THE Switch row of the
    // Assistant's Wake word (voice_prefs), on a TEAM agent's page only; every
    // member flips it (the member's own setting); its detail while it listens.
    rows.push(ink.divider("voice_wake_word_divider", path("/pane/agentPage")));
    for mut row in super::voice_prefs::switch_rows(ink, "voice_wake_word", &AGENT_VOICE.wake.copy.wake_word, "/pane/voice/wakeWord", "voiceWakeWord") {
        row["visible"] = and(path("/pane/agentPage"), row["visible"].take());
        rows.push(row);
    }
    rows
}

/// The clip row: the label and the clip's label (Built-in when none, in
/// the row's usual value colour);
/// for an editor the row's body is pressable (the file pick), and a set
/// clip trails the Remove glyph (a sibling, never nested in the press).
fn clip_row(ink: &Ink, chrome: &Chrome) -> Value {
    use domain::agent_settings::AGENT_VOICE;
    let copy = &AGENT_VOICE.copy;
    let body = |id: &str, pressable: bool| {
        let column = json!({"id": format!("{id}_text"), "component": "Box", "style": {"display": "flex", "flexDirection": "column", "flexShrink": 0}, "children": [ink.text(&format!("{id}_label"), json!(copy.clip), SM, &ink.foreground)]});
        // The row's usual value colour, Built-in included (the spec tweak, as on iOS).
        let plain = faded(ink.text(&format!("{id}_value"), path("/pane/voice/clip/label"), SM, &ink.value), VALUE_ALPHA);
        // An editor's row opens the file pick: the picker rows' chevron (web,
        // iOS and Android draw it too), then the Remove glyph beside it.
        let mut value = vec![plain];
        if pressable {
            let glyph = ink.r(1.);
            value.push(json!({"id": format!("{id}_chevron"), "component": "Icon", "props": {"name": "ui-chevron-right"}, "style": {"width": glyph, "height": glyph, "color": ink.value, "opacity": VALUE_ALPHA, "flexShrink": 0}}));
        }
        let control = json!({"id": format!("{id}_control"), "component": "Box", "style": {"display": "flex", "flexDirection": "row", "alignItems": "center", "justifyContent": "flex-end", "gap": ink.r(0.25), "flexGrow": 1, "minWidth": 0}, "children": value});
        let mut node = json!({"id": id, "component": "Box", "visible": path(if pressable { "/pane/voice/clip/pick" } else { "/pane/voice/clip/read" }),
            "style": {"display": "flex", "flexDirection": "row", "alignItems": "center", "gap": ink.r(0.75), "flexGrow": 1, "minWidth": 0, "paddingVertical": ink.r(0.75)},
            "children": [column, control]});
        if pressable {
            node["props"] = json!({"pressable": true});
            node["@accessibility"] = json!({"label": copy.clip_upload});
            node["on"] = json!({"press": {"event": {"name": "voiceClip"}}});
            node["style"]["cursor"] = json!("pointer");
        }
        node
    };
    let size = ink.r(SM);
    let remove = json!({"id": "voice_clip_remove", "component": "Box", "visible": path("/pane/voice/clip/removable"), "props": {"pressable": true}, "@accessibility": {"label": copy.clip_remove},
        "on": {"press": {"event": {"name": "voiceClipRemove"}}},
        "style": {"display": "flex", "alignItems": "center", "justifyContent": "center", "flexShrink": 0, "width": 28, "height": 28, "borderRadius": chrome.radius, "cursor": "pointer", ":hover": {"backgroundColor": chrome.list_hover}},
        "children": [{"id": "voice_clip_remove_icon", "component": "Icon", "props": {"name": "ui-delete"}, "style": {"width": size, "height": size, "color": ink.muted, "flexShrink": 0}}]});
    json!({"id": "voice_clip", "component": "Box", "style": {"display": "flex", "flexDirection": "row", "alignItems": "center", "gap": ink.r(0.5), "paddingHorizontal": ink.r(1.)},
        "children": [body("voice_clip_pick", true), body("voice_clip_read", false), remove]})
}

/// #FEED-365 (agent-settings.json `repository`): the Repository row's action
/// and its `None` option's value (never a repository id: those are UUIDs).
pub(super) const REPOSITORY: &str = "repository";
pub(super) const REPOSITORY_NONE: &str = "__none__";

/// #FEED-365: THE Repository row (the board form's `row` Select), bound to
/// `/pane/repository`; an unset or unknown pick reads `None` muted (the
/// placeholder).
pub(super) fn repository_row() -> Value {
    let copy = &domain::agent_settings::AGENT_REPOSITORY.copy;
    select_row("repository", &copy.label, "repository", REPOSITORY, json!({"placeholder": copy.none.clone()}))
}

/// #FEED-365: the Repository row's `{value, options}`: `None` first, then
/// the team's synced repositories by full name (case-insensitive); the value
/// reads `agentRepositoryValue` (empty = the muted `None` placeholder).
pub(super) fn repository_projection(team_id: &str, picked: Option<&str>, cx: &App) -> Value {
    let mut repositories = sync::Store::try_global(cx).map(|store| store.collections().repositories_in_team(team_id, cx)).unwrap_or_default();
    repositories.sort_by(|a, b| a.full_name.to_lowercase().cmp(&b.full_name.to_lowercase()).then_with(|| a.id.cmp(&b.id)));
    let (_, muted) = domain::agent_settings::agent_repository_value(picked, repositories.iter().map(|repo| (repo.id.as_str(), repo.full_name.as_str())));
    let mut options = vec![json!({"label": domain::agent_settings::AGENT_REPOSITORY.copy.none, "value": REPOSITORY_NONE})];
    options.extend(repositories.iter().map(|repo| json!({"label": repo.full_name, "value": repo.id, "icon": "ui-github"})));
    json!({"value": if muted { "" } else { picked.unwrap_or_default() }, "options": options})
}

/// #FEED-365: a Repository pick's id (`None` = the `None` option).
pub(super) fn picked_repository(value: &str) -> Option<String> {
    (value != REPOSITORY_NONE && !value.is_empty()).then(|| value.to_string())
}
