import { describe, expect, it } from "vitest"
import type { NestedNode } from "@exponential_app/eui"
import ciFixture from "@exp/domain-contract/fixtures/ci-run.json"
import runnerFixture from "@exp/domain-contract/fixtures/runner-settings.json"
import { CI_RUN_SPECIMEN, ciLogLines } from "@exp/domain-contract/ci-run"
import {
  appendLogChunk,
  CI_RUN_EVENTS,
  ciRunTree,
  EMPTY_LOG,
  runnerLabelsFrom,
  runnerOnboardingTree,
  runnerSectionTree,
  runnerSettingsAfter,
  runnerSettingsOf,
  type CiRunModel,
} from "./ci-run-view"

const specimen = (): CiRunModel => ({
  run: { ...CI_RUN_SPECIMEN.run },
  repository: CI_RUN_SPECIMEN.repository,
  pullRequest: CI_RUN_SPECIMEN.pullRequest,
  author: CI_RUN_SPECIMEN.author,
  jobs: CI_RUN_SPECIMEN.jobs.map((job) => ({ ...job, steps: [...job.steps] })),
})

function find(node: NestedNode, id: string): NestedNode | undefined {
  if (node.id === id) return node
  for (const child of [...(node.children ?? []), ...Object.values(node.slots ?? {})]) {
    const hit = find(child, id)
    if (hit) return hit
  }
  return undefined
}

function all(node: NestedNode, component: string): NestedNode[] {
  const own = node.component === component ? [node] : []
  return [...own, ...[...(node.children ?? []), ...Object.values(node.slots ?? {})].flatMap((c) => all(c, component))]
}

const opts = { selected: `j2`, log: CI_RUN_SPECIMEN.log, now: CI_RUN_SPECIMEN.now, phone: false }

describe(`ciRunTree (ci-run.json LAYOUT, #EXP-2172 redesign)`, () => {
  it(`wide: no breadcrumb (#EXP-2169), the commit title, the chip strip, Re-run failed + ⋯, the failure, the job list beside the job (#EXP-2439: no Card around the job)`, () => {
    const tree = ciRunTree(specimen(), opts)
    expect(tree.id).toBe(ciFixture.testIds.page)
    expect(all(tree, `Breadcrumb`)).toHaveLength(0)
    expect(find(tree, `ci-run-heading`)?.props?.text).toBe(`Mirror prunes deleted branches`)
    expect(all(tree, `StatTile`)).toHaveLength(0)
    const chips = all(find(tree, ciFixture.testIds.chips)!, `Chip`).map((c) => c.props?.label)
    expect(chips).toEqual([`Failed`, `exp/APP-33 → main`, `8f3c2a9`, `#213`, `Mara Lind`, `12m 40s`, `mint`])
    expect(find(tree, ciFixture.testIds.rerun)?.props?.variant).toBeUndefined()
    // #EXP-2665: no Fix with an agent (Danny: "Remove it").
    expect(find(tree, `ci-run-fix`)).toBeUndefined()
    expect(find(tree, ciFixture.testIds.more)?.props?.items).toEqual([{ label: ciFixture.copy.rerunAll, value: `rerunAll` }])
    // #EXP-2997: the assertion itself, with its file, test and log line.
    const failure = find(tree, ciFixture.testIds.failure)!
    expect(failure.component).toBe(`Card`)
    expect(all(failure, `Text`).map((t) => t.props?.text)).toEqual([
      `test (linux) · Unit tests`,
      `src/lib/ci/train.test.ts`,
      `squashes each PR in order`,
      `AssertionError: expected 'conflict' to be 'composed'`,
      `Exit code 1`,
    ])
    const go = find(failure, ciFixture.testIds.goToLine)!
    expect(go.props?.label).toBe(`Go to line 6`)
    expect(go.on?.press).toEqual({ event: { name: CI_RUN_EVENTS.goToLine, context: { job: `j2`, line: 6 } } })
    expect(find(tree, `${ciFixture.testIds.log}.j2`)?.props?.selection).toBeUndefined()
    const asked = ciRunTree(specimen(), { ...opts, anchor: `L6` })
    expect(find(asked, `${ciFixture.testIds.log}.j2`)?.props?.selection).toBe(`L6`)
    const rows = all(find(tree, `ci-run-jobs-section`)!, `Row`)
    expect(rows.map((r) => r.props?.title)).toEqual([`build`, `test (linux)`, `deploy`])
    expect(rows.map((r) => r.props?.selected)).toEqual([false, true, false])
    expect(rows[1]!.slots?.leading?.props).toMatchObject({ name: `ci-failed`, tone: `danger` })
    const card = find(tree, `${ciFixture.testIds.jobCard}.j2`)!
    expect(card.component).toBe(`Stack`)
    expect(find(card, `${ciFixture.testIds.jobCard}.j2.title`)?.props?.text).toBe(`test (linux)`)
    expect(all(tree, `Card`).map((c) => c.id)).toEqual([ciFixture.testIds.failure])
    // #EXP-2665: ONE LogView, its sections the steps; the JobGraph above.
    expect(all(card, `TraceItem`)).toHaveLength(0)
    const logs = all(card, `LogView`)
    expect(logs).toHaveLength(1)
    expect(logs[0]!.props).toMatchObject({ lines: ciLogLines(CI_RUN_SPECIMEN.log), maxLines: ciFixture.logMaxLines.wide, follow: false })
    expect((logs[0]!.props?.sections as Array<{ status: string }>).map((s) => s.status)).toEqual([`passed`, `passed`, `failed`])
    const graph = find(tree, `ci-run-graph`)!
    expect(graph.component).toBe(`JobGraph`)
    expect(graph.props?.value).toBe(`j2`)
  })

  it(`phones: no breadcrumb, chevron rows; drilling shows the job alone`, () => {
    const tree = ciRunTree(specimen(), { ...opts, phone: true })
    expect(find(tree, ciFixture.testIds.breadcrumb)).toBeUndefined()
    expect(all(tree, `Row`).every((r) => r.props?.chevron === `right`)).toBe(true)
    expect(all(tree, `Card`).map((c) => c.id)).toEqual([ciFixture.testIds.failure])
    const drilled = ciRunTree(specimen(), { ...opts, phone: true, jobOpen: true })
    expect(drilled.children?.map((c) => c.id)).toEqual([`${ciFixture.testIds.jobCard}.j2`])
    expect(all(drilled, `Card`)).toHaveLength(0)
    expect(find(drilled, `${ciFixture.testIds.log}.j2`)?.props?.maxLines).toBe(ciFixture.logMaxLines.phone)
  })

  it(`#EXP-2997: a log that names no cause keeps the plain Alert`, () => {
    const tree = ciRunTree(specimen(), { ...opts, log: `##[group]Unit tests\n##[error]exited with code 1\n##[endgroup]\n` })
    const failure = find(tree, ciFixture.testIds.failure)!
    expect(failure.component).toBe(`Alert`)
    expect(failure.props).toMatchObject({ type: `error`, title: `Failed in test (linux)`, message: `exited with code 1` })
    expect(find(tree, ciFixture.testIds.goToLine)).toBeUndefined()
  })

  it(`a pipeline error replaces the jobs with an Alert`, () => {
    const model = specimen()
    model.run.error = `/jobs/Bad: invalid_name`
    const tree = ciRunTree(model, opts)
    expect(find(tree, `ci-run-error`)?.props).toEqual({ type: `error`, title: ciFixture.copy.pipelineError, message: `/jobs/Bad: invalid_name` })
    expect(all(tree, `Row`)).toHaveLength(0)
  })

  it(`a running run: Cancel is the one button, the job's log follows, no failure summary`, () => {
    const model = specimen()
    model.run.state = `pending`
    model.run.completedAt = null
    model.jobs[1] = { ...model.jobs[1]!, status: `in_progress`, conclusion: null, completedAt: null }
    const tree = ciRunTree(model, { ...opts, log: `` })
    expect(find(tree, ciFixture.testIds.cancel)).toBeDefined()
    expect(find(tree, ciFixture.testIds.rerun)).toBeUndefined()
    expect(find(tree, ciFixture.testIds.failure)).toBeUndefined()
    expect(find(tree, `${ciFixture.testIds.log}.j2`)?.props).toMatchObject({ follow: true, lines: [] })
  })

  it(`a finished job without a log says so`, () => {
    const tree = ciRunTree(specimen(), { ...opts, selected: `j3`, log: `` })
    expect(find(tree, `${ciFixture.testIds.log}.j3`)?.props).toEqual({ text: ciFixture.copy.emptyLog, variant: `muted` })
  })
})

describe(`runnerSectionTree (runner-settings.json LAYOUT)`, () => {
  const s = runnerFixture.specimen
  const base = {
    client: `desktop` as const,
    caps: s.device.caps,
    kind: s.device.kind,
    platform: s.device.platform,
    settings: runnerSettingsOf(s.device.runner),
    owner: true,
    refused: false,
  }

  it(`the specimen: no switch (#EXP-2305), labels with the OS suggestion, slots, timeout, no jobs list (#EXP-2519)`, () => {
    const tree = runnerSectionTree(base)
    expect(tree).toMatchObject({ id: runnerFixture.testIds.section, component: `Section`, props: { title: runnerFixture.copy.section } })
    expect(find(tree, `runner-notice`)).toBeUndefined()
    expect(find(tree, runnerFixture.testIds.switch)).toBeUndefined()
    expect(find(tree, runnerFixture.testIds.labels)?.props).toMatchObject({ suggestions: [{ label: `linux`, value: `linux` }], max: 16 })
    expect(find(tree, runnerFixture.testIds.slots)?.props).toMatchObject({ value: 2, min: 1, max: 16, step: 1 })
    expect(find(tree, runnerFixture.testIds.timeout)?.props).toMatchObject({ value: `60`, options: runnerFixture.timeoutOptions })
    expect(find(tree, `runner-recent`)).toBeUndefined()
  })

  it(`#EXP-2519: every field is a SettingsRow holding its compact control, no visible control label, no framed Alert`, () => {
    const tree = runnerSectionTree({ ...base, client: `web`, caps: [`update-check`], refused: true })
    expect(JSON.stringify(tree)).not.toContain(`"Alert"`)
    const rows: [string, string, string | undefined][] = [
      [`runner-labels-row`, runnerFixture.copy.labels.label, `sm`],
      [`runner-slots-row`, runnerFixture.copy.slots, `never`],
      [`runner-timeout-row`, runnerFixture.copy.timeout, `never`],
      [`runner-memory-row`, runnerFixture.copy.memory, `never`],
      [`runner-pause-row`, runnerFixture.copy.pause, undefined],
    ]
    for (const [id, label, stackBelow] of rows) {
      const row = find(tree, id)!
      expect(row.component).toBe(`SettingsRow`)
      expect(row.props).toEqual(stackBelow ? { label, stackBelow } : { label })
    }
    for (const id of [runnerFixture.testIds.labels, runnerFixture.testIds.timeout, runnerFixture.testIds.memory]) {
      expect(find(tree, id)?.props?.label).toBeUndefined()
    }
    expect(find(tree, runnerFixture.testIds.slots)?.props?.label).toBe(``)
    const labelsRow = find(tree, `runner-labels-row`)!.children as NestedNode[]
    expect(labelsRow.map((c) => c.id)).toEqual([runnerFixture.testIds.labels, `runner-labels-invalid`])
    expect(find(tree, `runner-notice`)?.style).toMatchObject({ paddingHorizontal: `$spacing.md` })
  })

  it(`disabled runner hides the fields; a phone gets the notice; a viewer is disabled`, () => {
    const tree = runnerSectionTree({ ...base, client: `web-mobile`, owner: false, settings: runnerSettingsOf(null) })
    expect(find(tree, `runner-notice-title`)?.props?.text).toBe(runnerFixture.copy.notice.phone.title)
    expect(find(tree, `runner-notice-message`)?.props?.text).toBe(runnerFixture.copy.notice.phone.message)
    expect(find(tree, runnerFixture.testIds.switch)).toBeUndefined()
    expect(find(tree, runnerFixture.testIds.labels)).toBeUndefined()
  })

  it(`an old app is told to update`, () => {
    const tree = runnerSectionTree({ ...base, client: `web`, caps: [`update-check`] })
    expect(find(tree, `runner-notice-title`)?.props?.text).toBe(runnerFixture.copy.notice.update.title)
    expect(find(tree, `runner-notice-icon`)?.props).toMatchObject({ name: `ui-warning`, tone: `warning` })
    expect(find(tree, runnerFixture.testIds.memory)?.props).toMatchObject({ value: `8192`, options: runnerFixture.memoryOptions })
    expect(find(tree, runnerFixture.testIds.pause)?.props).toMatchObject({ checked: true, disabled: false })
  })

  it(`#EXP-2816: the desktop app on a Mac or Windows, runner off, is one muted line; one already on keeps the section; a server daemon keeps it`, () => {
    const off = runnerSettingsOf(null)
    for (const platform of [`macos`, `windows`]) {
      for (const owner of [true, false]) {
        const line = runnerSectionTree({ ...base, platform, owner, settings: off })
        expect(line).toEqual({ id: runnerFixture.testIds.section, component: `Text`, props: { text: runnerFixture.copy.unavailable, variant: `muted` } })
      }
    }
    const on = runnerSectionTree({ ...base, platform: `windows` })
    expect(on.component).toBe(`Section`)
    expect(find(on, `runner-notice-title`)?.props?.text).toBe(runnerFixture.copy.notice.unsupported.title)
    expect(find(on, runnerFixture.testIds.labels)).toBeDefined()
    const server = runnerSectionTree({ ...base, kind: `server`, platform: `macos`, settings: off })
    expect(server.component).toBe(`Section`)
    expect(find(server, `runner-notice`)).toBeUndefined()
  })
})

describe(`runner writes`, () => {
  it(`labels: normalized, duplicates dropped, a refused entry flagged`, () => {
    expect(runnerLabelsFrom([`gpu`, `  Big-Disk `, `GPU`, `two words`])).toEqual({ labels: [`gpu`, `big-disk`], refused: true })
  })

  it(`one settings object per change; nothing for a no-op`, () => {
    const current = runnerSettingsOf({ enabled: true, labels: [`gpu`], slots: 2, timeoutMin: 60 })
    expect(runnerSettingsAfter(current, `runner-enabled`, { checked: false }).settings).toEqual({ ...current, enabled: false })
    expect(runnerSettingsAfter(current, `runner-slots`, { value: 40 }).settings?.slots).toBe(16)
    expect(runnerSettingsAfter(current, `runner-timeout`, { value: `120` }).settings?.timeoutMin).toBe(120)
    expect(runnerSettingsAfter(current, `runner-timeout`, { value: `7` }).settings).toBeNull()
    expect(runnerSettingsAfter(current, `runner-labels`, { values: [`gpu`, `Bad Label`] })).toEqual({ settings: null, refused: true })
    expect(runnerSettingsAfter(current, `runner-labels`, { values: [`gpu`, `x64`] }).settings?.labels).toEqual([`gpu`, `x64`])
  })

  it(`defaults fill a null runner`, () => {
    expect(runnerSettingsOf(null)).toEqual(runnerFixture.defaults)
  })
})

describe(`appendLogChunk (the live tail)`, () => {
  it(`appends in order and drops a late or foreign reply`, () => {
    const start = { ...EMPTY_LOG, jobId: `j1` }
    const one = appendLogChunk(start, `j1`, 0, { text: `a\n`, nextOffset: 2, complete: false })
    expect(one).toEqual({ jobId: `j1`, text: `a\n`, offset: 2, complete: false, loaded: true })
    expect(appendLogChunk(one, `j1`, 0, { text: `a\n`, nextOffset: 2, complete: false })).toBe(one)
    expect(appendLogChunk(one, `j2`, 2, { text: `x`, nextOffset: 3, complete: true })).toBe(one)
    expect(appendLogChunk(one, `j1`, 2, { text: `b`, nextOffset: 3, complete: true })).toMatchObject({ text: `a\nb`, complete: true })
  })
})

describe(`the trees are valid core-catalog surfaces`, () => {
  it(`reduce without issues`, async () => {
    const { CORE_CATALOG_ID, SurfaceStore } = await import(`@exponential_app/eui`)
    const trees: NestedNode[] = [
      ciRunTree(specimen(), opts),
      ciRunTree(specimen(), { ...opts, phone: true }),
      runnerSectionTree({
        client: `web`,
        caps: [],
        kind: `desktop`,
        platform: `linux`,
        settings: runnerSettingsOf(runnerFixture.specimen.device.runner),
        owner: true,
        refused: true,
      }),
    ]
    for (const tree of trees) {
      const store = new SurfaceStore(`t`, CORE_CATALOG_ID, () => [], { nested: tree, data: { labels: [`gpu`] } })
      expect(store.issues).toEqual([])
      expect(store.root).not.toBeNull()
    }
  })
})

describe(`runnerOnboardingTree (#EXP-2511 one card level)`, () => {
  it(`draws the notice as an inline row, never a framed Alert, and keeps the switch on the label's line`, () => {
    const tree = runnerOnboardingTree([
      { deviceId: `d1`, title: `mint`, notice: null, checked: true, disabled: false },
      { deviceId: `d2`, title: `MacBook`, notice: `unsupported`, checked: false, disabled: true },
      { deviceId: `d3`, title: `old`, notice: `update`, checked: false, disabled: true },
    ])
    const sections = tree.children as NestedNode[]
    expect(JSON.stringify(tree)).not.toContain(`"Alert"`)
    const notice = (sections[1]!.children as NestedNode[])[0]!
    expect(notice.component).toBe(`Box`)
    expect((notice.children as NestedNode[])[0]!.props).toMatchObject({ name: `ui-info`, tone: `info` })
    expect(((sections[2]!.children as NestedNode[])[0]!.children as NestedNode[])[0]!.props).toMatchObject({ name: `ui-warning`, tone: `warning` })
    expect((sections[0]!.children as NestedNode[])[0]!.props).toMatchObject({ stackBelow: `never` })
  })
})
