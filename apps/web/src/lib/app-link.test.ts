import { readFileSync } from "node:fs"
import { join } from "node:path"
import { describe, expect, it } from "vitest"
import { inlineTextLinks } from "./inline-refs"
import { cardLinkOpens, classifyAppLink, expandTeamLinksInMarkdown, isRoutedAppPath, crossAppLink, linkOpenOutcome, linkTeamId, ROUTED_APP_PREFIXES, sessionLinkTeam, type AppLink } from "./app-link"
import planCard from "@exp/domain-contract/fixtures/plan-card.json"

// EXP-1188: the ×4 contract — desktop `domain::app_link`, iOS `AppLinkTests`,
// Android `AppLinkTest` run the same cases.
const fixture = JSON.parse(
  readFileSync(
    join(
      import.meta.dirname,
      `../../../../packages/domain-contract/fixtures/app-link.json`,
    ),
    `utf8`,
  ),
) as {
  origin: string
  team: string
  cases: { name: string; href: string; team?: string | null; link: AppLink }[]
  openCases: { name: string; input: Parameters<typeof linkOpenOutcome>[0]; outcome: string }[]
  sessionTeamCases: { name: string; linkTeam: string; row: { team: string | null; mine: boolean } | null; synced: string[]; team: string | null }[]
  teamSlugCases: { name: string; slug: string; teams: { id: string; slug: string; previousSlugs: string[] }[]; team: string | null }[]
}

describe(`classifyAppLink`, () => {
  for (const c of fixture.cases) {
    it(c.name, () => {
      expect(classifyAppLink(c.href, fixture.origin, c.team === undefined ? fixture.team : c.team)).toEqual(c.link)
    })
  }
})

describe(`expandTeamLinksInMarkdown`, () => {
  const expand = (markdown: string) => expandTeamLinksInMarkdown(markdown, `acme`, `https://app.example`)

  it(`makes a team link absolute`, () => {
    expect(expand(`See [the plan](~/sessions/a/plan/b) and [x](~/issues/EXP-1?y=1).`)).toBe(
      `See [the plan](https://app.example/t/acme/sessions/a/plan/b) and [x](https://app.example/t/acme/issues/EXP-1?y=1).`
    )
  })

  it(`leaves code, other links and refused paths as written`, () => {
    for (const same of [`\`[x](~/inbox)\``, "```\n[x](~/inbox)\n```", `[x](https://a.example/b)`, `[x](~/../admin)`, `~/inbox`]) {
      expect(expand(same)).toBe(same)
    }
  })
})

describe(`sessionLinkTeam`, () => {
  for (const c of fixture.sessionTeamCases) {
    it(c.name, () => {
      expect(sessionLinkTeam(c.linkTeam, c.row, c.synced)).toBe(c.team)
    })
  }
})

describe(`linkTeamId`, () => {
  for (const c of fixture.teamSlugCases) {
    it(c.name, () => {
      expect(linkTeamId(c.slug, c.teams)).toBe(c.team)
    })
  }
})

describe(`linkOpenOutcome`, () => {
  for (const c of fixture.openCases) {
    it(c.name, () => {
      expect(linkOpenOutcome(c.input)).toBe(c.outcome)
    })
  }
})

// Web-only: an `app` link routes in-app only under a prefix the router
// serves; a same-origin resource stays an ordinary link for the browser.
describe(`isRoutedAppPath`, () => {
  const routeTree = readFileSync(join(import.meta.dirname, `../routeTree.gen.ts`), `utf8`)
  const fullPaths = [...new Set([...routeTree.matchAll(/fullPath: '([^']*)'/g)].map((m) => m[1]!))]
  const resources = (path: string) =>
    // #NEW-147: `/mcp/elicit/<id>` is a server handler (it redirects), never a screen.
    path.startsWith(`/api/`) || path.startsWith(`/mcp/`) || path.startsWith(`/.well-known/`) || path === `/robots.txt`

  it(`reads every screen of the route tree as routed`, () => {
    expect(fullPaths.length).toBeGreaterThan(20)
    for (const path of fullPaths.filter((p) => !resources(p))) {
      expect(isRoutedAppPath(path), path).toBe(true)
    }
  })

  it(`leaves the route tree's resources to the browser`, () => {
    const resourcePaths = fullPaths.filter(resources)
    expect(resourcePaths.length).toBeGreaterThan(5)
    for (const path of resourcePaths) expect(isRoutedAppPath(path), path).toBe(false)
  })

  it(`leaves static files and the widget to the browser`, () => {
    for (const path of [
      `/api/attachments/7f3c2a10-0000-4000-8000-000000000001`,
      `/api/attachments/x?poster=1`,
      `/NOTICES.txt`,
      `/widget/v1/demo.html`,
      `/robots.txt`,
      `/favicon.ico`,
    ]) {
      expect(isRoutedAppPath(path), path).toBe(false)
    }
  })

  it(`routes the root, a query on it, and case-insensitive screen prefixes`, () => {
    expect(isRoutedAppPath(`/`)).toBe(true)
    expect(isRoutedAppPath(`/?x=1`)).toBe(true)
    expect(isRoutedAppPath(`/t/acme/chats?tab=guide`)).toBe(true)
    expect(isRoutedAppPath(`/T/acme`)).toBe(true)
    expect(isRoutedAppPath(`/%74/acme`)).toBe(true)
    // #EXP-2027: `/settings/account` is a (team-less) page now.
    expect(isRoutedAppPath(`/settings/account`)).toBe(true)
    expect(isRoutedAppPath(`/nowhere/account`)).toBe(false)
    expect(isRoutedAppPath(`/onboarding#top`)).toBe(true)
  })

  it(`names only route-tree dirs`, () => {
    const firstSegments = new Set(
      fullPaths.filter((p) => !resources(p)).map((p) => p.split(`/`)[1]).filter((s) => s)
    )
    expect([...ROUTED_APP_PREFIXES].sort()).toEqual([...firstSegments].sort())
  })
})

describe(`#EXP-1674: a chat card's links`, () => {
  for (const c of planCard.linkCases as { name: string; href: string; team?: string | null; opens: boolean }[]) {
    it(c.name, () => {
      expect(cardLinkOpens(c.href, planCard.linkOrigin, c.team === undefined ? planCard.linkTeam : c.team)).toBe(c.opens)
    })
  }

  it(`only refs that resolve become links, on the team's short route`, () => {
    const known = (id: string) => (id === `VAPP-203` ? null : `my team`)
    const subtitle = `#VAPP-202 #VAPP-203 merged · V1 #1758`
    const segments = inlineTextLinks(subtitle, { origin: ``, team: null }, known)!
    expect(segments.map((segment) => segment.text).join(``)).toBe(subtitle)
    expect(segments.filter((segment) => segment.href)).toEqual([{ text: `#VAPP-202`, href: `/t/my%20team/issues/VAPP-202` }])
    expect(inlineTextLinks(`#VAPP-203`, { origin: ``, team: null }, known)).toBeNull()
    expect(inlineTextLinks(`no refs`, { origin: ``, team: null }, known)).toBeNull()
  })

  it(`#EXP-2664: a ref links through its issue's own team, not the surface's`, () => {
    const teamOf = (id: string) => (id.startsWith(`EXP-`) ? `exponential` : `erechnung`)
    const segments = inlineTextLinks(`#EXP-2653 and #ER-4`, { origin: ``, team: null }, teamOf)!
    expect(segments.filter((segment) => segment.href)).toEqual([
      { text: `#EXP-2653`, href: `/t/exponential/issues/EXP-2653` },
      { text: `#ER-4`, href: `/t/erechnung/issues/ER-4` },
    ])
  })

  it(`#EXP-2742: a subtitle's \`~/\` and app links link as written`, () => {
    const segments = inlineTextLinks(`PR ~/repos/tools/pulls/7 · https://app.example/t/acme/ci/r1`, { origin: `https://app.example`, team: `acme` }, () => null)!
    expect(segments.filter((segment) => segment.href)).toEqual([
      { text: `~/repos/tools/pulls/7`, href: `~/repos/tools/pulls/7` },
      { text: `https://app.example/t/acme/ci/r1`, href: `https://app.example/t/acme/ci/r1` },
    ])
  })
})

describe(`#EXP-1674: crossAppLink`, () => {
  const screen = (name: string, params: Record<string, string> = {}): AppLink => ({ kind: `appScreen`, teamSlug: `acme`, appSlug: `crm`, screen: name, params })
  const pkg = {
    screens: [
      { template: `home`, title: `Home`, exposed: { description: `The list` } },
      { template: `inner`, title: `Inner` },
      { template: `deal`, title: `Deal`, nav: false, exposed: { description: `A deal`, params: { id: { required: true } } } },
    ],
  }
  const find = (_team: string, slug: string) => (slug === `crm` ? { id: `a-crm`, package: pkg } : null)

  it(`a link at another app needs an exposed screen and its required params`, () => {
    expect(crossAppLink(screen(`deal`, { id: `d1`, admin: `1` }), `a-other`, find)).toEqual(screen(`deal`, { id: `d1` }))
    expect(crossAppLink(screen(`deal`), `a-other`, find)).toBeNull()
    expect(crossAppLink(screen(`inner`), `a-other`, find)).toBeNull()
  })

  it(`a missing app or an unpublished one refuses exactly the same`, () => {
    expect(crossAppLink({ kind: `appHome`, teamSlug: `acme`, appSlug: `gone` }, `a-other`, find)).toBeNull()
    expect(crossAppLink(screen(`deal`, { id: `d1` }), `a-other`, () => ({ id: `a-crm`, package: null }))).toBeNull()
  })

  it(`an app's own screens and every other link stay as they are`, () => {
    expect(crossAppLink(screen(`inner`), `a-crm`, find)).toEqual(screen(`inner`))
    const issue: AppLink = { kind: `issueRef`, teamSlug: `acme`, identifier: `EXP-1` }
    expect(crossAppLink(issue, `a-other`, find)).toEqual(issue)
  })

  it(`the app's home goes to its first navigation screen, when exposed`, () => {
    expect(crossAppLink({ kind: `appHome`, teamSlug: `acme`, appSlug: `crm` }, `a-other`, find)).toEqual(screen(`home`))
  })
})
