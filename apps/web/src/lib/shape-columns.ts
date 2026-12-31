// The ONE home of every shape proxy's column allowlist (#EXP-2409). Each
// proxy in routes/api/shapes/ imports its list from here,
// `SHAPE_COLUMNS` maps table → list for the rows manifest
// (scripts/rows-manifest.ts → packages/domain-contract/fixtures/rows.json),
// and `shape-columns.test.ts` checks every name against the schema. Keep this
// module pure (no imports): the manifest generator loads it outside the app.

// `agents` — routes/api/shapes/agents.ts
export const AGENT_COLUMNS = [
  `id`,
  `team_id`,
  `name`,
  `icon`,
  `color`,
  `triggers`,
  // #EXP-1730: the runner defaults as one object (#EXP-2715: the legacy
  // device_id/cli/account/model columns left the shape; floors decode them optional).
  `defaults`,
  // #EXP-1656: the skills every run of the agent starts with.
  `skill_ids`,
  // #EXP-1793: the team MCP servers every run of the agent starts with.
  `mcp_server_ids`,
  // #EXP-1847: the agent's own voice (language, clip, transcript, wake phrase).
  `voice`,
  `owner_id`,
  `sort_order`,
  // S-3: assistant | agent. An Assistant LISTS for its owner only (the
  // clients filter on `visibleAgent`), but every member keeps the row: the
  // issue actor, an existing assignee and a shared session tree name it.
  `role`,
  // #EXP-1383: when the instructions last changed (chats.json `agentHint`).
  `instructions_updated_at`,
  // #EXP-1990: a team agent's group chat root (agent-settings.json `groupChat`).
  `group_chat_id`,
  `created_at`,
  `updated_at`,
]

// `app_records` — routes/api/shapes/app-records.ts
export const APP_RECORD_COLUMNS = [
  `id`,
  `app_id`,
  `team_id`,
  `kind`,
  `data`,
  `created_by`,
  // VAPP-187: whose record it is + the last writer (ownership).
  `author_id`,
  `updated_by`,
  // VAPP-229: the app whose tool created it ("via <app>", via-app.json).
  `via_app_id`,
  // VAPP-241: the public link that created it (app-share.json: reads Guest).
  `share_name`,
  `created_at`,
  `updated_at`,
]

// `app_versions` — routes/api/shapes/app-versions.ts
export const APP_VERSION_COLUMNS = [
  `id`,
  `app_id`,
  `team_id`,
  `number`,
  `note`,
  `session_id`,
  `created_by`,
  `created_at`,
  // eApps R8 (#VAPP-233): the record sweep's progress (apps.json `migrationCases`).
  `migration_state`,
  `migration_total`,
  `migration_done`,
  `migration_error`,
]

// `apps` — routes/api/shapes/apps.ts
export const APP_COLUMNS = [
  `id`,
  `team_id`,
  `slug`,
  `name`,
  `icon`,
  `color`,
  `description`,
  `package`,
  `head_version`,
  `published_version`,
  `draft_package`,
  `created_by`,
  `granted_tools`,
  // #EXP-1730 phase A: the app's agent (NULL = standalone).
  `agent_id`,
  // #VAPP-324: the format 7 envelopes (published, head while ahead) and the
  // published one's content address: what format 7 hosts read.
  `express`,
  `express_draft`,
  `express_hash`,
  `deleted_at`,
  `created_at`,
  `updated_at`,
]

// `attachments` — routes/api/shapes/attachments.ts
export const ATTACHMENT_COLUMNS = [
  `id`,
  `team_id`,
  `issue_id`,
  `board_id`,
  `comment_id`,
  `uploader_id`,
  `filename`,
  `content_type`,
  `size_bytes`,
  `storage_key`,
  `url`,
  `width`,
  `height`,
  // EXP-824: inline media. Clients render a player for `video/*` rows with
  // the duration chip and `?poster=1` when `poster_storage_key` is set.
  `duration_ms`,
  `poster_storage_key`,
  // EXP-1247: a FILE/paperclip upload lists in Files even when it is an image.
  `as_file`,
  // #EXP-1730 phase A: a result's session.
  `session_id`,
  `created_at`,
  `updated_at`,
]

// `boards` — routes/api/shapes/boards.ts
export const BOARD_COLUMNS = [
  `id`,
  `team_id`,
  `name`,
  `slug`,
  `prefix`,
  // #EXP-2767 (renames.json) — the slugs and prefixes the board went by
  // before: old `/boards/<slug>` links and `<PREFIX>-<n>` refs resolve.
  `previous_slugs`,
  `previous_prefixes`,
  `color`,
  `icon`,
  `repository_id`,
  `default_branch`,
  `sort_order`,
  `deleted_at`,
  `created_at`,
  `updated_at`,
]

// `ci_jobs` — routes/api/shapes/ci-jobs.ts
export const CI_JOB_COLUMNS = [
  `id`,
  `team_id`,
  `run_id`,
  `key`,
  `check`,
  `position`,
  `runs_on`,
  `needs`,
  `matrix`,
  `timeout_min`,
  `status`,
  `conclusion`,
  `reason`,
  `runner_device_id`,
  `steps`,
  `log_key`,
  `log_bytes`,
  `queued_at`,
  `started_at`,
  `completed_at`,
  // #EXP-2172: a GitHub Actions job (its log is read from GitHub on demand).
  `provider`,
  `external_id`,
  `external_url`,
  // #EXP-2512: why a queued job waits (a runner declined it; `held_device_id` stays server-only).
  `held_by`,
  `held_reason`,
  `created_at`,
  `updated_at`,
]

// `ci_runs` — routes/api/shapes/ci-runs.ts
export const CI_RUN_COLUMNS = [
  `id`,
  `team_id`,
  `repository_id`,
  `number`,
  `name`,
  `sha`,
  `ref`,
  `trigger`,
  `pull_request_id`,
  `state`,
  `error`,
  `rerun_of`,
  `created_by_user_id`,
  `started_at`,
  `completed_at`,
  // #EXP-2172: our runs and GitHub Actions runs in one list.
  `provider`,
  `external_id`,
  `external_url`,
  `external_attempt`,
  `external_access`,
  `title`,
  // #EXP-2214: the merge queue run it tests.
  `merge_train_id`,
  // #EXP-2724: the stored outcome (success | failure | cancelled; null while pending).
  `conclusion`,
  `created_at`,
  `updated_at`,
]

// `cloud_devices` — routes/api/shapes/cloud-devices.ts
export const CLOUD_DEVICE_COLUMNS = [
  `id`,
  `user_id`,
  `device_row_id`,
  `tier`,
  `state`,
  `queued`,
  `step`,
  `starter_repository_id`,
  `image_version`,
  `period_start`,
  `active_seconds`,
  `egress_bytes`,
  `disk_bytes`,
  `last_active_at`,
  `created_at`,
  `updated_at`,
] as const

// `comments` — routes/api/shapes/comments.ts
export const COMMENT_COLUMNS = [
  `id`,
  `issue_id`,
  `team_id`,
  `board_id`,
  `author_id`,
  `parent_id`,
  `source`,
  `audience`,
  `body`,
  `edited_at`,
  // #EXP-1383: the agent whose session wrote it (author_id = its member).
  `author_agent_id`,
  `via_app_id`,
  `created_at`,
  `updated_at`,
]

// `composer_drafts` — routes/api/shapes/composer-drafts.ts
export const COMPOSER_DRAFT_COLUMNS = [
  `id`,
  `user_id`,
  `team_id`,
  `key`,
  `text`,
  `state`,
  `created_at`,
  `updated_at`,
] as const

// `conversations` — routes/api/shapes/conversations.ts
export const CONVERSATION_COLUMNS = [
  `id`,
  `team_id`,
  `kind`,
  `session_id`,
  `title`,
  // #EXP-1380: the list's digest of the messages (trigger-written).
  `digest`,
  `created_at`,
  `updated_at`,
]

// `design_system_defaults` — routes/api/shapes/design-system-defaults.ts
export const DESIGN_SYSTEM_DEFAULT_COLUMNS = [
  `id`,
  `team_id`,
  `repository_id`,
  `state`,
  `design_system_id`,
  `version_id`,
  `set_by_id`,
  `created_at`,
  `updated_at`,
] as const

// `design_system_versions` — routes/api/shapes/design-system-versions.ts
export const DESIGN_SYSTEM_VERSION_COLUMNS = [
  `id`,
  `design_system_id`,
  `team_id`,
  `number`,
  `note`,
  `published_by_id`,
  `created_at`,
] as const

// `design_systems` — routes/api/shapes/design-systems.ts
export const DESIGN_SYSTEM_COLUMNS = [
  `id`,
  `team_id`,
  `name`,
  `description`,
  `draft`,
  `revision`,
  `published_version`,
  `created_by_id`,
  `updated_by_id`,
  `created_at`,
  `updated_at`,
] as const

// `device_worktrees` — routes/api/shapes/device-worktrees.ts
export const DEVICE_WORKTREE_COLUMNS = [
  `id`,
  `device_row_id`,
  `repo_full_name`,
  `branch`,
  `issue_identifier`,
  `agents`,
  `dirty`,
  `busy`,
  `reported_at`,
  `created_at`,
  `updated_at`,
]

// `devices` — routes/api/shapes/devices.ts
export const DEVICE_COLUMNS = [
  `id`,
  `user_id`,
  `device_id`,
  `label`,
  `kind`,
  `platform`,
  // EXP-924: the owner-picked display icon (NULL = the kind default).
  `icon`,
  `version`,
  `agents`,
  `caps`,
  `unauthed_agents`,
  // EXP-749: the ACP-ready subset of `agents` (NULL = assume all).
  `acp_agents`,
  `launch_defaults`,
  `launch_defaults_updated_at`,
  `agent_accounts`,
  `agent_usage`,
  `agent_usage_at`,
  // EXP-1196: the device's readiness report (NULL = not reported yet).
  `doctor`,
  // #EXP-2248: the local models report (device-models.json).
  `models`,
  `active_sessions`,
  `last_seen_at`,
  // FEED-33: uuid[] — every team the server is shared with (`{}` = private).
  `shared_team_ids`,
  // #EXP-2161 (member-space.json): the opt-in per team; a space row's host
  // and team (set = a space: clients never list it as a device).
  `assistant_team_ids`,
  `space_host_id`,
  `space_team_id`,
  `is_default`,
  `update_requested_at`,
  // #EXP-2873 (devices-list.json `signedOut`): when its sign-in was ended.
  `signed_out`,
  // #EXP-1617: the CI runner settings (NULL = not a runner).
  `runner`,
  // #EXP-2305 (device-sharing.json): the teams whose CI runs here.
  `runner_team_ids`,
  // #EXP-2231 (device-sandbox.json): the sandbox and the owner's host
  // allowlist sync; `sandbox_decided_at` stays server-only behind the list.
  `sandbox`,
  `sandbox_hosts`,
  `created_at`,
  `updated_at`,
]

// `events` — routes/api/shapes/events.ts
export const EVENT_COLUMNS = [
  `id`,
  `team_id`,
  `name`,
  `payload`,
  `emitted_by`,
  `session_id`,
  `user_id`,
  `created_at`,
]

// `issue_drafts` — routes/api/shapes/issue-drafts.ts
export const ISSUE_DRAFT_COLUMNS = [
  `id`,
  `user_id`,
  `team_id`,
  `board_id`,
  `title`,
  `description`,
  `status_id`,
  `priority`,
  `assignee_id`,
  // #EXP-1383: an agent assignee (exclusive with assignee_id).
  `assignee_agent_id`,
  `label_ids`,
  `due_date`,
  `session_id`,
  `created_at`,
  `updated_at`,
] as const

// `issue_events` — routes/api/shapes/issue-events.ts
export const ISSUE_EVENT_COLUMNS = [
  `id`,
  `issue_id`,
  `team_id`,
  `board_id`,
  `actor_user_id`,
  // #EXP-1383: the agent whose session acted (actor_user_id = its member).
  `actor_agent_id`,
  `type`,
  `payload`,
  `created_at`,
  `updated_at`,
]

// `issue_labels` — routes/api/shapes/issue-labels.ts
export const ISSUE_LABEL_COLUMNS = [`issue_id`, `label_id`, `team_id`, `board_id`]

// `issue_relations` — routes/api/shapes/issue-relations.ts
export const ISSUE_RELATION_COLUMNS = [
  `id`,
  `issue_id`,
  `related_issue_id`,
  `type`,
  `source`,
  `team_id`,
  `board_id`,
  `created_at`,
  `updated_at`,
]

// `issue_statuses` — routes/api/shapes/issue-statuses.ts
export const ISSUE_STATUS_COLUMNS = [
  `id`,
  `team_id`,
  `category`,
  `name`,
  `color`,
  `sort_order`,
  `builtin_key`,
  `created_at`,
  `updated_at`,
]

// `issue_subscribers` — routes/api/shapes/issue-subscribers.ts
export const ISSUE_SUBSCRIBER_COLUMNS = [
  `id`,
  `issue_id`,
  `user_id`,
  `team_id`,
  `source`,
  `unsubscribed`,
  `created_at`,
  `updated_at`,
]

// `issues` — routes/api/shapes/issues.ts
export const ISSUE_COLUMNS = [
  `id`,
  `board_id`,
  `number`,
  `identifier`,
  `title`,
  `description`,
  `status`,
  // EXP-314: the precise per-team status row (issue_statuses); `status`
  // stays the builtin anchor old clients render. Appended column = one-time
  // benign shape-identity rotation (full resync), NO CLIENT_MIN_VERSION bump
  // — old native builds drop unknown columns safely (actions `icon`
  // precedent).
  `status_id`,
  `priority`,
  `assignee_id`,
  `creator_id`,
  `source`,
  `due_date`,
  `sort_order`,
  `completed_at`,
  `duplicate_of_id`,
  // EXP-630: story points (nullable integer). Appended = one benign
  // shape-identity rotation; old native builds drop it.
  `estimate`,
  // EXP-1231: the draft this issue was created from — an open draft page on
  // another client lands on this issue instead of resurrecting the row.
  // Appended = one benign rotation; old native builds drop it.
  `draft_id`,
  // #EXP-1383: an agent assignee (exclusive with assignee_id) and the agent
  // whose session created it. Appended = one benign rotation.
  `assignee_agent_id`,
  `creator_agent_id`,
  // VAPP-229: the app that created it ("via <app>", via-app.json).
  `via_app_id`,
  `created_at`,
  `updated_at`,
]

// `labels` — routes/api/shapes/labels.ts
export const LABEL_COLUMNS = [
  `id`,
  `team_id`,
  `name`,
  `color`,
  `sort_order`,
  `created_at`,
  `updated_at`,
]

// `merge_train_events` — routes/api/shapes/merge-train-events.ts
export const MERGE_TRAIN_EVENT_COLUMNS = [
  `id`,
  `team_id`,
  `repository_id`,
  `pull_request_id`,
  `merge_train_id`,
  `kind`,
  `base`,
  `attempt`,
  `reason`,
  `checks`,
  `ci_job_id`,
  `job_url`,
  `files`,
  `sha`,
  `by_user_id`,
  `created_at`,
]

// `merge_trains` — routes/api/shapes/merge-trains.ts
export const MERGE_TRAIN_COLUMNS = [
  `id`,
  `team_id`,
  `repository_id`,
  `base`,
  `base_sha`,
  `units`,
  `state`,
  `attempt`,
  `bisect_of`,
  `pending`,
  `untested`,
  `tested_sha`,
  `finished_at`,
  `created_at`,
  `updated_at`,
]

// `messages` — routes/api/shapes/messages.ts
export const MESSAGE_COLUMNS = [
  `id`,
  // NEW-3: the conversation the row lives in (NEW-8: its only key).
  `conversation_id`,
  // #EXP-1730 phase A: the row's session (trigger-kept beside conversation_id).
  `session_id`,
  `root_id`,
  `team_id`,
  `author_kind`,
  `author_id`,
  // EXP-1323: the session that posted it (a child's report or question).
  `author_session_id`,
  `body`,
  `card`,
  // EXP-1458: the attachments a (possibly sealed) message carries.
  `attachment_ids`,
  // #EXP-1584: the forwarded issues' section the device hands the agent.
  `issue_brief`,
  // How many issues it forwards (the device fetches them at pick-up).
  `forwarded_issue_count`,
  // #ARC-66: where a person's message was spoken (`arc`).
  `via`,
  `answered_at`,
  `consumed_at`,
  `delivered_at`,
  `created_at`,
  `updated_at`,
]

// `notifications` — routes/api/shapes/notifications.ts
export const NOTIFICATION_COLUMNS = [
  `id`,
  `user_id`,
  `issue_id`,
  `team_id`,
  `session_id`,
  `device_id`,
  `app_id`,
  `app_screen`,
  `app_params`,
  `app_actions`,
  `type`,
  `title`,
  `body`,
  `read_at`,
  `pushed_at`,
  `created_at`,
  `updated_at`,
]

// `prompts` — routes/api/shapes/prompts.ts
export const PROMPT_COLUMNS = [
  `id`,
  `team_id`,
  `name`,
  `icon`,
  `sort_order`,
  `created_at`,
  `updated_at`,
]

// `pull_request_checks` — routes/api/shapes/pull-request-checks.ts
export const PULL_REQUEST_CHECK_COLUMNS = [
  `id`,
  `team_id`,
  `pull_request_id`,
  `head_sha`,
  `name`,
  `status`,
  `conclusion`,
  `required`,
  `started_at`,
  `completed_at`,
  `details_url`,
  `created_at`,
  `updated_at`,
]

// `pull_request_issues` — routes/api/shapes/pull-request-issues.ts
export const PULL_REQUEST_ISSUE_COLUMNS = [
  `id`,
  `pull_request_id`,
  `issue_id`,
  `team_id`,
  `created_at`,
  `updated_at`,
]

// `pull_requests` — routes/api/shapes/pull-requests.ts
export const PULL_REQUEST_COLUMNS = [
  `id`,
  `team_id`,
  `root_session_id`,
  `session_id`,
  `repository_id`,
  `number`,
  `url`,
  `title`,
  `head`,
  `base`,
  `base_pull_request_id`,
  `state`,
  `merged_at`,
  // EXP-1610: the aggregate CI state (contract prChecksState).
  `checks_state`,
  // EXP-1709 (merge-train.json STATE): the train's state of the PR, what it
  // still waits for, bounces, the hold reason, the 24 h clock, Merge now,
  // the queue position and the testing run (`Testing with N`). Server-only:
  // `merge_ready_at`, `merge_approved_at`, `merge_approved_head`,
  // `merge_approved_parent_head`, `merge_with_stack`,
  // `merge_base_changed_at`, `merge_now_by`, `merge_now_red`.
  `merge_state`,
  `merge_wait`,
  `merge_attempts`,
  `merge_hold`,
  `merge_queued_since`,
  `merge_now`,
  `merge_position`,
  `merge_train_id`,
  // #EXP-2994 (pr-checks.json FIRST): since when its checks go first, by whom.
  `checks_first_at`,
  `checks_first_by`,
  `created_at`,
  `updated_at`,
]

// `repositories` — routes/api/shapes/repositories.ts
export const REPOSITORY_COLUMNS = [
  `id`,
  `team_id`,
  `provider`,
  `full_name`,
  `slug`,
  `description`,
  `sync`,
  `default_branch`,
  `default_branch_override`,
  `private`,
  `inaccessible_at`,
  `shared_by_user_id`,
  `sort_order`,
  `created_at`,
  `updated_at`,
] as const

// `session_issues` — routes/api/shapes/session-issues.ts
export const SESSION_ISSUE_COLUMNS = [
  `id`,
  `session_id`,
  `issue_id`,
  `team_id`,
  `source`,
  `added_by`,
  `added_by_session_id`,
  `sort_order`,
  `created_at`,
  `updated_at`,
]

// `session_reads` — routes/api/shapes/session-reads.ts
export const SESSION_READ_COLUMNS = [
  `id`,
  `user_id`,
  `session_id`,
  `read_at`,
  `archived_at`,
  `created_at`,
  `updated_at`,
]

// `sessions` — routes/api/shapes/sessions.ts
export const SESSION_COLUMNS = [
  `id`,
  `team_id`,
  `parent_id`,
  `root_id`,
  `depth`,
  `agent_id`,
  `app_id`,
  `user_id`,
  `device_id`,
  `cli`,
  `account`,
  `model`,
  `effort`,
  `computer_use`,
  // EXP-1583: the daemon reads it at launch.
  `subagent_model`,
  `repository_id`,
  `branch`,
  `status`,
  `busy`,
  `background`,
  `needs_input`,
  `blocked`,
  `started_at`,
  `last_turn_at`,
  `ended_at`,
  `shared`,
  `title`,
  `guide`,
  // #EXP-1383: when the device last fetched the brief (`sessions.brief`).
  `agent_instructions_at`,
  // #EXP-1383: the agent whose session started this root.
  `started_by_agent_id`,
  // EXP-1458: the tree key (roots) and the sealed title (sealed-content.json).
  `seal_public_key`,
  `seal_epoch`,
  // #FEED-177: a private turn's rotation flag (the holders rotate).
  `seal_rotate_epoch`,
  `sealed_title`,
  // #EDE-97: an outside-MCP tree stays in clear for life (writers read it).
  `clear_tree`,
  // #EXP-1730 phase A: the list digest (mirrored from conversations).
  `digest`,
  // #EXP-1720: the Assistant conversation root's Teams pick (null = all).
  `scope_team_ids`,
  // #EXP-1961: a call session's call (the call card, phase 4).
  `voice_call`,
  // VAPP-229: the app that started it ("via <app>", via-app.json; NOT
  // `app_id`, an editor session's app).
  `via_app_id`,
  // #EXP-1731: non-null = a CLI subagent row the device writes (subagents.json).
  `subagent_key`,
  // #NEW-49: what it waits on ("Waiting on …"), the projection of its server-only `session_watches`.
  `watching`,
  // #EXP-2231 (device-sandbox.json): runs in its device's sandbox (decided at start).
  `sandboxed`,
  `created_at`,
  `updated_at`,
]

// `sidebar_layout` — routes/api/shapes/sidebar-layout.ts
export const SIDEBAR_LAYOUT_COLUMNS = [
  `id`,
  `user_id`,
  `team_id`,
  `section`,
  `kind`,
  `target_id`,
  `parent_id`,
  `name`,
  `sort_order`,
  `created_at`,
  `updated_at`,
] as const

// `skills` — routes/api/shapes/skills.ts
export const SKILL_COLUMNS = [
  `id`,
  `team_id`,
  `name`,
  `description`,
  `enabled_by_default`,
  // #VAPP-213: a built-in (read-only, the Built-in pill).
  `builtin`,
  `created_by_id`,
  `created_at`,
  `updated_at`,
]

// `team_invites` — routes/api/shapes/team-invites.ts
export const TEAM_INVITE_COLUMNS = [
  `id`,
  `team_id`,
  `invited_by_id`,
  `role`,
  `email`,
  // EXP-630: the placeholder member the invite created — member
  // lists badge that row "invited, not joined" while unaccepted.
  `placeholder_user_id`,
  `accepted_at`,
  // EXP-1076: NULL = a roster row nobody was ever invited (the Linear
  // import) — member lists read "Not invited" and offer a first send,
  // never "Invite expired".
  `sent_at`,
  `expires_at`,
  `created_at`,
  `updated_at`,
]

// `team_members` — routes/api/shapes/team-members.ts
export const TEAM_MEMBER_COLUMNS = [
  `id`,
  `team_id`,
  `user_id`,
  `role`,
  `created_at`,
  `updated_at`,
]

// `teams` — routes/api/shapes/teams.ts
export const TEAM_COLUMNS = [
  `id`,
  `name`,
  `slug`,
  // #EXP-2516 — the slugs the team went by before: every client's slug →
  // team lookup (deep links, in-app links) falls back to them.
  `previous_slugs`,
  `icon_url`,
  // EXP-319 — PR automation targets: NULL status_id = builtin default,
  // *_automation=false = "do nothing". Synced so clients can render the
  // automation setting/hint.
  `pr_opened_status_id`,
  `pr_opened_automation`,
  `pr_merged_status_id`,
  `pr_merged_automation`,
  // EXP-711 — merge-ends-sessions toggle (default true).
  `end_sessions_on_merge`,
  // EXP-1105 — yolo mode (auto-merge + hidden Reviews, default false).
  `yolo_mode`,
  // EXP-1709 — the merge train's mode (auto | approval), replaces yolo_mode.
  `merge_mode`,
  // EXP-630 — the estimate scale (`none` = off).
  `estimation_type`,
  // VAPP-201 — the team time zone app hosts read dates in (NULL = the device's).
  `time_zone`,
  // #EXP-1730 phase A: the team's lead Assistant.
  `lead_assistant_id`,
  `created_at`,
  `updated_at`,
]

// `users` — routes/api/shapes/users.ts
export const USER_COLUMNS = [`id`, `name`, `email`, `image`, `created_at`, `updated_at`]

/** table → the columns its shape proxy syncs. */
export const SHAPE_COLUMNS: Record<string, readonly string[]> = {
  agents: AGENT_COLUMNS,
  app_records: APP_RECORD_COLUMNS,
  app_versions: APP_VERSION_COLUMNS,
  apps: APP_COLUMNS,
  attachments: ATTACHMENT_COLUMNS,
  boards: BOARD_COLUMNS,
  ci_jobs: CI_JOB_COLUMNS,
  ci_runs: CI_RUN_COLUMNS,
  cloud_devices: CLOUD_DEVICE_COLUMNS,
  comments: COMMENT_COLUMNS,
  composer_drafts: COMPOSER_DRAFT_COLUMNS,
  conversations: CONVERSATION_COLUMNS,
  design_system_defaults: DESIGN_SYSTEM_DEFAULT_COLUMNS,
  design_system_versions: DESIGN_SYSTEM_VERSION_COLUMNS,
  design_systems: DESIGN_SYSTEM_COLUMNS,
  device_worktrees: DEVICE_WORKTREE_COLUMNS,
  devices: DEVICE_COLUMNS,
  events: EVENT_COLUMNS,
  issue_drafts: ISSUE_DRAFT_COLUMNS,
  issue_events: ISSUE_EVENT_COLUMNS,
  issue_labels: ISSUE_LABEL_COLUMNS,
  issue_relations: ISSUE_RELATION_COLUMNS,
  issue_statuses: ISSUE_STATUS_COLUMNS,
  issue_subscribers: ISSUE_SUBSCRIBER_COLUMNS,
  issues: ISSUE_COLUMNS,
  labels: LABEL_COLUMNS,
  merge_train_events: MERGE_TRAIN_EVENT_COLUMNS,
  merge_trains: MERGE_TRAIN_COLUMNS,
  messages: MESSAGE_COLUMNS,
  notifications: NOTIFICATION_COLUMNS,
  prompts: PROMPT_COLUMNS,
  pull_request_checks: PULL_REQUEST_CHECK_COLUMNS,
  pull_request_issues: PULL_REQUEST_ISSUE_COLUMNS,
  pull_requests: PULL_REQUEST_COLUMNS,
  repositories: REPOSITORY_COLUMNS,
  session_issues: SESSION_ISSUE_COLUMNS,
  session_reads: SESSION_READ_COLUMNS,
  sessions: SESSION_COLUMNS,
  sidebar_layout: SIDEBAR_LAYOUT_COLUMNS,
  skills: SKILL_COLUMNS,
  team_invites: TEAM_INVITE_COLUMNS,
  team_members: TEAM_MEMBER_COLUMNS,
  teams: TEAM_COLUMNS,
  users: USER_COLUMNS,
}
