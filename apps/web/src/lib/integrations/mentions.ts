import { identifiersMatch } from "@/lib/identifier-aliases"
import { and, eq, inArray, ne, sql } from "drizzle-orm"
import { db } from "@/db/connection"
import { issues, boards, teamMembers } from "@/db/schema"
import { users } from "@/db/auth-schema"
import { boardVisible, issueVisible } from "@/lib/board-visibility"
import { extractIssueRefs } from "@/lib/issue-refs"
import { extractMentionEmails } from "@/lib/mention-refs"

export { extractIssueRefs, extractMentionEmails }

type Tx = Parameters<Parameters<typeof db.transaction>[0]>[0]

// Mentions are written as `@<email>` in the comment/markdown source — typeable
// by hand and inserted by the editor's @-autocomplete. This is the single
// interchange form across all clients (it round-trips trivially as plain GFM
// text). The token contract lives in the client-safe lib/mention-refs.ts so
// the TipTap pill renderer and autocomplete share the exact same regex.

// Resolve `@email` mentions in a piece of text to the user ids of team
// members (so a mention only fires for someone who can actually see the issue).
// Case-insensitive on the email.
export async function resolveMentions(
  tx: Tx,
  text: string,
  teamId: string
): Promise<string[]> {
  const emails = extractMentionEmails(text)
  if (emails.length === 0) return []

  const rows = await tx
    .select({ id: users.id })
    .from(users)
    .innerJoin(teamMembers, eq(teamMembers.userId, users.id))
    .where(
      and(
        eq(teamMembers.teamId, teamId),
        inArray(sql`lower(${users.email})`, emails)
      )
    )

  return [...new Set(rows.map((r) => r.id))]
}

// Resolve `#IDENTIFIER` issue references (see lib/issue-refs.ts for the token
// contract) to issues in the same team — mirroring resolveMentions, so a
// reference only counts when the target issue is actually visible there.
// EXP-736: this is what backs the auto-derived `related`/`reference` relation
// rows (lib/issue-relations.ts), so it takes the board-visibility predicate
// (a trashed or archived board's issue must not become a link) and skips the
// referencing issue itself — `#` its own identifier is not a self-relation.
// References still fire no notifications (deliberate).
export async function resolveIssueRefs(
  tx: Tx,
  text: string,
  teamId: string,
  opts?: { excludeIssueId?: string }
): Promise<Array<{ id: string; identifier: string }>> {
  const identifiers = extractIssueRefs(text)
  if (identifiers.length === 0) return []

  const rows = await tx
    .select({ id: issues.id, identifier: issues.identifier })
    .from(issues)
    .innerJoin(boards, eq(boards.id, issues.boardId))
    .where(
      and(
        eq(boards.teamId, teamId),
        boardVisible(),
        issueVisible(),
        // #EXP-2767: a board's previous prefix names its issue too.
        identifiersMatch(identifiers),
        ...(opts?.excludeIssueId ? [ne(issues.id, opts.excludeIssueId)] : [])
      )
    )

  return rows
}
