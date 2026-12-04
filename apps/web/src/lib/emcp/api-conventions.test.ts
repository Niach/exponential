import { describe, expect, it, vi } from "vitest"
import { z } from "zod"

// EXP-705/EXP-707: drift gates for the API conventions (lib/api-conventions.ts).
// Every rule here exists because its violation once shipped silently — a tool
// added with a bare raw shape strips unknown keys, an unbounded list tool
// dumps a whole table, a hand-copied enum drifts from the contract.

vi.mock(`@/routes/api/trpc/$`, () => ({
  appRouter: { createCaller: vi.fn(() => ({})) },
}))
vi.mock(`@/db/connection`, () => ({ db: {} }))
vi.mock(`@/lib/team-membership`, () => ({
  resolveTeamAccess: vi.fn(),
  assertTeamMember: vi.fn(),
  getIssueTeamContext: vi.fn(),
  getBoardTeamId: vi.fn(),
  getAttachmentTeamContext: vi.fn(),
  getUserTeamIds: vi.fn(),
  getPublicTeamIds: vi.fn(),
}))
vi.mock(`@/lib/storage`, () => ({
  uploadObject: vi.fn(),
  deleteObject: vi.fn(),
  getObject: vi.fn(),
}))
vi.mock(`@/lib/storage/image-dimensions`, () => ({
  getImageDimensions: vi.fn(),
}))
vi.mock(`@/lib/billing`, () => ({ assertWithinStorageLimit: vi.fn() }))
vi.mock(`@/lib/integrations/github-pr`, () => ({ createPullRequest: vi.fn() }))
vi.mock(`@/lib/integrations/github-app`, () => ({
  resolveRepoInstallationToken: vi.fn(),
  resolveRepoInstallationTokenInfo: vi.fn(),
  // SLOP-7: lib/auth/index.ts reads the App's OAuth client at import time.
  githubOAuthClient: () => null,
}))
vi.mock(`@/lib/trpc/integrations`, () => ({
  isInstallationLinkedToTeam: vi.fn(),
}))
vi.mock(`@/lib/integrations/activity`, () => ({ recordIssueEvent: vi.fn() }))
vi.mock(`@/lib/integrations/pr-sync`, () => ({
  applyPrLifecycleStatusInTx: vi.fn(),
}))
vi.mock(`@/lib/integrations/notifications`, () => ({
  fireAndForgetPrNotify: vi.fn(),
}))
vi.mock(`@/lib/widget/agent-report`, () => ({
  createAgentBugReport: vi.fn(),
}))

// Measure the worst-case surface (cloud-only report_bug included).
vi.stubEnv(`CLOUD_INSTANCE`, `true`)

import { readFileSync } from "node:fs"
import { join } from "node:path"
import { customizableStatusCategoryValues } from "@exp/db-schema/domain"
import { registerExponentialTools } from "@/lib/emcp/tools"
import { FULL_ACCESS } from "@/lib/emcp/scope"
import { ALL_MCP_TOOL_GATES } from "@/lib/emcp/gates"
import { issueWireColumns } from "@/lib/issue-columns"
import type { McpUser } from "@/lib/emcp/server"
import { NOUN_TOOLS } from "@/lib/emcp/nouns"
import { NOUN_READ_OPS } from "@exp/mcp-apps/tool-names"

type ToolDef = {
  description?: string
  inputSchema?: z.ZodType
  annotations?: { readOnlyHint?: boolean }
}

function collectDefs(): Map<string, ToolDef> {
  const defs = new Map<string, ToolDef>()
  const fakeServer = {
    registerTool: (name: string, def: ToolDef) => {
      defs.set(name, def)
    },
  }
  registerExponentialTools(
    fakeServer as never,
    { id: `u` } as unknown as McpUser,
    new Request(`https://x.test/api/mcp`),
    FULL_ACCESS,
    null,
    ALL_MCP_TOOL_GATES
  )
  return defs
}

const defs = collectDefs()

function jsonSchema(def: ToolDef): Record<string, unknown> {
  return z.toJSONSchema(def.inputSchema ?? z.strictObject({}), {
    io: `input`,
    target: `draft-7`,
  }) as Record<string, unknown>
}

describe(`strict inputs (EXP-705)`, () => {
  it(`every tool rejects unknown keys and publishes additionalProperties:false`, () => {
    expect(defs.size).toBeGreaterThan(0)
    for (const [name, def] of defs) {
      const schema = jsonSchema(def)
      expect(schema.additionalProperties, name).toBe(false)
      const parsed = def.inputSchema?.safeParse({
        __exp_bogus_key__: true,
      })
      expect(parsed?.success, name).toBe(false)
    }
  })
})

function paramSchema(tool: string, param: string): z.ZodType {
  const def = defs.get(tool)
  expect(def, tool).toBeDefined()
  const shape = (def!.inputSchema as z.ZodObject<z.ZodRawShape>)
    .shape as Record<string, z.ZodType>
  expect(shape[param], `${tool}.${param}`).toBeDefined()
  return shape[param]
}

// FEED-25: a read without `readOnlyHint` costs a permission card in claude's
// plan mode — the run behind that issue waited two hours on one for
// `attachments_get`. Reads are the `*_get`/`*_list` tools plus a PR's files,
// the MCP Apps issue list (EXP-1183) and an issue's activity log (FEED-87);
// nothing that writes may claim the hint.
const READ_ONLY_EXTRA = new Set([
  // VAPP-110: the app catalog is a read.
  `exponential_apps_catalog`,
  // #FEED-218: rendering a screen as text is a read.
  `exponential_apps_render`,
  // VAPP-215: a record's history is a read.
  `exponential_apps_records_history`,
  `exponential_issues_activity`,
  // #EXP-1797: the issue trash is a read.
  `exponential_issues_trash`,
  `exponential_pr_files`,
  `exponential_issues_show`,
  // #FEED-295: one transfer's progress is a read.
  `exponential_transfers_status`,
  // #EXP-2328: a preview of a surface with a design system writes nothing.
  `exponential_design_systems_render_draft`,
  // #EXP-2330: an export writes nothing.
  `exponential_design_systems_export`,
  // #EXP-2172: the CI list and a job's log are reads.
  `exponential_repositories_runs`,
  `exponential_repositories_run_log`,
  // #EXP-2341: session history is a read.
  `exponential_sessions_history`,
  // #EXP-2363: your cloud device's status is a read.
  `exponential_devices_cloud`,
])
function isRead(name: string): boolean {
  return /_(get|list)$/.test(name) || READ_ONLY_EXTRA.has(name)
}

describe(`read-only hints (FEED-25)`, () => {
  it(`every read carries readOnlyHint and no write does`, () => {
    const reads = [...defs.keys()].filter(isRead)
    expect(reads.length).toBeGreaterThan(20)
    for (const [name, def] of defs) {
      expect(def.annotations?.readOnlyHint === true, name).toBe(isRead(name))
    }
  })
})

// #VAPP-293: the MCP Apps views route a write to the noun's `_write` twin off
// their own table of read ops; it is exactly the server's split.
describe(`the views' read ops are the server's (#VAPP-293)`, () => {
  it(`NOUN_READ_OPS lists every noun's readOnlyHint ops`, () => {
    const split = Object.fromEntries(
      NOUN_TOOLS.filter((spec) => spec.ops && spec.name !== `session_self`).map((spec) => [
        spec.name,
        Object.entries(spec.ops!)
          .filter(([, tool]) => defs.get(`exponential_${tool}`)?.annotations?.readOnlyHint === true)
          .map(([op]) => op),
      ])
    )
    expect(NOUN_READ_OPS).toEqual(split)
  })
})

// #VAPP-293: Claude's connector directory refuses a tool with a parameter
// that declares no type (it flagged sessions_send's and show's sealed fields).
describe(`every parameter declares a type (#VAPP-293)`, () => {
  it(`no top-level property is a bare {}`, () => {
    for (const [name, def] of defs) {
      const props = (jsonSchema(def).properties ?? {}) as Record<string, Record<string, unknown>>
      for (const [key, prop] of Object.entries(props)) {
        const typed = [`type`, `anyOf`, `oneOf`, `allOf`, `enum`, `const`, `$ref`].some((k) => k in prop)
        expect(typed, `${name}.${key}`).toBe(true)
      }
    }
  })
})

describe(`one pagination model (EXP-707 theme G)`, () => {
  it(`every *_list tool declares a limit`, () => {
    const listTools = [...defs.keys()].filter((name) => name.endsWith(`_list`))
    expect(listTools.length).toBeGreaterThan(10)
    for (const name of listTools) {
      const schema = jsonSchema(defs.get(name)!)
      const properties = schema.properties as Record<string, unknown>
      expect(properties?.limit, name).toBeDefined()
    }
  })
})

describe(`identifier acceptance (EXP-707 theme A)`, () => {
  // Every issue-taking param accepts a human identifier ("ABC-12"), not just
  // a UUID — the shared resolver (lib/issue-resolver.ts) maps it.
  const issueParams: Array<[string, string]> = [
    [`exponential_issues_get`, `id`],
    [`exponential_issues_update`, `id`],
    [`exponential_issues_delete`, `id`],
    [`exponential_issues_update_status`, `id`],
    [`exponential_comments_list`, `issueId`],
    [`exponential_issues_activity`, `issueId`],
    [`exponential_comments_create`, `issueId`],
    [`exponential_issue_labels_add`, `issueId`],
    [`exponential_issue_labels_remove`, `issueId`],
    [`exponential_issue_relations_add`, `issueId`],
    [`exponential_issue_relations_add`, `relatedIssueId`],
    [`exponential_issue_relations_remove`, `issueId`],
    [`exponential_issue_relations_remove`, `relatedIssueId`],
    [`exponential_issues_subscribe`, `issueId`],
    [`exponential_issues_unsubscribe`, `issueId`],
    [`exponential_pr_merge`, `issueId`],
    [`exponential_pr_close`, `issueId`],
    [`exponential_pr_retarget`, `issueId`],
    [`exponential_pr_update`, `issueId`],
    [`exponential_pr_files`, `issueId`],
    [`exponential_pr_unlink`, `issueId`],
    [`exponential_attachments_upload`, `issueId`],
    // EXP-1291
    [`exponential_sessions_unlink`, `issueId`],
  ]
  it.each(issueParams)(`%s accepts an identifier for %s`, (tool, param) => {
    expect(paramSchema(tool, param).safeParse(`ABC-12`).success).toBe(true)
  })

  it(`issueIds arrays accept identifiers too`, () => {
    for (const tool of [
      `exponential_pr_open`,
      `exponential_sessions_send`,
      `exponential_sessions_link`,
    ]) {
      expect(
        paramSchema(tool, `issueIds`).safeParse([`ABC-12`]).success,
        tool
      ).toBe(true)
    }
  })
})

describe(`no hand-copied enums (EXP-707 theme H)`, () => {
  it(`statuses_create.category matches the derived customizable list`, () => {
    const category = paramSchema(`exponential_statuses_create`, `category`)
    for (const value of customizableStatusCategoryValues) {
      expect(category.safeParse(value).success, value).toBe(true)
    }
    expect(category.safeParse(`duplicate`).success).toBe(false)
    expect(category.safeParse(`bogus`).success).toBe(false)
  })
})

describe(`envelope + projection drift (EXP-707 themes E/I)`, () => {
  const webSrc = join(__dirname, `..`, `..`)

  it(`no tRPC router returns lowercase txid`, () => {
    // The SQL alias inside lib/trpc.ts generateTxId is the one legit use.
    const dir = join(webSrc, `lib`, `trpc`)
    const files = readFileSync(join(dir, `steer.ts`), `utf8`)
      .concat(readFileSync(join(dir, `issues.ts`), `utf8`))
      .concat(readFileSync(join(dir, `boards.ts`), `utf8`))
      .concat(readFileSync(join(dir, `prompts.ts`), `utf8`))
    expect(/\btxid\b/.test(files)).toBe(false)
  })

  it(`the MCP issue projection mirrors the issues shape allowlist`, () => {
    const source = readFileSync(
      join(webSrc, `routes`, `api`, `shapes`, `issues.ts`),
      `utf8`
    )
    const match = source.match(
      /export const ISSUE_COLUMNS = \[([\s\S]*?)\n\]/
    )
    expect(match).not.toBeNull()
    const body = match![1]
      .split(`\n`)
      .filter((line) => !line.trim().startsWith(`//`))
      .join(`\n`)
    const snakeColumns = [...body.matchAll(/`([a-z0-9_]+)`/g)].map((m) => m[1])
    const camelToSnake = (name: string) =>
      name.replace(/[A-Z]/g, (c) => `_${c.toLowerCase()}`)
    expect(Object.keys(issueWireColumns).map(camelToSnake)).toEqual(
      snakeColumns
    )
  })
})
