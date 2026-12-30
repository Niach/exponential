//! #EXP-2939: a connected ARC in arcOS' Settings (`runner::pages::clis`): the
//! pages of the ARC's window as one, drawn from the same templates
//! (`ui/package.json`) and the same data ([`super::view`]). The daemon keeps
//! one while somebody looks at it.

use std::path::Path;

use backend_arc::answers::State;
use serde_json::{json, Map, Value};

use super::view::{self, Setup};
use super::{ui, Event, Tray};

/// Its events, among the Settings page's own.
const EVENT: &str = "arc:";
/// Where a press leads that Settings has a page for: a new pairing, else a
/// view of the agents' (`""` = their list).
const PAIR: &str = "pair";

pub struct ArcPage {
    tray: Tray,
    events: flume::Receiver<Event>,
    templates: Value,
}

impl ArcPage {
    pub fn new(data_dir: &Path) -> Self {
        let (tx, events) = flume::unbounded();
        let mut tray = Tray::new(data_dir.to_path_buf(), tx, true);
        tray.window = true;
        ArcPage { tray, events, templates: ui::arcos_package()["templates"].take() }
    }

    fn hear(&mut self) {
        while let Ok(event) = self.events.try_recv() {
            self.tray.on(event);
        }
    }

    /// Its nodes now; none without an ARC, once all is said about its end.
    pub fn draw(&mut self) -> Vec<Value> {
        self.hear();
        self.tray.look();
        if self.tray.setup.is_none() && self.tray.entry().is_none() {
            return Vec::new();
        }
        // Nobody is chosen: the list that asks is on this page.
        let ask = self.tray.info.as_ref().is_some_and(|info| info.who.is_none());
        body(&self.templates, &self.tray.state(), ask)
    }

    /// `name` was pressed; `Some` = the view of Settings it leads to.
    pub fn press(&mut self, name: &str, context: &Value) -> Option<String> {
        self.hear();
        if name == "connect" {
            return Some(PAIR.into());
        }
        let mut press = context.as_object().cloned().unwrap_or_default();
        press.insert("do".into(), name.into());
        self.tray.press(&press.into());
        // Settings signs in on its own views, and shows the voice on this one.
        if !matches!(self.tray.setup, Some(Setup::Steps { .. })) {
            return None;
        }
        let info = self.tray.info.as_ref();
        let missing = info.and_then(|info| info.who.map(|who| (who, view::state(info, who).clone())));
        let leads = match missing {
            Some((_, State::Approve(_))) => return None,
            Some((who, State::SignIn)) => Some(who.id().to_string()),
            Some((_, State::AgentSignIn)) => Some(String::new()),
            _ => None,
        };
        self.tray.setup = None;
        leads
    }
}

/// The page for a [`Tray::state`].
fn body(templates: &Value, state: &Value, ask: bool) -> Vec<Value> {
    if let Some(screen) = state["setup"]["screen"].as_str() {
        let mut root = Drawing { template: &templates[screen], data: &state["setup"]["data"], prefix: "arcs" }.node("root", None);
        // A window's frame, and the setup's three steps.
        if let Some(style) = root["style"].as_object_mut() {
            for frame in ["height", "padding", "backgroundColor"] {
                style.remove(frame);
            }
        }
        if let Some(children) = root["children"].as_array_mut() {
            children.retain(|child| child["id"] != "arcs_n4");
        }
        return vec![root];
    }
    let (mut tray, mut settings) = (state["tray"].clone(), state["settings"].clone());
    if ask {
        tray["need"]["show"] = false.into();
    }
    // One list of phones: whether each is there, with its way out.
    for row in settings["connected"].as_array_mut().into_iter().flatten() {
        if let Some(phone) = tray["phones"].as_array().into_iter().flatten().find(|phone| phone["id"] == row["id"]) {
            row["detail"] = phone["value"].clone();
            row["hasDetail"] = true.into();
        }
    }
    let first = Drawing { template: &templates["tray"], data: &tray, prefix: "arc" };
    let second = Drawing { template: &templates["settings"], data: &settings, prefix: "arcx" };
    // The name, what it needs, the ARCs | the phones and the account | who
    // answers | version, voice, logs, a new phone, remove.
    [(&first, &["n5", "speaks", "n10", "n24"][..]), (&second, &["connected", "n27"]), (&first, &["n37"]), (&second, &["n14", "n18"])]
        .into_iter()
        .flat_map(|(page, ids)| ids.iter().filter(|id| page.shows(id, None)).map(|id| page.node(id, None)))
        .collect()
}

/// A template with its data filled in, as the nested tree Settings takes.
struct Drawing<'a> {
    template: &'a Value,
    data: &'a Value,
    prefix: &'a str,
}

impl Drawing<'_> {
    fn component(&self, id: &str) -> &Value {
        self.template["components"].as_array().into_iter().flatten().find(|component| component["id"] == id).unwrap_or(&Value::Null)
    }

    /// `row` = the list's item it is drawn for, and its number.
    fn shows(&self, id: &str, row: Option<(usize, &Value)>) -> bool {
        let visible = &self.component(id)["visible"];
        visible.is_null() || self.fill(visible, row) == true
    }

    fn node(&self, id: &str, row: Option<(usize, &Value)>) -> Value {
        let mut node = Map::new();
        let mut props = Map::new();
        let own = row.map(|(n, _)| format!("_{n}")).unwrap_or_default();
        node.insert("id".into(), format!("{}_{id}{own}", self.prefix).into());
        for (key, value) in self.component(id).as_object().into_iter().flatten() {
            match key.as_str() {
                "id" | "visible" => {}
                "component" | "style" => drop(node.insert(key.clone(), self.fill(value, row))),
                "children" => drop(node.insert(key.clone(), self.children(value, row).into())),
                "slots" => {
                    let slots: Map<String, Value> = value
                        .as_object()
                        .into_iter()
                        .flatten()
                        .filter_map(|(slot, child)| Some((slot, child.as_str()?)))
                        .filter(|(_, child)| self.shows(child, row))
                        .map(|(slot, child)| (slot.clone(), self.node(child, row)))
                        .collect();
                    node.insert(key.clone(), slots.into());
                }
                "on" => {
                    let mut on = self.fill(value, row);
                    for action in on.as_object_mut().into_iter().flat_map(|on| on.values_mut()) {
                        if let Some(name) = action["event"]["name"].as_str() {
                            action["event"]["name"] = format!("{EVENT}{name}").into();
                        }
                    }
                    node.insert(key.clone(), on);
                }
                _ => drop(props.insert(key.clone(), self.fill(value, row))),
            }
        }
        node.insert("props".into(), props.into());
        node.into()
    }

    fn children(&self, children: &Value, row: Option<(usize, &Value)>) -> Vec<Value> {
        if let (Some(child), Some(path)) = (children["componentId"].as_str(), children["path"].as_str()) {
            let items = self.data.pointer(path).and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
            return items.iter().enumerate().map(|(n, item)| self.node(child, Some((n, item)))).collect();
        }
        children.as_array().into_iter().flatten().filter_map(Value::as_str).filter(|child| self.shows(child, row)).map(|child| self.node(child, row)).collect()
    }

    /// `{"@path": …}` → what is there, once: a name stays text.
    fn fill(&self, value: &Value, row: Option<(usize, &Value)>) -> Value {
        match value {
            Value::Object(fields) => match fields.get("@path").and_then(Value::as_str) {
                Some(path) if path.starts_with('/') => self.data.pointer(path).cloned().unwrap_or_default(),
                Some(path) => row.map(|(_, item)| item[path].clone()).unwrap_or_default(),
                None => fields.iter().map(|(key, value)| (key.clone(), self.fill(value, row))).collect::<Map<_, _>>().into(),
            },
            Value::Array(items) => items.iter().map(|item| self.fill(item, row)).collect::<Vec<_>>().into(),
            _ => value.clone(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::view::{Computer, Connected, Phone};
    use super::*;
    use backend_arc::answers::{Info, Speaks, Voice, Who};

    fn shown(node: &Value, texts: &mut Vec<String>, events: &mut Vec<String>) {
        for key in ["title", "subtitle", "value", "text", "label"] {
            texts.extend(node["props"][key].as_str().filter(|text| !text.is_empty()).map(str::to_string));
        }
        events.extend(node["on"]["press"]["event"]["name"].as_str().map(str::to_string));
        for child in node["slots"].as_object().into_iter().flat_map(|slots| slots.values()).chain(node["children"].as_array().into_iter().flatten()) {
            shown(child, texts, events);
        }
    }

    fn read(body: &[Value]) -> (Vec<String>, Vec<String>) {
        let (mut texts, mut events) = (Vec::new(), Vec::new());
        body.iter().for_each(|node| shown(node, &mut texts, &mut events));
        (texts, events)
    }

    fn state(setup: Option<Setup>, voice: Voice, who: Option<Who>) -> (Value, bool) {
        let computer = Computer {
            name: "desk".into(),
            version: "0.1".into(),
            paired: true,
            running: true,
            arcos: true,
            background: Some(true),
            arcs: vec![("ARC-7F3A".into(), Some("iPhone".into()))],
            phones: vec![Connected { id: "p1".into(), name: "{\"@path\": \"/x\"}".into(), online: true }],
            emails: [("exponential".to_string(), "me@x.at".to_string())].into(),
            ..Default::default()
        };
        let info = Info { who, voice, speaks: Speaks::Settled, options: Who::ALL.into_iter().map(|who| (who, State::Ready)).collect(), picked: None, key: None };
        let setup = setup.map(|setup| view::setup(&setup, Some(&info), Phone::None, &computer));
        (json!({"setup": setup, "tray": view::tray(&computer, Some(&info)), "settings": view::settings(&computer, Some(&info))}), who.is_none())
    }

    fn page(setup: Option<Setup>, voice: Voice, who: Option<Who>) -> (Vec<String>, Vec<String>) {
        let (state, ask) = state(setup, voice, who);
        read(&body(&ui::arcos_package()["templates"], &state, ask))
    }

    #[test]
    fn it_has_what_the_window_has() {
        let (texts, events) = page(None, Voice::Ready, Some(Who::Claude));
        let words = [
            "desk", "Ready", "ARCs", "ARC-7F3A", "Through iPhone", "Connected", "{\"@path\": \"/x\"}", "Online", "Disconnect", "Exponential", "me@x.at", "Sign out", "Who answers", "Exponential", "me@x.at", "Claude",
            "Codex", "Version", "0.1", "Voice", "Ready", "Logs", "Connect a new phone", "Remove this computer",
        ];
        assert_eq!(texts, words);
        assert_eq!(events, ["arc:connected", "arc:connected", "arc:choose", "arc:choose", "arc:choose", "arc:logs", "arc:connect", "arc:remove"]);
    }

    #[test]
    fn it_asks_as_the_window_does() {
        let (texts, events) = page(None, Voice::Deaf, Some(Who::Claude));
        assert!(texts.contains(&view::DEAF.to_string()) && texts.contains(&"Try again".to_string()) && events.contains(&"arc:need".to_string()), "{texts:?}");
        // Who answers is asked by the list itself.
        assert!(!page(None, Voice::Ready, None).1.contains(&"arc:need".to_string()));
        let (texts, events) = page(Some(Setup::Remove { failed: false, leave: false }), Voice::Ready, Some(Who::Claude));
        assert_eq!(texts[0], "Remove this computer?");
        assert!(texts.contains(&"Also sign out of Exponential".to_string()) && texts.contains(&"me@x.at".to_string()), "{texts:?}");
        assert_eq!(events, ["arc:disconnect", "arc:later"]);
    }

    #[test]
    fn no_two_nodes_share_an_id() {
        let (state, ask) = state(None, Voice::Deaf, Some(Who::Claude));
        let text = Value::from(body(&ui::arcos_package()["templates"], &state, ask)).to_string();
        let mut ids: Vec<&str> = text.split("\"id\":\"arc").skip(1).map(|rest| rest.split('"').next().unwrap()).collect();
        let all = ids.len();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), all);
    }
}
