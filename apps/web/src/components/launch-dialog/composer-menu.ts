import fixture from "@exp/domain-contract/fixtures/composer-menu.json"

// EXP-1249: the composer's ONE "+" menu as a pure layout, replayed ×4 off
// `packages/domain-contract/fixtures/composer-menu.json` (desktop
// chat_screen.rs, iOS AgentComposerCard.swift, Android AgentComposer.kt):
// which rows show for the picked agent / device / subject, in what order,
// with which concept glyph and copy. The React half (`composer-plus-menu.tsx`)
// only binds each row id to the model.

export type ComposerMenuRowId =
  | `add-file`
  | `implement-issue`
  | `prompts`
  | `teams`
  | `device`
  | `account`
  | `model`
  | `repository`
  | `effort`
  | `ultracode`
  | `mcp-servers`
  | `skills`
  | `computer-use`

export type ComposerMenuCondition = keyof typeof fixture.conditions

export type ComposerMenuConditions = Record<ComposerMenuCondition, boolean>

/** S-3: which composer the "+" sits on (a row's `surfaces`). */
export type ComposerMenuSurface = `launch` | `session` | `agent`

export interface ComposerMenuRow {
  id: ComposerMenuRowId
  kind: `submenu` | `item` | `toggle`
  label: string
  /** The codex wording of the row, when it has one ("Reasoning"). */
  codexLabel?: string
  /** A concept id (`packages/icons/icons.json`). */
  icon: string
}

export type ComposerMenuLayoutEntry = ComposerMenuRow | { kind: `separator` }

interface FixtureRow {
  id?: string
  kind: string
  label?: string
  codexLabel?: string
  icon?: string
  surfaces?: string[]
  when?: string | string[]
}

const ROWS = fixture.rows as readonly FixtureRow[]

export const COMPOSER_MENU_TEST_IDS = fixture.testIds
export const COMPOSER_PLUS_LABEL = fixture.plusLabel
/** The capability a device advertises once it reads the per-run flag. */
export const COMPUTER_USE_RUN_CAP = fixture.computerUse.cap

/** #EXP-1899 (`conditions.computerUse`, replayed off `computerUse.offered`):
 *  the toggle shows only where the device takes the pick AND computer use
 *  runs there: its doctor's computer_use row is `ok`/`action` (switch on, it
 *  can drive), else, with no doctor, its launch_defaults.computerUse. */
export function computerUseOffered(
  device:
    | {
        caps?: readonly string[] | null
        doctor?: { items: readonly { key: string; state: string }[] } | null
        launchDefaults?: { computerUse?: boolean | null } | null
      }
    | undefined
): boolean {
  if (!device?.caps?.includes(COMPUTER_USE_RUN_CAP)) return false
  const row = device.doctor?.items.find((item) => item.key === `computer_use`)
  if (device.doctor) return row?.state === `ok` || row?.state === `action`
  return device.launchDefaults?.computerUse === true
}
/** #FEED-316 (`computerUse.sendCases`): the `computerUse` key a send
 *  carries. A Temporary session's start only ever opts out (omitted =
 *  follows the switch); a message to an agent carries its pick only where
 *  it differs from the conversation's `seed`; no row = no key. */
export function computerUseSendKey(
  target: `temporary` | `agent`,
  offered: boolean,
  on: boolean,
  seed: boolean | null = null
): boolean | undefined {
  if (!offered) return undefined
  if (target === `agent`) return on === (seed ?? false) ? undefined : on
  return on ? undefined : false
}

/** SLOP-28: the Implement issue submenu = the search list at
 *  ONE row height, at most this many rows visible before it scrolls. */
export const COMPOSER_SUBMENU_ROW_HEIGHT = fixture.submenuRowHeight
export const COMPOSER_SUBMENU_MAX_ROWS = fixture.submenuMaxRows

export function composerMenuRowTestId(id: ComposerMenuRowId): string {
  return fixture.testIds.row.replace(`{id}`, id)
}

/** EXP-1635: what add-file offers on a phone. */
export type ComposerFileChoiceId = `camera` | `photos` | `file`

export interface ComposerFileChoice {
  id: ComposerFileChoiceId
  label: string
  /** A concept id (`packages/icons/icons.json`). */
  icon: string
}

/** EXP-1635 (`addFile.phoneChoices`): add-file's sub-choice on a phone; a
 *  pointer goes straight to the file chooser. */
export const COMPOSER_FILE_CHOICES = fixture.addFile.phoneChoices as readonly ComposerFileChoice[]

export function composerFileChoiceTestId(id: ComposerFileChoiceId): string {
  return fixture.testIds.row.replace(`{id}`, `add-file-${id}`)
}

/** The rows the "+" shows on `surface` under `conditions` (a row's `when` =
 *  one condition or a list, all must hold), separators tidied (never
 *  leading, trailing or doubled). */
export function composerMenuLayout(
  surface: ComposerMenuSurface,
  conditions: Partial<ComposerMenuConditions>
): ComposerMenuLayoutEntry[] {
  const out: ComposerMenuLayoutEntry[] = []
  for (const row of ROWS) {
    if (row.kind === `separator`) {
      const last = out[out.length - 1]
      if (last && last.kind !== `separator`) out.push({ kind: `separator` })
      continue
    }
    if (row.surfaces && !row.surfaces.includes(surface)) continue
    const when =
      row.when === undefined ? [] : Array.isArray(row.when) ? row.when : [row.when]
    if (when.some((c) => !conditions[c as ComposerMenuCondition])) continue
    out.push({
      id: row.id as ComposerMenuRowId,
      kind: row.kind as ComposerMenuRow[`kind`],
      label: row.label ?? ``,
      ...(row.codexLabel ? { codexLabel: row.codexLabel } : {}),
      icon: row.icon ?? ``,
    })
  }
  while (out[out.length - 1]?.kind === `separator`) out.pop()
  return out
}

/** The Implement submenu's footer button once something is picked. */
export function implementButtonLabel(count: number): string {
  return count === 1
    ? fixture.implementButton.one
    : fixture.implementButton.many.replace(`{n}`, String(count))
}

/** #EXP-1715 (`teamsPick.valueCases`): the Teams row's value: every team
 *  (nothing picked, or all of them) = "All teams", one = its name, else
 *  "{n} teams"; a picked team the viewer left no longer counts. */
export function teamsPickValue(
  picked: readonly string[] | null,
  teams: readonly { id: string; name: string }[]
): string {
  const chosen = picked === null ? teams : teams.filter((team) => picked.includes(team.id))
  if (chosen.length === 0 || chosen.length === teams.length) return fixture.teamsPick.copy.all
  if (chosen.length === 1) return chosen[0]!.name
  return fixture.teamsPick.copy.many.replace(`{n}`, String(chosen.length))
}
