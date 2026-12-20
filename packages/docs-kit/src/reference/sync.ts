/* Reference pages are GENERATED from repo markdown (the single source of
   truth; edit the source, never the copy). Every list (one file per area:
   the SDK's in this package's src/reference/, each site's own in its
   scripts/reference/) names its sources; each becomes <content>/<slug>.gen.md
   (gitignored) with frontmatter, its H1 dropped and repo-relative links
   pointing at GitHub. A site's `sync` script runs syncReference before
   `astro dev` and `astro build`. */
import { mkdirSync, readFileSync, readdirSync, rmSync, writeFileSync } from "node:fs"
import { dirname, join, posix, resolve } from "node:path"

const REPO = resolve(import.meta.dir, `../../../..`)
/** This package's content root: the SDK's pages, shared by both sites. */
export const SHARED_CONTENT = resolve(import.meta.dir, `../../content`)
const BLOB = `https://github.com/Niach/exponential/blob/master/`

export interface ReferenceSource {
  /** Repo-relative markdown file. */
  source: string
  /** The page's URL path without slashes, e.g. `docs/sdk/motion/reference`. */
  slug: string
  title: string
  description: string
  /** Optional transform of the markdown body (e.g. cut internal sections). */
  transform?: (markdown: string) => string
}

/** A page a list builds itself (e.g. one per genUI component, from JSON):
 *  `file` is relative to src/content/docs and ends in `.gen.md` or `.gen.mdx`. */
export interface GeneratedPage {
  file: string
  content: string
}

/** The source minus its H1, with repo-relative links made absolute. */
export function toPage(entry: ReferenceSource, markdown: string): string {
  let body = markdown.replace(/^# .*\n+/, ``)
  if (entry.transform) body = entry.transform(body)
  const dir = posix.dirname(entry.source)
  const linked = body.replace(/\]\((?!https?:|#|mailto:|\/)([^)\s]+)\)/g, (_, href: string) => `](${BLOB}${posix.normalize(posix.join(dir, href))})`)
  const front = [
    `---`,
    `title: ${JSON.stringify(entry.title)}`,
    `description: ${JSON.stringify(entry.description)}`,
    `slug: ${entry.slug}`,
    `source: ${entry.source}`,
    `editUrl: ${BLOB.replace(`/blob/`, `/edit/`)}${entry.source}`,
    `---`,
    ``,
    ``,
  ]
  return front.join(`\n`) + linked
}

function generated(dir: string): string[] {
  return readdirSync(dir, { withFileTypes: true }).flatMap((e) => {
    const path = join(dir, e.name)
    if (e.isDirectory()) return generated(path)
    return /\.gen\.mdx?$/.test(e.name) ? [path] : []
  })
}

/** Starlight's (github-slugger's) heading id. */
export const headingSlug = (heading: string) =>
  heading
    .trim()
    .toLowerCase()
    .replace(/[^\p{L}\p{N}\s_-]/gu, ``)
    .replace(/\s/g, `-`)

/** `## N. Title` sections of a markdown file, by number. */
export function sections(markdown: string, level = 2): { heading: string; body: string }[] {
  const marker = `${`#`.repeat(level)} `
  const parts = markdown.split(new RegExp(`^(?=${marker})`, `m`)).filter((p) => p.startsWith(marker))
  return parts.map((part) => {
    const [first, ...rest] = part.split(`\n`)
    return { heading: first!.slice(marker.length), body: rest.join(`\n`) }
  })
}

/** Writes every list in `listsDir` (`REFERENCE` and `PAGES` exports) under
 *  `contentDir`, after removing the generated pages already there. */
export async function syncReference(listsDir: string, contentDir: string) {
  for (const file of generated(contentDir)) rmSync(file)
  const lists = readdirSync(listsDir).filter((f) => f.endsWith(`.ts`) && !f.endsWith(`.test.ts`) && f !== `sync.ts`)
  for (const list of lists) {
    const { REFERENCE = [], PAGES = [] } = (await import(join(listsDir, list))) as { REFERENCE?: ReferenceSource[]; PAGES?: GeneratedPage[] }
    for (const entry of REFERENCE) {
      const out = join(contentDir, `${entry.slug}.gen.md`)
      mkdirSync(dirname(out), { recursive: true })
      writeFileSync(out, toPage(entry, readFileSync(join(REPO, entry.source), `utf8`)))
      console.log(`reference: ${entry.source} → /${entry.slug}/`)
    }
    for (const page of PAGES) {
      const out = join(contentDir, page.file)
      mkdirSync(dirname(out), { recursive: true })
      writeFileSync(out, page.content)
    }
    if (PAGES.length) console.log(`reference: ${PAGES.length} generated page(s) from ${list}`)
  }
}

/** The SDK's pages (this package's lists) into the shared content root. */
export const syncSdkReference = () => syncReference(import.meta.dir, SHARED_CONTENT)
