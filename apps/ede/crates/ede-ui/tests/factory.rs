//! The factory documents (apps/ede/ui, Express since #EDE-216) against the
//! look they get at run time.

use eui_core::theme::{resolve_token, Mode};
use serde_json::Value;

fn factory_documents() -> Vec<(String, Value)> {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../ui");
    let mut docs: Vec<(String, Value)> = std::fs::read_dir(&dir)
        .unwrap()
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "express"))
        .map(|p| {
            let stem = p.file_stem().unwrap().to_string_lossy().into_owned();
            let source = std::fs::read_to_string(&p).unwrap();
            let doc = ede_ui::compile_document(&stem, &source).unwrap_or_else(|issues| panic!("{stem}: {issues:?}"));
            (p.file_name().unwrap().to_string_lossy().into_owned(), doc)
        })
        .collect();
    docs.sort_by(|a, b| a.0.cmp(&b.0));
    docs
}

/// #EDE-60: a layer surface floats over windows, so its root must be opaque
/// in the dark theme (`$color.card` is a white glaze at 6% there: windows
/// showed through Settings). Popups sit over their own anchor; the sealed
/// documents are checked by their crate.
#[test]
fn layer_documents_have_an_opaque_root() {
    let theme = eui_core::themes::builtin_theme("exponential").expect("the exponential theme");
    let mut checked = 0;
    for (name, doc) in factory_documents() {
        if doc["surface"].get("layer").is_none() {
            continue;
        }
        let Some(bg) = doc["root"]["style"].get("backgroundColor") else {
            // No root background: the children paint their own (toasts),
            // or nothing of it shows (#EDE-253: the window menu's one-pixel
            // anchor; the menu is its popup).
            assert!(matches!(name.as_str(), "notifications.express" | "window-menu.express"), "{name}: a layer document's root paints a background");
            continue;
        };
        let resolved = resolve_token(&theme, bg, Mode::Dark).and_then(|v| v.as_str().map(str::to_string)).unwrap_or_else(|| bg.to_string());
        let hex = resolved.trim_start_matches('#');
        let opaque = hex.len() == 6 || (hex.len() == 8 && hex.ends_with("ff"));
        assert!(opaque, "{name}: the root background {bg} resolves to {resolved} in the dark theme, which is not opaque");
        checked += 1;
    }
    assert!(checked >= 3, "the panel, Settings, the OSD and the switcher were checked ({checked})");
}

/// Every factory document applies as shipped: the header, Tier C (every
/// `@call` in `surface.functions`), the body. The A2UI 1.0 move (#VAPP-289)
/// renamed the calls to `ede_*` and left the headers at `ede.*`, so eDE
/// 0.2.5 refused its own start menu and taskbar; this keeps the two in step.
#[test]
fn factory_documents_validate() {
    let mut checked = 0;
    for (name, doc) in factory_documents() {
        let stem = name.trim_end_matches(".express");
        let source = std::fs::read_to_string(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../ui").join(&name)).unwrap();
        assert!(ede_ui::validate_document(stem, &doc).is_ok());
        if let Err(issues) = ede_ui::validate_express(stem, &source) {
            panic!("{name}: {}", issues.iter().map(|i| i.to_string()).collect::<Vec<_>>().join("; "));
        }
        checked += 1;
    }
    assert!(checked >= 20, "every factory document was checked ({checked})");
}

/// #EDE-216: documents are Express only; no JSON document ships.
#[test]
fn no_json_documents_ship() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../ui");
    let json: Vec<String> = std::fs::read_dir(&dir).unwrap().filter_map(Result::ok).map(|e| e.file_name().to_string_lossy().into_owned()).filter(|n| n.ends_with(".json") && n != "theme.json").collect();
    assert!(json.is_empty(), "{json:?}");
}

/// #EDE-270: the Voice tray's Mute is a Toggle again: a press target with
/// only `on.change` (eui-core's `pressable`, what eui-gpui's click keys
/// on), pressed while /voice/muted, and a press calls `ede_voice {action:
/// mute}` (the holder flips the call's mute and feeds /voice/muted back).
#[test]
fn the_voice_tray_mute_toggle_presses_and_calls_the_holder() {
    let (_, doc) = factory_documents().into_iter().find(|(n, _)| n == "voice-tray.express").expect("voice-tray.express");
    let document = ede_ui::validate_document("voice-tray", &doc).expect("valid");
    let mut s = document.surface(eui_core::themes::builtin_theme("exponential").expect("the exponential theme"));
    s.set_data("/voice/call", Some(serde_json::json!(true))).unwrap();
    let mut m = eui_core::measure::FixedMeasure { sizes: Default::default(), wrap: true };
    s.layout(&mut m);
    let i = s.index_of("mute").expect("the Mute toggle");
    let node = s.layout_node(i).expect("laid out");
    assert_eq!((node.component.as_str(), node.pressable), ("Toggle", true));
    let calls: Vec<(String, Value)> = s.event(i, "press", None).into_iter().filter_map(|e| match e {
        eui_core::surface::OutEvent::FunctionCall { name, args, .. } => Some((name, args)),
        _ => None,
    }).collect();
    assert_eq!(calls, vec![("ede_voice".to_string(), serde_json::json!({"action": "mute"}))]);
}

/// #EDE-297: every icon-only control in every factory document has a
/// tooltip: `exponential-ui validate`'s warning (`ede_ui::doc::lint`) is
/// silent on all of them, and it does warn on a bare icon Button.
#[test]
fn factory_icon_buttons_have_tooltips() {
    for (name, doc) in factory_documents() {
        let warnings = ede_ui::doc::lint(&doc);
        assert!(warnings.is_empty(), "{name}: {}", warnings.iter().map(ToString::to_string).collect::<Vec<_>>().join("; "));
    }
    let bare = ede_ui::compile_document("t", "surface(\"t\", extensions={ede: {layer: \"top\", size: {width: 100, height: 40}}})\nroot = Stack(direction=\"horizontal\", children=[close, tip])\nclose = Button(label=\"Close\", icon=\"ui-close\", variant=\"ghost\", size=\"icon\")\ntip = Tooltip(content=\"Add\", children=[add])\nadd = Button(icon=\"ui-add\", variant=\"ghost\", size=\"icon\")\n").expect("compiles");
    let warnings = ede_ui::doc::lint(&bare);
    assert_eq!(warnings.iter().map(|w| w.path.as_str()).collect::<Vec<_>>(), ["#close"], "{warnings:?}");
    assert!(ede_ui::validate_express("t", "surface(\"t\", extensions={ede: {layer: \"top\", size: {width: 100, height: 40}}})\nroot = Stack(direction=\"horizontal\", children=[close])\nclose = Button(label=\"Close\", icon=\"ui-close\", variant=\"ghost\", size=\"icon\")\n").is_ok(), "a warning, never a refusal");
}

/// #EDE-305: Connect Exponential is a dialog window (its frame's ×, a
/// taskbar entry, never above other windows), no layer.
#[test]
fn connect_is_a_window() {
    let (_, doc) = factory_documents().into_iter().find(|(n, _)| n == "connect.express").expect("connect");
    assert!(doc["surface"].get("layer").is_none(), "no top layer above every window");
    assert_eq!(doc["surface"]["window"]["appId"], "at.exponential.connect");
}

/// #EDE-310: the pinned space view shows one state at a time (Starting…
/// before the first frame, the picture live, Space closed once its space
/// ended) and its Close unpins (`ede_space {}`); the tray's tile says
/// Starting… until its first picture.
#[test]
fn the_space_view_and_the_trays_tile_show_one_state_at_a_time() {
    let theme = || eui_core::themes::builtin_theme("exponential").expect("the exponential theme");
    let (_, doc) = factory_documents().into_iter().find(|(n, _)| n == "space-view.express").expect("space-view.express");
    let document = ede_ui::validate_document("space-view", &doc).expect("valid");
    let mut s = document.surface(theme());
    let mut m = eui_core::measure::FixedMeasure { sizes: Default::default(), wrap: true };
    let states = ["space_view_starting", "space_view_picture", "space_view_closed"];
    for (state, shown) in [("starting", 0), ("live", 1), ("closed", 2)] {
        s.set_data("/spaceView/state", Some(serde_json::json!(state))).unwrap();
        s.layout(&mut m);
        let live: Vec<bool> = states.iter().map(|id| s.index_of(id).and_then(|i| s.layout_node(i)).is_some()).collect();
        let want: Vec<bool> = (0..3).map(|i| i == shown).collect();
        assert_eq!(live, want, "{state}: one state shows");
    }
    let close = s.index_of("space_view_close").expect("the view's Close");
    let calls: Vec<(String, Value)> = s.event(close, "press", None).into_iter().filter_map(|e| match e {
        eui_core::surface::OutEvent::FunctionCall { name, args, .. } => Some((name, args)),
        _ => None,
    }).collect();
    assert_eq!(calls, vec![("ede_space".to_string(), serde_json::json!({}))]);
    // #EDE-353: the full-screen button goes full screen, and back.
    s.set_data("/spaceView/session", Some(serde_json::json!("s1"))).unwrap();
    s.set_data("/spaceView/state", Some(serde_json::json!("live"))).unwrap();
    for (fullscreen, size) in [(false, "fullscreen"), (true, "default")] {
        s.set_data("/spaceView/fullscreen", Some(serde_json::json!(fullscreen))).unwrap();
        s.layout(&mut m);
        let button = s.index_of("space_view_size").expect("the view's full-screen button");
        let calls: Vec<(String, Value)> = s.event(button, "press", None).into_iter().filter_map(|e| match e {
            eui_core::surface::OutEvent::FunctionCall { name, args, .. } => Some((name, args)),
            _ => None,
        }).collect();
        assert_eq!(calls, vec![("ede_space".to_string(), serde_json::json!({"session": "s1", "size": size}))], "fullscreen {fullscreen}");
    }

    let (_, doc) = factory_documents().into_iter().find(|(n, _)| n == "cu-tray.express").expect("cu-tray.express");
    let document = ede_ui::validate_document("cu-tray", &doc).expect("valid");
    let mut t = document.surface(theme());
    t.set_data("/cuTray/selected", Some(serde_json::json!({"id": "space-1", "title": "Fix the sign-in page", "control": "agent", "trace": []}))).unwrap();
    for (state, starting) in [("starting", true), ("live", false)] {
        t.set_data("/cuTray/tileState", Some(serde_json::json!(state))).unwrap();
        t.layout(&mut m);
        let shown = |id: &str| t.index_of(id).and_then(|i| t.layout_node(i)).is_some();
        assert_eq!((shown("tile_starting"), shown("tile")), (starting, !starting), "{state}");
    }
    // #EDE-340: screen rows with no space (`selected` null, as the shell
    // feeds it, or never fed): no tile, no space line, no space buttons.
    for selected in [Some(serde_json::Value::Null), None] {
        let mut t = document.surface(theme());
        t.set_data("/cuTray/screens", Some(serde_json::json!([{"session": "s1", "title": "Your Assistant", "subtitle": "Screen allowed", "stop": {"label": "Stop", "icon": "ui-stop", "value": "takeBack"}}]))).unwrap();
        if selected.is_some() {
            t.set_data("/cuTray/selected", selected.clone()).unwrap();
        }
        t.layout(&mut m);
        let shown = |id: &str| t.index_of(id).and_then(|i| t.layout_node(i)).is_some();
        assert_eq!(["tile_box", "body", "foot", "cu_empty"].map(|id| shown(id)), [false; 4], "{selected:?}: nothing of a space, and the tray is not empty");
        assert!(shown("screens_list") && shown("spaces_scroll"), "{selected:?}: the screen rows");
        // The last one gone while the popup is open: #EDE-305's empty state.
        t.set_data("/cuTray/screens", Some(serde_json::json!([]))).unwrap();
        t.layout(&mut m);
        let shown = |id: &str| t.index_of(id).and_then(|i| t.layout_node(i)).is_some();
        assert!(shown("cu_empty") && !shown("spaces_scroll"), "{selected:?}: No agent spaces");
    }
    // #EDE-340: a stopped chat: the Stop sentence heads the group, the
    // row's button place is left empty for the compositor's Allow again
    // (the shell sends where `stopped_allow.<root>` is drawn).
    let mut t = document.surface(theme());
    let root = "a7c3e9f1-5b2d-4e8a-9c6f-0d1e2f3a4b5c";
    t.set_data("/cuTray/stopped", Some(serde_json::json!([{"session": root, "short": "a7c3e9f1", "title": "Your Assistant", "subtitle": "Stopped", "allow": {"sealed": true}}]))).unwrap();
    t.set_data("/cuTray/scope", Some(serde_json::json!("Stop takes the screen back from this chat."))).unwrap();
    t.layout(&mut m);
    let shown = |id: &str| t.index_of(id).and_then(|i| t.layout_node(i)).is_some();
    assert!(shown("scope_line") && shown(&format!("stopped_allow.{root}")) && !shown("cu_empty"), "the sentence and the stopped row's empty place");
}
