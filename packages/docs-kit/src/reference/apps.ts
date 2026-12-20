import { readFileSync } from "node:fs"
import { join, resolve } from "node:path"
import { headingSlug, sections, type ReferenceSource } from "./sync.ts"

/* The SDK's Apps module: the package reference, generated from the format
   doc plus the spec's limits. Links to site pages are written as
   <a href="/…"> because sync rewrites every relative markdown link to GitHub. */

const REPO = resolve(import.meta.dir, `../../../..`)
const read = (path: string) => readFileSync(join(REPO, path), `utf8`)
const link = (href: string, text: string) => `<a href="${href}">${text}</a>`

function eappsLimits(): string {
  const limits = sections(read(`docs/spec/apps.md`)).find((s) => /Performance limits/.test(s.heading))
  if (!limits) throw new Error(`docs/spec/apps.md lost its "Performance limits" section`)
  return [
    `## Limits`,
    ``,
    `From ${link(`/docs/reference/spec/apps/#${headingSlug(limits.heading)}`, `the Apps spec`)} (✅ = enforced today, 🆕 = planned).`,
    limits.body.trimEnd(),
    ``,
  ].join(`\n`)
}

export const REFERENCE: ReferenceSource[] = [
  {
    source: `packages/exponential-ui/docs/package-format.md`,
    slug: `docs/sdk/apps/reference`,
    title: `Package reference`,
    description: `The Apps package format in full: versions, records, expressions, actions, tests, tools, exposes, extensions, the file, and the limits.`,
    transform: (md) => `${md.trimEnd()}\n\n${eappsLimits()}`,
  },
]
