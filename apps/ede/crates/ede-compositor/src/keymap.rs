//! #AOS-15: the person's own keyboard shortcuts (`[shortcuts]` and
//! `[[custom_shortcuts]]`), laid over the ones the desktop comes with, and
//! the recording of a new one in Settings.
//!
//! A command of [`ede_protocol::keymap`] the config names runs on the keys
//! the config gives it and on those alone: its stock keys go to the app.
//! Everything else stays with [`crate::hotkeys::decide`] and
//! [`crate::input::binding`].

use std::time::Duration;

use ede_protocol::{keymap, RecordingState, ShortcutRecording};
use smithay::{
    input::keyboard::{keysyms, Keysym, KeysymHandle, ModifiersState},
    reexports::{
        calloop::{
            timer::{TimeoutAction, Timer},
            RegistrationToken,
        },
        wayland_server::protocol::wl_surface::WlSurface,
    },
};

use crate::{
    config::Config,
    hotkeys::{names, Hotkey, Shot},
    input::Action,
    shortcuts::Trigger,
    state::Ede,
    workspaces::Push,
};

/// A recording nobody ends is over after this.
const RECORDING_ENDS: Duration = Duration::from_secs(15);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Run {
    Hotkey(Hotkey),
    Action(Action),
}

#[derive(Debug, Clone, Default)]
pub struct Keymap {
    /// The person's keys.
    set: Vec<(Trigger, Run)>,
    /// The stock keys of every command the person gave others.
    freed: Vec<Trigger>,
}

/// What the person's keymap says of a key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mapped {
    Run(Run),
    /// A stock key that was given up: the app's.
    Freed,
}

impl Keymap {
    /// The first key two entries name is the first entry's (Settings never
    /// writes one twice).
    pub fn new(config: &Config) -> Result<Keymap, String> {
        let mut map = Keymap::default();
        for (id, keys) in &config.shortcuts {
            let command = keymap::by_id(id).ok_or_else(|| format!("[shortcuts] has no {id:?}"))?;
            let run = run_of(id).ok_or_else(|| format!("[shortcuts] {id} does nothing"))?;
            map.freed.extend(command.keys.iter().filter_map(|k| Trigger::parse(k)));
            for key in keys {
                map.set.push((usable(key).map_err(|e| format!("[shortcuts] {id}: {e}"))?, run));
            }
        }
        for (i, custom) in config.custom_shortcuts.iter().enumerate() {
            for key in &custom.keys {
                map.set.push((usable(key).map_err(|e| format!("[[custom_shortcuts]] {:?}: {e}", custom.name))?, Run::Action(Action::Custom(i))));
            }
        }
        Ok(map)
    }

    /// `base` = the key's own keysym, whatever Shift or Alt make of it.
    pub fn lookup(&self, mods: &ModifiersState, base: Keysym, modified: Keysym) -> Option<Mapped> {
        let hit = |t: &Trigger| t.matches(mods, base) || t.matches(mods, modified);
        if let Some((_, run)) = self.set.iter().find(|(t, _)| hit(t)) {
            return Some(Mapped::Run(*run));
        }
        self.freed.iter().any(hit).then_some(Mapped::Freed)
    }

    /// Is `trigger` the desktop's, so that no app's global shortcut gets it?
    pub fn taken(&self, trigger: &Trigger) -> bool {
        let stock = |keys: &[&str]| keys.iter().any(|k| Trigger::parse(k).as_ref() == Some(trigger));
        self.set.iter().any(|(t, _)| t == trigger) || keymap::RESERVED.iter().any(|(_, keys)| stock(keys)) || (keymap::COMMANDS.iter().any(|c| stock(c.keys)) && !self.freed.contains(trigger))
    }
}

/// `key` as a trigger a shortcut may have.
fn usable(key: &str) -> Result<Trigger, String> {
    let trigger = Trigger::parse(key).ok_or_else(|| format!("{key:?} is no key"))?;
    if !trigger.allowed() {
        return Err(format!("{key} types something: it needs CTRL, ALT or LOGO"));
    }
    if let Some(what) = keymap::reserved(&trigger.describe()) {
        return Err(format!("{key} is taken: {what}"));
    }
    Ok(trigger)
}

fn run_of(id: &str) -> Option<Run> {
    let action = |a| Some(Run::Action(a));
    let hotkey = |h| Some(Run::Hotkey(h));
    match id {
        names::TERMINAL => hotkey(Hotkey::Terminal),
        names::AGENT_TOGGLE => hotkey(Hotkey::AgentToggle),
        names::SPACES_TOGGLE => hotkey(Hotkey::SpacesToggle),
        names::CLIPBOARD_TOGGLE => hotkey(Hotkey::ClipboardToggle),
        names::NOTIFICATIONS_OPEN => hotkey(Hotkey::NotificationsOpen),
        names::NOTIFICATIONS_CLEAR => hotkey(Hotkey::NotificationsClear),
        names::EXPO_TOGGLE => hotkey(Hotkey::ExpoToggle),
        names::SCALE_TOGGLE => hotkey(Hotkey::ScaleToggle),
        names::SCREENSHOT => hotkey(Hotkey::Screenshot(Shot::Screen, false)),
        names::SCREENSHOT_CLIP => hotkey(Hotkey::Screenshot(Shot::Screen, true)),
        names::SCREENSHOT_AREA => hotkey(Hotkey::Screenshot(Shot::Area, false)),
        names::SCREENSHOT_AREA_CLIP => hotkey(Hotkey::Screenshot(Shot::Area, true)),
        names::SCREENSHOT_WINDOW => hotkey(Hotkey::Screenshot(Shot::Window, false)),
        names::SCREENSHOT_WINDOW_CLIP => hotkey(Hotkey::Screenshot(Shot::Window, true)),
        "desktop.show" => action(Action::ShowDesktop),
        "layout.next" => action(Action::NextLayout(true)),
        "layout.prev" => action(Action::NextLayout(false)),
        "lock" => action(Action::Lock),
        "logout" => action(Action::Quit),
        "window.close" => action(Action::Close),
        "window.maximize" => action(Action::ToggleMaximized),
        "window.restore" => action(Action::Unmaximize),
        "window.move" => action(Action::BeginMove),
        "window.resize" => action(Action::BeginResize),
        "window.menu" => action(Action::WindowMenu),
        "window.tile-left" => action(Action::PushTile(Push::Left)),
        "window.tile-right" => action(Action::PushTile(Push::Right)),
        "window.tile-up" => action(Action::PushTile(Push::Up)),
        "window.tile-down" => action(Action::PushTile(Push::Down)),
        "window.display-left" => action(Action::MoveToOutput(Push::Left)),
        "window.display-right" => action(Action::MoveToOutput(Push::Right)),
        "window.display-up" => action(Action::MoveToOutput(Push::Up)),
        "window.display-down" => action(Action::MoveToOutput(Push::Down)),
        "workspace.prev" => action(Action::WorkspaceStep(-1)),
        "workspace.next" => action(Action::WorkspaceStep(1)),
        "window.workspace-prev" => action(Action::MoveToWorkspaceStep(-1)),
        "window.workspace-next" => action(Action::MoveToWorkspaceStep(1)),
        _ => None,
    }
}

/// The key's own keysym (`1` for Shift+1, `Print` for Alt+Print).
pub fn base_sym(handle: &KeysymHandle<'_>) -> Keysym {
    handle.raw_latin_sym_or_raw_current_sym().unwrap_or_else(|| handle.modified_sym())
}

/// A shortcut being recorded.
#[derive(Debug)]
pub struct Recording {
    id: u64,
    /// What had the keyboard when it began: another focus ends it.
    focus: Option<WlSurface>,
    timer: Option<RegistrationToken>,
    held: String,
}

/// What a pressed key does to a recording; pure so it can be tested.
/// `None` = a modifier alone.
fn recorded(mods: &ModifiersState, base: Keysym) -> Option<(RecordingState, String)> {
    let sym = base.raw();
    if is_modifier(sym) {
        return None;
    }
    let plain = !(mods.ctrl || mods.alt || mods.shift || mods.logo);
    if plain && sym == keysyms::KEY_Escape {
        return Some((RecordingState::Cancelled, String::new()));
    }
    if plain && sym == keysyms::KEY_BackSpace {
        return Some((RecordingState::Cleared, String::new()));
    }
    // Written and read again: what is recorded is what the config takes.
    let trigger = Trigger::parse(&Trigger { ctrl: mods.ctrl, alt: mods.alt, shift: mods.shift, logo: mods.logo, sym }.describe());
    match trigger.filter(Trigger::allowed) {
        Some(t) => Some((RecordingState::Recorded, t.describe())),
        None => Some((RecordingState::Refused, String::new())),
    }
}

fn is_modifier(sym: u32) -> bool {
    (keysyms::KEY_Shift_L..=keysyms::KEY_Hyper_R).contains(&sym) || (keysyms::KEY_ISO_Lock..=keysyms::KEY_ISO_Level5_Lock).contains(&sym) || matches!(sym, keysyms::KEY_Num_Lock | keysyms::KEY_Mode_switch)
}

fn held(mods: &ModifiersState) -> String {
    [(mods.ctrl, "CTRL"), (mods.alt, "ALT"), (mods.shift, "SHIFT"), (mods.logo, "LOGO")].iter().filter(|(on, _)| *on).map(|(_, name)| *name).collect::<Vec<_>>().join("+")
}

impl Ede {
    /// Settings asked for the next keys ([`ede_protocol::Request::RecordShortcut`]).
    /// Its number (the last one's when it is only ended).
    pub fn record_shortcut(&mut self, on: bool) -> u64 {
        self.recording_ends(None);
        if !on {
            return self.hotkeys.recordings;
        }
        let timer = self.loop_handle.insert_source(Timer::from_duration(RECORDING_ENDS), |_, _, ede| {
            // The timer is this one: nothing left to remove.
            if let Some(recording) = ede.hotkeys.recording.as_mut() {
                recording.timer = None;
            }
            ede.recording_ends(Some(RecordingState::Cancelled));
            TimeoutAction::Drop
        });
        let focus = self.desk.seat.get_keyboard().and_then(|k| k.current_focus());
        self.hotkeys.recordings += 1;
        let id = self.hotkeys.recordings;
        self.hotkeys.recording = Some(Recording { id, focus, timer: timer.ok(), held: String::new() });
        id
    }

    /// The recording is over; `why` = the shell hears so.
    pub fn recording_ends(&mut self, why: Option<RecordingState>) {
        let Some(recording) = self.hotkeys.recording.take() else { return };
        if let Some(timer) = recording.timer {
            self.loop_handle.remove(timer);
        }
        if let Some(state) = why {
            self.recording_event(ShortcutRecording { id: recording.id, state, keys: String::new() });
        }
    }

    fn recording_event(&mut self, event: ShortcutRecording) {
        self.emit_to_shell(ede_protocol::events::SHORTCUT_RECORDING, serde_json::to_value(event).unwrap_or_default());
    }

    /// Does a recording take the key that comes now? It ends first where
    /// the keys are no longer Settings': another window has them, or the shell is gone.
    pub(crate) fn recording_takes(&mut self, sealed: bool) -> bool {
        let Some(recording) = &self.hotkeys.recording else { return false };
        let focus = self.desk.seat.get_keyboard().and_then(|k| k.current_focus());
        if sealed || recording.focus != focus || !self.shell_listening() {
            self.recording_ends(Some(RecordingState::Cancelled));
            return false;
        }
        true
    }

    /// A key while a shortcut is recorded.
    pub(crate) fn recording_key(&mut self, mods: &ModifiersState, base: Keysym, pressed: bool) {
        let Some(recording) = self.hotkeys.recording.as_mut() else { return };
        match pressed.then(|| recorded(mods, base)).flatten() {
            Some((state, keys)) => {
                let id = recording.id;
                if state != RecordingState::Refused {
                    self.recording_ends(None);
                }
                self.recording_event(ShortcutRecording { id, state, keys });
            }
            None => {
                let keys = held(mods);
                if recording.held != keys {
                    recording.held = keys.clone();
                    let id = recording.id;
                    self.recording_event(ShortcutRecording { id, state: RecordingState::Held, keys });
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use smithay::backend::input::KeyState;

    use super::*;
    use crate::hotkeys::{decide, Hotkeys};

    fn map(text: &str) -> Keymap {
        Keymap::new(&Config::parse(text).unwrap()).unwrap()
    }

    fn look(map: &Keymap, trigger: &str) -> Option<Mapped> {
        let t = Trigger::parse(trigger).unwrap();
        map.lookup(&t.mods(), Keysym::new(t.sym), Keysym::new(t.syms()[t.shift as usize]))
    }

    /// The table says what the desktop does: every stock key runs its command.
    #[test]
    fn the_table_is_what_the_stock_keys_run() {
        for command in keymap::COMMANDS {
            let run = run_of(command.id).unwrap_or_else(|| panic!("{} runs nothing", command.id));
            for key in command.keys {
                let t = Trigger::parse(key).unwrap();
                assert_eq!(t.describe(), *key, "written as the table writes it");
                let sym = t.syms()[t.shift as usize];
                let (_, hotkey) = decide(&mut Hotkeys::default(), &t.mods(), sym, KeyState::Pressed, true);
                let stock = hotkey.map(Run::Hotkey).or_else(|| crate::input::binding(&t.mods(), sym).map(Run::Action));
                assert_eq!(stock.as_ref(), Some(&run), "{key}");
            }
        }
        for (_, keys) in keymap::RESERVED {
            for key in *keys {
                assert_eq!(Trigger::parse(key).unwrap().describe(), *key);
            }
        }
    }

    #[test]
    fn a_changed_command_runs_on_its_own_keys_alone() {
        let m = map("[shortcuts]\n\"window.close\" = [\"LOGO+q\", \"CTRL+odiaeresis\"]\nlock = []\n[[custom_shortcuts]]\nname = \"Files\"\ncommand = \"nemo\"\nkeys = [\"LOGO+e\"]\n");
        assert_eq!(look(&m, "LOGO+q"), Some(Mapped::Run(Run::Action(Action::Close))));
        assert_eq!(look(&m, "CTRL+odiaeresis"), Some(Mapped::Run(Run::Action(Action::Close))));
        assert_eq!(look(&m, "ALT+F4"), Some(Mapped::Freed));
        assert_eq!(look(&m, "LOGO+l"), Some(Mapped::Freed), "no keys at all");
        assert_eq!(look(&m, "LOGO+e"), Some(Mapped::Run(Run::Action(Action::Custom(0)))));
        assert_eq!(look(&m, "ALT+F10"), None, "untouched: the stock tables'");
    }

    #[test]
    fn a_stock_key_can_change_hands() {
        let m = map("[shortcuts]\nterminal = [\"LOGO+a\"]\n\"agent.toggle\" = []\n");
        assert_eq!(look(&m, "LOGO+a"), Some(Mapped::Run(Run::Hotkey(Hotkey::Terminal))));
    }

    #[test]
    fn apps_get_no_key_the_desktop_has() {
        let m = map("[shortcuts]\n\"window.close\" = [\"LOGO+q\"]\n");
        let taken = |t: &str| m.taken(&Trigger::parse(t).unwrap());
        assert!(taken("LOGO+q") && taken("ALT+F10") && taken("ALT+Tab") && taken("LOGO+a"));
        assert!(!taken("ALT+F4") && !taken("CTRL+ALT+r"));
    }

    #[test]
    fn a_recording_ends_with_keys_nothing_or_goes_on() {
        let none = ModifiersState::default();
        let ctrl = ModifiersState { ctrl: true, shift: true, ..Default::default() };
        let of = |mods: &ModifiersState, sym| recorded(mods, Keysym::new(sym));
        assert_eq!(of(&none, keysyms::KEY_Escape), Some((RecordingState::Cancelled, String::new())));
        assert_eq!(of(&none, keysyms::KEY_BackSpace), Some((RecordingState::Cleared, String::new())));
        assert_eq!(of(&none, keysyms::KEY_x), Some((RecordingState::Refused, String::new())), "which key is not said");
        assert_eq!(of(&ctrl, keysyms::KEY_Control_L), None);
        assert_eq!(of(&ctrl, keysyms::KEY_ISO_Level3_Shift), None);
        assert_eq!(of(&ctrl, keysyms::KEY_1), Some((RecordingState::Recorded, "CTRL+SHIFT+1".into())));
        assert_eq!(of(&ctrl, keysyms::KEY_odiaeresis), Some((RecordingState::Recorded, "CTRL+SHIFT+odiaeresis".into())));
        assert_eq!(of(&none, keysyms::KEY_F9), Some((RecordingState::Recorded, "F9".into())));
        assert_eq!(held(&ctrl), "CTRL+SHIFT");
    }
}
