// VAPP-194 (eApps E1, spec docs/spec/apps.md §4.5): typed effects. One
// expression language at two levels:
//
// - EXPRESSIONS ARE PURE (bindings, `visible`, computed fields, query
//   params): `validatePackage` refuses a write or host function in any of
//   them, with the path and the reason (`functionEffect`, src/cel.ts).
// - ACTIONS (`actions: {<name>: {params?, steps}}`) are the only place a
//   package writes. A Button's `on.press` names one as the function call
//   `actions_<name>` (its args = the params). The steps run IN ORDER against
//   ONE snapshot (the params, the surface data at the press, the member, the
//   clock): `require`, `records_upsert`, `records_delete`, `set` and `call`
//   (a host function from `functions`). Running them is pure: `runAction`
//   returns the PLAN (the record writes, the data sets, the host calls) or
//   the one error that discards the whole action. The host then commits the
//   writes as ONE unit (`RecordStore.batch`, one Postgres transaction on the
//   Exponential server), applies the sets, and runs the calls.
// - VAPP-271: a `call` step may name its answer (`result: <name>`). It runs
//   when the plan reaches it, before the commit: `runAction` answers
//   `{pending}` for the first one not in `ctx.results`, the host runs it and
//   runs the action again over the same snapshot with the answer added, so
//   later steps read it as `results.<name>`.
//
// The Rust core mirrors this file (`host::actions`); fixtures/actions.json
// locks the checks, the runs and the batch (TS, Rust, Swift, Kotlin).

import { EXPRESSION_LIMITS, isOptional, optionalType, checkExpression, evaluateCounted, effectWords, functionEffect, parseExpression, typeDisplay, typeName } from "../cel"
import type { ExprNode, ExprType, ExpressionEnv } from "../cel"
import type { PackageIssue } from "./package"
import { expressActions, sourceAllowed } from "./package"
import { parseSource } from "./sources"
import { NAVIGATE_FUNCTION } from "./screens"
import { RECORDS_SCHEME } from "./query"
import { literalType, rowOf, schemaType } from "./expressions"
import { validateRecord, validateRecordSchema, withoutNulls } from "./records"
import type { RecordSchema } from "./records"
import type { RecordRow } from "./query"
import { recordPolicy, recordRefusal, type AppAccessLevel } from "./record-policy"

/** Caps: actions per package, steps per action, and the evaluation steps
 *  ONE run may spend over all of its expressions (each expression keeps
 *  its own 10 000). */
export const ACTION_LIMITS = { actions: 32, steps: 64, maxSteps: 100_000 } as const
/** VAPP-271: a `call` step's `result` name (`results.<name>`). */
export const ACTION_RESULT_PATTERN = /^[a-z][A-Za-z0-9_]{0,31}$/
/** The step forms, by their one key. */
export const ACTION_STEP_KINDS: readonly string[] = [`require`, `records_upsert`, `records_delete`, `set`, `call`]
/** `^[a-z][A-Za-z0-9_]{0,31}$`: an action's name (`actions_<name>`). */
export const ACTION_NAME_PATTERN = /^[a-z][A-Za-z0-9_]{0,31}$/
/** The function-call prefix that runs a package action. */
export const ACTION_CALL_PREFIX = `actions_`
/** The host function a host commits an action's record writes through. */
export const RECORDS_BATCH_FUNCTION = `records_batch`

export type ActionWrite = { op: `upsert`; kind: string; data: Record<string, unknown>; id?: string } | { op: `delete`; id: string }

export interface ActionPlan {
  writes: ActionWrite[]
  sets: { path: string; value: unknown }[]
  calls: { name: string; args: Record<string, unknown> }[]
}

/** VAPP-271: the next `call` step with a `result` whose answer the host must get first. */
export interface PendingCall {
  step: number
  name: string
  args: Record<string, unknown>
  result: string
}

export type ActionResult = { plan: ActionPlan } | { error: string } | { pending: PendingCall }

/** The snapshot an action runs against. */
export interface ActionContext {
  /** The surface data model at the press (the `data` var). */
  data?: unknown
  /** The member pressing (the `me` var; null = unknown). */
  me?: string | null
  /** The clock (epoch ms) and the team zone, as for expressions. */
  now?: number
  offset?: ExpressionEnv[`offset`]
  /** The run's evaluation budget (default `ACTION_LIMITS.maxSteps`). */
  maxSteps?: number
  /** VAPP-271: the answers of the `call` steps with a `result` so far, by name. */
  results?: Record<string, unknown>
}

const isObject = (v: unknown): v is Record<string, unknown> => typeof v === `object` && v !== null && !Array.isArray(v)
const own = (o: Record<string, unknown>, k: string) => Object.prototype.hasOwnProperty.call(o, k)
const escape = (key: string) => key.replace(/~/g, `~0`).replace(/\//g, `~1`)
const POINTER = /^(\/([^/~]|~[01])*)*$/

/** The action a call name runs (`actions_log` → `log`), else null. */
export function actionCallName(call: string): string | null {
  return call.startsWith(ACTION_CALL_PREFIX) ? call.slice(ACTION_CALL_PREFIX.length) : null
}

/** A step's one key, or null. */
function stepKind(step: unknown): string | null {
  if (!isObject(step)) return null
  const keys = Object.keys(step).filter((k) => ACTION_STEP_KINDS.includes(k))
  return keys.length === 1 ? keys[0]! : null
}

/** The names a step expression reads, typed: `params` (the action's
 *  params schema), `data` (the surface data: open), `me` (a member id) and
 *  `results` (VAPP-271: the answers EARLIER steps name, each `dyn`). */
export function actionVarTypes(action: Record<string, unknown>, results: readonly string[] = []): Record<string, ExprType> {
  const schema = isObject(action.params) ? action.params : {}
  const params = rowOf(isObject(schema.properties) ? schema.properties : {}, schema.required)
  // VAPP-195: the surface data is untyped and the member may be unknown.
  return { params, data: optionalType(`dyn`), me: optionalType(`string`), results: Object.fromEntries(results.map((r) => [r, `dyn`])) }
}

/** May a value of type `t` land in a field of type `field`? */
function fits(field: ExprType, t: ExprType): boolean {
  // VAPP-195: a value that may be missing fits only a field that may be.
  if (isOptional(t)) return isOptional(field) && fits(field[`?`], t[`?`])
  if (isOptional(field)) return fits(field[`?`], t)
  if (field === `dyn` || t === `dyn` || t === `null`) return true
  // VAPP-271: a list of open items (an answer mapped) fits any list; the schema checks it when it runs.
  if (Array.isArray(field) && Array.isArray(t)) return fits(field[0]!, t[0]!)
  const textual = (x: ExprType) => x === `string` || x === `date` || x === `timestamp`
  if (textual(field)) return textual(t)
  return typeDisplay(field) === typeDisplay(t)
}

// ---------------------------------------------------------------------------
// Validation (validatePackage)
// ---------------------------------------------------------------------------

/** Every problem with a package's `actions`, and every action call
 *  (`actions_<name>`) its templates make. */
export function validatePackageActions(pkg: Record<string, unknown>): PackageIssue[] {
  const issues: PackageIssue[] = []
  const actions = pkg.actions
  if (actions !== undefined) {
    if (!isObject(actions)) issues.push({ path: `/actions`, message: `actions is an object of named actions` })
    else {
      const names = Object.keys(actions).sort()
      if (names.length > ACTION_LIMITS.actions) issues.push({ path: `/actions`, message: `at most ${ACTION_LIMITS.actions} actions` })
      for (const name of names) issues.push(...validateAction(pkg, name, actions[name], `/actions/${escape(name)}`))
    }
  }
  return issues
}

function validateAction(pkg: Record<string, unknown>, name: string, action: unknown, at: string): PackageIssue[] {
  const issues: PackageIssue[] = []
  if (!ACTION_NAME_PATTERN.test(name)) issues.push({ path: at, message: `an action name is a letter, then letters, digits and underscores` })
  if (!isObject(action)) return [...issues, { path: at, message: `an action is {params?, steps}` }]
  if (action.params !== undefined) issues.push(...validateRecordSchema(action.params, `${at}/params`, { params: true }))
  if (!Array.isArray(action.steps) || action.steps.length === 0) return [...issues, { path: `${at}/steps`, message: `steps is a non-empty array` }]
  if (action.steps.length > ACTION_LIMITS.steps) issues.push({ path: `${at}/steps`, message: `at most ${ACTION_LIMITS.steps} steps` })
  const records = isObject(pkg.records) ? pkg.records : {}
  const functions = Array.isArray(pkg.functions) ? (pkg.functions as unknown[]).filter((f): f is string => typeof f === `string`) : null
  // VAPP-271: a step reads the results of the steps before it.
  const named = new Map<string, number>()
  action.steps.forEach((step, i) => {
    issues.push(...validateStep(step, `${at}/steps/${i}`, actionVarTypes(action, [...named.keys()]), records, functions))
    if (!isObject(step) || step.result === undefined) return
    const here = `${at}/steps/${i}/result`
    if (stepKind(step) !== `call`) issues.push({ path: here, message: `result names a call's answer: only a call step has one` })
    else if (typeof step.result !== `string` || !ACTION_RESULT_PATTERN.test(step.result)) issues.push({ path: here, message: `a result name is a letter, then letters, digits and underscores` })
    else if (named.has(step.result)) issues.push({ path: here, message: `result ${step.result} is already named by step ${named.get(step.result)}` })
    else named.set(step.result, i)
  })
  return issues
}

/** An expression slot: a string = CEL (type-checked), anything else = a
 *  literal. The type, or null after an issue. */
function slot(value: unknown, at: string, types: Record<string, ExprType>, issues: PackageIssue[]): ExprType | null {
  if (typeof value !== `string`) return literalType(value)
  const checked = checkExpression(value, types)
  if (`error` in checked) {
    issues.push({ path: at, message: checked.error })
    return null
  }
  return checked.type
}

function validateStep(step: unknown, at: string, types: Record<string, ExprType>, records: Record<string, unknown>, functions: string[] | null): PackageIssue[] {
  const issues: PackageIssue[] = []
  const kind = stepKind(step)
  if (kind === null || !isObject(step)) return [{ path: at, message: `a step is one of ${ACTION_STEP_KINDS.join(`, `)}` }]
  const body = step[kind]
  const here = `${at}/${escape(kind)}`
  switch (kind) {
    case `require`: {
      if (typeof body !== `string`) issues.push({ path: here, message: `require is an expression` })
      else {
        const t = slot(body, here, types, issues)
        if (t !== null && t !== `bool` && t !== `dyn`) issues.push({ path: here, message: `require needs a bool, got ${typeDisplay(t)}` })
      }
      if (typeof step.message !== `string` || !step.message) issues.push({ path: `${at}/message`, message: `message is the text shown when the requirement fails` })
      return issues
    }
    case `records_upsert`: {
      if (!isObject(body)) return [{ path: here, message: `records_upsert is {kind, data, id?}` }]
      const kindName = typeof body.kind === `string` ? body.kind : ``
      const def = own(records, kindName) && isObject(records[kindName]) ? (records[kindName] as Record<string, unknown>) : null
      if (!def) issues.push({ path: `${here}/kind`, message: `records:${kindName} names no declared kind` })
      // VAPP-206: an id that may be missing = create or patch.
      let mayCreate = body.id === undefined
      if (body.id !== undefined) {
        const t = slot(body.id, `${here}/id`, types, issues)
        if (t !== null && !fits(optionalType(`string`), t)) issues.push({ path: `${here}/id`, message: `id is a string, got ${typeDisplay(t)}` })
        if (t !== null && isOptional(t)) mayCreate = true
      }
      if (!isObject(body.data)) return [...issues, { path: `${here}/data`, message: `data is an object of field expressions` }]
      const schema = def && isObject(def.schema) ? def.schema : null
      const props = schema && isObject(schema.properties) ? schema.properties : {}
      for (const field of Object.keys(body.data).sort()) {
        const fieldAt = `${here}/data/${escape(field)}`
        const t = slot(body.data[field], fieldAt, types, issues)
        if (!schema) continue
        if (!own(props, field)) {
          if (schema.additionalProperties !== true) issues.push({ path: fieldAt, message: `${field} is not in the schema of ${kindName}` })
          continue
        }
        const required = Array.isArray(schema.required) && schema.required.includes(field)
        const want = required ? schemaType(props[field]) : optionalType(schemaType(props[field]))
        if (t !== null && !fits(want, t)) issues.push({ path: fieldAt, message: `${field} is ${typeDisplay(want)}, got ${typeDisplay(t)}` })
      }
      // A create names every required field (a patch keeps the row's).
      if (schema && mayCreate && Array.isArray(schema.required))
        for (const field of schema.required) if (typeof field === `string` && !own(body.data, field)) issues.push({ path: `${here}/data`, message: `${field} is required by ${kindName}` })
      return issues
    }
    case `records_delete`: {
      if (!isObject(body) || body.id === undefined) return [{ path: here, message: `records_delete is {id}` }]
      const t = slot(body.id, `${here}/id`, types, issues)
      if (t !== null && !fits(`string`, t)) issues.push({ path: `${here}/id`, message: `id is a string, got ${typeDisplay(t)}` })
      return issues
    }
    case `set`: {
      if (!isObject(body) || typeof body.path !== `string` || !POINTER.test(body.path)) issues.push({ path: `${here}/path`, message: `path is a JSON pointer` })
      if (isObject(body)) slot(body.value ?? null, `${here}/value`, types, issues)
      return issues
    }
    case `call`: {
      if (typeof body !== `string` || !body) return [{ path: here, message: `call names a host function` }]
      const effect = functionEffect(body)
      if (effect === `write`) issues.push({ path: here, message: `${effectWords(body, effect)}: use a records_upsert, records_delete or set step` })
      else if (effect === `pure`) issues.push({ path: here, message: `${body} is pure: compute it in an expression` })
      else if (actionCallName(body) !== null) issues.push({ path: here, message: `an action never runs another action` })
      else if (body !== NAVIGATE_FUNCTION && functions !== null && !functions.some((p) => p === body || (p.endsWith(`*`) && body.startsWith(p.slice(0, -1)))))
        issues.push({ path: here, message: `${body} is not in the package's functions` })
      if (step.args !== undefined) {
        if (!isObject(step.args)) issues.push({ path: `${at}/args`, message: `args is an object of expressions` })
        else for (const k of Object.keys(step.args).sort()) slot(step.args[k], `${at}/args/${escape(k)}`, types, issues)
      }
      return issues
    }
  }
  return issues
}

/** VAPP-194: every function call in a template's PURE places (component
 *  props, a call's args, an event's context) is pure; an action's
 *  `functionCall` may name a host or write function, and an
 *  `actions_<name>` one names a declared action. */
export function validatePackageEffects(pkg: Record<string, unknown>): PackageIssue[] {
  const issues: PackageIssue[] = []
  if (!isObject(pkg.templates)) return issues
  const actions = isObject(pkg.actions) ? pkg.actions : {}
  // #VAPP-324: a format 7 screens package's presses name the engine's actions (their args are the engine's to check).
  const express = expressActions(pkg)
  const pure = (value: unknown, at: string) => {
    if (Array.isArray(value)) return value.forEach((v, i) => pure(v, `${at}/${i}`))
    if (!isObject(value)) return
    if (typeof value[`@call`] === `string`) {
      const effect = functionEffect(value[`@call`])
      if (effect !== `pure`) issues.push({ path: `${at}/@call`, message: `${effectWords(value[`@call`], effect)}: a binding is pure, name an action in on.press` })
    }
    for (const [k, v] of Object.entries(value)) pure(v, `${at}/${escape(k)}`)
  }
  for (const [id, template] of Object.entries(pkg.templates)) {
    if (!isObject(template) || !Array.isArray(template.components)) continue
    template.components.forEach((c, i) => {
      if (!isObject(c)) return
      const at = `/templates/${escape(id)}/components/${i}`
      for (const [k, v] of Object.entries(c)) {
        if (k !== `on`) {
          pure(v, `${at}/${escape(k)}`)
          continue
        }
        if (!isObject(v)) continue
        for (const [event, handler] of Object.entries(v)) {
          const hat = `${at}/on/${escape(event)}`
          if (!isObject(handler)) continue
          for (const [hk, hv] of Object.entries(handler)) {
            if (hk !== `functionCall` || !isObject(hv)) {
              pure(hv, `${hat}/${escape(hk)}`)
              continue
            }
            const call = typeof hv[`@call`] === `string` ? hv[`@call`] : ``
            const action = actionCallName(call)
            if (action !== null && (express ? !express.includes(action) : !own(actions, action))) issues.push({ path: `${hat}/functionCall/@call`, message: `action ${action} names no package action` })
            // VAPP-204: a press's args are the action's params; a bind's source is one the package may follow.
            if (action !== null && !express && own(actions, action) && isObject(actions[action])) issues.push(...pressArgIssues(action, actions[action] as Record<string, unknown>, hv.args, `${hat}/functionCall/args`))
            if (call === `bind`) issues.push(...bindSourceIssues(pkg, hv.args, `${hat}/functionCall/args`))
            for (const [fk, fv] of Object.entries(hv)) if (fk !== `@call`) pure(fv, `${hat}/functionCall/${escape(fk)}`)
          }
        }
      }
    })
  }
  return issues
}

/** VAPP-204: a press's `actions_<name>` args against the action's params:
 *  every key a param (unless the schema allows additional properties),
 *  every required param given, a literal scalar of the param's type (a
 *  dynamic value is checked when it runs). */
function pressArgIssues(name: string, action: Record<string, unknown>, args: unknown, at: string): PackageIssue[] {
  if (args !== undefined && !isObject(args)) return [{ path: at, message: `args is an object of action ${name}'s params` }]
  const issues: PackageIssue[] = []
  const schema = isObject(action.params) ? action.params : {}
  const props = isObject(schema.properties) ? schema.properties : {}
  const required = Array.isArray(schema.required) ? schema.required.filter((f): f is string => typeof f === `string`) : []
  const given = isObject(args) ? args : {}
  for (const key of Object.keys(given).sort()) {
    const here = `${at}/${escape(key)}`
    if (!own(props, key)) {
      if (schema.additionalProperties !== true) issues.push({ path: here, message: `${key} is not a param of action ${name}` })
      continue
    }
    const v = given[key]
    if (typeof v !== `string` && typeof v !== `number` && typeof v !== `boolean`) continue
    const want = required.includes(key) ? schemaType(props[key]) : optionalType(schemaType(props[key]))
    const t = literalType(v)
    if (!fits(want, t)) issues.push({ path: here, message: `${key} is ${typeDisplay(want)}, got ${typeDisplay(t)}` })
  }
  for (const field of required) if (!own(given, field)) issues.push({ path: at, message: `${field} is required by action ${name}` })
  return issues
}

/** VAPP-204: a `bind` press's literal source, checked like a template
 *  binding: a scheme:name URI, in the package's `sources`, a declared kind
 *  and a package query. */
function bindSourceIssues(pkg: Record<string, unknown>, args: unknown, at: string): PackageIssue[] {
  if (!isObject(args) || typeof args.source !== `string`) return []
  const source = args.source
  const here = `${at}/source`
  const parsed = parseSource(source)
  if (!parsed) return [{ path: here, message: `source is a scheme:name URI` }]
  const issues: PackageIssue[] = []
  if (Array.isArray(pkg.sources) && pkg.sources.every((x) => typeof x === `string`) && !sourceAllowed(pkg.sources as string[], source)) issues.push({ path: here, message: `source ${source} is not in the package's sources` })
  if (parsed.scheme === RECORDS_SCHEME) {
    if (!isObject(pkg.records) || !own(pkg.records, parsed.name)) issues.push({ path: here, message: `records:${parsed.name} names no declared kind` })
    const query = parsed.params.query
    if (query !== undefined && (!isObject(pkg.queries) || !own(pkg.queries, query))) issues.push({ path: here, message: `query ${query} names no package query` })
  }
  return issues
}

// ---------------------------------------------------------------------------
// Running (pure: the plan, or the one error)
// ---------------------------------------------------------------------------

class ActionFailure extends Error {}
const failAction = (message: string): never => {
  throw new ActionFailure(message)
}

const issueText = (issues: PackageIssue[]) => issues.map((i) => `${i.path || `/`} ${i.message}`).join(`; `)

/** VAPP-207: a bad param in words (the toast): `stage must be one of a, b`. */
const paramIssueText = (issues: PackageIssue[]) =>
  issues
    .map((i) => {
      const field = i.path.replace(/^\//, ``)
      if (i.message === `required` || i.message === `not in the schema`) return `${field} is ${i.message}`
      return `${field} must be ${i.message.startsWith(`one of `) ? i.message.replaceAll(`|`, `, `) : i.message}`
    })
    .join(`; `)

/** Run a package action against one snapshot: its plan, or the error that
 *  discards it whole (a false `require` = its message; else `step <i>: …`). */
export function runAction(pkg: Record<string, unknown>, name: string, params: unknown, ctx: ActionContext = {}): ActionResult {
  const actions = isObject(pkg.actions) ? pkg.actions : {}
  const action = own(actions, name) && isObject(actions[name]) ? (actions[name] as Record<string, unknown>) : null
  if (!action || !Array.isArray(action.steps)) return { error: `no action ${name}` }
  const p = params === undefined || params === null ? {} : params
  if (!isObject(p)) return { error: `params is an object` }
  if (isObject(action.params)) {
    // VAPP-206: an optional param left "" (a Select unpicked) passes as absent.
    const required = Array.isArray(action.params.required) ? action.params.required : []
    const given = Object.fromEntries(Object.entries(p).filter(([k, v]) => v !== `` || required.includes(k)))
    const issues = validateRecord(action.params as unknown as RecordSchema, given)
    if (issues.length) return { error: paramIssueText(issues) }
  }
  const results = ctx.results ?? {}
  const vars: Record<string, unknown> = { params: p, data: ctx.data ?? null, me: ctx.me ?? null, results }
  let pending: PendingCall | null = null
  const records = isObject(pkg.records) ? pkg.records : {}
  let budget = ctx.maxSteps ?? ACTION_LIMITS.maxSteps
  const plan: ActionPlan = { writes: [], sets: [], calls: [] }
  try {
    action.steps.every((step, i) => {
      const where = `step ${i}`
      const spend = (n: number) => {
        budget -= n
        if (budget < 0) failAction(`${where}: action step limit exceeded`)
      }
      spend(1)
      const value = (v: unknown): unknown => {
        if (typeof v !== `string`) return v
        const parsed = parseExpression(v)
        if (`error` in parsed) return failAction(`${where}: ${parsed.error}`)
        const cap = Math.min(EXPRESSION_LIMITS.maxSteps, budget)
        const { result, steps } = evaluateCounted(parsed.ast as ExprNode, vars, { now: ctx.now, offset: ctx.offset, maxSteps: cap })
        if (`error` in result) {
          if (result.error === `step limit exceeded` && cap === budget) failAction(`${where}: action step limit exceeded`)
          failAction(`${where}: ${result.error}`)
        }
        spend(steps)
        return (result as { value: unknown }).value
      }
      const kind = stepKind(step)
      if (kind === null || !isObject(step)) return failAction(`${where}: a step is one of ${ACTION_STEP_KINDS.join(`, `)}`)
      const body = step[kind]
      switch (kind) {
        case `require`: {
          const ok = value(body)
          if (typeof ok !== `boolean`) failAction(`${where}: require needs a bool, got ${typeName(ok)}`)
          if (!ok) failAction(typeof step.message === `string` && step.message ? step.message : `${where}: requirement failed`)
          return true
        }
        case `records_upsert`: {
          if (!isObject(body) || !isObject(body.data)) return failAction(`${where}: records_upsert is {kind, data, id?}`)
          const kindName = typeof body.kind === `string` ? body.kind : ``
          const def = own(records, kindName) && isObject(records[kindName]) ? (records[kindName] as Record<string, unknown>) : null
          if (!def || !isObject(def.schema)) return failAction(`${where}: records: no kind ${kindName}`)
          let id: string | undefined
          // VAPP-206: a null or empty id = a create, a string = a patch.
          if (body.id !== undefined) {
            const v = value(body.id)
            if (v !== null && typeof v !== `string`) failAction(`${where}: id is a string, got ${typeName(v)}`)
            if (v) id = v as string
          }
          const schema = def.schema as unknown as RecordSchema
          const required = Array.isArray(schema.required) ? schema.required : []
          const data: Record<string, unknown> = {}
          for (const field of Object.keys(body.data).sort()) {
            const raw = body.data[field]
            const v = value(raw)
            // VAPP-206: absent stays absent. An expression's null (a param left
            // out) writes nothing; "" in an optional field (an unpicked Select,
            // an emptied Input) is no value. On a patch a literal null and that
            // "" clear the field.
            const none = v === null || (v === `` && !required.includes(field))
            if (none && (id === undefined || (v === null && typeof raw === `string`))) continue
            data[field] = none ? null : v
          }
          // A patch is checked field by field (the store merges and checks the row).
          const issues = validateRecord(id === undefined ? schema : { ...schema, required: [] }, data)
          if (issues.length) failAction(`${where}: records: ${issueText(issues)}`)
          plan.writes.push(id === undefined ? { op: `upsert`, kind: kindName, data } : { op: `upsert`, kind: kindName, data, id })
          return true
        }
        case `records_delete`: {
          if (!isObject(body)) return failAction(`${where}: records_delete is {id}`)
          const v = value(body.id)
          if (typeof v !== `string` || !v) failAction(`${where}: id is a string, got ${typeName(v)}`)
          plan.writes.push({ op: `delete`, id: v as string })
          return true
        }
        case `set`: {
          if (!isObject(body) || typeof body.path !== `string` || !POINTER.test(body.path)) return failAction(`${where}: path is a JSON pointer`)
          plan.sets.push({ path: body.path, value: value(body.value ?? null) })
          return true
        }
        case `call`: {
          if (typeof body !== `string` || functionEffect(body) !== `host` || actionCallName(body) !== null) return failAction(`${where}: call names a host function`)
          const args: Record<string, unknown> = {}
          if (isObject(step.args)) for (const k of Object.keys(step.args).sort()) args[k] = value(step.args[k])
          if (typeof step.result !== `string`) {
            plan.calls.push({ name: body, args })
            return true
          }
          // VAPP-271: an answered result is bound; the first unanswered one stops the run.
          if (own(results, step.result)) return true
          pending = { step: i, name: body, args, result: step.result }
          return false
        }
      }
      return true
    })
  } catch (e) {
    if (e instanceof ActionFailure) return { error: e.message }
    throw e
  }
  return pending ? { pending } : { plan }
}

// ---------------------------------------------------------------------------
// The batch (one unit on a RecordStore)
// ---------------------------------------------------------------------------

export interface BatchOptions {
  /** The package's kinds (each write is checked against its schema). */
  records: Record<string, unknown> | undefined
  /** The writer (a create's `createdBy` and author). */
  me?: string | null
  /** eApps R3: the writer's team role; set = every write is judged by its
   *  kind's policy and `access` (record-policy.json), unset = not judged
   *  (the server judges). */
  role?: string | null
  /** The writer's app access (absent = write). */
  access?: AppAccessLevel
  /** The instant every row of the batch is stamped with. */
  now: string
  /** A new row's id (the `i`-th create of the batch). */
  newId: (i: number) => string
}

/** Apply a batch of writes to `rows`, all or nothing: the new rows and each
 *  write's id, or the first refusal (`write <i>: …`) with `rows` untouched.
 *  A patch merges onto its row and the merged row is checked. */
export function applyRecordBatch(rows: readonly RecordRow[], writes: readonly ActionWrite[], options: BatchOptions): { rows: RecordRow[]; ids: string[] } | { error: string } {
  let out = [...rows]
  const ids: string[] = []
  let creates = 0
  for (const [i, w] of writes.entries()) {
    const where = `write ${i}`
    const viewer = { id: options.me ?? null, role: options.role ?? null, access: options.access }
    const judge = (kind: string, op: `create` | `update` | `delete`, row?: RecordRow) => (options.role === undefined ? null : recordRefusal(recordPolicy(options.records?.[kind]), op, viewer, row))
    // A row the writer may not read is not there for them (no leak by refusal text).
    const find = (id: string) => out.find((r) => r.id === id && (options.role === undefined || recordRefusal(recordPolicy(options.records?.[r.kind]), `read`, viewer, r) === null))
    if (w.op === `delete`) {
      const row = find(w.id)
      if (!row) return { error: `${where}: record ${w.id} not found` }
      const refusal = judge(row.kind, `delete`, row)
      if (refusal) return { error: `${where}: ${refusal}` }
      out = out.filter((r) => r.id !== w.id)
      ids.push(w.id)
      continue
    }
    const def = options.records && own(options.records, w.kind) && isObject(options.records[w.kind]) ? (options.records[w.kind] as Record<string, unknown>) : null
    if (!def || !isObject(def.schema)) return { error: `${where}: records: no kind ${w.kind}` }
    const schema = def.schema as unknown as RecordSchema
    if (w.id !== undefined) {
      const base = find(w.id)
      if (!base) return { error: `${where}: record ${w.id} not found` }
      if (base.kind !== w.kind) return { error: `${where}: record ${w.id} is not of kind ${w.kind}` }
      const refusal = judge(w.kind, `update`, base)
      if (refusal) return { error: `${where}: ${refusal}` }
      const data = { ...base.data, ...w.data }
      const issues = validateRecord(schema, data)
      if (issues.length) return { error: `${where}: records: ${issueText(issues)}` }
      out = out.map((r) => (r.id === w.id ? { ...r, data, updatedAt: options.now } : r))
      ids.push(w.id)
      continue
    }
    const refusal = judge(w.kind, `create`)
    if (refusal) return { error: `${where}: ${refusal}` }
    const created = withoutNulls(w.data)
    const issues = validateRecord(schema, created)
    if (issues.length) return { error: `${where}: records: ${issueText(issues)}` }
    const id = options.newId(creates++)
    out.push({ id, kind: w.kind, data: created, createdBy: options.me ?? null, authorId: options.me ?? null, createdAt: options.now, updatedAt: options.now })
    ids.push(id)
  }
  return { rows: out, ids }
}
