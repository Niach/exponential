// #EXP-2791: when an agent may call a provider's op. Pure; the spec is
// `fixtures/provider-acts.json` (`$comment`), the device's mount runs the
// Rust twin (`emcp::contract::provider_acts`).
import { createHash } from "node:crypto"

import fixture from "../fixtures/provider-acts.json" with { type: "json" }
import { canonicalJson } from "./pure"

export type ActReason = keyof typeof fixture.reasons
export type ActLifetime = `once` | `session`
export type ActAnswer = { allow: string } | { deny: string } | { timeout: true }

/** What an AGENT asks for; a person acting from a screen is another path. */
export interface ActInput {
  op: `read` | `effect`
  readGranted: boolean
  /** The op's `actClass`; null = undeclared. */
  class: string | null
  /** The kind of the op's `destination`. */
  destination: string | null
  /** Somebody can be asked on this device. */
  broker: boolean
  /** The session tree's root runs on this device now. */
  rootHere: boolean
  /** What the policy said; null = not asked yet. */
  answer: ActAnswer | null
}

export type ActVerdict = { run: true } | { deny: ActReason } | { ask: { perCall: boolean; lifetimes: ActLifetime[] } }

/** Confirmed on every call: an irreversible class, one nobody declared, or a
 * destination where other people see it. */
export const confirmsPerCall = (actClass: string | null, destination: string | null = null): boolean =>
  actClass === null ||
  !fixture.classes.includes(actClass) ||
  fixture.confirmPerCall.includes(actClass) ||
  (destination !== null && fixture.perCallDestinations.includes(destination))

/** A policy's word as one of `reasons`. */
export const actReason = (word: string): ActReason => {
  const name = (fixture.reasonAliases as Record<string, string>)[word] ?? word
  return Object.hasOwn(fixture.reasons, name) ? (name as ActReason) : `denied`
}

export function decideAct(input: ActInput): ActVerdict {
  if (input.op === `read`) return input.readGranted ? { run: true } : { deny: `read_not_granted` }
  if (!input.broker) return { deny: `no_confirmation_possible` }
  if (!input.rootHere) return { deny: `root_not_here` }
  const perCall = confirmsPerCall(input.class, input.destination)
  const onceOnly = perCall || input.destination === null || input.destination === `none`
  const lifetimes: ActLifetime[] = onceOnly ? [`once`] : [`once`, `session`]
  const answer = input.answer
  if (answer === null) return { ask: { perCall, lifetimes } }
  if (`allow` in answer) return lifetimes.includes(answer.allow as ActLifetime) ? { run: true } : { deny: `lifetime_not_offered` }
  if (`deny` in answer) return { deny: actReason(answer.deny) }
  return { deny: `not_confirmed` }
}

/** The digest a confirmation is bound to. */
export const argumentsSha256 = (args: Record<string, unknown>): string =>
  createHash(`sha256`).update(canonicalJson(args), `utf8`).digest(`hex`)

/** An argument as the person is shown it: whole, or (outside per call) cut or
 * as kind and size. */
export type ShownArgument = { name: string } & (
  | { text: string[]; cut?: true }
  | { list: string[] }
  | { fields: [string, string][] }
  | { data: `list` | `object`; size: number }
)

const length = (text: string): number => Array.from(text).length
const nested = (value: unknown): boolean => typeof value === `object` && value !== null
const OP_ID = /^[a-z][a-zA-Z0-9_]{0,63}$/
const scalar = (value: unknown): string => (typeof value === `string` ? value : canonicalJson(value))

const shownLength = (a: ShownArgument): number => {
  if (`text` in a) return a.text.reduce((n, line) => n + length(line) + 1, 0)
  if (`list` in a) return a.list.reduce((n, item) => n + length(item) + 1, 0)
  if (`fields` in a) return a.fields.reduce((n, [key, value]) => n + length(key) + length(value) + 2, 0)
  return 1
}

/** The longest start of a text that fits. */
function cutLines(lines: string[]): string[] {
  const out: string[] = []
  let used = 0
  for (const line of lines) {
    const left = fixture.maxArgumentShown - used - 1
    if (length(line) > left) {
      if (left > 0) out.push(Array.from(line).slice(0, left).join(``))
      break
    }
    used += length(line) + 1
    out.push(line)
  }
  return out
}

/** A list or record the prompt can draw line by line. */
const drawable = (a: ShownArgument): boolean =>
  `list` in a ? !a.list.some((item) => item.includes(`\n`)) : `fields` in a ? !a.fields.some(([key, v]) => key === `` || v.includes(`\n`)) : true

/** What the person is shown of the arguments, in `order` (the op's
 * declaration order; names it misses follow by name), or a refusal. */
export function shownArguments(args: Record<string, unknown>, order: string[], perCall: boolean): { shown: ShownArgument[] } | { refused: ActReason } {
  const shown: ShownArgument[] = []
  const names = [...order.filter((n) => Object.hasOwn(args, n)), ...Object.keys(args).filter((n) => !order.includes(n)).sort()]
  for (const name of names) {
    if (!OP_ID.test(name)) return { refused: `malformed` }
    const value = args[name]
    const items = nested(value) ? Object.values(value as object) : []
    const whole: ShownArgument = !nested(value)
      ? { name, text: scalar(value).split(`\n`) }
      : Array.isArray(value)
        ? { name, list: value.map(scalar) }
        : { name, fields: Object.entries(value as object).sort(([a], [b]) => (a < b ? -1 : 1)).map(([key, v]) => [key, scalar(v)]) }
    const fits = items.length <= fixture.maxItems && !items.some(nested) && shownLength(whole) <= fixture.maxArgumentShown
    if (fits && drawable(whole)) shown.push(whole)
    else if (perCall) return { refused: fits ? `malformed` : `arguments_too_large` }
    else if (`text` in whole) shown.push({ name, text: cutLines(whole.text), cut: true })
    else shown.push({ name, data: Array.isArray(value) ? `list` : `object`, size: items.length })
  }
  const all = shown.reduce((n, a) => n + shownLength(a), 0)
  if (shown.length > fixture.maxArguments || all > fixture.maxShownCharacters) return { refused: `arguments_too_large` }
  return { shown }
}

/** A destination id a person can be shown as it is. */
export const destinationIdOk = (id: string): boolean =>
  length(id) <= fixture.destinationIdMax && /^[\p{Alphabetic}\p{N}!-[\]-~]+( [\p{Alphabetic}\p{N}!-[\]-~]+)*$/u.test(id) && !/[ᅟᅠㅤﾠ]/u.test(id)
