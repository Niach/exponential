// #EXP-2407: Design systems and apps (records, handoff, catalog, render,
// screenshot). Moved verbatim out of tools.ts's registerExponentialTools,
// which composes the groups in registration order.
import { expressView } from "@/lib/apps/express"
import { z } from "zod"
import { boardIconSchema } from "@exp/db-schema/domain"
import { EXPORT_TARGETS, type ExportTarget } from "@exp/domain-contract/design-systems-export"
import { eq } from "drizzle-orm"
import { db } from "@/db/connection"
import { resolveTeamUserRef } from "@/lib/team-user-ref"
import { attachments, designSystems } from "@/db/schema"
import { getUserTeamIds } from "@/lib/team-membership"
import { getObject } from "@/lib/storage"
import { appBaseUrl } from "@/lib/notification-email-policy"
import { APP_CATALOG_SECTIONS, appCatalogText, componentCatalogText, linkableScreens } from "@/lib/apps/package"
import { err, ok } from "../helpers"
import { inlineImageForContext } from "../inline-image"
import { sessionDesignSystem } from "@/lib/design-systems"
import { assertTeamFullyGranted, isTeamFullyGranted } from "../scope"
import { RENDER_FORM_FACTORS, renderAppScreen, resolveAppScreen } from "@/lib/apps/render"
import { takeAppScreenshot } from "@/lib/apps/screenshot"
import { caller, convertWarnings, page, pageInput, READ_ONLY, strictInput, testsPassed, uuidString } from "./shared"
import type { ToolScope } from "./scope"

export function registerAppTools(scope: ToolScope) {
  const { server, user, request, access, sessionId, appMeta, teamPageUrl, loadCallerSession } = scope

  // -----------------------------------------------------------------------
  // Design systems (#EXP-2328, fixtures/design-systems.json: the team's
  // genUI theme objects; members read and write like boards)
  // -----------------------------------------------------------------------
  // Every op goes through the tRPC router (`resolveTeamAccess`, the
  // reference's validation and revisions); a confined grant needs the team.

  const dsVersion = z.union([z.number().int().min(1), z.literal(`draft`)])
  const dsDocument = z.record(z.string(), z.unknown())
  async function designSystemTeam(id: string): Promise<string> {
    const [row] = await db.select({ teamId: designSystems.teamId }).from(designSystems).where(eq(designSystems.id, id)).limit(1)
    if (!row) throw new Error(`Design system not found`)
    if (!access.full) assertTeamFullyGranted(access, row.teamId)
    return row.teamId
  }

  server.registerTool(
    `exponential_design_systems_list`,
    {
      annotations: READ_ONLY,
      description: `List a team's design systems (no teamId = your session's team, else every team you reach) with the team default and repository overrides.`,
      inputSchema: strictInput({ teamId: uuidString.optional(), ...pageInput }),
    },
    async ({ teamId, limit, offset }) => {
      try {
        const own = teamId ? null : await loadCallerSession()
        const teamIds = teamId
          ? [teamId]
          : own
            ? [own.teamId]
            : (await getUserTeamIds(user.id)).filter((id) => isTeamFullyGranted(access, id))
        for (const id of teamIds) if (!access.full) assertTeamFullyGranted(access, id)
        const trpc = caller(user, request)
        const teams = await Promise.all(
          teamIds.map(async (id) => {
            const listed = await trpc.designSystems.list({ teamId: id })
            return { teamId: id, ...listed, designSystems: page(listed.designSystems, limit, offset) }
          })
        )
        return ok(teamIds.length === 1 ? teams[0] : { teams })
      } catch (e) {
        return err(e)
      }
    }
  )

  server.registerTool(
    `exponential_design_systems_get`,
    {
      annotations: READ_ONLY,
      description: `Read a design system's document (tokens, guidance, extensions, sources), its eUI theme and versions. version = a number or "draft"; default the draft, else the newest published.`,
      inputSchema: strictInput({ id: uuidString, version: dsVersion.optional() }),
    },
    async ({ id, version }) => {
      try {
        await designSystemTeam(id)
        return ok(await caller(user, request).designSystems.get({ id, version }))
      } catch (e) {
        return err(e)
      }
    }
  )

  server.registerTool(
    `exponential_design_systems_render_draft`,
    {
      annotations: READ_ONLY,
      description: `Preview a genUI surface ({root, data?}, exponential_show's form) with a design system: the theme to render with, an outline and diagnostics. id defaults to your session's design system.`,
      inputSchema: strictInput({
        surface: z.object({ version: z.string().optional(), root: dsDocument, data: z.unknown().optional() }),
        id: uuidString.optional(),
        version: dsVersion.optional(),
        mode: z.enum([`light`, `dark`]).optional(),
        data: dsDocument.optional(),
      }),
    },
    async ({ surface, id, version, mode, data }) => {
      try {
        let target = id
        let at = version
        if (!target) {
          const own = await loadCallerSession()
          const pinned = own ? await sessionDesignSystem(own.id) : null
          if (!pinned) throw new Error(`This session has no design system: pass id`)
          target = pinned.id
          at ??= pinned.version
        }
        await designSystemTeam(target)
        return ok(await caller(user, request).designSystems.render({ id: target, version: at, mode, surface, data }))
      } catch (e) {
        return err(e)
      }
    }
  )

  server.registerTool(
    `exponential_design_systems_export`,
    {
      annotations: READ_ONLY,
      description: `Export a design system version as files: target css, tailwind, swiftui, compose or tokens (W3C/Figma). Returns files [{path, content}] and losses (what the target can't express). version as in get.`,
      inputSchema: strictInput({ id: uuidString, version: dsVersion.optional(), target: z.enum(EXPORT_TARGETS as [ExportTarget, ...ExportTarget[]]) }),
    },
    async (input) => {
      try {
        await designSystemTeam(input.id)
        return ok(await caller(user, request).designSystems.export(input))
      } catch (e) {
        return err(e)
      }
    }
  )

  server.registerTool(
    `exponential_design_systems_create`,
    {
      description: `Create a design system in a team; its draft = document (format 1: theme {extends, modes, tokens, fonts}, density, icons, guidance, extensions, sources) or the default.`,
      inputSchema: strictInput({
        teamId: uuidString,
        name: z.string().min(1).max(64),
        description: z.string().max(1024).optional(),
        document: dsDocument.optional(),
      }),
    },
    async (input) => {
      try {
        if (!access.full) assertTeamFullyGranted(access, input.teamId)
        return ok((await caller(user, request).designSystems.create(input)).designSystem)
      } catch (e) {
        return err(e)
      }
    }
  )

  server.registerTool(
    `exponential_design_systems_update`,
    {
      description: `Edit a design system's draft: document replaces it, patch (JSON merge patch) merges into it or the newest published one. expectedRevision must be current. unlink = refs of linked sources to drop.`,
      inputSchema: strictInput({
        id: uuidString,
        expectedRevision: z.number().int().min(1),
        name: z.string().min(1).max(64).optional(),
        description: z.string().max(1024).optional(),
        document: dsDocument.optional(),
        patch: dsDocument.optional(),
        unlink: z.array(z.string().min(1).max(512)).max(16).optional(),
      }),
    },
    async (input) => {
      try {
        await designSystemTeam(input.id)
        return ok((await caller(user, request).designSystems.update(input)).designSystem)
      } catch (e) {
        return err(e)
      }
    }
  )

  server.registerTool(
    `exponential_design_systems_publish`,
    {
      description: `Publish a design system's draft as its next immutable version (expectedRevision must be current).`,
      inputSchema: strictInput({ id: uuidString, expectedRevision: z.number().int().min(1), note: z.string().max(1024).optional() }),
    },
    async (input) => {
      try {
        await designSystemTeam(input.id)
        const result = await caller(user, request).designSystems.publish(input)
        return ok({ designSystem: result.designSystem, version: result.version.number })
      } catch (e) {
        return err(e)
      }
    }
  )

  server.registerTool(
    `exponential_design_systems_set_default`,
    {
      description: `Set a team's default design system (no repositoryId; designSystemId null clears it) or a repository's override: state inherit, none, or pinned (designSystemId + published version).`,
      inputSchema: strictInput({
        teamId: uuidString,
        repositoryId: uuidString.optional(),
        designSystemId: uuidString.nullable().optional(),
        state: z.enum([`inherit`, `none`, `pinned`]).optional(),
        version: z.number().int().min(1).optional(),
      }),
    },
    async ({ teamId, repositoryId, designSystemId, state, version }) => {
      try {
        if (!access.full) assertTeamFullyGranted(access, teamId)
        const trpc = caller(user, request)
        const result = repositoryId
          ? await trpc.designSystems.setDefault({
              teamId,
              scope: `repository`,
              repositoryId,
              state: state ?? (designSystemId ? `pinned` : `inherit`),
              designSystemId: designSystemId ?? null,
              version: version ?? null,
            })
          : await trpc.designSystems.setDefault({ teamId, scope: `team`, designSystemId: designSystemId ?? null })
        return ok({ default: result.default })
      } catch (e) {
        return err(e)
      }
    }
  )

  // -----------------------------------------------------------------------
  // Apps (VAPP-110: a team's declarative genUI packages; an app's
  // editor session publishes versions here)
  // -----------------------------------------------------------------------

  // The team an apps op works in: the named one, else the caller session's.
  const appsTeam = async (teamId: string | undefined): Promise<string> => {
    const resolved = teamId ?? (await loadCallerSession())?.teamId
    if (!resolved) throw new Error(`Pass teamId.`)
    if (!access.full) assertTeamFullyGranted(access, resolved)
    return resolved
  }
  const appSlug = z
    .string()
    .trim()
    .min(1)
    .max(64)
    .regex(/^[a-z0-9](?:[a-z0-9-]{0,62}[a-z0-9])?$/, `a slug is lowercase letters, digits and dashes`)

  server.registerTool(
    `exponential_apps_list`,
    {
      annotations: READ_ONLY,
      description: `List a team's apps (slug, name, head version). teamId defaults to yours.`,
      inputSchema: strictInput({ teamId: uuidString.optional(), ...pageInput }),
    },
    async ({ teamId, limit, offset }) => {
      try {
        const result = await caller(user, request).apps.list({ teamId: await appsTeam(teamId) })
        return ok(page(result.apps, limit, offset))
      } catch (e) {
        return err(e)
      }
    }
  )

  server.registerTool(
    `exponential_apps_get`,
    {
      annotations: READ_ONLY,
      description: `Read one app by slug with its package (the head, or version = an older one's) and linkableScreens: its navigation and exposed screens, with params and a ready ~/ link (another app may link only to an exposed one).`,
      // #VAPP-292: an MCP Apps host runs the read package in the genUI view.
      _meta: appMeta(`genui`),
      inputSchema: strictInput({ slug: appSlug, teamId: uuidString.optional(), version: z.number().int().min(1).optional() }),
    },
    async ({ slug, teamId, version }) => {
      try {
        const result = await caller(user, request).apps.get({ slug, teamId: await appsTeam(teamId), version })
        const { package: _omit, draftPackage: _draft, express: _express, expressDraft: _expressDraft, ...app } = result.app
        // #VAPP-292: who reads it (the genUI view runs the package as them).
        const mine = await caller(user, request)
          .appAccess.mine({ appId: app.id })
          .catch(() => ({ level: `write` as const }))
        // #FEED-242: owners also read who may use it (default + member rows).
        const levels = await caller(user, request)
          .appAccess.levels({ appId: app.id })
          .catch(() => null)
        const accessView = levels ? { access: { default: levels.default, members: levels.levels } } : {}
        return ok({ ...app, url: await teamPageUrl(app.teamId, `apps/${app.slug}`), version: result.version, package: result.package, linkableScreens: linkableScreens(app.slug, expressView(result.package) ?? result.package), viewer: { id: user.id, access: mine.level }, ...accessView })
      } catch (e) {
        return err(e)
      }
    }
  )

  server.registerTool(
    `exponential_apps_upsert`,
    {
      description: `Write a NEW DRAFT VERSION of an app's package (the editor previews it live; members keep the published version until op publish); a new slug creates the app and publishes it as v1 (name required); on a draft (no version yet) name/icon/color/description rename it and the slug follows (use the returned slug). package = a format 7 App Express envelope, or a format 6 package (converted server-side until the cutover: an issue refuses, warnings come back); note = one line on what changed.`,
      inputSchema: strictInput({
        slug: appSlug,
        teamId: uuidString.optional(),
        name: z.string().trim().min(1).max(64).optional(),
        icon: z.string().max(64).optional(),
        color: z.string().regex(/^#[0-9a-fA-F]{6}$/).optional(),
        description: z.string().max(2000).optional(),
        package: z.record(z.string(), z.unknown()),
        note: z.string().max(500).optional(),
      }),
    },
    async ({ slug, teamId, name, icon, color, description, package: pkg, note }) => {
      try {
        const team = await appsTeam(teamId)
        const api = caller(user, request).apps
        const own = await loadCallerSession()
        const sessionId = own?.rootId ?? own?.id ?? undefined
        const existing = await api.get({ slug, teamId: team }).catch(() => null)
        if (!existing) {
          if (!name) throw new Error(`No app with the slug ${slug}: pass name to create it.`)
          const created = await api.create({
            teamId: team,
            slug,
            name,
            icon: (icon as never) ?? undefined,
            color: color ?? undefined,
            description,
            package: pkg,
            note,
          })
          return ok({ ok: true, id: created.app.id, slug, version: created.app.headVersion, published: created.app.publishedVersion, created: true, ...convertWarnings(created.warnings), ...testsPassed(pkg) })
        }
        // VAPP-176: a DRAFT takes its identity from the agent's first
        // upsert; the slug follows the name.
        let current = slug
        if (existing.app.headVersion === 0 && (name || icon || color || description !== undefined)) {
          const validIcon = boardIconSchema.safeParse(icon)
          const renamed = await api.update({
            id: existing.app.id,
            name,
            icon: validIcon.success ? validIcon.data : undefined,
            color,
            description,
          })
          current = renamed.app.slug
        }
        const result = await api.upsertPackage({ id: existing.app.id, package: pkg, note, sessionId })
        return ok({ ok: true, id: existing.app.id, slug: current, version: result.version, published: existing.app.publishedVersion, created: false, ...convertWarnings(result.warnings), ...testsPassed(pkg) })
      } catch (e) {
        return err(e)
      }
    }
  )

  // eApps V1 (#VAPP-210): move the published pointer.
  server.registerTool(
    `exponential_apps_publish`,
    {
      description: `Publish a version of an app (default: the head draft; an older version = a rollback). Members, the app's exposed tools and automations run the published version. Publish only when the person asks.`,
      inputSchema: strictInput({ slug: appSlug, teamId: uuidString.optional(), version: z.number().int().min(1).optional() }),
    },
    async ({ slug, teamId, version }) => {
      try {
        const result = await caller(user, request).apps.publish({ slug, teamId: await appsTeam(teamId), number: version })
        return ok({ ok: true, slug, published: result.published, head: result.head })
      } catch (e) {
        return err(e)
      }
    }
  )

  server.registerTool(
    `exponential_apps_delete`,
    {
      description: `Move an app to the trash (its creator or a team owner).`,
      inputSchema: strictInput({ slug: appSlug, teamId: uuidString.optional() }),
    },
    async ({ slug, teamId }) => {
      try {
        await caller(user, request).apps.delete({ slug, teamId: await appsTeam(teamId) })
        return ok({ ok: true, slug, deleted: true })
      } catch (e) {
        return err(e)
      }
    }
  )

  // #FEED-242: who may use an app (owners): the default for members
  // without a row ("Everyone else") and per-member levels.
  server.registerTool(
    `exponential_apps_access`,
    {
      description: `Set who may use an app (team owners): default = the level of members without their own (none hides the app, read = no writes; the creator and owners stay write), members = {<user id, member id or email>: none|read|write}. Answers the app's default and every member not at write.`,
      inputSchema: strictInput({
        slug: appSlug,
        teamId: uuidString.optional(),
        default: z.enum([`none`, `read`, `write`]).optional(),
        members: z.record(z.string().min(1).max(320), z.enum([`none`, `read`, `write`])).optional(),
      }),
    },
    async ({ slug, teamId, default: level, members }) => {
      try {
        const team = await appsTeam(teamId)
        const app = (await caller(user, request).apps.get({ slug, teamId: team })).app
        // Owners only: levels refuses anyone else before anything is written.
        await caller(user, request).appAccess.levels({ appId: app.id })
        const userIds = await Promise.all(Object.keys(members ?? {}).map((ref) => resolveTeamUserRef(team, ref)))
        if (level) await caller(user, request).appAccess.setDefault({ appId: app.id, level })
        for (const [i, ref] of Object.keys(members ?? {}).entries()) {
          await caller(user, request).appAccess.set({ appId: app.id, userId: userIds[i]!, level: members![ref]! })
        }
        const after = await caller(user, request).appAccess.levels({ appId: app.id })
        return ok({ ok: true, slug, access: { default: after.default, members: after.levels } })
      } catch (e) {
        return err(e)
      }
    }
  )

  // #FEED-364 (apps.json `agentSlot`): an app made before #EXP-1829 gets its agent.
  server.registerTool(
    `exponential_apps_ensure_agent`,
    {
      description: `Give an app its agent when it has none (apps made before agents; its creator or a team owner). Answers {agentId, created}; idempotent. Edit it with exponential_agents_write update.`,
      inputSchema: strictInput({ slug: appSlug, teamId: uuidString.optional() }),
    },
    async ({ slug, teamId }) => {
      try {
        const { agentId, created } = await caller(user, request).apps.ensureAgent({ slug, teamId: await appsTeam(teamId) })
        return ok({ ok: true, slug, agentId, created })
      } catch (e) {
        return err(e)
      }
    }
  )

  // VAPP-122: an app's records (its own data) for an agent: seed, inspect, fix.
  server.registerTool(
    `exponential_apps_records_list`,
    {
      annotations: READ_ONLY,
      description: `List an app's records (its own data) newest first: id, kind, data, createdBy, authorId, createdAt. kind narrows. query = the app's JSON records query (its from or kind) (where, sort, group, aggregate, running, before, sum, limit; catalog): answers its value {rows, count, groups?, totals?…} as the app's bindings see it.`,
      inputSchema: strictInput({
        slug: appSlug,
        teamId: uuidString.optional(),
        kind: z.string().max(32).optional(),
        query: z.record(z.string(), z.unknown()).optional(),
        ...pageInput,
      }),
    },
    async ({ slug, teamId, kind, query, limit, offset }) => {
      try {
        if (query) {
          const of = kind ?? (typeof query.from === `string` ? query.from : undefined)
          if (!of) return err(new Error(`a query needs its kind (kind or query.from)`))
          return ok(await caller(user, request).apps.records.query({ slug, teamId: await appsTeam(teamId), kind: of, query }))
        }
        const result = await caller(user, request).apps.records.list({ slug, teamId: await appsTeam(teamId), kind, limit, offset })
        return ok({ records: result.records })
      } catch (e) {
        return err(e)
      }
    }
  )

  server.registerTool(
    `exponential_apps_records_upsert`,
    {
      description: `Create one record of an app (data validated against the kind's schema in its package), or with id patch that record's data (only its author or a team owner). author = a member (user id, memberId or email) to write for them (owners only; with id: reassigns). The app's bindings repaint live.`,
      inputSchema: strictInput({
        slug: appSlug,
        teamId: uuidString.optional(),
        kind: z.string().trim().min(1).max(32),
        data: z.record(z.string(), z.unknown()),
        id: uuidString.optional(),
        author: z.string().min(1).max(254).optional(),
      }),
    },
    async ({ slug, teamId, kind, data, id, author }) => {
      try {
        const team = await appsTeam(teamId)
        // #FEED-218: the MCP boundary accepts a member id or email too.
        const authorId = author === undefined ? undefined : await resolveTeamUserRef(team, author)
        const result = await caller(user, request).apps.records.upsert({ slug, teamId: team, kind, data, recordId: id, author: authorId })
        return ok({ ok: true, id: result.id, created: result.created })
      } catch (e) {
        return err(e)
      }
    }
  )

  server.registerTool(
    `exponential_apps_records_delete`,
    {
      description: `Delete one record of an app by id (only its author or a team owner).`,
      inputSchema: strictInput({ slug: appSlug, teamId: uuidString.optional(), id: uuidString }),
    },
    async ({ slug, teamId, id }) => {
      try {
        await caller(user, request).apps.records.delete({ slug, teamId: await appsTeam(teamId), recordId: id })
        return ok({ ok: true, id, deleted: true })
      } catch (e) {
        return err(e)
      }
    }
  )

  // VAPP-215 (R4): a record's history and a restore of an earlier state.
  server.registerTool(
    `exponential_apps_records_history`,
    {
      annotations: READ_ONLY,
      description: `A record's history newest first (90 days): id (the eventId), op (create/update/delete/restore), actor, via, patch, before, createdAt.`,
      inputSchema: strictInput({ slug: appSlug, teamId: uuidString.optional(), id: uuidString }),
    },
    async ({ slug, teamId, id }) => {
      try {
        const result = await caller(user, request).apps.records.history({ slug, teamId: await appsTeam(teamId), recordId: id })
        return ok({ events: result.events })
      } catch (e) {
        return err(e)
      }
    }
  )

  server.registerTool(
    `exponential_apps_records_restore`,
    {
      description: `Restore a record to the state one of its history events left (eventId from records_history), as a new write (needs update on the record).`,
      inputSchema: strictInput({ slug: appSlug, teamId: uuidString.optional(), id: uuidString, eventId: uuidString }),
    },
    async ({ slug, teamId, id, eventId }) => {
      try {
        await caller(user, request).apps.records.restore({ slug, teamId: await appsTeam(teamId), recordId: id, eventId })
        return ok({ ok: true, id, restored: true })
      } catch (e) {
        return err(e)
      }
    }
  )

  // #VAPP-236 (A2): the `handoff` action: an app's own agent hand-off.
  server.registerTool(
    `exponential_apps_handoff`,
    {
      description: `Run an app's agent hand-off (one of its published exposes whose run is agent) as you: its team agent gets the app's prompt + input as data in your conversation with it. record = the app record it is about.`,
      inputSchema: strictInput({
        slug: appSlug,
        teamId: uuidString.optional(),
        tool: z.string().min(1).max(64),
        input: z.record(z.string(), z.unknown()).optional(),
        record: z.object({ kind: z.string().min(1).max(32), id: uuidString }).optional(),
      }),
    },
    async ({ slug, teamId, tool, input, record }) => {
      try {
        const out = await caller(user, request).apps.handoff({ slug, teamId: await appsTeam(teamId), tool, input: input ?? {}, record })
        return ok({ ok: true, slug, tool, sessionId: out.sessionId })
      } catch (e) {
        return err(e)
      }
    }
  )

  server.registerTool(
    `exponential_apps_catalog`,
    {
      annotations: READ_ONLY,
      description: `The package format, the bindings (exp: sources), the host functions, records and every genUI component an app may use (about 60 KB in full). sections = just those parts: ${APP_CATALOG_SECTIONS.join(`, `)} (index = one line per component); start with sections: ["package", "screens", "sources", "index"]. only = just these components' props (for an exponential_show surface).`,
      inputSchema: strictInput({
        sections: z.array(z.enum(APP_CATALOG_SECTIONS)).min(1).max(APP_CATALOG_SECTIONS.length).optional(),
        only: z.array(z.string().min(1).max(40)).min(1).max(20).optional(),
      }),
    },
    async ({ sections, only }) => {
      try {
        // #FEED-218: sections and only combine (the parts, then the props).
        const parts = [sections ? appCatalogText(sections) : ``, only ? componentCatalogText(only) : ``].filter(Boolean)
        return ok(parts.length ? parts.join(`\n\n`) : appCatalogText())
      } catch (e) {
        return err(e)
      }
    }
  )

  // #FEED-218: an agent with no screen checks what it built: the screen
  // resolved on the server as a viewer sees it, as text (lib/apps/render.ts).
  server.registerTool(
    `exponential_apps_render`,
    {
      annotations: READ_ONLY,
      description: `Render one app screen as a member sees it, as TEXT (no picture): every binding followed (records under the read policy, exp: sources), the tree bound to its data, one line per component (props a person reads, list sizes, a list's first items) plus issues (failed expressions, empty or unbound lists, unknown sources). Check every screen before publish. screen = its template id (default: the first), params = its params, version head (default) | published, formFactor phone | desktop (the navigation the host draws), asUser = another member (user id, memberId or email; owners only).`,
      inputSchema: strictInput({
        slug: appSlug,
        teamId: uuidString.optional(),
        screen: z.string().min(1).max(64).optional(),
        params: z.record(z.string(), z.string().max(500)).optional(),
        version: z.enum([`head`, `published`]).optional(),
        formFactor: z.enum(RENDER_FORM_FACTORS).optional(),
        asUser: z.string().min(1).max(254).optional(),
      }),
    },
    async ({ slug, teamId, ...rest }) => {
      try {
        return ok(await renderAppScreen({ userId: user.id, teamId: await appsTeam(teamId), slug, ...rest }))
      } catch (e) {
        return err(e)
      }
    }
  )

  // #FEED-244 (part D of #FEED-218): the same screen as a PICTURE, painted
  // on the calling session's device (lib/apps/screenshot.ts); the server
  // never paints. A write: the picture is a loose attachment in the team.
  server.registerTool(
    `exponential_apps_screenshot`,
    {
      description: `Screenshot one app screen as a member sees it: render's arguments, painted by the eUI painter on your session's device (desktop app or CLI daemon; waits up to 60s, the first call downloads the renderer) into a PNG attachment you see inline. Returns id + url: download the url and upload it to exponential_show pictures as a result. Check screens before publish.`,
      inputSchema: strictInput({
        slug: appSlug,
        teamId: uuidString.optional(),
        screen: z.string().min(1).max(64).optional(),
        params: z.record(z.string(), z.string().max(500)).optional(),
        version: z.enum([`head`, `published`]).optional(),
        formFactor: z.enum(RENDER_FORM_FACTORS).optional(),
        asUser: z.string().min(1).max(254).optional(),
      }),
    },
    async ({ slug, teamId, formFactor, ...rest }) => {
      try {
        const team = await appsTeam(teamId)
        const shot = await takeAppScreenshot({
          userId: user.id,
          access,
          sessionId,
          origin: process.env.BETTER_AUTH_URL ? appBaseUrl() : new URL(request.url).origin,
          formFactor,
          resolve: () => resolveAppScreen({ userId: user.id, teamId: team, slug, ...rest }),
        })
        const [row] = await db.select({ storageKey: attachments.storageKey }).from(attachments).where(eq(attachments.id, shot.id)).limit(1)
        const object = row ? await getObject(row.storageKey) : null
        if (!object?.Body) return ok(shot)
        const bytes = await object.Body.transformToByteArray()
        const inlined = await inlineImageForContext(bytes, shot.contentType)
        if (`notShown` in inlined) return ok({ ...shot, note: inlined.notShown })
        return {
          content: [
            { type: `image` as const, data: Buffer.from(inlined.data).toString(`base64`), mimeType: inlined.mimeType },
            { type: `text` as const, text: JSON.stringify(shot, null, 2) },
          ],
        }
      } catch (e) {
        return err(e)
      }
    }
  )
}
