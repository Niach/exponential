// #VAPP-307: the CRM template installed before #VAPP-207 (staging apps
// 161e424f, ea5554a4) stores a package test expecting the old params wording
// (`params: /stage one of …`), so format 6's load-time test run refuses it
// ("This app needs an update"). Format 7 never runs that test: the flag day's
// conversion drops that test (`testDropped:<code>`), and the converted envelope passes the web
// renderer's check, so such an install opens on every format 7 host.
import { readFileSync } from "node:fs"
import { join } from "node:path"
import { describe, expect, it } from "vitest"
import { convertStored } from "."
import { rendererFindings } from "./renderer-check"

const ROOT = join(__dirname, `..`, `..`, `..`, `..`, `..`, `..`)

function oldCrm() {
  const pkg = JSON.parse(readFileSync(join(ROOT, `samples/apps/crm.app.json`), `utf8`)).package as Record<string, any>
  const tests = pkg.tests.map((t: Record<string, any>) =>
    t.name === `an unknown stage is refused by the params` ? { ...t, expect: { error: `params: /stage one of prospect|qualified|proposal|won|lost` } } : t
  )
  return { ...pkg, tests }
}

describe(`an old CRM install (pre-#VAPP-207 test wording)`, () => {
  it(`converts, drops the wording test and passes the renderer check`, async () => {
    const out = await convertStored(oldCrm(), null)
    if (`error` in out) throw new Error(out.error)
    // Dropped, never run: the stale wording cannot refuse the envelope.
    expect(out.issues.filter((i) => i.path === `/tests/8`)).toHaveLength(1)
    expect(JSON.stringify((out.envelope.body as Record<string, unknown>).tests ?? [])).not.toContain(`params: /stage`)
    expect(out.issues.filter((i) => !i.path.startsWith(`/tests`))).toEqual([])
    expect(rendererFindings(out.envelope)).toEqual([])
  })
})
