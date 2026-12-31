import { describe, expect, it, vi } from "vitest"

// EXP-988 contract table for `toolResultPreview` (lib/emcp/preview.ts).
//
// The ONE live assertion here is the drift gate: every registered
// `exponential_*` tool has a row in PREVIEW_KINDS, and no row names a tool
// that no longer registers. A tool added later fails this test until EXP-920
// maps it. The per-tool behaviour cases are skipped until EXP-920 lands the
// implementation and un-skips them.

vi.mock(`@/routes/api/trpc/$`, () => ({
  appRouter: { createCaller: vi.fn(() => ({})) },
}))
vi.mock(`@/db/connection`, () => ({ db: {} }))
vi.mock(`@/lib/team-membership`, () => ({
  resolveTeamAccess: vi.fn(),
  assertTeamMember: vi.fn(),
  getIssueTeamContext: vi.fn(),
  getBoardTeamId: vi.fn(),
  getAttachmentTeamContext: vi.fn(),
  getUserTeamIds: vi.fn(),
  getPublicTeamIds: vi.fn(),
}))
vi.mock(`@/lib/storage`, () => ({
  uploadObject: vi.fn(),
  deleteObject: vi.fn(),
  getObject: vi.fn(),
}))
vi.mock(`@/lib/storage/image-dimensions`, () => ({
  getImageDimensions: vi.fn(),
}))
vi.mock(`@/lib/billing`, () => ({ assertWithinStorageLimit: vi.fn() }))
vi.mock(`@/lib/integrations/github-pr`, () => ({ createPullRequest: vi.fn() }))
vi.mock(`@/lib/integrations/github-app`, () => ({
  resolveRepoInstallationToken: vi.fn(),
  resolveRepoInstallationTokenInfo: vi.fn(),
  // SLOP-7: lib/auth/index.ts reads the App's OAuth client at import time.
  githubOAuthClient: () => null,
}))
vi.mock(`@/lib/trpc/integrations`, () => ({
  isInstallationLinkedToTeam: vi.fn(),
}))
vi.mock(`@/lib/integrations/activity`, () => ({ recordIssueEvent: vi.fn() }))
vi.mock(`@/lib/integrations/pr-sync`, () => ({
  applyPrLifecycleStatusInTx: vi.fn(),
}))
vi.mock(`@/lib/integrations/notifications`, () => ({
  fireAndForgetPrNotify: vi.fn(),
}))
vi.mock(`@/lib/widget/agent-report`, () => ({
  createAgentBugReport: vi.fn(),
}))

// The widest surface: every gate open plus the cloud-only report_bug.
vi.stubEnv(`CLOUD_INSTANCE`, `true`)

import { displayRowNames, RETIRED_ROW_ALIASES } from "@/lib/emcp/nouns"
import {
  entityRefKinds,
  listRefNoun,
  toolResultPreview,
  type EntityRef,
  type EntityRefKind,
} from "@/lib/emcp/preview"
import { contract } from "@exp/domain-contract"
import fixture from "@exp/domain-contract/fixtures/tool-result-preview.json"

function registeredToolNames(): string[] {
  // NEW-4 → EXP-1657: the surface is 24 tools; a result's preview is keyed by the
  // display row `<noun>_<op>` the engine composes (nouns.ts).
  return displayRowNames()
    .map((row) => `${contract.expToolDisplay.prefix}${row}`)
    .sort()
}

/** Tool → the ref kinds its result yields (in order; a `list` is followed
 *  by its member kind). `[]` = no preview: the row renders its contract
 *  caption alone. Derived by hand from contract `expToolPreview.tools` and
 *  locked against it below. */
export const PREVIEW_KINDS: Record<string, EntityRefKind[]> = {
  // VAPP-110: apps answer plain JSON (no entity chips yet).
  exponential_apps_catalog: [],
  exponential_apps_render: [],
  // #FEED-244: the picture is an attachment.
  exponential_apps_screenshot: [`attachment`],
  exponential_apps_delete: [],
  // #FEED-242
  exponential_apps_access: [],
  exponential_apps_ensure_agent: [],
  // eApps V1 (#VAPP-210)
  exponential_apps_publish: [],
  // VAPP-122
  exponential_apps_records_delete: [],
  // VAPP-215
  exponential_apps_records_history: [],
  exponential_apps_records_restore: [],
  exponential_apps_handoff: [],
  exponential_apps_records_list: [],
  exponential_apps_records_upsert: [],
  exponential_apps_get: [],
  exponential_apps_list: [],
  exponential_apps_upsert: [],
  exponential_agents_list: [`list`, `agent`],
  // EXP-1657
  exponential_agents_get: [`agent`],
  // #FEED-195
  exponential_agents_create: [`agent`],
  exponential_agents_update: [`agent`],
  exponential_agents_delete: [],
  exponential_events_emit: [],
  exponential_events_list: [`list`, `event`],
  exponential_attachments_delete: [],
  exponential_attachments_get: [`attachment`],
  exponential_attachments_list: [`list`, `attachment`, `issue`],
  exponential_attachments_upload: [`attachment`],
  exponential_boards_create: [`board`],
  exponential_boards_delete: [],
  exponential_boards_archive: [],
  exponential_boards_unarchive: [],
  exponential_boards_get: [`board`],
  // #EXP-2583
  exponential_boards_flow: [],
  exponential_boards_list: [`list`, `board`],
  exponential_boards_set_repository: [`board`],
  exponential_boards_update: [`board`],
  exponential_comments_create: [`comment`, `issue`],
  exponential_comments_delete: [],
  exponential_comments_list: [`list`, `comment`, `issue`],
  exponential_comments_update: [`comment`, `issue`],
  exponential_devices_account_login: [],
  exponential_devices_list: [`list`, `device`],
  exponential_devices_share: [],
  exponential_devices_unshare: [],
  exponential_devices_runner: [],
  // #EXP-2363
  exponential_devices_cloud: [],
  exponential_devices_cloud_create: [],
  exponential_devices_cloud_suspend: [],
  exponential_devices_cloud_restart: [],
  exponential_devices_cloud_reset: [],
  exponential_devices_cloud_delete: [],
  // #FEED-295
  exponential_transfers_send: [],
  exponential_transfers_list: [],
  exponential_transfers_status: [],
  exponential_transfers_cancel: [],
  // #EXP-2328
  exponential_design_systems_list: [],
  exponential_design_systems_get: [],
  exponential_design_systems_render_draft: [],
  exponential_design_systems_export: [],
  exponential_design_systems_create: [],
  exponential_design_systems_update: [],
  exponential_design_systems_publish: [],
  exponential_design_systems_set_default: [],
  exponential_people_invites_create: [`invite`],
  exponential_people_invites_list: [`list`, `invite`],
  exponential_people_invites_revoke: [],
  exponential_issues_labels_add: [`issue`, `label`],
  exponential_issues_labels_remove: [`issue`, `label`],
  exponential_issues_relations_add: [`issue`, `issue`],
  exponential_issues_relations_remove: [`issue`, `issue`],
  exponential_issues_activity: [`issue`],
  exponential_issues_create: [`issue`],
  exponential_issues_delete: [],
  exponential_issues_restore: [`issue`],
  exponential_issues_trash: [`list`, `issue`],
  exponential_issues_get: [`issue`],
  exponential_issues_list: [`list`, `issue`],
  exponential_issues_show: [`list`, `issue`],
  exponential_issues_subscribe: [`issue`],
  exponential_issues_unsubscribe: [`issue`],
  exponential_issues_unlink: [`session`, `issue`],
  exponential_issues_update: [`issue`],
  exponential_issues_move: [`issue`],
  exponential_issues_update_status: [`issue`, `status`],
  exponential_labels_create: [`label`],
  exponential_labels_delete: [],
  exponential_labels_get: [`label`],
  exponential_labels_list: [`list`, `label`],
  exponential_labels_update: [`label`],
  exponential_mcp_servers_create: [],
  exponential_mcp_servers_list: [],
  exponential_mcp_servers_delete: [],
  // #EXP-2680
  exponential_mcp_servers_events: [],
  exponential_mcp_servers_subscribe: [],
  exponential_mcp_servers_unsubscribe: [],
  exponential_people_add: [`member`],
  exponential_people_list: [`list`, `member`],
  exponential_notifications_list: [`list`, `notification`],
  exponential_notifications_mark_read: [],
  exponential_notifications_push: [],
  exponential_session_self_report_bug: [`issue`],
  exponential_repositories_create: [`repository`],
  exponential_repositories_configure_ci: [],
  exponential_repositories_runs: [],
  exponential_repositories_run_log: [],
  exponential_repositories_rerun: [],
  exponential_repositories_cancel_run: [],
  exponential_repositories_run_first: [`issue`],
  exponential_repositories_restore: [],
  exponential_repositories_sync: [],
  exponential_repositories_rename: [],
  exponential_repositories_credentials: [],
  exponential_repositories_list: [`list`, `repository`],
  exponential_session_self_compact: [],
  exponential_session_self_quiet: [],
  exponential_show: [],
  exponential_sessions_configure: [`session`],
  exponential_sessions_escalate: [`session`],
  exponential_sessions_end: [],
  exponential_sessions_list: [`list`, `session`],
  exponential_sessions_history: [],
  exponential_session_self_suggest: [],
  exponential_statuses_create: [`status`],
  exponential_statuses_delete: [],
  exponential_statuses_list: [`list`, `status`],
  exponential_statuses_update: [`status`],
  exponential_teams_create: [`team`],
  exponential_teams_get: [`team`],
  exponential_teams_list: [`list`, `team`],
  exponential_teams_update: [`team`],
  exponential_prompts_create: [`prompt`],
  exponential_prompts_delete: [],
  exponential_prompts_get: [`prompt`],
  exponential_prompts_update: [`prompt`],
  exponential_prompts_list: [`list`, `prompt`],
  // EXP-1663: skills answer plain JSON (no skill chip).
  exponential_skills_create: [],
  exponential_skills_delete: [],
  exponential_skills_get: [],
  exponential_skills_list: [],
  exponential_skills_update: [],
  exponential_pr_close: [`issue`],
  exponential_pr_files: [`issue`],
  exponential_pr_get: [`issue`],
  exponential_pr_merge: [`issue`],
  exponential_pr_open: [`issue`, `issue`],
  exponential_pr_retarget: [`issue`],
  exponential_pr_unlink: [`issue`],
  exponential_pr_update: [`issue`],
  exponential_sessions_get: [`session`],
  exponential_sessions_link: [`session`, `issue`],
  exponential_sessions_send: [`session`],
  exponential_sessions_unlink: [`session`, `issue`],
}

/** The kinds a contract spec (`kind@path …`) names, in order. */
function specKinds(refs: string): string[] {
  return refs
    .split(/\s+/)
    .filter(Boolean)
    .flatMap((term) => {
      const head = term.slice(0, term.indexOf(`@`))
      return head.startsWith(`list:`) ? [`list`, head.slice(5)] : [head]
    })
}

describe(`toolResultPreview covers the whole tool surface (EXP-988/EXP-920)`, () => {
  it(`lists every registered tool, and nothing else`, () => {
    expect(Object.keys(PREVIEW_KINDS).sort()).toEqual(registeredToolNames())
  })

  it(`names only contract ref kinds`, () => {
    for (const [name, kinds] of Object.entries(PREVIEW_KINDS)) {
      for (const kind of kinds) {
        expect(entityRefKinds, `${name}: ${kind}`).toContain(kind)
      }
    }
  })
})

describe(`toolResultPreview (EXP-920)`, () => {
  it(`maps every registered tool in the contract spec table, and nothing else`, () => {
    // EXP-1657: + the retired team_config rows, kept so old transcripts preview.
    expect(contract.expToolPreview.tools.map((tool) => `${contract.expToolDisplay.prefix}${tool.name}`).sort()).toEqual(
      [...registeredToolNames(), ...Object.keys(RETIRED_ROW_ALIASES).map((row) => `exponential_${row}`)].sort()
    )
  })

  it(`PREVIEW_KINDS is the kinds of the contract spec, tool by tool`, () => {
    for (const tool of contract.expToolPreview.tools) {
      const live = RETIRED_ROW_ALIASES[tool.name] ?? tool.name
      const name = `${contract.expToolDisplay.prefix}${tool.name}`
      expect(specKinds(tool.refs), name).toEqual(PREVIEW_KINDS[`${contract.expToolDisplay.prefix}${live}`])
    }
  })

  it(`yields the fixture's refs for every case (locked ×2 with the engine)`, () => {
    expect(fixture.cases.length).toBeGreaterThan(40)
    for (const testCase of fixture.cases) {
      expect(
        toolResultPreview(testCase.tool, testCase.result, testCase.input),
        testCase.name
      ).toEqual(testCase.refs)
    }
  })

  it(`every fixture ref is well-formed: a contract kind, a non-empty id, strings within textMax, count only on lists`, () => {
    for (const testCase of fixture.cases) {
      for (const ref of testCase.refs as EntityRef[]) {
        expect(entityRefKinds, testCase.name).toContain(ref.kind)
        expect(ref.id.length, testCase.name).toBeGreaterThan(0)
        for (const text of [ref.id, ref.identifier, ref.title]) {
          if (text !== undefined) {
            expect(Array.from(text).length, testCase.name).toBeLessThanOrEqual(
              contract.expToolPreview.textMax
            )
          }
        }
        if (ref.kind === `list`) {
          expect(ref.count, testCase.name).toBeTypeOf(`number`)
          expect(entityRefKinds, testCase.name).toContain(ref.id)
        } else {
          expect(ref.count, testCase.name).toBeUndefined()
        }
      }
      expect(testCase.refs.length).toBeLessThanOrEqual(contract.expToolPreview.maxRefs)
    }
  })

  it(`returns [] for an error result and for an unknown tool`, () => {
    expect(
      toolResultPreview(`exponential_issues_create`, {
        isError: true,
        content: [{ type: `text`, text: `nope` }],
      })
    ).toEqual([])
    expect(toolResultPreview(`Read`, { id: `x` })).toEqual([])
    expect(toolResultPreview(`exponential_issues_create`, null)).toEqual([])
  })

  it(`EXP-1458: a sealed envelope is never a ref's display text (nor cut short)`, () => {
    const sealed = `exp-sealed:v1:1:${`A`.repeat(200)}`
    expect(toolResultPreview(`exponential_issues_get`, { id: `i-1`, title: sealed, body: sealed })).toEqual([
      { kind: `issue`, id: `i-1` },
    ])
  })

  it(`reads the adapter-namespaced name like the bare one`, () => {
    const result = { id: `i-1`, identifier: `EXP-1`, title: `x` }
    expect(toolResultPreview(`mcp__exponential__exponential_issues_get`, result)).toEqual(
      toolResultPreview(`exponential_issues_get`, result)
    )
  })

  it(`gives a list ref the plural noun and the member kind as id`, () => {
    expect(listRefNoun(`status`)).toBe(`statuses`)
    expect(listRefNoun(`repository`)).toBe(`repositories`)
    expect(listRefNoun(`issue`)).toBe(`issues`)
    const [list] = toolResultPreview(`exponential_team_config_labels_list`, [{ id: `l`, name: `bug` }])
    expect(list).toEqual({ kind: `list`, id: `label`, title: `labels`, count: 1 })
    // EXP-1657: the live row previews the same as its retired alias.
    expect(toolResultPreview(`exponential_labels_list`, [{ id: `l`, name: `bug` }])[0]).toEqual(list)
  })
})
