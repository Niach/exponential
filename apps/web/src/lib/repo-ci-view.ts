import type { NestedNode } from "@exponential_app/eui"
import { REPO_PAGE_COPY } from "@exp/domain-contract/repo-page"
import {
  REPO_CI_COPY,
  REPO_CI_TEST_IDS,
  repoCiSwitches,
  secretName,
  type RepoRunInput,
} from "@exp/domain-contract/repo-ci"

// #EXP-1617 E4 part 4 (fixtures/repo-ci.json): the repo page's Runs tab and
// the CI section of its Settings tab as genUI trees (the core catalog's
// Row, Section, SettingsRow, ChipInput, Switch, Chip, Dialog/Drawer,
// Form, Input, FormActions, AlertDialog), painted by `<CiSurface>` like the
// run page and the runner section. Every rule comes from
// `@exp/domain-contract/repo-ci`; this file only lays the fixture's LAYOUT
// out. Node ids = the fixture's `testIds` (`data-xui-id`).

const C = REPO_CI_COPY.ci
const IDS = REPO_CI_TEST_IDS

/** repo-page.json `copy.checks[state].tone` → the theme's colour token. */
const DOT: Record<string, string> = {
  green: `$color.success`,
  amber: `$color.warning`,
  red: `$color.destructive`,
}

/** Events the trees fire (`onAction` names). */
export const REPO_CI_EVENTS = {
  openRun: `repo-run-open`,
  required: `repo-ci-required`,
  githubStatuses: `repo-ci-github-statuses`,
  actionsRunners: `repo-ci-actions-runners`,
  pullRequestSecrets: `repo-ci-pull-request-secrets`,
  confirmPullRequestSecrets: `repo-ci-confirm-pull-request-secrets`,
  cancelPullRequestSecrets: `repo-ci-cancel-pull-request-secrets`,
  addSecret: `repo-ci-add-secret`,
  saveSecret: `repo-ci-save-secret`,
  cancelSecret: `repo-ci-cancel-secret`,
  deleteSecret: `repo-ci-delete-secret`,
  confirmDelete: `repo-ci-confirm-delete`,
  cancelDelete: `repo-ci-cancel-delete`,
} as const

/** The data model paths the CI section binds. */
export const REPO_CI_PATHS = {
  required: `/required`,
  secretOpen: `/secretOpen`,
  secretName: `/secret/name`,
  secretValue: `/secret/value`,
  deleteOpen: `/deleteOpen`,
  pullRequestSecretsOpen: `/pullRequestSecretsOpen`,
  /** #EXP-2861: the switch is bound, so a cancelled confirm puts it back. */
  pullRequestSecrets: `/pullRequestSecrets`,
} as const

/** `secretName`'s rule as the Input's regex check (≤ 128). */
export const SECRET_NAME_PATTERN = `^[A-Z_][A-Z0-9_]{0,127}$`

const toIso = (value: Date | string | null | undefined): string | null =>
  value == null ? null : typeof value === `string` ? value : value.toISOString()

/** A synced `ci_runs` row as the reference reads it. */
export function repoRunInput(run: {
  id: string
  number: number
  name: string
  sha: string
  ref?: string | null
  trigger: string
  state: string
  conclusion?: string | null
  startedAt?: Date | string | null
  completedAt?: Date | string | null
}): RepoRunInput {
  return {
    id: run.id,
    number: run.number,
    name: run.name,
    sha: run.sha,
    ref: run.ref ?? null,
    trigger: run.trigger,
    state: run.state,
    conclusion: run.conclusion ?? null,
    startedAt: toIso(run.startedAt),
    completedAt: toIso(run.completedAt),
  }
}

export interface RepoCiSecret {
  name: string
  updatedAt: string
}

export interface RepoCiSectionInput {
  phone: boolean
  provider: string
  /** The member who shared the repo or a team owner. */
  manager: boolean
  /** #EXP-2861: a team owner (the only one who turns pull request secrets on). */
  owner: boolean
  pipelines: Array<{ name: string; runId: string; state: string }>
  suggestions: readonly string[]
  /** null = still loading (the Secrets section waits, the rest shows). */
  secrets: readonly RepoCiSecret[] | null
  config: { githubStatuses?: boolean; actionsRunners?: boolean; pullRequestSecrets?: boolean }
  busy: boolean
}

function pipelinesNode(pipelines: RepoCiSectionInput[`pipelines`]): NestedNode {
  if (pipelines.length === 0) {
    return { id: IDS.pipelines, component: `Text`, props: { text: C.noPipeline, variant: `muted` } }
  }
  const checks = REPO_PAGE_COPY.checks as Record<string, { label: string; tone: string }>
  return {
    id: IDS.pipelines,
    component: `Stack`,
    props: { direction: `vertical`, gap: `none`, align: `stretch` },
    children: pipelines.map((p) => {
      const check = checks[p.state] ?? checks.pending!
      return {
        id: `${IDS.pipelines}.${p.runId}`,
        component: `Row`,
        props: { title: p.name },
        slots: {
          trailing: {
            id: `${IDS.pipelines}.${p.runId}.state`,
            component: `Chip`,
            props: { label: check.label, dot: DOT[check.tone] ?? `$color.mutedForeground` },
          },
        },
      }
    }),
  }
}

function deleteButton(id: string, name: unknown, disabled: boolean): NestedNode {
  return {
    id,
    component: `Button`,
    props: { label: C.secrets.delete, variant: `ghost`, size: `sm`, disabled },
    on: { press: { event: { name: REPO_CI_EVENTS.deleteSecret, context: { name } } } },
  }
}

/** #EXP-2532: Secrets as its own `Section` (count = the secrets), a `Row`
 *  per secret (meta = updated, relative; managers: a ghost sm Delete
 *  trailing) on every form factor, Add secret = the Section's action. */
function secretsSection(input: RepoCiSectionInput): NestedNode[] {
  const { phone, manager, busy } = input
  // Still loading: the Section waits (no empty list flashing).
  if (input.secrets === null) return []
  const secrets = input.secrets
  const children: NestedNode[] =
    secrets.length === 0
      ? [{ id: `${IDS.secrets}-empty`, component: `Text`, props: { text: C.secrets.empty, variant: `muted` } }]
      : secrets.map((s) => ({
          id: `${IDS.secrets}.${s.name}`,
          component: `Row`,
          props: { title: s.name, meta: { "@call": `formatRelativeTime`, args: { value: s.updatedAt } } },
          ...(manager ? { slots: { trailing: deleteButton(`${IDS.secrets}.${s.name}.delete`, s.name, busy) } } : {}),
        }))
  const section: NestedNode = {
    id: IDS.secrets,
    component: `Section`,
    props: {
      title: C.secrets.title,
      ...(secrets.length > 0 ? { count: secrets.length } : {}),
      ...(manager ? { actionLabel: C.secrets.add } : {}),
    },
    ...(manager ? { on: { action: { event: { name: REPO_CI_EVENTS.addSecret } } } } : {}),
    children,
  }
  if (!manager) return [section]
  const form: NestedNode = {
    id: `repo-ci-secret-form`,
    component: `Form`,
    props: { name: `secret`, busy },
    on: { submit: { event: { name: REPO_CI_EVENTS.saveSecret } } },
    children: [
      {
        id: `repo-ci-secret-name`,
        component: `Input`,
        props: {
          label: C.secrets.name,
          name: `name`,
          value: { "@path": REPO_CI_PATHS.secretName },
          validateOn: `change`,
        },
        "@checks": [
          {
            condition: { "@call": `regex`, args: { value: { "@path": REPO_CI_PATHS.secretName }, pattern: SECRET_NAME_PATTERN } },
            message: C.secrets.invalid,
          },
        ],
      },
      {
        id: `repo-ci-secret-value`,
        component: `Input`,
        props: {
          label: C.secrets.value,
          name: `value`,
          type: `password`,
          value: { "@path": REPO_CI_PATHS.secretValue },
        },
        "@checks": [{ condition: { "@call": `required`, args: { value: { "@path": REPO_CI_PATHS.secretValue } } } }],
      },
      {
        id: `repo-ci-secret-actions`,
        component: `FormActions`,
        props: { submit: C.secrets.save, cancel: true },
        on: { cancel: { event: { name: REPO_CI_EVENTS.cancelSecret } } },
      },
    ],
  }
  // The overlays sit beside the Section, not in it: a Section rules a
  // hairline between its children, so a closed overlay would draw one.
  return [
    section,
    {
      id: `repo-ci-secret-dialog`,
      component: phone ? `Drawer` : `Dialog`,
      props: { title: C.secrets.add, open: { "@path": REPO_CI_PATHS.secretOpen } },
      children: [form],
    },
    {
      id: `repo-ci-delete-secret`,
      component: `AlertDialog`,
      props: {
        title: C.secrets.deleteTitle,
        confirmLabel: C.secrets.deleteConfirm,
        cancelLabel: C.secrets.cancel,
        destructive: true,
        open: { "@path": REPO_CI_PATHS.deleteOpen },
      },
      on: {
        confirm: { event: { name: REPO_CI_EVENTS.confirmDelete } },
        cancel: { event: { name: REPO_CI_EVENTS.cancelDelete } },
      },
    },
  ]
}

/** The CI and Secrets sections of the Settings tab (repo-ci.json SETTINGS TAB). */
export function repoCiSectionTree(input: RepoCiSectionInput): NestedNode {
  const disabled = !input.manager || input.busy
  const children: NestedNode[] = [
    pipelinesNode(input.pipelines),
    {
      id: `repo-ci-required-row`,
      component: `SettingsRow`,
      props: { label: C.required.label, description: C.required.description, stackBelow: `md` },
      children: [
        {
          id: IDS.required,
          component: `ChipInput`,
          props: {
            name: IDS.required,
            values: { "@path": REPO_CI_PATHS.required },
            placeholder: C.required.placeholder,
            suggestions: input.suggestions.map((name) => ({ label: name, value: name })),
            disabled,
          },
          on: { change: { event: { name: REPO_CI_EVENTS.required } } },
        },
      ],
    },
    ...repoCiSwitches(input.provider).map(
      (key): NestedNode => ({
        id: `${IDS[key]}-row`,
        component: `SettingsRow`,
        props: { label: C[key].label, description: C[key].description },
        children: [
          {
            id: IDS[key],
            component: `Switch`,
            props: {
              label: ``,
              name: IDS[key],
              checked: key === `pullRequestSecrets` ? { "@path": REPO_CI_PATHS.pullRequestSecrets } : input.config[key] === true,
              // #EXP-2861: only an owner turns pull request secrets on; a manager may turn them off.
              disabled: disabled || (key === `pullRequestSecrets` && !input.owner && input.config[key] !== true),
            },
            on: { change: { event: { name: REPO_CI_EVENTS[key] } } },
          },
        ],
      })
    ),
  ]
  const ci: NestedNode = { id: IDS.ci, component: `Section`, props: { title: C.section }, children }
  return {
    id: `repo-ci-settings`,
    component: `Stack`,
    props: { direction: `vertical`, gap: `md`, align: `stretch` },
    children: [ci, ...secretsSection(input), ...(input.manager ? [pullRequestSecretsConfirm()] : [])],
  }
}

/** #EXP-2861: switching pull request secrets on asks first (the warning). */
function pullRequestSecretsConfirm(): NestedNode {
  return {
    id: `repo-ci-pull-request-secrets-confirm`,
    component: `AlertDialog`,
    props: {
      title: C.pullRequestSecrets.confirmTitle,
      description: C.pullRequestSecrets.confirmDescription,
      confirmLabel: C.pullRequestSecrets.confirm,
      cancelLabel: C.secrets.cancel,
      destructive: true,
      open: { "@path": REPO_CI_PATHS.pullRequestSecretsOpen },
    },
    on: {
      confirm: { event: { name: REPO_CI_EVENTS.confirmPullRequestSecrets } },
      cancel: { event: { name: REPO_CI_EVENTS.cancelPullRequestSecrets } },
    },
  }
}

/** The config patch a section event writes (null = nothing to write). */
export function repoCiConfigAfter(
  current: { requiredChecks: readonly string[]; githubStatuses: boolean; actionsRunners: boolean; pullRequestSecrets?: boolean },
  event: string,
  payload: Record<string, unknown> | undefined
): { requiredChecks?: string[]; githubStatuses?: boolean; actionsRunners?: boolean; pullRequestSecrets?: boolean } | null {
  const p = payload ?? {}
  if (event === REPO_CI_EVENTS.required && Array.isArray(p.values)) {
    const next: string[] = []
    for (const raw of p.values) {
      const name = String(raw).trim()
      if (name && name.length <= 255 && !next.includes(name)) next.push(name)
    }
    const same = next.length === current.requiredChecks.length && next.every((n, i) => n === current.requiredChecks[i])
    return same ? null : { requiredChecks: next.slice(0, 64) }
  }
  if (event === REPO_CI_EVENTS.githubStatuses && typeof p.checked === `boolean`) {
    return p.checked === current.githubStatuses ? null : { githubStatuses: p.checked }
  }
  if (event === REPO_CI_EVENTS.actionsRunners && typeof p.checked === `boolean`) {
    return p.checked === current.actionsRunners ? null : { actionsRunners: p.checked }
  }
  if (event === REPO_CI_EVENTS.pullRequestSecrets && typeof p.checked === `boolean`) {
    return p.checked === (current.pullRequestSecrets ?? false) ? null : { pullRequestSecrets: p.checked }
  }
  return null
}

/** The secret a Form `submit` carries (null = refused by `secretName` or empty). */
export function secretFromSubmit(payload: Record<string, unknown> | undefined): { name: string; value: string } | null {
  const values = (payload?.values ?? {}) as Record<string, unknown>
  const name = typeof values.name === `string` ? values.name.trim() : ``
  const value = typeof values.value === `string` ? values.value : ``
  if (!secretName(name) || value.length === 0) return null
  return { name, value }
}
