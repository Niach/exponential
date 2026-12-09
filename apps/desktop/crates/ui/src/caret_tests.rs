//! #EXP-2555 (Danny, 2026-12-09): a focused field's caret blinks, then
//! stays solid once nothing happened in it for 10 s: no repaints at all
//! from it after that (a focused composer drew two frames a second).

use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use gpui::{div, AppContext as _, Context, Entity, IntoElement, ParentElement as _, Render, Styled as _, TestAppContext, Window};
use gpui_component::input::{Input, InputState};

struct Field {
    input: Entity<InputState>,
    renders: Rc<Cell<u32>>,
}

impl Render for Field {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        self.renders.set(self.renders.get() + 1);
        div().size_full().child(Input::new(&self.input))
    }
}

#[gpui::test]
fn a_focused_caret_stops_blinking_after_ten_seconds(cx: &mut TestAppContext) {
    cx.update(|cx| {
        gpui_component::init(cx);
        theme::init(cx);
    });
    let renders = Rc::new(Cell::new(0));
    let counted = renders.clone();
    let (field, vcx) = cx.add_window_view(move |window, cx| {
        let input = cx.new(|cx| InputState::new(window, cx));
        Field { input, renders: counted }
    });
    vcx.update(|window, cx| {
        let input = field.read(cx).input.clone();
        input.update(cx, |state, cx| state.focus(window, cx));
    });
    let tick = |vcx: &mut gpui::VisualTestContext, d: Duration| {
        vcx.executor().advance_clock(d);
        vcx.run_until_parked();
        vcx.update(|window, cx| window.draw(cx).clear(cx));
    };
    // Blinking: the caret repaints while it is fresh.
    let before = renders.get();
    for _ in 0..8 {
        tick(vcx, Duration::from_millis(250));
    }
    assert!(renders.get() > before, "a fresh caret blinks");
    // Past the idle timeout: solid, nothing repaints.
    for _ in 0..40 {
        tick(vcx, Duration::from_millis(250));
    }
    let idle = renders.get();
    for _ in 0..40 {
        tick(vcx, Duration::from_millis(250));
    }
    println!("[caret] frames/s from a focused caret after 10 s idle: {:.1}", (renders.get() - idle) as f32 / 10.0);
    assert_eq!(renders.get(), idle, "an idle caret repainted");
    assert_eq!(vcx.update(|_, cx| gpui_component::Theme::global(cx).cursor_blink.idle_timeout()), Some(theme::CARET_IDLE));
}
