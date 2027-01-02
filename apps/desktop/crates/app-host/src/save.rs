//! Keeps a screen an agent drew as an app of the user's (#AOS-5): the screen
//! becomes a format 7 package in the apps folder of this computer, which
//! arcOS's shell watches. The app keeps the data the screen had; nobody
//! answers its buttons, so one that messages the agent is refused.

use std::path::{Path, PathBuf};

use eui_core::host::convert::package_id7;
use eui_core::host::{supported_catalog_ids, validate_package};
use serde_json::{json, Value};

pub const TOOL: &str = "save_app";
/// What a press may do with no agent and no records: genUI's own functions.
const PRESSES: &[&str] = &["set", "openUrl"];
/// How the ids of saved apps start.
const SAVED: &str = "saved-";
const MAX_NAME: usize = 40;

/// The `save_app` tool, as an MCP server lists it.
pub fn tool() -> Value {
    json!({
        "name": TOOL,
        "title": "Save a screen as an app",
        "description": "Keeps a screen you drew as an app on the user's computer: it is in the arcOS start menu at once. Use it when the user asks to keep or save a screen. components is the A2UI 1.0 flat list you drew it with ({id, component, ...props, style?, on?, children?: [ids]}, ids of letters, digits and _, the one with id \"root\" drawn), data its data model. The app shows the data as it is now. Nobody answers a saved app, so a button may only set data ({functionCall: {\"@call\": \"set\", args: {path, value}}}) or open a link (openUrl), never message you. Saving again under the same name replaces that app.",
        "inputSchema": {
            "type": "object",
            "properties": {
                "name": { "type": "string", "description": "What the user calls it, e.g. \"Weather\"." },
                "description": { "type": "string", "description": "One short line on what it shows." },
                "components": { "type": "array", "items": { "type": "object", "properties": { "id": { "type": "string" }, "component": { "type": "string" } }, "required": ["id", "component"] } },
                "data": { "type": "object" }
            },
            "required": ["name", "components"]
        }
    })
}

/// `$EDE_APPS_DIR`, else `arcos/apps` in the user's config folder: where
/// arcOS's shell (`engine::apps_dir`) finds the user's own apps.
pub fn apps_dir() -> Option<PathBuf> {
    match std::env::var_os("EDE_APPS_DIR").filter(|v| !v.is_empty()) {
        Some(dir) => Some(dir.into()),
        None => Some(dirs::config_dir()?.join("arcos").join("apps")),
    }
}

/// One call of [`tool`], into `dir`. `on_arc`: does this drawing (its
/// components and data) look as meant on the ARC? What the agent is told.
pub fn save(dir: &Path, args: &Value, on_arc: impl Fn(&Value, &Value) -> bool) -> Result<String, String> {
    let name = args["name"].as_str().map(str::trim).unwrap_or_default();
    if name.is_empty() || name.chars().count() > MAX_NAME {
        return Err(format!("Give the app a name of 1 to {MAX_NAME} characters."));
    }
    let (id, path, again) = place(dir, name)?;
    let package = package(&id, name, args, on_arc)?;
    write(&path, &serde_json::to_vec_pretty(&package).unwrap_or_default()).map_err(|e| format!("The app could not be saved: {e}"))?;
    Ok(format!("{} \"{name}\"{}.", if again { "Replaced the saved app" } else { "Saved the app" }, if package["body"]["screens"][0].get("widget").is_some() { "; it fits the ARC too" } else { "" }))
}

/// Is `id` one of a saved app? No other package may have it. A name with no
/// Latin letter or digit leaves only `saved`.
pub(crate) fn is_saved(id: &str) -> bool {
    id == SAVED.trim_end_matches('-') || id.starts_with(SAVED)
}

/// The app's id and file, and whether an app of this name is there already.
/// Another name with the same id ("Küche", "K-che") gets the next number.
fn place(dir: &Path, name: &str) -> Result<(String, PathBuf, bool), String> {
    let base: String = package_id7(&format!("{SAVED}{name}")).chars().take(60).collect();
    let base = base.trim_end_matches('-');
    for n in 1..1000 {
        let id = if n == 1 { base.to_string() } else { format!("{base}-{n}") };
        let path = dir.join(format!("{id}.app.json"));
        if !path.exists() {
            return Ok((id, path, false));
        }
        let there = std::fs::read(&path).ok().and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok());
        if there.is_some_and(|app| app["name"].as_str().is_some_and(|n| n.to_lowercase() == name.to_lowercase())) {
            return Ok((id, path, true));
        }
    }
    Err("Pick another name: too many apps are called that.".into())
}

/// The checked package of one screen; `Err` = one sentence on what to change.
fn package(id: &str, name: &str, args: &Value, on_arc: impl Fn(&Value, &Value) -> bool) -> Result<Value, String> {
    let components = &args["components"];
    if let Some(why) = components.as_array().into_iter().flatten().find_map(refused_press) {
        return Err(why);
    }
    let data = args.get("data").filter(|d| !d.is_null()).cloned().unwrap_or_else(|| json!({}));
    let mut screen = json!({ "template": "screen", "title": name });
    let mut templates = json!({ "screen": { "data": data, "components": in_window(name, components) } });
    if on_arc(components, &data) {
        screen["widget"] = json!({ "template": "arc", "size": "s", "slots": ["arc"] });
        templates["arc"] = json!({ "data": data, "components": components });
    }
    let package = json!({
        "format": "exponential-app", "version": 7, "kind": "app", "engine": 1,
        "id": id, "packageVersion": "1.0.0", "name": name,
        "description": args["description"].as_str().unwrap_or_default(),
        "body": { "screens": [screen], "templates": templates }
    });
    let view = eengine_plan::view(&package, id, &[]).map_err(|_| "The screen is not a valid app: send components as a flat list and data as an object.".to_string())?;
    match validate_package(&view, &supported_catalog_ids::<&str>(&[])).first() {
        Some(issue) => Err(format!("Change this and save again: {} ({}).", issue.message, issue.path.trim_start_matches("/templates/screen"))),
        None => Ok(package),
    }
}

/// The screen as a window shows it: on a page with the app's name, like
/// every app's (unless it is a page).
fn in_window(name: &str, components: &Value) -> Value {
    let mut components = components.clone();
    let Some(list) = components.as_array_mut() else { return components };
    if let Some(root) = list.iter_mut().find(|c| c["id"] == "root" && c["component"] != "Page") {
        root["id"] = json!("saved_root");
        list.insert(0, json!({ "id": "root", "component": "Page", "title": name, "children": ["saved_root"] }));
    }
    components
}

/// Why this component's press can't work in a saved app.
fn refused_press(component: &Value) -> Option<String> {
    let handlers = component["on"].as_object()?;
    let what = component["label"].as_str().or(component["id"].as_str()).unwrap_or("A component");
    handlers.values().find_map(|action| {
        if action.get("event").is_some() {
            return Some(format!("\"{what}\" messages you, but nobody answers a saved app: give it an action of its own (`set` or `openUrl`), or take it out."));
        }
        let call = action["functionCall"]["@call"].as_str().unwrap_or("something else");
        (!PRESSES.contains(&call)).then(|| format!("\"{what}\" runs {call}, which a saved app doesn't have: use `set` or `openUrl`, or take it out."))
    })
}

/// Whole or not at all: the shell reads the folder as it changes.
pub(crate) fn write(path: &Path, package: &[u8]) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let part = path.with_extension("part");
    std::fs::write(&part, package)?;
    std::fs::rename(&part, path)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rain(temp: &str) -> Value {
        json!({
            "name": "Weather", "description": "Today's weather",
            "components": [
                { "id": "root", "component": "Stack", "align": "center", "children": ["temp", "off"] },
                { "id": "temp", "component": "Heading", "text": { "@path": "/temp" } },
                { "id": "off", "component": "Button", "label": "Clear", "on": { "press": { "functionCall": { "@call": "set", "args": { "path": "/temp", "value": "" } } } } }
            ],
            "data": { "temp": temp }
        })
    }

    fn read(path: PathBuf) -> Value {
        serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap()
    }

    #[test]
    fn a_screen_becomes_an_app_with_its_data_and_saving_again_replaces_it() {
        let dir = tempfile::tempdir().unwrap();
        let apps = dir.path().join("apps");
        assert_eq!(save(&apps, &rain("12°"), |_, _| true).unwrap(), "Saved the app \"Weather\"; it fits the ARC too.");
        let app = read(apps.join("saved-weather.app.json"));
        assert_eq!(app["body"]["templates"]["screen"]["data"], json!({ "temp": "12°" }));
        assert_eq!(app["body"]["screens"][0]["widget"], json!({ "template": "arc", "size": "s", "slots": ["arc"] }));
        assert_eq!(app["body"]["templates"]["arc"]["components"], rain("12°")["components"], "as it was drawn");
        assert_eq!(app["body"]["templates"]["screen"]["components"][0], json!({ "id": "root", "component": "Page", "title": "Weather", "children": ["saved_root"] }));
        assert_eq!(save(&apps, &rain("9°"), |_, _| false).unwrap(), "Replaced the saved app \"Weather\".");
        let app = read(apps.join("saved-weather.app.json"));
        assert_eq!(app["body"]["templates"]["screen"]["data"]["temp"], "9°");
        assert!(app["body"]["screens"][0].get("widget").is_none());
        assert_eq!(std::fs::read_dir(&apps).unwrap().count(), 1, "no part file stays");
    }

    #[test]
    fn two_names_with_the_same_id_are_two_apps() {
        let dir = tempfile::tempdir().unwrap();
        for name in ["天気", "予定", "天気", "weather", "Weather"] {
            let mut args = rain("1");
            args["name"] = json!(name);
            save(dir.path(), &args, |_, _| false).unwrap();
        }
        assert_eq!(read(dir.path().join("saved.app.json"))["name"], "天気");
        assert_eq!(read(dir.path().join("saved-2.app.json"))["name"], "予定");
        assert_eq!(read(dir.path().join("saved-weather.app.json"))["name"], "Weather", "capitals make no other app");
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 3);
    }

    #[test]
    fn a_screen_that_would_not_work_alone_is_refused_in_a_sentence() {
        let dir = tempfile::tempdir().unwrap();
        let refused = |change: &dyn Fn(&mut Value)| {
            let mut args = rain("1");
            change(&mut args);
            save(dir.path(), &args, |_, _| false).unwrap_err()
        };
        let press = |action: Value| move |a: &mut Value| a["components"][2]["on"]["press"] = action.clone();
        assert_eq!(
            refused(&press(json!({ "event": { "name": "clear" } }))),
            "\"Clear\" messages you, but nobody answers a saved app: give it an action of its own (`set` or `openUrl`), or take it out."
        );
        assert!(refused(&press(json!({ "functionCall": { "@call": "actions_clear", "args": {} } }))).contains("runs actions_clear"));
        assert!(refused(&|a| a["name"] = json!(" ")).starts_with("Give the app a name"));
        assert!(refused(&|a| a["components"][1]["component"] = json!("Hologram")).starts_with("Change this and save again:"));
        assert!(refused(&|a| a["components"] = json!([])).starts_with("Change this and save again:"));
        assert!(refused(&|a| a["components"] = json!("root")).starts_with("The screen is not a valid app") || refused(&|a| a["components"] = json!("root")).starts_with("Change this"));
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0, "nothing is written");
    }
}
