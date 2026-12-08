// eAgent orchestration (#EXP-1508): the state, events and effects the
// fixtures speak. One shape for both implementations: Exponential's server
// (Postgres rows) and `eagent-hub-core` (#EXP-1509, a pure reducer). Times
// are unix ms, ids follow eCore's id rule, refusals are eCore `Failure`s and
// every event is an eCore `Envelope`.

import type { Envelope, Failure } from "@exp/ecore"

export type Status = `queued` | `running` | `idle` | `ended`

/** EXP-1536: `start_failed` = the device could not start the run after the
 *  claim (device-written, never said as a wall; its next report clears it). */
export type BlockedKind = `rate_limit` | `device_offline` | `unclaimed` | `stuck` | `restarted` | `start_failed`

/** Why a live session is held. `device_offline` and `restarted` are
 *  INTERRUPTIONS: `resume` = it was mid-turn (its device continues it),
 *  `resumeSince` = since when the device could (the resume clock). */
export interface Blocked {
  kind: BlockedKind
  since: number
  window?: string | null
  /** The device's own stamp (RFC 3339), kept verbatim; unparseable or timezone-less = never expires (`stampMs`). */
  resetsAt?: string | null
  resume?: boolean
  resumeSince?: number | null
}

/** EXP-1961: a call session's call (ms). `summaryPending` = it ended and its next reply is the summary. */
export interface VoiceCall {
  startedAt: number
  endedAt: number | null
  durationMs: number
  summaryPending: boolean
}

export interface HubSession {
  id: string
  parentId: string | null
  rootId: string
  depth: number
  teamId: string
  userId: string
  shared: boolean
  /** A team agent's conversation (persistent: it never ends). */
  agentId: string | null
  /** The agent whose session started this root (#EXP-1730 phase B: becomes the agent root as `parentId`). */
  startedByAgentId: string | null
  /** #EXP-1402: the ended sibling this row continues (its lineage). */
  continuedFromId: string | null
  deviceId: string
  status: Status
  busy: boolean
  background: boolean
  needsInput: boolean
  blocked: Blocked | null
  /** #EXP-1731: the CLI's own id of the subagent (Claude's Task/Agent tool, Codex's spawned thread) this row mirrors;
   *  non-null = a SUBAGENT row the device writes (`device.subagent`): it shares its parent's device, worktree and
   *  branch, never opens a PR, takes no messages (a send goes to its parent) and counts against no cap. */
  subagentKey: string | null
  /** Sessions this one watches (the bus wakes it with their transitions). */
  wakeOn: string[]
  /** #NEW-49: the EVENTS this one watches (wakeups.json WATCH EVENTS): each fires once, then it is gone. */
  watches: Watch[]
  /** A ROOT's tree key epoch (EXP-1458): non-null = keyed, its tree takes sealed text only (#FEED-185). */
  sealEpoch: number | null
  /** #EXP-1720: a ROOT's OTHER teams its tree may work in besides its own (the Assistant's picked teams ∩ the
   *  member's, emcp access.json `assistantScope`); null = its own team only. */
  scopeTeamIds: string[] | null
  /** EXP-1961: a CALL session's call (etalk voice-call.json `callSession`); null = not a call. */
  voiceCall?: VoiceCall | null
  createdAt: number
  startedAt: number | null
  endedAt: number | null
  lastTurnAt: number | null
  lastActivityAt: number | null
  updatedAt: number
}

/** #NEW-49: what an event watch waits for. `pr_checks` = the PR's CI settled; `pr_closed` = the PR merged or
 *  closed; `issue_status` = the issue moved (to `status` when set); `at` = a time; #EXP-2582 `lane` = the
 *  watcher's job was granted a device lane (subject `<watcherId>:<class>`, lanes.json). */
export type WatchKind = `pr_checks` | `pr_closed` | `issue_status` | `at` | `lane`

export interface Watch {
  id: string
  kind: WatchKind
  /** The PR or issue it watches (null for `at`). */
  subjectId: string | null
  /** `issue_status` only: the status it waits for (null = any move). */
  status: string | null
  /** `at` only: when it fires (unix ms). */
  at: number | null
  /** What the person reads ("CI #1130", "EXP-12", "14:30"): the host's, the core never derives it. */
  label: string
  /** #EXP-2384: `pr_checks` only, what it last fired for (`<headSha>:<state>`, else the host's text); absent = never. */
  fired?: string
}

export type QuestionCard = { kind: `question`; question: string; options?: string[]; multi?: boolean; custom?: boolean }
export type PlanCard = {
  kind: `plan`
  plan: string
  questions?: Array<{ id: string; prompt: string; options: Array<{ label: string }> }>
}
export type Card =
  | QuestionCard
  | PlanCard
  | { kind: `ask`; sessionId: string; messageId: string }
  | { kind: `report`; sessionId: string; summary: string; final: true }
  /** EXP-1961: a call's summary (bus.json): the call goes on idling, so not final. */
  | { kind: `report`; sessionId: string; summary: string; final: false; call: { startedAt: number; endedAt: number | null; durationMs: number } }
  | { kind: `event`; event: string; sessionId: string; pullRequestId?: string; watchId?: string }
  | {
      kind: `event`
      event: `trigger_fired`
      agentId: string
      triggerId: string | null
      eventId: string | null
      name: string | null
    }
  | { kind: `session` | `thread_started`; sessionId: string }

export interface HubMessage {
  id: string
  /** The session it is in (#EXP-1730: `messages.session_id`). */
  sessionId: string
  authorKind: `user` | `agent` | `system`
  /** The session that wrote it into another's conversation (the bus, a send). */
  authorSessionId: string | null
  body: string
  card: Card | null
  /** Sealed to its tree (EXP-1458): never read by the hub. */
  sealed: boolean
  /** Unconsumed input its reader's device still has to deliver. */
  pending: boolean
  /** A question/plan card's answer (or an `ask` mirror closed with it). */
  answered: boolean
  at: number
}

export interface HubDevice {
  id: string
  lastSeenAt: number
  /** The sessions its process runs (the heartbeat's claim); null = an older device that never says. */
  liveSessionIds: string[] | null
  /** #FEED-319: its name, as the offline line says it (null = copy.offlineDevice). */
  label: string | null
}

export interface Trigger {
  id: string
  kind: `schedule` | `event`
  name?: string
  enabled?: boolean
  /** #EXP-2585: a prompted schedule is its own work, never skipped as quiet. */
  prompt?: string
}

export interface HubAgent {
  id: string
  ownerId: string
  teamId: string
  /** `assistant` watches all its member's chats (its quiet-tick rule). */
  role: `agent` | `assistant`
  /** #EXP-1730: the agent's ONE root session, its persistent chat (where firings land; its runs are
   *  child sessions). Phase A: the owner's conversation with it. */
  rootSessionId: string
  triggers: Trigger[]
  /** triggerId → the due minute it last fired for. */
  firedAt: Record<string, number>
}

export interface HubState {
  /** The last message id handed out (`m<seq>`). */
  seq: number
  sessions: Record<string, HubSession>
  messages: HubMessage[]
  devices: Record<string, HubDevice>
  agents: Record<string, HubAgent>
  /** #EXP-1735: teamId → the team's LEAD Assistant (`teams.lead_assistant_id`), the one every member's Assistant
   *  reports to. A team without one is absent. */
  leads: Record<string, string>
}

/** Everything the hub does besides its own state: rows it posts, edits,
 *  briefs, nudges and kills. */
export type Effect =
  | {
      kind: `post`
      messageId: string
      to: string
      authorKind: HubMessage[`authorKind`]
      authorSessionId: string | null
      body: string
      card: Card | null
      sealed: boolean
      /** Pending input for `to` (its device delivers it: a wake-up). */
      waking: boolean
    }
  | { kind: `edit`; messageId: string; body: string; waking: boolean }
  /** The first input a claim delivers as the Request (null = none: "Wait for the next message."). */
  | { kind: `brief`; sessionId: string; messageId: string | null; sealed: boolean }
  | { kind: `nudge`; deviceId: string }
  | { kind: `kill`; sessionId: string }

export interface StepResult {
  sessionId?: string
  messageId?: string | null
  warning?: string
  endedIds?: string[]
  /** #EXP-2581: a session's own End with open pull requests PARKED it (their ids): it did not end. */
  parked?: string[]
}

export type Outcome =
  | { state: HubState; effects: Effect[]; result: StepResult; failure?: undefined }
  | { state: HubState; effects: []; result?: undefined; failure: Failure }

export type HubEvent = Envelope<Record<string, unknown>>
