// #EXP-2407: Prompts and skills. Moved verbatim out of tools.ts's
// registerExponentialTools, which composes the groups in registration order.
import { z } from "zod"
import { SKILL_BODY_MAX, SKILL_DESCRIPTION_MAX, SKILL_NAME_MAX, SKILL_NAME_PATTERN } from "@exp/db-schema/domain"
import { getUserTeamIds } from "@/lib/team-membership"
import { MAX_PROMPT_BODY, MAX_PROMPT_NAME } from "@/lib/trpc/prompts"
import { err, ok } from "../helpers"
import { assertTeamFullyGranted, isTeamFullyGranted } from "../scope"
import { boardIconEnumSchema, caller, getPromptContext, getSkillContext, page, pageInput, READ_ONLY, strictInput, uuidString } from "./shared"
import type { ToolScope } from "./scope"

export function registerLibraryTools(scope: ToolScope) {
  const { server, user, request, access, ownerOnly } = scope

  // -----------------------------------------------------------------------
  // Prompts (NEW-2: actions became saved PROMPTS; run one with
  // exponential_sessions_send {promptId, text})
  // -----------------------------------------------------------------------
  // FULL team grant even for reads: prompt bodies are executed prompts, not
  // board-workflow aux data. Writes go through the same router as Settings →
  // Prompts: team-owner-only, names unique per team, the router's zod (trim,
  // NUL, blank body) re-validates what these schemas let through.

  server.registerTool(
    `exponential_prompts_list`,
    {
      annotations: READ_ONLY,
      description: `List a team's saved prompts (name, icon). Run one with exponential_sessions_send {promptId, text}; exponential_prompts {op: "get"} reads its body.`,
      inputSchema: strictInput({ teamId: uuidString, ...pageInput }),
    },
    async ({ teamId, limit, offset }) => {
      try {
        if (!access.full) assertTeamFullyGranted(access, teamId)
        const result = await caller(user, request).prompts.list({ teamId })
        return ok(page(result.prompts, limit, offset))
      } catch (e) {
        return err(e)
      }
    }
  )

  server.registerTool(
    `exponential_prompts_get`,
    {
      annotations: READ_ONLY,
      description: `Read one saved prompt by UUID, its markdown body included.`,
      inputSchema: strictInput({ id: uuidString }),
    },
    async ({ id }) => {
      try {
        if (!access.full) {
          assertTeamFullyGranted(access, (await getPromptContext(id)).teamId)
        }
        const result = await caller(user, request).prompts.get({ id })
        return ok(result.prompt)
      } catch (e) {
        return err(e)
      }
    }
  )

  server.registerTool(
    `exponential_prompts_create`,
    {
      description: `Create a saved prompt in a team (owners only): a name, a markdown body, an optional icon.`,
      inputSchema: strictInput({
        teamId: uuidString,
        name: z.string().min(1).max(MAX_PROMPT_NAME),
        body: z.string().min(1).max(MAX_PROMPT_BODY),
        icon: boardIconEnumSchema.optional(),
      }),
    },
    async (input) => {
      try {
        assertTeamFullyGranted(access, input.teamId)
        const result = await caller(user, request).prompts.create(input)
        return ok(result.prompt)
      } catch (e) {
        return err(e)
      }
    }
  )

  server.registerTool(
    `exponential_prompts_update`,
    {
      description: `Update a saved prompt's name, body or icon (by its UUID; owners only). Returns the updated prompt.`,
      inputSchema: strictInput({
        id: uuidString,
        name: z.string().min(1).max(MAX_PROMPT_NAME).optional(),
        body: z.string().min(1).max(MAX_PROMPT_BODY).optional(),
        icon: boardIconEnumSchema.nullable().optional(),
      }),
    },
    async (input) => {
      try {
        if (!access.full) {
          assertTeamFullyGranted(access, (await getPromptContext(input.id)).teamId)
        }
        const result = await caller(user, request).prompts.update(input)
        return ok(result.prompt)
      } catch (e) {
        return err(e)
      }
    }
  )

  server.registerTool(
    `exponential_prompts_delete`,
    {
      description: `Delete a saved prompt (by its UUID; owners only).`,
      inputSchema: strictInput({ id: uuidString }),
    },
    async ({ id }) => {
      try {
        if (!access.full) {
          assertTeamFullyGranted(access, (await getPromptContext(id)).teamId)
        }
        await caller(user, request).prompts.delete({ id })
        return ok({ ok: true, id })
      } catch (e) {
        return err(e)
      }
    }
  )

  // -----------------------------------------------------------------------
  // Skills (#EXP-1663: the team's SKILL.md library, fixtures/skills.json)
  // -----------------------------------------------------------------------
  // Like prompts: a FULL team grant even for reads (a skill body is executed
  // instructions), every op through the same tRPC router as Settings › Skills
  // (members read, owners write; its zod re-validates name, description, body).

  /** The teams a skills read covers: the one named, else every team of the
   *  caller's this grant fully reaches. */
  async function skillTeams(teamId: string | undefined): Promise<string[]> {
    if (teamId) {
      assertTeamFullyGranted(access, teamId)
      return [teamId]
    }
    return (await getUserTeamIds(user.id)).filter((id) => isTeamFullyGranted(access, id))
  }

  async function listSkills(teamIds: string[]) {
    const trpc = caller(user, request)
    const lists = await Promise.all(teamIds.map((teamId) => trpc.skills.list({ teamId })))
    return lists.flatMap((list) => list.skills)
  }

  server.registerTool(
    `exponential_skills_list`,
    {
      annotations: READ_ONLY,
      description: `List skills (name, description, enabledByDefault, builtin; no body) of a team, or of every team you reach. search matches name or description. exponential_skills {op: "get"} reads a body.`,
      inputSchema: strictInput({ teamId: uuidString.optional(), search: z.string().max(200).optional(), ...pageInput }),
    },
    async ({ teamId, search, limit, offset }) => {
      try {
        const needle = search?.trim().toLowerCase()
        const rows = (await listSkills(await skillTeams(teamId))).filter(
          (skill) =>
            !needle || skill.name.includes(needle) || skill.description.toLowerCase().includes(needle)
        )
        return ok(page(rows, limit, offset))
      } catch (e) {
        return err(e)
      }
    }
  )

  server.registerTool(
    `exponential_skills_get`,
    {
      annotations: READ_ONLY,
      description: `Read one skill, its SKILL.md body included: by UUID, or by name (+ teamId when several of your teams have one). A built-in (builtin: true, read-only) lists its files; file = one of them returns that file instead.`,
      inputSchema: strictInput({
        id: uuidString.optional(),
        name: z.string().min(1).max(SKILL_NAME_MAX).optional(),
        teamId: uuidString.optional(),
        file: z.string().min(1).max(200).optional(),
      }),
    },
    async ({ id, name, teamId, file }) => {
      try {
        let skillId = id
        if (!skillId) {
          if (!name) throw new Error(`Pass id, or name (+ teamId)`)
          const matches = (await listSkills(await skillTeams(teamId))).filter((skill) => skill.name === name)
          if (matches.length === 0) throw new Error(`Skill not found`)
          if (matches.length > 1) throw new Error(`Several teams have a skill named "${name}": pass teamId`)
          skillId = matches[0]!.id
        } else if (!access.full) {
          assertTeamFullyGranted(access, (await getSkillContext(skillId)).teamId)
        }
        if (file) return ok(await caller(user, request).skills.file({ id: skillId, path: file }))
        const result = await caller(user, request).skills.get({ id: skillId })
        return ok(result.skill)
      } catch (e) {
        return err(e)
      }
    }
  )

  const skillName = z.string().min(1).max(SKILL_NAME_MAX).regex(SKILL_NAME_PATTERN, `Use lowercase letters, numbers and hyphens`)
  const skillDescription = z.string().min(1).max(SKILL_DESCRIPTION_MAX)
  const skillBody = z.string().min(1).max(SKILL_BODY_MAX)

  server.registerTool(
    `exponential_skills_create`,
    {
      description: `Create a skill in a team (owners only): name ([a-z0-9-], unique), description (what makes an agent load it), markdown body (≤ 64 KB), enabledByDefault.`,
      inputSchema: strictInput({
        teamId: uuidString,
        name: skillName,
        description: skillDescription,
        body: skillBody,
        enabledByDefault: z.boolean().optional(),
      }),
    },
    async (input) => {
      try {
        assertTeamFullyGranted(access, input.teamId)
        const result = await caller(user, request).skills.create(input)
        return ok(result.skill)
      } catch (e) {
        return err(ownerOnly(e))
      }
    }
  )

  server.registerTool(
    `exponential_skills_update`,
    {
      description: `Update a skill's name, description, body or enabledByDefault (by its UUID; owners only). Returns the updated skill.`,
      inputSchema: strictInput({
        id: uuidString,
        name: skillName.optional(),
        description: skillDescription.optional(),
        body: skillBody.optional(),
        enabledByDefault: z.boolean().optional(),
      }),
    },
    async (input) => {
      try {
        if (!access.full) {
          assertTeamFullyGranted(access, (await getSkillContext(input.id)).teamId)
        }
        const result = await caller(user, request).skills.update(input)
        return ok(result.skill)
      } catch (e) {
        return err(ownerOnly(e))
      }
    }
  )

  server.registerTool(
    `exponential_skills_delete`,
    {
      description: `Delete a skill (by its UUID; owners only). Sessions that picked it run without it from their next start.`,
      inputSchema: strictInput({ id: uuidString }),
    },
    async ({ id }) => {
      try {
        if (!access.full) {
          assertTeamFullyGranted(access, (await getSkillContext(id)).teamId)
        }
        await caller(user, request).skills.delete({ id })
        return ok({ ok: true, id })
      } catch (e) {
        return err(ownerOnly(e))
      }
    }
  )
}
