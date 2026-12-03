import { TRPCError } from "@trpc/server"
import { and, asc, desc, eq, isNull, sql } from "drizzle-orm"
import {
  BUILTIN_THEMES,
  describeSurface,
  loadTheme,
  validateTheme,
  type UiNode,
} from "@exponential_app/eui"
import coreCatalog from "@exponential_app/eui/catalog/core.catalog.json"
import {
  DESIGN_SYSTEM_ERRORS,
  applyDesignSystemOp,
  checkDefault,
  createDesignSystemState,
  designSystemPromptBlock,
  renderDiagnostics,
  resolveDesignSystem,
  validateDesignSystemDocument,
  type DefaultTarget,
  type DesignSystemDocument,
  type DesignSystemErrorCode,
  type DesignSystemIssue,
  type DesignSystemState,
  type RenderDiagnostic,
  type RepositoryOverride,
} from "@exp/domain-contract/design-systems"
import {
  DESIGN_SYSTEM_PAGES_COPY,
  editorBrief,
  stampTheme as stampDocumentTheme,
} from "@exp/domain-contract/design-system-pages"
import {
  DESIGN_SYSTEM_IMPORT_ERRORS,
  DesignSystemImportError,
  importedDocument,
  runImport,
  type DesignSystemImportKind,
} from "@exp/domain-contract/design-system-imports"
import { exportDesignSystem, type ExportResult, type ExportTarget } from "@exp/domain-contract/design-systems-export"
import { db } from "@/db/connection"
import {
  apps,
  designSystemDefaults,
  designSystemVersions,
  designSystems,
  repositories,
  sessions,
  type DesignSystem,
} from "@/db/schema"
import type { Db, Tx } from "@/lib/sessions/tx"

// #EXP-2328 (phase 1 of #EXP-2323; spec: packages/domain-contract
// fixtures/design-systems.json, reference `@exp/domain-contract/design-systems`):
// the server half of team design systems: create / update / publish with
// optimistic revisions, the defaults, session pickup and render_draft. Access
// is the caller's (the tRPC router: `resolveTeamAccess`, any member writes).



const errorText = (code: DesignSystemErrorCode) => DESIGN_SYSTEM_ERRORS[code]
const issueText = (issues: readonly DesignSystemIssue[]) =>
  issues
    .slice(0, 20)
    .map((issue) => `${issue.code}${issue.path ? ` at ${issue.path}` : ``}`)
    .join(`; `)

/** The eUI theme a renderer takes (`themeOrDefault`): the document's theme
 *  stamped with the format id, a kebab id and the system's name
 *  (design-system-pages.json `stampCases`, the reference ×4). */
export function stampTheme(document: DesignSystemDocument, systemId: string, name: string, version: number | `draft`) {
  return stampDocumentTheme(document, systemId, name, version) as { $schema: string; id: string; name: string } & DesignSystemDocument[`theme`]
}

/** The reference's checks, then (when the structure holds) eUI's own theme
 *  check on the stamped theme, each issue as `theme` at `theme.<path>`. */
export function validateDocument(document: unknown): DesignSystemIssue[] {
  const issues = validateDesignSystemDocument(document)
  if (issues.length > 0) return issues
  const doc = document as DesignSystemDocument
  const stamped = stampTheme(doc, `00000000`, `check`, `draft`)
  return validateTheme(stamped, { themes: BUILTIN_THEMES }).map((issue) => ({
    code: `theme` as const,
    path: `theme.${issue.path}`,
    message: issue.message,
  }))
}

function invalid(code: DesignSystemErrorCode, issues: readonly DesignSystemIssue[]): TRPCError {
  return new TRPCError({ code: `BAD_REQUEST`, message: `${errorText(code)}: ${issueText(issues)}` })
}

function conflict(currentRevision: number): TRPCError {
  return new TRPCError({ code: `CONFLICT`, message: `${errorText(`revisionConflict`)} (current revision ${currentRevision})` })
}

export async function loadDesignSystem(id: string, database: Db | Tx = db): Promise<DesignSystem> {
  const [row] = await database.select().from(designSystems).where(eq(designSystems.id, id)).limit(1)
  if (!row) throw new TRPCError({ code: `NOT_FOUND`, message: `Design system not found` })
  return row
}

async function versionDocument(database: Db | Tx, designSystemId: string, number: number) {
  const [row] = await database
    .select()
    .from(designSystemVersions)
    .where(and(eq(designSystemVersions.designSystemId, designSystemId), eq(designSystemVersions.number, number)))
    .limit(1)
  return row ?? null
}

/** The reference state of a row (only the newest version: an edit's base). */
async function stateOf(tx: Tx, row: DesignSystem): Promise<DesignSystemState> {
  const newest = row.publishedVersion > 0 ? await versionDocument(tx, row.id, row.publishedVersion) : null
  return {
    name: row.name,
    description: row.description,
    revision: row.revision,
    publishedVersion: row.publishedVersion,
    draft: row.draft ?? null,
    versions: newest ? [{ number: newest.number, document: newest.document }] : [],
  }
}

/** #EXP-2329: a free name in the team: `base`, else `base 2`, `base 3`… */
async function freeName(tx: Tx, teamId: string, base: string): Promise<string> {
  const rows = await tx.select({ name: designSystems.name }).from(designSystems).where(eq(designSystems.teamId, teamId))
  const taken = new Set(rows.map((row) => row.name.toLowerCase()))
  const stem = base.slice(0, 58)
  if (!taken.has(stem.toLowerCase())) return stem
  for (let n = 2; ; n++) if (!taken.has(`${stem} ${n}`.toLowerCase())) return `${stem} ${n}`
}

export async function createDesignSystem(
  tx: Tx,
  input: { teamId: string; name?: string; description?: string; document?: unknown },
  userId: string
) {
  // #EXP-2329: New = no name: the server names it (`copy.untitled`, de-duplicated).
  const name = input.name ?? (await freeName(tx, input.teamId, DESIGN_SYSTEM_PAGES_COPY.untitled))
  const state = createDesignSystemState(name, input.document ?? null, input.description ?? ``)
  const issues = validateDocument(state.draft)
  if (issues.length > 0) throw invalid(`invalidDocument`, issues)
  const [row] = await tx
    .insert(designSystems)
    .values({
      teamId: input.teamId,
      name,
      description: state.description,
      draft: state.draft as Record<string, unknown>,
      revision: state.revision,
      publishedVersion: 0,
      createdById: userId,
      updatedById: userId,
    })
    .onConflictDoNothing({ target: [designSystems.teamId, designSystems.name] })
    .returning()
  if (!row) throw new TRPCError({ code: `CONFLICT`, message: `A design system named "${name}" already exists in this team` })
  return row
}

export async function updateDesignSystem(
  tx: Tx,
  input: {
    id: string
    expectedRevision: number
    name?: string
    description?: string
    document?: unknown
    patch?: unknown
    unlink?: string[]
  },
  userId: string
) {
  // Row lock: two concurrent updates on one revision → exactly one wins.
  const [row] = await tx.select().from(designSystems).where(eq(designSystems.id, input.id)).limit(1).for(`update`)
  if (!row) throw new TRPCError({ code: `NOT_FOUND`, message: `Design system not found` })
  const result = applyDesignSystemOp(await stateOf(tx, row), { op: `update`, ...input })
  if (!result.ok) {
    if (result.error === `revisionConflict`) throw conflict(row.revision)
    throw invalid(result.error, result.issues ?? [])
  }
  const next = result.state
  if (next.draft !== row.draft && next.draft !== null) {
    const issues = validateDocument(next.draft)
    if (issues.length > 0) throw invalid(`invalidDocument`, issues)
  }
  const [updated] = await tx
    .update(designSystems)
    .set({
      name: next.name,
      description: next.description,
      draft: next.draft as Record<string, unknown> | null,
      revision: next.revision,
      updatedById: userId,
    })
    .where(and(eq(designSystems.id, row.id), eq(designSystems.revision, row.revision)))
    .returning()
  if (!updated) throw conflict(row.revision + 1)
  return updated
}

export async function publishDesignSystem(
  tx: Tx,
  input: { id: string; expectedRevision: number; note?: string },
  userId: string
) {
  const [row] = await tx.select().from(designSystems).where(eq(designSystems.id, input.id)).limit(1).for(`update`)
  if (!row) throw new TRPCError({ code: `NOT_FOUND`, message: `Design system not found` })
  const result = applyDesignSystemOp(await stateOf(tx, row), { op: `publish`, expectedRevision: input.expectedRevision }, validateDocument)
  if (!result.ok) {
    if (result.error === `revisionConflict`) throw conflict(row.revision)
    if (result.error === `nothingToPublish`) throw new TRPCError({ code: `BAD_REQUEST`, message: errorText(`nothingToPublish`) })
    throw invalid(result.error, result.issues ?? [])
  }
  const number = result.published!
  const [version] = await tx
    .insert(designSystemVersions)
    .values({
      designSystemId: row.id,
      teamId: row.teamId,
      number,
      document: row.draft as Record<string, unknown>,
      note: input.note ?? null,
      publishedById: userId,
    })
    .returning()
  const [updated] = await tx
    .update(designSystems)
    .set({ draft: null, revision: result.state.revision, publishedVersion: number, updatedById: userId })
    .where(eq(designSystems.id, row.id))
    .returning()
  return { designSystem: updated!, version: version! }
}

/** The team's systems → their newest published number (the reference's map). */
async function publishedMap(database: Db | Tx, teamId: string): Promise<Record<string, number>> {
  const rows = await database
    .select({ id: designSystems.id, publishedVersion: designSystems.publishedVersion })
    .from(designSystems)
    .where(eq(designSystems.teamId, teamId))
  return Object.fromEntries(rows.map((row) => [row.id, row.publishedVersion]))
}

export type SetDefaultInput =
  | { teamId: string; scope: `team`; designSystemId: string | null }
  | {
      teamId: string
      scope: `repository`
      repositoryId: string
      state: `inherit` | `none` | `pinned`
      designSystemId?: string | null
      version?: number | null
    }

export async function setDesignSystemDefault(tx: Tx, input: SetDefaultInput, userId: string) {
  const systems = await publishedMap(tx, input.teamId)
  const target: DefaultTarget =
    input.scope === `team`
      ? { scope: `team`, designSystemId: input.designSystemId }
      : input.state === `pinned`
        ? { scope: `repository`, state: `pinned`, designSystemId: input.designSystemId ?? ``, version: input.version ?? null }
        : { scope: `repository`, state: input.state }
  const refusal = checkDefault(target, systems)
  if (refusal) throw new TRPCError({ code: refusal === `systemNotInTeam` ? `NOT_FOUND` : `BAD_REQUEST`, message: errorText(refusal) })

  if (input.scope === `team`) {
    await tx
      .delete(designSystemDefaults)
      .where(and(eq(designSystemDefaults.teamId, input.teamId), isNull(designSystemDefaults.repositoryId)))
    if (!input.designSystemId) return null
    const [row] = await tx
      .insert(designSystemDefaults)
      .values({ teamId: input.teamId, repositoryId: null, state: `team`, designSystemId: input.designSystemId, setById: userId })
      .returning()
    return row!
  }
  const [repo] = await tx
    .select({ id: repositories.id })
    .from(repositories)
    .where(and(eq(repositories.id, input.repositoryId), eq(repositories.teamId, input.teamId)))
    .limit(1)
  if (!repo) throw new TRPCError({ code: `NOT_FOUND`, message: `Repository not found in this team` })
  await tx.delete(designSystemDefaults).where(eq(designSystemDefaults.repositoryId, input.repositoryId))
  if (input.state === `inherit`) return null
  let versionId: string | null = null
  if (input.state === `pinned`) {
    versionId = (await versionDocument(tx, input.designSystemId!, input.version!))!.id
  }
  const [row] = await tx
    .insert(designSystemDefaults)
    .values({
      teamId: input.teamId,
      repositoryId: input.repositoryId,
      state: input.state,
      designSystemId: input.state === `pinned` ? input.designSystemId! : null,
      versionId,
      setById: userId,
    })
    .returning()
  return row!
}

/** Every default of a team: the team row and each repository override. */
export async function listDefaults(database: Db | Tx, teamId: string) {
  const rows = await database
    .select({
      repositoryId: designSystemDefaults.repositoryId,
      state: designSystemDefaults.state,
      designSystemId: designSystemDefaults.designSystemId,
      version: designSystemVersions.number,
    })
    .from(designSystemDefaults)
    .leftJoin(designSystemVersions, eq(designSystemVersions.id, designSystemDefaults.versionId))
    .where(eq(designSystemDefaults.teamId, teamId))
  const team = rows.find((row) => row.repositoryId === null)
  return {
    teamDefault: team?.designSystemId ?? null,
    repositories: rows
      .filter((row) => row.repositoryId !== null)
      .map((row) => ({ repositoryId: row.repositoryId!, state: row.state, designSystemId: row.designSystemId, version: row.version })),
  }
}

/** The fixture's precedence for a team (+ a repository): repository
 *  override → team default (newest published) → none. */
export async function resolveTeamDesignSystem(database: Db | Tx, teamId: string, repositoryId: string | null) {
  const [systems, defaults] = await Promise.all([publishedMap(database, teamId), listDefaults(database, teamId)])
  const override = repositoryId ? defaults.repositories.find((row) => row.repositoryId === repositoryId) : undefined
  const repository: RepositoryOverride | null = !override
    ? null
    : override.state === `pinned`
      ? override.designSystemId && override.version
        ? { state: `pinned`, designSystemId: override.designSystemId, version: override.version }
        : { state: `pinned`, designSystemId: ``, version: 0 }
      : override.state === `none`
        ? { state: `none` }
        : { state: `inherit` }
  return resolveDesignSystem({ repository, teamDefault: defaults.teamDefault, systems })
}

export interface SessionDesignSystem {
  id: string
  name: string
  version: number
  source: `repository` | `team`
  document: DesignSystemDocument
}

async function pinnedVersion(database: Db | Tx, versionId: string) {
  const [row] = await database
    .select({ version: designSystemVersions, name: designSystems.name })
    .from(designSystemVersions)
    .innerJoin(designSystems, eq(designSystems.id, designSystemVersions.designSystemId))
    .where(eq(designSystemVersions.id, versionId))
    .limit(1)
  return row ?? null
}

/** Pickup (fixture `pickup`): the session's design system, resolved ONCE at
 *  its first brief (repository = the session's), a child taking its
 *  parent's pin, every later call reusing the pin. Null = none. The pin is
 *  bookkeeping, not an edit: `updated_at` stays (preserve_timestamps). */
export async function sessionDesignSystem(sessionId: string): Promise<SessionDesignSystem | null> {
  const [session] = await db
    .select({
      id: sessions.id,
      teamId: sessions.teamId,
      parentId: sessions.parentId,
      repositoryId: sessions.repositoryId,
      versionId: sessions.designSystemVersionId,
      pinnedAt: sessions.designSystemPinnedAt,
    })
    .from(sessions)
    .where(eq(sessions.id, sessionId))
    .limit(1)
  if (!session) return null
  let versionId = session.versionId
  if (!session.pinnedAt) {
    const [parent] = session.parentId
      ? await db
          .select({ versionId: sessions.designSystemVersionId, pinnedAt: sessions.designSystemPinnedAt })
          .from(sessions)
          .where(eq(sessions.id, session.parentId))
          .limit(1)
      : []
    if (parent?.pinnedAt) versionId = parent.versionId
    else {
      const resolved = await resolveTeamDesignSystem(db, session.teamId, session.repositoryId)
      versionId = null
      if (resolved.source !== `none`) {
        const row = await versionDocument(db, resolved.designSystemId, resolved.version)
        versionId = row?.id ?? null
      }
    }
    await db.transaction(async (tx) => {
      await tx.execute(sql`SELECT set_config('exponential.preserve_timestamps', 'on', true)`)
      await tx
        .update(sessions)
        .set({ designSystemVersionId: versionId, designSystemPinnedAt: new Date() })
        .where(and(eq(sessions.id, session.id), isNull(sessions.designSystemPinnedAt)))
    })
  }
  if (!versionId) return null
  const pinned = await pinnedVersion(db, versionId)
  if (!pinned) return null
  const source = await pinSource(session.teamId, session.repositoryId, pinned.version.designSystemId)
  return {
    id: pinned.version.designSystemId,
    name: pinned.name,
    version: pinned.version.number,
    source,
    document: pinned.version.document as unknown as DesignSystemDocument,
  }
}

/** Which default a pin came from, for the prompt's wording only. */
async function pinSource(teamId: string, repositoryId: string | null, designSystemId: string): Promise<`repository` | `team`> {
  if (!repositoryId) return `team`
  const defaults = await listDefaults(db, teamId)
  const override = defaults.repositories.find((row) => row.repositoryId === repositoryId)
  return override?.state === `pinned` && override.designSystemId === designSystemId ? `repository` : `team`
}

/** The brief's `## Design system` section (null = none). */
export async function sessionDesignSystemBlock(sessionId: string): Promise<{ block: string | null; pinned: SessionDesignSystem | null }> {
  const pinned = await sessionDesignSystem(sessionId)
  return { block: designSystemPromptBlock(pinned), pinned }
}

/** A system's document at a version (`draft` = the draft, else the newest
 *  published when there is no draft) plus its version list. */
export async function readDesignSystem(id: string, version: number | `draft` | undefined) {
  const row = await loadDesignSystem(id)
  const versions = await db
    .select({ number: designSystemVersions.number, note: designSystemVersions.note, publishedById: designSystemVersions.publishedById, createdAt: designSystemVersions.createdAt })
    .from(designSystemVersions)
    .where(eq(designSystemVersions.designSystemId, id))
    .orderBy(asc(designSystemVersions.number))
  let at: number | `draft`
  let document: unknown
  if (version === `draft` || (version === undefined && row.draft)) {
    if (!row.draft) throw new TRPCError({ code: `NOT_FOUND`, message: `This design system has no draft` })
    at = `draft`
    document = row.draft
  } else {
    const number = version ?? row.publishedVersion
    const found = number > 0 ? await versionDocument(db, id, number) : null
    if (!found) throw new TRPCError({ code: `NOT_FOUND`, message: errorText(`versionUnknown`) })
    at = number
    document = found.document
  }
  const doc = document as DesignSystemDocument
  return {
    designSystem: row,
    version: at,
    document: doc,
    theme: stampTheme(doc, row.id, row.name, at),
    versions,
  }
}

export async function listDesignSystems(teamId: string) {
  const rows = await db
    .select({
      id: designSystems.id,
      teamId: designSystems.teamId,
      name: designSystems.name,
      description: designSystems.description,
      revision: designSystems.revision,
      publishedVersion: designSystems.publishedVersion,
      hasDraft: sql<boolean>`${designSystems.draft} IS NOT NULL`,
      updatedAt: designSystems.updatedAt,
    })
    .from(designSystems)
    .where(eq(designSystems.teamId, teamId))
    .orderBy(asc(designSystems.name))
  return { designSystems: rows, ...(await listDefaults(db, teamId)) }
}

const CORE_COMPONENTS: readonly string[] = Object.keys((coreCatalog as { components: Record<string, unknown> }).components)

/** A nested surface node (show's form) as the eUI `UiNode` the describer reads. */
function uiNode(node: unknown, at = `root`): UiNode {
  const n = (node && typeof node === `object` ? node : {}) as Record<string, unknown>
  const slots = n.slots && typeof n.slots === `object` ? (n.slots as Record<string, unknown>) : undefined
  return {
    ...(n as object),
    id: typeof n.id === `string` ? n.id : at,
    component: typeof n.component === `string` ? n.component : `Box`,
    props: n.props && typeof n.props === `object` ? (n.props as Record<string, unknown>) : {},
    children: Array.isArray(n.children) ? n.children.map((child, i) => uiNode(child, `${at}_${i}`)) : [],
    ...(slots ? { slots: Object.fromEntries(Object.entries(slots).map(([key, child]) => [key, uiNode(child, `${at}_${key}`)])) } : {}),
  } as UiNode
}

/** render_draft: the surface with a design system (fixture `render`). */
export async function renderDraft(input: {
  id: string
  version?: number | `draft`
  mode?: `light` | `dark`
  surface: { root: unknown; data?: unknown }
  data?: unknown
}) {
  const read = await readDesignSystem(input.id, input.version)
  const data = input.data ?? input.surface.data ?? null
  const diagnostics: RenderDiagnostic[] = [
    ...validateTheme(read.theme, { themes: BUILTIN_THEMES }).map((issue) => ({
      severity: `error` as const,
      code: `theme`,
      path: `theme.${issue.path}`,
      message: issue.message,
    })),
    ...renderDiagnostics(input.surface.root, read.document, CORE_COMPONENTS),
  ]
  let text: string | null = null
  try {
    const described = describeSurface(uiNode(input.surface.root), data)
    text = described.outline
    for (const message of described.issues) diagnostics.push({ severity: `warning`, code: `binding`, path: `root`, message })
  } catch (e) {
    diagnostics.push({ severity: `error`, code: `render`, path: `root`, message: e instanceof Error ? e.message : String(e) })
  }
  return {
    designSystem: { id: read.designSystem.id, name: read.designSystem.name, version: read.version },
    mode: input.mode ?? `light`,
    density: read.document.density ?? `default`,
    icons: read.document.icons ?? null,
    theme: read.theme,
    surface: input.surface.root,
    data,
    text,
    diagnostics,
  }
}

// ── #EXP-2331 (phase 3, plan-card.json GENUI PAGES) ─────────────────────────

export interface GenuiPin {
  id: string
  name: string | null
  version: number
}

/** A genui page's pin when the card is posted: the requested system of the
 *  session's team at a published version (0 = its newest), else the
 *  session's own pin (null = none: the default theme). Never a draft. */
export async function resolveGenuiPin(
  session: { id: string; teamId: string },
  requested: { id: string; version?: number | null } | null
): Promise<GenuiPin | null> {
  if (!requested) {
    const pinned = await sessionDesignSystem(session.id)
    return pinned ? { id: pinned.id, name: pinned.name, version: pinned.version } : null
  }
  const [row] = await db.select().from(designSystems).where(eq(designSystems.id, requested.id)).limit(1)
  if (!row || row.teamId !== session.teamId) {
    throw new TRPCError({ code: `BAD_REQUEST`, message: `designSystem ${requested.id}: no design system of this session's team` })
  }
  const version = requested.version || row.publishedVersion
  const found = version > 0 ? await versionDocument(db, row.id, version) : null
  if (!found) {
    throw new TRPCError({
      code: `BAD_REQUEST`,
      message: `designSystem ${row.name}: ${errorText(`versionUnknown`)} (published: ${row.publishedVersion}; a genui page pins a published version, never the draft)`,
    })
  }
  return { id: row.id, name: row.name, version }
}

// ── #EXP-2329 (phase 2, fixtures/design-system-pages.json) ──────────────────

/** DELETE: the system, its versions and defaults (cascade); sessions pinned
 *  to one of its versions fall back to none, its editor chats stay plain. */
export async function deleteDesignSystem(tx: Tx, id: string) {
  const [row] = await tx.delete(designSystems).where(eq(designSystems.id, id)).returning({ id: designSystems.id })
  if (!row) throw new TRPCError({ code: `NOT_FOUND`, message: `Design system not found` })
  return row
}

/** The viewer's editor chat for a system: their newest root naming it. */
export async function findDesignSystemEditorSession(designSystemId: string, userId: string, database: Db | Tx = db): Promise<string | null> {
  const [row] = await database
    .select({ id: sessions.id })
    .from(sessions)
    .where(and(eq(sessions.designSystemId, designSystemId), eq(sessions.userId, userId), isNull(sessions.parentId)))
    .orderBy(desc(sessions.createdAt))
    .limit(1)
  return row?.id ?? null
}

/** The brief section of an editor chat (null for every other session). */
export async function designSystemEditorBlock(designSystemId: string | null): Promise<string | null> {
  if (!designSystemId) return null
  const [row] = await db
    .select({ id: designSystems.id, name: designSystems.name })
    .from(designSystems)
    .where(eq(designSystems.id, designSystemId))
    .limit(1)
  return row ? editorBrief(row) : null
}

export interface ImportInput {
  teamId: string
  kind: DesignSystemImportKind
  name?: string
  content?: string
  appId?: string
  fileName?: string
}

/** IMPORT: a NEW system whose draft holds the imported tokens and ONE
 *  source with every warning (`imports`; the parsing is the reference's). */
export async function importDesignSystem(tx: Tx, input: ImportInput, userId: string) {
  let result: ReturnType<typeof runImport> | null = null
  let ref: string
  let base: string
  try {
    if (input.kind === `screenshot`) {
      ref = input.fileName?.trim() || DESIGN_SYSTEM_PAGES_COPY.importTitles.screenshot
      base = DESIGN_SYSTEM_PAGES_COPY.untitled
    } else if (input.kind === `app`) {
      const [app] = await tx
        .select({ slug: apps.slug, name: apps.name, deletedAt: apps.deletedAt, head: sql<unknown>`coalesce(${apps.draftPackage}, ${apps.package})` })
        .from(apps)
        .where(and(eq(apps.id, input.appId ?? ``), eq(apps.teamId, input.teamId)))
        .limit(1)
      if (!app || app.deletedAt) throw new TRPCError({ code: `NOT_FOUND`, message: `App not found` })
      if (!app.head) throw new TRPCError({ code: `BAD_REQUEST`, message: DESIGN_SYSTEM_IMPORT_ERRORS.noApp })
      result = runImport(`app`, JSON.stringify(app.head), app.slug)
      ref = result.ref
      base = app.name
    } else {
      result = runImport(input.kind, input.content ?? ``, input.fileName?.trim() || null)
      ref = result.ref
      base = input.kind === `package` ? result.ref.split(`@`)[0]! : DESIGN_SYSTEM_PAGES_COPY.untitled
    }
  } catch (e) {
    if (e instanceof DesignSystemImportError) throw new TRPCError({ code: `BAD_REQUEST`, message: e.message })
    throw e
  }
  const document = importedDocument(input.kind, result, ref, new Date().toISOString())
  const name = input.name?.trim() || (await freeName(tx, input.teamId, base))
  const designSystem = await createDesignSystem(tx, { teamId: input.teamId, name, document }, userId)
  return { designSystem, warnings: document.sources[0]!.warnings.length }
}

/** #EXP-2330 (fixtures/design-systems-export.json): one version (default:
 *  the draft, else the newest published) as a target's files + losses. The
 *  stamped theme `get` returns is resolved with eUI `loadTheme`, so the
 *  export carries every token its `extends` chain supplies. */
export async function exportDesignSystemVersion(input: {
  id: string
  version?: number | `draft`
  target: ExportTarget
}): Promise<ExportResult & { designSystem: { id: string; name: string; version: number | `draft` } }> {
  const read = await readDesignSystem(input.id, input.version)
  let resolved
  try {
    resolved = loadTheme(read.theme, { themes: BUILTIN_THEMES })
  } catch (e) {
    throw new TRPCError({ code: `BAD_REQUEST`, message: `${errorText(`invalidDocument`)}: ${e instanceof Error ? e.message : String(e)}` })
  }
  const system = { id: read.designSystem.id, name: read.designSystem.name, version: read.version }
  const result = exportDesignSystem(
    {
      system,
      document: read.document,
      theme: {
        id: resolved.id,
        extends: read.document.theme?.extends,
        modes: resolved.modes,
        contrast: resolved.contrast,
        tokens: resolved.tokens as unknown as Record<string, unknown>,
        fonts: resolved.fonts,
      },
    },
    input.target
  )
  return { designSystem: system, ...result }
}
