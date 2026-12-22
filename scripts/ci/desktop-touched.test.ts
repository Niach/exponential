import { describe, expect, it } from "bun:test"
import { readFileSync } from "node:fs"
import { join } from "node:path"
import { commands, cratesOf, NEXTEST_FILTER, readStep, select, SERIAL_UI_FILTER, SHARED_RUNNER_SKIPS, testEnv, testThreads, type Crate } from "./desktop-touched"

const crate = (name: string, pathDeps: string[] = [], extra: Partial<Crate> = {}): Crate => ({
  name,
  dir: `apps/desktop/crates/${name}`,
  pathDeps: pathDeps.map((d) => (d.includes(`/`) ? d : `apps/desktop/crates/${d}`)),
  hasLib: true,
  tests: [],
  bins: [],
  ...extra,
})

// api ← coding ← ui; untested `mid` ← vendored gpui; ui ← mid.
const CRATES = [
  crate(`api`),
  crate(`coding`, [`api`]),
  crate(`ui`, [`coding`, `mid`]),
  crate(`mid`, [`apps/desktop/vendor/gpui`]),
  crate(`epilot`),
  crate(`exponential-net-ffi`, [], { tests: [`facade`, `seal`], bins: [`uniffi-bindgen`, `plain`], binFeatures: { "uniffi-bindgen": [`cli`] } }),
  crate(`eagent`, [], { tests: [`dependency_gate`, `slow`] }),
]
const STEP = [`api`, `coding`, `ui`, `epilot`, `exponential-net-ffi`, `eagent`]
const none = () => []

describe(`#EXP-2787 desktop-touched: the step's crates a change touches`, () => {
  it(`a crate's own file + its direct dependents only`, () => {
    expect(select([`apps/desktop/crates/api/src/lib.rs`], CRATES, STEP, none).packages).toEqual([`api`, `coding`])
    expect(select([`apps/desktop/crates/epilot/src/x.rs`], CRATES, STEP, none).packages).toEqual([`epilot`])
  })

  it(`an untested crate or a vendored one reaches the tested crates through any chain`, () => {
    expect(select([`apps/desktop/crates/mid/src/lib.rs`], CRATES, STEP, none).packages).toEqual([`ui`])
    expect(select([`apps/desktop/vendor/gpui/src/a.rs`], CRATES, STEP, none).packages).toEqual([`ui`])
  })

  it(`a path outside every crate = the crates whose sources name it; nothing = nothing`, () => {
    const seen: string[][] = []
    const mentions = (patterns: string[]) => (seen.push(patterns), [`epilot`])
    expect(select([`packages/emcp/fixtures/access.json`], CRATES, STEP, mentions).packages).toEqual([`epilot`])
    // The path, its data directory named whole, and its quoted file name.
    expect(seen[0]).toEqual([`packages/emcp/fixtures/access\\.json`, `packages/emcp/fixtures/?(["')]|$)`, `"access\\.json"`])
    expect(select([`apps/web/src/x.ts`], CRATES, STEP, () => []).packages).toEqual([])
    expect(select([], CRATES, STEP, mentions).packages).toEqual([])
  })

  it(`the workspace manifest or lock = every crate of the step`, () => {
    expect(select([`apps/desktop/Cargo.lock`], CRATES, STEP, none).packages).toEqual(STEP)
  })

  it(`maps the step's filter: lib-only crates, eagent's gate, net-ffi without facade, the flaky test skipped`, () => {
    const step = { packages: STEP, features: [`eagent/local-model`, `ecode/github`], filter: NEXTEST_FILTER }
    expect(commands([`api`, `coding`, `eagent`, `exponential-net-ffi`], step, CRATES, 4).map((c) => c.join(` `))).toEqual([
      `cargo test --locked --no-fail-fast -p api --lib --bins --tests -- --skip the_sweep_skips_a_download_in_progress_elsewhere --skip idle_steps_run_at_sched_idle --skip spawn_lines_runs_the_child_at_background_priority --test-threads=4`,
      `cargo test --locked --no-fail-fast -p coding --lib -- --skip the_sweep_skips_a_download_in_progress_elsewhere --skip idle_steps_run_at_sched_idle --skip spawn_lines_runs_the_child_at_background_priority --test-threads=4`,
      `cargo test --locked --no-fail-fast -p eagent --features eagent/local-model --lib --test dependency_gate -- --skip the_sweep_skips_a_download_in_progress_elsewhere --skip idle_steps_run_at_sched_idle --skip spawn_lines_runs_the_child_at_background_priority --test-threads=4`,
      `cargo test --locked --no-fail-fast -p exponential-net-ffi --lib --bin plain --test seal -- --skip the_sweep_skips_a_download_in_progress_elsewhere --skip idle_steps_run_at_sched_idle --skip spawn_lines_runs_the_child_at_background_priority --test-threads=4`,
    ])
    expect(() => commands([`api`], { ...step, filter: `kind(lib)` }, CRATES)).toThrow(/filter changed/)
  })

  it(`#EXP-2377: a bin whose required features the step leaves off is never named (cargo: "requires the features: cli")`, () => {
    const crates = cratesOf(
      {
        packages: [
          {
            name: `exponential-net-ffi`,
            manifest_path: `/r/apps/desktop/crates/exponential-net-ffi/Cargo.toml`,
            dependencies: [],
            targets: [
              { name: `exponential_net_ffi`, kind: [`lib`] },
              { name: `uniffi-bindgen`, kind: [`bin`], "required-features": [`cli`] },
              { name: `facade`, kind: [`test`] },
            ],
          },
        ],
      },
      `/r`
    )
    expect(crates[0]!.binFeatures).toEqual({ "uniffi-bindgen": [`cli`] })
    const step = (features: string[]) => ({ packages: [`exponential-net-ffi`], features, filter: NEXTEST_FILTER })
    expect(commands([`exponential-net-ffi`], step([]), crates)[0]!.join(` `)).not.toContain(`--bin`)
    expect(commands([`exponential-net-ffi`], step([`exponential-net-ffi/cli`]), crates)[0]!.join(` `)).toContain(`--bin uniffi-bindgen`)
  })

  it(`#EXP-2908: --lib only when a selected crate has a library (cargo: "no library targets found")`, () => {
    const pkg = (name: string, kinds: string[]) => ({
      name,
      manifest_path: `/r/apps/desktop/crates/${name}/Cargo.toml`,
      dependencies: [],
      targets: kinds.map((kind) => ({ name, kind: [kind] })),
    })
    const crates = cratesOf({ packages: [pkg(`exp-cli`, [`bin`, `test`]), pkg(`api`, [`lib`]), pkg(`derive`, [`proc-macro`])] }, `/r`)
    expect(crates.map((c) => c.hasLib)).toEqual([false, true, true])
    const step = { packages: [`exp-cli`, `api`], features: [], filter: NEXTEST_FILTER }
    const targets = (selected: string[]) => commands(selected, step, crates).map((c) => c.slice(4, c.indexOf(`--`)).join(` `))
    expect(targets([`exp-cli`])).toEqual([`-p exp-cli --bins --tests`])
    expect(targets([`exp-cli`, `api`])).toEqual([`-p exp-cli -p api --lib --bins --tests`])
    expect(targets([`api`])).toEqual([`-p api --lib --bins --tests`])
  })

  it(`#EXP-2801, #EXP-2849: ui's lag gates leave the parallel run for one of their own, one thread`, () => {
    const step = { packages: STEP, features: [], filter: NEXTEST_FILTER }
    expect(SERIAL_UI_FILTER).toBe(`lag_bench::`)
    expect(commands([`coding`, `ui`], step, CRATES, 16).map((c) => c.join(` `))).toEqual([
      `cargo test --locked --no-fail-fast -p coding -p ui --lib -- --skip the_sweep_skips_a_download_in_progress_elsewhere --skip idle_steps_run_at_sched_idle --skip spawn_lines_runs_the_child_at_background_priority --skip lag_bench:: --test-threads=16`,
      `cargo test --locked --no-fail-fast -p ui --lib lag_bench:: -- --test-threads=1`,
    ])
    expect(commands([`coding`], step, CRATES, 16).map((c) => c.join(` `)).join(`\n`)).not.toContain(`lag_bench`)
  })

  it(`#EXP-2787: on the shared runner the tests see neither its desktop session nor its runtime dir, and half its cores`, () => {
    const env = testEnv({ HOME: `/home/ci`, XDG_CURRENT_DESKTOP: `Exponential`, WAYLAND_DISPLAY: `wayland-1`, XDG_RUNTIME_DIR: `/run/user/1000`, PATH: `/bin` }, `/tmp/exp-ci-runtime-x`)
    expect(env).toEqual({ HOME: `/home/ci`, PATH: `/bin`, XDG_RUNTIME_DIR: `/tmp/exp-ci-runtime-x` })
    expect(testThreads({}, 16)).toBe(8)
    expect(testThreads({}, 2)).toBe(2)
    expect(testThreads({ EXP_CI_TEST_THREADS: `3` }, 16)).toBe(3)
    expect(testThreads({ EXP_CI_TEST_THREADS: `zero` }, 16)).toBe(8)
    expect(SHARED_RUNNER_SKIPS).toEqual([`idle_steps_run_at_sched_idle`, `spawn_lines_runs_the_child_at_background_priority`])
  })

  it(`test.yml's step still has the filter this script maps`, () => {
    const step = readStep(readFileSync(join(import.meta.dir, `..`, `..`, `.github`, `workflows`, `test.yml`), `utf8`))
    expect(step.filter).toBe(NEXTEST_FILTER)
    expect(step.packages).toContain(`ecode-core`)
    expect(step.features).toContain(`emcp/codemode`)
  })
})
