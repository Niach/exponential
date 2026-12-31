//! `save_app` (#AOS-5, [`app_host::save`]) for the ARC's agent and, on
//! arcOS, for the Local desktops' ones ([`SaveApp`]).

use std::path::Path;

use app_host::save;
use arc_core::bridge::SURFACE_VERSION;
use emcp::{Caller, ToolProvider};
use serde_json::{json, Value};

/// Does arcOS run here (its settings folder is there)? Nothing else shows a
/// saved app yet, so the tool is offered nowhere else.
pub fn on_arcos() -> bool {
    save::apps_dir().is_some_and(|apps| arcos_beside(&apps))
}

fn arcos_beside(apps: &Path) -> bool {
    cfg!(target_os = "linux") && apps.parent().is_some_and(Path::is_dir)
}

/// The tool as a provider of its own.
pub struct SaveApp;

impl ToolProvider for SaveApp {
    fn tools(&self) -> Result<Vec<Value>, String> {
        Ok(vec![save::tool()])
    }

    fn call(&self, _caller: &Caller, _name: &str, args: Value) -> Value {
        call(&args)
    }
}

pub(crate) fn call(args: &Value) -> Value {
    let saved = save::apps_dir().ok_or("This computer has no config folder.".to_string()).and_then(|dir| save::save(&dir, args, on_arc));
    let (text, is_error) = match saved {
        Ok(text) => (text, false),
        Err(why) => (why, true),
    };
    json!({ "content": [{ "type": "text", "text": text }], "isError": is_error })
}

/// Whether the ARC draws it as meant: `show`'s own check, but an app's
/// pictures are only their descriptions there, so they don't count.
fn on_arc(components: &Value, data: &Value) -> bool {
    let messages = [
        json!({ "version": SURFACE_VERSION, "updateComponents": { "surfaceId": "arc", "components": components } }),
        json!({ "version": SURFACE_VERSION, "updateDataModel": { "surfaceId": "arc", "path": "/", "value": data } }),
    ];
    matches!(arc_core::a2ui::surface_from_messages(&messages), Ok(Some(surface)) if arc_display::Display::check_drawing(&surface).is_ok())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_is_offered_only_where_arcos_is() {
        let config = std::env::temp_dir().join(format!("save-app-{}", std::process::id()));
        let apps = config.join("arcos").join("apps");
        std::fs::create_dir_all(&config).unwrap();
        assert!(!arcos_beside(&apps), "a computer without arcOS");
        std::fs::create_dir_all(config.join("arcos")).unwrap();
        assert_eq!(arcos_beside(&apps), cfg!(target_os = "linux"));
        std::fs::remove_dir_all(&config).unwrap();
    }

    #[test]
    fn only_what_the_arc_draws_goes_on_it() {
        let screen = |child: Value| json!([{ "id": "root", "component": "Stack", "align": "center", "children": ["a"] }, child]);
        let data = json!({ "temp": "12°" });
        assert!(on_arc(&screen(json!({ "id": "a", "component": "Heading", "text": { "@path": "/temp" } })), &data));
        assert!(!on_arc(&screen(json!({ "id": "a", "component": "Input", "name": "a", "label": "A" })), &data), "no such component there");
        let long = "a long line that goes on and on ".repeat(20);
        assert!(!on_arc(&screen(json!({ "id": "a", "component": "Text", "text": long })), &data), "too much for the round screen");
    }
}
