import { expect, it, vi } from "vitest"
import { z } from "zod"

// #EXP-2407: a characterization snapshot of the whole MCP tool surface, built
// from the registration itself (no DB). It pins every per-op tool
// `registerExponentialTools` registers (name, in registration order, title,
// description, annotations, _meta, input JSON schema), the wire nouns built on
// them (`registerNounTools`) and their op routing. The split of tools.ts into
// per-group modules recorded it first and kept it byte-identical.
// A deliberate surface change re-records it: `vitest run -u src/lib/emcp/tool-surface.test.ts`.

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
vi.mock(`@/lib/pr-stacks`, () => ({
  inferBaseBranch: vi.fn(async (opts: { defaultBranch: string }) => ({
    base: opts.defaultBranch,
    prNumber: null,
  })),
}))
vi.mock(`@/lib/run-pr-body`, () => ({
  runPrBody: vi.fn(),
  runHasReportBody: vi.fn(),
  syncRunPrBody: vi.fn(),
  stampRunResultsPrUrl: vi.fn(async () => false),
}))
vi.mock(`@/lib/integrations/notifications`, () => ({
  fireAndForgetPrNotify: vi.fn(),
}))
vi.mock(`@/lib/widget/agent-report`, () => ({
  createAgentBugReport: vi.fn(),
}))

// EXP-496: exponential_report_bug only registers on a cloud instance — stub
// the env so the budget measures the WORST-case tool surface, not the
// self-hosted subset.
vi.stubEnv(`CLOUD_INSTANCE`, `true`)


import { collectLegacyTools, NOUN_TOOLS, registerNounTools } from "@/lib/emcp/nouns"
import { ALL_MCP_TOOL_GATES, type McpToolGates } from "@/lib/emcp/gates"
import { FULL_ACCESS } from "@/lib/emcp/scope"
import type { McpUser } from "@/lib/emcp/server"

const user = { id: `u` } as unknown as McpUser
const request = () => new Request(`https://x.test/api/mcp`)
const jsonSchema = (schema: z.ZodType | undefined) =>
  z.toJSONSchema(schema ?? z.strictObject({}), { io: `input`, target: `draft-7`, unrepresentable: `any` })

type Def = { title?: string; description?: string; inputSchema?: z.ZodType; annotations?: unknown; _meta?: unknown }
const entry = (name: string, def: Def) => ({
  name,
  title: def.title ?? null,
  description: def.description ?? null,
  annotations: def.annotations ?? null,
  _meta: def._meta ?? null,
  inputSchema: jsonSchema(def.inputSchema),
})

function perOpTools(sessionId: string | null, gates: McpToolGates) {
  return [...collectLegacyTools(user, request(), FULL_ACCESS, sessionId, gates).values()].map((tool) =>
    entry(tool.name, tool.def)
  )
}

/** A variant as its difference from the full surface: names gone, added, changed. */
function delta(base: ReturnType<typeof perOpTools>, other: ReturnType<typeof perOpTools>) {
  const byName = new Map(base.map((tool) => [tool.name, JSON.stringify(tool)]))
  const names = new Set(other.map((tool) => tool.name))
  return {
    order: other.map((tool) => tool.name),
    missing: base.filter((tool) => !names.has(tool.name)).map((tool) => tool.name),
    changed: other.filter((tool) => byName.get(tool.name) !== JSON.stringify(tool)),
  }
}

it(`pins every registered MCP tool, its schema and its op routing`, async () => {
  const full = perOpTools(null, ALL_MCP_TOOL_GATES)
  const wire: ReturnType<typeof entry>[] = []
  registerNounTools(
    { registerTool: (name: string, def: Def) => wire.push(entry(name, def)) } as never,
    user,
    request(),
    FULL_ACCESS,
    null,
    ALL_MCP_TOOL_GATES
  )
  const snapshot = {
    perOp: full,
    variants: {
      headerless: delta(full, perOpTools(null, { inSession: false, unattended: false, agent: false })),
      attendedAgentSession: delta(full, perOpTools(`00000000-0000-4000-8000-000000000001`, { inSession: true, unattended: false, agent: true })),
    },
    routing: NOUN_TOOLS.map((spec) => ({ name: spec.name, group: spec.group, verb: spec.verb ?? null, ops: spec.ops ?? null })),
    wire,
  }
  await expect(`${JSON.stringify(snapshot, null, 2)}\n`).toMatchFileSnapshot(`./__snapshots__/tool-surface.json`)
})
