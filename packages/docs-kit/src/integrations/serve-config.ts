/* dist/serve.json for the static server: the site's serve.base.json headers
   with the CSP's script-src listing the sha256 of every inline script Astro
   and Starlight emit (theme, islands), plus the site's 301s.
   'wasm-unsafe-eval' lets Motion's engine instantiate (the old site's
   blank Motion tiles: the CSP refused WebAssembly). */
import type { AstroIntegration } from "astro"
import { createHash } from "node:crypto"
import { readFileSync, readdirSync, statSync, writeFileSync } from "node:fs"
import { join } from "node:path"
import { fileURLToPath } from "node:url"

const INLINE = /<script(?![^>]*\bsrc=)[^>]*>([\s\S]*?)<\/script>/g

function htmlFiles(dir: string): string[] {
  return readdirSync(dir).flatMap((name) => {
    const path = join(dir, name)
    if (statSync(path).isDirectory()) return htmlFiles(path)
    return name.endsWith(`.html`) ? [path] : []
  })
}

/** `base`: the path of the site's serve.base.json; `redirects`: source → destination. */
export function serveConfig({ base: baseFile, redirects }: { base: string; redirects: Record<string, string> }): AstroIntegration {
  return {
    name: `exp-serve-config`,
    hooks: {
      "astro:build:done": ({ dir, logger }) => {
        const out = fileURLToPath(dir)
        const hashes = new Set<string>()
        for (const file of htmlFiles(out)) {
          for (const m of readFileSync(file, `utf8`).matchAll(INLINE)) {
            if (/type="application\/(?:ld\+)?json"/.test(m[0])) continue
            if (!m[1]!.trim()) continue
            hashes.add(`'sha256-${createHash(`sha256`).update(m[1]!).digest(`base64`)}'`)
          }
        }
        const base = readFileSync(baseFile, `utf8`).replace(`{{SCRIPT_HASHES}}`, [...hashes].sort().join(` `))
        const config = JSON.parse(base) as { $comment?: string; redirects: { source: string; destination: string; type: number }[] }
        delete config.$comment
        config.redirects = Object.entries(redirects).map(([source, destination]) => ({ source, destination, type: 301 }))
        writeFileSync(join(out, `serve.json`), `${JSON.stringify(config, null, 2)}\n`)
        logger.info(`serve.json: ${hashes.size} inline script hashes, ${config.redirects.length} redirects`)
      },
    },
  }
}
