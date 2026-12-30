// Loads the canonical contract.json — the single source of truth for enum
// values used by the web, iOS, Android, and desktop clients. The generator
// script (`scripts/generate.ts`) emits per-language constants for the iOS,
// Android, and desktop clients; this file is the TypeScript entry point and
// is consumed by `@exp/db-schema/domain`.

import contractJson from "../contract.json" with { type: "json" }

export interface DomainContract {
  issueStatus: { values: readonly string[]; displayOrder: readonly string[] }
  /**
   * Fixed status categories (EXP-314): every issue_statuses row belongs to
   * one. displayOrder is the ONE lifecycle order every surface speaks —
   * settings sections, set-status pickers and issue-list groups alike
   * (EXP-448 collapsed the separate settings order into it; it matches the
   * legacy issueStatus.displayOrder for a default team). startedMax caps how
   * many `started` statuses a team may have (the pie-clock fills are defined
   * only up to 4).
   */
  issueStatusCategory: {
    values: readonly string[]
    displayOrder: readonly string[]
    startedMax: number
  }
  /**
   * The 6 locked builtin statuses every team is seeded with (EXP-314;
   * Todo retired by EXP-685) —
   * also the fallback set each client constructs locally when the
   * issue_statuses shape hasn't synced. Mirrored by the SQL seed in
   * apps/web/src/db/out/custom/0001_triggers.sql (parity-locked by the web
   * domain-contract test). Colors are seed DATA — builtin rows render via
   * each client's legacy token colors, not these hexes.
   */
  issueStatusDefaults: readonly {
    key: string
    category: string
    name: string
    color: string
    sortOrder: number
  }[]
  issuePriority: { values: readonly string[]; displayOrder: readonly string[] }
  issueSource: { values: readonly string[] }
  teamRole: { values: readonly string[] }
  boardIcon: { values: readonly string[] }
  deviceIcon: { values: readonly string[] }
  deviceKind: { values: readonly string[] }
  commentKind: { values: readonly string[] }
  /** EXP-741: who posted a comment — a person, or an agent over MCP. */
  commentSource: { values: readonly string[] }
  commentAudience: { values: readonly string[] }
  agentMemoryType: { values: readonly string[] }
  notificationType: { values: readonly string[] }
  prState: { values: readonly string[] }
  prChecksState: { values: readonly string[] }
  prCheckStatus: { values: readonly string[] }
  prCheckConclusion: { values: readonly string[] }
  prChecks: { failingConclusions: readonly string[]; queuedFlagMinutes: number }
  /** A device's agent defaults. */
  deviceAgentDefaults: {
    model: string
    codexModel: string
  }
  /** EXP-1291: the session tree — roots are chats or team agents. */
  sessionKind: { values: readonly string[] }
  /** EXP-1291: queued → running ⇄ idle → ended (agents never end). */
  sessionStatus: { values: readonly string[] }
  /**
   * EXP-804: the shape of `coding_sessions.blocked`, the agent's usage wall
   * as row state. NULL = not blocked; a blocked run still reads `running`
   * and stays live, steerable and killable, so this is orthogonal to status
   * exactly like `needs_input`. `kinds` is the discriminator (only the
   * rate-limit wall today), `windows` mirrors the agent usage windows a
   * device already reports (`session`/`weekly`/`model`).
   */
  codingSessionBlocked: {
    kinds: readonly string[]
    windows: readonly string[]
  }
  /**
   * Client-side liveness window for `running` coding_sessions rows: a row
   * whose synced updated_at is older than this renders as absent (EXP-153).
   * Mirrors CODING_SESSION_STALE_HOURS in @exp/db-schema/domain (the server
   * sweep's threshold) — parity locked by apps/web's domain-contract test.
   */
  codingSession: {
    staleHours: number
    /** S-4: a quiescent live session's agent process is released after this
     *  long (the row idles; the next message resumes it). */
    idleReleaseMinutes: number
    /** EXP-1249: every key a start payload may carry (steer.startSession,
     *  codingSessions.start, the relay frame). */
    launchKeys: string[]
    /** EXP-1249: the device cap for the per-run `computerUse` flag. */
    computerUseCap: string
    /** The device cap for non-image file attachments in start prompts and
     *  steer messages (the host localizes `[name](/api/attachments/<id>)`
     *  lines); a device without it gets images only. */
  }
  /**
   * EXP-481: how fresh a devices row's last_seen_at must be to render
   * "online" (devices heartbeat ~30s; the window is three missed beats).
   */
  device: { onlineWindowSeconds: number }
  /** NEW-1: the server watchdog's thresholds (minutes). */
  sessionWatchdog: { unclaimedMinutes: number; nudgeMinutes: number; undeliveredMinutes: number; resumeMinutes: number; offlineMinutes: number; stuckMinutes: number; danglingMinutes: number }
  /**
   * EXP-1025: the team prompt's hard byte cap (`teams.agent_prompt`, UTF-8
   * bytes): zod on `teams.update`, the editors' live counter, and the
   * launcher's own guard before it appends the text to the system prompt.
   */
  team: { agentPromptMaxBytes: number }
  /**
   * EXP-783: the steering transcript's shared numbers, mirrored ×4 (web
   * `agent-feed.ts`, desktop `steer::feed`, iOS `AgentFeed`, Android
   * `AgentFeed.kt`) and by the relay's page schema. `byteCap`/`itemCap`
   * bound a client's copy of a run (sized to the device journal); `trim`
   * evicts oldest-first down to `trimTargetPercent` of a cap; each row
   * weighs its text plus `itemOverheadBytes`; `window`/`windowStep` are how
   * many of the newest rows a transcript renders and how many one "Load
   * earlier" adds; `historyPageMax` is the most events one `history_page`
   * may ask for; `replayTail` is how many of the newest LOG events a device
   * replays on `join` (the slots always follow; older ones are paged in with
   * `history_page`, `activity_synced.truncated` says more exist). EXP-786: `toolDiffMaxLines`/`toolDiffMaxBytes` cap the
   * per-call unified diff a `tool_update` carries — the publisher truncates
   * on line boundaries (`steer::truncate_unified_diff`) before it rides the
   * wire, so every client sees the same patch.
   */
  steerFeed: {
    byteCap: number
    itemCap: number
    trimTargetPercent: number
    itemOverheadBytes: number
    window: number
    windowStep: number
    historyPageMax: number
    replayTail: number
    toolDiffMaxLines: number
    toolDiffMaxBytes: number
    /**
     * EXP-895: the same cut, applied to a tool call's TEXT output before it
     * goes on the wire (a command's stdout, a read's contents) — the twin of
     * the `toolDiff*` caps, so a transcript row is a glance, never a dump.
     * The publisher truncates on LINE boundaries and appends the same
     * `\ N more lines truncated` marker the diff cut uses.
     */
    toolOutputMaxLines: number
    toolOutputMaxBytes: number
  }
  /**
   * EXP-916: the diff UI's shared copy + numbers — session edit cards, the
   * Changes face and Reviews use these same words on every client. `{n}` /
   * `{hidden}` are substituted by the client. `cardPreviewFiles` = how many
   * rows an edited-files card lists before "N more"; `collapseThresholdLines`
   * = a file with more hunk lines starts collapsed; `lineChunk` = one "Show
   * more lines" step; `inlineDiffMaxHeight` = the transcript card's scroll
   * box height in px/pt.
   */
  diffUi: {
    filterPlaceholder: string
    changedFilesTitle: string
    editedFilesOne: string
    editedFilesMany: string
    moreFiles: string
    showLess: string
    showMoreLines: string
    mergePr: string
    mergeStack: string
    mergeThrough: string
    guideFace: string
    guideChangesRow: string
    guideOtherChanges: string
    guideShowCompleteDiff: string
    closePr: string
    openOnGithub: string
    noChanges: string
    viewed: string
    viewedNext: string
    markUnread: string
    viewedProgress: string
    viewedCount: string
    filePosition: string
    cardPreviewFiles: number
    collapseThresholdLines: number
    lineChunk: number
    inlineDiffMaxHeight: number
  }
  /**
   * EXP-1019: the launcher's shared copy — the ONE wording every composer
   * uses ×4 (web dialog + agent page, the IDE's start-coding dialog, the two
   * native composers). `runHeadline`/`implementHeadline` are the VERB in
   * front of the subject chips ("Run <action>", "Implement <issues>"); the
   * chips themselves are each client's own. `chatHeadline` is the subjectless
   * case, and the two placeholders are what the text field asks for once the
   * subject — not the prompt — is the main thing.
   */
  composerUi: {
    runHeadline: string
    implementHeadline: string
    chatHeadline: string
    chatPlaceholder: string
    instructionsPlaceholder: string
    dialogTitle: string
  }
  /**
   * EXP-785: ACP's tool-call kinds, carried on the `tool` steer event so
   * clients can bucket a call (an `edit` folds its diff, an `execute` is a
   * command) without parsing its name. Byte-equal to ACP's `ToolKind`.
   */
  toolKind: {
    values: readonly string[]
    /** EXP-916: the subset whose calls form an edited-files card (edit, delete, move). */
    editKinds: readonly string[]
  }
  subscriberSource: { values: readonly string[] }
  issueEventType: { values: readonly string[] }
  /**
   * EXP-736: issue relation types, with BOTH label halves in `values` order —
   * a row is stored in one canonical direction and each side renders its own
   * half (blocks/blocked by, parent of/sub-issue of, ...).
   */
  issueRelationType: {
    values: readonly string[]
    forwardLabels: readonly string[]
    inverseLabels: readonly string[]
  }
  /** Who created a relation row: an explicit pick, or a `#IDENT` reference. */
  issueRelationSource: { values: readonly string[] }
  /** EXP-1291: who linked an issue to a chat (session_issues.source). */
  sessionIssueSource: { values: readonly string[] }
  /** EXP-1291: a conversation row's author — a person, the agent, the server. */
  messageAuthorKind: { values: readonly string[] }
  /** NEW-3: a conversation's kind (conversations.kind): dm, channel, session. */
  conversationKind: { values: readonly string[] }
  /** EXP-1291: the card kinds a conversation row may carry (messages.card). */
  messageCardKind: { values: readonly string[] }
  /** EXP-1291: an `event` card's event. */
  messageEventKind: { values: readonly string[] }
  /** Coding agent CLIs a desktop device may run (EXP-201; first = default). */
  codingAgent: { values: readonly string[] }
  /** THE Claude model vocabulary for every model pick (session, subagents, chat, computer use); no blank. */
  codingModel: {
    values: readonly string[]
    /** The full id the `opus` alias runs as (owner 2026-12-21: Opus 5.6). */
    opusModel: string
    /** A retired alias → the alias it reads as (`sonnet` → `opus`). */
    retired: Readonly<Record<string, string>>
  }
  /** EXP-1236: a device's computer-use defaults (the subagent model, `haiku`). */
  deviceComputerUseDefaults: { model: string }
  /** Claude effort levels; blank ("CLI default") is a per-client extra row, not a contract value. */
  codingEffort: { values: readonly string[] }
  /** Codex model slugs; always explicit (no blank row). */
  codexModel: { values: readonly string[] }
  /** Codex reasoning-effort levels (`model_reasoning_effort`); blank is per-client. */
  codexEffort: { values: readonly string[] }
  /** #EXP-2746: a phone's agent (`local`). */
  localAgent: { values: readonly string[] }
  /** #EXP-2746: the local agent's models (phone-runner's catalog ids). */
  localModel: { values: readonly string[] }
  /** Typed action-input kinds (EXP-257/EXP-259/EXP-273): repo | board | pr | issue — every one a PICK. EXP-825 retired the free-text kinds: a run's free text is the start's `prompt`. */
  /** EXP-792: how a team MCP server is reached — a remote `http` endpoint or a local `stdio` command. */
  mcpTransport: { values: readonly string[] }
  /** EXP-792: how the device authenticates to it — `none`, an `oauth` sign-in, or a typed `secret`. */
  mcpAuth: { values: readonly string[] }
  /** Action-input limits — parity-locked with @exp/db-schema/domain. */
  /**
   * EXP-825: the free text a start carries beside its subject (the chat
   * prompt, or additional instructions for an issue/action run), in the
   * steer-image-message shape — prose plus up to `sessionsSend.maxAttachments` trailing
   * `![image](/api/attachments/<id>)` embeds. `maxLength` caps the whole
   * string; parity-locked with @exp/db-schema/domain `MAX_START_PROMPT`.
   */
  startPrompt: { maxLength: number }
  /**
   * NEW-2: agent triggers (on the `agents` definition, fired by the server):
   * the kinds, the cap per agent, the cron/tz lengths and the catch-up
   * window — parity-locked with @exp/db-schema/domain.
   */
  agentTrigger: {
    kindValues: readonly string[]
    maxPerAgent: number
    cronMax: number
    tzMax: number
    catchUpHours: number
  }
  /** NEW-2: the team event stream: the server builtins, who may emit, caps, retention. */
  events: {
    builtinNames: readonly string[]
    /** #EXP-2583: server-emitted for reading (trigger.fired / trigger.failed), never in the trigger picker. */
    observabilityNames: readonly string[]
    emitterValues: readonly string[]
    nameMax: number
    payloadMaxBytes: number
    retentionDays: number
  }
  /** NEW-57: meeting transcript retention, server (`messages.expires_at`) and the voice device's SQLite. */
  meeting: { retentionDays: number; localRetentionDays: number }
  /** EXP-1291: `sessions.send`'s caps — parity-locked with @exp/db-schema/domain. */
  sessionsSend: {
    textMax: number
    maxAttachments: number
    maxIssues: number
    briefMaxBytes: number
    messageBodyMax: number
    agentNameMax: number
    agentInstructionsMaxBytes: number
    treeMaxDepth: number
    treeMaxSessions: number
    reuseMaxEndedHours: number
    reuseMaxIdleHours: number
    reuseMaxChildren: number
  }
  /**
   * EXP-724: the curated slash commands a steering client may offer in its
   * composer (`/` typeahead) and the desktop executes on the agent TUI.
   * Deliberately tiny: `/compact` and `/clear` are the two whose effect
   * every viewer can SEE (the compaction bar, a rotated conversation).
   * TUI-local printers (/cost, /status, /help), /model, /init, /review, the
   * login flow (EXP-430/444) and the kill path (/exit) stay out. A name is
   * the CATALOG's, not necessarily the CLI's: the desktop maps it per agent
   * (codex has no native `/clear`; the engine rotates the chat). `agents` ⊆
   * codingAgent.values; `argHint` empty = the command takes no argument;
   * `confirm` = the client asks before sending (context is discarded).
   * Generated into all four clients as parallel arrays; the desktop's
   * `steer::commands` catalog and every viewer's menu read the SAME rows.
   */
  steerCommands: {
    commands: readonly {
      name: string
      description: string
      argHint: string
      agents: readonly string[]
      confirm: boolean
    }[]
  }
  /**
   * The MCP catalog: the well-known hosted servers the Add dialog offers by
   * name (web + desktop; the natives have no MCP surface). `mark` is a
   * packages/icons `brand` slug (the REAL brand mark, selfh.st/icons light
   * SVG), rendered on web through `@exp/ui`'s `getMcpServerIcon` and on the
   * desktop through `registry::brand`. A `url` containing `{host}` is a
   * TEMPLATE for a self-managed install: it is never probed and never
   * counts as "Added"; picking it opens the form on the template with the
   * URL field focused.
   */
  mcpCatalog: {
    servers: readonly { id: string; name: string; url: string; mark: string }[]
  }
  /**
   * EXP-846: the Exponential MCP tool display table, one row per tool the
   * server registers. A client strips `prefix` (after any `mcp__…__` MCP
   * namespace) off a tool call's name, finds the row and renders the brand
   * mark + `progressive` while the call runs, `done` once it settles, the
   * input field named by `subjectKey` as the subject (empty = none) and a
   * result preview keyed by `result` (one of `resultKinds`). Unknown tools
   * fall back to the raw name; generated ×4 as parallel arrays.
   *
   * EXP-862: `title` + `blurb` are the same row's SETTINGS copy — the
   * built-in tools group of the MCP servers page lists one row per tool as
   * title + muted blurb, with the raw wire name only as a tooltip.
   */
  expToolDisplay: {
    prefix: string
    resultKinds: readonly string[]
    /** EXP-1657: the tool groups in order (Settings › MCP: one band per
     *  group ×4); `tools` = the wire names without the prefix. */
    groups: readonly { id: string; label: string; tools: readonly string[] }[]
    tools: readonly {
      name: string
      title: string
      blurb: string
      progressive: string
      done: string
      /** EXP-948: the captions a RUN of consecutive calls to this tool reads
       *  ("Reading {n} issues" / "Read {n} issues"), `{n}` = the member
       *  count. Our tools group by themselves and never hide inside a
       *  generic "N other tools" fold. */
      progressiveMany: string
      doneMany: string
      subjectKey: string
      result: string
      /** EXP-1657: a retired row (the old `team_config_*`) kept so an old
       *  transcript still renders; names the row it became. Never listed. */
      aliasOf?: string
    }[]
  }
  /**
   * EXP-848: the `turn` activity event's `state` — `started` when the agent
   * begins a turn, `ended` when it stops (end of turn, cancel, error). A
   * latest-wins slot on every client; the "Working…" predicate reads it.
   */
  turnState: { values: readonly string[] }
  // EXP-850/856: steer wire vocabulary — subagent edge statuses (incl. the
  // `duplicate` warning edge), workflow card states, background task kinds
  // and the claude-style working caption (verbs picked by turn start).
  subagentStatus: { values: readonly string[] }
  workflowAgentState: { values: readonly string[] }
  workflowStatus: { values: readonly string[] }
  backgroundTaskKind: { values: readonly string[] }
  taskListStatus: { values: readonly string[] }
  /**
   * EXP-1051: the `context_layout` steer state — where a run's context window
   * goes, layer by layer. `segments` = the wire keys in RENDER order, each
   * with its legend label and bar tone (an Avatar hue, `neutral`, or `track`);
   * `derived` = the two rows every client computes from `usage` and never
   * receives (conversation, free); `sources` = measured|estimated;
   * `compactMinPercent` = the bar's first tick (`sessions_compact` refuses
   * below it); `charsPerToken` = the estimate every producer and editor
   * uses; `detailMax` = the relay's cap on a segment's `detail`.
   */
  contextLayout: {
    title: string
    segments: readonly { key: string; label: string; tone: string }[]
    derived: readonly { key: string; label: string; tone: string }[]
    sources: readonly string[]
    compactMinPercent: number
    charsPerToken: number
    detailMax: number
  }
  steerWorking: {
    verbs: readonly string[]
    tokenTickMs: number
    previewMax: number
  }
  /**
   * EXP-920: what an Exponential MCP tool's ANSWER can point at — the chip
   * kinds a run transcript renders for a settled `exponential_*` call. `list`
   * is the one-per-list-answer ref (its `id` = the member kind, its `count`
   * = how many rows the answer carried); everything else names ONE row.
   */
  entityRefKind: { values: readonly string[] }
  /**
   * EXP-920: the per-tool preview SPEC the engine distils refs by (the rule
   * home is web `lib/emcp/preview.ts`, mirrored by `crates/engine` and locked
   * ×2 by `fixtures/tool-result-preview.json`). Each tool's `refs` is a
   * whitespace-separated list of `kind@path` terms — `path` dotted into the
   * answer, `[]` fans an array out one ref per row, an empty path is the
   * answer itself; `list:<member>@path` yields the list ref plus up to
   * `maxRefs - 1` member refs. A tool with no row previews nothing.
   */
  expToolPreview: {
    maxRefs: number
    textMax: number
    tools: readonly { name: string; refs: string }[]
  }
}

export const contract = contractJson as unknown as DomainContract

export {
  toolGroupSummary,
  TOOL_GROUP_SUMMARY_SEPARATOR,
  type ToolCallSummary,
} from "./tool-group-summary"

export {
  workflowCaption,
  WORKFLOW_CAPTION_SEPARATOR,
  type WorkflowCaptionInput,
  type WorkflowCaptionAgent,
  type WorkflowCaptionPhase,
} from "./workflow-caption"

// EXP-895: the shared diff model + parser. Not part of contract.json (it is
// behaviour, not an enum table) but it lives here for the same reason
// `tool-group-summary` does: web, the styleguide and marketing all import it,
// and the natives mirror it against `fixtures/diff/*.json`.
export {
  parseDiff,
  parsePatch,
  pullFileStatus,
  fromPullFile,
  totals,
  mergeFilesByPath,
  unchangedBefore,
  unchangedBetween,
  unchangedLabel,
  additionsLabel,
  deletionsLabel,
  summaryLabel,
  renderDiff,
  DIFF_LINE_MAX,
  type Diff,
  type DiffFile,
  type DiffHunk,
  type DiffLine,
  type DiffStatus,
  type DiffTotals,
} from "./diff"

// EXP-916: the transcript's edited-files card and the Changes face's file
// tree — behaviour like the diff parser, mirrored ×4 and locked by
// `fixtures/feed/edit-cards.json` and `fixtures/diff/tree.json`.
export {
  editCard,
  editCardMoreLabel,
  editCardTitle,
  editRunEnd,
  isEditCall,
  renderEditCard,
  EDIT_CARD_KINDS,
  EDIT_CARD_PREVIEW,
  type EditCardFeedItem,
  type EditCardRow,
  type EditCardView,
  type EditRowState,
} from "./edit-card"

export {
  diffFileTree,
  renderDiffTree,
  type DiffTreeNode,
} from "./diff-tree"

// EXP-948: our OWN MCP calls never hide inside a generic collapsed run — the
// rule that keeps them visible and the caption a run of the SAME tool reads,
// locked by `fixtures/feed/exp-tool-groups.json`.
export {
  expToolGroupCaption,
  expToolIndex,
  expToolRowName,
  expToolRunEnd,
  isExpToolCall,
  EXP_TOOL_PREFIX,
  type ExpToolFeedItem,
} from "./exp-tool-group"
