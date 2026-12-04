// #EXP-2431 (domain core P3, iOS half): the iOS synced row entities (stored
// properties, memberwise init, CodingKeys, wire decoding) and the synced
// tables' SQLite schema, rendered from the rows manifest (fixtures/rows.json)
// and the Swift overrides (rows-swift.json). Pure: scripts/rows-swift.ts
// writes the file, rows-swift.test.ts fails when the committed one is stale.

import manifestJson from "../fixtures/rows.json"
import configJson from "../rows-swift.json"

type ManifestColumn = { type: string; nullable: boolean; enum?: string }
export type RowsManifest = { tables: Record<string, { pk: string[]; columns: Record<string, ManifestColumn> }> }

type Preset = { type: string; decode: string; default?: string }
type FieldOverride = {
  field?: string
  preset?: string
  type?: string
  decode?: string
  default?: string
  /** The memberwise init's parameter: its default (null = none), type and assignment. */
  init?: string | null
  initType?: string
  initAssign?: string
  /** The SQLite column definition, e.g. `TEXT NOT NULL DEFAULT 'none'`. */
  sql?: string
}
type Override = string | FieldOverride
type TableConfig = {
  struct: string
  doc?: string
  conformances?: string
  /** false = the memberwise init stays hand-written. */
  init?: boolean
  /** false = a parameter gets no default unless its column names one. */
  initDefaults?: boolean
  order?: string[]
  skip?: string[]
  columns?: Record<string, Override>
  extra?: Record<string, Override>
  store?: { drop?: string[]; add?: Record<string, string> }
}
export type RowsSwiftConfig = { presets: Record<string, Preset>; ignore?: string[]; tables: Record<string, TableConfig> }

export const ROWS_SWIFT_PATH = `apps/ios/ExpCore/Sources/DB/Entities.generated.swift`

const CONFORMANCES = `Codable, FetchableRecord, PersistableRecord, Identifiable, Equatable, Sendable`
const SWIFT_KEYWORDS = new Set([`associatedtype`, `class`, `deinit`, `enum`, `extension`, `fileprivate`, `func`, `import`, `init`, `inout`, `internal`, `let`, `open`, `operator`, `private`, `protocol`, `public`, `rethrows`, `static`, `struct`, `subscript`, `typealias`, `var`, `break`, `case`, `continue`, `default`, `defer`, `do`, `else`, `fallthrough`, `for`, `guard`, `if`, `in`, `repeat`, `return`, `switch`, `where`, `while`, `as`, `catch`, `false`, `is`, `nil`, `super`, `self`, `Self`, `throw`, `throws`, `true`, `try`])

const manifest = manifestJson as RowsManifest
const config = configJson as unknown as RowsSwiftConfig

const camel = (column: string) => column.replace(/_([a-z0-9])/g, (_, c: string) => c.toUpperCase())

/** The preset a column hydrates with when rows-swift.json names none. */
export function defaultPreset(column: string, info: ManifestColumn, pk: string[]): string {
  if (pk.includes(column)) return `str`
  if (info.type === `boolean`) return `bool`
  if (info.type === `integer` || info.type === `bigint`) return info.nullable ? `optInt` : `intOr`
  if (info.type === `double precision`) return info.nullable ? `optDouble` : `doubleOr`
  if (info.type === `jsonb`) return `json`
  if (info.type.endsWith(`[]`)) return `list`
  return info.nullable ? `optStr` : `str`
}

export type SqlColumn = { name: string; type: string; notNull: boolean; default: string | null }

export type Field = {
  column: string
  field: string
  type: string
  decode: string
  initType: string
  initDefault: string | null
  initAssign: string
  sql: SqlColumn
}

const SQL_TYPES: Record<string, string> = { String: `TEXT`, Int: `INTEGER`, Int64: `INTEGER`, Double: `DOUBLE`, Bool: `BOOLEAN` }

/** A Swift literal default as its SQLite DEFAULT (null = none). */
function sqlDefault(value: string | undefined): string | null {
  if (value === undefined) return null
  if (value === `false`) return `0`
  if (value === `true`) return `1`
  if (/^-?\d+(\.\d+)?$/.test(value)) return value
  const string = /^"((?:[^"\\]|\\.)*)"$/.exec(value)
  if (string) return `'${string[1].replace(/'/g, `''`)}'`
  return null
}

/** `TEXT NOT NULL DEFAULT 'x'` → its parts. */
export function parseSql(name: string, def: string): SqlColumn {
  const match = /^(\w+)( NOT NULL)?(?: DEFAULT (.+))?$/.exec(def)
  if (!match) throw new Error(`${name}: unreadable sql ${def}`)
  return { name, type: match[1], notNull: Boolean(match[2]), default: match[3] ?? null }
}

function resolve(cfg: RowsSwiftConfig, tc: TableConfig, table: string, column: string, override: Override, byType: string): Field {
  const given: FieldOverride = typeof override === `string` ? { preset: override } : override
  // An override naming neither a preset nor a decode keeps the column's type preset.
  const spec = given.preset === undefined && given.decode === undefined ? { ...given, preset: byType } : given
  const preset = spec.preset === undefined ? undefined : cfg.presets[spec.preset]
  if (spec.preset !== undefined && !preset) throw new Error(`${table}.${column}: unknown preset ${spec.preset}`)
  const type = spec.type ?? preset?.type
  const template = spec.decode ?? preset?.decode
  if (type === undefined || template === undefined) throw new Error(`${table}.${column}: needs a preset or type + decode`)
  const fallback = spec.default ?? preset?.default
  if (template.includes(`{default}`) && fallback === undefined) throw new Error(`${table}.${column}: ${spec.preset} needs a default`)
  const field = spec.field ?? camel(column)
  const key = SWIFT_KEYWORDS.has(field) ? `\`${field}\`` : field
  const decode = template.replaceAll(`.$`, `.${key}`).replaceAll(`{default}`, fallback ?? ``)
  const optional = type.endsWith(`?`)
  const ruleDefault = tc.initDefaults === false ? null : optional ? `nil` : (fallback ?? null)
  const initDefault = spec.init !== undefined ? spec.init : ruleDefault
  const sqlType = SQL_TYPES[type.replace(/\?$/, ``)] ?? `TEXT`
  const sql = spec.sql
    ? parseSql(column, spec.sql)
    : { name: column, type: sqlType, notNull: !optional, default: optional ? null : sqlDefault(fallback) }
  return { column, field, type, decode, initType: spec.initType ?? type, initDefault, initAssign: spec.initAssign ?? key, sql }
}

const swiftName = (field: string) => (SWIFT_KEYWORDS.has(field) ? `\`${field}\`` : field)

function tablesInOrder(m: RowsManifest, cfg: RowsSwiftConfig): string[] {
  const configured = Object.keys(cfg.tables)
  const ignored = cfg.ignore ?? []
  const sent = Object.keys(m.tables).filter((table) => !ignored.includes(table))
  const missing = sent.filter((table) => !configured.includes(table))
  const stray = configured.filter((table) => !sent.includes(table))
  if (missing.length || stray.length) {
    throw new Error(`rows-swift.json tables vs rows.json: missing ${missing.join(`, `) || `none`}, stray ${stray.join(`, `) || `none`}`)
  }
  return configured
}

/** One table's entity fields: the manifest's columns (minus `skip`), then `extra`, in `order` when given. */
export function entityFields(table: string, m: RowsManifest = manifest, cfg: RowsSwiftConfig = config): Field[] {
  const entry = m.tables[table]
  const tc = cfg.tables[table]
  if (!entry || !tc) throw new Error(`${table}: not in rows.json and rows-swift.json`)
  const skip = new Set(tc.skip ?? [])
  const overrides = tc.columns ?? {}
  for (const column of [...skip, ...Object.keys(overrides)]) {
    if (!(column in entry.columns)) throw new Error(`${table}.${column}: rows-swift.json names a column rows.json does not send`)
  }
  for (const column of Object.keys(overrides)) {
    if (skip.has(column)) throw new Error(`${table}.${column}: both skipped and overridden`)
  }
  const fields: Field[] = []
  for (const [column, info] of Object.entries(entry.columns)) {
    if (skip.has(column)) continue
    const byType = defaultPreset(column, info, entry.pk)
    fields.push(resolve(cfg, tc, table, column, overrides[column] ?? byType, byType))
  }
  for (const [column, override] of Object.entries(tc.extra ?? {})) {
    if (column in entry.columns) throw new Error(`${table}.${column}: an extra field rows.json sends (use columns)`)
    fields.push(resolve(cfg, tc, table, column, override, `optStr`))
  }
  if (!tc.order) return fields
  const byField = new Map(fields.map((field) => [field.field, field]))
  if (tc.order.length !== fields.length || tc.order.some((name) => !byField.has(name))) {
    throw new Error(`${table}: order must name every field once (${fields.map((field) => field.field).join(`, `)})`)
  }
  return tc.order.map((name) => byField.get(name)!)
}

/** One table's SQLite columns: the manifest's (minus `store.drop`), with the entity's types, then `extra`, then `store.add`. */
export function storeColumns(table: string, m: RowsManifest = manifest, cfg: RowsSwiftConfig = config): SqlColumn[] {
  const entry = m.tables[table]
  const tc = cfg.tables[table]
  const drop = new Set(tc.store?.drop ?? [])
  for (const column of drop) {
    if (!(column in entry.columns)) throw new Error(`${table}.${column}: store.drop names a column rows.json does not send`)
    if (entry.pk.includes(column)) throw new Error(`${table}.${column}: store.drop names the primary key`)
  }
  const fields = new Map(entityFields(table, m, cfg).map((field) => [field.column, field]))
  const add = tc.store?.add ?? {}
  const columns: SqlColumn[] = []
  for (const column of [...Object.keys(entry.columns), ...Object.keys(tc.extra ?? {})]) {
    if (drop.has(column)) continue
    if (column in add) continue
    const field = fields.get(column)
    if (!field) throw new Error(`${table}.${column}: a stored column no field reads needs store.add or store.drop`)
    columns.push(field.sql)
  }
  for (const [column, def] of Object.entries(add)) {
    if (fields.has(column)) throw new Error(`${table}.${column}: store.add names a column a field reads (use sql)`)
    columns.push(parseSql(column, def))
  }
  return columns
}

function wrapDoc(text: string, indent: string): string[] {
  const lines: string[] = []
  text.split(`\n\n`).forEach((paragraph, index) => {
    if (index > 0) lines.push(`${indent}///`)
    let line = ``
    for (const word of paragraph.split(/\s+/).filter(Boolean)) {
      if (line && `${indent}/// ${line} ${word}`.length > 100) {
        lines.push(`${indent}/// ${line}`)
        line = word
      } else line = line ? `${line} ${word}` : word
    }
    if (line) lines.push(`${indent}/// ${line}`)
  })
  return lines
}

const swiftString = (value: string) => `"${value.replace(/\\/g, `\\\\`).replace(/"/g, `\\"`)}"`

function renderEntity(table: string, m: RowsManifest, cfg: RowsSwiftConfig): string {
  const tc = cfg.tables[table]
  const fields = entityFields(table, m, cfg)
  const lines = [`// MARK: - ${tc.struct} (\`${table}\`)`, ``]
  if (tc.doc) lines.push(...wrapDoc(tc.doc, ``))
  lines.push(`public struct ${tc.struct}: ${tc.conformances ?? CONFORMANCES} {`)
  lines.push(`    public static let databaseTableName = ${swiftString(table)}`, ``)
  for (const field of fields) lines.push(`    public let ${swiftName(field.field)}: ${field.type}`)
  if (tc.init !== false) {
    lines.push(``, `    public init(`)
    fields.forEach((field, index) => {
      const fallback = field.initDefault === null ? `` : ` = ${field.initDefault}`
      lines.push(`        ${field.field}: ${field.initType}${fallback}${index < fields.length - 1 ? `,` : ``}`)
    })
    lines.push(`    ) {`)
    for (const field of fields) lines.push(`        self.${field.field} = ${field.initAssign}`)
    lines.push(`    }`)
  }
  lines.push(``, `    enum CodingKeys: String, CodingKey {`)
  for (const field of fields) {
    const name = swiftName(field.field)
    lines.push(field.field === field.column ? `        case ${name}` : `        case ${name} = ${swiftString(field.column)}`)
  }
  lines.push(`    }`, ``, `    public init(from decoder: Decoder) throws {`)
  lines.push(`        let c = try decoder.container(keyedBy: CodingKeys.self)`)
  for (const field of fields) lines.push(`        ${field.field} = ${field.decode}`)
  lines.push(`    }`, `}`)
  return lines.join(`\n`)
}

const sqlLiteral = (value: string | null) => (value === null ? `nil` : swiftString(value))

function renderSchema(tables: string[], m: RowsManifest, cfg: RowsSwiftConfig): string {
  const lines = [
    `// MARK: - The synced tables' SQLite schema`,
    ``,
    `/// What every synced table looks like after the migrations (\`SyncedSchema.reconcile\` adds a`,
    `/// missing column, rebuilds a table an incompatible change left behind).`,
    `public enum SyncedSchema {`,
    `    public static let tables: [Table] = [`,
  ]
  for (const table of tables) {
    lines.push(`        Table(name: ${swiftString(table)}, shape: ${swiftString(table.replaceAll(`_`, `-`))}, primaryKey: [${m.tables[table].pk.map(swiftString).join(`, `)}], columns: [`)
    for (const column of storeColumns(table, m, cfg)) {
      lines.push(`            Column(${swiftString(column.name)}, ${swiftString(column.type)}, notNull: ${column.notNull}, default: ${sqlLiteral(column.default)}),`)
    }
    lines.push(`        ]),`)
  }
  lines.push(`    ]`, `}`)
  return lines.join(`\n`)
}

const HEADER = [
  `// GENERATED by packages/domain-contract/scripts/rows-swift.ts from`,
  `// packages/domain-contract/fixtures/rows.json + rows-swift.json (#EXP-2431).`,
  `// Do not edit by hand: \`bun run --filter @exp/domain-contract generate\`.`,
  `// The synced row entities and their tables' schema; hand-written extensions stay in Entities.swift`,
  `// (and its siblings), the decode helpers in WireDecoding.swift.`,
  ``,
  `import Foundation`,
  `import GRDB`,
  ``,
].join(`\n`)

/** `ExpCore/Sources/DB/Entities.generated.swift`. */
export function renderRowsSwift(m: RowsManifest = manifest, cfg: RowsSwiftConfig = config): string {
  const tables = tablesInOrder(m, cfg)
  const blocks = tables.map((table) => renderEntity(table, m, cfg))
  return `${HEADER}\n${[...blocks, renderSchema(tables, m, cfg)].join(`\n\n`)}\n`
}
