import { createContext } from "react"
import type { FormFactor } from "@exponential_app/eui"

/** #EXP-2427: the APP's form factor for every surface under it (an app
 *  provides `phone` on a phone-sized viewport, `wide` on a desktop one), so
 *  a narrow pane on a desktop never matches `@media (form-factor: phone)`.
 *  A surface's own `formFactor` prop wins; neither = derived from the
 *  surface width.
 *  #EXP-2422: its own module (`@exponential_app/eui-react/host-form-factor`):
 *  an app's root provides it on every page, and the package entry would put
 *  the whole renderer (≈2 MB) into the app's entry chunk. */
export const HostFormFactorContext = createContext<FormFactor | undefined>(undefined)
