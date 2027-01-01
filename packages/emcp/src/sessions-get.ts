// #EXP-2588: what `exponential_sessions {op: "get"}` answers: the digest by
// default, `full` with `fields`, and the size cap. Pure (no node: modules)
// and locked by `fixtures/sessions-get.json` (its `$comment` is the spec).

import fixture from "../fixtures/sessions-get.json" with { type: "json" }

export type TreeView = `digest` | `full`
export const SESSIONS_GET_VIEWS = fixture.views as readonly TreeView[]
export const SESSIONS_GET_FULL_KEYS = fixture.fullKeys as readonly string[]
export const SESSIONS_GET_DEFAULT_MESSAGES: number = fixture.defaultMessages
export const SESSIONS_GET_FULL_DEFAULT_MESSAGES: number = fixture.fullDefaultMessages
export const SESSIONS_GET_MAX_MESSAGES: number = fixture.maxMessages

type Row = Record<string, unknown>
export interface TreeInput {
  root: Row
  issues: readonly Row[]
  pullRequests: readonly Row[]
  guide: readonly unknown[]
  /** #FEED-406: the tree's result cards (the Results tab's), counted by the server. */
  resultCards?: number
  children: readonly Row[]
  messages: readonly Row[]
  [extra: string]: unknown
}

export interface TreeViewOptions {
  view?: TreeView
  fields?: readonly string[]
  bodyMax?: number
  maxChars?: number
  minChildren?: number
  /** false = never cut (a caller outside a session). */
  cap?: boolean
}

const pick = (row: Row, keys: readonly string[]): Row => {
  const out: Row = {}
  for (const key of keys) if (key in row) out[key] = row[key]
  return out
}

const session = (row: Row, extra: readonly string[]): Row => ({ ...pick(row, fixture.sessionKeys), ...pick(row, extra) })

function clip(body: unknown, max: number): unknown {
  if (typeof body !== `string` || body.startsWith(fixture.sealedPrefix) || body.length <= max) return body
  return `${body.slice(0, max)}…`
}

/** #EXP-2969: a body or card whose envelope holds files. */
function hasSealedFiles(row: Row): boolean {
  const sealed = (row.card as { sealed?: unknown } | null | undefined)?.sealed
  return (
    (typeof row.body === `string` && row.body.startsWith(fixture.sealedFilesPrefix)) ||
    (typeof sealed === `string` && sealed.startsWith(fixture.sealedFilesCardPrefix))
  )
}

function message(row: Row, bodyMax: number): Row {
  const out = pick(row, hasSealedFiles(row) ? [...fixture.messageKeys, ...fixture.filesMessageKeys] : fixture.messageKeys)
  if (`body` in out) out.body = clip(out.body, bodyMax)
  if (`card` in out) {
    const card = out.card as { kind?: unknown } | null | undefined
    out.card =
      card && typeof card === `object`
        ? fixture.wholeCardKinds.includes(String(card.kind)) ? card : { kind: card.kind ?? null }
        : null
  }
  return out
}

/** The answer for `tree` (without `url`): the digest or the full view, cut to the cap. */
export function sessionTreeView(tree: TreeInput, opts: TreeViewOptions = {}): Row {
  const bodyMax = opts.bodyMax ?? fixture.bodyMax
  let out: Row
  if ((opts.view ?? `digest`) === `full`) {
    const keys = opts.fields?.length ? fixture.fullKeys.filter((key) => opts.fields!.includes(key)) : fixture.fullKeys
    out = pick(tree as Row, keys)
  } else {
    out = {
      root: session(tree.root ?? {}, []),
      issues: (tree.issues ?? []).map((row) => pick(row, fixture.issueKeys)),
      pullRequests: (tree.pullRequests ?? []).map((row) => pick(row, fixture.pullRequestKeys)),
      results: (tree.guide ?? []).length + (tree.resultCards ?? 0),
      children: (tree.children ?? []).map((row) => session(row, fixture.childKeys)),
      messages: (tree.messages ?? []).map((row) => message(row, bodyMax)),
    }
  }
  return opts.cap === false ? out : capTreeView(out, opts)
}

/** The size cap: oldest messages, then the newest children past
 *  `minChildren`, until the JSON fits `maxChars`. */
export function capTreeView(view: Row, opts: TreeViewOptions = {}): Row {
  const maxChars = opts.maxChars ?? fixture.maxChars
  const minChildren = opts.minChildren ?? fixture.minChildren
  const fits = (row: Row) => JSON.stringify(row).length <= maxChars
  if (fits(view)) return view
  const messages = Array.isArray(view.messages) ? [...view.messages] : null
  const children = Array.isArray(view.children) ? [...view.children] : null
  const omitted = { messages: 0, children: 0 }
  const current = (): Row => ({
    ...view,
    ...(messages ? { messages } : {}),
    ...(children ? { children } : {}),
    omitted: { ...omitted },
    note: fixture.copy.trimmed,
  })
  while (messages && messages.length > 0 && !fits(current())) {
    messages.shift()
    omitted.messages++
  }
  while (children && children.length > minChildren && !fits(current())) {
    children.pop()
    omitted.children++
  }
  return current()
}
