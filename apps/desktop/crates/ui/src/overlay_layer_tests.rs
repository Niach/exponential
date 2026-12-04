//! #EXP-2461 — THE LAYER RULE (`crate::toast::LAYER_PRIORITY`): overlays
//! opened from inside the floating Assistant widget paint AND take presses
//! above it. The scene mirrors the widget (THE popover anchored bottom-right
//! over a page, its body a [`crate::dock::contain_sheets`] region holding
//! the Waiting on sheet), a gpui-component popover opened inside that sheet
//! (the suggestions sheet's ⋯) and the window's toast layer lifted over the
//! sheet. Before the fix the menu painted UNDER the sheet (100 < 101) and a
//! toast under the widget (98 < 100), its presses taken by the sheet.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gpui::{
    canvas, div, px, AppContext as _, Bounds, Context, Entity, InteractiveElement as _, IntoElement, Modifiers, ParentElement as _, Pixels,
    Render, Styled as _, VisualTestContext, Window,
};
use gpui_component::{button::Button, popover::Popover, v_flex};

use domain::dock::{dock_rows, DockRow, DockSource, DockWatch, DOCK};

use crate::dock::{contain_sheets, sheet, sheet_body, DockState, SheetContent};
use crate::toast::{Toast, ToastLayer};

const MENU_ITEM: &str = "test-menu-item";
const TOAST_ACTION: &str = "toast-action";

type Order = Rc<RefCell<Vec<&'static str>>>;

/// Records where `name`'s layer paints in the frame's paint order.
fn probe(name: &'static str, order: &Order) -> impl IntoElement {
    let order = order.clone();
    canvas(|_, _, _| {}, move |_, _, _, _| order.borrow_mut().push(name)).absolute().top_0().left_0().size_full()
}

/// The chat in the widget: its Dock sheet, a ⋯ popover open inside it.
struct Chat {
    dock: Entity<DockState>,
    row: DockRow,
    order: Order,
    menu_presses: Rc<Cell<usize>>,
}

impl Render for Chat {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let _span = tracing::trace_span!("render", view = "Chat").entered();
        let open = self.dock.read(cx).sheet_id().is_some();
        let (order, presses) = (self.order.clone(), self.menu_presses.clone());
        let sheet = open.then(|| {
            let menu = Popover::new("test-menu").open(true).anchor(gpui::Anchor::TopLeft).trigger(Button::new("test-more").label("⋯")).content(
                move |_, _, _| {
                    let presses = presses.clone();
                    v_flex()
                        .w(px(200.))
                        .relative()
                        .child(probe("menu", &order))
                        .child(
                            Button::new("test-menu-item")
                                .debug_selector(|| MENU_ITEM.into())
                                .label("Dismiss")
                                .on_click(move |_, _, _| presses.set(presses.get() + 1)),
                        )
                },
            );
            let rows = v_flex()
                .relative()
                .child(probe("sheet", &self.order))
                .child(menu)
                .children((0..12).map(|i| div().h(px(36.)).child(format!("Suggestion {i}"))));
            let content = SheetContent { meta: None, action: None, body: sheet_body("test-suggestions", rows), footer: None };
            sheet(&self.dock, &self.row, content, window, cx)
        });
        div().size_full().children(sheet)
    }
}

struct Scene {
    chat: Entity<Chat>,
    toasts: Entity<ToastLayer>,
    area: Rc<Cell<Option<Bounds<Pixels>>>>,
    order: Order,
    dismissed: Rc<Cell<usize>>,
}

impl Render for Scene {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let _span = tracing::trace_span!("render", view = "Scene").entered();
        let dismissed = self.dismissed.clone();
        let (chat, area, order) = (self.chat.clone(), self.area.clone(), self.order.clone());
        div()
            .relative()
            .size_full()
            .child(
                div().absolute().right(px(24.)).bottom(px(24.)).child(
                    Popover::new("test-widget")
                        .open(true)
                        .anchor(gpui::Anchor::BottomRight)
                        .w(px(380.))
                        .h(px(520.))
                        .p_0()
                        .trigger(Button::new("test-fab").label("A"))
                        .on_open_change(move |open, _, _| {
                            if !*open {
                                dismissed.set(dismissed.get() + 1);
                            }
                        })
                        .content(move |_, _, _| {
                            v_flex()
                                .relative()
                                .size_full()
                                .min_h_0()
                                .child(probe("widget", &order))
                                .child(div().h(px(40.)).flex_shrink_0().child("Assistant"))
                                .child(contain_sheets(area.clone(), div().flex_1().min_h_0().child(chat.clone())))
                        }),
                ),
            )
            // The window's toast layer exactly as `toast::render_layer`
            // mounts it, plus its paint probe.
            .child(crate::toast::top_layer(
                crate::toast::LAYER_PRIORITY,
                div().absolute().inset_0().child(self.toasts.clone()).child(probe("toast", &self.order)),
            ))
    }
}

struct Harness<'a> {
    cx: &'a mut VisualTestContext,
    dock: Entity<DockState>,
    toasts: Entity<ToastLayer>,
    order: Order,
    menu_presses: Rc<Cell<usize>>,
    dismissed: Rc<Cell<usize>>,
}

fn harness(cx: &mut gpui::TestAppContext) -> Harness<'_> {
    cx.update(|cx| {
        gpui_component::init(cx);
        theme::init(cx);
    });
    let watches = (0..3).map(|i| DockWatch { id: format!("w{i}"), label: "Untitled".into() }).collect();
    let row = dock_rows(&[DockSource::Watches { watches, strip: None }]).into_iter().next().expect("a Waiting on card");
    let order: Order = Rc::new(RefCell::new(Vec::new()));
    let menu_presses = Rc::new(Cell::new(0));
    let dismissed = Rc::new(Cell::new(0));
    let slot = Rc::new(RefCell::new(None));
    let (_root, vcx) = cx.add_window_view({
        let (slot, order, menu_presses, dismissed) = (slot.clone(), order.clone(), menu_presses.clone(), dismissed.clone());
        move |window, cx| {
            let dock = cx.new(|_| DockState::default());
            let chat = cx.new(|_| Chat { dock: dock.clone(), row, order: order.clone(), menu_presses });
            let toasts = crate::toast::layer_for_window(window, cx);
            *slot.borrow_mut() = Some((dock, toasts.clone()));
            let scene = cx.new(|_| Scene { chat, toasts, area: Rc::new(Cell::new(None)), order, dismissed });
            gpui_component::Root::new(scene, window, cx)
        }
    });
    let (dock, toasts) = slot.borrow().clone().expect("the scene was built");
    let mut h = Harness { cx: vcx, dock, toasts, order, menu_presses, dismissed };
    h.settle();
    h
}

impl Harness<'_> {
    /// Frames until the animations (the sheet's slide, the toast's entry)
    /// are done, the fake clock stepping past them.
    fn settle(&mut self) {
        for _ in 0..12 {
            self.cx.background_executor.advance_clock(std::time::Duration::from_millis(50));
            self.cx.update(|window, _| window.refresh());
            self.cx.run_until_parked();
        }
    }

    fn bounds(&mut self, selector: &'static str) -> Option<Bounds<Pixels>> {
        self.cx.debug_bounds(selector)
    }

    fn open_sheet(&mut self) {
        let dock = self.dock.clone();
        self.cx.update(|_, cx| dock.update(cx, |state, _| state.open_settled("watches".to_string())));
        self.settle();
    }

    fn sheet_open(&mut self) -> bool {
        let dock = self.dock.clone();
        self.cx.update(|_, cx| dock.read(cx).open_id().is_some())
    }

    /// The layers in the paint order of one fresh frame.
    fn paint_order(&mut self) -> Vec<&'static str> {
        self.order.borrow_mut().clear();
        self.cx.update(|window, _| window.refresh());
        self.cx.run_until_parked();
        self.order.borrow().clone()
    }

    fn click(&mut self, at: gpui::Point<Pixels>) {
        self.cx.simulate_click(at, Modifiers::default());
        self.settle();
    }
}

fn rank(order: &[&'static str], name: &str) -> usize {
    order.iter().position(|n| *n == name).unwrap_or_else(|| panic!("{name} never painted: {order:?}"))
}

#[gpui::test]
#[cfg_attr(not(debug_assertions), ignore = "debug_bounds reads gpui debug selectors (debug_assertions only)")]
fn a_menu_in_the_widgets_sheet_paints_and_takes_presses_above_it(cx: &mut gpui::TestAppContext) {
    let mut h = harness(cx);
    h.open_sheet();
    let sheet = h.bounds(Box::leak(DOCK.test_ids.sheet.clone().into_boxed_str())).expect("the sheet paints");
    let item = h.bounds(MENU_ITEM).expect("the ⋯ menu paints");
    assert!(sheet.intersects(&item), "the menu opens over the sheet: {item:?} on {sheet:?}");

    let order = h.paint_order();
    assert!(rank(&order, "widget") < rank(&order, "sheet"), "the sheet paints above the widget: {order:?}");
    assert!(rank(&order, "sheet") < rank(&order, "menu"), "the menu paints above the sheet: {order:?}");

    h.click(item.center());
    assert_eq!(h.menu_presses.get(), 1, "a press on the menu reaches the menu");
    assert!(h.sheet_open(), "never the sheet's scrim");
    assert_eq!(h.dismissed.get(), 0, "nor outside the widget");
}

#[gpui::test]
#[cfg_attr(not(debug_assertions), ignore = "debug_bounds reads gpui debug selectors (debug_assertions only)")]
fn a_toast_paints_and_takes_presses_above_the_widget_and_its_sheet(cx: &mut gpui::TestAppContext) {
    let mut h = harness(cx);
    h.open_sheet();
    let undone = Rc::new(Cell::new(0));
    let toasts = h.toasts.clone();
    h.cx.update(|_, cx| {
        toasts.update(cx, |layer, cx| {
            // Lifted into the widget's sheet (the FAB's `toastLift` does it
            // in the app).
            layer.set_lift(160., cx);
            let undone = undone.clone();
            layer.push(Toast::error("Couldn't stop waiting").action("Retry", move |_, _| undone.set(undone.get() + 1)), cx);
        })
    });
    h.settle();
    let sheet = h.bounds(Box::leak(DOCK.test_ids.sheet.clone().into_boxed_str())).expect("the sheet paints");
    let action = h.bounds(TOAST_ACTION).expect("the toast paints");
    assert!(sheet.contains(&action.center()), "the toast sits over the widget's sheet: {action:?} on {sheet:?}");

    let order = h.paint_order();
    for below in ["widget", "sheet", "menu"] {
        assert!(rank(&order, below) < rank(&order, "toast"), "the toast paints above the {below}: {order:?}");
    }

    h.click(action.center());
    assert_eq!(undone.get(), 1, "a press on the toast reaches the toast");
    assert!(h.sheet_open(), "never the sheet under it");
    assert_eq!(h.menu_presses.get(), 0, "nor the menu");
    assert_eq!(h.dismissed.get(), 0, "nor outside the widget");
}
