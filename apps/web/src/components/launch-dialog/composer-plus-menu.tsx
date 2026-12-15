import { useMemo, useRef, useState } from "react"
import type { IconConcept } from "@exp/icons"
import {
  AccountOptionRow,
  Button,
  ComposerTool,
  Menu,
  PickerMenuRows,
  SearchList,
  choicePickerItems,
  conceptIcon,
  devicePickerItems,
  getActionIcon,
  repositoryPickerItems,
  useIsMobile,
  type AccountPickerOption,
  type DevicePickerDevice,
  type MenuEntry,
  type PickerItem,
  type RepositoryPickerRow,
  type ValueChoice,
} from "@exp/ui"
import type { LaunchComposerModel } from "@/hooks/use-launch-composer"
import { GenuiSelect } from "@/components/genui-select"
import { DESIGN_PICK_COPY } from "@exp/domain-contract/design-systems"
import type { McpServerList } from "@/lib/mcp-servers"
import { agentEffortValues } from "@/lib/coding-launch-prefs"
import { ComposerIssuePicker } from "@/components/launch-dialog/issue-picker"
import { IssuePickerBody } from "@/components/issue-picker-host"
import { useIssueRefs, type ResolvedIssueRef } from "@/components/issue-ref-provider"
import {
  CLI_DEFAULT_EFFORT,
  deviceModelChoices,
  effortLabel,
} from "@/components/launch-dialog/launch-options-pane"
import { isLocalAgent } from "@/lib/steer-devices"
import { McpServerMenuRows } from "@/components/launch-dialog/mcp-server-picker"
import { SkillSearchList, type SkillPickerRow } from "@/components/launch-dialog/skill-picker"
import { skillsMenuValue } from "@exp/domain-contract/skills"
import { healthBadgeLabel } from "@/lib/agent-usage"
import { accountOptionKey, type AccountOption } from "@/lib/accounts/account-option"
import { ISSUE_SEARCH_NO_RESULTS, ISSUE_SEARCH_PLACEHOLDER } from "@/lib/issue-search"
import { filterSlashPrompts, promptSlashName, type SlashPrompt } from "@/lib/steer-commands"
import {
  COMPOSER_MENU_TEST_IDS,
  COMPOSER_FILE_CHOICES,
  COMPOSER_PLUS_LABEL,
  COMPOSER_TEAM_ROW,
  composerFileChoiceTestId,
  composerMenuLayout,
  composerMenuRowTestId,
  implementButtonLabel,
  type ComposerFileChoiceId,
  type ComposerMenuRow,
  type ComposerMenuSurface,
} from "@/components/launch-dialog/composer-menu"

// EXP-1249 / S-3: EVERY composer's ONE "+" (composer-menu.json, the launch
// composer, a session's and an agent chat's: `surface`), its only tool: Photo
// or file, Issue › (launch: the implement subject; session/agent: THE issue
// search list, a pick inserts `#IDENT` at the caret), Prompts › (#EXP-1434:
// THE search list over the team's prompts, a pick = the `/` menu's pick), the
// RUNNER submenus
// over THE existing pickers' rows (Device ›, Account ›, Model ›, Repository ›;
// each a search list, value = the picked label) and, on a Temporary-session
// launch, the work picks (Effort ›, MCP servers ›, Computer use),
// as ONE `Menu`: a dropdown at the "+" from md up, the bottom sheet of the
// same rows on a phone (submenus as pushed pages). Which rows show, their
// order, glyphs and copy are `composer-menu.ts` (fixture-locked ×4); this
// file binds each row to the composer model. No options line, no inline
// tools (S-3).

const UiAddIcon = conceptIcon(`ui-add`)

const CLI_DEFAULT_LABEL = `CLI default`

/** SLOP-28: the submenus are the search list (`composer-menu.json`
 *  `submenuRowHeight` × `submenuMaxRows`), at one width. On a pointer they
 *  open to the side on hover or →, ← and Escape close back (`Menu`'s
 *  submenu body); on a phone they push as pages. */
const SUBMENU_LIST_CLASS = `w-[26rem] p-0`
const SUBMENU_PICKER_CLASS = `w-[20rem] p-0`

/** The work picks a Temporary-session launch reads and writes
 *  (`LaunchOptions`). */
export interface ComposerOptionsBinding {
  agent: string
  effortValue: string
  setEffortValue: (value: string) => void
  computerUse: boolean
  setComputerUse: (value: boolean) => void
  computerUseAvailable: boolean
  mcpServers: McpServerList
  mcpServerIds: string[]
  toggleMcpServer: (id: string) => void
  mcpConnectHref: (serverId: string) => string | null
  /** #EXP-1659: the team's skills and the run's pick (skills.json). */
  skills: readonly SkillPickerRow[]
  skillIds: string[]
  toggleSkill: (id: string) => void
}

/** #FEED-316 (composer-menu.json `conditions.computerUsePick`): THE
 *  Computer use toggle of a send to an agent (the turn's pick), offered off
 *  the agent's own device. */
export interface ComposerComputerUseBinding {
  on: boolean
  available: boolean
  onChange: (value: boolean) => void
}

/** S-3: the runner submenus, each present only where it can change
 *  (composer-menu.json `conditions`: device / account / model). */
export interface ComposerRunnerBinding {
  device?: {
    value: string | null
    devices: readonly DevicePickerDevice[]
    onChange: (deviceId: string) => void
  }
  account?: {
    value: string | null
    options: readonly AccountPickerOption[]
    onChange: (key: string) => void
  }
  model?: {
    value: string | null
    models: readonly ValueChoice[]
    onChange: (value: string) => void
  }
  /** Shown only while the team has more than one repository. */
  repository?: {
    value: string | null
    repositories: readonly RepositoryPickerRow[]
    onChange: (repositoryId: string) => void
  }
}

/** EXP-872: a device's logins as THE account picker's rows (brand mark +
 *  email, the agent implied by the pick); the launch composer's Account ›
 *  and an app editor's (#EXP-1729) alike. */
export function accountPickerOptions(options: readonly AccountOption[]): AccountPickerOption[] {
  return options.map((option) => ({
    key: accountOptionKey(option),
    agent: option.agent,
    email: option.email,
    // EXP-849: health beats everything else in the row.
    hint: healthBadgeLabel(option.health) ?? undefined,
    limits: option.limits,
  }))
}

/** Issue ›: the launch's implement subject, or (a session, an agent chat)
 *  THE issue search list whose pick inserts `#IDENT` at the caret. */
export type ComposerIssueBinding =
  | {
      kind: `implement`
      teamId: string
      eligibleIssues: LaunchComposerModel[`eligibleIssues`]
      checkedIssues: LaunchComposerModel[`checkedIssues`]
      /** The picked issue ids' count (the subject's, ahead of the rows). */
      checkedCount: number
      toggleIssue: (issueId: string) => void
      /** #EXP-2696: the New composer's picks are chips in the text: no
       *  Implement button (the menu stays open while picking). */
      noImplementButton?: boolean
      /** #EXP-2696: the row's own name there (+ › Context). */
      label?: string
    }
  | {
      kind: `insert`
      onPick: (identifier: string) => void
    }

/** Prompts › (#EXP-1434): the team's prompts in the `/` menu's order; a
 *  pick does what picking it in that composer's `/` menu does. */
export interface ComposerPromptsBinding {
  prompts: readonly SlashPrompt[]
  onPick: (prompt: SlashPrompt) => void
}

/** MCP servers › on an agent chat (#EXP-1793, composer-menu.json
 *  `mcpPick`): the conversation's pick over the team's servers. */
export interface ComposerMcpBinding {
  /** `teamName`: #EXP-2079, a pick over several teams names each row's. */
  servers: readonly (McpServerList[number] & { teamName?: string | null })[]
  selectedIds: readonly string[]
  onToggle: (id: string) => void
  connectHref: (serverId: string) => string | null
}

/** #EXP-2763: the + menu's Team row (a phone's New composer). */
export interface ComposerTeamRowBinding {
  /** `teamFilterLabel`: All teams, a name, {n} teams. */
  value: string
  onOpen: () => void
}

const TeamRowChevron = conceptIcon(`ui-chevron-right`)

/** #EXP-2772 (composer-menu.json `design-system`, design-systems.json
 *  `composerPick`): a new session's Design pick. */
export interface ComposerDesignBinding {
  options: readonly { value: string; label: string }[]
  value: string
  label: string
  onChange: (value: string) => void
}

/** A phone's Design row opens THE genUI Select as its sheet (the + closes
 *  first), the Team row's way (#EXP-2763). */
function DesignSheet({ design, open, onOpenChange }: { design: ComposerDesignBinding; open: boolean; onOpenChange: (open: boolean) => void }) {
  return (
    <span data-testid={`${composerMenuRowTestId(`design-system`)}-sheet`} className="inline-flex">
      <GenuiSelect
        surfaceId="composer-design-system"
        hideTrigger
        open={open}
        onOpenChange={onOpenChange}
        props={{
          name: `designSystem`,
          label: DESIGN_PICK_COPY.title,
          title: DESIGN_PICK_COPY.title,
          value: design.value,
          options: design.options.map((option) => ({ ...option })),
        }}
        onChange={(next) => {
          const value = Array.isArray(next) ? next[0] : next
          if (typeof value === `string`) design.onChange(value)
        }}
      />
    </span>
  )
}

/** THE "+" of every composer ×4. */
export function ComposerOptionsMenu({
  surface,
  agent,
  temporary = false,
  options,
  runner = {},
  issues,
  prompts,
  mcp,
  computerUse,
  onAttach,
  disabled,
  rowsDisabled,
  highlighted,
  team,
  design,
}: {
  surface: ComposerMenuSurface
  /** The agent CLI the picks are for (`codexLabel`). */
  agent: string
  /** Launch: the agent row picks Temporary session (the work rows show). */
  temporary?: boolean
  /** Launch while temporary: the work picks. */
  options?: ComposerOptionsBinding
  runner?: ComposerRunnerBinding
  issues?: ComposerIssueBinding
  /** Prompts ›, shown while the team has a prompt. */
  prompts?: ComposerPromptsBinding
  /** An agent chat's MCP servers › (the launch reads `options`). */
  mcp?: ComposerMcpBinding
  /** #FEED-316: a send to an agent's Computer use (a Temporary launch reads
   *  `options`). */
  computerUse?: ComposerComputerUseBinding
  /** Opens a file chooser (the composer owns the hidden inputs); no
   *  choice = any file. */
  onAttach: (choice?: ComposerFileChoiceId) => void
  disabled?: boolean
  /** The rows read but cannot change (an ended session). */
  rowsDisabled?: boolean
  /** The "+" reads as active (a subject or a pending file is up). */
  highlighted?: boolean
  /** #EXP-2763 (`teamsPick.phoneRow`): a phone's New composer's team
   *  filter, the FIRST row; a press closes the + and opens its Select. */
  team?: ComposerTeamRowBinding
  /** #EXP-2772: a Temporary launch's Design pick (no binding = no row). */
  design?: ComposerDesignBinding
}) {
  const [open, setOpen] = useState(false)
  const teamPicked = useRef(false)
  const [designOpen, setDesignOpen] = useState(false)
  const isPhone = useIsMobile()
  const checkedCount = issues?.kind === `implement` ? issues.checkedCount : 0
  const work = surface === `launch` && temporary && options !== undefined
  // #EXP-2746 (phone-runner.json): a phone's local agent has no effort, MCP
  // servers, skills or repository (its Account and Computer use rows are absent: no
  // login, no cap).
  const local = isLocalAgent(agent)
  // #EXP-1793: the MCP servers pick, a temporary launch's or an agent chat's.
  const mcpBinding: ComposerMcpBinding | undefined =
    surface === `agent`
      ? mcp
      : work
        ? {
            servers: options.mcpServers,
            selectedIds: options.mcpServerIds,
            onToggle: options.toggleMcpServer,
            connectHref: options.mcpConnectHref,
          }
        : undefined

  // #FEED-316: Computer use, a temporary launch's run pick or an agent send's turn pick.
  const computerUseBinding: ComposerComputerUseBinding | undefined = work
    ? { on: options.computerUse, available: options.computerUseAvailable, onChange: options.setComputerUse }
    : surface === `session`
      ? undefined
      : computerUse

  const effortOptions: ValueChoice[] = [
    { value: CLI_DEFAULT_EFFORT, label: CLI_DEFAULT_LABEL },
    ...agentEffortValues(agent).map((value) => ({
      value,
      label: effortLabel(value),
    })),
  ]
  const effortValue =
    !options || options.effortValue === `` ? CLI_DEFAULT_EFFORT : options.effortValue
  const labelOf = (choices: readonly { value: string; label: string }[], value: string | null) =>
    choices.find((choice) => choice.value === value)?.label

  const layout = composerMenuLayout(surface, {
    temporary: surface === `launch` && temporary,
    device: runner.device !== undefined,
    account: runner.account !== undefined,
    model: runner.model !== undefined,
    // #EXP-2746: a phone's local agent runs on no repository.
    repositories: (runner.repository?.repositories.length ?? 0) > 1 && !local,
    mcp: (mcpBinding?.servers.length ?? 0) > 0,
    mcpPick: surface === `launch` ? temporary && !local : surface === `agent`,
    skills: work && !local && options.skills.length > 0,
    computerUse: computerUseBinding?.available ?? false,
    computerUsePick: computerUseBinding !== undefined,
    prompts: (prompts?.prompts.length ?? 0) > 0,
    // #EXP-2772: the binding exists only while a system is published.
    designSystems: design !== undefined && !local,
    // #EXP-2249: the Teams pick is the scope pill of the controls row.
    assistant: false,
    teams: false,
  })

  const pick =
    <T,>(onChange: (value: T) => void) =>
    (value: T) => {
      onChange(value)
      setOpen(false)
    }

  const entryFor = (row: ComposerMenuRow): MenuEntry | null => {
    const base = {
      id: row.id,
      label: agent === `codex` && row.codexLabel ? row.codexLabel : row.label,
      icon: conceptIcon(row.icon as IconConcept),
      "data-testid": composerMenuRowTestId(row.id),
    }
    switch (row.id) {
      case `add-file`:
        // EXP-1635: a phone picks Camera | Photos | File, a pointer goes
        // straight to the chooser.
        if (!isPhone) return { ...base, kind: `item`, onSelect: () => onAttach() }
        return {
          ...base,
          kind: `submenu`,
          entries: COMPOSER_FILE_CHOICES.map((choice) => ({
            id: choice.id,
            kind: `item`,
            label: choice.label,
            icon: conceptIcon(choice.icon as IconConcept),
            "data-testid": composerFileChoiceTestId(choice.id),
            onSelect: () => onAttach(choice.id),
          })),
        }
      case `implement-issue`:
        if (!issues) return null
        if (issues.kind === `insert`) {
          return {
            ...base,
            kind: `submenu`,
            contentClassName: SUBMENU_LIST_CLASS,
            body: <InsertIssueList onPick={pick(issues.onPick)} />,
          }
        }
        return {
          ...base,
          ...(issues.label ? { label: issues.label } : {}),
          kind: `submenu`,
          value: checkedCount > 0 ? String(checkedCount) : undefined,
          contentClassName: SUBMENU_LIST_CLASS,
          body: (
            <ComposerIssuePicker
              teamId={issues.teamId}
              eligible={issues.eligibleIssues}
              checked={issues.checkedIssues}
              onToggle={issues.toggleIssue}
              footer={
                checkedCount > 0 && !issues.noImplementButton ? (
                  <div className="flex justify-end p-2">
                    {/* The picks already ARE the subject: this only closes
                        the menu, back to the field. */}
                    <Button
                      type="button"
                      size="sm"
                      data-testid={COMPOSER_MENU_TEST_IDS.implementSubmit}
                      onClick={() => setOpen(false)}
                    >
                      {implementButtonLabel(checkedCount)}
                    </Button>
                  </div>
                ) : undefined
              }
            />
          ),
        }
      case `prompts`:
        if (!prompts) return null
        return {
          ...base,
          kind: `submenu`,
          disabled: rowsDisabled,
          contentClassName: SUBMENU_PICKER_CLASS,
          body: <PromptList prompts={prompts.prompts} onPick={pick(prompts.onPick)} />,
        }
      // #EXP-2249: never drawn; the pick is the composer's scope pill.
      case `teams`:
        return null
      case `device`: {
        const binding = runner.device
        if (!binding) return null
        return {
          ...base,
          kind: `submenu`,
          value: binding.devices.find((device) => device.id === binding.value)?.name,
          // #FEED-204: outlives `rowsDisabled`: an ended editor root's pick
          // is where its next send goes.
          contentClassName: SUBMENU_PICKER_CLASS,
          body: (
            <SubmenuSearchList
              items={devicePickerItems(binding.devices)}
              value={binding.value}
              onChange={pick(binding.onChange)}
            />
          ),
        }
      }
      case `account`: {
        const binding = runner.account
        if (!binding) return null
        const picked = binding.options.find((option) => option.key === binding.value)
        return {
          ...base,
          kind: `submenu`,
          value: picked?.email,
          disabled: rowsDisabled,
          contentClassName: SUBMENU_PICKER_CLASS,
          body: (
            <AccountList
              options={binding.options}
              value={binding.value}
              onChange={pick(binding.onChange)}
            />
          ),
        }
      }
      case `model`: {
        const binding = runner.model
        if (!binding) return null
        return {
          ...base,
          kind: `submenu`,
          value: labelOf(binding.models, binding.value),
          disabled: rowsDisabled,
          contentClassName: SUBMENU_PICKER_CLASS,
          body: (
            <SubmenuSearchList
              items={choicePickerItems(binding.models)}
              value={binding.value}
              onChange={pick(binding.onChange)}
            />
          ),
        }
      }
      case `repository`: {
        const binding = runner.repository
        if (!binding) return null
        return {
          ...base,
          kind: `submenu`,
          value: binding.repositories.find((repo) => repo.id === binding.value)?.fullName,
          disabled: rowsDisabled,
          contentClassName: SUBMENU_LIST_CLASS,
          body: (
            <SubmenuSearchList
              items={repositoryPickerItems(binding.repositories)}
              value={binding.value}
              onChange={pick(binding.onChange)}
            />
          ),
        }
      }
      case `design-system`: {
        if (!design) return null
        // A phone: the row reads its value + chevron and opens the Select's sheet.
        if (isPhone) {
          return {
            ...base,
            kind: `item`,
            value: (
              <span className="inline-flex min-w-0 items-center gap-1">
                <span className="truncate">{design.label}</span>
                <TeamRowChevron className="size-3.5 shrink-0" />
              </span>
            ),
            disabled: rowsDisabled,
            onSelect: () => setTimeout(() => setDesignOpen(true), 0),
          }
        }
        return {
          ...base,
          kind: `submenu`,
          value: design.label,
          disabled: rowsDisabled,
          body: <PickerMenuRows mode="single" items={[...design.options]} value={design.value} onChange={pick(design.onChange)} />,
        }
      }
      case `effort`:
        // #EXP-2746: an agent without efforts (a phone's local) has no row.
        if (!options || agentEffortValues(agent).length === 0) return null
        return {
          ...base,
          kind: `submenu`,
          value: labelOf(effortOptions, effortValue),
          disabled: rowsDisabled,
          body: (
            <PickerMenuRows
              mode="single"
              items={effortOptions}
              value={effortValue}
              onChange={options.setEffortValue}
            />
          ),
        }
      case `mcp-servers`:
        if (!mcpBinding) return null
        return {
          ...base,
          kind: `submenu`,
          value:
            mcpBinding.selectedIds.length > 0
              ? String(mcpBinding.selectedIds.length)
              : undefined,
          disabled: rowsDisabled,
          contentClassName: `w-[18rem]`,
          body: (
            <McpServerMenuRows
              servers={mcpBinding.servers}
              selectedIds={mcpBinding.selectedIds}
              onToggle={mcpBinding.onToggle}
              connectHref={mcpBinding.connectHref}
            />
          ),
        }
      case `skills`:
        if (!options) return null
        return {
          ...base,
          kind: `submenu`,
          value: skillsMenuValue(options.skillIds.length) ?? undefined,
          disabled: rowsDisabled,
          contentClassName: SUBMENU_PICKER_CLASS,
          body: (
            <SkillSearchList
              skills={options.skills}
              selectedIds={options.skillIds}
              onToggle={options.toggleSkill}
            />
          ),
        }
      case `computer-use`:
        if (!computerUseBinding) return null
        return {
          ...base,
          kind: `toggle`,
          checked: computerUseBinding.on,
          disabled: rowsDisabled,
          onChange: computerUseBinding.onChange,
        }
    }
  }

  const entries: MenuEntry[] = team
    ? [
        {
          kind: `item`,
          id: `team`,
          label: COMPOSER_TEAM_ROW.label,
          icon: conceptIcon(COMPOSER_TEAM_ROW.icon as IconConcept),
          value: (
            <span className="inline-flex min-w-0 items-center gap-1">
              <span className="truncate">{team.value}</span>
              <TeamRowChevron className="size-3.5 shrink-0" />
            </span>
          ),
          "data-testid": COMPOSER_TEAM_ROW.testId,
          // The + closes first; the Select opens once it is gone (`onClosed`).
          onSelect: () => {
            teamPicked.current = true
          },
        },
        { kind: `separator` },
      ]
    : []
  for (const entry of layout) {
    if (entry.kind === `separator`) {
      // A row that bound to nothing must not strand a separator.
      if (entries.length > 0 && entries[entries.length - 1]?.kind !== `separator`) {
        entries.push({ kind: `separator` })
      }
      continue
    }
    const bound = entryFor(entry)
    if (bound) entries.push(bound)
  }
  while (entries[entries.length - 1]?.kind === `separator`) entries.pop()

  return (
    <>
    <Menu
      open={disabled ? false : open}
      onOpenChange={(next) => setOpen(disabled ? false : next)}
      onClosed={() => {
        if (!teamPicked.current) return
        teamPicked.current = false
        team?.onOpen()
      }}
      entries={entries}
      aria-label={COMPOSER_PLUS_LABEL}
      data-testid={COMPOSER_MENU_TEST_IDS.menu}
      align="start"
      contentClassName="w-[17rem]"
      trigger={
        <ComposerTool
          aria-label={COMPOSER_PLUS_LABEL}
          title={COMPOSER_PLUS_LABEL}
          data-testid={COMPOSER_MENU_TEST_IDS.plus}
          disabled={disabled}
          className={highlighted ? `text-foreground` : undefined}
        >
          <UiAddIcon />
        </ComposerTool>
      }
    />
    {isPhone && design && <DesignSheet design={design} open={designOpen} onOpenChange={setDesignOpen} />}
    </>
  )
}

/** THE search list as a single-pick submenu body (a runner picker's rows). */
function SubmenuSearchList({
  items,
  value,
  onChange,
}: {
  items: PickerItem[]
  value: string | null
  onChange: (value: string) => void
}) {
  return (
    <div className="flex max-h-[min(24rem,var(--radix-dropdown-menu-content-available-height,24rem))] min-h-0 flex-col">
      <SearchList
        mode="single"
        items={items}
        value={value}
        onChange={onChange}
        inputTestId={COMPOSER_MENU_TEST_IDS.submenuSearch}
      />
    </div>
  )
}

/** Account ›: THE account picker's rows (brand mark + email + the health
 *  hint) with its EXP-992 usage preview (#EXP-1434): a hover card beside the
 *  hovered row on a pointer, the bars inline under the email on touch. */
function AccountList({
  options,
  value,
  onChange,
}: {
  options: readonly AccountPickerOption[]
  value: string | null
  onChange: (key: string) => void
}) {
  const touch = useIsMobile()
  const byKey = useMemo(
    () => new Map(options.map((option) => [option.key, option])),
    [options]
  )
  const items = useMemo<PickerItem[]>(
    () =>
      options.map((option) => ({
        value: option.key,
        label: option.email,
        keywords: [option.email, option.agent],
        disabled: option.disabled,
      })),
    [options]
  )
  return (
    <div className="flex max-h-[min(24rem,var(--radix-dropdown-menu-content-available-height,24rem))] min-h-0 flex-col">
      <SearchList
        mode="single"
        items={items}
        value={value}
        onChange={onChange}
        inputTestId={COMPOSER_MENU_TEST_IDS.submenuSearch}
        // Touch: the bars sit inline under the email, a taller row.
        rowClassName={touch ? `h-auto min-h-11 py-1.5` : undefined}
        renderItem={(item) => {
          const option = byKey.get(item.value)
          return option ? (
            <AccountOptionRow option={option} touch={touch} />
          ) : null
        }}
      />
    </div>
  )
}

/** Prompts ›: THE search list over the team's prompts (the `/` menu's
 *  order and name filter); a row = the prompt's icon + its name. */
function PromptList({
  prompts,
  onPick,
}: {
  prompts: readonly SlashPrompt[]
  onPick: (prompt: SlashPrompt) => void
}) {
  const [query, setQuery] = useState(``)
  const visible = filterSlashPrompts(prompts, promptSlashName(query))
  const items: PickerItem[] = visible.map((prompt) => ({
    value: prompt.id,
    label: prompt.name,
    icon: getActionIcon(prompt),
  }))
  return (
    <div
      data-testid="agent-composer-prompts-picker"
      className="flex max-h-[min(24rem,var(--radix-dropdown-menu-content-available-height,24rem))] min-h-0 flex-col"
    >
      <SearchList
        mode="single"
        items={items}
        value={null}
        query={query}
        onQueryChange={setQuery}
        shouldFilter={false}
        onChange={(id) => {
          const prompt = prompts.find((candidate) => candidate.id === id)
          if (prompt) onPick(prompt)
        }}
        inputTestId={COMPOSER_MENU_TEST_IDS.submenuSearch}
      />
    </div>
  )
}

/** Issue › in a session or an agent chat: THE `#` search list over the
 *  team's issues; a pick inserts the reference. */
function InsertIssueList({ onPick }: { onPick: (identifier: string) => void }) {
  const issueRefs = useIssueRefs()
  const [query, setQuery] = useState(``)
  if (!issueRefs) return null
  return (
    <div
      data-testid="agent-composer-issues-picker"
      className="flex max-h-[min(24rem,var(--radix-dropdown-menu-content-available-height,24rem))] min-h-0 flex-col"
    >
      <IssuePickerBody<ResolvedIssueRef>
        mode="single"
        teamId={issueRefs.teamId}
        rows={issueRefs.rows}
        resolveHit={(hit) => issueRefs.fromHit(hit)}
        query={query}
        onQueryChange={setQuery}
        searchPlaceholder={ISSUE_SEARCH_PLACEHOLDER}
        emptyText={() => ISSUE_SEARCH_NO_RESULTS}
        inputTestId={COMPOSER_MENU_TEST_IDS.submenuSearch}
        onPick={(issue) => onPick(issue.identifier)}
      />
    </div>
  )
}

/** The launch composer's "+": the runner and work picks bound to the
 *  launch, the implement subject. With an agent picked on the agent row
 *  (`recipient`) the message runs on that agent: no runner, no work rows. */
export function ComposerPlusMenu({
  model,
  onAttach,
  disabled,
  issues: issuesOverride,
  runner: runnerOverride,
  temporary: temporaryOverride,
  team,
}: {
  model: LaunchComposerModel
  /** Opens a file chooser (the composer owns the hidden inputs). */
  onAttach: (choice?: ComposerFileChoiceId) => void
  disabled?: boolean
  /** #EXP-2696: the New composer's Context › issues (chips in the text). */
  issues?: ComposerIssueBinding
  /** #EXP-2696: the New composer's bottom row holds the runner picks. */
  runner?: ComposerRunnerBinding
  /** #EXP-2696: the work rows only on a device tab. */
  temporary?: boolean
  /** #EXP-2763: a phone's team filter row. */
  team?: ComposerTeamRowBinding
}) {
  const { launch, subject, candidateDevices } = model
  const temporary = temporaryOverride ?? model.recipient === null
  const launchRunner = useMemo<ComposerRunnerBinding>(() => {
    if (!temporary || candidateDevices.length === 0) return {}
    return {
      // #EXP-2668: Device and Account moved to the context row
      // under the card.
      // Every model is explicit (owner 2026-10-15): THE contract list.
      // #EXP-2746: a phone's models, each disabled until it holds it.
      model: {
        value: launch.model || null,
        models: deviceModelChoices(launch.agent, launch.device),
        onChange: launch.setModel,
      },
      // EXP-993: a choice only when there IS one; a picked issue anchors
      // the repository itself, unless the picked issues default to
      // different ones (#EXP-2171: then the pick decides).
      ...(subject?.kind !== `issues` || model.spansRepos
        ? {
            repository: {
              value: model.repoId || null,
              repositories: model.repoOptions.map((option) => ({
                id: option.value,
                fullName: option.label,
              })),
              onChange: model.setRepoId,
            },
          }
        : {}),
    }
  }, [temporary, candidateDevices, launch, subject?.kind, model.spansRepos, model.repoId, model.repoOptions, model.setRepoId])
  const runner = runnerOverride ?? launchRunner

  const issues: ComposerIssueBinding = issuesOverride ?? {
    kind: `implement`,
    teamId: model.teamId,
    eligibleIssues: model.eligibleIssues,
    checkedIssues: model.checkedIssues,
    checkedCount: subject?.kind === `issues` ? subject.ids.length : 0,
    toggleIssue: model.toggleIssue,
  }

  return (
    <ComposerOptionsMenu
      surface="launch"
      agent={launch.agent}
      temporary={temporary}
      options={{
        agent: launch.agent,
        effortValue: launch.effortValue,
        setEffortValue: launch.setEffortValue,
        computerUse: launch.computerUse,
        setComputerUse: launch.setComputerUse,
        computerUseAvailable: launch.computerUseAvailable,
        mcpServers: model.mcpServers ?? [],
        mcpServerIds: launch.mcpServerIds,
        toggleMcpServer: launch.toggleMcpServer,
        mcpConnectHref: model.mcpConnectHref,
        skills: model.skills,
        skillIds: launch.skillIds,
        toggleSkill: launch.toggleSkill,
      }}
      runner={runner}
      issues={issues}
      // The `/` menu's pick: the prompt becomes the new session's subject.
      prompts={{ prompts: model.prompts, onPick: (prompt) => model.pickPrompt(prompt.id) }}
      computerUse={model.agentComputerUse ?? undefined}
      onAttach={onAttach}
      disabled={disabled}
      highlighted={subject !== null || model.images.length > 0}
      team={team}
      design={
        temporary && model.design?.pick.visible
          ? {
              options: model.design.pick.options,
              value: model.design.pick.value,
              label: model.design.pick.label,
              onChange: model.design.setPicked,
            }
          : undefined
      }
    />
  )
}
