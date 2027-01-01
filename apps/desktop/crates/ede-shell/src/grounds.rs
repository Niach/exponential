//! The desktop's background on every screen: `ground` itself names no output
//! and stays with the panel on the primary one; each other screen of the
//! person gets a copy of it, without the room it leaves for the panel.

use std::time::Duration;

use ede_ui::Document;
use gpui::{App, DisplayId};
use serde_json::{json, Value};

use crate::{as_drawn, document, layer_header, SharedShell};

pub const DOCUMENT: &str = "ground";
const PREFIX: &str = "ground@";
/// The margin the document keeps on its other three sides.
const MARGIN: u32 = 10;
/// gpui hears of a new screen on its own connection, a moment before or
/// after the compositor's event.
const RETRY: Duration = Duration::from_millis(200);
const RETRIES: u32 = 25;

/// The person's screens besides the primary one: name, width, height.
fn others(outputs: &[Value]) -> Vec<(String, (u32, u32))> {
    let primary = outputs.iter().position(|o| o["primary"].as_bool() == Some(true)).unwrap_or(0);
    let side = |v: &Value| v.as_u64().and_then(|v| u32::try_from(v).ok()).filter(|v| *v > 0);
    outputs
        .iter()
        .enumerate()
        .filter(|(i, _)| *i != primary)
        .filter_map(|(_, o)| Some((o["name"].as_str()?.to_string(), (side(&o["width"])?, side(&o["height"])?))))
        .collect()
}

/// `ground` as the screen `output` shows it.
fn copy(doc: &Document, output: &str, size: (u32, u32)) -> Document {
    let mut doc = as_drawn(doc, layer_header(doc, size));
    doc.name = format!("{PREFIX}{output}");
    uicore_gpui::inline::set_style(&mut doc, "column", "paddingBottom", json!(MARGIN));
    doc
}

/// gpui's display of the output `name` (its uuid is made from the name).
fn display(name: &str, cx: &App) -> Option<DisplayId> {
    let id = uuid::Uuid::new_v5(&uuid::Uuid::NAMESPACE_DNS, name.as_bytes());
    cx.displays().into_iter().find(|d| d.uuid().is_ok_and(|d| d.as_bytes() == id.as_bytes())).map(|d| d.id())
}

/// Every other screen shows its background at its size; those of screens
/// that went, or became the primary one, close.
pub fn cover(shell: &SharedShell, cx: &mut App) {
    cover_or_retry(shell, RETRIES, cx);
}

fn cover_or_retry(shell: &SharedShell, left: u32, cx: &mut App) {
    if shell.borrow().demo {
        return;
    }
    let (doc, feed, wanted, open) = {
        let s = shell.borrow();
        let wanted = s.feed.get("/outputs").and_then(Value::as_array).map(|o| others(o)).unwrap_or_default();
        let open: Vec<String> = s.surfaces.open_names().filter(|n| n.starts_with(PREFIX)).map(String::from).collect();
        (document(&s, DOCUMENT), s.feed.clone(), wanted, open)
    };
    for name in open {
        let stays = doc.is_some() && wanted.iter().any(|(output, _)| name.strip_prefix(PREFIX) == Some(output));
        // A screen that went and came back: the compositor closed its window.
        if !stays || !shell.borrow().surfaces.is_alive(&name, cx) {
            shell.borrow_mut().surfaces.close(&name, cx);
        }
    }
    let Some(doc) = doc else { return };
    let mut missing = false;
    for (output, size) in wanted {
        let copy = copy(&doc, &output, size);
        let mut s = shell.borrow_mut();
        if s.surfaces.is_open(&copy.name) {
            s.surfaces.resize_layer(&copy, &feed, cx);
        } else if let Some(display) = display(&output, cx) {
            s.surfaces.open_layer_on(&copy, display, &feed, cx);
        } else {
            missing = true;
        }
    }
    if missing && left > 0 {
        let shell = shell.clone();
        cx.spawn(async move |cx| {
            cx.background_executor().timer(RETRY).await;
            let _ = cx.update(|cx| cover_or_retry(&shell, left - 1, cx));
        })
        .detach();
    }
}

/// `ground` changed on disk: the copies follow.
pub fn redraw(shell: &SharedShell, cx: &mut App) {
    let (doc, feed, wanted) = {
        let s = shell.borrow();
        let wanted = s.feed.get("/outputs").and_then(Value::as_array).map(|o| others(o)).unwrap_or_default();
        (document(&s, DOCUMENT), s.feed.clone(), wanted)
    };
    let Some(doc) = doc else { return };
    for (output, size) in wanted {
        shell.borrow_mut().surfaces.redraw(&copy(&doc, &output, size), &feed, cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_other_screens_are_all_but_the_primary_one() {
        let screen = |name: &str, primary: bool| json!({"name": name, "primary": primary, "width": 2560, "height": 1440});
        let names = |outputs: &[Value]| others(outputs).into_iter().map(|(name, _)| name).collect::<Vec<_>>();
        assert_eq!(names(&[screen("DP-2", false), screen("HDMI-A-3", true)]), ["DP-2"]);
        assert_eq!(names(&[screen("DP-2", false), screen("HDMI-A-3", false)]), ["HDMI-A-3"], "none says so: the first is");
        assert!(names(&[screen("DP-2", true)]).is_empty());
        assert!(names(&[]).is_empty());
    }

    #[test]
    fn a_copy_fills_its_screen_and_leaves_no_room_for_a_panel() {
        let ground = uicore_gpui::inline::document(uicore_docs::DOCS.iter().find(|d| d.name == DOCUMENT).expect("the factory ground"));
        let copy = copy(&ground, "DP-2", (2560, 1440));
        assert_eq!(copy.name, "ground@DP-2");
        let ede_ui::Body::Nested(root) = &copy.body else { panic!("a tree") };
        let text = serde_json::to_string(root).unwrap();
        assert!(text.contains("\"paddingBottom\":10"), "{text}");
        assert!(!text.contains("\"paddingBottom\":50"), "{text}");
    }
}
