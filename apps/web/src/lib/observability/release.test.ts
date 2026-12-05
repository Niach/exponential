import { readFileSync } from "node:fs"
import { join } from "node:path"
import { describe, expect, it } from "vitest"
import webPackage from "../../../package.json" with { type: "json" }
import { releaseDefine } from "../../../scripts/lib/release-define"
import { WEB_RELEASE } from "./release"
import { releaseCommit, webReleaseName } from "./release-name"

const SHA = `32115526ec0a1b2c3d4e5f60718293a4b5c6d7e8`

describe(`#ERR-43 web release name`, () => {
  it(`carries the deployed commit as semver build metadata`, () => {
    expect(webReleaseName(`0.20.54`, SHA)).toBe(`exponential-web@0.20.54+32115526ec0a`)
    expect(webReleaseName(`0.20.54`, `32115526EC`)).toBe(`exponential-web@0.20.54+32115526ec`)
  })

  it(`falls back to the plain version without a commit`, () => {
    for (const commit of [undefined, null, ``, `  `, `unknown`, `HEAD`, `abc`]) {
      expect(webReleaseName(`0.20.54`, commit)).toBe(`exponential-web@0.20.54`)
    }
  })

  it(`the build define reads GIT_SHA, then SOURCE_COMMIT, else nothing`, () => {
    const commitOf = (env: Record<string, string | undefined>) =>
      JSON.parse(releaseDefine(env).__EXP_WEB_COMMIT__) as string
    expect(commitOf({ GIT_SHA: SHA })).toBe(`32115526ec0a`)
    expect(commitOf({ SOURCE_COMMIT: SHA })).toBe(`32115526ec0a`)
    expect(commitOf({ GIT_SHA: ``, SOURCE_COMMIT: SHA })).toBe(`32115526ec0a`)
    expect(commitOf({})).toBe(``)
    expect(releaseCommit(commitOf({ GIT_SHA: SHA }))).toBe(`32115526ec0a`)
  })

  it(`a build without a commit (self-hosted, dev, tests) reports the plain version`, () => {
    expect(WEB_RELEASE).toBe(`exponential-web@${webPackage.version}`)
  })

  it(`the browser and the server SDK both name THE one WEB_RELEASE`, () => {
    for (const file of [`client-sdk.ts`, `server.ts`]) {
      const source = readFileSync(join(__dirname, file), `utf8`)
      expect(source).toContain(`import { WEB_RELEASE } from "./release"`)
      expect(source.match(/\brelease:\s*([^,\n]+)/g)).toEqual([`release: WEB_RELEASE`])
    }
  })
})
