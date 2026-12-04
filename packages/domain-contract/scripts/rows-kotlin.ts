// #EXP-2430: writes Android's generated Room rows (src/rows-kotlin.ts renders
// them). When the synced schema Room sees moved, bumps rows-kotlin.json's
// `room.version` first: add the matching AutoMigration(from, to) in
// ExponentialDatabase.kt and commit Room's new schemas/<version>.json.
// Run by `bun run generate` (scripts/generate.ts).

import { readFileSync, writeFileSync } from "node:fs"
import { join } from "node:path"
import { renderRowsKotlin, ROWS_KOTLIN_CONFIG_PATH, ROWS_KOTLIN_PATH, syncedSchemaHash, type RowsKotlinConfig } from "../src/rows-kotlin"

const repoRoot = join(import.meta.dir, `..`, `..`, `..`)
const configPath = join(repoRoot, ROWS_KOTLIN_CONFIG_PATH)
const config = JSON.parse(readFileSync(configPath, `utf8`)) as RowsKotlinConfig
const hash = syncedSchemaHash(undefined, config)
if (hash !== config.room.schemaHash) {
  const from = config.room.version
  if (config.room.schemaHash) config.room.version += 1
  config.room.schemaHash = hash
  writeFileSync(configPath, `${JSON.stringify(config, null, 2)}\n`)
  if (config.room.version !== from) {
    console.log(`synced schema moved: Room version ${from} -> ${config.room.version}; add AutoMigration(from = ${from}, to = ${config.room.version}) to ExponentialDatabase.kt`)
  }
}
writeFileSync(join(repoRoot, ROWS_KOTLIN_PATH), renderRowsKotlin(undefined, config))
console.log(`wrote ${ROWS_KOTLIN_PATH}`)
