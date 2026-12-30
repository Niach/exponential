//! #EXP-1725: the IDE's shell regions drawn HEADLESS with the real text
//! system and the real rows: the pictures of a region (no window on any
//! display) and the frame times its move is judged by. Run with
//! `EXP_SHELL_SHOTS=<dir> cargo test -p ui --release -- --ignored shell_ --nocapture`.
use std::{borrow::Cow, path::PathBuf, sync::Arc};

use gpui::{px, size, AppContext as _, AssetSource, Entity, HeadlessAppContext, SharedString, Window};
use serde_json::json;

use uicore_model::ide::{IdeActiveInput, IdeCount, IdeDeviceInput, IdeItemInput, IdeLayoutEntry, IdeSidebarInput, IdeTeamInput, IdeTone};

use crate::navigation::nav_for_window;
use crate::sidebar::RailView;
use crate::transcript_bench::{draw, percentile};

const SIDEBAR: (f32, f32) = (272., 900.);

#[test]
#[ignore]
fn shell_local_desktop() {
    let Some(dir) = std::env::var_os("EXP_SHELL_SHOTS") else { return };
    let mut cx = headless();
    let root = crate::test_home::tempdir().unwrap();
    let path = root.path().to_path_buf();
    cx.update(|cx| {
        crate::init(cx);
        let store = sync::Store::open(cx, None, None);
        cx.set_global(store);
        crate::local_desktops::install(path, cx);
        assert!(crate::local_desktops::enter_current(cx));
    });
    let handle = open(&mut cx, size(px(SIDEBAR.0), px(SIDEBAR.1)));
    let window: gpui::AnyWindowHandle = handle.into();
    for _ in 0..4 {
        draw(window, &mut cx);
        cx.run_until_parked();
    }
    let shot = cx.capture_screenshot(window).expect("the frame");
    shot.save(std::path::Path::new(&dir).join("ide-local.png")).expect("the PNG");
    std::mem::forget(cx);
    std::mem::forget(root);
}

#[test]
#[ignore]
fn shell_header() {
    let Some(dir) = std::env::var_os("EXP_SHELL_SHOTS") else { return };
    let mut cx = headless();
    cx.update(seeded);
    let handle = cx
        .open_window(size(px(SIDEBAR.0), px(64.)), |window: &mut Window, cx| {
            let nav = nav_for_window(window, cx);
            let _ = &nav;
            crate::shell_regions::HeaderRegion::new(nav, window, cx)
        })
        .expect("a headless window");
    let window: gpui::AnyWindowHandle = handle.into();
    let region = cx.update(|cx| handle.entity(cx).expect("the header"));
    cx.update_window(window, |_, window, cx| {
        let nav = nav_for_window(window, cx);
        region.update(cx, |region, cx| region.refresh(&nav, cx));
    })
    .expect("the window");
    for _ in 0..4 {
        draw(window, &mut cx);
        cx.run_until_parked();
    }
    let shot = cx.capture_screenshot(window).expect("the frame");
    shot.save(std::path::Path::new(&dir).join("ide-header.png")).expect("the PNG");
    std::mem::forget(cx);
}

#[test]
#[ignore]
fn shell_local_repositories() {
    let Some(dir) = std::env::var_os("EXP_SHELL_SHOTS") else { return };
    let mut cx = headless();
    let root = crate::test_home::tempdir().unwrap();
    let path = root.path().join("desktops");
    let folder = root.path().join("my-app");
    std::fs::create_dir_all(folder.join(".git")).unwrap();
    std::fs::write(folder.join(".git/HEAD"), "ref: refs/heads/main\n").unwrap();
    cx.update(|cx| {
        crate::init(cx);
        let store = sync::Store::open(cx, None, None);
        cx.set_global(store);
        crate::local_desktops::install(path, cx);
        assert!(crate::local_desktops::enter_current(cx));
        let trpc = crate::queries::trpc_client(cx).unwrap();
        api::repositories::link_folder(&trpc, folder.to_str().unwrap(), None).unwrap();
    });
    let handle = cx
        .open_window(size(px(720.), px(260.)), |window: &mut Window, cx| {
            let nav = nav_for_window(window, cx);
            cx.new(|cx| crate::settings::repositories::RepositoriesPane::new(nav, window, cx))
        })
        .expect("a headless window");
    let window: gpui::AnyWindowHandle = handle.into();
    for _ in 0..4 {
        draw(window, &mut cx);
        cx.run_until_parked();
    }
    let shot = cx.capture_screenshot(window).expect("the frame");
    shot.save(std::path::Path::new(&dir).join("ide-local-repositories.png")).expect("the PNG");
    std::mem::forget(cx);
    std::mem::forget(root);
}

/// The band the top tab bar sits in: it records the left presses that
/// reach it, as the titlebar's drag latch does.
struct DragBand {
    region: Entity<crate::shell_regions::TabBarRegion>,
    presses: std::rc::Rc<std::cell::Cell<u32>>,
}

impl gpui::Render for DragBand {
    fn render(&mut self, _: &mut Window, _: &mut gpui::Context<Self>) -> impl gpui::IntoElement {
        use gpui::{InteractiveElement as _, ParentElement as _, Styled as _};
        let presses = self.presses.clone();
        gpui::div()
            .size_full()
            .on_mouse_down(gpui::MouseButton::Left, move |_, _, _| presses.set(presses.get() + 1))
            .child(gpui::div().w_full().h(px(crate::app_title_bar::WORK_TABS_BAND_H)).child(self.region.clone()))
    }
}

/// The top band drags the window (Danny, desktop 0.14.156: the whole bar
/// was a pointer with an empty tooltip and swallowed the drag). Only the
/// strip's tabs, closes, + and +N are pressable; nothing spans the band
/// (the +N menu's anchor is a zero-width box at its end), and a press on
/// the empty rest reaches the titlebar behind it while one on a tab never
/// does.
#[test]
fn the_tab_band_is_pressable_only_on_its_controls() {
    if !gpu_or_skip("the_tab_band_is_pressable_only_on_its_controls") {
        return;
    }
    let mut cx = headless();
    cx.update(seeded);
    let presses = std::rc::Rc::new(std::cell::Cell::new(0));
    let band_presses = presses.clone();
    let handle = cx
        .open_window(size(px(1100.), px(44.)), move |window: &mut Window, cx| {
            let region = crate::shell_regions::TabBarRegion::new(window, cx);
            cx.new(|_| DragBand { region, presses: band_presses })
        })
        .expect("a headless window");
    let window: gpui::AnyWindowHandle = handle.into();
    let region = cx.update(|cx| handle.update(cx, |band, _, _| band.region.clone()).expect("the band"));
    let press = |cx: &mut HeadlessAppContext, x: f32| {
        cx.update_window(window, |_, window, cx| {
            let position = gpui::point(px(x), px(24.));
            window.dispatch_event(gpui::PlatformInput::MouseMove(gpui::MouseMoveEvent { position, pressed_button: None, modifiers: Default::default() }), cx);
            window.dispatch_event(gpui::PlatformInput::MouseDown(gpui::MouseDownEvent { button: gpui::MouseButton::Left, position, modifiers: Default::default(), click_count: 1, first_mouse: false }), cx);
            window.dispatch_event(gpui::PlatformInput::MouseUp(gpui::MouseUpEvent { button: gpui::MouseButton::Left, position, modifiers: Default::default(), click_count: 1 }), cx);
        })
        .expect("the window");
    };
    for titles in [&["Fix the login redirect", "zsh"][..], &["APP-1 Crash on launch", "Fix the login redirect", "APP-12 Offline queue for issue edits", "zsh", "Mobile App", "Release checklist", "APP-31 Rewrite the image cache", "npm run dev", "One more", "And another"][..]] {
        cx.update(|cx| region.update(cx, |region, cx| region.show(titles, cx)));
        for _ in 0..4 {
            draw(window, &mut cx);
            cx.run_until_parked();
        }
        let (spans, strip_right) = cx.update(|cx| region.read(cx).pressable_spans(cx));
        assert!(strip_right > 0. && strip_right < 1100., "{titles:?}: the strip ends at {strip_right}");
        for (id, left, right) in &spans {
            assert!(id.starts_with("ide_tabs."), "{titles:?}: {id} is pressable");
            assert!(*left >= 0. && *right <= strip_right + 0.5, "{titles:?}: {id} spans {left}..{right} past the strip's end {strip_right}");
        }
        presses.set(0);
        press(&mut cx, 1090.);
        assert_eq!(presses.get(), 1, "{titles:?}: a press on the empty band reaches the titlebar");
        let (_, first_left, first_right) = spans.iter().find(|(id, ..)| id.starts_with("ide_tabs.tab.")).cloned().expect("a tab");
        presses.set(0);
        press(&mut cx, (first_left + first_right) / 2.);
        assert_eq!(presses.get(), 0, "{titles:?}: a press on a tab is the tab's");
    }
    std::mem::forget(cx);
}

/// #EXP-1814: the +N menu opens BELOW the top band and stays inside the
/// window (it used to land above the band, off screen): the strip's popups
/// are placed against the window, not the 44px region.
#[test]
fn the_more_menu_opens_below_the_top_band() {
    if !gpu_or_skip("the_more_menu_opens_below_the_top_band") {
        return;
    }
    let mut cx = headless();
    cx.update(seeded);
    let presses = std::rc::Rc::new(std::cell::Cell::new(0));
    let (window_w, window_h) = (1100., 500.);
    let handle = cx
        .open_window(size(px(window_w), px(window_h)), move |window: &mut Window, cx| {
            let region = crate::shell_regions::TabBarRegion::new(window, cx);
            cx.new(|_| DragBand { region, presses })
        })
        .expect("a headless window");
    let window: gpui::AnyWindowHandle = handle.into();
    let region = cx.update(|cx| handle.update(cx, |band, _, _| band.region.clone()).expect("the band"));
    let titles = ["APP-1 Crash on launch", "Fix the login redirect", "APP-12 Offline queue for issue edits", "zsh", "Mobile App", "Release checklist", "APP-31 Rewrite the image cache", "npm run dev", "One more", "And another"];
    cx.update(|cx| region.update(cx, |region, cx| region.show(&titles, cx)));
    for _ in 0..4 {
        draw(window, &mut cx);
        cx.run_until_parked();
    }
    let (menu, more) = cx.update(|cx| region.read(cx).more_menu_frame(cx));
    assert!(menu.is_none(), "closed until +N is pressed");
    assert!(more.is_some_and(|f| f.w > 0.), "the strip overflows into +N");
    cx.update(|cx| region.update(cx, |region, cx| region.show_more(&titles, 4, cx)));
    for _ in 0..6 {
        draw(window, &mut cx);
        cx.run_until_parked();
    }
    let (menu, _) = cx.update(|cx| region.read(cx).more_menu_frame(cx));
    let menu = menu.expect("+N opens its menu");
    let band = crate::app_title_bar::WORK_TABS_BAND_H;
    assert!(menu.y >= band - 6., "the menu hangs below the band: {menu:?}");
    assert!(menu.h > 0. && menu.y + menu.h <= window_h, "inside the window: {menu:?}");
    assert!(menu.x >= 0. && menu.x + menu.w <= window_w, "inside the window: {menu:?}");
    std::mem::forget(cx);
}

/// #EXP-2052: the footer's account menu (What's new, About, Sign out) opens
/// ABOVE its row and inside the window, at a small window and a large one
/// (it flipped under the row, off the window's bottom edge, so Sign out
/// could not be reached): the footer's popups are placed against the
/// window, not the row's own box.
#[test]
fn the_account_menu_opens_above_the_footer() {
    use gpui::{Modifiers, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, PlatformInput};
    if !gpu_or_skip("the_account_menu_opens_above_the_footer") {
        return;
    }
    let mut cx = headless();
    cx.update(seeded);
    for (window_w, window_h) in [(777., 465.), (2228., 1423.)] {
        let handle = open(&mut cx, size(px(window_w), px(window_h)));
        let window: gpui::AnyWindowHandle = handle.into();
        let footer = cx.update(|cx| handle.entity(cx).expect("the rail").read(cx).region().read(cx).footer());
        let settle = |cx: &mut HeadlessAppContext| {
            for _ in 0..4 {
                draw(window, cx);
                cx.run_until_parked();
            }
        };
        let input = |cx: &mut HeadlessAppContext, event: PlatformInput| {
            cx.update_window(window, |_, window, cx| {
                window.dispatch_event(event, cx);
            })
            .expect("the window");
        };
        settle(&mut cx);
        let row = cx.update(|cx| footer.read(cx).painted_bounds("ide_account_trigger")).expect("the account row painted");
        assert!(f32::from(row.bottom()) <= window_h && f32::from(row.bottom()) > window_h - 60., "{window_w}x{window_h}: the row sits at the window's bottom: {row:?}");
        assert!(cx.update(|cx| footer.read(cx).layers().is_empty()), "closed until the row is pressed");
        let at = row.center();
        input(&mut cx, PlatformInput::MouseMove(MouseMoveEvent { position: at, pressed_button: None, modifiers: Modifiers::default() }));
        input(&mut cx, PlatformInput::MouseDown(MouseDownEvent { button: MouseButton::Left, position: at, modifiers: Modifiers::default(), click_count: 1, first_mouse: false }));
        input(&mut cx, PlatformInput::MouseUp(MouseUpEvent { button: MouseButton::Left, position: at, modifiers: Modifiers::default(), click_count: 1 }));
        settle(&mut cx);
        let (menu, sign_out) = cx.update(|cx| {
            let view = footer.read(cx);
            let layer = view.layers().iter().find(|l| l.owner == "ide_account").expect("the row opens the account menu");
            let origin = view.origin();
            let menu = view.frame(layer.root).map(|f| (f32::from(origin.x) + f.x, f32::from(origin.y) + f.y, f.w, f.h)).expect("the menu's frame");
            let sign_out = view.placed_nodes().iter().find(|n| n.component == "Text" && n.props.get("text").and_then(|t| t.as_str()) == Some("Sign out")).and_then(|n| view.painted_bounds(&n.id));
            (menu, sign_out)
        });
        let (x, y, w, h) = menu;
        assert!(h > 0. && y >= 0. && y + h <= f32::from(row.top()), "{window_w}x{window_h}: the menu opens above the row {row:?}: {menu:?}");
        assert!(x >= 0. && x + w <= window_w, "{window_w}x{window_h}: inside the window: {menu:?}");
        let sign_out = sign_out.expect("Sign out painted");
        assert!(f32::from(sign_out.top()) >= 0. && f32::from(sign_out.bottom()) <= f32::from(row.top()), "{window_w}x{window_h}: Sign out shows above the row: {sign_out:?}");
    }
    std::mem::forget(cx);
}

#[test]
#[ignore]
fn shell_tab_bar_frames() {
    let mut cx = headless();
    cx.update(seeded);
    let handle = cx
        .open_window(size(px(1100.), px(44.)), |window: &mut Window, cx| crate::shell_regions::TabBarRegion::new(window, cx))
        .expect("a headless window");
    let window: gpui::AnyWindowHandle = handle.into();
    let region = cx.update(|cx| handle.entity(cx).expect("the tab bar"));
    let titles = ["APP-1 Crash on launch", "Fix the login redirect", "APP-12 Offline queue for issue edits", "zsh", "Mobile App", "Release checklist", "APP-31 Rewrite the image cache", "npm run dev"];
    cx.update(|cx| region.update(cx, |region, cx| region.show(&titles, cx)));
    for _ in 0..4 {
        draw(window, &mut cx);
        cx.run_until_parked();
    }
    if let Some(dir) = std::env::var_os("EXP_SHELL_SHOTS") {
        let shot = cx.capture_screenshot(window).expect("the frame");
        shot.save(std::path::Path::new(&dir).join("ide-tabs.png")).expect("the PNG");
    }
    let mut times: Vec<f64> = (0..120).map(|_| draw(window, &mut cx)).collect();
    times.sort_by(f64::total_cmp);
    eprintln!("shell tab bar: median {:.2} ms, p95 {:.2} ms", percentile(&times, 0.5), percentile(&times, 0.95));
    std::mem::forget(cx);
}

/// The app's assets from the source tree, gpui-component's behind them.
pub(crate) struct Assets;

fn asset_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets")
}

impl AssetSource for Assets {
    fn load(&self, path: &str) -> gpui::Result<Option<Cow<'static, [u8]>>> {
        match std::fs::read(asset_root().join(path)) {
            Ok(bytes) => Ok(Some(Cow::Owned(bytes))),
            Err(_) => gpui_component_assets::Assets.load(path),
        }
    }

    fn list(&self, path: &str) -> gpui::Result<Vec<SharedString>> {
        gpui_component_assets::Assets.list(path)
    }
}

/// #EXP-1825: the GPU tests that run in `gate` need a headless adapter, and
/// a GitHub-hosted runner (pick-runner's fallback) has none. Without one the
/// test SKIPS with a message, unless `EXP_REQUIRE_GPU=1` (set on the Mint's
/// self-hosted runners), where a missing adapter is a real failure.
pub(crate) fn gpu_or_skip(test: &str) -> bool {
    let error = match gpui_platform::current_headless_renderer() {
        Ok(Some(_)) => return true,
        Ok(None) => "this platform has no headless renderer".to_string(),
        Err(error) => format!("{error:#}"),
    };
    if std::env::var("EXP_REQUIRE_GPU").is_ok_and(|v| v == "1") {
        panic!("{test}: EXP_REQUIRE_GPU=1 but no headless GPU adapter: {error}");
    }
    eprintln!("SKIPPED {test}: no headless GPU adapter ({error}); set EXP_REQUIRE_GPU=1 to fail instead");
    false
}

pub(crate) fn headless() -> HeadlessAppContext {
        let mut cx = HeadlessAppContext::with_platform(crate::test_text_system(), Arc::new(Assets), gpui_platform::current_headless_renderer);
    cx.update(|cx| {
        let fonts = std::fs::read_dir(asset_root().join("fonts")).into_iter().flatten().flatten().map(|f| f.path()).filter(|p| p.extension().is_some_and(|e| e == "ttf")).filter_map(|p| std::fs::read(p).ok()).map(Cow::Owned).collect();
        cx.text_system().add_fonts(fonts).expect("the fonts");
        gpui_component::init(cx);
        theme::init(cx);
    });
    cx
}

fn seed<T: sync::ShapeRow + serde::de::DeserializeOwned>(collection: &Entity<sync::Collection<T>>, rows: serde_json::Value, cx: &mut gpui::App) {
    collection.update(cx, |c, cx| {
        for row in rows.as_array().unwrap() {
            let row: T = serde_json::from_value(row.clone()).expect("a store row");
            c.seed(row.key(), row);
        }
        cx.notify();
    });
}

fn seeded(cx: &mut gpui::App) {
    crate::init(cx);
    let store = sync::Store::open(cx, None, None);
    cx.set_global(store);
    let c = sync::Store::global(cx).collections().clone();
    seed(&c.teams, json!([{"id": "t1", "name": "Exponential", "slug": "exponential"}, {"id": "t2", "name": "Acme", "slug": "acme"}]), cx);
    seed(&c.boards, json!([
        {"id": "b1", "team_id": "t1", "name": "Mobile App", "slug": "mobile-app", "prefix": "APP", "color": "#22c55e", "sort_order": 1},
        {"id": "b2", "team_id": "t1", "name": "Website", "slug": "website", "prefix": "WEB", "color": "#3b82f6", "sort_order": 2},
        {"id": "b3", "team_id": "t1", "name": "Infrastructure", "slug": "infra", "prefix": "INF", "color": "#f97316", "sort_order": 3}
    ]), cx);
    seed(&c.issues, json!([
        {"id": "i1", "board_id": "b1", "number": 1, "identifier": "APP-1", "title": "Crash on launch", "status": "todo"}
    ]), cx);
}

fn open(cx: &mut HeadlessAppContext, bounds: gpui::Size<gpui::Pixels>) -> gpui::WindowHandle<RailView> {
    cx.open_window(bounds, |window: &mut Window, cx| {
        let nav = nav_for_window(window, cx);
        let _ = &nav;
        cx.new(|cx| RailView::new(window, cx))
    })
    .expect("a headless window")
}

/// #FEED-232: chat-list rows wearing THE count badge (`row_badge`):
/// waiting with nothing unread = 1 attention, waiting with replies, plain
/// unread = muted, a busy row = no badge.
struct ChatRowsShot;

impl gpui::Render for ChatRowsShot {
    fn render(&mut self, _: &mut Window, cx: &mut gpui::Context<Self>) -> impl gpui::IntoElement {
        use domain::chats::{ChatLead, ChatPreview, ChatPreviewKind, ChatRow};
        use gpui::{ParentElement as _, Styled as _};
        use gpui_component::ActiveTheme as _;
        let row = |id: &str, title: &str, lead: ChatLead, kind: ChatPreviewKind, text: &str, unread_count: usize, needs_you: bool, busy: bool| ChatRow {
            session_id: id.into(),
            team_id: "t1".into(),
            title: title.into(),
            device_id: None,
            group: domain::session_tree::ChatsListKey::Recent,
            lead,
            preview: ChatPreview { kind, text: text.into() },
            activity_at: String::new(),
            time: "9:41".into(),
            unread_count,
            needs_you,
            busy,
            word: None,
            waiting: None,
            wall: None,
            dim: false,
        };
        let rows = [
            row("r1", "Fix the login redirect", ChatLead::NeedsYou, ChatPreviewKind::Plan, "Plan: move the redirect into the auth guard", 0, true, false),
            row("r2", "Ship the release notes", ChatLead::NeedsYou, ChatPreviewKind::Question, "Question: which build goes out first?", 3, true, false),
            row("r3", "Dark mode for the settings", ChatLead::Waiting, ChatPreviewKind::Agent, "Done: the settings follow the theme now", 2, false, false),
            row("r4", "Profile the board query", ChatLead::Working, ChatPreviewKind::Working, "Working", 0, false, true),
            row("r5", "Rename the export button", ChatLead::Waiting, ChatPreviewKind::Agent, "Renamed it everywhere", 0, false, false),
        ];
        gpui::div()
            .size_full()
            .bg(cx.theme().background)
            .flex()
            .flex_col()
            .children(rows.iter().map(|row| crate::chat_list::chat_row(row, crate::chat_list::chat_lead_disc(row.lead, None, false, cx), &[], cx)))
    }
}

#[test]
#[ignore]
fn shell_chat_rows() {
    let Some(dir) = std::env::var_os("EXP_SHELL_SHOTS") else { return };
    let mut cx = headless();
    cx.update(seeded);
    let handle = cx.open_window(size(px(560.), px(420.)), |_: &mut Window, cx| cx.new(|_| ChatRowsShot)).expect("a headless window");
    let window: gpui::AnyWindowHandle = handle.into();
    for _ in 0..4 {
        draw(window, &mut cx);
        cx.run_until_parked();
    }
    let shot = cx.capture_screenshot(window).expect("the frame");
    shot.save(std::path::Path::new(&dir).join("chat-rows.png")).expect("the PNG");
    std::mem::forget(cx);
}

/// #EXP-2027: one item of a team's list.
fn item(kind: &str, id: &str, name: &str) -> IdeItemInput {
    IdeItemInput { kind: kind.into(), id: id.into(), name: name.into(), icon: if kind == "agent" { "settings-agents".into() } else if kind == "app" { "ui-file".into() } else if kind == "session" { "nav-chats".into() } else { format!("ide:board:{id}") }, slug: (kind == "app").then(|| id.into()), ..Default::default() }
}

/// #EXP-2027: the owner-approved draft's tree: Devices with three rows,
/// Acme open (a Mobile folder of a board, an agent, an app and a placed
/// session; boards, an agent and an app at its top level), Side project
/// folded with its needs-you count.
fn sample() -> IdeSidebarInput {
    let device = |id: &str, name: &str, online: bool, team_mark: Option<&str>| IdeDeviceInput { id: id.into(), name: name.into(), icon: if team_mark.is_some() { "ui-server".into() } else { "nav-devices".into() }, online, team_mark: team_mark.map(Into::into) };
    IdeSidebarInput {
        screen: "home".into(),
        assistant: Some(uicore_model::ide::IdeAssistantInput { id: "as1".into(), name: "Bro".into(), unread: 2, needs_you: false }),
        needs_you: 0,
        drafts: 0,
        chats: IdeCount { count: 1, tone: IdeTone::Attention },
        devices: vec![device("d1", "Alex's MacBook Pro", true, None), device("d2", "Mint workstation", true, None), device("d3", "Acme build server", false, Some("ide:team:t1"))],
        devices_open: true,
        ci: IdeCount { count: 1, tone: IdeTone::Attention },
        teams: vec![
            IdeTeamInput {
                id: "t1".into(),
                name: "Acme".into(),
                mark: "ui-team".into(),
                open: true,
                owner: true,
                items: vec![item("board", "b1", "Mobile App"), item("board", "b2", "Launch Marketing"), item("board", "b3", "Product Feedback"), item("agent", "a1", "Triage"), item("agent", "a2", "Release"), item("app", "x1", "CRM"), item("app", "x2", "Release checklist"), item("session", "s1", "Store screenshots")],
                layout: vec![entry("f1", "folder", None, None, Some("Mobile"), 1.), entry("e1", "item", Some("b1"), Some("f1"), None, 1.), entry("e2", "item", Some("a2"), Some("f1"), None, 2.), entry("e3", "item", Some("x2"), Some("f1"), None, 3.), entry("e4", "item", Some("s1"), Some("f1"), None, 4.)],
            },
            IdeTeamInput { id: "t2".into(), name: "Side project".into(), mark: "ui-team".into(), open: false, owner: true, items: vec![item("board", "b9", "Site")], layout: Vec::new() },
        ],
        active: vec![IdeActiveInput { id: "r1".into(), title: "Fix the login redirect".into(), icon: "nav-chats".into(), session_ids: vec!["r1".into()], team_mark: Some("ide:team:t1".into()), team: Some("t1".into()) }],
        closed: Vec::new(),
        editing_folder: None,
    }
}

fn entry(id: &str, kind: &str, target: Option<&str>, parent: Option<&str>, name: Option<&str>, sort_order: f64) -> IdeLayoutEntry {
    IdeLayoutEntry { id: id.into(), kind: kind.into(), target_id: target.map(Into::into), parent_id: parent.map(Into::into), name: name.map(Into::into), sort_order }
}

/// #EXP-2685 (the gate): a hover on a sidebar row shows its gear with no
/// data write (the host never pushes `/shell/ide` for it) and no build (no
/// row rebuilds in the core); leaving hides it the same way. While the
/// wheel turns, gpui holds the hover (`WHEEL_HOVER_REST`, #EXP-2569).
#[test]
fn a_rows_hover_writes_no_data_and_builds_nothing() {
    if !gpu_or_skip("a_rows_hover_writes_no_data_and_builds_nothing") {
        return;
    }
    let mut cx = headless();
    cx.update(seeded);
    let handle = open(&mut cx, size(px(SIDEBAR.0), px(SIDEBAR.1)));
    let window: gpui::AnyWindowHandle = handle.into();
    let region = cx.update(|cx| handle.entity(cx).expect("the rail").read(cx).region());
    cx.update(|cx| region.update(cx, |region, cx| region.show(sample(), None, cx)));
    let view = cx.update(|cx| region.read(cx).surface());
    cx.update(|cx| view.update(cx, |view, _| view.record_bounds(true)));
    for _ in 0..3 {
        draw(window, &mut cx);
        cx.run_until_parked();
    }
    let (row, gear) = ("ide_board_owner_row.b2", "ide_board_owner_gear.b2");
    let shown = |cx: &mut HeadlessAppContext| cx.update(|cx| view.read(cx).painted_style(gear).is_some_and(|s| !s.display_none));
    assert!(!shown(&mut cx), "at rest the gear hides");
    let writes = cx.update(|cx| region.read(cx).data_writes);
    let at = cx.update(|cx| view.read(cx).painted_bounds(row)).expect("the row painted").center();
    let mut hover = |at: gpui::Point<gpui::Pixels>, cx: &mut HeadlessAppContext| {
        cx.update_window(window, |_, window, cx| {
            window.dispatch_event(gpui::PlatformInput::MouseMove(gpui::MouseMoveEvent { position: at, ..Default::default() }), cx);
        })
        .unwrap();
        for _ in 0..2 {
            draw(window, cx);
            cx.run_until_parked();
        }
    };
    hover(at, &mut cx);
    assert!(shown(&mut cx), "the hover shows the gear");
    assert_eq!(cx.update(|cx| view.read(cx).stats().built_nodes), 0, "a hover builds nothing");
    hover(gpui::point(px(SIDEBAR.0 - 2.), px(SIDEBAR.1 - 2.)), &mut cx);
    assert!(!shown(&mut cx), "leaving hides it");
    assert_eq!(cx.update(|cx| region.read(cx).data_writes), writes, "a hover writes no data");
    std::mem::forget(cx);
}

#[test]
#[ignore]
fn shell_sidebar_frames() {
    let mut cx = headless();
    cx.update(seeded);
    let handle = open(&mut cx, size(px(SIDEBAR.0), px(SIDEBAR.1)));
    let window: gpui::AnyWindowHandle = handle.into();
    for _ in 0..3 {
        draw(window, &mut cx);
        cx.run_until_parked();
    }
    if let Some(dir) = std::env::var_os("EXP_SHELL_SHOTS") {
        cx.update(|cx| {
            let rail = handle.entity(cx).expect("the rail");
            let region = rail.read(cx).region();
            region.update(cx, |region, cx| region.show(sample(), Some("b2"), cx));
        });
        for _ in 0..3 {
            draw(window, &mut cx);
            cx.run_until_parked();
        }
        let shot = cx.capture_screenshot(window).expect("the frame");
        shot.save(std::path::Path::new(&dir).join("ide-sidebar.png")).expect("the PNG");
    }
    let mut times: Vec<f64> = (0..120).map(|_| draw(window, &mut cx)).collect();
    times.sort_by(f64::total_cmp);
    eprintln!("shell sidebar: median {:.2} ms, p95 {:.2} ms", percentile(&times, 0.5), percentile(&times, 0.95));
    // `Store::open` holds its handles past gpui's exit-time leak check.
    std::mem::forget(cx);
}

/// The whole IDE window with three tabs open, for the tab placement
/// pictures: run once plain (tabs on top, the standalone IDE) and once with
/// `XDG_CURRENT_DESKTOP=Exponential` (tabs at the bottom, eDE).
/// `EXP_SKIP_ONBOARDING=1` keeps the first-run wizard away.
#[test]
#[ignore]
fn shell_tab_placement() {
    let Some(dir) = std::env::var_os("EXP_SHELL_SHOTS") else { return };
    let mut cx = headless();
    let root = crate::test_home::tempdir().unwrap();
    let data = root.path().to_path_buf();
    std::fs::write(data.join("accounts.json"), json!({"accounts": [{"id": "acc", "instanceUrl": "https://app.exponential.at", "userId": "u1", "email": "demo@exponential.at", "name": "Demo", "onboardingCompletedAt": "2026-01-01T00:00:00Z"}]}).to_string()).unwrap();
    let (_changes, rx) = flume::unbounded::<(String, Vec<String>)>();
    cx.update(|cx| {
        crate::init(cx);
        let auth = api::AuthStore::load_with_token_store(data.clone(), api::TokenStore::file_only(data.clone()));
        cx.set_global(crate::AuthContext { auth, client: Arc::new(api::AuthClient::new()), data_dir: data.clone() });
        let store = sync::Store::open(cx, None, None);
        cx.set_global(store);
        sync::Store::global(cx).clone().connect_local("acc", &data.join("sync.sqlite"), rx, cx).expect("the store");
        let c = sync::Store::global(cx).collections().clone();
        seed(&c.teams, json!([{"id": "t1", "name": "Exponential", "slug": "exponential"}]), cx);
        seed(&c.boards, json!([
            {"id": "b1", "team_id": "t1", "name": "Mobile App", "slug": "mobile-app", "prefix": "APP", "color": "#22c55e", "sort_order": 1},
            {"id": "b2", "team_id": "t1", "name": "Website", "slug": "website", "prefix": "WEB", "color": "#3b82f6", "sort_order": 2}
        ]), cx);
        seed(&c.issues, json!([
            {"id": "i1", "board_id": "b1", "number": 1, "identifier": "APP-1", "title": "Crash on launch", "status": "todo", "description": "The app closes right after the splash screen on a cold start."},
            {"id": "i2", "board_id": "b1", "number": 12, "identifier": "APP-12", "title": "Offline queue for issue edits", "status": "in_progress"},
            {"id": "i3", "board_id": "b2", "number": 4, "identifier": "WEB-4", "title": "Fix the login redirect", "status": "todo"}
        ]), cx);
    });
    let handle = cx
        .open_window(size(px(1400.), px(860.)), |window: &mut Window, cx| {
            let nav = nav_for_window(window, cx);
            let _ = &nav;
            let shell = cx.new(|cx| crate::Shell::new(0, window, cx));
            cx.new(|cx| gpui_component::Root::new(shell, window, cx))
        })
        .expect("a headless window");
    let window: gpui::AnyWindowHandle = handle.into();
    for issue in ["i2", "i3", "i1"] {
        cx.update_window(window, |_, window, cx| crate::navigation::navigate(window, cx, crate::navigation::Screen::IssueDetail { issue_id: issue.into() })).unwrap();
        for _ in 0..3 {
            draw(window, &mut cx);
            cx.run_until_parked();
        }
    }
    for _ in 0..4 {
        draw(window, &mut cx);
        cx.run_until_parked();
    }
    let name = if crate::local_desktops::available() { "ide-tabs-ede.png" } else { "ide-tabs-top.png" };
    let shot = cx.capture_screenshot(window).expect("the frame");
    shot.save(std::path::Path::new(&dir).join(name)).expect("the PNG");
    std::mem::forget(cx);
    std::mem::forget(root);
}

/// #EXP-3001: the whole IDE window on a team's design systems: the list, a
/// system's page and its editor, at the desktop capture size, no window on
/// screen:
/// `EXP_SKIP_ONBOARDING=1 EXP_SHELL_SHOTS=<dir> cargo test -p ui --lib -- --ignored shell_design_systems`.
#[test]
#[ignore]
fn shell_design_systems() {
    use crate::navigation::Screen;
    let Some(dir) = std::env::var_os("EXP_SHELL_SHOTS") else { return };
    let mut cx = headless();
    let root = crate::test_home::tempdir().unwrap();
    let data = root.path().to_path_buf();
    std::fs::write(data.join("accounts.json"), json!({"accounts": [{"id": "acc", "instanceUrl": "https://app.exponential.at", "userId": "u1", "email": "demo@exponential.at", "name": "Alex", "onboardingCompletedAt": "2026-01-01T00:00:00Z"}]}).to_string()).unwrap();
    let (_changes, rx) = flume::unbounded::<(String, Vec<String>)>();
    cx.update(|cx| {
        crate::init(cx);
        let auth = api::AuthStore::load_with_token_store(data.clone(), api::TokenStore::file_only(data.clone()));
        cx.set_global(crate::AuthContext { auth, client: Arc::new(api::AuthClient::new()), data_dir: data.clone() });
        let store = sync::Store::open(cx, None, None);
        cx.set_global(store);
        sync::Store::global(cx).clone().connect_local("acc", &data.join("sync.sqlite"), rx, cx).expect("the store");
        let c = sync::Store::global(cx).collections().clone();
        seed(&c.teams, json!([{"id": "t1", "name": "Acme", "slug": "acme"}]), cx);
        seed(&c.boards, json!([{"id": "b1", "team_id": "t1", "name": "Mobile App", "slug": "mobile-app", "prefix": "APP", "color": "#22c55e", "sort_order": 1}]), cx);
        let draft = json!({"format": 1, "density": "compact", "icons": {"set": "lucide", "style": "outline", "stroke": 1.5}, "guidance": "Totals right-aligned.",
            "theme": {"extends": "neutral", "modes": {"dark": {"color": {"primary": "#fb923c", "primaryForeground": "#1c0a00", "accent": "#431407", "ring": "#fb923c"}}}, "tokens": {"radius": {"sm": 8, "md": 12, "lg": 16}}},
            "extensions": [], "sources": [{"kind": "screenshot", "ref": "invoice-mock.png", "linked": false, "warnings": [{"path": "theme.tokens.radius.lg", "message": "Measured on a scaled picture"}]}]});
        seed(&c.design_systems, json!([
            {"id": "ds1", "team_id": "t1", "name": "Exponential", "description": "The product's own look", "draft": null, "revision": 4, "published_version": 2},
            {"id": "ds2", "team_id": "t1", "name": "Invoice", "description": "Billing screens and the invoice apps", "draft": draft, "revision": 5, "published_version": 1},
            {"id": "ds3", "team_id": "t1", "name": "Marketing site", "description": "", "draft": draft, "revision": 1, "published_version": 0}
        ]), cx);
        seed(&c.design_system_defaults, json!([{"id": "dd1", "team_id": "t1", "repository_id": null, "state": "team", "design_system_id": "ds1"}]), cx);
    });
    let handle = cx
        .open_window(size(px(1440.), px(900.)), |window: &mut Window, cx| {
            let shell = cx.new(|cx| crate::Shell::new(0, window, cx));
            cx.new(|cx| gpui_component::Root::new(shell, window, cx))
        })
        .expect("a headless window");
    let window: gpui::AnyWindowHandle = handle.into();
    for (name, screen) in [
        ("settings-design-systems", Screen::DesignSystems { team_id: "t1".into() }),
        ("settings-design-system", Screen::DesignSystem { id: "ds2".into() }),
        ("design-system-editor", Screen::DesignSystemEditor { id: "ds2".into() }),
    ] {
        cx.update_window(window, |_, window, cx| crate::navigation::navigate(window, cx, screen)).unwrap();
        // The motions' two clocks: the executor's (simulated) and the wall's.
        for _ in 0..16 {
            std::thread::sleep(std::time::Duration::from_millis(60));
            cx.advance_clock(std::time::Duration::from_millis(60));
            draw(window, &mut cx);
            cx.run_until_parked();
        }
        let shot = cx.capture_screenshot(window).expect("the frame");
        shot.save(std::path::Path::new(&dir).join(format!("{name}.png"))).expect("the PNG");
    }
    std::mem::forget(cx);
    std::mem::forget(root);
}

/// #EXP-1837: the whole IDE window with the viewer's Assistant FAB and a
/// toast: the stack rides `toastLift` above the FAB. `EXP_SKIP_ONBOARDING=1`.
#[test]
#[ignore]
fn shell_toast_above_fab() {
    let Some(dir) = std::env::var_os("EXP_SHELL_SHOTS") else { return };
    let mut cx = headless();
    let root = crate::test_home::tempdir().unwrap();
    let data = root.path().to_path_buf();
    std::fs::write(data.join("accounts.json"), json!({"accounts": [{"id": "acc", "instanceUrl": "https://app.exponential.at", "userId": "u1", "email": "demo@exponential.at", "name": "Demo", "onboardingCompletedAt": "2026-01-01T00:00:00Z"}]}).to_string()).unwrap();
    let (_changes, rx) = flume::unbounded::<(String, Vec<String>)>();
    cx.update(|cx| {
        crate::init(cx);
        let auth = api::AuthStore::load_with_token_store(data.clone(), api::TokenStore::file_only(data.clone()));
        cx.set_global(crate::AuthContext { auth, client: Arc::new(api::AuthClient::new()), data_dir: data.clone() });
        let store = sync::Store::open(cx, None, None);
        cx.set_global(store);
        sync::Store::global(cx).clone().connect_local("acc", &data.join("sync.sqlite"), rx, cx).expect("the store");
        let c = sync::Store::global(cx).collections().clone();
        seed(&c.teams, json!([{"id": "t1", "name": "Exponential", "slug": "exponential"}]), cx);
        seed(&c.boards, json!([
            {"id": "b1", "team_id": "t1", "name": "Mobile App", "slug": "mobile-app", "prefix": "APP", "color": "#22c55e", "sort_order": 1}
        ]), cx);
        seed(&c.issues, json!([
            {"id": "i1", "board_id": "b1", "number": 1, "identifier": "APP-1", "title": "Crash on launch", "status": "todo", "description": "The app closes right after the splash screen on a cold start."}
        ]), cx);
        seed(&c.agents, json!([{"id": "as1", "team_id": "t1", "name": "Assistant", "role": "assistant", "owner_id": "u1"}]), cx);
    });
    let handle = cx
        .open_window(size(px(1440.), px(900.)), |window: &mut Window, cx| {
            let nav = nav_for_window(window, cx);
            let _ = &nav;
            let shell = cx.new(|cx| crate::Shell::new(0, window, cx));
            cx.new(|cx| gpui_component::Root::new(shell, window, cx))
        })
        .expect("a headless window");
    let window: gpui::AnyWindowHandle = handle.into();
    cx.update_window(window, |_, window, cx| crate::navigation::navigate(window, cx, crate::navigation::Screen::IssueDetail { issue_id: "i1".into() })).unwrap();
    for _ in 0..4 {
        draw(window, &mut cx);
        cx.run_until_parked();
    }
    cx.update_window(window, |_, window, cx| crate::toast::success("Link copied", window, cx)).unwrap();
    // The toast's enter motion: the executor's (simulated) clock and the
    // transitions' wall clock.
    for _ in 0..12 {
        std::thread::sleep(std::time::Duration::from_millis(60));
        cx.advance_clock(std::time::Duration::from_millis(60));
        draw(window, &mut cx);
        cx.run_until_parked();
    }
    let shot = cx.capture_screenshot(window).expect("the frame");
    shot.save(std::path::Path::new(&dir).join("ide-toast-above-fab.png")).expect("the PNG");
    std::mem::forget(cx);
    std::mem::forget(root);
}

/// #EXP-1832: the sidebar folders of the seeded demo (seed-screenshots.ts:
/// board folder Product, app folder Ops tools), pictured at rest, folded,
/// mid-drag (the line = reorder, the highlighted row = drop into) and with a
/// fresh folder's name in place. The drags go through the real List drag core.
#[test]
#[ignore]
fn shell_sidebar_folders() {
    use gpui::{KeyDownEvent, Modifiers, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, PlatformInput};
    let Some(dir) = std::env::var_os("EXP_SHELL_SHOTS") else { return };
    let dir = PathBuf::from(dir);
    let mut cx = headless();
    cx.update(seeded);
    let handle = open(&mut cx, size(px(SIDEBAR.0), px(SIDEBAR.1)));
    let window: gpui::AnyWindowHandle = handle.into();
    let region = cx.update(|cx| handle.entity(cx).expect("the rail").read(cx).region());
    let surface = cx.update(|cx| region.read(cx).surface());
    cx.update(|cx| surface.update(cx, |v, _| v.record_bounds(true)));
    let settle = |cx: &mut HeadlessAppContext| {
        for _ in 0..3 {
            draw(window, cx);
            cx.run_until_parked();
        }
    };
    let shoot = |cx: &mut HeadlessAppContext, name: &str| {
        let shot = cx.capture_screenshot(window).expect("the frame");
        shot.save(dir.join(name)).expect("the PNG");
    };
    let show = |cx: &mut HeadlessAppContext, input: IdeSidebarInput| {
        cx.update(|cx| region.update(cx, |region, cx| region.show(input, None, cx)));
        settle(cx);
    };
    let bounds = |cx: &mut HeadlessAppContext, id: &str| cx.update(|cx| surface.read(cx).painted_bounds(id)).unwrap_or_else(|| panic!("{id} painted"));
    let input = |cx: &mut HeadlessAppContext, event: PlatformInput| {
        cx.update_window(window, |_, window, cx| {
            window.dispatch_event(event, cx);
        })
        .expect("the window");
        settle(cx);
    };
    let press = |cx: &mut HeadlessAppContext, at: gpui::Point<gpui::Pixels>| input(cx, PlatformInput::MouseDown(MouseDownEvent { button: MouseButton::Left, position: at, modifiers: Modifiers::default(), click_count: 1, first_mouse: false }));
    let move_to = |cx: &mut HeadlessAppContext, at: gpui::Point<gpui::Pixels>| input(cx, PlatformInput::MouseMove(MouseMoveEvent { position: at, pressed_button: Some(MouseButton::Left), modifiers: Modifiers::default() }));

    show(&mut cx, demo(Vec::new(), None));
    shoot(&mut cx, "folders-rest.png");
    show(&mut cx, demo(vec!["fa".into()], None));
    shoot(&mut cx, "folders-folded.png");

    // CRM lifted to Release checklist's top edge: a line, before it.
    show(&mut cx, demo(Vec::new(), None));
    let (from, to) = (bounds(&mut cx, "ide_app_row.x4"), bounds(&mut cx, "ide_app_row.x3"));
    // Held by its bottom edge: the lifted copy rides above the pointer.
    let grab = gpui::point(from.center().x, from.origin.y + from.size.height - px(2.));
    press(&mut cx, grab);
    move_to(&mut cx, gpui::point(grab.x, grab.y - px(6.)));
    move_to(&mut cx, gpui::point(to.center().x, to.origin.y + px(3.)));
    shoot(&mut cx, "folders-drag-line.png");
    cx.update(|cx| surface.update(cx, |v, cx| v.list_drag_cancel(cx)));
    settle(&mut cx);

    // Leave planner held over Ops desk's middle: the row lights, drop INTO.
    let (from, to) = (bounds(&mut cx, "ide_app_row.x5"), bounds(&mut cx, "ide_app_row.x6"));
    let grab = gpui::point(from.center().x, from.origin.y + from.size.height - px(2.));
    press(&mut cx, grab);
    move_to(&mut cx, gpui::point(grab.x, grab.y + px(6.)));
    move_to(&mut cx, gpui::point(to.center().x, to.origin.y + to.size.height * 0.3));
    shoot(&mut cx, "folders-drag-into.png");
    cx.update(|cx| surface.update(cx, |v, cx| v.list_drag_cancel(cx)));
    settle(&mut cx);

    // A folder's right-click menu: Rename puts its name in place, Esc keeps it.
    let folder = bounds(&mut cx, "ide_folder_row.fa");
    input(&mut cx, PlatformInput::MouseDown(MouseDownEvent { button: MouseButton::Right, position: folder.center(), modifiers: Modifiers::default(), click_count: 1, first_mouse: false }));
    input(&mut cx, PlatformInput::MouseUp(MouseUpEvent { button: MouseButton::Right, position: folder.center(), modifiers: Modifiers::default(), click_count: 1 }));
    assert!(cx.update(|cx| surface.read(cx).layers().iter().any(|l| l.owner == "ide_folder_menu.fa")), "the folder menu opened");
    let rename = bounds(&mut cx, "ide_folder_menu.fa.item.0").center();
    press(&mut cx, rename);
    input(&mut cx, PlatformInput::MouseUp(MouseUpEvent { button: MouseButton::Left, position: rename, modifiers: Modifiers::default(), click_count: 1 }));
    let name = "ide_folder_name.fa.field";
    assert_eq!(cx.update(|cx| surface.read(cx).field_text(name, cx)).as_deref(), Some("Ops tools"), "Rename edits the name in place");
    cx.update_window(window, |_, window, cx| {
        assert!(surface.update(cx, |v, cx| v.focus_field(name, window, cx)));
    })
    .expect("the window");
    settle(&mut cx);
    input(&mut cx, PlatformInput::KeyDown(KeyDownEvent { keystroke: gpui::Keystroke::parse("escape").unwrap(), is_held: false, prefer_character_input: false }));
    assert_eq!(cx.update(|cx| surface.read(cx).field_text(name, cx)), None, "Esc ends the edit");

    // That drop: both rows in a new folder, its name an Input in place.
    let mut after = demo(Vec::new(), None);
    after.teams[0].layout.extend([entry("fn", "folder", None, None, None, 4.), entry("e9", "item", Some("x6"), Some("fn"), None, 1.), entry("e10", "item", Some("x5"), Some("fn"), None, 2.)]);
    show(&mut cx, after);
    cx.update(|cx| region.update(cx, |region, cx| region.show_editing(Some("fn"), cx)));
    settle(&mut cx);
    // The region focuses it on the next frame, which a headless window never
    // requests: focus the same field by hand.
    cx.update_window(window, |_, window, cx| {
        assert!(surface.update(cx, |v, cx| v.focus_field("ide_folder_name.fn.field", window, cx)), "the name Input");
    })
    .expect("the window");
    settle(&mut cx);
    assert_eq!(cx.update(|cx| surface.read(cx).field_text("ide_folder_name.fn.field", cx)).as_deref(), Some("New folder"));
    shoot(&mut cx, "folders-rename.png");
    std::mem::forget(cx);
}

/// #EXP-2027 (sidebar-tree.json `drop`): a Chats row dragged over the
/// sidebar is an outside row of the tree's List: its own team's rows take
/// the drop the List draws (a folder's middle = into), another team's never
/// do, and an Esc'd drag leaves nothing drawn.
#[test]
fn a_chats_row_drops_only_into_its_team_list() {
    use domain::chats::{ChatLead, ChatPreview, ChatPreviewKind, ChatRow};
    use eui_core::list_reorder::ListDropPosition;
    if !gpu_or_skip("a_chats_row_drops_only_into_its_team_list") {
        return;
    }
    let mut cx = headless();
    cx.update(seeded);
    let handle = open(&mut cx, size(px(SIDEBAR.0), px(SIDEBAR.1)));
    let window: gpui::AnyWindowHandle = handle.into();
    let region = cx.update(|cx| handle.entity(cx).expect("the rail").read(cx).region());
    let surface = cx.update(|cx| region.read(cx).surface());
    cx.update(|cx| surface.update(cx, |v, _| v.record_bounds(true)));
    let mut input = demo(Vec::new(), None);
    input.teams.push(IdeTeamInput { id: "t2".into(), name: "Side project".into(), mark: "ui-team".into(), open: true, owner: true, items: vec![item("board", "b9", "Site")], layout: Vec::new() });
    cx.update(|cx| region.update(cx, |region, cx| region.show(input, None, cx)));
    for _ in 0..3 {
        draw(window, &mut cx);
        cx.run_until_parked();
    }
    let row = ChatRow { session_id: "s1".into(), team_id: "t1".into(), title: "Store screenshots".into(), device_id: None, group: domain::session_tree::ChatsListKey::Recent, lead: ChatLead::Open, preview: ChatPreview { kind: ChatPreviewKind::Agent, text: String::new() }, activity_at: String::new(), time: "9:41".into(), unread_count: 0, needs_you: false, busy: false, word: None, waiting: None, wall: None, dim: false };
    // The Chats row sits outside the sidebar, below every tree row.
    let bounds = std::rc::Rc::new(std::cell::Cell::new(gpui::Bounds::new(gpui::point(px(400.), px(2000.)), size(px(500.), px(40.)))));
    let drag = crate::chats_view::ChatRowDrag { id: "s1".into(), team_id: "t1".into(), bounds, row, team: None };
    let painted = |cx: &mut HeadlessAppContext, id: &str| cx.update(|cx| surface.read(cx).painted_bounds(id)).unwrap_or_else(|| panic!("{id} painted"));
    let drop_at = |cx: &mut HeadlessAppContext, at: gpui::Point<gpui::Pixels>| {
        cx.update(|cx| region.update(cx, |region, cx| region.chat_drag_move(&drag, at, cx)));
        let paint = cx.update(|cx| surface.read(cx).surface().list_drag_paint());
        assert_eq!(paint.len(), 1, "the tree's List shows the drag");
        assert!(paint[0].external, "an outside row: the List paints only the drop");
        paint[0].drop.as_ref().map(|d| (d.key.clone(), d.position))
    };
    let folder = painted(&mut cx, "ide_folder_row.fb");
    assert_eq!(drop_at(&mut cx, folder.center()), Some(("fb".into(), ListDropPosition::Into)), "into a folder of its team");
    let shoot = |cx: &mut HeadlessAppContext, name: &str| {
        let Some(dir) = std::env::var_os("EXP_SHELL_SHOTS") else { return };
        for _ in 0..3 {
            draw(window, cx);
            cx.run_until_parked();
        }
        cx.capture_screenshot(window).expect("the frame").save(PathBuf::from(dir).join(name)).expect("the PNG");
    };
    shoot(&mut cx, "chats-drag-into.png");
    let beside = painted(&mut cx, "ide_board_owner_row.b1");
    assert_eq!(drop_at(&mut cx, gpui::point(beside.center().x, beside.origin.y + beside.size.height - px(2.))), Some(("b1".into(), ListDropPosition::After)), "beside a row of its team");
    shoot(&mut cx, "chats-drag-line.png");
    let other = painted(&mut cx, "ide_board_owner_row.b9");
    assert_eq!(drop_at(&mut cx, other.center()), None, "another team's row never takes it");
    // Esc on the Chats page: the drag's sidebar drops it.
    cx.update(crate::shell_regions::cancel_chat_drag);
    assert!(cx.update(|cx| surface.read(cx).surface().list_drag_paint()).is_empty(), "a cancelled drag draws nothing");
    std::mem::forget(cx);
}

/// #EXP-2325: a team row's hover `…` opens its menu with a real pointer
/// (over the row, down + up on the button) and the menu STAYS open: on the
/// frames after, and while the pointer travels into it to pick Settings.
#[test]
fn the_team_more_menu_stays_open_after_its_click() {
    use gpui::{Modifiers, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, PlatformInput};
    if !gpu_or_skip("the_team_more_menu_stays_open_after_its_click") {
        return;
    }
    let mut cx = headless();
    cx.update(seeded);
    let handle = open(&mut cx, size(px(SIDEBAR.0), px(SIDEBAR.1)));
    let window: gpui::AnyWindowHandle = handle.into();
    let region = cx.update(|cx| handle.entity(cx).expect("the rail").read(cx).region());
    let surface = cx.update(|cx| region.read(cx).surface());
    cx.update(|cx| surface.update(cx, |v, _| v.record_bounds(true)));
    let settle = |cx: &mut HeadlessAppContext| {
        for _ in 0..3 {
            draw(window, cx);
            cx.run_until_parked();
        }
    };
    cx.update(|cx| region.update(cx, |region, cx| region.show(demo(Vec::new(), None), None, cx)));
    settle(&mut cx);
    let input = |cx: &mut HeadlessAppContext, event: PlatformInput| {
        cx.update_window(window, |_, window, cx| {
            window.dispatch_event(event, cx);
        })
        .expect("the window");
        settle(cx);
    };
    let find = |cx: &mut HeadlessAppContext, prefix: &str| cx.update(|cx| surface.read(cx).placed_nodes().iter().find(|n| n.id.starts_with(prefix) && n.id.ends_with("t1")).map(|n| n.id.clone()));
    let bounds = |cx: &mut HeadlessAppContext, id: &str| cx.update(|cx| surface.read(cx).painted_bounds(id)).unwrap_or_else(|| panic!("{id} painted"));
    let open_menu = |cx: &mut HeadlessAppContext| cx.update(|cx| surface.read(cx).layers().iter().any(|l| l.owner.starts_with("ide_team_more")));
    let row = find(&mut cx, "ide_team_row").expect("the team row");
    let at = bounds(&mut cx, &row).center();
    input(&mut cx, PlatformInput::MouseMove(MouseMoveEvent { position: at, pressed_button: None, modifiers: Modifiers::default() }));
    let button = find(&mut cx, "ide_team_more_button").expect("the hover `…`");
    let at = bounds(&mut cx, &button).center();
    input(&mut cx, PlatformInput::MouseMove(MouseMoveEvent { position: at, pressed_button: None, modifiers: Modifiers::default() }));
    input(&mut cx, PlatformInput::MouseDown(MouseDownEvent { button: MouseButton::Left, position: at, modifiers: Modifiers::default(), click_count: 1, first_mouse: false }));
    input(&mut cx, PlatformInput::MouseUp(MouseUpEvent { button: MouseButton::Left, position: at, modifiers: Modifiers::default(), click_count: 1 }));
    assert!(open_menu(&mut cx), "the click opens the team menu");
    settle(&mut cx);
    assert!(open_menu(&mut cx), "the menu stays open after its click");
    // The pointer leaves the row for the menu: the menu stays.
    let owner = cx.update(|cx| surface.read(cx).layers().iter().find(|l| l.owner.starts_with("ide_team_more")).map(|l| l.owner.clone())).unwrap();
    let settings = bounds(&mut cx, &format!("{owner}.item.3")).center();
    input(&mut cx, PlatformInput::MouseMove(MouseMoveEvent { position: settings, pressed_button: None, modifiers: Modifiers::default() }));
    assert!(open_menu(&mut cx), "the menu stays open while the pointer moves into it");
    if let Some(dir) = std::env::var_os("EXP_SHELL_SHOTS") {
        // Past the menu's enter animation.
        for _ in 0..8 {
            std::thread::sleep(std::time::Duration::from_millis(60));
            cx.advance_clock(std::time::Duration::from_millis(60));
            settle(&mut cx);
        }
        cx.capture_screenshot(window).expect("the frame").save(PathBuf::from(dir).join("desktop-sidebar-team-more-open.png")).expect("the PNG");
    }
    // Settings is the team's settings: the pick reaches the region.
    input(&mut cx, PlatformInput::MouseDown(MouseDownEvent { button: MouseButton::Left, position: settings, modifiers: Modifiers::default(), click_count: 1, first_mouse: false }));
    input(&mut cx, PlatformInput::MouseUp(MouseUpEvent { button: MouseButton::Left, position: settings, modifiers: Modifiers::default(), click_count: 1 }));
    assert!(!open_menu(&mut cx), "a pick closes the menu");
    std::mem::forget(cx);
}

/// #EXP-2207: a right-click on a repository row (top-level and inside a
/// folder) opens its menu AT the pointer, as a board row's does.
#[test]
fn a_repository_row_menu_opens_at_the_pointer() {
    use gpui::{Modifiers, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, PlatformInput};
    if !gpu_or_skip("a_repository_row_menu_opens_at_the_pointer") {
        return;
    }
    let mut cx = headless();
    cx.update(seeded);
    let handle = open(&mut cx, size(px(SIDEBAR.0), px(SIDEBAR.1)));
    let window: gpui::AnyWindowHandle = handle.into();
    let region = cx.update(|cx| handle.entity(cx).expect("the rail").read(cx).region());
    let surface = cx.update(|cx| region.read(cx).surface());
    cx.update(|cx| surface.update(cx, |v, _| v.record_bounds(true)));
    let settle = |cx: &mut HeadlessAppContext| {
        for _ in 0..3 {
            draw(window, cx);
            cx.run_until_parked();
        }
    };
    let repo = |id: &str, name: &str| IdeItemInput { icon: domain::sidebar_tree::SIDEBAR_REPOSITORY_GLYPH.into(), ..item("repository", id, name) };
    let mut input = demo(Vec::new(), None);
    input.teams[0].items.extend([repo("r1", "engine"), repo("r4", "infra")]);
    input.teams[0].layout.extend([entry("fo", "folder", None, None, Some("Ops"), 4.), entry("e9", "item", Some("r4"), Some("fo"), None, 1.)]);
    cx.update(|cx| region.update(cx, |region, cx| region.show(input, None, cx)));
    settle(&mut cx);
    let input = |cx: &mut HeadlessAppContext, event: PlatformInput| {
        cx.update_window(window, |_, window, cx| {
            window.dispatch_event(event, cx);
        })
        .expect("the window");
        settle(cx);
    };
    for row in ["ide_board_owner_row.b1", "ide_repository_row.r1", "ide_repository_child_row.r4"] {
        let bounds = cx.update(|cx| surface.read(cx).painted_bounds(row)).unwrap_or_else(|| panic!("{row} painted"));
        let at = gpui::point(bounds.origin.x + bounds.size.width / 3., bounds.center().y);
        input(&mut cx, PlatformInput::MouseMove(MouseMoveEvent { position: at, pressed_button: None, modifiers: Modifiers::default() }));
        input(&mut cx, PlatformInput::MouseDown(MouseDownEvent { button: MouseButton::Right, position: at, modifiers: Modifiers::default(), click_count: 1, first_mouse: false }));
        input(&mut cx, PlatformInput::MouseUp(MouseUpEvent { button: MouseButton::Right, position: at, modifiers: Modifiers::default(), click_count: 1 }));
        // Where the core puts the menu (the painter eases it the last few
        // px into place): its top-left at the pointer, past the 4 px gap,
        // or (no room below) its bottom-left; shifted left only to stay in.
        let (side, menu) = cx.update(|cx| {
            let view = surface.read(cx);
            let layer = view.layers().iter().find(|l| l.kind == "Menu").unwrap_or_else(|| panic!("{row}: a right-click opens its menu"));
            let f = view.frame(layer.root).expect("the menu's frame");
            let o = view.origin();
            (layer.placement.map(|p| p.side), gpui::Bounds::new(gpui::point(o.x + px(f.x), o.y + px(f.y)), size(px(f.w), px(f.h))))
        });
        eprintln!("{row}: pointer {at:?}, menu {menu:?} ({side:?})");
        let edge = match side {
            Some(eui_core::overlay::OverlaySide::Top) => menu.bottom() + px(4.),
            _ => menu.top() - px(4.),
        };
        assert!(f32::from(edge - at.y).abs() <= 1., "{row}: the menu opens at the pointer {at:?}, not at {menu:?} ({side:?})");
        assert!(menu.left() <= at.x && at.x < menu.right(), "{row}: the menu spans the pointer {at:?}: {menu:?}");
        input(&mut cx, PlatformInput::KeyDown(gpui::KeyDownEvent { keystroke: gpui::Keystroke::parse("escape").unwrap(), is_held: false, prefer_character_input: false }));
        assert!(cx.update(|cx| surface.read(cx).layers().iter().all(|l| l.kind != "Menu")), "{row}: Esc closes the menu");
    }
    std::mem::forget(cx);
}

/// The seeded demo's rows (seed-screenshots.ts) as ONE team list.
fn demo(closed: Vec<String>, editing: Option<&str>) -> IdeSidebarInput {
    IdeSidebarInput {
        screen: "board:b1".into(),
        chats: IdeCount { count: 0, tone: IdeTone::Muted },
        teams: vec![IdeTeamInput {
            id: "t1".into(),
            name: "Acme".into(),
            mark: "ui-team".into(),
            open: true,
            owner: true,
            items: vec![item("board", "b1", "Mobile App"), item("board", "b2", "Launch Marketing"), item("board", "b3", "Product Feedback"), item("agent", "a1", "Triage"), item("app", "x1", "Working hours"), item("app", "x2", "Team dashboard"), item("app", "x3", "Release checklist"), item("app", "x4", "CRM"), item("app", "x5", "Leave planner"), item("app", "x6", "Ops desk")],
            layout: vec![entry("e1", "item", Some("b1"), None, None, 1.), entry("fb", "folder", None, None, Some("Product"), 2.), entry("e2", "item", Some("b2"), Some("fb"), None, 1.), entry("e3", "item", Some("b3"), Some("fb"), None, 2.), entry("fa", "folder", None, None, Some("Ops tools"), 3.), entry("e4", "item", Some("x2"), Some("fa"), None, 1.), entry("e5", "item", Some("x1"), Some("fa"), None, 2.)],
        }],
        closed,
        editing_folder: editing.map(Into::into),
        ..Default::default()
    }
}

/// #EXP-2027: the whole IDE window over a seeded two-team account, each new
/// screen pictured: Home with the sidebar tree, the team menu (its New
/// submenu open), a device's page and settings page, the team's settings,
/// the personal settings and New board. `EXP_SKIP_ONBOARDING=1`.
#[test]
#[ignore]
fn shell_sidebar_tree_pages() {
    use crate::navigation::{NewItemKind, Screen};
    let Some(dir) = std::env::var_os("EXP_SHELL_SHOTS") else { return };
    let dir = PathBuf::from(dir);
    let mut cx = headless();
    let root = crate::test_home::tempdir().unwrap();
    let data = root.path().to_path_buf();
    std::fs::write(data.join("accounts.json"), json!({"accounts": [{"id": "acc", "instanceUrl": "https://app.exponential.at", "userId": "u1", "email": "demo@exponential.at", "name": "Alex Carter", "onboardingCompletedAt": "2026-01-01T00:00:00Z"}]}).to_string()).unwrap();
    let (_changes, rx) = flume::unbounded::<(String, Vec<String>)>();
    let now = chrono::Utc::now().to_rfc3339();
    cx.update(|cx| {
        crate::init(cx);
        let auth = api::AuthStore::load_with_token_store(data.clone(), api::TokenStore::file_only(data.clone()));
        cx.set_global(crate::AuthContext { auth, client: Arc::new(api::AuthClient::new()), data_dir: data.clone() });
        let store = sync::Store::open(cx, None, None);
        cx.set_global(store);
        sync::Store::global(cx).clone().connect_local("acc", &data.join("sync.sqlite"), rx, cx).expect("the store");
        let c = sync::Store::global(cx).collections().clone();
        seed(&c.teams, json!([{"id": "t1", "name": "Acme", "slug": "acme"}, {"id": "t2", "name": "Side project", "slug": "side"}]), cx);
        seed(&c.team_members, json!([{"id": "m1", "team_id": "t1", "user_id": "u1", "role": "owner"}, {"id": "m2", "team_id": "t2", "user_id": "u1", "role": "owner"}]), cx);
        seed(&c.boards, json!([
            {"id": "b1", "team_id": "t1", "name": "Mobile App", "slug": "mobile-app", "prefix": "APP", "color": "#8b5cf6", "icon": "code", "sort_order": 1},
            {"id": "b2", "team_id": "t1", "name": "Launch Marketing", "slug": "launch", "prefix": "MKT", "color": "#f59e0b", "sort_order": 2},
            {"id": "b3", "team_id": "t1", "name": "Product Feedback", "slug": "feedback", "prefix": "FB", "color": "#22c55e", "icon": "megaphone", "sort_order": 3},
            {"id": "b9", "team_id": "t2", "name": "Site", "slug": "site", "prefix": "SITE", "color": "#3b82f6", "sort_order": 1}
        ]), cx);
        seed(&c.agents, json!([
            {"id": "as1", "team_id": "t1", "name": "Assistant", "role": "assistant", "owner_id": "u1"},
            {"id": "a1", "team_id": "t1", "name": "Triage", "role": "agent", "icon": "bug", "color": "#a855f7", "sort_order": 1},
            {"id": "a2", "team_id": "t1", "name": "Release", "role": "agent", "icon": "package", "color": "#22c55e", "sort_order": 2}
        ]), cx);
        seed(&c.devices, json!([
            {"id": "d1", "user_id": "u1", "device_id": "dev-1", "label": "Alex's MacBook Pro", "kind": "desktop", "platform": "macos", "version": "0.14.171", "last_seen_at": now, "shared_team_ids": "{}"},
            {"id": "d2", "user_id": "u1", "device_id": "dev-2", "label": "Mint workstation", "kind": "desktop", "platform": "linux", "version": "0.14.171", "last_seen_at": now, "shared_team_ids": "{}"},
            {"id": "d3", "user_id": "u2", "device_id": "dev-3", "label": "Acme build server", "kind": "server", "platform": "linux", "version": "0.14.170", "last_seen_at": "2026-11-01T00:00:00Z", "shared_team_ids": "{t1}"}
        ]), cx);
        seed(&c.sessions, json!([
            {"id": "s1", "team_id": "t1", "root_id": "s1", "user_id": "u1", "status": "running", "shared": true, "title": "Store screenshots", "device_id": "dev-1", "created_at": now, "updated_at": now},
            {"id": "s2", "team_id": "t2", "root_id": "s2", "user_id": "u1", "status": "running", "shared": true, "title": "Landing page copy", "created_at": now, "updated_at": now}
        ]), cx);
        seed(&c.sidebar_layout, json!([
            {"id": "f1", "user_id": "u1", "team_id": "t1", "section": "team", "kind": "folder", "name": "Mobile", "sort_order": 1},
            {"id": "e1", "user_id": "u1", "team_id": "t1", "section": "team", "kind": "item", "target_id": "b1", "parent_id": "f1", "sort_order": 1},
            {"id": "e2", "user_id": "u1", "team_id": "t1", "section": "team", "kind": "item", "target_id": "a2", "parent_id": "f1", "sort_order": 2}
        ]), cx);
    });
    let handle = cx
        .open_window(size(px(1440.), px(900.)), |window: &mut Window, cx| {
            let shell = cx.new(|cx| crate::Shell::new(0, window, cx));
            cx.new(|cx| gpui_component::Root::new(shell, window, cx))
        })
        .expect("a headless window");
    let window: gpui::AnyWindowHandle = handle.into();
    // The left column slides between the rail and the settings nav on the
    // wall clock: let every transition finish.
    let settle = |cx: &mut HeadlessAppContext| {
        for _ in 0..14 {
            std::thread::sleep(std::time::Duration::from_millis(50));
            cx.advance_clock(std::time::Duration::from_millis(50));
            draw(window, cx);
            cx.run_until_parked();
        }
    };
    let shoot = |cx: &mut HeadlessAppContext, name: &str| {
        let shot = cx.capture_screenshot(window).expect("the frame");
        shot.save(dir.join(name)).expect("the PNG");
    };
    let go = |cx: &mut HeadlessAppContext, screen: Screen| {
        cx.update_window(window, |_, window, cx| crate::navigation::navigate(window, cx, screen)).unwrap();
    };
    go(&mut cx, Screen::Home);
    settle(&mut cx);
    shoot(&mut cx, "desktop-sidebar-tree.png");
    // The `sidebar-team-menu` drive (`EXP_DEV_TEAM_MENU`): the first team's
    // `…` opens its menu on the next derive.
    go(&mut cx, Screen::Chats);
    settle(&mut cx);
    shoot(&mut cx, "desktop-chats.png");
    std::env::set_var("EXP_DEV_TEAM_MENU", "1");
    go(&mut cx, Screen::Drafts);
    settle(&mut cx);
    go(&mut cx, Screen::Home);
    settle(&mut cx);
    shoot(&mut cx, "desktop-sidebar-team-menu.png");
    std::env::remove_var("EXP_DEV_TEAM_MENU");
    cx.update_window(window, |_, window, cx| {
        window.dispatch_event(gpui::PlatformInput::KeyDown(gpui::KeyDownEvent { keystroke: gpui::Keystroke::parse("escape").unwrap(), is_held: false, prefer_character_input: false }), cx);
    })
    .unwrap();
    settle(&mut cx);
    // #EXP-2124: the row menus (`EXP_DEV_SIDEBAR_MENU`) and the tab strip's
    // new-tab menu (`EXP_DEV_NEW_TAB_MENU`), each drive on the next derive.
    let escape = |cx: &mut HeadlessAppContext| {
        cx.update_window(window, |_, window, cx| {
            window.dispatch_event(gpui::PlatformInput::KeyDown(gpui::KeyDownEvent { keystroke: gpui::Keystroke::parse("escape").unwrap(), is_held: false, prefer_character_input: false }), cx);
        })
        .unwrap();
    };
    for (kind, name) in [("team", "desktop-sidebar-team-menu-right-click.png"), ("device", "desktop-sidebar-device-menu.png"), ("board", "desktop-sidebar-board-menu.png")] {
        std::env::set_var("EXP_DEV_SIDEBAR_MENU", kind);
        go(&mut cx, Screen::Drafts);
        settle(&mut cx);
        go(&mut cx, Screen::Home);
        settle(&mut cx);
        shoot(&mut cx, name);
        std::env::remove_var("EXP_DEV_SIDEBAR_MENU");
        escape(&mut cx);
        settle(&mut cx);
    }
    std::env::set_var("EXP_DEV_NEW_TAB_MENU", "1");
    go(&mut cx, Screen::Chats);
    settle(&mut cx);
    shoot(&mut cx, "desktop-new-tab-menu.png");
    std::env::remove_var("EXP_DEV_NEW_TAB_MENU");
    escape(&mut cx);
    settle(&mut cx);
    go(&mut cx, Screen::Device { device_id: "d1".into() });
    settle(&mut cx);
    shoot(&mut cx, "desktop-device.png");
    go(&mut cx, Screen::DeviceSettings { device_id: "d1".into() });
    settle(&mut cx);
    shoot(&mut cx, "desktop-device-settings.png");
    cx.update_window(window, |_, window, cx| crate::navigation::open_settings(window, cx, Some("t1".into()))).unwrap();
    settle(&mut cx);
    shoot(&mut cx, "desktop-team-settings.png");
    cx.update_window(window, |_, window, cx| crate::navigation::open_settings(window, cx, None)).unwrap();
    settle(&mut cx);
    shoot(&mut cx, "desktop-personal-settings.png");
    go(&mut cx, Screen::NewItem { team_id: "t1".into(), kind: NewItemKind::Board });
    settle(&mut cx);
    shoot(&mut cx, "desktop-new-board.png");
    go(&mut cx, Screen::NewItem { team_id: "t1".into(), kind: NewItemKind::App });
    settle(&mut cx);
    shoot(&mut cx, "desktop-new-app.png");
    std::mem::forget(cx);
    std::mem::forget(root);
}


/// #EXP-2171 (sidebar-tree.json `repositoryRow`, sidebar-menus.json
/// `kinds.repository`, repo-page.json NEW › REPOSITORY): the whole IDE
/// window over a seeded team with three repositories: the sidebar's
/// repository rows (a failing and a passing checks chip, a GitHub mark),
/// one in a folder; a repository row's menu; New › Repository; the
/// repository's page (its Settings tab with Remove). `EXP_SHELL_SHOTS=<dir>`.
#[test]
#[ignore]
fn shell_sidebar_repositories() {
    use crate::navigation::{NewItemKind, Screen};
    let Some(dir) = std::env::var_os("EXP_SHELL_SHOTS") else { return };
    let dir = PathBuf::from(dir);
    let mut cx = headless();
    let root = crate::test_home::tempdir().unwrap();
    let data = root.path().to_path_buf();
    std::fs::write(data.join("accounts.json"), json!({"accounts": [{"id": "acc", "instanceUrl": "http://127.0.0.1:9", "userId": "u1", "email": "demo@exponential.at", "name": "Alex Carter", "onboardingCompletedAt": "2026-01-01T00:00:00Z"}]}).to_string()).unwrap();
    let (_changes, rx) = flume::unbounded::<(String, Vec<String>)>();
    let now = chrono::Utc::now().to_rfc3339();
    cx.update(|cx| {
        crate::init(cx);
        cx.set_global(crate::onboarding::BenchSkipsToolsStep);
        let auth = api::AuthStore::load_with_token_store(data.clone(), api::TokenStore::file_only(data.clone()));
        cx.set_global(crate::AuthContext { auth, client: Arc::new(api::AuthClient::new()), data_dir: data.clone() });
        let store = sync::Store::open(cx, None, None);
        cx.set_global(store);
        sync::Store::global(cx).clone().connect_local("acc", &data.join("sync.sqlite"), rx, cx).expect("the store");
        let c = sync::Store::global(cx).collections().clone();
        seed(&c.teams, json!([{"id": "t1", "name": "Acme", "slug": "acme"}]), cx);
        seed(&c.team_members, json!([{"id": "m1", "team_id": "t1", "user_id": "u1", "role": "owner"}]), cx);
        seed(&c.boards, json!([
            {"id": "b1", "team_id": "t1", "name": "Mobile App", "slug": "mobile-app", "prefix": "APP", "color": "#8b5cf6", "icon": "code", "sort_order": 1, "repository_id": "r1"},
            {"id": "b2", "team_id": "t1", "name": "Launch Marketing", "slug": "launch", "prefix": "MKT", "color": "#f59e0b", "sort_order": 2}
        ]), cx);
        seed(&c.repositories, json!([
            {"id": "r1", "team_id": "t1", "provider": "ecode", "full_name": "acme/engine", "slug": "engine", "default_branch": "main", "sort_order": 0},
            {"id": "r2", "team_id": "t1", "provider": "github", "full_name": "acme-inc/site", "slug": "site", "default_branch": "main", "sort_order": 0},
            {"id": "r3", "team_id": "t1", "provider": "github", "full_name": "acme-inc/docs", "slug": "docs", "default_branch": "main", "sort_order": 0},
            {"id": "r4", "team_id": "t1", "provider": "ecode", "full_name": "acme/infra", "slug": "infra", "default_branch": "main", "sort_order": 1}
        ]), cx);
        seed(&c.pull_requests, json!([
            {"id": "p1", "team_id": "t1", "repository_id": "r1", "number": 12, "title": "Cache the shape offsets", "head": "exp/a", "base": "main", "state": "open", "checks_state": "failure", "url": "https://app.exponential.at/t/acme/repos/engine/pulls/12"},
            {"id": "p2", "team_id": "t1", "repository_id": "r2", "number": 40, "title": "Pricing page", "head": "exp/b", "base": "main", "state": "open", "checks_state": "success", "url": "https://github.com/acme-inc/site/pull/40"}
        ]), cx);
        seed(&c.agents, json!([
            {"id": "as1", "team_id": "t1", "name": "Assistant", "role": "assistant", "owner_id": "u1"},
            {"id": "a1", "team_id": "t1", "name": "Triage", "role": "agent", "icon": "bug", "color": "#a855f7", "sort_order": 1}
        ]), cx);
        seed(&c.devices, json!([
            {"id": "d1", "user_id": "u1", "device_id": "dev-1", "label": "Alex's MacBook Pro", "kind": "desktop", "platform": "macos", "version": "0.14.171", "last_seen_at": now, "shared_team_ids": "{}"}
        ]), cx);
        seed(&c.sidebar_layout, json!([
            {"id": "f1", "user_id": "u1", "team_id": "t1", "section": "team", "kind": "folder", "name": "Ops", "sort_order": 1},
            {"id": "e1", "user_id": "u1", "team_id": "t1", "section": "team", "kind": "item", "target_id": "r4", "parent_id": "f1", "sort_order": 1}
        ]), cx);
    });
    let handle = cx
        .open_window(size(px(1440.), px(900.)), |window: &mut Window, cx| {
            let shell = cx.new(|cx| crate::Shell::new(0, window, cx));
            cx.new(|cx| gpui_component::Root::new(shell, window, cx))
        })
        .expect("a headless window");
    let window: gpui::AnyWindowHandle = handle.into();
    let settle = |cx: &mut HeadlessAppContext| {
        for _ in 0..14 {
            std::thread::sleep(std::time::Duration::from_millis(50));
            cx.advance_clock(std::time::Duration::from_millis(50));
            draw(window, cx);
            cx.run_until_parked();
        }
    };
    let shoot = |cx: &mut HeadlessAppContext, name: &str| {
        let shot = cx.capture_screenshot(window).expect("the frame");
        shot.save(dir.join(name)).expect("the PNG");
    };
    let go = |cx: &mut HeadlessAppContext, screen: Screen| {
        cx.update_window(window, |_, window, cx| crate::navigation::navigate(window, cx, screen)).unwrap();
    };
    let escape = |cx: &mut HeadlessAppContext| {
        cx.update_window(window, |_, window, cx| {
            window.dispatch_event(gpui::PlatformInput::KeyDown(gpui::KeyDownEvent { keystroke: gpui::Keystroke::parse("escape").unwrap(), is_held: false, prefer_character_input: false }), cx);
        })
        .unwrap();
    };
    go(&mut cx, Screen::Home);
    settle(&mut cx);
    shoot(&mut cx, "desktop-sidebar-repositories.png");
    // #EXP-2207: armed on Home's rows (Drafts adds a nav row above them that
    // Home drops), so the right-click and the picture see one layout.
    go(&mut cx, Screen::Drafts);
    settle(&mut cx);
    std::env::set_var("EXP_DEV_SIDEBAR_MENU", "repository");
    go(&mut cx, Screen::Home);
    settle(&mut cx);
    shoot(&mut cx, "desktop-sidebar-repository-menu.png");
    // The menu opened at a point inside the row it belongs to, as drawn.
    let surface = cx.update(|cx| crate::shell_regions::sidebar_surface(window.window_id(), cx)).expect("the sidebar");
    let (owner, at, row) = cx.update(|cx| {
        let view = surface.read(cx);
        let layer = view.layers().iter().find(|l| l.kind == "Menu").expect("the repository menu open");
        let row = layer.owner.replacen("_menu.", "_row.", 1);
        (layer.owner.clone(), layer.anchor_frame.expect("its point"), view.index_of(&row).and_then(|i| view.frame(i)).expect("its row"))
    });
    assert!(row.y <= at.y && at.y < row.y + row.h && row.x <= at.x && at.x < row.x + row.w, "{owner} opened at {at:?}, outside its row {row:?}");
    std::env::remove_var("EXP_DEV_SIDEBAR_MENU");
    escape(&mut cx);
    settle(&mut cx);
    std::env::set_var("EXP_DEV_TEAM_MENU", "1");
    go(&mut cx, Screen::Drafts);
    settle(&mut cx);
    go(&mut cx, Screen::Home);
    settle(&mut cx);
    shoot(&mut cx, "desktop-sidebar-team-menu-new.png");
    std::env::remove_var("EXP_DEV_TEAM_MENU");
    escape(&mut cx);
    settle(&mut cx);
    go(&mut cx, Screen::NewItem { team_id: "t1".into(), kind: NewItemKind::Repository });
    settle(&mut cx);
    shoot(&mut cx, "desktop-new-repository.png");
    // The repository's own work tab, on its Settings tab (Remove last).
    cx.update(|cx| crate::settings::repo_page::request_tab("r1", "settings", cx));
    go(&mut cx, Screen::Repository { repository_id: "r1".into() });
    settle(&mut cx);
    shoot(&mut cx, "desktop-repository-settings.png");
    std::mem::forget(cx);
    std::mem::forget(root);
}

/// #EXP-2161 (member-space.json UI ×4): the whole IDE window over a seeded
/// account: Device settings › Sharing of the member's own server with
/// `copy.optIn` under each shared team and `copy.members`; the opt-in
/// confirm; a team owner's off switch on a teammate's server; the pick
/// confirm; Needs you's space approval row (`EXP_DEV_INSTALL_TRUST=install-space`).
/// The instance URL is a closed local port: nothing reaches a server.
#[test]
#[ignore]
fn shell_member_spaces() {
    use crate::navigation::Screen;
    let Some(dir) = std::env::var_os("EXP_SHELL_SHOTS") else { return };
    std::env::set_var("EXP_SKIP_ONBOARDING", "1");
    let dir = PathBuf::from(dir);
    let mut cx = headless();
    let root = crate::test_home::tempdir().unwrap();
    let data = root.path().to_path_buf();
    std::fs::write(data.join("accounts.json"), json!({"accounts": [{"id": "acc", "instanceUrl": "http://127.0.0.1:9", "userId": "u1", "email": "demo@exponential.at", "name": "Alex Carter", "onboardingCompletedAt": "2026-01-01T00:00:00Z"}]}).to_string()).unwrap();
    let (_changes, rx) = flume::unbounded::<(String, Vec<String>)>();
    let now = chrono::Utc::now().to_rfc3339();
    let doctor = json!({"checkedAt": now, "items": [{"key": "member_space", "group": "storage", "state": "ok", "detail": "Ready"}]});
    crate::member_spaces::SHOT_MEMBERS.with(|members| {
        *members.borrow_mut() = vec![
            api::member_spaces::SpaceMember { space_id: "sp1".into(), user_id: "u2".into(), name: "Mira Jensen".into(), team_id: Some("t1".into()) },
            api::member_spaces::SpaceMember { space_id: "sp2".into(), user_id: "u3".into(), name: "Sam Okafor".into(), team_id: Some("t1".into()) },
        ]
    });
    cx.update(|cx| {
        crate::init(cx);
        let auth = api::AuthStore::load_with_token_store(data.clone(), api::TokenStore::file_only(data.clone()));
        cx.set_global(crate::AuthContext { auth, client: Arc::new(api::AuthClient::new()), data_dir: data.clone() });
        let store = sync::Store::open(cx, None, None);
        cx.set_global(store);
        sync::Store::global(cx).clone().connect_local("acc", &data.join("sync.sqlite"), rx, cx).expect("the store");
        let c = sync::Store::global(cx).collections().clone();
        seed(&c.teams, json!([{"id": "t1", "name": "Acme", "slug": "acme"}, {"id": "t2", "name": "Side project", "slug": "side"}]), cx);
        seed(&c.team_members, json!([{"id": "m1", "team_id": "t1", "user_id": "u1", "role": "owner"}, {"id": "m2", "team_id": "t2", "user_id": "u1", "role": "member"}]), cx);
        seed(&c.users, json!([{"id": "u1", "name": "Alex Carter"}, {"id": "u2", "name": "Mira Jensen"}, {"id": "u3", "name": "Sam Okafor"}]), cx);
        seed(&c.agents, json!([{"id": "as1", "team_id": "t1", "name": "Assistant", "role": "assistant", "owner_id": "u1"}]), cx);
        seed(&c.devices, json!([
            {"id": "d1", "user_id": "u1", "device_id": "dev-1", "label": "Alex's MacBook Pro", "kind": "desktop", "platform": "macos", "version": "0.14.171", "last_seen_at": now, "shared_team_ids": "{}"},
            {"id": "d4", "user_id": "u1", "device_id": "dev-4", "label": "homelab", "kind": "server", "platform": "linux", "version": "0.14.171", "last_seen_at": now, "shared_team_ids": "{t1,t2}", "assistant_team_ids": "{t1}", "doctor": doctor},
            {"id": "d5", "user_id": "u2", "device_id": "dev-5", "label": "unraid", "kind": "server", "platform": "linux", "version": "0.14.171", "last_seen_at": now, "shared_team_ids": "{t1}", "assistant_team_ids": "{t1}"},
            {"id": "d6", "user_id": "u1", "device_id": "space-1", "label": "unraid", "kind": "server", "last_seen_at": now, "space_host_id": "d5", "space_team_id": "t1"}
        ]), cx);
    });
    let handle = cx
        .open_window(size(px(1440.), px(900.)), |window: &mut Window, cx| {
            let shell = cx.new(|cx| crate::Shell::new(0, window, cx));
            cx.new(|cx| gpui_component::Root::new(shell, window, cx))
        })
        .expect("a headless window");
    let window: gpui::AnyWindowHandle = handle.into();
    let settle = |cx: &mut HeadlessAppContext| {
        for _ in 0..14 {
            std::thread::sleep(std::time::Duration::from_millis(50));
            cx.advance_clock(std::time::Duration::from_millis(50));
            draw(window, cx);
            cx.run_until_parked();
        }
    };
    let shoot = |cx: &mut HeadlessAppContext, name: &str| {
        let shot = cx.capture_screenshot(window).expect("the frame");
        shot.save(dir.join(name)).expect("the PNG");
    };
    let go = |cx: &mut HeadlessAppContext, screen: Screen| {
        cx.update_window(window, |_, window, cx| crate::navigation::navigate(window, cx, screen)).unwrap();
    };
    let escape = |cx: &mut HeadlessAppContext| {
        cx.update_window(window, |_, window, cx| {
            window.dispatch_event(gpui::PlatformInput::KeyDown(gpui::KeyDownEvent { keystroke: gpui::Keystroke::parse("escape").unwrap(), is_held: false, prefer_character_input: false }), cx);
        })
        .unwrap();
    };
    go(&mut cx, Screen::DeviceSettings { device_id: "d4".into() });
    settle(&mut cx);
    shoot(&mut cx, "desktop-device-sharing.png");
    cx.update_window(window, |_, window, cx| crate::member_spaces::confirm_opt_in(|_| {}, window, cx)).unwrap();
    settle(&mut cx);
    shoot(&mut cx, "desktop-opt-in-confirm.png");
    escape(&mut cx);
    settle(&mut cx);
    go(&mut cx, Screen::Device { device_id: "d5".into() });
    settle(&mut cx);
    shoot(&mut cx, "desktop-team-owner-switch.png");
    cx.update_window(window, |_, window, cx| {
        crate::native_dialog::open_alert(window, cx, crate::member_spaces::pick_alert("unraid", "Mira Jensen", |_| {}))
    })
    .unwrap();
    settle(&mut cx);
    shoot(&mut cx, "desktop-pick-confirm.png");
    escape(&mut cx);
    settle(&mut cx);
    std::env::set_var("EXP_DEV_INSTALL_TRUST", "install-space");
    go(&mut cx, Screen::NeedsYou);
    settle(&mut cx);
    shoot(&mut cx, "desktop-needs-you-space.png");
    std::env::remove_var("EXP_DEV_INSTALL_TRUST");
    std::mem::forget(cx);
    std::mem::forget(root);
}

/// #EXP-2685: the sidebar's rows at rest, hovered (a board, a team, this
/// device) and keyboard-focused, one PNG each in `EXP_REVEAL_SHOTS` (the
/// before/after pictures: the same test on both trees).
#[test]
#[ignore]
fn reveal_pictures() {
    let Some(dir) = std::env::var_os("EXP_REVEAL_SHOTS") else { return };
    let mut cx = headless();
    cx.update(seeded);
    let handle = open(&mut cx, size(px(SIDEBAR.0), px(SIDEBAR.1)));
    let window: gpui::AnyWindowHandle = handle.into();
    let region = cx.update(|cx| handle.entity(cx).expect("the rail").read(cx).region());
    let shots: [(&str, Option<&str>, Option<&str>); 5] = [("rest", None, None), ("hover-board", Some("b2"), None), ("hover-team", Some("t1"), None), ("hover-device", Some("d1"), None), ("focus-board", None, Some("ide_board_owner_row.b2"))];
    // The pointer on a row: its own hover look too (the host's data alone never had it).
    let rows = ["ide_board_owner_row", "ide_team_row", "ide_device_mine_row", "ide_device_other_row"];
    for (name, hover, focus) in shots {
        cx.update(|cx| region.update(cx, |region, cx| region.show(sample(), hover, cx)));
        let view = cx.update(|cx| region.read(cx).surface());
        let mut forced: Vec<(String, Vec<String>)> = hover.map(|key| rows.iter().map(|row| (format!("{row}.{key}"), vec!["hover".to_string()])).collect()).unwrap_or_default();
        forced.extend(focus.map(|id| (id.to_string(), vec!["focus".to_string()])));
        cx.update(|cx| view.update(cx, |view, cx| {
            view.set_forced_states(forced, cx);
        }));
        for _ in 0..4 {
            draw(window, &mut cx);
            cx.run_until_parked();
        }
        let shot = cx.capture_screenshot(window).expect("the frame");
        shot.save(std::path::Path::new(&dir).join(format!("{name}.png"))).expect("the PNG");
    }
    std::mem::forget(cx);
}
