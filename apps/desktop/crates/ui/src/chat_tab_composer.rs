//! #EDE-65 lane O: THE session composer IS the shared chat document's
//! footer (`apps/ede/ui/chat.express` `chat_footer`, `uicore_model::chat`), the
//! one eDE draws: the `/` and `@`/`#`/`:` menus (`/chatMenu`), the strip of
//! the Assistant's team chips and the staged files (`/chatFiles`), the
//! quick replies, and genUI's Composer with the "+" options Menu in its
//! `leading` slot and the context ring (an Embed this host claims) in its
//! `trailing` one. It is mounted on its own (the document narrowed to the
//! footer) as THE Dock band's composer, so the Dock's cards still sit above
//! it.
//!
//! The view's `TextareaState` stays THE draft every existing path reads and
//! writes (send, Stop's restore, a `/` insertion, a prompt's body, the
//! image markers): the document's `change` writes it, and a draft the host
//! wrote goes back into the document's field (`/chat/draft`).

use std::cell::RefCell;
use std::rc::Rc;

use eui_core::host::MediaOptions;
use eui_gpui::host::{ActionEvent, FunctionCallEvent, HostPlugin, UploadEvent};
use eui_gpui::view::{SurfaceView, SurfaceViewOptions};
use gpui::{AnyElement, AnyWindowHandle, App, AppContext as _, Entity, Hsla, SharedString, WeakEntity, Window};
use serde_json::{json, Value};
use uicore_model::chat::{ChatPlusItem, ChatPlusRow, ChatRepliesInput, ChatReplyInput};

use super::SteerSessionView;
use crate::slash_commands::{self, SlashItem};

/// The document's Composer.
pub(crate) const COMPOSER: &str = "chat_composer";
/// The "+" Menu in its `leading` slot.
pub(crate) const PLUS: &str = "chat_plus";
/// The context ring's Embed in its `trailing` slot.
pub(crate) const RING: &str = "chat_ring";
/// #EXP-2382: THE answering chip (decision-card.json `testIds.answering`).
pub(crate) const ANSWERING: &str = "chat_answering";
/// #EXP-2249: THE scope pill's Embed, right of the "+".
pub(crate) const SCOPE: &str = "chat_scope";
/// The pill's height (THE small glass pill).
const SCOPE_HEIGHT: f32 = 24.;
/// The ring's box (THE ring button, `web_icon_xs`).
const RING_SIZE: f32 = 24.;
/// A chip's picture is the image itself up to this size (a `data:` url).
const CHIP_PICTURE_MAX: usize = 2 * 1024 * 1024;

// ---------------------------------------------------------------------------
// The mapping (pure)
// ---------------------------------------------------------------------------

/// THE `/` menu's rows ([`slash_commands::slash_items`]) as `/chatMenu`
/// binds them (`domain::chat_document::slash_menu`'s shape), row
/// `selected` highlighted.
pub(crate) fn slash_rows(items: &[SlashItem], selected: usize) -> Value {
    let rows: Vec<Value> = items
        .iter()
        .enumerate()
        .map(|(index, item)| {
            let mut row = match item {
                SlashItem::Command(command) => json!({
                    "key": format!("command:{}", command.name),
                    "command": format!("/{}", command.name),
                    "description": command.description,
                    "hint": command.arg_hint,
                    "icon": null,
                    "insert": slash_commands::insertion(command),
                    "prompt": "",
                }),
                SlashItem::Prompt(prompt) => json!({
                    "key": format!("prompt:{}", prompt.id),
                    "command": "",
                    "description": prompt.name,
                    "hint": "",
                    "icon": prompt.icon.clone().filter(|icon| !icon.is_empty()).unwrap_or_else(|| domain::chat_document::PROMPT_ICON.into()),
                    "insert": "",
                    "prompt": prompt.id,
                }),
            };
            row["selected"] = json!(index == selected);
            domain::chat_document::plain_row(row)
        })
        .collect();
    json!({"open": !rows.is_empty(), "rows": rows})
}

/// #EDE-65 lane T: an issue's status glyph and tone (the shared status
/// table's colours, `domain::options::ISSUE_STATUS_OPTIONS`).
fn status_glyph(status: domain::IssueStatus) -> (&'static str, &'static str) {
    use domain::IssueStatus as S;
    match status {
        S::Backlog => ("status-backlog", "neutral"),
        S::InProgress => ("status-in-progress", "warning"),
        S::InReview => ("status-in-review", "success"),
        S::Done => ("status-done", "info"),
        S::Cancelled => ("status-cancelled", "neutral"),
        S::Duplicate => ("status-duplicate", "neutral"),
        S::Unknown => ("status-backlog", "neutral"),
    }
}

/// The `#` typeahead's status order (the IDE's issue typeahead): work in
/// flight first.
fn status_rank(status: domain::IssueStatus) -> u8 {
    use domain::IssueStatus as S;
    match status {
        S::InProgress => 0,
        S::InReview => 1,
        S::Backlog => 2,
        S::Done => 3,
        S::Cancelled => 4,
        S::Duplicate => 5,
        S::Unknown => 6,
    }
}

/// An identifier's number (`APP-12` → 12), for a numeric order.
fn issue_number(identifier: &str) -> u64 {
    identifier.rsplit('-').next().and_then(|n| n.parse().ok()).unwrap_or(u64::MAX)
}

/// The `$color.<name>` of a tone (a menu item's `iconColor`).
fn tone_token(tone: &str) -> &'static str {
    match tone {
        "warning" => "warning",
        "success" => "success",
        "info" => "info",
        _ => "mutedForeground",
    }
}

/// An agent's brand mark as the icon concept the Menu draws.
fn agent_mark(agent: coding::CodingAgent) -> &'static str {
    match agent {
        coding::CodingAgent::Claude => "brand-claude",
        coding::CodingAgent::Codex => "brand-codex",
    }
}

/// #EDE-65 lane T: an Account row's usage card (`menuItem.preview`, the IDE's
/// `usage_bar::render_account_limits`): one labelled bar per window.
fn limits_preview(limits: &coding::AccountLimits) -> Value {
    use crate::usage_bar::{account_limit_bars, limit_severity, Severity};
    let rows: Vec<Value> = account_limit_bars(limits)
        .into_iter()
        .enumerate()
        .map(|(index, (label, used))| {
            let tone = match limit_severity(used) {
                Severity::Danger => "danger",
                Severity::Warning => "warning",
                Severity::Normal => "primary",
            };
            json!({
                "id": format!("limit_{index}"),
                "component": "Box",
                "style": {"display": "flex", "flexDirection": "row", "alignItems": "center", "gap": 0.375 * theme::REM_PX, "width": "100%"},
                "children": [
                    {"id": format!("limit_{index}_label"), "component": "Text", "props": {"text": label, "variant": "muted", "lines": 1}, "style": {"width": 28, "flexShrink": 0, "fontSize": 10}},
                    {"id": format!("limit_{index}_bar"), "component": "Progress", "props": {"value": (used.clamp(0., 1.) * 100.).round(), "tone": tone}, "style": {"flexGrow": 1, "minWidth": 0}},
                ],
            })
        })
        .collect();
    json!({"root": {"id": "limits", "component": "Box", "style": {"display": "flex", "flexDirection": "column", "gap": 0.25 * theme::REM_PX, "width": "100%"}, "children": rows}, "data": {}})
}

/// #EDE-65 lane T: the draft state behind the drawn Composer takes `text`
/// as its VALUE only. Its readers (send, Stop's restore, the `/` and `@`
/// menus) read the text, nothing reads its cursor; and gpui-base's
/// `set_cursor_position` FOCUSES the state, which is drawn nowhere since the
/// swap, so a cursor move would pull the focus (and the caret) out of the
/// drawn field mid-keystroke. `set_value` never touches the focus.
pub(crate) fn mirror_draft(input: &Entity<gpui_component::input::TextareaState>, text: String, window: &mut Window, cx: &mut App) {
    input.update(cx, |state, cx| state.set_value(text, window, cx));
}

/// What the document's composer asked for (`ede_chat` {action, …}: a
/// function call's args or an event's context).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ComposerEvent {
    Draft(String),
    Send(String),
    Stop,
    /// A menu row's press: its insertion, or the prompt it loads.
    Pick { insert: String, prompt: String },
    /// A menu key the composer handed over (`menuKeys`).
    Key(String),
    /// `pasted` = a pasted image's (already staged through the upload hook).
    Attach { pasted: bool },
    Unattach(String),
    Plus(PlusAction),
    Reply { message_id: String, reply_id: String },
    DismissReplies(String),
    /// #EXP-2382: the answering chip's X.
    LeaveAnswer,
}

pub(crate) fn composer_event(args: &Value) -> Option<ComposerEvent> {
    let arg = |key: &str| args.get(key).and_then(Value::as_str).unwrap_or("").to_string();
    Some(match args.get("action").and_then(Value::as_str)? {
        "draft" => ComposerEvent::Draft(arg("text")),
        "send" => ComposerEvent::Send(arg("text")),
        "stop" => ComposerEvent::Stop,
        "slash" => ComposerEvent::Pick { insert: arg("insert"), prompt: arg("prompt") },
        "key" => ComposerEvent::Key(arg("key")),
        "attach" => ComposerEvent::Attach { pasted: args.get("files").is_some_and(|files| !files.is_null()) },
        "unattach" => ComposerEvent::Unattach(arg("key")),
        "plus" => ComposerEvent::Plus(plus_action(&arg("value"))?),
        "reply" => ComposerEvent::Reply { message_id: arg("messageId"), reply_id: arg("replyId") },
        "dismissReplies" => ComposerEvent::DismissReplies(arg("messageId")),
        "leaveAnswer" => ComposerEvent::LeaveAnswer,
        _ => return None,
    })
}

/// A "+" pick (composer-menu.json's rows, `uicore_model::chat::plus_pick`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum PlusAction {
    AddFile,
    /// `#IDENT` at the caret.
    Issue(String),
    /// The prompt's body at the caret.
    Prompt(String),
    /// An app editor's device.
    Device(String),
    /// A login (a session's switch, or an editor's next send).
    Account(String),
    Model(String),
    /// #EXP-1793: an agent chat's MCP server toggled.
    McpServer(String),
    /// #EXP-1793: the MCP servers row: THE composer MCP picker opens at the +.
    McpServers,
    /// #FEED-316: an agent chat's Computer use toggle flipped.
    ComputerUse,
}

pub(crate) fn plus_action(value: &str) -> Option<PlusAction> {
    use domain::chat_document as d;
    Some(match uicore_model::chat::plus_pick(value) {
        (d::PLUS_ADD_FILE, None) => PlusAction::AddFile,
        (d::PLUS_ISSUE, Some(id)) => PlusAction::Issue(id.to_string()),
        (d::PLUS_PROMPTS, Some(id)) => PlusAction::Prompt(id.to_string()),
        (d::PLUS_DEVICE, Some(id)) => PlusAction::Device(id.to_string()),
        (d::PLUS_ACCOUNT, Some(id)) => PlusAction::Account(id.to_string()),
        (d::PLUS_MODEL, Some(id)) => PlusAction::Model(id.to_string()),
        (d::PLUS_MCP_SERVERS, Some(id)) => PlusAction::McpServer(id.to_string()),
        (d::PLUS_MCP_SERVERS, None) => PlusAction::McpServers,
        (d::PLUS_COMPUTER_USE, None) => PlusAction::ComputerUse,
        _ => return None,
    })
}

/// One staged file as the strip reads it.
pub(crate) struct StripFile<'a> {
    pub key: u64,
    pub filename: &'a str,
    pub content_type: &'a str,
    pub bytes: &'a [u8],
    pub is_file: bool,
}

/// `/chatFiles`: the staged files: an image's own picture (`data:`), else
/// its glyph. #EXP-2321: no team chips (the scope pill shows the pick).
pub(crate) fn strip(files: &[StripFile]) -> Value {
    use base64::Engine as _;
    let items: Vec<Value> = files.iter().map(|file| {
        let picture = if !file.is_file && file.bytes.len() <= CHIP_PICTURE_MAX {
            format!("data:{};base64,{}", file.content_type, base64::engine::general_purpose::STANDARD.encode(file.bytes))
        } else {
            String::new()
        };
        json!({"key": file.key.to_string(), "label": file.filename, "image": picture, "icon": if file.is_file { "file" } else { "image" }})
    }).collect();
    json!({"open": !items.is_empty(), "items": items})
}

/// A staged file's chip key.
pub(crate) fn strip_key(key: &str) -> Option<u64> {
    key.parse().ok()
}

/// #EXP-2382 (decision-card.json ANSWER MODE): THE answering chip: the
/// `coding-needs-input` glyph, `copy.answering` on one truncated line, the
/// ghost X `copy.leaveAnswer`; drawn while `/chatAnswer/open`.
fn answering_chip() -> Value {
    let copy = &domain::decision_card::DECISION_CARD.copy;
    json!({
        "id": ANSWERING, "component": "Box",
        "style": {"display": "flex", "flexDirection": "row", "alignItems": "center", "gap": 5.25, "minWidth": 0, "marginTop": 5.5, "paddingLeft": 8.75, "paddingRight": 2.5},
        "visible": {"@path": "/chatAnswer/open"},
        "@accessibility": {"label": {"@path": "/chatAnswer/label"}},
        "children": [
            {"id": "chat_answering_icon", "component": "Icon", "props": {"name": "ui-edit", "size": "sm"}, "style": {"color": "$color.mutedForeground", "flexShrink": 0}},
            {"id": "chat_answering_label", "component": "Text", "props": {"text": {"@path": "/chatAnswer/label"}, "variant": "caption", "lines": 1}, "style": {"flexGrow": 1, "flexShrink": 1, "minWidth": 0, "color": "$color.mutedForeground"}},
            {"id": "chat_answering_leave", "component": "Button", "props": {"label": copy.leave_answer, "icon": "ui-close", "variant": "ghost", "size": "icon-xs"}, "on": {"press": {"event": {"name": "ede_chat", "context": {"action": "leaveAnswer"}}}}},
        ],
    })
}

/// The chat document narrowed to its footer, in THE Dock band's box: no
/// column, gutter or padding of its own (the band has them).
pub(crate) fn document() -> uicore_gpui::inline::Document {
    scoped_document(None)
}

/// [`document`] with #EXP-2249's scope pill right of the "+": an Embed this
/// host claims, `width` = the pill's own (its label's).
fn scoped_document(width: Option<f32>) -> uicore_gpui::inline::Document {
    let mut doc = uicore_gpui::inline::document(uicore_docs::doc("chat").expect("the factory chat"));
    uicore_gpui::inline::only(&mut doc, "chat_footer");
    for (key, value) in [("maxWidth", Value::Null), ("alignSelf", Value::Null), ("paddingLeft", json!(0)), ("paddingRight", json!(0)), ("paddingBottom", json!(0))] {
        uicore_gpui::inline::set_style(&mut doc, "chat_footer", key, value);
    }
    // #EXP-2382 ANSWER MODE: THE answering chip above the field, over the strip.
    uicore_gpui::inline::wrap_slot(&mut doc, COMPOSER, "above", |files| {
        json!({
            "id": "chat_above", "component": "Box",
            "style": {"display": "flex", "flexDirection": "column", "alignItems": "stretch"},
            "children": [answering_chip(), files],
        })
    });
    if let Some(width) = width {
        // The row centres the "+" on the pill.
        uicore_gpui::inline::set_style(&mut doc, "chat_plus_button", "marginTop", json!(0));
        uicore_gpui::inline::wrap_slot(&mut doc, COMPOSER, "leading", |plus| {
            json!({
                "id": "chat_tools", "component": "Box",
                "style": {"display": "flex", "flexDirection": "row", "alignItems": "center", "gap": 4, "flexShrink": 0, "marginBottom": 4},
                "children": [plus, {
                    "id": SCOPE, "component": "Embed",
                    "props": {"surface": {"@path": "/chatScope"}},
                    "style": {"width": width, "height": SCOPE_HEIGHT, "flexShrink": 0},
                }],
            })
        });
    }
    doc
}

// ---------------------------------------------------------------------------
// The mounted footer
// ---------------------------------------------------------------------------

#[derive(Default)]
struct FooterState {
    steer: Option<WeakEntity<SteerSessionView>>,
    window: Option<AnyWindowHandle>,
    /// Staged files: the send stays enabled with an empty field.
    submits_empty: bool,
    /// #EXP-2370: the weekly limit walls Send (Stop still stops).
    send_blocked: bool,
}

/// What the footer showed last (each path set only when it changed).
#[derive(Default)]
pub(crate) struct ComposerDoc {
    view: Option<Entity<SurfaceView>>,
    state: Rc<RefCell<FooterState>>,
    /// The literal props (placeholder, busy, the "+" items) the document
    /// was built with.
    props: Value,
    chatting: Value,
    /// #EXP-2249: the scope pill's width the document was built with.
    shown_scope: Option<f32>,
    /// #PERF-4: the input (and placeholder) `props` + `chatting` were
    /// derived from.
    shown_input: Option<(uicore_model::chat::ChatInput, String)>,
    menu: Value,
    files: Value,
    /// #EXP-2382: `/chatAnswer` as shown last.
    answering: Value,
    /// The draft the document's field holds (as it last reported it, or as
    /// the host last wrote it).
    pub(crate) draft: String,
    /// A send fired: the field's own emptying follows; the host's draft
    /// (refused, or held for a confirm) goes back into it.
    pub(crate) submitted: bool,
    /// The `@`/`#`/`:` menu: the draft it was built for, its rows, its
    /// highlight, and the draft an Escape (or a pick) shut it on.
    pub(crate) mention: Option<(String, Value)>,
    pub(crate) mention_selected: usize,
    pub(crate) mention_dismissed: Option<String>,
}

impl ComposerDoc {
    /// The footer's view, once mounted.
    #[cfg(test)]
    pub(crate) fn view(&self) -> Option<&Entity<SurfaceView>> {
        self.view.as_ref()
    }

    /// Opens the "+" Menu (a press of its trigger) and, given, its item
    /// `item` (a submenu opens beside it): the dev capture's
    /// (`EXP_DEV_COMPOSER_MENU=session-account`) and the tests'.
    pub(crate) fn open_plus(&self, item: Option<usize>, window: &mut Window, cx: &mut App) -> bool {
        let Some(view) = self.view.clone() else { return false };
        view.update(cx, |view, cx| {
            let Some(trigger) = view.index_of(&format!("{PLUS}_button")) else { return false };
            view.press(trigger, window, cx);
            if let Some(item) = item.and_then(|item| view.index_of(&format!("{PLUS}.item.{item}"))) {
                view.press(item, window, cx);
            }
            true
        })
    }

    /// DEV-ONLY (`EXP_DEV_COMPOSER_TEXT`): `text` typed into the Composer's
    /// field as a keystroke would (focused, then the field's own edit and
    /// its change), so it shows in the field and the menus follow. `false`
    /// before the document is mounted.
    pub(crate) fn dev_type(&self, text: &str, window: &mut Window, cx: &mut App) -> bool {
        let Some(view) = self.view.clone() else { return false };
        view.update(cx, |view, cx| {
            if !view.focus_field(COMPOSER, window, cx) || !view.type_into(COMPOSER, text, window, cx) {
                return false;
            }
            view.flush_field(COMPOSER, None, window, cx);
            true
        })
    }

    /// #EXP-1793: where the "+" painted last (window coordinates).
    pub(crate) fn plus_bounds(&self, cx: &App) -> Option<gpui::Bounds<gpui::Pixels>> {
        self.view.as_ref()?.read(cx).painted_bounds(&format!("{PLUS}_button"))
    }

    /// The Composer field's focus handle, once mounted.
    pub(crate) fn field_focus(&self, cx: &App) -> Option<gpui::FocusHandle> {
        self.view.as_ref()?.read(cx).field_focus_handle(COMPOSER, cx)
    }

    /// #EXP-1841: the drawn field's live text and caret (byte offset), once
    /// mounted: what an attach stages against, like the launch composer's
    /// own field.
    pub(crate) fn field_draft(&self, cx: &App) -> Option<(String, usize)> {
        let view = self.view.as_ref()?.read(cx);
        Some((view.field_text(COMPOSER, cx)?, view.field_caret(COMPOSER, cx)?))
    }

    /// #EXP-1841: `inserted` typed into the drawn field at byte `at` (the
    /// caret lands behind it); `draft` = the field's text after, so the
    /// host's draft already matches and no echo follows.
    pub(crate) fn insert_at(&mut self, at: usize, inserted: &str, draft: String, window: &mut Window, cx: &mut App) -> bool {
        let Some(view) = self.view.clone() else { return false };
        if !view.update(cx, |view, cx| view.insert_into_field(COMPOSER, at, inserted, window, cx)) {
            return false;
        }
        self.draft = draft;
        true
    }

    /// #EXP-1841: a draft the host rewrote (an X's renumbering) goes into
    /// the field even while it is focused (a programmatic write), its caret
    /// at byte `caret` (`None` = the end).
    pub(crate) fn assign_draft(&mut self, draft: String, caret: Option<usize>, cx: &mut App) {
        let Some(view) = self.view.clone() else { return };
        self.draft = draft.clone();
        view.update(cx, |view, cx| {
            if let Some(caret) = caret {
                view.caret_on_write(COMPOSER, caret);
            }
            let _ = view.assign_data("/chat/draft", Some(json!(draft)), cx);
        });
    }

    fn mount(&mut self, steer: WeakEntity<SteerSessionView>, team_id: Option<String>, window: &mut Window, cx: &mut App) {
        if self.view.is_some() {
            return;
        }
        {
            let mut state = self.state.borrow_mut();
            state.steer = Some(steer);
            state.window = Some(window.window_handle());
        }
        let md = Rc::new(crate::markdown::AppMarkdownHost::for_document(team_id, cx));
        let host: Rc<dyn HostPlugin> = Rc::new(FooterHost { state: self.state.clone(), md });
        let doc = document();
        let theme = uicore_gpui::inline::theme(&eui_core::themes::default_theme());
        let view = cx.new(|cx| {
            let settings = eui_core::surface::SurfaceSettings { locale: "en-US".into(), mode: eui_core::theme::ModeSetting::Dark, ..Default::default() };
            // The "+" Menu opens above the composer, out of the footer's box.
            let options = SurfaceViewOptions { surface_id: doc.name.clone(), theme: Some(theme), mode: eui_core::theme::Mode::Dark, host, settings: Some(settings), lift_layers: true, ..Default::default() };
            let mut view = SurfaceView::new(options, window, cx);
            view.record_bounds(true);
            uicore_gpui::load(&mut view, &doc, &uicore_data::Feed::new(), cx);
            view
        });
        self.view = Some(view);
    }

    fn set(view: &Entity<SurfaceView>, path: &str, value: Value, cx: &mut App) {
        view.update(cx, |view, cx| {
            let _ = view.set_data(path, Some(value), cx);
        });
    }
}

/// Everything one frame of the footer shows.
pub(crate) struct ComposerFrame {
    pub input: uicore_model::chat::ChatInput,
    /// The field's placeholder (the host's: an agent channel's own).
    pub placeholder: String,
    pub menu: Value,
    pub files: Value,
    pub draft: String,
    pub submits_empty: bool,
    /// #EXP-2370 (weekly-usage.json `sendDisabled`): Send is walled.
    pub send_blocked: bool,
    /// What THE scope pill reads (`None` = this composer has none).
    pub scope: Option<String>,
    /// #EXP-2382: the answering chip's line (`None` = not answering).
    pub answering: Option<String>,
}

impl ComposerDoc {
    /// Mounts (once) and brings the footer up to `frame`; its element.
    pub(crate) fn element(&mut self, steer: WeakEntity<SteerSessionView>, team_id: Option<String>, frame: ComposerFrame, window: &mut Window, cx: &mut App) -> Option<AnyElement> {
        self.mount(steer, team_id, window, cx);
        let view = self.view.clone()?;
        self.state.borrow_mut().submits_empty = frame.submits_empty;
        let was_blocked = std::mem::replace(&mut self.state.borrow_mut().send_blocked, frame.send_blocked);
        if was_blocked != frame.send_blocked {
            view.update(cx, |_, cx| cx.notify());
        }
        // #PERF-4: the composer's document only moves when its input does;
        // a frame with the same input (every animation frame) skips the
        // view model and its JSON (the "+" rows carry every open issue).
        let shown = (&frame.input, &frame.placeholder);
        let scope_width = frame.scope.as_ref().map(|label| crate::scope_pill::ScopePill::width(label, window));
        if self.shown_input.as_ref().map(|(input, placeholder)| (input, placeholder)) != Some(shown) || self.shown_scope != scope_width {
            self.shown_scope = scope_width;
            let _span = tracing::trace_span!("composer.view").entered();
            #[cfg(test)]
            COMPOSER_VIEWS.with(|n| n.set(n.get() + 1));
            self.shown_input = Some((frame.input.clone(), frame.placeholder.clone()));
            let mut composer = uicore_model::chat::chat_view(&frame.input).composer;
            composer.placeholder = frame.placeholder.clone();
            let props = json!({"placeholder": composer.placeholder, "busy": composer.busy, "items": composer.menu, "scope": scope_width});
            if props != self.props {
                self.props = props;
                let mut doc = scoped_document(scope_width);
                uicore_gpui::inline::set_prop(&mut doc, COMPOSER, "placeholder", json!(composer.placeholder));
                uicore_gpui::inline::set_prop(&mut doc, COMPOSER, "busy", json!(composer.busy));
                uicore_gpui::inline::set_prop(&mut doc, PLUS, "items", Value::Array(composer.menu.clone()));
                uicore_gpui::inline::reload(&view, &doc, cx);
            }
            let chatting = json!({"composer": composer});
            if chatting != self.chatting {
                self.chatting = chatting.clone();
                ComposerDoc::set(&view, "/chatting", chatting, cx);
            }
        }
        if frame.menu != self.menu {
            self.menu = frame.menu.clone();
            ComposerDoc::set(&view, "/chatMenu", frame.menu, cx);
        }
        let answering = json!({"open": frame.answering.is_some(), "label": frame.answering.clone().unwrap_or_default()});
        if answering != self.answering {
            self.answering = answering.clone();
            ComposerDoc::set(&view, "/chatAnswer", answering, cx);
        }
        if frame.files != self.files {
            self.files = frame.files.clone();
            ComposerDoc::set(&view, "/chatFiles", frame.files, cx);
        }
        // A draft the host wrote (a `/` insertion, a prompt, Stop's
        // restore, an image marker) goes into the field.
        if frame.draft != self.draft {
            self.draft = frame.draft.clone();
            ComposerDoc::set(&view, "/chat/draft", json!(frame.draft), cx);
        }
        let ring = frame.input.ring;
        if ring {
            view.update(cx, |view, cx| view.host_leaf_resized(RING, cx));
        }
        if frame.scope.is_some() {
            view.update(cx, |view, cx| view.host_leaf_resized(SCOPE, cx));
        }
        Some(gpui::div().w_full().min_w_0().child(view).into_any_element())
    }
}

use gpui::{InteractiveElement as _, IntoElement as _, ParentElement as _, Styled as _};

// ---------------------------------------------------------------------------
// The host
// ---------------------------------------------------------------------------

/// The footer's host: the IDE's icons and pictures, its ring, and every
/// composer action on the session view's own handlers.
struct FooterHost {
    state: Rc<RefCell<FooterState>>,
    md: Rc<crate::markdown::AppMarkdownHost>,
}

impl FooterHost {
    /// `event` on the session view, after the document's update (it is
    /// mid-dispatch), in the view's window.
    fn dispatch(&self, event: ComposerEvent, cx: &mut App) {
        let (steer, window) = {
            let state = self.state.borrow();
            (state.steer.clone(), state.window)
        };
        let (Some(steer), Some(window)) = (steer, window) else { return };
        cx.defer(move |cx| {
            let _ = window.update(cx, |_, window, cx| {
                let _ = steer.update(cx, |this, cx| this.on_composer_event(event, window, cx));
            });
        });
    }
}

impl HostPlugin for FooterHost {
    fn icon(&self, name: &str) -> Option<SharedString> {
        self.md.icon(name)
    }

    fn media_options(&self) -> MediaOptions {
        let mut options = self.md.media_options();
        let schemes = options.schemes.get_or_insert_with(|| vec!["https".into(), "http".into()]);
        if !schemes.iter().any(|scheme| scheme == "data") {
            schemes.push("data".into());
        }
        options
    }

    fn media_request(&self, src: &str) -> Option<eui_core::host::MediaRequest> {
        // #EXP-1841: a staged image's own picture is a `data:` url (`strip`);
        // the card host's policy refuses those, which left its glyph.
        if src.starts_with("data:image/") {
            return eui_core::host::media_request(src, &self.media_options());
        }
        self.md.media_request(src)
    }

    fn chip_icon(&self, name: &str, size: f32, color: Hsla) -> Option<AnyElement> {
        self.md.chip_icon(name, size, color)
    }

    fn host_leaf_height(&self, component_id: &str, _width: f32, _window: &mut Window, _cx: &mut App) -> Option<f32> {
        match component_id {
            RING => Some(RING_SIZE),
            SCOPE => Some(SCOPE_HEIGHT),
            _ => None,
        }
    }

    fn host_leaf(&self, component_id: &str, _window: &mut Window, cx: &mut App) -> Option<AnyElement> {
        if component_id != RING && component_id != SCOPE {
            return None;
        }
        let steer = self.state.borrow().steer.clone()?.upgrade()?;
        if component_id == SCOPE {
            return steer.update(cx, |this, cx| Some(this.scope_pill(cx)?.render(cx)));
        }
        steer.update(cx, |this, cx| this.render_context_ring(cx))
    }

    fn composer_submits_empty(&self, component_id: &str, _cx: &App) -> bool {
        component_id == COMPOSER && self.state.borrow().submits_empty
    }

    fn composer_send_blocked(&self, component_id: &str, _cx: &App) -> bool {
        component_id == COMPOSER && self.state.borrow().send_blocked
    }

    fn on_function_call(&self, event: &FunctionCallEvent, cx: &mut App) {
        if event.name != "ede_chat" {
            return;
        }
        if let Some(event) = composer_event(&event.args) {
            self.dispatch(event, cx);
        }
    }

    fn on_action(&self, event: &ActionEvent, cx: &mut App) {
        if event.name != "ede_chat" {
            return;
        }
        if let Some(event) = composer_event(&event.context) {
            self.dispatch(event, cx);
        }
    }

    /// A pasted image stages like a picked file (the composer's `attach`
    /// {files} follows and does nothing more).
    fn on_upload(&self, event: &UploadEvent, cx: &mut App) {
        if event.component_id != COMPOSER {
            return;
        }
        let (steer, window) = {
            let state = self.state.borrow();
            (state.steer.clone(), state.window)
        };
        let (Some(steer), Some(window)) = (steer, window) else { return };
        let read: Vec<crate::composer_images::StagedFile> = event.paths.iter().filter_map(|path| crate::composer_images::read_pick(path)).collect();
        cx.defer(move |cx| {
            let _ = window.update(cx, |_, window, cx| {
                let _ = steer.update(cx, |this, cx| this.stage_images(read, window, cx));
            });
        });
    }
}

// ---------------------------------------------------------------------------
// The session view's side
// ---------------------------------------------------------------------------

impl SteerSessionView {
    /// THE composer: the chat document's footer.
    pub(super) fn render_doc_composer(&mut self, window: &mut Window, cx: &mut gpui::Context<Self>) -> AnyElement {
        // #EXP-2382: while answering, the field is the CARD's draft (the
        // chat's synced draft is set aside, untouched).
        if self.answer_mode.is_some() {
            self.sync_answer_field(window, cx);
        } else {
            self.sync_composer_draft(window, cx);
        }
        let frame = {
            let _span = tracing::trace_span!("composer.frame").entered();
            self.composer_frame(cx)
        };
        // #EXP-2079: the composer's text reads the chat teams (links).
        let team_id = self.ref_team_id(cx);
        let steer = cx.entity().downgrade();
        // #EXP-1535 (DEV-ONLY, `EXP_DEV_COMPOSER_MENU=session-account`):
        // the menu opens once with Account › open.
        let account_step = frame.input.plus.iter().position(|row| row.id == domain::chat_document::PLUS_ACCOUNT);
        let mut doc = std::mem::take(&mut self.composer_doc);
        let element = {
            let _span = tracing::trace_span!("composer.element").entered();
            doc.element(steer, team_id, frame, window, cx)
        };
        self.composer_doc = doc;
        if account_step.is_some() && crate::navigation::shapes_ready(cx) && crate::screens::take_dev_session_account_menu() {
            let view = cx.entity().downgrade();
            window.on_next_frame(move |window, cx| {
                let _ = view.update(cx, |this, cx| this.composer_doc.open_plus(account_step, window, cx));
            });
        }
        let element = element.unwrap_or_else(|| gpui::div().into_any_element());
        // #EXP-1841: a drop stages like a pick or a paste (the launch
        // composer's). #EXP-2253: the document's Composer (`attachments`
        // off: the "+" is its attach) paints genUI's `dragover` look while
        // files hover it, set from here; a drag gone from the window clears it.
        let doc_view = self.composer_doc.view.clone();
        if !cx.has_active_drag() {
            if let Some(view) = &doc_view {
                view.update(cx, |view, cx| view.set_dragover(COMPOSER, false, cx));
            }
        }
        let (over_view, drop_view) = (doc_view.clone(), doc_view);
        let element = gpui::div()
            .w_full()
            .min_w_0()
            .child(element)
            // #EXP-2382: Escape leaves answer mode (the text stays the card's).
            .capture_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, window, cx| {
                if this.answer_mode.is_some() && event.keystroke.key == "escape" {
                    cx.stop_propagation();
                    this.leave_answer(window, cx);
                }
            }))
            .on_drag_move::<gpui::ExternalPaths>(move |ev, _, cx| {
                let inside = ev.bounds.contains(&ev.event.position) && !ev.drag(cx).paths().is_empty();
                if let Some(view) = &over_view {
                    view.update(cx, |view, cx| view.set_dragover(COMPOSER, inside, cx));
                }
            })
            .on_drop(cx.listener(move |this, paths: &gpui::ExternalPaths, window, cx| {
                if let Some(view) = &drop_view {
                    view.update(cx, |view, cx| view.set_dragover(COMPOSER, false, cx));
                }
                if !paths.paths().is_empty() {
                    this.stage_images(crate::composer_images::dropped_files(paths), window, cx)
                }
            }))
            .into_any_element();
        match self.mcp_picker(window, cx) {
            Some(picker) => gpui::div().w_full().min_w_0().child(element).child(picker).into_any_element(),
            None => element,
        }
    }

    /// #FEED-219: the field's text against its synced draft, once per
    /// frame. Every path that changes the field (the document's keystrokes,
    /// a pick, a restore after Stop) lands in `input`, so a difference from
    /// what the draft last knew is the person's edit; an untouched field
    /// follows the draft instead.
    fn sync_composer_draft(&mut self, window: &mut Window, cx: &mut gpui::Context<Self>) {
        let team_id = self.row.as_ref().and_then(|row| row.team_id.clone());
        self.composer_draft.set_team(team_id, cx);
        let value = self.input.read(cx).value().to_string();
        if value != self.draft_seen {
            self.composer_draft.edited(&value, cx);
            self.draft_seen = value;
        } else if crate::composer_drafts::apply_follow(&self.composer_draft, &self.input, window, cx) {
            self.draft_seen = self.input.read(cx).value().to_string();
            self.refresh_slash(cx);
        }
    }

    fn composer_frame(&mut self, cx: &mut gpui::Context<Self>) -> ComposerFrame {
        let draft = self.input.read(cx).value().to_string();
        let answering = self.answer_mode.as_ref().map(|mode| domain::decision_card::DECISION_CARD.copy.answering_line(&mode.label));
        // #EXP-2382: answering = no `/` or `@` menus.
        let menu = if answering.is_some() { json!({"open": false, "rows": []}) } else { self.composer_menu(&draft, cx) };
        let files: Vec<StripFile> = self
            .pending_images
            .items()
            .iter()
            .map(|item| StripFile { key: item.key, filename: &item.filename, content_type: &item.content_type, bytes: &item.preview.bytes, is_file: item.is_file })
            .collect();
        let files = strip(&files);
        let ring = !self.source.read_only() && !self.session_over() && crate::usage_bar::context_percent(self.usage().as_ref()).is_some();
        if let Some(answering) = answering {
            // #EXP-2382 ANSWER MODE: THE composer, nothing else: its field,
            // the "+" (surface `answer`), the card's strip, send. No Stop,
            // ring, scope pill, quick replies, `/` commands.
            let input = uicore_model::chat::ChatInput {
                session_id: Some(self.session_id.to_string()),
                slash_commands: false,
                busy: false,
                sending: self.sending,
                plus: self.plus_rows(cx),
                replies: None,
                ring: false,
                ..Default::default()
            };
            return ComposerFrame {
                input,
                scope: None,
                placeholder: domain::decision_card::DECISION_CARD.copy.answer_placeholder.clone(),
                menu,
                files,
                draft,
                submits_empty: true,
                send_blocked: false,
                answering: Some(answering),
            };
        }
        let input = uicore_model::chat::ChatInput {
            session_id: Some(self.session_id.to_string()),
            slash_commands: true,
            busy: {
                let _span = tracing::trace_span!("composer.stop").entered();
                self.shows_stop(cx)
            },
            // #EDE-65 lane T: the "+" is inert while a send is in flight.
            sending: self.sending,
            plus: {
                let _span = tracing::trace_span!("composer.plus").entered();
                self.plus_rows(cx)
            },
            replies: self.replies.as_ref().map(|replies| ChatRepliesInput {
                message_id: replies.message_id.clone(),
                items: replies.items.iter().map(|item| ChatReplyInput { id: item.id.clone(), text: item.text.clone() }).collect(),
            }),
            ring,
            ..Default::default()
        };
        let scope = self.scope_pill(cx).map(|pill| pill.label(cx));
        ComposerFrame { input, scope, answering: None, placeholder: self.composer_placeholder.to_string(), menu, files, draft, submits_empty: !self.pending_images.is_empty() && !self.sending && self.may_message, send_blocked: crate::weekly_usage::send_disabled(&self.session_id) }
    }

    /// #EXP-2249 (composer-menu.json `scopePill`): the Assistant's and a plain
    /// root's teams, in the controls row.
    pub(crate) fn scope_pill(&self, cx: &mut gpui::Context<Self>) -> Option<crate::scope_pill::ScopePill> {
        let teams = crate::teams_pick::pick_teams(cx);
        let picked = self.teams_shown(&teams, cx)?;
        let view = cx.entity().downgrade();
        let on_change: crate::teams_pick::OnTeamsPick = Rc::new(move |next, _window, cx| {
            let _ = view.update(cx, |this, cx| this.set_teams(next, cx));
        });
        // A plain root's own team: Only this team's, and never unchecked.
        let own = self.plain_team(cx);
        crate::teams_pick::multi_pill("steer", picked, own.clone(), own, self.sending, on_change, cx)
    }

    /// `/chatMenu`: the `@`/`#`/`:` typeahead over the draft's last token,
    /// else THE `/` menu.
    fn composer_menu(&mut self, draft: &str, cx: &App) -> Value {
        if self.composer_doc.mention_dismissed.as_deref() != Some(draft) {
            self.composer_doc.mention_dismissed = None;
            let fresh = self.composer_doc.mention.as_ref().is_some_and(|(at, _)| at == draft);
            if !fresh {
                let menu = self.mention_menu(draft, cx).unwrap_or(Value::Null);
                self.composer_doc.mention = Some((draft.to_string(), menu));
                self.composer_doc.mention_selected = 0;
            }
            if let Some((_, menu)) = self.composer_doc.mention.as_ref().filter(|(_, menu)| menu["open"] == true) {
                let mut menu = menu.clone();
                self.composer_doc.mention_selected = domain::chat_document::highlight(&mut menu, self.composer_doc.mention_selected, true);
                return menu;
            }
        }
        match self.slash.as_ref() {
            Some(slash) => slash_rows(&slash.items, slash.selected),
            None => json!({"open": false, "rows": []}),
        }
    }

    /// THE typeahead's rows (`domain::chat_document::mention_menu`): the
    /// team's members for `@`, its open issues for `#`, the emoji for `:`.
    fn mention_menu(&self, draft: &str, cx: &App) -> Option<Value> {
        let token = domain::typeahead::detect_trigger(draft, draft.len())?;
        // #EXP-2079 (agent-settings.json `assistant.chatTeams` (1), (2)):
        // the members and the open issues of the CHAT TEAMS.
        let team_id = self.ref_team_id(cx).filter(|_| sync::Store::try_global(cx).is_some());
        let mut members = Vec::new();
        let mut issues = Vec::new();
        if let Some(team_id) = team_id.as_deref() {
            match token.trigger {
                domain::typeahead::CompletionTrigger::Mention => {
                    let collections = sync::Store::global(cx).collections();
                    let users = collections.users.read(cx);
                    // One row per person (a member of several chat teams).
                    let mut seen = std::collections::HashSet::new();
                    members = collections
                        .team_members
                        .read(cx)
                        .iter()
                        .filter(|member| domain::agent_settings::chat_teams_has(team_id, &member.team_id))
                        .filter(|member| seen.insert(member.user_id.clone()))
                        .filter_map(|member| users.get(&member.user_id))
                        .filter_map(|user| {
                            let email = user.email.clone()?;
                            Some(domain::chat_document::Member { name: user.name.clone().unwrap_or_else(|| email.clone()), email, image: user.image.clone() })
                        })
                        .collect();
                }
                domain::typeahead::CompletionTrigger::IssueRef => {
                    let query = token.query.to_lowercase();
                    let mut rows: Vec<_> = crate::picker::issue_picker::snapshot_rows(cx, team_id, &Default::default())
                        .into_iter()
                        .filter(|row| query.is_empty() || row.identifier.to_lowercase().contains(&query) || row.title.to_lowercase().contains(&query))
                        .collect();
                    // #EDE-65 lane T: the IDE's `#` order: by status (in
                    // progress first), then the issue number.
                    rows.sort_by_key(|row| (status_rank(row.status), issue_number(&row.identifier), row.identifier.clone()));
                    issues = rows
                        .into_iter()
                        .take(domain::typeahead::MAX_ITEMS)
                        .map(|row| {
                            let (icon, tone) = status_glyph(row.status);
                            domain::chat_document::MentionIssue { identifier: row.identifier, title: row.title, icon: icon.into(), tone: tone.into() }
                        })
                        .collect();
                }
                domain::typeahead::CompletionTrigger::Emoji => {}
            }
        }
        domain::chat_document::mention_menu(draft, &members, &issues)
    }

    /// The "+" rows this composer serves (composer-menu.json on its surface,
    /// `chat_screen::composer_menu_rows`), each with its submenu's entries.
    fn plus_rows(&self, cx: &App) -> Vec<ChatPlusRow> {
        use crate::chat_screen::{composer_menu_rows, ComposerMenuConditions, ComposerMenuRow as Row, ComposerSurface};
        use domain::chat_document as d;
        let surface = if self.answer_mode.is_some() {
            // #EXP-2382: the answer composer: Photo or file only.
            ComposerSurface::Answer
        } else if self.row.as_ref().and_then(|row| row.agent_id.as_deref()).is_some_and(|id| !id.is_empty()) {
            ComposerSurface::Agent
        } else {
            ComposerSurface::Session
        };
        let team_id = self.ref_team_id(cx).filter(|_| sync::Store::try_global(cx).is_some());
        let prompts: Vec<slash_commands::SlashPrompt> = team_id
            .as_deref()
            .map(|team_id| crate::queries::team_prompts(cx, team_id).0.iter().map(slash_commands::SlashPrompt::from).collect())
            .unwrap_or_default();
        let account_switch = self.composer_account_switch(cx);
        let editor_runner = self.editor_runner.as_ref().filter(|_| !self.configurable());
        // #EXP-1793: an agent chat's MCP servers (the conversation's pick).
        let mcp_servers = self.mcp.as_ref().map(|mcp| mcp.servers.as_slice()).unwrap_or_default();
        // #FEED-316: an agent chat's Computer use (the turn's pick).
        let computer_use = self.agent_computer_use(cx).map(|(on, _)| on);
        let rows = composer_menu_rows(
            surface,
            ComposerMenuConditions {
                mcp: !mcp_servers.is_empty(),
                mcp_pick: surface == ComposerSurface::Agent,
                computer_use_pick: surface == ComposerSurface::Agent,
                computer_use: computer_use.is_some(),
                device: self.editor_device.is_some(),
                account: account_switch.is_some() || editor_runner.is_some(),
                model: self.configurable() || editor_runner.is_some(),
                prompts: !prompts.is_empty(),
                ..ComposerMenuConditions::default()
            },
        );
        let submenu = |id: &str, items: Vec<ChatPlusItem>, searchable: bool| ChatPlusRow { items: Some(items), searchable, ..d::plus_row(id) };
        let mut out = Vec::new();
        for row in rows {
            out.push(match row {
                Row::Separator => ChatPlusRow { id: "separator".into(), ..Default::default() },
                Row::AddFile => d::plus_row(d::PLUS_ADD_FILE),
                Row::ImplementIssue => {
                    let Some(team_id) = team_id.as_deref() else { continue };
                    submenu(d::PLUS_ISSUE, implement_issue_items(team_id, cx), true)
                }
                Row::Prompts => submenu(
                    d::PLUS_PROMPTS,
                    prompts
                        .iter()
                        .map(|prompt| ChatPlusItem {
                            label: prompt.name.clone(),
                            value: prompt.id.clone(),
                            icon: Some(prompt.icon.clone().filter(|icon| !icon.is_empty()).unwrap_or_else(|| d::PROMPT_ICON.into())),
                            ..Default::default()
                        })
                        .collect(),
                    true,
                ),
                Row::Device => {
                    let Some(device) = self.editor_device.as_ref() else { continue };
                    let items = device
                        .rows
                        .iter()
                        .map(|(id, label)| ChatPlusItem { label: label.clone(), value: id.clone(), checked: Some(device.device_id.as_deref() == Some(id.as_str())), ..Default::default() })
                        .collect();
                    ChatPlusRow { detail: device.value().unwrap_or_default(), ..submenu(d::PLUS_DEVICE, items, false) }
                }
                Row::Account => match (&account_switch, editor_runner) {
                    (Some((context, targets)), _) => ChatPlusRow {
                        detail: crate::account_switch::current_caption(targets).unwrap_or_default(),
                        ..submenu(
                            d::PLUS_ACCOUNT,
                            targets
                                .iter()
                                .map(|target| ChatPlusItem {
                                    label: target.caption.clone(),
                                    value: target.profile_id.clone(),
                                    icon: Some(agent_mark(context.agent).into()),
                                    checked: Some(target.current),
                                    disabled: !target.pickable(),
                                    detail: target.health.badge_label().map(str::to_string),
                                    preview: target.usage.as_ref().and_then(coding::account_option::account_limits).map(|limits| limits_preview(&limits)),
                                    ..Default::default()
                                })
                                .collect(),
                            false,
                        )
                    },
                    (None, Some(runner)) if !runner.menu.accounts.is_empty() => ChatPlusRow {
                        detail: runner.menu.account_value().unwrap_or_default(),
                        ..submenu(
                            d::PLUS_ACCOUNT,
                            runner
                                .menu
                                .accounts
                                .iter()
                                .map(|option| ChatPlusItem {
                                    label: option.email.clone(),
                                    value: option.account_option_key(),
                                    icon: Some(agent_mark(option.agent).into()),
                                    checked: Some(option.account_option_key() == runner.menu.account_picked),
                                    ..Default::default()
                                })
                                .collect(),
                            false,
                        )
                    },
                    _ => continue,
                },
                Row::Model => {
                    let (models, picked) = match editor_runner {
                        Some(runner) if !self.configurable() => (runner.menu.models, runner.menu.model_picked.clone()),
                        _ if self.configurable() => self.model_choices(cx),
                        _ => continue,
                    };
                    let items = models.iter().map(|(label, value)| ChatPlusItem { label: (*label).to_string(), value: (*value).to_string(), checked: Some(picked == *value), ..Default::default() }).collect();
                    let detail = models.iter().find(|(_, value)| *value == picked).map(|(label, _)| (*label).to_string()).unwrap_or_else(|| crate::steer_viewer::model_label(&picked));
                    ChatPlusRow { detail, ..submenu(d::PLUS_MODEL, items, false) }
                }
                // #EXP-1793: the launch composer's row: the value = the number
                // picked; a pick opens THE composer MCP picker at the + (its
                // rows: mark, name, the host or "Connect first" under it).
                Row::McpServers => {
                    let picked = self.mcp_pick();
                    let detail = if picked.is_empty() { String::new() } else { picked.len().to_string() };
                    ChatPlusRow { detail, ..d::plus_row(d::PLUS_MCP_SERVERS) }
                }
                // #FEED-316: THE Computer use toggle, a switch row of the menu.
                Row::ComputerUse => {
                    let Some(on) = computer_use else { continue };
                    ChatPlusRow { checked: Some(on), ..d::plus_row(d::PLUS_COMPUTER_USE) }
                }
                // Launch-only rows never reach a session's surface.
                _ => continue,
            });
        }
        out
    }

    /// THE model list of the session's agent and the run's model.
    fn model_choices(&self, cx: &App) -> (&'static [(&'static str, &'static str)], String) {
        let value = crate::session_extras::option_chip(self.feed.config(), super::CONFIG_MODEL_ID)
            .map(|chip| chip.value)
            .filter(|value| !value.trim().is_empty())
            .unwrap_or_else(|| crate::composer::session_fallback_model(self.row.as_ref(), cx));
        let choices: &'static [(&'static str, &'static str)] =
            if self.agent() == steer::activity::SessionAgent::Claude { &crate::coding_selects::MODEL_CHOICES } else { &crate::coding_selects::CODEX_MODEL_CHOICES };
        (choices, value)
    }

    /// The document's composer asked for `event`.
    pub(crate) fn on_composer_event(&mut self, event: ComposerEvent, window: &mut Window, cx: &mut gpui::Context<Self>) {
        #[cfg(test)]
        DISPATCHED.with(|dispatched| dispatched.borrow_mut().push(event.clone()));
        match event {
            ComposerEvent::Draft(text) => {
                if std::mem::take(&mut self.composer_doc.submitted) && text.is_empty() {
                    // The field emptied itself after a send: the host's draft
                    // (a refused send's, a confirm's) goes back into it.
                    self.composer_doc.draft.clear();
                    cx.notify();
                    return;
                }
                self.composer_doc.draft = text.clone();
                // EXP-551: a closed exact `:shortcode:` becomes its emoji at once.
                let text = domain::chat_document::commit_emoji(&text).unwrap_or(text);
                self.set_draft(text, window, cx);
            }
            ComposerEvent::Send(text) => {
                if !text.is_empty() && self.input.read(cx).value().trim() != text.trim() {
                    self.set_draft(text, window, cx);
                }
                if self.answer_mode.is_some() {
                    self.send_answer(window, cx);
                    return;
                }
                self.composer_doc.submitted = true;
                self.send(window, cx);
            }
            ComposerEvent::LeaveAnswer => self.leave_answer(window, cx),
            ComposerEvent::Stop => self.stop_turn(window, cx),
            ComposerEvent::Pick { insert, prompt } => self.composer_pick(&insert, &prompt, window, cx),
            ComposerEvent::Key(key) => self.composer_key(&key, window, cx),
            ComposerEvent::Attach { pasted: true } => {}
            ComposerEvent::Attach { pasted: false } | ComposerEvent::Plus(PlusAction::AddFile) => self.pick_files(window, cx),
            ComposerEvent::Unattach(key) => {
                if let Some(key) = strip_key(&key) {
                    self.remove_pending(key, window, cx);
                }
            }
            ComposerEvent::Plus(action) => self.composer_plus(action, window, cx),
            ComposerEvent::Reply { message_id, reply_id } => crate::composer::send_quick_reply(&message_id, &reply_id, cx),
            ComposerEvent::DismissReplies(message_id) => crate::composer::dismiss_quick_replies(&message_id, cx),
        }
    }

    /// The draft becomes `text` (the caret at its end: the document's field
    /// reports text, not a caret), and the menus follow it.
    fn set_draft(&mut self, text: String, window: &mut Window, cx: &mut gpui::Context<Self>) {
        if self.input.read(cx).value() != text.as_str() {
            mirror_draft(&self.input, text, window, cx);
        }
        self.refresh_slash(cx);
        cx.notify();
    }

    /// A menu row picked (its press, or Enter/Tab on the highlight): a
    /// prompt loads its body, a builtin or a typeahead row puts its
    /// insertion in the composer, which keeps the menus shut for it.
    fn composer_pick(&mut self, insert: &str, prompt: &str, window: &mut Window, cx: &mut gpui::Context<Self>) {
        if !prompt.is_empty() {
            let picked = self.slash.as_ref().and_then(|menu| {
                menu.items.iter().find_map(|item| match item {
                    SlashItem::Prompt(p) if p.id == prompt => Some(p.clone()),
                    _ => None,
                })
            });
            if let Some(picked) = picked {
                self.slash = None;
                self.pick_prompt(picked, window, cx);
            }
            return;
        }
        // Set BEFORE the write: the new draft must not re-open a menu.
        self.slash_dismissed_for = Some(insert.to_string());
        self.composer_doc.mention_dismissed = Some(insert.to_string());
        self.slash = None;
        self.set_draft(insert.to_string(), window, cx);
    }

    /// The composer's menu keys (`chat_document::menu_key`, the IDE's rules).
    fn composer_key(&mut self, key: &str, window: &mut Window, cx: &mut gpui::Context<Self>) {
        let draft = self.input.read(cx).value().to_string();
        let menu = self.composer_menu(&draft, cx);
        let rows = menu["rows"].as_array().cloned().unwrap_or_default();
        let mention = self.composer_doc.mention.as_ref().is_some_and(|(_, m)| m["open"] == true) && self.composer_doc.mention_dismissed.is_none();
        let selected = if mention { self.composer_doc.mention_selected } else { self.slash.as_ref().map_or(0, |menu| menu.selected) };
        match domain::chat_document::menu_key(key, selected, rows.len()) {
            domain::chat_document::MenuKey::Highlight(index) => {
                if mention {
                    self.composer_doc.mention_selected = index;
                } else if let Some(menu) = self.slash.as_mut() {
                    menu.selected = index;
                }
                cx.notify();
            }
            domain::chat_document::MenuKey::Pick(index) => {
                let field = |key: &str| rows[index][key].as_str().unwrap_or("").to_string();
                self.composer_pick(&field("insert"), &field("prompt"), window, cx);
            }
            domain::chat_document::MenuKey::Dismiss => {
                if mention {
                    self.composer_doc.mention_dismissed = Some(draft);
                } else {
                    self.slash = None;
                    self.slash_dismissed_for = Some(draft);
                }
                cx.notify();
            }
            domain::chat_document::MenuKey::Ignore => {}
        }
    }

    /// #EXP-1793: server `id` picked in the agent chat's MCP servers: it
    /// toggles, unless the viewer has not connected it (composer-menu.json:
    /// it opens Settings › MCP servers instead, `false`).
    fn pick_mcp_server(&mut self, id: &str, window: &mut Window, cx: &mut gpui::Context<Self>) -> bool {
        let blocked = self.mcp.as_ref().is_some_and(|mcp| mcp.servers.iter().any(|(server, _, blocked)| server == id && *blocked));
        let picked = self.mcp_pick().iter().any(|picked| picked == id);
        if blocked && !picked {
            self.mcp_picker_open = false;
            crate::navigation::navigate(window, cx, crate::navigation::Screen::Settings);
            crate::sidebar::select_settings_section(window, cx, crate::settings::SettingsSection::Mcp);
            cx.notify();
            return false;
        }
        self.toggle_mcp_pick(id);
        cx.notify();
        true
    }

    /// #EXP-1793: THE composer MCP picker (the launch composer's,
    /// `composer_mcp_picker`) while the "+" › MCP servers row opened it,
    /// hung off a zero-width anchor at the +'s left edge so it opens where
    /// the menu did.
    fn mcp_picker(&self, window: &Window, cx: &mut gpui::Context<Self>) -> Option<AnyElement> {
        if !self.mcp_picker_open {
            return None;
        }
        let servers = self.mcp.as_ref().map(|mcp| mcp.options.clone()).filter(|servers| !servers.is_empty())?;
        let plus = self.composer_doc.plus_bounds(cx)?;
        let fit = crate::picker::issue_picker::popover_fit(plus, window.viewport_size(), crate::picker::issue_picker::POPOVER_WANTED_HEIGHT);
        let anchor = gpui::div().w(gpui::px(0.)).h(plus.size.height.max(gpui::px(24.))).into_any_element();
        let view = cx.entity().downgrade();
        let on_change: crate::picker::OnPickerChange<String> = Rc::new(move |ids: Vec<String>, window: &mut Window, cx: &mut App| {
            let _ = view.update(cx, |this, cx| {
                // The picker hands the whole set: each server that changed
                // goes through the row's own pick (toggle, or Settings).
                let picked = this.mcp_pick();
                let changed: Vec<String> = ids
                    .iter()
                    .filter(|id| !picked.contains(id))
                    .chain(picked.iter().filter(|id| !ids.contains(id)))
                    .cloned()
                    .collect();
                for id in changed {
                    if !this.pick_mcp_server(&id, window, cx) {
                        break;
                    }
                }
            });
        });
        let view = cx.entity().downgrade();
        let on_close: crate::picker::PickerOnClose = Rc::new(move |window: &mut Window, cx: &mut App| {
            let _ = view.update(cx, |this, cx| {
                this.mcp_picker_open = false;
                if let Some(focus) = this.composer_doc.field_focus(cx) {
                    focus.focus(window, cx);
                }
                cx.notify();
            });
        });
        let picker = crate::picker::mcp_server_picker::composer_mcp_picker(&servers, self.mcp_pick(), anchor, on_change, on_close, fit, false);
        Some(gpui::anchored().position(plus.origin).child(picker).into_any_element())
    }

    /// A "+" pick on the handlers the IDE's own menu called.
    fn composer_plus(&mut self, action: PlusAction, window: &mut Window, cx: &mut gpui::Context<Self>) {
        let insert = |this: &mut Self, text: String, window: &mut Window, cx: &mut gpui::Context<Self>| {
            this.input.update(cx, |state, cx| state.insert(text, window, cx));
            this.refresh_slash(cx);
            cx.notify();
        };
        match action {
            PlusAction::AddFile => self.pick_files(window, cx),
            PlusAction::Issue(identifier) => insert(self, crate::picker::search_list::typeahead_insert(&identifier), window, cx),
            PlusAction::Prompt(id) => {
                let team_id = self.ref_team_id(cx);
                let prompt = team_id
                    .and_then(|team_id| crate::queries::team_prompts(cx, &team_id).0.iter().find(|p| p.id == id).map(slash_commands::SlashPrompt::from));
                let Some(prompt) = prompt else { return };
                let view = cx.entity().downgrade();
                let at_caret: Rc<dyn Fn(String, &mut Window, &mut App)> = Rc::new(move |text: String, window: &mut Window, cx: &mut App| {
                    let _ = view.update(cx, |this, cx| {
                        this.input.update(cx, |state, cx| state.insert(text, window, cx));
                        this.refresh_slash(cx);
                        cx.notify();
                    });
                });
                crate::picker::search_list::insert_prompt_body(prompt, at_caret, window, cx);
            }
            PlusAction::Device(id) => {
                if let Some(device) = self.editor_device.as_ref() {
                    let on_pick = device.on_pick.clone();
                    on_pick(id, window, cx);
                }
            }
            PlusAction::Account(profile_id) => {
                if let Some((context, targets)) = self.composer_account_switch(cx) {
                    if targets.iter().any(|target| target.profile_id == profile_id && target.pickable()) {
                        crate::account_switch::switch_to(context.session_id, context.local, profile_id, window, cx);
                    }
                } else if let Some(runner) = self.editor_runner.as_ref() {
                    if let Some(option) = runner.menu.accounts.iter().find(|option| option.account_option_key() == profile_id).cloned() {
                        let on_account = runner.on_account.clone();
                        on_account(option, window, cx);
                    }
                }
            }
            PlusAction::McpServer(id) => {
                self.pick_mcp_server(&id, window, cx);
            }
            PlusAction::McpServers => {
                self.mcp_picker_open = true;
                cx.notify();
            }
            PlusAction::ComputerUse => {
                self.toggle_agent_computer_use(cx);
                cx.notify();
            }
            PlusAction::Model(value) => {
                if self.configurable() {
                    Self::configure(
                        cx.entity().downgrade(),
                        api::sessions::ConfigureInput { session_id: self.session_id.to_string(), model: Some(value), ..Default::default() },
                        cx,
                    );
                } else if let Some(runner) = self.editor_runner.as_ref() {
                    let on_model = runner.on_model.clone();
                    on_model(value, window, cx);
                }
            }
        }
    }
}

#[cfg(test)]
thread_local! {
    /// Every composer event the view handled, in order (tests).
    pub(crate) static DISPATCHED: RefCell<Vec<ComposerEvent>> = const { RefCell::new(Vec::new()) };
}

#[cfg(test)]
impl SteerSessionView {
    /// Test aid: the composer's document.
    pub(crate) fn composer_document(&self) -> Option<Entity<SurfaceView>> {
        self.composer_doc.view().cloned()
    }

    /// Test aid: THE draft.
    pub(crate) fn composer_draft(&self, cx: &App) -> String {
        self.input.read(cx).value().to_string()
    }

    /// Test aid: the staged files' count.
    pub(crate) fn composer_files(&self) -> usize {
        self.pending_images.len()
    }

    /// Test aid: opens the "+" Menu (and its item `item`).
    pub(crate) fn open_composer_plus(&self, item: Option<usize>, window: &mut Window, cx: &mut App) -> bool {
        self.composer_doc.open_plus(item, window, cx)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn command(name: &str, hint: &str) -> SlashItem {
        SlashItem::Command(slash_commands::MenuCommand { name: name.into(), description: format!("{name} it"), arg_hint: hint.into(), confirm: false })
    }

    /// THE `/` menu's rows have the document's shape (the one eDE's
    /// `slash_menu` binds), the highlight on its row.
    #[test]
    fn the_slash_rows_are_the_documents_menu() {
        let items = vec![
            command("compact", ""),
            command("effort", "<level>"),
            SlashItem::Prompt(slash_commands::SlashPrompt { id: "p1".into(), name: "Triage".into(), icon: None }),
        ];
        let menu = slash_rows(&items, 1);
        assert_eq!(menu["open"], true);
        let rows = menu["rows"].as_array().unwrap();
        assert_eq!(rows[0], domain::chat_document::plain_row(json!({"key": "command:compact", "command": "/compact", "description": "compact it", "hint": "", "icon": null, "insert": "/compact", "prompt": "", "selected": false})));
        assert_eq!(rows[1]["insert"], "/effort ", "an argument leaves room to type it");
        assert_eq!(rows[1]["selected"], true);
        assert_eq!(rows[2], domain::chat_document::plain_row(json!({"key": "prompt:p1", "command": "", "description": "Triage", "hint": "", "icon": domain::chat_document::PROMPT_ICON, "insert": "", "prompt": "p1", "selected": false})));
        assert_eq!(slash_rows(&[], 0), json!({"open": false, "rows": []}));
        // The same keys as eDE's menu rows.
        let ede = domain::chat_document::slash_menu("/", Some("claude"), &[]);
        let keys = |row: &Value| row.as_object().unwrap().keys().filter(|k| *k != "selected").cloned().collect::<Vec<_>>();
        assert_eq!(keys(&ede["rows"][0]), keys(&rows[0]));
    }

    /// Every composer action the document fires lands on its handler.
    #[test]
    fn the_documents_actions_map_onto_the_handlers() {
        let event = |args: Value| composer_event(&args);
        assert_eq!(event(json!({"action": "draft", "text": "hi"})), Some(ComposerEvent::Draft("hi".into())));
        assert_eq!(event(json!({"action": "send", "text": "hi"})), Some(ComposerEvent::Send("hi".into())));
        assert_eq!(event(json!({"action": "stop"})), Some(ComposerEvent::Stop));
        assert_eq!(event(json!({"action": "slash", "insert": "/compact", "prompt": ""})), Some(ComposerEvent::Pick { insert: "/compact".into(), prompt: String::new() }));
        assert_eq!(event(json!({"action": "key", "key": "ArrowDown"})), Some(ComposerEvent::Key("ArrowDown".into())));
        assert_eq!(event(json!({"action": "attach"})), Some(ComposerEvent::Attach { pasted: false }));
        assert_eq!(event(json!({"action": "attach", "files": [{"name": "image.png"}]})), Some(ComposerEvent::Attach { pasted: true }));
        assert_eq!(event(json!({"action": "unattach", "key": "3"})), Some(ComposerEvent::Unattach("3".into())));
        assert_eq!(event(json!({"action": "plus", "value": "add-file"})), Some(ComposerEvent::Plus(PlusAction::AddFile)));
        assert_eq!(event(json!({"action": "reply", "messageId": "m1", "replyId": "yes"})), Some(ComposerEvent::Reply { message_id: "m1".into(), reply_id: "yes".into() }));
        assert_eq!(event(json!({"action": "dismissReplies", "messageId": "m1"})), Some(ComposerEvent::DismissReplies("m1".into())));
        assert_eq!(event(json!({"action": "nope"})), None);
        assert_eq!(event(json!({})), None);
    }

    /// A "+" pick names its row and entry (composer-menu.json's ids).
    #[test]
    fn a_plus_pick_names_its_row_and_entry() {
        assert_eq!(plus_action("add-file"), Some(PlusAction::AddFile));
        assert_eq!(plus_action("implement-issue:EXP-12"), Some(PlusAction::Issue("EXP-12".into())));
        assert_eq!(plus_action("prompts:p1"), Some(PlusAction::Prompt("p1".into())));
        assert_eq!(plus_action("teams:t1"), None, "the scope pill picks the teams (#EXP-2249)");
        assert_eq!(plus_action("device:d1"), Some(PlusAction::Device("d1".into())));
        assert_eq!(plus_action("account:claude:work"), Some(PlusAction::Account("claude:work".into())), "only the first : splits");
        assert_eq!(plus_action("model:opus"), Some(PlusAction::Model("opus".into())));
        assert_eq!(plus_action("model"), None, "a submenu row itself picks nothing");
        // #EXP-1793: the MCP servers row opens THE composer MCP picker.
        assert_eq!(plus_action("mcp-servers"), Some(PlusAction::McpServers));
        assert_eq!(plus_action("mcp-servers:s1"), Some(PlusAction::McpServer("s1".into())));
        assert_eq!(plus_action("ultracode"), None, "#EXP-2306: no Ultracode row");
    }

    /// The strip: the staged files (a picture for an image, the glyph for
    /// a file); #EXP-2321: no team chips.
    #[test]
    fn the_strip_holds_the_files() {
        let files = [
            StripFile { key: 1, filename: "shot.png", content_type: "image/png", bytes: &[1, 2, 3], is_file: false },
            StripFile { key: 2, filename: "log.txt", content_type: "text/plain", bytes: &[4], is_file: true },
        ];
        let strip = strip(&files);
        assert_eq!(strip["open"], true);
        let items = strip["items"].as_array().unwrap();
        assert_eq!(items.len(), 2);
        assert_eq!(items[0]["image"], "data:image/png;base64,AQID");
        assert_eq!(items[0]["icon"], "image");
        assert_eq!(items[1], json!({"key": "2", "label": "log.txt", "image": "", "icon": "file"}));
        assert_eq!(super::strip(&[]), json!({"open": false, "items": []}));
        assert_eq!(strip_key("7"), Some(7));
        assert_eq!(strip_key("team:t1"), None);
    }

    /// The footer is the chat document's own `chat_footer` (its Composer,
    /// the "+" Menu and the ring in its slots), in the band's box.
    #[test]
    fn the_footer_is_the_chat_documents() {
        let doc = document();
        let tree = uicore_gpui::inline::root_json(&doc).unwrap();
        assert_eq!(tree["id"], "chat_footer");
        assert!(tree["style"].get("maxWidth").is_none());
        let text = tree.to_string();
        for id in [COMPOSER, PLUS, RING, "chat_slash", "chat_files", "chat_replies"] {
            assert!(text.contains(&format!("\"id\":\"{id}\"")), "{id}");
        }
    }

    /// #EXP-2382 ANSWER MODE: THE answering chip sits above the field (the
    /// Composer's `above` slot, over the strip): the `ui-edit` glyph, the
    /// line, the X `copy.leaveAnswer` firing `leaveAnswer`; drawn only while
    /// `/chatAnswer/open`.
    #[test]
    fn the_answering_chip_sits_above_the_field() {
        let doc = document();
        let tree = uicore_gpui::inline::root_json(&doc).unwrap();
        let text = tree.to_string();
        assert!(text.contains(&format!("\"id\":\"{ANSWERING}\"")));
        let chip = answering_chip();
        assert_eq!(chip["visible"], json!({"@path": "/chatAnswer/open"}));
        assert_eq!(chip["children"][0]["props"]["name"], "ui-edit");
        assert_eq!(chip["children"][1]["props"]["text"], json!({"@path": "/chatAnswer/label"}));
        assert_eq!(chip["children"][1]["props"]["lines"], 1);
        let leave = &chip["children"][2];
        assert_eq!(leave["props"]["label"], domain::decision_card::DECISION_CARD.copy.leave_answer.as_str());
        let context = leave["on"]["press"]["event"]["context"].clone();
        assert_eq!(composer_event(&context), Some(ComposerEvent::LeaveAnswer));
        assert!(crate::icons::registry::concept_by_name("ui-edit").is_some());
    }

    /// #EDE-65 lane T: the "+" rows carry the IDE's captions and marks.
    #[test]
    fn an_account_row_carries_its_mark_badge_and_usage_card() {
        let preview = limits_preview(&coding::AccountLimits { five_hour: Some(0.4), week: 0.95, model: None });
        let rows = preview["root"]["children"].as_array().unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0]["children"][1]["props"]["value"], 40.0);
        assert_eq!(rows[1]["children"][1]["props"]["tone"], "danger");
        assert_eq!(agent_mark(coding::CodingAgent::Claude), "brand-claude");
        assert_eq!(status_glyph(domain::IssueStatus::InReview), ("status-in-review", "success"));
        assert_eq!(tone_token("neutral"), "mutedForeground");
        assert!(status_rank(domain::IssueStatus::InProgress) < status_rank(domain::IssueStatus::Backlog));
        assert_eq!((issue_number("APP-12"), issue_number("APP-3") < issue_number("APP-12")), (12, true));
    }

    /// #EDE-65 lane T: the IDE card's look and rules through existing genUI:
    /// the FLAT Composer, the "+" (24 px, Tooltip `Add`, inert while a send
    /// is in flight), the `/` menu floating over the card (a Popover anchored
    /// on the composer, never in the column), the quick replies wrapping.
    #[test]
    fn the_footer_draws_the_ide_card() {
        fn node<'a>(tree: &'a Value, id: &str) -> Option<&'a Value> {
            match tree {
                Value::Object(map) if map.get("id").and_then(Value::as_str) == Some(id) => Some(tree),
                Value::Object(map) => map.values().find_map(|v| node(v, id)),
                Value::Array(items) => items.iter().find_map(|v| node(v, id)),
                _ => None,
            }
        }
        let doc = document();
        let tree = uicore_gpui::inline::root_json(&doc).unwrap();
        let composer = node(&tree, COMPOSER).expect("the composer");
        assert_eq!(composer["props"]["layout"], "flat");
        let tip = node(&tree, "chat_plus_tip").expect("the + tooltip");
        assert_eq!(tip["component"], "Tooltip");
        assert_eq!(tip["props"]["content"], crate::chat_screen::PLUS_TOOLTIP);
        let plus = node(tip, "chat_plus_button").expect("the + button");
        // The Tooltip wraps the Menu: its trigger is the Button itself (a
        // press opens it).
        assert_eq!(node(tip, "chat_plus").expect("the + Menu")["children"][0]["id"], "chat_plus_button");
        assert_eq!(plus["props"]["disabled"], json!({"@path": "/chatting/composer/sending"}));
        assert_eq!((plus["props"]["size"].as_str(), plus["props"]["tone"].as_str()), (Some("icon-xs"), Some("muted")));
        let popover = node(&tree, "chat_slash_popover").expect("the / menu's popover");
        assert_eq!(popover["component"], "Popover");
        assert_eq!(popover["props"]["anchor"], COMPOSER);
        assert_eq!(popover["props"]["side"], "top");
        assert_eq!(popover["props"]["matchAnchorWidth"], true);
        assert_eq!(popover["props"]["open"], json!({"@path": "/chatMenu/open"}));
        assert!(node(popover, "chat_slash").is_some());
        // #EXP-2382: the answering chip over the strip in the `above` slot.
        let above = composer["slots"]["above"].clone();
        assert_eq!(above["children"][0]["id"], ANSWERING);
        let strip = above["children"][1].clone();
        assert_eq!((strip["id"].as_str(), strip["style"]["flexWrap"].as_str()), (Some("chat_files"), Some("wrap")));
        let picture = node(&strip, "chat_file_image").expect("the picture tile");
        assert_eq!((picture["style"]["width"].as_i64(), picture["style"]["height"].as_i64()), (Some(48), Some(48)));
        let replies = node(&tree, "chat_reply_list").expect("the replies");
        assert_eq!(replies["style"]["flexWrap"], "wrap");
        assert_eq!(replies["style"]["gap"], 5.25);
    }
}

/// #PERF-4: the composer documents (re)built, for the frame guard.
#[cfg(test)]
thread_local! {
    pub(crate) static COMPOSER_VIEWS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// #EDE-65 lane T: the "+" menu's Implement issue rows: every open issue of
/// the team (`searchable` filters), the status glyph in its tone, the mono
/// id, the title.
///
/// #PERF-4: the composer builds its "+" rows every frame (an animating
/// working mark draws at display rate), and these were a snapshot of every
/// team issue each time; now once per change of what they read.
fn implement_issue_items(team_id: &str, cx: &App) -> Vec<ChatPlusItem> {
    type Key = (String, gpui::EntityId, [u64; 5]);
    thread_local! {
        static MEMO: std::cell::RefCell<Option<(Key, std::time::Instant, Vec<ChatPlusItem>)>> = const { std::cell::RefCell::new(None) };
    }
    /// #PERF-22: a busy team writes PRs (their checks) every few seconds,
    /// and each write re-listed every open issue in every open composer's
    /// frame: an issues write re-lists at once, a status, board or PR write
    /// at most this often (a picker's PR marks a few seconds old are fine).
    const RELIST_EVERY: std::time::Duration = std::time::Duration::from_secs(5);
    let Some(store) = sync::Store::try_global(cx) else { return Vec::new() };
    let c = store.collections();
    let key: Key = (
        team_id.to_string(),
        c.issues.entity_id(),
        [
            c.issues.read(cx).revision(),
            c.issue_statuses.read(cx).revision(),
            c.boards.read(cx).revision(),
            c.pull_requests.read(cx).revision(),
            c.pull_request_issues.read(cx).revision(),
        ],
    );
    let hit = MEMO.with(|memo| {
        memo.borrow()
            .as_ref()
            .filter(|(at, listed, _)| *at == key || (at.0 == key.0 && at.1 == key.1 && at.2[0] == key.2[0] && listed.elapsed() < RELIST_EVERY))
            .map(|(_, _, items)| items.clone())
    });
    if let Some(items) = hit {
        return items;
    }
    let items: Vec<ChatPlusItem> = crate::picker::issue_picker::snapshot_rows(cx, team_id, &Default::default())
        .into_iter()
        .map(|row| {
            let (icon, tone) = status_glyph(row.status);
            ChatPlusItem { label: row.title, value: row.identifier.clone(), identifier: Some(row.identifier), icon: Some(icon.into()), icon_color: Some(format!("$color.{}", tone_token(tone))), ..Default::default() }
        })
        .collect();
    MEMO.with(|memo| *memo.borrow_mut() = Some((key, std::time::Instant::now(), items.clone())));
    items
}

#[cfg(test)]
mod perf_tests {
    use serde_json::json;

    fn seed<T: sync::ShapeRow + serde::de::DeserializeOwned>(collection: &gpui::Entity<sync::Collection<T>>, rows: serde_json::Value, cx: &mut gpui::App) {
        collection.update(cx, |c, cx| {
            for row in rows.as_array().unwrap() {
                let row: T = serde_json::from_value(row.clone()).unwrap();
                c.seed(row.key(), row);
            }
            cx.notify();
        });
    }

    /// #PERF-4: the "+" menu's issue rows are derived once per change of
    /// the issues they show, and follow every such change.
    #[gpui::test]
    fn implement_issue_rows_follow_the_issues(cx: &mut gpui::TestAppContext) {
        cx.update(|cx| {
            let store = sync::Store::open(cx, None, None);
            cx.set_global(store);
            let c = sync::Store::global(cx).collections().clone();
            seed(&c.boards, json!([{"id": "b1", "team_id": "t1", "name": "App", "slug": "app", "prefix": "APP"}]), cx);
            seed(&c.issues, json!([{"id": "i1", "board_id": "b1", "number": 1, "identifier": "APP-1", "title": "One", "status": "backlog"}]), cx);
        });
        let labels = |cx: &mut gpui::TestAppContext| cx.update(|cx| super::implement_issue_items("t1", cx).into_iter().map(|item| item.label).collect::<Vec<_>>());
        assert_eq!(labels(cx), ["One"]);
        // Read again: the memo answers the same rows.
        assert_eq!(labels(cx), ["One"]);
        cx.update(|cx| {
            let c = sync::Store::global(cx).collections().clone();
            seed(&c.issues, json!([
                {"id": "i1", "board_id": "b1", "number": 1, "identifier": "APP-1", "title": "Renamed", "status": "backlog"},
                {"id": "i2", "board_id": "b1", "number": 2, "identifier": "APP-2", "title": "Two", "status": "in_progress"},
                {"id": "i3", "board_id": "b1", "number": 3, "identifier": "APP-3", "title": "Shipped", "status": "done"}
            ]), cx);
        });
        assert_eq!(labels(cx), ["Renamed", "Two"]);
        assert!(cx.update(|cx| super::implement_issue_items("t2", cx)).is_empty());
    }
}

#[cfg(test)]
#[path = "steer_teams_live_tests.rs"]
mod teams_live_tests;

// ---------------------------------------------------------------------------
// #EXP-2382 ANSWER MODE (decision-card.json `$comment`, its first paragraph)
// ---------------------------------------------------------------------------

/// THE composer typing a waiting card's answer field: what it answers, the
/// chip's label, and the chat's own draft and strip set aside until it
/// leaves (restored untouched).
pub(crate) struct AnswerMode {
    pub(crate) message_id: String,
    pub(crate) key: String,
    pub(crate) label: String,
    saved_draft: String,
    saved_images: crate::composer_images::PendingImages,
}

impl SteerSessionView {
    /// The band's side, once per frame (`asks` = its waiting cards, `front`
    /// = the open one): a tap row's request for a card it holds brings that
    /// card to the front and enters answer mode; the answered card gone,
    /// folded, behind another or no longer answerable leaves it.
    pub(crate) fn answer_band(&mut self, asks: &[&str], front: Option<&str>, window: &mut Window, cx: &mut gpui::Context<Self>) {
        let may = self.may_message;
        if let Some(request) = crate::answer_mode::take_request(|id| may && asks.contains(&id), cx) {
            if front != Some(request.message_id.as_str()) {
                crate::decision_card::bring_front(&request.message_id, cx);
            }
            cx.defer_in(window, move |this, window, cx| this.enter_answer(request, window, cx));
            return;
        }
        let Some(mode) = self.answer_mode.as_ref() else { return };
        let gone = front != Some(mode.message_id.as_str()) || !may || crate::session_chat::answering(&mode.message_id, cx);
        if gone {
            cx.defer_in(window, |this, window, cx| this.leave_answer(window, cx));
        }
    }

    /// Enter answer mode for the request's field: the chat's draft and strip
    /// set aside, the field's draft (+ the key that started it) and the
    /// card's strip in the composer, focused, its caret at the end.
    pub(crate) fn enter_answer(&mut self, request: crate::answer_mode::AnswerRequest, window: &mut Window, cx: &mut gpui::Context<Self>) {
        let crate::answer_mode::AnswerRequest { message_id, key, typed } = request;
        if self.answer_mode.as_ref().is_some_and(|mode| mode.message_id == message_id && mode.key == key) {
            if let Some(typed) = typed {
                let text = format!("{}{typed}", self.input.read(cx).value());
                mirror_draft(&self.input, text.clone(), window, cx);
                self.composer_doc.assign_draft(text.clone(), Some(text.len()), cx);
            }
            self.focus_answer_field(window, cx);
            return;
        }
        self.leave_answer(window, cx);
        let Some((row, _)) = self.band_asks().into_iter().find(|(row, _)| row.id() == message_id) else { return };
        if crate::plan_card::draft(&message_id, cx).is_none() {
            return;
        }
        let label = crate::decision_card::answer_label(&row, &key, cx);
        let text = format!("{}{}", crate::plan_card::field_text(&message_id, &key, cx), typed.unwrap_or_default());
        let saved_draft = self.input.read(cx).value().to_string();
        let card_images = std::mem::take(&mut crate::plan_card::draft_mut(&message_id, cx).attachments);
        let saved_images = std::mem::replace(&mut self.pending_images, card_images);
        mirror_draft(&self.input, text.clone(), window, cx);
        self.composer_doc.assign_draft(text.clone(), Some(text.len()), cx);
        crate::plan_card::set_field_text(&message_id, &key, &text, window, cx);
        self.slash = None;
        crate::answer_mode::set_active(&message_id, &key, cx.entity().downgrade(), cx);
        self.answer_mode = Some(AnswerMode { message_id, key, label, saved_draft, saved_images });
        self.focus_answer_field(window, cx);
        cx.notify();
    }

    fn focus_answer_field(&self, window: &mut Window, cx: &mut gpui::Context<Self>) {
        if let Some(focus) = self.composer_doc.field_focus(cx) {
            window.focus(&focus, cx);
        }
    }

    /// Leave answer mode: the text stays the card's draft (its tap row shows
    /// it), the strip goes back to the card, the chat's draft and strip come
    /// back untouched.
    pub(crate) fn leave_answer(&mut self, window: &mut Window, cx: &mut gpui::Context<Self>) {
        let Some(mode) = self.answer_mode.take() else { return };
        let text = self.input.read(cx).value().to_string();
        crate::plan_card::set_field_text(&mode.message_id, &mode.key, &text, window, cx);
        let staged = std::mem::replace(&mut self.pending_images, mode.saved_images);
        if crate::plan_card::draft(&mode.message_id, cx).is_some() {
            crate::plan_card::draft_mut(&mode.message_id, cx).attachments = staged;
        }
        crate::answer_mode::clear_active(&mode.message_id, cx);
        mirror_draft(&self.input, mode.saved_draft.clone(), window, cx);
        self.draft_seen = mode.saved_draft.clone();
        self.composer_doc.assign_draft(mode.saved_draft, None, cx);
        cx.notify();
    }

    /// The field's text into the card's draft, once per frame while
    /// answering (the card's picks, Review and the tap row read it).
    fn sync_answer_field(&mut self, window: &mut Window, cx: &mut gpui::Context<Self>) {
        let Some(mode) = self.answer_mode.as_ref() else { return };
        let (id, key) = (mode.message_id.clone(), mode.key.clone());
        let text = self.input.read(cx).value().to_string();
        if crate::plan_card::field_text(&id, &key, cx) != text {
            crate::plan_card::set_field_text(&id, &key, &text, window, cx);
            cx.refresh_windows();
        }
    }

    /// SEND in answer mode (the send button, Enter): a question card = Send
    /// answer (picks + text + the strip); a plan question = keep the text,
    /// Next; Review's notes = keep the text, leave.
    fn send_answer(&mut self, window: &mut Window, cx: &mut gpui::Context<Self>) {
        let Some(mode) = self.answer_mode.as_ref() else { return };
        let (id, key) = (mode.message_id.clone(), mode.key.clone());
        let Some((row, _)) = self.band_asks().into_iter().find(|(row, _)| row.id() == id) else {
            self.leave_answer(window, cx);
            return;
        };
        self.sync_answer_field(window, cx);
        use crate::decision_card::AnswerSend;
        match crate::decision_card::answer_send(&row, &key) {
            AnswerSend::Answer => {
                let labels = crate::plan_card::question_answer(
                    &crate::plan_card::picks(&id, crate::plan_card::QUESTION_KEY, cx),
                    &crate::plan_card::custom_text(&id, crate::plan_card::QUESTION_KEY, cx),
                    matches!(row, domain::session_tree::SessionChatRow::Question { multi: true, .. }),
                );
                let domain::session_tree::SessionChatRow::Question { options, multi, custom, .. } = &row else { return };
                if crate::plan_card::question_issue(options, *multi, *custom, &labels).is_some() {
                    // Not yet answerable: the field keeps what it holds.
                    self.composer_doc.submitted = true;
                    return;
                }
                self.composer_doc.submitted = true;
                self.leave_answer(window, cx);
                crate::decision_card::send_question(&row, window, cx);
            }
            AnswerSend::Next => {
                self.composer_doc.submitted = true;
                self.leave_answer(window, cx);
                crate::decision_card::step_next(&row, cx);
            }
            AnswerSend::Keep => {
                self.composer_doc.submitted = true;
                self.leave_answer(window, cx);
            }
        }
    }
}
