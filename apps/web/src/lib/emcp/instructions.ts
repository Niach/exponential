// EXP-637: the MCP server's `instructions` field — the one piece of guidance
// every client loads up front, now that both Claude Code and Codex defer tool
// definitions behind tool search and only names + instructions are present at
// session start.
//
// Budget (locked by context-budget.test.ts): the FIRST paragraph must stand on
// its own inside 512 chars, because Codex reads only that much. Claude Code
// truncates at 2KB, so the whole string stays under 2000 chars.
//
// EXP-1291: one session verb (`exponential_sessions_send`); people are
// pinged by an `@email` mention in a message (no notify tool). #EXP-2631: a
// launched session gets the opening, the delete rule and its close-out
// (gates.ts: an unattended session ends itself LAST, an attended one only
// when asked, a team agent never), ~0.6 KB; the runbook says the rest.
//
// FEED-21: an outside client's report-bug paragraph follows the tool's
// EXP-496 gate (the instance has a feedback widget, i.e. cloud) —
// `reportBug` is per-instance, not per-caller, so it is a plain flag next to
// the gates.

import { DELETE_INSTRUCTIONS_LINE } from "@exp/emcp/deletes"

export function mcpServerInstructions(gates: {
  /** The caller runs inside a session of its own. */
  inSession: boolean
  /** That session is a child or another session spawned it. */
  unattended: boolean
  /** That session's root is a team agent. */
  agent: boolean
  reportBug: boolean
}): string {
  // NEW-4 → EXP-1657: one tool per noun (+ 2 verbs), each with an `op`;
  // #VAPP-293: a noun's reads and its writes (`_write`) are two tools.
  // Statuses change AUTOMATICALLY on PR open/merge; set one only when asked.
  const opening = `Exponential is this team's issue tracker and agent layer: issues on boards; sessions (roots, children, team agents) with PRs and results. Each noun is a read tool plus a _write twin, each taking op plus that op's fields (exponential_issues {op: "get", id: "EXP-12"}). Coding session: issues get (with its comments), implement, commit, push, screenshots as results, exponential_pr_write {op: "open"}, then end your turn. Statuses move automatically. Search for exponential_* tools (devices, events, people).`
  // #EXP-2631: a launched session (the header) also carries the runbook
  // (crates/coding/src/runbook.md), which says the rest at length: showing,
  // results, @email, report_bug, the bus. It keeps the opening, the delete
  // rule (#EXP-1798, deletes.json) and its own close-out.
  if (gates.inSession) {
    const closeOut = gates.agent
      ? `You are a team agent: you never end.`
      : gates.unattended
        ? // #VAPP-293: a session's end stays on the read tool's name (a
          // desktop gateway released before the `_write` twin seals only
          // `exponential_sessions` end summaries).
          `Unattended: finish with exponential_sessions {op: "end", summary} LAST, worktree clean (the summary is your parent's report).`
        : `exponential_sessions {op: "end"} ends this session; call it only when the person asks you to end the session.`
    return [opening, DELETE_INSTRUCTIONS_LINE, closeOut].join(`\n\n`)
  }
  const paragraphs = [
    opening,
    `exponential_sessions_send is the one session verb: sessionId messages a session (stop: true interrupts it), agentId a team agent (your conversation), parentId starts a child, neither starts a new root session. exponential_sessions {op: "get"} (no id) reads your tree. Ping a person with @email. exponential_pr ops take pullRequestId, issueId or repositoryId + prNumber (default: your newest open PR); merge a tree root first.`,
    // EXP-792: the one registry. An agent asked to "add the Linear MCP"
    // would otherwise write a repo .mcp.json the launcher never reads.
    // #EXP-1798: a delete names one id the user gave (deletes.json).
    `Team MCP servers live in exponential_mcp_servers, never .mcp.json. ${DELETE_INSTRUCTIONS_LINE}`,
  ]
  if (gates.reportBug) {
    paragraphs.push(
      `When Exponential ITSELF misbehaves (a tool contradicting its docs, a dropped start, a sync glitch), file it with exponential_session_self {op: "report_bug"}: it reaches Exponential's developers.`
    )
  }
  return paragraphs.join(`\n\n`)
}

/** What an unattended session loads — what the context budget measures. */
export const MCP_SERVER_INSTRUCTIONS = mcpServerInstructions({
  inSession: true,
  unattended: true,
  agent: false,
  reportBug: true,
})
