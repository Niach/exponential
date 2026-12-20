import { describe, expect, test } from "bun:test"
import { mkdirSync, mkdtempSync, writeFileSync, existsSync } from "node:fs"
import { tmpdir } from "node:os"
import { join } from "node:path"
import { rebase } from "../src/integrations/arc-serve.ts"

describe(`arc-serve's rebase`, () => {
  const out = mkdtempSync(join(tmpdir(), `arc-docs-`))
  mkdirSync(join(out, `build`), { recursive: true })
  writeFileSync(join(out, `build/index.html`), ``)
  const copied = new Set<string>()

  test(`a page of this site stays`, () => {
    expect(rebase(`/docs/build/#taps`, out, copied)).toBe(`/docs/build/#taps`)
    expect(rebase(`/docs/_astro/x.js`, out, copied)).toBe(`/docs/_astro/x.js`)
  })
  test(`a docs page only exponential.at has goes there`, () => {
    expect(rebase(`/docs/using/sessions/`, out, copied)).toBe(`https://exponential.at/docs/using/sessions/`)
  })
  test(`a shot moves under /docs`, () => {
    expect(rebase(`/shots/eui-button/web.webp`, out, copied)).toBe(`/docs/shots/eui-button/web.webp`)
  })
  test(`a picture from exponential.at's public/ is copied in`, () => {
    expect(rebase(`/logo-light.svg`, out, copied)).toBe(`/docs/exp/logo-light.svg`)
    expect(existsSync(join(out, `exp/logo-light.svg`))).toBe(true)
  })
  test(`any other site page goes to exponential.at`, () => {
    expect(rebase(`/pricing/`, out, copied)).toBe(`https://exponential.at/pricing/`)
  })
})
