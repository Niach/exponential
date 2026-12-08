import { describe, expect, it } from "bun:test"
import fixture from "../fixtures/settings-nav.json" with { type: "json" }
import {
  SETTINGS_DIALOG_GROUPS,
  SETTINGS_DIALOG_PAGES,
  SETTINGS_DIALOG_PHONE,
  SETTINGS_SEARCH_INDEX,
  settingsDialogGroups,
  settingsLinkTarget,
  settingsPageHead,
  settingsSearch,
  settingsSearchHead,
  settingsSearchView,
  type SettingsDialogPlatform,
} from "./settings-dialog"

const dialog = fixture.dialog

describe(`settings-nav.json dialog (#EXP-2549)`, () => {
  it(`every group item is a page (or @devices), every page is in a group or the phone list`, () => {
    const items = [...SETTINGS_DIALOG_GROUPS, ...SETTINGS_DIALOG_PHONE.groups].flatMap((g) => g.items)
    for (const item of items) if (item !== `@devices`) expect(SETTINGS_DIALOG_PAGES[item]).toBeDefined()
    for (const id of Object.keys(SETTINGS_DIALOG_PAGES)) expect(items).toContain(id)
  })
  it(`the index names only pages, and every page (but About) has rows`, () => {
    for (const id of Object.keys(SETTINGS_SEARCH_INDEX)) expect(SETTINGS_DIALOG_PAGES[id]).toBeDefined()
    for (const id of Object.keys(SETTINGS_DIALOG_PAGES)) {
      if (id === `about`) continue
      expect(SETTINGS_SEARCH_INDEX[id]?.rows.length ?? 0).toBeGreaterThan(0)
    }
  })
  for (const c of dialog.dialogCases) {
    it(`dialogCases: ${c.name}`, () => {
      const groups = settingsDialogGroups({
        platform: c.platform as SettingsDialogPlatform,
        isOwner: c.role === `owner`,
        isCloud: c.cloud,
        device: c.device,
        devices: c.devices,
        teams: c.teams,
      })
      expect(groups).toEqual(c.expected)
    })
  }
  for (const c of dialog.linkCases) {
    it(`linkCases: ${c.name}`, () => {
      expect(
        settingsLinkTarget(c.path, {
          platform: c.platform as SettingsDialogPlatform,
          isOwner: c.role === `owner`,
          isCloud: c.cloud,
          currentTeam: c.currentTeam,
          thisDevice: c.thisDevice,
        })
      ).toEqual(c.expected)
    })
  }
  for (const c of dialog.searchCases) {
    it(`searchCases: ${c.name}`, () => {
      const results = settingsSearch(c.query, {
        platform: c.platform as SettingsDialogPlatform,
        isOwner: c.role === `owner`,
        isCloud: c.cloud,
        device: c.device,
        devices: c.devices,
        teams: c.teams,
      })
      expect(results.map((g) => ({ page: g.page, rows: g.rows.map((r) => r.label) }))).toEqual(c.expected)
      const view = settingsSearchView(c.query, {
        platform: c.platform as SettingsDialogPlatform,
        isOwner: c.role === `owner`,
        isCloud: c.cloud,
        device: c.device,
        devices: c.devices,
        teams: c.teams,
      })
      expect(view).toEqual(c.view as never)
    })
  }
  for (const c of dialog.headCases) {
    it(`headCases: ${c.name}`, () => {
      expect(settingsPageHead(c.page, { team: c.team, device: c.device, deviceName: c.deviceName })).toEqual(c.expected)
    })
  }
  it(`the results head counts rows and pages`, () => {
    expect(settingsSearchHead(` digest `, [{ page: `notifications`, rows: [{ label: `a` }, { label: `b` }] }, { page: `general`, rows: [{ label: `c` }] }])).toEqual({
      title: `Results for “digest”`,
      caption: `3 settings on 2 pages`,
    })
    expect(settingsSearchHead(`x`, [{ page: `security`, rows: [{ label: `a` }] }]).caption).toBe(`1 setting on 1 page`)
  })
})
