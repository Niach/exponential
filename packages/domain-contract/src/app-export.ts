// VAPP-121: an app as ONE JSON file, the pure reference every client mirrors
// (fixtures/app-export.json is the spec; desktop `domain::app_export`, iOS
// `AppExport.swift`, Android `AppExport.kt` replay `exportCases`). The
// server runs `parseAppImport` before the package and record validators.

import fixture from "../fixtures-runtime/app-export.json" with { type: "json" }
import { APP_DESCRIPTION_MAX, APP_NAME_MAX, APP_RECORD_KIND_PATTERN } from "./apps"

export const APP_EXPORT_FORMAT: string = fixture.format
export const APP_EXPORT_SUFFIX: string = fixture.fileSuffix
export const APP_EXPORT_MIME: string = fixture.mime
export const APP_EXPORT_LIMITS = fixture.limits
export const APP_EXPORT_COPY = fixture.copy

export interface AppExportApp {
  name: string
  icon: string | null
  color: string | null
  description: string
}

export interface AppExportRecord {
  kind: string
  data: Record<string, unknown>
  /** VAPP-188/192: whose record it is (a user id; the export writes the
   *  row's author, the import resolves it against the importing team by
   *  app-records.json `onBehalf.importCases`). */
  author?: string
}

export interface AppExportFile {
  format: string
  app: AppExportApp
  package: Record<string, unknown>
  records?: AppExportRecord[]
}

/** `working-hours` → `working-hours.app.json`. */
export function appExportFileName(slug: string): string {
  return `${slug}${APP_EXPORT_SUFFIX}`
}

/** The file for an app: its identity, the head package and, when switched
 *  on, every record as `{kind, data}` oldest first (createdAt, then id).
 *  Never ids, authors, times or grants. */
export function buildAppExport(input: {
  app: { name: string; icon?: string | null; color?: string | null; description?: string | null }
  package: Record<string, unknown>
  records?: readonly { id: string; kind: string; data: Record<string, unknown>; createdAt: string | Date; createdBy?: string | null; authorId?: string | null }[]
  includeRecords: boolean
}): AppExportFile {
  const file: AppExportFile = {
    format: APP_EXPORT_FORMAT,
    app: {
      name: input.app.name,
      icon: input.app.icon ?? null,
      color: input.app.color ?? null,
      description: input.app.description ?? ``,
    },
    package: input.package,
  }
  const records = input.includeRecords ? [...(input.records ?? [])] : []
  if (records.length > 0) {
    const at = (r: { createdAt: string | Date }) => new Date(r.createdAt).getTime()
    records.sort((a, b) => at(a) - at(b) || (a.id < b.id ? -1 : a.id > b.id ? 1 : 0))
    // VAPP-192: each record names its author (`authorId ?? createdBy`).
    file.records = records.map((r) => {
      const author = r.authorId ?? r.createdBy ?? null
      return author === null ? { kind: r.kind, data: r.data } : { kind: r.kind, data: r.data, author }
    })
  }
  return file
}

/** The file's text: two-space JSON and a trailing newline. */
export function appExportText(file: AppExportFile): string {
  return `${JSON.stringify(file, null, 2)}\n`
}

export interface ImportIssue {
  path: string
  message: string
}

/** #EXP-2425 (`issueLineCases`): one import issue as the row the import step
 *  shows: the pointer's segments joined by ` › ` (first letter upper-cased),
 *  then the message; the root pointer reads `copy.issueRoot`. Never a raw
 *  `/package: …` pointer. */
export function importIssueLine(issue: ImportIssue): string {
  const segments = issue.path
    .split(`/`)
    .slice(1)
    .map((segment) => segment.replaceAll(`~1`, `/`).replaceAll(`~0`, `~`))
  const field = segments.every((segment) => segment === ``) ? APP_EXPORT_COPY.issueRoot : segments.join(` › `)
  return `${field.charAt(0).toUpperCase()}${field.slice(1)} ${issue.message}`
}

export interface ParsedAppImport {
  issues: ImportIssue[]
  /** Null while there are issues. */
  file: { app: AppExportApp; package: Record<string, unknown>; records: AppExportRecord[] } | null
}

const isObject = (v: unknown): v is Record<string, unknown> => typeof v === `object` && v !== null && !Array.isArray(v)

/** #VAPP-327: a format 7 envelope's `format` (docs/spec/apps.md Part I A3). */
const ENVELOPE_FORMAT = `exponential-app`
/** #VAPP-327: a format 7 kind (`Entry`), beside the format 6 spelling. */
const KIND7 = /^[A-Z][A-Za-z0-9]{0,31}$/

const NUL = `\u0000`
const pointerToken = (key: string) => key.replace(/~/g, `~0`).replace(/\//g, `~1`).replace(/\u0000/g, `\\u0000`)

/** Iteratively, in document order: does any value sit deeper than `max`
 *  levels? (The package and record validators and `JSON.stringify` recurse;
 *  a hostile file nested thousands deep would overflow the stack in them.)
 *  And every string or key holding a NUL (Postgres jsonb refuses `\u0000`:
 *  the import would 500, release train 2026-10-25), as issues at its pointer. */
function walkImport(root: unknown, max: number): { tooDeep: boolean; nul: ImportIssue[] } {
  const nul: ImportIssue[] = []
  const stack: [unknown, number, string][] = [[root, 1, ``]]
  while (stack.length > 0) {
    const [value, depth, path] = stack.pop()!
    if (typeof value === `string`) {
      if (value.includes(NUL)) nul.push({ path: path || `/`, message: `must not contain NUL` })
      continue
    }
    if (typeof value !== `object` || value === null) continue
    if (depth > max) return { tooDeep: true, nul }
    const entries = Object.entries(value)
    for (let i = entries.length - 1; i >= 0; i--) {
      const [key, child] = entries[i]!
      const at = `${path}/${pointerToken(key)}`
      if (key.includes(NUL)) nul.push({ path: at, message: `must not contain NUL` })
      stack.push([child, depth + 1, at])
    }
  }
  return { tooDeep: false, nul }
}

/** The structural half of an import: JSON, the format, the app identity,
 *  the package's presence and the records' shape. A bare package (an object
 *  with `templates` and no `format`) is accepted and named by its `name`;
 *  so is a bare format 7 envelope (#VAPP-327: `format` "exponential-app",
 *  `version` 7). */
export function parseAppImport(text: string): ParsedAppImport {
  const { issues, file } = parseAppImportShape(text)
  return { issues, file }
}

/** `parseAppImport` plus whether the text was a BARE package (the server
 *  roots a package's issue paths at `/` then, not `/package`): one JSON
 *  parse for the whole import check (VAPP-155). */
export function parseAppImportShape(text: string): ParsedAppImport & { bare: boolean } {
  const fail = (issues: ImportIssue[]) => ({ issues, file: null, bare: false })
  if (!text.trim()) return fail([{ path: `/`, message: `is empty` }])
  if (new TextEncoder().encode(text).byteLength > APP_EXPORT_LIMITS.importMaxBytes) {
    return fail([{ path: `/`, message: `is over ${APP_EXPORT_LIMITS.importMaxBytes} bytes` }])
  }
  let value: unknown
  try {
    value = JSON.parse(text)
  } catch {
    return fail([{ path: `/`, message: `is not JSON` }])
  }
  if (!isObject(value)) return fail([{ path: `/`, message: `must be an app file {format, app, package} or a package` }])
  const walked = walkImport(value, APP_EXPORT_LIMITS.maxDepth)
  if (walked.tooDeep) {
    return fail([{ path: `/`, message: `is nested deeper than ${APP_EXPORT_LIMITS.maxDepth} levels` }])
  }
  if (walked.nul.length > 0) return fail(walked.nul)
  if ((value.format === undefined && `templates` in value) || (value.format === ENVELOPE_FORMAT && value.version === 7)) {
    const name = typeof value.name === `string` && value.name.trim() ? value.name.trim().slice(0, APP_NAME_MAX) : `Imported app`
    return { issues: [], file: { app: { name, icon: null, color: null, description: `` }, package: value, records: [] }, bare: true }
  }
  if (value.format !== APP_EXPORT_FORMAT) return fail([{ path: `/format`, message: `must be "${APP_EXPORT_FORMAT}"` }])
  const issues: ImportIssue[] = []
  const app = isObject(value.app) ? value.app : null
  if (!app) issues.push({ path: `/app`, message: `must be {name, icon, color, description}` })
  const name = app && typeof app.name === `string` ? app.name.trim() : ``
  if (app && !name) issues.push({ path: `/app/name`, message: `must be a name` })
  const optionalString = (key: `icon` | `color` | `description`) => {
    const v = app?.[key]
    if (v === undefined || v === null || typeof v === `string`) return (v as string | null | undefined) ?? null
    issues.push({ path: `/app/${key}`, message: `must be a string or null` })
    return null
  }
  const icon = optionalString(`icon`)
  const color = optionalString(`color`)
  const description = optionalString(`description`) ?? ``
  if (!isObject(value.package)) issues.push({ path: `/package`, message: value.package === undefined ? `is required` : `must be an object` })
  const records: AppExportRecord[] = []
  if (value.records !== undefined) {
    if (!Array.isArray(value.records)) issues.push({ path: `/records`, message: `must be a list of {kind, data}` })
    else if (value.records.length > APP_EXPORT_LIMITS.recordsMax) issues.push({ path: `/records`, message: `has ${value.records.length} records; the cap is ${APP_EXPORT_LIMITS.recordsMax}` })
    else
      value.records.forEach((r, i) => {
        if (!isObject(r)) return void issues.push({ path: `/records/${i}`, message: `must be {kind, data}` })
        const kindOk = typeof r.kind === `string` && (APP_RECORD_KIND_PATTERN.test(r.kind) || KIND7.test(r.kind))
        if (!kindOk) issues.push({ path: `/records/${i}/kind`, message: `must be a kind` })
        if (!isObject(r.data)) issues.push({ path: `/records/${i}/data`, message: `must be an object` })
        const authorOk = r.author === undefined || r.author === null || (typeof r.author === `string` && r.author.length > 0 && r.author.length <= 64)
        if (!authorOk) issues.push({ path: `/records/${i}/author`, message: `must be a user id` })
        if (kindOk && isObject(r.data) && authorOk) records.push({ kind: r.kind as string, data: r.data, ...(typeof r.author === `string` ? { author: r.author } : {}) })
      })
  }
  if (issues.length > 0) return fail(issues)
  return {
    issues: [],
    file: {
      app: { name: name.slice(0, APP_NAME_MAX), icon, color, description: description.slice(0, APP_DESCRIPTION_MAX) },
      package: value.package as Record<string, unknown>,
      records,
    },
    bare: false,
  }
}
