# @exp/ede

eDE's contract (#EDE-8): what a shell document is and how an edit reaches
the screen. Each `fixtures/*.json` is the spec (its `$comment`) plus cases;
`src/` holds the pure TypeScript reference that replays them; `ede-ui`
(`apps/ede/crates/ede-ui`, the eUI-on-disk runtime, #EDE-9) replays the same
fixtures in Rust, so the shell, the agent tools and the web harness agree.

| fixture | covers |
|---|---|
| `surface.json` | the `surface` header every document carries (a wlr-layer-shell surface: layer, anchor, size, exclusive zone, margin, keyboard, `onDemand` for the switcher and the OSD; or a popup of another document), `normalizeSurface`; the Tier C rules of `documentIssues` (a document grants no privileges: no password inputs, host functions only from `surface.functions`, ids once) |
| `express.json` | #EDE-216: a document on disk is Express (`<name>.express`): the surface header as `surface("<name>", extensions={ede: {…}})`, the data as `$/path = value` lines, `root = …`, eDE's host functions for the compiler, issues at their Express line, the one-time `.json` migration (Rust only: the TS reference has no Express compiler) |
| `apply.json` | the apply state machine `reduce(state, event)`: validate, refuse on one issue, commit, reload, the shell's frame within 2 s or rollback, three crashes after an edit revert it, three more go to factory |
| `secrets-reask.json` | #EXP-2791 / #EDE-316: secret uses ask again after an agent's tree read outside text (labels only ever ask more; the fact line on the prompt; the second check at the use); Rust only, replayed by `ede-secrets` (`tests/reask_contract.rs`) |
| `secrets-act.json` | #EXP-2791: provider actions in the secrets policy: the class list (`confirmPerCall` = the one list the policy and the sealed prompt read), the choices per consumer, the decision table (lifetime × consumer × class, destinations, labels as facts, the refusals), approvals, the second check, the argument renderer and the prompt's composed words; Rust only, replayed by `ede-secrets` (`tests/act_contract.rs`) |
| `secrets-sync.json` | #EDE-316: the sync keeper's conflict-copy names (Syncthing's `<stem>.sync-conflict-<date>-<time>-<device>.<ext>`, the look-alikes it refuses, oldest-first order) and its run's transitions (detected → backed up → dry run → merged → moved → done, or failed); Rust only, replayed by `ede-secrets` (`apps/ede/crates/ede-secrets/tests/contract.rs`) |

Not an SDK module: eDE lives in `apps/ede` (`docs/libraries.md`). Private, no release.

Licence: Apache-2.0
