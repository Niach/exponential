import { describe, expect, it } from "vitest"
import { shellPlace } from "@/components/team/app-shell-outlet"

// #PERF-26: the root renders THE app chrome around both of its layout
// routes; the place it reads keeps one chrome mounted from a team-less page
// to a team page (and between teams), and none elsewhere.
const user = { id: `u1`, email: `a@b.c` } as never
const root = { routeId: `__root__`, params: {}, context: {} }

describe(`shellPlace`, () => {
  it(`reads a team page's team and user`, () => {
    expect(
      shellPlace([root, { routeId: `/t/$teamSlug`, params: { teamSlug: `acme`, boardSlug: `web` }, context: { user } }])
    ).toEqual({ teamSlug: `acme`, user })
  })

  it(`reads a team-less page's default team`, () => {
    expect(
      shellPlace([root, { routeId: `/_app`, params: {}, context: { user, defaultTeamSlug: `acme` } }])
    ).toEqual({ teamSlug: `acme`, user })
  })

  it(`wraps nothing outside its layout routes`, () => {
    expect(shellPlace([root, { routeId: `/auth/login`, params: {}, context: {} }])).toBeNull()
    expect(shellPlace([root])).toBeNull()
  })

  it(`waits for the default team before wrapping a team-less page`, () => {
    expect(shellPlace([root, { routeId: `/_app`, params: {}, context: { user } }])).toBeNull()
  })
})
