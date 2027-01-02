import { agentForwardText } from "@exp/domain-contract/session-brief"
import { useComposerDesignPick } from "@/hooks/use-design-systems"
import { useWakeableDevices } from "@/components/devices/cloud-device"
import { useCallback, useEffect, useMemo, useRef, useState } from "react"
import { useComposerDraft, type ComposerDraftField } from "@/hooks/use-composer-draft"
import type { ComposerDraftTarget } from "@exp/domain-contract/composer-draft"
import type { TeamFilter } from "@exp/domain-contract/new-composer"
import { sendSessionMessage } from "@/lib/enet/send-sealed"
import { inArray, useLiveQuery } from "@tanstack/react-db"
import { useNavigate } from "@tanstack/react-router"
import { actionErrorTitle, toast } from "@exp/ui"
import {
  type AgentDefaults,
  SESSIONS_SEND_MAX_ISSUES,
  type sessionsSendInputSchema,
} from "@exp/db-schema/domain"
import type { z } from "zod"
import type { Board, Issue, SyncedPrompt } from "@/db/schema"
import { useMcpServers } from "@/hooks/use-mcp-servers"
import { useTeamBoards, useTeamById, useTeamMemberships } from "@/hooks/use-team-data"
import type { ComposerTeamsBinding } from "@/components/launch-dialog/team-pick"
import type { ComposerComputerUseBinding } from "@/components/launch-dialog/composer-plus-menu"
import { computerUseOffered, computerUseSendKey } from "@/components/launch-dialog/composer-menu"
import { useTeamRepos } from "@/hooks/use-team-repos"
import { usePrompts } from "@/hooks/use-prompts"
import {
  composerAgentRow,
  pickForSubject,
  seedPick,
  subjectAfterPick,
  TEMPORARY_PICK,
  type ComposerAgentRowState,
} from "@exp/domain-contract/composer-agent-row"
import { issueCollection, sessionCollection } from "@/lib/collections"
import { useMyAgentConversation, useTeamAgentRows } from "@/hooks/use-agent-row"
import {
  chatRepoOptions,
  defaultChatRepoId,
  type ChatRepoOption,
} from "@/lib/chat-repo"
import type { CodingLaunchPrefs } from "@/lib/coding-launch-prefs"
import { byCreatedAtDesc } from "@/lib/ordering"
import {
  dropPendingImage,
  markPendingImageUploaded,
  uploadFitsTeam,
  stagePendingImages,
  type PendingAttachment,
} from "@/lib/pending-images"
import {
  deviceHasRunnableAgent,
  deviceIsMine,
  deviceIsOnline,
  isLocalAgent,
  type SteerDevice,
} from "@/lib/steer-devices"
import { uploadTeamSessionImageFile } from "@/lib/storage/issue-image-upload"
import { failedAction, SKIP_ERROR_TOAST } from "@/lib/action-error"
import { dismissUploadToast, toastRefusedPicks, uploadEach, uploadFailedToast, type UploadFailure } from "@/lib/upload-failures"
import { composerTextAfterSend } from "@exp/domain-contract/composer-send"
import { trpcErrorCode, trpcErrorMessage } from "@/lib/trpc-error"
import { requestAgentLogin } from "@/components/agent-login-dialog"
import {
  useLaunchOptions,
  type LaunchOptions,
} from "@/components/launch-dialog/use-launch-options"
import type { McpServerList } from "@/lib/mcp-servers"
import type { SyncedSkill } from "@/db/schema"
import { useSkills } from "@/hooks/use-skills"
import type { LaunchSeed } from "@/lib/launch-seed"
import { useChatScopeDefault } from "@/hooks/use-chat-scope-default"
import { writeScopeUse } from "@/lib/scope-recents"

// EXP-825: the ONE launcher's state: the Agent page composer (and the same
// composer in the launch dialog). What a session is ABOUT is a SUBJECT picked
// into the composer (issue chips, or one PROMPT chip off the `/` menu, NEW-2;
// picking the other kind swaps), the free text is the first message (instructions beside a subject),
// files ride as attachments, and the "+" carries every pick (S-3: Device,
// Account, Model, Repository and the work picks are its rows; no options
// line). S-3: the AGENT ROW over the card picks the recipient: an agent =
// `sessions.send({agentId})` into the viewer's chat with it, Temporary
// session = the start below.
//
// EXP-1293: a start is ONE `sessions.send` in the ACTIVE team: a
// new root (a chat) on the picked device, with the subject as its facets
// (`issueIds` | `promptId` (+ `repositoryId`) | `repositoryId`). The server writes a
// `queued` row the device picks up; the composer awaits that row's sync
// (bounded) and opens the chat. No builtins, no resume, no start ids and
// no landing watch: the row exists the moment the mutation returns.

export type { LaunchSeed }

/** One prompt as the composer lists it: the synced, body-less row. */
export type ComposerPrompt = SyncedPrompt
/** S-3: one circle of the agent row (composer-home.json `agentRow`): a
 *  synced `agents` definition the viewer sees. */
export interface ComposerAgent {
  id: string
  name: string
  icon: string | null
  color: string | null
  sortOrder: number
  role: string | null
  ownerId: string
  /** #EXP-1714: the global Assistant's is the viewer's personal team. */
  teamId?: string
  /** #FEED-316: the device its conversation runs on (the Computer use row). */
  deviceId?: string | null
  /** #EXP-2668: its login (a profile id) and CLI, shown read-only. */
  account?: string | null
  cli?: string | null
  /** #EXP-2696: the model its definition pins (null = none). */
  model?: string | null
}

export type LaunchSubject =
  | { kind: `issues`; ids: string[] }
  | { kind: `prompt`; id: string }
  | null

/** Hard cap per session: parity with `sessions.send`'s zod cap. */
export const MAX_ISSUES_PER_RUN = SESSIONS_SEND_MAX_ISSUES
// Above this, a batch gets a soft token-cost note (matches the native sheets).
export const BATCH_COST_HINT_THRESHOLD = 6
/** How long a start waits for its row to sync before it opens the chat
 *  anyway (the page renders its own skeleton until the row lands). */
export const START_SYNC_WAIT_MS = 4_000

// Only issues in a state worth coding are offered (mirrors the desktop
// picker). EXP-314: keyed on the dual-written ANCHOR enum, so custom
// statuses anchor into this set automatically.
const CODEABLE_STATUSES = new Set<string>([`backlog`, `in_progress`, `in_review`])

/** The submit's label per subject (its aria-label + tooltip). */
export function submitLabelFor(
  subject: LaunchSubject,
  /** S-3: the agent row picked an agent (a message, not a start). */
  toAgent = false
): string {
  if (toAgent) return `Send`
  if (subject === null || subject.kind === `prompt`) return `Start session`
  return subject.ids.length >= 2
    ? `Start batch · ${subject.ids.length}`
    : `Start coding`
}

export type SessionsSendInput = z.input<typeof sessionsSendInputSchema>

/**
 * The `sessions.send` payload for a NEW root, pure so the mapping is a test:
 * the runner picks off `buildOptions` (`agent` → `cli`; blank model/effort
 * omitted = the CLI default), the text and attachments, then the subject's
 * facets (`issueIds`, or `promptId` beside the picked repository, or the
 * chat's `repositoryId`; repo-less = none).
 */
export function buildSendInput(args: {
  teamId: string
  deviceId: string
  options: CodingLaunchPrefs
  text: string
  attachmentIds: readonly string[]
  subject: LaunchSubject
  repoId: string
  /** #EXP-2171: issues defaulting to different repositories: the picked one
   *  (else the server resolves it from the first issue). */
  issuesRepoId?: string
  /** S-3: the agent row's pick (null = Temporary session). */
  agentId?: string | null
  /** EXP-1686: the forwarded issues' identifiers (a to-agent send's refs). */
  issueIdentifiers?: readonly string[]
  /** #EXP-1715: the Assistant's Teams pick (undefined = not the Assistant). */
  scopeTeamIds?: readonly string[] | null
  /** #FEED-316: a to-agent send's Computer use key (`computerUseSendKey`). */
  agentComputerUse?: boolean
  /** #EXP-2772 (design-systems.json `composerPick`): a Temporary session's
   *  Design pick (`send`; null = left out, the default). */
  designSystemPick?: string | null
  /** #EXP-2696: a to-agent send's model pick (the conversation's from this
   *  turn on; unset = as it is). */
  agentModel?: string | null
}): SessionsSendInput {
  const { options, subject } = args
  const text = args.text.trim()
  // S-3 (composer-home.json `agentRow`): a picked agent = a message into the
  // caller's conversation with it. It runs on the agent's own device and
  // login: no runner picks ride but the Computer use pick (#FEED-316);
  // picked issues forward onto it.
  if (args.agentId) {
    // EXP-1686 (session-brief.json `forwardTextCases`): the refs lead the
    // person's text, the bubble's record of what was sent.
    const body = subject?.kind === `issues` ? agentForwardText(args.text, args.issueIdentifiers ?? []) : args.text
    return {
      teamId: args.teamId,
      agentId: args.agentId,
      ...(body.trim() ? { text: body } : {}),
      ...(args.attachmentIds.length > 0 ? { attachmentIds: [...args.attachmentIds] } : {}),
      ...(subject?.kind === `issues` ? { issueIds: [...subject.ids] } : {}),
      // #FEED-316 (composer-menu.json `computerUse`): the turn's pick rides
      // to the agent, both ways; its new roots inherit it.
      ...(args.agentComputerUse !== undefined ? { computerUse: args.agentComputerUse } : {}),
      ...(args.agentModel ? { model: args.agentModel } : {}),
      ...(args.scopeTeamIds !== undefined
        ? { scopeTeamIds: args.scopeTeamIds === null ? null : [...args.scopeTeamIds] }
        : {}),
    }
  }
  return {
    teamId: args.teamId,
    deviceId: args.deviceId,
    cli: options.agent,
    ...(options.account ? { account: options.account } : {}),
    ...(options.model ? { model: options.model } : {}),
    ...(options.effort ? { effort: options.effort } : {}),
    ...(options.computerUse !== undefined ? { computerUse: options.computerUse } : {}),
    ...(options.mcpServerIds && options.mcpServerIds.length > 0
      ? { mcpServerIds: [...options.mcpServerIds] }
      : {}),
    ...(options.skillIds && options.skillIds.length > 0
      ? { skillIds: [...options.skillIds] }
      : {}),
    ...(text ? { text: args.text } : {}),
    ...(args.attachmentIds.length > 0 ? { attachmentIds: [...args.attachmentIds] } : {}),
    // #EXP-2772: only a pick that differs from the default rides out.
    ...(args.designSystemPick && !isLocalAgent(options.agent) ? { designSystemPick: args.designSystemPick } : {}),
    // #EXP-2027 (composer-menu.json `teamsPick`): a plain chat's OTHER picked
    // teams (its own = `teamId`); none = its own team only, nothing sent.
    ...(args.scopeTeamIds && args.scopeTeamIds.length > 0 ? { scopeTeamIds: [...args.scopeTeamIds] } : {}),
    // #EXP-2746 (composer-menu.json `repositories`): a phone's local agent
    // runs on no repository.
    ...(subject?.kind === `issues`
      ? { issueIds: [...subject.ids], ...(args.issuesRepoId && !isLocalAgent(options.agent) ? { repositoryId: args.issuesRepoId } : {}) }
      : {
          ...(subject?.kind === `prompt` ? { promptId: subject.id } : {}),
          ...(args.repoId && !isLocalAgent(options.agent) ? { repositoryId: args.repoId } : {}),
        }),
  }
}

/** The failure toast, `Couldn't start the session` (FEED-79), with a
 *  "Sign in" action when the refusal is one a remote sign-in can fix (a
 *  PRECONDITION on one of the caller's OWN devices); everything else offers Retry. */
function startFailureToast(
  error: unknown,
  device: SteerDevice,
  agent: string,
  retry: () => void
): void {
  const canSignIn =
    trpcErrorCode(error) === `PRECONDITION_FAILED` &&
    deviceIsMine(device) &&
    // #EXP-2746: a phone's local agent has no login to sign in to.
    !isLocalAgent(agent)
  if (!canSignIn) {
    failedAction(`start`, `the session`, error, { retry })
    return
  }
  toast.error(actionErrorTitle(`start`, `the session`), {
    description: trpcErrorMessage(error, `The session could not be started`),
    action: { label: `Sign in`, onClick: () => requestAgentLogin({ device, agent }) },
  })
}

/** Wait for `txid` to sync, at most `ms`; never throws. */
async function awaitSynced(txid: number, ms: number): Promise<void> {
  let timer: ReturnType<typeof setTimeout> | undefined
  await Promise.race([
    sessionCollection.utils.awaitTxId(txid).catch(() => undefined),
    new Promise<void>((resolve) => {
      timer = setTimeout(resolve, ms)
    }),
  ])
  clearTimeout(timer)
}

/** #EXP-2027 (sidebar-tree.json HOME's composer): the team-less Home's
 *  composer spans every member team. */
export interface LaunchComposerHome {
  /** The member teams in team order (sidebar-tree.json `sidebarTeams`). */
  teams: readonly { id: string; name: string; iconUrl: string | null }[]
  /** `/home?team=<id>` (a team menu's New › Session): that team as the plain
   *  chat's Teams pick, the agent row on Temporary session. A fresh object
   *  applies again. */
  seedTeam?: { id: string; repositoryId?: string } | null
}

/** The plain chat's teams (#EXP-2027): the pick kept in team order; nothing
 *  picked (or nothing left) = the resolver's default team (#EXP-2249), else
 *  none: never silently the first team. Pure. */
export function plainChatTeamIds(
  picked: readonly string[] | null,
  teams: readonly { id: string }[],
  resolved: string | null
): string[] {
  const kept = teams.filter((team) => picked?.includes(team.id)).map((team) => team.id)
  if (kept.length > 0) return kept
  return teams.filter((team) => team.id === resolved).map((team) => team.id)
}

/** The team a Home send lands in (#EXP-2027): an agent's own team (#EXP-2782:
 *  the Assistant's too, never the page's), a plain chat's first picked team.
 *  Pure. */
export function homeEffectiveTeamId(input: {
  teamId: string
  recipient: Pick<ComposerAgent, `teamId`> | null
  plainTeamIds: readonly string[]
}): string {
  if (input.recipient === null) return input.plainTeamIds[0] ?? input.teamId
  return input.recipient.teamId ?? input.teamId
}

/** #EXP-2772: the + menu's Design row (`useComposerDesignPick`). */
export type ComposerDesignPick = ReturnType<typeof useComposerDesignPick>

export interface LaunchComposerModel {
  /** The team everything team-scoped follows (Home: the EFFECTIVE team). */
  teamId: string
  subject: LaunchSubject
  /** The subject prompt's row (null while it is not synced, or no prompt). */
  selectedPrompt: ComposerPrompt | null
  /** The team's prompts in server order (the `/` menu's rows). */
  prompts: ComposerPrompt[]
  /** Codeable issues on repo-backed boards, newest first. */
  eligibleIssues: Issue[]
  /** The checked issues' rows (a checked id not synced yet is absent). */
  checkedIssues: Issue[]
  toggleIssue: (issueId: string) => void
  /** The `/` menu's pick: the prompt becomes the subject. */
  pickPrompt: (promptId: string) => void
  clearPrompt: () => void
  /** S-3: the agent row over the card (composer-home.json `agentRow`);
   *  null = the host draws none: Temporary session. */
  agentRow: ComposerAgentRowState<ComposerAgent> | null
  /** #EXP-2136: a team by id, for the agent row's team marks. */
  teamOf: (teamId: string) => { id: string; name: string; iconUrl: string | null } | null
  /** The picked agent (null = Temporary session: today's launch). */
  recipient: ComposerAgent | null
  /** A circle's tap (an agent id or `TEMPORARY_PICK`). */
  pickRecipient: (id: string) => void
  /** #EXP-1715: the Teams pick while the recipient is the viewer's Assistant. */
  teams: ComposerTeamsBinding | null

  text: string
  setText: (text: string) => void
  images: PendingAttachment[]
  /** Stages files and drops their markers at `caret`; returns the caret
   * behind the last marker. */
  addFiles: (files: File[], caret: number) => number
  /** The strip's X; returns the caret after (composer-attachments.json). */
  removeImage: (url: string, caret?: number) => number

  /** The team's connected repositories (null until fetched). */
  repos: ChatRepoOption[] | null
  /** No subject or a prompt: the repository the session works in. */
  repoId: string
  setRepoId: (repoId: string) => void
  repoOptions: { value: string; label: string }[]

  launch: LaunchOptions
  /** #FEED-316: the Computer use toggle of a message to the picked agent
   *  (null = Temporary session: `launch` holds the run's). */
  agentComputerUse: ComposerComputerUseBinding | null
  /** Online machines with a runnable agent. */
  candidateDevices: SteerDevice[]
  /** #EXP-2668: the picked agent's own device (the context row, read-only). */
  recipientDevice?: SteerDevice | null
  /** EXP-836: why the machine a play button named is NOT the selected one. */
  deviceRequestNote: string | null
  mcpServers: McpServerList | null
  /** EXP-792: where a server the caller has not connected yet sends them. */
  mcpConnectHref: (serverId: string) => string | null
  /** #EXP-1659: the team's skills (name order), the + menu › Skills rows. */
  skills: SyncedSkill[]
  /** #EXP-2772 (composer-menu.json `design-system`): a Temporary session's
   *  Design pick (null = a message to an agent). */
  design: ComposerDesignPick | null

  submitLabel: string
  /** Something stops the submit; the notes say what. */
  blocked: boolean
  overCap: boolean
  spansRepos: boolean
  spansBranches: boolean
  costHint: boolean
  /** Uploading, or the start is in flight (the submit's pending spinner). */
  busy: boolean
  submit: () => Promise<void>
  /** #EXP-2696: the synced draft behind the field (its `state` for `new:`). */
  draft?: ComposerDraftField
  /** #EXP-2696: drop the pending files (a discard), or just the `sent`. */
  clearImages?: (sent?: readonly PendingAttachment[]) => void
  /** #EXP-2696: a reopened draft's files (already uploaded) join the strip
   *  behind what it holds; an id already there is skipped. */
  restoreImages?: (images: PendingAttachment[]) => void
  /** #EXP-3045: every pending file uploaded into the team, null = one
   *  failed (it stays, the toast names it and offers `retry`). */
  uploadImages?: (teamId: string, retry: () => void) => Promise<PendingAttachment[] | null>
  /** #EXP-3045: its Retry no longer fits (another tab). */
  dismissUploadToast?: () => void
}

export function useLaunchComposer({
  teamId,
  devices,
  seed,
  onSeedConsumed,
  onStarted,
  agentRow: withAgentRow = false,
  me = null,
  home = null,
  draftTarget,
  teamFilter,
  recipientPick,
  devicePick = null,
  issueRefIds,
  initialImages,
  keepImages,
  eagerUploads = false,
  onUploaded,
  agentModel = null,
}: {
  /** #EXP-2696: the picked agent's model pick, sent with the message. */
  agentModel?: string | null
  /** #EXP-2696: upload each picked file AT ONCE (an owner-less team upload
   *  `sessions.send` claims later), so a draft keeps its files by id. */
  eagerUploads?: boolean
  /** #EXP-2696: an eager upload landed (its id, its team). */
  onUploaded?: (id: string, teamId: string) => void
  /** #EXP-2696: the draft the field writes (default: the team's New chat). */
  draftTarget?: ComposerDraftTarget
  /** #EXP-2696 (new-composer.json TEAM FILTER): the New composer's filter
   *  drives the Assistant's teams and a Temporary session's. */
  teamFilter?: TeamFilter
  /** #EXP-2696: the New composer's selected tab owns the recipient (an
   *  agent id or `TEMPORARY_PICK`): no subject moves it. */
  recipientPick?: string | null
  /** #EXP-2974: the New composer's device tab: the send starts on it or
   *  nowhere, never on another device. */
  devicePick?: string | null
  /** #EXP-2696: the issue chips in the text (their ids) ARE the issues
   *  subject (a prompt picked off `/` still wins). */
  issueRefIds?: readonly string[]
  /** #EXP-2696: the pending files a remount picks up again. */
  initialImages?: PendingAttachment[]
  /** #EXP-2696: on unmount the pending files go here (kept, not revoked). */
  keepImages?: (images: PendingAttachment[]) => void
  /** The composer's team (Home: the default team, which keys the draft and
   *  carries the Assistant's sends). */
  teamId: string
  /** #EXP-2027: the team-less Home (every member team); null = one team. */
  home?: LaunchComposerHome | null
  /** S-3: draw the agent row (the agent home and, EXP-1451, the
   *  start-coding dialog). */
  agentRow?: boolean
  /** The viewer (their own Assistant leads the agent row). */
  me?: string | null
  /** The caller's machines (`useSteerDevices`); null while syncing. */
  devices: SteerDevice[] | null
  /** The route's one-shot preselection; consumed once, then reported. */
  seed: LaunchSeed | null
  onSeedConsumed: () => void
  /** The session started (its row synced, or the wait gave up); called
   *  right before the composer opens its chat. */
  onStarted?: (sessionId: string) => void
}): LaunchComposerModel {
  const navigate = useNavigate()
  const [subjectState, setSubject] = useState<LaunchSubject>(null)
  // #EXP-2696: the New composer's chips are the issues subject.
  const issueRefKey = issueRefIds?.join(`,`)
  const subject = useMemo<LaunchSubject>(() => {
    if (issueRefIds === undefined || subjectState?.kind === `prompt`) return subjectState
    return issueRefIds.length > 0 ? { kind: `issues`, ids: [...issueRefIds] } : null
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [subjectState, issueRefKey])
  // #FEED-219 (composer-draft.json): the field IS the team's New chat draft
  // (`newChat:<teamId>`, the home and the start dialog share it), synced.
  // #EXP-2696: the New composer's is the person's one `new:<userId>` row.
  const draft = useComposerDraft(draftTarget ?? { kind: `newChat`, id: teamId }, teamId)
  const { text, setText } = draft
  const [images, setImages] = useState<PendingAttachment[]>(() => initialImages ?? [])
  const [repoId, setRepoId] = useState(``)
  const [sending, setSending] = useState(false)
  // The strip as of now: every write goes through `updateImages`, so an
  // upload that just landed is known before the next render.
  const imagesRef = useRef(images)
  const updateImages = useCallback((change: (current: PendingAttachment[]) => PendingAttachment[]) => {
    imagesRef.current = change(imagesRef.current)
    setImages(imagesRef.current)
  }, [])
  const uploadTeamRef = useRef(``)

  // ── Data ──────────────────────────────────────────────────────────────────

  // S-3: the agent row (composer-home.json `agentRow`): the viewer's
  // Assistant first and preselected, the team agents, Temporary session.
  // #EXP-1714: the team's agents + the viewer's global Assistant.
  // #EXP-2027: Home lists the Assistant + the agents of EVERY member team.
  const homeTeams = home?.teams ?? null
  const homeTeamKey = homeTeams?.map((team) => team.id).join(`,`) ?? null
  const homeTeamIds = useMemo(
    () => homeTeams?.map((team) => team.id) ?? [],
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [homeTeamKey]
  )
  const teamAgents = useTeamAgentRows(withAgentRow ? (homeTeams ? homeTeamIds : [teamId]) : [], me)
  const agentRows = withAgentRow ? teamAgents : null
  const [pickedState, setPicked] = useState<string | null>(null)
  const picked = recipientPick !== undefined ? recipientPick : pickedState
  const agentRow = useMemo(
    () =>
      withAgentRow
        ? composerAgentRow({
            agents: ((agentRows ?? []) as ComposerAgentSource[]).map(toComposerAgent),
            me,
            picked,
          })
        : null,
    [withAgentRow, agentRows, me, picked]
  )
  // #EXP-2974: a named agent that is not listed is NO recipient: the row's
  // fallback (the Assistant) must never get a message meant for it.
  const recipientGone = Boolean(recipientPick) && agentRow !== null && !agentRow.options.includes(recipientPick!)
  const recipient = recipientGone ? null : (agentRow?.agent ?? null)
  const { myTeams } = useTeamMemberships(me ?? undefined)
  const pickTeams = useMemo(
    () => myTeams.map((team) => ({ id: team.id, name: team.name, iconUrl: team.iconUrl ?? null })),
    [myTeams]
  )
  const teamOf = useCallback((id: string) => pickTeams.find((team) => team.id === id) ?? null, [pickTeams])
  // #EXP-2696: the New composer's filter: All = every team (null).
  const filterIds = teamFilter === undefined ? undefined : teamFilter === `all` ? null : teamFilter
  // #EXP-2027 (sidebar-tree.json HOME): a plain chat (Temporary session)
  // carries THE same Teams pick: at least one team, the first by default.
  const [plainPickedState, setPlainPicked] = useState<string[] | null>(null)
  const plainPicked = filterIds !== undefined ? filterIds : plainPickedState
  // The PRIMARY team (repos, prompts, skills, MCP servers, device) leads:
  // `?team=`'s preset while it stays picked, else the first in team order.
  const [primaryTeamId, setPrimaryTeamId] = useState<string | null>(null)
  // #EXP-2273: what the cues read besides the text: the repository and the
  // device picked BY HAND (a preselected one says nothing).
  const [pickedRepo, setPickedRepo] = useState<string | null>(null)
  const [pickedDevice, setPickedDevice] = useState<string | null>(null)
  const chatScope = useChatScopeDefault({
    me,
    teams: homeTeams,
    text,
    repositoryId: pickedRepo,
    deviceRowId: devices?.find((row) => row.deviceId === pickedDevice)?.rowId ?? null,
    picked: plainPicked !== null || subject !== null || sending,
  })
  const resolvedTeamId = chatScope.resolved?.teamId ?? null
  const plainTeamIds = useMemo(() => {
    const ids = plainChatTeamIds(plainPicked, homeTeams ?? [], resolvedTeamId)
    return primaryTeamId && ids.includes(primaryTeamId) ? [primaryTeamId, ...ids.filter((id) => id !== primaryTeamId)] : ids
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [plainPicked, homeTeamKey, resolvedTeamId, primaryTeamId])
  const homePickTeams = useMemo(
    () => homeTeams?.map((team) => ({ id: team.id, name: team.name, iconUrl: team.iconUrl })) ?? [],
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [homeTeamKey, homeTeams?.map((team) => `${team.name}:${team.iconUrl ?? ``}`).join(`|`)]
  )
  const effectiveTeamId = homeTeams
    ? homeEffectiveTeamId({ teamId, recipient, plainTeamIds })
    : teamId
  const effectiveTeamRef = useRef(effectiveTeamId)
  const designPick = useComposerDesignPick(effectiveTeamId, repoId || null)
  effectiveTeamRef.current = effectiveTeamId
  // #EXP-2696: where an eager upload lands (the send's own team).
  const uploadTeam = recipient?.teamId ?? effectiveTeamId
  uploadTeamRef.current = uploadTeam
  // #EXP-2782: the Assistant has no team scope (always every team).
  const teams: ComposerTeamsBinding | null = homeTeams && recipient === null
      ? {
          teams: homePickTeams,
          picked: plainTeamIds,
          owner: { kind: `home` },
          // #EXP-2249: ONE team, the pill's pick.
          onChange: (next) => setPlainPicked(next ?? homeTeamIds),
          single: {
            resolved: chatScope.resolved,
            recents: chatScope.recents,
            reason: plainPicked === null ? (chatScope.resolved?.reason ?? null) : null,
            flash: chatScope.flash,
          },
        }
      : null
  // `?team=`: the plain chat in that team.
  const seedTeam = home?.seedTeam ?? null
  useEffect(() => {
    if (!seedTeam) return
    setPlainPicked([seedTeam.id])
    setPrimaryTeamId(seedTeam.id)
    setPicked(TEMPORARY_PICK)
  }, [seedTeam])

  const repos = useTeamRepos(effectiveTeamId)
  const seedRepoRef = useRef<string | null>(null)
  seedRepoRef.current = seedTeam?.repositoryId ?? null
  // The default repository, seeded once per team: a team change waits for
  // that team's list (never the previous team's stale one).
  const repoSeed = useRef<{ team: string; stale: ChatRepoOption[] | null; done: boolean } | null>(null)
  useEffect(() => {
    if (repoSeed.current?.team !== effectiveTeamId) {
      const first = repoSeed.current === null
      repoSeed.current = { team: effectiveTeamId, stale: first ? null : repos, done: false }
      if (!first) {
        setRepoId(``)
        setPickedRepo(null)
      }
    }
    const latch = repoSeed.current
    if (latch.done || !repos || repos === latch.stale) return
    latch.done = true
    // #EXP-2171: a seeded repository (New chat in this repository) wins.
    const seededRepo = seedRepoRef.current
    setRepoId(seededRepo && repos.some((repo) => repo.id === seededRepo) ? seededRepo : defaultChatRepoId(repos))
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [repos, effectiveTeamId])
  // A repository seeded into an already loaded team applies at once.
  useEffect(() => {
    const seeded = seedTeam?.repositoryId
    if (seeded && seedTeam?.id === effectiveTeamId && repos?.some((repo) => repo.id === seeded)) setRepoId(seeded)
  }, [seedTeam, repos, effectiveTeamId])
  const repoOptions = useMemo(() => chatRepoOptions(repos ?? []), [repos])

  const { prompts } = usePrompts(effectiveTeamId)
  const selectedPrompt =
    subject?.kind !== `prompt`
      ? null
      : (prompts.find((prompt) => prompt.id === subject.id) ?? null)
  const pickRecipient = useCallback((id: string) => {
    setPicked(id)
    // EXP-1450 (`agentRow.pickCases`): a pick NEVER drops the issue chips (a
    // picked agent gets them forwarded); only a prompt goes, it starts a
    // new root and is never a message to an agent.
    setSubject((current) => subjectAfterPick(current, id))
  }, [])
  // S-3 (composer-home.json `agentRow.subjectCases`): an issue or prompt
  // subject is a launch: the row follows to Temporary session (a later tap
  // on an agent still wins: it changes no subject).
  // #EXP-2027: on Home that move keeps the team the subject came from (a
  // team agent's prompts and issues are its team's).
  const homeRef = useRef(homeTeams !== null)
  homeRef.current = homeTeams !== null
  const fixedRecipient = recipientPick !== undefined
  useEffect(() => {
    if (fixedRecipient) return
    if (homeRef.current && (subject?.kind === `issues` || subject?.kind === `prompt`)) {
      setPicked((current) => {
        const next = pickForSubject(subject?.kind, current)
        if (next !== current) setPlainPicked([effectiveTeamRef.current])
        return next
      })
      return
    }
    setPicked((current) => pickForSubject(subject?.kind, current))
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [subject])
  // #EXP-2027: a team change drops what belongs to the team left behind (a
  // prompt; issues of another team; an issue not synced yet stays).
  const subjectTeam = useRef(effectiveTeamId)
  useEffect(() => {
    if (subjectTeam.current === effectiveTeamId) return
    subjectTeam.current = effectiveTeamId
    setSubject((current) => {
      if (current?.kind === `prompt`) return null
      if (current?.kind !== `issues`) return current
      const ids = current.ids.filter((id) => {
        const row = issueCollection.get(id) as Issue | undefined
        return !row || row.teamId === effectiveTeamId
      })
      return ids.length === current.ids.length ? current : ids.length > 0 ? { kind: `issues`, ids } : null
    })
  }, [effectiveTeamId])

  // #EXP-2171: a board's repository is only its DEFAULT: every issue of the
  // team is on offer (the server resolves its repository, coding-readiness
  // .json `chatRepo`). Sorted ids keep the dep string stable.
  const boards = useTeamBoards(effectiveTeamId)
  const teamBoardIds = useMemo(() => {
    const ids = boards.map((board) => board.id)
    ids.sort()
    return ids
  }, [boards])
  const { data: issueRows } = useLiveQuery(
    (query) =>
      teamBoardIds.length > 0
        ? query
            .from({ issues: issueCollection })
            .where(({ issues }) => inArray(issues.boardId, teamBoardIds))
        : undefined
  )
  const allById = useMemo(
    () => new Map(((issueRows ?? []) as Issue[]).map((issue) => [issue.id, issue])),
    [issueRows]
  )
  const eligibleIssues = useMemo(
    () =>
      ((issueRows ?? []) as Issue[])
        .filter((issue) => CODEABLE_STATUSES.has(issue.status))
        .sort(byCreatedAtDesc),
    [issueRows]
  )
  const checkedIds = subject?.kind === `issues` ? subject.ids : []
  const checkedIssues = useMemo(
    () =>
      checkedIds
        .map((id) => allById.get(id))
        .filter((issue): issue is Issue => Boolean(issue)),
    [checkedIds, allById]
  )

  // A batch is ONE repository on ONE base branch. #EXP-2171: issues whose
  // boards default to DIFFERENT repositories ask for one (the + menu's
  // repository pick rides the send); two different branch overrides still
  // block (a board with none rides the repo's default, only the server
  // knows it).
  const boardById = useMemo(
    () => new Map(boards.map((board) => [board.id, board as Board])),
    [boards]
  )
  const { spansRepos, spansBranches } = useMemo(() => {
    const repoIds = new Set<string>()
    const branches = new Set<string>()
    for (const issue of checkedIssues) {
      const board = boardById.get(issue.boardId)
      if (board?.repositoryId) repoIds.add(board.repositoryId)
      if (board?.defaultBranch) branches.add(board.defaultBranch)
    }
    return { spansRepos: repoIds.size > 1, spansBranches: branches.size > 1 }
  }, [checkedIssues, boardById])

  // ── Options cluster ───────────────────────────────────────────────────────

  // EXP-403: the registry lists offline machines too; only online ones with
  // a runnable agent are startable.
  // #EXP-2473: a suspended cloud device counts (a send wakes it).
  const wakeable = useWakeableDevices(devices)
  const candidateDevices = useMemo(
    () => (wakeable ?? []).filter(deviceIsOnline).filter(deviceHasRunnableAgent),
    [wakeable]
  )
  const mcp = useMcpServers(effectiveTeamId)
  const { skills, isReady: skillsReady } = useSkills(effectiveTeamId)
  const team = useTeamById(effectiveTeamId)
  const teamSlug = team?.slug ?? null
  const mcpConnectHref = useCallback(
    (serverId: string) =>
      teamSlug
        ? `/t/${encodeURIComponent(teamSlug)}/settings/mcp?connect=${encodeURIComponent(serverId)}`
        : null,
    [teamSlug]
  )
  const launchOptions = useLaunchOptions({
    open: true,
    devices: candidateDevices,
    initialDeviceId: seed?.deviceId,
    onlyDeviceId: devicePick,
    teamId: effectiveTeamId,
    mcpServers: mcp.servers,
    skills: skillsReady ? skills : null,
  })
  const launch: LaunchOptions = {
    ...launchOptions,
    setDeviceId: (deviceId) => {
      setPickedDevice(deviceId)
      launchOptions.setDeviceId(deviceId)
    },
  }
  const pickRepo = useCallback((id: string) => {
    setRepoId(id)
    setPickedRepo(id || null)
  }, [])
  const { device } = launch
  // #FEED-316 (composer-menu.json `conditions.computerUsePick`): a message to
  // an agent carries THE toggle's pick, offered off the agent's own device,
  // seeded from the viewer's conversation with it (none yet = off); only a
  // pick that differs from the seed rides.
  const recipientDevice = recipient?.deviceId
    ? (devices ?? []).find((candidate) => candidate.deviceId === recipient.deviceId)
    : undefined
  const agentComputerUseAvailable = computerUseOffered(recipientDevice)
  const agentChat = useMyAgentConversation(recipient?.id ?? null, me)
  const agentComputerUseSeed = agentChat?.computerUse ?? false
  const [agentComputerUsePick, setAgentComputerUse] = useState<boolean | null>(null)
  useEffect(() => setAgentComputerUse(null), [recipient?.id])
  useEffect(
    () => setAgentComputerUse((current) => (current === agentComputerUseSeed ? null : current)),
    [agentComputerUseSeed]
  )
  const agentComputerUse = agentComputerUsePick ?? agentComputerUseSeed
  // EXP-836: a play button can name a machine the composer cannot start on.
  const deviceRequestNote = useMemo(() => {
    const requested = launch.unavailableRequestId
    if (!requested) return null
    if (devices === null) return null
    const row = devices.find((candidate) => candidate.deviceId === requested)
    if (!row) return `That machine is no longer in your registry.`
    const label = row.deviceLabel || row.deviceId
    if (!deviceIsOnline(row)) return `${label} is offline.`
    if (!deviceHasRunnableAgent(row)) return `No agent is signed in on ${label}.`
    return null
  }, [launch.unavailableRequestId, devices])

  // ── Seed ──────────────────────────────────────────────────────────────────

  const appliedSeed = useRef<LaunchSeed | null>(null)
  useEffect(() => {
    if (!seed || appliedSeed.current === seed) return
    appliedSeed.current = seed
    // S-3 (`agentRow.seedCases`): a seeded launch starts on Temporary
    // session, so the send is a launch with the subject, never a message to
    // the Assistant. EXP-1635: a share names its pick.
    const seedPicked = seed.pick ?? seedPick(seed)
    if (seedPicked) setPicked(seedPicked)
    if (seed.issueIds.length > 0) {
      setSubject({ kind: `issues`, ids: [...new Set(seed.issueIds)] })
      // #EXP-2027: on Home the issues' team is the plain chat's.
      const issueTeam = homeTeams
        ? (issueCollection.get(seed.issueIds[0]) as Issue | undefined)?.teamId
        : undefined
      if (issueTeam) {
        setPlainPicked([issueTeam])
        subjectTeam.current = issueTeam
      }
    }
    // EXP-836: an explicit machine is a REQUEST that outranks the default.
    if (seed.deviceId) launch.requestDevice(seed.deviceId)
    // The text lands only in an EMPTY draft: a seed never stomps typing.
    const seededText = seed.text && !text.trim() ? seed.text : text
    // Only a seed that brings text edits the field (an edit of the untouched
    // field would write the draft before its synced row arrived).
    if (seededText !== text) setText(seededText)
    // EXP-1635: a share's files are ordinary pending attachments (their
    // markers behind the text, the composer's own caps and toasts).
    if (seed.files?.length) stageFiles(seed.files, seededText, seededText.length)
    onSeedConsumed()
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [seed])

  // ── Subject actions ───────────────────────────────────────────────────────

  const toggleIssue = useCallback((issueId: string) => {
    setSubject((current) => {
      // Picking an issue while a prompt is the subject SWAPS.
      if (current?.kind !== `issues`) return { kind: `issues`, ids: [issueId] }
      const ids = current.ids.includes(issueId)
        ? current.ids.filter((id) => id !== issueId)
        : [...current.ids, issueId]
      return ids.length === 0 ? null : { kind: `issues`, ids }
    })
  }, [])

  // NEW-2: the `/` menu's pick. The prompt replaces whatever subject is up
  // (issues included: picking the other kind swaps).
  const pickPrompt = useCallback((promptId: string) => {
    // S-3: a prompt starts a new root: the agent row moves to Temporary
    // session (a message to an agent takes no prompt; the subject effect).
    setSubject({ kind: `prompt`, id: promptId })
  }, [])

  const clearPrompt = useCallback(() => {
    setSubject((current) => (current?.kind === `prompt` ? null : current))
  }, [])

  // ── Images and files ──────────────────────────────────────────────────────

  const stageFiles = (files: File[], draft: string, caret: number) => {
    const staged = stagePendingImages(imagesRef.current, files, draft, caret)
    if (staged.added > 0) {
      updateImages(() => staged.images)
      setText(staged.text)
    }
    toastRefusedPicks(files, staged.taken)
    return staged.caret
  }

  const addFiles = useCallback(
    (files: File[], caret: number) => stageFiles(files, text, caret),
    [text]
  )

  const removeImage = useCallback(
    (url: string, caret: number = text.length) => {
      const dropped = dropPendingImage(imagesRef.current, url, text, caret)
      if (dropped.images !== imagesRef.current) URL.revokeObjectURL(url)
      updateImages(() => dropped.images)
      setText(dropped.text)
      return dropped.caret
    },
    [text]
  )

  const keepImagesRef = useRef(keepImages)
  keepImagesRef.current = keepImages
  useEffect(
    () => () => {
      // #EXP-2696: the New composer keeps its files for a reopen.
      if (keepImagesRef.current) {
        keepImagesRef.current(imagesRef.current)
        return
      }
      for (const image of imagesRef.current) URL.revokeObjectURL(image.url)
    },
    []
  )

  // #EXP-2696: eager uploads. Each picked file uploads once, into the team
  // its send would land in; a send waits for the ones in flight and
  // uploads again whatever landed in another team (`uploadFitsTeam`).
  const eagerRef = useRef(new Map<string, Promise<void>>())
  const onUploadedRef = useRef(onUploaded)
  onUploadedRef.current = onUploaded
  // #EXP-3045: a send is uploading: it says what failed.
  const uploadingRef = useRef(0)
  const mountedRef = useRef(true)
  const uploadToast = useRef<string | number | null>(null)
  useEffect(() => {
    mountedRef.current = true
    return () => {
      mountedRef.current = false
      // Its Retry has no composer any more.
      dismissUploadToast(uploadToast)
    }
  }, [])
  const uploadImage = async (teamId: string, image: PendingAttachment) => {
    const uploaded = await uploadTeamSessionImageFile(teamId, image.file)
    updateImages((current) => markPendingImageUploaded(current, image.url, uploaded.id, uploaded.filename, teamId))
    onUploadedRef.current?.(uploaded.id, teamId)
  }
  const eagerFailed = useRef(new Set<string>())
  const uploadEager = () => {
    const teamId = uploadTeamRef.current
    if (!eagerUploads || !teamId) return
    const batch = imagesRef.current.filter((image) => !image.uploadedId && !eagerRef.current.has(image.url) && !eagerFailed.current.has(image.url))
    if (batch.length === 0) return
    const failures: (UploadFailure & { url: string })[] = []
    const tasks = batch.map((image) => {
      const task = uploadImage(teamId, image)
        .catch((error: unknown) => {
          // Once: from here on it is Retry's or the send's.
          eagerFailed.current.add(image.url)
          failures.push({ file: image.file, url: image.url, error })
        })
        .finally(() => void eagerRef.current.delete(image.url))
      eagerRef.current.set(image.url, task)
      return task
    })
    void Promise.all(tasks).then(() => {
      // The file stays in the strip; the send uploads it again too.
      const kept = failures.filter(({ url }) => imagesRef.current.some((image) => image.url === url))
      if (uploadingRef.current > 0) return
      uploadFailedToast(kept, {
        slot: uploadToast,
        retry: mountedRef.current
          ? () => {
              eagerFailed.current.clear()
              uploadEagerRef.current()
            }
          : undefined,
      })
    })
  }
  const uploadEagerRef = useRef(uploadEager)
  uploadEagerRef.current = uploadEager
  useEffect(() => uploadEagerRef.current(), [eagerUploads, images, uploadTeam])

  /** #EXP-3045: the strip as of now, every file landed in `teamId`. What
   *  landed there before is not sent twice, every file is tried, and one
   *  that fails stays in the strip: null, and the toast names it. */
  const uploadImages = async (teamId: string, retry: () => void): Promise<PendingAttachment[] | null> => {
    const urls = imagesRef.current.map((image) => image.url)
    const now = (url: string) => imagesRef.current.find((image) => image.url === url)
    uploadingRef.current += 1
    try {
      const failed = await uploadEach(urls, async (url) => {
        await eagerRef.current.get(url)
        const image = now(url)
        if (image && !uploadFitsTeam(image, teamId)) await uploadImage(teamId, image)
      })
      const failures = failed.flatMap(({ item, error }) => {
        const image = now(item)
        return image ? [{ file: image.file, error }] : []
      })
      if (failures.length > 0) {
        uploadFailedToast(failures, { slot: uploadToast, retry: mountedRef.current ? retry : undefined })
        return null
      }
      dismissUploadToast(uploadToast)
      return urls.flatMap((url) => now(url) ?? [])
    } finally {
      uploadingRef.current -= 1
    }
  }

  // ── Gate ──────────────────────────────────────────────────────────────────

  const count = checkedIds.length
  const overCap = count > MAX_ISSUES_PER_RUN
  const hasText = text.trim().length > 0
  const busy = sending
  const subjectBlocked =
    subject === null
      ? // A subjectless session needs SOMETHING to say: text or a file.
        !hasText && images.length === 0
      : subject.kind === `issues`
        ? // #EXP-2746: a phone's local agent runs on no repository (no pick to ask for).
          overCap || (!isLocalAgent(launch.agent) && (spansBranches || (spansRepos && !repoId)))
        : !selectedPrompt
  // S-3: a message to the picked agent runs on the agent's device: the
  // composer's machine and its readiness never gate it.
  const toAgent = recipient !== null
  const blocked =
    busy ||
    recipientGone ||
    // #EXP-2249: no default and no pick: there is no team to start in.
    (!toAgent && homeTeams !== null && plainTeamIds.length === 0) ||
    (!toAgent && !device) ||
    // EXP-773: the picked agent is not ready on the picked machine.
    (!toAgent && launch.agentNotReady) ||
    subjectBlocked

  // ── Submit ────────────────────────────────────────────────────────────────

  const submitRef = useRef<() => Promise<void>>(async () => {})

  const submit = async () => {
    if (blocked || (!device && !toAgent)) return
    // EXP-1537 (composer-send.json): the field stays editable while the
    // start is in flight; a success clears only what went out.
    const sentText = text
    setSending(true)
    const retry = () => void submitRef.current()
    try {
      // The files first: a failure keeps the composer intact and a retry
      // uploads the rest.
      // #EXP-1714: into the Assistant's own (personal) team, where its chat claims them.
      const current = await uploadImages(recipient?.teamId ?? effectiveTeamId, retry)
      if (!current) return
      const attachmentIds = current
        .map((image) => image.uploadedId)
        .filter((id): id is string => Boolean(id))
      const options = launch.buildOptions()
      // #EXP-2027: Home sends into the effective team; a plain chat's other
      // picked teams ride as `scopeTeamIds` (sessions.send, #3194).
      const input = buildSendInput({
        teamId: effectiveTeamId,
        deviceId: device?.deviceId ?? ``,
        options,
        text: sentText,
        attachmentIds,
        subject,
        repoId,
        issuesRepoId: spansRepos ? repoId : undefined,
        agentId: recipient?.id ?? null,
        agentComputerUse: computerUseSendKey(`agent`, agentComputerUseAvailable, agentComputerUse, agentComputerUseSeed),
        agentModel,
        designSystemPick: recipient === null ? designPick.pick.send : null,
        issueIdentifiers: checkedIssues.map((issue) => issue.identifier),
        ...(homeTeams && recipient === null
          ? { scopeTeamIds: plainTeamIds.filter((id) => id !== effectiveTeamId) }
          : {}),
      })
      let result: { sessionId: string; txid: number }
      try {
        result = await sendSessionMessage(input, SKIP_ERROR_TOAST)
      } catch (error) {
        if (toAgent) failedAction(`send`, `the message`, error, { retry })
        else startFailureToast(error, device!, options.agent, retry)
        return
      }
      await awaitSynced(result.txid, START_SYNC_WAIT_MS)
      const agentId = recipient?.id ?? null
      // scope-picker.json LAST USED: a started chat, never a message to an agent.
      if (agentId === null) writeScopeUse(me, `chat`, { teamId: effectiveTeamId, boardId: null })
      clearSent(sentText, current)
      onStartedRef.current?.(result.sessionId)
      if (teamSlug) {
        // S-3: a message opens the agent's chat, a start its chat.
        void navigate(
          agentId
            ? { to: `/t/$teamSlug/agents/$agentId`, params: { teamSlug, agentId } }
            : {
                to: `/t/$teamSlug/sessions/$sessionId`,
                params: { teamSlug, sessionId: result.sessionId },
              }
        )
      }
    } finally {
      setSending(false)
    }
  }

  const clearSent = (sentText: string, sentImages: readonly PendingAttachment[]) => {
    const gone = new Set(sentImages.map((image) => image.url))
    for (const url of gone) URL.revokeObjectURL(url)
    updateImages((images) => images.filter((image) => !gone.has(image.url)))
    setText((current) => composerTextAfterSend(sentText, current), { now: true })
    setSubject(null)
  }

  const onStartedRef = useRef(onStarted)
  onStartedRef.current = onStarted

  submitRef.current = submit

  return {
    teamId: effectiveTeamId,
    subject,
    selectedPrompt,
    prompts,
    eligibleIssues,
    checkedIssues,
    toggleIssue,
    pickPrompt,
    clearPrompt,
    agentRow,
    teamOf,
    recipient,
    pickRecipient,
    teams,
    text,
    setText,
    images,
    addFiles,
    removeImage,
    repos,
    repoId,
    setRepoId: pickRepo,
    repoOptions,
    launch,
    agentComputerUse: recipient
      ? { on: agentComputerUse, available: agentComputerUseAvailable, onChange: setAgentComputerUse }
      : null,
    design: recipient === null ? designPick : null,
    candidateDevices,
    recipientDevice: recipientDevice ?? null,
    deviceRequestNote,
    mcpServers: mcp.servers,
    mcpConnectHref,
    skills,
    submitLabel: submitLabelFor(subject, toAgent),
    blocked,
    overCap,
    spansRepos,
    spansBranches,
    costHint: !overCap && !spansRepos && count > BATCH_COST_HINT_THRESHOLD,
    busy,
    submit,
    draft,
    clearImages: (sent) => {
      const gone = new Set((sent ?? imagesRef.current).map((image) => image.url))
      for (const url of gone) URL.revokeObjectURL(url)
      updateImages((current) => current.filter((image) => !gone.has(image.url)))
    },
    uploadImages,
    dismissUploadToast: () => dismissUploadToast(uploadToast),
    restoreImages: (restored) => {
      updateImages((current) => {
        const have = new Set(current.map((image) => image.uploadedId).filter(Boolean))
        const fresh = restored.filter((image) => !have.has(image.uploadedId))
        for (const image of restored) if (!fresh.includes(image)) URL.revokeObjectURL(image.url)
        return fresh.length > 0 ? [...current, ...fresh] : current
      })
    },
  }
}

/** The synced `agents` row as the agent row reads it. */
interface ComposerAgentSource {
  id: string
  name: string
  icon?: string | null
  color?: string | null
  sortOrder?: number | null
  role?: string | null
  ownerId: string
  teamId?: string
  deviceId?: string | null
  account?: string | null
  cli?: string | null
  model?: string | null
  /** #EXP-2715: the synced runner defaults (the flat columns left the shape). */
  defaults?: Partial<AgentDefaults> | null
}

function toComposerAgent(row: ComposerAgentSource): ComposerAgent {
  const deviceId = row.defaults?.deviceId ?? row.deviceId
  const account = row.defaults?.account ?? row.account
  const cli = row.defaults?.cli ?? row.cli
  const model = row.defaults?.model ?? row.model
  return {
    id: row.id,
    name: row.name,
    icon: row.icon ?? null,
    color: row.color ?? null,
    sortOrder: row.sortOrder ?? 0,
    role: row.role ?? null,
    ownerId: row.ownerId,
    ...(row.teamId ? { teamId: row.teamId } : {}),
    ...(deviceId ? { deviceId } : {}),
    ...(account ? { account } : {}),
    ...(cli ? { cli } : {}),
    ...(model ? { model } : {}),
  }
}
