/* Runs before `astro dev` and `astro build`: the SDK's generated pages into
   the shared content (@exp/docs-kit, the same as exponential.at's), then
   this site's own lists (scripts/reference/) into src/content/docs. */
import { readFileSync, writeFileSync } from "node:fs"
import { join, resolve } from "node:path"
import { syncReference, syncSdkReference } from "@exp/docs-kit/reference/sync.ts"

const SITE = resolve(import.meta.dir, `..`)

if (import.meta.main) {
  await syncSdkReference()
  await syncReference(join(SITE, `scripts/reference`), join(SITE, `src/content/docs`))
  // The ARC docs have no edit links: the generated pages lose theirs.
  for (const page of [`build/reference.gen.md`]) {
    const file = join(SITE, `src/content/docs`, page)
    writeFileSync(file, readFileSync(file, `utf8`).replace(/^editUrl: .*\n/m, ``))
  }
}
