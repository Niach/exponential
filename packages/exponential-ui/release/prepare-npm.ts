#!/usr/bin/env bun
// VAPP-91: stages the SDK's npm packages for publishing. The workspace
// package.json files stay `"private": true` with `main` on the TS sources
// (the monorepo consumes the sources); this writes, per package, a staging
// directory with the built `dist/`, the data folders, LICENSE + NOTICE and a
// PUBLISHABLE package.json (version from the tag, `private` dropped, entry
// points on dist/, `workspace:*` pinned to the release version).
//
//   bun packages/exponential-ui/release/prepare-npm.ts <version> <outDir>
//   → <outDir>/ui, <outDir>/ui-react, <outDir>/ui-solid, <outDir>/ui-element   (then `npm publish` / `npm pack` there)

import { cpSync, existsSync, mkdirSync, readFileSync, rmSync, writeFileSync } from "node:fs"
import { join, resolve } from "node:path"
import { buildNpm } from "./build-npm"

const repo = resolve(import.meta.dir, `..`, `..`, `..`)

interface Spec {
  dir: string
  out: string
  files: string[]
  exports: Record<string, unknown>
}

const SPECS: Spec[] = [
  {
    dir: `packages/exponential-ui`,
    out: `ui`,
    files: [`dist`, `catalog`, `fixtures`, `themes`, `docs`, `vendor`, `generated`, `conformance`, `fonts`, `README.md`],
    exports: {
      ".": { types: `./dist/types/src/index.d.ts`, import: `./dist/index.js`, default: `./dist/index.js` },
      "./prompt": { types: `./dist/types/src/entries/prompt.d.ts`, import: `./dist/entries/prompt.js`, default: `./dist/entries/prompt.js` },
      "./schema": { types: `./dist/types/src/entries/schema.d.ts`, import: `./dist/entries/schema.js`, default: `./dist/entries/schema.js` },
      "./conformance": { types: `./dist/types/src/conformance.d.ts`, import: `./dist/conformance.js`, default: `./dist/conformance.js` },
      "./host": { types: `./dist/types/src/host/index.d.ts`, import: `./dist/host/index.js`, default: `./dist/host/index.js` },
      "./host/query": { types: `./dist/types/src/host/query.d.ts`, import: `./dist/host/query.js`, default: `./dist/host/query.js` },
      "./host/package7": { types: `./dist/types/src/host/package7.d.ts`, import: `./dist/host/package7.js`, default: `./dist/host/package7.js` },
      "./web": { types: `./dist/types/src/web/index.d.ts`, import: `./dist/web/index.js`, default: `./dist/web/index.js` },
      "./web/motion": { types: `./dist/types/src/web/motion.d.ts`, import: `./dist/web/motion.js`, default: `./dist/web/motion.js` },
      "./web/primitives": { types: `./dist/types/src/web/primitives/index.d.ts`, import: `./dist/web/primitives/index.js`, default: `./dist/web/primitives/index.js` },
      "./express": { types: `./dist/types/src/express/index.d.ts`, import: `./dist/express/index.js`, default: `./dist/express/index.js` },
      "./catalog/*": `./catalog/*`,
      "./fixtures/*": `./fixtures/*`,
      "./docs/*": `./docs/*`,
      "./vendor/*": `./vendor/*`,
      "./themes/*": `./themes/*`,
      "./generated/*": `./generated/*`,
      "./conformance/*": `./conformance/*`,
      // Inter Symbols (the key-symbol fallback, inlined in the theme sheet too) + its OFL.
      "./fonts/*": `./fonts/*`,
      "./package.json": `./package.json`,
    },
  },
  {
    dir: `packages/exponential-ui-react`,
    out: `ui-react`,
    files: [`dist`, `README.md`],
    exports: {
      ".": { types: `./dist/types/index.d.ts`, import: `./dist/index.js`, default: `./dist/index.js` },
      "./primitives": { types: `./dist/types/primitives/index.d.ts`, import: `./dist/primitives/index.js`, default: `./dist/primitives/index.js` },
      "./styles.css": `./dist/exponential-ui-react.css`,
      "./package.json": `./package.json`,
    },
  },
  {
    // FEED-128: compiled Solid (DOM) JS; the surface injects the compiled
    // theme + node sheet itself. FEED-131: the primitives + their stylesheet,
    // byte-identical to ui-react's.
    dir: `packages/exponential-ui-solid`,
    out: `ui-solid`,
    files: [`dist`, `README.md`],
    exports: {
      ".": { types: `./dist/types/index.d.ts`, import: `./dist/index.js`, default: `./dist/index.js` },
      "./primitives": { types: `./dist/types/primitives/index.d.ts`, import: `./dist/primitives.js`, default: `./dist/primitives.js` },
      "./styles.css": `./dist/exponential-ui-solid.css`,
      "./package.json": `./package.json`,
    },
  },
  {
    // FEED-130: <exponential-surface> = the Solid painter in a custom
    // element. `./define` registers it (a side effect); `./standalone` = ONE
    // self-contained ESM file for pages without a bundler.
    dir: `packages/exponential-ui-element`,
    out: `ui-element`,
    files: [`dist`, `README.md`],
    exports: {
      ".": { types: `./dist/types/index.d.ts`, import: `./dist/index.js`, default: `./dist/index.js` },
      "./define": { types: `./dist/types/define.d.ts`, import: `./dist/define.js`, default: `./dist/define.js` },
      "./standalone": `./dist/standalone.js`,
      "./package.json": `./package.json`,
    },
  },
]

/** `sideEffects` per staged package: the stylesheet, the element's registering entries, else none. */
const SIDE_EFFECTS: Record<string, string[]> = {
  "ui-react": [`*.css`],
  "ui-solid": [`*.css`],
  "ui-element": [`./dist/define.js`, `./dist/standalone.js`],
}

export async function prepareNpm(version: string, outDir: string): Promise<string[]> {
  if (!/^\d+\.\d+\.\d+(-[0-9A-Za-z.-]+)?$/.test(version)) throw new Error(`not a semver version: ${version}`)
  const staged: string[] = []
  for (const spec of SPECS) {
    const dir = join(repo, spec.dir)
    await buildNpm(dir)
    const target = join(outDir, spec.out)
    rmSync(target, { recursive: true, force: true })
    mkdirSync(target, { recursive: true })
    for (const f of spec.files) if (existsSync(join(dir, f))) cpSync(join(dir, f), join(target, f), { recursive: true, filter: (p) => !p.endsWith(`.test.ts`) && !p.includes(`/node_modules`) && !p.includes(`/conformance/fonts/`) && !p.endsWith(`/conformance/fonts`) })
    cpSync(join(repo, `LICENSE`), join(target, `LICENSE`))
    cpSync(join(repo, `NOTICE`), join(target, `NOTICE`))
    const pkg = JSON.parse(readFileSync(join(dir, `package.json`), `utf8`)) as Record<string, unknown> & { dependencies?: Record<string, string> }
    const deps = Object.fromEntries(Object.entries(pkg.dependencies ?? {}).map(([k, v]) => [k, v.startsWith(`workspace:`) ? `^${version}` : v]))
    const out: Record<string, unknown> = {
      name: pkg.name,
      version,
      description: pkg.description,
      license: `Apache-2.0`,
      homepage: `https://exponential.at/ui/`,
      repository: { type: `git`, url: `git+https://github.com/Niach/exponential.git`, directory: spec.dir },
      keywords: [`a2ui`, `generative-ui`, `exponential-ui`],
      type: `module`,
      main: `./dist/index.js`,
      module: `./dist/index.js`,
      types: (spec.exports[`.`] as { types: string }).types,
      exports: spec.exports,
      files: [...spec.files, `LICENSE`, `NOTICE`],
      sideEffects: SIDE_EFFECTS[spec.out] ?? false,
      ...(Object.keys(deps).length ? { dependencies: deps } : {}),
      ...(pkg.peerDependencies ? { peerDependencies: pkg.peerDependencies } : {}),
      publishConfig: { access: `public`, provenance: true },
    }
    writeFileSync(join(target, `package.json`), `${JSON.stringify(out, null, 2)}\n`)
    staged.push(target)
    console.log(`staged ${pkg.name}@${version} → ${target}`)
  }
  return staged
}

if (import.meta.main) {
  const [version, outDir] = process.argv.slice(2)
  if (!version || !outDir) {
    console.error(`usage: prepare-npm.ts <version> <outDir>`)
    process.exit(2)
  }
  await prepareNpm(version, resolve(outDir))
}
