// @vitest-environment node
import { existsSync, readdirSync, readFileSync } from "node:fs"
import { createRequire } from "node:module"
import { dirname, join, relative } from "node:path"
import { pathToFileURL } from "node:url"
import { describe, expect, it } from "vitest"

// #EXP-2422: what a route file keeps after code splitting (its options:
// validateSearch, beforeLoad, loader, head, plus every export) is in the
// route tree, and the route tree is in the entry chunk EVERY page loads,
// /auth/login and share links included. A route option that imports a
// component module pulls that component's whole closure into it (one
// `validateChatSearch` from chat-screen.tsx put the session body, the
// markdown renderer and tiptap on every page). So:
//  1. what the splitter leaves in a route file never reaches
//     `src/components/` (statically; `lazy`/`import()` are fine): search
//     validators and loaders live in `lib/`;
//  2. a route file exports `Route` and types only (an exported component
//     can't be split; it belongs in `components/`).
// The check runs TanStack's own splitter on each file (the default
// groupings the build uses), then walks the static imports through `src/`.

const SRC = import.meta.dirname
const ROUTES = join(SRC, `routes`)

// The one component the root may import: the shell outlet, whose chrome is
// `lazy()` (its static imports are still walked).
const ALLOWED: Record<string, string[]> = {
  "__root.tsx": [`components/team/app-shell-outlet.tsx`],
}

const GROUPINGS = [[`component`], [`errorComponent`], [`notFoundComponent`]]

type Compilers = {
  computeSharedBindings: (opts: object) => Set<string>
  compileCodeSplitReferenceRoute: (opts: object) => { code: string } | null
}

async function loadCompilers(): Promise<Compilers> {
  const require = createRequire(import.meta.url)
  // The package exports no deep path: go from its entry to the compiler
  // the build's splitter runs.
  const entry = require.resolve(`@tanstack/router-plugin`)
  const pkg = entry.slice(0, entry.lastIndexOf(`/dist/`))
  return (await import(pathToFileURL(join(pkg, `dist/esm/core/code-splitter/compilers.js`)).href)) as Compilers
}

function routeFiles(dir: string, out: string[] = []): string[] {
  for (const entry of readdirSync(dir, { withFileTypes: true })) {
    // `-` = not a route (helpers, tests); `api/` = server handlers.
    if (entry.name.startsWith(`-`)) continue
    const path = join(dir, entry.name)
    if (entry.isDirectory()) {
      if (relative(ROUTES, path) !== `api`) routeFiles(path, out)
    } else if (/\.tsx?$/.test(entry.name) && !/\.test\.tsx?$/.test(entry.name)) {
      out.push(path)
    }
  }
  return out
}

/** The value imports of a module (type-only ones and `import()` skipped). */
function staticImports(code: string): string[] {
  const out: string[] = []
  for (const m of code.matchAll(/^\s*(import|export)\s+(type\s+)?([^;]*?)\s+from\s*["']([^"']+)["']/gm)) {
    if (m[2]) continue
    const clause = m[3]
    const braces = /^\{([\s\S]*)\}$/.exec(clause.trim())
    if (braces) {
      const names = braces[1].split(`,`).map((n) => n.trim()).filter(Boolean)
      if (names.length > 0 && names.every((n) => n.startsWith(`type `))) continue
    }
    out.push(m[4])
  }
  for (const m of code.matchAll(/^\s*import\s*["']([^"']+)["']/gm)) out.push(m[1])
  return out
}

function resolveLocal(spec: string, from: string): string | null {
  let base: string
  if (spec.startsWith(`@/`)) base = join(SRC, spec.slice(2))
  else if (spec.startsWith(`.`)) base = join(dirname(from), spec)
  else return null
  for (const ext of [`.ts`, `.tsx`, `/index.ts`, `/index.tsx`, ``]) {
    const path = base + ext
    if (existsSync(path) && /\.tsx?$/.test(path)) return path
  }
  return null
}

const isRouteFile = (path: string) => {
  const rel = relative(ROUTES, path)
  return !rel.startsWith(`..`) && !rel.split(`/`).some((part) => part.startsWith(`-`)) && !/\.test\.tsx?$/.test(rel)
}

/** The `components/` modules a route file's kept part reaches, each with
 *  the module that imported it. */
function componentReach(file: string, kept: string): string[] {
  const allowed = new Set(ALLOWED[relative(ROUTES, file)] ?? [])
  const hits: string[] = []
  const seen = new Set<string>()
  const queue: [string, string][] = staticImports(kept).flatMap((spec) => {
    const path = resolveLocal(spec, file)
    return path ? [[path, relative(SRC, file)] as [string, string]] : []
  })
  while (queue.length > 0) {
    const [path, via] = queue.pop()!
    if (seen.has(path)) continue
    seen.add(path)
    const rel = relative(SRC, path)
    // Another route file is checked on its own.
    if (isRouteFile(path)) continue
    if (rel.startsWith(`components/`) && !allowed.has(rel)) {
      hits.push(`${rel} (imported by ${via})`)
      continue
    }
    for (const spec of staticImports(readFileSync(path, `utf8`))) {
      const next = resolveLocal(spec, path)
      if (next) queue.push([next, rel])
    }
  }
  return hits.sort()
}

describe(`route options import no components (#EXP-2422)`, () => {
  it(`keeps components/ out of what a route file keeps after splitting`, async () => {
    const compilers = await loadCompilers()
    const files = routeFiles(ROUTES)
    expect(files.length).toBeGreaterThan(100)
    const found: Record<string, string[]> = {}
    for (const file of files) {
      const code = readFileSync(file, `utf8`)
      const shared = compilers.computeSharedBindings({ code, filename: file, codeSplitGroupings: GROUPINGS })
      const kept =
        compilers.compileCodeSplitReferenceRoute({
          code,
          codeSplitGroupings: GROUPINGS,
          targetFramework: `react`,
          filename: file,
          id: file,
          isProduction: true,
          addHmr: false,
          sharedBindings: shared.size > 0 ? shared : undefined,
        })?.code ?? code
      const hits = componentReach(file, kept)
      if (hits.length > 0) found[relative(ROUTES, file)] = hits
    }
    expect(found).toEqual({})
  })

  it(`exports only Route and types from a route file`, () => {
    const found: Record<string, string[]> = {}
    for (const file of routeFiles(ROUTES)) {
      const exported = [...readFileSync(file, `utf8`).matchAll(/^export\s+(?!const Route\b|type\b|interface\b)(.*)$/gm)].map((m) => m[1])
      if (exported.length > 0) found[relative(ROUTES, file)] = exported
    }
    expect(found).toEqual({})
  })

  it(`reads value imports, not type-only ones`, () => {
    expect(
      staticImports(
        [
          `import { a, type B } from "@/x"`,
          `import type { C } from "@/y"`,
          `import { type D } from "@/z"`,
          `export { e } from "./e"`,
          `import "./side"`,
          `const f = () => import("@/lazy")`,
        ].join(`\n`)
      )
    ).toEqual([`@/x`, `./e`, `./side`])
  })
})
