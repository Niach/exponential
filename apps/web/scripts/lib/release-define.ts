import { releaseCommit } from "../../src/lib/observability/release-name"

/** #ERR-43: the commit the build was made from, inlined as
 *  `__EXP_WEB_COMMIT__` (`src/lib/observability/release.ts`) into the client
 *  AND the server bundle, so both report one GlitchTip release. Read from
 *  `GIT_SHA` (the image's build arg, `build-web.yml`) or `SOURCE_COMMIT`
 *  (Coolify's git builds); unset or malformed = `""`, the plain version
 *  (self-hosted builds, local dev, tests). */
export function releaseDefine(
  env: Record<string, string | undefined> = process.env
): Record<string, string> {
  return {
    __EXP_WEB_COMMIT__: JSON.stringify(
      releaseCommit(env.GIT_SHA) || releaseCommit(env.SOURCE_COMMIT)
    ),
  }
}
