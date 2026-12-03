import { z } from "zod"
import { DESIGN_SYSTEM_LIMITS } from "@exp/domain-contract/design-systems"
import { DESIGN_SYSTEM_IMPORTS } from "@exp/domain-contract/design-system-imports"
import { EXPORT_TARGETS, type ExportTarget } from "@exp/domain-contract/design-systems-export"
import { router, authedProcedure, generateTxId } from "@/lib/trpc"
import { resolveTeamAccess } from "@/lib/auth/access"
import { loadSessionForUser } from "@/lib/sessions/access"
import {
  createDesignSystem,
  deleteDesignSystem,
  findDesignSystemEditorSession,
  importDesignSystem,
  exportDesignSystemVersion,
  listDesignSystems,
  loadDesignSystem,
  publishDesignSystem,
  readDesignSystem,
  resolveGenuiPin,
  renderDraft,
  setDesignSystemDefault,
  updateDesignSystem,
} from "@/lib/design-systems"

// #EXP-2328 (fixtures/design-systems.json): team DESIGN SYSTEMS. Regular team
// objects (Danny, 2026-12-02): every member reads (`read`) and creates,
// edits, publishes and sets the team or repository default
// (`mutate_resources`), the boards' rule, through `resolveTeamAccess`. Lists
// are Electric-synced (three member-only shapes); `get` is the published
// document read. Every write returns a txId barrier.

const noNul = (value: string) => !value.includes(`\u0000`)
const nameSchema = z.string().trim().min(1).max(DESIGN_SYSTEM_LIMITS.nameMax).refine(noNul, `Must not contain NUL bytes`)
const descriptionSchema = z.string().max(DESIGN_SYSTEM_LIMITS.descriptionMax).refine(noNul, `Must not contain NUL bytes`)
/** A document or a merge patch: an object; the reference validates it. */
const documentSchema = z.record(z.string(), z.unknown())
const versionSchema = z.union([z.number().int().min(1), z.literal(`draft`)])

export const designSystemCreateInputSchema = z.strictObject({
  teamId: z.string().uuid(),
  // #EXP-2329: none = the server names it (`copy.untitled`, de-duplicated).
  name: nameSchema.optional(),
  description: descriptionSchema.optional(),
  document: documentSchema.optional(),
})

export const designSystemUpdateInputSchema = z
  .strictObject({
    id: z.string().uuid(),
    expectedRevision: z.number().int().min(1),
    name: nameSchema.optional(),
    description: descriptionSchema.optional(),
    document: documentSchema.optional(),
    patch: documentSchema.optional(),
    unlink: z.array(z.string().min(1).max(DESIGN_SYSTEM_LIMITS.refMax)).max(DESIGN_SYSTEM_LIMITS.sourcesMax).optional(),
  })
  .refine((input) => !(input.document && input.patch), `Pass document or patch, not both`)

export const designSystemPublishInputSchema = z.strictObject({
  id: z.string().uuid(),
  expectedRevision: z.number().int().min(1),
  note: z.string().max(1024).refine(noNul, `Must not contain NUL bytes`).optional(),
})

export const designSystemSetDefaultInputSchema = z.discriminatedUnion(`scope`, [
  z.strictObject({ teamId: z.string().uuid(), scope: z.literal(`team`), designSystemId: z.string().uuid().nullable() }),
  z.strictObject({
    teamId: z.string().uuid(),
    scope: z.literal(`repository`),
    repositoryId: z.string().uuid(),
    state: z.enum([`inherit`, `none`, `pinned`]),
    designSystemId: z.string().uuid().nullish(),
    version: z.number().int().min(1).nullish(),
  }),
])

export const designSystemRenderInputSchema = z.strictObject({
  id: z.string().uuid(),
  version: versionSchema.optional(),
  mode: z.enum([`light`, `dark`]).optional(),
  surface: z.object({ version: z.string().optional(), root: z.record(z.string(), z.unknown()), data: z.unknown().optional() }),
  data: z.unknown().optional(),
})

// #EXP-2329 (design-system-pages.json IMPORTS): the server parses.
export const designSystemImportInputSchema = z.strictObject({
  teamId: z.string().uuid(),
  kind: z.enum([`css`, `tailwind`, `app`, `package`, `screenshot`]),
  name: nameSchema.optional(),
  content: z.string().max(DESIGN_SYSTEM_IMPORTS.contentMaxBytes * 2).optional(),
  appId: z.string().uuid().optional(),
  fileName: z.string().trim().min(1).max(DESIGN_SYSTEM_LIMITS.refMax).refine(noNul, `Must not contain NUL bytes`).optional(),
})

export const designSystemExportInputSchema = z.strictObject({
  id: z.string().uuid(),
  version: versionSchema.optional(),
  target: z.enum(EXPORT_TARGETS as [ExportTarget, ...ExportTarget[]]),
})

export const designSystemsRouter = router({
  list: authedProcedure.input(z.object({ teamId: z.string().uuid() })).query(async ({ ctx, input }) => {
    await resolveTeamAccess(ctx.session.user.id, input.teamId, `read`)
    return await listDesignSystems(input.teamId)
  }),

  /** A version's document (`draft`, a number; default: the draft, else
   *  the newest published), its eUI theme and the version list. */
  get: authedProcedure
    .input(z.object({ id: z.string().uuid(), version: versionSchema.optional() }))
    .query(async ({ ctx, input }) => {
      const row = await loadDesignSystem(input.id)
      await resolveTeamAccess(ctx.session.user.id, row.teamId, `read`)
      return await readDesignSystem(input.id, input.version)
    }),

  create: authedProcedure.input(designSystemCreateInputSchema).mutation(async ({ ctx, input }) => {
    await resolveTeamAccess(ctx.session.user.id, input.teamId, `mutate_resources`)
    return await ctx.db.transaction(async (tx) => {
      const txId = await generateTxId(tx)
      const designSystem = await createDesignSystem(tx, input, ctx.session.user.id)
      return { designSystem, txId }
    })
  }),

  update: authedProcedure.input(designSystemUpdateInputSchema).mutation(async ({ ctx, input }) => {
    const row = await loadDesignSystem(input.id)
    await resolveTeamAccess(ctx.session.user.id, row.teamId, `mutate_resources`)
    return await ctx.db.transaction(async (tx) => {
      const txId = await generateTxId(tx)
      const designSystem = await updateDesignSystem(tx, input, ctx.session.user.id)
      return { designSystem, txId }
    })
  }),

  publish: authedProcedure.input(designSystemPublishInputSchema).mutation(async ({ ctx, input }) => {
    const row = await loadDesignSystem(input.id)
    await resolveTeamAccess(ctx.session.user.id, row.teamId, `mutate_resources`)
    return await ctx.db.transaction(async (tx) => {
      const txId = await generateTxId(tx)
      const published = await publishDesignSystem(tx, input, ctx.session.user.id)
      return { designSystem: published.designSystem, version: { id: published.version.id, number: published.version.number }, txId }
    })
  }),

  setDefault: authedProcedure.input(designSystemSetDefaultInputSchema).mutation(async ({ ctx, input }) => {
    await resolveTeamAccess(ctx.session.user.id, input.teamId, `mutate_resources`)
    return await ctx.db.transaction(async (tx) => {
      const txId = await generateTxId(tx)
      const row = await setDesignSystemDefault(tx, input, ctx.session.user.id)
      return { default: row, txId }
    })
  }),

  /** #EXP-2329: DELETE (any member): versions and defaults go with it. */
  delete: authedProcedure.input(z.object({ id: z.string().uuid() })).mutation(async ({ ctx, input }) => {
    const row = await loadDesignSystem(input.id)
    await resolveTeamAccess(ctx.session.user.id, row.teamId, `mutate_resources`)
    return await ctx.db.transaction(async (tx) => {
      const txId = await generateTxId(tx)
      await deleteDesignSystem(tx, input.id)
      return { txId }
    })
  }),

  /** #EXP-2329: IMPORT → a new system with the imported draft. */
  import: authedProcedure.input(designSystemImportInputSchema).mutation(async ({ ctx, input }) => {
    await resolveTeamAccess(ctx.session.user.id, input.teamId, `mutate_resources`)
    return await ctx.db.transaction(async (tx) => {
      const txId = await generateTxId(tx)
      const imported = await importDesignSystem(tx, input, ctx.session.user.id)
      return { ...imported, txId }
    })
  }),

  /** #EXP-2329: the viewer's editor chat for a system (null = none yet). */
  editorSession: authedProcedure.input(z.object({ id: z.string().uuid() })).query(async ({ ctx, input }) => {
    const row = await loadDesignSystem(input.id)
    await resolveTeamAccess(ctx.session.user.id, row.teamId, `read`)
    return { sessionId: await findDesignSystemEditorSession(input.id, ctx.session.user.id) }
  }),

  render: authedProcedure.input(designSystemRenderInputSchema).query(async ({ ctx, input }) => {
    const row = await loadDesignSystem(input.id)
    await resolveTeamAccess(ctx.session.user.id, row.teamId, `read`)
    return await renderDraft(input)
  }),

  /** #EXP-2331 (plan-card.json GENUI PAGES): a genui page's pin for a
   *  session the caller can read (the desktop gateway builds a sealed tree's
   *  plan card): the requested system at a published version, else the
   *  session's own pin; null = none. */
  pin: authedProcedure
    .input(
      z.object({
        sessionId: z.string().uuid(),
        designSystem: z.object({ id: z.string().uuid(), version: z.number().int().min(1).optional() }).optional(),
      })
    )
    .query(async ({ ctx, input }) => {
      const session = await loadSessionForUser(ctx.session.user.id, input.sessionId)
      return { designSystem: await resolveGenuiPin({ id: session.id, teamId: session.teamId }, input.designSystem ?? null) }
    }),

  /** #EXP-2330: one version as a target's files (CSS, Tailwind, SwiftUI,
   *  Compose, W3C tokens) + the loss report. A read. */
  export: authedProcedure.input(designSystemExportInputSchema).query(async ({ ctx, input }) => {
    const row = await loadDesignSystem(input.id)
    await resolveTeamAccess(ctx.session.user.id, row.teamId, `read`)
    return await exportDesignSystemVersion(input)
  }),
})
