# The whole-app gates (eengine-gates): what a finished app must pass

> Generated from docs/spec/apps.md Part I (A13) (genUI 0.22.0) by packages/exponential-ui/scripts/generate-skills.ts — do not edit.

## A13. Whole-app gates (#VAPP-319, `apps/desktop/crates/eengine-gates`)

The #GEN-6 dataset loop keeps a generated app only if it passes all nine gates of plan v3 §2.9.6. One deterministic library and CLI (`eengine-gates check <app.express|package.json> --profile --spec --fixtures`) answers each gate as `{gate: "app:N", verdict: pass|fail|skipped, reasons: [{code, path, detail}]}`. Any `fail` is a hard negative. A pass needs all nine to have run.

| gate | what fails it |
|---|---|
| 1 compiles | a2ui-express refuses the source; an envelope refusal (A3); the IR shape |
| 2 typeChecks | any checker error except ports and totality (`express-check.json` `typeCases`, labels, sync) |
| 3 ports | `portCases` codes; `unusedPort`; a declared op never called (`unusedOp`); a `uses` entry its steps never call (`unusedUse`); a `requires` kind with no port (`unusedRequire`); a kind or op outside the dataset's allow-list (`kindNotAllowed`, `opNotAllowed`) |
| 4 total | `totalityCases` codes; the call graph, loop depth and size stats are logged |
| 5 invariants | a run `requires` admitted ends in `invariant` or `transition`. The runs are property runs on schema-generated states (seeded by inserting through the engine, so seeded records hold their invariants) and args, random walks over the app's own actions, and a bounded exhaustive check over small domains. z3 adds `z3Counterexample` for linear invariants of straight-line actions (feature `z3`, the `z3` binary). |
| 6 contracts | on the same runs: an admitted run ends in `ensures` or a fault (`null`, `dangling`, `divisionByZero`, `overflow`, bounds, `fuel`), or `requires` itself faults. A port nobody could answer is inconclusive, not a failure. |
| 7 packageTests | a `tests` entry fails under eengine-core's install-time runner (`packtest`); a port call with no recorded answer (`noFixture`); no tests (`noTests`, unless allowed) |
| 8 function | a spec field missing, or neither on a screen nor written by a reachable action; a spec action missing or not reachable from a screen `Event` or a trigger (closed over `call`) |
| 9 screens | free colours, sizes or shadows in `style` (`tokens`); layout and a11y come from the caller's renderer (`ScreenGates`, or the emitted `screens`) |
