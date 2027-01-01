//! What an agent has to know about its drawing (#ARC-66): the ARC draws
//! nothing for an unknown icon and cuts off what doesn't fit, and neither is
//! an error for eui-micro. [`problems`] says so in words the agent can act on.

use arc_core::bridge::Surface;
use eui_core::surface::{PlacedFrame, PlacedNode};
use eui_micro::assets::{self, Assets};
use eui_micro::display::{Op, Rect, SCALE};
use eui_micro::picture::{MAX_AREA, MAX_EDGE, MAX_PICTURES};
use eui_micro::{measure, render, ScreenSpec};
use serde_json::Value;

use crate::{Display, Origin};

/// How far content may stand over the circle's edge, in device px (a corner
/// of a text's box is empty).
const TOLERANCE: i32 = 3;

/// Everyday words that are no icon's name → the closest icons there are.
const CLOSEST: &[(&str, &[&str])] = &[
    ("rain drizzle shower wet hail", &["cloud-rain", "umbrella", "droplet"]),
    ("water", &["droplet"]),
    ("snow ice frost cold", &["snowflake", "cloud"]),
    ("fog mist haze", &["cloud-fog", "cloud"]),
    ("windy breeze", &["wind"]),
    ("weather overcast", &["cloud", "cloud-sun"]),
    ("storm thunder lightning bolt", &["cloud-lightning", "zap"]),
    ("energy", &["zap"]),
    ("temperature heat hot", &["thermometer", "flame"]),
    ("sunrise sunset clear day", &["sun", "cloud-sun"]),
    ("night sleep bed", &["moon"]),
    ("alarm time stopwatch hour", &["timer", "alarm-clock", "clock"]),
    ("train tram subway metro railway", &["train-front"]),
    ("coach", &["bus"]),
    ("bicycle cycling", &["bike"]),
    ("taxi fuel parking drive", &["car", "map-pin"]),
    ("flight airplane travel", &["plane", "globe"]),
    (
        "navigation route directions walk footprints steps location",
        &["map-pin", "arrow-up", "compass"],
    ),
    ("turn corner", &["corner-up-left", "corner-up-right", "undo-2"]),
    ("home", &["house"]),
    (
        "food restaurant fork pizza dinner lunch cooking",
        &["utensils", "coffee"],
    ),
    ("wine beer drink tea cup", &["coffee", "droplet"]),
    ("euro dollar money cash bank banknote price", &["wallet", "credit-card"]),
    ("shop cart groceries basket", &["shopping-cart", "shopping-bag"]),
    ("lamp light bulb", &["lightbulb"]),
    ("battery charge", &["battery-full", "battery-low", "battery-charging"]),
    ("speaker sound volume", &["volume-2"]),
    ("tv film movie", &["video", "play", "monitor"]),
    ("medicine tablet", &["pill"]),
    ("doctor health hospital", &["stethoscope", "heart"]),
    ("fitness workout gym run", &["dumbbell", "activity"]),
    ("tree plant flower garden", &["tree-pine", "leaf"]),
    ("trash delete bin remove", &["trash-2", "x"]),
    ("success done ok tick complete", &["check", "circle-check"]),
    ("error fail cancel close wrong", &["x", "circle-x"]),
    ("warning alert caution danger", &["triangle-alert"]),
    ("question help", &["circle-question-mark", "info"]),
    ("down fall decrease", &["arrow-down"]),
    ("chart graph stats growth", &["trending-up", "chart-line"]),
    ("football soccer sport game win medal", &["trophy", "gamepad-2"]),
    ("book read", &["book-open"]),
    ("chat message sms", &["message-circle", "mail"]),
    ("email", &["mail"]),
    ("person contact people", &["user", "users"]),
    ("birthday party cake present", &["gift", "star"]),
    ("like thumbs", &["thumbs-up", "thumbs-down", "heart"]),
    ("news", &["newspaper"]),
    ("delivery parcel box", &["package", "truck"]),
    ("work job meeting", &["briefcase", "calendar"]),
    ("event date appointment", &["calendar", "clock"]),
];

/// Two or three icons that exist and come close to `name`.
fn closest(assets: &Assets, name: &str) -> Vec<String> {
    let words: Vec<String> = name
        .to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| w.len() > 1)
        .map(str::to_string)
        .collect();
    let mut out: Vec<String> = Vec::new();
    for (keys, icons) in CLOSEST {
        if keys.split(' ').any(|k| words.iter().any(|w| w == k)) {
            out.extend(icons.iter().map(|i| i.to_string()));
        }
    }
    // Names that share a word, the plainest first. Not the apps' own ones.
    let mut near: Vec<&String> = assets
        .names
        .keys()
        .filter(|n| n.split('-').any(|p| words.iter().any(|w| w == p)))
        .filter(|n| {
            let own = [
                "nav",
                "admin",
                "action",
                "coding",
                "trace",
                "event",
                "ede",
                "notification",
                "attachment",
                "ui",
                "everyday",
            ];
            !own.contains(&n.split('-').next().unwrap_or(""))
        })
        .collect();
    near.sort_by_key(|n| (n.len(), n.as_str()));
    out.extend(near.into_iter().cloned());
    out.retain(|n| assets.icon_id(n).is_some());
    let mut seen = std::collections::HashSet::new();
    out.retain(|n| seen.insert(n.clone()));
    out.truncate(3);
    if out.is_empty() {
        out.extend(["info", "star"].map(String::from));
    }
    out
}

/// What a node says, for the message.
fn words(n: &PlacedNode) -> Option<String> {
    let text = ["text", "label", "title", "name"]
        .iter()
        .find_map(|k| n.props.get(*k)?.as_str())?;
    Some(match text.char_indices().nth(24) {
        Some((at, _)) => format!("\"{}…\"", &text[..at]),
        None => format!("\"{text}\""),
    })
}

fn device(f: &PlacedFrame) -> Rect {
    let d = |v: f32| (v * SCALE).round() as i32;
    Rect::new(d(f.x), d(f.y), d(f.x + f.w) - d(f.x), d(f.y + f.h) - d(f.y))
}

/// What keeps `surface` from looking as meant on the round ARC, one sentence
/// each; empty = fine. `Err` = it can't be laid out at all.
pub fn problems(surface: &Surface) -> Result<Vec<String>, String> {
    problems_from(surface, Origin::default())
}

/// [`problems`] of a surface from `origin`.
pub fn problems_from(surface: &Surface, origin: Origin) -> Result<Vec<String>, String> {
    let assets = Assets::embedded();
    let spec = ScreenSpec::DEFAULT;
    let mut micro = Display::screen_for(surface)?;
    let mut out = Vec::new();

    let layout = micro.surface_mut().layout(&mut measure::measurer(assets));
    let nodes = micro.surface_mut().nodes();
    let live = |n: &&PlacedNode| !n.hidden && !n.removed;

    let mut names: Vec<&str> = nodes
        .iter()
        .filter(live)
        .filter_map(|n| match n.component.as_str() {
            "Icon" => n.props.get("name")?.as_str(),
            _ => n.props.get("icon")?.as_str(),
        })
        .filter(|name| assets.icon_id(name).is_none())
        .collect();
    names.sort_unstable();
    names.dedup();
    for name in names {
        out.push(format!(
            "There is no icon \"{name}\". Close ones: {}.",
            closest(assets, name).join(", ")
        ));
    }

    let charset = assets::charset();
    let mut strange: Vec<char> = nodes
        .iter()
        .filter(live)
        .flat_map(|n| {
            ["text", "label", "title", "subtitle", "meta", "value"]
                .iter()
                .filter_map(|k| n.props.get(*k)?.as_str())
        })
        .flat_map(str::chars)
        .filter(|c| *c != '\n' && !charset.contains(c))
        .collect();
    strange.sort_unstable();
    strange.dedup();
    if !strange.is_empty() {
        let list: Vec<String> = strange.iter().take(8).map(char::to_string).collect();
        out.push(format!("The ARC can't draw these characters: {}", list.join(" ")));
    }

    // Where the painter puts them: a root smaller than the screen sits in its
    // middle (`render::display_list`).
    let root = nodes.iter().find(|n| n.parent.is_none() && n.layer == 0);
    let root = root.and_then(|n| layout.frames.iter().find(|f| f.index == n.index));
    let (dx, dy) = root.map_or((0.0, 0.0), |root| {
        let (w, h) = spec.logical();
        let middle = |at: f32, len: f32, edge: f32| if len < edge { (edge - len) / 2.0 - at } else { 0.0 };
        (middle(root.x, root.w, w), middle(root.y, root.h, h))
    });
    let images: Vec<(&PlacedNode, Rect)> = nodes
        .iter()
        .filter(live)
        .filter(|n| n.component == "Image")
        .filter_map(|n| {
            let f = layout.frames.iter().find(|f| f.index == n.index)?;
            Some((n, device(&PlacedFrame { x: f.x + dx, y: f.y + dy, ..*f })))
        })
        .collect();
    // An app's pictures are never loaded, so they are nothing to refuse.
    let loads = origin != Origin::App;
    if loads {
        out.extend(pictures(&images, origin));
    }

    // What lies wholly outside the screen paints nothing at all.
    let (mut top, mut bottom) = (f32::MAX, f32::MIN);
    let mut cut: Vec<String> = Vec::new();
    for f in &layout.frames {
        let Some(n) = nodes.iter().find(|n| n.index == f.index).filter(live) else {
            continue;
        };
        if !n.children.is_empty() || f.w <= 0.0 || f.h <= 0.0 {
            continue;
        }
        top = top.min(f.y);
        bottom = bottom.max(f.y + f.h);
        if !device(f).intersects(&spec.rect()) {
            cut.extend(words(n));
        }
    }
    // The rest by what it paints, pictures as if they were there already.
    micro.set_pictures(loads);
    let list = micro.display_list(0.0);
    for item in &list.items {
        let whole = render::op_bounds(assets, &item.op);
        // A description takes what room there is.
        if !loads && matches!(item.op, Op::Text { .. }) && images.iter().any(|(_, rect)| rect.intersects(&whole)) {
            continue;
        }
        let inner = Rect::new(
            whole.x + TOLERANCE,
            whole.y + TOLERANCE,
            (whole.w - 2 * TOLERANCE).max(1),
            (whole.h - 2 * TOLERANCE).max(1),
        );
        let clipped = item.clip.is_some_and(|c| c.intersect(&inner) != inner);
        let text = match &item.op {
            Op::Text { text, .. } => Some(text),
            _ => None,
        };
        let shortened = text.is_some_and(|t| t.ends_with(assets::ELLIPSIS)) && !authors_ellipsis(surface, text);
        let radius = match &item.op {
            Op::Fill { r, .. } | Op::Stroke { r, .. } | Op::Image { r, .. } => (r - TOLERANCE).max(0),
            _ => 0,
        };
        let shape = if images.iter().any(|(_, rect)| *rect == whole) { "a picture" } else { "a shape" };
        if clipped || shortened || !spec.shows_rounded(&inner, radius) {
            cut.push(text.map_or(shape.to_string(), |t| format!("\"{t}\"")));
        }
    }
    let mut seen = std::collections::HashSet::new();
    cut.retain(|c| seen.insert(c.clone()));
    if !cut.is_empty() {
        let room = spec.logical().1 - 2.0 * spec.safe_inset();
        let tall = (bottom - top).ceil();
        let size = if tall > room {
            format!(" It is {tall} px tall and there is room for {}.", room.floor())
        } else {
            String::new()
        };
        let more = if cut.len() > 4 { " and more" } else { "" };
        cut.truncate(4);
        out.push(format!(
            "It doesn't fit the round screen.{size} Cut off: {}{more}. Use fewer lines or shorter text.",
            cut.join(", ")
        ));
    }
    Ok(out)
}

/// What is wrong with the pictures: each needs a description and an address
/// that `origin` may name, and the ARC takes only so many.
fn pictures(images: &[(&PlacedNode, Rect)], origin: Origin) -> Vec<String> {
    let mut out = Vec::new();
    for (n, rect) in images {
        let prop = |k: &str| n.props.get(k).and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty());
        if prop("alt").is_none() {
            out.push(format!("The picture {} needs `alt`: a few words that take its place where it can't be shown.", n.id));
        }
        let https = |s: &str| s.get(..8).is_some_and(|p| p.eq_ignore_ascii_case("https://"));
        let from = match origin {
            Origin::ThisComputer => "an https address or the full path of a file on this computer",
            Origin::Elsewhere | Origin::App => "an https address",
        };
        if !prop("src").is_some_and(|s| https(s) || (origin == Origin::ThisComputer && std::path::Path::new(s).is_absolute())) {
            out.push(format!("The picture {} needs `src`: {from}.", n.id));
        }
        if n.props.contains_key("width") || n.props.contains_key("height") {
            out.push(format!("The picture {} takes its size from `style`: {{\"width\": 164, \"height\": 164}}.", n.id));
        }
        if rect.w > MAX_EDGE || rect.h > MAX_EDGE {
            out.push(format!("The picture {} is larger than the screen.", n.id));
        }
    }
    let area: i64 = images.iter().map(|(_, r)| r.area()).sum();
    if images.len() > MAX_PICTURES || (images.len() > 1 && area > MAX_AREA) {
        out.push(format!("A screen has at most {MAX_PICTURES} pictures, together no larger than the whole screen."));
    }
    out
}

/// The author wrote the … themself.
fn authors_ellipsis(surface: &Surface, text: Option<&String>) -> bool {
    fn has(v: &Value, t: &str) -> bool {
        match v {
            Value::String(s) => s.ends_with(t),
            Value::Array(a) => a.iter().any(|v| has(v, t)),
            Value::Object(o) => o.values().any(|v| has(v, t)),
            _ => false,
        }
    }
    let data = surface.data.iter().flat_map(|d| d.values());
    text.is_some_and(|t| has(&surface.root, t) || data.into_iter().any(|v| has(v, t)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn review(root: Value) -> Vec<String> {
        problems_from(&serde_json::from_value(json!({ "version": "1.0", "root": root })).unwrap(), Origin::Elsewhere).unwrap()
    }

    fn text(id: &str, text: &str) -> Value {
        json!({ "id": id, "component": "Text", "props": { "text": text } })
    }

    #[test]
    fn every_example_of_the_skill_is_fine() {
        for example in arc_core::skill::examples() {
            let value: Value = serde_json::from_str(example).unwrap_or_else(|e| panic!("{e}: {example}"));
            let surface = arc_core::a2ui::surface_arg(&value).unwrap().unwrap();
            surface.check().unwrap();
            assert_eq!(problems_from(&surface, Origin::Elsewhere).unwrap(), Vec::<String>::new(), "{example}");
        }
    }

    #[test]
    fn every_icon_the_skill_names_exists() {
        let assets = Assets::embedded();
        let line = arc_core::skill::DRAWING
            .lines()
            .find_map(|l| l.strip_prefix("**Icons.** "))
            .unwrap();
        for name in line.trim_end_matches('.').split(", ") {
            assert!(assets.icon_id(name).is_some(), "{name}");
        }
        for (_, icons) in CLOSEST {
            for name in *icons {
                assert!(assets.icon_id(name).is_some(), "{name}");
            }
        }
    }

    #[test]
    fn an_unknown_icon_gets_the_closest_ones() {
        let found = review(json!({ "id": "i", "component": "Icon", "props": { "name": "rain" } }));
        assert_eq!(
            found,
            ["There is no icon \"rain\". Close ones: cloud-rain, umbrella, droplet."]
        );
        let row = review(json!({ "id": "r", "component": "Row", "props": { "title": "Bus", "icon": "tram" } }));
        assert!(
            row[0].contains("no icon \"tram\"") && row[0].contains("train-front"),
            "{row:?}"
        );
        assert_eq!(closest(Assets::embedded(), "qqq").len(), 2);
    }

    #[test]
    fn what_does_not_fit_is_named() {
        let rows: Vec<Value> = (0..8).map(|i| text(&format!("t{i}"), &format!("Line {i}"))).collect();
        let found =
            review(json!({ "id": "s", "component": "Stack", "props": { "align": "center" }, "children": rows }));
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(
            found[0].contains("room for 164") && found[0].contains("Line"),
            "{found:?}"
        );
        // From the data model too.
        let long = review(json!({ "id": "s", "component": "Stack", "children": [
            { "id": "t", "component": "Text", "props": { "text": "A title that is much longer than the screen", "lines": 1 } }] }));
        assert!(long[0].contains("doesn't fit"), "{long:?}");
        let wait = review(text("t", "Wait…"));
        assert!(wait.is_empty(), "{wait:?}");
    }

    #[test]
    fn pictures_say_what_is_wrong_with_them() {
        let image = |props: Value, edge: u32| json!({ "id": "p", "component": "Image", "props": props, "style": { "width": edge, "height": edge } });
        let from = |root: Value, origin| problems_from(&serde_json::from_value(json!({ "version": "1.0", "root": root })).unwrap(), origin).unwrap();
        let web = json!({ "src": "https://example.com/a.png", "alt": "A cat" });
        assert_eq!(review(image(web.clone(), 164)), Vec::<String>::new());
        // The whole round screen, as the root.
        let full = json!({ "id": "p", "component": "Image", "props": { "src": "https://example.com/a.png", "alt": "A cat", "aspectRatio": 1 } });
        assert_eq!(review(full), Vec::<String>::new());
        // A square that large loses its corners.
        let cut = review(json!({ "id": "s", "component": "Stack", "children": [image(web.clone(), 200)] }));
        assert!(cut[0].contains("Cut off: a picture"), "{cut:?}");

        let path = if cfg!(windows) { "C:\\a.png" } else { "/tmp/a.png" };
        let file = image(json!({ "src": path, "alt": "A cat" }), 100);
        assert_eq!(from(file.clone(), Origin::ThisComputer), Vec::<String>::new());
        assert_eq!(from(file, Origin::Elsewhere), ["The picture p needs `src`: an https address."]);
        for src in ["http://example.com/a.png", "data:image/png;base64,aa", "a.png", "file:///tmp/a.png", ""] {
            let found = from(image(json!({ "src": src, "alt": "A cat" }), 100), Origin::ThisComputer);
            assert_eq!(found, ["The picture p needs `src`: an https address or the full path of a file on this computer."], "{src}");
        }
        assert!(review(image(json!({ "src": "https://example.com/a.png", "alt": " " }), 100))[0].contains("needs `alt`"));
        assert!(review(image(json!({ "src": "https://example.com/a.png", "alt": "A", "width": 50 }), 100))[0].contains("`style`"));
        let many: Vec<Value> = (0..5)
            .map(|i| {
                let mut one = image(web.clone(), 20);
                one["id"] = json!(format!("p{i}"));
                one
            })
            .collect();
        let found = review(json!({ "id": "s", "component": "Stack", "children": many }));
        assert_eq!(found[0], "A screen has at most 4 pictures, together no larger than the whole screen.");
    }

    /// Whatever an app's picture names and however long its description is,
    /// the screen is fine; the rest of it is still looked at.
    #[test]
    fn an_apps_picture_is_no_reason_to_refuse() {
        let app = |children: Value| {
            let root = json!({ "id": "s", "component": "Stack", "children": children });
            problems(&serde_json::from_value(json!({ "version": "1.0", "root": root })).unwrap()).unwrap()
        };
        let image = |props: Value| json!({ "id": "p", "component": "Image", "props": props, "style": { "width": 200, "height": 40 } });
        for props in [json!({ "src": "app-file:1", "alt": "A cat on a chair ".repeat(20) }), json!({ "src": "https://example.com/a.png" })] {
            assert_eq!(app(json!([image(props)])), Vec::<String>::new());
        }
        let long = text("t", &"a long line that goes on and on ".repeat(20));
        assert!(app(json!([image(json!({ "alt": "A cat" })), long]))[0].contains("doesn't fit"));
    }

    #[test]
    fn letters_the_arc_has_not() {
        let found = review(text("t", "Sunny ☀ Grüße"));
        assert_eq!(found, ["The ARC can't draw these characters: ☀"]);
    }
}
