# `domain-ffi`: the shared domain core on the phones

#EXP-2444, phase P4a of #EXP-2408. `crates/domain` behind UniFFI (namespace
`domain_ffi`, Swift module `ExponentialDomainFFI`, Kotlin
`at.exponential.domain.ffi`), linked into the apps' one library,
[`exponential-mobile-ffi`](../exponential-mobile-ffi). The desktop keeps
calling `domain` directly.

This step exports the CI page group, mirroring the hand ports' public API so
P4b (Android) and P4c (iOS) are call-site swaps:

| module | exports | replaces |
|---|---|---|
| `ci_page` | `ci_page_*`: run list and day groups, Needs you, Running now, the merge queue, runners, tab counts, badge, run context, copy | iOS `CiPage` (+ `CiPageQueue`, `CiPageOverview`), Android `CiPage` |
| `ci_run` | `ci_run_*` (job rows, chips, steps, log view, actions, fix prompt, link) and `runner_*` (settings, options, notice, onboarding) | iOS/Android `CiRun` + `RunnerSettings` |
| `code_view` | `code_view_screen`, `code_commits_tree` (genUI trees as JSON) and the pure rules (`code_*`) | iOS `CodeView`, Android `CodeView` |
| `diff` | `diff_*`: parse, patch, pull file, totals, merge, labels, render, file tree | iOS/Android `Diff` + `DiffTree` |

#EXP-2493 (P5a) adds the settings group, Android first (iOS in P5b):

| module | exports | replaces |
|---|---|---|
| `agent_settings` | `agent_settings_spec` (the page's copy, fields, Assistant presets, MCP / Lead rows, the voice block, read once) and `agent_*`: trigger texts, Check in, the form, Account, Runs on, Model, MCP value, the agents' and members' orders, the chat teams, an agent's voice, the wake phrases | Android: the trigger texts and `AgentWake` (the rest stays Kotlin, below) |
| `dock` | `dock_spec`, `dock_rows`, `dock_layout` (ids in, the band out), `dock_auto_open`, `dock_suggestion_sources`, the chat Queue probe (`dock_chat_*`) | Android: `Dock.dockRows` |
| `prompts` | `prompts_render` (one request enum per builder), `prompts_specs`, `prompts_destructive_tool` | none on Android yet (below) |

No JSON crosses (#EXP-2480): a stored trigger is a `DcAgentTrigger`, an
agent a `DcAgentRef`, a voice a `DcAgentVoice`. Orders come back as INDICES
into the caller's list (the platform keeps its own rows, a Check in edit keeps
every stored trigger as it was). What stays on the platform: one-line
predicates a row filter calls per row (`visibleAgent`, `issueActor`, the MCP
row's visibility; a crossing costs more than the rule), the scan over every
synced session (`agentChatOf`, until the session tree moves in P6), the
Android picker's clip-type rule, and copy no fixture holds.

#EXP-2500, the equal-or-faster rule: Android moves a rule only where the
release build on the emulator measured it no slower than its Kotlin port
(#4078 lists every wrapper). The trigger texts, the wake phrases and the Dock's
rows moved (2-6× faster); everything that costs Kotlin under ~8 µs (the
agents' and members' orders, Check in, the form, Account, Runs on, Model,
MCP, voices, chat teams, the Dock's layout and probes, every prompt) stays a
Kotlin port: a crossing plus Rust's allocations cost more than the rule. The
exports stay (fixture-replayed, smoke-tested) for iOS and a later move.

#EXP-2547 (P6a) adds the session tree's Chats list, Android first (iOS in P6b):

| module | exports | replaces |
|---|---|---|
| `session_index` | `session_index_new` / `_drop` (a handle), `session_index_apply` (the synced rows that changed), `session_index_chats` (the list), `session_index_badges` (the Chats tab's badge, every root's row badge) | Android: `SessionTree.partitionChats` + the Chats model's wait / word / wall per row, `Chats.chatList`, `SessionTree.chatsNavBadge`, `Chats.rowBadges` (now `ChatsIndex`) |

The index holds the rows the list reads (sessions, their issue links and the
issues they name, every session's digest, the viewer's read marks, the pull
requests, the members' and devices' names) and is fed only what changed. A
digest crosses as the synced `sessions.digest` cell verbatim (the text Room
holds; parsed once per change on the core's side); nothing else is JSON. A
list answer names, per row, the caller's previous row it equals (`keep`) or a
fresh row, so a minute tick or a one-row change crosses that row alone. The
index is a HANDLE (`i64`), not a UniFFI object: an object's methods ride
UniFFI's JNA path on Android, the top-level exports ride `DcFast`.

#EXP-2553 (P6b): iOS too. ExpCore's `ChatsIndex` replaces `Chats.chatList`,
`NavBadges.chatsBadge`, the row badges and the Chats rows' wait and wall
(`SessionListsModel`, off the main thread; a sealed digest entry is opened on
the Swift side first, `ChatsIndex.digestText`). Release on the simulator
(`ChatsIndexPerfTests`, median µs, port → core): 1× (200 sessions / 1,000
messages) cold 7,752 → 944, a message 4,080 → 445, a status 3,551 → 431, a
minute tick 3,068 → 27, badges 751 → 193; 5× cold 58,158 → 4,706, a message
12,434 → 2,841, a status 12,581 → 2,605, a tick 8,447 → 97, badges 3,723 →
1,157. `SessionTree.partitionChats` stays Swift (the iPad rail, Home's
Running band and the sidebar read its groups).

#EXP-2562 (P7) adds the issue search's pool, Android first:

| module | exports | replaces |
|---|---|---|
| `issue_index` | `issue_index_new` / `_drop` (a handle), `issue_index_apply` (the issues that changed, each with the caller's `tag`), `issue_index_rank` (a query in, the ranked tags out) | Android: `IssueSearch.rank` in the Search screen (`SearchViewModel`) and the `#` sheet (`IssueRefHandler.menuSearch`, now ranked on Dispatchers.Default), through `IssueIndex` |

The index keeps every row prepared once (`domain::issue_search::HeldRow`:
lowercased, word-split, timestamps parsed; a description lowercased the
first time a token reaches it), so a keystroke only scans. Filling it costs
more than ONE Kotlin rank (5,000 issues: 31.6 ms vs 24.8 ms), so the owner
fills it beside the pool and `IssueIndex.rank(rows, …)` answers in Kotlin
until the index holds exactly that pool: no keystroke is slower than the
port. Release R8 on the emulator, median / p95 µs, Kotlin → core: a
keystroke over 1,000 issues 5,142 / 9,855 → 493 / 806, over 5,000
27,761 / 55,303 → 3,044 / 5,139; the `#` sheet (no limit) 5,000 issues
25,396 / 37,918 → 2,993 / 4,706; a sync of one changed issue (every row a
fresh instance) and a rank, 5,000 issues 26,618 / 52,449 → 7,741 / 15,860.

#EXP-2610 (P7b): iOS too. ExpCore's `IssueIndex` (thin wrapper: changed
rows only, the handle made on the first background call, dropped on a
background queue) is the Search screen's pool (`SearchViewModel`: synced on
GRDB's observation queue, ranked in a detached task). Unlike Kotlin, Swift's
prepared pool (`IssueSearch.Index`) is slower to BUILD than the core's fill,
so the fill replaces the build; the Swift engine answers only when a sync
fails. Release on the simulator (`IssueIndexPerfTests`, n = 40 interleaved,
median / p95 µs, Swift → core), 1,000 issues: typing 5,246 / 6,509 → 491 /
661, no limit 5,663 / 5,947 → 549 / 626, no match 4,943 → 595, filters 925
→ 83, empty query 3,822 → 128, one changed issue + a rank 5,707 / 5,916 →
1,280 / 1,398, first search (build or fill + rank) 24,978 → 3,517; 5,000
issues: typing 28,135 / 34,204 → 2,503 / 3,378, no limit 33,616 → 3,011,
no match 25,126 → 3,025, filters 5,164 → 440, empty 18,202 → 874, change
30,557 → 6,282, first search 127,740 → 17,574. The `#` sheet stays Swift:
it ranks a bounded SQL pre-pass (identifier / title `LIKE`, 300 rows a team)
per keystroke, 1,548 / 2,539 µs (1k / 5k) against the core's 112 / 636, but
a held pool would re-read every issue and sync it on each synced change
(1,593 / 7,905 µs, all the time, where the pre-pass costs nothing until `#`
is typed), and the sheet already ranks off the main thread.

### Keep-native list (#EXP-2562)

Every module still ported by hand on Android, with what keeps it there. The
rule (#EXP-2500): a move ships only where the release build measures it
equal or faster. Native costs: release R8 on the mint emulator (API 34
x86_64), median µs per call, ×1 / ×5 data; "—" = not measured, with the
reason. Core cost "—" = not built: the native cost alone settles it.

| module | runs | native cost | core cost | why it stays |
|---|---|---|---|---|
| `IssueSearch.rank`, issue pickers (`IssueCandidates`, `AgentIssuePickerSheet`) | per keystroke, one team's issues, in `remember` on the main thread | 1,000 issues 5,142 (Search's numbers) | via `IssueIndex` 493 | a winner, but the call must leave the main thread first (async rows in the picker): #EXP-2608 |
| `IssueSearch.rank`, before the index holds the pool | once per pool (opening Search, an account switch) | 4,536 / 24,781 | fill + rank 5,423 / 31,578 | the fill loses to one Kotlin rank: Kotlin answers until the fill is done |
| iOS `IssueRefLookup.menu` (the `#` sheet, #EXP-2610) | per keystroke, off the main thread; SQL pre-pass (300 rows a team) + rank | 1,000 / 5,000 issues 1,548 / 2,539 | rank 112 / 636, plus a held pool's refresh per synced change 1,593 / 7,905 | the pool's upkeep costs more, every sync, than the keystrokes save |
| `NeedsYou.needsYou` | per sync and per minute, Dispatchers.Default; 200 / 1,000 sessions, 5 digest messages each | 190 / 872 | — | under 1 ms off the main thread; its messages are the Kotlin digest cache's parsed rows. Candidate to ride `session_index` (it holds sessions and digests) |
| `SessionTree.buildSessionChat` | per sync, every second while a child runs; Default; 11 / 51 sessions, 200 / 1,000 messages | 127 / 640 | — | under 1 ms off the main thread; the window's messages would cross each time |
| `IssueGraph.blockCounts` | per sync, Default; 1,000 / 5,000 issues, 300 / 1,500 relations | 79 / 469 | — | under 0.5 ms off the main thread; every issue and relation would have to be held |
| `IssueNesting.nestIssueRows` | per sync, Default; one board (125 / 625 issues) | 22 / 119 | — | cheaper than one crossing of the board's ids |
| `TranscriptGrouping`, `AskDock` (`feedCalls`, `anchorSessionCards`), `FindInChat` rows, `MessageDelivery` | per feed event, over the loaded feed | — | — | the rows are the Kotlin agent feed's (P8, #EXP-2408): moving them before the feed moves crosses every feed row per event |
| `SidebarTree`, `SidebarFolders` | per sync / per tap, Default; one team's items (tens to hundreds) | — | — | small lists off the main thread; no measured cost to win |
| `ActivityFold` | per sync of one issue; tens to hundreds of events | — | — | one issue's events; a crossing per recompose for a sub-ms rule |
| `SessionScreen`, `WaitingCards`, `Waits`, `NavBadges` (`rowBadge`, `teamBadge`) | per recomposition, one chat's rows / one session's watches / one team's leaves | — | — | small lists; per-row and per-chat rules under the ~5 µs a crossing costs (#EXP-2500) |
| `SearchList`, `ScopePicker`, `SchedulePicker`, `PlanCard`, `PlanPage`, `DecisionCard`, `ElicitationCard`, `EditCard`, `ChatRowAction`, `ChatExpress`, `ProseLinks`, `ImageActions`, `EntityPreview`, `IssueRefMenu`, `IssueMove`, `IssueEstimate`, `IssueTrash`, `InboxRoute`, `DetailChrome`, `HeaderActions`, `ListItem`, `TreeGuides`, `ComposerAttachments`, `ComposerAgentRow`, `ComposerDraft`, `ComposerSend`, `ReporterReply`, `ViaApp`, `SessionKind`, `SessionTitle`, `MessageSession`, `TeamImage`, `TeamZone`, `TeamLeave`, `TeamSetup`, `StepUp`, `Skills`, `PlaceholderStatus`, `NotificationDelivery`, `WeeklyUsage`, `MemberSpace`, `WorkScreen`, `GenuiModel`, `DeviceModels`, `DeviceSandbox`, `DevicesList`, `CloudDevice`, `CodingReadiness`, `MergeTrain`, `PrChecks`, `RepoPage`, `RepoCi`, `ResultsTab`, `SessionResults` (tile helpers only), `SidebarMenus` | per tap, per row or per card | — | — | one value or a list under ~50: below the crossing (P5's rule: rules under ~5 µs lose through `DcFast`) |
| `Apps`, `AppRecords`, `AppSources`, `AppActions`, `AppLink`, `AppShare`, `AppExport`, `AppTemplates` | | | | out of scope: wait for the App Express cutover |
| `AgentFeed` | | | | out of scope: P8 |

**The Android transport (#EXP-2500).** UniFFI's Kotlin calls cost ~4 µs
empty and ~1 µs per string argument: a `RustBuffer` struct crosses JNA per
argument and its string writer builds a `CharsetEncoder` per string (a
50-row list: 212 µs). The crossing itself is not the cost (a JNI or JNA
direct-mapped no-op: 0.04-0.06 µs). `gen-fast.ts` (run by
`generate-bindings.sh`) reads UniFFI's generated Kotlin and emits `DcFast`
(`bindings/kotlin/.../DcFast.kt`): every top-level export with the same
signature, writing its arguments with copies of UniFFI's own converters
(`Fc…`, over a string codec that writes ASCII straight into the frame) into
one buffer per thread, crossing ONCE through a primitive-only C function
([`src/fast.rs`](src/fast.rs), bound by JNA direct mapping: as cheap as a
JNI entry, and it binds in every class loader, Robolectric's included) that calls UniFFI's own scaffolding symbol
in-process (`src/fast_gen.rs`). Same bytes, same errors and panics; one
small record round-trips in 0.8 µs, the 50 rows in 18 µs. Android wrappers
import `at.exponential.domain.ffi.DcFast.<export>`; objects
(`DcCiPageIndex`) stay on UniFFI. iOS calls the C functions directly and
does not need it.

Rules of the surface:

* Pure functions over value records, one call per screen recompute, never per
  row; the clock is an argument.
* #EXP-2452: a screen that recomputes over many synced rows keeps them on
  the Rust side: the CI page holds a `DcCiPageIndex` (a UniFFI object), and
  a recompute is ONE call, `snapshot(query, patch)`, carrying the tab, the
  filter, the clock and only the rows that changed since the last call
  (edits by id; the order only when rows moved). A patch that does not fit
  fails whole with `DcError::Stale` and the caller resends every table.
  `ci_page_snapshot` is the one-shot form (every row crosses).
* Every type is `Dc…`: the Swift binding compiles into ExpCore beside the
  thin wrappers that keep the iOS names (`CiRun`, `Diff`, `RunnerSettings`…;
  #EXP-2453, P4c: the iOS hand ports are gone, and ExpCore's SwiftPM package
  links the library's macOS slice, `exponential-mobile-ffi/build-ios.sh`).
* Server JSON the ports keep as Codable/serializable values (the Code tab's
  answers, a job's `steps`, a device's `runner`) crosses as JSON text; genUI
  trees come back as JSON text.
* Every export returns `Result<_, DcError>`: a core panic is caught and comes
  back as `DcError::Panic` (Kotlin `DcException.Panic`, Swift `DcError.Panic`),
  so the platform keeps its last good view; malformed JSON is `DcError::Json`.

Size: on an Android or iOS target `domain`'s build.rs embeds only the top-level
keys its runtime reads from each fixture (`RUNTIME_KEYS`, with every nested
`*Cases` / `cases` / `$comment` dropped), not the test vectors; the desktop's build is unchanged. Nothing reachable from an export
may use the `regex` crate (`diff` parses with plain string scanners: regex
alone cost the phones ~1.2 MB), and the `mobile` profile builds `domain` and
`domain-ffi` at `opt-level = "s"`. Android arm64 (`ABIS=arm64-v8a
build-android.sh`, stripped): 26,288,168 B without this crate, 27,474,856 B
with it (+1,186,688 B; it was +2,692,608 B with regex and opt-level 3).

[`exports.json`](exports.json) lists every export (`cargo test -p domain-ffi`
keeps it in step with the sources); the Android (`DomainFfiSmokeTest`) and iOS
(`DomainFfiSmokeTests`) smoke suites run one case per export through the
binding and fail when one has none.

#EXP-2665 (the CI redesign, "just like in github") adds the runs list and the
run page's JobGraph + LogView, for the iOS and Android halves:

| module | exports | replaces |
|---|---|---|
| `ci_page` | `ci_page_runs` (THE list, `DcCiRunsFilter`), `ci_page_runs_repo_options`, `ci_page_runs_branch_options`, `ci_page_runs_snapshot` (all three in one call; `DcCiPageIndex.runs` over held rows), `ci_page_running_jobs` (the CI badge: in-progress jobs of pending runs, `muted`) | the tabbed overview, Needs you, the merge queue tab and `ci_page_badge` once each platform moves |
| `ci_run` | `ci_run_job_graph` (`DcCiGraphJobInput` = a `DcCiJob` + its `key` and `needs`), `ci_run_log_lines`, `ci_run_log_sections` | the Trace + CodeBlock log (`ci_run_steps`, `ci_run_log_view`) |

The old exports stay until the phones' PRs land.

Bindings are COMMITTED (`bash generate-bindings.sh` regenerates them). Tests:
`cargo test -p domain-ffi` (the fixtures replayed through the exports).
