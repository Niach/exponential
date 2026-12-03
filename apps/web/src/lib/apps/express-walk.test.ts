// #VAPP-328: what the browser check walks, over the signed v7 samples.
import { describe, expect, test } from "vitest"
import { readFileSync } from "node:fs"
import { resolve } from "node:path"
import { hostView } from "@exp/eengine/express-host"
import { actionReaches, walkScreens, type ActionReach } from "./express-walk"

const view = (id: string) => {
  const projected = hostView(JSON.parse(readFileSync(resolve(__dirname, `../../../../../samples/apps/v7/${id}/package.json`), `utf8`)))
  if (!(`ok` in projected)) throw new Error(`${id} refused`)
  return projected.view
}
const short = (r: ActionReach) => `${r.action}:${r.kind}${r.kind === `overlay` ? `(${r.opener.label})` : ``}`

describe(`walkScreens`, () => {
  test(`every screen in order (nav: false too); no screens = the first template`, () => {
    expect(walkScreens(view(`crm`)).map((s) => s.screen)).toEqual([`pipeline`, `companies`, `contacts`])
    expect(walkScreens(view(`photobook`)).map((s) => s.screen)).toEqual([`albums`, `album`])
    expect(walkScreens(view(`time-tracker`))).toEqual([{ screen: null, template: `month`, params: {}, title: `month` }])
  })
})

describe(`actionReaches`, () => {
  test(`a Form in a Dialog is opened by the press that sets its bound open flag (or a parent with open: true)`, () => {
    expect(actionReaches(view(`time-tracker`)).map(short)).toEqual([`setTarget:press`, `addProject:press`, `log:overlay(Log hours)`, `remove:press`, `edit:press`])
    expect(actionReaches(view(`crm`)).map(short)).toEqual([`addCompany:overlay(Company)`, `addDeal:overlay(Deal)`, `moveDeal:press`])
    expect(actionReaches(view(`leave-planner`)).map(short)).toEqual([`request:overlay(Request leave)`])
  })

  test(`Event(name) forms and presses count as the engine action (erechner)`, () => {
    const r = actionReaches(view(`rechnungen`)).map(short)
    expect(r).toContain(`draftOne:inline`)
    expect(r).toContain(`addContact:inline`)
    expect(r).toContain(`pollInbox:press`)
  })

  test(`an overlay whose only opener repeats per record is unreached`, () => {
    const v = {
      express: { actions: [`edit`] },
      templates: {
        t: {
          components: [
            { id: `root`, component: `Stack`, children: [`list`, `dlg`] },
            { id: `list`, component: `List`, children: { componentId: `row`, path: `/rows` } },
            { id: `row`, component: `Row`, title: `Edit`, on: { press: { functionCall: { "@call": `set`, args: { path: `/d/open`, value: true } } } } },
            { id: `dlg`, component: `Dialog`, open: { "@path": `/d/open` }, children: [`form`] },
            { id: `form`, component: `Form`, name: `f`, on: { submit: { functionCall: { "@call": `actions_edit`, args: {} } } } },
          ],
        },
      },
    }
    expect(actionReaches(v)).toEqual([{ action: `edit`, template: `t`, kind: `unreached`, form: `form`, overlay: `dlg`, why: `its opener repeats per record or has no static label` }])
  })
})
