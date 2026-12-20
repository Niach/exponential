/* Runs before `astro dev` and `astro build`: the SDK's generated pages into
   the shared content (@exp/docs-kit), then this site's own lists
   (scripts/reference/, one file per area) into src/content/docs. */
import { join, resolve } from "node:path"
import { syncReference, syncSdkReference } from "@exp/docs-kit/reference/sync.ts"

export type { GeneratedPage, ReferenceSource } from "@exp/docs-kit/reference/sync.ts"

const SITE = resolve(import.meta.dir, `..`)

if (import.meta.main) {
  await syncSdkReference()
  await syncReference(join(SITE, `scripts/reference`), join(SITE, `src/content/docs`))
}
