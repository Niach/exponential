# eengine-gates

The whole-app gates 1–9 for App Express apps (#VAPP-319, plan v3 §2.9.6, spec `docs/spec/apps.md` A13). The #GEN-6 dataset loop calls this as a subprocess. It keeps a generated app only when every gate passes, and logs any failure as a hard negative. The library is built on `eengine-core`: the checker, and the interpreter for every run. It is deterministic: no clock, no environment, and a PRNG seeded from the package hash or `--seed`.

```sh
eengine-gates --version
eengine-gates check app.express --profile host.json --spec spec.json --fixtures ports.json --emit-screens
```

- **Output:** one JSON report on stdout: `{gatesVersion, engine, package, hash, seed, ok, passed, failed, checked, gates: [{gate: "app:N", name, verdict, reasons, notes, stats}], screens?}`.
- **Exit codes:** 0 = nothing failed, 1 = rejected, 2 = a usage or input error.
- **Inputs:**
  - `--profile`: `{portKinds, allow?}`. `portKinds` is the port SDK's shape (`express-check.json` `portKinds`). `allow` is the dataset's allow-list, as `{kind: [ops] | "*"}`.
  - `--spec`: `{fields: ["Kind.field" | "field"], actions: [name]}`.
  - `--fixtures`: recorded port answers, `[{port, op, args?, result | error}]`, where `port` is a binding or a kind.
- **Knobs:** `--runs` (64 per action), `--walks`/`--walk-len` (8/8), `--exhaustive-cap` (512 per action), `--z3`, `--allow-no-tests`.

| gate | id | how |
|---|---|---|
| 1 | compiles | a2ui-express 0.4 `compile_app` (screens against eUI's core catalog), then `envelope::load` |
| 2 | typeChecks | `check::check`, codes outside ports and totality |
| 3 | ports | checker port codes, plus `unusedPort`, `unusedOp`, `unusedUse`, `unusedRequire`, `kindNotAllowed`, `opNotAllowed` |
| 4 | total | checker totality codes; logs the stats |
| 5 | invariants | property runs, random walks and a bounded exhaustive check; an admitted run must not end in `invariant`/`transition`. z3 covers linear invariants (`src/smt.rs`). |
| 6 | contracts | the same runs: no `ensures` failure and no fault after `requires` admitted the run |
| 7 | packageTests | the package's `tests` through eengine-core's `packtest` runner (the compiler's test form normalized first, `checks` on the post-state); unrecorded port calls answered from `--fixtures` |
| 8 | function | spec fields shown or bound; spec actions reachable from a screen event or trigger |
| 9 | screens | tokens here; layout + a11y via `ScreenGates`, or the caller works on `--emit-screens` |

**Gate 9 and `passed`:** without a renderer, gate 9 can only fail on tokens; otherwise it is `skipped`. So a CLI report is `passed` only when the caller folds its own layout and a11y verdict in as `app:9`.

**z3:** the SMT-LIB encoding is always built and tested. `--features z3` runs it through the `z3` binary on PATH. The binary is not linked, so the crate needs no system library.

`cargo test -p eengine-gates` covers every gate. It checks a passing app (`tests/apps/konto.express`) and one mutation per rejection, plus determinism and the converter's test form. With `--features z3` and `z3` on PATH it also proves konto's invariant for all four actions and finds the counterexample in the unguarded `withdraw`.
