/* The docs collection of a site built on the kit: Starlight's own loader
   for the site's src/content/docs plus the SDK's pages from this package's
   content/ (one source, rendered by both sites). Each half sees only its
   own entries in the store, so neither removes the other's as "untouched".
   `underDocsBase`: the site runs under Starlight's `base: "/docs"` (the ARC
   docs), so the shared ids drop their leading `docs/` (exponential.at keeps
   `docs/sdk/…`, as before). */
import { docsLoader } from "@astrojs/starlight/loaders"
import type { Loader, LoaderContext } from "astro/loaders"
import { glob } from "astro/loaders"
import { relative } from "node:path"
import { fileURLToPath } from "node:url"

const CONTENT = fileURLToPath(new URL(`../../content/`, import.meta.url))
const PATTERN = `**/[^_]*.{md,mdx}`

/** The store as one half sees it: only the entries whose file is (or is not) shared. */
function scoped(store: LoaderContext[`store`], shared: boolean): LoaderContext[`store`] {
  const mine = (id: string) => (store.get(id)?.filePath?.includes(`docs-kit/content/`) ?? false) === shared
  return new Proxy(store, {
    get(target, key, receiver) {
      if (key === `keys`) return () => target.keys().filter(mine)
      if (key === `entries`) return () => target.entries().filter(([id]) => mine(id))
      if (key === `values`) return () => target.values().filter((e) => mine(e.id))
      const value = Reflect.get(target, key, receiver)
      return typeof value === `function` ? value.bind(target) : value
    },
  })
}

/** A path id as Astro makes it: no extension, no trailing `/index`. */
const pathId = (entry: string) => entry.replace(/\.(md|mdx)$/, ``).replace(/(^|\/)index$/, ``).toLowerCase()

export function docsKitLoader({ underDocsBase = false }: { underDocsBase?: boolean } = {}): Loader {
  return {
    name: `exp-docs-kit-loader`,
    load: async (context) => {
      await docsLoader().load({ ...context, store: scoped(context.store, false) })
      const root = fileURLToPath(context.config.root)
      const shared = underDocsBase
        ? glob({
            base: relative(root, `${CONTENT}docs`),
            pattern: PATTERN,
            generateId: ({ entry, data }) => (typeof data.slug === `string` ? data.slug : pathId(entry)).replace(/^docs\//, ``),
          })
        : glob({ base: relative(root, CONTENT), pattern: PATTERN })
      await shared.load({ ...context, store: scoped(context.store, true) })
    },
  }
}

/** Starlight's `markdown.processedDirs` entry for the shared pages (relative
 *  to a site in apps/), so its heading links, asides and code attributes
 *  apply to them as to the site's own. */
export const SHARED_CONTENT_DIR = `../../packages/docs-kit/content/`
