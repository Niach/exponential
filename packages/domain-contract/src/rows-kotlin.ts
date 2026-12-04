// #EXP-2430 (domain core P3a): Android's synced Room entities, rendered from
// the rows manifest (fixtures/rows.json) and the Kotlin overrides
// (rows-kotlin.json). Pure: scripts/rows-kotlin.ts writes the file (and bumps
// the Room version when the synced schema changed), rows-kotlin.test.ts fails
// when the committed one is stale. The Rust twin is rows-rust.ts (#EXP-2417).

import manifestJson from "../fixtures/rows.json"
import configJson from "../rows-kotlin.json"

type ManifestColumn = { type: string; nullable: boolean; enum?: string }
export type RowsManifest = { tables: Record<string, { pk: string[]; columns: Record<string, ManifestColumn> }> }

type FieldSpec = { type: string; default?: string | null; serializer?: string | null }
type Override =
  | string
  | {
      preset?: string
      type?: string
      default?: string | null
      serializer?: string | null
      field?: string
      column?: string
      roomDefault?: string
      names?: string[]
    }
type TableConfig = {
  omit?: string
  class?: string
  doc?: string
  strict?: boolean
  indices?: string[][]
  implements?: string
  override?: string[]
  skip?: string[]
  columns?: Record<string, Override>
  extra?: Record<string, Override>
  docs?: Record<string, string>
}
export type RowsKotlinConfig = {
  room: { version: number; schemaHash: string }
  presets: Record<string, FieldSpec>
  tables: Record<string, TableConfig>
}

export type KotlinField = {
  /** The wire (serial) name: the manifest column. */
  column: string
  field: string
  /** The Room column (the wire name unless renamed locally). */
  roomColumn: string
  type: string
  default: string | null
  serializer: string | null
  roomDefault: string | null
  names: string[]
  pk: boolean
  override: boolean
  doc: string | null
}

export const ROWS_KOTLIN_PATH = `apps/android/app/src/main/java/com/exponential/app/data/db/Entities.generated.kt`
export const ROWS_KOTLIN_CONFIG_PATH = `packages/domain-contract/rows-kotlin.json`

const manifest = manifestJson as RowsManifest
const config = configJson as unknown as RowsKotlinConfig

const camel = (column: string) => column.replace(/_([a-z0-9])/g, (_, c: string) => c.toUpperCase())

/** The preset a column hydrates with when rows-kotlin.json names none. */
export function defaultPreset(column: string, info: ManifestColumn, pk: string[], strict: boolean): string {
  if (pk.includes(column)) return `str`
  if (info.type === `boolean`) return `bool`
  if (info.type === `integer`) return `int`
  if (info.type === `bigint`) return `long`
  if (info.type === `double precision`) return strict ? `double` : `double0`
  if (info.type === `jsonb`) return `json`
  if (info.type.endsWith(`[]`)) return `idList`
  if (info.nullable) return `optStr`
  return strict ? `str` : `string`
}

/** An override object without `preset` and `type` keeps the column's default preset (a rename, a Room default). */
function resolve(cfg: RowsKotlinConfig, table: string, column: string, override: Override, fallback?: string) {
  const given = typeof override === `string` ? { preset: override } : override
  const spec = given.preset === undefined && given.type === undefined ? { ...given, preset: fallback } : given
  const preset = spec.preset === undefined ? undefined : cfg.presets[spec.preset]
  if (spec.preset !== undefined && !preset) throw new Error(`${table}.${column}: unknown preset ${spec.preset}`)
  const type = spec.type ?? preset?.type
  if (type === undefined) throw new Error(`${table}.${column}: needs a preset or a type`)
  const pick = <K extends `default` | `serializer`>(key: K) =>
    spec[key] !== undefined ? spec[key] : preset?.[key] !== undefined ? preset[key] : null
  const field = spec.field ?? camel(column)
  return {
    field,
    roomColumn: spec.column ?? column,
    type,
    default: pick(`default`) ?? null,
    serializer: pick(`serializer`) ?? null,
    roomDefault: spec.roomDefault ?? null,
    names: spec.names ?? (camel(column) === column ? [] : [camel(column)]),
  }
}

/** One table's entity fields: the manifest's columns (minus `skip`), then `extra` (local-only columns). */
export function entityFields(table: string, m: RowsManifest = manifest, cfg: RowsKotlinConfig = config): KotlinField[] {
  const entry = m.tables[table]
  const tc = cfg.tables[table]
  if (!entry || !tc || tc.omit) throw new Error(`${table}: not a synced Android table`)
  const strict = tc.strict ?? false
  const skip = new Set(tc.skip ?? [])
  const overrides = tc.columns ?? {}
  const extra = tc.extra ?? {}
  const overridden = new Set(tc.override ?? [])
  for (const column of [...skip, ...Object.keys(overrides)]) {
    if (!(column in entry.columns)) throw new Error(`${table}.${column}: rows-kotlin.json names a column rows.json does not send`)
  }
  for (const column of Object.keys(overrides)) {
    if (skip.has(column)) throw new Error(`${table}.${column}: both skipped and overridden`)
  }
  for (const column of Object.keys(extra)) {
    if (column in entry.columns) throw new Error(`${table}.${column}: an extra field rows.json sends (use columns)`)
  }
  const singlePk = entry.pk.length === 1
  const fields: KotlinField[] = []
  const push = (column: string, override: Override, fallback?: string) => {
    fields.push({
      column,
      ...resolve(cfg, table, column, override, fallback),
      pk: singlePk && entry.pk[0] === column,
      override: overridden.has(column),
      doc: tc.docs?.[column] ?? null,
    })
  }
  for (const [column, info] of Object.entries(entry.columns)) {
    if (skip.has(column)) continue
    const preset = defaultPreset(column, info, entry.pk, strict)
    push(column, overrides[column] ?? preset, preset)
  }
  for (const [column, override] of Object.entries(extra)) push(column, override)
  const names = new Set(fields.map((field) => field.column))
  for (const column of [...overridden, ...Object.keys(tc.docs ?? {})]) {
    if (!names.has(column)) throw new Error(`${table}.${column}: override/docs names a column the entity lacks`)
  }
  return fields
}

/** The synced tables in rows-kotlin.json order (every manifest table is configured or omitted). */
export function syncedTables(m: RowsManifest = manifest, cfg: RowsKotlinConfig = config): string[] {
  const configured = Object.keys(cfg.tables)
  const sent = Object.keys(m.tables)
  const missing = sent.filter((table) => !configured.includes(table))
  const stray = configured.filter((table) => !sent.includes(table))
  if (missing.length || stray.length) {
    throw new Error(`rows-kotlin.json tables vs rows.json: missing ${missing.join(`, `) || `none`}, stray ${stray.join(`, `) || `none`}`)
  }
  return configured.filter((table) => !cfg.tables[table].omit)
}

/**
 * What Room's identity hash sees of the synced tables: table, primary key,
 * indices, and per column its Room name, Kotlin type and default (column
 * order aside, as in Room's hash). A change = a new Room version (the script
 * bumps it).
 */
export function syncedSchemaHash(m: RowsManifest = manifest, cfg: RowsKotlinConfig = config): string {
  const text = syncedTables(m, cfg)
    .map((table) => {
      const fields = entityFields(table, m, cfg)
      const columns = fields.map((field) => `${field.roomColumn}:${field.type}:${field.roomDefault ?? ``}`).sort()
      return `${table}|${m.tables[table].pk.join(`,`)}|${(cfg.tables[table].indices ?? []).map((index) => index.join(`+`)).join(`,`)}|${columns.join(`,`)}`
    })
    .join(`\n`)
  // FNV-1a 64: stable, dependency-free.
  let hash = 0xcbf29ce484222325n
  for (const byte of new TextEncoder().encode(text)) {
    hash ^= BigInt(byte)
    hash = (hash * 0x100000001b3n) & 0xffffffffffffffffn
  }
  return hash.toString(16).padStart(16, `0`)
}

function wrap(text: string, prefix: string, width = 100): string[] {
  const lines: string[] = []
  text.split(`\n\n`).forEach((paragraph, index) => {
    if (index > 0) lines.push(prefix.trimEnd())
    let line = ``
    for (const word of paragraph.split(/\s+/).filter(Boolean)) {
      if (line && `${prefix}${line} ${word}`.length > width) {
        lines.push(`${prefix}${line}`)
        line = word
      } else line = line ? `${line} ${word}` : word
    }
    if (line) lines.push(`${prefix}${line}`)
  })
  return lines
}

const str = (value: string) => JSON.stringify(value)

function renderIndex(columns: string[]): string {
  return columns.length === 1 ? `Index(${str(columns[0])})` : `Index(value = [${columns.map(str).join(`, `)}])`
}

function renderField(field: KotlinField): string[] {
  const lines = field.doc ? wrap(field.doc, `    // `) : []
  const ann: string[] = []
  if (field.pk) ann.push(`@PrimaryKey`)
  if (field.roomColumn !== field.field || field.roomDefault !== null) {
    ann.push(`@ColumnInfo(name = ${str(field.roomColumn)}${field.roomDefault !== null ? `, defaultValue = ${str(field.roomDefault)}` : ``})`)
  }
  if (field.column !== field.field) ann.push(`@SerialName(${str(field.column)})`)
  if (field.names.length) ann.push(`@JsonNames(${field.names.map(str).join(`, `)})`)
  if (field.serializer) ann.push(`@Serializable(with = ${field.serializer}::class)`)
  const decl = `${field.override ? `override ` : ``}val ${field.field}: ${field.type}${field.default !== null ? ` = ${field.default}` : ``},`
  const one = `    ${[...ann, decl].join(` `)}`
  if (one.length <= 120 || !ann.length) lines.push(one)
  else lines.push(`    ${ann.join(` `)}`, `    ${decl}`)
  return lines
}

/** `data/db/Entities.generated.kt`: the synced `@Entity` + `@Serializable` row classes. */
export function renderRowsKotlin(m: RowsManifest = manifest, cfg: RowsKotlinConfig = config): string {
  const blocks = syncedTables(m, cfg).map((table) => {
    const tc = cfg.tables[table]
    const entry = m.tables[table]
    if (!tc.class) throw new Error(`${table}: needs a class`)
    const lines = tc.doc ? [`/**`, ...wrap(tc.doc, ` * `), ` */`] : []
    const args = [`tableName = ${str(table)}`]
    if (entry.pk.length > 1) args.push(`primaryKeys = [${entry.pk.map(str).join(`, `)}]`)
    if (tc.indices?.length) args.push(`indices = [${tc.indices.map(renderIndex).join(`, `)}]`)
    lines.push(`@Entity(`, ...args.map((arg) => `    ${arg},`), `)`, `@Serializable`, `data class ${tc.class}(`)
    for (const field of entityFields(table, m, cfg)) lines.push(...renderField(field))
    lines.push(tc.implements ? `) : ${tc.implements}` : `)`)
    return lines.join(`\n`)
  })
  return [
    `// GENERATED by packages/domain-contract/scripts/rows-kotlin.ts from`,
    `// packages/domain-contract/fixtures/rows.json + rows-kotlin.json (#EXP-2430).`,
    `// Do not edit by hand: \`bun run --filter @exp/domain-contract generate\`.`,
    `// The synced Room rows; hand-written behaviour (the *Extras interfaces, helpers,`,
    `// the local-only tables) stays in Entities.kt, the DAOs in Daos.kt.`,
    ``,
    `package com.exponential.app.data.db`,
    ``,
    `import androidx.room.ColumnInfo`,
    `import androidx.room.Entity`,
    `import androidx.room.Index`,
    `import androidx.room.PrimaryKey`,
    `import com.exponential.app.domain.IssueSearch`,
    `import kotlinx.serialization.SerialName`,
    `import kotlinx.serialization.Serializable`,
    `import kotlinx.serialization.json.JsonNames`,
    ``,
    `/** The Room version of this synced schema (rows-kotlin.json \`room\`; ExponentialDatabase reads it). */`,
    `const val ROOM_SCHEMA_VERSION = ${cfg.room.version}`,
    ``,
    blocks.join(`\n\n`),
    ``,
  ].join(`\n`)
}
