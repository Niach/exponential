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

Rules of the surface:

* Pure functions over value records, one call per screen recompute, never per
  row; the clock is an argument.
* Every type is `Dc…`: the Swift binding compiles into ExpCore beside the
  hand ports (`CiRun`, `Diff`, `RunnerSettings`…).
* Server JSON the ports keep as Codable/serializable values (the Code tab's
  answers, a job's `steps`, a device's `runner`) crosses as JSON text; genUI
  trees come back as JSON text.
* Every export returns `Result<_, DcError>`: a core panic is caught and comes
  back as `DcError::Panic` (Kotlin `DcException.Panic`, Swift `DcError.Panic`),
  so the platform keeps its last good view; malformed JSON is `DcError::Json`.

Size: on an Android or iOS target `domain`'s build.rs embeds only the top-level
keys its runtime reads from each fixture (`RUNTIME_KEYS`), not the test
vectors; the desktop's build is unchanged.

[`exports.json`](exports.json) lists every export (`cargo test -p domain-ffi`
keeps it in step with the sources); the Android (`DomainFfiSmokeTest`) and iOS
(`DomainFfiSmokeTests`) smoke suites run one case per export through the
binding and fail when one has none.

Bindings are COMMITTED (`bash generate-bindings.sh` regenerates them). Tests:
`cargo test -p domain-ffi` (the fixtures replayed through the exports).
