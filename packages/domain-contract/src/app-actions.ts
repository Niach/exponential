// VAPP-120: typed host ACTIONS, the pure reference every app host mirrors
// (fixtures/app-actions.json is the spec; desktop `domain::app_actions`, iOS
// `AppActions.swift`, Android `AppActions.kt` replay its cases): which
// `exponential_<noun>_<op>` functions exist, what a name resolves to, what a
// package declares, what an app's grants allow, and the consent card's words.

import fixture from "../fixtures-runtime/app-actions.json" with { type: "json" }
import contract from "../contract.json" with { type: "json" }

export const APP_ACTION_PREFIX = fixture.prefix
/** Every function name, sorted. */
export const APP_ACTIONS: readonly string[] = fixture.functions
export const APP_ACTIONS_COPY = fixture.copy
const TOOLS = fixture.tools as Record<string, { tool: string; op: string | null }>
const ALIASES = fixture.aliases as Record<string, string>

/** EXP-1657: the names from before the `team_config` split (old → new).
 *  A host registers each as a function too, so a published package keeps
 *  working; never listed in `APP_ACTIONS` or a declared list. */
export const APP_ACTION_ALIASES: Readonly<Record<string, string>> = ALIASES

/** The name an action is judged by: an alias's new name, else the name. */
export function canonicalAction(name: string): string {
  return Object.prototype.hasOwnProperty.call(ALIASES, name) ? ALIASES[name]! : name
}

export interface ActionTarget {
  /** The MCP tool (`exponential_issues`). */
  tool: string
  /** The noun's op, null for a verb tool. */
  op: string | null
}

/** `exponential_issues_update_status` → the tool and op it runs (an alias
 *  → its new name's); null for anything that is not an offered action. */
export function parseActionName(name: string): ActionTarget | null {
  name = canonicalAction(name)
  const target = Object.prototype.hasOwnProperty.call(TOOLS, name) ? TOOLS[name] : undefined
  return target ? { tool: target.tool, op: target.op } : null
}

/** VAPP-107's pattern rule: an exact name or a `prefix*`. */
export function functionPatternMatches(pattern: string, name: string): boolean {
  return pattern.endsWith(`*`) ? name.startsWith(pattern.slice(0, -1)) : pattern === name
}

/** The actions a package's `functions` list names (patterns expanded, over
 *  the aliases too: an alias declares its NEW name), in the fixture's order;
 *  anything that is not an offered action is dropped. */
export function declaredActions(functions: readonly string[]): string[] {
  const named = (name: string) => functions.some((pattern) => functionPatternMatches(pattern, name))
  const viaAlias = new Set(Object.keys(ALIASES).filter(named).map((old) => ALIASES[old]!))
  return APP_ACTIONS.filter((name) => named(name) || viaAlias.has(name))
}

/** The team role that sets or changes an app's grants (`owner`): the app's
 *  creator gets no grant power from creating it (the 2026-10-24 ruling). */
export const APP_ACTION_GRANT_ROLE: string = fixture.grantRole
const DESTRUCTIVE_WORDS: readonly string[] = fixture.destructiveWords
const DESTRUCTIVE_ARGS = fixture.destructiveArgs as Record<string, readonly string[]>
const OWNER_ACTIONS: readonly string[] = fixture.ownerActions

/** May a member with `role` set an app's grants? Owners only. */
export function canGrantActions(role: string | null | undefined): boolean {
  return role === APP_ACTION_GRANT_ROLE
}

/** A destructive action: a word of its tool name or op is delete, merge,
 *  close, end, remove or trash. Never grantable; always asks. */
export function actionDestructive(name: string): boolean {
  const target = parseActionName(name)
  if (!target) return false
  const words = `${target.tool} ${target.op ?? ``}`.toLowerCase().split(/[^a-z]+/)
  return words.some((w) => DESTRUCTIVE_WORDS.includes(w))
}

/** VAPP-158: an operation the server runs for a team owner only (members,
 *  invites, MCP servers, prompts, the team's settings). Never grantable;
 *  always asks (the plain card). */
export function actionOwnerOnly(name: string): boolean {
  return OWNER_ACTIONS.includes(canonicalAction(name))
}

/** May `name` be granted at all: an offered action that is neither
 *  destructive nor owner-only. */
export function actionGrantable(name: string): boolean {
  return parseActionName(name) !== null && !actionDestructive(name) && !actionOwnerOnly(name)
}

/** A destructive CALL: a destructive action, or a grantable one whose
 *  args carry a `destructiveArgs` key (present and not false/null):
 *  `exponential_sessions_send` with `stop` = prompts.json's stop-run. */
export function callDestructive(name: string, args: Record<string, unknown> | null | undefined): boolean {
  if (actionDestructive(name)) return true
  name = canonicalAction(name)
  const keys = Object.prototype.hasOwnProperty.call(DESTRUCTIVE_ARGS, name) ? DESTRUCTIVE_ARGS[name]! : []
  return keys.some((key) => args != null && args[key] !== undefined && args[key] !== null && args[key] !== false)
}

/** Does the app's `granted_tools` list let this call run without asking?
 *  Exact names only (a grant is a person's choice, never a pattern; an alias
 *  and its new name are the same action), and a destructive action or call
 *  ignores a stored grant: it always asks. */
export function grantAllows(granted: readonly string[], name: string, args: Record<string, unknown> | null | undefined): boolean {
  const action = canonicalAction(name)
  return actionGrantable(name) && !callDestructive(name, args) && granted.some((g) => canonicalAction(g) === action)
}

export interface ActionConsent {
  tool: string
  title: string
  destructive: boolean
  /** The arguments as compact JSON, null when there are none. */
  args: string | null
}

type DisplayRow = { name: string; title: string; subjectKey: string }
const DISPLAY: readonly DisplayRow[] = (contract.expToolDisplay.tools as DisplayRow[]).map((r) => ({ name: r.name, title: r.title, subjectKey: r.subjectKey }))

/** The display row's title for an action (`Set issue status`), the name
 *  itself for anything else: the settings page's row label. */
export function actionTitle(name: string): string {
  const target = parseActionName(name)
  if (!target) return name
  const rowName = `${target.tool.replace(/^exponential_/, ``)}${target.op ? `_${target.op}` : ``}`
  return DISPLAY.find((r) => r.name === rowName)?.title ?? name
}

/** The consent card's words for a typed action call: the display row's
 *  title lower-cased after "Allow this surface to", the subject arg when the
 *  row names one, the destructive flag from the tool name and op, the args
 *  as compact JSON. Null for a name that is not an offered action (the
 *  generic `exponential-ui-consent` copy applies). */
export function actionConsent(name: string, args: Record<string, unknown>): ActionConsent | null {
  const target = parseActionName(name)
  if (!target) return null
  const rowName = `${target.tool.replace(/^exponential_/, ``)}${target.op ? `_${target.op}` : ``}`
  const row = DISPLAY.find((r) => r.name === rowName)
  const base = row ? `${row.title.charAt(0).toLowerCase()}${row.title.slice(1)}` : name
  const subject = row?.subjectKey ? args[row.subjectKey] : undefined
  const title = `Allow this surface to ${base}${typeof subject === `string` && subject ? ` ${subject}` : ``}?`
  const json = JSON.stringify(args)
  return { tool: target.tool, title, destructive: callDestructive(name, args), args: json === `{}` ? null : json }
}

export const APP_ACTION_FAILURE = { runVerb: fixture.failure.runVerb, fallback: fixture.failure.fallback }

/** FEED-301: the failed-action toast's words for a call: a typed action's
 *  display row title split at its first word (`Send to session` → `send`,
 *  `to session`); `harness_mcp` (its `tool` arg) and anything without a row
 *  = `run` + the tool. */
export function actionFailedWords(name: string, args: Record<string, unknown> | null | undefined): { verb: string; thing: string } {
  const target = parseActionName(name)
  const title = target ? actionTitle(name) : null
  if (target && title && title !== name) {
    const space = title.indexOf(` `)
    if (space > 0) return { verb: title.slice(0, space).toLowerCase(), thing: title.slice(space + 1) }
  }
  const tool = name === `harness_mcp` ? String(args?.tool ?? ``) : (target?.tool ?? name)
  return { verb: APP_ACTION_FAILURE.runVerb, thing: tool }
}

/** FEED-301: an MCP answer that is a FAILURE (`isError: true`): the toast's
 *  words + the server's sentence (the text items joined, trimmed; empty =
 *  the fallback). Null for any other answer: the call's value. */
export function actionFailure(name: string, args: Record<string, unknown> | null | undefined, result: unknown): { verb: string; thing: string; description: string } | null {
  if (!result || typeof result !== `object` || (result as { isError?: unknown }).isError !== true) return null
  const content = (result as { content?: unknown }).content
  const text = (Array.isArray(content) ? content : [])
    .filter((item): item is { type: string; text: string } => !!item && typeof item === `object` && item.type === `text` && typeof item.text === `string`)
    .map((item) => item.text)
    .join(`\n`)
    .trim()
  return { ...actionFailedWords(name, args), description: text || APP_ACTION_FAILURE.fallback }
}

const SEALED_WRITES = fixture.sealedWrites as { functions: readonly string[]; unsealed: readonly string[]; keys: readonly string[] }

/** #VAPP-342 (`sealedWrites`): a call the host seals like the composer's
 *  send and card answer before its tools/call: `exponential_sessions_send`
 *  with a non-empty `text` or `name`, or an `answer` that is no dismiss;
 *  never a `stop`. */
export function callSeals(name: string, args: Record<string, unknown> | null | undefined): boolean {
  if (!SEALED_WRITES.functions.includes(canonicalAction(name))) return false
  const stop = args?.stop
  if (stop !== undefined && stop !== null && stop !== false) return false
  return textSeals(args) || answerSeals(args)
}

/** #VAPP-342: the call's `text` or `name` is sealed (the composer's sealer). */
export function textSeals(args: Record<string, unknown> | null | undefined): boolean {
  const filled = (key: string) => typeof args?.[key] === `string` && (args[key] as string).length > 0
  return filled(`text`) || filled(`name`)
}

/** #VAPP-342: the call's `answer` is sealed (a card answer, not a dismiss). */
export function answerSeals(args: Record<string, unknown> | null | undefined): boolean {
  const answer = args?.answer
  return !!answer && typeof answer === `object` && !Array.isArray(answer) && (answer as { dismissed?: unknown }).dismissed !== true
}

/** #VAPP-342 (`answerCases`): a sealed card's answer as the call's `answer`:
 *  the card's id, the clear `decision`/`fresh`/`attachmentIds`, `sealedCard`. */
export function sealedAnswerArg(answer: Record<string, unknown>, messageId: string, sealedCard: Record<string, unknown>): Record<string, unknown> {
  const out: Record<string, unknown> = { messageId }
  for (const key of [`decision`, `fresh`, `attachmentIds`]) if (answer[key] !== undefined && answer[key] !== null) out[key] = answer[key]
  out.sealedCard = sealedCard
  return out
}

/** #VAPP-342: the tools/call's args of a sealed call: the call's own, with
 *  `sealedWrites.keys` taken from the sealer's output (a key it lacks dropped). */
export function sealedCallArgs(args: Record<string, unknown>, sealed: Record<string, unknown>): Record<string, unknown> {
  const out: Record<string, unknown> = { ...args }
  for (const key of SEALED_WRITES.keys) {
    if (sealed[key] === undefined || sealed[key] === null) delete out[key]
    else out[key] = sealed[key]
  }
  return out
}

/** #VAPP-342: the sealed-target writes among an app's screen calls and its
 *  `exponential` port's ops (`noun.op`), sorted: `sealed` = a host seals
 *  it, false = no host does (`sealedWrites.unsealed`: the gate holds the app). */
export function sealedWrites(calls: readonly string[], ops: readonly string[]): { name: string; sealed: boolean }[] {
  const names = new Set([...calls, ...ops.map((op) => `${APP_ACTION_PREFIX}${op.replace(`.`, `_`)}`)].map(canonicalAction))
  return [...names]
    .filter((n) => SEALED_WRITES.functions.includes(n) || SEALED_WRITES.unsealed.includes(n))
    .sort()
    .map((name) => ({ name, sealed: SEALED_WRITES.functions.includes(name) }))
}
