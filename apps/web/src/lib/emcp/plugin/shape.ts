// #EXP-1153: what the plugin's tools answer (plugin/tools.ts). The recorded
// tools answer an agent's JSON: user, status and label ids, sort keys, the
// session and app bookkeeping. A person's chat needs names, so each answer is
// cut to what the tool is for and its ids are looked up as names, ONE query
// per kind per answer, over ids the recorded tool already returned (so
// within what the caller may see).
import { inArray } from "drizzle-orm"
import { db } from "@/db/connection"
import { users } from "@/db/auth-schema"
import { boards, issueStatuses, issues, labels } from "@/db/schema"
import type { PluginShape } from "./tools"

type Row = Record<string, unknown>
type Names = { users: Map<string, string>; statuses: Map<string, string>; labels: Map<string, string>; boards: Map<string, string>; issues: Map<string, string> }

const str = (value: unknown): string | null => (typeof value === `string` && value.length > 0 ? value : null)
const ids = (rows: Row[], ...keys: string[]) => [...new Set(rows.flatMap((row) => keys.map((key) => str(row[key])).filter((v): v is string => v !== null)))]

async function lookup<T extends { id: string; name: string }>(list: string[], load: (ids: string[]) => Promise<T[]>): Promise<Map<string, string>> {
  if (list.length === 0) return new Map()
  return new Map((await load(list)).map((row) => [row.id, row.name]))
}

/** The names behind the ids `rows` carry. */
export async function namesOf(rows: Row[]): Promise<Names> {
  const labelIds = [...new Set(rows.flatMap((row) => (Array.isArray(row.labelIds) ? (row.labelIds as string[]) : [])))]
  const [u, s, l, b, i] = await Promise.all([
    lookup(ids(rows, `assigneeId`, `creatorId`, `authorId`, `actorId`), (list) => db.select({ id: users.id, name: users.name }).from(users).where(inArray(users.id, list))),
    lookup(ids(rows, `statusId`), (list) => db.select({ id: issueStatuses.id, name: issueStatuses.name }).from(issueStatuses).where(inArray(issueStatuses.id, list))),
    lookup(labelIds, (list) => db.select({ id: labels.id, name: labels.name }).from(labels).where(inArray(labels.id, list))),
    lookup(ids(rows, `boardId`), (list) => db.select({ id: boards.id, name: boards.name }).from(boards).where(inArray(boards.id, list))),
    lookup(ids(rows, `issueId`), (list) => db.select({ id: issues.id, name: issues.identifier }).from(issues).where(inArray(issues.id, list))),
  ])
  return { users: u, statuses: s, labels: l, boards: b, issues: i }
}

const day = (value: unknown) => (typeof value === `string` ? value.slice(0, 10) : null)

function issueRow(row: Row, names: Names): Row {
  return {
    key: row.identifier,
    title: row.title,
    status: names.statuses.get(String(row.statusId)) ?? row.status,
    priority: row.priority,
    assignee: row.assigneeId ? (names.users.get(String(row.assigneeId)) ?? `a former member`) : null,
    board: names.boards.get(String(row.boardId)) ?? null,
    ...(row.dueDate ? { dueDate: row.dueDate } : {}),
    // Filed through a site's feedback widget: written by someone outside the team.
    ...(row.source === `widget` ? { fromFeedbackWidget: true } : {}),
    ...(row.description ? { description: row.description } : {}),
    updated: day(row.updatedAt),
  }
}

function commentRow(row: Row, names: Names): Row {
  return {
    id: row.id,
    // A widget reporter's reply has no author row: never their address, only
    // what they are. A reporter reading their own issue gets its view's label.
    author:
      typeof row.fromReporter === `boolean` && typeof row.author === `string`
        ? row.author
        : row.source === `reporter`
          ? `the reporter`
          : (names.users.get(String(row.authorId)) ?? (row.authorId ? `a former member` : `Exponential`)),
    body: row.body,
    ...(row.parentId ? { replyTo: row.parentId } : {}),
    created: row.createdAt,
    ...(row.editedAt ? { edited: true } : {}),
  }
}

/** The plugin's answer for one recorded tool's parsed JSON. */
export async function shapeResult(shape: PluginShape, data: unknown): Promise<unknown> {
  const rows: Row[] = Array.isArray(data) ? (data as Row[]) : data && typeof data === `object` ? [data as Row] : []
  switch (shape) {
    case `teams`:
      return { teams: rows.map((row) => ({ id: row.id, name: row.name, yourRole: row.role })) }
    case `boards`:
      return { boards: rows.map((row) => ({ id: row.id, teamId: row.teamId, name: row.name, keyPrefix: row.prefix })) }
    case `labels`:
      return { labels: rows.map((row) => ({ id: row.id, name: row.name })) }
    case `statuses`:
      return { statuses: rows.map((row) => ({ id: row.id, name: row.name, category: row.category })) }
    case `members`:
      return {
        members: rows.map((row) => ({ id: row.id, name: row.name, email: row.email, role: row.role, ...(row.placeholder ? { joined: false } : {}) })),
      }
    case `issueList`: {
      const names = await namesOf(rows)
      return { issues: rows.map((row) => issueRow(row, names)) }
    }
    case `comments`: {
      const names = await namesOf(rows)
      return { comments: rows.map((row) => commentRow(row, names)) }
    }
    case `comment`: {
      const row = (rows[0]?.comment as Row | undefined) ?? rows[0] ?? {}
      const names = await namesOf([row])
      return commentRow(row, names)
    }
    case `notifications`: {
      const names = await namesOf(rows)
      return {
        notifications: rows.map((row) => ({
          id: row.id,
          title: row.title,
          ...(row.body ? { body: row.body } : {}),
          ...(row.issueId ? { issue: names.issues.get(String(row.issueId)) ?? null } : {}),
          read: Boolean(row.readAt),
          created: row.createdAt,
        })),
      }
    }
    case `issue`:
    case `issueWrite`: {
      const row = rows[0] ?? {}
      // A duplicate's comment instead of a new issue (create's duplicateOf) never reaches here: the plugin never passes it.
      const comments = Array.isArray(row.recentComments) ? (row.recentComments as Row[]) : []
      const names = await namesOf([row, ...comments])
      const pulls = Array.isArray(row.pullRequests) ? (row.pullRequests as Row[]) : []
      const similar = Array.isArray(row.similar) ? (row.similar as Row[]) : []
      return {
        ...issueRow(row, names),
        ...(row.creatorId ? { createdBy: names.users.get(String(row.creatorId)) ?? null } : {}),
        created: day(row.createdAt),
        ...(Array.isArray(row.labelIds) ? { labels: (row.labelIds as string[]).map((id) => names.labels.get(id)).filter(Boolean) } : {}),
        ...(row.url ? { url: row.url } : {}),
        ...(pulls.length > 0 ? { pullRequests: pulls.map((pr) => ({ number: pr.number, url: pr.url, status: pr.status })) } : {}),
        ...(shape === `issue` ? { latestComments: comments.map((c) => commentRow(c, names)) } : {}),
        ...(similar.length > 0 ? { similarOpenIssues: similar.map((s) => ({ key: s.identifier, title: s.title })) } : {}),
      }
    }
    case `done`:
      return { done: true }
  }
}

// What the recorded tools' errors say in an agent's words, in the plugin's.
const ERROR_REWRITES: ReadonlyArray<[RegExp, string]> = [
  [/Comment there instead, pass duplicateOf: <id> to add this as a comment on it, or force: true to file it anyway\./, `Ask the person whether to comment on one of these instead (add_comment), or call create_issue again with createAnyway: true.`],
  [/\(distance [\d.]+\)/g, ``],
  [/exponential_statuses \{op: "list"\}/g, `list_statuses`],
  [/exponential_labels \{op: "list"\}/g, `list_labels`],
  [/exponential_people \{op: "list"\}/g, `list_members`],
  [/exponential_comments_list/g, `list_comments`],
  [/exponential_[a-z_]+(?: \{op: "[a-z_]+"\})?/g, `another Exponential tool`],
  [/\bstatusId \(not status\)/g, `statusId`],
  [/Re-authenticate the MCP server and adjust the team\/board selection on the consent screen\./, `Reconnect Exponential and choose that team or board on the consent screen.`],
  [/This MCP connection/g, `This connection`],
]

/** What a database error says to a person: never its query or parameters. */
export const SAVE_FAILED = `Exponential could not do this with these values. Check them (for example that a date exists) and try again.`

export function pluginError(message: string): string {
  if (/^Failed query:|\nparams:/.test(message)) return SAVE_FAILED
  return ERROR_REWRITES.reduce((text, [pattern, replacement]) => text.replace(pattern, replacement), message).trim()
}
