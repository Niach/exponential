import { readdirSync, readFileSync, existsSync } from "node:fs"
import { join } from "node:path"
import { describe, expect, it } from "vitest"
import { appRowIconFill, boardIconOfGlyph } from "./app-icon"

const V7 = join(__dirname, `..`, `..`, `..`, `..`, `..`, `samples/apps/v7`)

describe(`#VAPP-334: a format 7 envelope's glyph → the row's curated icon`, () => {
  it.each([
    [`ui-clock`, `clock`],
    [`ui-team`, `users`],
    [`ui-organization`, `building`],
    [`ui-due-date`, `calendar`],
    [`ui-photos`, `image`],
    [`file-text`, `file-text`],
    [`clock`, `clock`],
  ])(`%s draws as %s`, (glyph, icon) => expect(boardIconOfGlyph(glyph)).toBe(icon))

  it(`an unknown glyph or none fits nothing`, () => {
    expect(boardIconOfGlyph(`no-such-glyph`)).toBeNull()
    expect(boardIconOfGlyph(undefined)).toBeNull()
  })

  it(`every gallery sample with an icon gets one`, () => {
    for (const id of readdirSync(V7).filter((d) => existsSync(join(V7, d, `package.json`)))) {
      const env = JSON.parse(readFileSync(join(V7, id, `package.json`), `utf8`))
      if (env.icon) expect([id, appRowIconFill({ icon: null, color: null }, env).icon]).toEqual([id, expect.any(String)])
    }
  })

  it(`fills only what the row lacks: a person's pick wins`, () => {
    const env = { icon: { glyph: `ui-clock`, color: `#10b981` } }
    expect(appRowIconFill({ icon: null, color: null }, env)).toEqual({ icon: `clock`, color: `#10b981` })
    expect(appRowIconFill({ icon: `rocket`, color: `#ef4444` }, env)).toEqual({})
    expect(appRowIconFill({ icon: `rocket`, color: null }, { icon: { glyph: `ui-clock`, color: `red` } })).toEqual({})
    expect(appRowIconFill({ icon: null, color: null }, { name: `x` })).toEqual({})
  })
})
