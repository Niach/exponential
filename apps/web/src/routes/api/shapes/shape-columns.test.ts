import { describe, expect, it } from "vitest"
import { getTableColumns } from "drizzle-orm"
import {
  agents,
  appVersions,
  appRecords,
  apps,
  comments,
  issueEvents,
  conversations,
  events,
  issueDrafts,
  composerDrafts,
  issues,
  messages,
  sidebarLayout,
  prompts,
  skills,
  designSystems,
  designSystemVersions,
  designSystemDefaults,
  pullRequestChecks,
  ciRuns,
  ciJobs,
  repositories,
  cloudDevices,
  pullRequestIssues,
  pullRequests,
  sessionIssues,
  sessionReads,
  sessions,
  devices,
} from "@exp/db-schema"

import {
  ISSUE_COLUMNS,
  ISSUE_DRAFT_COLUMNS,
  COMPOSER_DRAFT_COLUMNS,
  SIDEBAR_LAYOUT_COLUMNS,
  SESSION_COLUMNS,
  DEVICE_COLUMNS,
  SESSION_ISSUE_COLUMNS,
  MESSAGE_COLUMNS,
  SESSION_READ_COLUMNS,
  PULL_REQUEST_COLUMNS,
  PULL_REQUEST_ISSUE_COLUMNS,
  PULL_REQUEST_CHECK_COLUMNS,
  CI_RUN_COLUMNS,
  CI_JOB_COLUMNS,
  REPOSITORY_COLUMNS,
  CLOUD_DEVICE_COLUMNS,
  AGENT_COLUMNS,
  EVENT_COLUMNS,
  PROMPT_COLUMNS,
  SKILL_COLUMNS,
  DESIGN_SYSTEM_COLUMNS,
  DESIGN_SYSTEM_VERSION_COLUMNS,
  DESIGN_SYSTEM_DEFAULT_COLUMNS,
  CONVERSATION_COLUMNS,
  APP_COLUMNS,
  APP_VERSION_COLUMNS,
  COMMENT_COLUMNS,
  ISSUE_EVENT_COLUMNS,
  APP_RECORD_COLUMNS,
} from "@/lib/shape-columns"


// A proxy's `columns` allowlist is sent to Electric verbatim: a name the table
// does not have fails the SHAPE, not the column — the client then syncs none
// of that table and the surface renders empty with nothing in the log. Dropping
// a column without dropping it here is the whole failure mode, so the lists are
// checked against the schema rather than against a copy of themselves.
const lists = {
  issues: [ISSUE_COLUMNS, issues],
  issue_drafts: [ISSUE_DRAFT_COLUMNS, issueDrafts],
  composer_drafts: [COMPOSER_DRAFT_COLUMNS, composerDrafts],
  // #EXP-1832
  sidebar_layout: [SIDEBAR_LAYOUT_COLUMNS, sidebarLayout],
  // EXP-1291
  sessions: [SESSION_COLUMNS, sessions],
  // #EXP-2231
  devices: [DEVICE_COLUMNS, devices],
  session_issues: [SESSION_ISSUE_COLUMNS, sessionIssues],
  messages: [MESSAGE_COLUMNS, messages],
  pull_requests: [PULL_REQUEST_COLUMNS, pullRequests],
  pull_request_issues: [PULL_REQUEST_ISSUE_COLUMNS, pullRequestIssues],
  // EXP-1610
  pull_request_checks: [PULL_REQUEST_CHECK_COLUMNS, pullRequestChecks],
  // #EXP-1617
  ci_runs: [CI_RUN_COLUMNS, ciRuns],
  ci_jobs: [CI_JOB_COLUMNS, ciJobs],
  // #EXP-2171
  repositories: [REPOSITORY_COLUMNS, repositories],
  // #EXP-2363
  cloud_devices: [CLOUD_DEVICE_COLUMNS, cloudDevices],
  // EXP-1323
  session_reads: [SESSION_READ_COLUMNS, sessionReads],
  // NEW-2
  agents: [AGENT_COLUMNS, agents],
  events: [EVENT_COLUMNS, events],
  prompts: [PROMPT_COLUMNS, prompts],
  // #EXP-1656
  skills: [SKILL_COLUMNS, skills],
  // #EXP-2328
  design_systems: [DESIGN_SYSTEM_COLUMNS, designSystems],
  design_system_versions: [DESIGN_SYSTEM_VERSION_COLUMNS, designSystemVersions],
  design_system_defaults: [DESIGN_SYSTEM_DEFAULT_COLUMNS, designSystemDefaults],
  // NEW-3
  conversations: [CONVERSATION_COLUMNS, conversations],
  // VAPP-110
  apps: [APP_COLUMNS, apps],
  app_versions: [APP_VERSION_COLUMNS, appVersions],
  // #EXP-1383
  comments: [COMMENT_COLUMNS, comments],
  issue_events: [ISSUE_EVENT_COLUMNS, issueEvents],
  // VAPP-122
  app_records: [APP_RECORD_COLUMNS, appRecords],
} as const

describe(`shape column allowlists`, () => {
  it.each(Object.entries(lists))(`%s names only real columns`, (_name, [columns, table]) => {
    const real = new Set(
      Object.values(getTableColumns(table)).map((column) => column.name)
    )
    expect([...columns].filter((column) => !real.has(column))).toEqual([])
  })
})

describe(`repositories allowlist`, () => {
  it(`keeps the server's columns behind it (#EXP-2171)`, () => {
    for (const column of [`provider_config`, `remote_url`, `ci_config`, `pr_sequence`, `archived_at`, `sync_token_ciphertext`]) {
      expect(REPOSITORY_COLUMNS).not.toContain(column)
    }
    expect(REPOSITORY_COLUMNS).toContain(`slug`)
    expect(REPOSITORY_COLUMNS).toContain(`sync`)
  })
})

describe(`cloud_devices allowlist`, () => {
  it(`keeps the host, the flags and the share mirror server-only (#EXP-2363)`, () => {
    for (const column of [`host_id`, `flags`, `vm_state`, `shared_team_ids`, `deleted_at`, `auth_session_id`, `disk_key_ciphertext`, `meter_seconds`, `meter_egress_bytes`, `host_period_start`, `restore_pending`, `last_backup_at`, `backup_deferred`]) {
      expect(CLOUD_DEVICE_COLUMNS).not.toContain(column)
    }
    expect(CLOUD_DEVICE_COLUMNS).toContain(`state`)
    expect(CLOUD_DEVICE_COLUMNS).toContain(`user_id`)
  })
})

describe(`sessions allowlist`, () => {
  it(`keeps the bus columns server-only`, () => {
    expect(SESSION_COLUMNS).not.toContain(`wake_on`)
    expect(SESSION_COLUMNS).not.toContain(`mcp_server_ids`)
    expect(SESSION_COLUMNS).not.toContain(`skill_ids`)
    expect(SESSION_COLUMNS).toContain(`agent_id`)
    // #NEW-49: the projection syncs, the watches themselves stay server-only.
    expect(SESSION_COLUMNS).toContain(`watching`)
    // #EXP-2231: the start's sandbox decision syncs (the daemon + the header chip).
    expect(SESSION_COLUMNS).toContain(`sandboxed`)
    // #FEED-386: who started a root and its start digest stay server-only.
    expect(SESSION_COLUMNS).not.toContain(`started_by_session_id`)
    expect(SESSION_COLUMNS).not.toContain(`start_digest`)
  })
  // #EXP-2804: the start lineage's root rides the row as a bare id (eDE's
  // Stop keys by it). A member's visible row may name a lineage root they
  // cannot see (another member's private root): the id is all they get,
  // since the allowlist carries no column OF that root and the starter edge
  // itself (`started_by_session_id`) stays behind it.
  it(`delivers lineage_root_id as a bare id, never its source`, () => {
    expect(SESSION_COLUMNS).toContain(`lineage_root_id`)
    expect(SESSION_COLUMNS).not.toContain(`started_by_session_id`)
    expect(SESSION_COLUMNS).not.toContain(`start_digest`)
    // Nothing else on the row reaches into the lineage root: the only
    // session-id columns are the row's own tree (and the agent/app refs).
    const sessionRefs = SESSION_COLUMNS.filter((c) => /(^|_)(session|root|parent)_id$/.test(c))
    expect(sessionRefs.sort()).toEqual([`lineage_root_id`, `parent_id`, `root_id`])
    const column = getTableColumns(sessions).lineageRootId
    expect(column.name).toBe(`lineage_root_id`)
    expect(column.getSQLType()).toBe(`uuid`)
    expect(column.notNull).toBe(false)
  })
  it(`the NEW-8 legacy columns are gone from the tables`, () => {
    const names = (table: Parameters<typeof getTableColumns>[0]) =>
      Object.values(getTableColumns(table)).map((column) => column.name)
    for (const legacy of [
      `kind`,
      `dispatch`,
      `caption`,
      `aside`,
      `move_to_device_id`,
      `handoff_restored_at`,
      `spawned_by_session_id`,
      `name`,
      `icon`,
      `color`,
      `triggers`,
      `sort_order`,
      `action_id`,
      `action_name`,
      `action_inputs`,
    ]) {
      expect(names(sessions)).not.toContain(legacy)
    }
    expect(names(sessionIssues)).not.toContain(`assigned_session_id`)
  })
  it(`keeps an agent's instructions and trigger bookkeeping server-only`, () => {
    expect(AGENT_COLUMNS).not.toContain(`instructions`)
    expect(AGENT_COLUMNS).not.toContain(`trigger_state`)
    expect(PROMPT_COLUMNS).not.toContain(`body`)
  })
  it(`#EXP-2328: a published design system's document stays behind the versions shape`, () => {
    expect(DESIGN_SYSTEM_VERSION_COLUMNS).not.toContain(`document`)
    expect(DESIGN_SYSTEM_COLUMNS).toContain(`draft`)
    expect(SESSION_COLUMNS).not.toContain(`design_system_version_id`)
    expect(SESSION_COLUMNS).not.toContain(`design_system_pinned_at`)
    expect(SESSION_COLUMNS).not.toContain(`design_system_picked`)
    expect(SESSION_COLUMNS).not.toContain(`design_system_id`)
    // #FEED-348: the train reads it, no client does.
    expect(SESSION_COLUMNS).not.toContain(`base_branch`)
  })

  it(`#EXP-1656: a skill's body stays server-only, an agent's pick syncs`, () => {
    expect(SKILL_COLUMNS).not.toContain(`body`)
    expect(SKILL_COLUMNS).toContain(`description`)
    expect(SKILL_COLUMNS).toContain(`enabled_by_default`)
    expect(AGENT_COLUMNS).toContain(`skill_ids`)
    expect(AGENT_COLUMNS).toContain(`mcp_server_ids`)
  })
  it(`syncs the #EXP-1383 agent columns, never the instructions text`, () => {
    expect(AGENT_COLUMNS).toContain(`instructions_updated_at`)
    expect(SESSION_COLUMNS).toContain(`agent_instructions_at`)
    expect(SESSION_COLUMNS).toContain(`started_by_agent_id`)
    expect(ISSUE_COLUMNS).toEqual(expect.arrayContaining([`assignee_agent_id`, `creator_agent_id`]))
    expect(ISSUE_DRAFT_COLUMNS).toContain(`assignee_agent_id`)
    expect(COMMENT_COLUMNS).toContain(`author_agent_id`)
    expect(ISSUE_EVENT_COLUMNS).toContain(`actor_agent_id`)
    expect(ISSUE_EVENT_COLUMNS).not.toContain(`via_mcp`)
  })
  it(`syncs the VAPP-229 "via <app>" column on every row an app causes`, () => {
    for (const columns of [ISSUE_COLUMNS, SESSION_COLUMNS, APP_RECORD_COLUMNS, COMMENT_COLUMNS]) expect(columns).toContain(`via_app_id`)
  })
  it(`syncs the EXP-1458 tree key and sealed title`, () => {
    expect(SESSION_COLUMNS).toEqual(expect.arrayContaining([`seal_public_key`, `seal_epoch`, `sealed_title`, `seal_rotate_epoch`]))
  })
  it(`syncs the EXP-1961 call mark`, () => {
    expect(SESSION_COLUMNS).toContain(`voice_call`)
  })
  it(`syncs the EDE-97 clear-for-life flag`, () => {
    expect(SESSION_COLUMNS).toContain(`clear_tree`)
  })
  it(`keeps the FEED-160 PR-state guard server-only`, () => {
    expect(PULL_REQUEST_COLUMNS).not.toContain(`github_updated_at`)
    expect(PULL_REQUEST_COLUMNS).not.toContain(`provider_updated_at`)
  })
  it(`syncs the EXP-1610 CI state, never the queued flag`, () => {
    expect(PULL_REQUEST_COLUMNS).toContain(`checks_state`)
    expect(PULL_REQUEST_CHECK_COLUMNS).not.toContain(`queued_flagged_at`)
  })
  it(`syncs the EXP-1709 merge train state, never its server-only clocks`, () => {
    expect(PULL_REQUEST_COLUMNS).toEqual(
      expect.arrayContaining([`merge_state`, `merge_wait`, `merge_hold`, `merge_position`, `merge_train_id`])
    )
    expect(PULL_REQUEST_COLUMNS).not.toContain(`merge_ready_at`)
    expect(PULL_REQUEST_COLUMNS).not.toContain(`merge_approved_at`)
    expect(PULL_REQUEST_COLUMNS).not.toContain(`merge_now_by`)
    expect(PULL_REQUEST_COLUMNS).not.toContain(`merge_now_red`)
  })
  it(`keeps a meeting message's expiry server-only (NEW-57)`, () => {
    expect(MESSAGE_COLUMNS).not.toContain(`expires_at`)
  })
  it(`keeps a send's idempotency key server-only (F21)`, () => {
    expect(MESSAGE_COLUMNS).not.toContain(`client_message_id`)
  })
})

describe(`ci_jobs allowlist`, () => {
  it(`keeps the spec, the job token and the dispatch stamps server-only`, () => {
    for (const hidden of [`spec`, `job_token_hash`, `secrets_fetched_at`, `dispatched_device_id`, `dispatched_at`, `last_beat_at`, `queued_flagged_at`, `log_chunks`]) {
      expect(CI_JOB_COLUMNS).not.toContain(hidden)
    }
  })
})
