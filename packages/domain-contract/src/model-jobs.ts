// #AOS-4: ONE MODEL PER JOB: the setting, its picker rows and what a job runs
// on. Pure and byte-locked by `fixtures/model-jobs.json`, whose `$comment`
// holds the rules; this is the reference every mirror replays.

import contract from "../contract.json" with { type: "json" }
import fixture from "../fixtures-runtime/model-jobs.json" with { type: "json" }

export type ModelJob = `interface` | `computerUse` | `fallback`

/** A job's pick. `email` names the account; without one, any signed-in login
 *  of the agent does (Computer use never has one: the session's own login). */
export type ModelPick =
  | { kind: `off` }
  | { kind: `local`; id: string }
  | { kind: `account`; agent: string; email?: string; model: string }

/** The stored setting; an absent job reads as its `preset`. */
export type ModelJobs = { [J in ModelJob]?: ModelPick }

interface JobSpec {
  job: ModelJob
  title: string
  subtitle: string | null
  icon: string
  off: boolean
  local: boolean
  account: boolean
  fallsBack: boolean
  whenLocal: boolean
  preset: ModelPick
}

export const MODEL_JOBS = fixture.jobs as JobSpec[]
export const MODEL_JOBS_COPY = fixture.copy
export const LOCAL_MODELS = fixture.locals as { id: string; name: string }[]
export const LOCAL_LOW_RAM = fixture.localLowRam as { model: string; insteadOf: string; belowRamMb: number }
export const ACCOUNT_MODELS = fixture.models as { agent: string; model: string; label: string }[]

const JOB = Object.fromEntries(MODEL_JOBS.map((spec) => [spec.job, spec])) as Record<ModelJob, JobSpec>
const RETIRED = contract.codingModel.retired as Record<string, string>

const isObject = (value: unknown): value is Record<string, unknown> =>
  typeof value === `object` && value !== null && !Array.isArray(value)

function clampPick(spec: JobSpec, input: unknown): ModelPick | null {
  if (!isObject(input)) return null
  if (input.kind === `off`) return spec.off ? { kind: `off` } : null
  if (input.kind === `local`) {
    const known = LOCAL_MODELS.find((local) => local.id === input.id)
    return spec.local && known ? { kind: `local`, id: known.id } : null
  }
  if (input.kind !== `account` || typeof input.model !== `string`) return null
  const model = Object.hasOwn(RETIRED, input.model) ? RETIRED[input.model] : input.model
  const known = ACCOUNT_MODELS.find((entry) => entry.agent === input.agent && entry.model === model)
  if (!known) return null
  const email = spec.account && typeof input.email === `string` ? input.email.trim() : ``
  if ([...email].length > fixture.emailMax) return null
  return { kind: `account`, agent: known.agent, ...(email ? { email } : {}), model: known.model }
}

/** The clamp of the server and of every reader: a job or pick it doesn't know
 *  is dropped, never an error. */
export function clampModelJobs(input: unknown): ModelJobs {
  const out: ModelJobs = {}
  if (!isObject(input)) return out
  for (const spec of MODEL_JOBS) {
    const pick = clampPick(spec, input[spec.job])
    if (pick) out[spec.job] = pick
  }
  return out
}

/** The job's pick, its preset when none is stored. */
export function modelPick(jobs: unknown, job: ModelJob): ModelPick {
  return clampModelJobs(jobs)[job] ?? JOB[job].preset
}

const emailKey = (email: string | null | undefined) => (email ?? ``).trim().toLowerCase()

/** Whether the job is there at all: a `whenLocal` one waits for a local model
 *  of ours, unless a pick is stored for it. */
const isShown = (spec: JobSpec, jobs: ModelJobs, locals: LocalModel[]) =>
  !spec.whenLocal || jobs[spec.job] !== undefined || locals.length > 0

/** The option key a picker holds for a pick. */
export function modelPickKey(pick: ModelPick): string {
  if (pick.kind === `off`) return `off`
  if (pick.kind === `local`) return `local:${pick.id}`
  return `account:${pick.agent}:${pick.model}:${emailKey(pick.email)}`
}

/** A model of `LOCAL_MODELS` whose adapter is on a computer (without it the
 *  model isn't listed); `installed` = the model is there too. */
export interface LocalModel {
  id: string
  installed: boolean
}

export interface AgentLogin {
  agent: string
  email?: string | null
  signedIn: boolean
}

// ---- the picker rows ------------------------------------------------------

export interface ModelJobsContext {
  jobs: unknown
  /** The logins of the person's computers (one computer's when `here`). */
  accounts: AgentLogin[]
  locals: LocalModel[]
  /** The client is the computer itself. */
  here: boolean
}

export interface ModelOption {
  key: string
  label: string
  description: string | null
  pick: ModelPick
}

export interface ModelJobRow {
  job: ModelJob
  title: string
  subtitle: string | null
  icon: string
  value: string
  options: ModelOption[]
}

function option(pick: ModelPick, ctx: ModelJobsContext): ModelOption {
  const key = modelPickKey(pick)
  if (pick.kind === `off`) return { key, label: MODEL_JOBS_COPY.off, description: null, pick }
  if (pick.kind === `local`) {
    const has = ctx.locals.some((local) => local.id === pick.id && local.installed)
    const copy = MODEL_JOBS_COPY.local
    return {
      key,
      label: LOCAL_MODELS.find((local) => local.id === pick.id)?.name ?? pick.id,
      description: !has ? copy.absent : ctx.here ? copy.here : copy.elsewhere,
      pick,
    }
  }
  const known = ACCOUNT_MODELS.find((entry) => entry.agent === pick.agent && entry.model === pick.model)
  return { key, label: known?.label ?? pick.model, description: pick.email ?? null, pick }
}

/** The rows, in order. */
export function modelJobsView(ctx: ModelJobsContext): ModelJobRow[] {
  const jobs = clampModelJobs(ctx.jobs)
  return MODEL_JOBS.filter((spec) => isShown(spec, jobs, ctx.locals)).map((spec) => {
    const picks: ModelPick[] = spec.off ? [{ kind: `off` }] : []
    for (const { id } of LOCAL_MODELS) {
      if (spec.local && ctx.locals.some((local) => local.id === id)) picks.push({ kind: `local`, id })
    }
    if (spec.account) {
      for (const { agent, email, signedIn } of ctx.accounts) {
        const address = email?.trim()
        if (!signedIn) continue
        for (const entry of ACCOUNT_MODELS) {
          if (entry.agent === agent) picks.push({ kind: `account`, agent, ...(address ? { email: address } : {}), model: entry.model })
        }
      }
    } else {
      for (const { agent, model } of ACCOUNT_MODELS) picks.push({ kind: `account`, agent, model })
    }
    const stored = jobs[spec.job] ?? spec.preset
    // A pick no list offers now (its login is gone) stays visible as it is.
    picks.push(stored)
    const options = new Map<string, ModelOption>()
    for (const pick of picks) {
      const next = option(pick, ctx)
      if (!options.has(next.key)) options.set(next.key, next)
    }
    return {
      job: spec.job,
      title: spec.title,
      subtitle: spec.subtitle,
      icon: spec.icon,
      value: modelPickKey(stored),
      options: [...options.values()],
    }
  })
}

/** The event a row's Select fires: context `{job}`, payload the option's key. */
export const MODEL_JOBS_PICK = `modelJob`

/** The rows as the ONE genUI document every client draws; each Select is
 *  bound at `/jobs/<job>` (`modelJobsData`). `SettingsRow` = the control's own
 *  row: air around it, the whole sentence. It never stacks and gives the
 *  picker at most 60 % of itself. All pickers are 280 px (or those 60 %), so
 *  they line up; on a phone each is as wide as its text, unless the list is
 *  wide enough (520 px) for the 280. */
export function modelJobsTree(rows: ModelJobRow[]) {
  return {
    id: `model_jobs`,
    component: `Section`,
    children: rows.map((row) => ({
      id: `model_job_${row.job}`,
      component: `Stack`,
      props: { direction: `horizontal`, align: `center`, gap: `sm` },
      style: { paddingLeft: `$spacing.md` },
      children: [
        { id: `model_job_${row.job}_icon`, component: `Icon`, props: { name: row.icon, size: `sm` } },
        {
          id: `model_job_${row.job}_row`,
          component: `SettingsRow`,
          props: { label: row.title, ...(row.subtitle ? { description: row.subtitle } : {}) },
          style: {
            flexGrow: 1,
            flexShrink: 1,
            minWidth: 0,
            paddingLeft: 0,
            paddingRight: `$spacing.md`,
            paddingTop: `$spacing.sm`,
            paddingBottom: `$spacing.sm`,
          },
          children: [
            {
              id: `model_job_${row.job}_pick`,
              component: `Select`,
              style: {
                width: 280,
                maxWidth: `100%`,
                "@media (form-factor: phone)": { width: `100%` },
                "@media (min-width: 520px)": { minWidth: 280, maxWidth: 280 },
              },
              props: {
                name: `model_job_${row.job}`,
                value: { "@path": `/jobs/${row.job}` },
                options: row.options.map(({ key, label, description }) => ({
                  label,
                  value: key,
                  ...(description ? { description, selectedLabel: `${label} · ${description}` } : {}),
                })),
              },
              on: { change: { event: { name: MODEL_JOBS_PICK, context: { job: row.job } } } },
            },
          ],
        },
      ],
    })),
  }
}

/** The document's data. */
export function modelJobsData(rows: ModelJobRow[]) {
  return { jobs: Object.fromEntries(rows.map((row) => [row.job, row.value])) }
}

/** A synced device row, as far as the rows need it. */
export interface ModelJobsDevice {
  agentAccounts?: unknown
  models?: unknown
}

const entries = (value: unknown): Record<string, unknown>[] => (Array.isArray(value) ? value.filter(isObject) : [])

/** The logins and local models of the person's own computers, for a client
 *  that is none of them. */
export function modelJobsFleet(devices: ModelJobsDevice[]): Pick<ModelJobsContext, `accounts` | `locals`> {
  const accounts: AgentLogin[] = []
  for (const agent of new Set(ACCOUNT_MODELS.map((entry) => entry.agent))) {
    const emails = new Set<string>()
    for (const { agentAccounts } of devices) {
      const account = isObject(agentAccounts) ? agentAccounts[agent] : null
      if (!isObject(account)) continue
      const profiles = entries(account.profiles)
      for (const login of profiles.length > 0 ? profiles : [account]) {
        if (login.signedIn !== true || login.health === `signed_out` || login.health === `needs_relogin`) continue
        emails.add(emailKey(typeof login.email === `string` ? login.email : null))
      }
    }
    for (const email of [...emails].sort()) accounts.push({ agent, email: email || null, signedIn: true })
  }
  const items = devices.flatMap(({ models }) => entries(isObject(models) ? models.items : null)).filter((item) => item.kind === `ui`)
  const locals = LOCAL_MODELS.flatMap(({ id }) => {
    const reports = items.filter((item) => item.id === id)
    return reports.length > 0 ? [{ id, installed: reports.some((item) => item.state === `installed`) }] : []
  })
  return { accounts, locals }
}

// ---- what a job runs on ---------------------------------------------------

export interface ModelAvailability {
  accounts: AgentLogin[]
  locals: LocalModel[]
  /** The llama.cpp runtime is installed. */
  localRuntime: boolean
  /** Total RAM in MiB; absent or null = unknown. */
  ramMb?: number | null
}

export type ModelRun = Exclude<ModelPick, { kind: `off` }>
export type ModelSkip = `noLogin` | `notDownloaded` | `noAdapter` | `noRuntime`

export interface ModelChain {
  /** The job isn't Off. */
  on: boolean
  /** The usable models, in the order they are tried. */
  chain: ModelRun[]
  /** What was passed over and why. */
  skipped: { pick: ModelPick; reason: ModelSkip }[]
}

function resolve(spec: JobSpec, pick: ModelPick, a: ModelAvailability): ModelRun | ModelSkip | null {
  if (pick.kind === `off`) return null
  if (pick.kind === `account`) {
    if (!spec.account) return pick
    const email = emailKey(pick.email)
    const signedIn = a.accounts.some(
      (login) => login.signedIn && login.agent === pick.agent && (!email || emailKey(login.email) === email)
    )
    return signedIn ? pick : `noLogin`
  }
  const installed = (id: string) => a.locals.some((local) => local.id === id && local.installed)
  const small = a.ramMb != null && a.ramMb < LOCAL_LOW_RAM.belowRamMb
  const id = small && pick.id === LOCAL_LOW_RAM.insteadOf && installed(LOCAL_LOW_RAM.model) ? LOCAL_LOW_RAM.model : pick.id
  if (!a.locals.some((local) => local.id === id)) return `noAdapter`
  if (!installed(id)) return `notDownloaded`
  return a.localRuntime ? { kind: `local`, id } : `noRuntime`
}

/** What `job` runs on here: its pick, then (when it `fallsBack`) the
 *  Emergency fallback. */
export function modelChain(jobs: unknown, job: ModelJob, a: ModelAvailability): ModelChain {
  const spec = JOB[job]
  const stored = clampModelJobs(jobs)
  const pick = stored[job] ?? spec.preset
  const out: ModelChain = { on: pick.kind !== `off`, chain: [], skipped: [] }
  if (!out.on) return out
  const tries: [JobSpec, ModelPick][] = [[spec, pick]]
  if (spec.fallsBack && isShown(JOB.fallback, stored, a.locals)) tries.push([JOB.fallback, stored.fallback ?? JOB.fallback.preset])
  const seen = new Set<string>()
  for (const [as, next] of tries) {
    const run = resolve(as, next, a)
    if (run === null) continue
    const key = modelPickKey(typeof run === `string` ? next : run)
    if (seen.has(key)) continue
    seen.add(key)
    if (typeof run === `string`) out.skipped.push({ pick: next, reason: run })
    else out.chain.push(run)
  }
  return out
}

// ---- the settings before #AOS-4 -------------------------------------------

export interface ModelSaves {
  /** The last picks the server has. */
  saved: ModelJobs
  /** On their way, in the order they were made. */
  sent: { n: number; job: ModelJob; pick: ModelPick }[]
  /** The number of the last pick made. */
  last: number
}

export const modelSaves = (saved: ModelJobs): ModelSaves => ({ saved, sent: [], last: 0 })

/** A pick made now; its number is the new `last`. */
export const pickModel = (saves: ModelSaves, job: ModelJob, pick: ModelPick): ModelSaves => ({
  ...saves,
  sent: [...saves.sent, { n: saves.last + 1, job, pick }],
  last: saves.last + 1,
})

/** The answer to pick `n`; one a newer save overtook changes nothing. */
export function modelAnswered(saves: ModelSaves, n: number, saved: boolean): ModelSaves {
  const done = saves.sent.find((sent) => sent.n === n)
  if (!done) return saves
  if (!saved) return { ...saves, sent: saves.sent.filter((sent) => sent !== done) }
  return {
    ...saves,
    saved: { ...saves.saved, [done.job]: done.pick },
    sent: saves.sent.filter((sent) => sent.job !== done.job || sent.n > n),
  }
}

/** What the page shows. */
export const shownModelJobs = (saves: ModelSaves): ModelJobs =>
  saves.sent.reduce<ModelJobs>((jobs, { job, pick }) => ({ ...jobs, [job]: pick }), saves.saved)

export interface LegacyModelSettings {
  computerUseModel?: string | null
  genuiModel?: string | null
  genuiFallback?: string | null
}

/** What a computer chose before #AOS-4, or {} when it never chose: the old
 *  files write their defaults out too, so a default is no choice; the default
 *  fallback goes along only with a local interface model. They named no login,
 *  so neither do the picks. */
export function modelJobsFromLegacy(old: LegacyModelSettings): ModelJobs {
  const { model: haiku, smallLocal } = fixture.legacy
  const isLocal = (value: string) => value === `local` || value.startsWith(`local:`)
  const pick = (value: string): ModelPick => {
    if (value === `off`) return { kind: `off` }
    if (isLocal(value)) {
      const small = smallLocal.some((suffix) => value.endsWith(suffix))
      return { kind: `local`, id: small ? LOCAL_LOW_RAM.model : LOCAL_LOW_RAM.insteadOf }
    }
    return { kind: `account`, agent: `claude`, model: value }
  }
  const fallback = old.genuiFallback || haiku
  return clampModelJobs({
    ...(old.genuiModel ? { interface: pick(old.genuiModel) } : {}),
    ...(old.computerUseModel && old.computerUseModel !== haiku ? { computerUse: pick(old.computerUseModel) } : {}),
    ...(isLocal(old.genuiModel ?? ``) || fallback !== haiku ? { fallback: pick(fallback) } : {}),
  })
}
