// #VAPP-328: the migration's renderer guard. A converted envelope the engine
// runs can still be one the web host refuses to paint ("This app needs an
// update": `createAppHost` → `ExponentialHost` → `validatePackage` over the
// projected view, a `PackageError`). This is that same check: `hostView` (the
// web's `expressApp`) then the SDK's validator with the app catalogs and
// extension the web host registers (`validateAppPackage`'s). Any issue holds
// the app. The gate runs it over every signed `samples/apps/v7` sample
// (gallery-v7.test.ts; the native twin: erechner-sample tests/gallery_v7.rs).
import { validatePackage } from "@exponential_app/eui"
import { hostView } from "@exp/eengine/express-host"
import { APP_CATALOG_IDS, APP_EXTENSIONS } from "@/lib/apps/package"

/** Why the web would show "needs an update" for `envelope` (`path message`), else []. */
export function rendererFindings(envelope: Record<string, unknown>): string[] {
  const view = hostView(envelope)
  if (!(`ok` in view)) return [`view: ${view.refused}`]
  return validatePackage(view.view, APP_CATALOG_IDS, APP_EXTENSIONS).map((i) => `${i.path || `/`} ${i.message}`)
}
