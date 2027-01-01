/* The built docs made fit for agentremotecontrols.com, after the build:
   - Its CSP allows no inline script (arc-os web/site/deploy/Caddyfile), so
     every inline script Astro and Starlight emit moves into a file under
     /docs/_astro/ (same order, same type; JSON data blocks stay).
   - Everything lives under /docs. The kit's pages (the SDK) also link to
     exponential.at's own pages and pictures: a picture from shots/ or from
     exponential.at's public/ is copied in (/docs/shots/, /docs/exp/), a link
     to a page this site doesn't have goes to exponential.at. */
import type { AstroIntegration } from "astro"
import { createHash } from "node:crypto"
import { copyFileSync, existsSync, mkdirSync, readFileSync, readdirSync, statSync, writeFileSync } from "node:fs"
import { dirname, join, resolve } from "node:path"
import { fileURLToPath } from "node:url"

const BASE = `/docs`
const EXP = `https://exponential.at`
const EXP_PUBLIC = resolve(dirname(fileURLToPath(import.meta.url)), `../../../site/public`)
const INLINE = /<script(?![^>]*\bsrc=)([^>]*)>([\s\S]*?)<\/script>/g
const DATA = /type="application\/(?:ld\+)?json"/
const URL_ATTR = /\b(href|src)="(\/[^"]*)"/g

function htmlFiles(dir: string): string[] {
  return readdirSync(dir).flatMap((name) => {
    const path = join(dir, name)
    if (statSync(path).isDirectory()) return htmlFiles(path)
    return name.endsWith(`.html`) ? [path] : []
  })
}

/** Where a root-absolute URL of a built page points on this site. */
export function rebase(url: string, out: string, copied: Set<string>): string {
  const [path, rest = ``] = url.split(/(?=[?#])/, 2)
  if (path === BASE || path!.startsWith(`${BASE}/`)) {
    const inner = path!.slice(BASE.length) || `/`
    const page = inner.endsWith(`/`) ? join(out, inner, `index.html`) : join(out, inner)
    return existsSync(page) || /\.[a-z0-9]+$/i.test(inner) ? url : `${EXP}${url}`
  }
  if (/^\/shots\/[a-z0-9-]+\/[a-z0-9-]+\.webp$/.test(path!)) return `${BASE}${url}`
  const asset = join(EXP_PUBLIC, path!)
  if (/\.[a-z0-9]+$/i.test(path!) && existsSync(asset) && statSync(asset).isFile()) {
    if (!copied.has(path!)) {
      mkdirSync(dirname(join(out, `exp`, path!)), { recursive: true })
      copyFileSync(asset, join(out, `exp`, path!))
      copied.add(path!)
    }
    return `${BASE}/exp${path}${rest}`
  }
  return `${EXP}${url}`
}

export function arcServe(): AstroIntegration {
  return {
    name: `arc-serve`,
    hooks: {
      "astro:build:done": ({ dir, logger }) => {
        const out = fileURLToPath(dir)
        const scripts = new Set<string>()
        const copied = new Set<string>()
        let links = 0
        mkdirSync(join(out, `_astro`), { recursive: true })
        for (const file of htmlFiles(out)) {
          const html = readFileSync(file, `utf8`)
          const next = html
            .replace(INLINE, (all, attrs: string, body: string) => {
              if (DATA.test(attrs) || !body.trim()) return all
              const name = `inline.${createHash(`sha256`).update(body).digest(`hex`).slice(0, 12)}.js`
              if (!scripts.has(name)) writeFileSync(join(out, `_astro`, name), body)
              scripts.add(name)
              return `<script${attrs} src="${BASE}/_astro/${name}"></script>`
            })
            .replace(URL_ATTR, (all, attr: string, url: string) => {
              const to = rebase(url, out, copied)
              if (to === url) return all
              links++
              return `${attr}="${to}"`
            })
          if (next !== html) writeFileSync(file, next)
        }
        logger.info(`${scripts.size} inline scripts moved to files, ${links} links rebased, ${copied.size} exponential.at pictures copied`)
      },
    },
  }
}
