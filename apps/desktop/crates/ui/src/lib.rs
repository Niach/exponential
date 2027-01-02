//! `ui` — every gpui view (masterplan-v3 §3.1 / §04).
//!
//! A 1:1 mirror of the web app built out of gpui-component widgets: `sidebar`,
//! `issue_list` (virtualized), `issue_detail`, `markdown_editor` +
//! `mention_popover`, `issue_draft_screen` (the New issue page),
//! `create_board`/`create_team`, `inbox`, `my_issues`, `settings/*`,
//! `account`, `diff_view`. Lands across Phases 1–5.
//!
//! Dependency rule (§3.1): lower crates never depend on `ui` (no back-edges).
//!
//! Phase-3 state: the §4 app shell — [`Shell`] (the `DockArea`) with the
//! non-collapsible [`sidebar`] in the left dock (live team
//! picker + nav rows + board rows), the [`screens`] panel in the center
//! (per-window [`navigation`] routing: board / issue detail / my-issues /
//! inbox / settings / account — §4.2), the virtualized [`issue_list`] core
//! with inline status/priority dropdowns (§4.6), the bottom [`session_bar`]
//! (session + terminal tabs; terminals render fullscreen in the center,
//! EXP-769), per-window `DockAreaState` persistence (§3.3), plus the [`login`]
//! surface + [`session`] wiring (the §5 state machine: the shell renders
//! login whenever the session is not `Synced`). The Phase-2 [`debug_board`]
//! stays reachable behind `EXP_DEV_BOARD=1`.

mod account_switch;
pub mod background;
pub mod quit_reason;
mod ci_runner_host;
mod call_view;
// #EXP-1958: taps on sealed replies / suggestions cards.
mod card_taps;
mod action_error;
mod annotator;
mod answer_attachments;
// EXP-1252: moving a live session to another device (the session composer's Device pin).
mod device_merge;
mod device_move;
mod agent_login;
mod agent_login_outcome;
mod action_run;
mod actions;
mod agent_screen;
// #EXP-1837: THE Assistant FAB + widget (agent-settings.json `assistant.fab`).
mod assistant_fab;
// THE ask dock (waiting question/plan cards in the composer's slot), ask-dock.json ×4.
mod dock;
mod app_badge;
pub mod appearance;
mod app_title_bar;
mod attachment_markdown_preview;
mod attachments_row;
mod trigger_dialog;
mod trigger_editor;
// NEW-2: THE schedule picker rows (schedule-picker.json ×4).
mod schedule_fields;
mod board;
mod font_warm;
mod lag_load;
mod lazy_rows;
mod board_form;
mod changelog;
// EXP-772: the Chat page — one centred prompt box, one row of pickers.
mod chat_launch;
// Session 58cb32df: the chat and agent menus (Stop, Delete, Compact, New conversation).
mod chat_actions;
mod chat_list;
mod chat_tab_transcript;
mod chat_window;
mod chat_screen;
mod duty_cycle;
mod tab_probe;
pub mod coding_flow;
// EXP-1121: the "Ready to code?" checklist behind Start coding.
mod coding_readiness;
mod coding_selects;
mod comment_attachments;
mod comments;
mod composer;
mod computer_indicator;
mod composer_dialog;
mod composer_drafts;
// #EXP-2696: THE New composer's pieces (new-composer.json).
mod new_composer;
mod composer_images;
mod commit_graph;
mod context_layout;
mod controls;
// #EXP-2696 follow-up: THE genUI Tabs every app tab bar hosts.
mod genui_tabs;
mod create_board_dialog;
mod create_team_dialog;
mod debug_board;
mod dev_ready;
pub mod diagnostics;
mod description_editor;
mod emoji;
mod empty_state_copy;
mod entity_chip;
mod entity_preview;
// VAPP-90: the Exponential UI kitchen-sink dev screen.
mod exponential_ui_screen;
// EXP-1654: the sample pictures the specimen hosts paint.
mod specimen_pictures;
// VAPP-91: the IDE as an Exponential UI host.
mod app_outbox;
mod exponential_ui_host;
mod express_view;
pub use app_outbox::install_record_outbox;
pub use app_badge::set_app_id as set_app_badge_id;
// VAPP-110: the Apps page, one app's editor, the New app / Rename form.
mod app_export_dialog;
// VAPP-228: the Data tab's CSV import dialog.
mod app_csv_import_dialog;
// VAPP-178: the editor's Data tab (records browser + form).
mod app_data_tab;
mod app_import_dialog;
mod app_screen;
// #VAPP-324: a synced app read as format 7 (projection + engine runs).
mod app_express;
// The phone bottom bar's capsule + tab cell (the app preview's Phone frame).
mod phone_bar;
mod apps_view;
mod emoji_picker;
pub mod diff;
mod diff_pane;
// EXP-862: the dragged-chrome prefs file ({data_dir}/ui-prefs.json).
mod ui_prefs;
mod file_picker;
mod feedback;
mod file_tree;
mod file_viewer;
mod getting_started;
mod github_connect;
mod held_gone;
mod home_greeting;
mod icons;
mod image_actions;
mod image_preview;
mod inbox;
pub mod issue_detail;
mod issue_files;
mod issue_graph;
mod issue_header;
mod issue_list;
mod issue_move;
mod issue_rail;
mod issue_chip;
mod issue_composer;
mod sent_issue;
mod issue_draft;
mod issue_draft_screen;
mod draft_editor;
mod issue_preview;
mod issue_relations;
mod join_team;
mod launch_options;
pub mod licenses;
mod links;
mod login;
mod device_readiness;
mod cloud_device;
mod device_sandbox;
mod device_settings;
mod device_page;
mod device_signed_out;
mod new_item_page;

mod device_setup;
mod drafts;
mod drafts_view;
mod device_sync;
// #EDE-293: offline = reconnect, wedged or broken = restart.
pub mod connection_watchdog;
mod machines;
// #EXP-2161: members' Assistants on a shared device (member-space.json).
mod member_spaces;
mod media_tile;
mod tall_image;
mod scope_pill;
mod composer_context_row;
// #EXP-2625 / #EXP-2628: THE genUI Select's desktop host (own trigger, under a chip, at the pointer).
mod select_host;
// #EXP-2628: an issue's Status / Priority / Estimate through THE genUI Select.
mod property_select;
mod teams_pick;
#[cfg(target_os = "macos")]
pub mod macos_blur;
mod macos_window;
pub mod markdown;
mod mention_input;
mod menu_window;
#[cfg(test)]
mod ci_run_menu_tests;
#[cfg(test)]
mod overlay_anchor_tests;
#[cfg(test)]
mod pointer_menu_live_tests;
#[cfg(test)]
mod dock_sheet_area_tests;
#[cfg(test)]
mod caret_tests;
#[cfg(test)]
mod overlay_layer_tests;
#[cfg(test)]
mod assistant_fab_live_tests;
mod wysiwyg;
mod native_dialog;
mod navigation;
mod oauth;
mod onboarding;
/// #EXP-2298: the team-setup flow (first run, New team, join).
mod team_setup;
pub mod os_notifications;
/// NEW-57: the consent dialog and start/stop (the meeting host itself is
/// `etalk_gpui::meeting`).
mod meeting_mode;
/// #EXP-1422: Exponential as eTalk's host (the tray, push to talk, the
/// overlay, the call UI, spoken replies and meeting mode live in `etalk-gpui`).
pub mod talk_host;
mod pickers;
// EXP-1029: the shared picker API (primitive + typed pickers, EXP-1021).
mod picker;
mod plan_card;
// #EXP-2329: THE THEMED RENDER (a genUI surface in a design system's theme).
mod themed_surface;
// #EXP-2293: THE decision card over the composer (decision-card.json).
mod decision_card;
// #NEW-146: THE elicitation card (a third-party MCP server asks).
mod elicitation_card;
mod plan_page;
// #EXP-1493: THE Outline + THE Mosaic (the plan page's low-level pieces).
mod outline;
mod mosaic;
// Session 58cb32df: the transcript's surface card + command dividers.
mod surface_card;
// #FEED-191: the session screen's Results tab body + THE PR review pane.
mod results_tab;
// #FEED-191: the Needs you page + its rail entry's rows.
mod needs_you;
mod issue_signals;
// #FEED-191: the rail header's Inbox popover.
mod inbox_popover;
mod pr_diff;
mod pr_graph;
mod pr_merge;
mod seen_head;
// #EXP-1611: CI on the chat's PR (Checks submenu, failing-merge confirm).
mod pr_checks;
// #EXP-1804: the CI run page and a device's CI runner section (genUI documents).
mod ci_page;
mod board_flow;
mod ci_run;
// #EXP-2248: a device's Models block (device-models.json; the pure view is
// `domain::device_models`).
pub mod device_lanes;
pub mod device_models;
// #EXP-2302: the owner's private `ui` models + the peer list.
mod private_models;
// EXP-1248: THE pull-request row + the stack rail (web pr-row.tsx).
mod pr_rows;
mod queries;
mod repo_resolver;
mod repo_scope;
mod reset;
mod resize_edge;
// EXP-746: the ONE agent-run row (EXP-1294: the rail's Running rows).
mod run_rows;
mod scope_picker;
mod screens;
mod scroll_pane;
mod search_sheet;
mod session;
mod session_holder;
/// #EDE-227: eDE's component and the session bus.
pub mod ede_component;
/// #EDE-237: eDE mode's page windows (the session bus is unix-only;
/// elsewhere a no-op twin keeps the call sites compiling).
#[cfg(unix)]
pub mod ede_windows;
#[cfg(not(unix))]
#[path = "ede_windows_stub.rs"]
pub mod ede_windows;
/// #EDE-258: the start menu's feeds over the session bus (Linux: eDE's).
#[cfg(target_os = "linux")]
pub mod ede_feeds;
#[cfg(target_os = "linux")]
pub(crate) mod ede_chat;
#[cfg(target_os = "linux")]
pub(crate) mod ede_chat_express;
/// #EDE-361: THE New composer as eDE's shell draws it (the page `new`).
#[cfg(target_os = "linux")]
pub(crate) mod ede_composer;
#[cfg(target_os = "linux")]
pub(crate) mod ede_chat_work;
/// #EDE-363: diffs in eDE's shell documents as genUI `Diff`s.
#[cfg(target_os = "linux")]
pub(crate) mod ede_diff;
/// #EDE-363: an issue and a board as eDE's shell draws them.
#[cfg(target_os = "linux")]
pub(crate) mod ede_issue;
#[cfg(target_os = "linux")]
pub(crate) mod ede_board;
/// #EDE-362: THE Chats list and Needs you as eDE's shell draws them.
#[cfg(target_os = "linux")]
pub(crate) mod ede_chats;
#[cfg(target_os = "linux")]
pub(crate) mod ede_needs_you;
/// #EDE-239: the taskbar's session area (the sidebar's Active band).
#[cfg(target_os = "linux")]
pub(crate) mod ede_sessions;
/// #EDE-359: the app's genUI pages eDE's shell draws, over the session bus.
#[cfg(target_os = "linux")]
pub(crate) mod ede_docs;
/// #EDE-267: the voice tray over the session bus (eDE's status icon).
#[cfg(target_os = "linux")]
pub(crate) mod ede_voice;
// #EXP-2939: what runs on this computer, for arcOS' device popup.
pub mod ede_computer;
#[cfg(target_os = "linux")]
pub mod session_bus;
/// #EXP-2939: the app's side of the computer's one tray.
pub mod tray_host;
mod session_extras;
mod session_bar;
mod session_data;
/// #EXP-2443: THE "Waiting on" sheet (waits.json) as a genUI document.
mod session_waits;
// #FEED-237: a session composer's outbox (persisted, WhatsApp-style bubbles).
mod session_outbox;
mod snapshot_writer;
mod session_pickup;
mod session_registry;
mod session_results;
mod session_rows;
mod session_screen;
mod settings;
mod sidebar;
// EXP-1192: the slide-swap state machine (left column + second sidebar).
mod slide_swap;
mod slash_commands;
mod surface;
mod tab_state;
mod source_control;
mod steer_viewer;
// #EDE-105: the chat store (every chat on disk, its search index).
mod chat_store;
mod chat_teams;
mod transcript_rows;
// EXP-965: the nested lists' connector lines.
mod tree_guides;
// EXP-1294: the chat screen and the Chats page.
mod session_chat;
// #EXP-1561 / #EXP-1562: a waiting card's ×, the dismissed line, the strip's waiting chips.
mod waiting_cards;
mod chats_view;
mod chat_rows;
mod work_card;
mod script_card;
// EXP-1324: THE Trace + THE CodeBlock.
mod trace;
mod code_block;
// EXP-1005: the account-rotation wall beat.
mod account_rotation_host;
pub mod steer_wiring;
pub mod enet_wiring;
// #EXP-1950: install approval (Needs you's rows, the waiting state).
mod install_approval;
mod local_app_hooks;
mod local_app_screen;
mod local_apps;
// EXP-1459: sealed session content (open at ingest, seal sends + answers).
pub mod sealing;
mod sealed_files;
// EXP-1259 / #EXP-1779: the dev-only specimen screens behind the desktop
// captures (`EXP_DEV_SCREEN=specimen:<id>`); reachable from no menu.
mod specimens;
// EXP-837: the window-level disarm for a stuck text-selection drag.
mod text_selection_guard;
mod worktree_prune;
mod trunk_sync;
mod timeline;
mod toast;
mod title_bar;
mod undock;
mod usage_bar;
mod usage_sheet;
mod weekly_usage;
mod work_header;
mod agent_account_actions;
mod undocked_terminal;
mod update;
// #EDE-293: eDE's component from the package restarts onto the package's upgrades.
#[cfg(target_os = "linux")]
mod package_update;
mod user_avatar;
mod window_frame;
mod window_hooks;
mod window_tab;
#[cfg(target_os = "linux")]
mod x11_dialog_type;
pub mod window_size;
mod shell;
mod shell_regions;
mod local_desktops;
/// The platform text system for headless test contexts. On macOS it is
/// built alone: gpui-pre creates `MacPlatform` only on the process main
/// thread, and libtest runs tests on worker threads.
#[cfg(test)]
pub(crate) fn test_text_system() -> std::sync::Arc<dyn gpui::PlatformTextSystem> {
    #[cfg(target_os = "macos")]
    {
        std::sync::Arc::new(gpui_apple::AppleTextSystem::new())
    }
    #[cfg(not(target_os = "macos"))]
    {
        gpui_platform::current_platform(true).text_system()
    }
}

#[cfg(test)]
mod alert_gallery;
#[cfg(test)]
mod transcript_bench;
#[cfg(test)]
mod shell_bench;
#[cfg(test)]
mod rail_bench;
#[cfg(test)]
mod real_data_bench;
#[cfg(test)]
mod hang_bench;
#[cfg(test)]
mod lag_bench;
#[cfg(test)]
mod test_home;
#[cfg(test)]
mod repo_page_bench;
#[cfg(test)]
pub(crate) mod span_clock;
#[cfg(test)]
mod settings_bench;
/// #EXP-1488: the accessible-name rules (eui-gpui's `tests/accessible_names.rs`),
/// compiled here too so the desktop job's lib tests run them on every IDE change.
#[cfg(test)]
#[path = "../../eui-gpui/tests/accessible_names.rs"]
mod accessible_names;
#[cfg(test)]
mod picker_bench;
#[cfg(test)]
mod ci_bench;
#[cfg(test)]
mod composer_bench;

pub use actions::*;
pub use icons::ExpIcon;
pub use navigation::{navigate, Screen};
pub use oauth::handle_open_urls;
pub use dev_ready::install_dev_ready_probe;
pub use update::check_for_updates;
pub use session::{follow_expired_sign_ins, 
    bootstrap as bootstrap_session, sign_out_active, upgrade_required_handler, AuthContext,
};
pub use reset::finish as finish_reset;
pub use session_holder::follow_accounts;
pub use session_registry::install_end_observer as install_session_end_observer;
pub use shell::Shell;
pub use exponential_ui_host::icon_path as genui_icon_path;
pub use window_hooks::{relaunch_as, resident_device, set_open_shell_window_hook, set_resident_device, set_tray_only, set_window_opened_hook, take_session_device, QUIT_MODE};

use gpui::{App, AppContext as _};
use gpui_component::dock::{panel_handle, register_panel};

/// Register the panel-name → constructor registry entries (§3.3:
/// "`DockArea::load(state)` reconstructs panels by name") and the App-global
/// navigation action handlers (§4.2). Must run once at bootstrap, after
/// `gpui_component::init(cx)` and before any window opens.
pub fn init(cx: &mut App) {
    eui_gpui::view::init(cx);
    // #EXP-2700: Tab walks the window's tab stops with nothing focused.
    window_tab::init(cx);
    // #LOGS-6: the fonts an issue page shapes load off the main thread.
    font_warm::warm(cx);
    // Session 58cb32df: every motion token honours the OS's Reduce Motion.
    #[cfg(target_os = "macos")]
    theme::motion::set_reduce_motion_probe(macos_reduce_motion);
    // VAPP-90: the SDK's generic controls read the IDE's token values.
    eui_gpui::chrome::install(cx, controls::ide_chrome().clone());
    // #EXP-1938: the quit is ours, never gpui's (`window_hooks::QUIT_MODE`).
    window_hooks::init(cx);
    navigation::init(cx);
    navigation::start_dev_tour(cx);
    // #EXP-2555: the lag rig's own-background load (dev only, env-gated).
    lag_load::start(cx);
    // #FEED-237: the outbox's unacked entries go out again on start.
    session_outbox::init(cx);
    // EXP-105: quit-time sweep ending every `sessions` row this process
    // launched — without it a closed IDE ghosts the "coding now" badge on
    // every client until the server staleness sweep catches it.
    coding_flow::install_quit_hook(cx);
    // #FEED-329: a previous run that ended without a quit is named.
    quit_reason::note_start();
    // EXP-65 multi-window undock: the observable registry the screens panel
    // and session bar filter against.
    undock::init(cx);
    // EXP-1196: the always-on-top "an agent is driving this computer" pill.
    computer_indicator::init(cx);
    // EXP-284: native dialog windows — Escape/Enter bindings + the
    // dialog-window → opener registry every dialog opens through.
    native_dialog::init(cx);
    settings::dialog::init(cx);
    // #VAPP-318: format 7 apps installed on this device from a file.
    local_apps::LocalApps::init(cx);
    // §4.5 seam: the issue-detail description edits through the vendored
    // WYSIWYG editor (EXP-261; factory installed before any window can
    // render a detail). The block editor stays for the comment composer.
    description_editor::install(cx);
    // EXP-261: the vendored editor's key bindings (its own action set,
    // scoped to the "WysiwygMarkdownEditor" key context so they can never
    // shadow the classic block editor's bindings).
    cx.bind_keys(gpui_markdown_editor::default_key_bindings());
    // ⌘K quick-open (§4.2 IssueSearchSheet): global OpenSearch handler +
    // keybinding.
    search_sheet::init(cx);
    // (The EXP-48 J/K issue-switcher bindings were removed in EXP-268 —
    // bare-letter shortcuts kept eating typed letters in editors.)
    // Bulk select: cmd-a/ctrl-a select-all +
    // escape clear, scoped to the issue list's key context.
    issue_list::init(cx);
    chats_view::init(cx);
    // Create-flow dialog actions (§4.2): NewBoard (sidebar `+`), CreateTeam
    // (team picker). EXP-1170: NewIssue opens the New issue PAGE — its
    // handler lives with the other navigations (`navigation::init`).
    create_board_dialog::init(cx);
    create_team_dialog::init(cx);
    // §4.2 accept-invite fallback: "Join team…" in the footer account
    // menu (the exponential://invite/<token> deep link routes through oauth.rs).
    join_team::init(cx);
    register_panel(cx, screens::PANEL_NAME, |_, window, cx| {
        panel_handle(cx.new(|cx| screens::ScreensPanel::new(window, cx)))
    });
    // Session bar (EXP-769): the cmd-t/cmd-w/ctrl-tab keybindings scoped to
    // the terminal screen.
    session_bar::init(cx);
    scope_pill::init(cx);
    // EXP-71: shadow Root's window-wide tab/shift-tab focus-cycle bindings
    // inside the terminal so they reach the PTY (shift+tab = Claude modes).
    terminal::init(cx);
    register_panel(cx, debug_board::PANEL_NAME, |_, window, cx| {
        panel_handle(cx.new(|cx| debug_board::DebugBoardPanel::new(window, cx)))
    });
}

/// macOS System Settings → Accessibility → Display → Reduce motion
/// (`NSWorkspace.accessibilityDisplayShouldReduceMotion`), the probe behind
/// `theme::motion::reduce_motion`.
#[cfg(target_os = "macos")]
fn macos_reduce_motion() -> bool {
    use cocoa::base::{id, BOOL, NO};
    use objc::{class, msg_send, sel, sel_impl};
    // SAFETY: a class method and a BOOL property read on the shared
    // workspace, no ownership taken.
    unsafe {
        let workspace: id = msg_send![class!(NSWorkspace), sharedWorkspace];
        let reduced: BOOL = msg_send![workspace, accessibilityDisplayShouldReduceMotion];
        reduced != NO
    }
}

/// #EXP-2427: every genUI surface of the desktop app is on the WIDE form
/// factor (Danny: desktop keeps 32/14), so a narrow pane or card never
/// matches `@media (form-factor: phone)`; an editor's phone frame still sets
/// its own. Call once at startup.
pub fn genui_wide_form_factor() {
    eui_core::conditions::set_default_form_factor(Some(eui_core::conditions::FormFactor::Wide));
}
