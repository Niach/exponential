import { TRPCError } from "@trpc/server"
import { isGroupChat } from "@/lib/agents/group-chat"
import { and, asc, eq, inArray, isNull, sql } from "drizzle-orm"
import { briefAwaitsMessage, composeBrief, type BriefInput } from "@exp/domain-contract/session-brief"
import { db } from "@/db/connection"
import { agents, attachments, issues, messages, sessionIssues, sessions, teams, userVoiceSettings, type Session } from "@/db/schema"
import { ASSISTANT } from "@exp/domain-contract/agent-settings"
import { voiceAgentIsPrivate } from "@/lib/sessions/meeting-access"
import { deriveSessionTitle } from "@/lib/sessions/title"
import type { Db } from "@/lib/sessions/tx"
import { composeForwardedIssues } from "@/lib/sessions/forwarded-issues"
import { inSession, pendingInput } from "@/lib/sessions/messages"
import { isSealedBody } from "@/lib/sessions/sealed"
import { attachmentLine } from "@/lib/sessions/attachment-lines"
import { callBrief } from "@/lib/sessions/call-chat"
import { starterCiFor } from "@/lib/ci/starter"
import { designSystemEditorBlock, sessionDesignSystemBlock } from "@/lib/design-systems"
import { treeRootKind } from "@/lib/sessions/tree-teams"

export { deriveSessionTitle }

// EXP-1291/NEW-1/NEW-2: the server-composed FIRST prompt of a new session
// (`sessions.brief`, fixture-locked by packages/domain-contract
// session-brief.json) plus the system-append layers the device stacks under
// its runbook: the team prompt and, in an agent's conversation tree, the
// agent's server-only instructions (`agents.instructions`, resolved through
// the root's `agent_id`). A session's Issues = ITS OWN rows (root or child
// alike); a root works them itself. A prompt run carries its body inside
// the first message (no Action section any more).

/** The session's first input: a person's message, or (#EXP-1452) the
 *  message of the agent session that started it. */
async function firstPersonMessage(
  sessionId: string,
  rootId: string
): Promise<{ body: string | null; attachmentIds: string[]; issueBrief: string | null }> {
  const [row] = await db
    .select({
      id: messages.id,
      body: messages.body,
      attachmentIds: messages.attachmentIds,
      issueBrief: messages.issueBrief,
      forwardedIssueIds: messages.forwardedIssueIds,
    })
    .from(messages)
    .where(and(inSession(sessionId), isNull(messages.card), pendingInput()))
    .orderBy(asc(messages.createdAt))
    .limit(1)
  // The issues as they are now; a message older than the ids has its text.
  const [forwarded] = row ? await composeForwardedIssues(db, rootId, [row]) : []
  return {
    body: row?.body ?? null,
    attachmentIds: row?.attachmentIds ?? [],
    issueBrief: forwarded?.issueBrief ?? row?.issueBrief ?? null,
  }
}

/** FEED-180: the attachment lines of a sealed first message, in its order
 *  (a plaintext body already carries them, `claimAttachments`). An encrypted
 *  file is no line: only the message says what it is. */
async function sealedAttachmentLines(ids: string[]): Promise<string[]> {
  if (ids.length === 0) return []
  const rows = await db
    .select({ id: attachments.id, filename: attachments.filename, contentType: attachments.contentType })
    .from(attachments)
    .where(and(inArray(attachments.id, ids), eq(attachments.sealed, false)))
  const byId = new Map(rows.map((row) => [row.id, row]))
  return ids.flatMap((id) => {
    const row = byId.get(id)
    return row ? [attachmentLine(row)] : []
  })
}

async function sessionIssueRows(session: Pick<Session, `id`>) {
  return db
    .select({ identifier: issues.identifier, title: issues.title, description: issues.description })
    .from(sessionIssues)
    .innerJoin(issues, eq(issues.id, sessionIssues.issueId))
    .where(and(eq(sessionIssues.sessionId, session.id), isNull(issues.deletedAt)))
    .orderBy(asc(sessionIssues.sortOrder), asc(sessionIssues.createdAt))
}

export async function composeSessionBrief(sessionId: string): Promise<{
  brief: string
  teamPrompt: string | null
  agentInstructions: string | null
  parentBranch: string | null
  /** #EXP-1383: the root's agent (null = not an agent conversation tree,
   *  #FEED-385: a chat the Assistant started included): the device tells
   *  agent-tree sessions apart by it (their team's agent key). */
  rootAgentId: string | null
  /** This session IS its member's conversation with the agent picked in
   *  Settings → Voice. It runs with permissions bypassed like every other
   *  session (the voice tool policy is retired); the device reads it only
   *  as `screenMemory`'s precondition. */
  voicePolicy: boolean
  /** EXP-1458: the first person message when it is SEALED (its body
   *  envelope, untouched): `brief` was then composed with no text and the
   *  device opens this itself and composes the brief with it. Null =
   *  plaintext (or no message): `brief` is complete. */
  sealedText: string | null
  /** FEED-180: `sealedText`'s attachments as the lines a plaintext body
   *  gets appended (fixtures/session-brief.json); the device appends them
   *  to the opened text. Empty for a plaintext message. */
  sealedAttachments: string[]
  /** NEW-58 (screen-memory.json TOOL): `voicePolicy` AND the conversation is
   *  private to its member (the agent on their own device shared with no
   *  team, the conversation not `shared`): only then may the device attach
   *  `get_screenshots`. #EXP-2818: also for a CALL's own session of that
   *  conversation (`readsScreenMemory`). */
  screenMemory: boolean
  /** #EXP-2119, #EXP-2142 (session-brief.json AWAITS): nothing to say at the
   *  launch (a group chat, a chat a call's key source created): the device
   *  starts the engine without a first prompt. */
  awaitsMessage: boolean
  /** #EXP-1961: a CALL session (voice-call.json `callSession`): its brief
   *  has the Call section and its launch adds the voice section. */
  call: boolean
  /** #EXP-2631 (chat-express.json THE AGENT LEARNS THE FORMAT): nobody
   *  reads this session in person: a child, or a root another live session
   *  watches (the MCP instructions' rule), never a team agent's
   *  conversation. Its launch carries no Express layer. */
  unattended: boolean
  /** #EXP-2328 (design-systems.json `pickup`): the design system this
   *  session pinned at its first brief (null = none). Its `## Design
   *  system` section already rides `teamPrompt`, so every launcher (old
   *  ones too) stacks it under the runbook; this is the reference. */
  designSystem: { id: string; name: string; version: number; source: `repository` | `team` | `picked` } | null
}> {
  const [session] = await db.select().from(sessions).where(eq(sessions.id, sessionId)).limit(1)
  if (!session) throw new TRPCError({ code: `NOT_FOUND`, message: `Session not found` })
  const [root] =
    session.rootId === session.id
      ? [session]
      : await db.select().from(sessions).where(eq(sessions.id, session.rootId)).limit(1)
  if (!root) throw new TRPCError({ code: `NOT_FOUND`, message: `Session not found` })

  // EXP-1458: the server never reads a sealed first message.
  // #EXP-1990 (transcript-grouping.json MEMBER INPUTS): a team agent's
  // group chat has NO Request: its first message stays pending and reaches
  // the agent like every later one, worded with the member who wrote it.
  const groupChat = await isGroupChat(db, session)
  const first = groupChat
    ? { body: null, attachmentIds: [], issueBrief: null }
    : await firstPersonMessage(session.id, session.rootId)
  const sealedText = isSealedBody(first.body) ? first.body : null
  const sealedAttachments = sealedText ? await sealedAttachmentLines(first.attachmentIds) : []
  const input: BriefInput = { text: sealedText ? null : first.body }

  input.issues = await sessionIssueRows(session)
  // #EXP-1686: a conversation holds no rows; its message names the issues.
  if (session.agentId) input.issueBrief = first.issueBrief

  let parentBranch: string | null = null
  if (session.parentId) {
    const [parent] = await db
      .select()
      .from(sessions)
      .where(eq(sessions.id, session.parentId))
      .limit(1)
    if (parent) {
      parentBranch = parent.branch ?? null
      input.parent = {
        title: await deriveSessionTitle(parent),
        depth: session.depth,
        branch: parentBranch,
      }
    }
  }

  // #EXP-1961: a call session's Call section replaces Parent.
  if (session.voiceCall) input.call = await callBrief(session)
  // #EXP-2175 (session-brief.json `starterCiCases`): a chat on a hosted
  // repository with no pipeline proposes the starter one.
  else if (!session.parentId && !session.agentId) input.starterCi = await starterCiFor(session.repositoryId)

  const [team] = await db
    .select({ agentPrompt: teams.agentPrompt })
    .from(teams)
    .where(eq(teams.id, session.teamId))
    .limit(1)
  const [agent] = root.agentId
    ? await db
        .select({ instructions: agents.instructions, role: agents.role })
        .from(agents)
        .where(eq(agents.id, root.agentId))
        .limit(1)
    : []

  const voicePolicy = await isVoiceConversation(session)
  const design = await sessionDesignSystemBlock(session.id)
  // #EXP-2329: a design system's editor chat (its root names the system).
  const editing = await designSystemEditorBlock(session.parentId ? null : session.designSystemId)
  const teamPrompt = [team?.agentPrompt?.trim(), design.block, editing].filter(Boolean).join(`\n\n`) || null
  const unattended = session.parentId !== null || (session.agentId === null && (await isWatched(session.id)))
  return {
    brief: composeBrief(input),
    awaitsMessage: briefAwaitsMessage(input, {
      conversation: session.agentId !== null && session.parentId === null,
      sealedText,
    }),
    call: session.voiceCall !== null,
    unattended,
    sealedText,
    sealedAttachments,
    voicePolicy,
    screenMemory: await readsScreenMemory(session, root, voicePolicy),
    // #EXP-2328: the team's own prompt, then the pinned design system's
    // section (design-systems.json `promptBlock`).
    teamPrompt,
    designSystem: design.pinned
      ? { id: design.pinned.id, name: design.pinned.name, version: design.pinned.version, source: design.pinned.source }
      : null,
    // #EXP-1439: an Assistant's turns run on the built-in prompt ONLY
    // (agent-settings.json `assistant.prompt`); a team agent on its own text.
    agentInstructions:
      agent?.role === `assistant` ? ASSISTANT.prompt.text : agent?.instructions?.trim() || null,
    parentBranch,
    // #EXP-1383: a conversation's agent, or the agent that started the root.
    // #FEED-385: a chat the member's own Assistant started is a plain chat
    // (tree-teams.ts `treeRootKind`), not an agent tree: the device runs it
    // on a key bound to the session (#EXP-2028), never a team's agent key,
    // so it gets a chat's rights (transfers between the member's machines).
    rootAgentId: (await treeRootKind(root)) === `chat` ? null : (root.agentId ?? root.startedByAgentId ?? null),
  }
}

/** #EXP-2631: a live session watches this one: gates.ts
 *  `watchedByLiveSession`'s rule over the id itself (that fragment names
 *  `sessions.id` unqualified on a single-table select, ambiguous beside its
 *  own `sessions w`). */
async function isWatched(sessionId: string): Promise<boolean> {
  const result = await db.execute(sql`
    SELECT EXISTS (SELECT 1 FROM session_watches sw JOIN sessions w ON w.id = sw.session_id
      WHERE w.status <> 'ended' AND sw.kind = 'session' AND sw.subject_id = ${sessionId}) AS watched
  `)
  return (result.rows[0] as { watched?: boolean } | undefined)?.watched === true
}

/** NEW-58 (screen-memory.json TOOL): the session may be handed its device's
 *  screen memory: the member's private voice conversation (`voicePolicy`,
 *  not `shared`, the agent on their own device shared with no team), or,
 *  #EXP-2818, a CALL's own session directly under that conversation while
 *  the call runs (`voiceCall.endedAt` null), the same member's (voice-call.json `callSession`: one talks to the same
 *  agent, by voice). The device decides the rest: only a call whose
 *  microphone is that desk's own reads anything. Nothing else: no other
 *  child, no chat, no other agent's conversation. */
async function readsScreenMemory(session: Session, root: Session, voicePolicy: boolean): Promise<boolean> {
  const callOfIt =
    session.voiceCall !== null &&
    // A call that is running: the mark stays on the row after the hang-up.
    session.voiceCall.endedAt === null &&
    session.parentId === root.id &&
    session.userId === root.userId &&
    (await isVoiceConversation(root))
  if (!voicePolicy && !callOfIt) return false
  if (session.shared || root.shared || !root.agentId) return false
  return voiceAgentIsPrivate(db, root.userId, root.agentId)
}

/** A ROOT agent conversation whose agent is its member's voice agent
 *  (`user_voice_settings.agent_id`): screen memory's precondition, and only
 *  its member answers its cards. Children, chats and other agents'
 *  conversations never count. */
export async function isVoiceConversation(
  session: Pick<Session, `id` | `rootId` | `agentId` | `userId`>,
  database: Db = db
): Promise<boolean> {
  if (session.rootId !== session.id || !session.agentId) return false
  const [voice] = await database
    .select({ agentId: userVoiceSettings.agentId })
    .from(userVoiceSettings)
    .where(eq(userVoiceSettings.userId, session.userId))
    .limit(1)
  return voice?.agentId === session.agentId
}

/** #EXP-1383 (chats.json `agentHint`): the device fetched this session's
 *  brief now, so the agent instructions it launches on are the current ones.
 *  Clients compare it (on an agent chat's root) with
 *  `agents.instructions_updated_at`. `updated_at` stays: a launch is no edit
 *  (the chat list sorts by it, and old desktops/CLIs fetch the brief on every
 *  launch and resume), so the write runs under the transaction-local
 *  `exponential.preserve_timestamps` GUC the `update_updated_at` trigger
 *  honours (0001_triggers.sql, EXP-630). */
export async function stampAgentInstructionsAt(sessionId: string, at: Date = new Date()): Promise<void> {
  await db.transaction(async (tx) => {
    await tx.execute(sql`SELECT set_config('exponential.preserve_timestamps', 'on', true)`)
    await tx.update(sessions).set({ agentInstructionsAt: at }).where(eq(sessions.id, sessionId))
  })
}
