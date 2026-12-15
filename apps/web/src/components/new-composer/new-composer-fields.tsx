import { AccountPicker, BOARD_FALLBACK_COLOR, cn, useIsMobile, type AccountPickerOption } from "@exp/ui"
import type { ComposerField } from "@exp/domain-contract/new-composer"
import { SCOPE_SELECT_COPY } from "@exp/domain-contract/scope-picker"
import { GenuiSelect } from "@/components/genui-select"
import { CONTEXT_COPY } from "@/components/composer-context-row"
import { ScopePicker } from "@/components/scope-picker"
import { IssuePropertiesPanel } from "@/components/issue-properties-panel"
import { accountPickerOptions } from "@/components/launch-dialog/composer-plus-menu"
import { contextRow } from "@exp/domain-contract/composer-context-row"
import {
  CLI_DEFAULT_EFFORT,
  deviceModelChoices,
  effortLabel,
  modelChoices,
  modelLabel,
} from "@/components/launch-dialog/launch-options-pane"
import { isLocalAgent, type SteerDevice } from "@/lib/steer-devices"
import { TeamStatusesProvider } from "@/hooks/use-team-statuses"
import { useTeamUsers } from "@/hooks/use-team-data"
import { useMyAgentConversation } from "@/hooks/use-agent-row"
import { accountOptionKey, flattenAccounts } from "@/lib/accounts/account-option"
import { agentEffortValues, defaultModelFor } from "@/lib/coding-launch-prefs"
import type { NewComposerModel } from "@/components/new-composer/use-new-composer"

// #EXP-2696 (new-composer.json BOTTOM ROW): what the selected tab needs,
// left to right (`composerBottomRow`): the Issue tab's team > board pick
// FIRST, then the issue property chips; an agent's device and account (its
// own, READ-ONLY) and its model; a device's repository, model + effort and
// account. Every value is THE genUI Select `triggerVariant: subtle`;
// read-only = the same Select `readOnly` (plain muted text, no chevron, no
// lock, never opens). Each value ellipsizes; the row scrolls behind a fade
// before the action cluster ever shrinks. An account PICK is THE account
// picker (EXP-872), never a plain Select: its rows carry each login's usage.

/** The `.xui-container` of a content-sized surface has no intrinsic width
 *  (#EXP-2663): lift it so the trigger hugs its text. */
const HUG = `[&_.xui-container]:w-max! [&_.xui-container]:[container-type:normal]!`

interface FieldOption {
  value: string
  label: string
  icon?: string
  hint?: string
  description?: string
  section?: string
  disabled?: boolean
}

export interface FieldPick {
  id: string
  title: string
  placeholder: string
  value: string | null
  options: readonly FieldOption[]
  readOnly?: boolean
  /** The read-only value's reason (tooltip / accessibility label). */
  reason?: string
  disabled?: boolean
  onChange?: (value: string) => void
  /** An account pick's logins: drawn by THE account picker (its usage rows). */
  accounts?: readonly AccountPickerOption[]
}

/** One bottom-row value: THE Select, subtle or read-only. */
export function FieldSelect({ pick }: { pick: FieldPick }) {
  const isMobile = useIsMobile()
  return (
    <span
      // Never narrower than its (capped, ellipsized) trigger: the hugging
      // trigger would paint over its neighbour; past the cap the row scrolls.
      className={cn(`inline-flex shrink-0`, isMobile && `min-h-11 items-center`, HUG)}
      data-testid={`new-composer-field-${pick.id}`}
      data-readonly={pick.readOnly || undefined}
      title={pick.readOnly ? pick.reason : undefined}
      aria-label={pick.readOnly && pick.reason ? `${pick.title}: ${pick.reason}` : undefined}
    >
      {pick.accounts && !pick.readOnly && pick.onChange ? (
        <AccountPicker
          value={pick.value}
          options={pick.accounts}
          onChange={pick.onChange}
          mobileTitle={pick.title}
          disabled={pick.disabled}
          align="start"
          // The row's other picks are subtle Selects: same size and tone.
          className="text-sm text-muted-foreground"
          data-testid="new-composer-account-picker"
        />
      ) : (
      <GenuiSelect
        surfaceId={`new-composer-${pick.id}`}
        disabled={pick.disabled}
        style={{ maxWidth: isMobile ? 132 : 200 }}
        props={{
          name: pick.id,
          label: pick.title,
          triggerVariant: `subtle`,
          placeholder: pick.placeholder,
          title: pick.title,
          align: `start`,
          popupMinWidth: 240,
          searchable: pick.options.length > 8,
          value: pick.value ?? ``,
          options: pick.options.map((option) => ({ ...option })),
          ...(pick.readOnly ? { readOnly: true } : {}),
        }}
        onChange={(value) => pick.onChange?.(Array.isArray(value) ? (value[0] ?? ``) : value)}
      />
      )}
    </span>
  )
}

/** The fields of the selected tab, in `composerBottomRow` order. */
export function NewComposerFields({ model, me, disabled }: { model: NewComposerModel; me: string | null; disabled?: boolean }) {
  const { target, bottomRow } = model
  if (target.kind === `issue`) return <IssueFields model={model} disabled={disabled} />
  if (target.kind === `agent`) return <AgentFields model={model} me={me} fields={bottomRow.fields} />
  return <DeviceFields model={model} fields={bottomRow.fields} disabled={disabled} />
}

function IssueFields({ model, disabled }: { model: NewComposerModel; disabled?: boolean }) {
  const { issue, teams } = model
  const teamId = issue.board?.teamId
  const { users } = useTeamUsers(teamId)
  return (
    <>
      <span className={cn(`inline-flex min-w-0 shrink-0`, HUG)} data-testid="new-composer-field-teamBoard">
        <ScopePicker
          mode="teamBoard"
          teams={teams.filter((team) => issue.boards.some((board) => board.teamId === team.id))}
          boards={issue.boards}
          value={{ teamId: teamId ?? null, boardId: issue.boardId, teamIds: null }}
          title={SCOPE_SELECT_COPY.createTitle}
          disabled={disabled || issue.creating}
          subtle
          onPick={(option) => {
            if (option.board) issue.setBoard(option.board)
          }}
        />
      </span>
      {teamId && (
        <TeamStatusesProvider teamId={teamId}>
          <IssuePropertiesPanel
            variant="subtle"
            className="flex-nowrap gap-1 px-0 py-0"
            status={issue.status}
            onStatusChange={issue.setStatus}
            priority={issue.priority as never}
            onPriorityChange={issue.setPriority}
            assigneeId={issue.assigneeId}
            assigneeAgentId={issue.assigneeAgentId}
            onAssigneeChange={issue.setAssignee}
            users={users}
            teamId={teamId}
            selectedLabelIds={issue.labelIds}
            onToggleLabel={issue.toggleLabel}
            dueDate={null}
            onDueDateSelect={() => {}}
            boardColor={issue.board?.color ?? BOARD_FALLBACK_COLOR}
            boardPrefix={issue.board?.prefix ?? ``}
            hideBoard
            hideDueDate
            creatableOnly
            disabled={disabled || issue.creating}
          />
        </TeamStatusesProvider>
      )}
    </>
  )
}

function AgentFields({ model, me, fields }: { model: NewComposerModel; me: string | null; fields: readonly ComposerField[] }) {
  const { launch } = model
  const recipient = launch.recipient
  const device = launch.recipientDevice ?? null
  const logins = device ? flattenAccounts(device) : []
  const login = logins.find((option) => option.id === recipient?.account) ?? logins.find((option) => option.isLastUsed)
  const cli = recipient?.cli === `codex` ? `codex` : `claude`
  const conversation = useMyAgentConversation(recipient?.id ?? null, me)
  const pinned = recipient?.model ?? null
  // The pick rides the message (`sessions.send({agentId, model})`): the
  // conversation's model from that turn on, created or resumed.
  // Every model is named (owner 2026-10-15, contract `deviceAgentDefaults`):
  // nothing picked yet = the model the agent's next turn runs on, the
  // contract default when neither the definition nor its conversation pins one.
  const current = pinned ?? model.agentModel ?? (conversation as { model?: string | null } | null)?.model ?? defaultModelFor(cli)
  const choices = modelChoices(cli)
  const reason = recipient ? `${recipient.name}'s own` : undefined
  const picks: Record<string, FieldPick> = {
    device: {
      id: `device`,
      title: CONTEXT_COPY.deviceTitle,
      placeholder: CONTEXT_COPY.noDevice,
      readOnly: true,
      reason,
      value: device?.deviceId ?? null,
      options: device ? [{ value: device.deviceId, label: device.deviceLabel, icon: device.kind === `server` ? `ui-server` : `ui-device` }] : [],
    },
    account: {
      id: `account`,
      title: CONTEXT_COPY.accountTitle,
      placeholder: cli === `codex` ? `Codex` : `Claude`,
      readOnly: true,
      reason,
      value: login ? `login` : null,
      options: login ? [{ value: `login`, label: login.email, icon: `settings-account` }] : [],
    },
  }
  return (
    <>
      {fields.map((field) => {
        if (field.id === `model`) {
          const readOnly = field.mode === `read`
          return (
            <FieldSelect
              key={field.id}
              pick={{
                id: `model`,
                title: `Model`,
                placeholder: `Model`,
                readOnly,
                reason: pinned ? reason : undefined,
                value: current,
                options: choices.map((choice) => ({ value: choice.value, label: choice.label })),
                onChange: model.setAgentModel,
              }}
            />
          )
        }
        const pick = picks[field.id]
        return pick ? <FieldSelect key={field.id} pick={pick} /> : null
      })}
    </>
  )
}

function DeviceFields({ model, fields, disabled }: { model: NewComposerModel; fields: readonly ComposerField[]; disabled?: boolean }) {
  const { launch: launchModel } = model
  const { launch } = launchModel
  const current = launch.model || defaultModelFor(launch.agent)
  const effort = launch.effortValue || CLI_DEFAULT_EFFORT
  const picks: Record<string, FieldPick[]> = {
    repository: [
      {
        id: `repository`,
        title: `Repository`,
        placeholder: launchModel.repoOptions.length === 0 ? `No repository` : `Repository`,
        value: launchModel.repoId || null,
        disabled: disabled || launchModel.repoOptions.length === 0,
        options: launchModel.repoOptions.map((option) => ({ value: option.value, label: option.label, icon: `ui-repository` })),
        onChange: launchModel.setRepoId,
      },
    ],
    // new-composer.json `bottomRow.device`: model + effort = ONE Select
    // (iOS `modelEffortSelect`): a row per model and effort, the CLI default
    // effort = the model alone; the trigger always names the model.
    model: [
      {
        id: `model`,
        title: `Model`,
        placeholder: modelEffortLabel(current, effort),
        value: `${current}|${effort}`,
        disabled,
        options: modelEffortOptions(launch.agent, launch.device),
        onChange: (value) => {
          const [model, picked] = value.split(`|`)
          if (model) launch.setModel(model)
          launch.setEffortValue(picked ?? CLI_DEFAULT_EFFORT)
        },
      },
    ],
    account: [
      {
        id: `account`,
        title: CONTEXT_COPY.accountTitle,
        placeholder: launch.accountOptions.length === 0 ? (launch.agent === `codex` ? `Codex` : `Claude`) : CONTEXT_COPY.chooseAccount,
        value: launch.accountKey ?? null,
        disabled,
        options: launch.accountOptions.map((option) => ({
          value: accountOptionKey(option),
          label: option.email,
          icon: `settings-account`,
          hint: option.agent === `codex` ? `Codex` : `Claude`,
          ...(option.health === `needs_relogin` ? { description: `Sign in again`, disabled: true } : {}),
        })),
        accounts: accountPickerOptions(launch.accountOptions).map((option, index) =>
          launch.accountOptions[index]?.health === `needs_relogin` ? { ...option, disabled: true } : option
        ),
        onChange: launch.setAccountKey,
      },
    ],
  }
  return (
    <>
      {deviceTabFields(fields, launch.agent).flatMap((field) =>
        (picks[field.id] ?? []).map((pick) => <FieldSelect key={pick.id} pick={pick} />)
      )}
    </>
  )
}

/** #EXP-2746 (phone-runner.json): a device tab's fields for `agent`. A
 *  phone's local agent has no login (composer-context-row.json `local`:
 *  no account value) and runs on no repository (composer-menu.json
 *  `repositories`): its row is the model alone. */
export function deviceTabFields<T extends { id: string }>(fields: readonly T[], agent: string): T[] {
  if (!isLocalAgent(agent)) return [...fields]
  const row = contextRow({ surface: `launch`, recipient: `temporary`, local: true })
  return fields.filter((field) => field.id !== `repository` && !(field.id === `account` && row.account === null))
}

/** A device's model + effort row label: `Opus · High`; the CLI default
 *  effort = the model alone. */
export function modelEffortLabel(model: string, effort: string): string {
  const label = modelLabel(model)
  return effort === CLI_DEFAULT_EFFORT ? label : `${label} · ${effortLabel(effort)}`
}

/** Every model × effort of `agent` as one Select's rows (`model|effort`).
 *  #EXP-2746: on a phone (`device`), a local model it does not hold is a
 *  disabled row (`deviceModelChoices`); the local agent has no effort, so
 *  one row per model. */
export function modelEffortOptions(agent: string, device?: Pick<SteerDevice, `models`>): FieldOption[] {
  const efforts = [CLI_DEFAULT_EFFORT, ...agentEffortValues(agent)]
  return deviceModelChoices(agent, device).flatMap((choice) =>
    efforts.map((effort) => ({
      value: `${choice.value}|${effort}`,
      label: modelEffortLabel(choice.value, effort),
      ...(choice.disabled ? { disabled: true } : {}),
    })),
  )
}
