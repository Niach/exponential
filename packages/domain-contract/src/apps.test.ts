import { describe, expect, test } from "bun:test"
import fixture from "../fixtures/apps.json" with { type: "json" }
import { eventRunRow } from "./apps"
import { accountCaption, accountRow, automationDropped, automationSponsor, upstreamPicker, policyCaption, type PolicyLevel, type PolicyOp, appMediaAllowed, appUploadPath, appUploadTarget, withUploadedUrl, automationRow, type AutomationRowInput, canPublish, editorBrief, editorDevice, editorHeader, editorPill, editorTab, needsUpdateLabel, publishDraftLabel, publishLabel, restoreLabel, grantVersion, listPill, previewTemplate, previewTemplates, runAsOptions, shownVersion, slugify, sortApps, versionLabel, versionMigration, type VersionMigration, versionRow, webhookRow } from "./apps"
import { screenParamsFromQuery, screenPath, screenShell, screenStep, surfaceState, type AppScreenRef } from "./apps"
import { rollbackBody, rollbackTitle, rollbackWarns } from "./apps"

describe(`apps (VAPP-110)`, () => {
  test.each(fixture.slugifyCases)(`slugify %j`, (c) => {
    expect(slugify(c.name, (c as { taken?: string[] }).taken ?? [])).toBe(c.slug)
  })
  test.each(fixture.versionLabelCases)(`versionLabel %j`, (c) => {
    expect(versionLabel(c.headVersion)).toBe(c.label)
  })
  test.each(fixture.migrationCases.cases)(`migration (R8) $name`, (c) => {
    expect(versionMigration(c.row as VersionMigration)).toBe(c.expected)
  })
  test.each(fixture.rollbackCases.cases)(`rollback warning (#VAPP-256) $name`, (c) => {
    expect(rollbackWarns(c.published, c.target, c.rows)).toBe(c.warns)
  })
  test(`a version's actions name it (#EXP-2999)`, () => {
    expect([publishLabel(1), restoreLabel(1), needsUpdateLabel(1)]).toEqual([`Publish v1`, `Restore v1 as draft`, `v1 needs an update`])
  })
  test(`the rollback prompt names the target`, () => {
    expect(rollbackTitle(2)).toBe(`Roll back to v2?`)
    expect(rollbackBody(2)).toBe(`Rollback doesn't reverse migrated data. Records stay in the newer shape, and v2 can refuse edits to them.`)
  })
  test.each(fixture.publishCases.cases)(`publish (V1) $name`, (c) => {
    expect(shownVersion(c.app, c.editing, c.viewing)).toBe(c.shown)
    expect(canPublish(c.app)).toBe(c.canPublish)
    expect(grantVersion(c.app)).toBe(c.grant)
    expect(listPill(c.app)).toBe(c.pill)
    expect(editorPill(c.app)).toBe(c.editorPill)
    expect(publishDraftLabel(c.app)).toBe(c.publishLabel)
    expect(c.rows.map(([n]) => [n, versionRow(c.app, n as number)])).toEqual(c.rows)
  })
  test.each(fixture.editorDeviceCases)(`editorDevice (#FEED-204) $name`, (c) => {
    expect(editorDevice(c.root, c.candidates, c.remembered, (c as { slot?: string }).slot ?? null)).toEqual(c.expected)
  })
  test.each(fixture.editorHeaderCases)(`editorHeader (#EXP-1729) $name`, (c) => {
    expect(editorHeader(c.root, c.device)).toEqual(c.expected)
  })
  test.each(fixture.automationRowCases.cases)(`automationRow (#VAPP-220) $name`, (c) => {
    expect(automationRow(c.row as AutomationRowInput)).toEqual(c.expected)
  })
  test.each(fixture.accountRowCases.cases)(`accountRow (#VAPP-243) $name`, (c) => {
    expect(accountRow(c.row)).toEqual(c.expected as never)
  })
  test.each(fixture.upstreamPickerCases.cases)(`upstreamPicker (#VAPP-254) $name`, (c) => {
    expect(upstreamPicker(c.row, c.servers)).toEqual(c.expected)
    expect(accountCaption(c.row)).toBe(c.caption)
  })
  test.each(fixture.policyRowCases.cases)(`policyCaption (#VAPP-243) $name`, (c) => {
    expect(policyCaption(c.policy as Record<PolicyOp, PolicyLevel>)).toBe(c.expected)
  })
  test.each(fixture.automationSponsorCases.cases)(`automationSponsor (#VAPP-243) $name`, (c) => {
    expect(automationSponsor(c.paused, c.sponsorName)).toBe(c.expected)
  })
  test.each(fixture.automationDroppedCases.cases)(`automationDropped (#VAPP-255) $name`, (c) => {
    expect(automationDropped(c.n)).toBe(c.expected)
  })
  test.each(fixture.webhookRowCases.cases)(`webhookRow (#VAPP-238) $name`, (c) => {
    expect(webhookRow(c.row, c.isOwner)).toEqual(c.expected as never)
  })
  test.each(fixture.surfaceStateCases)(`surfaceState (#VAPP-251) $name`, (c) => {
    expect(surfaceState(c.hasPackage, c.applied, c.hasSurface)).toBe(c.state as never)
  })
  test.each(fixture.sortAppsCases)(`sortApps %j`, (c) => {
    expect(sortApps(c.apps).map((a) => a.slug)).toEqual(c.order)
  })
  test(`the editor brief names the slug and the three MCP calls`, () => {
    const brief = editorBrief({ name: `Team dashboard`, slug: `team-dashboard`, headVersion: 3 })
    expect(brief).toContain(`slug \`team-dashboard\``)
    expect(brief).toContain(`v3`)
    for (const op of [`"get"`, `"catalog"`, `"upsert"`, `"records_upsert"`, `"records_list"`]) expect(brief).toContain(op)
  })
  test(`a draft's brief asks the agent to name it`, () => {
    expect(editorBrief({ name: `Untitled app`, slug: `untitled-app`, headVersion: 0 })).toContain(`pass name, icon, color and description`)
    expect(editorBrief({ name: `Team dashboard`, slug: `team-dashboard`, headVersion: 1 })).not.toContain(`DRAFT`)
  })
  test.each(fixture.runAsCases)(`runAsOptions %j`, (c) => {
    expect(runAsOptions(c.members, c.me, c.role)).toEqual(c.options as never)
  })
  test.each(fixture.templateCases)(`previewTemplate %j`, (c) => {
    const pkg = { templates: Object.fromEntries(c.templates.map((id) => [id, {}])) }
    expect(previewTemplates(pkg)).toEqual(c.list)
    expect(previewTemplate(pkg, c.picked)).toBe(c.shown)
  })
  test.each(fixture.editorTabCases)(`editorTab %j`, (c) => {
    expect(editorTab(c.requested, c.phone)).toEqual({ tab: c.tab, sheet: c.sheet } as never)
  })
})

describe(`appMediaAllowed (VAPP-157)`, () => {
  test.each(fixture.mediaPolicy.cases)(`$src`, (c) => {
    expect(appMediaAllowed(c.src, fixture.mediaPolicy.origin)).toBe(c.expected)
  })
})

describe(`appFiles (VAPP-221)`, () => {
  test(`uploadPath`, () => expect(appUploadPath(`a1`)).toBe(`/api/apps/a1/files`))
  test.each(fixture.appFiles.targetCases)(`appUploadTarget $$why`, (c) => expect(appUploadTarget(c.components as never, c.name)).toBe(c.expected))
  test.each(fixture.appFiles.urlCases)(`withUploadedUrl $$why`, (c) => expect(withUploadedUrl(c.list, c.fileName, c.url)).toEqual(c.expected))
})
// VAPP-218: the screens contract.
test.each(fixture.screenShellCases)(`screenShell %j`, (c) => expect(screenShell(c.screens, c.phone)).toBe(c.shell as never))
test.each(fixture.screenStepCases)(`screenStep $$why`, (c) => expect(screenStep(c.shown as AppScreenRef, c.previous as AppScreenRef | null, c.target as AppScreenRef)).toBe(c.step as never))
test.each(fixture.screenPathCases)(`screenPath %j`, (c) => expect(screenPath(c.teamSlug, c.appSlug, c.screen, c.params as Record<string, string>)).toBe(c.path))
test.each(fixture.screenQueryCases)(`screenParamsFromQuery %j`, (c) => expect(screenParamsFromQuery(c.query)).toEqual(c.params))

// #EXP-1850: the Events tab's Recent runs rows.
describe(`eventRunRow`, () => {
  for (const entry of fixture.eventsTab.runCases) {
    test(entry.name, () => {
      expect(eventRunRow(entry.run as never, entry.triggers as never)).toEqual(entry.expected as never)
    })
  }
})
