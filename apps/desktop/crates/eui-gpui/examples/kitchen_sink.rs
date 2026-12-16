//! The kitchen sink in a real window, outside the IDE (a visual check of the
//! painter on any desktop): `cargo run -p eui-gpui --example
//! kitchen_sink`. Env: `XUI_THEME=neutral|exponential|playful|orange` (default
//! `exponential`), `XUI_MODE=light|dark|system`, `XUI_LOCALE=<bcp47>` (`ar`
//! paints RTL), `XUI_DENSITY=compact|comfortable`, `XUI_OPEN=1` (open every
//! overlay), `XUI_SCROLL=<px>` (pre-scroll), `XUI_SIZE=<w>x<h>`,
//! `XUI_SPECIMEN=<id>` (one `specimens.json` entry instead of the sink),
//! `XUI_OPEN=<trigger id>` (open that overlay only), `XUI_PRESS=<id>,…`
//! (press those nodes once built: nested submenus),
//! `XUI_SUBMIT_CASE=<name substring>` (#VAPP-330: one `round4-contract.json`
//! closeOnSubmit case, its form submitted once painted, every host function
//! answered with the case's `outcome`: the rollback keeps the Dialog open),
//! `XUI_TREE=<file>` (a nested tree instead), `XUI_FORCED=<json>` (forced
//! states: `{"b":["focus"]}`).

use eui_core::surface::SurfaceSettings;
use eui_core::theme::{Density, Mode, ModeSetting};
use eui_core::NestedNode;
use eui_gpui::view::{SurfaceView, SurfaceViewOptions};
use gpui::{div, prelude::*, px, size, App, Bounds, Entity, ScrollHandle, TitlebarOptions, Window, WindowBounds, WindowOptions};
use serde_json::{json, Value};

const KITCHEN_SINK: &str = include_str!("../../../../../packages/exponential-ui/fixtures/kitchen-sink.json");
const SPECIMENS: &str = include_str!("../../../../../packages/exponential-ui/fixtures/specimens.json");
const ROUND4: &str = include_str!("../../../../../packages/exponential-ui/fixtures/round4-contract.json");

/// `XUI_SUBMIT_CASE`'s host: every function call answers `outcome`; `then`
/// (the call's event, a submit's close) runs only when it did not fail.
struct Answering {
    outcome: Value,
}

impl eui_gpui::host::HostPlugin for Answering {
    fn on_function_call_then(&self, _event: &eui_gpui::host::FunctionCallEvent, then: Box<dyn FnOnce(&mut App)>, cx: &mut App) {
        let failed = self.outcome.get("error").is_some() || matches!(self.outcome["decision"].as_str(), Some("deny" | "not_found"));
        if !failed {
            cx.defer(then);
        }
    }
}

struct Shell {
    view: Entity<SurfaceView>,
    scroll: ScrollHandle,
    pending: Option<f32>,
    bg: gpui::Hsla,
}

impl Render for Shell {
    fn render(&mut self, _: &mut Window, cx: &mut gpui::Context<Self>) -> impl IntoElement {
        if let Some(y) = self.pending {
            if self.scroll.max_offset().y > px(0.0) {
                self.scroll.set_offset(gpui::point(px(0.0), px(-y)));
                self.pending = None;
                cx.notify();
            }
        }
        div().size_full().bg(self.bg).child(div().id("scroll").size_full().overflow_y_scroll().track_scroll(&self.scroll).child(div().w_full().p(px(16.0)).child(self.view.clone())))
    }
}

fn env(key: &str) -> Option<String> {
    std::env::var(key).ok().map(|v| v.trim().to_string()).filter(|v| !v.is_empty())
}

fn main() {
    let app = gpui_platform::application().with_assets(gpui_component_assets::Assets);
    app.run(|cx: &mut App| {
        gpui_component::init(cx);
        let fonts = concat!(env!("CARGO_MANIFEST_DIR"), "/../../assets/fonts");
        let mut data = Vec::new();
        for entry in std::fs::read_dir(fonts).into_iter().flatten().flatten() {
            if entry.path().extension().is_some_and(|e| e == "ttf") {
                if let Ok(bytes) = std::fs::read(entry.path()) {
                    data.push(std::borrow::Cow::Owned(bytes));
                }
            }
        }
        let _ = cx.text_system().add_fonts(data);
        let theme_id = env("XUI_THEME").unwrap_or_else(|| "exponential".into());
        let theme = eui_core::themes::builtin_theme(&theme_id).or_else(|| eui_core::themes::builtin_theme("exponential"));
        let locale = env("XUI_LOCALE").unwrap_or_else(|| "en-US".into());
        let mode_env = env("XUI_MODE").unwrap_or_else(|| "dark".into());
        let mode = if mode_env == "light" { Mode::Light } else { Mode::Dark };
        let settings = SurfaceSettings {
            contrast: if env("XUI_CONTRAST").as_deref() == Some("high") { eui_core::surface::ContrastSetting::High } else { eui_core::surface::ContrastSetting::Normal },
            locale: locale.clone(),
            mode: match mode_env.as_str() {
                "system" => ModeSetting::System,
                "light" => ModeSetting::Light,
                _ => ModeSetting::Dark,
            },
            density: env("XUI_DENSITY").and_then(|d| Density::parse(&d)).unwrap_or_default(),
            ..SurfaceSettings::default()
        };
        let (w, h) = env("XUI_SIZE").and_then(|s| s.split_once('x').and_then(|(a, b)| Some((a.parse::<f32>().ok()?, b.parse::<f32>().ok()?)))).unwrap_or((1440.0, 900.0));
        let bounds = Bounds::centered(None, size(px(w), px(h)), cx);
        let bg = theme.as_ref().and_then(|t| t.modes.get(mode).color.get("background").cloned()).and_then(|c| eui_gpui::paint::color::parse_hex(&c)).unwrap_or(gpui::black());
        cx.open_window(
            WindowOptions { window_bounds: Some(WindowBounds::Windowed(bounds)), titlebar: Some(TitlebarOptions { title: Some("Exponential UI kitchen sink".into()), ..Default::default() }), ..Default::default() },
            move |window, cx| {
                let submit_case: Option<Value> = env("XUI_SUBMIT_CASE").map(|name| {
                    let all: Value = serde_json::from_str(ROUND4).expect("the round 4 fixture parses");
                    all["closeOnSubmit"].as_array().and_then(|c| c.iter().find(|c| c["name"].as_str().is_some_and(|n| n.contains(name.as_str())))).cloned().expect("a closeOnSubmit case with that name")
                });
                let view = cx.new(|cx| {
                    let host: std::rc::Rc<dyn eui_gpui::host::HostPlugin> = match &submit_case {
                        Some(c) => std::rc::Rc::new(Answering { outcome: c["outcome"].clone() }),
                        None => SurfaceViewOptions::default().host,
                    };
                    let mut v = SurfaceView::new(SurfaceViewOptions { surface_id: "kitchen-sink".into(), theme, mode, settings: Some(settings), host, ..Default::default() }, window, cx);
                    if let Some(c) = &submit_case {
                        v.set_data("", Some(c["data"].clone()), cx).expect("data");
                        v.set_nested(serde_json::from_value(c["input"].clone()).expect("the case's tree"), cx);
                        let go = format!("{}_go", c["form"].as_str().unwrap_or_default());
                        cx.on_next_frame(window, move |v: &mut SurfaceView, window, cx| {
                            if let Some(i) = v.index_of(&go) {
                                v.press(i, window, cx);
                            }
                        });
                        return v;
                    }
                    v.set_data("/draft", Some(json!({"title": ""})), cx).expect("data");
                    v.set_data("/ui", Some(json!({"confirmOpen": false})), cx).expect("data");
                    let posts: Vec<Value> = (0..40).map(|i| json!({"title": format!("Post {}", i + 1), "score": format!("{} points", (40 - i) * 7)})).collect();
                    v.set_data("/posts", Some(Value::Array(posts)), cx).expect("data");
                    // The fixture's root pins `direction: ltr`; an RTL locale
                    // lets the locale decide (the core's rule).
                    let mut raw: Value = match env("XUI_SPECIMEN") {
                        Some(id) => {
                            let all: Value = serde_json::from_str(SPECIMENS).expect("the specimens parse");
                            all["specimens"].as_array().and_then(|s| s.iter().find(|e| e["id"] == id.as_str())).map(|e| e["node"].clone()).expect("a specimen with that id")
                        }
                        None => serde_json::from_str(KITCHEN_SINK).expect("the kitchen sink parses"),
                    };
                    if eui_core::locale::text_direction(&locale) == "rtl" {
                        if let Some(style) = raw.get_mut("style").and_then(Value::as_object_mut) {
                            style.remove("direction");
                        }
                    }
                    // #EDE-301: `XUI_TREE=<file>` paints that nested tree instead;
                    // `XUI_FORCED=<json id → states>` forces states (focus pictures).
                    if let Some(path) = env("XUI_TREE") {
                        raw = serde_json::from_str(&std::fs::read_to_string(&path).expect("XUI_TREE readable")).expect("XUI_TREE parses");
                    }
                    let tree: NestedNode = serde_json::from_value(raw).expect("the kitchen sink parses");
                    v.set_nested(tree, cx);
                    if let Some(forced) = env("XUI_FORCED") {
                        let map: std::collections::BTreeMap<String, Vec<String>> = serde_json::from_str(&forced).expect("XUI_FORCED parses");
                        v.set_forced_states(map, cx);
                    }
                    if let Some(open) = env("XUI_OPEN") {
                        let nodes = v.surface_mut().nodes();
                        let ids: Vec<String> = nodes.iter().filter(|n| !n.removed).filter_map(|n| n.trigger_for.clone()).filter(|id| open == "1" || *id == open).collect();
                        for id in ids {
                            v.surface_mut().set_open(&id, true);
                        }
                    }
                    // #EXP-2696: press these nodes in order once built (a
                    // submenu row opens its level: `XUI_PRESS=m.item.3,m.item.3.3`).
                    for id in env("XUI_PRESS").map(|p| p.split(',').map(str::to_string).collect::<Vec<_>>()).unwrap_or_default() {
                        let s = v.surface_mut();
                        s.nodes();
                        if let Some(i) = s.index_of(&id) {
                            s.event(i, "press", None);
                        }
                    }
                    v
                });
                let shell = cx.new(|_| Shell { view, scroll: ScrollHandle::new(), pending: env("XUI_SCROLL").and_then(|s| s.parse().ok()), bg });
                cx.new(|cx| gpui_component::Root::new(shell, window, cx))
            },
        )
        .expect("a window");
        cx.activate(true);
    });
}
