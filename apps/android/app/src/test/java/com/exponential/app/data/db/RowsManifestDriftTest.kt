package com.exponential.app.data.db

import java.io.File
import kotlinx.serialization.KSerializer
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.serializer
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * #EXP-2409 (domain core P0): the Room entities' synced columns against the
 * rows manifest (`packages/domain-contract/fixtures/rows.json`, generated from
 * the shape proxies' allowlists + db-schema by `apps/web/scripts/rows-manifest.ts`).
 *
 * An entity's synced columns are its serial names (what a shape row decodes
 * into; `@JsonNames` aliases aside). Today's intended differences are listed
 * one by one with the reason, never a blanket ignore, and every listed entry
 * must still BE a difference, so a fixed drift drops out of the list. Same
 * shape as the desktop (`crates/sync/tests/rows_manifest.rs`) and iOS
 * (`RowsManifestDriftTests.swift`) tests.
 */
class RowsManifestDriftTest {
    private data class Diff(val table: String, val column: String, val reason: String)

    /** Every synced table's entity. */
    private val entities: Map<String, KSerializer<*>> = mapOf(
        "teams" to serializer<TeamEntity>(),
        "boards" to serializer<BoardEntity>(),
        "issues" to serializer<IssueEntity>(),
        "labels" to serializer<LabelEntity>(),
        "issue_statuses" to serializer<IssueStatusEntity>(),
        "issue_labels" to serializer<IssueLabelEntity>(),
        "issue_relations" to serializer<IssueRelationEntity>(),
        "users" to serializer<UserEntity>(),
        "team_members" to serializer<TeamMemberEntity>(),
        "team_invites" to serializer<TeamInviteEntity>(),
        "comments" to serializer<CommentEntity>(),
        "attachments" to serializer<AttachmentEntity>(),
        "notifications" to serializer<NotificationEntity>(),
        "issue_subscribers" to serializer<IssueSubscriberEntity>(),
        "issue_events" to serializer<IssueEventEntity>(),
        "devices" to serializer<DeviceEntity>(),
        "device_worktrees" to serializer<DeviceWorktreeEntity>(),
        "cloud_devices" to serializer<CloudDeviceEntity>(),
        "sidebar_layout" to serializer<SidebarLayoutEntity>(),
        "repositories" to serializer<RepositoryEntity>(),
        "issue_drafts" to serializer<IssueDraftEntity>(),
        "composer_drafts" to serializer<ComposerDraftEntity>(),
        "sessions" to serializer<SessionEntity>(),
        "session_issues" to serializer<SessionIssueEntity>(),
        "messages" to serializer<MessageEntity>(),
        "session_reads" to serializer<SessionReadEntity>(),
        "pull_requests" to serializer<PullRequestEntity>(),
        "pull_request_issues" to serializer<PullRequestIssueEntity>(),
        "pull_request_checks" to serializer<PullRequestCheckEntity>(),
        "ci_runs" to serializer<CiRunEntity>(),
        "ci_jobs" to serializer<CiJobEntity>(),
        "merge_trains" to serializer<MergeTrainEntity>(),
        "merge_train_events" to serializer<MergeTrainEventEntity>(),
        "agents" to serializer<AgentDefinitionEntity>(),
        "events" to serializer<EventEntity>(),
        "prompts" to serializer<PromptEntity>(),
        "skills" to serializer<SkillEntity>(),
        "design_systems" to serializer<DesignSystemEntity>(),
        "design_system_versions" to serializer<DesignSystemVersionEntity>(),
        "design_system_defaults" to serializer<DesignSystemDefaultEntity>(),
        "apps" to serializer<AppEntity>(),
        "app_versions" to serializer<AppVersionEntity>(),
        "app_records" to serializer<AppRecordEntity>(),
    )

    /** Manifest tables Android does not sync. */
    private val tablesNotSynced = listOf(
        Diff("conversations", "*", "NEW-3 legacy shape served for old builds; Android reads chats from sessions (#EXP-1730)"),
    )

    /** Columns the proxy sends that the entity does not decode. */
    private val notStored = listOf(
        Diff("attachments", "session_id", "#EXP-1730 a result's session; no Android code reads it"),
        Diff("messages", "issue_brief", "#EXP-1584 the forwarded issues' section only the device hands the agent"),
        Diff("messages", "forwarded_issue_count", "how many issues a message forwards; only the device reads it, to fetch them at pick-up"),
        Diff("messages", "via", "#ARC-66 where a message was spoken (arc); only the device reads it, to hand the agent the ARC skill"),
        Diff("notifications", "app_actions", "#VAPP-357 an app notification's actions; the phones draw them from the push (notification-actions.json)"),
        Diff("sessions", "seal_rotate_epoch", "#FEED-177 a private turn's rotation flag; phones learn due roots from sessionKeys.due, never the row (sealed-content.json rotation, #EXP-2411)"),
        Diff("sessions", "subagent_key", "#EXP-1731 a CLI subagent row the device writes; it lists like any child and the server redirects a send to its parent (subagents.json), no phone reader (#EXP-2411)"),
        Diff("sessions", "subagent_model", "EXP-1583 the daemon reads it at launch"),
        Diff("teams", "end_sessions_on_merge", "EXP-711 merge-ends-sessions toggle; not read on Android"),
        Diff("teams", "lead_assistant_id", "#EXP-1730 the team's lead Assistant; AgentSettingsViewModel re-reads it over tRPC"),
        Diff("teams", "pr_merged_automation", "EXP-319 PR automation target; not read on Android"),
        Diff("teams", "pr_merged_status_id", "EXP-319 PR automation target; not read on Android"),
        Diff("teams", "pr_opened_automation", "EXP-319 PR automation target; not read on Android"),
        Diff("teams", "pr_opened_status_id", "EXP-319 PR automation target; not read on Android"),
    )

    /** Entity columns the proxy no longer sends (decode to their default). */
    // #EXP-2710: comments.kind, issue_subscribers.email, sessions.plan_mode and
    // team_invites.token left Room at v149 (DropUnsyncedColumns).
    private val localOnly = listOf(
        Diff("agents", "account", "#EXP-2715 left the shape (the runner picks are `defaults`); the local column stays"),
        Diff("agents", "cli", "#EXP-2715 left the shape (the runner picks are `defaults`); the local column stays"),
        Diff("agents", "device_id", "#EXP-2715 left the shape (the runner picks are `defaults`); the local column stays"),
        Diff("agents", "model", "#EXP-2715 left the shape (the runner picks are `defaults`); the local column stays"),
    )

    private fun manifestJson(): String {
        val candidates = listOf(
            "../../../packages/domain-contract/fixtures/rows.json",
            "../../packages/domain-contract/fixtures/rows.json",
            "packages/domain-contract/fixtures/rows.json",
        )
        val file = candidates.map(::File).firstOrNull { it.isFile }
            ?: error("rows.json not found from ${File(".").absolutePath}")
        return file.readText()
    }

    private fun manifest(): Map<String, Set<String>> =
        Json.parseToJsonElement(manifestJson()).jsonObject.getValue("tables").jsonObject
            .mapValues { (_, table) -> table.jsonObject.getValue("columns").jsonObject.keys }

    private fun decoded(table: String): Set<String> {
        val descriptor = entities.getValue(table).descriptor
        return (0 until descriptor.elementsCount).map(descriptor::getElementName).toSet()
    }

    private fun pairs(list: List<Diff>): Set<Pair<String, String>> {
        list.forEach { assertTrue("${it.table}.${it.column} needs a reason", it.reason.isNotBlank()) }
        return list.map { it.table to it.column }.toSet()
    }

    @Test
    fun `Android syncs every manifest table but the listed ones`() {
        val manifest = manifest()
        assertEquals(
            "manifest tables without an Android entity",
            pairs(tablesNotSynced),
            (manifest.keys - entities.keys).map { it to "*" }.toSet(),
        )
        assertEquals("Android entities the manifest lacks", emptySet<String>(), entities.keys - manifest.keys)
    }

    @Test
    fun `entity columns match the manifest but the listed ones`() {
        val manifest = manifest()
        val missing = mutableSetOf<Pair<String, String>>()
        val extra = mutableSetOf<Pair<String, String>>()
        for (table in entities.keys) {
            val sent = manifest[table] ?: continue
            val read = decoded(table)
            (sent - read).forEach { missing += table to it }
            (read - sent).forEach { extra += table to it }
        }
        assertEquals("sent by the proxy, not decoded (list it with a reason, or decode it)", pairs(notStored), missing)
        assertEquals("decoded, not sent by the proxy (list it with a reason, or drop it)", pairs(localOnly), extra)
    }
}
