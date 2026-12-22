import { describe, expect, it, vi } from "vitest"

vi.mock(`@/db/connection`, () => ({ db: {} }))
vi.mock(`@/lib/events`, () => ({ emitEventInTx: vi.fn() }))
vi.mock(`@/lib/emcp/vault`, () => ({ ciSecretSlot: vi.fn(), openSecret: vi.fn(), sealSecret: vi.fn() }))
vi.mock(`@/lib/ci/runs`, () => ({ hashJobToken: vi.fn() }))

const { secretsReachRun, withheldNotice } = await import(`@/lib/ci/secrets`)

// #EXP-2180, #EXP-2861: which runs of a repository may read its CI secrets.
const repo = { provider: `ecode`, defaultBranch: `main`, defaultBranchOverride: null, ciConfig: { enabled: true, protectedDefaultBranch: true } }
const train = `0b6b2c1e-5d3f-4c8a-9a51-2f1d7b0c9e11`

describe(`secretsReachRun (#EXP-2861)`, () => {
  it(`a pull request run sees no secret by default`, () => {
    expect(secretsReachRun({ trigger: `pull_request`, ref: `feat/x` }, repo)).toBe(false)
    // Even when its head branch is named like the default branch.
    expect(secretsReachRun({ trigger: `pull_request`, ref: `main` }, repo)).toBe(false)
  })

  it(`push runs of the protected default branch get them`, () => {
    expect(secretsReachRun({ trigger: `push`, ref: `main` }, repo)).toBe(true)
  })

  it(`a merge-train run and its re-run get them only on the owner's opt-in`, () => {
    const run = { trigger: `merge_train`, ref: `exp-train/${train}`, mergeTrainId: train }
    const allowed = { ...repo, ciConfig: { ...repo.ciConfig, pullRequestSecrets: true } }
    for (const one of [run, { ...run, rerunOf: `r1` }]) {
      expect(secretsReachRun(one, repo)).toBe(false)
      expect(secretsReachRun(one, { ...repo, ciConfig: null })).toBe(false)
      expect(secretsReachRun(one, allowed)).toBe(true)
      expect(secretsReachRun(one, { ...allowed, provider: `github` })).toBe(false)
    }
  })

  it(`an unprotected default branch, or one on another forge, gets nothing`, () => {
    expect(secretsReachRun({ trigger: `push`, ref: `main` }, { ...repo, ciConfig: { enabled: true } })).toBe(false)
    expect(secretsReachRun({ trigger: `push`, ref: `main` }, { ...repo, ciConfig: null })).toBe(false)
    expect(secretsReachRun({ trigger: `push`, ref: `main` }, { ...repo, provider: `github` })).toBe(false)
  })

  it(`a re-run of a push gets them only while its commit is the branch's head`, () => {
    const rerun = { trigger: `push`, ref: `main`, sha: `a1`, rerunOf: `r1` }
    expect(secretsReachRun({ ...rerun, refHead: `a1` }, repo)).toBe(true)
    expect(secretsReachRun({ ...rerun, refHead: `b2` }, repo)).toBe(false)
    expect(secretsReachRun({ ...rerun, refHead: null }, repo)).toBe(false)
  })

  it(`manual runs, tags and other branches get nothing`, () => {
    expect(secretsReachRun({ trigger: `manual`, ref: `main` }, repo)).toBe(false)
    expect(secretsReachRun({ trigger: `tag`, ref: `v1.0.0` }, repo)).toBe(false)
    expect(secretsReachRun({ trigger: `push`, ref: `feat/x` }, repo)).toBe(false)
    expect(secretsReachRun({ trigger: `manual`, ref: `feat/x` }, repo)).toBe(false)
    expect(secretsReachRun({ trigger: `push`, ref: null }, repo)).toBe(false)
    expect(secretsReachRun({ trigger: `schedule`, ref: `main` }, repo)).toBe(false)
  })

  it(`a pushed exp-train look-alike is no merge-train run`, () => {
    const allowed = { ...repo, ciConfig: { ...repo.ciConfig, pullRequestSecrets: true } }
    expect(secretsReachRun({ trigger: `merge_train`, ref: `exp-train/evil`, mergeTrainId: null }, allowed)).toBe(false)
    expect(secretsReachRun({ trigger: `merge_train`, ref: `exp-train/${train}` }, allowed)).toBe(false)
  })

  it(`the default-branch override wins over the forge's default`, () => {
    const overridden = { ...repo, defaultBranchOverride: `trunk` }
    expect(secretsReachRun({ trigger: `push`, ref: `trunk` }, overridden)).toBe(true)
    expect(secretsReachRun({ trigger: `push`, ref: `main` }, overridden)).toBe(false)
  })

  it(`the owner's opt-in lets pull request runs have them, and no push, tag or manual run`, () => {
    const allowed = { ...repo, ciConfig: { enabled: true, pullRequestSecrets: true } }
    expect(secretsReachRun({ trigger: `pull_request`, ref: `feat/x` }, allowed)).toBe(true)
    expect(secretsReachRun({ trigger: `push`, ref: `feat/x` }, allowed)).toBe(false)
    expect(secretsReachRun({ trigger: `manual`, ref: `feat/x` }, allowed)).toBe(false)
    expect(secretsReachRun({ trigger: `tag`, ref: `v1.0.0` }, allowed)).toBe(false)
    expect(secretsReachRun({ trigger: `push`, ref: `main` }, allowed)).toBe(false)
  })

  it(`the withheld notice names the secrets, never a value`, () => {
    const line = withheldNotice([`TOKEN`, `NPM_TOKEN`], `pull_request`)
    expect(line).toContain(`this pull request run`)
    expect(withheldNotice([`TOKEN`], `merge_train`)).toContain(`this merge-train run`)
    expect(line).toContain(`TOKEN, NPM_TOKEN`)
  })
})
