import { describe, expect, it, vi } from "vitest"

vi.mock(`@/db/connection`, () => ({ db: {} }))

import { contract } from "@exp/domain-contract"
import {
  SESSION_TREE_MAX_DEPTH,
  SESSION_TREE_MAX_SESSIONS,
  SESSIONS_SEND_MAX_WAKE_ON,
  sessionsSendInputSchema,
} from "@exp/db-schema/domain"
import * as spec from "@exp/eagent/copy"
import reuse from "@exp/eagent/fixtures/reuse.json"
import watchdog from "@exp/eagent/fixtures/watchdog.json"
import { ASSISTANT_SILENT_EVENTS } from "@/lib/agents/assistant-chat"
import { TRIGGER_COPY } from "@/lib/agents/triggers"
import { agentReuseRefusal } from "./agent-reuse"
import { askHiddenText, askText, BUS_COPY, privateText, REPORT_FALLBACK, REPORT_REASONS } from "./bus"
import { BACKGROUND_STUCK_MINUTES, DANGLING_WINDOW, silentMinutes } from "./watchdog"
import { ENDED_NOTE, PLAIN_IN_SEALED_TREE_MESSAGE, START_NEEDS_WORK, WAKE_ON_NEEDS_TARGET } from "./send"
import { PARK_COPY } from "./park"
import { PARENT_BRANCH_UNPUBLISHED } from "./parent-branch"
import { SESSION_WATCH_MAX, WATCH_COPY } from "./watches"
import {
  SUBAGENT_FAILED_BARE,
  SUBAGENT_NO_CHILDREN,
  SUBAGENT_NO_KEY,
  subagentEndText,
  subagentFailedText,
  subagentRedirectText,
} from "./subagent"
import {
  PRIVATE_PR_LEAD,
  PRIVATE_REPLY_LEAD,
  PRIVATE_REPORT_LEAD,
} from "@exp/domain-contract/chats"

// #EXP-1508: the eAgent orchestration spec (packages/eagent/fixtures) is
// derived from this server. It fails when the server's thresholds, copy or
// pure rules drift from it; the scenarios themselves replay against the TS
// reference (packages/eagent) and eagent-hub-core (#EXP-1509).

const { rules } = spec

describe(`eagent spec: the server's thresholds`, () => {
  it(`caps`, () => {
    expect(rules.caps).toMatchObject({ treeMaxDepth: SESSION_TREE_MAX_DEPTH, treeMaxSessions: SESSION_TREE_MAX_SESSIONS })
    expect(rules.caps).toMatchObject({
      treeMaxDepth: contract.sessionsSend.treeMaxDepth,
      treeMaxSessions: contract.sessionsSend.treeMaxSessions,
    })
  })
  it(`reuse`, () => {
    expect(rules.reuse).toMatchObject({
      maxEndedHours: contract.sessionsSend.reuseMaxEndedHours,
      maxIdleHours: contract.sessionsSend.reuseMaxIdleHours,
      maxChildren: contract.sessionsSend.reuseMaxChildren,
    })
  })
  it(`watchdog`, () => {
    const { $comment: _, ...minutes } = contract.sessionWatchdog as typeof contract.sessionWatchdog & { $comment?: string }
    expect(rules.watchdog).toMatchObject({
      ...minutes,
      backgroundStuckMinutes: BACKGROUND_STUCK_MINUTES,
      onlineWindowSeconds: contract.device.onlineWindowSeconds,
    })
  })
  it(`triggers, reports, silent events`, () => {
    expect(rules.trigger.catchUpHours).toBe(contract.agentTrigger.catchUpHours)
    expect(rules.report.fallback).toBe(REPORT_FALLBACK)
    expect(rules.report.reasons).toEqual(REPORT_REASONS)
    expect([...rules.assistantSilentEvents].sort()).toEqual([...ASSISTANT_SILENT_EVENTS].sort())
  })
})

describe(`eagent spec: the server's copy`, () => {
  it(`bus lines`, () => {
    expect(rules.copy.claimed).toBe(BUS_COPY.session_claimed)
    expect(spec.unclaimedText()).toBe(BUS_COPY.session_unclaimed)
    expect(spec.undeliveredText()).toBe(BUS_COPY.session_undelivered)
    expect(spec.unresumedText()).toBe(BUS_COPY.session_unresumed)
    expect(spec.offlineText()).toBe(BUS_COPY.session_offline)
    expect(spec.offlineInputText(`mint`)).toBe(BUS_COPY.session_offline_input(`mint`))
    expect(spec.offlineInputText(null)).toBe(BUS_COPY.session_offline_input(null))
    expect(spec.stuckText(42)).toBe(BUS_COPY.session_stuck(42))
    expect(spec.danglingText()).toBe(BUS_COPY.session_dangling)
    expect(spec.danglingListenersText()).toBe(BUS_COPY.session_dangling_listeners)
    expect(DANGLING_WINDOW).toBe(spec.DANGLING_WINDOW)
    expect(spec.prOpenedText(7, `https://x.test/7`)).toBe(BUS_COPY.pr_opened(7, `https://x.test/7`))
    // #EXP-2694: a parked leftover, and an ended session's hidden-ref keep.
    for (const ref of [`exp/leftover-1a2b3c4d`, `refs/exp-wip/exp/EXP-2694`]) {
      expect(spec.leftoverText(ref)).toBe(BUS_COPY.session_leftover(ref))
    }
    for (const blocked of [
      { window: `weekly`, resetsAt: `2026-11-03T19:00:00.000Z` },
      { window: `session`, resetsAt: null },
      { window: null, resetsAt: `2026-11-03T19:00:00.000Z` },
      { window: null, resetsAt: null },
    ]) {
      expect(spec.blockedText(blocked)).toBe(
        BUS_COPY.session_blocked({ kind: `rate_limit`, agent: null, since: ``, ...blocked })
      )
    }
  })
  it(`send refusals`, () => {
    expect(rules.copy.startNeedsWork).toBe(START_NEEDS_WORK)
    expect(spec.fill(rules.copy.endedNote, { id: `c1` })).toBe(ENDED_NOTE(`c1`))
    // #EXP-2581 PARK.
    expect(spec.fill(rules.copy.parked, { session: `c1`, prs: `#4, #5` })).toBe(PARK_COPY.parked(`c1`, `#4, #5`))
    expect(spec.fill(rules.copy.parkedSelf, { prs: `#4` })).toBe(PARK_COPY.parkedSelf(`#4`))
    expect(spec.fill(rules.copy.parkWatchChecks, { number: 4 })).toBe(PARK_COPY.watchChecks(4))
    expect(spec.fill(rules.copy.parkWatchClosed, { number: 4 })).toBe(PARK_COPY.watchClosed(4))
    expect(rules.copy.wakeOnNeedsTarget).toBe(WAKE_ON_NEEDS_TARGET)
    expect(spec.fill(rules.copy.parentBranchUnpublished, { branch: `exp/x` })).toBe(PARENT_BRANCH_UNPUBLISHED(`exp/x`))
    // The schema refuses an empty start before send.ts sees it: the same words.
    const parsed = sessionsSendInputSchema.safeParse({ teamId: `00000000-0000-4000-8000-000000000000` })
    expect(parsed.success ? null : parsed.error.issues.map((issue) => issue.message)).toContain(START_NEEDS_WORK)
  })
  it(`watches (#NEW-49)`, () => {
    expect(rules.watch.maxPerSession).toBe(SESSION_WATCH_MAX)
    expect(SESSION_WATCH_MAX).toBe(SESSIONS_SEND_MAX_WAKE_ON)
    expect(rules.copy.watchInvalid).toBe(WATCH_COPY.invalid)
    expect(spec.fill(rules.copy.tooManyWatches, { max: 20 })).toBe(WATCH_COPY.tooMany(20))
    expect(spec.fill(rules.copy.watchAt, { label: `14:30 UTC` })).toBe(WATCH_COPY.at(`14:30 UTC`))
    expect(spec.watchAtText(`14:30 UTC`, true)).toBe(WATCH_COPY.atLate(`14:30 UTC`))
  })
  it(`plaintext into a sealed tree (#FEED-185)`, () => {
    expect(rules.copy.plainInSealedTree).toBe(PLAIN_IN_SEALED_TREE_MESSAGE)
  })
  it(`subagents (#EXP-1731)`, () => {
    expect(spec.fill(rules.copy.subagentRedirect, { id: `s1`, parentId: `r1` })).toBe(subagentRedirectText(`s1`, `r1`))
    expect(rules.copy.subagentNoChildren).toBe(SUBAGENT_NO_CHILDREN)
    expect(rules.copy.subagentNoKey).toBe(SUBAGENT_NO_KEY)
    expect(spec.fill(rules.copy.subagentFailed, { summary: `API Error: 529` })).toBe(subagentFailedText(`API Error: 529`))
    expect(rules.copy.subagentFailedBare).toBe(SUBAGENT_FAILED_BARE)
  })
  it(`private leads`, () => {
    expect(rules.copy.privateReplyLead).toBe(PRIVATE_REPLY_LEAD)
    expect(rules.copy.privateReportLead).toBe(PRIVATE_REPORT_LEAD)
    expect(rules.copy.privatePrLead).toBe(PRIVATE_PR_LEAD)
    expect(spec.privateText(`s1`, PRIVATE_REPLY_LEAD)).toBe(privateText({ id: `s1` }, PRIVATE_REPLY_LEAD))
  })
  it(`ask text`, () => {
    const cards = [
      { kind: `question` as const, question: `Which?`, options: [`A`, `B`], multi: true },
      { kind: `question` as const, question: `Ready?`, custom: false },
      { kind: `question` as const, question: `Name?` },
      {
        kind: `plan` as const,
        plan: `x`.repeat(2500),
        questions: [{ id: `db`, prompt: `Database?`, options: [{ label: `Postgres` }, { label: `SQLite` }] }],
      },
      { kind: `plan` as const, plan: `Short plan.` },
    ]
    for (const card of cards) {
      expect(spec.askText(`s1`, card)).toBe(askText({ id: `s1` }, card as never))
      expect(spec.askHiddenText(`s1`, card)).toBe(askHiddenText({ id: `s1` }, card as never))
    }
  })
  it(`trigger lines`, () => {
    expect(spec.scheduleText(`0 * * * *`, null, false)).toBe(TRIGGER_COPY.schedule(`0 * * * *`, null, false))
    expect(spec.scheduleText(`0 9 * * 1-5`, `Europe/Vienna`, true)).toBe(TRIGGER_COPY.schedule(`0 9 * * 1-5`, `Europe/Vienna`, true))
    for (const emittedBy of [`session`, `user`, `server`] as const) {
      const payload = { sessionId: `s1`, nested: { a: [1, 2] } }
      expect(spec.eventText(`session.ended`, emittedBy, payload)).toBe(
        TRIGGER_COPY.event({ name: `session.ended`, emittedBy, payload } as never)
      )
    }
  })
})

describe(`eagent spec: the server's pure rules replay the fixtures`, () => {
  for (const entry of reuse.refusalCases) {
    it(`reuse: ${entry.name}`, () => {
      const at = (ms: number | null) => (ms === null ? null : new Date(ms))
      const root = {
        status: entry.root.status as `idle`,
        needsInput: entry.root.needsInput,
        endedAt: at(entry.root.endedAt),
        lastTurnAt: at(entry.root.lastTurnAt),
        lastActivityAt: at(entry.root.lastActivityAt),
        updatedAt: new Date(entry.root.updatedAt),
      }
      expect(agentReuseRefusal(root, entry.children, new Date(entry.now), entry.awaitsCaller ?? false)).toBe(entry.expected)
    })
  }
  it(`a subagent's last line`, () => {
    expect(subagentEndText(`Found 3 call sites.`, false)).toBe(`Found 3 call sites.`)
    expect(subagentEndText(` API Error: 529 overloaded `, true)).toBe(`Failed: API Error: 529 overloaded`)
    expect(subagentEndText(null, true)).toBe(`Failed.`)
    expect(subagentEndText(`  `, false)).toBe(``)
    expect(subagentEndText(undefined, false)).toBe(``)
  })
  for (const entry of watchdog.silentCases) {
    it(`silent minutes ${entry.alive} → ${entry.expected}`, () => {
      expect(silentMinutes(entry.alive ?? NaN, new Date(entry.now))).toBe(entry.expected)
    })
  }
})
