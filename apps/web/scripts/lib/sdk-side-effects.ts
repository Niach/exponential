import type { Plugin } from "vite"

/** #EXP-2755: the SDK's sources the web app bundles as side-effect free
 *  (their stylesheets keep theirs), what lets the route split (#EXP-2422)
 *  keep them out of the entry chunk. It lives here, not as a `sideEffects`
 *  flag in the packages' package.json: Bun reads that flag while bundling
 *  the npm release (`packages/exponential-ui/release/build-npm.ts`) and drops
 *  the modules an entry re-exports, so the packed packages broke every
 *  consumer's build. */
const SDK_SOURCE = /\/packages\/exponential-ui(-react)?\/src\/.*\.tsx?$/

export function isSideEffectFreeSdkModule(id: string): boolean {
  return SDK_SOURCE.test(id.replaceAll(`\\`, `/`).split(`?`)[0]!)
}

export function sdkSideEffects(): Plugin {
  return {
    name: `exp:sdk-side-effects`,
    transform(code, id) {
      if (!isSideEffectFreeSdkModule(id)) return null
      return { code, map: null, moduleSideEffects: false }
    },
  }
}
