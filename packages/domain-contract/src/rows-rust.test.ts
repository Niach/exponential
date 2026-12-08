// #EXP-2417: the committed desktop rows + store column lists are what
// rows.json + rows-rust.json render (the enum codegen's staleness rule).

import { describe, expect, it } from "bun:test"
import { readFileSync } from "node:fs"
import { join } from "node:path"
import {
  defaultPreset,
  renderRowsRust,
  renderShapeColumnsRust,
  rowFields,
  ROWS_RUST_PATH,
  SHAPE_COLUMNS_RUST_PATH,
  storeColumns,
} from "./rows-rust"

const repoRoot = join(import.meta.dir, `..`, `..`, `..`)
const stale = (path: string) => `${path} is stale: run \`bun run --filter @exp/domain-contract generate\``

describe(`rows-rust`, () => {
  it(`the committed ${ROWS_RUST_PATH} is current`, () => {
    expect(readFileSync(join(repoRoot, ROWS_RUST_PATH), `utf8`), stale(ROWS_RUST_PATH)).toBe(renderRowsRust())
  })

  it(`the committed ${SHAPE_COLUMNS_RUST_PATH} is current`, () => {
    expect(readFileSync(join(repoRoot, SHAPE_COLUMNS_RUST_PATH), `utf8`), stale(SHAPE_COLUMNS_RUST_PATH)).toBe(
      renderShapeColumnsRust()
    )
  })

  it(`hydrates a column by its type unless overridden`, () => {
    const pk = [`id`]
    expect(defaultPreset(`id`, { type: `uuid`, nullable: false }, pk)).toBe(`str`)
    expect(defaultPreset(`busy`, { type: `boolean`, nullable: false }, pk)).toBe(`optBool`)
    expect(defaultPreset(`depth`, { type: `integer`, nullable: false }, pk)).toBe(`optI64`)
    expect(defaultPreset(`egress_bytes`, { type: `bigint`, nullable: false }, pk)).toBe(`optI64`)
    expect(defaultPreset(`sort_order`, { type: `double precision`, nullable: false }, pk)).toBe(`optF64`)
    expect(defaultPreset(`guide`, { type: `jsonb`, nullable: true }, pk)).toBe(`optJson`)
    expect(defaultPreset(`shared_team_ids`, { type: `uuid[]`, nullable: false }, pk)).toBe(`idList`)
    expect(defaultPreset(`status`, { type: `issue_status`, nullable: false, enum: `issue_status` }, pk)).toBe(`optStr`)
    const issue = Object.fromEntries(rowFields(`issues`).map((field) => [field.column, field]))
    expect(issue.status).toMatchObject({ field: `status`, ty: `IssueStatus`, serde: null })
    expect(issue.number).toMatchObject({ ty: `i64`, serde: `deserialize_with = "tolerant_i64"` })
    expect(issue.description).toMatchObject({ ty: `Option<String>`, serde: `default` })
    const relation = Object.fromEntries(rowFields(`issue_relations`).map((field) => [field.column, field]))
    expect(relation.type.field).toBe(`kind`)
    expect(rowFields(`ci_runs`).find((field) => field.column === `ref`)?.field).toBe(`r#ref`)
  })

  it(`keeps the store's PK first and its drops and local columns`, () => {
    expect(storeColumns(`issue_labels`).slice(0, 2)).toEqual([`issue_id`, `label_id`])
    expect(storeColumns(`issue_labels`)).not.toContain(`board_id`)
    expect(storeColumns(`issue_labels`).at(-1)).toBe(`created_at`)
    expect(storeColumns(`sessions`)).toContain(`plan_mode`)
    expect(storeColumns(`sessions`)).toContain(`background`)
    expect(storeColumns(`sessions`)).not.toContain(`subagent_key`)
    // PII stays server-side (shapes.rs header).
    expect(storeColumns(`issue_subscribers`)).not.toContain(`email`)
    expect(storeColumns(`team_invites`)).not.toContain(`token`)
  })
})
