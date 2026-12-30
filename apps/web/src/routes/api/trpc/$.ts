import { createFileRoute } from "@tanstack/react-router"
import { fetchRequestHandler } from "@trpc/server/adapters/fetch"
import { router } from "@/lib/trpc"
import { db } from "@/db/connection"
import { resolveMcpCredential } from "@/lib/auth/resolve-bearer"
import { checkClientVersion } from "@/lib/client-version"
import { teamsRouter } from "@/lib/trpc/teams"
import { boardsRouter } from "@/lib/trpc/boards"
import { issuesRouter } from "@/lib/trpc/issues"
import { issueDraftsRouter } from "@/lib/trpc/issue-drafts"
import { composerDraftsRouter } from "@/lib/trpc/composer-drafts"
import { issueLabelsRouter } from "@/lib/trpc/issue-labels"
import { relationsRouter } from "@/lib/trpc/relations"
import { labelsRouter } from "@/lib/trpc/labels"
import { statusesRouter } from "@/lib/trpc/statuses"
import { teamInvitesRouter } from "@/lib/trpc/team-invites"
import { teamMembersRouter } from "@/lib/trpc/team-members"
import { usersRouter } from "@/lib/trpc/users"
import { integrationsRouter } from "@/lib/trpc/integrations"
import { adminRouter } from "@/lib/trpc/admin"
import { adminConversionsRouter } from "@/lib/trpc/admin-conversions"
import { adminPerformanceRouter } from "@/lib/trpc/admin-performance"
import { pushTokensRouter } from "@/lib/trpc/push-tokens"
import { commentsRouter } from "@/lib/trpc/comments"
import { attachmentsRouter } from "@/lib/trpc/attachments"
import { repositoriesRouter } from "@/lib/trpc/repositories"
import { promptsRouter } from "@/lib/trpc/prompts"
import { skillsRouter } from "@/lib/trpc/skills"
import { memoriesRouter } from "@/lib/trpc/memories"
import { designSystemsRouter } from "@/lib/trpc/design-systems"
import { appsRouter } from "@/lib/trpc/apps"
import { agentsRouter } from "@/lib/trpc/agents"
import { steerRouter } from "@/lib/trpc/steer"
import { connStatsRouter } from "@/lib/trpc/conn-stats"
import { devicesRouter } from "@/lib/trpc/devices"
import { cloudRouter } from "@/lib/trpc/cloud"
import { installsRouter } from "@/lib/trpc/installs"
import { sessionKeysRouter } from "@/lib/trpc/session-keys"
import { billingRouter } from "@/lib/trpc/billing"
import { onboardingRouter } from "@/lib/trpc/onboarding"
import { subscriptionsRouter } from "@/lib/trpc/subscriptions"
import { notificationsRouter } from "@/lib/trpc/notifications"
import { modelJobsRouter } from "@/lib/trpc/model-jobs"
import { voiceRouter } from "@/lib/trpc/voice"
import { widgetsRouter } from "@/lib/trpc/widgets"
import { appAccessRouter } from "@/lib/trpc/app-access"
import { mcpActivityRouter, mcpClientsRouter } from "@/lib/trpc/mcp-clients"
import { mcpGrantsRouter } from "@/lib/trpc/mcp-grants"
import { memberSpacesRouter } from "@/lib/trpc/member-spaces"
import { loadSpaceGrant } from "@/lib/spaces/grant"
import { mcpServersRouter } from "@/lib/trpc/mcp-servers"
import { sidebarLayoutRouter } from "@/lib/trpc/sidebar-layout"
import { sessionsRouter } from "@/lib/trpc/sessions"
import { pullRequestsRouter } from "@/lib/trpc/pull-requests"
import { importsRouter } from "@/lib/trpc/imports"
import { ciRouter } from "@/lib/trpc/ci"

export const appRouter = router({
  sessions: sessionsRouter,
  pullRequests: pullRequestsRouter,
  teams: teamsRouter,
  boards: boardsRouter,
  issues: issuesRouter,
  issueDrafts: issueDraftsRouter,
  composerDrafts: composerDraftsRouter,
  issueLabels: issueLabelsRouter,
  relations: relationsRouter,
  labels: labelsRouter,
  statuses: statusesRouter,
  comments: commentsRouter,
  attachments: attachmentsRouter,
  repositories: repositoriesRouter,
  // #EXP-1617: eCode's own CI.
  ci: ciRouter,
  prompts: promptsRouter,
  skills: skillsRouter,
  memories: memoriesRouter,
  designSystems: designSystemsRouter,
  apps: appsRouter,
  agents: agentsRouter,
  steer: steerRouter,
  // EXP-1530: P2P connection analytics (ingest + the admin dashboard).
  connStats: connStatsRouter,
  devices: devicesRouter,
  // #EXP-2363: the member's cloud device (fixtures/cloud-device.json).
  cloud: cloudRouter,
  // #EXP-2161: members' Assistants on team devices.
  memberSpaces: memberSpacesRouter,
  // EXP-1457 / VAPP-37: the eNet install registry.
  installs: installsRouter,
  sessionKeys: sessionKeysRouter,
  teamInvites: teamInvitesRouter,
  teamMembers: teamMembersRouter,
  users: usersRouter,
  integrations: integrationsRouter,
  admin: adminRouter,
  adminConversions: adminConversionsRouter,
  adminPerformance: adminPerformanceRouter,
  pushTokens: pushTokensRouter,
  billing: billingRouter,
  onboarding: onboardingRouter,
  subscriptions: subscriptionsRouter,
  notifications: notificationsRouter,
  // NEW-67: the member's voice settings (Settings → Voice).
  modelJobs: modelJobsRouter,
  voice: voiceRouter,
  widgets: widgetsRouter,
  mcpGrants: mcpGrantsRouter,
  appAccess: appAccessRouter,
  mcpClients: mcpClientsRouter,
  mcpActivity: mcpActivityRouter,
  mcpServers: mcpServersRouter,
  sidebarLayout: sidebarLayoutRouter,
  imports: importsRouter,
})

export type AppRouter = typeof appRouter

const serve = async ({ request }: { request: Request }) => {
  // Gate outdated native clients with a real HTTP 426 — a tRPC middleware
  // can only produce a 200-wrapped error envelope, which clients can't
  // reliably distinguish at their HTTP layer.
  const upgradeRequired = checkClientVersion(request)
  if (upgradeRequired) return upgradeRequired
  // No procedure takes a form.
  if (request.headers.get(`content-type`)?.trim().toLowerCase().startsWith(`multipart/`)) {
    return new Response(`Unsupported Media Type`, { status: 415 })
  }

  // The body first, then whose request it is: a sign-in that ends while the
  // body comes is refused.
  let req = request
  if (request.method === `POST`) {
    const body = await request.arrayBuffer().catch(() => null)
    if (!body) return new Response(`The request ended early`, { status: 400 })
    req = new Request(request.url, { method: `POST`, headers: request.headers, signal: request.signal, body })
  }

  return fetchRequestHandler({
    endpoint: `/api/trpc`,
    req,
    router: appRouter,
    createContext: async () => {
      // FEED-76: a scoped `expu_` key is MCP-only — unauthenticated here,
      // but named so the 401 explains itself instead of reading as a dead key.
      const { session, keyScope, keyKind, keySessionId, keySpaceId } = await resolveMcpCredential(request)
      // #EXP-2028: a session-bound key is MCP-only too (`resolveSession`).
      if (keyScope || keySessionId) return { db, request, session: null, scopedKey: true as const }
      // #EXP-2161: a member space's own key, while its space lives (401
      // after); an agent key minted through one is MCP-only.
      if (keySpaceId) {
        const space = session?.user && keyKind === `space` ? await loadSpaceGrant(db, session.user.id, keySpaceId) : null
        return space ? { db, request, session, space } : { db, request, session: null }
      }
      return { db, request, session }
    },
  })
}

export const Route = createFileRoute(`/api/trpc/$`)({
  server: {
    handlers: {
      GET: serve,
      POST: serve,
    },
  },
})
