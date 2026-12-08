// #EXP-2407: Teams and boards: the reads and create/update. Moved verbatim
// out of tools.ts's registerExponentialTools, which composes the groups in
// registration order.
import { z } from "zod"
import { hexColorSchema } from "@exp/db-schema/domain"
import { and, asc, eq, gte, inArray, isNull, or } from "drizzle-orm"
import { db } from "@/db/connection"
import { boards, issues, teamMembers, teams } from "@/db/schema"
import { BOARD_FLOW, boardFlow, weekStartOf } from "@exp/domain-contract/board-flow"
import { teamColumns } from "@/lib/team-columns"
import { getBoardTeamId, getUserTeamIds, resolveTeamAccess } from "@/lib/team-membership"
import { boardVisible } from "@/lib/board-visibility"
import { err, ok } from "../helpers"
import { assertBoardGranted, assertTeamFullyGranted, assertTeamVisible, filterVisibleTeamIds, isBoardGranted, isTeamVisible } from "../scope"
import { boardIconEnumSchema, boardWireColumns, caller, page, pageInput, READ_ONLY, strictInput, uuidString } from "./shared"
import type { ToolScope } from "./scope"

export function registerTeamBoardTools(scope: ToolScope) {
  const { server, user, request, access } = scope

  // -----------------------------------------------------------------------
  // Teams
  // -----------------------------------------------------------------------

  server.registerTool(
    `exponential_teams_list`,
    {
      annotations: READ_ONLY,
      description: `List teams the MCP user is a member of.`,
      inputSchema: strictInput({ ...pageInput }),
    },
    async ({ limit, offset }) => {
      try {
        const memberRows = await db
          .select({
            id: teams.id,
            name: teams.name,
            slug: teams.slug,
            iconUrl: teams.iconUrl,
            role: teamMembers.role,
            createdAt: teams.createdAt,
            updatedAt: teams.updatedAt,
          })
          .from(teams)
          .innerJoin(teamMembers, eq(teamMembers.teamId, teams.id))
          .where(eq(teamMembers.userId, user.id))
          .orderBy(asc(teams.name))

        // Membership-only, matching the sync semantics: a team appears
        // only once the user is a member.
        return ok(
          page(
            memberRows.filter((row) => isTeamVisible(access, row.id)),
            limit,
            offset
          )
        )
      } catch (e) {
        return err(e)
      }
    }
  )

  server.registerTool(
    `exponential_teams_get`,
    {
      annotations: READ_ONLY,
      description: `Get a single team by id with its settings and its instructions (the markdown every session of the team gets; owners edit them with teams update).`,
      inputSchema: strictInput({ id: uuidString }),
    },
    async ({ id }) => {
      try {
        assertTeamVisible(access, id)
        await resolveTeamAccess(user.id, id)
        // Projected, never `select()` — server-only columns (comp_tier) stay
        // behind the same allowlist the teams shape pins (REV2-67).
        const [row] = await db
          .select(teamColumns)
          .from(teams)
          .where(eq(teams.id, id))
          .limit(1)
        if (!row) return ok(row)
        // #EXP-2583: the team instructions (Settings › General, the column
        // `agent_prompt`), member-read through the web's own read path.
        const prompt = await caller(user, request).teams.getAgentPrompt({ teamId: id })
        return ok({
          ...row,
          instructions: prompt.agentPrompt,
          instructionsUpdatedAt: prompt.agentPromptUpdatedAt,
          instructionsMaxBytes: prompt.maxBytes,
        })
      } catch (e) {
        return err(e)
      }
    }
  )

  // -----------------------------------------------------------------------
  // Boards
  // -----------------------------------------------------------------------

  server.registerTool(
    `exponential_boards_list`,
    {
      annotations: READ_ONLY,
      description: `List boards in a team, or across all teams the user belongs to.`,
      inputSchema: strictInput({
        teamId: uuidString.optional(),
        ...pageInput,
      }),
    },
    async ({ teamId, limit, offset }) => {
      try {
        let allowedTeamIds: Array<string>
        if (teamId) {
          assertTeamVisible(access, teamId)
          await resolveTeamAccess(user.id, teamId)
          allowedTeamIds = [teamId]
        } else {
          allowedTeamIds = filterVisibleTeamIds(
            access,
            await getUserTeamIds(user.id)
          )
          if (allowedTeamIds.length === 0) return ok([])
        }

        const rows = await db
          .select(boardWireColumns)
          .from(boards)
          .where(and(inArray(boards.teamId, allowedTeamIds), boardVisible()))
          .orderBy(asc(boards.sortOrder), asc(boards.name))

        const filtered = rows.filter((row) =>
          isBoardGranted(access, row.id, row.teamId)
        )
        return ok(page(filtered, limit, offset))
      } catch (e) {
        return err(e)
      }
    }
  )

  server.registerTool(
    `exponential_boards_get`,
    {
      annotations: READ_ONLY,
      description: `Get a single board by id.`,
      inputSchema: strictInput({ id: uuidString }),
    },
    async ({ id }) => {
      try {
        const board = await getBoardTeamId(id)
        assertBoardGranted(access, board.id, board.teamId)
        await resolveTeamAccess(user.id, board.teamId)
        const [row] = await db
          .select(boardWireColumns)
          .from(boards)
          .where(eq(boards.id, id))
          .limit(1)
        return ok(row)
      } catch (e) {
        return err(e)
      }
    }
  )

  // #EXP-2583 (domain-contract fixtures/board-flow.json): weekly inflow,
  // closure and open count, one board or every board of a team in ONE call.
  server.registerTool(
    `exponential_boards_flow`,
    {
      annotations: READ_ONLY,
      description: `Weekly issue flow (created, closed, open) of a board (id) or of every board in a team (teamId); weeks 1-52, default 12.`,
      inputSchema: strictInput({
        id: uuidString.optional(),
        teamId: uuidString.optional(),
        weeks: z.number().int().min(1).max(BOARD_FLOW.maxWeeks).optional(),
      }),
    },
    async ({ id, teamId, weeks }) => {
      try {
        if (!id === !teamId) throw new Error(`Pass id (a board) or teamId (every board of a team).`)
        let picked: Array<{ id: string; teamId: string; name: string; prefix: string }>
        if (id) {
          const board = await getBoardTeamId(id)
          assertBoardGranted(access, board.id, board.teamId)
          await resolveTeamAccess(user.id, board.teamId)
          picked = await db
            .select({ id: boards.id, teamId: boards.teamId, name: boards.name, prefix: boards.prefix })
            .from(boards)
            .where(eq(boards.id, id))
        } else {
          assertTeamVisible(access, teamId!)
          await resolveTeamAccess(user.id, teamId!)
          picked = (
            await db
              .select({ id: boards.id, teamId: boards.teamId, name: boards.name, prefix: boards.prefix })
              .from(boards)
              .where(and(eq(boards.teamId, teamId!), boardVisible()))
              .orderBy(asc(boards.sortOrder), asc(boards.name))
          ).filter((row) => isBoardGranted(access, row.id, row.teamId))
        }
        const now = new Date()
        const span = Math.max(1, Math.min(BOARD_FLOW.maxWeeks, weeks ?? BOARD_FLOW.defaultWeeks))
        const since = new Date(weekStartOf(now.getTime()) - (span - 1) * 7 * 24 * 60 * 60 * 1000)
        // Only what can count: not trashed, and open at the window's start or later.
        const rows = picked.length
          ? await db
              .select({ boardId: issues.boardId, createdAt: issues.createdAt, completedAt: issues.completedAt })
              .from(issues)
              .where(
                and(
                  inArray(issues.boardId, picked.map((board) => board.id)),
                  isNull(issues.deletedAt),
                  or(isNull(issues.completedAt), gte(issues.completedAt, since))
                )
              )
          : []
        const iso = now.toISOString()
        return ok({
          weeks: span,
          boards: picked.map((board) => ({
            boardId: board.id,
            name: board.name,
            prefix: board.prefix,
            flow: boardFlow(
              rows
                .filter((row) => row.boardId === board.id)
                .map((row) => ({ createdAt: row.createdAt.toISOString(), completedAt: row.completedAt?.toISOString() ?? null })),
              iso,
              span
            ),
          })),
        })
      } catch (e) {
        return err(e)
      }
    }
  )

  server.registerTool(
    `exponential_boards_create`,
    {
      description: `Create a board in a team (member; owner/admin to connect a new repo). The repository is optional. Coding features gate on repo presence. Pass repository.repositoryId (registry repo) or repository.fullName ("owner/name") to connect one inline; defaultBranch pins the branch this board's coding sessions branch from and its PRs target (omit = the repo's default). icon is a curated icon name.`,
      inputSchema: strictInput({
        teamId: uuidString,
        name: z.string().min(1).max(255),
        // Mirrors boards.create's floor (EXP-46): letter-led alphanumeric,
        // max 4, unique per team (REV-4) — identifiers stay `{PREFIX}-{number}`
        // referenceable and team-unique.
        prefix: z
          .string()
          .trim()
          .regex(
            /^[A-Za-z][A-Za-z0-9]{0,3}$/,
            `Prefix must be 1-4 letters or digits, starting with a letter`
          ),
        color: hexColorSchema.optional(),
        icon: boardIconEnumSchema.optional(),
        repository: z
          .union([
            z.object({ repositoryId: uuidString }),
            z.object({
              fullName: z
                .string()
                .min(1)
                .max(255)
                .regex(/^[^/\s]+\/[^/\s]+$/, `Expected "owner/name"`),
              defaultBranch: z.string().min(1).max(255).optional(),
              private: z.boolean().optional(),
              installationId: z.number().int().optional(),
            }),
          ])
          .optional(),
        defaultBranch: z.string().min(1).max(255).optional(),
      }),
    },
    async (input) => {
      try {
        // Creating a board needs the whole-team grant — a
        // single-board grant must not spawn siblings it can't see.
        assertTeamFullyGranted(access, input.teamId)
        const result = await caller(user, request).boards.create(input)
        return ok(result.board)
      } catch (e) {
        return err(e)
      }
    }
  )

  server.registerTool(
    `exponential_boards_update`,
    {
      description: `Update a board's name, color, icon, or defaultBranch (the branch its coding sessions branch from and its PRs target; null = follow the repo's default).`,
      inputSchema: strictInput({
        id: uuidString,
        icon: boardIconEnumSchema.nullable().optional(),
        name: z.string().min(1).max(255).optional(),
        color: hexColorSchema.optional(),
        defaultBranch: z.string().min(1).max(255).nullable().optional(),
      }),
    },
    async ({ id, ...rest }) => {
      try {
        if (!access.full) {
          const board = await getBoardTeamId(id)
          assertBoardGranted(access, board.id, board.teamId)
        }
        const result = await caller(user, request).boards.update({
          boardId: id,
          ...rest,
        })
        return ok(result.board)
      } catch (e) {
        return err(e)
      }
    }
  )
}
