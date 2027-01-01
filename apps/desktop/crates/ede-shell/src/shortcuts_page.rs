//! #AOS-15: Settings › Keyboard › Shortcuts (`/shortcuts`): every command
//! with its keys, the person's own commands, a new key recorded in place
//! and, when the key is another's, who has it before anything changes.
//!
//! The compositor records ([`ede_protocol::Request::RecordShortcut`]): it
//! names the key as the keyboard has it, and no app and no other shortcut
//! hears the keys meanwhile. What is chosen goes into `compositor.toml`:
//! `[shortcuts]` holds only what differs from the desktop's own keys,
//! `[[custom_shortcuts]]` the person's commands. Everything here but the
//! state is a function of that table.

use ede_protocol::{keymap, RecordingState, ShortcutRecording};
use serde_json::{json, Value};
use toml::Table;

/// One key of a row: a command's id or `custom-<n>`, and which of its keys.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Key {
    pub row: String,
    pub slot: usize,
}

impl Key {
    fn parse(id: &str) -> Option<Key> {
        let (row, slot) = id.rsplit_once(':')?;
        (keymap::by_id(row).is_some() || custom_index(row).is_some()).then(|| Some(Key { row: row.into(), slot: slot.parse().ok()? })).flatten()
    }

    fn id(&self) -> String {
        format!("{}:{}", self.row, self.slot)
    }
}

fn custom_index(row: &str) -> Option<usize> {
    row.strip_prefix("custom-")?.parse().ok()
}

/// A key somebody else has, waiting for the person's word.
#[derive(Clone, Debug, PartialEq)]
struct Conflict {
    key: Key,
    trigger: String,
    owner: Owner,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Owner {
    /// Never given away: what it does.
    Reserved(&'static str),
    Row { row: String, label: String },
}

/// The dialog of an own command: which one it changes, `None` = a new one.
#[derive(Clone, Debug, PartialEq)]
struct Editor {
    index: Option<usize>,
    name: String,
    command: String,
}

/// What the page holds between two writes.
#[derive(Debug, Default)]
pub struct Page {
    recording: Option<(Key, u64)>,
    held: Vec<String>,
    refused: bool,
    conflict: Option<Conflict>,
    editor: Option<Editor>,
    /// Counts the presses: a view hears only what moved, and a field that
    /// could not record must hear so too.
    steps: u64,
}

/// What the shell does next.
#[derive(Debug, PartialEq)]
pub enum Step {
    /// The page alone changed.
    Shown,
    /// Record `key` now ([`Page::recording`] with the compositor's number).
    Record(Key),
    StopRecording,
    /// The table to write.
    Write(Table),
}

impl Page {
    /// A press on the page: `ede_shortcut {action, id?, name?, value?}`.
    pub fn press(&mut self, args: &Value, table: &Table) -> Result<Step, String> {
        self.steps += 1;
        let text = |k: &str| args.get(k).and_then(Value::as_str).unwrap_or_default();
        let id = text("id");
        match text("action") {
            "record" => {
                self.conflict = None;
                Ok(Step::Record(Key::parse(id).ok_or("no such shortcut")?))
            }
            // The field lost the keyboard.
            "stop" => {
                if self.recording.as_ref().is_none_or(|(k, _)| k.id() != id) {
                    return Ok(Step::Shown);
                }
                self.quiet();
                Ok(Step::StopRecording)
            }
            "cancel" => {
                self.conflict = None;
                Ok(Step::Shown)
            }
            "replace" => {
                let Some(conflict) = self.conflict.take() else { return Ok(Step::Shown) };
                if matches!(conflict.owner, Owner::Reserved(_)) {
                    return Ok(Step::Shown);
                }
                let mut t = table.clone();
                give_up(&mut t, &conflict.trigger)?;
                set(&mut t, &conflict.key, Some(&conflict.trigger))?;
                Ok(Step::Write(t))
            }
            "reset" => {
                let command = keymap::by_id(id).ok_or("no such shortcut")?;
                self.conflict = None;
                // Its own keys, but not one another row has by now: that is asked.
                let mut free = Vec::new();
                for (slot, trigger) in command.keys.iter().enumerate() {
                    match owner(table, trigger).filter(|o| !matches!(o, Owner::Row { row, .. } if row == id)) {
                        Some(owner) => self.conflict = Some(Conflict { key: Key { row: id.into(), slot }, trigger: trigger.to_string(), owner }),
                        None => free.push(trigger.to_string()),
                    }
                }
                let mut t = table.clone();
                write_command(&mut t, command, free)?;
                Ok(Step::Write(t))
            }
            "reset_all" => {
                self.conflict = None;
                let mut t = table.clone();
                t.remove("shortcuts");
                // A key of the desktop's the person's own command has stays with it.
                let own: Vec<String> = customs(&t).into_iter().flat_map(|c| c.keys).collect();
                for command in keymap::COMMANDS.iter().filter(|c| c.keys.iter().any(|k| own.iter().any(|o| o == k))) {
                    let rest = command.keys.iter().filter(|k| !own.iter().any(|o| o == *k)).map(|k| k.to_string()).collect();
                    write_command(&mut t, command, rest)?;
                }
                Ok(Step::Write(t))
            }
            "add" => {
                self.editor = Some(Editor { index: None, name: String::new(), command: String::new() });
                Ok(Step::Shown)
            }
            "edit" => {
                let index = custom_index(id).ok_or("no such shortcut")?;
                let custom = customs(table).into_iter().nth(index).ok_or("no such shortcut")?;
                self.editor = Some(Editor { index: Some(index), name: custom.name, command: custom.command });
                Ok(Step::Shown)
            }
            "close" => {
                self.editor = None;
                Ok(Step::Shown)
            }
            "save" => {
                let (name, command) = (text("name").trim(), text("value").trim());
                if name.is_empty() || command.is_empty() {
                    // What was typed stays: the feed writes the fields again.
                    if let Some(editor) = self.editor.as_mut() {
                        (editor.name, editor.command) = (name.into(), command.into());
                    }
                    return Ok(Step::Shown);
                }
                let Some(editor) = self.editor.take() else { return Ok(Step::Shown) };
                let mut t = table.clone();
                let mut list = customs(&t);
                match editor.index.and_then(|i| list.get_mut(i)) {
                    Some(custom) => (custom.name, custom.command) = (name.into(), command.into()),
                    None => list.push(Custom { name: name.into(), command: command.into(), keys: Vec::new() }),
                }
                write_customs(&mut t, list);
                Ok(Step::Write(t))
            }
            "remove" => {
                let index = custom_index(id).ok_or("no such shortcut")?;
                self.conflict = None;
                let mut t = table.clone();
                let mut list = customs(&t);
                if index < list.len() {
                    list.remove(index);
                }
                write_customs(&mut t, list);
                Ok(Step::Write(t))
            }
            other => Err(format!("{other}: no such action")),
        }
    }

    /// The compositor records `key`.
    pub fn records(&mut self, key: Key, id: u64) {
        self.quiet();
        self.recording = Some((key, id));
    }

    fn quiet(&mut self) {
        self.recording = None;
        self.held.clear();
        self.refused = false;
    }

    /// What the keys did; an event of an earlier recording says nothing.
    pub fn heard(&mut self, event: &ShortcutRecording, table: &Table) -> Result<Step, String> {
        let Some(key) = self.recording.as_ref().filter(|(_, id)| *id == event.id).map(|(key, _)| key.clone()) else { return Ok(Step::Shown) };
        match event.state {
            RecordingState::Held => {
                self.held = keymap::caps(&event.keys);
                self.refused = false;
                Ok(Step::Shown)
            }
            RecordingState::Refused => {
                self.refused = true;
                Ok(Step::Shown)
            }
            RecordingState::Cancelled => {
                self.quiet();
                Ok(Step::Shown)
            }
            RecordingState::Cleared => {
                self.quiet();
                let mut t = table.clone();
                set(&mut t, &key, None)?;
                Ok(Step::Write(t))
            }
            RecordingState::Recorded => {
                self.quiet();
                match owner(table, &event.keys) {
                    Some(Owner::Row { row, .. }) if row == key.row => Ok(Step::Shown),
                    Some(owner) => {
                        self.conflict = Some(Conflict { key, trigger: event.keys.clone(), owner });
                        Ok(Step::Shown)
                    }
                    None => {
                        let mut t = table.clone();
                        set(&mut t, &key, Some(&event.keys))?;
                        Ok(Step::Write(t))
                    }
                }
            }
        }
    }

    /// `/shortcuts`.
    pub fn feed(&self, table: &Table) -> Value {
        let row = |id: &str, label: &str, command: &str, keys: &[String], slots: usize, changed: bool| {
            let keys: Vec<Value> = (0..slots.max(keys.len()).max(1))
                .map(|slot| {
                    let key = Key { row: id.into(), slot };
                    let recording = self.recording.as_ref().is_some_and(|(k, _)| *k == key);
                    json!({
                        "id": key.id(),
                        "caps": keys.get(slot).map(|k| keymap::caps(k)).unwrap_or_default(),
                        "recording": recording,
                        "pending": if recording { self.held.clone() } else { Vec::new() },
                    })
                })
                .collect();
            let here = self.recording.as_ref().is_some_and(|(k, _)| k.row == id);
            let conflict = self.conflict.as_ref().filter(|c| c.key.row == id);
            json!({
                "id": id,
                "label": label,
                "note": if here && self.refused { "Add Ctrl, Alt or Super" } else { command },
                "keys": keys,
                "changed": changed,
                "conflict": conflict.map(|c| conflict_json(c)).unwrap_or(json!({"shown": false, "caps": [], "text": "", "replace": false})),
            })
        };
        let groups: Vec<Value> = keymap::GROUPS
            .iter()
            .map(|group| {
                let rows: Vec<Value> = keymap::COMMANDS
                    .iter()
                    .filter(|c| c.group == *group)
                    .map(|c| {
                        let keys = keys_of(table, c);
                        let changed = keys != c.keys;
                        row(c.id, c.label, "", &keys, c.keys.len(), changed)
                    })
                    .collect();
                json!({"title": group, "rows": rows})
            })
            .collect();
        let custom: Vec<Value> = customs(table).iter().enumerate().map(|(i, c)| row(&format!("custom-{i}"), &c.name, &c.command, &c.keys, 1, false)).collect();
        let changed = keymap::COMMANDS.iter().any(|c| keys_of(table, c) != c.keys);
        let editor = self.editor.as_ref();
        json!({
            "groups": groups,
            "custom": custom,
            "changed": changed,
            "steps": self.steps,
            "editor": {
                "open": editor.is_some(),
                "title": if editor.is_some_and(|e| e.index.is_some()) { "Edit shortcut" } else { "Add shortcut" },
                "confirm": if editor.is_some_and(|e| e.index.is_some()) { "Save" } else { "Add" },
                "name": editor.map(|e| e.name.clone()).unwrap_or_default(),
                "command": editor.map(|e| e.command.clone()).unwrap_or_default(),
            },
        })
    }
}

fn conflict_json(c: &Conflict) -> Value {
    let (text, replace) = match &c.owner {
        Owner::Reserved(what) => (format!("Reserved: {what}"), false),
        Owner::Row { label, .. } => (format!("Used by {label}"), true),
    };
    json!({"shown": true, "caps": keymap::caps(&c.trigger), "text": text, "replace": replace})
}

/// A trigger as the compositor writes it, whatever a hand wrote into the file.
fn normal(trigger: &str) -> String {
    let mut parts: Vec<&str> = trigger.split('+').map(str::trim).collect();
    let key = parts.pop().unwrap_or_default();
    let has = |names: &[&str]| parts.iter().any(|p| names.iter().any(|n| p.eq_ignore_ascii_case(n)));
    let mut out = String::new();
    for (names, name) in [(&["CTRL", "CONTROL"][..], "CTRL+"), (&["ALT"][..], "ALT+"), (&["SHIFT"][..], "SHIFT+"), (&["LOGO", "SUPER"][..], "LOGO+")] {
        if has(names) {
            out.push_str(name);
        }
    }
    out + &if key.chars().count() == 1 { key.to_lowercase() } else { key.to_string() }
}

fn strings(value: Option<&toml::Value>) -> Vec<String> {
    value.and_then(|v| v.as_array()).map(|a| a.iter().filter_map(|v| v.as_str()).map(normal).collect()).unwrap_or_default()
}

/// The keys `command` has now.
fn keys_of(table: &Table, command: &keymap::Command) -> Vec<String> {
    match table.get("shortcuts").and_then(|s| s.get(command.id)) {
        Some(keys) => strings(Some(keys)),
        None => command.keys.iter().map(|k| k.to_string()).collect(),
    }
}

/// One `[[custom_shortcuts]]`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Custom {
    pub name: String,
    pub command: String,
    pub keys: Vec<String>,
}

pub fn customs(table: &Table) -> Vec<Custom> {
    let text = |t: &toml::Value, k: &str| t.get(k).and_then(|v| v.as_str()).unwrap_or_default().to_string();
    table.get("custom_shortcuts").and_then(|v| v.as_array()).map(|a| a.iter().map(|t| Custom { name: text(t, "name"), command: text(t, "command"), keys: strings(t.get("keys")) }).collect()).unwrap_or_default()
}

fn array(keys: Vec<String>) -> toml::Value {
    toml::Value::Array(keys.into_iter().map(toml::Value::String).collect())
}

fn write_customs(table: &mut Table, list: Vec<Custom>) {
    if list.is_empty() {
        table.remove("custom_shortcuts");
        return;
    }
    let list = list.into_iter().map(|c| {
        let mut t = Table::new();
        t.insert("name".into(), toml::Value::String(c.name));
        t.insert("command".into(), toml::Value::String(c.command));
        t.insert("keys".into(), array(c.keys));
        toml::Value::Table(t)
    });
    table.insert("custom_shortcuts".into(), toml::Value::Array(list.collect()));
}

/// `command` has `keys` from now on; its stock keys are no entry at all.
fn write_command(table: &mut Table, command: &keymap::Command, keys: Vec<String>) -> Result<(), String> {
    let entry = table.entry("shortcuts").or_insert(toml::Value::Table(Table::new()));
    let shortcuts = entry.as_table_mut().ok_or("[shortcuts] is not a table")?;
    if keys == command.keys {
        shortcuts.remove(command.id);
    } else {
        shortcuts.insert(command.id.into(), array(keys));
    }
    if shortcuts.is_empty() {
        table.remove("shortcuts");
    }
    Ok(())
}

/// Who has `trigger`.
pub fn owner(table: &Table, trigger: &str) -> Option<Owner> {
    if let Some(what) = keymap::reserved(trigger) {
        return Some(Owner::Reserved(what));
    }
    let row = |row: String, label: &str| Some(Owner::Row { row, label: label.to_string() });
    if let Some((i, custom)) = customs(table).iter().enumerate().find(|(_, c)| c.keys.iter().any(|k| k == trigger)) {
        return row(format!("custom-{i}"), &custom.name);
    }
    let command = keymap::COMMANDS.iter().find(|c| keys_of(table, c).iter().any(|k| k == trigger))?;
    row(command.id.into(), command.label)
}

/// Whoever has `trigger` has it no longer.
fn give_up(table: &mut Table, trigger: &str) -> Result<(), String> {
    let mut list = customs(table);
    if list.iter().any(|c| c.keys.iter().any(|k| k == trigger)) {
        list.iter_mut().for_each(|c| c.keys.retain(|k| k != trigger));
        write_customs(table, list);
    }
    for command in keymap::COMMANDS {
        let mut keys = keys_of(table, command);
        if keys.iter().any(|k| k == trigger) {
            keys.retain(|k| k != trigger);
            write_command(table, command, keys)?;
        }
    }
    Ok(())
}

/// `key` is `trigger` from now on; `None` = no key.
fn set(table: &mut Table, key: &Key, trigger: Option<&str>) -> Result<(), String> {
    let change = |keys: &mut Vec<String>| {
        if key.slot < keys.len() {
            keys.remove(key.slot);
        }
        if let Some(trigger) = trigger {
            keys.insert(key.slot.min(keys.len()), trigger.to_string());
        }
    };
    if let Some(index) = custom_index(&key.row) {
        let mut list = customs(table);
        change(&mut list.get_mut(index).ok_or("no such shortcut")?.keys);
        write_customs(table, list);
        return Ok(());
    }
    let command = keymap::by_id(&key.row).ok_or("no such shortcut")?;
    let mut keys = keys_of(table, command);
    change(&mut keys);
    write_command(table, command, keys)
}

/// The first-run wizard's import: `list` after the person's own commands;
/// a key that has an owner already is left out.
pub fn with_customs(table: &Table, list: Vec<Custom>) -> Table {
    let mut t = table.clone();
    for mut custom in list {
        if customs(&t).iter().any(|c| c.name == custom.name && c.command == custom.command) {
            continue;
        }
        custom.keys.retain(|k| owner(&t, k).is_none());
        let mut all = customs(&t);
        all.push(custom);
        write_customs(&mut t, all);
    }
    t
}

#[cfg(test)]
mod tests {
    use super::*;

    fn heard(page: &mut Page, table: &Table, state: RecordingState, keys: &str) -> Step {
        page.heard(&ShortcutRecording { id: 1, state, keys: keys.into() }, table).unwrap()
    }

    fn record(page: &mut Page, id: &str, table: &Table) {
        let Step::Record(key) = page.press(&json!({"action": "record", "id": id}), table).unwrap() else { panic!() };
        page.records(key, 1);
    }

    fn write(step: Step) -> Table {
        let Step::Write(t) = step else { panic!("{step:?}") };
        t
    }

    fn row(page: &Page, table: &Table, id: &str) -> Value {
        let feed = page.feed(table);
        let groups = feed["groups"].as_array().unwrap().iter().flat_map(|g| g["rows"].as_array().unwrap()).chain(feed["custom"].as_array().unwrap());
        groups.clone().find(|r| r["id"] == id).unwrap().clone()
    }

    #[test]
    fn a_free_key_is_written_and_only_what_differs_stays_in_the_file() {
        let (mut page, t) = (Page::default(), Table::new());
        record(&mut page, "terminal:0", &t);
        assert_eq!(heard(&mut page, &t, RecordingState::Held, "CTRL+ALT"), Step::Shown);
        assert_eq!(row(&page, &t, "terminal")["keys"][0], json!({"id": "terminal:0", "caps": ["Ctrl", "Alt", "T"], "recording": true, "pending": ["Ctrl", "Alt"]}));
        let t = write(heard(&mut page, &t, RecordingState::Recorded, "LOGO+Return"));
        assert_eq!(t.to_string(), "[shortcuts]\nterminal = [\"LOGO+Return\"]\n");
        let terminal = row(&page, &t, "terminal");
        assert_eq!((terminal["keys"][0]["caps"].clone(), terminal["changed"].clone()), (json!(["Super", "Enter"]), json!(true)));
        let t = write(page.press(&json!({"action": "reset", "id": "terminal"}), &t).unwrap());
        assert!(t.is_empty(), "{t}");
    }

    #[test]
    fn a_taken_key_changes_hands_only_when_the_person_says_so() {
        let (mut page, t) = (Page::default(), Table::new());
        record(&mut page, "terminal:0", &t);
        assert_eq!(heard(&mut page, &t, RecordingState::Recorded, "LOGO+a"), Step::Shown);
        assert_eq!(row(&page, &t, "terminal")["conflict"], json!({"shown": true, "caps": ["Super", "A"], "text": "Used by Assistant", "replace": true}));
        let t = write(page.press(&json!({"action": "replace"}), &t).unwrap());
        assert_eq!((row(&page, &t, "terminal")["keys"][0]["caps"].clone(), row(&page, &t, "agent.toggle")["keys"][0]["caps"].clone()), (json!(["Super", "A"]), json!([])));
        assert_eq!(row(&page, &t, "terminal")["conflict"]["shown"], false);
        // The Assistant wants its key back: asked again, not taken.
        let same = write(page.press(&json!({"action": "reset", "id": "agent.toggle"}), &t).unwrap());
        assert_eq!(same, t);
        assert_eq!(row(&page, &t, "agent.toggle")["conflict"]["text"], "Used by Terminal");
        let back = write(page.press(&json!({"action": "reset_all"}), &t).unwrap());
        assert!(back.is_empty() && !page.feed(&back)["changed"].as_bool().unwrap());
    }

    #[test]
    fn a_reserved_key_is_never_given_away() {
        let (mut page, t) = (Page::default(), Table::new());
        record(&mut page, "lock:1", &t);
        heard(&mut page, &t, RecordingState::Recorded, "ALT+Tab");
        assert_eq!(row(&page, &t, "lock")["conflict"], json!({"shown": true, "caps": ["Alt", "Tab"], "text": "Reserved: Switch windows", "replace": false}));
        assert_eq!(page.press(&json!({"action": "replace"}), &t), Ok(Step::Shown));
    }

    #[test]
    fn a_second_key_an_empty_one_and_the_same_one() {
        let (mut page, t) = (Page::default(), Table::new());
        record(&mut page, "lock:1", &t);
        assert_eq!(heard(&mut page, &t, RecordingState::Recorded, "LOGO+l"), Step::Shown, "it has it already");
        record(&mut page, "lock:0", &t);
        let t = write(heard(&mut page, &t, RecordingState::Cleared, ""));
        let keys = row(&page, &t, "lock")["keys"].clone();
        assert_eq!((keys[0]["caps"].clone(), keys[1]["caps"].clone()), (json!(["Ctrl", "Alt", "L"]), json!([])));
        record(&mut page, "lock:1", &t);
        let t = write(heard(&mut page, &t, RecordingState::Recorded, "Pause"));
        assert_eq!(t["shortcuts"]["lock"], array(vec!["CTRL+ALT+l".into(), "Pause".into()]));
    }

    #[test]
    fn a_letter_alone_says_what_is_missing_and_an_old_recording_nothing() {
        let (mut page, t) = (Page::default(), Table::new());
        record(&mut page, "terminal:0", &t);
        heard(&mut page, &t, RecordingState::Refused, "");
        assert_eq!(row(&page, &t, "terminal")["note"], "Add Ctrl, Alt or Super");
        page.heard(&ShortcutRecording { id: 7, state: RecordingState::Cancelled, keys: String::new() }, &t).unwrap();
        assert_eq!(row(&page, &t, "terminal")["keys"][0]["recording"], true);
        assert_eq!(page.press(&json!({"action": "stop", "id": "lock:0"}), &t), Ok(Step::Shown));
        assert_eq!(page.press(&json!({"action": "stop", "id": "terminal:0"}), &t), Ok(Step::StopRecording));
    }

    #[test]
    fn the_persons_own_commands() {
        let (mut page, t) = (Page::default(), Table::new());
        page.press(&json!({"action": "add"}), &t).unwrap();
        assert_eq!(page.feed(&t)["editor"]["open"], true);
        assert_eq!(page.press(&json!({"action": "save", "name": " ", "value": "nemo"}), &t), Ok(Step::Shown), "a name is needed");
        let t = write(page.press(&json!({"action": "save", "name": "Files", "value": "nemo"}), &t).unwrap());
        assert_eq!(page.feed(&t)["editor"]["open"], false);
        record(&mut page, "custom-0:0", &t);
        let t = write(heard(&mut page, &t, RecordingState::Recorded, "LOGO+e"));
        let files = row(&page, &t, "custom-0");
        assert_eq!((files["label"].clone(), files["note"].clone(), files["keys"][0]["caps"].clone()), (json!("Files"), json!("nemo"), json!(["Super", "E"])));
        assert_eq!(owner(&t, "LOGO+e"), Some(Owner::Row { row: "custom-0".into(), label: "Files".into() }));
        page.press(&json!({"action": "edit", "id": "custom-0"}), &t).unwrap();
        let t = write(page.press(&json!({"action": "save", "name": "Files", "value": "nemo ~"}), &t).unwrap());
        assert_eq!(customs(&t), [Custom { name: "Files".into(), command: "nemo ~".into(), keys: vec!["LOGO+e".into()] }], "the key stays");
        assert!(write(page.press(&json!({"action": "remove", "id": "custom-0"}), &t).unwrap()).is_empty());
    }

    #[test]
    fn an_import_keeps_what_is_there() {
        let files = Custom { name: "Files".into(), command: "nemo".into(), keys: vec!["LOGO+e".into(), "ALT+F4".into()] };
        let t = with_customs(&Table::new(), vec![files.clone()]);
        assert_eq!(customs(&t)[0].keys, ["LOGO+e"], "Alt+F4 closes a window here");
        assert_eq!(with_customs(&t, vec![files]), t, "twice is once");
    }

    #[test]
    fn a_key_written_by_hand_is_the_same_key() {
        assert_eq!(normal("super + shift+E"), "SHIFT+LOGO+e");
        assert_eq!(normal("Control+Alt+Page_Up"), "CTRL+ALT+Page_Up");
    }
}
