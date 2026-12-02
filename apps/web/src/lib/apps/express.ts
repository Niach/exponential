// #VAPP-324: the format 7 flag day on the server (docs/spec/apps-flag-day.md).
// An app's versions are App Express envelopes (`{format: "exponential-app",
// version: 7, kind: "app", …}`, docs/spec/apps.md Part I A3), stored in
// `app_versions` with their content address (`package_hash`) and served on
// `apps.express` / `apps.express_draft`. A format 6 package is refused on
// every write; the frozen `apps.package` stays for clients older than the
// cutover.

import { TRPCError } from "@trpc/server"
import { checkEnvelope, envelopeHash, verifyEnvelope } from "@exponential_app/eui/host/package7"
import { hostView } from "@exp/eengine/express-host"
import { APP_PACKAGE_MAX_BYTES } from "@exp/domain-contract/apps"

export type ExpressEnvelope = Record<string, unknown> & { format: `exponential-app`; version: 7; id: string; hash: string }

const isObject = (v: unknown): v is Record<string, unknown> => !!v && typeof v === `object` && !Array.isArray(v)

/** An App Express envelope (any version) rather than a format 6 package. */
export const isExpressEnvelope = (pkg: unknown): boolean => isObject(pkg) && pkg.format === `exponential-app`

/** The refusal of a format 6 package after the flag day. */
export const FORMAT6_RETIRED = `Format 6 packages are retired (format 7 flag day, #VAPP-324): send an App Express envelope {format: "exponential-app", version: 7, kind: "app", id, packageVersion, engine: 1, name, body} (docs/spec/apps.md Part I)`

/** What is wrong with a format 7 package, or null. */
export async function expressIssue(pkg: unknown): Promise<string | null> {
  if (!isExpressEnvelope(pkg)) return FORMAT6_RETIRED
  const bytes = new TextEncoder().encode(JSON.stringify(pkg)).byteLength
  if (bytes > APP_PACKAGE_MAX_BYTES) return `package is ${bytes} bytes; the cap is ${APP_PACKAGE_MAX_BYTES}: simplify it`
  const check = checkEnvelope(pkg)
  if (`refused` in check) return `package is refused: ${check.refused}${check.detail ? ` (${check.detail})` : ``}`
  const view = hostView(pkg)
  if (`refused` in view) return `package is refused: ${view.refused} (an app's versions are kind "app")`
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

/** The screens' package of an envelope (null = not a loadable format 7 app). */
export function expressView(pkg: unknown): Record<string, unknown> | null {
  if (!pkg) return null
  const view = hostView(pkg)
  return `ok` in view ? view.view : null
}
