//! #EXP-2443 — a Dock sheet opened in the floating Assistant chat stays IN
//! the chat: the scene mirrors the widget (THE popover anchored bottom-right
//! over a page, its body a [`crate::dock::contain_sheets`] region) and opens
//! the Waiting on sheet there. Before the fix the sheet took the WINDOW's
//! bottom edge and height (its rows ran below the widget over the page) and
//! its full-window layer swallowed every press on the page.

use std::cell::Cell;
use std::rc::Rc;

use gpui::{
    div, point, px, AppContext as _, Bounds, Context, Entity, InteractiveElement as _, IntoElement, Modifiers, ParentElement as _, Pixels,
    Render, ScrollDelta, ScrollWheelEvent, Styled as _, VisualTestContext, Window,
};
use gpui_component::{button::Button, popover::Popover, v_flex};

use domain::dock::{dock_rows, DockRow, DockSource, DockWatch, DOCK};

use crate::dock::{contain_sheets, sheet, sheet_body, DockState, SheetContent};

const ROWS: usize = 60;
const BODY: &str = "test-widget-body";
const PAGE: &str = "test-page-button";

/// The chat in the widget: its Dock state and the open card's sheet.
struct Chat {
    dock: Entity<DockState>,
    row: DockRow,
}

impl Render for Chat {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let _span = tracing::trace_span!("render", view = "Chat").entered();
        let open = self.dock.read(cx).sheet_id().is_some();
        let sheet = open.then(|| {
            let rows = v_flex().children((0..ROWS).map(|i| {
                div().debug_selector(move || format!("test-wait-{i}")).h(px(36.)).child(format!("Wait {i}"))
            }));
            let content = SheetContent { meta: None, action: None, body: sheet_body("test-waits", rows), footer: None };
            sheet(&self.dock, &self.row, content, window, cx)
        });
        div().size_full().children(sheet)
    }
}

struct Scene {
    chat: Entity<Chat>,
    area: Rc<Cell<Option<Bounds<Pixels>>>>,
    page_presses: Rc<Cell<usize>>,
    dismissed: Rc<Cell<usize>>,
}

impl Render for Scene {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let _span = tracing::trace_span!("render", view = "Scene").entered();
        let presses = self.page_presses.clone();
        let dismissed = self.dismissed.clone();
        let chat = self.chat.clone();
        let area = self.area.clone();
        div()
            .relative()
            .size_full()
            .child(
                div().absolute().top(px(10.)).left(px(10.)).debug_selector(|| PAGE.into()).child(
                    Button::new("test-page").label("Page").on_click(move |_, _, _| presses.set(presses.get() + 1)),
                ),
            )
            .child(
                div().absolute().right(px(24.)).bottom(px(24.)).child(
                    Popover::new("test-widget")
                        .open(true)
                        .anchor(gpui::Anchor::BottomRight)
                        .w(px(360.))
                        .h(px(420.))
                        .p_0()
                        .trigger(Button::new("test-fab").label("A"))
                        .on_open_change(move |open, _, _| {
                            if !*open {
                                dismissed.set(dismissed.get() + 1);
                            }
                        })
                        .content(move |_, _, _| {
                            v_flex()
                                .size_full()
                                .min_h_0()
                                .child(div().h(px(40.)).flex_shrink_0().child("Assistant"))
                                .child(contain_sheets(
                                    area.clone(),
                                    div().debug_selector(|| BODY.into()).flex_1().min_h_0().child(chat.clone()),
                                ))
                        }),
                ),
            )
    }
}

struct Harness<'a> {
    cx: &'a mut VisualTestContext,
    dock: Entity<DockState>,
    page_presses: Rc<Cell<usize>>,
    dismissed: Rc<Cell<usize>>,
}

fn harness(cx: &mut gpui::TestAppContext) -> Harness<'_> {
    cx.update(|cx| {
        gpui_component::init(cx);
        theme::init(cx);
    });
    let watches = (0..ROWS).map(|i| DockWatch { id: format!("w{i}"), label: "Untitled".into() }).collect();
    let row = dock_rows(&[DockSource::Watches { watches, strip: None }]).into_iter().next().expect("a Waiting on card");
    let page_presses = Rc::new(Cell::new(0));
    let dismissed = Rc::new(Cell::new(0));
    let slot = Rc::new(std::cell::RefCell::new(None));
    let (_root, vcx) = cx.add_window_view({
        let (slot, page_presses, dismissed) = (slot.clone(), page_presses.clone(), dismissed.clone());
        move |window, cx| {
            let dock = cx.new(|_| DockState::default());
            let chat = cx.new(|_| Chat { dock: dock.clone(), row });
            *slot.borrow_mut() = Some(dock);
            let scene = cx.new(|_| Scene { chat, area: Rc::new(Cell::new(None)), page_presses, dismissed });
            gpui_component::Root::new(scene, window, cx)
        }
    });
    let dock = slot.borrow().clone().expect("the dock was built");
    let mut h = Harness { cx: vcx, dock, page_presses, dismissed };
    h.settle();
    h
}

impl Harness<'_> {
    fn settle(&mut self) {
        for _ in 0..4 {
            self.cx.update(|window, _| window.refresh());
            self.cx.run_until_parked();
        }
    }

    fn bounds(&mut self, selector: String) -> Option<Bounds<Pixels>> {
        self.cx.debug_bounds(Box::leak(selector.into_boxed_str()))
    }

    fn open_sheet(&mut self) {
        let id = "watches".to_string();
        let dock = self.dock.clone();
        self.cx.update(|_, cx| dock.update(cx, |state, _| state.open_settled(id)));
        self.settle();
    }

    fn sheet_open(&mut self) -> bool {
        let dock = self.dock.clone();
        self.cx.update(|_, cx| dock.read(cx).open_id().is_some())
    }

    fn click(&mut self, at: gpui::Point<Pixels>) {
        self.cx.simulate_click(at, Modifiers::default());
        self.settle();
    }
}

#[gpui::test]
#[cfg_attr(not(debug_assertions), ignore = "debug_bounds reads gpui debug selectors (debug_assertions only)")]
fn the_waits_sheet_opens_inside_the_floating_chat(cx: &mut gpui::TestAppContext) {
    let mut h = harness(cx);
    h.open_sheet();
    let body = h.bounds(BODY.into()).expect("the widget body paints");
    let layer = h.bounds(format!("{}-layer", DOCK.test_ids.sheet)).expect("the sheet's layer paints");
    let sheet = h.bounds(DOCK.test_ids.sheet.clone()).expect("the sheet paints");
    assert_eq!(layer, body, "the scrim and focus layer cover the chat body, not the window");
    assert!(sheet.left() >= body.left() && sheet.right() <= body.right(), "the sheet sits in the chat's width: {sheet:?} in {body:?}");
    assert!((sheet.bottom() - body.bottom()).abs() < px(1.), "on the chat's bottom edge: {sheet:?} in {body:?}");
    assert!(sheet.top() >= body.top(), "never above the chat's top: {sheet:?} in {body:?}");
    assert!(
        sheet.size.height <= body.size.height * DOCK.sheet.max_height_fraction + px(1.),
        "at most maxHeightFraction of the chat: {sheet:?} in {body:?}"
    );
}

#[gpui::test]
#[cfg_attr(not(debug_assertions), ignore = "debug_bounds reads gpui debug selectors (debug_assertions only)")]
fn the_waits_sheet_scrolls_and_keeps_the_ui_responsive(cx: &mut gpui::TestAppContext) {
    let mut h = harness(cx);
    h.open_sheet();
    let sheet = h.bounds(DOCK.test_ids.sheet.clone()).expect("the sheet paints");

    // A press on a row is a press in the chat: the widget stays open.
    let first = h.bounds("test-wait-0".into()).expect("the first row paints");
    h.click(first.center());
    assert_eq!(h.dismissed.get(), 0, "a press in the sheet never reads as outside the widget");
    assert!(h.sheet_open(), "and leaves the sheet open");

    // ONE scrolling body: the last row scrolls into the sheet.
    let last = h.bounds(format!("test-wait-{}", ROWS - 1));
    assert!(last.is_none_or(|last| last.top() >= sheet.bottom()), "60 rows overflow the bounded sheet");
    h.cx.simulate_event(ScrollWheelEvent {
        position: sheet.center(),
        delta: ScrollDelta::Pixels(point(px(0.), px(-10_000.))),
        ..Default::default()
    });
    h.settle();
    let last = h.bounds(format!("test-wait-{}", ROWS - 1)).expect("the last row paints once scrolled");
    assert!(last.bottom() <= sheet.bottom() + px(1.) && last.top() >= sheet.top(), "scrolled into view: {last:?} in {sheet:?}");

    // The scrim above the sheet (inside the chat) closes it.
    let body = h.bounds(BODY.into()).expect("the widget body paints");
    h.click(point(body.center().x, body.top() + px(4.)));
    assert!(!h.sheet_open(), "the scrim closes the sheet");

    // The page outside the widget still takes presses.
    h.open_sheet();
    let page = h.bounds(PAGE.into()).expect("the page button paints");
    h.click(page.center());
    assert_eq!(h.page_presses.get(), 1, "an open sheet never swallows the page's presses");
}
