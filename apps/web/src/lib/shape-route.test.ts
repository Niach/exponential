import { beforeEach, describe, expect, it, vi } from "vitest"
import { createShapeRouteHandler } from "@/lib/shape-route"
import { Route as boardsRoute } from "@/routes/api/shapes/boards"
import { Route as usersRoute } from "@/routes/api/shapes/users"
import { Route as teamInvitesRoute } from "@/routes/api/shapes/team-invites"
import { Route as issuesRoute } from "@/routes/api/shapes/issues"
import { Route as commentsRoute } from "@/routes/api/shapes/comments"
import { Route as issueEventsRoute } from "@/routes/api/shapes/issue-events"
import { Route as issueLabelsRoute } from "@/routes/api/shapes/issue-labels"
import { Route as issueRelationsRoute } from "@/routes/api/shapes/issue-relations"
import { Route as issueSubscribersRoute } from "@/routes/api/shapes/issue-subscribers"
import { Route as attachmentsRoute } from "@/routes/api/shapes/attachments"
import { Route as notificationsRoute } from "@/routes/api/shapes/notifications"
import { Route as retiredRoute } from "@/routes/api/shapes/$"
import { Route as sessionReadsRoute } from "@/routes/api/shapes/session-reads"
import { Route as issueDraftsRoute } from "@/routes/api/shapes/issue-drafts"
import { Route as composerDraftsRoute } from "@/routes/api/shapes/composer-drafts"
import { Route as sidebarLayoutRoute } from "@/routes/api/shapes/sidebar-layout"
import { Route as issueStatusesRoute } from "@/routes/api/shapes/issue-statuses"
import { Route as devicesRoute } from "@/routes/api/shapes/devices"
import { Route as deviceWorktreesRoute } from "@/routes/api/shapes/device-worktrees"
import { Route as labelsRoute } from "@/routes/api/shapes/labels"
import { Route as teamMembersRoute } from "@/routes/api/shapes/team-members"
import { Route as teamsRoute } from "@/routes/api/shapes/teams"
import { Route as sessionsRoute } from "@/routes/api/shapes/sessions"
import { Route as sessionRootsRoute } from "@/routes/api/shapes/session-roots"
import { Route as sessionIssuesRoute } from "@/routes/api/shapes/session-issues"
import { Route as messagesRoute } from "@/routes/api/shapes/messages"
import { Route as pullRequestsRoute } from "@/routes/api/shapes/pull-requests"
import { Route as pullRequestIssuesRoute } from "@/routes/api/shapes/pull-request-issues"
import { Route as pullRequestChecksRoute } from "@/routes/api/shapes/pull-request-checks"
import { Route as skillsRoute } from "@/routes/api/shapes/skills"
import { Route as designSystemsRoute } from "@/routes/api/shapes/design-systems"
import { Route as designSystemVersionsRoute } from "@/routes/api/shapes/design-system-versions"
import { Route as designSystemDefaultsRoute } from "@/routes/api/shapes/design-system-defaults"
import { Route as ciRunsRoute } from "@/routes/api/shapes/ci-runs"
import { Route as mergeTrainsRoute } from "@/routes/api/shapes/merge-trains"
import { Route as mergeTrainEventsRoute } from "@/routes/api/shapes/merge-train-events"
import { Route as repositoriesRoute } from "@/routes/api/shapes/repositories"
import { Route as cloudDevicesRoute } from "@/routes/api/shapes/cloud-devices"
import { Route as ciJobsRoute } from "@/routes/api/shapes/ci-jobs"

const {
  resolveSession,
  spaceGrant,
  prepareElectricUrl,
  proxyElectricRequest,
  SessionResolveError,
} = vi.hoisted(() => ({
  resolveSession: vi.fn(),
  // #EXP-2161: the member space the request speaks through.
  spaceGrant: { current: null as unknown },
  prepareElectricUrl: vi.fn(),
  proxyElectricRequest: vi.fn(),
  SessionResolveError: class SessionResolveError extends Error {},
}))

// The real shape proxies resolve their scope through team-membership; keep
// the pure clause builders (andClauses/buildWhereClause) real and only stub the
// DB-touching scope resolvers.
const membership = vi.hoisted(() => ({
  getUserTeamIds: vi.fn(),
  getReadableUserIdsInTeams: vi.fn(),
  getReadableTeamIds: vi.fn(),
  getMemberTeamIds: vi.fn(),
}))

vi.mock(`@/lib/auth/resolve-bearer`, () => ({
  resolveSession,
  resolveSessionOrSpace: async (request: Request) => ({ session: await resolveSession(request), space: spaceGrant.current }),
  SessionResolveError,
}))

vi.mock(`@/lib/electric-proxy`, async (importOriginal) => {
  const actual = await importOriginal<typeof import("@/lib/electric-proxy")>()
  return {
    // Keep the real (pure) isLiveRequest — the handler's shape-metrics hook
    // classifies live vs snapshot with it.
    isLiveRequest: actual.isLiveRequest,
    // #EXP-1380: the real (pure) subset validator.
    prepareSubsetParams: actual.prepareSubsetParams,
    prepareElectricUrl,
    proxyElectricRequest,
  }
})

vi.mock(`@/lib/team-membership`, async (importOriginal) => {
  const actual =
    await importOriginal<typeof import("@/lib/team-membership")>()
  return {
    ...actual,
    getUserTeamIds: membership.getUserTeamIds,
    getReadableUserIdsInTeams: membership.getReadableUserIdsInTeams,
    getReadableTeamIds: membership.getReadableTeamIds,
    getMemberTeamIds: membership.getMemberTeamIds,
  }
})

type ShapeHandler = (args: { request: Request }) => Promise<Response>
function shapeHandler(route: unknown): ShapeHandler {
  return (
    route as { options: { server: { handlers: { GET: ShapeHandler } } } }
  ).options.server.handlers.GET
}

describe(`shape route handler`, () => {
  beforeEach(() => {
    resolveSession.mockReset()
    prepareElectricUrl.mockReset()
    proxyElectricRequest.mockReset()
  })

  it(`returns 401 for unauthenticated requests when requireAuth is true`, async () => {
    resolveSession.mockResolvedValue(null)

    const handler = createShapeRouteHandler({
      table: `users`,
      requireAuth: true,
    })

    const response = await handler({
      request: new Request(`https://example.com/api/shapes/users`),
    })

    expect(response.status).toBe(401)
  })

  it(`returns 401 when a bearer token is presented but resolves to no session`, async () => {
    resolveSession.mockResolvedValue(null)

    const handler = createShapeRouteHandler({
      table: `issues`,
      getWhere: async () => `"board_id" = 'p-1'`,
    })

    // A dead token must NOT degrade to the anonymous where clause (that
    // rotates the shape identity with HTTP 200) — it must 401.
    const response = await handler({
      request: new Request(`https://example.com/api/shapes/issues`, {
        headers: { authorization: `Bearer dead-token` },
      }),
    })

    expect(response.status).toBe(401)
    expect(proxyElectricRequest).not.toHaveBeenCalled()
  })

  it(`returns 401 when an x-api-key is presented but resolves to no session`, async () => {
    resolveSession.mockResolvedValue(null)

    const handler = createShapeRouteHandler({
      table: `issues`,
      getWhere: async () => `"board_id" = 'p-1'`,
    })

    const response = await handler({
      request: new Request(`https://example.com/api/shapes/issues`, {
        headers: { "x-api-key": `expu_revoked` },
      }),
    })

    expect(response.status).toBe(401)
    expect(proxyElectricRequest).not.toHaveBeenCalled()
  })

  it(`answers 503 (not 401) when the session lookup itself fails`, async () => {
    resolveSession.mockRejectedValue(new SessionResolveError(`db down`))

    const handler = createShapeRouteHandler({
      table: `issues`,
      getWhere: async () => `"team_id" = 'w-1'`,
    })

    // EXP-264: a DB blip must not masquerade as a bad token — native sync
    // engines treat 401 as "sign out / stop retrying".
    const response = await handler({
      request: new Request(`https://example.com/api/shapes/issues`, {
        headers: { authorization: `Bearer good-token` },
      }),
    })

    expect(response.status).toBe(503)
    expect(response.headers.get(`retry-after`)).toBe(`5`)
    expect(response.headers.get(`cache-control`)).toBe(`no-store`)
    expect(proxyElectricRequest).not.toHaveBeenCalled()
  })

  it(`#EXP-2161: a member space reaches its own shapes only, over its own sessions`, async () => {
    resolveSession.mockResolvedValue({ user: { id: `user-1` } })
    spaceGrant.current = { userId: `user-1`, reach: [] }
    try {
      const handler = createShapeRouteHandler({ table: `devices`, getWhere: async () => `"user_id" = 'user-1'` })
      const response = await handler({ request: new Request(`https://example.com/api/shapes/devices?offset=-1`) })
      expect(response.status).toBe(403)
      expect(proxyElectricRequest).not.toHaveBeenCalled()
    } finally {
      spaceGrant.current = null
    }
  })

  it(`rethrows a non-session error from resolveSession`, async () => {
    resolveSession.mockRejectedValue(new Error(`boom`))

    const handler = createShapeRouteHandler({ table: `issues` })

    await expect(
      handler({
        request: new Request(`https://example.com/api/shapes/issues`),
      })
    ).rejects.toThrow(`boom`)
  })

  it(`keeps the anonymous fallback for cookie-only requests with a dead session`, async () => {
    const originUrl = new URL(`https://electric.example/v1/shape`)
    resolveSession.mockResolvedValue(null)
    prepareElectricUrl.mockReturnValue(originUrl)
    proxyElectricRequest.mockResolvedValue(new Response(`ok`))

    const getWhere = vi.fn().mockResolvedValue(`"is_public" = true`)
    const handler = createShapeRouteHandler({
      table: `teams`,
      getWhere,
    })

    // The web collection layer has no 401 recovery, so an expired session
    // cookie falls back to the anonymous where clause instead of erroring;
    // the router auth guard re-authenticates on next navigation.
    const response = await handler({
      request: new Request(`https://example.com/api/shapes/teams`, {
        headers: { cookie: `better-auth.session_token=expired` },
      }),
    })

    expect(response.status).toBe(200)
    expect(getWhere).toHaveBeenCalledWith(null)
  })

  it(`forwards anonymous requests to getWhere with a null userId`, async () => {
    const originUrl = new URL(`https://electric.example/v1/shape`)
    resolveSession.mockResolvedValue(null)
    prepareElectricUrl.mockReturnValue(originUrl)
    proxyElectricRequest.mockResolvedValue(new Response(`ok`))

    const getWhere = vi.fn().mockResolvedValue(`"is_public" = true`)
    const handler = createShapeRouteHandler({
      table: `teams`,
      getWhere,
    })

    await handler({
      request: new Request(`https://example.com/api/shapes/teams`),
    })

    expect(getWhere).toHaveBeenCalledWith(null)
    expect(originUrl.searchParams.get(`where`)).toBe(`"is_public" = true`)
  })

  it(`forwards a server-side columns allowlist to Electric`, async () => {
    const originUrl = new URL(`https://electric.example/v1/shape`)
    resolveSession.mockResolvedValue(null)
    prepareElectricUrl.mockReturnValue(originUrl)
    proxyElectricRequest.mockResolvedValue(new Response(`ok`))

    const handler = createShapeRouteHandler({
      table: `issue_subscribers`,
      columns: [`id`, `issue_id`, `team_id`],
    })

    // A client-supplied columns param must not widen the allowlist.
    await handler({
      request: new Request(
        `https://example.com/api/shapes/issue-subscribers?columns=id,email`
      ),
    })

    expect(originUrl.searchParams.get(`columns`)).toBe(
      `id,issue_id,team_id`
    )
  })

  it(`#EXP-2744: asks Electric to compact the log of every eager shape`, async () => {
    const originUrl = new URL(`https://electric.example/v1/shape`)
    resolveSession.mockResolvedValue(null)
    prepareElectricUrl.mockReturnValue(originUrl)
    proxyElectricRequest.mockResolvedValue(new Response(`ok`))

    await createShapeRouteHandler({ table: `pull_requests`, columns: [`id`, `team_id`] })({
      request: new Request(`https://example.com/api/shapes/pull-requests?offset=-1`),
    })

    expect(originUrl.searchParams.get(`experimental_compaction`)).toBe(`true`)
  })

  it(`#EXP-2744: an on-demand reader's shape is not compacted, the same endpoint's full readers' is`, async () => {
    resolveSession.mockResolvedValue(null)
    proxyElectricRequest.mockResolvedValue(new Response(`ok`))
    const handler = createShapeRouteHandler({ table: `messages`, columns: [`id`, `team_id`], subsets: true })

    const onDemand = new URL(`https://electric.example/v1/shape?log=changes_only`)
    prepareElectricUrl.mockReturnValue(onDemand)
    await handler({ request: new Request(`https://example.com/api/shapes/messages?offset=now&log=changes_only`) })
    expect(onDemand.searchParams.has(`experimental_compaction`)).toBe(false)

    const full = new URL(`https://electric.example/v1/shape`)
    prepareElectricUrl.mockReturnValue(full)
    await handler({ request: new Request(`https://example.com/api/shapes/messages?offset=-1`) })
    expect(full.searchParams.get(`experimental_compaction`)).toBe(`true`)
  })

  it(`applies the scoped where clause before proxying`, async () => {
    const originUrl = new URL(`https://electric.example/v1/shape`)

    resolveSession.mockResolvedValue({
      user: {
        id: `user-1`,
      },
    })
    prepareElectricUrl.mockReturnValue(originUrl)
    proxyElectricRequest.mockResolvedValue(new Response(`ok`))

    const handler = createShapeRouteHandler({
      table: `users`,
      getWhere: async () => `"id" IN ('user-1','user-2')`,
    })

    const request = new Request(`https://example.com/api/shapes/users`, {
      headers: { "accept-encoding": `gzip, deflate` },
    })
    await handler({ request })

    expect(originUrl.searchParams.get(`table`)).toBe(`users`)
    expect(originUrl.searchParams.get(`where`)).toBe(
      `"id" IN ('user-1','user-2')`
    )
    // The caller's Accept-Encoding rides along so the proxy can gzip the
    // buffered body for clients that advertise it (EXP-304).
    expect(proxyElectricRequest).toHaveBeenCalledWith(
      originUrl,
      request.signal,
      `gzip, deflate`,
      undefined
    )
  })
})

describe(`shape column + trash contracts`, () => {
  beforeEach(() => {
    resolveSession.mockReset()
    prepareElectricUrl.mockReset()
    proxyElectricRequest.mockReset()
    membership.getUserTeamIds.mockReset()
    membership.getReadableUserIdsInTeams.mockReset()
    proxyElectricRequest.mockResolvedValue(new Response(`ok`))
  })

  it(`pins the boards columns and appends the hidden-board filters for members`, async () => {
    const originUrl = new URL(`https://electric.example/v1/shape`)
    resolveSession.mockResolvedValue({ user: { id: `user-1` } })
    prepareElectricUrl.mockReturnValue(originUrl)
    membership.getUserTeamIds.mockResolvedValue([`w-2`, `w-1`])

    await shapeHandler(boardsRoute)({
      request: new Request(`https://example.com/api/shapes/boards`, {
        headers: { authorization: `Bearer t` },
      }),
    })

    const columns = originUrl.searchParams.get(`columns`)?.split(`,`) ?? []
    expect(columns).toContain(`deleted_at`)
    // The public-board columns are gone (EXP-180), and is_protected died with
    // the dogfood bootstrap (EXP-364) — none may ever resync.
    expect(columns).not.toContain(`is_protected`)
    expect(columns).not.toContain(`is_public`)
    expect(columns).not.toContain(`public_show_comments`)
    expect(columns).not.toContain(`public_show_activity`)
    expect(columns).not.toContain(`helpdesk_enabled`)
    // EXP-500: archived_at is server-only bookkeeping the where clause filters
    // on. Syncing it and asking every client to filter is exactly what got the
    // first archiving attempt deleted (REV2-103).
    expect(columns).not.toContain(`archived_at`)
    const where = originUrl.searchParams.get(`where`) ?? ``
    expect(where).toContain(`"deleted_at" IS NULL`)
    expect(where).toContain(`"archived_at" IS NULL`)
    // Byte-stable: team ids are sorted regardless of query heap order.
    expect(where).toContain(`"team_id" IN ('w-1','w-2')`)
  })

  it(`anonymous boards requests get the impossible-match sentinel`, async () => {
    const originUrl = new URL(`https://electric.example/v1/shape`)
    resolveSession.mockResolvedValue(null)
    prepareElectricUrl.mockReturnValue(originUrl)

    await shapeHandler(boardsRoute)({
      request: new Request(`https://example.com/api/shapes/boards`),
    })

    expect(originUrl.searchParams.get(`where`)).toBe(
      `"id" = '00000000-0000-0000-0000-000000000000'`
    )
  })

  it(`pins the users shape to exactly the 6 client columns`, async () => {
    const originUrl = new URL(`https://electric.example/v1/shape`)
    resolveSession.mockResolvedValue({ user: { id: `user-1` } })
    prepareElectricUrl.mockReturnValue(originUrl)
    membership.getUserTeamIds.mockResolvedValue([`w-1`])

    await shapeHandler(usersRoute)({
      request: new Request(`https://example.com/api/shapes/users`, {
        headers: { authorization: `Bearer t` },
      }),
    })

    const columns = originUrl.searchParams.get(`columns`)?.split(`,`) ?? []
    expect(columns).toEqual([
      `id`,
      `name`,
      `email`,
      `image`,
      `created_at`,
      `updated_at`,
    ])
    // is_agent was removed from the users schema + shape entirely.
    expect(columns).not.toContain(`is_agent`)
    // The columns that used to crash native partial-update loops must be gone.
    expect(columns).not.toContain(`onboarding_completed_at`)
    expect(columns).not.toContain(`is_admin`)
    expect(columns).not.toContain(`email_verified`)
    // The REV-37 scoping mirror is filter-only — never synced.
    expect(columns).not.toContain(`team_ids`)
  })

  it(`users member clause scopes via the team_ids mirror, sorted and byte-stable`, async () => {
    const originUrl = new URL(`https://electric.example/v1/shape`)
    resolveSession.mockResolvedValue({ user: { id: `user-1` } })
    prepareElectricUrl.mockReturnValue(originUrl)
    // Unsorted on purpose — the emitted clause must come out sorted.
    membership.getUserTeamIds.mockResolvedValue([`w-2`, `w-1`])

    await shapeHandler(usersRoute)({
      request: new Request(`https://example.com/api/shapes/users`, {
        headers: { authorization: `Bearer t` },
      }),
    })

    // REV-37: bounded by the CALLER's team count — never a co-member id
    // list, whose URL grew with instance size until Electric 414'd.
    expect(originUrl.searchParams.get(`where`)).toBe(
      `("id" = 'user-1') OR ("team_ids" && '{w-1,w-2}'::uuid[])`
    )
    expect(membership.getReadableUserIdsInTeams).not.toHaveBeenCalled()
  })

  it(`users zero-team members sync only themselves; anonymous gets the sentinel`, async () => {
    const originUrl = new URL(`https://electric.example/v1/shape`)
    resolveSession.mockResolvedValue({ user: { id: `user-1` } })
    prepareElectricUrl.mockReturnValue(originUrl)
    membership.getUserTeamIds.mockResolvedValue([])

    await shapeHandler(usersRoute)({
      request: new Request(`https://example.com/api/shapes/users`, {
        headers: { authorization: `Bearer t` },
      }),
    })

    expect(originUrl.searchParams.get(`where`)).toBe(`"id" = 'user-1'`)

    resolveSession.mockResolvedValue(null)
    await shapeHandler(usersRoute)({
      request: new Request(`https://example.com/api/shapes/users`),
    })
    expect(originUrl.searchParams.get(`where`)).toBe(
      `"id" = '00000000-0000-0000-0000-000000000000'`
    )
  })

  it(`pins the labels and team-members columns (REV-49)`, async () => {
    const originUrl = new URL(`https://electric.example/v1/shape`)
    resolveSession.mockResolvedValue({ user: { id: `user-1` } })
    prepareElectricUrl.mockReturnValue(originUrl)
    membership.getUserTeamIds.mockResolvedValue([`w-1`])

    // Full-table today, pinned anyway: a future server-only column must ship
    // BEHIND the allowlist, not silently reach every native client.
    await shapeHandler(labelsRoute)({
      request: new Request(`https://example.com/api/shapes/labels`, {
        headers: { authorization: `Bearer t` },
      }),
    })
    expect(originUrl.searchParams.get(`columns`)).toBe(
      `id,team_id,name,color,sort_order,created_at,updated_at`
    )

    await shapeHandler(teamMembersRoute)({
      request: new Request(`https://example.com/api/shapes/team-members`, {
        headers: { authorization: `Bearer t` },
      }),
    })
    expect(originUrl.searchParams.get(`columns`)).toBe(
      `id,team_id,user_id,role,created_at,updated_at`
    )
  })

  it(`pins the team-invites columns and excludes the invite bearer token`, async () => {
    const originUrl = new URL(`https://electric.example/v1/shape`)
    resolveSession.mockResolvedValue({ user: { id: `user-1` } })
    prepareElectricUrl.mockReturnValue(originUrl)
    membership.getUserTeamIds.mockResolvedValue([`w-1`])

    // A client attempting to widen the allowlist back to `token` must be
    // overridden by the server pin — the token is a bearer secret (accept is
    // not recipient-bound; a synced owner-role token would let any member
    // escalate to owner).
    await shapeHandler(teamInvitesRoute)({
      request: new Request(
        `https://example.com/api/shapes/team-invites?columns=token`,
        { headers: { authorization: `Bearer t` } }
      ),
    })

    const columns = originUrl.searchParams.get(`columns`)?.split(`,`) ?? []
    expect(columns).toEqual([
      `id`,
      `team_id`,
      `invited_by_id`,
      `role`,
      `email`,
      `placeholder_user_id`,
      `accepted_at`,
      `sent_at`,
      `expires_at`,
      `created_at`,
      `updated_at`,
    ])
    expect(columns).not.toContain(`token`)
  })
})

describe(`team-stable trash-aware child shapes (REV2-5)`, () => {
  beforeEach(() => {
    resolveSession.mockReset()
    prepareElectricUrl.mockReset()
    proxyElectricRequest.mockReset()
    membership.getUserTeamIds.mockReset()
    proxyElectricRequest.mockResolvedValue(new Response(`ok`))
  })

  // All board-scoped shapes scope members by TEAM (stable across board
  // create/trash/restore/archive/unarchive) with the static board_deleted_at
  // and board_archived_at predicates — a board-id list here would rotate the
  // shape identity on every board create/trash in ANY of the user's teams and
  // force full cross-team resyncs. buildWhereClause sorts the id list, so the
  // SQL is byte-stable.
  const childRoutes = [
    [`issues`, issuesRoute],
    [`comments`, commentsRoute],
    [`issue-events`, issueEventsRoute],
    [`issue-labels`, issueLabelsRoute],
    [`issue-relations`, issueRelationsRoute],
    [`issue-subscribers`, issueSubscribersRoute],
    [`attachments`, attachmentsRoute],
  ] as const

  // EXP-878: attachments additionally drop draft-owned rows (`draft_id` set,
  // `issue_id` NULL) — private to their author, served via tRPC only — so the
  // natives' non-optional issueId keeps holding. The suffix is static too.
  // #EXP-1797: issues additionally drop TRASHED issues (their own
  // `deleted_at`, issue-lifecycle.json `trash`), static like the rest.
  const childWhere = (name: string, scope: string) =>
    name === `attachments`
      ? `(${scope}) AND ("issue_id" IS NOT NULL)`
      : name === `issues`
        ? `(${scope}) AND ("deleted_at" IS NULL)`
        : scope

  it.each(childRoutes)(
    `%s member branch is team-scoped, trash/archive-aware, and byte-stable`,
    async (name, route) => {
      const originUrl = new URL(`https://electric.example/v1/shape`)
      resolveSession.mockResolvedValue({ user: { id: `user-1` } })
      prepareElectricUrl.mockReturnValue(originUrl)
      // Unsorted on purpose — the emitted clause must come out sorted.
      membership.getUserTeamIds.mockResolvedValue([`w-2`, `w-1`])

      await shapeHandler(route)({
        request: new Request(`https://example.com/api/shapes/x`, {
          headers: { authorization: `Bearer t` },
        }),
      })

      expect(originUrl.searchParams.get(`where`)).toBe(
        childWhere(
          name,
          `("team_id" IN ('w-1','w-2')) AND ("board_deleted_at" IS NULL) AND ("board_archived_at" IS NULL)`
        )
      )
    }
  )

  it.each(childRoutes)(
    `%s anonymous clause stays byte-identical to the sentinel composite`,
    async (name, route) => {
      const originUrl = new URL(`https://electric.example/v1/shape`)
      resolveSession.mockResolvedValue(null)
      prepareElectricUrl.mockReturnValue(originUrl)

      await shapeHandler(route)({
        request: new Request(`https://example.com/api/shapes/x`),
      })

      expect(originUrl.searchParams.get(`where`)).toBe(
        childWhere(
          name,
          `("team_id" = '00000000-0000-0000-0000-000000000000') AND ("board_deleted_at" IS NULL) AND ("board_archived_at" IS NULL)`
        )
      )
      expect(membership.getUserTeamIds).not.toHaveBeenCalled()
    }
  )

  it(`attachments allowlist excludes draft_id (EXP-878)`, async () => {
    const originUrl = new URL(`https://electric.example/v1/shape`)
    resolveSession.mockResolvedValue({ user: { id: `user-1` } })
    prepareElectricUrl.mockReturnValue(originUrl)
    membership.getUserTeamIds.mockResolvedValue([`w-1`])

    await shapeHandler(attachmentsRoute)({
      request: new Request(
        `https://example.com/api/shapes/attachments?columns=draft_id`,
        { headers: { authorization: `Bearer t` } }
      ),
    })

    const columns = originUrl.searchParams.get(`columns`)?.split(`,`) ?? []
    expect(columns).toContain(`issue_id`)
    expect(columns).not.toContain(`draft_id`)
  })

  it.each(childRoutes)(
    `%s pins a columns allowlist that excludes the board hide mirrors`,
    async (_name, route) => {
      const originUrl = new URL(`https://electric.example/v1/shape`)
      resolveSession.mockResolvedValue({ user: { id: `user-1` } })
      prepareElectricUrl.mockReturnValue(originUrl)
      membership.getUserTeamIds.mockResolvedValue([`w-1`])

      // A client attempting to widen the allowlist to the server-only trash
      // or archive mirror must be overridden — native schemas don't carry
      // either column.
      await shapeHandler(route)({
        request: new Request(
          `https://example.com/api/shapes/x?columns=board_deleted_at,board_archived_at`,
          { headers: { authorization: `Bearer t` } }
        ),
      })

      const columns = originUrl.searchParams.get(`columns`)?.split(`,`) ?? []
      expect(columns.length).toBeGreaterThan(0)
      expect(columns).not.toContain(`board_deleted_at`)
      expect(columns).not.toContain(`board_archived_at`)
    }
  )

  it(`issues excludes the server-only team_id scoping column`, async () => {
    const originUrl = new URL(`https://electric.example/v1/shape`)
    resolveSession.mockResolvedValue({ user: { id: `user-1` } })
    prepareElectricUrl.mockReturnValue(originUrl)
    membership.getUserTeamIds.mockResolvedValue([`w-1`])

    await shapeHandler(issuesRoute)({
      request: new Request(`https://example.com/api/shapes/issues`, {
        headers: { authorization: `Bearer t` },
      }),
    })

    const columns = originUrl.searchParams.get(`columns`)?.split(`,`) ?? []
    // Native issue schemas have no team_id — it must never reach the wire.
    expect(columns).not.toContain(`team_id`)
    expect(columns).toContain(`id`)
    expect(columns).toContain(`board_id`)
    expect(columns).toContain(`identifier`)
  })

  it(`issue-subscribers keeps the email-excluding columns pin on the member path`, async () => {
    const originUrl = new URL(`https://electric.example/v1/shape`)
    resolveSession.mockResolvedValue({ user: { id: `user-1` } })
    prepareElectricUrl.mockReturnValue(originUrl)
    membership.getUserTeamIds.mockResolvedValue([`w-1`])

    // A client attempting to widen the allowlist to `email` must be overridden.
    await shapeHandler(issueSubscribersRoute)({
      request: new Request(
        `https://example.com/api/shapes/issue-subscribers?columns=email`,
        { headers: { authorization: `Bearer t` } }
      ),
    })

    const columns = originUrl.searchParams.get(`columns`)?.split(`,`) ?? []
    expect(columns).not.toContain(`email`)
    expect(columns).toContain(`team_id`)
    expect(originUrl.searchParams.get(`where`)).toBe(
      `("team_id" IN ('w-1')) AND ("board_deleted_at" IS NULL) AND ("board_archived_at" IS NULL)`
    )
  })

  it(`notifications member clause is fully static per user`, async () => {
    const originUrl = new URL(`https://electric.example/v1/shape`)
    resolveSession.mockResolvedValue({ user: { id: `user-1` } })
    prepareElectricUrl.mockReturnValue(originUrl)

    await shapeHandler(notificationsRoute)({
      request: new Request(`https://example.com/api/shapes/notifications`, {
        headers: { authorization: `Bearer t` },
      }),
    })

    // No membership id lists at all — this shape's identity never rotates.
    // Trash- and archive-awareness ride the static board_deleted_at /
    // board_archived_at predicates; issue-less rows (both NULL) always match.
    expect(originUrl.searchParams.get(`where`)).toBe(
      `("user_id" = 'user-1') AND ("board_deleted_at" IS NULL) AND ("board_archived_at" IS NULL)`
    )
    expect(membership.getUserTeamIds).not.toHaveBeenCalled()
    const columns = originUrl.searchParams.get(`columns`)?.split(`,`) ?? []
    expect(columns).not.toContain(`board_id`)
    expect(columns).not.toContain(`board_deleted_at`)
    expect(columns).not.toContain(`board_archived_at`)
    expect(columns).not.toContain(`emailed_at`)
  })

  // EXP-1291: the session tree — ONE visibility rule (`shared OR mine`
  // inside the member's teams) on sessions and every child table (their
  // `owner_id` mirror), the server-only facets behind the allowlist.
  it(`sessions pins its columns and scopes by team + visibility`, async () => {
    const originUrl = new URL(`https://electric.example/v1/shape`)
    resolveSession.mockResolvedValue({ user: { id: `user-1` } })
    prepareElectricUrl.mockReturnValue(originUrl)
    membership.getUserTeamIds.mockResolvedValue([`w-2`, `w-1`])

    await shapeHandler(sessionsRoute)({
      request: new Request(`https://example.com/api/shapes/sessions?columns=instructions`, {
        headers: { authorization: `Bearer t` },
      }),
    })
    const columns = originUrl.searchParams.get(`columns`)?.split(`,`) ?? []
    for (const hidden of [`instructions`, `host_user_id`, `mcp_server_ids`]) {
      expect(columns).not.toContain(hidden)
    }
    expect(columns).toContain(`shared`)
    expect(originUrl.searchParams.get(`where`)).toBe(
      `("team_id" IN ('w-1','w-2')) AND (("shared" = true) OR ("user_id" = 'user-1'))`
    )
  })

  // #EXP-2744: the roots synced whole (no row ever moves out: `parent_id`
  // never changes), the children as subsets of `sessions`.
  it(`session-roots holds the roots of the visible trees, with the sessions columns`, async () => {
    const originUrl = new URL(`https://electric.example/v1/shape`)
    resolveSession.mockResolvedValue({ user: { id: `user-1` } })
    prepareElectricUrl.mockReturnValue(originUrl)
    membership.getUserTeamIds.mockResolvedValue([`w-2`, `w-1`])

    await shapeHandler(sessionRootsRoute)({
      request: new Request(`https://example.com/api/shapes/session-roots`, { headers: { authorization: `Bearer t` } }),
    })
    expect(originUrl.searchParams.get(`table`)).toBe(`sessions`)
    expect(originUrl.searchParams.get(`where`)).toBe(
      `(("team_id" IN ('w-1','w-2')) AND (("shared" = true) OR ("user_id" = 'user-1'))) AND ("parent_id" IS NULL)`
    )
    const sessionsUrl = new URL(`https://electric.example/v1/shape`)
    prepareElectricUrl.mockReturnValue(sessionsUrl)
    await shapeHandler(sessionsRoute)({
      request: new Request(`https://example.com/api/shapes/sessions`, { headers: { authorization: `Bearer t` } }),
    })
    expect(originUrl.searchParams.get(`columns`)).toBe(sessionsUrl.searchParams.get(`columns`))
  })

  it(`sessions serves the children as subsets (and a full read as before)`, async () => {
    resolveSession.mockResolvedValue({ user: { id: `user-1` } })
    membership.getUserTeamIds.mockResolvedValue([`w-1`])
    const subset = new URL(`https://electric.example/v1/shape`)
    prepareElectricUrl.mockReturnValue(subset)
    await shapeHandler(sessionsRoute)({
      request: new Request(
        `https://example.com/api/shapes/sessions?log=changes_only&offset=-1&subset__where=${encodeURIComponent(`"root_id" = $1`)}&subset__params=${encodeURIComponent(`{"1":"r-1"}`)}`,
        { headers: { authorization: `Bearer t` } }
      ),
    })
    expect(subset.searchParams.get(`subset__where`)).toBe(`"root_id" = $1`)
    expect(subset.searchParams.get(`where`)).toBe(`("team_id" IN ('w-1')) AND (("shared" = true) OR ("user_id" = 'user-1'))`)
  })

  it(`messages and session-issues filter on the owner mirror`, async () => {
    for (const [route, extra] of [
      [messagesRoute, ``],
      [sessionIssuesRoute, ` AND ("board_deleted_at" IS NULL) AND ("board_archived_at" IS NULL)`],
    ] as const) {
      const originUrl = new URL(`https://electric.example/v1/shape`)
      resolveSession.mockResolvedValue({ user: { id: `user-1` } })
      prepareElectricUrl.mockReturnValue(originUrl)
      membership.getUserTeamIds.mockResolvedValue([`w-1`])
      await shapeHandler(route)({
        request: new Request(`https://example.com/api/shapes/x`, {
          headers: { authorization: `Bearer t` },
        }),
      })
      const where = originUrl.searchParams.get(`where`) ?? ``
      expect(where).toContain(`("shared" = true) OR ("owner_id" = 'user-1')`)
      expect(where.endsWith(extra)).toBe(true)
      const columns = originUrl.searchParams.get(`columns`)?.split(`,`) ?? []
      expect(columns).not.toContain(`owner_id`)
      expect(columns).not.toContain(`shared`)
    }
  })

  it(`a shape no longer served answers empty, never a 404`, async () => {
    const originUrl = new URL(`https://electric.example/v1/shape`)
    resolveSession.mockResolvedValue({ user: { id: `user-1` } })
    prepareElectricUrl.mockReturnValue(originUrl)

    await shapeHandler(retiredRoute)({
      request: new Request(`https://example.com/api/shapes/retired`, {
        headers: { authorization: `Bearer t` },
      }),
    })

    expect(originUrl.searchParams.get(`table`)).toBe(`teams`)
    expect(originUrl.searchParams.get(`columns`)).toBe(`id`)
    expect(originUrl.searchParams.get(`where`)).toBe(
      `"id" = '00000000-0000-0000-0000-000000000000'`
    )
    expect(membership.getUserTeamIds).not.toHaveBeenCalled()
  })

  // EXP-1323: the session-reads shape — static per user.
  it(`session-reads clause is fully static per user and never anonymous`, async () => {
    const originUrl = new URL(`https://electric.example/v1/shape`)
    resolveSession.mockResolvedValue({ user: { id: `user-1` } })
    prepareElectricUrl.mockReturnValue(originUrl)

    await shapeHandler(sessionReadsRoute)({
      request: new Request(`https://example.com/api/shapes/session-reads`, {
        headers: { authorization: `Bearer t` },
      }),
    })

    expect(originUrl.searchParams.get(`where`)).toBe(`"user_id" = 'user-1'`)
    expect(membership.getUserTeamIds).not.toHaveBeenCalled()
    expect(originUrl.searchParams.get(`columns`)?.split(`,`)).toEqual([
      `id`,
      `user_id`,
      `session_id`,
      `read_at`,
      `archived_at`,
      `created_at`,
      `updated_at`,
    ])

    resolveSession.mockResolvedValue(null)
    const anon = await shapeHandler(sessionReadsRoute)({
      request: new Request(`https://example.com/api/shapes/session-reads`),
    })
    expect(anon.status).toBe(401)
  })

  // EXP-878: the issue-drafts shape — the caller's own drafts, static per
  // user, never team/trash-scoped (clients resolve the board).
  it(`issue-drafts clause is fully static per user and never anonymous`, async () => {
    const originUrl = new URL(`https://electric.example/v1/shape`)
    resolveSession.mockResolvedValue({ user: { id: `user-1` } })
    prepareElectricUrl.mockReturnValue(originUrl)

    await shapeHandler(issueDraftsRoute)({
      request: new Request(`https://example.com/api/shapes/issue-drafts`, {
        headers: { authorization: `Bearer t` },
      }),
    })

    expect(originUrl.searchParams.get(`table`)).toBe(`issue_drafts`)
    expect(originUrl.searchParams.get(`where`)).toBe(`"user_id" = 'user-1'`)
    expect(membership.getUserTeamIds).not.toHaveBeenCalled()
    expect(originUrl.searchParams.get(`columns`)?.split(`,`)).toEqual([
      `id`,
      `user_id`,
      `team_id`,
      `board_id`,
      `title`,
      `description`,
      `status_id`,
      `priority`,
      `assignee_id`,
      // #EXP-1383: an agent assignee.
      `assignee_agent_id`,
      `label_ids`,
      `due_date`,
      // EXP-1291: the chat a "New issue in this chat" draft files into.
      `session_id`,
      `created_at`,
      `updated_at`,
    ])

    resolveSession.mockResolvedValue(null)
    const anon = await shapeHandler(issueDraftsRoute)({
      request: new Request(`https://example.com/api/shapes/issue-drafts`),
    })
    expect(anon.status).toBe(401)
  })

  // #FEED-219: the composer-drafts shape — the caller's own drafts, static
  // per user like issue drafts.
  it(`composer-drafts clause is fully static per user and never anonymous`, async () => {
    const originUrl = new URL(`https://electric.example/v1/shape`)
    resolveSession.mockResolvedValue({ user: { id: `user-1` } })
    prepareElectricUrl.mockReturnValue(originUrl)

    await shapeHandler(composerDraftsRoute)({
      request: new Request(`https://example.com/api/shapes/composer-drafts`, {
        headers: { authorization: `Bearer t` },
      }),
    })

    expect(originUrl.searchParams.get(`table`)).toBe(`composer_drafts`)
    expect(originUrl.searchParams.get(`where`)).toBe(`"user_id" = 'user-1'`)
    expect(membership.getUserTeamIds).not.toHaveBeenCalled()
    expect(originUrl.searchParams.get(`columns`)?.split(`,`)).toEqual([
      `id`,
      `user_id`,
      `team_id`,
      `key`,
      `text`,
      `state`,
      `created_at`,
      `updated_at`,
    ])

    resolveSession.mockResolvedValue(null)
    const anon = await shapeHandler(composerDraftsRoute)({
      request: new Request(`https://example.com/api/shapes/composer-drafts`),
    })
    expect(anon.status).toBe(401)
  })

  // #EXP-1832: the sidebar-layout shape — the caller's own folders + order,
  // static per user.
  it(`sidebar-layout clause is fully static per user and never anonymous`, async () => {
    const originUrl = new URL(`https://electric.example/v1/shape`)
    resolveSession.mockResolvedValue({ user: { id: `user-1` } })
    prepareElectricUrl.mockReturnValue(originUrl)

    await shapeHandler(sidebarLayoutRoute)({
      request: new Request(`https://example.com/api/shapes/sidebar-layout`, {
        headers: { authorization: `Bearer t` },
      }),
    })

    expect(originUrl.searchParams.get(`table`)).toBe(`sidebar_layout`)
    expect(originUrl.searchParams.get(`where`)).toBe(`"user_id" = 'user-1'`)
    expect(membership.getUserTeamIds).not.toHaveBeenCalled()
    expect(originUrl.searchParams.get(`columns`)?.split(`,`)).toEqual([
      `id`,
      `user_id`,
      `team_id`,
      `section`,
      `kind`,
      `target_id`,
      `parent_id`,
      `name`,
      `sort_order`,
      `created_at`,
      `updated_at`,
    ])

    resolveSession.mockResolvedValue(null)
    const anon = await shapeHandler(sidebarLayoutRoute)({
      request: new Request(`https://example.com/api/shapes/sidebar-layout`),
    })
    expect(anon.status).toBe(401)
  })

  // EXP-481: the devices shape — own rows + team-shared SERVER rows.
  it(`devices: own rows plus sorted shared-team arm (any kind, #EXP-2309); anonymous is 401`, async () => {
    const originUrl = new URL(`https://electric.example/v1/shape`)
    resolveSession.mockResolvedValue({ user: { id: `user-1` } })
    prepareElectricUrl.mockReturnValue(originUrl)
    membership.getUserTeamIds.mockResolvedValue([`w-2`, `w-1`])

    await shapeHandler(devicesRoute)({
      request: new Request(`https://example.com/api/shapes/devices`, {
        headers: { authorization: `Bearer t` },
      }),
    })

    // Sorted team ids + the static kind literal: identity rotates ONLY on
    // membership changes; individual share toggles move rows via the column.
    expect(originUrl.searchParams.get(`where`)).toBe(
      `("user_id" = 'user-1') OR ("shared_team_ids" && '{w-1,w-2}'::uuid[])`
    )
    const columns = originUrl.searchParams.get(`columns`)?.split(`,`) ?? []
    // user_id IS synced (mine-vs-shared split + owner name resolution).
    expect(columns).toContain(`user_id`)
    expect(columns).toContain(`launch_defaults`)
    expect(columns).toContain(`launch_defaults_updated_at`)
    // EXP-484: the read-only per-agent auth + usage status.
    expect(columns).toContain(`agent_accounts`)
    expect(columns).toContain(`agent_usage`)
    expect(columns).toContain(`agent_usage_at`)
    // #EXP-2248: the local models report.
    expect(columns).toContain(`models`)
    expect(columns).toContain(`unauthed_agents`)
    // EXP-749: the ACP-ready subset rides the same shape.
    expect(columns).toContain(`acp_agents`)
    expect(columns).toContain(`last_seen_at`)
    expect(columns).toContain(`caps`)
    // FEED-33: the share is the uuid[] and only the uuid[] — the single-column
    // compat mirror retired with the 0.14.30/0.14.32/0.14.37 floors.
    expect(columns).toContain(`shared_team_ids`)
    expect(columns).not.toContain(`shared_team_id`)
    // #EXP-2231: the sandbox + its hosts sync; the decision stamp never does.
    expect(columns).toContain(`sandbox`)
    expect(columns).toContain(`sandbox_hosts`)
    expect(columns).not.toContain(`sandbox_decided_at`)

    // Anonymous: requireAuth — explicit 401, never a sentinel shape.
    resolveSession.mockResolvedValue(null)
    const anon = await shapeHandler(devicesRoute)({
      request: new Request(`https://example.com/api/shapes/devices`),
    })
    expect(anon.status).toBe(401)
  })

  it(`devices: zero teams keeps the impossible-match sentinel in the shared arm`, async () => {
    const originUrl = new URL(`https://electric.example/v1/shape`)
    resolveSession.mockResolvedValue({ user: { id: `user-1` } })
    prepareElectricUrl.mockReturnValue(originUrl)
    membership.getUserTeamIds.mockResolvedValue([])

    await shapeHandler(devicesRoute)({
      request: new Request(`https://example.com/api/shapes/devices`, {
        headers: { authorization: `Bearer t` },
      }),
    })

    expect(originUrl.searchParams.get(`where`)).toBe(
      `("user_id" = 'user-1') OR ("shared_team_ids" && '{00000000-0000-0000-0000-000000000000}'::uuid[])`
    )
  })

  // EXP-481: the device-worktrees shape — scoped by the trigger-maintained
  // mirrors, which stay OUT of the allowlist.
  it(`device-worktrees: mirror-scoped where, mirrors excluded from columns`, async () => {
    const originUrl = new URL(`https://electric.example/v1/shape`)
    resolveSession.mockResolvedValue({ user: { id: `user-1` } })
    prepareElectricUrl.mockReturnValue(originUrl)
    membership.getUserTeamIds.mockResolvedValue([`w-1`])

    await shapeHandler(deviceWorktreesRoute)({
      request: new Request(`https://example.com/api/shapes/device-worktrees`, {
        headers: { authorization: `Bearer t` },
      }),
    })

    expect(originUrl.searchParams.get(`where`)).toBe(
      `("user_id" = 'user-1') OR ("shared_team_ids" && '{w-1}'::uuid[])`
    )
    const columns = originUrl.searchParams.get(`columns`)?.split(`,`) ?? []
    expect(columns).toEqual([
      `id`,
      `device_row_id`,
      `repo_full_name`,
      `branch`,
      `issue_identifier`,
      `agents`,
      `dirty`,
      `busy`,
      `reported_at`,
      `created_at`,
      `updated_at`,
    ])

    resolveSession.mockResolvedValue(null)
    const anon = await shapeHandler(deviceWorktreesRoute)({
      request: new Request(`https://example.com/api/shapes/device-worktrees`),
    })
    expect(anon.status).toBe(401)
  })

  // #EXP-2363: the cloud-devices shape — the owner's row + the share mirror,
  // deleted rows out by the static clause; the server's columns behind it.
  it(`cloud-devices: owner or shared, never deleted; host + flags server-only`, async () => {
    const originUrl = new URL(`https://electric.example/v1/shape`)
    resolveSession.mockResolvedValue({ user: { id: `user-1` } })
    prepareElectricUrl.mockReturnValue(originUrl)
    membership.getUserTeamIds.mockResolvedValue([`w-2`, `w-1`])

    await shapeHandler(cloudDevicesRoute)({
      request: new Request(`https://example.com/api/shapes/cloud-devices`, {
        headers: { authorization: `Bearer t` },
      }),
    })

    expect(originUrl.searchParams.get(`where`)).toBe(
      `("state" <> 'deleted') AND (("user_id" = 'user-1') OR ("shared_team_ids" && '{w-1,w-2}'::uuid[]))`
    )
    const columns = originUrl.searchParams.get(`columns`)?.split(`,`) ?? []
    expect(columns).toContain(`state`)
    for (const hidden of [`host_id`, `flags`, `vm_state`, `shared_team_ids`]) expect(columns).not.toContain(hidden)

    resolveSession.mockResolvedValue(null)
    const anon = await shapeHandler(cloudDevicesRoute)({
      request: new Request(`https://example.com/api/shapes/cloud-devices`),
    })
    expect(anon.status).toBe(401)
  })
})

describe(`every shape proxy pins a columns allowlist (REV-49)`, () => {
  beforeEach(() => {
    resolveSession.mockReset()
    prepareElectricUrl.mockReset()
    proxyElectricRequest.mockReset()
    membership.getUserTeamIds.mockReset()
    membership.getReadableUserIdsInTeams.mockReset()
    membership.getReadableTeamIds.mockReset()
    membership.getMemberTeamIds.mockReset()
    proxyElectricRequest.mockResolvedValue(new Response(`ok`))
  })

  // ALL 29 shape routes (the file list in routes/api/shapes/ IS the list).
  // The pin is what makes adding a server-only column to a synced table safe
  // — an unpinned proxy would stream it to every client on the next deploy
  // with no code change and no test failure. A new route added without a
  // `columns` allowlist must be appended here AND fail the sweep until it
  // pins one.
  const allRoutes = [
    [`attachments`, attachmentsRoute],
    [`ci-jobs`, ciJobsRoute],
    [`ci-runs`, ciRunsRoute],
    [`merge-trains`, mergeTrainsRoute],
    [`merge-train-events`, mergeTrainEventsRoute],
    [`boards`, boardsRoute],
    [`comments`, commentsRoute],
    [`device-worktrees`, deviceWorktreesRoute],
    [`devices`, devicesRoute],
    [`issue-events`, issueEventsRoute],
    [`issue-labels`, issueLabelsRoute],
    [`issue-relations`, issueRelationsRoute],
    [`issue-drafts`, issueDraftsRoute],
    [`composer-drafts`, composerDraftsRoute],
    [`sidebar-layout`, sidebarLayoutRoute],
    [`issue-statuses`, issueStatusesRoute],
    [`issue-subscribers`, issueSubscribersRoute],
    [`issues`, issuesRoute],
    [`labels`, labelsRoute],
    [`notifications`, notificationsRoute],
    [`pull-request-issues`, pullRequestIssuesRoute],
    [`pull-request-checks`, pullRequestChecksRoute],
    [`pull-requests`, pullRequestsRoute],
    [`repositories`, repositoriesRoute],
    [`cloud-devices`, cloudDevicesRoute],
    [`messages`, messagesRoute],
    [`session-issues`, sessionIssuesRoute],
    [`sessions`, sessionsRoute],
    [`session-roots`, sessionRootsRoute],
    [`skills`, skillsRoute],
    [`design-systems`, designSystemsRoute],
    [`design-system-versions`, designSystemVersionsRoute],
    [`design-system-defaults`, designSystemDefaultsRoute],
    [`team-invites`, teamInvitesRoute],
    [`team-members`, teamMembersRoute],
    [`teams`, teamsRoute],
    [`users`, usersRoute],
  ] as const

  it.each(allRoutes)(
    `%s sends a non-empty columns param to Electric`,
    async (name, route) => {
      const originUrl = new URL(`https://electric.example/v1/shape`)
      resolveSession.mockResolvedValue({ user: { id: `user-1` } })
      prepareElectricUrl.mockReturnValue(originUrl)
      membership.getUserTeamIds.mockResolvedValue([`w-1`])
      membership.getReadableUserIdsInTeams.mockResolvedValue([`user-1`])
      membership.getReadableTeamIds.mockResolvedValue([`w-1`])
      membership.getMemberTeamIds.mockResolvedValue([`w-1`])

      await shapeHandler(route)({
        request: new Request(`https://example.com/api/shapes/${name}`, {
          headers: { authorization: `Bearer t` },
        }),
      })

      const columns = originUrl.searchParams.get(`columns`)?.split(`,`) ?? []
      // Non-empty is the whole invariant — column SETS are pinned by the
      // per-route specs above (issue_labels has no `id`: composite key).
      expect(columns.length).toBeGreaterThan(0)
    }
  )
})

// #EXP-1380: `messages` loads on demand on web: its subset snapshot params
// pass over its own columns only; every other shape drops them (REV-29).
describe(`subset params (on-demand shapes)`, () => {
  const request = (name: string, where: string) =>
    new Request(
      `https://example.com/api/shapes/${name}?offset=-1&subset__where=${encodeURIComponent(where)}&subset__params=${encodeURIComponent(`{"1":"r-1"}`)}`,
      { headers: { authorization: `Bearer t` } }
    )
  const arm = () => {
    const originUrl = new URL(`https://electric.example/v1/shape`)
    resolveSession.mockResolvedValue({ user: { id: `user-1` } })
    prepareElectricUrl.mockReturnValue(originUrl)
    membership.getUserTeamIds.mockResolvedValue([`w-1`])
    return originUrl
  }

  it(`messages forwards a predicate over its allowlisted columns`, async () => {
    const originUrl = arm()
    const response = await shapeHandler(messagesRoute)({ request: request(`messages`, `"root_id" = $1`) })
    expect(response.status).not.toBe(400)
    expect(originUrl.searchParams.get(`subset__where`)).toBe(`"root_id" = $1`)
    expect(originUrl.searchParams.get(`subset__params`)).toBe(`{"1":"r-1"}`)
  })

  it(`messages refuses a predicate over a server-only column`, async () => {
    arm()
    const response = await shapeHandler(messagesRoute)({ request: request(`messages`, `"owner_id" = $1`) })
    expect(response.status).toBe(400)
  })

  it(`another shape never forwards them`, async () => {
    const originUrl = arm()
    await shapeHandler(sessionIssuesRoute)({ request: request(`session-issues`, `"id" = $1`) })
    expect(originUrl.searchParams.has(`subset__where`)).toBe(false)
  })
})

// #EXP-2722: the whole `ci_jobs` table (98k rows on prod) ran Android 0.14.174
// out of heap on every start. The shape keeps open jobs + the last 24–30 h,
// with a cutoff that only moves in 6 h steps (stable shape identity).
describe(`ci-jobs shape bound`, () => {
  const whereAt = async (iso: string) => {
    vi.useFakeTimers({ toFake: [`Date`] })
    vi.setSystemTime(new Date(iso))
    try {
      const originUrl = new URL(`https://electric.example/v1/shape`)
      resolveSession.mockResolvedValue({ user: { id: `user-1` } })
      prepareElectricUrl.mockReturnValue(originUrl)
      membership.getUserTeamIds.mockResolvedValue([`w-1`])
      proxyElectricRequest.mockResolvedValue(new Response(`ok`))
      await shapeHandler(ciJobsRoute)({
        request: new Request(`https://example.com/api/shapes/ci-jobs?offset=-1`, {
          headers: { authorization: `Bearer t` },
        }),
      })
      return originUrl.searchParams.get(`where`)
    } finally {
      vi.useRealTimers()
    }
  }

  it(`keeps only the caller's teams' open jobs and those completed in the last 24–30 h`, async () => {
    expect(await whereAt(`2026-12-11T20:49:00Z`)).toBe(
      `("team_id" IN ('w-1')) AND (("completed_at" IS NULL) OR ("completed_at" >= '2026-12-10T18:00:00.000Z'::timestamptz))`
    )
  })

  it(`moves the cutoff only every 6 h, so one step keeps one shape`, async () => {
    expect(await whereAt(`2026-12-11T18:00:00Z`)).toBe(await whereAt(`2026-12-11T23:59:59Z`))
    expect(await whereAt(`2026-12-11T17:59:59Z`)).not.toBe(await whereAt(`2026-12-11T18:00:00Z`))
  })
})
