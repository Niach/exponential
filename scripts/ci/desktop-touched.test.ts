import { describe, expect, it } from "bun:test"
import { readFileSync } from "node:fs"
import { join } from "node:path"
import { commands, NEXTEST_FILTER, readStep, select, type Crate } from "./desktop-touched"

const crate = (name: string, pathDeps: string[] = [], extra: Partial<Crate> = {}): Crate => ({
  name,
  dir: `apps/desktop/crates/${name}`,
  pathDeps: pathDeps.map((d) => (d.includes(`/`) ? d : `apps/desktop/crates/${d}`)),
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
  crate(`exponential-net-ffi`, [], { tests: [`facade`, `seal`], bins: [`uniffi-bindgen`] }),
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
    expect(commands([`api`, `coding`, `eagent`, `exponential-net-ffi`], step, CRATES).map((c) => c.join(` `))).toEqual([
      `cargo test --locked --no-fail-fast -p api --lib --bins --tests -- --skip the_sweep_skips_a_download_in_progress_elsewhere`,
      `cargo test --locked --no-fail-fast -p coding --lib -- --skip the_sweep_skips_a_download_in_progress_elsewhere`,
      `cargo test --locked --no-fail-fast -p eagent --features eagent/local-model --lib --test dependency_gate -- --skip the_sweep_skips_a_download_in_progress_elsewhere`,
      `cargo test --locked --no-fail-fast -p exponential-net-ffi --lib --bin uniffi-bindgen --test seal -- --skip the_sweep_skips_a_download_in_progress_elsewhere`,
    ])
    expect(() => commands([`api`], { ...step, filter: `kind(lib)` }, CRATES)).toThrow(/filter changed/)
  })

  it(`test.yml's step still has the filter this script maps`, () => {
    const step = readStep(readFileSync(join(import.meta.dir, `..`, `..`, `.github`, `workflows`, `test.yml`), `utf8`))
    expect(step.filter).toBe(NEXTEST_FILTER)
    expect(step.packages).toContain(`ecode-core`)
    expect(step.features).toContain(`emcp/codemode`)
  })
})
