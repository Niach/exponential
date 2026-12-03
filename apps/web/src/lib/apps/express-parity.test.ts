// #VAPP-328: the submit parity check's pure part (express-parity.ts): the
// main actions it presses on every v7 sample, the inputs, the row diff.
import { describe, expect, test } from "vitest"
import crm from "../../../../../samples/apps/v7/crm/package.json"
import leave from "../../../../../samples/apps/v7/leave-planner/package.json"
import standup from "../../../../../samples/apps/v7/standup/package.json"
import tracker from "../../../../../samples/apps/v7/time-tracker/package.json"
import shopify from "../../../../../samples/apps/v7/shopify-rechnungen/package.json"
import { actionParams, idShape, mainActions, parityArgs, rowDiff, type ReadRow } from "./express-parity"

describe(`mainActions`, () => {
  test(`each sample's create and edit`, () => {
    expect(mainActions(tracker.body)).toEqual({ create: { action: `log`, kind: `Entry` }, edit: { action: `edit`, target: `entry` } })
    expect(mainActions(crm.body)).toEqual({ create: { action: `addCompany`, kind: `Company` }, edit: { action: `setCompanyStage`, target: `company` } })
    expect(mainActions(standup.body)).toEqual({ create: { action: `post`, kind: `Update` }, edit: { action: `edit`, target: `entry` } })
    expect(mainActions(leave.body)).toEqual({ create: { action: `request`, kind: `Leave` }, edit: null })
  })
  test(`an action whose params need a record value is never the create`, () => {
    expect(mainActions(shopify.body).create).toBeNull()
  })
})

describe(`parityArgs`, () => {
  test(`create leaves optionals empty as a form does; edit fills every param`, () => {
    const params = actionParams(tracker.body, `edit`)
    expect(parityArgs(actionParams(tracker.body, `log`), `create`)).toEqual({ date: `2026-12-01`, hours: 2.5, note: ``, project: `` })
    expect(parityArgs(params, `edit`, { Entry: `r1` })).toEqual({ date: `2026-12-02`, hours: 3.75, note: `Parity note edited`, project: `Parity project edited`, entry: `r1` })
    expect(parityArgs([{ name: `stage`, type: `enum(lead, active, churned)` }], `edit`)).toEqual({ stage: `active` })
  })
})

describe(`rowDiff`, () => {
  const row = (data: Record<string, unknown>, over: Partial<ReadRow> = {}): ReadRow => ({ id: `0b6a1d38-6f8e-4a51-9d1c-2d5f8b3c7e10`, kind: `entry`, data, createdBy: `u1`, authorId: `u1`, ...over })
  test(`same rows: no difference; ids may differ in value, not in shape`, () => {
    expect(rowDiff(row({ hours: 2.5 }), row({ hours: 2.5 }, { id: `5d1c9e2a-3b4f-4c6d-8e7f-9a0b1c2d3e4f` }))).toEqual([])
  })
  test(`types, nulls vs "", absent, kinds and id shapes`, () => {
    expect(rowDiff(row({ hours: 2.5, note: ``, project: null }), row({ hours: `2.5`, note: null }, { kind: `Entry`, id: `0123456789abcdef0123456789abcdef` }))).toEqual([
      `kind: format 6 "entry" (string) ≠ format 7 "Entry" (string)`,
      `id: format 6 uuid (0b6a1d38-6f8e-4a51-9d1c-2d5f8b3c7e10) ≠ format 7 hex32 (0123456789abcdef0123456789abcdef)`,
      `data.hours: format 6 2.5 (number) ≠ format 7 "2.5" (string)`,
      `data.note: format 6 "" (string) ≠ format 7 null (null)`,
      `data.project: format 6 null (null) ≠ format 7 (absent)`,
    ])
    expect(idShape(`x`)).toBe(`other`)
  })
})
