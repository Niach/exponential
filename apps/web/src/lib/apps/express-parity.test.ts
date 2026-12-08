// #VAPP-328: the submit parity check's pure part (express-parity.ts): the
// main actions it presses on every v7 sample, the inputs, the row diff.
import { describe, expect, test } from "vitest"
import crm from "../../../../../samples/apps/v7/crm/package.json"
import leave from "../../../../../samples/apps/v7/leave-planner/package.json"
import standup from "../../../../../samples/apps/v7/standup/package.json"
import tracker from "../../../../../samples/apps/v7/time-tracker/package.json"
import shopify from "../../../../../samples/apps/v7/shopify-rechnungen/package.json"
import { PARITY_UUID, actionParams, hasOptionalDate, idShape, knownDifference, mainActions, parityArgs, portAction, rowDiff, screenDiff, type ReadRow } from "./express-parity"
import { placeholder, stubAnswer, stubPortKinds } from "./express-stub-ports"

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
    // #VAPP-334: no open entry = "" (the dialog's create).
    expect(parityArgs(actionParams(tracker.body, `log`), `create`)).toEqual({ date: `2026-02-28`, hours: 7.25, note: ``, project: ``, entry: `` })
    // #VAPP-337: an edit's plain Text is uuid-shaped (a host must leave it as text).
    expect(parityArgs(params, `edit`, { Entry: `r1` })).toEqual({ date: `2026-12-31`, hours: 0.1, note: PARITY_UUID, project: PARITY_UUID, entry: `r1` })
    expect(parityArgs([{ name: `stage`, type: `enum(lead, active, churned)` }], `edit`)).toEqual({ stage: `active` })
  })
  test(`#VAPP-337: a person param is a uuid-shaped member id; the host's inputs stay unset`, () => {
    expect(parityArgs([{ name: `userId`, type: `Text` }, { name: `who`, type: `Text?` }, { name: `title`, type: `Text` }], `create`)).toEqual({ userId: PARITY_UUID, who: PARITY_UUID, title: `Parity title` })
    expect(parityArgs(actionParams(standup.body, `post`), `create`)).not.toHaveProperty(`me`)
    expect(parityArgs(actionParams(standup.body, `post`), `create`)).not.toHaveProperty(`_today`)
  })
  test(`#VAPP-337: the port phase passes the created row's stored id where a param names a row`, () => {
    const row = `0b6a1d38-6f8e-4a51-9d1c-2d5f8b3c7e10`
    const params = [
      { name: `ids`, type: `List<Text>` },
      { name: `entry`, type: `Text` },
      { name: `userId`, type: `Text` },
      { name: `target`, type: `Ref<Entry>` },
    ]
    expect(parityArgs(params, `port`, { Entry: row, row })).toEqual({ ids: [row], entry: row, userId: PARITY_UUID, target: row })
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

describe(`portAction (#VAPP-337)`, () => {
  test(`the first action besides create and edit that inserts nothing and calls a port`, () => {
    expect(portAction(tracker.body, mainActions(tracker.body))).toEqual({ action: `remove` })
    expect(portAction(crm.body, mainActions(crm.body))).toBeNull()
    expect(portAction({ actions: {} }, { create: null, edit: null })).toBeNull()
  })
})

describe(`screenDiff (#VAPP-337)`, () => {
  test(`a Dec as text and an engine id fail; the paths' own rows compare in place`, () => {
    const six = `0b6a1d38-6f8e-4a51-9d1c-2d5f8b3c7e10`
    const seven = `5d1c9e2a-3b4f-4c6d-8e7f-9a0b1c2d3e4f`
    expect(screenDiff([{ path: `/draft`, value: { hours: 1.5, id: six } }], [{ path: `/draft`, value: { hours: 1.5, id: seven } }], [six], [seven])).toEqual([])
    expect(screenDiff([{ path: `/draft`, value: { hours: 1.5, id: six } }], [{ path: `/draft`, value: { hours: `1.5`, id: `5d1c9e2a3b4f4c6d8e7f9a0b1c2d3e4f` } }], [six], [seven])).toEqual([
      `screen /draft: format 6 {"hours":1.5,"id":"(row 1)"} (object) ≠ format 7 {"hours":"1.5","id":"5d1c9e2a3b4f4c6d8e7f9a0b1c2d3e4f"} (object)`,
    ])
    expect(screenDiff([{ path: `/a`, value: 1 }], [])).toEqual([`screen writes: format 6 1 ≠ format 7 0`])
  })
})

describe(`stub ports (#VAPP-337)`, () => {
  test(`registered kinds stand in; reads get a placeholder of their result type`, () => {
    const body = { ports: { photos: { kind: `device.photos`, ops: [`pick`], scope: {} }, kv: { kind: `kv`, ops: [`get`], scope: {} }, cam: { kind: `device.camera`, ops: [`shoot`], scope: {} }, ui: { kind: `ui`, ops: [`toast`], scope: {} } } }
    const { portKinds, missing } = stubPortKinds(body)
    expect(Object.keys(portKinds).sort()).toEqual([`device.photos`, `kv`, `ui`])
    expect(stubAnswer(body, `photos`, `pick`)).toMatchObject({ result: {} })
    expect(missing).toEqual([`device.camera`])
    expect(stubAnswer(body, `cam`, `shoot`)).toEqual({ error: `portUnavailable` })
    expect(placeholder(`List<Text>`)).toEqual([])
    expect(placeholder(`Text?`)).toBeNull()
    expect(placeholder(`P`, { P: { fields: { n: { type: `Int` }, at: { type: `Date` } } } })).toEqual({ n: 0, at: `2026-12-01` })
    expect(`result` in stubAnswer(body, `kv`, Object.keys((portKinds.kv as { ops: object }).ops)[0]!)).toBe(true)
  })
})

describe(`optional dates and known differences`, () => {
  const post = actionParams(standup.body, `post`)
  test(`(b) an optional Date is the run's day; the empty-date phase leaves it ""`, () => {
    expect(hasOptionalDate(post)).toBe(true)
    expect(parityArgs(post, `create`).date).toBe(`2026-12-01`)
    expect(parityArgs(post, `create`, {}, undefined, { emptyDates: true }).date).toBe(``)
    expect(hasOptionalDate(actionParams(tracker.body, `log`))).toBe(false)
  })
  test(`(c) standup post's empty date is a known difference, by app, action, phase and field only`, () => {
    const line = `outcome: format 6 refused (step 2: records: /date a date (YYYY-MM-DD)) ≠ format 7 committed`
    expect(knownDifference(`exponential-standup`, `post`, `create-empty`, line)?.reason).toMatch(/_today/)
    expect(knownDifference(`exponential.standup`, `post`, `create`, line)).toBeNull()
    expect(knownDifference(`exponential-standup`, `edit`, `create-empty`, line)).toBeNull()
    expect(knownDifference(`exponential-crm`, `post`, `create-empty`, line)).toBeNull()
    expect(knownDifference(`exponential-standup`, `post`, `create-empty`, `row 1 (update): data.today: format 6 "a" ≠ format 7 "b"`)).toBeNull()
  })
})
