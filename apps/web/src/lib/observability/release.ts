import webPackage from "../../../package.json" with { type: "json" }
import { webReleaseName } from "./release-name"

// Inlined by vite (`scripts/lib/release-define.ts`); `""` without a commit.
declare const __EXP_WEB_COMMIT__: string | undefined

// #LOGS-2: the release every web report files under, client and server alike.
// #ERR-43: plus the deployed commit (`exponential-web@0.20.54+<sha>`).
export const WEB_RELEASE = webReleaseName(
  webPackage.version,
  typeof __EXP_WEB_COMMIT__ === `string` ? __EXP_WEB_COMMIT__ : ``
)
