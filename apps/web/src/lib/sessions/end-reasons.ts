import { and, inArray, isNull } from "drizzle-orm"
import type { SpaceEndCause } from "@exp/domain-contract/member-space"
import { sessions } from "@/db/schema"
import type { ReportEndReason } from "@/lib/sessions/bus"
import { postMovedMessage } from "@/lib/sessions/messages"
import type { Tx } from "@/lib/sessions/tx"

// #EXP-2335: every server end names its path twice. The KILL REASON rides
// the relay's kill frame (`reason`, logged by the device: `steer control:
// kill for <id> (…, reason: …)`); the relay drops one longer than
// KILL_REASON_MAX, so `relayKills` clips. `deleted` (held-gone.json) is the
// only reason a device ACTS on (it drops what it holds): it stays
// `relayKillDeletedBestEffort`'s, never one of these. The END LINE is the
// pre-consumed server line an ended row without its own summary carries
// (#3896's End lines: eagent copy `endLine`; these are the server-only ends).

/** The relay's cap on a kill frame's reason (steer-relay `KILL_REASON_MAX_CHARS`). */
export const KILL_REASON_MAX = 32

export const KILL_REASONS = {
  /** A child moved to another device: it ends here, its continuation runs there (send.ts relocate). */
  moved: `moved`,
  /** A voice call's session past its resume window (call.ts). */
  callEnded: `call-ended`,
  /** Stop on a session that never started (lifecycle `stopSession`). */
  stoppedUnstarted: `stopped-unstarted`,
  /** Account deletion: a run the deleted account started on a teammate's machine. */
  starterDeleted: `starter-account-deleted`,
  /** Account deletion: a teammate's run on a machine of the deleted account. */
  hostDeleted: `host-account-deleted`,
  /** #EXP-1990: a team agent's private conversation, ended by the group-chat move. */
  groupChatMove: `group-chat-move`,
  /** #EXP-2161: the Assistant's conversation, detached as its member picked a space. */
  assistantDetached: `assistant-detached`,
  /** The host's owner ended every sign-in: the server ends no row for it
   *  (the computer may still report a cut child's end after a new sign-in). */
  hostSignedOut: `host-signed-out`,
  /** #FEED-365: a team agent's conversation, ended as its repository changed. */
  agentRepository: `agent-repository`,
  /** The person who started it left the team, or was removed from it. */
  memberLeft: `member-left`,
} as const

/** `sessions.report` ended the row (its process is gone): why its device said, else `gone`. */
export const deviceReportedKillReason = (endReason?: ReportEndReason | null): string =>
  `device-reported-${endReason ?? `gone`}`

/** FEED-154: the consent behind a hosted run went away (`HostedEndReason.cause`). */
const HOSTED_KILL_REASONS = {
  unshared: `share-withdrawn`,
  removed: `device-removed`,
  dropped: `share-dropped`,
  admin: `device-key-reset`,
  left: `left-team`,
} as const
export const hostedKillReason = (cause: keyof typeof HOSTED_KILL_REASONS): string => HOSTED_KILL_REASONS[cause]

/** #EXP-2161: a member space ended (member-space.json `endCauses`); the
 *  watchdog's pass says so. */
export const spaceKillReason = (cause: SpaceEndCause, via?: `watchdog`): string =>
  `${via ? `${via}-` : ``}space-${cause}`

/** Why something of theirs stopped: `<name> left the team`. */
export const memberGone = (name: string, left: boolean): string => (left ? `${name} left the team` : `${name} is no longer in the team`)

/** The server lines of the ends that raw-flip rows (no `endRowsInTx`). */
export const END_LINES = {
  starterDeleted: `Ended: the account that started this session was deleted.`,
  hostDeleted: `Ended: the account of the machine this session ran on was deleted.`,
  groupChatMove: `Ended: this agent now talks in its team's group chat. This conversation stays readable.`,
  spaceEnded: (device: string) => `Ended: your Assistant no longer runs on ${device}.`,
  assistantDetached: (device: string) => `Ended: your Assistant now runs on ${device}, where a new conversation starts.`,
  agentRepository: `Ended: this agent's repository changed. Its next conversation starts there; this one stays readable.`,
  /** `left` = they left themselves; else removed, or gone since earlier. */
  memberLeft: (name: string, left: boolean) => `Ended because ${memberGone(name, left)}. Work saved on its branch is still there.`,
} as const

/** Posts `line` (pre-consumed, server-authored) into each of these ended
 *  rows but a subagent's (it has no chat of its own to read it in). */
export async function postEndLinesInTx(tx: Tx, ids: readonly string[], line: string): Promise<void> {
  if (ids.length === 0) return
  const rows = await tx
    .select({ id: sessions.id })
    .from(sessions)
    .where(and(inArray(sessions.id, [...ids]), isNull(sessions.subagentKey)))
  for (const row of rows) await postMovedMessage(tx, row.id, line)
}
