// #EXP-2431: the committed iOS row entities + synced schema are what
// rows.json + rows-swift.json render (the enum codegen's staleness rule).

import { describe, expect, it } from "bun:test"
import { readFileSync } from "node:fs"
import { join } from "node:path"
import config from "../rows-swift.json"
import { defaultPreset, entityFields, renderRowsSwift, ROWS_SWIFT_PATH, storeColumns } from "./rows-swift"

const repoRoot = join(import.meta.dir, `..`, `..`, `..`)

describe(`rows-swift`, () => {
  it(`the committed ${ROWS_SWIFT_PATH} is current`, () => {
    expect(
      readFileSync(join(repoRoot, ROWS_SWIFT_PATH), `utf8`),
      `${ROWS_SWIFT_PATH} is stale: run \`bun run --filter @exp/domain-contract generate\``
    ).toBe(renderRowsSwift())
  })

  it(`hydrates a column by its type unless overridden`, () => {
    const pk = [`id`]
    expect(defaultPreset(`id`, { type: `uuid`, nullable: false }, pk)).toBe(`str`)
    expect(defaultPreset(`busy`, { type: `boolean`, nullable: false }, pk)).toBe(`bool`)
    expect(defaultPreset(`depth`, { type: `integer`, nullable: false }, pk)).toBe(`intOr`)
    expect(defaultPreset(`estimate`, { type: `integer`, nullable: true }, pk)).toBe(`optInt`)
    expect(defaultPreset(`sort_order`, { type: `double precision`, nullable: false }, pk)).toBe(`doubleOr`)
    expect(defaultPreset(`guide`, { type: `jsonb`, nullable: true }, pk)).toBe(`json`)
    expect(defaultPreset(`shared_team_ids`, { type: `uuid[]`, nullable: false }, pk)).toBe(`list`)
    expect(defaultPreset(`title`, { type: `text`, nullable: true }, pk)).toBe(`optStr`)
    const issue = Object.fromEntries(entityFields(`issues`).map((field) => [field.column, field]))
    expect(issue.number).toMatchObject({ field: `number`, type: `Int?`, decode: `try c.decodeWireInt(forKey: .number)` })
    expect(issue.sort_order.sql).toEqual({ name: `sort_order`, type: `DOUBLE`, notNull: true, default: `0` })
    const session = Object.fromEntries(entityFields(`sessions`).map((field) => [field.column, field]))
    expect(session.root_id).toMatchObject({ initType: `String?`, initDefault: `nil`, initAssign: `rootId ?? id` })
    expect(session.busy.decode).toBe(`c.decodeWireBool(forKey: .busy, default: false)`)
    const repository = Object.fromEntries(entityFields(`repositories`).map((field) => [field.column, field]))
    expect(repository.private.field).toBe(`isPrivate`)
  })

  it(`keeps the store's drops and local columns`, () => {
    const names = (table: string) => storeColumns(table).map((column) => column.name)
    expect(names(`issue_labels`)).not.toContain(`board_id`)
    expect(names(`sessions`)).not.toContain(`subagent_key`)
    // #EXP-2709: the columns no shape sends left the store at the iOS floor (v129).
    for (const [table, column] of [
      [`sessions`, `plan_mode`],
      [`issue_subscribers`, `email`],
      [`team_invites`, `token`],
      [`comments`, `kind`],
    ]) {
      expect(names(table)).not.toContain(column)
      expect(entityFields(table).map((field) => field.column)).not.toContain(column)
    }
  })

  it(`names no unused preset`, () => {
    const text = JSON.stringify(config.tables)
    const byType = [`str`, `optStr`, `bool`, `intOr`, `optInt`, `doubleOr`, `optDouble`, `json`, `list`]
    for (const preset of Object.keys(config.presets)) {
      expect(byType.includes(preset) || text.includes(`"${preset}"`), `${preset} is unused`).toBe(true)
    }
  })
})
