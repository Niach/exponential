// #EXP-2592: the friendly ids an MCP argument that requires a UUID also
// takes (a short id, owner/name, a board prefix, EXP-123). Pure (no node:
// modules) and locked by `fixtures/ids.json` (its `$comment` is the spec);
// the server half resolves them (apps/web/src/lib/emcp/id-resolve.ts).

import fixture from "../fixtures/ids.json" with { type: "json" }
import { destructiveKey } from "./deletes"

export type IdKind = keyof typeof fixture.forms
export type IdForm = keyof typeof fixture.patterns

const PATTERNS = Object.fromEntries(
  Object.entries(fixture.patterns).map(([form, source]) => [form, new RegExp(source)])
) as Record<IdForm, RegExp>

/** The friendly form `value` takes for an argument of `kind`; null = left as given. */
export function idForm(kind: IdKind, value: string): IdForm | null {
  if (PATTERNS.uuid.test(value)) return null
  const forms = fixture.forms[kind] as readonly IdForm[]
  return forms.find((form) => PATTERNS[form].test(value)) ?? null
}

/** The kind of row `arg` of `tool` (`op`) names, or null (not resolved). */
export function idArgKind(tool: string, op: string | null, arg: string): IdKind | null {
  if (op !== null && destructiveKey(tool, op) === arg) return null
  const byTool = (fixture.toolFields as Record<string, Record<string, string>>)[tool]?.[arg]
  if (byTool) return byTool as IdKind
  if (arg === `id`) return ((fixture.nounIds as Record<string, string>)[tool] as IdKind | undefined) ?? null
  return ((fixture.fields as Record<string, string>)[arg] as IdKind | undefined) ?? null
}

/** The `[lo, hi]` UUID range a short id covers (a primary-key range scan). */
export function shortIdRange(short: string): [string, string] {
  const p = short.toLowerCase()
  return [`${p}-0000-0000-0000-000000000000`, `${p}-ffff-ffff-ffff-ffffffffffff`]
}

export function idThing(kind: IdKind): string {
  return fixture.things[kind]
}

/** The refusal of a friendly id matching no row or several. */
export function idRefusal(kind: IdKind, arg: string, value: string, count: number): string {
  const template = count === 0 ? fixture.errors.none : fixture.errors.several
  return template
    .replaceAll(`{arg}`, arg)
    .replaceAll(`{value}`, value)
    .replaceAll(`{count}`, String(count))
    .replaceAll(`{thing}`, idThing(kind))
}
