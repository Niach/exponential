import { z } from "zod"
import { TRPCError } from "@trpc/server"
import { and, desc, eq, inArray, type SQL } from "drizzle-orm"
import { apps, mcpCalls, mcpSignIns, oauthClients, teamMembers } from "@/db/schema"
import { users } from "@/db/auth-schema"
import { getTeamMember, getUserTeamIds } from "@/lib/auth/membership"
import { revokeSignIn } from "@/lib/emcp/revoke"
import { connectionNames, reachesTeam, reachLabels, signInIsLive } from "@/lib/emcp/sign-ins"
import { authedProcedure, router } from "@/lib/trpc"

// #VAPP-184: Settings › MCP › Clients (Mine | Everyone). An MCP client
// row = one connection: one sign-in of one member (`builtin` = Exponential's
// tools, `apps` = /api/mcp/apps) that can still make a request. Mine = every
// connection of the caller's; Everyone (owners) = those of the team's members
// that reach this team, a single board of it included. Revoke ends that one
// connection (lib/emcp/revoke.ts): a member their own, an owner anyone's in
// their team.

const uuid = z.string().uuid()

export interface McpClientRow {
  /** The connection's own id (`mcp_sign_ins.id`), not the OAuth client's:
   *  every app keys its rows by this field and hands it back to `revoke`. */
  clientId: string
  /** The client's name; several of one member's also say what each reaches
   *  and when it signed in. */
  name: string
  icon: string | null
  userId: string
  userName: string
  userEmail: string
  /** `builtin` or `apps`: what the sign-in was for. */
  kinds: string[]
  /** The apps grant's Read only | Full; null without one. */
  appsAccess: string | null
  connectedAt: string
  lastUsedAt: string | null
}

export const mcpClientsRouter = router({
  list: authedProcedure
    .input(z.object({ teamId: uuid, scope: z.enum([`mine`, `everyone`]).default(`mine`) }))
    .query(async ({ ctx, input }) => {
      const me = await getTeamMember(ctx.session.user.id, input.teamId)
      if (!me) throw new TRPCError({ code: `NOT_FOUND`, message: `Team not found` })
      if (input.scope === `everyone` && me.role !== `owner`) {
        throw new TRPCError({ code: `FORBIDDEN`, message: `Only a team owner sees everyone's MCP clients` })
      }
      const memberIds =
        input.scope === `mine`
          ? [ctx.session.user.id]
          : (await ctx.db.select({ userId: teamMembers.userId }).from(teamMembers).where(eq(teamMembers.teamId, input.teamId))).map((m) => m.userId)
      const signIns = await ctx.db
        .select({
          id: mcpSignIns.id,
          clientId: mcpSignIns.clientId,
          userId: mcpSignIns.userId,
          kind: mcpSignIns.kind,
          access: mcpSignIns.access,
          allTeams: mcpSignIns.allTeams,
          teamIds: mcpSignIns.teamIds,
          boardIds: mcpSignIns.boardIds,
          createdAt: mcpSignIns.createdAt,
          lastUsedAt: mcpSignIns.lastUsedAt,
          name: oauthClients.name,
          icon: oauthClients.icon,
          userName: users.name,
          userEmail: users.email,
        })
        .from(mcpSignIns)
        .innerJoin(oauthClients, eq(oauthClients.clientId, mcpSignIns.clientId))
        .innerJoin(users, eq(users.id, mcpSignIns.userId))
        .where(and(inArray(mcpSignIns.userId, memberIds), signInIsLive(ctx.db), input.scope === `mine` ? undefined : reachesTeam(input.teamId)))
        .orderBy(desc(mcpSignIns.createdAt), mcpSignIns.id)
      if (signIns.length === 0) return { canSeeEveryone: me.role === `owner`, clients: [] as McpClientRow[] }
      const reach = await reachLabels(ctx.db, signIns, input.scope === `mine` ? await getUserTeamIds(ctx.session.user.id) : [input.teamId])
      const names = connectionNames(signIns.map((s) => ({ id: s.id, userId: s.userId, name: s.name ?? `MCP client`, reach: reach.get(s.id)!, at: s.createdAt })))
      return {
        canSeeEveryone: me.role === `owner`,
        clients: signIns.map(
          (s): McpClientRow => ({
            clientId: s.id,
            name: names.get(s.id)!,
            icon: s.icon,
            userId: s.userId,
            userName: s.userName,
            userEmail: s.userEmail,
            kinds: [s.kind],
            appsAccess: s.kind === `apps` ? s.access : null,
            connectedAt: s.createdAt.toISOString(),
            lastUsedAt: s.lastUsedAt?.toISOString() ?? null,
          })
        ),
      }
    }),

  /** Revoke one connection (`clientId` = the listed row's): your own (no
   * `userId`), or (an owner) a member's that reaches the team. */
  revoke: authedProcedure
    .input(z.object({ clientId: z.string().min(1).max(2048), teamId: uuid, userId: z.string().min(1).optional() }))
    .mutation(async ({ ctx, input }) => {
      const me = await getTeamMember(ctx.session.user.id, input.teamId)
      if (!me) throw new TRPCError({ code: `NOT_FOUND`, message: `Team not found` })
      const target = input.userId ?? ctx.session.user.id
      const own = target === ctx.session.user.id
      if (!own) {
        if (me.role !== `owner`) throw new TRPCError({ code: `FORBIDDEN`, message: `Only a team owner can revoke another member's client` })
        if (!(await getTeamMember(target, input.teamId))) throw new TRPCError({ code: `NOT_FOUND`, message: `Member not found` })
      }
      const find = (which: SQL | undefined) =>
        ctx.db
          .select({ id: mcpSignIns.id })
          .from(mcpSignIns)
          .where(and(eq(mcpSignIns.userId, target), which, own ? undefined : reachesTeam(input.teamId)))
          .limit(2)
      let found = uuid.safeParse(input.clientId).success ? await find(eq(mcpSignIns.id, input.clientId)) : []
      // A list loaded before each connection had its own row sends the OAuth
      // client id: good for the only one, never a guess between several.
      if (found.length === 0) found = await find(and(eq(mcpSignIns.clientId, input.clientId), signInIsLive(ctx.db)))
      if (found.length > 1) {
        throw new TRPCError({ code: `CONFLICT`, message: `This client has several connections now. Open the list again and revoke the one you mean.` })
      }
      if (!found[0] || !(await revokeSignIn(ctx.db, target, found[0].id))) throw new TRPCError({ code: `NOT_FOUND`, message: `Client not found` })
      return { ok: true as const }
    }),
})

export interface McpActivityRow {
  id: string
  tool: string
  status: string
  error: string | null
  appName: string | null
  userName: string
  clientName: string | null
  createdAt: string
}

// #VAPP-185: Settings › MCP › Activity: the `mcp_calls` audit, newest first
// (90 days by retention): owners the team's calls, a member their own.
export const mcpActivityRouter = router({
  list: authedProcedure
    .input(z.object({ teamId: uuid, limit: z.number().int().min(1).max(200).default(100) }))
    .query(async ({ ctx, input }): Promise<{ owner: boolean; calls: McpActivityRow[] }> => {
      const me = await getTeamMember(ctx.session.user.id, input.teamId)
      if (!me) throw new TRPCError({ code: `NOT_FOUND`, message: `Team not found` })
      const owner = me.role === `owner`
      const rows = await ctx.db
        .select({
          id: mcpCalls.id,
          tool: mcpCalls.tool,
          status: mcpCalls.status,
          error: mcpCalls.error,
          appName: apps.name,
          userName: users.name,
          userEmail: users.email,
          clientName: oauthClients.name,
          createdAt: mcpCalls.createdAt,
        })
        .from(mcpCalls)
        .leftJoin(apps, eq(apps.id, mcpCalls.appId))
        .leftJoin(users, eq(users.id, mcpCalls.userId))
        .leftJoin(oauthClients, eq(oauthClients.clientId, mcpCalls.clientId))
        .where(and(eq(mcpCalls.teamId, input.teamId), owner ? undefined : eq(mcpCalls.userId, ctx.session.user.id)))
        .orderBy(desc(mcpCalls.createdAt))
        .limit(input.limit)
      return {
        owner,
        // #EXP-1788: a member without a name reads as their email, on every client.
        calls: rows.map(({ userEmail, ...r }) => ({
          ...r,
          userName: r.userName?.trim() || userEmail || ``,
          createdAt: r.createdAt.toISOString(),
        })),
      }
    }),
})
