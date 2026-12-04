import { describe, expect, it, vi } from "vitest"
import { z } from "zod"

// #VAPP-340: the `exponential` port kind (packages/eengine/fixtures/exponential-port.json)
// is GENERATED from the MCP operations an app may call (app-actions.json
// `functions` + `aliases`): one op per function, named as the converter names
// it (`exponential_issues_update_status` → `issues.update_status`), its params
// from the operation's input schema, its class from `readOnlyHint`. This test
// is the drift gate; `UPDATE_EXPONENTIAL_PORT=1` rewrites the fixture.

vi.mock(`@/routes/api/trpc/$`, () => ({ appRouter: { createCaller: vi.fn(() => ({})) } }))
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
vi.mock(`@/lib/storage`, () => ({ uploadObject: vi.fn(), deleteObject: vi.fn(), getObject: vi.fn() }))
vi.mock(`@/lib/storage/image-dimensions`, () => ({ getImageDimensions: vi.fn() }))
vi.mock(`@/lib/billing`, () => ({ assertWithinStorageLimit: vi.fn() }))
vi.mock(`@/lib/integrations/github-pr`, () => ({ createPullRequest: vi.fn() }))
vi.mock(`@/lib/integrations/github-app`, () => ({ resolveRepoInstallationToken: vi.fn(), resolveRepoInstallationTokenInfo: vi.fn(), githubOAuthClient: () => null }))
vi.mock(`@/lib/trpc/integrations`, () => ({ isInstallationLinkedToTeam: vi.fn() }))
vi.mock(`@/lib/integrations/activity`, () => ({ recordIssueEvent: vi.fn() }))
vi.mock(`@/lib/integrations/pr-sync`, () => ({ applyPrLifecycleStatusInTx: vi.fn() }))
vi.mock(`@/lib/integrations/notifications`, () => ({ fireAndForgetPrNotify: vi.fn() }))
vi.mock(`@/lib/widget/agent-report`, () => ({ createAgentBugReport: vi.fn() }))
vi.stubEnv(`CLOUD_INSTANCE`, `true`)

import { readFileSync, writeFileSync } from "node:fs"
import { join } from "node:path"
import { registerExponentialTools } from "@/lib/emcp/tools"
import { FULL_ACCESS } from "@/lib/emcp/scope"
import { ALL_MCP_TOOL_GATES } from "@/lib/emcp/gates"
import type { McpUser } from "@/lib/emcp/server"
import { NOUN_TOOLS } from "@/lib/emcp/nouns"
import { APP_ACTIONS, APP_ACTION_ALIASES, parseActionName } from "@exp/domain-contract/app-actions"
import { exponentialFunction, exponentialOp } from "@exp/eengine/express-host"

type ToolDef = { inputSchema?: z.ZodType; annotations?: { readOnlyHint?: boolean } }
type Schema = { type?: string | string[]; items?: Schema; properties?: Record<string, Schema>; required?: string[] }

const FIXTURE = join(__dirname, `../../../../../packages/eengine/fixtures/exponential-port.json`)

function collectDefs(): Map<string, ToolDef> {
  const defs = new Map<string, ToolDef>()
  registerExponentialTools({ registerTool: (name: string, def: ToolDef) => void defs.set(name, def) } as never, { id: `u` } as unknown as McpUser, new Request(`https://x.test/api/mcp`), FULL_ACCESS, null, ALL_MCP_TOOL_GATES)
  return defs
}

const scalar = (s: Schema | undefined): string | null => {
  const t = Array.isArray(s?.type) ? s!.type.filter((x) => x !== `null`) : s?.type ? [s.type] : []
  if (t.length !== 1) return null
  return ({ string: `Text`, integer: `Int`, number: `Dec`, boolean: `Bool` } as Record<string, string>)[t[0]!] ?? null
}

/** A JSON Schema property → its engine type (without the `?`). */
function typeOf(s: Schema): string {
  const t = scalar(s)
  if (t) return t
  if (s.type === `array`) return `List<${scalar(s.items) ?? `Any`}>`
  return `Any`
}

function opSig(def: ToolDef) {
  const schema = z.toJSONSchema(def.inputSchema ?? z.strictObject({}), { io: `input`, target: `draft-7` }) as Schema
  const required = new Set(schema.required ?? [])
  const params = Object.entries(schema.properties ?? {}).map(([name, p]) => (required.has(name) ? { name, type: typeOf(p) } : { name, type: `${typeOf(p)}?`, default: null }))
  const read = def.annotations?.readOnlyHint === true
  return { class: read ? `read` : `effect`, params, result: read ? `Any` : null }
}

/** The per-operation definition a function runs (the noun router's `ops` row, a verb's own name). */
function operationTool(name: string): string {
  const target = parseActionName(name)
  if (!target) throw new Error(`not an app action: ${name}`)
  const spec = NOUN_TOOLS.find((n) => `exponential_${n.name}` === target.tool && (target.op === null ? !n.ops : n.ops?.[target.op]))
  return target.op === null ? `exponential_${spec?.verb ?? target.tool.slice(`exponential_`.length)}` : `exponential_${spec?.ops?.[target.op] ?? ``}`
}

function generate() {
  const defs = collectDefs()
  const ops: Record<string, unknown> = {}
  for (const name of [...APP_ACTIONS, ...Object.keys(APP_ACTION_ALIASES)].sort()) {
    const def = defs.get(operationTool(name))
    if (!def) throw new Error(`no MCP operation ${operationTool(name)} for ${name}`)
    ops[exponentialOp(name)] = opSig(def)
  }
  return { exponential: { ops, scope: {} } }
}

describe(`the exponential port kind (#VAPP-340)`, () => {
  const generated = generate()
  it(`matches packages/eengine/fixtures/exponential-port.json`, () => {
    const fixture = JSON.parse(readFileSync(FIXTURE, `utf8`)) as { $comment: string; portKinds: unknown }
    if (process.env.UPDATE_EXPONENTIAL_PORT) writeFileSync(FIXTURE, `${JSON.stringify({ $comment: fixture.$comment, portKinds: generated }, null, 2)}\n`)
    else expect(fixture.portKinds).toEqual(generated)
  })
  it(`every op names its function back`, () => {
    for (const op of Object.keys(generated.exponential.ops)) expect([...APP_ACTIONS, ...Object.keys(APP_ACTION_ALIASES)]).toContain(exponentialFunction(op))
  })
  it(`sessions.send takes deviceId and text and is an effect`, () => {
    const send = generated.exponential.ops[`sessions.send`] as { class: string; params: { name: string; type: string }[] }
    expect(send.class).toBe(`effect`)
    expect(send.params).toContainEqual({ name: `deviceId`, type: `Text?`, default: null })
    expect(send.params).toContainEqual({ name: `text`, type: `Text?`, default: null })
  })
})
