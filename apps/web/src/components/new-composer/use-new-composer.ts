import { useCallback, useEffect, useMemo, useRef, useState } from "react"
import { inArray, useLiveQuery } from "@tanstack/react-db"
import { useNavigate } from "@tanstack/react-router"
import {
  composerBottomRow,
  composerHasContent,
  composerTabs,
  teamFilterPick,
  type ComposerBottomRow,
  type ComposerTabs,
  type TeamFilter,
} from "@exp/domain-contract/new-composer"
import { restoreComposerState, type ComposerDraftState } from "@exp/domain-contract/composer-draft"
import { composerTextAfterSend } from "@exp/domain-contract/composer-send"
import { TEMPORARY_PICK } from "@exp/domain-contract/composer-agent-row"
import type { Board, Issue, Team } from "@/db/schema"
import { useLaunchComposer, type LaunchComposerModel, type LaunchSeed } from "@/hooks/use-launch-composer"
import { useAgentsReady } from "@/hooks/use-agent-row"
import { useMemberTeams } from "@/components/home/use-member-teams"
import { useBoardsForTeams } from "@/hooks/use-team-data"
import { useTeamStatuses } from "@/hooks/use-team-statuses"
import { issueCollection } from "@/lib/collections"
import { trpc } from "@/lib/trpc-client"
import { failedAction, SKIP_ERROR_TOAST } from "@/lib/action-error"
import { transportErrorMessage } from "@/lib/trpc-error"
import { toIssueDescription, type IssuePriority } from "@/lib/domain"
import { statusUpdatePayload, type StatusRowOption } from "@/lib/team-statuses"
import { assigneeWrite, type IssueAssignee } from "@/lib/issue-assignee"
import { resolveIssueScope } from "@/lib/scope-world"
import { writeScopeUse } from "@/lib/scope-recents"
import { draftLandingNavigation } from "@/lib/issue-draft-page"
import { clearPendingShare } from "@/lib/share/pending-share"
import { classifyPendingFile, type PendingAttachment } from "@/lib/pending-images"
import { deviceHasRunnableAgent, deviceIsOnline, type SteerDevice } from "@/lib/steer-devices"
import {
  issueChips,
  newComposerState,
  priorityFromState,
  rememberUploadTeam,
  restoreDraftAttachment,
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
// page made. #EXP-3045: the files upload BEFORE the issue is created; one
// that fails keeps the issue from being created and stays where it is.

/** What an opener hands the composer (the launch dialog's seed + a tab). */
export interface NewComposerSeed extends LaunchSeed {
  /** new-composer.json: `issue`, `agent:<id>` or `device:<id>`. */
  tab?: string
  /** The Issue tab's board and status (a board's New issue, a group's +). */
  boardId?: string
  statusId?: string
  /** The Issue tab's title (a share's first line); the description rides
   *  as `text`, the files as `files`. */
  title?: string
  /** A chat's New issue: the issue files into this chat (`issues.create
   *  ({sessionId})`) and the chat opens on it. */
  chatId?: string
  /** A share's New issue: the pending share is done once the issue is. */
  share?: boolean
}

/** The pending files of a closed composer, kept for its reopen in this tab
 *  (no refetch); the draft's `attachmentIds` restore them anywhere else. */
let keptImages: PendingAttachment[] = []
const keepImages = (images: PendingAttachment[]) => {
  keptImages = images
}
/** #EXP-3045: one create at a time, also across a close and a reopen. */
let creatingIssue = false
/** Test seam. */
export function resetKeptComposerFiles(): void {
  keptImages = []
}

/** The tab an opener names: its own, else its device's. */
function seedTab(seed: NewComposerSeed | null): string | null {
  return seed?.tab ?? (seed?.deviceId ? `device:${seed.deviceId}` : null)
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
  /** Every target, the selected one and whether it can be sent to. */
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
  /** The opener asked for a device (a launch, a device seed) and the tab
   *  row has none: the host says why (live steering off). */
  wantsDevice: boolean
  /** The selected agent's model pick (null = its conversation's / default). */
  agentModel: string | null
  setAgentModel: (model: string) => void
}

export function useNewComposer({
  team,
  me,
  devices,
  seed,
  onSeedConsumed,
  onDone,
  seedTeam = null,
  steeringOff = false,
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
  /** The instance runs no relay: no device list ever comes. */
  steeringOff?: boolean
}): NewComposerModel {
  const navigate = useNavigate()
  const { teams: memberTeams, teamIds: memberTeamIds } = useMemberTeams(me)
  const [teamFilter, setTeamFilter] = useState<TeamFilter>(`all`)
  const filteredTeams = useMemo(
    () => (teamFilter === `all` ? memberTeams : memberTeams.filter((row) => teamFilter.includes(row.id))),
    [memberTeams, teamFilter]
  )
  // new-composer.json #EXP-2974: a pick (a press, a seed, a restored tab)
  // stays, whatever happens to its target; `tabName` = its last known name.
  const [tabPick, setTabPick] = useState<string | null>(() => seedTab(seed))
  const [tabName, setTabName] = useState<string | null>(null)
  // A seeded launch that names no device (issues, a team) runs on one: the
  // device tab once the device list is in, for good (`seeking`).
  const [wantDevice, setWantDevice] = useState(() => !seedTab(seed) && Boolean(seed && seed.issueIds.length > 0))
  const [seeking, setSeeking] = useState(wantDevice)
  const [expanded, setExpanded] = useState(false)
  // Identifier → id of the issues chipped through + or a seed.
  const [known, setKnown] = useState<ReadonlyMap<string, string>>(() => new Map())

  // ── The launcher behind the agent and device tabs ─────────────────────────
  const [defaultTab, setDefaultTab] = useState<string | null>(null)
  const preTarget = tabTarget(tabPick ?? defaultTab)
  const [refIds, setRefIds] = useState<string[]>([])
  // An agent tab's model pick, per agent: it rides the message
  // (`sessions.send({agentId, model})`), conversation or not.
  const [agentModels, setAgentModels] = useState<Readonly<Record<string, string>>>({})
  const preAgentId = preTarget.kind === `agent` ? preTarget.id : null
  const agentModel = preAgentId ? (agentModels[preAgentId] ?? null) : null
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
    // What is lit is what Send uses: this device or none (#EXP-2974).
    devicePick: preTarget.kind === `device` ? preTarget.id : null,
    recipientPick: preTarget.kind === `agent` && preTarget.id ? preTarget.id : (tabPick ?? defaultTab) === null ? null : TEMPORARY_PICK,
    issueRefIds: refIds,
    initialImages: keptImages,
    keepImages,
    // composer-draft.json `state.attachmentIds`: files upload as picked.
    eagerUploads: true,
    onUploaded: rememberUploadTeam,
    agentModel,
  })
  useEffect(() => {
    if (!seedTeam) return
    setTeamFilter([seedTeam.id])
    setTabPick(null)
    setWantDevice(true)
    setSeeking(true)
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
  const agentsReady = useAgentsReady() && memberTeams.length > 0
  const devicesReady = devices !== null
  // Every listed device; the candidates (startable now) are the targets.
  const listedDevices = useMemo(() => {
    const candidates = new Set(launch.candidateDevices.map((device) => device.deviceId))
    return (devices ?? launch.candidateDevices).map((device) => {
      const ready = candidates.has(device.deviceId)
      return {
        id: device.deviceId,
        name: device.deviceLabel || device.deviceId,
        online: ready || deviceIsOnline(device),
        coding: ready || deviceHasRunnableAgent(device),
      }
    })
  }, [devices, launch.candidateDevices])
  const seekedDevice = seeking && tabPick === null ? (launch.launch.device?.deviceId ?? null) : null
  const targets = composerTabs({
    agents,
    me,
    devices: listedDevices,
    picked: seekedDevice ? `device:${seekedDevice}` : tabPick,
    pickedName: tabName,
    agentsLoaded: agentsReady,
    devicesLoaded: devicesReady,
  })
  // A play button's device is still on its way: nothing goes to the default.
  // Without a device the default takes it, which needs the agents.
  const sought = devicesReady && (seekedDevice !== null || agentsReady)
  const seekingNow = seeking && tabPick === null && !sought && !steeringOff
  const tabs = seekingNow ? { ...targets, state: `loading` as const } : targets
  const target = tabTarget(tabs.selected)
  // The seeked device becomes the pick the moment it resolves; a list
  // without one leaves the default, and a later device changes nothing.
  useEffect(() => {
    if (!seeking || tabPick !== null || !sought) return
    setSeeking(false)
    setTabPick(tabs.selected)
  }, [seeking, tabPick, sought, tabs.selected])
  // The pick's name, kept for when its target is gone.
  const selectedLabel = tabs.state === `ready` ? (tabs.tabs.find((tab) => tab.value === tabPick)?.label ?? null) : null
  useEffect(() => {
    if (selectedLabel !== null && selectedLabel !== tabName) setTabName(selectedLabel)
  }, [selectedLabel, tabName])
  // The selected tab owns the recipient; until a pick, the default's (one
  // render behind: the agents come from the launcher).
  useEffect(() => {
    if (tabPick === null) setDefaultTab(tabs.selected)
  }, [tabPick, tabs.selected])
  // A device tab runs on that device.
  const setDeviceId = launch.launch.setDeviceId
  useEffect(() => {
    if (tabs.state !== `ready`) return
    if (target.kind === `device` && target.id && launch.launch.device?.deviceId !== target.id) setDeviceId(target.id)
  }, [tabs.state, target.kind, target.id, launch.launch.device?.deviceId, setDeviceId])
  const selectTab = useCallback((value: string) => {
    setWantDevice(false)
    setSeeking(false)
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
  const [title, setTitle] = useState(seed?.title ?? ``)
  // The opener's chat / share, kept past the seed's hand-off.
  const [origin, setOrigin] = useState(() => ({ chatId: seed?.chatId ?? null, share: Boolean(seed?.share) }))
  const [boardPick, setBoardPick] = useState<string | null>(seed?.boardId ?? null)
  const [statusId, setStatusId] = useState<string | null>(seed?.statusId ?? null)
  // What an opener seeded wins over the draft's restored values, even once
  // the seed itself is handed back (`onSeedConsumed`).
  const seeded = useRef({ tab: seedTab(seed) !== null, title: Boolean(seed?.title), boardId: Boolean(seed?.boardId), statusId: Boolean(seed?.statusId) })
  // A seed arriving after the mount (the home page's links, a share) applies
  // like one present at it.
  const firstSeed = useRef(seed)
  useEffect(() => {
    if (!seed || seed === firstSeed.current) return
    firstSeed.current = seed
    const tab = seedTab(seed)
    if (tab) {
      setTabPick(tab)
      setTabName(null)
      setWantDevice(false)
      setSeeking(false)
    } else if (seed.issueIds.length > 0) {
      setTabPick(null)
      setWantDevice(true)
      setSeeking(true)
    }
    if (seed.issueIds.length > 0) setSeedIssueIds(seed.issueIds)
    if (seed.title) setTitle(seed.title)
    if (seed.boardId) setBoardPick(seed.boardId)
    if (seed.statusId) setStatusId(seed.statusId)
    if (seed.chatId || seed.share) setOrigin({ chatId: seed.chatId ?? null, share: Boolean(seed.share) })
    seeded.current = {
      tab: seeded.current.tab || tab !== null,
      title: seeded.current.title || Boolean(seed.title),
      boardId: seeded.current.boardId || Boolean(seed.boardId),
      statusId: seeded.current.statusId || Boolean(seed.statusId),
    }
  }, [seed])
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
      teamIds: memberTeamIds,
      deviceIds: launch.candidateDevices.map((device) => device.deviceId),
      repositoryIds: (launch.repos ?? []).map((repo) => repo.id),
    }),
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [memberTeamIds, launch.candidateDevices, launch.repos]
  )
  const syncedState = draft?.state ?? null
  // #EXP-3045: the draft's files there is no answer for yet: their ids stay
  // in the draft, and nothing goes out without them.
  const [missingFiles, setMissingFiles] = useState<string[]>([])
  const missingRef = useRef(missingFiles)
  const setMissing = (ids: string[]) => {
    missingRef.current = ids
    setMissingFiles(ids)
  }
  /** Loads the draft's files `ids`; true = none is missing any more. */
  const loadFiles = async (ids: readonly string[]): Promise<boolean> => {
    const files = await Promise.all(ids.map((id) => restoreDraftAttachment(id, { classify: classifyPendingFile })))
    // A discard meanwhile dropped them: they stay dropped.
    const back = files.filter(
      (file, index): file is PendingAttachment => file !== null && file !== `later` && missingRef.current.includes(ids[index]!)
    )
    if (back.length > 0) launch.restoreImages?.(back)
    // Said once: its id leaves the draft here.
    const gone = files.filter((file, index) => file === null && missingRef.current.includes(ids[index]!)).length
    if (gone > 0) failedAction(`load`, gone === 1 ? `the file` : `${gone} files`)
    const answered = new Set(ids.filter((_, index) => files[index] !== `later`))
    setMissing(missingRef.current.filter((id) => !answered.has(id)))
    return missingRef.current.length === 0
  }
  const loadMissing = useRef(() => loadFiles(missingRef.current))
  loadMissing.current = () => loadFiles(missingRef.current)
  const isMissing = missingFiles.length > 0
  useEffect(() => {
    if (!isMissing) return
    const onOnline = () => void loadMissing.current()
    window.addEventListener(`online`, onOnline)
    return () => window.removeEventListener(`online`, onOnline)
  }, [isMissing])
  const pendingPicks = useRef<ComposerDraftState[`picks`] | null>(null)
  // The login first (it may switch the agent, reseeding its model), then
  // the model and effort on top.
  const applyPicks = (picks: ComposerDraftState[`picks`]) => {
    if (picks.account) launch.launch.setAccountKey(picks.account)
    if (picks.model) launch.launch.setModel(picks.model)
    if (picks.effort) launch.launch.setEffortValue(picks.effort)
  }
  // Restore once: what the row says, clamped to what the viewer has now.
  // An opener's seed (a tab, a board) wins over the restored values.
  useEffect(() => {
    if (restoredRef.current || !syncedState) return
    restoredRef.current = true
    const restored: ComposerDraftState = restoreComposerState(syncedState, available)
    if (!seeded.current.tab && !wantDevice && restored.tab) {
      setTabPick(restored.tab)
      setTabName(restored.tabName)
    }
    setTeamFilter(restored.teams)
    setExpanded(restored.expanded)
    if (restored.issue) {
      if (!seeded.current.title) setTitle(restored.issue.title)
      if (!seeded.current.boardId && restored.issue.boardId) setBoardPick(restored.issue.boardId)
      if (!seeded.current.statusId) setStatusId(restored.issue.status)
      setPriority(priorityFromState(restored.issue.priority) as IssuePriority)
      setAssigneeState({ assigneeId: restored.issue.assigneeId, assigneeAgentId: null })
      setLabelIds(restored.issue.labelIds)
    }
    // A device tab's picks wait for ITS device (its list may still load).
    const restoredDevice = restored.tab?.startsWith(`device:`) ? restored.tab.slice(`device:`.length) : null
    const picks = restoredDevice ? { ...restored.picks, deviceId: restoredDevice } : restored.picks
    if (picks.repositoryId) launch.setRepoId(picks.repositoryId)
    // An agent tab's model is that agent's pick, not the device launcher's.
    const restoredAgent = restored.tab?.startsWith(`agent:`) ? restored.tab.slice(`agent:`.length) : null
    if (restoredAgent && picks.model) {
      setAgentModels((current) => ({ ...current, [restoredAgent]: picks.model! }))
      applyPicks({ ...picks, model: undefined })
      if (picks.deviceId && launch.launch.device?.deviceId !== picks.deviceId) pendingPicks.current = { ...picks, model: undefined }
    } else applyPicks(picks)
    // The device's own defaults seed once it settles: a restored pick for
    // that device goes on top of them then.
    if (!restoredAgent && picks.deviceId && launch.launch.device?.deviceId !== picks.deviceId) pendingPicks.current = picks
    // The files, back from their ids (this tab's kept ones are there).
    const have = new Set(launch.images.map((image) => image.uploadedId))
    const ids = restored.attachmentIds.filter((id) => !have.has(id))
    if (ids.length > 0) {
      setMissing(ids)
      void loadFiles(ids)
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [syncedState])
  const restoredDeviceId = launch.launch.device?.deviceId
  useEffect(() => {
    const picks = pendingPicks.current
    if (!picks || restoredDeviceId !== picks.deviceId) return
    pendingPicks.current = null
    applyPicks(picks)
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [restoredDeviceId])

  // Write the state beside the text whenever it changes (after a restore).
  const uploadedIds = [...new Set([...launch.images.flatMap((image) => (image.uploadedId ? [image.uploadedId] : [])), ...missingFiles])]
  const uploadedKey = uploadedIds.join(`,`)
  const stateValue = useMemo(
    () =>
      newComposerState({
        tab: tabPick,
        tabName,
        teams: teamFilter,
        issue: { title, teamId: issueTeamId, boardId: boardPick, statusId, priority, assigneeId: assignee.assigneeId, labelIds },
        picks: {
          ...(launch.launch.device?.deviceId ? { deviceId: launch.launch.device.deviceId } : {}),
          ...(launch.launch.accountKey ? { account: launch.launch.accountKey } : {}),
          ...(agentModel ? { model: agentModel } : preAgentId === null && launch.launch.model ? { model: launch.launch.model } : {}),
          ...(launch.launch.effortValue ? { effort: launch.launch.effortValue } : {}),
          ...(launch.repoId ? { repositoryId: launch.repoId } : {}),
        },
        attachmentIds: uploadedIds,
        expanded,
      }),
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [tabPick, tabName, teamFilter, title, issueTeamId, boardPick, statusId, priority, assignee.assigneeId, labelIds, launch.launch.device?.deviceId, launch.launch.accountKey, launch.launch.model, launch.launch.effortValue, launch.repoId, expanded, uploadedKey, agentModel, preAgentId]
  )
  const stateJson = JSON.stringify(stateValue)
  // composer-draft.json: picks alone never keep a row. The state is written
  // only beside content (text or a title), and once more as it empties (the
  // writer then deletes the row): a pick defaulting while the synced row is
  // still on its way never writes over it.
  const written = composerHasContent({ text, title, attachmentIds: uploadedIds })
  const hasContent = composerHasContent({ text, title, attachmentIds: [...launch.images.map((image) => image.url), ...missingFiles] })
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

  // Once there is something to lose, the shown default IS the pick: an agent
  // list that changes never moves a written draft (#EXP-2974).
  useEffect(() => {
    if (tabPick !== null || (seeking && !steeringOff) || !hasContent || !agentsReady) return
    setTabPick((current) => current ?? tabs.selected)
  }, [tabPick, seeking, steeringOff, hasContent, agentsReady, tabs.selected])

  // ── Clearing ──────────────────────────────────────────────────────────────
  /** All of it, or just what went out with `sent` (what was typed or
   *  picked meanwhile stays). */
  const clearAll = (sent?: { text: string; images: readonly PendingAttachment[] }) => {
    setTitle(``)
    setLabelIds([])
    setPriority(`none`)
    setAssigneeState({ assigneeId: null, assigneeAgentId: null })
    setStatusId(null)
    setKnown(new Map())
    setMissing([])
    launch.dismissUploadToast?.()
    launch.clearImages?.(sent?.images)
    keptImages = sent ? keptImages.filter((image) => !sent.images.some((gone) => gone.url === image.url)) : []
    draft?.setState(null, { now: true })
    setText(sent ? (current) => composerTextAfterSend(sent.text, current) : ``, { now: true })
    if (draftKey) writeComposerCaret(draftKey, null)
  }

  const discard = () => {
    clearAll()
  }

  // ── Create (the Issue tab) ────────────────────────────────────────────────
  const canCreate = !creating && title.trim().length > 0 && board !== null
  const submitRef = useRef<() => Promise<void>>(async () => {})
  const retrySubmit = () => void submitRef.current()
  /** The draft's files still to load, asked for once more before a send. */
  const filesLoaded = async (): Promise<boolean> => {
    if (missingRef.current.length === 0 || (await loadMissing.current())) return true
    const count = missingRef.current.length
    failedAction(`load`, count === 1 ? `the file` : `${count} files`, undefined, {
      description: transportErrorMessage(),
      retry: retrySubmit,
    })
    return false
  }
  const createIssue = async (): Promise<boolean> => {
    if (!canCreate || !board || creatingIssue) return false
    creatingIssue = true
    setCreating(true)
    try {
      // Nothing is created before every file is in the board's team, where
      // the issue claims them as its Files.
      if (!(await filesLoaded())) return false
      const files = launch.uploadImages ? await launch.uploadImages(board.teamId, retrySubmit) : []
      if (!files) return false
      const assigneePick = assigneeWrite(assignee)
      // The files ride as the issue's Files rows: their markers leave the text.
      const sentText = draft?.textRef.current ?? text
      const description = sentText.replace(/\[Image #\d+\]/g, ``).trim()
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
          // A chat's New issue files into that chat (EXP-1291).
          ...(origin.chatId ? { sessionId: origin.chatId } : {}),
          ...(files.length > 0 ? { attachmentIds: files.map((image) => image.uploadedId!) } : {}),
        },
        SKIP_ERROR_TOAST
      )
      writeScopeUse(me, origin.share ? `share` : `issue`, { teamId: board.teamId, boardId: board.id })
      if (origin.share) void clearPendingShare()
      await issueCollection.utils.awaitTxId(result.txId).catch(() => undefined)
      clearAll({ text: sentText, images: files })
      onDoneRef.current?.()
      const teamSlug = memberTeams.find((row) => row.id === board.teamId)?.slug
      if (teamSlug) {
        // A chat's issue opens in its chat (its Issues tab), else its page.
        void navigate(
          draftLandingNavigation({
            teamSlug,
            chatId: origin.chatId,
            boardSlug: board.slug,
            issueId: result.issue.id,
            identifier: result.issue.identifier,
          }) as never
        )
      }
      return true
    } catch (error) {
      // A create could file the issue twice: no Retry.
      failedAction(`create`, `the issue`, error)
      return false
    } finally {
      creatingIssue = false
      setCreating(false)
    }
  }

  // A target that is gone or not in yet: nothing goes anywhere.
  const held = tabs.state !== `ready`
  const submit = async () => {
    if (held) return
    if (target.kind === `issue`) {
      await createIssue()
      return
    }
    if (!(await filesLoaded())) return
    await launchSubmit.current()
  }
  submitRef.current = submit
  const launchSubmit = useRef(launch.submit)
  launchSubmit.current = launch.submit
  // A Retry is for the tab it was offered on.
  const dismissUploadToast = launch.dismissUploadToast
  const dismissRef = useRef(dismissUploadToast)
  dismissRef.current = dismissUploadToast
  useEffect(() => () => dismissRef.current?.(), [tabs.selected])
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
    blocked: held || (target.kind === `issue` ? !canCreate : launch.blocked),
    discard,
    draftKey,
    wantsDevice: wantDevice && target.kind !== `device`,
    agentModel: target.kind === `agent` && target.id ? (agentModels[target.id] ?? null) : null,
    setAgentModel: (next: string) => {
      if (target.kind !== `agent` || !target.id) return
      const id = target.id
      setAgentModels((current) => ({ ...current, [id]: next }))
    },
  }
}
