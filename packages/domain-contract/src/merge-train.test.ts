import { describe, expect, it } from "bun:test"
import contract from "../contract.json" with { type: "json" }
import fixture from "../fixtures/merge-train.json" with { type: "json" }
import icons from "../../icons/icons.json" with { type: "json" }
import repoConfig from "../../../.exponential/merge-train.json" with { type: "json" }
import {
  heldWakeDue,
  heldWakeTarget,
  heldWakeText,
  prWaitReason,
  assistantBatchLines,
  bridgeRequired,
  mirrorBridge,
  baseChecks,
  composeBatch,
  conflictText,
  failingText,
  heldText,
  picturesText,
  landingConfirmed,
  passedOnRetry,
  trainRetry,
  landRefusal,
  mergedText,
  mergedNowText,
  mergedSideText,
  mergeNowFollowUp,
  mergeNowQueuedText,
  mergeNowRefusal,
  mergeMenuEntries,
  mergeStep,
  approvalCall,
  approvalChanges,
  approvalRefused,
  approvalSeen,
  NO_CHANGES_SEEN,
  type ApprovalEvent,
  approvalStands,
  noChecksVerdict,
  mergeWait,
  subtreeHolders,
  prMergeRoute,
  resolveConflicts,
  staleRules,
  trainDriftRed,
  driftCulprits,
  driftText,
  statusPill,
  stuckRow,
  offlineSince,
  stuckText,
  trainRun,
  trainRef,
  trainChecksMode,
  trainMergeMethod,
  trainVerdict,
  trainSuspects,
  type PrMergeState,
  type TeamMergeMode,
} from "./merge-train"
import { trainChecksState } from "./pr-checks"

// EXP-1707: the TS reference replays fixtures/merge-train.json.
describe(`merge-train fixture`, () => {
  it.each(fixture.readiness)(`readiness: $name`, ({ input, expected }) => {
    expect(mergeWait(input as never)).toBe(expected as never)
  })
  it.each(fixture.holders.cases)(`holders: $name`, ({ input, expected }) => {
    expect(subtreeHolders(input as never).map((s: { id: string }) => s.id)).toEqual(expected)
  })
  it.each(fixture.baseChecks)(`base checks: $name`, ({ input, expected }) => {
    const { counted, reported } = baseChecks(input as never)
    expect({ counted: counted.map((check) => check.name), reported }).toEqual(expected)
  })
  it.each(fixture.gating.cases)(`gating: $name`, ({ input, expected }) => {
    expect(trainChecksState(input.checks as never, input.required, input.informational)).toBe(expected as never)
  })
  it.each(fixture.steps)(`step: $name`, ({ pr, event, expected }) => {
    expect(mergeStep(pr as never, event as never)).toEqual(expected as never)
  })
  it.each(fixture.approvalSeen)(`approvalSeen: $name`, ({ input, expected }) => {
    expect(approvalSeen(input)).toEqual(expected)
  })
  it.each(fixture.approvalChanges)(`approvalChanges: $name`, ({ events, expected }) => {
    expect((events as ApprovalEvent[]).reduce(approvalChanges, NO_CHANGES_SEEN)).toEqual(expected)
  })
  it.each(fixture.approvalCall)(`approvalCall: $name`, ({ input, expected }) => {
    expect(approvalCall(input.prs, input.stack)).toEqual(expected)
  })
  it.each(fixture.approvalRefused)(`approvalRefused: $name`, ({ input, expected }) => {
    expect(approvalRefused(input.message, input.prs)).toEqual(expected)
  })

  it.each(fixture.approval)(`approval: $name`, ({ input, expected }) => {
    expect(approvalStands(input)).toBe(expected)
  })

  it.each(fixture.noChecks)(`no CI: $name`, ({ input, expected }) => {
    expect(noChecksVerdict({ expected: input.expected, ciSeen: (input as { ciSeen?: boolean }).ciSeen, headRuns: (input as { headRuns?: boolean }).headRuns, mergeable: input.mergeable, ageMs: input.ageMinutes * 60_000 })).toBe(expected)
  })
  it.each(fixture.landing)(`landing: $name`, ({ input, expected }) => {
    expect(landingConfirmed(input)).toBe(expected)
  })
  it.each(fixture.batches)(`batch: $name`, (c) => {
    const { units, expected } = c
    const batchMax = (c as { batchMax?: number }).batchMax
    expect(batchMax === undefined ? composeBatch(units as never) : composeBatch(units as never, batchMax)).toEqual(expected)
  })
  it.each(fixture.bisect)(`bisect: $name`, ({ input, expected }) => {
    expect(trainRun(input)).toEqual(expected)
  })
  it.each(fixture.resolver)(`resolver: $name`, (c) => {
    const rules = (c as { rules?: string[] }).rules
    expect(resolveConflicts(c.paths, fixture.repoPolicy.generated as never, rules)).toEqual(c.expected as never)
  })
  it.each(fixture.staleRules)(`stale rules: $name`, ({ ours, theirs, expected }) => {
    expect(staleRules(fixture.repoPolicy.generated as never, ours, theirs)).toEqual(expected)
  })
  it.each(fixture.pipeline.verdicts)(`pipeline verdict: $name`, ({ outcome, checks, required, expected }) => {
    expect(trainVerdict({ outcome: outcome as never, checks: checks as never, required })).toEqual(expected as never)
  })
  it.each(fixture.pipeline.mirrorBridge.cases)(`mirror bridge: $name`, ({ input, expected }) => {
    expect(mirrorBridge({ ...input, pipelineFile: `.exponential/ci.json` })).toEqual(expected as never)
  })
  it.each(fixture.pipeline.mirrorBridge.required)(`mirror bridge required: $name`, ({ input, expected }) => {
    expect(bridgeRequired(input.own, input.target)).toEqual(expected)
  })
  it.each(fixture.pipeline.checksModes)(`pipeline checks: $name`, ({ input, expected }) => {
    expect(trainChecksMode(input as never)).toBe(expected as never)
  })
  it.each(fixture.pipeline.mergeMethods)(`merge method: $name`, ({ config, base, expected }) => {
    if (expected === `error`) expect(() => trainMergeMethod(config, base)).toThrow(`merge:`)
    else expect(trainMergeMethod(config, base)).toBe(expected as never)
  })
  it.each(fixture.pipeline.retry.cases)(`retry: $name`, ({ input, expected }) => {
    expect(trainRetry(input as never)).toBe(expected as never)
  })
  it.each(fixture.pipeline.failFast.verdicts)(`fail fast verdict: $name`, ({ outcome, checks, required, failFast, expected }) => {
    const policy = failFast ? fixture.pipeline.failFast.policy : null
    expect(trainVerdict({ outcome: outcome as never, checks: checks as never, required, failFast: policy })).toEqual(expected as never)
  })
  it.each(fixture.pipeline.failFast.suspects)(`fail fast suspects: $name`, ({ failing, units, expected }) => {
    expect(trainSuspects(failing, fixture.pipeline.failFast.policy, units)).toEqual(expected)
  })
  it(`fail fast: no policy, no suspects`, () => {
    expect(trainSuspects([`desktop`], null, [{ prs: [1], files: [`apps/desktop/a.rs`] }, { prs: [2], files: [] }])).toBeNull()
  })
  it.each(fixture.pipeline.retry.flakes)(`retry flakes: $name`, ({ failing, checks, expected }) => {
    expect(passedOnRetry(failing, checks as never)).toEqual(expected)
  })
  it.each(fixture.pipeline.drift.cases)(`drift: $name`, ({ failing, expected }) => {
    const got = trainDriftRed(failing, fixture.pipeline.drift.policy)
    expect(got?.map((c) => c.check) ?? null).toEqual(expected)
  })
  it.each(fixture.pipeline.drift.culprits)(`drift culprits: $name`, ({ landed, expected }) => {
    expect(driftCulprits(fixture.pipeline.drift.policy.checks, landed)).toEqual(expected)
  })
  it.each(fixture.pipeline.landGuard.cases)(`land guard: $name`, ({ input, expected }) => {
    expect(landRefusal(input as never)).toBe(expected)
  })
  it(`pipeline: the ref and the example outcome replay`, () => {
    expect(trainRef(`t42`)).toBe(`exp-train/t42`)
    expect(fixture.pipeline.inputs).toEqual(Object.keys(fixture.pipeline.example.inputs))
  })
  it(`repoPolicy is this repo's .exponential/merge-train.json`, () => {
    expect(repoConfig).toEqual(fixture.repoPolicy as never)
  })
  it.each(fixture.texts)(`text: $kind`, ({ kind, input, expected }) => {
    const i = input as Record<string, never>
    const text =
      kind === `merged`
        ? mergedText(i.numbers, i.base, i.issues)
        : kind === `conflict`
          ? conflictText(i.number, i.base, i.files, i.attempts)
          : kind === `failing`
            ? failingText(i.number, i.failing, i.attempts)
            : kind === `held`
              ? heldText(i.number, i.reason, i.note ?? null)
              : kind === `merged_now`
                ? mergedNowText(i.number, i.base, i.by, i.red)
                : kind === `merged_side`
                  ? mergedSideText(i.numbers, i.base, i.target)
                : kind === `merge_now_queued`
                  ? mergeNowQueuedText(i.number, i.red, i.behind, i.tested, i.wait)
                  : kind === `pictures`
                    ? picturesText(i.number, i.missing)
                  : kind === `drift`
                    ? driftText(i.number, i.base, i.drift, i.command, i.culprits, i.attempts)
                    : stuckText(i.number, i.reason)
    expect(text).toBe(expected)
  })
  it.each(fixture.mergeNowRules.refusals)(`merge now refusal: $name`, ({ input, expected }) => {
    expect(mergeNowRefusal(input)).toBe(expected)
  })
  it.each(fixture.mergeNowRules.followUps)(`merge now follow-up: $name`, ({ input, expected }) => {
    expect(mergeNowFollowUp(input)).toBe(expected as never)
  })
  it.each(fixture.routing)(`routing: $name`, ({ input, expected }) => {
    expect(prMergeRoute(input as never)).toEqual(expected as never)
  })
  it.each(fixture.assistantBatch)(`assistant: $name`, ({ landed, base, expected }) => {
    expect(assistantBatchLines(landed, base)).toEqual(expected)
  })
  it.each(fixture.stuckRow)(`needs you: $name`, ({ input, expected }) => {
    expect(stuckRow(input as never)).toEqual(expected as never)
  })
  it.each(fixture.heldWake.reasonCases)(`held wake reason: $name`, ({ input, expected }) => {
    expect(prWaitReason(input as never)).toEqual(expected as never)
  })
  it.each(fixture.heldWake.dueCases)(`held wake due: $name`, ({ input, expected }) => {
    expect(heldWakeDue(input)).toEqual(expected as never)
  })
  it.each(fixture.heldWake.targetCases)(`held wake target: $name`, ({ input, expected }) => {
    expect(heldWakeTarget(input)).toEqual(expected)
  })
  it.each(fixture.heldWake.textCases)(`held wake text: $name`, ({ input, expected }) => {
    expect(heldWakeText(input.number, input.reason as never)).toBe(expected)
  })
  it.each(fixture.offlineSince)(`offline since: $name`, ({ input, expected }) => {
    expect(offlineSince(input as never)).toEqual(expected)
  })
  it.each(fixture.statusPill)(`pill: $name`, ({ input, expected }) => {
    expect(statusPill(input as never)).toEqual(expected as never)
  })
  it.each(fixture.menu)(`menu: $name`, ({ input, expected }) => {
    expect(mergeMenuEntries(input as never)).toEqual(expected as never)
  })
})

describe(`merge-train contract`, () => {
  it(`every step lands in a contract prMergeState`, () => {
    for (const c of fixture.steps) expect(contract.prMergeState.values).toContain(c.expected.pr.state)
  })
  it(`the TS unions match the contract enums`, () => {
    const states: PrMergeState[] = [`draft`, `checks`, `queued`, `testing`, `merged`, `conflict`, `failing`, `held`]
    const modes: TeamMergeMode[] = [`auto`, `approval`]
    expect(contract.prMergeState.values).toEqual(states)
    expect(contract.teamMergeMode.values).toEqual(modes)
  })
  it(`auto is the default merge mode`, () => {
    expect(contract.teamMergeMode.values[0]).toBe(`auto`)
  })
  it(`every pill glyph is an icon concept (or THE Spinner)`, () => {
    for (const c of fixture.statusPill) {
      if (c.expected.glyph !== `spinner`) expect(Object.keys(icons.semantic)).toContain(c.expected.glyph)
    }
  })
})
