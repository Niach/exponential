// #EXP-2430: the committed Android rows are what rows.json + rows-kotlin.json
// render, and the Room version was cut at today's synced schema (the enum
// codegen's staleness rule; the Rust twin is rows-rust.test.ts).

import { describe, expect, it } from "bun:test"
import { readFileSync } from "node:fs"
import { join } from "node:path"
import config from "../rows-kotlin.json"
import { defaultPreset, entityFields, renderRowsKotlin, ROWS_KOTLIN_PATH, syncedSchemaHash, syncedTables } from "./rows-kotlin"

const repoRoot = join(import.meta.dir, `..`, `..`, `..`)
const regenerate = `run \`bun run --filter @exp/domain-contract generate\``

describe(`rows-kotlin`, () => {
  it(`the committed ${ROWS_KOTLIN_PATH} is current`, () => {
    expect(readFileSync(join(repoRoot, ROWS_KOTLIN_PATH), `utf8`), `${ROWS_KOTLIN_PATH} is stale: ${regenerate}`).toBe(renderRowsKotlin())
  })

  it(`the Room version was cut at today's synced schema`, () => {
    expect(config.room.schemaHash, `the synced schema moved without a Room version bump: ${regenerate}`).toBe(syncedSchemaHash())
  })

  it(`hydrates a column by its type unless overridden`, () => {
    const pk = [`id`]
    expect(defaultPreset(`id`, { type: `uuid`, nullable: false }, pk, false)).toBe(`str`)
    expect(defaultPreset(`busy`, { type: `boolean`, nullable: false }, pk, false)).toBe(`bool`)
    expect(defaultPreset(`depth`, { type: `integer`, nullable: false }, pk, false)).toBe(`int`)
    expect(defaultPreset(`egress_bytes`, { type: `bigint`, nullable: false }, pk, false)).toBe(`long`)
    expect(defaultPreset(`sort_order`, { type: `double precision`, nullable: false }, pk, true)).toBe(`double`)
    expect(defaultPreset(`sort_order`, { type: `double precision`, nullable: false }, pk, false)).toBe(`double0`)
    expect(defaultPreset(`guide`, { type: `jsonb`, nullable: true }, pk, false)).toBe(`json`)
    expect(defaultPreset(`shared_team_ids`, { type: `uuid[]`, nullable: false }, pk, false)).toBe(`idList`)
    expect(defaultPreset(`title`, { type: `text`, nullable: false }, pk, true)).toBe(`str`)
    expect(defaultPreset(`title`, { type: `text`, nullable: false }, pk, false)).toBe(`string`)
    expect(defaultPreset(`title`, { type: `text`, nullable: true }, pk, true)).toBe(`optStr`)
    const issue = Object.fromEntries(entityFields(`issues`).map((field) => [field.column, field]))
    expect(issue.board_id).toMatchObject({ field: `boardId`, type: `String`, default: null, names: [`boardId`] })
    expect(issue.description).toMatchObject({ type: `String?`, serializer: `JsonAsStringSerializer`, override: true })
    const draft = Object.fromEntries(entityFields(`issue_drafts`).map((field) => [field.column, field]))
    // EXP-1291: synced as session_id, kept in the v86 Room column.
    expect(draft.session_id).toMatchObject({ field: `chatId`, roomColumn: `thread_id` })
  })

  it(`syncs every manifest table but the omitted, without the columns no shape sends`, () => {
    expect(syncedTables()).not.toContain(`conversations`)
    // #EXP-2710: the last local-only columns left Room at v149.
    expect(entityFields(`sessions`).map((field) => field.column)).not.toContain(`plan_mode`)
    expect(entityFields(`issue_subscribers`).map((field) => field.column)).not.toContain(`email`)
    expect(entityFields(`team_invites`).map((field) => field.column)).not.toContain(`token`)
    expect(entityFields(`comments`).map((field) => field.column)).not.toContain(`kind`)
  })
})
