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
| `ci_run` | `ci_run_*` (job rows, chips, steps, log view, actions, fix prompt, link) and `runner_*` (settings, options, notice, onboarding, recent jobs) | iOS/Android `CiRun` + `RunnerSettings` |
| `code_view` | `code_view_screen`, `code_commits_tree` (genUI trees as JSON) and the pure rules (`code_*`) | iOS `CodeView`, Android `CodeView` |
| `diff` | `diff_*`: parse, patch, pull file, totals, merge, labels, render, file tree | iOS/Android `Diff` + `DiffTree` |

#EXP-2493 (P5a) adds the settings group, Android first (iOS in P5b):

| module | exports | replaces |
|---|---|---|
| `agent_settings` | `agent_settings_spec` (the page's copy, fields, Assistant presets, MCP / Lead rows, the voice block, read once) and `agent_*`: trigger texts, Check in, the form, Account, Runs on, Model, MCP value, the agents' and members' orders, the chat teams, an agent's voice, the wake phrases | Android `AgentSettings` (+ `AgentVoiceSection`, `AgentWake`) |
| `dock` | `dock_spec`, `dock_rows`, `dock_layout` (ids in, the band out), `dock_auto_open`, `dock_suggestion_sources`, the chat Queue probe (`dock_chat_*`) | Android `Dock` |
| `prompts` | `prompts_render` (one request enum per builder), `prompts_specs`, `prompts_destructive_tool` | Android `Prompts` |

No JSON crosses (#EXP-2480): a stored trigger is a `DcAgentTrigger`, an
agent a `DcAgentRef`, a voice a `DcAgentVoice`. Orders come back as INDICES
into the caller's list (the platform keeps its own rows, a Check in edit keeps
every stored trigger as it was). What stays on the platform: one-line
predicates a row filter calls per row (`visibleAgent`, `issueActor`, the MCP
row's visibility; a crossing costs more than the rule), the scan over every
synced session (`agentChatOf`, until the session tree moves in P6), the
Android picker's clip-type rule, and copy no fixture holds.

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

Bindings are COMMITTED (`bash generate-bindings.sh` regenerates them). Tests:
`cargo test -p domain-ffi` (the fixtures replayed through the exports).
