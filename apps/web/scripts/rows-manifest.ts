/**
 * #EXP-2409: writes packages/domain-contract/fixtures/rows.json, the rows
 * manifest (lib/rows-manifest.ts) every client's drift test reads.
 *
 * Usage (from apps/web): bun run rows:generate
 * `src/lib/rows-manifest.test.ts` fails while the committed file is stale.
 */
import { writeFileSync } from "node:fs"
import { join } from "node:path"
import { ROWS_MANIFEST_PATH, renderRowsManifest } from "../src/lib/rows-manifest"

const target = join(import.meta.dirname, `..`, `..`, `..`, ROWS_MANIFEST_PATH)
writeFileSync(target, renderRowsManifest())
console.log(`Wrote ${target}`)
