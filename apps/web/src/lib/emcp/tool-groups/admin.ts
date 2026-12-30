// #EXP-2407: Owner surface: board delete/repository, team create/update,
// invites, MCP servers. Moved verbatim out of tools.ts's
// registerExponentialTools, which composes the groups in registration order.
import { insertMcpServer, secretValuesFor } from "@/lib/trpc/mcp-servers"
import { storeSecret } from "@/lib/emcp/upstream/credentials"
import { probeMcpServer } from "@/lib/emcp/upstream/mcp-client"
import { listUpstreamEvents, subscribeUpstreamEvent, unsubscribeUpstreamEvent } from "@/lib/emcp/upstream/events"
import { z } from "zod"
import { issueEstimationValues, MAX_MCP_SERVER_NAME, MAX_MCP_SERVER_NAMES, mcpVariableNameSchema, teamMergeModeValues } from "@exp/db-schema/domain"
import { eq } from "drizzle-orm"
import { db } from "@/db/connection"
import { boards, mcpServers, teamInvites, teams } from "@/db/schema"
import { assertTeamMember, assertTeamOwner, getBoardTeamId } from "@/lib/team-membership"
import { appBaseUrl } from "@/lib/notification-email-policy"
import { err, ok } from "../helpers"
import { assertBoardGranted, assertFullAccess, assertTeamFullyGranted } from "../scope"
import { caller, page, pageInput, READ_ONLY, strictInput, uuidString } from "./shared"
import type { ToolScope } from "./scope"

export function registerAdminTools(scope: ToolScope) {
  const { server, user, request, access } = scope

  // -----------------------------------------------------------------------
  // Boards (delete / retarget repository)
  // -----------------------------------------------------------------------

  server.registerTool(
    `exponential_boards_delete`,
    {
      description: `Move a board to the trash (owner only; by its UUID). Purged with all issues after 48 hours; owners can restore from web settings before then.`,
      inputSchema: strictInput({ id: uuidString }),
    },
    async ({ id }) => {
      try {
        if (!access.full) {
          const board = await getBoardTeamId(id)
          assertBoardGranted(access, board.id, board.teamId)
        }
        await caller(user, request).boards.delete({ boardId: id })
        return ok({ ok: true, id })
      } catch (e) {
        return err(e)
      }
    }
  )

  // #EXP-2606: the web's Board settings › Archive, owners only (boards.archive
  // / unarchive): the board and its issues leave every list until unarchived.
  for (const op of [`archive`, `unarchive`] as const) {
    server.registerTool(
      `exponential_boards_${op}`,
      {
        description:
          op === `archive`
            ? `Archive a board (owner only): it and its issues leave every list and sync until unarchived; nothing is deleted.`
            : `Unarchive a board (owner only): it and its issues come back.`,
        inputSchema: strictInput({ id: uuidString }),
      },
      async ({ id }) => {
        try {
          // An archived board is invisible to getBoardTeamId: read the row itself.
          const [board] = await db.select({ id: boards.id, teamId: boards.teamId }).from(boards).where(eq(boards.id, id)).limit(1)
          if (!board) throw new Error(`Board not found`)
          if (!access.full) assertBoardGranted(access, board.id, board.teamId)
          await caller(user, request).boards[op]({ boardId: id })
          return ok({ ok: true, id, archived: op === `archive` })
        } catch (e) {
          return err(e)
        }
      }
    )
  }

  server.registerTool(
    `exponential_boards_set_repository`,
    {
      description: `Set a board's (UUID) DEFAULT repository (same team), or repositoryId: null to clear it. Owner/admin only. New chats on its issues without a pick or a live PR use it. The branch pin resets unless defaultBranch is passed.`,
      inputSchema: strictInput({
        id: uuidString,
        repositoryId: uuidString.nullable(),
        defaultBranch: z.string().min(1).max(255).optional(),
      }),
    },
    async ({ id, repositoryId, defaultBranch }) => {
      try {
        if (!access.full) {
          const board = await getBoardTeamId(id)
          // Retargeting widens the token's GitHub reach to ANY repo in the
          // team registry (pr_open / pr_files then reach
          // the new repo through the granted board's issues) — so this is
          // a team-registry mutation, gated like repositories_add, not
          // a board-scoped one.
          assertTeamFullyGranted(access, board.teamId)
        }
        const result = await caller(user, request).boards.setRepository({
          boardId: id,
          repositoryId,
          defaultBranch,
        })
        return ok(result.board)
      } catch (e) {
        return err(e)
      }
    }
  )

  // -----------------------------------------------------------------------
  // Teams (create / update)
  // -----------------------------------------------------------------------

  server.registerTool(
    `exponential_teams_create`,
    {
      description: `Create a new team owned by the MCP user (a unique slug is derived from the name).`,
      inputSchema: strictInput({
        name: z.string().min(1).max(255),
        iconUrl: z.string().url().max(2048).optional(),
      }),
    },
    async (input) => {
      try {
        // A new team is outside any selectable grant — full access only.
        assertFullAccess(access)
        const result = await caller(user, request).teams.create(input)
        return ok(result.team)
      } catch (e) {
        return err(e)
      }
    }
  )

  server.registerTool(
    `exponential_teams_update`,
    {
      description: `Update a team's name, URL slug (old slug keeps redirecting; hosted repos' exp://<slug>/… follows, old remotes keep working), icon, estimate scale, merge mode (auto = the merge train lands ready PRs by itself; approval = a person approves first), time zone (IANA; null = each device's; apps read dates in it), instructions (markdown every session of the team gets, replaced whole; "" clears; see teams get for the current text and byte cap) or lead Assistant (a member's Assistant id; null = none) by its UUID. Team owner only.`,
      inputSchema: strictInput({
        id: uuidString,
        name: z.string().min(1).max(255).optional(),
        // #EXP-2767 (renames.json; validated by teams.update).
        slug: z.string().max(48).optional(),
        iconUrl: z.string().url().max(2048).nullable().optional(),
        estimationType: z.enum(issueEstimationValues).optional(),
        // EXP-1709 (merge-train.json MODE).
        mergeMode: z.enum(teamMergeModeValues).optional(),
        // VAPP-201: the team time zone (validated by teams.update).
        timeZone: z.string().max(64).nullable().optional(),
        // #EXP-2583: the team instructions (teams.update `agentPrompt`, the
        // web's Settings › General editor; its byte cap is checked there).
        instructions: z.string().optional(),
        // #EXP-1730: the team's lead Assistant.
        leadAssistantId: uuidString.nullable().optional(),
      }),
    },
    async ({ id, instructions, ...rest }) => {
      try {
        assertTeamFullyGranted(access, id)
        const result = await caller(user, request).teams.update({
          teamId: id,
          ...rest,
          ...(instructions === undefined ? {} : { agentPrompt: instructions }),
        })
        return ok(instructions === undefined ? result.team : { ...result.team, instructions: instructions.trimEnd() })
      } catch (e) {
        return err(e)
      }
    }
  )

  // -----------------------------------------------------------------------
  // Team invites (owner-gated)
  // -----------------------------------------------------------------------

  server.registerTool(
    `exponential_invites_create`,
    {
      description: `Invite someone to a team. Owner only. Pass email to have the server mail the link (emailDelivered reports the attempt); without email, or when the mail failed, token is the link to share. An owner invite needs email and never returns its token. An email invite also adds the person to the team at once as a placeholder member (memberUserId, assignable now; their content carries over when they join). name labels that member.`,
      inputSchema: strictInput({
        teamId: uuidString,
        role: z.enum([`owner`, `member`]).default(`member`),
        email: z.string().email().max(255).optional(),
        name: z.string().trim().max(180).optional(),
      }),
    },
    async (input) => {
      try {
        assertTeamFullyGranted(access, input.teamId)
        if (input.role === `owner` && !input.email) {
          throw new Error(`An owner invite needs an email address. Without one, make the link in the team's settings under Members.`)
        }
        const result = await caller(user, request).teamInvites.create(input)
        // The token lets whoever reads it join: a result says it only when
        // sharing it by hand is the one way left.
        const { token: _token, ...invite } = result.invite as typeof result.invite & { token?: string }
        const shareByHand = input.role !== `owner` && result.emailDelivered !== true
        return ok({
          invite,
          ...(shareByHand ? { token: result.token } : {}),
          emailDelivered: result.emailDelivered,
          memberUserId: result.memberUserId,
          ...(input.role === `owner` && result.emailDelivered !== true
            ? { note: `The email didn't go out, so nobody has the link. Send it again, or invite them as a member in the team's settings under Members and make them an owner once they have joined.` }
            : {}),
        })
      } catch (e) {
        return err(e)
      }
    }
  )

  server.registerTool(
    `exponential_invites_list`,
    {
      annotations: READ_ONLY,
      description: `List the pending (unaccepted) invites for a team. The MCP user must be a member of the team.`,
      inputSchema: strictInput({ teamId: uuidString, ...pageInput }),
    },
    async ({ teamId, limit, offset }) => {
      try {
        assertTeamFullyGranted(access, teamId)
        const result = await caller(user, request).teamInvites.list({
          teamId,
        })
        return ok(page(result.invites, limit, offset))
      } catch (e) {
        return err(e)
      }
    }
  )

  server.registerTool(
    `exponential_invites_revoke`,
    {
      description: `Revoke a pending invite by its UUID. Owner only.`,
      inputSchema: strictInput({ id: uuidString }),
    },
    async ({ id }) => {
      try {
        if (!access.full) {
          const [invite] = await db
            .select({ teamId: teamInvites.teamId })
            .from(teamInvites)
            .where(eq(teamInvites.id, id))
            .limit(1)
          if (!invite) throw new Error(`Invite not found`)
          assertTeamFullyGranted(access, invite.teamId)
        }
        await caller(user, request).teamInvites.revoke({ id })
        return ok({ ok: true, id })
      } catch (e) {
        return err(e)
      }
    }
  )

  // -----------------------------------------------------------------------
  // Team MCP servers (EXP-792): the ONE registry a coding run's extra MCP
  // servers come from. Each member connects once in Settings (the server
  // holds the credential), so the tools list/add/remove and hand back a
  // settings deep link for the connect step — never a credential.
  // -----------------------------------------------------------------------

  /** Settings → MCP servers, auto-starting the connect for `serverId`. */
  const mcpConnectUrl = (teamSlug: string, serverId: string) =>
    `${appBaseUrl()}/t/${encodeURIComponent(teamSlug)}/settings/mcp?connect=${serverId}`

  const loadTeamSlug = async (teamId: string) => {
    const [team] = await db
      .select({ slug: teams.slug })
      .from(teams)
      .where(eq(teams.id, teamId))
      .limit(1)
    if (!team) throw new Error(`Team not found`)
    return team.slug
  }

  server.registerTool(
    `exponential_mcp_servers_list`,
    {
      annotations: READ_ONLY,
      description: `List a team's MCP servers (Linear, Sentry, ...) that coding sessions can connect to, with YOUR connection status (connected | not_connected | expired | error | not_needed), who connected and who shared it with the team's action sessions, and connectUrl: the settings page where you (a person) connect it. Team members only.`,
      inputSchema: strictInput({ teamId: uuidString, ...pageInput }),
    },
    async ({ teamId, limit, offset }) => {
      try {
        assertTeamFullyGranted(access, teamId)
        const rows = await caller(user, request).mcpServers.list({ teamId })
        const slug = await loadTeamSlug(teamId)
        return ok(
          page(rows, limit, offset).map((row) => ({
            id: row.id,
            name: row.name,
            transport: row.transport,
            url: row.url,
            command: row.command,
            auth: row.auth,
            scopes: row.scopes,
            enabledByDefault: row.enabledByDefault,
            connection: row.connection,
            connectedCount: row.connectedCount,
            memberCount: row.memberCount,
            sharedCount: row.sharedCount,
            sharedUserIds: row.sharedUserIds,
            connectedUserIds: row.connectedUserIds,
            connectUrl: row.auth === `none` ? null : mcpConnectUrl(slug, row.id),
          }))
        )
      } catch (e) {
        return err(e)
      }
    }
  )

  server.registerTool(
    `exponential_mcp_servers_add`,
    {
      description: `Add a remote (https) MCP server to a team's registry, never a repo .mcp.json. Owner only. Probes the URL to detect OAuth; name defaults from the host. secrets = {headerName: value} for a server behind secret headers (e.g. Cloudflare Access + a bearer token): it is added as a secret server with those header names and the values become YOUR connection (never echoed); no probe. Returns the row and connectUrl, where each member connects once.`,
      inputSchema: strictInput({
        teamId: uuidString,
        url: z.string().url().max(2048),
        name: z.string().trim().min(1).max(MAX_MCP_SERVER_NAME).optional(),
        secrets: z.record(mcpVariableNameSchema, z.string().min(1).max(4096)).optional(),
      }),
    },
    async ({ teamId, url, name, secrets }) => {
      try {
        assertTeamFullyGranted(access, teamId)
        // #EXP-1793: straight to the registry helpers (the tRPC router
        // refuses an agent's key wholesale); the owner rule still applies.
        // Adding a NEW server is safe for an agent: a secret it stores is
        // one it already holds, and nothing here retargets an existing row.
        const headerNames = secrets ? Object.keys(secrets) : []
        if (secrets && (headerNames.length === 0 || headerNames.length > MAX_MCP_SERVER_NAMES)) {
          throw new Error(`secrets takes 1 to ${MAX_MCP_SERVER_NAMES} headers`)
        }
        await assertTeamOwner(user.id, teamId)
        const probe = secrets ? null : await probeMcpServer(url)
        if (probe && (!probe.reachable || probe.error)) {
          throw new Error(`Could not add ${url}: ${probe.error ?? `unreachable`}`)
        }
        const row = await insertMcpServer(db, user.id, {
          teamId,
          name: name ?? probe?.suggestedName ?? new URL(url).hostname,
          transport: `http`,
          url: probe?.url ?? url,
          auth: secrets ? `secret` : probe!.auth,
          scopes: probe?.scopes ?? [],
          headerNames,
        })
        if (secrets) {
          await storeSecret(db, {
            serverId: row.id,
            userId: user.id,
            teamId,
            values: secretValuesFor(row, { values: secrets }),
          })
        }
        const slug = await loadTeamSlug(teamId)
        return ok({
          ...row,
          connection: secrets ? `connected` : undefined,
          connectUrl: row.auth === `none` ? null : mcpConnectUrl(slug, row.id),
        })
      } catch (e) {
        return err(e)
      }
    }
  )

  server.registerTool(
    `exponential_mcp_servers_remove`,
    {
      description: `Remove an MCP server from its team's registry (by UUID); every member's stored connection to it goes too. Owner only.`,
      inputSchema: strictInput({ id: uuidString }),
    },
    async ({ id }) => {
      try {
        if (!access.full) {
          const [row] = await db
            .select({ teamId: mcpServers.teamId })
            .from(mcpServers)
            .where(eq(mcpServers.id, id))
            .limit(1)
          if (!row) throw new Error(`MCP server not found`)
          assertTeamFullyGranted(access, row.teamId)
        }
        await caller(user, request).mcpServers.remove({ id })
        return ok({ ok: true, id })
      } catch (e) {
        return err(e)
      }
    }
  )
  // #EXP-2680 (event core P5, @exp/emcp upstream.json `events`): upstream MCP
  // events (SEP-3415) into the team event log as `upstream.<server>.<name>`.
  const loadServerTeam = async (id: string) => {
    const [row] = await db.select({ teamId: mcpServers.teamId }).from(mcpServers).where(eq(mcpServers.id, id)).limit(1)
    if (!row) throw new Error(`MCP server not found`)
    assertTeamFullyGranted(access, row.teamId)
    await assertTeamMember(user.id, row.teamId)
    return row.teamId
  }

  server.registerTool(
    `exponential_mcp_servers_events`,
    {
      annotations: READ_ONLY,
      description: `An MCP server's events (its events/list: name, description, delivery, inputSchema; null = it offers no MCP events, or it runs on a device) and the team's subscriptions to them. Each delivered occurrence is a team event upstream.<server>.<name>.`,
      inputSchema: strictInput({ id: uuidString }),
    },
    async ({ id }) => {
      try {
        const teamId = await loadServerTeam(id)
        return ok(await listUpstreamEvents({ userId: user.id, teamId, serverId: id }))
      } catch (e) {
        return err(e)
      }
    }
  )

  server.registerTool(
    `exponential_mcp_servers_subscribe`,
    {
      description: `Subscribe the team (or, with appId, an app binding that declares this server as an upstream) to one event of an MCP server, as your connection. Owner only. Delivery is picked from the event's: webhook (https instance), poll, or the device the server runs on. Each occurrence becomes the team event upstream.<server>.<name>.`,
      inputSchema: strictInput({
        id: uuidString,
        name: z.string().min(1).max(255),
        arguments: z.record(z.string(), z.unknown()).optional(),
        appId: uuidString.optional(),
      }),
    },
    async ({ id, name, arguments: args, appId }) => {
      try {
        const teamId = await loadServerTeam(id)
        await assertTeamOwner(user.id, teamId)
        return ok(await subscribeUpstreamEvent({ userId: user.id, teamId, serverId: id, name, arguments: args, appId }))
      } catch (e) {
        return err(e)
      }
    }
  )

  server.registerTool(
    `exponential_mcp_servers_unsubscribe`,
    {
      description: `Remove a subscription to an MCP server's event (subscriptionId from mcp_servers events). Owner only.`,
      inputSchema: strictInput({ id: uuidString, subscriptionId: uuidString }),
    },
    async ({ id, subscriptionId }) => {
      try {
        const teamId = await loadServerTeam(id)
        await assertTeamOwner(user.id, teamId)
        return ok(await unsubscribeUpstreamEvent({ userId: user.id, teamId, subscriptionId }))
      } catch (e) {
        return err(e)
      }
    }
  )
}
