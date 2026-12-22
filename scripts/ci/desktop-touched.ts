// #EXP-2787 (#EDE-27: PR 256 broke `epilot-tree`'s lib test with every hosted
// check green, since no hosted check ran any cargo test): test.yml desktop's
// nextest step ("eCore, Engine, coding and UI tests"), scoped to the crates a
// change touches, for the hosted `ecode desktop-touched` check on mint.
//
// - The crate list and the features are READ from test.yml's step, so the
//   two never drift; the step's `-E` filter is mapped to plain `cargo test`
//   (mint has no nextest) by NEXTEST_FILTER below, and a changed filter fails
//   here until the mapping follows it.
// - Touched = a crate whose directory holds a changed path; a path outside
//   every crate (a fixture under packages/, apps/desktop/assets) touches the
//   crates whose sources name it or its directory; a changed path dependency
//   outside the test set (a vendored crate, a crate test.yml does not test)
//   touches the tested crates that depend on it, through any chain of untested
//   ones. The workspace manifest or lock = every crate of the step.
// - + the DIRECT dependents of every touched crate, within the step's crates.
//
//   bun scripts/ci/desktop-touched.ts            # plan and run
//   bun scripts/ci/desktop-touched.ts --plan     # print the cargo commands only
//   (changed paths: stdin, one per line; scripts/ci/changed-files.sh)

import { mkdtempSync, readFileSync, rmSync } from "node:fs"
import { availableParallelism, tmpdir } from "node:os"
import { dirname, join, relative } from "node:path"
import { fileURLToPath } from "node:url"

export const STEP = `eCore, Engine, coding and UI tests`

/** The step's `-E` filter, and what it means for `cargo test`. */
export const NEXTEST_FILTER = `kind(lib) | (package(eagent) & binary(dependency_gate)) | not (package(eagent) | package(coding) | package(ui) | package(enet-core) | package(steer) | (package(exponential-net-ffi) & binary(facade)) | test(the_sweep_skips_a_download_in_progress_elsewhere))`
const LIB_ONLY = new Set([`coding`, `ui`, `enet-core`, `steer`])
const EXTRA_TESTS: Record<string, string[]> = { eagent: [`dependency_gate`] }
const SKIP_BINARIES: Record<string, string[]> = { "exponential-net-ffi": [`facade`] }
const SKIP_TESTS = [`the_sweep_skips_a_download_in_progress_elsewhere`]
/** Tests whose assertion is the process's own scheduling: mint's runner
 *  already runs a job at nice 5 / SCHED_IDLE, so lowering a child's
 *  priority changes nothing there (test.yml still runs them on GitHub's). */
export const SHARED_RUNNER_SKIPS = [`idle_steps_run_at_sched_idle`, `spawn_lines_runs_the_child_at_background_priority`]
/** #EXP-2801, #EXP-2849: `ui`'s lag gates count frames and renders, and
 *  beside 16 other test threads on the busy runner a different one failed
 *  each run. They leave the parallel run and get one of their own, one
 *  thread at a time. */
export const SERIAL_UI_FILTER = `lag_bench::`

/** The test processes' environment on the shared runner: its own
 *  XDG_RUNTIME_DIR, and not the desktop session the runner lives in (an
 *  eDE session's XDG_CURRENT_DESKTOP and Wayland socket made eDE's tests
 *  and the shell's layout read mint's desktop). */
export function testEnv(env: Record<string, string | undefined>, runtimeDir: string): Record<string, string> {
  const out: Record<string, string> = {}
  for (const [key, value] of Object.entries(env)) {
    if (value === undefined || key === `XDG_CURRENT_DESKTOP` || key === `WAYLAND_DISPLAY`) continue
    out[key] = value
  }
  out.XDG_RUNTIME_DIR = runtimeDir
  return out
}

/** Test threads per crate: half the machine (the runner shares it with
 *  every session; timing tests starved at a thread per core), at least 2;
 *  EXP_CI_TEST_THREADS overrides. */
export function testThreads(env: Record<string, string | undefined>, cores: number): number {
  const set = Number(env.EXP_CI_TEST_THREADS)
  if (Number.isInteger(set) && set > 0) return set
  return Math.max(2, Math.floor(cores / 2))
}

export interface StepSpec {
  packages: string[]
  features: string[]
  filter: string
}

/** The crates, features and filter of test.yml's desktop nextest step. */
export function readStep(testYml: string): StepSpec {
  // Bun's own YAML: the job needs no `bun install`.
  const doc = Bun.YAML.parse(testYml) as { jobs: Record<string, { steps?: Array<{ name?: string; run?: string }> }> }
  const step = Object.values(doc.jobs)
    .flatMap((job) => job.steps ?? [])
    .find((s) => s.name === STEP)
  if (!step?.run) throw new Error(`test.yml has no step "${STEP}"`)
  const run = step.run
  const packages = [...run.matchAll(/(?:^|\s)-p\s+(\S+)/g)].map((m) => m[1]!)
  const features = (run.match(/--features\s+(\S+)/)?.[1] ?? ``).split(`,`).filter(Boolean)
  const filter = run.match(/-E\s+'([^']*)'/)?.[1] ?? ``
  if (packages.length === 0) throw new Error(`test.yml's "${STEP}" names no -p crates`)
  return { packages, features, filter }
}

export interface Crate {
  name: string
  /** Repo-relative directory, no trailing slash. */
  dir: string
  /** Repo-relative directories of its path dependencies. */
  pathDeps: string[]
  /** Whether it has a library target (`exp-cli` has none). */
  hasLib: boolean
  /** Its test targets (`[[test]]` / tests/*.rs). */
  tests: string[]
  /** Its bin targets. */
  bins: string[]
  /** A bin's `required-features` (cargo metadata): a bin named with `--bin`
   *  whose features are off fails the whole command (`--bins` skips it). */
  binFeatures?: Record<string, string[]>
}

/** The target kinds `cargo test --lib` selects. */
const LIB_KINDS = [`lib`, `rlib`, `dylib`, `cdylib`, `staticlib`, `proc-macro`]

/** `cargo metadata --no-deps` → the workspace's crates, repo-relative. */
export function cratesOf(metadata: { packages: Array<{ name: string; manifest_path: string; dependencies: Array<{ path?: string }>; targets: Array<{ name: string; kind: string[]; "required-features"?: string[] }> }> }, repoRoot: string): Crate[] {
  const rel = (path: string) => relative(repoRoot, path).split(`\\`).join(`/`)
  return metadata.packages.map((p) => ({
    name: p.name,
    dir: rel(dirname(p.manifest_path)),
    pathDeps: p.dependencies.flatMap((d) => (d.path ? [rel(d.path)] : [])),
    hasLib: p.targets.some((t) => t.kind.some((k) => LIB_KINDS.includes(k))),
    tests: p.targets.filter((t) => t.kind.includes(`test`)).map((t) => t.name),
    bins: p.targets.filter((t) => t.kind.includes(`bin`)).map((t) => t.name),
    binFeatures: Object.fromEntries(
      p.targets.filter((t) => t.kind.includes(`bin`) && (t[`required-features`]?.length ?? 0) > 0).map((t) => [t.name, t[`required-features`]!])
    ),
  }))
}

const WORKSPACE_FILES = new Set([`apps/desktop/Cargo.toml`, `apps/desktop/Cargo.lock`, `apps/desktop/rust-toolchain.toml`, `apps/desktop/.cargo/config.toml`])
const DATA_DIR = /(^|\/)(fixtures[a-z-]*|vectors|samples|assets(\/[a-z-]+)?)$/
const ere = (text: string) => text.replace(/[.[\]()*+?{}|^$\\]/g, `\\$&`)
const under = (path: string, dir: string) => path === dir || path.startsWith(`${dir}/`)

export interface Selection {
  /** Crates of the step to test, in the step's order. */
  packages: string[]
  /** Why each one is in. */
  why: Record<string, string>
}

/**
 * The step's crates a change set touches, plus their direct dependents.
 * `mentions(patterns)` = the crates (by name) whose sources match one of the
 * extended regexes `patterns`
 * (a fixture they read); injected so the selection stays pure.
 */
export function select(changed: string[], crates: Crate[], stepPackages: string[], mentions: (paths: string[]) => string[]): Selection {
  const inStep = new Set(stepPackages)
  const why: Record<string, string> = {}
  const add = (name: string, reason: string) => {
    if (inStep.has(name) && !(name in why)) why[name] = reason
  }
  const order = (names: Iterable<string>) => stepPackages.filter((p) => new Set(names).has(p))

  const workspace = changed.find((path) => WORKSPACE_FILES.has(path))
  if (workspace) {
    for (const p of stepPackages) add(p, workspace)
    return { packages: [...stepPackages], why }
  }

  // Longest directory first: a nested crate owns its own files.
  const byDir = [...crates].sort((a, b) => b.dir.length - a.dir.length)
  const owner = (path: string) => byDir.find((c) => under(path, c.dir))
  const dependents = (dir: string) => crates.filter((c) => c.pathDeps.includes(dir))

  const touched = new Map<string, string>()
  const loose: string[] = []
  for (const path of changed) {
    const crate = owner(path)
    if (crate) {
      if (!touched.has(crate.name)) touched.set(crate.name, path)
    } else loose.push(path)
  }

  // A path no workspace crate owns may be a path dependency's (a vendored
  // crate): the tested crates that reach it, through untested ones.
  const viaDeps = (dir: string, path: string) => {
    const seen = new Set<string>()
    const queue = [dir]
    while (queue.length > 0) {
      for (const c of dependents(queue.shift()!)) {
        if (seen.has(c.name)) continue
        seen.add(c.name)
        if (inStep.has(c.name)) add(c.name, `${path} (through ${dir})`)
        else queue.push(c.dir)
      }
    }
  }
  const depDirs = [...new Set(crates.flatMap((c) => c.pathDeps))].filter((dir) => !crates.some((c) => c.dir === dir))
  const stillLoose: string[] = []
  for (const path of loose) {
    const dir = depDirs.filter((d) => under(path, d)).sort((a, b) => b.length - a.length)[0]
    if (dir) viaDeps(dir, path)
    else stillLoose.push(path)
  }

  for (const [name, path] of touched) {
    add(name, path)
    if (!inStep.has(name)) {
      const crate = crates.find((c) => c.name === name)!
      viaDeps(crate.dir, path)
    }
  }
  // Direct dependents of every touched crate that the step tests.
  for (const [name] of touched) {
    const crate = crates.find((c) => c.name === name)!
    for (const dep of dependents(crate.dir)) add(dep.name, `depends on ${name}`)
  }
  // Fixtures and assets: the crates whose sources name the path or its directory.
  if (stillLoose.length > 0) {
    // ERE patterns: the path itself, and its directory when that is a data
    // directory named WHOLE (a replay listing `fixtures/`), never as the
    // prefix of another file in it (every crate including one fixture).
    const needles = new Set<string>()
    const forms = (p: string) => (p.startsWith(`apps/desktop/`) ? [p, p.slice(`apps/desktop/`.length)] : [p])
    for (const path of stillLoose) {
      if (!path.includes(`/`)) continue
      for (const p of forms(path)) needles.add(ere(p))
      const dir = dirname(path)
      if (DATA_DIR.test(dir) && dir.includes(`/`)) {
        for (const p of forms(dir)) needles.add(`${ere(p)}/?(["')]|$)`)
        // A replay that joins the name onto its directory: `fixture("ids.json")`.
        const name = path.slice(dir.length + 1)
        needles.add(`"${ere(name)}"`)
      }
    }
    if (needles.size > 0) for (const name of mentions([...needles])) add(name, `its sources name a changed path (${stillLoose.length === 1 ? stillLoose[0] : `${stillLoose.length} files`})`)
  }
  return { packages: order(Object.keys(why)), why }
}

/** The cargo test invocations for a selection (the step's filter, mapped). */
export function commands(selected: string[], step: StepSpec, crates: Crate[], threads?: number): string[][] {
  if (step.filter !== NEXTEST_FILTER) {
    throw new Error(`test.yml's "${STEP}" filter changed; update NEXTEST_FILTER and its mapping in scripts/ci/desktop-touched.ts:\n  ${step.filter}`)
  }
  const crate = (name: string) => crates.find((c) => c.name === name)
  const featuresFor = (names: string[]) => step.features.filter((f) => names.includes(f.split(`/`)[0]!))
  const base = [`cargo`, `test`, `--locked`, `--no-fail-fast`]
  const out: string[][] = []
  const invocation = (names: string[], targets: string[]) => {
    if (names.length === 0) return
    const features = featuresFor(names)
    const skips = [...SKIP_TESTS, ...SHARED_RUNNER_SKIPS, ...(names.includes(`ui`) ? [SERIAL_UI_FILTER] : [])]
    const tail = [`--`, ...skips.flatMap((t) => [`--skip`, t]), ...(threads ? [`--test-threads=${threads}`] : [])]
    out.push([...base, ...names.flatMap((n) => [`-p`, n]), ...(features.length > 0 ? [`--features`, features.join(`,`)] : []), ...targets, ...tail])
  }
  const plain = selected.filter((n) => !LIB_ONLY.has(n) && !EXTRA_TESTS[n] && !SKIP_BINARIES[n])
  // #EXP-2908: cargo refuses `--lib` when NO selected crate has a library
  // ("no library targets found"); beside one that has, it is fine.
  invocation(plain, [...(plain.some((n) => crate(n)?.hasLib) ? [`--lib`] : []), `--bins`, `--tests`])
  invocation(selected.filter((n) => LIB_ONLY.has(n)), [`--lib`])
  for (const n of selected.filter((n) => EXTRA_TESTS[n])) invocation([n], [`--lib`, ...EXTRA_TESTS[n]!.flatMap((t) => [`--test`, t])])
  for (const n of selected.filter((n) => SKIP_BINARIES[n])) {
    const c = crate(n)
    const skip = new Set(SKIP_BINARIES[n])
    const tests = (c?.tests ?? []).filter((t) => !skip.has(t))
    // #EXP-2377: only bins whose required features the step turns on
    // (exponential-net-ffi's `uniffi-bindgen` needs `cli`: "target requires
    // the features" failed every run that touched the crate).
    const on = new Set(featuresFor([n]).map((f) => f.slice(f.indexOf(`/`) + 1)))
    const bins = (c?.bins ?? []).filter((b) => !skip.has(b) && (c?.binFeatures?.[b] ?? []).every((f) => on.has(f)))
    invocation([n], [`--lib`, ...bins.flatMap((b) => [`--bin`, b]), ...tests.flatMap((t) => [`--test`, t])])
  }
  if (selected.includes(`ui`)) out.push([...base, `-p`, `ui`, `--lib`, SERIAL_UI_FILTER, `--`, `--test-threads=1`])
  return out
}

async function main() {
  const repoRoot = join(dirname(fileURLToPath(import.meta.url)), `..`, `..`)
  const desktop = join(repoRoot, `apps`, `desktop`)
  const planOnly = process.argv.includes(`--plan`)
  const changed = (await Bun.stdin.text())
    .split(`\n`)
    .map((l) => l.trim())
    .filter(Boolean)
  const step = readStep(readFileSync(join(repoRoot, `.github`, `workflows`, `test.yml`), `utf8`))
  const meta = Bun.spawnSync([`cargo`, `metadata`, `--no-deps`, `--format-version`, `1`, `--locked`, `--offline`], { cwd: desktop, stderr: `inherit` })
  if (meta.exitCode !== 0) throw new Error(`cargo metadata failed`)
  const crates = cratesOf(JSON.parse(meta.stdout.toString()), repoRoot)
  const unknown = step.packages.filter((p) => !crates.some((c) => c.name === p))
  if (unknown.length > 0) throw new Error(`test.yml's "${STEP}" names crates the workspace lacks: ${unknown.join(`, `)}`)
  const mentions = (needles: string[]) => {
    const dirs = crates.filter((c) => step.packages.includes(c.name)).map((c) => c.dir)
    const grep = Bun.spawnSync([`git`, `grep`, `-l`, `-E`, ...needles.flatMap((n) => [`-e`, n]), `--`, ...dirs.map((d) => `:(top)${d}`)], { cwd: repoRoot })
    const files = grep.stdout.toString().split(`\n`).filter(Boolean)
    const byDir = [...crates].sort((a, b) => b.dir.length - a.dir.length)
    return [...new Set(files.flatMap((f) => byDir.find((c) => under(f, c.dir))?.name ?? []))]
  }
  const selection = select(changed, crates, step.packages, mentions)
  console.log(`${changed.length} changed path(s); ${selection.packages.length} of test.yml's ${step.packages.length} desktop crates to test`)
  for (const name of selection.packages) console.log(`  ${name}: ${selection.why[name]}`)
  if (selection.packages.length === 0) {
    console.log(`nothing to test`)
    return
  }
  const runs = commands(selection.packages, step, crates, testThreads(process.env, availableParallelism()))
  for (const argv of runs) console.log(`$ ${argv.join(` `)}`)
  if (planOnly) return
  let failed = 0
  const runtimeDir = mkdtempSync(join(tmpdir(), `exp-ci-runtime-`))
  const env = testEnv(process.env, runtimeDir)
  for (const argv of runs) {
    console.log(`::group::${argv.slice(0, 8).join(` `)}…`)
    const r = Bun.spawnSync(argv, { cwd: desktop, env, stdout: `inherit`, stderr: `inherit` })
    console.log(`::endgroup::`)
    if (r.exitCode !== 0) {
      failed++
      console.log(`##[error]failed (exit ${r.exitCode}): ${argv.join(` `)}`)
    }
  }
  rmSync(runtimeDir, { recursive: true, force: true })
  if (failed > 0) process.exit(1)
}

if (import.meta.main) await main()
