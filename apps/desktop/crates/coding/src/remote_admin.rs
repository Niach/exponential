//! EXP-481: device-side execution of the server-authoritative device state —
//! applying `launch_defaults` patches onto the local [`Settings`] (both
//! binaries, desktop + CLI daemon). EXP-1060 (compat round 26) retired the
//! remote `worktree_remove` / `worktree_prune` commands: Settings → Worktrees
//! cleans locally.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::agent::CodingAgent;
use crate::settings::Settings;

// ---------------------------------------------------------------------------
// Launch-defaults patches (the devices row's `launch_defaults` jsonb)
// ---------------------------------------------------------------------------

/// One agent's entry in a defaults patch. Only PRESENT fields apply.
/// #EXP-1734: the retired `subagentModel` / `threadModel` keys an old
/// device or server copy may still carry deserialize and are ignored (no
/// `deny_unknown_fields`).
///
/// Every `None` is OMITTED on the wire, never an explicit `null` — the
/// server's zod schema rejected nulls with a 400 that silently killed
/// `devices.register` on 0.14.10 daemons (EXP-495). Deserialization still
/// accepts both absent and null.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct AgentDefaultsPatch {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub plan_mode: Option<bool>,
    /// EXP-1082: `Settings.auto_rotate_accounts` — claude-only, so it is
    /// OMITTED for every other agent and applied only from claude's entry.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub auto_rotate_accounts: Option<bool>,
}

/// The wire form of the devices row's `launch_defaults` column — the SAME
/// camelCase shape `devices.setLaunchDefaults` accepts and the heartbeat
/// returns. `BTreeMap` keeps serialization deterministic (the fingerprint in
/// [`crate::launch_defaults_sync`] hashes the canonical JSON).
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct DefaultsPatch {
    /// EXP-1158: the LAST USED agent. Only the device writes it (the
    /// launcher's stamp, pushed by [`defaults_wire`]); clients' saves omit it
    /// and the server carries the stored value forward.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub default_agent: Option<String>,
    /// EXP-1196: `Settings.computer_use`, device-level. The device always
    /// sends it; a client's save that omits it clears the server's copy
    /// (absent = off, every client sends the switch it shows), and an
    /// absent key here changes nothing.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub computer_use: Option<bool>,
    /// EXP-1236: `Settings.computer_use_model`, device-level beside the
    /// switch; the same contract as `computer_use`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub computer_use_model: Option<String>,
    /// NEW-59 / #FEED-161: `Settings.computer_use_display_id`, the Work
    /// screen (`fixtures/work-screen.json`), the picked display's stable id.
    /// The device states Auto as `null` (the one null on its wire; the
    /// server accepts it and stores NO key). Every patch the device applies
    /// is the row's full `launch_defaults` snapshot, so an ABSENT key here
    /// is Auto (#1295 review: a remote Auto must reach the device), except
    /// for the UPGRADE ([`display_push_pending`]); an invalid value keeps
    /// the stored one.
    #[serde(skip_serializing_if = "DisplayPick::is_unstated")]
    pub computer_use_display_id: DisplayPick,
    /// #EXP-2524: `Settings.genui_model` (`fixtures/genui-model.json`). The
    /// device sends it while on; the row stores no key for Off, so as with
    /// the Work screen an ABSENT key in an applied snapshot is Off.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub genui_model: Option<String>,
    /// #EXP-2524: `Settings.genui_fallback`; absent in a snapshot = the default.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub genui_fallback: Option<String>,
    pub agents: BTreeMap<String, AgentDefaultsPatch>,
}

/// `launch_defaults.computerUseDisplayId` as one patch states it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum DisplayPick {
    /// No key (a row snapshot's Auto; a client save that keeps the stored).
    #[default]
    Absent,
    /// `null`: Auto.
    Auto,
    /// A display id.
    Display(String),
    /// Present but not a display id: changes nothing.
    Invalid,
}

impl DisplayPick {
    fn is_unstated(&self) -> bool {
        matches!(self, DisplayPick::Absent | DisplayPick::Invalid)
    }
}

/// A display id the device may store: non-blank, at most 128 chars
/// (`work-screen.json` DISPLAYS).
pub fn valid_display_id(id: &str) -> bool {
    !id.trim().is_empty() && id.chars().count() <= 128
}

impl Serialize for DisplayPick {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            DisplayPick::Display(id) => serializer.serialize_str(id),
            _ => serializer.serialize_none(),
        }
    }
}

impl<'de> Deserialize<'de> for DisplayPick {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Ok(match serde_json::Value::deserialize(deserializer)? {
            serde_json::Value::Null => DisplayPick::Auto,
            serde_json::Value::String(id) if valid_display_id(&id) => DisplayPick::Display(id),
            _ => DisplayPick::Invalid,
        })
    }
}

/// #FEED-161 UPGRADE: this device holds a Work screen pick it never pushed
/// (`Settings::computer_use_display_id_pushed`), so a row WITHOUT the key
/// is not Auto yet: the converge keeps the pick and pushes it.
pub fn display_push_pending(settings: &Settings) -> bool {
    settings.computer_use_display_id.is_some() && !settings.computer_use_display_id_pushed
}

/// #FEED-161: a launch-defaults push went through: from now on a row
/// without `computerUseDisplayId` is Auto. Saves `settings_path` only when
/// the flag flips.
pub fn mark_display_pushed(settings_path: &std::path::Path) -> std::io::Result<()> {
    let mut settings = Settings::load(settings_path);
    if settings.computer_use_display_id_pushed {
        return Ok(());
    }
    settings.computer_use_display_id_pushed = true;
    settings.save(settings_path)
}

/// #EXP-1919 SAME MONITOR (`work-screen.json` `pickCases`) + #FEED-164
/// TWINS UPGRADE (`legacyIdCases`): the Work screen pick is stored as the
/// id its display carries NOW (a display's id changes form when its twin
/// connects or goes; an order-based twin id `base`, `base#n` becomes the
/// connector id it names), so the next converge pushes it (the fingerprint
/// moved) and every client lists it; the display's `base@connector` form is
/// remembered beside it. Saves only on a change; returns whether the pick
/// was rewritten.
pub fn upgrade_display_pick(settings_path: &std::path::Path) -> bool {
    let mut settings = Settings::load(settings_path);
    let Some(stored) = settings.computer_use_display_id.clone() else {
        return false;
    };
    let picked = crate::computer::picked_display(&stored, settings.computer_use_display_seen.as_deref());
    if !keep_display_pick(&mut settings, picked) {
        return false;
    }
    let rewritten = settings.computer_use_display_id.as_deref() != Some(stored.as_str());
    match settings.save(settings_path) {
        Ok(()) => rewritten,
        Err(err) => {
            log::debug!("[launch-defaults] Work screen upgrade save failed: {err}");
            false
        }
    }
}

/// [`upgrade_display_pick`] onto `settings`: `picked` = the connected
/// display the stored pick names (`None` = not connected: nothing moves).
/// Returns whether anything changed.
fn keep_display_pick(settings: &mut Settings, picked: Option<crate::computer::PickedDisplay>) -> bool {
    let Some(picked) = picked else {
        return false;
    };
    let mut changed = false;
    if settings.computer_use_display_id.as_deref() != Some(picked.id.as_str()) {
        settings.computer_use_display_id = Some(picked.id);
        changed = true;
    }
    // A display no connector tells apart keeps what was seen before.
    if picked.seen.is_some() && settings.computer_use_display_seen != picked.seen {
        settings.computer_use_display_seen = picked.seen;
        changed = true;
    }
    changed
}

/// Apply `patch` onto `settings`, FIELD-wise and ignore-invalid: a value
/// outside the agent's closed vocabulary (or a toggle the agent doesn't
/// support) is dropped without touching the field — a patch must never
/// RESET what it didn't validly set (unlike `normalize_choice`'s load-time
/// fallback). Returns whether anything changed. Persisting stays the
/// caller's `Settings::save` (merge-preserving).
/// #EXP-1899: the device's Computer use switch as its host last saw it, so
/// a move is acted on ONCE whatever wrote the settings (the server's copy, a
/// hand-edited file, another process of this device).
#[derive(Debug, Default)]
pub struct ComputerSwitchWatch {
    last: Option<bool>,
}

/// What the switch did since the last look ([`ComputerSwitchWatch::observe`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ComputerSwitchMove {
    /// Ask this machine's permissions now, not in the middle of a run.
    On,
    /// End every grant, stop the calls in flight, give the input back.
    Off,
}

impl ComputerSwitchWatch {
    pub const fn new() -> Self {
        Self { last: None }
    }

    /// The first look only records; after that a change is reported once.
    pub fn observe(&mut self, on: bool) -> Option<ComputerSwitchMove> {
        let before = self.last.replace(on)?;
        match (before, on) {
            (false, true) => Some(ComputerSwitchMove::On),
            (true, false) => Some(ComputerSwitchMove::Off),
            _ => None,
        }
    }
}

pub fn apply_defaults_patch(settings: &mut Settings, patch: &DefaultsPatch) -> bool {
    fn set_string(slot: &mut String, value: &str, changed: &mut bool) {
        if slot != value {
            *slot = value.to_string();
            *changed = true;
        }
    }
    fn set_bool(slot: &mut bool, value: bool, changed: &mut bool) {
        if *slot != value {
            *slot = value;
            *changed = true;
        }
    }
    let mut changed = false;
    let patch_agent = patch.default_agent.as_deref().and_then(CodingAgent::parse);
    if let Some(agent) = patch_agent {
        if settings.default_agent != agent {
            settings.default_agent = agent;
            changed = true;
        }
    }
    if let Some(computer_use) = patch.computer_use {
        set_bool(&mut settings.computer_use, computer_use, &mut changed);
    }
    if let Some(model) = &patch.computer_use_model {
        // A retired alias (`sonnet`) or an older id lands as its alias.
        let model = crate::agent::claude_model_pick(model).unwrap_or(model);
        if crate::settings::MODEL_ALIASES.contains(&model) {
            set_string(&mut settings.computer_use_model, model, &mut changed);
        }
    }
    let display = match &patch.computer_use_display_id {
        DisplayPick::Invalid => None,
        // UPGRADE: a pick never pushed outlives a row that lacks the key.
        DisplayPick::Absent if display_push_pending(settings) => None,
        DisplayPick::Absent | DisplayPick::Auto => Some(None),
        DisplayPick::Display(id) => {
            // The row carries the key: the server knows this device's pick.
            set_bool(&mut settings.computer_use_display_id_pushed, true, &mut changed);
            Some(Some(id.clone()))
        }
    };
    if let Some(display) = display {
        if settings.computer_use_display_id != display {
            settings.computer_use_display_id = display;
            changed = true;
        }
    }
    // #EXP-2524: the snapshot's genUI keys, clamped; absent = Off / the
    // default (the row never stores Off).
    let genui = domain::genui_model::clamp(&domain::genui_model::GenuiSettings {
        genui_model: crate::settings::fold_retired_genui(patch.genui_model.clone()),
        genui_fallback: crate::settings::fold_retired_genui(patch.genui_fallback.clone()),
    });
    if settings.genui_model != genui.genui_model {
        settings.genui_model = genui.genui_model.clone();
        // #EXP-2302: the Models report's `active` ui model follows.
        genui_local::local::set_genui_model(settings.genui_model.as_deref());
        changed = true;
    }
    // Compared by VALUE: the wire always carries the fallback (the default
    // when unset), so an unset local one equals a snapshot's `haiku`.
    if domain::genui_model::fallback_value(&settings.genui_settings()) != domain::genui_model::fallback_value(&genui) {
        settings.genui_fallback = genui.genui_fallback;
        changed = true;
    }
    for (agent_id, entry) in &patch.agents {
        let Some(agent) = CodingAgent::parse(agent_id) else {
            continue;
        };
        // Every model is explicit: a blank ("CLI default") is never applied.
        if let Some(model) = &entry.model {
            let model = match agent {
                // A retired alias (`sonnet`) or an older id lands as its alias.
                CodingAgent::Claude => crate::agent::claude_model_pick(model).unwrap_or(model),
                CodingAgent::Codex => model.as_str(),
            };
            if agent.model_values().contains(&model) {
                let slot = match agent {
                    CodingAgent::Claude => &mut settings.claude_model,
                    CodingAgent::Codex => &mut settings.codex_model,
                };
                set_string(slot, model, &mut changed);
            }
        }
        if let Some(effort) = &entry.effort {
            if effort.is_empty() || agent.effort_values().contains(&effort.as_str()) {
                let slot = match agent {
                    CodingAgent::Claude => &mut settings.claude_effort,
                    CodingAgent::Codex => &mut settings.codex_effort,
                };
                set_string(slot, effort, &mut changed);
            }
        }
        // S-3: a pushed `planMode` default lands nowhere (no plan toggle).
        if let Some(auto_rotate) = entry.auto_rotate_accounts {
            if agent == CodingAgent::Claude {
                set_bool(&mut settings.auto_rotate_accounts, auto_rotate, &mut changed);
            }
        }
    }
    changed
}

/// EXP-1020: overlay every LAUNCH-DEFAULT field of `from` onto `onto`, and
/// nothing else. THE definition both settings surfaces lean on — the Agents
/// pane (which adds the two CLI paths it also owns) and the Device settings
/// dialog's own-device branch — so the two can never disagree about what a
/// launch default is.
///
/// It exists because the dialog hand-copied the list and a field added later
/// (the since-retired subagent model) was then saved
/// everywhere EXCEPT on this machine's own row: the hub reseeded the selects
/// from the stale file and `launch_defaults_sync`'s PushLocal later shipped
/// the stale copy back over the server's. One function, one test
/// ([`overlay_carries_every_launch_default`]), no list to forget.
///
/// NOT copied: the CLI paths, `repos_root`, `branch_prefix`, the terminal
/// shell and the UI-state fields — those belong to other panes, and a
/// launch-defaults save must never roll one of them back. Nor (EXP-1158)
/// `default_agent`: it is the LAST USED agent, which only the launcher's
/// stamp writes, so a settings save can never put a stale one back.
pub fn overlay_launch_defaults(onto: &mut Settings, from: &Settings) {
    onto.claude_model = from.claude_model.clone();
    onto.claude_effort = from.claude_effort.clone();
    onto.codex_model = from.codex_model.clone();
    onto.codex_effort = from.codex_effort.clone();
    onto.auto_rotate_accounts = from.auto_rotate_accounts;
    onto.computer_use = from.computer_use;
    onto.computer_use_model = from.computer_use_model.clone();
    onto.computer_use_display_id = from.computer_use_display_id.clone();
    onto.genui_model = from.genui_model.clone();
    onto.genui_fallback = from.genui_fallback.clone();
}

/// The PUSH direction: this machine's launch defaults as the full wire
/// object. Covers ALL agents (the server stores configuration even for a
/// not-currently-installed agent — it applies the day the CLI lands),
/// unlike the doctor advertisement's runnable-only map.
pub fn defaults_wire(settings: &Settings) -> DefaultsPatch {
    let mut agents = BTreeMap::new();
    for agent in CodingAgent::ALL {
        agents.insert(
            agent.id().to_string(),
            AgentDefaultsPatch {
                model: Some(settings.model_for(agent).to_string()),
                effort: Some(settings.effort_for(agent).to_string()),
                // S-3: no plan-mode default.
                plan_mode: None,
                auto_rotate_accounts: (agent == CodingAgent::Claude)
                    .then_some(settings.auto_rotate_accounts),
            },
        );
    }
    DefaultsPatch {
        default_agent: Some(settings.default_agent.id().to_string()),
        computer_use: Some(settings.computer_use),
        computer_use_model: Some(settings.computer_use_model.clone()),
        computer_use_display_id: match &settings.computer_use_display_id {
            Some(id) => DisplayPick::Display(id.clone()),
            None => DisplayPick::Auto,
        },
        genui_model: domain::genui_model::clamp(&settings.genui_settings()).genui_model,
        genui_fallback: Some(domain::genui_model::fallback_value(&settings.genui_settings())),
        agents,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// #EXP-1899: the watch reports each move of the switch once, and the
    /// first look (the host's start) is no move.
    #[test]
    fn the_computer_switch_watch_reports_each_move_once() {
        let mut watch = ComputerSwitchWatch::default();
        assert_eq!(watch.observe(true), None);
        assert_eq!(watch.observe(true), None);
        assert_eq!(watch.observe(false), Some(ComputerSwitchMove::Off));
        assert_eq!(watch.observe(false), None);
        assert_eq!(watch.observe(true), Some(ComputerSwitchMove::On));
        let mut off_first = ComputerSwitchWatch::default();
        assert_eq!(off_first.observe(false), None);
    }

    // -- apply_defaults_patch --------------------------------------------------

    #[test]
    fn patch_applies_valid_fields_and_ignores_invalid_field_wise() {
        let mut settings = Settings::default();
        let patch: DefaultsPatch = serde_json::from_value(serde_json::json!({
            "defaultAgent": "codex",
            "agents": {
                "claude": { "model": "opus", "ultracode": true },
                // Invalid model must NOT reset the field; the valid toggle
                // beside it still applies. EXP-690: `skipPermissions` is a
                // retired key an old server copy may still carry — it must
                // deserialize and be ignored, never fail the whole patch.
                "codex": { "model": "not-a-model", "skipPermissions": true, "ultracode": true },
                "cursor": { "model": "opus" },
            }
        }))
        .unwrap();
        assert!(apply_defaults_patch(&mut settings, &patch));
        assert_eq!(settings.default_agent, CodingAgent::Codex);
        assert_eq!(settings.claude_model, "opus");
        assert_eq!(settings.codex_model, "gpt-6.3-astra", "invalid model left untouched");
        // #EXP-2306: an old copy's `ultracode` (and S-3's `planMode`) still
        // deserializes and lands nowhere.
        let mut fresh = Settings::default();
        let retired: DefaultsPatch = serde_json::from_value(serde_json::json!({
            "agents": { "claude": { "ultracode": true, "planMode": true } }
        }))
        .unwrap();
        assert!(!apply_defaults_patch(&mut fresh, &retired));
        assert_eq!(fresh, Settings::default());
    }

    #[test]
    fn auto_rotate_accounts_is_claude_only() {
        // EXP-1082: the wire carries it on claude's entry alone …
        let wire = serde_json::to_value(defaults_wire(&Settings::default())).unwrap();
        assert_eq!(wire["agents"]["claude"]["autoRotateAccounts"], true);
        assert!(wire["agents"]["codex"].get("autoRotateAccounts").is_none());
        // … a claude patch flips it, a codex one never lands.
        let mut settings = Settings::default();
        let codex_only: DefaultsPatch = serde_json::from_value(serde_json::json!({
            "agents": { "codex": { "autoRotateAccounts": false } }
        }))
        .unwrap();
        assert!(!apply_defaults_patch(&mut settings, &codex_only));
        assert!(settings.auto_rotate_accounts);
        let claude: DefaultsPatch = serde_json::from_value(serde_json::json!({
            "agents": { "claude": { "autoRotateAccounts": false } }
        }))
        .unwrap();
        assert!(apply_defaults_patch(&mut settings, &claude));
        assert!(!settings.auto_rotate_accounts);
    }

    #[test]
    fn computer_use_rides_the_top_of_the_wire_and_an_absent_key_keeps_it() {
        // EXP-1196: off by default, and always stated by the device.
        let wire = serde_json::to_value(defaults_wire(&Settings::default())).unwrap();
        assert_eq!(wire["computerUse"], false);
        let mut settings = Settings::default();
        let on: DefaultsPatch =
            serde_json::from_value(serde_json::json!({ "computerUse": true })).unwrap();
        assert!(apply_defaults_patch(&mut settings, &on));
        assert!(settings.computer_use);
        // A save from a client that never heard of the key (or a null).
        for silent in [serde_json::json!({ "agents": {} }), serde_json::json!({ "computerUse": null })] {
            let patch: DefaultsPatch = serde_json::from_value(silent).unwrap();
            assert!(!apply_defaults_patch(&mut settings, &patch));
            assert!(settings.computer_use);
        }
    }

    /// EXP-1236: the screen-driving model rides the top of the wire beside
    /// the switch; an unknown alias changes nothing, an absent key keeps it.
    #[test]
    fn computer_use_model_rides_the_top_of_the_wire_and_refuses_unknown_aliases() {
        let wire = serde_json::to_value(defaults_wire(&Settings::default())).unwrap();
        assert_eq!(wire["computerUseModel"], "haiku");
        let mut settings = Settings::default();
        let patch: DefaultsPatch =
            serde_json::from_value(serde_json::json!({ "computerUseModel": "fable" })).unwrap();
        assert!(apply_defaults_patch(&mut settings, &patch));
        assert_eq!(settings.computer_use_model, "fable");
        for silent in [
            serde_json::json!({ "agents": {} }),
            serde_json::json!({ "computerUseModel": null }),
            serde_json::json!({ "computerUseModel": "gpt-5.6-sol" }),
        ] {
            let patch: DefaultsPatch = serde_json::from_value(silent).unwrap();
            assert!(!apply_defaults_patch(&mut settings, &patch));
            assert_eq!(settings.computer_use_model, "fable");
        }
        // An older copy's retired `sonnet` (or an old Opus id) lands as Opus.
        for retired in ["sonnet", "claude-opus-5-5"] {
            let mut settings = Settings::default();
            let patch: DefaultsPatch =
                serde_json::from_value(serde_json::json!({ "computerUseModel": retired })).unwrap();
            assert!(apply_defaults_patch(&mut settings, &patch));
            assert_eq!(settings.computer_use_model, "opus", "{retired}");
        }
    }

    /// NEW-59 / #FEED-161: the Work screen id rides the top of the wire;
    /// garbage changes nothing, null clears it to Auto, and so does a row
    /// snapshot WITHOUT the key (a remote client's Auto: the server stores
    /// no key) once the device's pick reached the server.
    /// #EXP-1919: the stored pick follows its display's id (a twin went or
    /// came), remembers its `base@connector` form, and never moves while
    /// the display is not connected.
    #[test]
    fn the_stored_pick_follows_its_displays_id_and_remembers_its_connector() {
        use crate::computer::PickedDisplay;
        let mut settings = Settings { computer_use_display_id: Some("edid:a@DP-1".into()), ..Settings::default() };
        // Seen as it is stored: only the connector form is new.
        assert!(keep_display_pick(&mut settings, Some(PickedDisplay { id: "edid:a@DP-1".into(), seen: Some("edid:a@DP-1".into()) })));
        assert!(!keep_display_pick(&mut settings, Some(PickedDisplay { id: "edid:a@DP-1".into(), seen: Some("edid:a@DP-1".into()) })));
        // Its twin went: the display carries the bare id now.
        assert!(keep_display_pick(&mut settings, Some(PickedDisplay { id: "edid:a".into(), seen: Some("edid:a@DP-1".into()) })));
        assert_eq!(settings.computer_use_display_id.as_deref(), Some("edid:a"));
        assert_eq!(settings.computer_use_display_seen.as_deref(), Some("edid:a@DP-1"));
        // Not connected, or no connector to tell it apart: nothing is lost.
        assert!(!keep_display_pick(&mut settings, None));
        assert!(!keep_display_pick(&mut settings, Some(PickedDisplay { id: "edid:a".into(), seen: None })));
        assert_eq!(settings.computer_use_display_seen.as_deref(), Some("edid:a@DP-1"));
    }

    #[test]
    fn computer_use_display_id_carries_forward_and_null_clears_it() {
        let wire = serde_json::to_value(defaults_wire(&Settings::default())).unwrap();
        assert_eq!(wire["computerUseDisplayId"], serde_json::Value::Null);
        assert!(wire.get("computerUseDisplay").is_none(), "the #1295 number is gone");
        let mut settings = Settings::default();
        let patch: DefaultsPatch =
            serde_json::from_value(serde_json::json!({ "computerUseDisplayId": "uuid-b" })).unwrap();
        assert!(apply_defaults_patch(&mut settings, &patch));
        assert_eq!(settings.computer_use_display_id.as_deref(), Some("uuid-b"));
        assert!(settings.computer_use_display_id_pushed, "the row carries the key");
        assert_eq!(serde_json::to_value(defaults_wire(&settings)).unwrap()["computerUseDisplayId"], "uuid-b");
        for silent in [
            serde_json::json!({ "computerUseDisplayId": 2 }),
            serde_json::json!({ "computerUseDisplayId": "" }),
            serde_json::json!({ "computerUseDisplayId": "x".repeat(129) }),
            // The #1295 number key is not read at all.
            serde_json::json!({ "computerUseDisplay": 1, "computerUseDisplayId": "uuid-b" }),
        ] {
            let patch: DefaultsPatch = serde_json::from_value(silent).unwrap();
            assert!(!apply_defaults_patch(&mut settings, &patch));
            assert_eq!(settings.computer_use_display_id.as_deref(), Some("uuid-b"));
        }
        let clear: DefaultsPatch =
            serde_json::from_value(serde_json::json!({ "computerUseDisplayId": null })).unwrap();
        assert!(apply_defaults_patch(&mut settings, &clear));
        assert_eq!(settings.computer_use_display_id, None);
        // uuid-b again, then the web picks Auto: the row loses the key.
        settings.computer_use_display_id = Some("uuid-b".into());
        let remote_auto: DefaultsPatch = serde_json::from_value(serde_json::json!({ "agents": {} })).unwrap();
        assert!(apply_defaults_patch(&mut settings, &remote_auto));
        assert_eq!(settings.computer_use_display_id, None);
    }

    /// #FEED-161 UPGRADE: a local pick never pushed survives a row without
    /// the key (the row predates `computerUseDisplayId`) and is pending a
    /// push; once pushed (or once the row carried the key), absent = Auto.
    #[test]
    fn an_unpushed_local_pick_survives_a_row_without_the_key_until_pushed() {
        let dir = std::env::temp_dir().join(format!("feed161-upgrade-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("settings.json");
        let mut settings = Settings { computer_use_display_id: Some("uuid-a".into()), ..Settings::default() };
        assert!(display_push_pending(&settings));
        let row: DefaultsPatch =
            serde_json::from_value(serde_json::json!({ "computerUse": true, "agents": {} })).unwrap();
        assert!(apply_defaults_patch(&mut settings, &row), "the rest of the row applies");
        assert_eq!(settings.computer_use_display_id.as_deref(), Some("uuid-a"), "never Auto before the push");
        assert!(display_push_pending(&settings), "the converge pushes it");
        // The push went through: the flag lands in settings.json.
        settings.save(&path).unwrap();
        mark_display_pushed(&path).unwrap();
        let mut settings = Settings::load(&path);
        assert!(settings.computer_use_display_id_pushed);
        assert!(!display_push_pending(&settings));
        assert!(!serde_json::to_string(&defaults_wire(&settings)).unwrap().contains("Pushed"), "never on the wire");
        // Now a row without the key is a remote Auto.
        assert!(apply_defaults_patch(&mut settings, &row));
        assert_eq!(settings.computer_use_display_id, None);
        // A device with no pick has nothing pending: absent = Auto at once.
        assert!(!display_push_pending(&Settings::default()));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Opus 5.6: an older copy's retired `sonnet` (or an Opus 5.5 id) as the
    /// claude model lands as `opus`.
    #[test]
    fn a_retired_claude_model_lands_as_opus() {
        for retired in ["sonnet", "claude-sonnet-4-5", "claude-opus-5-5"] {
            let mut settings = Settings { claude_model: "haiku".into(), ..Settings::default() };
            let patch: DefaultsPatch =
                serde_json::from_value(serde_json::json!({ "agents": { "claude": { "model": retired } } })).unwrap();
            assert!(apply_defaults_patch(&mut settings, &patch), "{retired}");
            assert_eq!(settings.claude_model, "opus", "{retired}");
        }
    }

    /// Every model is explicit: a blank model on the wire is never
    /// applied, for any agent.
    #[test]
    fn a_blank_model_is_never_applied() {
        let mut settings = Settings::default();
        settings.codex_model = "gpt-5.6-terra".into();
        let patch: DefaultsPatch = serde_json::from_value(serde_json::json!({
            "agents": {
                "codex": { "model": "" },
                "claude": { "model": "" },
            }
        }))
        .unwrap();
        assert!(!apply_defaults_patch(&mut settings, &patch));
        assert_eq!(settings.codex_model, "gpt-5.6-terra");
        assert_eq!(settings.claude_model, "opus");
    }

    /// #EXP-1734: the retired subagent and thread models are never on the
    /// wire, and an old copy still carrying them deserializes and changes
    /// nothing.
    #[test]
    fn the_retired_subagent_and_thread_models_are_ignored() {
        let wire = serde_json::to_value(defaults_wire(&Settings::default())).unwrap();
        for agent in ["claude", "codex"] {
            assert!(wire["agents"][agent].get("threadModel").is_none());
            assert!(wire["agents"][agent].get("subagentModel").is_none());
        }
        let mut settings = Settings::default();
        let patch: DefaultsPatch = serde_json::from_value(serde_json::json!({
            "agents": {
                "claude": { "subagentModel": "sonnet", "threadModel": "haiku" },
                "codex": { "threadModel": "gpt-5.6-luna" },
            }
        }))
        .unwrap();
        assert!(!apply_defaults_patch(&mut settings, &patch));
        assert_eq!(settings, Settings::default());
    }

    /// EXP-1158: `defaultAccount` is gone — an old server copy still
    /// carrying it deserializes and is ignored, never fails the patch.
    #[test]
    fn the_retired_exp_872_account_key_is_ignored() {
        let mut settings = Settings::default();
        let patch: DefaultsPatch = serde_json::from_value(serde_json::json!({
            "defaultAgent": "codex",
            "defaultAccount": "0a1b2c3d"
        }))
        .unwrap();
        assert!(apply_defaults_patch(&mut settings, &patch));
        assert_eq!(settings.default_agent, CodingAgent::Codex);
        let wire = serde_json::to_value(defaults_wire(&settings)).unwrap();
        assert_eq!(wire["defaultAgent"], "codex");
        assert!(wire.get("defaultAccount").is_none());
    }

    #[test]
    fn identical_patch_reports_unchanged() {
        let mut settings = Settings::default();
        let wire = defaults_wire(&settings);
        assert!(!apply_defaults_patch(&mut settings, &wire));
        assert_eq!(settings, Settings::default());
    }

    #[test]
    fn defaults_wire_never_serializes_null() {
        // EXP-495: capability-masked toggles must be OMITTED, not null —
        // the server's zod schema 400'd explicit nulls, silently failing
        // `devices.register` on every 0.14.10 daemon.
        let mut wire = serde_json::to_value(defaults_wire(&Settings::default())).unwrap();
        // NEW-59: Auto is the one stated null (it clears the stored pick).
        assert_eq!(wire["computerUseDisplayId"], serde_json::Value::Null);
        wire.as_object_mut().unwrap().remove("computerUseDisplayId");
        let rendered = serde_json::to_string(&wire).unwrap();
        assert!(!rendered.contains("null"), "no nulls on the wire: {rendered}");
        let codex = &wire["agents"]["codex"];
        assert!(codex.get("planMode").is_none(), "S-3: no plan-mode default");
        // EXP-690: the retired key is never advertised on any agent.
        assert!(codex.get("skipPermissions").is_none());
        let claude = &wire["agents"]["claude"];
        assert!(claude.get("skipPermissions").is_none());
        assert!(claude.get("planMode").is_none(), "S-3: no plan-mode default");
        assert!(claude.get("ultracode").is_none(), "#EXP-2306: the mode is gone");
        // EXP-849: pi is gone from the wire entirely.
        assert!(wire["agents"].get("pi").is_none());
    }

    /// #EXP-2524: the genUI keys ride the wire while on and an applied
    /// snapshot without them is Off / the default fallback.
    #[test]
    fn genui_model_rides_the_wire_and_an_absent_key_is_off() {
        let wire = serde_json::to_value(defaults_wire(&Settings::default())).unwrap();
        assert!(wire.get("genuiModel").is_none(), "Off is never stored");
        assert_eq!(wire["genuiFallback"], "haiku");
        let mut settings = Settings::default();
        let on: DefaultsPatch =
            serde_json::from_value(serde_json::json!({ "genuiModel": "opus", "genuiFallback": "off" })).unwrap();
        assert!(apply_defaults_patch(&mut settings, &on));
        assert_eq!(settings.genui_model.as_deref(), Some("opus"));
        assert_eq!(settings.genui_fallback.as_deref(), Some("off"));
        let wire = serde_json::to_value(defaults_wire(&settings)).unwrap();
        assert_eq!(wire["genuiModel"], "opus");
        assert_eq!(wire["genuiFallback"], "off");
        // A retired `sonnet` from an older copy reads as Opus.
        let retired: DefaultsPatch =
            serde_json::from_value(serde_json::json!({ "genuiModel": "sonnet", "genuiFallback": "sonnet" })).unwrap();
        assert!(apply_defaults_patch(&mut settings, &retired));
        assert_eq!((settings.genui_model.as_deref(), settings.genui_fallback.as_deref()), (Some("opus"), Some("opus")));
        let unknown: DefaultsPatch =
            serde_json::from_value(serde_json::json!({ "genuiModel": "gpt-5.6-sol", "genuiFallback": "gpt-5.6-sol" })).unwrap();
        assert!(apply_defaults_patch(&mut settings, &unknown));
        assert_eq!((settings.genui_model.clone(), settings.genui_fallback.clone()), (None, None));
        assert!(apply_defaults_patch(&mut settings, &on));
        let off: DefaultsPatch = serde_json::from_value(serde_json::json!({ "agents": {} })).unwrap();
        assert!(apply_defaults_patch(&mut settings, &off));
        assert_eq!(settings.genui_model, None, "a snapshot without the key is Off");
    }

    #[test]
    fn defaults_wire_round_trips_through_apply() {
        let mut source = Settings::default();
        source.default_agent = CodingAgent::Codex;
        source.claude_model = "haiku".into();
        source.codex_effort = "high".into();
        let wire = defaults_wire(&source);
        let mut target = Settings::default();
        assert!(apply_defaults_patch(&mut target, &wire));
        assert_eq!(target.default_agent, CodingAgent::Codex);
        assert_eq!(target.claude_model, "haiku");
        assert_eq!(target.codex_effort, "high");
    }

    /// EXP-1020: the overlay carries EVERY launch default and touches
    /// nothing else. `from` sets every field away from its default, so a
    /// launch field added later and forgotten in `overlay_launch_defaults`
    /// fails here — extend this fixture when you add one.
    #[test]
    fn overlay_carries_every_launch_default() {
        let from = Settings {
            default_agent: CodingAgent::Codex,
            claude_path: "/usr/local/bin/claude".into(),
            codex_path: "/usr/local/bin/codex".into(),
            repos_root: "/tmp/repos".into(),
            branch_prefix: "wip/".into(),
            claude_model: "haiku".into(),
            claude_effort: "xhigh".into(),
            codex_model: "gpt-5.6-terra".into(),
            codex_effort: "high".into(),
            auto_rotate_accounts: false,
            computer_use: true,
            computer_use_model: "opus".into(),
            genui_model: Some("haiku".into()),
            genui_fallback: Some("opus".into()),
            computer_use_display_id: Some("uuid-b".into()),
            computer_use_display_id_pushed: true,
            computer_use_display_seen: Some("uuid-b@2".into()),
            terminal_shell: Some("/bin/zsh".into()),
            changelog_seen_id: Some("2026-09-24".into()),
            appearance: Some("light".into()),
            emoji_recents: vec!["🎉".into()],
            tools_setup_seen: true,
            os_notifications: false,
        };
        assert_ne!(from, Settings::default(), "the fixture must differ everywhere");

        let mut onto = Settings::default();
        overlay_launch_defaults(&mut onto, &from);

        // What a launch-defaults save is allowed to change: everything in
        // `from` EXCEPT the fields other panes own.
        let expected = Settings {
            default_agent: Settings::default().default_agent,
            claude_path: Settings::default().claude_path,
            codex_path: Settings::default().codex_path,
            repos_root: Settings::default().repos_root,
            branch_prefix: Settings::default().branch_prefix,
            terminal_shell: Settings::default().terminal_shell,
            changelog_seen_id: Settings::default().changelog_seen_id,
            appearance: Settings::default().appearance,
            emoji_recents: Settings::default().emoji_recents,
            tools_setup_seen: Settings::default().tools_setup_seen,
            os_notifications: Settings::default().os_notifications,
            // Local sync bookkeeping, not a launch default.
            computer_use_display_id_pushed: Settings::default().computer_use_display_id_pushed,
            computer_use_display_seen: Settings::default().computer_use_display_seen,
            ..from.clone()
        };
        assert_eq!(onto, expected);
    }
}
