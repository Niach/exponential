//! #EXP-2583 (`fixtures/board-flow.json`): a board's Flow page on the desktop,
//! the board `…`'s Flow ([`crate::navigation::Screen::BoardFlow`]): the
//! entity heading (`board-flow` + "Flow", the board's name muted) over THE
//! genUI tree (`domain::board_flow::tree`) of tRPC `boards.flow`, painted by
//! the SDK's gpui painter like the CI pages.

use std::rc::Rc;

use domain::board_flow::{self as model, FlowWeek};
use eui_gpui::host::ActionEvent;
use eui_gpui::view::SurfaceView;
use gpui::{App, AppContext as _, Context, Entity, IntoElement, ParentElement as _, Render, Styled as _, Task, WeakEntity, Window};
use serde_json::{json, Value};
use sync::Store;

use crate::queries;

pub(crate) struct BoardFlowView {
    board_id: String,
    weeks: u32,
    /// `None` = loading the picked window.
    flow: Option<Vec<FlowWeek>>,
    load: Option<Task<()>>,
    view: Entity<SurfaceView>,
    last: Value,
    scroll: gpui::ScrollHandle,
}

impl BoardFlowView {
    pub(crate) fn new(board_id: String, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let weak = cx.entity().downgrade();
        let on_action: Rc<dyn Fn(ActionEvent, &mut App)> = Rc::new(move |event, cx| {
            let _ = weak.update(cx, |this, cx| this.on_action(event, cx));
        });
        let view = crate::ci_run::mount(&format!("board-flow-{}", cx.entity_id()), on_action, window, cx);
        let mut this = Self { board_id, weeks: model::DEFAULT_WEEKS, flow: None, load: None, view, last: Value::Null, scroll: gpui::ScrollHandle::new() };
        this.fetch(cx);
        this
    }

    pub(crate) fn shows(&self, board_id: &str) -> bool {
        self.board_id == board_id
    }

    fn on_action(&mut self, event: ActionEvent, cx: &mut Context<Self>) {
        if event.name != model::EVENT_WEEKS {
            return;
        }
        let picked = event.payload.as_ref().and_then(|payload| payload["value"].as_str()).and_then(|value| value.parse::<u32>().ok());
        if let Some(weeks) = picked.filter(|weeks| model::WEEK_OPTIONS.contains(weeks) && *weeks != self.weeks) {
            self.weeks = weeks;
            self.fetch(cx);
        }
    }

    fn fetch(&mut self, cx: &mut Context<Self>) {
        self.flow = None;
        cx.notify();
        let Some(trpc) = queries::trpc_client(cx) else { return };
        let (board_id, weeks) = (self.board_id.clone(), self.weeks);
        self.load = Some(cx.spawn(async move |this: WeakEntity<Self>, cx| {
            let read = cx.background_executor().spawn(async move { api::boards::boards_flow(&trpc, &board_id, weeks) }).await;
            let _ = this.update(cx, |this, cx| {
                if this.weeks != weeks {
                    return;
                }
                match read {
                    Ok(read) => {
                        this.flow = Some(read.flow.into_iter().filter_map(|week| serde_json::from_value(week).ok()).collect());
                    }
                    Err(err) => {
                        log::warn!("[board-flow] boards.flow: {err}");
                        let mut toast = crate::toast::Toast::error("Couldn't load the board's flow");
                        if let Some(description) = crate::action_error::action_error_description(&err) {
                            toast = toast.description(description);
                        }
                        crate::toast::show_in_active_window(toast, cx);
                    }
                }
                cx.notify();
            });
        }));
    }

    fn board_name(&self, cx: &App) -> Option<String> {
        Store::try_global(cx)?.collections().boards.read(cx).get(&self.board_id).map(|board| board.name.clone())
    }
}

impl Render for BoardFlowView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tree = match &self.flow {
            Some(flow) => model::tree(flow, self.weeks, false),
            // Loading: skeleton rows (feedback-states.json).
            None => json!({"id": "flow", "component": "Skeleton", "props": {"rows": 4}}),
        };
        crate::ci_run::show(&self.view, &mut self.last, tree, cx);
        use gpui_component::ActiveTheme as _;
        let mut heading = crate::scroll_pane::page_heading(gpui_component::Icon::new(crate::icons::registry::BOARD_FLOW), model::TITLE.into(), cx);
        if let Some(name) = self.board_name(cx) {
            heading = heading.child(gpui::div().text_sm().text_color(cx.theme().muted_foreground).child(name));
        }
        let column = gpui_component::v_flex().gap_6().child(crate::controls::web_rem(heading)).child(self.view.clone());
        crate::scroll_pane::page_scaffold_with("board-flow-page", &self.scroll, column, crate::scroll_pane::PAGE_COLUMN_WIDE_W, window, cx)
    }
}
