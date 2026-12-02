// VAPP-234 (fixtures/app-templates.json): the template gallery's files,
// bundled into the server (never the browser: only `apps.importTemplate`
// imports this module). A template imports only when its signature verifies
// against the PINNED signer; then `templateImportFile` is imported exactly
// like an `.app.json` file.

import { APP_TEMPLATES_SIGNER, templateImportFile } from "@exp/domain-contract/app-templates"
import { verifyPackageFile } from "@exponential_app/eui"
import { verifyEnvelope } from "@exponential_app/eui/host/package7"
import crm7 from "../../../../../samples/apps/v7/crm/package.json" with { type: "json" }
import standup7 from "../../../../../samples/apps/v7/standup/package.json" with { type: "json" }
import timeTracker7 from "../../../../../samples/apps/v7/time-tracker/package.json" with { type: "json" }
import leavePlanner7 from "../../../../../samples/apps/v7/leave-planner/package.json" with { type: "json" }
import crm from "../../../../../samples/apps/crm.app.json" with { type: "json" }
import standup from "../../../../../samples/apps/standup.app.json" with { type: "json" }
import timeTracker from "../../../../../samples/apps/time-tracker.app.json" with { type: "json" }
import leavePlanner from "../../../../../samples/apps/leave-planner.app.json" with { type: "json" }

const FILES: Record<string, unknown> = { "time-tracker": timeTracker, crm, standup, "leave-planner": leavePlanner }
/** #VAPP-324: the gallery's format 7 envelopes (samples/apps/v7, signed by
 *  the same pinned signer): what a template imports as its v1. */
const ENVELOPES: Record<string, unknown> = { "time-tracker": timeTracker7, crm: crm7, standup: standup7, "leave-planner": leavePlanner7 }

/** The text `apps.import` takes for template `id`, or why it cannot be
 *  imported (an unknown id, a signature that does not verify against the
 *  pinned key). */
export async function templateImportText(id: string, includeRecords: boolean): Promise<{ text: string; envelope: Record<string, unknown> } | { error: string }> {
  const file = Object.hasOwn(FILES, id) ? FILES[id] : undefined
  if (!file || typeof file !== `object`) return { error: `There is no template "${id}"` }
  const verified = await verifyPackageFile(file)
  if (verified.status !== `valid` || verified.author.key !== APP_TEMPLATES_SIGNER.key) return { error: `The template "${id}" is not signed by ${APP_TEMPLATES_SIGNER.name}` }
  const envelope = ENVELOPES[id] as Record<string, unknown> | undefined
  const signed = envelope ? await verifyEnvelope(envelope) : null
  if (!envelope || signed?.status !== `valid` || `ed25519:${signed.key}` !== APP_TEMPLATES_SIGNER.key) return { error: `The template "${id}" is not signed by ${APP_TEMPLATES_SIGNER.name}` }
  // The format 6 file still carries the identity and the sample records.
  return { text: JSON.stringify(templateImportFile(file as Record<string, unknown>, includeRecords)), envelope }
}
