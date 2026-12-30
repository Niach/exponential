import { kindIcon } from "@exp/domain-contract/cloud-device"
import { useCallback, useLayoutEffect, useMemo, useRef, useState, type ReactNode } from "react"
import { SESSIONS_SEND_TEXT_MAX } from "@exp/db-schema/domain"
import { composerRow, NEW_COMPOSER, teamFilterLabel, teamFilterShown, type ComposerPresentation, type ComposerTab } from "@exp/domain-contract/new-composer"
import {
  Button,
  ComposerSubmit,
  ComposerTool,
  FEEDBACK_WORDS,
  Menu,
  Spinner,
  conceptIcon,
  cn,
  useComposerFileDrop,
  useDelayedFlag,
  type MenuEntry,
  agentGlyph,
} from "@exp/ui"
import type { User } from "@/db/schema"
import type { MentionTextareaHandle } from "@/components/mention-textarea"
import { ASSISTANT_MARK_ICON, GenuiTabs, type GenuiTab } from "@/components/genui-tabs"
import { GenuiSelect } from "@/components/genui-select"
import { ComposerAttachmentTiles } from "@/components/composer-attachments"
import { ComposerInlineTools, type ComposerInlineToolsHandle } from "@/components/composer-inline-tools"
import { ComposerPlusMenu } from "@/components/launch-dialog/composer-plus-menu"
import { LaunchNotes } from "@/components/launch-dialog/launch-notes"
import { SlashCommandMenu, useSlashCommandMenu } from "@/components/steer-command-menu"
import type { SteerCommand } from "@/lib/steer-commands"
import { ChipField } from "@/components/new-composer/chip-field"
import { ComposerPlaces, type PlaceGlyph } from "@/components/new-composer/composer-places"
import { useTabsFit } from "@/components/new-composer/use-fitted-tabs"
import { NewComposerFields } from "@/components/new-composer/new-composer-fields"
import { formFactorOf, NEW_COMPOSER_CONTEXT_LABEL, NEW_COMPOSER_COPY, NEW_COMPOSER_TEST_IDS, newComposerPlaceholder } from "@/components/new-composer/new-composer-model"
import type { NewComposerModel } from "@/components/new-composer/use-new-composer"

// #EXP-2696 (new-composer.json): THE New composer, one for issues and chats
// behind the one New button. TOP ROW (`composerRow`): genUI Tabs `quiet`
// (Issue, the viewer's agents, a divider, the online coding devices), or,
// too many or too wide, the three places (`ComposerPlaces`); `···` holds
// only draft actions; then on md+ the team filter, expand and close. THE
// CARD: the Issue tab's title, then ONE field for every tab (chips inline), the pending files, and
// the action cluster pinned bottom right (`+`, send / Create), which never
// shrinks. UNDER the box (plan v4) the quiet row of the tab's Selects
// (each ellipsizes, then the row scrolls behind a fade). No title line, no
// "Implement …" line, no implement button. The host (the launch dialog,
// the home page) owns the presentation: phones dock a chat tab as a sheet
// and show the Issue tab full screen (`PhoneComposerStage`).

const SubmitIcon = conceptIcon(`ui-submit`)
const MoreIcon = conceptIcon(`ui-more`)
const ExpandIcon = conceptIcon(`ui-maximize`)
const CollapseIcon = conceptIcon(`ui-minimize`)
const CloseIcon = conceptIcon(`ui-close`)
const ChevronIcon = conceptIcon(`ui-chevron-down`)

/** An agent tab's colour (its glyph's, `agentGlyph`); none for the rest. */
function tabIconColor(tab: Pick<ComposerTab, `kind` | `value`>, model: NewComposerModel): string | undefined {
  if (tab.kind !== `agent`) return undefined
  const id = tab.value.slice(`agent:`.length)
  const agent = model.launch.agentRow?.agents.find((row) => row.id === id)
  if (!agent || agent.role === `assistant`) return undefined
  return agentGlyph(agent).color
}

/** The tab's glyph: Issue's concept, an agent's icon, a device. */
function tabIcon(tab: Pick<ComposerTab, `kind` | `value`>, model: NewComposerModel): string {
  if (tab.kind === `issue`) return `nav-create-issue`
  // #EXP-2746: a phone wears `smartphone` (cloud-device.json `kindIcons`).
  if (tab.kind === `device`) {
    const id = tab.value.slice(`device:`.length)
    return (model.launch.candidateDevices ?? []).find((device) => device.deviceId === id)?.kind === `phone` ? kindIcon(`phone`) : `ui-device`
  }
  const id = tab.value.slice(`agent:`.length)
  const agent = model.launch.agentRow?.agents.find((row) => row.id === id)
  if (agent?.role === `assistant`) return ASSISTANT_MARK_ICON
  return agent?.icon ?? `settings-agents`
}

const NO_COMMANDS: readonly SteerCommand[] = []
/** The dialog's old notice, quiet: a device needs the relay. */
export const STEERING_UNAVAILABLE = `Live steering is unavailable on this instance.`

export function NewComposer({
  model,
  users,
  me,
  presentation,
  onClose,
  onDiscard,
  className,
  autoFocus = true,
  steeringUnavailable = false,
}: {
  model: NewComposerModel
  /** The roster for `@` (the effective team's). */
  users: User[]
  me: string | null
  presentation: ComposerPresentation
  /** close (md+ floating/expanded); phones' Back is the host's. */
  onClose?: () => void
  /** `···` › Discard draft (the host closes too). */
  onDiscard?: () => void
  className?: string
  autoFocus?: boolean
  /** The instance runs no relay: a device tab (or an opener that asked
   *  for a device) says so, quietly. */
  steeringUnavailable?: boolean
}) {
  const { launch, tabs, target, issue } = model
  const fieldRef = useRef<MentionTextareaHandle>(null)
  const toolsRef = useRef<ComposerInlineToolsHandle>(null)
  // Phones (sheet or full screen): the team filter is the + menu's first
  // row (#EXP-2763), the page's Back / the scrim closes, Create reads short.
  const phone = presentation === `fullscreen` || presentation === `sheet`
  const [teamsOpen, setTeamsOpen] = useState(false)
  const issueTab = target.kind === `issue`
  // #EXP-2782: no team scope on an agent tab (the Assistant: every team).
  const showTeamFilter = teamFilterShown({ kind: target.kind, teamCount: model.teams.length })
  const busy = model.busy
  const pendingShown = useDelayedFlag(busy)
  const selectedTab = tabs.tabs.find((tab) => tab.value === tabs.selected) ?? null

  const addFiles = (files: File[]) => {
    if (files.length === 0) return
    const caret = fieldRef.current?.caret() ?? launch.text.length
    fieldRef.current?.setCaret(launch.addFiles(files, caret))
  }
  const drop = useComposerFileDrop(addFiles, {})

  const send = () => {
    if (model.blocked) return
    void model.submit()
  }

  const menu = useSlashCommandMenu({
    text: launch.text,
    commands: NO_COMMANDS,
    prompts: target.kind === `device` ? launch.prompts : [],
    onAccept: launch.setText,
    onPickPrompt: (prompt) => {
      launch.pickPrompt(prompt.id)
      launch.setText(``)
    },
  })

  // One tab per target while all fit, else the three places. Never moves
  // the selection.
  const tabsBoxRef = useRef<HTMLDivElement>(null)
  const signature = JSON.stringify(tabs)
  // eslint-disable-next-line react-hooks/exhaustive-deps
  const targets = useMemo(() => tabs.tabs, [signature])
  const fits = useTabsFit(tabsBoxRef, targets)
  const row = useMemo(
    () => composerRow({ tabs: targets, selected: tabs.selected, state: tabs.state, formFactor: formFactorOf(phone), fits }),
    [targets, tabs.selected, tabs.state, phone, fits]
  )
  const glyphOf = useCallback(
    (tab: Pick<ComposerTab, `kind` | `value`>): PlaceGlyph => ({ icon: tabIcon(tab, model), color: tabIconColor(tab, model) }),
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [model.launch.agentRow, model.launch.candidateDevices]
  )

  // ── `···`: draft actions only (#EXP-2763: a phone's team filter is the
  // + menu's first row) ─────────
  const moreEntries: MenuEntry[] = [
    {
      kind: `item`,
      id: `discard`,
      label: NEW_COMPOSER_COPY.discard,
      destructive: true,
      disabled: !model.hasContent,
      onSelect: () => {
        model.discard()
        onDiscard?.()
      },
    },
  ]

  const topRow = (
    <div className="flex min-w-0 items-center gap-1" data-testid={NEW_COMPOSER_TEST_IDS.tabs + `-row`}>
      <div ref={tabsBoxRef} className={cn(`min-w-0 flex-1`, !row.grouped && `overflow-hidden`)}>
        {row.grouped ? (
          <ComposerPlaces places={row.places} tabs={targets} glyphOf={glyphOf} onPick={model.selectTab} />
        ) : (
          <GenuiTabs
            surfaceId="new-composer-tabs"
            data-testid={NEW_COMPOSER_TEST_IDS.tabs}
            variant="quiet"
            tabs={targets.map((tab): GenuiTab => {
              const { icon, color } = glyphOf(tab)
              return { value: tab.value, label: tab.label, icon, iconColor: color, separatorBefore: tab.separatorBefore }
            })}
            value={tabs.selected}
            onChange={model.selectTab}
          />
        )}
      </div>
      <Menu
        align="end"
        aria-label={NEW_COMPOSER_COPY.more}
        data-testid={`${NEW_COMPOSER_TEST_IDS.more}-menu`}
        entries={moreEntries}
        trigger={
          <ComposerTool aria-label={NEW_COMPOSER_COPY.more} title={NEW_COMPOSER_COPY.more} data-testid={NEW_COMPOSER_TEST_IDS.more}>
            <MoreIcon />
          </ComposerTool>
        }
      />
      {!phone && (
        <div className="ml-auto flex shrink-0 items-center gap-0.5">
          {showTeamFilter && <TeamFilter model={model} />}
          {presentation !== `inline` && (
            <>
              <ComposerTool
                aria-label={model.expanded ? NEW_COMPOSER_COPY.collapse : NEW_COMPOSER_COPY.expand}
                title={model.expanded ? NEW_COMPOSER_COPY.collapse : NEW_COMPOSER_COPY.expand}
                data-testid={NEW_COMPOSER_TEST_IDS.expand}
                onClick={() => model.setExpanded(!model.expanded)}
              >
                {model.expanded ? <CollapseIcon /> : <ExpandIcon />}
              </ComposerTool>
              <ComposerTool
                aria-label={NEW_COMPOSER_COPY.close}
                title={NEW_COMPOSER_COPY.close}
                data-testid={NEW_COMPOSER_TEST_IDS.close}
                onClick={onClose}
              >
                <CloseIcon />
              </ComposerTool>
            </>
          )}
        </div>
      )}
    </div>
  )

  const createLabel = phone ? NEW_COMPOSER_COPY.create : NEW_COMPOSER_COPY.createIssue
  const action: ReactNode = issueTab ? (
    <Button
      size="sm"
      data-testid={NEW_COMPOSER_TEST_IDS.action}
      disabled={model.blocked || !issue.canCreate}
      aria-busy={issue.creating || undefined}
      onClick={send}
    >
      {issue.creating ? <Spinner size={14} label={createLabel} className="text-current" /> : null}
      {createLabel}
    </Button>
  ) : (
    <ComposerSubmit
      aria-label={launch.submitLabel}
      title={launch.submitLabel}
      data-testid={NEW_COMPOSER_TEST_IDS.action}
      data-pending={pendingShown || undefined}
      aria-busy={busy || undefined}
      disabled={model.blocked}
      onClick={send}
    >
      {pendingShown ? (
        <Spinner size={18} label={FEEDBACK_WORDS.pending.start} className="text-current" />
      ) : (
        <SubmitIcon className="!size-6" />
      )}
    </ComposerSubmit>
  )

  const grow = presentation === `fullscreen` || presentation === `expanded`
  // #EXP-2841: expanded, the text has the dialog's room (no cap of its own).
  const fill = presentation === `expanded`
  // #EXP-2841: expanding or collapsing moves the scroll from the field to
  // the box (or back): a caret at the end of the text stays in view.
  const scrollBoxRef = useRef<HTMLDivElement>(null)
  useLayoutEffect(() => {
    const box = scrollBoxRef.current
    const field = box?.querySelector(`textarea`)
    if (!box || !field || field.selectionEnd !== field.value.length) return
    if (fill) box.scrollTop = box.scrollHeight
    else field.scrollTop = field.scrollHeight
  }, [fill])

  return (
    <div
      data-testid={NEW_COMPOSER_TEST_IDS.root}
      data-presentation={presentation}
      data-tab={target.kind}
      className={cn(`flex min-h-0 min-w-0 flex-col gap-1.5`, grow && `flex-1`, className)}
    >
      {topRow}
      <div
        data-slot="composer"
        data-dragover={drop.over || undefined}
        className={cn(
          `flex min-h-0 min-w-0 flex-col rounded-xl border border-glass-stroke-card bg-glass-card-opaque transition-[height] duration-standard ease-standard`,
          `data-[dragover]:border-ring data-[dragover]:bg-accent`,
          grow && `flex-1`
        )}
        {...drop.props}
      >
        {issueTab && (
          <input
            data-testid={NEW_COMPOSER_TEST_IDS.title}
            value={issue.title}
            onChange={(event) => issue.setTitle(event.target.value)}
            onKeyDown={(event) => {
              if (event.key !== `Enter` || event.nativeEvent.isComposing) return
              event.preventDefault()
              if (event.metaKey || event.ctrlKey) send()
              else fieldRef.current?.setCaret(fieldRef.current.caret())
            }}
            placeholder={NEW_COMPOSER_COPY.titlePlaceholder}
            readOnly={issue.creating}
            autoFocus={autoFocus}
            className="mx-4 mt-3.5 min-w-0 bg-transparent text-lg font-semibold outline-none placeholder:text-foreground/40"
          />
        )}
        {/* #EXP-2425: the `/` and `@` menus hang above this scroll box; while
            one is open the box must not clip it away. */}
        {/* #EXP-2841: expanded, the box takes the room: the text grows
            without its own cap and this box scrolls; a press on its blank
            part below the text puts the caret at the end (iOS's
            `onTapBlank`). */}
        <div
          ref={scrollBoxRef}
          className={cn(`relative min-h-0 overflow-y-auto px-4 has-[[data-slot=typeahead-menu]]:overflow-visible`, issueTab ? `pt-1.5` : `pt-3.5`, grow && `flex-1`, fill && `cursor-text`)}
          onMouseDown={
            fill
              ? (event) => {
                  if (event.target !== event.currentTarget) return
                  const field = event.currentTarget.querySelector(`textarea`)
                  if (!field) return
                  event.preventDefault()
                  field.focus()
                  field.setSelectionRange(field.value.length, field.value.length)
                }
              : undefined
          }
        >
          <ChipField
            ref={fieldRef}
            id="new-composer-field"
            data-testid={NEW_COMPOSER_TEST_IDS.field}
            caretKey={model.draftKey}
            value={launch.text}
            onValueChange={launch.setText}
            users={users}
            autoFocus={autoFocus && !issueTab}
            placeholder={newComposerPlaceholder(selectedTab)}
            maxLength={SESSIONS_SEND_TEXT_MAX}
            className={cn(grow ? `min-h-40` : `min-h-16`, !fill && `max-h-[50vh]`)}
            onKeyDown={(event) => {
              if (event.nativeEvent.isComposing) return
              if (menu.handleKeyDown(event)) return
              if (event.key !== `Enter`) return
              if (issueTab) {
                if (!(event.metaKey || event.ctrlKey)) return
              } else if (event.shiftKey) return
              event.preventDefault()
              send()
            }}
            onPaste={(event) => {
              if (event.clipboardData.files.length === 0) return
              event.preventDefault()
              addFiles(Array.from(event.clipboardData.files))
            }}
          />
          {menu.open && (
            <SlashCommandMenu
              candidates={menu.candidates}
              active={menu.active}
              onSelect={menu.accept}
              onHover={menu.setActive}
            />
          )}
        </div>
        {launch.images.length > 0 && (
          <div className="flex gap-2 overflow-x-auto px-4 pt-2 [&>*]:shrink-0">
            <ComposerAttachmentTiles
              attachments={launch.images}
              onRemove={(url) => {
                const caret = fieldRef.current?.caret() ?? launch.text.length
                fieldRef.current?.setCaret(launch.removeImage(url, caret))
              }}
              disabled={busy}
            />
          </div>
        )}
        {/* The box's foot: the action cluster pinned bottom right (`+`,
            send / Create); it never shrinks or clips. */}
        <div className="flex min-w-0 items-center px-3 pt-1 pb-2.5">
        <div className="ml-auto flex shrink-0 items-center gap-1" data-testid="new-composer-actions">
          <span data-testid={NEW_COMPOSER_TEST_IDS.plus} className="inline-flex">
            <ComposerPlusMenu
              model={launch}
              disabled={busy}
              temporary={target.kind === `device`}
              runner={{}}
              issues={{
                kind: `implement`,
                teamId: launch.teamId,
                eligibleIssues: launch.eligibleIssues,
                checkedIssues: model.chippedIssues,
                checkedCount: model.chippedIssues.length,
                noImplementButton: true,
                label: NEW_COMPOSER_CONTEXT_LABEL,
                toggleIssue: (issueId) => {
                  const row =
                    launch.eligibleIssues.find((candidate) => candidate.id === issueId) ??
                    model.chippedIssues.find((candidate) => candidate.id === issueId)
                  if (!row) return
                  const caret = fieldRef.current?.caret() ?? launch.text.length
                  const next = model.toggleIssue(row, caret)
                  fieldRef.current?.setCaret(next)
                },
              }}
              onAttach={(choice) => toolsRef.current?.attach(choice)}
              team={
                phone && showTeamFilter
                  ? { value: teamFilterLabel(model.teamFilter, model.teams), onOpen: () => setTeamsOpen(true) }
                  : undefined
              }
            />
          </span>
          {phone && showTeamFilter && <TeamFilter model={model} sheet={{ open: teamsOpen, onOpenChange: setTeamsOpen }} />}
          <ComposerInlineTools ref={toolsRef} onFiles={addFiles} />
          {action}
        </div>
        </div>
      </div>
      {/* plan v4: the tab's Selects sit in a quiet row UNDER the box
          (outside its border), left-aligned; each ellipsizes, then the row
          scrolls behind a fade. A tab switch cross-fades it (switchMs). The
          fade mask also clips the Selects' popups (fixed layers inside the
          row), so it lifts while one is open: the model pick opened
          invisibly before. */}
      <div className="relative min-w-0" data-testid={NEW_COMPOSER_TEST_IDS.bottomRow}>
        <div
          key={tabs.selected}
          className="flex min-w-0 items-center gap-1 overflow-x-auto px-1 pr-6 [scrollbar-width:none] [mask-image:linear-gradient(to_right,black_calc(100%-24px),transparent)] has-[[aria-expanded=true]]:[mask-image:none] animate-in fade-in-0 motion-reduce:animate-none"
          style={{ animationDuration: `${NEW_COMPOSER.motion.switchMs}ms` }}
        >
          <NewComposerFields model={model} me={me} disabled={busy} />
        </div>
      </div>
      {tabs.notice && (
        <p data-testid="new-composer-notice" role="status" className="px-1 text-xs text-yellow-400">
          {tabs.notice}
        </p>
      )}
      {target.kind === `device` && tabs.state === `ready` && <LaunchNotes model={launch} />}
      {steeringUnavailable && (target.kind === `device` || model.wantsDevice) && (
        <p data-testid="new-composer-steering-unavailable" className="px-3 pt-2 text-xs text-muted-foreground">
          {STEERING_UNAVAILABLE}
        </p>
      )}
    </div>
  )
}

/** md+: the team filter (`teamFilterPick`): THE Select, multiple, the
 *  subtle trigger reading `teamFilterLabel`. All teams is the default and
 *  the only checked row; a team picked from All checks just it. */
function TeamFilter({ model, sheet }: { model: NewComposerModel; sheet?: { open: boolean; onOpenChange: (open: boolean) => void } }) {
  const { teamFilter, teams } = model
  const value = teamFilter === `all` ? [NEW_COMPOSER.teamFilter.allValue] : teamFilter
  return (
    <span data-testid={sheet ? `${NEW_COMPOSER_TEST_IDS.teamFilter}-sheet` : NEW_COMPOSER_TEST_IDS.teamFilter} className="inline-flex">
      <GenuiSelect
        surfaceId="new-composer-teams"
        // #EXP-2763: a phone opens it from the + menu's Team row (its sheet).
        {...(sheet ? { hideTrigger: true, open: sheet.open, onOpenChange: sheet.onOpenChange } : {})}
        trigger={
          sheet ? undefined : <button
            type="button"
            className="inline-flex h-7 max-w-48 items-center gap-1 rounded-md px-2 text-sm text-muted-foreground hover:text-foreground"
          >
            <span className="truncate">{teamFilterLabel(teamFilter, teams)}</span>
            <ChevronIcon className="size-3.5 shrink-0" />
          </button>
        }
        props={{
          name: `teams`,
          label: NEW_COMPOSER_COPY.teams,
          title: NEW_COMPOSER_COPY.teams,
          multiple: true,
          align: `end`,
          popupMinWidth: 240,
          value,
          options: [
            { value: NEW_COMPOSER.teamFilter.allValue, label: NEW_COMPOSER_COPY.allTeams },
            ...teams.map((team) => ({ value: team.id, label: team.name, section: NEW_COMPOSER_COPY.teams })),
          ],
        }}
        onChange={(next) => {
          const picked = Array.isArray(next) ? next : [next]
          const before = new Set(value)
          const changed = picked.find((id) => !before.has(id)) ?? value.find((id) => !picked.includes(id))
          if (changed) model.pickTeam(changed)
        }}
      />
    </span>
  )
}
