import { readFileSync } from "node:fs"
import { join } from "node:path"
import { describe, expect, it } from "vitest"
import { isSideEffectFreeSdkModule } from "./sdk-side-effects"

describe(`SDK side effects (#EXP-2755)`, () => {
  it(`marks the SDK's TS sources, not its stylesheets or other packages`, () => {
    expect(isSideEffectFreeSdkModule(`/r/packages/exponential-ui/src/host/runtime.ts`)).toBe(true)
    expect(isSideEffectFreeSdkModule(`/r/packages/exponential-ui-react/src/context.tsx?v=1`)).toBe(true)
    expect(isSideEffectFreeSdkModule(`C:\\r\\packages\\exponential-ui\\src\\index.ts`)).toBe(true)
    expect(isSideEffectFreeSdkModule(`/r/packages/exponential-ui-react/src/styles.css`)).toBe(false)
    expect(isSideEffectFreeSdkModule(`/r/packages/exponential-ui-solid/src/index.ts`)).toBe(false)
    expect(isSideEffectFreeSdkModule(`/r/packages/ui/src/index.ts`)).toBe(false)
  })

  it(`the SDK's workspace manifests carry no sideEffects flag (Bun's npm build drops re-exports with one)`, () => {
    for (const pkg of [`exponential-ui`, `exponential-ui-react`, `exponential-ui-solid`, `exponential-ui-element`]) {
      const manifest = JSON.parse(readFileSync(join(__dirname, `..`, `..`, `..`, `..`, `packages`, pkg, `package.json`), `utf8`)) as Record<string, unknown>
      expect(manifest.sideEffects, pkg).toBeUndefined()
    }
  })
})
