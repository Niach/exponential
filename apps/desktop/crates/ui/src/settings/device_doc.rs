//! #EDE-359: a device's settings page as ONE genUI document — the IDE's
//! This device › General / `device:<id>` and eDE's This Device module draw
//! the same tree ([`crate::device_settings::DeviceSettingsView`] builds it).
//! The sections the page drew by hand (identity, Default device, Sharing with
//! its opt-ins and members, the Sandbox switch, the agent defaults, Update,
//! the Danger zone) are catalogue components here; the sections that were
//! documents already (readiness, genUI, lanes, the runner, Models, the
//! allowed hosts) go in as they are. Every value is literal but the name
//! field's (`/pane/name`: a typed draft must not be overwritten), so a
//! change rebuilds the tree.

use serde_json::{json, Value};

use coding::CodingAgent;

use super::doc::{hex, path, Ink, SM, XS};
use gpui::App;
use gpui_component::ActiveTheme as _;

/// The page's events.
pub(crate) const ICON: &str = "deviceIcon";
pub(crate) const NAME: &str = "deviceName";
pub(crate) const DEFAULT: &str = "deviceDefault";
pub(crate) const SHARE: &str = "deviceShare";
pub(crate) const ASSISTANTS: &str = "deviceAssistants";
pub(crate) const MEMBER_REMOVE: &str = "deviceMemberRemove";
pub(crate) const SANDBOX: &str = "deviceSandbox";
pub(crate) const AGENT_TAB: &str = "deviceAgentTab";
pub(crate) const MODEL: &str = "deviceModel";
pub(crate) const EFFORT: &str = "deviceEffort";
pub(crate) const AUTO_ROTATE: &str = "deviceAutoRotate";
pub(crate) const UPDATE: &str = "deviceUpdate";
pub(crate) const UPDATE_NOW: &str = "deviceUpdateNow";
pub(crate) const REMOVE: &str = "deviceRemove";

/// The name field's data path (its value is the draft).
pub(crate) const NAME_PATH: &str = "/pane/name";

/// The page's column: `gap_2` between its groups.
fn page(ink: &Ink, children: Vec<Value>) -> Value {
    json!({"id": "device", "component": "Box", "style": {"display": "flex", "flexDirection": "column", "gap": ink.r(0.5), "width": "100%", "minWidth": 0}, "children": children})
}

/// A column of `children` (`gap`, in rems).
fn column(ink: &Ink, id: &str, gap: f32, children: Vec<Value>) -> Value {
    json!({"id": id, "component": "Box", "style": {"display": "flex", "flexDirection": "column", "gap": ink.r(gap), "width": "100%", "minWidth": 0}, "children": children})
}

/// The muted `text_xs` caption under a group.
fn caption(ink: &Ink, id: &str, text: &str, color: Option<&str>) -> Value {
    let mut node = ink.text(id, json!(text), XS, color.unwrap_or(&ink.muted));
    node["style"]["minWidth"] = json!(0);
    node
}

/// `group` with the hairline between its rows (`glass_group_rows`).
fn divided_group(ink: &Ink, id: &str, rows: Vec<Value>) -> Value {
    let mut children = Vec::new();
    for (index, row) in rows.into_iter().enumerate() {
        if index > 0 {
            children.push(ink.divider(&format!("{id}_divider_{index}"), json!(true)));
        }
        children.push(row);
    }
    ink.group(id, children)
}

/// `feedback::inline_status`: the spinner and Saving, muted.
fn saving(ink: &Ink, id: &str) -> Value {
    json!({"id": id, "component": "Box", "style": {"display": "flex", "flexDirection": "row", "alignItems": "center", "gap": ink.r(0.375)},
        "children": [
            {"id": format!("{id}_spinner"), "component": "Spinner", "props": {"size": "sm"}, "style": {"color": ink.muted}},
            caption(ink, &format!("{id}_text"), crate::feedback::WORD_SAVING, None),
        ]})
}

/// `glass_toggle_row`: the label (and its muted hint) leading, the Switch
/// trailing; `event` fires with `{checked}`.
fn switch_row(ink: &Ink, id: &str, label: &str, hint: Option<&str>, checked: bool, disabled: bool, event: Value) -> Value {
    let text = match hint {
        Some(hint) => ink.label_column(&format!("{id}_text"), json!(label), json!(hint), true),
        None => {
            let mut label = ink.text(&format!("{id}_label"), json!(label), SM, &ink.foreground);
            label["style"]["flexGrow"] = json!(1);
            label["style"]["minWidth"] = json!(0);
            label
        }
    };
    let switch = json!({"id": format!("{id}_switch"), "component": "Switch", "props": {"label": "", "name": id, "checked": checked, "disabled": disabled}, "on": {"change": {"event": event}}});
    ink.shell(id, false, json!(true), vec![text, switch])
}

/// The identity row: THE icon picker over the device set (only the
/// owner's, never a cloud device's: the glyph alone then), then the name
/// typed straight into the row (`/pane/name`).
fn identity(ink: &Ink, icon: &str, pickable: bool) -> Value {
    let glyph = if pickable {
        json!({"id": "device_icon", "component": "IconPicker", "props": {"value": icon, "icons": crate::icons::registry::DEVICE_ICONS}, "style": {"flexShrink": 0}, "on": {"change": {"event": {"name": ICON}}}})
    } else {
        let side = 32;
        json!({"id": "device_icon_slot", "component": "Box", "style": {"display": "flex", "alignItems": "center", "justifyContent": "center", "flexShrink": 0, "width": side, "height": side},
            "children": [{"id": "device_icon", "component": "Icon", "props": {"name": icon}, "style": {"width": ink.r(1.), "height": ink.r(1.), "color": ink.muted}}]})
    };
    let name = json!({"id": "device_name", "component": "Input", "props": {"variant": "bare", "label": "Machine name", "name": NAME, "placeholder": "Machine name", "value": path(NAME_PATH)}, "style": {"flexGrow": 1, "minWidth": 0}});
    let mut row = ink.shell("identity", false, json!(true), vec![glyph, name]);
    row["style"]["gap"] = json!(ink.r(0.5));
    ink.group("identity_group", vec![row])
}

/// The Default device switch (EXP-622).
fn default_row(ink: &Ink, checked: bool) -> Value {
    ink.group("default_group", vec![switch_row(ink, "device_default", "Default device", None, checked, false, json!({"name": DEFAULT}))])
}

/// One team's Sharing switch and, while shared, its members' Assistants
/// opt-in (#EXP-2161).
pub(crate) struct ShareTeam {
    pub id: String,
    pub name: String,
    pub checked: bool,
    pub disabled: bool,
    pub opt_in: Option<OptIn>,
}

pub(crate) struct OptIn {
    pub checked: bool,
    pub disabled: bool,
    pub detail: Option<String>,
}

/// A member running their Assistant here, and whether its Remove runs.
pub(crate) struct Member {
    pub space_id: String,
    pub name: String,
}

/// FEED-33: the Sharing group (a switch per team), its caption, then
/// `copy.members` (#EXP-2161). No team: the one muted line.
fn sharing(ink: &Ink, teams: &[ShareTeam], members: &[Member], removing: Option<&str>, saving_line: bool) -> Value {
    if teams.is_empty() {
        return caption(ink, "sharing_none", "Join a team to share this device.", None);
    }
    let copy = &domain::member_space::MEMBER_SPACE.copy;
    let mut rows = Vec::new();
    for team in teams {
        let context = json!({"team": team.id, "name": team.name});
        rows.push(switch_row(ink, &format!("share_{}", team.id), &team.name, None, team.checked, team.disabled, json!({"name": SHARE, "context": context})));
        if let Some(opt_in) = &team.opt_in {
            // Indented under its team's switch (`pl 32`).
            let mut row = switch_row(ink, &format!("assistants_{}", team.id), &copy.opt_in, opt_in.detail.as_deref(), opt_in.checked, opt_in.disabled, json!({"name": ASSISTANTS, "context": {"team": team.id}}));
            row["style"]["paddingLeft"] = json!(ink.r(2.));
            rows.push(row);
        }
    }
    let mut children = vec![divided_group(ink, "sharing_group", rows), caption(ink, "sharing_caption", crate::device_settings::SHARE_CAPTION, None)];
    if saving_line {
        children.push(saving(ink, "sharing_saving"));
    }
    if !members.is_empty() {
        let rows = members
            .iter()
            .map(|member| {
                let id = format!("member_{}", member.space_id);
                let mut name = ink.text(&format!("{id}_name"), json!(member.name), SM, &ink.foreground);
                name["props"]["lines"] = json!(1);
                name["style"]["flexGrow"] = json!(1);
                name["style"]["minWidth"] = json!(0);
                let button = json!({"id": format!("{id}_remove"), "component": "Button", "props": {"label": copy.remove, "variant": "ghost", "size": "sm",
                    "loading": removing == Some(member.space_id.as_str()), "disabled": removing.is_some()},
                    "on": {"press": {"event": {"name": MEMBER_REMOVE, "context": {"space": member.space_id}}}}});
                ink.shell(&id, false, json!(true), vec![name, button])
            })
            .collect();
        children.push(column(ink, "members", 0., vec![ink.band("members_band", copy.members.as_str(), None), divided_group(ink, "members_group", rows)]));
    }
    column(ink, "sharing", 0.25, children)
}

/// #EXP-2231: the Sandbox switch row (its badge when the sandbox can't run
/// here); the allowed hosts follow it in their own document.
fn sandbox_row(ink: &Ink, label: &str, checked: bool, disabled: bool, unavailable: Option<&str>) -> Value {
    let mut row = switch_row(ink, "sandbox", label, None, checked, disabled, json!({"name": SANDBOX}));
    if let Some(text) = unavailable {
        // The badge right after the label, the switch still trailing.
        let badge = json!({"id": "sandbox_badge", "component": "Badge", "props": {"text": text, "variant": "outline", "icon": "ui-warning"}, "style": {"flexShrink": 0}});
        let children = row["children"].as_array_mut().expect("the row");
        let mut label = children.remove(0);
        label["style"]["flexGrow"] = json!(0);
        let lead = json!({"id": "sandbox_lead", "component": "Box", "style": {"display": "flex", "flexDirection": "row", "alignItems": "center", "gap": ink.r(0.5), "flexGrow": 1, "minWidth": 0}, "children": [label, badge]});
        children.insert(0, lead);
    }
    row
}

/// The agent defaults (the IDE's `AgentDefaultsGroup`): THE Tabs over the
/// machine's agents as the group's first row, the agent's Model and its
/// effort row, Claude's Auto-rotate accounts; the offline note and the
/// Saving line under it.
pub(crate) struct Defaults<'a> {
    pub agents: &'a [CodingAgent],
    pub tab: CodingAgent,
    pub model: &'a str,
    pub effort: &'a str,
    pub auto_rotate: Option<bool>,
    pub offline: bool,
    pub saving: bool,
}

fn defaults(ink: &Ink, d: &Defaults) -> Value {
    let options = |choices: &[(&str, &str)]| choices.iter().map(|(label, value)| json!({"label": label, "value": value})).collect::<Vec<_>>();
    let tabs: Vec<Value> = d.agents.iter().map(|agent| {
        let mut tab = json!({"label": agent.label(), "value": agent.id(), "icon": super::agent_doc::agent_mark_icon(*agent)});
        // EXP-877: Claude's mark keeps its brand orange.
        if matches!(agent, coding::CodingAgent::Claude) {
            tab["iconColor"] = json!(hex(theme::CLAUDE_BRAND));
        }
        tab
    }).collect();
    let tabs = json!({"id": "defaults_tabs", "component": "Box", "style": {"display": "flex", "flexDirection": "row", "alignItems": "center", "width": "100%", "padding": ink.r(0.5)}, "children": [
        {"id": "defaults_agent_tabs", "component": "Tabs", "props": {"tabs": tabs, "value": d.tab.id(), "fill": true}, "style": {"flexGrow": 1, "minWidth": 0}, "on": {"change": {"event": {"name": AGENT_TAB}}}},
    ]});
    let select = |id: &str, label: &str, value: &str, choices: &[(&str, &str)], event: &str| {
        json!({"id": id, "component": "Select", "props": {"triggerVariant": "row", "label": label, "name": id, "value": value, "options": options(choices)}, "on": {"change": {"event": {"name": event}}}})
    };
    let mut rows = vec![
        tabs,
        ink.divider("defaults_model_divider", json!(true)),
        select("defaults_model", "Model", d.model, crate::coding_selects::model_choices_for(d.tab), MODEL),
        ink.divider("defaults_effort_divider", json!(true)),
        select("defaults_effort", d.tab.effort_label(), d.effort, crate::coding_selects::effort_choices_for(d.tab), EFFORT),
    ];
    if let Some(on) = d.auto_rotate {
        rows.push(ink.divider("defaults_rotate_divider", json!(true)));
        rows.push(switch_row(ink, "defaults_rotate", "Auto-rotate accounts", None, on, false, json!({"name": AUTO_ROTATE})));
    }
    let mut children = vec![ink.group("defaults_group", rows)];
    if d.offline {
        children.push(caption(ink, "defaults_offline", "Applies when the device comes online.", None));
    }
    if d.saving {
        children.push(saving(ink, "defaults_saving"));
    }
    column(ink, "defaults", 0.5, children)
}

/// The Update section's state (EXP-909, server devices only).
pub(crate) struct Update {
    pub version: Option<String>,
    /// The newer release (the amber line), when there is one.
    pub available: Option<String>,
    /// The Update button: (label, busy) — absent when there's nothing to ask.
    pub button: Option<(&'static str, bool)>,
    pub tooltip: &'static str,
    /// Update now… (a queued update behind live sessions).
    pub now: bool,
    pub queued_caption: Option<&'static str>,
    pub amber: String,
}

/// EXP-909: the band, then one row: the version (and the amber nudge) with
/// the Update button and Update now… trailing; FEED-36's caption under a
/// queued update.
fn update(ink: &Ink, u: &Update) -> Value {
    let version = u.version.as_ref().map(|version| format!("v{version}")).unwrap_or_else(|| "Version unknown".into());
    let mut version_line = vec![{
        let mut text = ink.text("update_version", json!(version), SM, &ink.foreground);
        text["props"]["lines"] = json!(1);
        text
    }];
    if let Some(latest) = &u.available {
        let mut line = ink.text("update_available", json!(format!("Update available: v{latest}")), XS, &u.amber);
        line["props"]["lines"] = json!(1);
        version_line.push(line);
    }
    let text = json!({"id": "update_text", "component": "Box", "style": {"display": "flex", "flexDirection": "column", "gap": ink.r(0.125), "flexGrow": 1, "minWidth": 0}, "children": version_line});
    let mut controls = Vec::new();
    if let Some((label, busy)) = u.button {
        let button = json!({"id": "update_button", "component": "Button", "props": {"label": label, "icon": "ui-update", "variant": "ghost", "size": "sm", "loading": busy && label != "Queued", "disabled": busy},
            "on": {"press": {"event": {"name": UPDATE}}}});
        controls.push(json!({"id": "update_tip", "component": "Tooltip", "props": {"content": u.tooltip}, "children": [button]}));
    }
    if u.now {
        let button = json!({"id": "update_now", "component": "Button", "props": {"label": "Update now…", "variant": "outline", "size": "sm"}, "on": {"press": {"event": {"name": UPDATE_NOW}}}});
        controls.push(json!({"id": "update_now_tip", "component": "Tooltip", "props": {"content": "End this device's live sessions and restart it on the new version now."}, "children": [button]}));
    }
    let controls = json!({"id": "update_controls", "component": "Box", "style": {"display": "flex", "flexDirection": "row", "alignItems": "center", "gap": ink.r(0.25), "flexShrink": 0}, "children": controls});
    let mut children = vec![ink.band("update_band", "Update", None), ink.group("update_group", vec![ink.shell("update_row", false, json!(true), vec![text, controls])])];
    if let Some(text) = u.queued_caption {
        children.push(caption(ink, "update_queued", text, Some(&u.amber)));
    }
    column(ink, "update", 0.5, children)
}

/// #EXP-2519 (devices-list.json `dangerZone`): the band in the danger red,
/// then ONE row: the muted sentence and THE small destructive button.
fn danger_zone(ink: &Ink, danger: &str, busy: bool) -> Value {
    use domain::devices_list::{DANGER_ZONE_BAND, DANGER_ZONE_BUTTON, DANGER_ZONE_TEXT};
    let mut label = ink.text("danger_band_label", json!(DANGER_ZONE_BAND), SM, danger);
    label["style"]["fontWeight"] = json!(500);
    let mut sentence = ink.text("danger_text", json!(DANGER_ZONE_TEXT), SM, &ink.muted);
    sentence["style"]["flexGrow"] = json!(1);
    sentence["style"]["flexShrink"] = json!(1);
    sentence["style"]["minWidth"] = json!(0);
    let button = json!({"id": "danger_remove", "component": "Button", "props": {"label": DANGER_ZONE_BUTTON, "icon": "ui-delete", "variant": "destructive", "size": "sm", "loading": busy, "disabled": busy},
        "style": {"flexShrink": 0}, "on": {"press": {"event": {"name": REMOVE}}}});
    let mut row = ink.shell("danger_row", false, json!(true), vec![sentence, button]);
    row["style"]["justifyContent"] = json!("space-between");
    column(ink, "danger", 0., vec![ink.band_with("danger_band", Some(label), "", None, None), ink.group("danger_group", vec![row])])
}

/// A section that is its own document already (readiness, genUI, lanes,
/// the runner, Models, the allowed hosts) inside the page.
fn embedded(id: &str, tree: Value) -> Value {
    json!({"id": id, "component": "Box", "style": {"display": "flex", "flexDirection": "column", "width": "100%", "minWidth": 0}, "children": [tree]})
}

/// The page as [`crate::device_settings::DeviceSettingsView`] reads it,
/// section by section (`None` = not drawn).
#[derive(Default)]
pub(crate) struct PageInput<'a> {
    /// The resolved glyph and whether it may be picked here.
    pub identity: Option<(String, bool)>,
    pub default: Option<bool>,
    /// A write of the device's own fields (name, icon, default) runs.
    pub saving: bool,
    pub sharing: Option<Sharing>,
    pub sandbox: Option<crate::device_sandbox::SandboxDoc>,
    /// The readiness block (its rows at `/block`).
    pub readiness: bool,
    pub genui: Option<Value>,
    pub lanes: Option<Value>,
    pub defaults: Option<Defaults<'a>>,
    pub runner: Option<Value>,
    pub models: Option<Value>,
    pub update: Option<Update>,
    /// The Danger zone, and whether its remove runs.
    pub danger: Option<bool>,
}

pub(crate) struct Sharing {
    pub teams: Vec<ShareTeam>,
    pub members: Vec<Member>,
    pub removing: Option<String>,
    pub saving: bool,
}

/// The page's ONE document, in the IDE's order. #EDE-359: its rows draw at
/// the 16px rem the IDE's own rows (and the Selects among them) are drawn
/// at, in both hosts; readiness keeps the host's own density (the IDE's
/// 14px rem there, eDE's 16px in `ede`).
pub(crate) fn document(input: &PageInput, ede: bool, cx: &mut App) -> Value {
    let readiness = (!ede).then(|| Ink::of(cx));
    super::ede::at_ede_rem(cx, |cx| build(input, readiness, cx))
}

fn build(input: &PageInput, readiness: Option<Ink>, cx: &App) -> Value {
    let ink = Ink::of(cx);
    let mut children = Vec::new();
    if let Some((icon, pickable)) = &input.identity {
        children.push(identity(&ink, icon, *pickable));
    }
    if let Some(checked) = input.default {
        children.push(default_row(&ink, checked));
    }
    if let Some(s) = &input.sharing {
        children.push(sharing(&ink, &s.teams, &s.members, s.removing.as_deref(), s.saving));
    }
    if let Some(sandbox) = &input.sandbox {
        let mut rows = vec![sandbox_row(&ink, &sandbox.label, sandbox.checked, sandbox.disabled, sandbox.unavailable.as_deref())];
        if let Some((tree, _)) = &sandbox.hosts {
            rows.push(ink.divider("sandbox_hosts_divider", json!(true)));
            rows.push(json!({"id": "sandbox_hosts", "component": "Box", "style": {"display": "flex", "flexDirection": "column", "width": "100%", "minWidth": 0, "paddingHorizontal": ink.r(1.), "paddingVertical": ink.r(0.75)}, "children": [tree]}));
        }
        children.push(ink.group("sandbox_group", rows));
    }
    if input.saving {
        children.push(saving(&ink, "general_saving"));
    }
    if input.readiness {
        let paint = super::readiness::Paint::of(cx);
        children.push(embedded("readiness_block", super::readiness::block(readiness.as_ref().unwrap_or(&ink), &paint, "readiness", "/block", false)));
    }
    for (id, tree) in [("genui_block", &input.genui), ("lanes_block", &input.lanes)] {
        if let Some(tree) = tree {
            children.push(embedded(id, tree.clone()));
        }
    }
    if let Some(d) = &input.defaults {
        children.push(defaults(&ink, d));
    }
    for (id, tree) in [("runner_block", &input.runner), ("models_block", &input.models)] {
        if let Some(tree) = tree {
            children.push(embedded(id, tree.clone()));
        }
    }
    if let Some(u) = &input.update {
        children.push(update(&ink, u));
    }
    if let Some(busy) = input.danger {
        children.push(danger_zone(&ink, &hex(cx.theme().danger), busy));
    }
    page(&ink, children)
}

/// The Update section's amber (`theme::tokens::YELLOW`).
pub(crate) fn amber() -> String {
    hex(theme::tokens::YELLOW.to_hsla())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every section drawn: the document parses as catalogue components,
    /// has no twin id, and raises nothing a debug mount would refuse.
    #[gpui::test]
    fn the_whole_page_is_one_clean_document(cx: &mut gpui::TestAppContext) {
        cx.update(|cx| {
            gpui_component::init(cx);
            theme::init(cx);
            let agents = [CodingAgent::Claude, CodingAgent::Codex];
            let input = PageInput {
                identity: Some(("server".into(), true)),
                default: Some(false),
                saving: true,
                sharing: Some(Sharing {
                    teams: vec![
                        ShareTeam { id: "t1".into(), name: "Acme".into(), checked: true, disabled: false, opt_in: Some(OptIn { checked: false, disabled: true, detail: Some("Not available here".into()) }) },
                        ShareTeam { id: "t2".into(), name: "Exponential".into(), checked: false, disabled: false, opt_in: None },
                    ],
                    members: vec![Member { space_id: "s1".into(), name: "Ada".into() }],
                    removing: None,
                    saving: true,
                }),
                sandbox: Some(crate::device_sandbox::SandboxDoc { label: "Sandbox".into(), checked: true, disabled: false, unavailable: Some("Sandbox unavailable".into()), hosts: Some((crate::device_sandbox::hosts_tree(false, false), Default::default())) }),
                readiness: true,
                genui: None,
                lanes: None,
                defaults: Some(Defaults { agents: &agents, tab: CodingAgent::Claude, model: "opus", effort: "high", auto_rotate: Some(true), offline: true, saving: true }),
                runner: None,
                models: None,
                update: Some(Update { version: Some("0.9.0".into()), available: Some("1.0.0".into()), button: Some(("Queued", true)), tooltip: "t", now: true, queued_caption: Some("q"), amber: amber() }),
                danger: Some(false),
            };
            let tree = document(&input, false, cx);
            assert_eq!(super::super::doc::duplicate_ids(&tree), Vec::<String>::new());
            let bound = super::super::doc::bound_values(&tree);
            let mut surface = eui_core::surface::Surface::new("device-settings", Default::default());
            let outcome = surface.set_nested(serde_json::from_value(tree).expect("parses"));
            let issues = super::super::doc::unexpected_issues(&bound, &outcome.issues);
            assert!(issues.is_empty(), "{issues:?}");
        });
    }
}
