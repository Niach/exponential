import { appTriggerIssues, automationAsTrigger, keepUnknownKinds, mergeTriggerWrite, triggerAutomationName } from "@/lib/agents/app-triggers"
import { describe, expect, it } from "vitest"
import { APP_CATALOG_SECTIONS, APP_SOURCE_NAMES, APP_UNPAINTED, appCatalogText, appExtension, appPackageIssues, componentCatalogText, linkableScreens, migratedPackageIssues, unpaintedComponents, upstreamIssues, validateAppPackage } from "@/lib/apps/package"
import type { ExtensionDef } from "@exponential_app/eui"
import emcp from "@exp/emcp/fixtures/exposes.json" with { type: "json" }

// VAPP-110 / VAPP-107: what a stored app package may be.

const pkg = (over: Record<string, unknown> = {}) => ({
  formatVersion: 6,
  id: `acme.board`,
  name: `Board`,
  version: `1.0.0`,
  catalogId: `https://ui.exponential.at/catalogs/exponential-app/v1`,
  sources: [`exp:issues`],
  templates: {
    main: {
      bindings: [{ path: `/issues`, source: `exp:issues?board=b1&limit=5` }],
      components: [{ id: `root`, component: `Text`, text: { "@path": `/issues/count` } }],
    },
  },
  ...over,
})

describe(`validateAppPackage`, () => {
  it(`accepts a package that declares the sources it binds`, () => {
    expect(validateAppPackage(pkg()).id).toBe(`acme.board`)
  })

  it(`refuses a package without a sources list`, () => {
    const { sources: _omit, ...rest } = pkg()
    expect(() => validateAppPackage(rest)).toThrow(/must declare sources/)
  })

  it(`refuses a binding to a source the package did not declare`, () => {
    expect(() => validateAppPackage(pkg({ sources: [`exp:devices`] }))).toThrow(/not in the package's sources/)
  })

  it(`#VAPP-230: an upstream binding names a declared upstream`, () => {
    const up = (over: Record<string, unknown>) =>
      pkg({ sources: [`upstream:crm/*`], templates: { main: { bindings: [{ path: `/mrr`, source: `upstream:crm/mrr?months=3` }], components: [{ id: `root`, component: `Text`, text: { "@path": `/mrr/total` } }] } }, ...over })
    expect(validateAppPackage(up({ upstreams: [`crm`] })).id).toBe(`acme.board`)
    expect(validateAppPackage(up({ upstreams: [`crm`], sources: [`upstream:*`] })).id).toBe(`acme.board`)
    expect(() => validateAppPackage(up({ upstreams: [] }))).toThrow(/does not declare/)
    expect(() => validateAppPackage(up({ upstreams: [`crm`], sources: [`upstream:crm/*`, `upstream:crm`] }))).toThrow(/not an upstream:<server>\/<tool> source/)
  })

  it(`refuses a source no app host resolves`, () => {
    expect(() => validateAppPackage(pkg({ sources: [`exp:issues`, `exp:secrets`] }))).toThrow(/exp:secrets/)
    expect(() => validateAppPackage(pkg({ sources: [`exp:issues`, `exp:records`] }))).toThrow(/exp:records/)
  })

  it(`refuses a package without format version 6`, () => {
    const { formatVersion: _omit, ...rest } = pkg()
    expect(() => validateAppPackage(rest)).toThrow(/formatVersion is required \(6\)/)
    expect(() => validateAppPackage(pkg({ formatVersion: 1 }))).toThrow(/format version 1 is no longer read; 6 is required/)
  })

  it(`names the host sources and the sources rule in the catalog`, () => {
    const text = appCatalogText()
    for (const name of APP_SOURCE_NAMES) expect(text).toContain(name)
    expect(text).toContain(`sources: [`)
  })
})

// VAPP-161: the package format version 6 on Exponential's hosts.
describe(`validateAppPackage: format version 6`, () => {
  const records = { entry: { schema: { type: `object`, properties: { hours: { type: `number` } } } } }
  const neutral = (over: Record<string, unknown> = {}) =>
    pkg({
      sources: [`records:*`],
      records,
      functions: [`records_*`],
      templates: { main: { bindings: [{ path: `/entries`, source: `records:entry?mine=1` }], components: [{ id: `root`, component: `Text`, text: { "@path": `/entries/count` } }] } },
      ...over,
    })

  it(`accepts the neutral records spelling`, () => {
    expect(validateAppPackage(neutral()).id).toBe(`acme.board`)
    expect(validateAppPackage(neutral({ sources: [`records:entry`] })).id).toBe(`acme.board`)
  })

  it(`refuses a records binding to an undeclared kind`, () => {
    expect(() => validateAppPackage(neutral({ records: {} }))).toThrow(/records:entry names no declared kind/)
  })

  it(`refuses tools: Exponential's app hosts run none`, () => {
    expect(() => validateAppPackage(neutral({ tools: { weather: { kind: `mcp`, title: `Weather`, url: `https://mcp.example.com` } } }))).toThrow(/run no package tools/)
  })

  it(`checks extensions against the app extension`, () => {
    const id = `https://ui.exponential.at/catalogs/exponential-app/v1`
    expect(validateAppPackage(neutral({ extensions: [{ id, version: `1.0.0`, components: [`IssueRow`] }] })).id).toBe(`acme.board`)
    expect(() => validateAppPackage(neutral({ extensions: [{ id, version: `1.0.0`, components: [`Nope`] }] }))).toThrow(/has no component Nope/)
    expect(() => validateAppPackage(neutral({ extensions: [{ id: `https://acme.example/x/v1`, version: `1.0.0` }] }))).toThrow(/not available on this host/)
  })

  it(`refuses a newer format version`, () => {
    expect(() => validateAppPackage(neutral({ formatVersion: 7 }))).toThrow(/format version 7 is newer than this host/)
  })

  it(`refuses format 5: 0.9 ended on the flag day (round 9 §12)`, () => {
    expect(() => validateAppPackage(pkg({ formatVersion: 5 }))).toThrow(/format version 5 is no longer read; 6 is required/)
  })

  it(`names the neutral spelling in the catalog`, () => {
    const text = appCatalogText()
    expect(text).toContain(`records:<kind>`)
    expect(text).toContain(`records_upsert`)
    expect(text).toContain(`formatVersion: 6`)
    expect(text).toContain(`issues_update_status,`)
    expect(text).not.toContain(`issues.update_status`)
    expect(text).not.toContain(`exp:records`)
    expect(text).not.toContain(`harness_records`)
  })
})

// VAPP-180: an app's exposed MCP tools: the SDK checks the format, the host
// adds eMCP's action rules (offered, grantable, not destructive by its args)
// and the team's MCP servers.
describe(`validateAppPackage: exposes`, () => {
  const records = { entry: { schema: { type: `object`, properties: { hours: { type: `number` } } } } }
  const withExposes = (exposes: unknown[], upstreams: string[] = [`crm`]) => pkg({ records, upstreams, exposes })

  it.each(emcp.validateCases)(`$name`, (c) => {
    const records = Object.fromEntries(c.context.kinds.map((k) => [k, { schema: { type: `object`, properties: {} } }]))
    const run = () => validateAppPackage(pkg({ records, upstreams: c.context.upstreams, exposes: c.exposes }))
    if (c.expected.length === 0) expect(run().exposes).toHaveLength(c.exposes.length)
    else expect(run).toThrow(/exposes|upstream/)
  })

  it(`refuses an action that is not an offered operation, owner-only or destructive by its args`, () => {
    const one = (run: unknown) => [{ name: `t`, title: `T`, description: `T.`, input: { type: `object`, properties: { s: { type: `string` } } }, access: `write`, run }]
    expect(() => validateAppPackage(withExposes(one({ action: `harness_toast`, args: {} })))).toThrow(/exponential_<noun>_<op> operations/)
    expect(() => validateAppPackage(withExposes(one({ action: `exponential_people_invites_create`, args: {} })))).toThrow(/owner-only/)
    expect(() => validateAppPackage(withExposes(one({ action: `exponential_sessions_send`, args: { sessionId: `\${input.s}`, stop: true } })))).toThrow(/destructive call/)
    expect(validateAppPackage(withExposes(one({ action: `exponential_sessions_send`, args: { sessionId: `\${input.s}`, text: `hi` } }))).exposes).toHaveLength(1)
  })

  it(`upstreams name MCP servers of the app's team`, () => {
    const valid = validateAppPackage(withExposes([], [`crm`, `github`]))
    expect(upstreamIssues(valid, [`crm`, `github`])).toEqual([])
    expect(upstreamIssues(valid, [`crm`])).toEqual([{ path: `/upstreams`, message: `upstreams github are not MCP servers of this team: the team has crm` }])
    expect(upstreamIssues(valid, [])[0]!.message).toMatch(/no MCP servers yet/)
  })

  it(`documents exposes in the catalog`, () => {
    const text = appCatalogText()
    expect(text).toContain(`# Exposed MCP tools`)
    for (const word of [`records:`, `action:`, `upstream:`, `upstreams:`, `\${input.`]) expect(text).toContain(word)
  })
})

describe(`automations are the app agent's triggers (#EXP-1829)`, () => {
  const records = { request: { schema: { type: `object`, properties: { title: { type: `string` } } } } }
  const id = `11111111-2222-4333-8444-555555555555`
  const runOn = (over: Record<string, unknown> = {}) => ({ id, enabled: true, kind: `record`, record: `request`, op: `create`, run: { records: { op: `upsert`, kind: `request`, data: { title: `\${record.title}` } } }, ...over }) as never

  it(`refuses a package carrying automations, pointing at the agent`, () => {
    expect(() => validateAppPackage(pkg({ records, automations: [] }))).toThrow(/agent's triggers/)
  })

  it(`checks a run trigger like an automation`, () => {
    expect(appTriggerIssues([runOn()], pkg({ records }))).toEqual([])
    expect(appTriggerIssues([runOn({ kind: `schedule`, cron: `* * * * *`, record: undefined, op: undefined })], pkg({ records })).map((i) => i.code)).toContain(`scheduleTooOften`)
    expect(appTriggerIssues([runOn({ run: { action: `exponential_apps_records_upsert`, args: {} } })], pkg({ records })).map((i) => i.code)).toContain(`chain`)
    expect(appTriggerIssues([runOn({ run: { action: `exponential_issues_delete`, args: {} } })], pkg({ records })).map((i) => i.code)).toContain(`destructive`)
    expect(appTriggerIssues([runOn({ record: `nope` })], pkg({ records })).map((i) => i.code)).toContain(`kind`)
  })

  it(`app kinds and runs need an app's agent`, () => {
    expect(appTriggerIssues([runOn()], null)).toEqual([{ index: 0, code: `appOnly` }])
    expect(appTriggerIssues([{ id, enabled: true, kind: `event`, name: `pr.merged`, prompt: `Look at \${event.title}` } as never], null)).toEqual([])
    expect(appTriggerIssues([{ id, enabled: true, kind: `schedule`, cron: `0 8 * * *`, prompt: `\${record.title}` } as never], null)).toEqual([{ index: 0, code: `template` }])
  })

  it(`a kept trigger keeps its prompt and run unless the write names them`, () => {
    const stored = [{ ...(runOn() as object), prompt: `p` }] as never
    const [kept] = mergeTriggerWrite(stored, [{ id, enabled: false, kind: `record`, record: `request`, op: `create` }])
    expect(kept).toMatchObject({ id, enabled: false, prompt: `p`, run: { records: { op: `upsert` } } })
    const [cleared] = mergeTriggerWrite(stored, [{ id, enabled: true, kind: `record`, record: `request`, op: `create`, prompt: null, run: null }])
    expect(cleared).not.toHaveProperty(`prompt`)
    expect(cleared).not.toHaveProperty(`run`)
    const [fresh] = mergeTriggerWrite(stored, [{ enabled: true, kind: `event`, name: `pr.merged` }])
    expect(fresh!.id).toMatch(/^[0-9a-f-]{36}$/)
  })

  it(`a Check in tag stays only on the same cron (#EXP-1835)`, () => {
    const stored = [{ id, enabled: true, kind: `schedule`, cron: `0 * * * *`, preset: `1h` }] as never
    expect(mergeTriggerWrite(stored, [{ id, enabled: false, kind: `schedule`, cron: `0 * * * *` }])[0]).toMatchObject({ preset: `1h`, enabled: false })
    expect(mergeTriggerWrite(stored, [{ id, enabled: true, kind: `schedule`, cron: `5 * * * *` }])[0]).not.toHaveProperty(`preset`)
  })

  it(`a writer replaces only the kinds it shows`, () => {
    const hook = { id: `22222222-2222-4333-8444-555555555555`, enabled: true, kind: `webhook`, name: `stripe` } as never
    const sched = { id, enabled: true, kind: `schedule`, cron: `0 8 * * *` } as never
    expect(keepUnknownKinds([sched, hook], []).map((t) => t.id)).toEqual([`22222222-2222-4333-8444-555555555555`])
    expect(keepUnknownKinds([sched, hook], [], [`schedule`, `event`, `record`, `webhook`])).toEqual([])
  })

  it(`an old automation becomes a trigger`, () => {
    const run = { records: { op: `upsert`, kind: `request`, data: { title: `x` } } }
    expect(automationAsTrigger({ name: `a`, on: { schedule: { cron: `0 8 * * *` } }, run } as never, { teamZone: `Europe/Vienna`, ownSlug: `requests`, id })).toEqual({ id, enabled: true, kind: `schedule`, cron: `0 8 * * *`, tz: `Europe/Vienna`, run })
    expect(automationAsTrigger({ name: `a`, on: { webhook: { name: `stripe` } }, run: { agent: `requests`, prompt: `Handle it` } } as never, { teamZone: null, ownSlug: `requests`, id })).toEqual({ id, enabled: true, kind: `webhook`, name: `stripe`, prompt: `Handle it` })
    expect(automationAsTrigger({ name: `a`, on: { event: `pr.merged` }, run: { agent: `triage`, prompt: `p` } } as never, { teamZone: null, ownSlug: `requests`, id })).toEqual({ id, enabled: true, kind: `event`, name: `pr.merged`, run: { agent: `triage`, prompt: `p` } })
    expect(triggerAutomationName(id)).toBe(`t_11111111222243338444555555555555`)
  })

  it(`documents triggers in the catalog`, () => {
    const text = appCatalogText()
    expect(text).toContain(`# Triggers`)
    for (const word of [`\${record.`, `\${event.`, `\${firedAt}`, `exponential_agents_write`, `"webhook"`]) expect(text).toContain(word)
  })
})

// #FEED-201: how a screen is declared and drawn, in the text agents read.
it(`documents the screen manifest in the catalog`, () => {
  const text = appCatalogText()
  expect(text).toContain(`# Screens`)
  for (const word of [`screens: [{template, title`, `nav?: false`, `exposed?:`, `widget?:`, `Array order`, `≤ 5`, `sidebar rows`, `bottom tab bar`]) expect(text).toContain(word)
})

// #EXP-1674: `apps get`'s link list and the reserved query keys.
describe(`linkableScreens`, () => {
  const screens = [
    { template: `home`, title: `Home` },
    { template: `deal`, title: `Deal`, nav: false, exposed: { description: `A deal`, params: { id: { required: true, description: `Its id` }, tab: {} } } },
    { template: `hidden`, title: `Hidden`, nav: false },
  ]

  it(`lists navigation and exposed screens with a ready link`, () => {
    expect(linkableScreens(`my crm`, { screens })).toEqual([
      { screen: `home`, title: `Home`, nav: true, exposed: false, params: {}, link: `~/apps/my%20crm/home` },
      { screen: `deal`, title: `Deal`, nav: false, exposed: true, description: `A deal`, params: { id: { required: true, description: `Its id` }, tab: { required: false } }, link: `~/apps/my%20crm/deal?id=<id>` },
    ])
    expect(linkableScreens(`x`, null)).toEqual([])
  })

  it(`refuses a contract naming a key a link's query never carries`, () => {
    const template = Object.values(pkg().templates)[0]
    const templates = { home: template, deal: template }
    const reserved = [{ template: `home`, title: `Home` }, { template: `deal`, title: `Deal`, nav: false, exposed: { description: `A deal`, params: { tab: {} } } }]
    expect(appPackageIssues(pkg({ templates, screens: reserved })).map((issue) => issue.path)).toContain(`/screens/1/exposed/params/tab`)
  })
})

describe(`apps catalog sections (#FEED-218)`, () => {
  const full = appCatalogText()
  const parts = APP_CATALOG_SECTIONS.filter((name) => name !== `index`)

  it(`the full text is every section but the index, in order`, () => {
    expect(appCatalogText([...parts])).toBe(full)
    expect(parts.map((name) => appCatalogText([name])).join(`\n\n`)).toBe(full)
  })

  it(`a section is a part of the full text, in the catalog's order whatever the order asked`, () => {
    for (const name of parts) expect(full).toContain(appCatalogText([name]))
    expect(appCatalogText([`sources`, `package`])).toBe(`${appCatalogText([`package`])}\n\n${appCatalogText([`sources`])}`)
  })

  it(`the index lists every component on one line, far smaller than the props`, () => {
    const index = appCatalogText([`index`])
    expect(index).toContain(`Stack (children): `)
    expect(index.length).toBeLessThan(appCatalogText([`components`]).length / 3)
  })

  it(`names the sections an unknown name could have meant`, () => {
    expect(appCatalogText([`nope`])).toBe(`No such section: nope (sections: ${APP_CATALOG_SECTIONS.join(`, `)})`)
  })

  it(`says member ids are user ids`, () => {
    expect(appCatalogText([`records`])).toContain(`USER id (exponential_people id, never its memberId)`)
    expect(appCatalogText([`tests`])).toContain(`as?: a user id`)
  })
})

describe(`natives every client paints (#FEED-325)`, () => {
  const using = (component: string, props: Record<string, unknown> = {}) =>
    pkg({ templates: { main: { bindings: [{ path: `/issues`, source: `exp:issues?board=b1&limit=5` }], components: [{ id: `root`, component: `Stack`, children: [`x`] }, { id: `x`, component, ...props }] } } })

  it(`accepts the natives painted on all four clients`, () => {
    expect(validateAppPackage(using(`LiveDot`, { tone: `live`, ping: true })).id).toBe(`acme.board`)
    expect(validateAppPackage(using(`IconDisc`, { icon: `nav-devices` })).id).toBe(`acme.board`)
    expect(validateAppPackage(using(`LabelChip`, { name: `bug`, color: `#EF4444` })).id).toBe(`acme.board`)
  })

  it(`refuses a native one client cannot draw, naming the platforms`, () => {
    expect(() => validateAppPackage(using(`DiffCounts`, { additions: 1, deletions: 2 }))).toThrow(/DiffCounts is not drawn by Exponential's ios, android, desktop app hosts/)
    expect(() => validateAppPackage(using(`DecisionCard`, { kind: `question`, text: `Which?` }))).toThrow(/DecisionCard is not drawn by Exponential's web, ios, android, desktop/)
  })

  it(`refuses a macro that expands to an unpainted native`, () => {
    expect(APP_UNPAINTED.get(`IssueChip`)).toEqual([`ios`, `android`, `desktop`])
    expect(APP_UNPAINTED.has(`LabelChip`)).toBe(false)
    expect(appPackageIssues(using(`IssueChip`, { identifier: `EXP-1`, status: { icon: `status-done` } }))).toEqual([
      { path: `/templates/main/components/1/component`, message: expect.stringContaining(`IssueChip is not drawn`) },
    ])
  })

  it(`a stored package using one still loads (the migration's checks skip the rule)`, () => {
    expect(migratedPackageIssues(using(`DiffCounts`, { additions: 1, deletions: 2 }))).toEqual([])
  })

  it(`a native one client does not paint is unpainted, and so is a macro expanding to it`, () => {
    const extension = {
      ...appExtension,
      components: {
        Dot: { kind: `native`, description: `d`, props: {} },
        Wrap: { kind: `macro`, description: `w`, props: {} },
        Plain: { kind: `macro`, description: `p`, props: {} },
      },
      macros: {
        Wrap: { recipeProps: [], root: { part: `root`, component: `Stack`, children: [{ part: `dot`, component: `Dot` }] } },
        Plain: { recipeProps: [], root: { part: `root`, component: `Text` } },
      },
    } as unknown as ExtensionDef
    const missing = unpaintedComponents(extension, { web: [`Dot`], ios: [`Dot`], android: [], desktop: [`Dot`] })
    expect(Object.fromEntries(missing)).toEqual({ Dot: [`android`], Wrap: [`android`] })
  })

  it(`the catalog the agents read leaves the unpainted ones out`, () => {
    const text = `${appCatalogText()}\n${appCatalogText([`index`])}`
    expect(text).toContain(`LiveDot`)
    expect(text).toContain(`LabelChip`)
    for (const name of APP_UNPAINTED.keys()) expect(text).not.toMatch(new RegExp(`\\b${name}\\b`))
    expect(componentCatalogText([`DecisionCard`])).toBe(`DecisionCard: no such component`)
  })
})
