// #EXP-2417 (domain core P2): the desktop's synced row structs and store
// column lists, rendered from the rows manifest (fixtures/rows.json) and the
// Rust overrides (rows-rust.json). Pure: scripts/rows-rust.ts writes the
// files, rows-rust.test.ts fails when the committed ones are stale.

import manifestJson from "../fixtures/rows.json"
import configJson from "../rows-rust.json"

type ManifestColumn = { type: string; nullable: boolean; enum?: string }
export type RowsManifest = { tables: Record<string, { pk: string[]; columns: Record<string, ManifestColumn> }> }

type FieldSpec = { ty: string; serde: string | null }
type Override = string | { field?: string; preset?: string; ty?: string; serde?: string | null }
type TableConfig = {
  struct: string
  doc?: string
  derive?: string
  pub?: boolean
  skip?: string[]
  columns?: Record<string, Override>
  extra?: Record<string, Override>
  store?: { drop?: string[]; add?: string[] }
}
export type RowsRustConfig = { presets: Record<string, FieldSpec>; tables: Record<string, TableConfig> }

export const ROWS_RUST_PATH = `apps/desktop/crates/domain/src/rows.generated.rs`
export const SHAPE_COLUMNS_RUST_PATH = `apps/desktop/crates/sync/src/shapes.generated.rs`

const DERIVE = `Debug, Clone, PartialEq, Deserialize`
const RUST_KEYWORDS = new Set([`ref`, `type`, `move`, `match`, `static`, `struct`, `use`, `where`, `loop`, `mod`, `self`, `crate`, `fn`, `impl`, `in`, `let`, `mut`, `pub`, `return`, `trait`, `async`, `await`, `dyn`, `enum`, `extern`, `false`, `true`, `for`, `if`, `else`, `while`, `const`, `continue`, `break`, `as`, `super`, `unsafe`])

const manifest = manifestJson as RowsManifest
const config = configJson as unknown as RowsRustConfig

/** The preset a column hydrates with when rows-rust.json names none. */
export function defaultPreset(column: string, info: ManifestColumn, pk: string[]): string {
  if (pk.includes(column)) return `str`
  if (info.type === `boolean`) return `optBool`
  if (info.type === `integer` || info.type === `bigint`) return `optI64`
  if (info.type === `double precision`) return `optF64`
  if (info.type === `jsonb`) return `optJson`
  if (info.type.endsWith(`[]`)) return `idList`
  return `optStr`
}

function resolve(cfg: RowsRustConfig, table: string, column: string, override: Override): FieldSpec & { field: string } {
  const spec = typeof override === `string` ? { preset: override } : override
  const preset = spec.preset === undefined ? undefined : cfg.presets[spec.preset]
  if (spec.preset !== undefined && !preset) throw new Error(`${table}.${column}: unknown preset ${spec.preset}`)
  const ty = spec.ty ?? preset?.ty
  const serde = spec.serde !== undefined ? spec.serde : preset?.serde
  if (ty === undefined || serde === undefined) throw new Error(`${table}.${column}: needs a preset or ty + serde`)
  const field = spec.field ?? (RUST_KEYWORDS.has(column) ? `r#${column}` : column)
  return { field, ty, serde }
}

type Field = FieldSpec & { field: string; column: string }

/** One table's struct fields: the manifest's columns (minus `skip`), then `extra`. */
export function rowFields(table: string, m: RowsManifest = manifest, cfg: RowsRustConfig = config): Field[] {
  const entry = m.tables[table]
  const tc = cfg.tables[table]
  if (!entry || !tc) throw new Error(`${table}: not in rows.json and rows-rust.json`)
  const skip = new Set(tc.skip ?? [])
  const overrides = tc.columns ?? {}
  for (const column of [...skip, ...Object.keys(overrides)]) {
    if (!(column in entry.columns)) throw new Error(`${table}.${column}: rows-rust.json names a column rows.json does not send`)
  }
  for (const column of Object.keys(overrides)) {
    if (skip.has(column)) throw new Error(`${table}.${column}: both skipped and overridden`)
  }
  const fields: Field[] = []
  for (const [column, info] of Object.entries(entry.columns)) {
    if (skip.has(column)) continue
    const override = overrides[column] ?? defaultPreset(column, info, entry.pk)
    fields.push({ column, ...resolve(cfg, table, column, override) })
  }
  for (const [column, override] of Object.entries(tc.extra ?? {})) {
    if (column in entry.columns) throw new Error(`${table}.${column}: an extra field rows.json sends (use columns)`)
    fields.push({ column, ...resolve(cfg, table, column, override) })
  }
  return fields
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

function tablesInOrder(m: RowsManifest, cfg: RowsRustConfig): string[] {
  const configured = Object.keys(cfg.tables)
  const sent = Object.keys(m.tables)
  const missing = sent.filter((table) => !configured.includes(table))
  const stray = configured.filter((table) => !sent.includes(table))
  if (missing.length || stray.length) {
    throw new Error(`rows-rust.json tables vs rows.json: missing ${missing.join(`, `) || `none`}, stray ${stray.join(`, `) || `none`}`)
  }
  return configured
}

const HEADER = (what: string) =>
  [
    `// GENERATED by packages/domain-contract/scripts/rows-rust.ts from`,
    `// packages/domain-contract/fixtures/rows.json + rows-rust.json (#EXP-2417).`,
    `// Do not edit by hand: \`bun run --filter @exp/domain-contract generate\`.`,
    `// ${what}`,
    ``,
  ].join(`\n`)

/** `crates/domain/src/rows.generated.rs`, `include!`d by `rows.rs`. */
export function renderRowsRust(m: RowsManifest = manifest, cfg: RowsRustConfig = config): string {
  const blocks = tablesInOrder(m, cfg).map((table) => {
    const tc = cfg.tables[table]
    const vis = tc.pub === false ? `` : `pub `
    const lines = tc.doc ? wrapDoc(tc.doc, ``) : []
    lines.push(`#[derive(${tc.derive ?? DERIVE})]`, `${vis}struct ${tc.struct} {`)
    for (const field of rowFields(table, m, cfg)) {
      const serde = field.field.replace(/^r#/, ``) === field.column ? field.serde : [field.serde, `rename = "${field.column}"`].filter(Boolean).join(`, `)
      if (serde) lines.push(`    #[serde(${serde})]`)
      lines.push(`    ${vis}${field.field}: ${field.ty},`)
    }
    lines.push(`}`)
    return lines.join(`\n`)
  })
  return `${HEADER(`The synced row structs; hand-written impls and helpers stay in rows.rs.`)}\n${blocks.join(`\n\n`)}\n`
}

/** One table's store columns: PK first, then the manifest's (minus `store.drop`), then `store.add`. */
export function storeColumns(table: string, m: RowsManifest = manifest, cfg: RowsRustConfig = config): string[] {
  const entry = m.tables[table]
  const store = cfg.tables[table]?.store ?? {}
  const drop = new Set(store.drop ?? [])
  for (const column of drop) {
    if (!(column in entry.columns)) throw new Error(`${table}.${column}: store.drop names a column rows.json does not send`)
    if (entry.pk.includes(column)) throw new Error(`${table}.${column}: store.drop names the primary key`)
  }
  for (const column of store.add ?? []) {
    if (column in entry.columns) throw new Error(`${table}.${column}: store.add names a column rows.json sends`)
  }
  const sent = Object.keys(entry.columns).filter((column) => !drop.has(column))
  return [...entry.pk, ...sent.filter((column) => !entry.pk.includes(column)), ...(store.add ?? [])]
}

/** `crates/sync/src/shapes.generated.rs`, `include!`d by `shapes.rs` as `shapes::columns`. */
export function renderShapeColumnsRust(m: RowsManifest = manifest, cfg: RowsRustConfig = config): string {
  const blocks = tablesInOrder(m, cfg).map((table) => {
    const columns = storeColumns(table, m, cfg)
    return [
      `/// \`${table}\`: the store's columns, PK first.`,
      `pub const ${table.toUpperCase()}: &[&str] = &[`,
      ...columns.map((column) => `    "${column}",`),
      `];`,
    ].join(`\n`)
  })
  return `${HEADER(`The desktop store's known-column allowlists (sync::shapes::SHAPES).`)}\n${blocks.join(`\n\n`)}\n`
}
