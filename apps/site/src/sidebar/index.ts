/* The docs sidebar, one file per group so each area edits only its own. */
import { BUILD } from "./build.ts"
import { DESKTOP } from "./desktop.ts"
import { GET_STARTED } from "./get-started.ts"
import { LIBRARIES_GROUP } from "@exp/docs-kit/sidebar/sdk.ts"
import { REFERENCE } from "./reference.ts"
import { USING } from "./using.ts"

export const SIDEBAR = [GET_STARTED, USING, BUILD, DESKTOP, LIBRARIES_GROUP, REFERENCE]
