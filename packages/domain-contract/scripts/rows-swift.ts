// #EXP-2431: writes the iOS generated row entities + synced schema
// (src/rows-swift.ts renders them). Run by `bun run generate`.

import { writeFileSync } from "node:fs"
import { join } from "node:path"
import { renderRowsSwift, ROWS_SWIFT_PATH } from "../src/rows-swift"

const repoRoot = join(import.meta.dir, `..`, `..`, `..`)
writeFileSync(join(repoRoot, ROWS_SWIFT_PATH), renderRowsSwift())
console.log(`wrote ${ROWS_SWIFT_PATH}`)
