import { useCallback, useEffect, useMemo, useRef, useState } from "react"
import { inArray, useLiveQuery } from "@tanstack/react-db"
import { useNavigate } from "@tanstack/react-router"
import {
  composerBottomRow,
  composerHasContent,
  composerTabs,
  teamFilterPick,
  type ComposerBottomRow,
  type ComposerFormFactor,
  type ComposerTabs,
  type TeamFilter,
} from "@exp/domain-contract/new-composer"
import { restoreComposerState, type ComposerDraftState } from "@exp/domain-contract/composer-draft"
import { TEMPORARY_PICK } from "@exp/domain-contract/composer-agent-row"
import type { Board, Issue, Team } from "@/db/schema"
import { useLaunchComposer, type LaunchComposerModel, type LaunchSeed } from "@/hooks/use-launch-composer"
import { useMemberTeams } from "@/components/home/use-member-teams"
import { useBoardsForTeams } from "@/hooks/use-team-data"
import { useTeamStatuses } from "@/hooks/use-team-statuses"
import { issueCollection } from "@/lib/collections"
import { trpc } from "@/lib/trpc-client"
import { failedAction, SKIP_ERROR_TOAST } from "@/lib/action-error"
import { toIssueDescription, type IssuePriority } from "@/lib/domain"
import { statusUpdatePayload, type StatusRowOption } from "@/lib/team-statuses"
import { assigneeWrite, type IssueAssignee } from "@/lib/issue-assignee"
import { uploadIssueAttachment } from "@/lib/storage/issue-image-upload"
import { resolveIssueScope } from "@/lib/scope-world"
import { writeScopeUse } from "@/lib/scope-recents"
import type { PendingAttachment } from "@/lib/pending-images"
import type { SteerDevice } from "@/lib/steer-devices"
import {
  issueChips,
  newComposerState,
  priorityFromState,
  tabTarget,
  toggleIssueChip,
  writeComposerCaret,
  type NewComposerIssueFields,
} from "@/components/new-composer/new-composer-model"

// #EXP-2696 (new-composer.json): THE New composer's state. The agent and
// device tabs ride the ONE launcher hook (`use-launch-composer.ts`: the
// recipient, the device, the account, the model, the repository, the files
// and the send), with the selected TAB owning its recipient, the TEAM FILTER
// its teams, the `new:<userId>` draft (composer-draft.json) its text, and the
// issue chips in the text its issues. The Issue tab adds the title and the
// property picks and files through `issues.create`, the call the New issue
// page made.

/** What an opener hands the composer (the launch dialog's seed + a tab). */
export interface NewComposerSeed extends LaunchSeed {
  /** new-composer.json: `issue`, `agent:<id>` or `device:<id>`. */
  tab?: string
  /** The Issue tab's board and status (a board's New issue, a group's +). */
  boardId?: string
  statusId?: string
}

/** The pending files of a closed composer, kept for its reopen (this tab
 *  only: files are never uploaded before a send). */
let keptImages: PendingAttachment[] = []
const keepImages = (images: PendingAttachment[]) => {
  keptImages = images
}
/** Test seam. */
export function resetKeptComposerFiles(): void {
  keptImages = []
}

export interface NewComposerIssue extends NewComposerIssueFields {
  board: Board | null
  boards: Board[]
  status: StatusRowOption
  assigneeAgentId: string | null
  setTitle: (title: string) => void
  setBoard: (boardId: string) => void
  setStatus: (status: StatusRowOption) => void
  setPriority: (priority: IssuePriority) => void
  setAssignee: (assignee: IssueAssignee) => void
  toggleLabel: (labelId: string) => void
  creating: boolean
  canCreate: boolean
  create: () => Promise<boolean>
}

export interface NewComposerModel {
  launch: LaunchComposerModel
  tabs: ComposerTabs
  selectTab: (value: string) => void
  /** The selected tab's kind and agent / device id. */
  target: ReturnType<typeof tabTarget>
  bottomRow: ComposerBottomRow
  teams: Team[]
  teamFilter: TeamFilter
  pickTeam: (value: string) => void
  expanded: boolean
  setExpanded: (expanded: boolean) => void
  issue: NewComposerIssue
  /** + › Context's issue toggle (a chip in the text; the menu stays). */
  toggleIssue: (issue: Pick<Issue, `id` | `identifier`>, caret: number) => number
  /** The ids of the issues chipped in the text. */
  chippedIssues: Issue[]
  hasContent: boolean
  /** The primary action (send / Create). */
  submit: () => Promise<void>
  busy: boolean
  blocked: boolean
  /** `···` › Discard draft: the row, the files and the picks go. */
  discard: () => void
  draftKey: string | null
}

export function useNewComposer({
  team,
  me,
  devices,
  seed,
  onSeedConsumed,
  onDone,
  formFactor,
  seedTeam = null,
}: {
  /** `/home?team=<id>` (a team menu's New › Session): a Temporary session
   *  in that team (the filter on it, a device tab). A fresh object applies. */
  seedTeam?: { id: string; repositoryId?: string } | null
  /** The default team (the draft's home, the Assistant's sends). */
  team: Team
  me: string | null
  devices: SteerDevice[] | null
  seed: NewComposerSeed | null
  onSeedConsumed: () => void
  /** Sent or created: the host closes. */
  onDone?: () => void
  formFactor: ComposerFormFactor
}): NewComposerModel {
  const navigate = useNavigate()
  const { teams: memberTeams, teamIds: memberTeamIds } = useMemberTeams(me)
  const [teamFilter, setTeamFilter] = useState<TeamFilter>(`all`)
  const filteredTeams = useMemo(
    () => (teamFilter === `all` ? memberTeams : memberTeams.filter((row) => teamFilter.includes(row.id))),
    [memberTeams, teamFilter]
  )
  const [tabPick, setTabPick] = useState<string | null>(seed?.tab ?? null)
  // A seeded launch (issues, a device) runs on a device: the composer's
  // device tab once the device list is in.
  const [wantDevice, setWantDevice] = useState(() => !seed?.tab && Boolean(seed && (seed.issueIds.length > 0 || seed.deviceId)))
  const [expanded, setExpanded] = useState(false)
  // Identifier → id of the issues chipped through + or a seed.
  const [known, setKnown] = useState<ReadonlyMap<string, string>>(() => new Map())

  // ── The launcher behind the agent and device tabs ─────────────────────────
  const [defaultTab, setDefaultTab] = useState<string | null>(null)
  const preTarget = tabTarget(tabPick ?? defaultTab)
  const [refIds, setRefIds] = useState<string[]>([])
  const launch = useLaunchComposer({
    teamId: team.id,
    devices,
    seed,
    onSeedConsumed,
    onStarted: () => onDoneRef.current?.(),
    agentRow: true,
    me,
    home: useMemo(
      () => ({ teams: filteredTeams.map((row) => ({ id: row.id, name: row.name, iconUrl: row.iconUrl ?? null })), seedTeam }),
      [filteredTeams, seedTeam]
    ),
    draftTarget: me ? { kind: `new`, id: me } : undefined,
    teamFilter,
    recipientPick: preTarget.kind === `agent` && preTarget.id ? preTarget.id : (tabPick ?? defaultTab) === null ? null : TEMPORARY_PICK,
    issueRefIds: refIds,
    initialImages: keptImages,
    keepImages,
  })
  useEffect(() => {
    if (!seedTeam) return
    setTeamFilter([seedTeam.id])
    setTabPick(null)
    setWantDevice(true)
  }, [seedTeam])
  const onDoneRef = useRef(onDone)
  onDoneRef.current = onDone
  const draft = launch.draft
  const text = launch.text
  // The draft's own setter (functional updates, `now`); the launcher's for
  // a test double without a draft.
  const setText = useCallback(
    (next: string | ((current: string) => string), options?: { now?: boolean }) => {
      if (draft) draft.setText(next, options)
      else launch.setText(typeof next === `function` ? next(launch.text) : next)
    },
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [draft?.setText, launch.setText, launch.text]
  )

  // ── Tabs ──────────────────────────────────────────────────────────────────
  const agents = launch.agentRow?.agents ?? []
  const deviceTabs = useMemo(
    () => launch.candidateDevices.map((device) => ({ id: device.deviceId, name: device.deviceLabel || device.deviceId, online: true, coding: true })),
    [launch.candidateDevices]
  )
  const seededDevice = wantDevice && tabPick === null ? (launch.launch.device?.deviceId ?? null) : null
  const tabs = composerTabs({
    agents,
    me,
    devices: deviceTabs,
    picked: seededDevice ? `device:${seededDevice}` : tabPick,
    formFactor,
  })
  const target = tabTarget(tabs.selected)
  // The selected tab owns the recipient; until a pick, the default's (one
  // render behind: the agents come from the launcher).
  useEffect(() => {
    if (tabPick === null) setDefaultTab(tabs.selected)
  }, [tabPick, tabs.selected])
  // A device tab runs on that device.
  const setDeviceId = launch.launch.setDeviceId
  useEffect(() => {
    if (target.kind === `device` && target.id && launch.launch.device?.deviceId !== target.id) setDeviceId(target.id)
  }, [target.kind, target.id, launch.launch.device?.deviceId, setDeviceId])
  const selectTab = useCallback((value: string) => {
    setWantDevice(false)
    setTabPick(value)
  }, [])

  const selectedAgent = target.kind === `agent` ? (agents.find((agent) => agent.id === target.id) ?? null) : null
  const bottomRow = composerBottomRow({
    kind: target.kind,
    assistant: selectedAgent?.role === `assistant`,
    pinsModel: Boolean(selectedAgent?.model),
  })

  // ── Issue chips: the device tab's issues subject ──────────────────────────
  const chipIds = useMemo(() => issueChips(text), [text])
  const byIdentifier = useMemo(() => {
    const map = new Map(known)
    for (const issue of launch.eligibleIssues) map.set(issue.identifier.toUpperCase(), issue.id)
    return map
  }, [known, launch.eligibleIssues])
  const chipped = useMemo(
    () => chipIds.flatMap((identifier) => (byIdentifier.has(identifier) ? [byIdentifier.get(identifier)!] : [])),
    [chipIds, byIdentifier]
  )
  const nextRefIds = target.kind === `device` ? chipped : []
  const refKey = nextRefIds.join(`,`)
  useEffect(() => {
    setRefIds(refKey ? refKey.split(`,`) : [])
  }, [refKey])
  const { data: chippedRows } = useLiveQuery(
    (query) =>
      chipped.length > 0 ? query.from({ issues: issueCollection }).where(({ issues }) => inArray(issues.id, chipped)) : undefined
  )
  const chippedIssues = useMemo(() => (chippedRows ?? []) as Issue[], [chippedRows])

  // A seed's issues become chips once their rows are in.
  const [seedIssueIds, setSeedIssueIds] = useState<string[]>(() => seed?.issueIds ?? [])
  const { data: seedRows } = useLiveQuery(
    (query) =>
      seedIssueIds.length > 0
        ? query.from({ issues: issueCollection }).where(({ issues }) => inArray(issues.id, seedIssueIds))
        : undefined
  )
  useEffect(() => {
    const rows = (seedRows ?? []) as Issue[]
    if (seedIssueIds.length === 0 || rows.length === 0) return
    setKnown((current) => {
      const next = new Map(current)
      for (const row of rows) next.set(row.identifier.toUpperCase(), row.id)
      return next
    })
    setText((current) => {
      let next = current
      for (const row of rows) {
        if (issueChips(next).includes(row.identifier.toUpperCase())) continue
        next = toggleIssueChip(next, row.identifier, next.length).text
      }
      return next
    })
    setSeedIssueIds((ids) => ids.filter((id) => !rows.some((row) => row.id === id)))
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [seedRows])

  const toggleIssue = useCallback(
    (issue: Pick<Issue, `id` | `identifier`>, caret: number) => {
      setKnown((current) => new Map(current).set(issue.identifier.toUpperCase(), issue.id))
      const next = toggleIssueChip(launch.draft?.textRef.current ?? text, issue.identifier, caret)
      setText(next.text)
      return next.caret
    },
    [launch.draft, text, setText]
  )

  // ── The Issue tab ─────────────────────────────────────────────────────────
  const filteredTeamIds = useMemo(() => filteredTeams.map((row) => row.id), [filteredTeams])
  const { boards: allBoards, boardsReady } = useBoardsForTeams(memberTeamIds) as { boards: Board[]; boardsReady: boolean }
  const boards = useMemo(
    () => allBoards.filter((board) => filteredTeamIds.includes(board.teamId)),
    [allBoards, filteredTeamIds]
  )
  const [title, setTitle] = useState(``)
  const [boardPick, setBoardPick] = useState<string | null>(seed?.boardId ?? null)
  const [statusId, setStatusId] = useState<string | null>(seed?.statusId ?? null)
  const [priority, setPriority] = useState<IssuePriority>(`none`)
  const [assignee, setAssigneeState] = useState<IssueAssignee>({ assigneeId: null, assigneeAgentId: null })
  const [labelIds, setLabelIds] = useState<string[]>([])
  const [creating, setCreating] = useState(false)
  // The default board: the resolver's (scope-picker.json), once.
  const resolvedBoardId = useMemo(() => {
    if (!boardsReady || boards.length === 0) return null
    const { resolved } = resolveIssueScope({
      me,
      surface: `issue`,
      teams: filteredTeams,
      boards: boards as never,
      context: {},
    })
    return resolved.boardId ?? boards[0]?.id ?? null
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [boardsReady, boards.map((board) => board.id).join(`,`), me])
  const boardId = boardPick && boards.some((board) => board.id === boardPick) ? boardPick : resolvedBoardId
  const board = boards.find((row) => row.id === boardId) ?? null
  const statuses = useTeamStatuses(board?.teamId)
  const status = statuses.resolve({ status: `backlog`, statusId })
  const issueTeamId = board?.teamId ?? null
  // Another team's board: its statuses, labels and people are not these.
  const teamRef = useRef(issueTeamId)
  useEffect(() => {
    if (teamRef.current === issueTeamId) return
    if (teamRef.current !== null) {
      setStatusId(null)
      setLabelIds([])
      setAssigneeState({ assigneeId: null, assigneeAgentId: null })
    }
    teamRef.current = issueTeamId
  }, [issueTeamId])

  // ── The draft: one `new:` row, its state ──────────────────────────────────
  const draftKey = me ? `new:${me}` : null
  const restoredRef = useRef(false)
  const available = useMemo(
    () => ({
      tabs: [...tabs.visible, ...tabs.overflow].map((tab) => tab.value),
      teamIds: memberTeamIds,
      deviceIds: launch.candidateDevices.map((device) => device.deviceId),
      repositoryIds: (launch.repos ?? []).map((repo) => repo.id),
    }),
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [JSON.stringify(tabs), memberTeamIds, launch.candidateDevices, launch.repos]
  )
  const syncedState = draft?.state ?? null
  // Restore once: what the row says, clamped to what the viewer has now.
  // An opener's seed (a tab, a board) wins over the restored values.
  useEffect(() => {
    if (restoredRef.current || !syncedState) return
    restoredRef.current = true
    const restored: ComposerDraftState = restoreComposerState(syncedState, available)
    if (!seed?.tab && !wantDevice && restored.tab) setTabPick(restored.tab)
    setTeamFilter(restored.teams)
    setExpanded(restored.expanded)
    if (restored.issue) {
      setTitle(restored.issue.title)
      if (!seed?.boardId && restored.issue.boardId) setBoardPick(restored.issue.boardId)
      if (!seed?.statusId) setStatusId(restored.issue.status)
      setPriority(priorityFromState(restored.issue.priority) as IssuePriority)
      setAssigneeState({ assigneeId: restored.issue.assigneeId, assigneeAgentId: null })
      setLabelIds(restored.issue.labelIds)
    }
    const picks = restored.picks
    if (picks.repositoryId) launch.setRepoId(picks.repositoryId)
    if (picks.model) launch.launch.setModel(picks.model)
    if (picks.effort) launch.launch.setEffortValue(picks.effort)
    if (picks.account) launch.launch.setAccountKey(picks.account)
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [syncedState])

  // Write the state beside the text whenever it changes (after a restore).
  const stateValue = useMemo(
    () =>
      newComposerState({
        tab: tabPick,
        teams: teamFilter,
        issue: { title, teamId: issueTeamId, boardId: boardPick, statusId, priority, assigneeId: assignee.assigneeId, labelIds },
        picks: {
          ...(launch.launch.device?.deviceId ? { deviceId: launch.launch.device.deviceId } : {}),
          ...(launch.launch.accountKey ? { account: launch.launch.accountKey } : {}),
          ...(launch.launch.model ? { model: launch.launch.model } : {}),
          ...(launch.launch.effortValue ? { effort: launch.launch.effortValue } : {}),
          ...(launch.repoId ? { repositoryId: launch.repoId } : {}),
        },
        expanded,
      }),
    [tabPick, teamFilter, title, issueTeamId, boardPick, statusId, priority, assignee.assigneeId, labelIds, launch.launch.device?.deviceId, launch.launch.accountKey, launch.launch.model, launch.launch.effortValue, launch.repoId, expanded]
  )
  const stateJson = JSON.stringify(stateValue)
  // composer-draft.json: picks alone never keep a row. The state is written
  // only beside content (text or a title), and once more as it empties (the
  // writer then deletes the row): a pick defaulting while the synced row is
  // still on its way never writes over it.
  const written = composerHasContent({ text, title })
  const hasContent = composerHasContent({ text, title, attachmentIds: launch.images.map((image) => image.url) })
  const lastWritten = useRef<string | null>(null)
  const hadContent = useRef(false)
  const setDraftState = draft?.setState
  useEffect(() => {
    if (!setDraftState) return
    if (!written && !hadContent.current) return
    hadContent.current = written
    if (lastWritten.current === stateJson) return
    lastWritten.current = stateJson
    // Our own write is no row to restore from.
    restoredRef.current = true
    setDraftState(stateValue as unknown as Record<string, unknown>)
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [stateJson, written, setDraftState])

  // ── Clearing ──────────────────────────────────────────────────────────────
  const clearAll = () => {
    setTitle(``)
    setLabelIds([])
    setPriority(`none`)
    setAssigneeState({ assigneeId: null, assigneeAgentId: null })
    setStatusId(null)
    setKnown(new Map())
    launch.clearImages?.()
    keptImages = []
    draft?.setState(null, { now: true })
    setText(``, { now: true })
    if (draftKey) writeComposerCaret(draftKey, null)
  }

  const discard = () => {
    clearAll()
  }

  // ── Create (the Issue tab) ────────────────────────────────────────────────
  const canCreate = !creating && title.trim().length > 0 && board !== null
  const createIssue = async (): Promise<boolean> => {
    if (!canCreate || !board) return false
    setCreating(true)
    try {
      const assigneePick = assigneeWrite(assignee)
      // The files ride as the issue's Files rows: their markers leave the text.
      const description = text.replace(/\[Image #\d+\]/g, ``).trim()
      const result = await trpc.issues.create.mutate(
        {
          boardId: board.id,
          title: title.trim(),
          ...statusUpdatePayload(status),
          priority,
          assigneeId: assigneePick.assigneeId ?? undefined,
          assigneeAgentId: assigneePick.assigneeAgentId ?? undefined,
          description: toIssueDescription(description) ?? undefined,
          labelIds: labelIds.length > 0 ? labelIds : undefined,
        },
        SKIP_ERROR_TOAST
      )
      writeScopeUse(me, `issue`, { teamId: board.teamId, boardId: board.id })
      const files = launch.images.map((image) => image.file)
      for (const file of files) {
        try {
          await uploadIssueAttachment(result.issue.id, file, { asFile: true })
        } catch (error) {
          failedAction(`upload`, `the file`, error)
        }
      }
      await issueCollection.utils.awaitTxId(result.txId).catch(() => undefined)
      clearAll()
      onDoneRef.current?.()
      const teamSlug = memberTeams.find((row) => row.id === board.teamId)?.slug
      if (teamSlug) {
        void navigate({
          to: `/t/$teamSlug/boards/$boardSlug/issues/$issueIdentifier`,
          params: { teamSlug, boardSlug: board.slug, issueIdentifier: result.issue.identifier },
        })
      }
      return true
    } catch (error) {
      // A create could file the issue twice: no Retry.
      failedAction(`create`, `the issue`, error)
      return false
    } finally {
      setCreating(false)
    }
  }

  const submit = async () => {
    if (target.kind === `issue`) {
      await createIssue()
      return
    }
    await launch.submit()
  }
  // A send deletes the draft (its text the launcher cleared): the state too.
  const wasBusy = useRef(false)
  useEffect(() => {
    if (wasBusy.current && !launch.busy && launch.text.trim() === `` && launch.images.length === 0) {
      draft?.setState(null, { now: true })
      if (draftKey) writeComposerCaret(draftKey, null)
    }
    wasBusy.current = launch.busy
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [launch.busy])

  const pickTeam = useCallback(
    (value: string) => setTeamFilter((current) => teamFilterPick(current, value, memberTeamIds)),
    [memberTeamIds]
  )

  const issue: NewComposerIssue = {
    title,
    teamId: issueTeamId,
    boardId,
    statusId,
    priority,
    assigneeId: assignee.assigneeId,
    assigneeAgentId: assignee.assigneeAgentId,
    labelIds,
    board,
    boards,
    status,
    setTitle,
    setBoard: setBoardPick,
    setStatus: (next) => setStatusId(next.id),
    setPriority,
    setAssignee: (next) => setAssigneeState(assigneeWrite(next)),
    toggleLabel: (id) => setLabelIds((current) => (current.includes(id) ? current.filter((x) => x !== id) : [...current, id])),
    creating,
    canCreate,
    create: createIssue,
  }

  return {
    launch,
    tabs,
    selectTab,
    target,
    bottomRow,
    teams: memberTeams,
    teamFilter,
    pickTeam,
    expanded,
    setExpanded,
    issue,
    toggleIssue,
    chippedIssues,
    hasContent,
    submit,
    busy: target.kind === `issue` ? creating : launch.busy,
    blocked: target.kind === `issue` ? !canCreate : launch.blocked,
    discard,
    draftKey,
  }
}
