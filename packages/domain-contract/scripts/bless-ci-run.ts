// #EXP-2172: rewrite fixtures/ci-run.json's expected values from the TS
// reference (src/ci-run.ts), inputs kept; new case lists are built here.
// Review the diff: it is the spec change.
//   bun packages/domain-contract/scripts/bless-ci-run.ts
import { readFileSync, writeFileSync } from "node:fs"
import { join } from "node:path"
import { ciFailureSummary, ciJobRows, ciJobsCaption, ciJobSummary, ciRunActions, ciRunChips, ciRunStatus } from "../src/ci-run"

// #EXP-2997: what a failed step's log says, tool by tool.
const step = (title: string, body: string, code = 1) => `##[group]Checkout 8f3c2a9\nHEAD is now at 8f3c2a9\n##[endgroup]\n##[group]${title}\n${body}\n##[error]exited with code ${code}\n##[endgroup]\n`
const diagnosticCases = [
  { name: `vitest: the detailed FAIL block, a project prefix; the short list above it has no message`, job: { check: `web unit` }, log: step(`Unit tests`, ` ❯ |unit| src/home.test.tsx (5 tests | 1 failed) 50ms\n     × draws the dawn 34ms\n\n FAIL  |unit| src/home.test.tsx > the home column > draws the dawn\nAssertionError: expected undefined to be 'wide' // Object.is equality\n\n- Expected:`) },
  { name: `bun: the error comes before its (fail) line`, job: { check: `contract-ts` }, log: step(`Contract`, `src/cart.test.ts:\n(pass) cart > adds [0.4ms]\n12 |   expect(total).toBe(3)\nerror: expect(received).toBe(expected)\n\nExpected: 3\nReceived: 2\n\n      at <anonymous> (src/cart.test.ts:12:17)\n(fail) cart > sums the totals [1.2ms]\n\n 1 fail`) },
  { name: `cargo test: the panic's own message, a thread id`, job: { check: `gpui-revs` }, log: step(`Source guards`, `running 2 tests\ntest every_button_has_a_name ... FAILED\n\nfailures:\n\n---- every_button_has_a_name stdout ----\n\nthread 'every_button_has_a_name' (1089007) panicked at tests/accessible_names.rs:408:5:\n1 interactive element(s) without an accessible name\nnote: run with \`RUST_BACKTRACE=1\`\nerror: test failed, to rerun pass \`--test accessible_names\``, 101) },
  { name: `rustc: the error with its location, not the summary`, job: { check: `rust` }, log: step(`cargo check`, `   Compiling ui v0.1.0\n\u001b[1m\u001b[31merror[E0308]\u001b[0m\u001b[1m: mismatched types\u001b[0m\n   --> crates/ui/src/inbox.rs:40:9\n    |\nerror: could not compile \`ui\` (lib) due to 1 previous error`, 101) },
  { name: `tsc`, job: { check: `typecheck` }, log: step(`tsc`, `src/lib/ci.ts(12,5): error TS2322: Type 'string' is not assignable to type 'number'.`, 2) },
  { name: `swift and clang`, job: { check: `ios-core` }, log: step(`Build`, `/work/App/View.swift:12:9: error: cannot find 'foo' in scope`, 65) },
  { name: `kotlin`, job: { check: `android` }, log: step(`Compile`, `e: file:///work/app/Main.kt:7:13 Unresolved reference 'foo'.\nFAILURE: Build failed with an exception.`) },
  { name: `gradle's failed test`, job: { check: `android` }, log: step(`Test`, `CiRunTest > replays the cases FAILED\n    java.lang.AssertionError: expected:<1> but was:<2>\n        at org.junit.Assert.fail(Assert.java:89)`) },
  { name: `go test`, job: { check: `go` }, log: step(`go test`, `--- FAIL: TestSum (0.00s)\n    sum_test.go:9: got 2, want 3\nFAIL`) },
  { name: `pytest`, job: { check: `py` }, log: step(`pytest`, `=== FAILURES ===\n______ test_sum ______\n\n    def test_sum():\n>       assert total() == 3\nE       assert 2 == 3`) },
  { name: `playwright`, job: { check: `e2e` }, log: step(`e2e`, `  1) [chromium] › e2e/login.spec.ts:12:3 › signs in ─────\n\n    Error: expect(locator).toBeVisible() failed`) },
  { name: `GitHub: timestamps, the output after its group, a problem matcher's annotation`, job: { check: `lint` }, log: `2026-11-27T09:14:01.1007919Z ##[group]Run bun run typecheck\n2026-11-27T09:14:02.1007919Z shell: /usr/bin/bash\n2026-11-27T09:14:03.1007919Z ##[endgroup]\n2026-11-27T09:14:04.1007919Z $ tsc --noEmit\n2026-11-27T09:14:05.1007919Z ##[error]src/a.ts(3,1): error TS2304: Cannot find name 'x'.\n2026-11-27T09:14:06.1007919Z ##[error]Process completed with exit code 2.\n` },
  { name: `never a guess: a passing test that logs an error keeps the exit code`, job: { check: `test` }, log: step(`Unit tests`, `Error: connection refused (expected by this test)\nTypeError: fake\n12 passed\nerror: script "check" exited with code 1`) },
  { name: `only the step that failed is read`, job: { check: `test` }, log: `##[group]Lint\nsrc/a.ts(3,1): error TS2304: allowed\n##[endgroup]\n##[group]Deploy\ndenied\n##[error]exited with code 7\n##[endgroup]\n` },
  { name: `killed: no exit code, the runner's own words`, job: { check: `test` }, log: `##[group]Unit tests\nrunning\n##[error]exited with signal 15\n##[endgroup]\n` },
]

const path = join(import.meta.dir, `../fixtures/ci-run.json`)
const f = JSON.parse(readFileSync(path, `utf8`))
for (const c of f.runStatus) c.expected = ciRunStatus(c.state, c.jobs, c.conclusion)
for (const c of f.jobRows) c.expected = ciJobRows(c.jobs, c.now)
for (const c of f.actions) c.expected = ciRunActions(c)

const s = f.specimen
const jobs = s.jobs as Array<Record<string, unknown> & { runnerLabel: string | null }>
f.jobsCaption = [
  { name: `the specimen`, jobs: jobs.map((j) => ({ status: j.status, conclusion: j.conclusion })) },
  { name: `running and queued`, jobs: [{ status: `in_progress`, conclusion: null }, { status: `queued`, conclusion: null }, { status: `completed`, conclusion: `success` }] },
  { name: `cancelled and skipped count as skipped`, jobs: [{ status: `completed`, conclusion: `cancelled` }, { status: `completed`, conclusion: `skipped` }] },
].map((c) => ({ ...c, expected: ciJobsCaption(c.jobs) }))
const job = (over: Record<string, unknown>) => ({ id: `j`, check: `test (linux)`, position: 0, reason: null, runnerLabel: `mint`, startedAt: `2026-11-13T10:00:00.000Z`, completedAt: `2026-11-13T10:08:25.000Z`, status: `completed`, conclusion: `failure`, ...over })
f.jobSummary = [
  { name: `failed on a runner`, job: job({}) },
  { name: `passed, no runner (GitHub)`, job: job({ conclusion: `success`, runnerLabel: null }) },
  { name: `running`, job: job({ status: `in_progress`, conclusion: null, completedAt: null }) },
  { name: `queued`, job: job({ status: `queued`, conclusion: null, startedAt: null, completedAt: null }) },
  { name: `skipped with a reason`, job: job({ conclusion: `skipped`, reason: `needs`, startedAt: null, completedAt: null }) },
].map((c) => ({ ...c, now: `2026-11-13T10:10:00.000Z`, expected: ciJobSummary(c.job as never, `2026-11-13T10:10:00.000Z`) }))
f.chips = [
  { name: `the specimen with its PR and author`, run: s.run, jobs, pullRequest: { number: s.pullRequest.number, base: `main` }, author: `Mara Lind`, now: s.now },
  { name: `a GitHub run: no PR, no author, no runner`, run: { ...s.run, ref: `main` }, jobs: jobs.map((j) => ({ ...j, runnerLabel: null })), pullRequest: null, author: null, now: s.now },
  { name: `queued: no duration yet`, run: { ...s.run, state: `pending`, startedAt: null, completedAt: null }, jobs: jobs.map((j) => ({ ...j, status: `queued`, conclusion: null, runnerLabel: null })), pullRequest: null, author: null, now: s.now },
].map((c) => ({ ...c, expected: ciRunChips(c as never) }))
f.failureSummary = [
  { name: `the specimen's failed job and its log`, job: { check: `test (linux)` }, log: s.log },
  { name: `no log read yet`, job: { check: `test (linux)` }, log: null },
  { name: `a log without an error line`, job: { check: `build` }, log: `##[group]Build\nok\n##[endgroup]\n` },
  ...diagnosticCases,
].map((c) => ({ ...c, expected: ciFailureSummary(c.job, c.log) }))
writeFileSync(path, `${JSON.stringify(f, null, 2)}\n`)
console.log(`blessed ci-run.json`)
