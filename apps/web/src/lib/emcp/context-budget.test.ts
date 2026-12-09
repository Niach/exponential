import { expect, it, vi } from "vitest"
import { existsSync, readFileSync } from "node:fs"
import { dirname, join } from "node:path"

// EXP-353/EXP-637: what the MCP tool surface costs an agent's context window.
//
// EXP-1051 moved the `tools/list` serializer itself to `lib/emcp/context-budget.ts`
// — the SAME numbers now ride `codingSessions.contextBudget` into a run's
// context bar, so the measurement and the budget cannot drift apart.
//
// History: until EXP-637 every client loaded EVERY tool definition verbatim,
// so the whole surface shared one ~24.6k ceiling and each new tool was paid
// for by trimming another. That is over. Claude Code defers MCP tools behind
// tool search by default (only names + the server `instructions` load at
// session start, `_meta["anthropic/alwaysLoad"]` opts a tool back in), Codex
// does the same on gpt-5.4+.
//
// So the budget that matters is the ALWAYS-LOADED set, which is what a coding
// run needs on its first turn, plus the instructions. The whole surface still
// gets a loose ceiling so nobody ships a novella, and per-tool stays tight:
// uuid params use the compact `uuidString` (never z.uuid()'s 155-char
// pattern), icon params never inline the 60-name enum, descriptions stay
// terse. Same story for CLAUDE.md — Claude Code warns above 40k chars.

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

import {
  MCP_WIRE_TOOLS,
  mcpContextBudget,
  serializeToolDefs,
} from "@/lib/emcp/context-budget"
import {
  ALWAYS_LOAD_TOOLS,
  GATED_ALWAYS_LOAD_TOOLS,
} from "@/lib/emcp/always-load"
import { NOUN_TOOLS, registerNounTools } from "@/lib/emcp/nouns"
import { ALL_MCP_TOOL_GATES, deviceHistoryOn } from "@/lib/emcp/gates"
import { FULL_ACCESS } from "@/lib/emcp/scope"
import type { McpUser } from "@/lib/emcp/server"
import historyFixture from "@exp/domain-contract/fixtures/sessions-history.json" with { type: "json" }
import {
  MCP_SERVER_INSTRUCTIONS,
  mcpServerInstructions,
} from "@/lib/emcp/instructions"

it(`keeps the always-loaded MCP tool set exactly ALWAYS_LOAD_TOOLS`, () => {
  const defs = serializeToolDefs()
  // NEW-4: the surface is the 23 nouns and verbs (EXP-1657, + skills EXP-1663,
  // + #FEED-295 transfers),
  // the same for every caller; #VAPP-293: a noun with reads and writes
  // registers its writes as the `_write` twin (only session_self has no reads).
  const twins = NOUN_TOOLS.filter((spec) => !spec.verb && spec.name !== `session_self`).map(
    (spec) => `exponential_${spec.name}_write`
  )
  expect(defs.map((def) => def.name).sort()).toEqual(
    [...NOUN_TOOLS.map((spec) => `exponential_${spec.name}`), ...twins].sort()
  )
  expect(defs).toHaveLength(MCP_WIRE_TOOLS)
  // Every listed tool actually registers, and nothing else carries the flag —
  // adding `_meta` to a tool is adding it to EVERY session's context, so it
  // has to be a deliberate edit of always-load.ts.
  const flagged = defs
    .filter(
      (def) =>
        (def._meta as Record<string, unknown> | undefined)?.[
          `anthropic/alwaysLoad`
        ] === true
    )
    .map((def) => def.name)
  expect([...flagged].sort()).toEqual(
    [...ALWAYS_LOAD_TOOLS, ...GATED_ALWAYS_LOAD_TOOLS].sort()
  )
  // S-3: show (cards, ask, plan) is, since every turn may end with one;
  // #EXP-2579: so is session_self (quiet ends most turns). #EXP-2631: and
  // sessions' reads (get, end), while comments are searched for.
  expect(flagged).toContain(`exponential_session_self`)
  expect(flagged).toContain(`exponential_sessions`)
  expect(flagged).not.toContain(`exponential_sessions_write`)
  expect(flagged).not.toContain(`exponential_comments`)
  expect(flagged).not.toContain(`exponential_comments_write`)
  expect(flagged).toContain(`exponential_show`)
  expect(flagged).toHaveLength(8)
})

// NEW-4 (plan 3.11): NO conditional registration — the 23 (43 tools since
// #VAPP-293's read/write split and #FEED-295's transfers, MCP_WIRE_TOOLS) register for every caller; an op the caller
// cannot use errors when called.
it(`registers the same MCP_WIRE_TOOLS tools for every caller`, () => {
  const headerless = serializeToolDefs({
    inSession: false,
    unattended: false,
    agent: false,
  }).map((def) => def.name)
  const inSession = serializeToolDefs({
    inSession: true,
    unattended: false,
    agent: false,
  }).map((def) => def.name)
  expect([...headerless].sort()).toEqual([...inSession].sort())
  expect(headerless).toHaveLength(MCP_WIRE_TOOLS)
  // EXP-1291 / NEW-4: the retired surface is gone.
  for (const name of [
    `exponential_sessions_start`,
    `exponential_sessions_message`,
    `exponential_sessions_stop`,
    `exponential_sessions_end`,
    `exponential_issues_get`,
    `exponential_report_bug`,
    `exponential_plan_propose`,
    `exponential_sessions_ask`,
    `exponential_surface_show`,
    `exponential_team_config`,
  ]) {
    expect(inSession, name).not.toContain(name)
  }
})

it(`keeps the serialized MCP tool context within budget`, () => {
  const defs = serializeToolDefs()
  // The gated one counts too: every session carries it from turn one.
  const alwaysLoadedNames: readonly string[] = [
    ...ALWAYS_LOAD_TOOLS,
    ...GATED_ALWAYS_LOAD_TOOLS,
  ]
  const alwaysLoaded = defs.filter((def) =>
    alwaysLoadedNames.includes(def.name as string)
  )
  // What EVERY session pays, on every turn. Keep it lean — a tool added here
  // is a tool every agent carries whether it needs it or not. #VAPP-293: 11k
  // since the read/write split made the three always-loaded nouns six tools.
  expect(JSON.stringify(alwaysLoaded).length).toBeLessThan(11_000)
  // EXP-1051: the shipped helper measures the same set, in UTF-8 BYTES (never
  // fewer than the JS string length, and within the same ceiling) — the
  // number `codingSessions.contextBudget` hands the launcher for the `tools`
  // segment of the context bar.
  const budget = mcpContextBudget()
  expect(budget.mcpAlwaysLoadBytes).toBeGreaterThanOrEqual(
    JSON.stringify(alwaysLoaded).length
  )
  expect(budget.mcpAlwaysLoadBytes).toBeLessThan(11_000)
  expect(budget.mcpInstructionsBytes).toBeGreaterThanOrEqual(
    MCP_SERVER_INSTRUCTIONS.length
  )
  expect(budget.mcpInstructionsBytes).toBeLessThan(2_000)
  // Memoized per process: the same object back, never a re-registration.
  expect(mcpContextBudget()).toBe(budget)
  // The deferred remainder is fetched on demand, so the whole surface only
  // needs a sanity ceiling (it was 24.6k when everything loaded eagerly).
  expect(JSON.stringify(defs).length).toBeLessThan(60_000)
  for (const def of defs) {
    // No single tool may reintroduce a fat inline enum or a novella — a
    // searched-for definition still lands verbatim in the window. S-3: the
    // ONE exception is exponential_show: its schema is real (surface, ask,
    // plan, pictures) and its description teaches the node syntax, an
    // example and the component names, so agents never guess a surface.
    // EXP-1445: + the no-Card-root / no-text-only rule and a Stack example.
    // #VAPP-293: show's and sessions_send's sealed fields carry real types now (Claude's
    // directory refuses an untyped parameter): show 3.85k, sessions_send 2k.
    const cap = def.name === `exponential_show` ? 3_850 : def.name === `exponential_sessions_send` ? 2_000 : 1_800
    expect(JSON.stringify(def).length, `${def.name}`).toBeLessThan(cap)
  }
})

// EXP-637: the server instructions are the ONLY guidance a deferred-tool
// client sees up front. Codex reads the first 512 chars, Claude Code
// truncates the whole string at 2KB — so the first paragraph has to stand on
// its own and name the way in.
it(`keeps the MCP server instructions self-contained and in budget`, () => {
  expect(MCP_SERVER_INSTRUCTIONS.length).toBeLessThan(2_000)
  const opening = MCP_SERVER_INSTRUCTIONS.slice(0, 512)
  expect(opening).toContain(`exponential_pr_write {op: "open"}`)
  expect(opening).toContain(`Search for exponential_*`)
  // EXP-660: the deferred families an agent would never guess at by name.
  expect(opening).toContain(`sessions`)
  expect(opening).toContain(`devices`)
  expect(opening).not.toContain(`helpdesk`)
  // The first paragraph must fit that window whole — a sentence cut in half
  // at 512 is worse than no sentence.
  expect(MCP_SERVER_INSTRUCTIONS.split(`\n\n`)[0].length).toBeLessThanOrEqual(
    512
  )
  // EXP-1222: the person-started variant has the close-out tool but is told
  // to call it only when asked — never the unattended LAST rule.
  const person = mcpServerInstructions({
    inSession: true,
    unattended: false,
    agent: false,
    reportBug: true,
  })
  expect(person).toContain(
    `exponential_sessions {op: "end"} ends this session; call it only when the person asks you to end the session.`
  )
  expect(person).not.toContain(`Unattended`)
  // #EXP-2631: a launched session's variant leaves showing, results,
  // @email and report_bug to the runbook; an outside client keeps them.
  expect(MCP_SERVER_INSTRUCTIONS).not.toContain(`plan mode`)
  expect(MCP_SERVER_INSTRUCTIONS).toContain(`exponential_sessions {op: "end", summary} LAST`)
  expect(MCP_SERVER_INSTRUCTIONS).not.toContain(`only when the person asks`)
  expect(MCP_SERVER_INSTRUCTIONS).not.toContain(`Show your work as results`)
  // A team agent never ends.
  const agent = mcpServerInstructions({
    inSession: true,
    unattended: false,
    agent: true,
    reportBug: true,
  })
  expect(agent).toContain(`You are a team agent`)
  expect(agent).not.toContain(`op: "end"`)
  // FEED-21: the report-bug trigger follows the tool's EXP-496 cloud gate
  // (outside a session; a session's runbook names it).
  const selfHosted = mcpServerInstructions({
    inSession: false,
    unattended: false,
    agent: false,
    reportBug: false,
  })
  expect(selfHosted).not.toContain(`report_bug`)
  const noSession = mcpServerInstructions({
    inSession: false,
    unattended: false,
    agent: false,
    reportBug: true,
  })
  expect(noSession).toContain(`report_bug`)
  expect(noSession).not.toContain(`Show your work as results`)
  expect(noSession).not.toContain(`op: "end"`)
  // EXP-1291: people are pinged by @email, never a notify tool.
  expect(noSession).toContain(`@email`)
  expect(MCP_SERVER_INSTRUCTIONS).not.toContain(`notifications_send`)
  for (const variant of [person, agent, selfHosted, noSession]) {
    expect(variant.length).toBeLessThan(2_000)
    expect(variant.split(`\n\n`)[0].length).toBeLessThanOrEqual(512)
  }
})

/** The repo root, walked up from the vitest cwd (apps/web). */
function repoRoot(): string {
  let dir = process.cwd()
  while (!existsSync(join(dir, `CLAUDE.md`)) && dirname(dir) !== dir) {
    dir = dirname(dir)
  }
  return dir
}

it(`keeps CLAUDE.md to repo facts under 12k chars (NEW-4)`, () => {
  const claudeMd = readFileSync(join(repoRoot(), `CLAUDE.md`), `utf8`)
  expect(claudeMd.length).toBeLessThan(12_000)
})

// EXP-763: the run playbook the desktop + CLI launcher appends to EVERY
// coding session's system prompt (claude `--append-system-prompt`, codex
// `developer_instructions`). It lives with the launcher
// (`crates/coding/src/runbook.md`, EXP-1291) because that is what ships it, but it names
// server tools by their exact names — so the server's test is what catches a
// renamed or removed tool, and the byte cap mirrors the crate's own.
it(`keeps the run playbook in budget and naming only registered tools`, () => {
  const playbook = readFileSync(
    join(repoRoot(), `apps/desktop/crates/coding/src/runbook.md`),
    `utf8`
  )
  expect(playbook.length).toBeLessThan(6 * 1024)
  const registered = new Set(serializeToolDefs().map((def) => def.name))
  const mentioned = new Set(
    [...playbook.matchAll(/exponential_[a-z_]+/g)].map((m) => m[0])
  )
  for (const name of mentioned) {
    expect(registered.has(name), `playbook names unregistered ${name}`).toBe(true)
  }
  // The point of the document: the deferred tools a run never found by itself.
  for (const name of [
    `exponential_sessions_send`,
    `exponential_sessions`,
    `exponential_session_self`,
    `exponential_issues`,
    `exponential_pr`,
    `exponential_events`,
    `exponential_show`,
  ]) {
    expect(playbook, `playbook names ${name}`).toContain(name)
  }
})

// #EXP-2341 (sessions-history.json `surface`): `history` is listed only for
// a request whose device gateway reports a history index; hidden, it is in
// neither the description nor the op enum, and the budgets hold both ways.
it.each(historyFixture.surface.cases)(`history surface: $name`, async (c) => {
  const listed = deviceHistoryOn(new Request(`https://x.test/api/mcp`, { headers: c.headers as Record<string, string> }))
  expect(listed).toBe(c.listed)
  const gates = { ...ALL_MCP_TOOL_GATES, deviceHistory: listed }
  const defs = serializeToolDefs(gates)
  const sessions = defs.find((def) => def.name === `exponential_sessions`)!
  const description = sessions.description as string
  const ops = (sessions.inputSchema as { properties: { op: { enum: string[] } } }).properties.op.enum
  expect(description.includes(historyFixture.surface.note), `note`).toBe(listed)
  expect(description.includes(`history{`), `signature`).toBe(listed)
  expect(/\bhistory\b/.test(description)).toBe(listed)
  expect(ops.includes(`history`)).toBe(listed)
  for (const def of defs) {
    const cap = def.name === `exponential_show` ? 3_850 : def.name === `exponential_sessions_send` ? 2_000 : 1_800
    expect(JSON.stringify(def).length, `${def.name}`).toBeLessThan(cap)
  }
  const always: readonly string[] = [...ALWAYS_LOAD_TOOLS, ...GATED_ALWAYS_LOAD_TOOLS]
  expect(JSON.stringify(defs.filter((def) => always.includes(def.name as string))).length).toBeLessThan(11_000)
  // A call of the hidden op is an unknown op.
  if (!listed) {
    const handlers = new Map<string, (args: Record<string, unknown>) => Promise<{ content: { text: string }[]; isError?: boolean }>>()
    const server = { registerTool: (name: string, _def: unknown, handler: never) => handlers.set(name, handler) }
    registerNounTools(server as never, { id: `u` } as unknown as McpUser, new Request(`https://x.test/api/mcp`), FULL_ACCESS, null, gates)
    const out = await handlers.get(`exponential_sessions`)!({ op: `history`, mode: `search`, query: `x` })
    expect(out.isError).toBe(true)
    expect(out.content[0]!.text).toBe(historyFixture.surface.refusal)
  }
})
