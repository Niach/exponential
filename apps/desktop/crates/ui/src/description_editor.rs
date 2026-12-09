//! The §4.5 editor-seam filler (masterplan-v3 §4.5 / P3 integration step):
//! adapts the WYSIWYG description editor onto [`crate::issue_detail`]'s
//! [`DescriptionEditor`] trait and installs the factory at bootstrap, so the
//! issue-detail description edits through the real editor instead of the
//! read-only fallback.

use std::rc::Rc;

use gpui::{App, AppContext as _, Entity, IntoElement as _, Window};
use sync::Store;

use crate::issue_detail::{
    install_description_editor, DescriptionEditor, DescriptionEditorParams,
};
use crate::navigation::{navigate, Screen};
use crate::queries;

/// Install the [`DescriptionEditorFactory`] (call once from `ui::init`,
/// before any window opens).
///
/// EXP-261: the description surface is the vendored WYSIWYG editor
/// ([`crate::wysiwyg::WysiwygDescription`]).
pub(crate) fn install(cx: &mut App) {
    install_description_editor(
        cx,
        Rc::new(|params, window, cx| {
            Rc::new(WysiwygSeamEditor::build(params, window, cx)) as Rc<dyn DescriptionEditor>
        }),
    );
}

/// Build a configured [`crate::wysiwyg::WysiwygDescription`] entity — the
/// one constructor shared by the detail seam, the New
/// issue page and the sub-issue composer so transport, autocomplete and pill
/// wiring never diverge.
pub(crate) fn build_wysiwyg_editor(
    team_id: Option<String>,
    upload_issue: Option<String>,
    placeholder: &str,
    initial_markdown: &str,
    on_save: Option<crate::wysiwyg::OnSave>,
    window: &mut Window,
    cx: &mut App,
) -> Entity<crate::wysiwyg::WysiwygDescription> {
    let placeholder = placeholder.to_string();
    let initial = initial_markdown.to_string();
    cx.new(|cx| {
        crate::wysiwyg::WysiwygDescription::new(
            team_id,
            upload_issue,
            &placeholder,
            &initial,
            on_save,
            window,
            cx,
        )
    })
}

/// The WYSIWYG adapter behind the detail-view seam. Unlike the classic block-editor adapter it replaced
/// there is no markdown mirror cell: the vendored editor communicates via
/// `cx.emit`/subscriptions delivered AFTER its own update completes, so
/// reading the entity from the save hook can never double-borrow.
struct WysiwygSeamEditor {
    editor: Entity<crate::wysiwyg::WysiwygDescription>,
}

impl WysiwygSeamEditor {
    fn build(params: &DescriptionEditorParams, window: &mut Window, cx: &mut App) -> Self {
        let team_id = queries::issue_team_id(cx, &params.issue_id);
        let editor = build_wysiwyg_editor(
            team_id,
            Some(params.issue_id.clone()),
            &params.placeholder,
            &params.initial_markdown,
            // Save-on-blur (web `handleDescriptionBlur`); the detail view
            // dedupes unchanged saves against `last_saved_description`.
            Some(params.on_save.clone()),
            window,
            cx,
        );
        // EXP-335: the rail's attach button routes non-inline-image picks
        // to the detail view's Files-section upload flow.
        // EXP-1247: the rail's "Attach file" uploads every pick as a FILE;
        // a drop's non-image files keep the legacy routing.
        let on_attach = params.on_attach_files.clone();
        editor.update(cx, |editor, _| {
            let on_drop = on_attach.clone();
            editor.set_attach_handler(Rc::new(move |paths, window, cx| {
                on_drop(paths, false, window, cx)
            }));
            editor.set_attach_as_file_handler(Rc::new(move |paths, window, cx| {
                on_attach(paths, true, window, cx)
            }));
        });
        Self { editor }
    }
}

impl DescriptionEditor for WysiwygSeamEditor {
    fn set_markdown(&self, markdown: &str, window: &mut Window, cx: &mut App) {
        self.editor.update(cx, |editor, cx| {
            editor.set_markdown(markdown, window, cx);
        });
    }

    fn markdown(&self, cx: &App) -> String {
        self.editor.read(cx).markdown(cx)
    }

    fn is_focused(&self, window: &Window, cx: &App) -> bool {
        self.editor.read(cx).is_focused(window, cx)
    }

    fn element(&self, _window: &mut Window, _cx: &mut App) -> gpui::AnyElement {
        self.editor.clone().into_any_element()
    }

    fn focus(&self, window: &mut Window, cx: &mut App) {
        self.editor
            .update(cx, |editor, cx| editor.focus(window, cx));
    }

    // EXP-261: the vendored editor tracks real edits via its revision
    // counter, so the flush path can tell "user typed" apart from "the
    // serializer normalized the loaded bytes".
    fn set_scroll_handle(&self, handle: gpui::ScrollHandle, cx: &mut App) {
        self.editor
            .update(cx, |editor, cx| editor.set_scroll_handle(handle, cx));
    }

    fn mount_all(&self, cx: &mut App) {
        self.editor.update(cx, |editor, cx| editor.mount_all(cx));
    }

    fn is_dirty(&self, cx: &App) -> bool {
        self.editor.read(cx).is_dirty(cx)
    }

    fn mark_clean(&self, cx: &mut App) {
        self.editor.update(cx, |editor, cx| editor.mark_clean(cx));
    }
}

/// Resolve a `#IDENT` pill click against the synced issues of a team and
/// open it ([`open_issue_pill`], §4.5 "clicking navigates to that issue's
/// detail").
pub(crate) fn open_issue_by_identifier(
    team_id: &str,
    identifier: &str,
    window: &mut Window,
    cx: &mut App,
) {
    if let Some(issue_id) = issue_id_by_identifier(team_id, identifier, cx) {
        open_issue_pill(issue_id, window, cx);
    }
}

/// EXP-1347 (session-chat.json): where a tapped issue pill lands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum IssuePillTarget {
    /// The issue is one of the open chat's issue tabs: select that tab
    /// (never leaving the chat).
    ChatTab,
    /// A top (IDE) tab already holds the issue: focus it.
    ExistingTab,
    /// Open a new top tab.
    NewTab,
}

/// EXP-1347: the pill decision (pure). `chat_issue_ids` = the issue tabs of
/// the chat the pill was tapped inside (empty outside a chat);
/// `existing_tab` = a top tab already holds the issue.
pub(crate) fn issue_pill_target(chat_issue_ids: &[String], issue_id: &str, existing_tab: bool) -> IssuePillTarget {
    if chat_issue_ids.iter().any(|id| id == issue_id) {
        IssuePillTarget::ChatTab
    } else if existing_tab {
        IssuePillTarget::ExistingTab
    } else {
        IssuePillTarget::NewTab
    }
}

/// EXP-1347: open an issue pill's issue. Inside a chat (the window shows
/// `Screen::Chat`, or a session of a chat in place: its Conversation, an
/// embedded session view, a card, the issue child) an issue of THAT chat
/// selects its chat tab; else an existing top tab holding it is focused;
/// else a new top tab opens. Deferred: the click may land inside an update
/// of a view this touches.
pub(crate) fn open_issue_pill(issue_id: String, window: &mut Window, cx: &mut App) {
    window.defer(cx, move |window, cx| {
        let screen = Screen::IssueDetail { issue_id: issue_id.clone() };
        let Some(panel) = crate::screens::screens_for_window(window, cx) else {
            navigate(window, cx, screen);
            return;
        };
        let nav = crate::navigation::nav_for_window(window, cx);
        let root = match crate::navigation::resolved_screen(&nav, cx) {
            Some(Screen::Chat { session_id }) => Some(session_id),
            Some(Screen::Session { session_id }) => crate::screens::in_place_root(&session_id, cx),
            _ => None,
        };
        let chat = root.and_then(|root| panel.read(cx).chat_view(&root));
        let chat_ids = chat
            .as_ref()
            .map(|chat| chat.read(cx).issue_tab_ids())
            .unwrap_or_default();
        let existing = panel.read(cx).has_tab(&screen);
        match (issue_pill_target(&chat_ids, &issue_id, existing), chat) {
            (IssuePillTarget::ChatTab, Some(chat)) => chat.update(cx, |chat, cx| {
                chat.open_issue_tab(issue_id, window, cx);
            }),
            (IssuePillTarget::ExistingTab, _) => panel.update(cx, |panel, cx| panel.open_screen(screen, window, cx)),
            _ => navigate(window, cx, screen),
        }
    });
}

/// EXP-760: the lookup half of [`open_issue_by_identifier`] — the row id a
/// `#IDENT` token names inside `team_id`, or `None` when nothing with that
/// identifier has synced. The hover preview needs the id without navigating.
pub(crate) fn issue_id_by_identifier(
    team_id: &str,
    identifier: &str,
    cx: &App,
) -> Option<String> {
    // #EXP-2079 (`assistant.chatTeams` (1)): over a chat teams key, the
    // first team's issue wins a clash. #EXP-2278 (issue-ref-menu.json): the
    // pool is every member team, `team_id`'s first, then sidebar order.
    let collections = Store::global(cx).collections();
    let boards = collections.boards.read(cx);
    let pool = crate::picker::search_list::issue_ref_pool_key(team_id, cx);
    collections
        .issue_refs_in_team(&pool, cx)
        .into_iter()
        .filter(|issue| issue.identifier.eq_ignore_ascii_case(identifier))
        .min_by_key(|issue| {
            boards
                .get(&issue.board_id)
                .and_then(|board| domain::agent_settings::chat_teams_rank(&pool, &board.team_id))
        })
        .map(|issue| issue.id.clone())
}

#[cfg(test)]
mod pill_tests {
    use super::*;

    /// EXP-1347: a chat's own issue selects its tab; otherwise an open
    /// top tab is focused; otherwise a new tab opens.
    #[test]
    fn issue_pill_prefers_the_chat_tab_then_an_open_tab() {
        let chat = vec!["i1".to_string(), "i2".to_string()];
        assert_eq!(issue_pill_target(&chat, "i2", true), IssuePillTarget::ChatTab);
        assert_eq!(issue_pill_target(&chat, "i2", false), IssuePillTarget::ChatTab);
        assert_eq!(issue_pill_target(&chat, "i3", true), IssuePillTarget::ExistingTab);
        assert_eq!(issue_pill_target(&chat, "i3", false), IssuePillTarget::NewTab);
        assert_eq!(issue_pill_target(&[], "i1", true), IssuePillTarget::ExistingTab);
        assert_eq!(issue_pill_target(&[], "i1", false), IssuePillTarget::NewTab);
    }
}
