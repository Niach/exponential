// #EXP-2407: the registry's module-level helpers (schemas, wire columns, show
// checks, the tRPC caller). Moved verbatim out of tools.ts's
// registerExponentialTools, which composes the groups in registration order.
import { classifyAppLink } from "@/lib/app-link"
import { viaAppOf } from "@/lib/emcp/via-app"
import { z } from "zod"
import { CATEGORY_ANCHOR, dateOnlySchema, issueEstimateSchema, MESSAGE_BODY_MAX, pictureLabelSchema, PLAN_CARD_DESCRIPTION_MAX, PLAN_CARD_LABEL_KEY_MAX, PLAN_CARD_LABEL_MAX, PLAN_CARD_OPTIONS_MAX, PLAN_CARD_PAGES_MAX, PLAN_CARD_PICTURES_MAX, PLAN_CARD_PROMPT_MAX, UUID_RE } from "@exp/db-schema/domain"
import { contract } from "@exp/domain-contract"
import { and, eq, inArray, sql } from "drizzle-orm"
import { db } from "@/db/connection"
import { boards, comments, issues, issueStatuses, labels, notifications, prompts, skills } from "@/db/schema"
import { boardIconValues, issuePriorityValues, issueStatusCategoryValues, issueStatusValues } from "@/lib/domain"
import { getIssueTeamContext, getUserTeamIds } from "@/lib/team-membership"
import { boardVisible } from "@/lib/board-visibility"
import { resolveIssueReference } from "@/lib/issue-resolver"
import { appRouter } from "@/routes/api/trpc/$"
import type { Context } from "@/lib/trpc"
import { TokenBucketLimiter } from "@/lib/widget/rate-limit"
import { A2UI_VERSION } from "@exponential_app/eui"
import coreCatalog from "@exponential_app/eui/catalog/core.catalog.json"
import type { McpUser } from "../server"
import { isBoardGranted, type McpAccess } from "../scope"


/** #VAPP-324: a converted format 6 write's reviewable rewrites (code at path), or nothing. */
export const convertWarnings = (warnings: readonly { code: string; path: string }[] | undefined) =>
  warnings?.length ? { format7Warnings: warnings.slice(0, 20).map((w) => `${w.code} at ${w.path}`) } : {}

// EXP-496: per-user bound on agent bug reports. In-process like the widget
// buckets (rate-limit.ts documents why that is fine for this deploy).
export const agentBugReportLimiter = new TokenBucketLimiter({
  capacity: 3,
  refillPerHour: 10,
})

export function buildCtx(user: McpUser, request: Request): Context {
  const now = new Date()
  return {
    db,
    request,
    viaMcp: true,
    ...(viaAppOf(request) ? { viaAppId: viaAppOf(request) } : {}),
    session: {
      user: {
        id: user.id,
        email: user.email,
        name: user.name,
        image: user.image,
        emailVerified: user.emailVerified,
        createdAt: user.createdAt,
        updatedAt: user.updatedAt,
      },
      session: {
        id: `mcp`,
        userId: user.id,
        token: `mcp`,
        expiresAt: new Date(now.getTime() + 60 * 60 * 1000),
        createdAt: now,
        updatedAt: now,
        ipAddress: null,
        userAgent: `mcp`,
      },
    },
  } as unknown as Context
}

export function caller(user: McpUser, request: Request) {
  return appRouter.createCaller(buildCtx(user, request))
}

// Resolve a UUID or human identifier ("MET-12") to an issue UUID via the
// shared resolver (lib/issue-resolver.ts — EXP-707: one resolver, both
// layers, deterministic newest-wins), intersected with the connection's
// OAuth grant. The team-level access check still runs in the caller — this
// only maps the friendly identifier the coding agent knows to the row id.
export async function resolveIssueId(
  idOrIdentifier: string,
  userId: string,
  access: McpAccess,
  opts?: { includeTrashed?: boolean }
): Promise<string> {
  if (UUID_RE.test(idOrIdentifier)) return idOrIdentifier
  let grantedBoardIds: string[] | undefined
  if (!access.full) {
    const teamIds = await getUserTeamIds(userId)
    const boardRows =
      teamIds.length > 0
        ? await db
            .select({ id: boards.id, teamId: boards.teamId })
            .from(boards)
            .where(and(inArray(boards.teamId, teamIds), boardVisible()))
        : []
    grantedBoardIds = boardRows
      .filter((r) => isBoardGranted(access, r.id, r.teamId))
      .map((r) => r.id)
  }
  return resolveIssueReference(userId, idOrIdentifier, { grantedBoardIds, ...opts })
}

// Comment id → its issue's team/board context, for grant checks on
// comment edit/delete (authorship itself is enforced in the comments router).
export async function getCommentIssueContext(commentId: string) {
  const [row] = await db
    .select({ issueId: comments.issueId })
    .from(comments)
    .where(eq(comments.id, commentId))
    .limit(1)
  if (!row) throw new Error(`Comment not found`)
  return getIssueTeamContext(row.issueId)
}

// Label id → its team (EXP-707: row mutations never require a derivable
// teamId — the MCP layer derives it for the router).
export async function getLabelContext(id: string) {
  const [row] = await db
    .select({ teamId: labels.teamId })
    .from(labels)
    .where(eq(labels.id, id))
    .limit(1)
  if (!row) throw new Error(`Label not found`)
  return row
}

// Status id → its team (same derivation rule as labels).
export async function getStatusContext(id: string) {
  const [row] = await db
    .select({ teamId: issueStatuses.teamId })
    .from(issueStatuses)
    .where(eq(issueStatuses.id, id))
    .limit(1)
  if (!row) throw new Error(`Status not found`)
  return row
}

/** #FEED-303: the team event every `repositories.configure_ci` call that
 *  changed the settings leaves behind. */
export const REPOSITORY_CI_CONFIGURED_EVENT = `repository.ci_configured`

// Prompt id → its team, for grant checks.
export async function getPromptContext(id: string) {
  const [row] = await db
    .select({ teamId: prompts.teamId })
    .from(prompts)
    .where(eq(prompts.id, id))
    .limit(1)
  if (!row) throw new Error(`Prompt not found`)
  return row
}

// Skill id → its team, for grant checks (#EXP-1663).
export async function getSkillContext(id: string) {
  const [row] = await db.select({ teamId: skills.teamId }).from(skills).where(eq(skills.id, id)).limit(1)
  if (!row) throw new Error(`Skill not found`)
  return row
}

// EXP-1291: the caller's own session (the X-Exp-Session-Id row) as the tools
// need it: its root session, whether that root is a team agent, and whether
// nobody is watching (a child, or a root another session spawned).
export interface CallerSession {
  id: string
  teamId: string
  rootId: string
  /** The member the session runs for (its starter). */
  userId: string
  /** NEW-2: the root is an agent's conversation (never ends). */
  rootAgentId: string | null
  unattended: boolean
  /** #FEED-295: the machine it runs on (a transfer's default side). */
  deviceId: string | null
}

/** What a session-scoped tool answers a caller with no session of its own. */
/** What `session_self {op: "quiet"}` answers: the turn is over. */
export const QUIET_RESULT = `Turn ended quietly. Do not call more tools or write text.`

export function noSessionMessage(tool: string, param?: string): string {
  return `No session: ${tool} ${param ? `needs ${param} outside` : `only works inside`} a session started by the Exponential launcher (missing X-Exp-Session-Id).`
}

export function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === `object` && value !== null && !Array.isArray(value)
}

export const codingAgentValues = contract.codingAgent.values as [string, ...string[]]

// EXP-704: a text-ish attachment at or under this size ALSO comes back inline
// in attachments_get's JSON payload (anything bigger — or any other type —
// rides only the signed downloadUrl, which has no size cap).
export const MAX_INLINE_TEXT_BYTES = 32 * 1024

// EXP-705: every tool takes a STRICT object — an unknown key is an immediate
// "unrecognized key" error the agent can self-correct on, never a silent drop.
// Tool defs are deferred behind tool search, so agents guess param names from
// adjacent evidence; the server is the only party that always knows the shape.
// Serializes as additionalProperties:false (gated by api-conventions.test.ts).
export const strictInput = <S extends z.ZodRawShape>(shape: S) => z.strictObject(shape)

// EXP-1280: the plan / question card's input parts (caps = contract
// `planCard`; the behaviour = fixtures/plan-card.json).
// #EXP-2579: show is always loaded, so its caps and the label pattern check
// at runtime (refine: invisible to the JSON schema, the same refusals) rather
// than as minLength/maxLength/pattern every session pays for.
/** A string of `min`..`max` characters (trimmed), checked at runtime only. */
export const cappedString = (max: number, min = 0) =>
  z
    .string()
    .trim()
    .refine((v) => v.length >= min && v.length <= max, min > 0 ? `${min} to ${max} characters` : `at most ${max} characters`)
/** At most `max` items, checked at runtime only. */
export const cappedArray = <T extends z.ZodType>(item: T, max: number) =>
  z.array(item).refine((v) => v.length <= max, `at most ${max} items`)
/** A picture label (pictureLabelSchema's rule and message), checked at runtime only. */
export const pictureLabelInput = z.string().superRefine((value, ctx) => {
  const parsed = pictureLabelSchema.safeParse(value)
  if (!parsed.success) ctx.addIssue({ code: `custom`, message: parsed.error.issues[0]?.message ?? `invalid picture label` })
})
export const cardPicturesInput = cappedArray(
  z.strictObject({
    label: pictureLabelInput,
    caption: cappedString(PLAN_CARD_DESCRIPTION_MAX).optional(),
  }),
  PLAN_CARD_PICTURES_MAX
).optional()
export const cardOptionInput = z.strictObject({
  label: cappedString(PLAN_CARD_LABEL_MAX, 1),
  description: cappedString(PLAN_CARD_DESCRIPTION_MAX).optional(),
  picture: pictureLabelInput.optional(),
})
export const cardSurfaceInput = z
  .strictObject({
    version: z.literal(A2UI_VERSION, { error: `version is required: write "version": "${A2UI_VERSION}"` }),
    root: z.record(z.string(), z.unknown()),
    data: z.record(z.string(), z.unknown()).optional(),
  })
  .optional()
export const planQuestionInput = z.strictObject({
  id: z.string().trim().min(1).max(PLAN_CARD_LABEL_KEY_MAX),
  prompt: z.string().trim().min(1).max(PLAN_CARD_PROMPT_MAX),
  multi: z.boolean().optional(),
  custom: z.boolean().optional(),
  options: z.array(cardOptionInput).max(PLAN_CARD_OPTIONS_MAX),
})
export const pictureLabelsInput = z.array(pictureLabelSchema).max(PLAN_CARD_PICTURES_MAX).optional()
export const planPageInput = z.strictObject({
  title: z.string().trim().max(PLAN_CARD_PROMPT_MAX).optional(),
  text: z.string().trim().max(MESSAGE_BODY_MAX).optional(),
  pictures: pictureLabelsInput,
  // #EXP-2374: the page's own genUI view (plan-card.json `pages`).
  surface: cardSurfaceInput,
  question: planQuestionInput.optional(),
})
// The strict half of show's loosely typed plan.pages.
export const showPlanInput = z.object({
  pages: z.array(planPageInput).max(PLAN_CARD_PAGES_MAX),
})
/** #EXP-2296: the old `plan: {text, questions}` input is gone; a client on a
 *  cached tool list gets this instead of a bare schema error. */
export const PLAN_TEXT_INPUT_GONE = `plan takes title + pages now: plan: {title?, pages: [{title?, text?, pictures?, surface?, question?}]}. Put the markdown in pages[].text (one point per page) and each question in a page's question; plan.text and plan.questions are no longer accepted.`
export function strictPlan(plan: Record<string, unknown>) {
  if (`text` in plan || `questions` in plan) throw new Error(PLAN_TEXT_INPUT_GONE)
  const extra = Object.keys(plan).filter((key) => key !== `title` && key !== `pages`)
  if (extra.length > 0) throw new Error(`plan: unknown field ${extra.join(`, `)}; plan takes title + pages`)
  const parsed = showPlanInput.safeParse({ pages: plan.pages })
  if (!parsed.success) throw new Error(`plan: ${z.prettifyError(parsed.error)}`)
  return parsed.data
}

// S-3: the show tool's description (always-loaded bytes; its own per-tool
// cap in context-budget.test.ts): the nested node syntax, one example, the
// reply rule and the component names; props come from the apps catalog.
// #EXP-2631 (#EXP-1674): and the ~/ in-app links, out of the instructions.
export const SHOW_TOOL_DESCRIPTION = `ONE chat card a turn; replace: true edits it (a messageId: that card); withdraw: messageId (+reason) closes your open ask/plan. surface = {version:"1.0", root, data}; nodes {id (a_b), component, props?, children?, slots?, on?}; bind {"@path":"/x"}. The chat draws the card: never a Card root, a Stack/List; text only = a plain message. E.g. {version:"1.0",root:{id:"s",component:"Stack",children:[{id:"r",component:"Row",props:{title:"Tests"}},{id:"b",component:"Button",props:{label:"Ship"},on:{press:{event:{name:"reply",context:{text:"Ship"}}}}}]}}: a reply event = the answer. Components (e.g.): Stack List Row Section Text Markdown Image Icon Badge Alert Chip Progress Table Chart Button Input Select; all + props: exponential_apps {op:"catalog", only:[…]}. ask = one question (options; multi; custom free text, default on; text, pictures above it). plan = title + pages [{title, text (GFM), pictures, surface, question {id, prompt, options, multi}}], one point per page. pictures = labels (screenshots, platform first: 'web-chats'; options, pages; ![a](upload:label) in a text or Markdown, upload:label as an Image src); run each curl. Pictures make a result (+description) and PR pictures; result: false = chat only. After ask/plan end your turn. In-app links (text, cards), never full URLs: ~/issues/EXP-12, ~/sessions/<id>, ~/repos/<slug>[/pulls/<n>], ~/ci/<run>, ~/boards/<slug>, ~/apps/<slug>/<screen>.`

// EXP-1445: the chat already draws every surface in a card, so a Card root
// is a card in a card; a surface of text alone adds nothing over a plain
// message. Both are refused at the source (one check for every client, no
// renderer drift). The sets come from the core catalog's groups: `text`
// leaves and `layout`/`list` containers that only arrange them.
export const SHOW_TEXT_COMPONENTS = new Set(
  Object.entries(coreCatalog.components)
    .filter(([, def]) => def.group === `text`)
    .map(([name]) => name)
)
export const SHOW_CONTAINER_COMPONENTS = new Set([
  ...Object.entries(coreCatalog.components)
    .filter(([, def]) => def.group === `layout`)
    .map(([name]) => name),
  `Section`,
  `Group`,
])
export const SHOW_CARD_ROOT_ERROR = `surface root must not be a Card: the chat already draws each surface in a card. Use a Stack/List root with real components (Row, Badge, StatTile, Table, Button…).`
export const SHOW_TEXT_ONLY_ERROR = `this surface is text only. Send it as a plain message instead.`

export type ShowNode = { component?: unknown; children?: unknown; slots?: unknown; template?: unknown }

/** True when the subtree holds nothing but text and the containers that
 *  arrange it (a data template repeats a component: not text only). */
export function textOnlyNode(node: unknown): boolean {
  if (!node || typeof node !== `object`) return true
  const { component, children, slots, template } = node as ShowNode
  if (template !== undefined || typeof component !== `string`) return false
  if (SHOW_TEXT_COMPONENTS.has(component)) return true
  if (!SHOW_CONTAINER_COMPONENTS.has(component)) return false
  const kids = [...(Array.isArray(children) ? children : []), ...(slots && typeof slots === `object` ? Object.values(slots) : [])]
  return kids.every(textOnlyNode)
}

/** EXP-1445: an agent's `exponential_show` surface, refused when its root is
 *  a Card or (as the whole card) it is text only; null = fine. */
export function showSurfaceProblem(surface: { root: Record<string, unknown> }, alone: boolean): string | null {
  if (surface.root.component === `Card`) return SHOW_CARD_ROOT_ERROR
  if (alone && textOnlyNode(surface.root)) return SHOW_TEXT_ONLY_ERROR
  return null
}

/** The literal `href`s of a nested surface: props or the flat form, children,
 *  slots, a List's template. A bound or `{interpolated}` one is unknown here. */
export function surfaceHrefs(node: unknown, found: string[] = []): string[] {
  if (!node || typeof node !== `object`) return found
  const n = node as Record<string, unknown>
  const props = n.props && typeof n.props === `object` ? (n.props as Record<string, unknown>) : {}
  for (const href of [n.href, props.href]) {
    if (typeof href === `string` && !href.includes(`{`)) found.push(href)
  }
  for (const child of [...(Array.isArray(n.children) ? n.children : []), ...(n.slots && typeof n.slots === `object` ? Object.values(n.slots) : []), n.template]) {
    surfaceHrefs(child, found)
  }
  return found
}

/** #EXP-1674: a surface whose `href` opens nothing is refused (plan-card.json),
 *  so the agent finds out now, not the person tapping it. Null = fine. */
export function showSurfaceLinkProblem(surface: { root: Record<string, unknown> }, origin: string, team: string | null): string | null {
  const dead = surfaceHrefs(surface.root).find((href) => classifyAppLink(href, origin, team).kind === `ignore`)
  if (dead === undefined) return null
  return `The surface links to \`${dead}\`, which opens nothing. Use an https URL, an in-app path (/t/<team>/...) or the team shorthand (~/issues/EXP-12, ~/repos/<slug>/pulls/<n>, ~/ci/<runId>, ~/settings/members).`
}

/** #FEED-344: `replace` / `withdraw` name a card by its message id. */
export function showMessageId(value: string, field: string): string {
  if (!z.string().uuid().safeParse(value).success) throw new Error(`${field} takes a card's messageId (a UUID)`)
  return value
}

/** #VAPP-292: what `exponential_show` refuses outside a session (it draws a
 *  surface inline; a question, plan or pictures need a session's chat). */
export const SHOW_INLINE_ONLY_ERROR = `Outside an Exponential session exponential_show draws a surface inline (no ask, plan or pictures): ask with Buttons whose press is a reply event, e.g. on:{press:{event:{name:"reply",context:{text:"Yes"}}}}.`

// FEED-25: every read declares MCP's `readOnlyHint`. Without it claude's
// plan mode (and any "ask before side effects" posture) raises a permission
// card for a plain `*_get`/`*_list` — the batch run behind FEED-25 sat on one
// such card for two hours. Gated by api-conventions.test.ts: reads carry it,
// nothing else does.
export const READ_ONLY = { readOnlyHint: true } as const

// EXP-847: what "closed" means for `exponential_issues_list`'s default —
// the three terminal status CATEGORIES and the anchors they dual-write
// (CATEGORY_ANCHOR), so the filter works on custom statuses too.
export const CLOSED_STATUS_CATEGORIES = [
  `completed`,
  `cancelled`,
  `duplicate`,
] as const satisfies ReadonlyArray<(typeof issueStatusCategoryValues)[number]>
export const CLOSED_STATUS_ANCHORS = CLOSED_STATUS_CATEGORIES.map(
  (category) => CATEGORY_ANCHOR[category]
)

// EXP-707: the ONE pagination model — every *_list tool declares limit/offset
// (default 50, cap 200; gated by api-conventions.test.ts). Small-table tools
// slice after their existing filters rather than in SQL.
export const pageInput = {
  limit: z.number().int().min(1).max(200).default(50),
  offset: z.number().int().min(0).default(0),
}
// Defaults repeated here because the zod defaults live in the schema layer —
// a caller invoking a handler directly (the test harness) bypasses them.
export const page = <T>(rows: T[], limit?: number, offset?: number) =>
  rows.slice(offset ?? 0, (offset ?? 0) + (limit ?? 50))

// EXP-707: MCP reads ship the same pinned columns as the Electric shapes —
// never a bare select() that would leak the REV2-5/EXP-500 scoping mirrors
// (or any future server-only column) to agents unreviewed. Issues use the
// shared lib/issue-columns.ts mirror; these are the camelCase mirrors of the
// other shapes' allowlists (routes/api/shapes/*).
export const boardWireColumns = {
  id: boards.id,
  teamId: boards.teamId,
  name: boards.name,
  slug: boards.slug,
  prefix: boards.prefix,
  color: boards.color,
  icon: boards.icon,
  repositoryId: boards.repositoryId,
  sortOrder: boards.sortOrder,
  createdAt: boards.createdAt,
  updatedAt: boards.updatedAt,
}
export const commentWireColumns = {
  id: comments.id,
  issueId: comments.issueId,
  teamId: comments.teamId,
  boardId: comments.boardId,
  authorId: comments.authorId,
  // #EXP-1383: the agent whose session wrote it.
  authorAgentId: comments.authorAgentId,
  parentId: comments.parentId,
  source: comments.source,
  body: comments.body,
  editedAt: comments.editedAt,
  createdAt: comments.createdAt,
  updatedAt: comments.updatedAt,
}
export const notificationWireColumns = {
  id: notifications.id,
  userId: notifications.userId,
  issueId: notifications.issueId,
  teamId: notifications.teamId,
  type: notifications.type,
  title: notifications.title,
  body: notifications.body,
  readAt: notifications.readAt,
  pushedAt: notifications.pushedAt,
  createdAt: notifications.createdAt,
  updatedAt: notifications.updatedAt,
}

export const issueStatusEnumSchema = z.enum(issueStatusValues)
export const issuePriorityEnumSchema = z.enum(issuePriorityValues)
// EXP-353: keep the serialized tool context small — every schema below is part
// of the MCP client's system prompt. z.uuid()'s 155-char pattern and the
// 60-name icon enum each repeated across tools were ~10k chars of context, so
// both validate via refine (runtime-only, invisible to the JSON schema).
export const uuidString = z.string().refine((v) => UUID_RE.test(v), `Expected a UUID`)
// #EXP-2592 (emcp ids.json): a verb's id argument the SDK validates before
// the server resolves it (nouns.ts): a UUID or a friendly id (short id,
// owner/name, prefix); the resolved value is a UUID by the handler.
export const idRef = z.string().refine((v) => UUID_RE.test(v) || /^[A-Za-z0-9_./-]{1,200}$/.test(v), `Expected a UUID or a unique 8-character id`)
export const boardIconEnumSchema = z
  .string()
  .refine(
    (v) => (boardIconValues as ReadonlyArray<string>).includes(v),
    `Unknown icon. Valid names: ${boardIconValues.join(`, `)}`
  )
  .transform((v) => v as (typeof boardIconValues)[number])
export const DATE_ONLY_RE = /^\d{4}-\d{2}-\d{2}$/
export const dateOnly = dateOnlySchema
export const issueEstimate = issueEstimateSchema
// Same contract, no inline pattern (budget, see looseEnum below).
export const dateOnlyLoose = z
  .string()
  .refine((v) => DATE_ONLY_RE.test(v), `Expected YYYY-MM-DD`)
// EXP-684: created/updated range bounds. Anything Date.parse accepts — a bare
// YYYY-MM-DD reads as midnight UTC, so "createdAfter: 2026-08-29" is the
// whole of that day onward.
export const isoDateTime = z
  .string()
  .refine((v) => !Number.isNaN(Date.parse(v)), `Expected an ISO date or datetime`)
// Enum validated at runtime only (no inline JSON-schema enum) — the budget
// trick above, for a value list the same tool already spells out once.
export const looseEnum = <T extends string>(values: ReadonlyArray<T>) =>
  z
    .string()
    .refine(
      (v) => (values as ReadonlyArray<string>).includes(v),
      `Expected one of: ${values.join(`, `)}`
    )
    .transform((v) => v as T)
export const issueListSortFields = [`createdAt`, `updatedAt`, `priority`] as const
export const issueListSort = z
  .string()
  .refine(
    (v) =>
      (issueListSortFields as ReadonlyArray<string>).includes(
        v.replace(/^-/, ``)
      ),
    `Expected createdAt, updatedAt or priority, optionally -prefixed`
  )
  .default(`-createdAt`)
// Sort rank for priority — the pg enum is declared none-first, which is not
// an order anyone wants to sort by.
export const issuePriorityRank = sql<number>`case ${issues.priority} when 'urgent' then 4 when 'high' then 3 when 'medium' then 2 when 'low' then 1 else 0 end`

// EXP-1183: shared by exponential_issues_list and exponential_issues_show.
export const issuesListInput = strictInput({
  boardId: uuidString.optional(),
  boardIds: z.array(uuidString).optional(),
  teamId: uuidString.optional(),
  status: z.array(looseEnum(issueStatusValues)).optional(),
  statusId: z.array(uuidString).optional(),
  statusCategory: z.array(looseEnum(issueStatusCategoryValues)).optional(),
  excludeStatus: z.array(looseEnum(issueStatusValues)).optional(),
  excludeStatusId: z.array(uuidString).optional(),
  excludeStatusCategory: z
    .array(looseEnum(issueStatusCategoryValues))
    .optional(),
  includeClosed: z.boolean().default(false),
  priority: z.array(looseEnum(issuePriorityValues)).optional(),
  assigneeId: z.string().nullable().optional(),
  source: looseEnum([`user`, `widget`] as const).optional(),
  labelIds: z.array(uuidString).optional(),
  labelMatch: z.enum([`any`, `all`]).optional(),
  unlabeled: z.boolean().optional(),
  hasComments: z.boolean().optional(),
  commentedBy: z.string().optional(),
  notCommentedBy: z.string().optional(),
  createdAfter: isoDateTime.optional(),
  createdBefore: isoDateTime.optional(),
  updatedAfter: isoDateTime.optional(),
  updatedBefore: isoDateTime.optional(),
  dueAfter: dateOnlyLoose.optional(),
  dueBefore: dateOnlyLoose.optional(),
  search: z
    .string()
    .refine((v) => v.length >= 1 && v.length <= 256, `1-256 chars`)
    .optional(),
  sort: issueListSort,
  limit: z.number().int().min(1).max(1000).default(50),
  offset: z.number().int().min(0).default(0),
})

/** VAPP-196: an upsert that landed ran every package test and they all
 *  passed (a failing one refuses the upsert as `/tests/<i>`); the editor
 *  agent reads the count. */
export function testsPassed(pkg: unknown): { tests?: string } {
  const tests = pkg && typeof pkg === `object` ? (pkg as { tests?: unknown }).tests : undefined
  return Array.isArray(tests) && tests.length > 0 ? { tests: `${tests.length} passed` } : {}
}
