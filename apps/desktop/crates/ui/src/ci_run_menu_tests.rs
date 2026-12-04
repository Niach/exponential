//! #EXP-2439: the run page's `…` Menu opens from a press in the real page
//! (`Root`, the centred page scaffold: gpui measures the surface at the
//! unclamped width, then lays it out at the column's, every frame), stays
//! open while frames come, and a pick closes it. The specimen is GitHub's
//! run (Open on GitHub in the menu).

use gpui::{div, AppContext as _, Context, Entity, IntoElement, Modifiers, MouseButton, ParentElement as _, Render, Styled as _, VisualTestContext, Window};

use crate::ci_run::CiRunView;

struct Frame {
    page: Entity<CiRunView>,
}

impl Render for Frame {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full().child(self.page.clone())
    }
}

fn settle(cx: &mut VisualTestContext) {
    for _ in 0..4 {
        cx.update(|window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        });
        cx.run_until_parked();
    }
}

fn click(at: gpui::Point<gpui::Pixels>, cx: &mut VisualTestContext) {
    cx.simulate_mouse_move(at, None, Modifiers::default());
    cx.simulate_mouse_down(at, MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_up(at, MouseButton::Left, Modifiers::default());
    settle(cx);
}

#[gpui::test]
fn the_run_pages_more_menu_opens_from_a_press(cx: &mut gpui::TestAppContext) {
    // SAFETY: tests in this binary read EXP_DEV_CI_RUN_SOURCE only here.
    unsafe { std::env::set_var("EXP_DEV_CI_RUN_SOURCE", "github") };
    cx.update(|cx| {
        gpui_component::init(cx);
        theme::init(cx);
        crate::init(cx);
        let store = sync::Store::open(cx, None, None);
        cx.set_global(store);
    });
    let slot = std::rc::Rc::new(std::cell::RefCell::new(None));
    let (_root, vcx) = cx.add_window_view({
        let slot = slot.clone();
        move |window, cx| {
            let page = cx.new(|cx| CiRunView::specimen(window, cx));
            *slot.borrow_mut() = Some(page.clone());
            let frame = cx.new(|_| Frame { page });
            gpui_component::Root::new(frame, window, cx)
        }
    });
    let page = slot.borrow().clone().expect("the page");
    let view = page.read_with(vcx, |page, _| page.surface());
    view.update(vcx, |v, _| v.record_bounds(true));
    settle(vcx);
    let open = |cx: &mut VisualTestContext| view.read_with(cx, |v, _| v.layers().iter().any(|l| l.owner == "ci-run-more"));
    let dots = view.read_with(vcx, |v, _| v.painted_bounds("ci-run-more.button")).expect("the … button paints").center();
    click(dots, vcx);
    assert!(open(vcx), "the press opens the menu");
    // Frames keep coming (a live run re-renders every second): it stays open.
    for _ in 0..3 {
        page.update(vcx, |_, cx| cx.notify());
        settle(vcx);
    }
    assert!(open(vcx), "frames keep it open");
    let item = view.read_with(vcx, |v, _| v.painted_bounds("ci-run-more.item.0")).expect("the first item paints").center();
    click(item, vcx);
    assert!(!open(vcx), "picking closes it");
}
