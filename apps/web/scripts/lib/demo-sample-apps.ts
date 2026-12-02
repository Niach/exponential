/**
 * The rich demo apps of the capture seed (VAPP-242/243 owed shots):
 * - CRM, Leave planner and Invoices (#VAPP-316: a package-shipped catalog
 *   in its own theme), the repo's samples (`samples/apps`), so
 *   RecordTable, RecordForm, Calendar and Timeline photograph real data;
 * - Ops desk, a small package declaring every server-side capability at once,
 *   so one Settings tab shows Accounts, MCP tools, Webhooks, Public links,
 *   and its run view the Connect banner (the seeded `sentry` server has no
 *   credential for the demo user). #EXP-1829: its automations are its
 *   agent's triggers (created with the app, `automationAsTrigger`).
 */
import { convertPackage6, envelopeHash } from "@exponential_app/eui/host/package7"
import { readFileSync } from "node:fs"
import { resolve } from "node:path"
import { eq } from "drizzle-orm"
import { db } from "@/db/connection"
import { agents, apps, appShareLinks, mcpCalls } from "@/db/schema"
import type { Automation } from "@exp/emcp/automations"
import { automationAsTrigger, triggerAutomationName } from "@/lib/agents/app-triggers"
import { createAppAgentInTx } from "@/lib/apps/app-agent"
import { appPackageIssues } from "@/lib/apps/package"
import { publishVersionInTx, writeVersionInTx } from "@/lib/trpc/apps"
import { importRecords } from "@/lib/apps/records-service"
import { DEMO_OPS_APP_ID, DEMO_OPS_SHARE_TOKEN } from "../screenshot-demo"

const opsPackage = {
  formatVersion: 6,
  id: `exponential.ops-desk`,
  name: `Ops desk`,
  version: `1.0.0`,
  catalogId: `https://ui.exponential.at/catalogs/exponential-app/v1`,
  functions: [`records_*`],
  sources: [`records:lead`, `upstream:sentry/list_issues`],
  upstreams: [`sentry`, `stripe`],
  records: {
    lead: {
      title: `Lead`,
      policy: { read: `member`, create: `member`, update: `author`, delete: `author` },
      schema: {
        type: `object`,
        required: [`email`],
        properties: {
          email: { type: `string`, maxLength: 120, description: `Email` },
          note: { type: `string`, maxLength: 200, description: `What do you need?` },
        },
      },
    },
  },
  queries: { recent: { from: `lead`, sort: [[`createdAt`, `desc`]], limit: 20 } },
  exposes: [
    {
      name: `recent_leads`,
      title: `Recent leads`,
      description: `The newest leads.`,
      input: { type: `object`, properties: {} },
      access: `read`,
      run: { records: { op: `list`, kind: `lead`, query: `recent` } },
    },
    {
      name: `add_lead`,
      title: `Add a lead`,
      description: `Adds one lead.`,
      input: { type: `object`, properties: { email: { type: `string` } }, required: [`email`] },
      access: `write`,
      run: { records: { op: `upsert`, kind: `lead`, data: { email: `\${input.email}` } } },
    },
  ],
  automations: [
    { name: `log_deploy`, on: { webhook: { name: `deploys` } }, run: { records: { op: `upsert`, kind: `lead`, data: { email: `deploy@acme.example`, note: `\${event.version}` } } } },
    { name: `morning_digest`, on: { schedule: { cron: `0 8 * * 1-5`, tz: `Europe/Vienna` } }, run: { records: { op: `upsert`, kind: `lead`, data: { email: `digest@acme.example`, note: `\${firedAt}` } } } },
  ],
  share: [
    { name: `signup`, mode: `submit`, kind: `lead`, fields: [`email`, `note`] },
    { name: `wall`, mode: `view`, kind: `lead`, fields: [`note`], query: `recent` },
  ],
  templates: {
    main: {
      bindings: [{ path: `/deploys`, source: `upstream:sentry/list_issues` }],
      data: { deploys: { rows: [] } },
      components: [
        { id: `root`, component: `Page`, title: `Ops desk`, children: [`table`] },
        { id: `table`, component: `RecordTable`, kind: `lead`, query: `sort=createdAt&order=desc&limit=50` },
      ],
    },
  },
}

/** The CRM sample ships companies and deals; Contacts (the `record-table` shot) needs rows. */
export const crmContacts = [
  { kind: `contact`, data: { name: `Ada Novak`, company: `Acme`, email: `ada@acme.example` } },
  { kind: `contact`, data: { name: `Ben Ortiz`, company: `Globex`, email: `ben@globex.example` } },
  { kind: `contact`, data: { name: `Chloe Lin`, company: `Initech`, email: `chloe@initech.example` } },
]

const leads = [
  { kind: `lead`, data: { email: `mira@northwind.example`, note: `Pricing for 40 seats` } },
  { kind: `lead`, data: { email: `tom@globex.example`, note: `Self-hosting questions` } },
]

/** The samples' dates sit in November 2026; move them to the current month so
 *  the Calendar and Timeline photograph a full month whenever the seed runs. */
function thisMonth(records: readonly { kind: string; data: Record<string, unknown> }[]): { kind: string; data: Record<string, unknown> }[] {
  const now = new Date()
  const months = (now.getUTCFullYear() - 2026) * 12 + now.getUTCMonth() - 10
  const shift = (value: unknown) => {
    if (typeof value !== `string` || !/^\d{4}-\d{2}-\d{2}$/.test(value)) return value
    const d = new Date(`${value}T00:00:00Z`)
    d.setUTCMonth(d.getUTCMonth() + months)
    return d.toISOString().slice(0, 10)
  }
  return records.map((r) => ({ ...r, data: Object.fromEntries(Object.entries(r.data).map(([k, v]) => [k, shift(v)])) }))
}

async function installApp(
  teamId: string,
  userId: string,
  row: { id?: string; slug: string; name: string; icon: string | null; color: string | null; description: string },
  input: Record<string, unknown>,
  records: readonly { kind: string; data: Record<string, unknown> }[],
  express?: Record<string, unknown>
): Promise<Record<string, string>> {
  // #EXP-1829: a package's automations are its agent's triggers.
  const { automations = [], ...pkg } = input as Record<string, unknown> & { automations?: Automation[] }
  const issues = appPackageIssues(pkg)
  if (issues.length > 0) throw new Error(`demo app ${row.slug} is invalid: ${JSON.stringify(issues)}`)
  const triggerIds: Record<string, string> = {}
  await db.transaction(async (tx) => {
    const [app] = await tx.insert(apps).values({ ...row, teamId, createdBy: userId }).returning()
    const agentId = await createAppAgentInTx(tx, app!, userId)
    const triggers = automations.flatMap((automation) => {
      const trigger = automationAsTrigger(automation, { teamZone: null, ownSlug: null })
      if (trigger) triggerIds[automation.name] = trigger.id
      return trigger ? [trigger] : []
    })
    if (triggers.length > 0) await tx.update(agents).set({ triggers }).where(eq(agents.id, agentId))
    // #VAPP-324: stored as format 7 (converted), its format 6 source kept for
    // old clients; a demo package's converter issues are not refused here.
    // #VAPP-316: a sample with its own format 7 envelope (bundled catalogs
    // do not convert from format 6) installs that one.
    const env = express ?? convertPackage6({ package: pkg, triggers }).envelope
    const { number } = await writeVersionInTx(tx, app!, { ...env, hash: envelopeHash(env) }, { note: `Imported`, sessionId: null, createdBy: userId, byOwner: false, package6: pkg })
    await publishVersionInTx(tx, app!, { number, byOwner: false, userId })
    await importRecords(tx, { ...app!, package: pkg as never }, userId, `owner`, records)
  })
  return triggerIds
}

export async function seedSampleApps(teamId: string, userId: string): Promise<void> {
  const samples = resolve(import.meta.dirname, `../../../../samples/apps`)
  for (const [slug, file] of [[`crm`, `crm`], [`leave-planner`, `leave-planner`], [`invoices`, `invoices`]] as const) {
    const parsed = JSON.parse(readFileSync(`${samples}/${file}.app.json`, `utf8`))
    const express = slug === `invoices` ? (JSON.parse(readFileSync(`${samples}/v7/invoices/package.json`, `utf8`)) as Record<string, unknown>) : undefined
    await installApp(teamId, userId, { slug, name: parsed.app.name, icon: parsed.app.icon, color: parsed.app.color, description: parsed.app.description }, parsed.package, [...thisMonth(parsed.records ?? []), ...(slug === `crm` ? crmContacts : [])], express)
  }

  const ops = await installApp(
    teamId,
    userId,
    { id: DEMO_OPS_APP_ID, slug: `ops-desk`, name: `Ops desk`, icon: `server`, color: `#ef4444`, description: `Deploys, leads and the morning digest.` },
    opsPackage,
    leads
  )
  await db.insert(appShareLinks).values({ appId: DEMO_OPS_APP_ID, teamId, name: `signup`, token: DEMO_OPS_SHARE_TOKEN, enabledBy: userId })
  // #EXP-1850: the Events tab's rows: a wake trigger beside the two runs,
  // and recent runs of every badge (ran, woke, dropped, refused).
  const greet = crypto.randomUUID()
  const [opsAgent] = await db.select({ id: agents.id, triggers: agents.triggers }).from(agents).innerJoin(apps, eq(apps.agentId, agents.id)).where(eq(apps.id, DEMO_OPS_APP_ID))
  await db
    .update(agents)
    .set({ triggers: [...(opsAgent!.triggers ?? []), { id: greet, enabled: true, kind: `record`, record: `lead`, op: `create`, prompt: `Greet \${record.email} and log what they asked for.` }] })
    .where(eq(agents.id, opsAgent!.id))
  const at = (minutesAgo: number) => new Date(Date.now() - minutesAgo * 60_000)
  const call = (id: string, tool: string, status: `ok` | `denied` | `failed`, error: string | null, minutesAgo: number) => ({ teamId, userId, appId: DEMO_OPS_APP_ID, clientId: `automation:${triggerAutomationName(id)}`, tool, status, error, latencyMs: 42, argsHash: `seed`, createdAt: at(minutesAgo) })
  await db.insert(mcpCalls).values([
    call(ops.log_deploy!, `records.upsert:lead`, `ok`, null, 4),
    call(greet, `agent:ops-desk`, `ok`, null, 18),
    call(ops.log_deploy!, `webhook:deploys`, `denied`, `badSignature`, 52),
    call(ops.morning_digest!, `records.upsert:lead`, `denied`, `rateLimited`, 130),
    call(ops.morning_digest!, `records.upsert:lead`, `ok`, null, 60 * 9),
  ])
}
