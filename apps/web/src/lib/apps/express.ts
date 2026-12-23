// #VAPP-324: the format 7 flag day on the server (docs/spec/apps-flag-day.md).
// An app's versions are App Express envelopes (`{format: "exponential-app",
// version: 7, kind: "app", …}`, docs/spec/apps.md Part I A3), stored in
// `app_versions` with their content address (`package_hash`) and served on
// `apps.express` / `apps.express_draft`. Until the cutover a format 6 WRITE
// still converts (`versionWrite`); its source rides on the version
// (`package6`) and a publish keeps `apps.package` on it, for clients older
// than the cutover and the server's format 6 readers.

import { TRPCError } from "@trpc/server"
import { checkEnvelope, convertPackage6, envelopeHash, verifyEnvelope, type ConvertIssue } from "@exponential_app/eui/host/package7"
import { validateAppPackage } from "@/lib/apps/package"
import { hostView } from "@exp/eengine/express-host"
import { eventDecls } from "@exp/eengine/express-events"
import { APP_PACKAGE_MAX_BYTES } from "@exp/domain-contract/apps"

export type ExpressEnvelope = Record<string, unknown> & { format: `exponential-app`; version: 7; id: string; hash: string }

const isObject = (v: unknown): v is Record<string, unknown> => !!v && typeof v === `object` && !Array.isArray(v)

/** An App Express envelope (any version) rather than a format 6 package. */
export const isExpressEnvelope = (pkg: unknown): boolean => isObject(pkg) && pkg.format === `exponential-app`

/** The refusal of a format 6 package after the flag day. */
export const FORMAT6_RETIRED = `Format 6 packages are retired (format 7 flag day, #VAPP-324): send an App Express envelope {format: "exponential-app", version: 7, kind: "app", id, packageVersion, engine: 1, name, body} (docs/spec/apps.md Part I)`

/** A package's size as the cap counts it (its JSON, UTF-8). */
export const packageBytes = (pkg: unknown): number => new TextEncoder().encode(JSON.stringify(pkg)).byteLength

/** What is wrong with a format 7 package, or null. `cap: false` skips
 *  `packageMaxBytes`: a WRITE rule for a person's or an agent's save, never
 *  a load rule (no client checks it); the flag-day migration converts a
 *  stored app, it is no one's write (#VAPP-328, like the A2UI 1.0 flag day). */
export async function expressIssue(pkg: unknown, options: { cap?: boolean } = {}): Promise<string | null> {
  if (!isExpressEnvelope(pkg)) return FORMAT6_RETIRED
  const bytes = packageBytes(pkg)
  if (options.cap !== false && bytes > APP_PACKAGE_MAX_BYTES) return `package is ${bytes} bytes; the cap is ${APP_PACKAGE_MAX_BYTES}: simplify it`
  const check = checkEnvelope(pkg)
  if (`refused` in check) return `package is refused: ${check.refused}${check.detail ? ` (${check.detail})` : ``}`
  const view = hostView(pkg)
  if (`refused` in view) return `package is refused: ${view.refused} (an app's versions are kind "app")`
  // #VAPP-347: its `events` and `on` (express-events.json `declareCases`).
  const decls = eventDecls((pkg as { body: Record<string, unknown> }).body)
  if (`errors` in decls) return `package is refused: ${decls.errors.map((e) => `${e.code} at ${e.path}`).join(`; `)} (docs/spec/apps.md §7.0)`
  // #VAPP-358: the home-screen widgets it offers (§7.6).
  const body = (pkg as { body: Record<string, unknown> }).body
  if (body.widgets !== undefined) {
    // Lazy: the widgets read apps and records, which import this file.
    const { widgetsError } = await import(`@/lib/apps/app-widgets`)
    const error = widgetsError(body, view.view)
    if (error) return `package is refused: ${error} (docs/spec/apps.md §7.6)`
  }
  const verified = await verifyEnvelope(pkg, { allowUnsigned: true })
  if (verified.status === `invalid`) return `package is refused: ${verified.code}${verified.detail ? ` (${verified.detail})` : ``}: send it without hash and signature, or with the correct ones`
  return null
}

/** The envelope, checked, with its content address stamped (an unsigned
 *  envelope may come without `hash`: the server computes it). */
export async function validateExpressPackage(pkg: unknown): Promise<ExpressEnvelope> {
  const issue = await expressIssue(pkg)
  if (issue) throw new TRPCError({ code: `BAD_REQUEST`, message: issue })
  const env = pkg as Record<string, unknown>
  return (env.hash === undefined ? { ...env, hash: envelopeHash(env) } : env) as ExpressEnvelope
}

/** #VAPP-327: a format 7 envelope a person or an agent writes: the envelope
 *  and IR checks (`validateExpressPackage`), then App Express's checker
 *  (`check`, the engine's wasm) on its body; any finding refuses the write
 *  with the findings listed. */
export async function checkedExpressPackage(pkg: unknown): Promise<ExpressEnvelope> {
  const envelope = await validateExpressPackage(pkg)
  const { writeCheckFindings } = await import(`@/lib/apps/express-migrate/engine-check`)
  const findings = await writeCheckFindings(envelope)
  if (findings.length > 0) {
    const more = findings.length > 10 ? `; and ${findings.length - 10} more` : ``
    throw new TRPCError({ code: `BAD_REQUEST`, message: `package is refused by the checker: ${findings.slice(0, 10).join(`; `)}${more} (docs/spec/apps.md A5)` })
  }
  return envelope
}

/** The screens' package of an envelope (null = not a loadable format 7 app). */
export function expressView(pkg: unknown): Record<string, unknown> | null {
  if (!pkg) return null
  const view = hostView(pkg)
  return `ok` in view ? view.view : null
}

/** Converter issues the server still covers from a version's format 6
 *  source until the cutover: a dropped test, a kind's `transitions` (the
 *  records service enforces them, `mergeKind`), R8 `migrations` (the publish
 *  sweep runs them). */
export const serverKept = (path: string) => path.startsWith(`/tests`) || path === `/migrations` || path.startsWith(`/migrations/`) || /^\/records\/[^/]+\/transitions/.test(path)

/** What a version write stores: the format 7 envelope, and its format 6
 *  source when the caller wrote format 6 (`package6`; the converter's
 *  `warnings` go back to the caller). */
export interface VersionWrite {
  envelope: ExpressEnvelope
  package6: Record<string, unknown> | null
  warnings: ConvertIssue[]
}

/** Until the cutover a version may still be WRITTEN as format 6 (the app
 *  skill and older agents): it must pass the format 6 rules, then converts
 *  server-side (#3834's converter, with the app agent's `triggers`); a clean
 *  conversion stores the format 7 envelope (warnings returned; a dropped
 *  test is a `testDropped:<code>` warning), any other coded issue refuses
 *  with the issues listed. A format 7 envelope is checked as is. */
export async function versionWrite(pkg: unknown, triggers: unknown = null): Promise<VersionWrite> {
  if (isExpressEnvelope(pkg)) return { envelope: await checkedExpressPackage(pkg), package6: null, warnings: [] }
  const package6 = validateAppPackage(pkg) as unknown as Record<string, unknown>
  const converted = convertPackage6({ package: package6, triggers })
  // An issue the records service still covers from the format 6 source
  // until the cutover (`serverKept`: a test, a kind's transitions, R8
  // migrations) comes back with the warnings. Any other issue changes what
  // the app does: refused.
  const refusing = converted.issues.filter((i) => !serverKept(i.path))
  if (refusing.length > 0) {
    const listed = refusing.slice(0, 10).map((i) => `${i.path}: ${i.code}${i.detail ? ` (${i.detail})` : ``}`)
    const more = refusing.length > 10 ? `; and ${refusing.length - 10} more` : ``
    throw new TRPCError({ code: `BAD_REQUEST`, message: `This format 6 package does not convert to format 7 (App Express) cleanly, so it is refused: ${listed.join(`; `)}${more}. Rework those parts, or send a format 7 envelope.` })
  }
  if (Object.keys(converted.assets).length > 0) throw new TRPCError({ code: `BAD_REQUEST`, message: `the converted package carries assets, which synced apps do not store yet` })
  const dropped = converted.issues.filter((i) => serverKept(i.path)).map((i) => ({ ...i, code: `${i.path.startsWith(`/tests`) ? `testDropped` : `serverKept`}:${i.code}` }))
  return { envelope: await validateExpressPackage(converted.envelope), package6, warnings: [...dropped, ...converted.warnings] }
}

/** The team MCP servers a format 7 body reads: its `upstreams` (a host key)
 *  and every `mcp` port scoped to a server (the converter's form of a
 *  format 6 `upstreams` entry), sorted. */
export function expressUpstreams(body: unknown): string[] {
  const b = isObject(body) ? body : {}
  const ports = isObject(b.ports) ? Object.values(b.ports) : []
  const scoped = ports.flatMap((p) => (isObject(p) && p.kind === `mcp` && isObject(p.scope) && typeof p.scope.server === `string` ? [p.scope.server] : []))
  return [...new Set([...(Array.isArray(b.upstreams) ? b.upstreams.filter((u): u is string => typeof u === `string`) : []), ...scoped])].sort()
}
