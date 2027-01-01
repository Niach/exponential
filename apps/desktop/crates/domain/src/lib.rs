//! `domain` — canonical enum values + row structs (masterplan-v3 §3.1).
//!
//! `src/contract.generated.rs` (emitted from `@exp/domain-contract`, COMMITTED)
//! carries the canonical enum value lists and per-value consts. This crate
//! layers on top (§5.1/§5.5):
//!
//! * [`enums`] — typed enums with tolerant-unknown deserialization + the
//!   board display orders (locked to the generated contract by test);
//! * [`rows`] — the 25 hand-written shape row structs mirroring
//!   `packages/db-schema`, hydrated from the sync store's snake_case JSON
//!   (EXP-1294: the session tree `SessionRow` + messages + pull requests);
//! * [`hydrate`] — the tolerant `string → native` serde helpers (§5.5 — NOT
//!   `BoolFromInt`; Electric booleans surface in many forms);
//! * [`options`] — the status/priority icon+color option tables mirroring
//!   `apps/web/src/lib/domain.ts` (§4.7; presentation as data — glyph names +
//!   color tokens — so this crate stays gpui-free);
//! * [`statuses`] — EXP-314 per-team custom statuses: category, tint, glyph
//!   (the pie-clock parity table) and the resolve chain every surface renders
//!   through;
//! * [`board`] — `apps/web/src/lib/board-view.ts` grouping/sorting;
//! * [`relations`] — EXP-736 relation picks, per-side labels and the two
//!   timeline phrases (locked to the generated contract's label slices);
//! * [`relations_view`] — EXP-1097's issue-detail relations view (the
//!   "Sub-issue of" line, the Sub-issues section, one foldable band per side),
//!   byte-locked ×4 by `fixtures/issue-relations-view.json`;
//! * [`pr_stack`]: the `pull_requests` base edge and the bottom-up chain
//!   (web `lib/pr-stack.ts`'s twin);
//! * [`pr_graph`]: blockers + batch + stack for ONE subject, the model
//!   behind the work header's related-work badge and its overlay;
//! * [`session_results`] — EXP-879 the Guide reader (`sessions.guide`): the
//!   tolerant reader, the topic grouping and the tile geometry (web
//!   `lib/session-results.ts`'s twin);
//! * [`session_tree`] — EXP-1294: the session card, the chat
//!   screen, the Chats page and the rail's Agents, byte-locked ×4 by
//!   `fixtures/{session-card,session-chat,chat-list}.json`;
//! * [`message_session`] — #EXP-1730: a message belongs to its own session
//!   (`messages.session_id`), byte-locked ×4 by
//!   `fixtures/message-session.json`;
//! * [`session_title`] / [`session_kind`] — EXP-1341: THE display title of
//!   any session and the kind traits (`persistent`, `triggers`) every
//!   behaviour branches on, byte-locked ×4 by
//!   `fixtures/{session-title,session-kind}.json`;
//! * [`agent_settings`] — EXP-1294 Team settings → Agents (trigger summary,
//!   form validation), byte-locked ×4 by `fixtures/agent-settings.json`;
//! * [`tree_guides`] — EXP-965 `guides_for`: the elbow/tee/pass-through
//!   connector a nested list draws over that nesting, ×4;
//! * [`issue_nesting`] — EXP-980 `nest_issue_rows`: sub-issues follow their
//!   parent in EVERY issue list, byte-locked ×4 by
//!   `packages/domain-contract/fixtures/issue-nesting.json`;
//! * [`issue_graph`] — EXP-980's `blocks` graph (per-row counts, a picked
//!   set's outside blockers, the laid-out mini-graph), byte-locked ×4 by
//!   `fixtures/issue-graph.json`;
//! * [`issue_rail`] — EXP-998's blocks RAIL: the git-graph lanes an issue
//!   list draws between its visible rows (web `lib/issue-rail.ts` twin);
//! * [`placeholder_status`] — EXP-630's roster badge: which members are
//!   "invited, not joined" (and whether their link still works) read off the
//!   synced invites (web `lib/placeholder-status.ts`'s twin);
//! * [`image_message`] — the steer/start image-message shape (EXP-511/825),
//!   `lib/steer-image-message.ts`'s byte-identical twin;
//! * [`issue_estimate`] — EXP-630 story points on the TEAM's scale (labels,
//!   picker ladder, the `estimate_changed` phrase), byte-locked ×4 by
//!   `fixtures/issue-estimate.json`;
//! * [`issue_draft`] — EXP-1170's New issue page copy + autosave cadence,
//!   locked ×4 by `fixtures/issue-draft.json`;
//! * [`issue_search`] — EXP-892's ONE issue-search engine (rank + server-hit
//!   merge), byte-locked ×4 by
//!   `packages/domain-contract/fixtures/issue-search.json`;
//! * [`issue_search_phrase`] — #NEW-133's DE+EN phrase grammar (a sentence →
//!   the structured query), byte-locked ×4 by `fixtures/issue-search-phrase.json`;
//! * [`issue_search_translation`] — #NEW-136's model fallback, its pure half
//!   (when the row shows, the ONE prompt, the sanitizer), byte-locked by
//!   `fixtures/issue-search-translation.json`;
//! * [`diff`] — EXP-895's ONE diff model + parser (`git diff`, bare steer
//!   sections, GitHub patches), byte-locked ×4 by
//!   `packages/domain-contract/fixtures/diff/`;
//! * [`diff_tree`] — EXP-916's file TREE beside a Changes surface (compact
//!   folders, dirs before files, the flat query result), byte-locked ×4 by
//!   `fixtures/diff/tree.json`;
//! * [`edit_card`] — EXP-916's edited-files card and the ONE rule that decides
//!   which tool calls form it, byte-locked ×4 by
//!   `fixtures/feed/edit-cards.json`;
//! * [`activity_fold`] — EXP-900's READ-TIME activity fold (a run of same
//!   actor/field/issue changes collapses to its net effect; "Show all" on the
//!   timeline header returns the raw rows, EXP-468), byte-locked ×4 by
//!   `fixtures/activity-fold.json`;
//! * [`entity_preview`] — EXP-920's entity-chip rule over a settled
//!   Exponential tool row's `preview.refs` (icon concept, noun, clamped
//!   label, `list` grouping), byte-locked ×4 by `fixtures/entity-chip.json`;
//! * [`inbox_route`] — #EXP-1456: where an inbox row / toast opens (issue,
//!   session, nothing) and where a session opens (agent page, chat,
//!   session), byte-locked ×4 by `fixtures/inbox-route.json`;
//! * [`notification_delivery`] — #EXP-1815: a notification's thread, where
//!   it shows (nothing, the toast, the OS), when it clears and the source
//!   switches, byte-locked ×4 by `fixtures/notification-delivery.json`;
//! * [`chat_row_action`] — #EXP-1464: what a conversation's session row
//!   does when tapped (expand into its card, open, nothing), byte-locked ×4
//!   by `fixtures/chat-row-action.json`;
//! * [`find_in_chat`] — #EDE-129: find in chat (the `…` entry, the query,
//!   the stops, counter, steps, landing, status line, keys), byte-locked ×4
//!   by `fixtures/find-in-chat.json`;
//! * [`search_list`] — #EDE-99: the global search's Chats section (sections,
//!   chat rows, a pick, find in chat's start), byte-locked ×4 by
//!   `fixtures/search-list.json`;
//! * [`app_link`] — EXP-1188: what a clicked markdown link in agent prose
//!   opens (issue | run in-app, another instance page, external, ignored),
//!   byte-locked ×4 by `fixtures/app-link.json`.
//!
//! gpui-free — headless-testable.

/// #EXP-2444: a fixture the RUNTIME reads (copy, testIds, limits, tables).
/// The desktop gets the whole file; an Android or iOS build (or a host build
/// with `DOMAIN_SLIM_FIXTURES=1`) gets build.rs's slim copy, which keeps only
/// the top-level keys its `RUNTIME_KEYS` lists. Tests read their cases from
/// the full file (`whole_fixture`), never from this const.
macro_rules! runtime_fixture {
    ($vis:vis const $name:ident = $file:literal;) => {
        #[cfg(domain_slim_fixtures)]
        $vis const $name: &str = include_str!(concat!(env!("OUT_DIR"), "/slim/", $file));
        #[cfg(not(domain_slim_fixtures))]
        $vis const $name: &str =
            include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../../../packages/domain-contract/fixtures/", $file));
    };
}

pub mod action_error;
// #ARC-66: the ARC skill a spoken turn carries (`messages.via = arc`).
pub mod arc_skill;
pub mod emoji;
// #EXP-2547: the list's text rules hand-scanned (no regex on the phones).
pub mod plain_text;
pub mod slash_menu;
pub mod typeahead;
pub mod contract {
    include!("contract.generated.rs");
}

pub mod activity_fold;
// THE ask cards' words (titles, plan options, a chat's waiting cards), fixture-locked ×4.
pub mod ask_dock;
// EXP-1294: Team settings → Agents (trigger summary, validation), fixture-locked ×4.
pub mod agent_settings;
// VAPP-110: Exponential apps (slugify, version label, list order), fixture-locked ×4.
pub mod appearance;
pub mod apps;
/// VAPP-201: the team time zone app hosts read dates in.
pub mod team_zone;
/// #EXP-1645: the team mark + team image.
pub mod team_image;
/// #EXP-2767: team slug + board slug/prefix renames and their aliases, fixture-locked ×4.
pub mod renames;
/// #EXP-2298: the team-setup flow (first run, New team, join), fixture-locked ×4.
pub mod team_setup;
/// #FEED-328: what Leave team drops locally, and where it lands.
pub mod team_leave;
/// #EXP-1947: Copy image + which picture sources load, fixture-locked ×4.
pub mod held_gone;
pub mod image_actions;
// VAPP-120: typed host actions (`exponential.<noun>.<op>`), fixture-locked ×4.
pub mod app_actions;
// VAPP-121: an app as one JSON file (export name + file), fixture-locked ×4.
pub mod app_export;
pub mod app_templates;
// VAPP-122: app records (the `records:<kind>` query + value), fixture-locked ×4.
pub mod app_records;
// VAPP-241: an app's public links (states, caps, Guest, the Settings row), fixture-locked ×4.
pub mod app_share;
// VAPP-119: the `exp:` binding sources (issues, boards, members, sessions,
// comments, attachments), fixture-locked ×4.
pub mod app_sources;
// EXP-1188: what a clicked link in agent prose opens, fixture-locked ×4.
pub mod app_link;
// #EXP-2742: THE one tokenizer of inline references (#IDENT, @email, ~/…, app
// URLs) and their chips, fixture-locked ×4 (inline-refs.json).
pub mod inline_refs;
pub mod board;
// Chat 58cb32df: Chats (menus, dividers, the surface card's reply rule), fixture-locked ×4.
pub mod chats;
pub mod chat_express;
// #EDE-65 lane O: the session tree's chat rows as the shared uicore chat document's (eDE + the IDE).
pub mod chat_document;
pub mod client_version;
// EXP-1121: the Start coding readiness checklist, fixture-locked ×4.
pub mod coding_readiness;
// #EXP-2362: cloud devices (cloud-device.json), fixture-locked ×4.
pub mod cloud_device;
/// S-3: the New-chat composer's agent picker row (composer-home.json `agentRow`).
pub mod composer_agent_row;
pub mod composer_context_row;
// #FEED-219: every composer's synced draft, fixture-locked ×4.
pub mod composer_draft;
// #EXP-2696: THE New composer (new-composer.json), fixture-locked ×4.
pub mod new_composer;
// #EXP-1841: THE composer's attachment strip + `[Image #N]` placeholders, fixture-locked ×4.
pub mod composer_attachments;
// EXP-1537: what a send leaves in THE composer, fixture-locked ×4.
pub mod composer_send;
// EXP-1162: the detail chrome (title collapse + edge strips), fixture-locked ×4.
pub mod detail_chrome;
// #EXP-2231: the sandbox for shared team devices (device-sandbox.json).
pub mod device_sandbox;
// #EXP-2305: a device's Teams section (device-sharing.json).
pub mod device_sharing;
pub mod agent_accounts;
// #ARC-44: those rows from the `devices` shape, for the ARC phone app.
pub mod device_computers;
pub mod devices_list;
pub mod diff;
pub mod diff_tree;
pub mod diff_viewed;
// N-12: THE Dock (the cards over the composer, the pile, auto-open), fixture-locked ×4.
pub mod dock;
/// #EXP-2443: THE "Waiting on" view (waits.json).
pub mod waits;
pub mod edit_card;
// #NEW-146: THE elicitation card (a third-party MCP server asks), fixture-locked ×4.
pub mod elicitation_card;
pub mod entity_preview;
pub mod enums;
pub mod guide_viewer;
pub mod hydrate;
pub mod image_message;
// #EXP-1456: where an inbox row (and its toast) opens, fixture-locked ×4.
pub mod inbox_route;
// #EXP-1815: where a notification shows, when it clears, who mutes it, fixture-locked ×4.
pub mod notification_actions;
pub mod notification_delivery;
pub mod issue_draft;
pub mod issue_estimate;
// #EXP-2628: Status / Priority / Estimate as THE genUI Select's props, fixture-locked ×4.
pub mod issue_property_select;
pub mod issue_graph;
pub mod issue_move;
pub mod issue_nesting;
pub mod issue_rail;
// #EXP-1797: the team's issue trash (caption, pills, sweep rule), fixture-locked ×4.
pub mod issue_trash;
/// Row timestamps as UTC milliseconds (both spellings the shapes deliver).
pub mod instant;
// #EXP-2278: the `#` issue ref menu over every member team, fixture-locked ×4.
pub mod issue_ref_menu;
pub mod issue_search;
pub mod issue_signal;
pub mod issue_search_phrase;
// #NEW-136: the model fallback's pure half (wants, prompt, sanitizer).
pub mod issue_search_translation;
// EXP-1248: THE list item (geometry, PR node states), fixture-locked ×4.
pub mod list_item;
// #EXP-1730: messages are keyed by their own session, fixture-locked ×4.
pub mod message_session;
// #FEED-237: a person's own message bubble (delivery mark, outbox, menu), fixture-locked ×4.
pub mod message_delivery;
pub mod options;
// EXP-1280: THE plan / question card (answer text, issues, uploads, tiles), fixture-locked ×4.
pub mod plan_card;
// #EXP-2740: annotate a picture of an answerable card.
pub mod annotation;
pub mod plan_page;
// #EXP-2293: THE decision card (steps, counter, footer, Review, counts line), fixture-locked ×4.
pub mod decision_card;
// #EXP-1710: the merge train's status pill, `…` rows, stuck row and pr_merge lines (merge-train.json).
pub mod merge_train;
// #EXP-2161: member spaces (member-space.json).
pub mod member_space;
// #FEED-191: every plan and question waiting on the viewer, fixture-locked ×4.
pub mod needs_you;
// #FEED-232: ONE count badge on every nav destination (nav-badges.json).
pub mod nav_badges;
// #FEED-191: a chat tree's results (the session screen's last tab), fixture-locked ×4.
pub mod results_tab;
pub mod placeholder_status;
// #EXP-1611: CI on the chat's PR (Merge pill, Checks submenu), fixture-locked ×4.
pub mod pr_checks;
// #EXP-1804: the CI run page and a device's CI runner section, fixture-locked ×4.
pub mod ci_page;
pub mod code_view;
pub mod ci_run;
/// #EXP-2248: a device's Models block (device-models.json).
pub mod device_models;
/// #EXP-2746: a phone as a runner (phone-runner.json): its agent, models.
pub mod phone_runner;
/// #EXP-2524: a device's genUI model (genui-model.json).
pub mod genui_model;
pub mod model_jobs;
pub mod pr_graph;
pub mod pr_stack;
// EXP-1230: every confirm/choice prompt's words + roles, fixture-locked ×4.
pub mod prompts;
pub mod relations;
// #EXP-1616: THE repo page (PR tree, branches, checks rollup, tabs), fixture-locked ×4.
pub mod repo_page;
// #EXP-1617 E4 part 4: the repo page's Runs tab + CI settings, fixture-locked ×4.
pub mod repo_ci;
// EXP-1097: the issue detail's relations view (parent line, sub-issues, bands).
pub mod relations_view;
pub mod reporter_reply;
pub mod rows;
// EXP-1459: the state of a sealed body, card or title on this install.
pub mod sealed;
// #EXP-2254: THE ScopePicker's model (team / team › board default, options, pill), fixture-locked ×4.
pub mod scope_picker;
// NEW-2: THE schedule picker (cron <-> rows, labels, summary), fixture-locked ×4.
pub mod schedule_picker;
// #EXP-2143 follow-up: "Confirm it's you", the step-up reducer, fixture-locked ×4.
pub mod step_up;
pub mod session_results;
// EXP-1341: ONE session model (kind traits) + THE session title, fixture-locked ×4.
pub mod session_kind;
pub mod session_title;
// #EXP-1732: THE session screen ×4 (tabs per kind, the gear, the beside rule), fixture-locked ×4.
pub mod session_screen;
// #EXP-1832: sidebar folders + drag reorder (sidebar-folders.json), fixture-locked ×4.
// #EXP-2549: THE settings dialog ×4 (settings-nav.json `dialog`).
pub mod settings_dialog;
pub mod settings_dialog_tables;
pub mod sidebar_folders;
// #EXP-2027: the sidebar tree (sidebar-tree.json), fixture-locked ×4.
pub mod sidebar_tree;
// #EXP-2583: a board's Flow page (board-flow.json `viewCases`), fixture-locked ×4.
pub mod board_flow;
// #EXP-2124: one menu table for every sidebar row (sidebar-menus.json), fixture-locked ×4.
pub mod header_actions;
pub mod sidebar_menus;
// EXP-1294: the session tree's views (card, chat, Chats page, Agents), fixture-locked ×4.
pub mod session_tree;
// #EXP-1660: team skills (fixtures/skills.json), fixture-locked ×4.
pub mod skills;
// #EXP-2329: the design system screens (fixtures/design-system-pages.json), fixture-locked ×4.
pub mod design_systems;
// N-12: THE stack geometry (the toasts and the Dock pile), fixture-locked ×4.
pub mod stack;
pub mod statuses;
pub mod tree_guides;
// #VAPP-229: the "via <app>" caption of every row an app caused, fixture-locked ×4.
pub mod via_app;
// #EXP-1561 / #EXP-1562: a question/plan card's state, dismiss, the header's waiting chips, fixture-locked ×4.
pub mod waiting_cards;
// NEW-59: the Work screen picker's options + copy, fixture-locked ×4.
pub mod work_screen;
// #EXP-1464: what a conversation's session rows do (expand / open / none), fixture-locked ×4.
pub mod chat_row_action;
// #EDE-129: find in chat (stops, counter, steps, keys), fixture-locked ×4.
pub mod find_in_chat;
// #EDE-99: global search finds chats (sections, chat rows, pick, start), fixture-locked ×4.
pub mod search_list;
// #EXP-1736: ONE transcript ×4 (senders, groups, gaps, session inputs), fixture-locked ×4.
pub mod transcript_grouping;

pub use enums::{IssuePriority, IssueStatus};
pub use rows::member_fallback_label;
/// #EXP-2370: the weekly limit of the Exponential AI account (weekly-usage.json).
pub mod weekly_usage;

/// The whole `packages/domain-contract/fixtures/<name>`: where a test reads
/// its cases (a `runtime_fixture!` const may be the phones' slim copy).
#[cfg(test)]
pub(crate) fn whole_fixture(name: &str) -> String {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../../packages/domain-contract/fixtures").join(name);
    std::fs::read_to_string(&path).unwrap_or_else(|err| panic!("{}: {err}", path.display()))
}

#[cfg(test)]
mod phone_fixtures {
    /// The slim copies the phones ship must keep every key a spec reads. The
    /// desktop never notices a missing one: `answerAttachmentsCaps` (#EXP-2900)
    /// was missing in build.rs, and the Android chats list failed at the first
    /// chat with a waiting plan or question.
    #[test]
    fn every_spec_parses_the_slim_copy_the_phones_ship() {
        let mut bad: Vec<String> = Vec::new();
        macro_rules! parses {
            ($($file:literal => $spec:ty),+ $(,)?) => {
                $(if let Err(err) = serde_json::from_str::<$spec>(include_str!(concat!(env!("OUT_DIR"), "/slim/", $file))) {
                    bad.push(format!("{}: {err}", $file));
                })+
            };
        }
        parses! {
            "agent-settings.json" => crate::agent_settings::AgentSettingsSpec,
            "annotation.json" => crate::annotation::AnnotationSpec,
            "ask-dock.json" => crate::ask_dock::AskDockSpec,
            "chat-express.json" => crate::chat_express::ChatExpressSpec,
            "chat-list.json" => crate::session_tree::ChatsListSpec,
            "chats.json" => crate::chats::ChatsSpec,
            "dock.json" => crate::dock::DockSpec,
            "merge-train.json" => crate::merge_train::MergeTrainSpec,
            "plan-card.json" => crate::plan_card::PlanCardSpec,
            "plan-card.json" => crate::plan_card::PlanPagesFixture,
            "schedule-picker.json" => crate::schedule_picker::SchedulePickerSpec,
            "session-card.json" => crate::session_tree::SessionCardSpec,
            "session-chat.json" => crate::session_tree::ChatSpec,
            "transcript-grouping.json" => crate::transcript_grouping::Fixture,
        }
        // Read block by block, not as one spec.
        let agents: serde_json::Value = serde_json::from_str(include_str!(concat!(env!("OUT_DIR"), "/slim/agent-settings.json"))).unwrap();
        for key in ["mcpRow", "assistant", "repository", "rotationAccounts", "coordinator", "lead", "voice"] {
            if agents[key].is_null() {
                bad.push(format!("agent-settings.json: missing `{key}`"));
            }
        }
        assert!(bad.is_empty(), "add the missing keys to build.rs RUNTIME_KEYS:\n{}", bad.join("\n"));
    }
}
