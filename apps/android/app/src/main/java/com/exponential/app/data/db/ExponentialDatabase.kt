package com.exponential.app.data.db

import androidx.room.AutoMigration
import androidx.room.Database
import androidx.room.DeleteColumn
import androidx.room.RoomDatabase
import androidx.room.TypeConverters
import androidx.room.migration.AutoMigrationSpec
import androidx.sqlite.db.SupportSQLiteDatabase

@Database(
    entities = [
        TeamEntity::class,
        BoardEntity::class,
        IssueEntity::class,
        LabelEntity::class,
        IssueStatusEntity::class,
        IssueLabelEntity::class,
        IssueRelationEntity::class,
        UserEntity::class,
        TeamMemberEntity::class,
        TeamInviteEntity::class,
        CommentEntity::class,
        AttachmentEntity::class,
        NotificationEntity::class,
        IssueSubscriberEntity::class,
        IssueEventEntity::class,
        DeviceEntity::class,
        DeviceWorktreeEntity::class,
        CloudDeviceEntity::class,
        SidebarLayoutEntity::class,
        RepositoryEntity::class,
        IssueDraftEntity::class,
        ComposerDraftEntity::class,
        SessionEntity::class,
        SessionIssueEntity::class,
        MessageEntity::class,
        PullRequestEntity::class,
        PullRequestIssueEntity::class,
        PullRequestCheckEntity::class,
        CiRunEntity::class,
        CiJobEntity::class,
        MergeTrainEntity::class,
        MergeTrainEventEntity::class,
        SessionReadEntity::class,
        AgentDefinitionEntity::class,
        EventEntity::class,
        PromptEntity::class,
        SkillEntity::class,
        DesignSystemEntity::class,
        DesignSystemVersionEntity::class,
        DesignSystemDefaultEntity::class,
        AppEntity::class,
        AppVersionEntity::class,
        AppRecordEntity::class,
        AppRecordOutboxEntity::class,
        OutboxEntity::class,
        ElectricOffsetEntity::class,
    ],
    // v105 (EXP-1459): sessions.seal_public_key, seal_epoch, sealed_title
    //      (sealed content). Explicit [MIGRATION_104_105] adds the nullable
    //      columns and refetches only the sessions shape. v104 is the oldest
    //      schema kept in place (Android 0.14.73-0.14.77); the history before
    //      it lives in git. Older versions fall back to destructive + resync
    //      (DatabaseHolder).
    // v106 (#VAPP-186): comments.via_app_id ("via <app>"), explicit
    //      [MIGRATION_105_106]; only the comments shape refetches.
    // v107 (#EXP-1534): notifications.device_id (agent_signed_out rows),
    //      explicit [MIGRATION_106_107]; only the notifications shape refetches.
    // v108 (#EXP-1611): pull_requests.checks_state + the pull_request_checks
    //      table (CI on a PR), explicit [MIGRATION_107_108]; only the
    //      pull_requests shape refetches (the new shape starts fresh).
    // v109 (#VAPP-187): app_records.author_id + updated_by (record
    //      ownership), explicit [MIGRATION_108_109]; only the app_records
    //      shape refetches.
    // v110 (#EXP-1661): the `skills` table + agents.skill_ids, explicit
    //      [MIGRATION_109_110]; only the agents shape refetches.
    // v111 (eApps V1, #VAPP-210): apps.published_version + draft_package,
    //      explicit [MIGRATION_110_111]; only the apps shape refetches.
    // v112 (#VAPP-213): skills.builtin, explicit [MIGRATION_111_112]; only the
    //      skills shape refetches.
    // v113 (#VAPP-201): teams.time_zone (the team time zone), explicit
    //      [MIGRATION_112_113]; only the teams shape refetches.
    // v114 (#VAPP-229): issues/sessions/app_records.via_app_id ("via <app>"),
    //      explicit [MIGRATION_113_114]; only those three shapes refetch.
    // v115 (#VAPP-235): the LOCAL `app_record_outbox` table (the offline
    //      outbox, no shape), explicit [MIGRATION_114_115]; nothing refetches.
    // v116 (#VAPP-233): `app_versions.migration_*` (the record sweep's
    //      progress), explicit [MIGRATION_115_116]; app_versions refetches.
    // v117 (#EXP-1682): messages.attachment_ids (a message's clear files),
    //      explicit [MIGRATION_116_117]; only the messages shape refetches.
    // v118 (#VAPP-241): app_records.share_name (public links), explicit
    //      [MIGRATION_117_118]; only the app_records shape refetches.
    // v119 (#EXP-1710): pull_requests.merge_* + teams.merge_mode (the merge
    //      train), explicit [MIGRATION_118_119]; only those two shapes refetch.
    // v120 (#EXP-1715): sessions.scope_team_ids (the Assistant's Teams pick),
    //      explicit [MIGRATION_119_120]; only the sessions shape refetches.
    // v121 (#EXP-1730 phase A, one tree): messages.session_id (+ index),
    //      sessions.digest, agents.defaults, apps.agent_id; the local
    //      `conversations` table is dropped (nothing reads it: messages key by
    //      session_id, the list reads sessions.digest). Explicit
    //      [MIGRATION_120_121]; the messages, sessions, agents and apps shapes
    //      refetch, the conversations offset goes.
    // v122 (#EXP-1793): agents.mcp_server_ids (the agent's MCP servers),
    //      explicit [MIGRATION_121_122]; only the agents shape refetches.
    // v123 (large chats): messages index (root_id, created_at, id) replaces
    //      (root_id), explicit [MIGRATION_122_123]; nothing refetches.
    // v124 (#FEED-219): the `composer_drafts` table (every composer's synced
    //      draft), explicit [MIGRATION_123_124]; the new shape starts fresh.
    // v125 (#EXP-1617 / #EXP-1804): devices.runner + the ci_runs and ci_jobs
    //      tables (our own CI's run page), explicit [MIGRATION_124_125]; only
    //      the devices shape refetches (the new shapes start fresh).
    // v126 (#FEED-237): messages.delivered_at (the one check) + the LOCAL
    //      `outbox` table (a person's unsent messages), explicit
    //      [MIGRATION_125_126]; only the messages shape refetches.
    // v127 (#FEED-237 FILES): outbox.pending_files (an entry's files not
    //      uploaded yet survive a restart), explicit [MIGRATION_126_127];
    //      nothing refetches.
    // v128 (#EXP-1832, sidebar-folders.json): the `sidebar_layout` table (the
    //      member's folders, read-only on phones), explicit
    //      [MIGRATION_127_128]; the new shape starts fresh.
    // v129 (#EXP-1847): agents.voice (the agent's own voice), explicit
    //      [MIGRATION_128_129]; only the agents shape refetches.
    // v130 (#NEW-49): sessions.watching (what a session waits on), explicit
    //      [MIGRATION_129_130]; only the sessions shape refetches.
    // v131 (#EDE-97): sessions.clear_tree (a tree that stays in clear),
    //      explicit [MIGRATION_130_131]; only the sessions shape refetches.
    // v132 (#EXP-1943): sessions.voice_call (a call session's call), explicit
    //      [MIGRATION_131_132]; only the sessions shape refetches.
    // v133 (#EXP-2027): a retired local table drops with its shape offset,
    //      explicit [MIGRATION_132_133]; nothing refetches.
    // v134 (#EXP-1990): agents.group_chat_id (a team agent's group chat),
    //      explicit [MIGRATION_133_134]; only the agents shape refetches.
    // v135 (#EXP-2161): devices.assistant_team_ids, space_host_id,
    //      space_team_id (member spaces), explicit [MIGRATION_134_135]; only
    //      the devices shape refetches.
    // v136 (#EXP-2171): the `repositories` table (the 34th shape), explicit
    //      [MIGRATION_135_136]; the new shape starts fresh.
    // v137 (#EXP-2172): ci_runs provider / external_* / title and ci_jobs
    //      provider / external_* (GitHub Actions runs beside ours), explicit
    //      [MIGRATION_136_137]; only the ci_runs and ci_jobs shapes refetch.
    // v138 (#EXP-2214): ci_runs.merge_train_id + the merge_trains and
    //      merge_train_events tables (the CI page's Merge queue), explicit
    //      [MIGRATION_137_138]; only the ci_runs shape refetches.
    // v139 (#EXP-2231): devices.sandbox + sandbox_hosts and
    //      sessions.sandboxed (the sandbox for shared team devices), explicit
    //      [MIGRATION_138_139]; the devices and sessions shapes refetch.
    // v140 (#EXP-2248): devices.models (the local models report), explicit
    //      [MIGRATION_139_140]; only the devices shape refetches.
    // v141 (#EXP-2329): the design_systems, design_system_versions and
    //      design_system_defaults tables (team design systems), explicit
    //      [MIGRATION_140_141]; the new shapes start fresh.
    // v142 (#VAPP-324): apps.express, express_draft, express_hash (format 7
    //      envelopes), explicit [MIGRATION_141_142]; only the apps shape refetches.
    // v143 (#EXP-2363): the `cloud_devices` table (the 36th shape), explicit
    //      [MIGRATION_142_143]; the new shape starts fresh.
    // v144 (#EXP-2430, domain core P3a): the synced entities are GENERATED
    //      from rows.json (Entities.generated.kt). No column, type or index
    //      changed (the identity hash equals v143's); the version is the first
    //      AutoMigration, Room's generated (empty) 143 -> 144. From here Room
    //      exports every version to app/schemas (committed) and a synced-table
    //      change is an AutoMigration between two exported schemas: `generate`
    //      bumps [ROOM_SCHEMA_VERSION] (rows-kotlin.json `room`) when the
    //      synced schema moves; add its AutoMigration below. Proof:
    //      RoomSchemaMigrationTest (a real v143 file upgraded in place).
    // v145 (#EXP-2372): cloud_devices.starter_repository_id (the zero-setup
    //      onboarding's starter repository), AutoMigration 144 -> 145; only
    //      the cloud_devices shape refetches ([RefetchCloudDevices]).
    // v146 (#EXP-2307 / #EXP-2504): sessions.ultracode and
    //      session_reads.story_seen_at leave the synced rows, AutoMigration
    //      145 -> 146 dropping both columns ([DropUltracodeAndStorySeenAt]);
    //      no shape refetches (the remaining columns are unchanged).
    // v147 (#EXP-2512): ci_jobs.held_by + held_reason (a runner's hold on a
    //      queued job), AutoMigration 146 -> 147; no shape refetches (a hold
    //      arrives as an update of its own).
    // v148 (#EXP-2516): teams.previous_slugs (a renamed team's old slugs, so
    //      old links still resolve), AutoMigration 147 -> 148; only the teams
    //      shape refetches ([RefetchTeams]).
    // v149 (#EXP-2710): comments.kind, issue_subscribers.email,
    //      sessions.plan_mode and team_invites.token (+ its index), local
    //      columns no shape has sent since before the floor, leave Room;
    //      AutoMigration 148 -> 149 ([DropUnsyncedColumns]); no shape refetches.
    // v150 (#EXP-2724): ci_runs.conclusion (a finished run's stored outcome,
    //      so its status needs no jobs), AutoMigration 149 -> 150; only the
    //      ci_runs shape refetches ([RefetchCiRuns]).
    // v151 (#EXP-2696): composer_drafts.state (the New composer's restorable
    //      state, jsonb as text), AutoMigration 150 -> 151; only the
    //      composer_drafts shape refetches ([RefetchComposerDrafts]).
    // v152 (#EXP-2767): boards.previous_slugs + previous_prefixes (a renamed
    //      board's old slugs and prefixes, so old links and `#OLD-n` still
    //      resolve), AutoMigration 151 -> 152; only the boards shape
    //      refetches ([RefetchBoards]).
    // v153 (#EXP-2305): devices.runner_team_ids (the CI set: the teams whose
    //      CI and eCode jobs run on the device), AutoMigration 152 -> 153;
    //      only the devices shape refetches ([RefetchDevices]).
    // v154 (#VAPP-356): notifications.app_id, app_screen and app_params (an
    //      app's own notification opens the app on its screen), AutoMigration
    //      153 -> 154; only the notifications shape refetches
    //      ([RefetchNotifications]).
    // v155 (#EXP-2873): devices.signed_out (a signed-out device says
    //      so), AutoMigration 154 -> 155; only the devices shape refetches
    //      ([RefetchDevices]).
    // v156 (#EXP-2994): pull_requests.checks_first_at + checks_first_by (its
    //      checks go first, who chose it), AutoMigration 155 -> 156; only the
    //      pull_requests shape refetches ([RefetchPullRequests]).
    version = ROOM_SCHEMA_VERSION,
    exportSchema = true,
    autoMigrations = [
        AutoMigration(from = 143, to = 144),
        AutoMigration(from = 144, to = 145, spec = RefetchCloudDevices::class),
        AutoMigration(from = 145, to = 146, spec = DropUltracodeAndStorySeenAt::class),
        AutoMigration(from = 146, to = 147),
        AutoMigration(from = 147, to = 148, spec = RefetchTeams::class),
        AutoMigration(from = 148, to = 149, spec = DropUnsyncedColumns::class),
        AutoMigration(from = 149, to = 150, spec = RefetchCiRuns::class),
        AutoMigration(from = 150, to = 151, spec = RefetchComposerDrafts::class),
        AutoMigration(from = 151, to = 152, spec = RefetchBoards::class),
        AutoMigration(from = 152, to = 153, spec = RefetchDevices::class),
        AutoMigration(from = 153, to = 154, spec = RefetchNotifications::class),
        AutoMigration(from = 154, to = 155, spec = RefetchDevices::class),
        AutoMigration(from = 155, to = 156, spec = RefetchPullRequests::class),
    ],
)
@TypeConverters(StringListConverters::class)
abstract class ExponentialDatabase : RoomDatabase() {
    abstract fun teamDao(): TeamDao
    abstract fun boardDao(): BoardDao
    abstract fun issueDao(): IssueDao
    abstract fun labelDao(): LabelDao
    abstract fun issueStatusDao(): IssueStatusDao
    abstract fun issueLabelDao(): IssueLabelDao
    abstract fun issueRelationDao(): IssueRelationDao
    abstract fun userDao(): UserDao
    abstract fun teamMemberDao(): TeamMemberDao
    abstract fun teamInviteDao(): TeamInviteDao
    abstract fun commentDao(): CommentDao
    abstract fun attachmentDao(): AttachmentDao
    abstract fun notificationDao(): NotificationDao
    abstract fun issueSubscriberDao(): IssueSubscriberDao
    abstract fun issueEventDao(): IssueEventDao
    abstract fun deviceDao(): DeviceDao
    abstract fun deviceWorktreeDao(): DeviceWorktreeDao
    abstract fun cloudDeviceDao(): CloudDeviceDao
    abstract fun sidebarLayoutDao(): SidebarLayoutDao
    abstract fun repositoryDao(): RepositoryDao
    abstract fun issueDraftDao(): IssueDraftDao
    abstract fun composerDraftDao(): ComposerDraftDao
    abstract fun sessionDao(): SessionDao
    abstract fun sessionIssueDao(): SessionIssueDao
    abstract fun messageDao(): MessageDao
    abstract fun pullRequestDao(): PullRequestDao
    abstract fun pullRequestIssueDao(): PullRequestIssueDao
    abstract fun pullRequestCheckDao(): PullRequestCheckDao
    abstract fun ciRunDao(): CiRunDao
    abstract fun ciJobDao(): CiJobDao
    abstract fun mergeTrainDao(): MergeTrainDao
    abstract fun mergeTrainEventDao(): MergeTrainEventDao
    abstract fun sessionReadDao(): SessionReadDao
    abstract fun agentDefinitionDao(): AgentDefinitionDao
    abstract fun eventDao(): EventDao
    abstract fun promptDao(): PromptDao
    abstract fun skillDao(): SkillDao
    abstract fun designSystemDao(): DesignSystemDao
    abstract fun designSystemVersionDao(): DesignSystemVersionDao
    abstract fun designSystemDefaultDao(): DesignSystemDefaultDao
    abstract fun appDao(): AppDao
    abstract fun appVersionDao(): AppVersionDao
    abstract fun appRecordDao(): AppRecordDao
    abstract fun appRecordOutboxDao(): AppRecordOutboxDao
    abstract fun outboxDao(): OutboxDao
    abstract fun electricOffsetDao(): ElectricOffsetDao
}

/** v145 (#EXP-2372): the cloud_devices shape refetches so rows re-arrive with `starter_repository_id`. */
class RefetchCloudDevices : AutoMigrationSpec {
    override fun onPostMigrate(db: SupportSQLiteDatabase) {
        db.execSQL(
            "UPDATE `electric_offsets` SET `handle` = '', `offset` = '-1', `is_live` = 0, " +
                "`needs_refetch` = 1 WHERE `shape` = 'cloud_devices'",
        )
    }
}

/** v148 (#EXP-2516): the teams shape refetches so rows re-arrive with `previous_slugs`. */
class RefetchTeams : AutoMigrationSpec {
    override fun onPostMigrate(db: SupportSQLiteDatabase) {
        db.execSQL(
            "UPDATE `electric_offsets` SET `handle` = '', `offset` = '-1', `is_live` = 0, " +
                "`needs_refetch` = 1 WHERE `shape` = 'teams'",
        )
    }
}

/** v152 (#EXP-2767): the boards shape refetches so rows re-arrive with `previous_slugs` + `previous_prefixes`. */
class RefetchBoards : AutoMigrationSpec {
    override fun onPostMigrate(db: SupportSQLiteDatabase) {
        db.execSQL(
            "UPDATE `electric_offsets` SET `handle` = '', `offset` = '-1', `is_live` = 0, " +
                "`needs_refetch` = 1 WHERE `shape` = 'boards'",
        )
    }
}

/** v154 (#VAPP-356): the notifications shape refetches so rows re-arrive with their app and screen. */
class RefetchNotifications : AutoMigrationSpec {
    override fun onPostMigrate(db: SupportSQLiteDatabase) {
        db.execSQL(
            "UPDATE `electric_offsets` SET `handle` = '', `offset` = '-1', `is_live` = 0, " +
                "`needs_refetch` = 1 WHERE `shape` = 'notifications'",
        )
    }
}

/** The devices shape refetches so rows re-arrive with `runner_team_ids` (v153, #EXP-2305) and
 *  `signed_out` (v155, #EXP-2873). */
class RefetchDevices : AutoMigrationSpec {
    override fun onPostMigrate(db: SupportSQLiteDatabase) {
        db.execSQL(
            "UPDATE `electric_offsets` SET `handle` = '', `offset` = '-1', `is_live` = 0, " +
                "`needs_refetch` = 1 WHERE `shape` = 'devices'",
        )
    }
}

/** v156 (#EXP-2994): the pull_requests shape refetches so rows re-arrive with `checks_first_at` + `checks_first_by`. */
class RefetchPullRequests : AutoMigrationSpec {
    override fun onPostMigrate(db: SupportSQLiteDatabase) {
        db.execSQL(
            "UPDATE `electric_offsets` SET `handle` = '', `offset` = '-1', `is_live` = 0, " +
                "`needs_refetch` = 1 WHERE `shape` = 'pull_requests'",
        )
    }
}

/** v150 (#EXP-2724): the ci_runs shape refetches so rows re-arrive with `conclusion`. */
class RefetchCiRuns : AutoMigrationSpec {
    override fun onPostMigrate(db: SupportSQLiteDatabase) {
        db.execSQL(
            "UPDATE `electric_offsets` SET `handle` = '', `offset` = '-1', `is_live` = 0, " +
                "`needs_refetch` = 1 WHERE `shape` = 'ci_runs'",
        )
    }
}

/** v151 (#EXP-2696): `composer_drafts.state` is new; its shape refetches so rows carry it. */
class RefetchComposerDrafts : AutoMigrationSpec {
    override fun onPostMigrate(db: SupportSQLiteDatabase) {
        db.execSQL(
            "UPDATE `electric_offsets` SET `handle` = '', `offset` = '-1', `is_live` = 0, " +
                "`needs_refetch` = 1 WHERE `shape` = 'composer_drafts'",
        )
    }
}

/** v146 (#EXP-2307 / #EXP-2504): `sessions.ultracode` and `session_reads.story_seen_at` are no longer synced. */
@DeleteColumn(tableName = "sessions", columnName = "ultracode")
@DeleteColumn(tableName = "session_reads", columnName = "story_seen_at")
class DropUltracodeAndStorySeenAt : AutoMigrationSpec

/** v149 (#EXP-2710): local columns the shapes no longer send (rows-kotlin.json `extra`, gone). */
@DeleteColumn(tableName = "comments", columnName = "kind")
@DeleteColumn(tableName = "issue_subscribers", columnName = "email")
@DeleteColumn(tableName = "sessions", columnName = "plan_mode")
@DeleteColumn(tableName = "team_invites", columnName = "token")
class DropUnsyncedColumns : AutoMigrationSpec
