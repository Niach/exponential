/**
 * #VAPP-328: THE BROWSER CHECK of format 7 apps. The flag day's dry run and
 * acceptance passed while two gallery templates showed "This app needs an
 * update" in the browser; this walks every app the way a member sees it.
 *
 * `run`: imports each package as a FRESH app (no records) into a dedicated
 * test team it creates, then, in a real browser (Playwright Chromium, `web`
 * 1440×900 and `web-mobile` 390×844), opens every screen of every app and
 * each action's form once (presses the button that opens its Dialog/Drawer;
 * never submits). It FAILS on: "This app needs an update", any console error
 * or uncaught page error, any HTTP 4xx/5xx, an empty screen, a form opener
 * that does nothing. At the end it deletes the team (`--keep` keeps it).
 *
 * `--submit` (submit parity, express-browser-check-submit.ts): each app is
 * imported as the flag day leaves a migrated app (v1 = its format 6 package,
 * the envelope to check published over it), a PLAIN MEMBER joins the team
 * through an invite link, and presses the app's main create and edit action
 * and its first port action (#VAPP-337: a stub port where the check holds
 * no grant) once through both runners (format 6 `runAction` on
 * `apps.package`, format 7 engine on `apps.express`) with the same realistic
 * inputs (a uuid-shaped Text, decimals, month-end dates); the stored rows
 * and the screen writes are compared field by field. Any difference FAILS
 * the app. `--no-walk` skips the screen walk.
 *
 * `export`: one JSON per app from a database (one READ-ONLY transaction, no
 * records): the format 7 envelopes it serves (`express`, `express_draft`),
 * else its format 6 packages (`package`, `draft_package`) with the app
 * agent's triggers, which `run` converts exactly like the flag-day script.
 *
 * Usage (from apps/web):
 *   bun scripts/express-browser-check.ts export --out /tmp/apps-export [--only <app id|slug>,...]
 *       DATABASE_URL = the database to read (read-only; the shepherd's prod copy)
 *   bun scripts/express-browser-check.ts run --base-url https://next.exponential.at --bearer "$TOKEN" \
 *       [--form-factor web,web-mobile] [--report out.json] [--shots dir] [--keep] [--team-name name] \
 *       [--allow-console <regex>] [--allow-http <regex>] <path>...
 *       [--submit [--no-walk] (--member-bearer <token> | --member-email <e> --member-password <p>)]
 *     auth: --bearer <session token> (EXP_CHECK_BEARER), or --email/--password (EXP_CHECK_EMAIL /
 *       EXP_CHECK_PASSWORD; `--sign-up` creates that user first: local stacks only); the member the same
 *       with `--member-` (EXP_CHECK_MEMBER_BEARER / _EMAIL / _PASSWORD): another user, NOT in the team yet
 *     <path>: a package JSON (a format 7 envelope, a format 6 package, an app export file
 *       `{app, package, records}` whose records are IGNORED, a signed template `{package, signature}`, or an `export` file), or a
 *       directory of them (`samples/apps/v7` = each `<id>/package.json`).
 *
 * Exit 1 when any app fails; the report lists every finding per app, form
 * factor and step.
 */
import "@dotenvx/dotenvx/config"
import { existsSync, mkdirSync, readFileSync, readdirSync, statSync, writeFileSync } from "node:fs"
import { join, resolve } from "node:path"
import { chromium, type Browser, type BrowserContext, type Page } from "@playwright/test"
import { hostView } from "@exp/eengine/express-host"
import { APPS_COPY, APPS_TEST_IDS, screenPath } from "@exp/domain-contract/apps"
import { actionReaches, walkScreens, type ActionReach } from "@/lib/apps/express-walk"
import { envelopeHash } from "@exponential_app/eui/host/package7"
import { submitParity, type SubmitResult } from "./express-browser-check-submit"

const isObject = (v: unknown): v is Record<string, unknown> => !!v && typeof v === `object` && !Array.isArray(v)

function valueOf(args: string[], flag: string): string | undefined {
  const at = args.indexOf(flag)
  if (at < 0) return undefined
  const value = args[at + 1]
  if (value === undefined || value.startsWith(`--`)) throw new Error(`${flag} needs a value`)
  return value
}

// ─── export ────────────────────────────────────────────────────────────────

/** One exported app: its packages only, never a record. */
export interface ExportedApp {
  exportedBy: `express-browser-check`
  source: { id: string; slug: string; teamId: string; name: string; publishedVersion: number; headVersion: number }
  /** What a format 7 host serves (after the flag day), when set. */
  express: Record<string, unknown> | null
  expressDraft: Record<string, unknown> | null
  /** The format 6 packages (before the flag day) and the agent's triggers. */
  package: Record<string, unknown> | null
  draftPackage: Record<string, unknown> | null
  triggers: unknown
}

async function exportApps(args: string[]): Promise<number> {
  const out = valueOf(args, `--out`)
  if (!out) throw new Error(`export needs --out <dir>`)
  const only = valueOf(args, `--only`)?.split(`,`).map((s) => s.trim()).filter(Boolean)
  const url = process.env.DATABASE_URL
  if (!url) throw new Error(`DATABASE_URL is not set`)
  const { default: pg } = await import(`pg`)
  const client = new pg.Client({ connectionString: url })
  await client.connect()
  try {
    // One read-only transaction: Postgres refuses every write.
    await client.query(`BEGIN TRANSACTION READ ONLY`)
    const { rows } = await client.query(
      // to_jsonb: a database before the flag day has no express columns.
      `SELECT to_jsonb(a) AS a, ag.triggers
       FROM apps a LEFT JOIN agents ag ON ag.id = a.agent_id
       WHERE a.deleted_at IS NULL AND a.head_version > 0
       ORDER BY a.created_at`
    )
    await client.query(`ROLLBACK`)
    mkdirSync(out, { recursive: true })
    let n = 0
    const unserved: string[] = []
    const unservedCalls: string[] = []
    const unsealed: string[] = []
    for (const { a: r, triggers } of rows as { a: Record<string, any>; triggers: unknown }[]) {
      if (only && !only.includes(r.id) && !only.includes(r.slug)) continue
      const file: ExportedApp = {
        exportedBy: `express-browser-check`,
        source: { id: r.id, slug: r.slug, teamId: r.team_id, name: r.name, publishedVersion: r.published_version, headVersion: r.head_version },
        express: r.express ?? null,
        expressDraft: r.express_draft ?? null,
        package: r.package ?? null,
        draftPackage: r.draft_package ?? null,
        triggers: triggers ?? null,
      }
      writeFileSync(join(out, `${r.slug}-${String(r.id).slice(0, 8)}.json`), `${JSON.stringify(file, null, 2)}\n`)
      n++
      // #VAPP-340: the port-kind gate: each app's ports as a format 7 host serves them.
      const gate = await portGateLines(file)
      if (gate.ports) {
        console.log(`ports ${r.slug}: ${gate.ports}`)
        if (gate.ports.includes(`UNSERVED`)) unserved.push(r.slug)
      }
      if (gate.calls) {
        console.log(`screen calls ${r.slug}: ${gate.calls}`)
        if (gate.calls.includes(`UNSERVED`)) unservedCalls.push(r.slug)
      }
      if (gate.sealed) {
        console.log(`sealed writes ${r.slug}: ${gate.sealed}`)
        if (gate.sealed.includes(`UNSEALED`)) unsealed.push(r.slug)
      }
    }
    console.log(`exported ${n} app(s) to ${out} (packages only, no records)`)
    console.log(`sealed writes: ${unsealed.length ? `${unsealed.length} app(s) write into a session unsealed (refused in an encrypted chat): ${unsealed.join(`, `)}` : `every write into a session is sealed`}`)
    console.log(`screen calls: ${unservedCalls.length ? `${unservedCalls.length} app(s) call a host function no format 7 view runs: ${unservedCalls.join(`, `)}` : `every screen call is served`}`)
    console.log(`port kinds: ${unserved.length ? `${unserved.length} app(s) declare a port no format 7 host serves: ${unserved.join(`, `)}` : `every port is served`}`)
    return 0
  } finally {
    await client.end()
  }
}

/** #VAPP-340: an exported app's gate lines (its stored format 7 head, else
 *  the format 6 head converted as the flag day converts it): its ports
 *  (`name: kind served | screen upstream | expose upstream (broker) |
 *  UNSERVED`) and its screens' direct host calls (`name served | UNSERVED`). */
async function portGateLines(file: ExportedApp): Promise<{ ports: string | null; calls: string | null; sealed: string | null }> {
  const { portLines, portsLine, screenCallsLine, sealedWritesLine } = await import(`@/lib/apps/express-migrate/engine-check`)
  let envelope = (file.expressDraft ?? file.express) as Record<string, unknown> | null
  if (!envelope) {
    const pkg = file.draftPackage ?? file.package
    if (!pkg) return { ports: null, calls: null, sealed: null }
    const { convertStored } = await import(`@/lib/apps/express-migrate`)
    const c = await convertStored(pkg, file.triggers)
    if (`error` in c) return { ports: `not converted (${c.error})`, calls: null, sealed: null }
    envelope = c.envelope
  }
  const body = envelope.body && typeof envelope.body === `object` ? (envelope.body as Record<string, unknown>) : {}
  return { ports: portsLine(portLines(body)), calls: screenCallsLine(body), sealed: sealedWritesLine(body) }
}

// ─── loading packages ──────────────────────────────────────────────────────

/** One app to import: its format 7 envelope, named for the report. */
interface Candidate {
  label: string
  file: string
  envelope: Record<string, unknown>
  /** Converted from format 6: the converter's issues outside /tests (the flag day HOLDS such an app). */
  held: string[]
  warnings: number
  /** `--submit`: the format 6 package old clients run for this app (its
   *  source, an export's stored `package`, or a format 6 app file with the
   *  same id), else none. */
  package6?: Record<string, unknown> | null
}

async function fromFormat6(pkg: unknown, triggers: unknown, label: string, file: string): Promise<Candidate | { label: string; file: string; error: string }> {
  // The flag-day script's own conversion (convertStored: converter + envelope checks).
  const { convertStored, actionIssues } = await import(`@/lib/apps/express-migrate`)
  const c = await convertStored(pkg, triggers)
  if (`error` in c) return { label, file, error: c.error }
  return { label, file, envelope: c.envelope, held: actionIssues(c.issues).map((i) => `${i.code} at ${i.path}`), warnings: c.warnings.length, package6: isObject(pkg) ? pkg : null }
}

async function candidatesOf(file: string): Promise<(Candidate | { label: string; file: string; error: string })[]> {
  let json: unknown
  try {
    json = JSON.parse(readFileSync(file, `utf8`))
  } catch (error) {
    return [{ label: file, file, error: `not JSON: ${error instanceof Error ? error.message : String(error)}` }]
  }
  if (!isObject(json)) return [{ label: file, file, error: `not an object` }]
  if (json.exportedBy === `express-browser-check`) {
    const e = json as unknown as ExportedApp
    const name = `${e.source.slug}`
    const out: (Candidate | { label: string; file: string; error: string })[] = []
    // After the flag day: what the hosts serve. Before: the conversion the flag day will store.
    if (e.express) out.push({ label: `${name} (published)`, file, envelope: e.express, held: [], warnings: 0, package6: e.package })
    else if (e.package && e.source.publishedVersion > 0) out.push(await fromFormat6(e.package, e.triggers, `${name} (published)`, file))
    if (e.expressDraft) out.push({ label: `${name} (head)`, file, envelope: e.expressDraft, held: [], warnings: 0, package6: e.draftPackage ?? e.package })
    else if (!e.express && e.draftPackage) out.push(await fromFormat6(e.draftPackage, e.triggers, `${name} (head)`, file))
    return out.length ? out : [{ label: name, file, error: `no package to check` }]
  }
  if (json.format === `exponential-app`) return [{ label: typeof json.name === `string` ? json.name : typeof json.id === `string` ? json.id : file, file, envelope: json, held: [], warnings: 0 }]
  // An app export file (`{app, package, records}`) or a signed template (`{package, author, signature}`): its package; records are never imported.
  if (isObject(json.package)) return [await inlinePackage(json.package, file)]
  if (json.formatVersion === 6) return [await fromFormat6(json, null, typeof json.id === `string` ? json.id : file, file)]
  return [{ label: file, file, error: `neither a format 7 envelope, a format 6 package, an app file nor an export` }]
}

/** An app file's package (format 7 as is, format 6 converted). */
async function inlinePackage(pkg: Record<string, unknown>, file: string): Promise<Candidate | { label: string; file: string; error: string }> {
  const label = typeof pkg.id === `string` ? pkg.id : file
  return pkg.format === `exponential-app` ? { label, file, envelope: pkg, held: [], warnings: 0 } : fromFormat6(pkg, null, label, file)
}

function filesOf(path: string): string[] {
  const abs = resolve(path)
  if (!existsSync(abs)) throw new Error(`${path}: no such file or directory`)
  if (statSync(abs).isFile()) return [abs]
  if (existsSync(join(abs, `package.json`))) return [join(abs, `package.json`)]
  const out: string[] = []
  for (const name of readdirSync(abs).sort()) {
    const p = join(abs, name)
    if (statSync(p).isDirectory()) {
      if (existsSync(join(p, `package.json`))) out.push(join(p, `package.json`))
    } else if (name.endsWith(`.json`)) out.push(p)
  }
  return out
}

// ─── the walk ──────────────────────────────────────────────────────────────

const FORM_FACTORS = {
  web: { viewport: { width: 1440, height: 900 }, isMobile: false },
  "web-mobile": { viewport: { width: 390, height: 844 }, isMobile: true },
} as const
type FormFactor = keyof typeof FORM_FACTORS

interface Finding {
  formFactor: FormFactor | `import` | `submit`
  step: string
  kind: `needsUpdate` | `console` | `pageError` | `http` | `empty` | `opener` | `timeout` | `import` | `held` | `parity`
  detail: string
}

interface AppResult {
  label: string
  file: string
  slug?: string
  ok: boolean
  held: string[]
  screens: number
  forms: { action: string; kind: ActionReach[`kind`]; detail?: string }[]
  findings: Finding[]
  /** Not failures: a retried load. */
  notes: string[]
  /** `--submit`: both paths' inputs, outcomes and stored rows. */
  submit?: SubmitResult
}

const NETWORK_CUT = /^Failed to load resource: net::ERR_(NETWORK_CHANGED|ABORTED|INTERNET_DISCONNECTED)\b/

class Recorder {
  private buffer: Omit<Finding, `formFactor` | `step`>[] = []
  constructor(private allowConsole: RegExp | null, private allowHttp: RegExp | null) {}
  attach(context: BrowserContext, base: string): void {
    const origin = new URL(base).origin
    context.on(`page`, (page) => this.watch(page, origin))
    for (const page of context.pages()) this.watch(page, origin)
  }
  private watch(page: Page, origin: string): void {
    page.on(`console`, (m) => {
      if (m.type() !== `error`) return
      const text = `${m.text()}${m.location().url ? ` (${m.location().url})` : ``}`
      if (this.allowConsole?.test(text)) return
      // A request the browser itself cut (a navigation, the host's network
      // changing under Chromium) is no app error; a status is (`response`).
      if (NETWORK_CUT.test(text)) return
      this.buffer.push({ kind: `console`, detail: text.slice(0, 600) })
    })
    page.on(`pageerror`, (e) => this.buffer.push({ kind: `pageError`, detail: `${e.name}: ${e.message}`.slice(0, 600) }))
    page.on(`response`, (r) => {
      if (r.status() < 400) return
      const url = r.url()
      const line = `${r.status()} ${r.request().method()} ${url.startsWith(origin) ? url.slice(origin.length) : url}`
      if (this.allowHttp?.test(line)) return
      this.buffer.push({ kind: `http`, detail: line.slice(0, 600) })
    })
  }
  /** The findings since the last take, tagged with the step that caused them. */
  take(formFactor: FormFactor, step: string): Finding[] {
    const out = this.buffer.map((f) => ({ ...f, formFactor, step }))
    this.buffer = []
    return out
  }
}

const RUN = `[data-testid="${APPS_TEST_IDS.run}"]`
const SCREENS_NAV = `[data-testid="${APPS_TEST_IDS.previewScreens}"]`

/** The run view's surface: its text and controls (the screens shell left out). */
async function surfaceState(page: Page): Promise<{ text: string; controls: number; needsUpdate: boolean; present: boolean }> {
  return page.evaluate(
    ({ run, nav, needs }) => {
      const el = document.querySelector(run)
      if (!el) return { text: ``, controls: 0, needsUpdate: false, present: false }
      const clone = el.cloneNode(true) as HTMLElement
      clone.querySelectorAll(nav).forEach((n) => n.remove())
      const text = (clone.textContent ?? ``).replace(/\s+/g, ` `).trim()
      return { text, controls: clone.querySelectorAll(`input,button,textarea,select,[role=button],[role=combobox],table,canvas,img,svg`).length, needsUpdate: (el.textContent ?? ``).includes(needs), present: true }
    },
    { run: RUN, nav: SCREENS_NAV, needs: APPS_COPY.needsUpdate }
  )
}

/** Wait until the surface painted (text or controls, stable twice) or the boundary said needsUpdate. */
async function settleSurface(page: Page, timeout = 30_000): Promise<Awaited<ReturnType<typeof surfaceState>> & { timedOut: boolean }> {
  const until = Date.now() + timeout
  let last = ``
  let state = await surfaceState(page)
  while (Date.now() < until) {
    state = await surfaceState(page)
    if (state.needsUpdate) return { ...state, timedOut: false }
    const key = `${state.text}|${state.controls}`
    if (state.present && (state.text || state.controls) && key === last) {
      // Electric may still bring a binding's rows: one more beat.
      await page.waitForTimeout(800)
      return { ...(await surfaceState(page)), timedOut: false }
    }
    last = key
    await page.waitForTimeout(700)
  }
  return { ...state, timedOut: true }
}

async function api<T>(page: Page, proc: string, input: unknown, method: `query` | `mutation` = `mutation`): Promise<T> {
  const answer = await page.evaluate(
    async ({ proc, input, method }) => {
      // One retry on a network-level failure (no answer at all), never on an HTTP error.
      for (let attempt = 0; ; attempt++) {
        try {
          const r =
            method === `query`
              ? await fetch(`/api/trpc/${proc}?input=${encodeURIComponent(JSON.stringify(input))}`, { credentials: `same-origin` })
              : await fetch(`/api/trpc/${proc}`, { method: `POST`, headers: { "content-type": `application/json` }, body: JSON.stringify(input), credentials: `same-origin` })
          return { status: r.status, body: await r.text() }
        } catch (error) {
          if (attempt > 0) throw error
          await new Promise((r) => setTimeout(r, 1_500))
        }
      }
    },
    { proc, input, method }
  )
  let parsed: unknown = null
  try {
    parsed = JSON.parse(answer.body)
  } catch {
    // not JSON
  }
  if (answer.status >= 400 || !isObject(parsed) || !isObject(parsed.result)) {
    const message = isObject(parsed) && isObject(parsed.error) ? String((parsed.error as { message?: unknown }).message ?? answer.body) : answer.body
    throw new Error(`${proc}: HTTP ${answer.status}: ${message.slice(0, 500)}`)
  }
  return (parsed.result as { data: T }).data
}

/** Sign in as the run's user, or (`who` = `member`) the `--submit` pass's plain member (`--member-*` / EXP_CHECK_MEMBER_*). */
async function signIn(context: BrowserContext, page: Page, base: string, args: string[], who: `owner` | `member` = `owner`): Promise<void> {
  const flag = (name: string) => (who === `member` ? `--member-${name}` : `--${name}`)
  const env = (name: string) => process.env[who === `member` ? `EXP_CHECK_MEMBER_${name}` : `EXP_CHECK_${name}`]
  const bearer = valueOf(args, flag(`bearer`)) ?? env(`BEARER`)
  const origin = new URL(base).origin
  if (bearer) {
    // Only this origin's requests carry it (never fonts or the relay).
    await context.route(`${origin}/**`, (route) => route.continue({ headers: { ...route.request().headers(), authorization: `Bearer ${bearer}` } }))
    await page.goto(`${base}/auth/login`)
    return
  }
  const email = valueOf(args, flag(`email`)) ?? env(`EMAIL`)
  const password = valueOf(args, flag(`password`)) ?? env(`PASSWORD`)
  if (!email || !password) throw new Error(`run needs ${flag(`bearer`)}, or ${flag(`email`)} and ${flag(`password`)}`)
  await page.goto(`${base}/auth/login`)
  // From here, its cookies handed to the context (a fetch inside the page dies when the login route navigates;
  // Playwright's request client breaks on Bun). `tls`: a local stack's Caddy certificate.
  const post = async (path: string, body: unknown) => {
    const r = await fetch(`${origin}${path}`, { method: `POST`, headers: { "content-type": `application/json`, origin }, body: JSON.stringify(body), redirect: `manual`, tls: { rejectUnauthorized: false } } as RequestInit)
    const cookies = r.headers.getSetCookie().map((c) => {
      const [pair] = c.split(`;`)
      const at = pair!.indexOf(`=`)
      return { name: pair!.slice(0, at).trim(), value: pair!.slice(at + 1).trim(), url: origin }
    })
    if (r.status < 400 && cookies.length) await context.addCookies(cookies)
    return r.status
  }
  let status = await post(`/api/auth/sign-in/email`, { email, password })
  if (status >= 400 && args.includes(`--sign-up`)) {
    await post(`/api/auth/sign-up/email`, { email, password, name: `Express browser check` })
    status = await post(`/api/auth/sign-in/email`, { email, password })
  }
  if (status >= 400) throw new Error(`sign-in as ${email} failed (HTTP ${status})`)
}

const slugFor = (label: string, i: number) =>
  `${label
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, `-`)
    .replace(/^-|-$/g, ``)
    .slice(0, 40)}-${i + 1}`.replace(/^-/, `app-`)

async function walkApp(page: Page, base: string, team: string, slug: string, envelope: Record<string, unknown>, ff: FormFactor, recorder: Recorder, shots: string | null, result: AppResult): Promise<void> {
  const view = hostView(envelope)
  if (!(`ok` in view)) {
    result.findings.push({ formFactor: ff, step: `project`, kind: `needsUpdate`, detail: `hostView refuses it: ${view.refused}` })
    return
  }
  const screens = walkScreens(view.view)
  const reaches = actionReaches(view.view)
  result.screens = screens.length
  if (ff === `web`) result.forms = reaches.map((r) => ({ action: r.action, kind: r.kind, ...(r.kind === `unreached` ? { detail: r.why } : r.kind === `overlay` ? { detail: `opened by "${r.opener.label}"` } : {}) }))
  recorder.take(ff, `before`)
  for (const s of screens) {
    const url = `${base}${s.screen ? screenPath(team, slug, s.screen, s.params) : `/t/${encodeURIComponent(team)}/apps/${encodeURIComponent(slug)}`}`
    const step = `screen ${s.screen ?? s.template}`
    await page.goto(url)
    let run = await page.waitForSelector(RUN, { timeout: 30_000 }).catch(() => null)
    if (!run) {
      // One retry: a chunk the browser lost to a network change (mint's
      // docker churn shows as net::ERR_NETWORK_CHANGED / ERR_FAILED) is no
      // app failure; the first attempt's noise goes with it.
      const first = recorder.take(ff, step)
      const lost = first.filter((f) => f.kind === `console` && /net::ERR_/.test(f.detail))
      result.findings.push(...first.filter((f) => !lost.includes(f)))
      result.notes.push(`${ff} · ${step}: reloaded once after 30 s (${lost.map((f) => f.detail.split(`\n`)[0]).join(`; `).slice(0, 300) || `nothing lost`})`)
      await page.goto(url)
      run = await page.waitForSelector(RUN, { timeout: 45_000 }).catch(() => null)
    }
    if (!run) {
      result.findings.push({ formFactor: ff, step, kind: `timeout`, detail: `the run view never showed (${url})` })
      result.findings.push(...recorder.take(ff, step))
      continue
    }
    const state = await settleSurface(page)
    if (state.needsUpdate) result.findings.push({ formFactor: ff, step, kind: `needsUpdate`, detail: APPS_COPY.needsUpdate })
    else if (state.timedOut || (!state.text && !state.controls)) result.findings.push({ formFactor: ff, step, kind: `empty`, detail: `the screen painted nothing in 30 s` })
    if (shots) await page.screenshot({ path: join(shots, `${slug}--${ff}--${s.screen ?? s.template}.png`) })
    result.findings.push(...recorder.take(ff, step))
    if (state.needsUpdate) continue
    // Each action's form on this screen, once, never submitted.
    for (const r of reaches.filter((x) => x.template === s.template && x.kind === `overlay`)) {
      if (r.kind !== `overlay`) continue
      const fstep = `${step} › form ${r.action}`
      const opener = page.locator(RUN).getByRole(r.opener.component === `Row` ? `link` : `button`, { name: r.opener.label, exact: true }).first()
      const fallback = page.locator(RUN).getByText(r.opener.label, { exact: true }).first()
      const target = (await opener.isVisible().catch(() => false)) ? opener : fallback
      if (!(await target.isVisible().catch(() => false))) {
        result.findings.push({ formFactor: ff, step: fstep, kind: `opener`, detail: `"${r.opener.label}" is not on the screen` })
        continue
      }
      await target.click()
      const dialog = page.locator(`[role="dialog"]:visible`).last()
      const opened = await dialog.waitFor({ state: `visible`, timeout: 8_000 }).then(
        () => true,
        () => false
      )
      if (!opened) result.findings.push({ formFactor: ff, step: fstep, kind: `opener`, detail: `pressing "${r.opener.label}" opened no dialog` })
      else {
        await page.waitForTimeout(600)
        const inDialog = await dialog.evaluate((el) => ({ text: (el.textContent ?? ``).trim(), controls: el.querySelectorAll(`input,button,textarea,[role=combobox]`).length }))
        if (!inDialog.text && !inDialog.controls) result.findings.push({ formFactor: ff, step: fstep, kind: `empty`, detail: `the form's dialog is empty` })
        if ((await surfaceState(page)).needsUpdate) result.findings.push({ formFactor: ff, step: fstep, kind: `needsUpdate`, detail: APPS_COPY.needsUpdate })
        if (shots) await page.screenshot({ path: join(shots, `${slug}--${ff}--${s.screen ?? s.template}--${r.action}.png`) })
        await page.keyboard.press(`Escape`)
        await dialog.waitFor({ state: `hidden`, timeout: 5_000 }).catch(() => undefined)
      }
      result.findings.push(...recorder.take(ff, fstep))
    }
  }
}

async function runCheck(args: string[]): Promise<number> {
  const base = (valueOf(args, `--base-url`) ?? process.env.CAPTURE_BASE_URL ?? ``).replace(/\/$/, ``)
  if (!base) throw new Error(`run needs --base-url`)
  const formFactors = (valueOf(args, `--form-factor`) ?? `web,web-mobile`).split(`,`).map((s) => s.trim()) as FormFactor[]
  for (const ff of formFactors) if (!(ff in FORM_FACTORS)) throw new Error(`unknown form factor ${ff} (web, web-mobile)`)
  const reportPath = valueOf(args, `--report`)
  const shots = valueOf(args, `--shots`) ?? null
  if (shots) mkdirSync(shots, { recursive: true })
  const allowConsole = valueOf(args, `--allow-console`)
  const allowHttp = valueOf(args, `--allow-http`)
  const flags = new Set([`--base-url`, `--bearer`, `--email`, `--password`, `--member-bearer`, `--member-email`, `--member-password`, `--form-factor`, `--report`, `--shots`, `--allow-console`, `--allow-http`, `--team-name`])
  const submit = args.includes(`--submit`)
  const walk = !args.includes(`--no-walk`)
  const paths = args.filter((a, i) => !a.startsWith(`--`) && !flags.has(args[i - 1] ?? ``))
  if (!paths.length) throw new Error(`run needs at least one package path`)

  const loaded = (await Promise.all(paths.flatMap(filesOf).map(candidatesOf))).flat()
  // `--submit`: a format 7 envelope file (a v7 template) pairs with a loaded
  // format 6 package of the same id (`exponential.crm` = `exponential-crm`).
  const sameId = (id: unknown) => (typeof id === `string` ? id.toLowerCase().replace(/[^a-z0-9]+/g, `-`) : null)
  for (const c of loaded) {
    if (`error` in c || c.package6 !== undefined) continue
    const twin = loaded.find((o): o is Candidate => !(`error` in o) && isObject(o.package6) && sameId(o.package6.id) === sameId(c.envelope.id))
    c.package6 = twin?.package6 ?? null
  }
  const results: AppResult[] = []
  const recorder = new Recorder(allowConsole ? new RegExp(allowConsole) : null, allowHttp ? new RegExp(allowHttp) : null)
  const browser: Browser = await chromium.launch({ args: [`--ignore-certificate-errors`] })
  let teamId: string | null = null
  let setupPage: Page | null = null
  try {
    const setup = await browser.newContext({ ignoreHTTPSErrors: true })
    setupPage = await setup.newPage()
    await signIn(setup, setupPage, base, args)
    const name = valueOf(args, `--team-name`) ?? `Express check ${new Date().toISOString().slice(0, 16).replace(`T`, ` `)}`
    const created = await api<{ team: { id: string; slug: string } }>(setupPage, `teams.create`, { name })
    teamId = created.team.id
    const team = created.team.slug
    console.log(`team ${team} (${teamId}): ${loaded.length} package(s)`)

    // Import every package as a fresh app (published, no records).
    const apps: { result: AppResult; slug: string; envelope: Record<string, unknown>; id: string }[] = []
    for (const [i, c] of loaded.entries()) {
      const result: AppResult = { label: c.label, file: c.file, ok: false, held: `held` in c ? c.held : [], screens: 0, forms: [], findings: [], notes: [] }
      results.push(result)
      if (`error` in c) {
        result.findings.push({ formFactor: `import`, step: `load`, kind: `import`, detail: c.error })
        continue
      }
      const slug = slugFor(c.label, i)
      try {
        let id: string | null = null
        if (submit && c.package6) {
          // `--submit`: as the flag day leaves a migrated app: v1 = the format 6
          // package (converted by the server; `apps.package` keeps it for old
          // clients), then the envelope to check published as v2 when it is
          // another one (apps.package stays format 6).
          try {
            const v1 = await api<{ app: { id: string; expressHash: string | null } }>(setupPage, `apps.create`, { teamId, slug, name: c.label.slice(0, 64), package: c.package6, note: `express browser check: format 6 source` })
            id = v1.app.id
            if (v1.app.expressHash !== (typeof c.envelope.hash === `string` ? c.envelope.hash : envelopeHash(c.envelope))) {
              await api(setupPage, `apps.upsertPackage`, { id, package: c.envelope, note: `express browser check` })
              await api(setupPage, `apps.publish`, { id })
            }
          } catch (error) {
            if (id) throw error
            result.notes.push(`submit: the format 6 package does not import (${error instanceof Error ? error.message.split(`\n`)[0]!.slice(0, 300) : String(error)}); imported as format 7 only`)
          }
        }
        // The server stamps the hash of an unsigned envelope; a signed one is checked as is.
        id ??= (await api<{ app: { id: string } }>(setupPage, `apps.create`, { teamId, slug, name: c.label.slice(0, 64), package: c.envelope, note: `express browser check` })).app.id
        result.slug = slug
        apps.push({ result, slug, envelope: c.envelope, id })
      } catch (error) {
        result.findings.push({ formFactor: `import`, step: `apps.create`, kind: `import`, detail: error instanceof Error ? error.message : String(error) })
      }
    }

    if (submit) {
      // The plain member: joins through an invite link (no mail), never an owner.
      const context = await browser.newContext({ ignoreHTTPSErrors: true })
      const page = await context.newPage()
      await signIn(context, page, base, args, `member`)
      const me = await page.evaluate(async () => ((await (await fetch(`/api/auth/get-session`, { credentials: `same-origin` })).json()) as { user?: { id?: string } } | null)?.user?.id ?? null)
      if (!me) throw new Error(`the member is not signed in`)
      const invite = await api<{ token: string }>(setupPage, `teamInvites.create`, { teamId, role: `member` })
      await api(page, `teamInvites.accept`, { token: invite.token })
      console.log(`member ${me} joined ${team}`)
      for (const a of apps) {
        process.stdout.write(`submit ${a.slug} … `)
        try {
          const s = await submitParity(api, page, a.id, me)
          a.result.submit = s
          if (s.skipped) a.result.notes.push(`submit: ${s.skipped}`)
          for (const n of s.notes) a.result.notes.push(`submit: ${n}`)
          for (const p of [s.create, s.createEmpty, s.edit, s.port]) if (p) for (const d of p.diff) a.result.findings.push({ formFactor: `submit`, step: `${p === s.create ? `create` : p === s.createEmpty ? `create (empty dates)` : p === s.edit ? `edit` : `port`} ${p.action}`, kind: `parity`, detail: d })
          console.log(s.skipped ? `skipped` : [s.create, s.createEmpty, s.edit, s.port].some((p) => p?.diff.length) ? `DIFFERS` : `same`)
        } catch (error) {
          a.result.findings.push({ formFactor: `submit`, step: `submit`, kind: `parity`, detail: error instanceof Error ? error.message.split(`\n`)[0]! : String(error) })
          console.log(`error`)
        }
      }
      await context.close()
    }

    for (const ff of walk ? formFactors : []) {
      const context = await browser.newContext({ ...FORM_FACTORS[ff], hasTouch: FORM_FACTORS[ff].isMobile, ignoreHTTPSErrors: true, colorScheme: `dark`, locale: `en-US`, timezoneId: `Europe/Berlin` })
      const page = await context.newPage()
      recorder.attach(context, base)
      await signIn(context, page, base, args)
      // Signing in is not part of any app's walk (listed, never failing).
      for (const f of recorder.take(ff, `sign-in`)) console.log(`sign-in (${ff}): ${f.kind}: ${f.detail.split(`\n`)[0]}`)
      for (const a of apps) {
        process.stdout.write(`${ff} ${a.slug} … `)
        await walkApp(page, base, team, a.slug, a.envelope, ff, recorder, shots, a.result).catch((error) =>
          a.result.findings.push({ formFactor: ff, step: `walk`, kind: `timeout`, detail: error instanceof Error ? error.message.split(`\n`)[0]! : String(error) })
        )
        const mine = a.result.findings.filter((f) => f.formFactor === ff)
        console.log(mine.length ? `${mine.length} finding(s)` : `ok`)
      }
      await context.close()
    }
  } finally {
    if (teamId && setupPage && !args.includes(`--keep`)) await api(setupPage, `teams.delete`, { teamId }).catch((error) => console.error(`could not delete the test team ${teamId}: ${error instanceof Error ? error.message : String(error)}`))
    await browser.close()
  }

  for (const r of results) r.ok = r.findings.length === 0
  const failed = results.filter((r) => !r.ok)
  console.log(``)
  for (const r of results) {
    const sub = r.submit && !r.submit.skipped ? `; submit ${[r.submit.create, r.submit.createEmpty, r.submit.edit, r.submit.port].filter(Boolean).map((p) => `${p!.action}${p === r.submit!.createEmpty ? `(empty dates)` : ``}:${p!.diff.length ? `differs` : p!.known?.length ? `known difference` : p!.note ? `not compared` : p!.six.ok ? `same` : `both refused`}`).join(` `)}` : ``
    console.log(`${r.ok ? `ok    ` : `FAILED`} ${r.label}${r.slug ? ` (${r.slug})` : ``}: ${r.screens} screen(s), forms ${r.forms.map((f) => `${f.action}:${f.kind}`).join(` `) || `none`}${sub}${r.held.length ? `; HELD by the flag day: ${r.held.join(`; `)}` : ``}`)
    const grouped = new Map<string, number>()
    for (const f of r.findings) {
      const line = `${f.formFactor} · ${f.step} · ${f.kind}: ${f.detail.split(`\n`)[0]}`
      grouped.set(line, (grouped.get(line) ?? 0) + 1)
    }
    for (const [line, n] of grouped) console.log(`         ${n > 1 ? `${n}× ` : ``}${line}`)
    for (const n of r.notes) console.log(`         note: ${n}`)
  }
  console.log(`\n${results.length - failed.length}/${results.length} apps passed${teamId && args.includes(`--keep`) ? ` (team kept)` : ``}`)
  if (reportPath) writeFileSync(reportPath, `${JSON.stringify({ base, formFactors, finishedAt: new Date().toISOString(), ok: failed.length === 0, apps: results }, null, 2)}\n`)
  return failed.length ? 1 : 0
}

async function main(): Promise<number> {
  const [mode, ...args] = process.argv.slice(2)
  if (mode === `export`) return exportApps(args)
  if (mode === `run`) return runCheck(args)
  throw new Error(`usage: express-browser-check.ts export --out <dir> | run --base-url <url> (--bearer <token> | --email <e> --password <p>) <path>...`)
}

if (import.meta.main)
  main()
    .then((code) => process.exit(code))
    .catch((error) => {
      console.error(error instanceof Error ? error.message : error)
      process.exit(1)
    })
