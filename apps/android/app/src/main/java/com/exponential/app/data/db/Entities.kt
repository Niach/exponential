package com.exponential.app.data.db

import androidx.room.ColumnInfo
import androidx.room.Entity
import androidx.room.Index
import androidx.room.PrimaryKey
import com.exponential.app.domain.DomainContract
import com.exponential.app.domain.IssueSearch
import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.JsonNames

// Wire-format inconsistency we have to live with: Electric SQL delivers
// rows in PostgreSQL snake_case, but Drizzle queries return rows with the
// JS-side camelCase property names — and tRPC handlers forward those.
// @JsonNames lets each field accept either name on deserialization.

@Entity(tableName = "teams")
@Serializable
data class TeamEntity(
    @PrimaryKey val id: String,
    val name: String,
    val slug: String,
    @ColumnInfo(name = "icon_url") @SerialName("icon_url") @JsonNames("iconUrl") val iconUrl: String? = null,
    // (SLOP-4: the team-level support switch is gone — a widget submission
    // IS an issue, and the reporter conversation is its comments.)
    // EXP-1105: yolo mode — the team's agents merge their own PRs, so the
    // Reviews tab hides unless an open PR (= a failed auto-merge) is waiting.
    // Toggled on web + desktop only; an absent column = off.
    @ColumnInfo(name = "yolo_mode") @SerialName("yolo_mode") @JsonNames("yoloMode") val yoloMode: PgBool = false,
    // #EXP-1710 (merge-train.json MODE, [MIGRATION_118_119]): contract
    // teamMergeMode, `auto` (the train merges every ready PR) or `approval`
    // (a ready PR waits for a person's Needs approval). Replaces yolo_mode.
    @ColumnInfo(name = "merge_mode", defaultValue = "'auto'") @SerialName("merge_mode") @JsonNames("mergeMode")
    val mergeMode: String = "auto",
    // EXP-630: the team's estimate scale (contract `issueEstimation`:
    // none | exponential | fibonacci | linear | tshirt). `none` (and a row
    // without the column) = estimates OFF, so the
    // chip and the properties row hide; issues keep their point values.
    @ColumnInfo(name = "estimation_type") @SerialName("estimation_type") @JsonNames("estimationType") val estimationType: String? = null,
    // VAPP-201: the team time zone (an IANA name) app hosts read dates in;
    // null = each device's own (domain `resolveZone`).
    @ColumnInfo(name = "time_zone") @SerialName("time_zone") @JsonNames("timeZone") val timeZone: String? = null,
    @ColumnInfo(name = "created_at") @SerialName("created_at") @JsonNames("createdAt") val createdAt: String,
    @ColumnInfo(name = "updated_at") @SerialName("updated_at") @JsonNames("updatedAt") val updatedAt: String,
)

@Entity(
    tableName = "boards",
    indices = [Index("team_id")],
)
@Serializable
data class BoardEntity(
    @PrimaryKey val id: String,
    @ColumnInfo(name = "team_id") @SerialName("team_id") @JsonNames("teamId") val teamId: String,
    val name: String,
    val slug: String,
    val prefix: String,
    val color: String,
    // Curated display icon (one of contract boardIconValues) or null for
    // pre-collapse rows — the client falls back to a shape-derived glyph then.
    val icon: String? = null,
    // Nullable — a repository is optional on every board (EXP-121). Coding/PR
    // affordances gate on its PRESENCE, never on `type`. repository_id rides on
    // the existing boards shape; the repo name is resolved via the
    // `repositories` tRPC router on demand.
    @ColumnInfo(name = "repository_id") @SerialName("repository_id") @JsonNames("repositoryId") val repositoryId: String? = null,
    // EXP-712: the board's OWN branch — the base its coding-session worktrees
    // branch from and the base its PRs target. NULL = follow the backing
    // repo's (team-pin aware) default branch, so two boards on one repo can
    // develop on different branches. Only meaningful with a repository.
    @ColumnInfo(name = "default_branch") @SerialName("default_branch") @JsonNames("defaultBranch") val defaultBranch: String? = null,
    @ColumnInfo(name = "sort_order") @SerialName("sort_order") @JsonNames("sortOrder") val sortOrder: Double,
    // Soft-delete (trash) marker — part of the boards shape contract. Always
    // NULL inside the shape (the server where-clause excludes trashed rows; a
    // trash arrives as a delete/move-out message), but queries still filter on
    // it defensively so a stale pre-delete row can never resurface.
    @ColumnInfo(name = "deleted_at") @SerialName("deleted_at") @JsonNames("deletedAt") val deletedAt: String? = null,
    @ColumnInfo(name = "created_at") @SerialName("created_at") @JsonNames("createdAt") val createdAt: String,
    @ColumnInfo(name = "updated_at") @SerialName("updated_at") @JsonNames("updatedAt") val updatedAt: String,
)

@Entity(
    tableName = "issues",
    indices = [Index("board_id"), Index("status"), Index("assignee_id"), Index("due_date")],
)
@Serializable
data class IssueEntity(
    @PrimaryKey override val id: String,
    @ColumnInfo(name = "board_id") @SerialName("board_id") @JsonNames("boardId") val boardId: String,
    val number: Int,
    override val identifier: String,
    override val title: String,
    @Serializable(with = JsonAsStringSerializer::class) override val description: String? = null,
    // The dual-written builtin ANCHOR (EXP-314): still one of the 7 enum wire
    // values on every row, so enum-only writers and old clients keep working.
    // EXP-922: it is also `IssueSearch.Row.status` — undone issues rank above
    // done ones in every search.
    override val status: String,
    // The issue's team status ROW (EXP-314). Nullable: pre-backfill rows and
    // enum-only writes rely on the server trigger deriving it, and clients
    // resolve status_id → anchor → constructed default (IssueStatusResolver).
    @ColumnInfo(name = "status_id") @SerialName("status_id") @JsonNames("statusId") val statusId: String? = null,
    val priority: String,
    @ColumnInfo(name = "assignee_id") @SerialName("assignee_id") @JsonNames("assigneeId") val assigneeId: String? = null,
    @ColumnInfo(name = "creator_id") @SerialName("creator_id") @JsonNames("creatorId") val creatorId: String? = null,
    @ColumnInfo(name = "source") @SerialName("source") @JsonNames("source") val source: String? = null,
    @ColumnInfo(name = "due_date") @SerialName("due_date") @JsonNames("dueDate") val dueDate: String? = null,
    // EXP-630: story points — always a point NUMBER, rendered on the team's
    // `estimation_type` scale (domain/IssueEstimate.kt). NULL = not estimated.
    val estimate: Int? = null,
    @ColumnInfo(name = "sort_order") @SerialName("sort_order") @JsonNames("sortOrder") val sortOrder: Double,
    @ColumnInfo(name = "completed_at") @SerialName("completed_at") @JsonNames("completedAt") val completedAt: String? = null,
    @ColumnInfo(name = "duplicate_of_id") @SerialName("duplicate_of_id") @JsonNames("duplicateOfId") val duplicateOfId: String? = null,
    // EXP-1231: the draft this issue was created from (`issues.create({draftId})`
    // stamps it). An open draft page that sees an issue carrying its draft id
    // replaces itself with that issue ([com.exponential.app.domain.IssueDraftPage.fate]).
    @ColumnInfo(name = "draft_id") @SerialName("draft_id") @JsonNames("draftId") val draftId: String? = null,
    @ColumnInfo(name = "created_at") @SerialName("created_at") @JsonNames("createdAt") override val createdAt: String,
    @ColumnInfo(name = "updated_at") @SerialName("updated_at") @JsonNames("updatedAt") override val updatedAt: String,
    // #EXP-1383: an AGENT assignee (exclusive with `assignee_id`; the server
    // clears one when it sets the other) and the agent whose session filed it.
    @ColumnInfo(name = "assignee_agent_id") @SerialName("assignee_agent_id") @JsonNames("assigneeAgentId") val assigneeAgentId: String? = null,
    @ColumnInfo(name = "creator_agent_id") @SerialName("creator_agent_id") @JsonNames("creatorAgentId") val creatorAgentId: String? = null,
    // #VAPP-229 (via-app.json): the app whose tool filed it ("via <app>" on
    // the creation row); SET NULL when the app goes.
    @ColumnInfo(name = "via_app_id") @SerialName("via_app_id") @JsonNames("viaAppId") val viaAppId: String? = null,
    // EXP-892: the ONE issue-search engine ranks these rows directly (Search
    // tab, the pickers) — the interface is pure projection, nothing is stored.
) : IssueSearch.Row

@Entity(
    tableName = "labels",
    indices = [Index("team_id")],
)
@Serializable
data class LabelEntity(
    @PrimaryKey val id: String,
    @ColumnInfo(name = "team_id") @SerialName("team_id") @JsonNames("teamId") val teamId: String,
    val name: String,
    val color: String,
    @ColumnInfo(name = "sort_order") @SerialName("sort_order") @JsonNames("sortOrder") val sortOrder: Double,
    @ColumnInfo(name = "created_at") @SerialName("created_at") @JsonNames("createdAt") val createdAt: String,
    @ColumnInfo(name = "updated_at") @SerialName("updated_at") @JsonNames("updatedAt") val updatedAt: String,
)

// A team's issue statuses (EXP-314, the 16th Electric shape). Every team owns
// 7 LOCKED builtin rows (builtin_key = the anchor enum value) plus any number
// of custom rows; `category` drives glyph/sort/duplicate semantics. Builtin
// rows (and the constructed fallbacks) render today's design-token colors —
// the synced `color` hex is only used for CUSTOM rows (IssueStatusResolver +
// resolvedStatusColor).
@Entity(
    tableName = "issue_statuses",
    indices = [Index("team_id")],
)
@Serializable
data class IssueStatusEntity(
    @PrimaryKey val id: String,
    @ColumnInfo(name = "team_id") @SerialName("team_id") @JsonNames("teamId") val teamId: String,
    // One of DomainContract.issueStatusCategoryValues; an unknown value from a
    // newer server degrades to the backlog treatment instead of failing.
    val category: String,
    val name: String,
    val color: String? = null,
    @ColumnInfo(name = "sort_order") @SerialName("sort_order") @JsonNames("sortOrder") val sortOrder: Double = 0.0,
    // Non-null on the 7 locked builtin rows (the anchor enum wire value);
    // null on custom rows.
    @ColumnInfo(name = "builtin_key") @SerialName("builtin_key") @JsonNames("builtinKey") val builtinKey: String? = null,
    @ColumnInfo(name = "created_at") @SerialName("created_at") @JsonNames("createdAt") val createdAt: String,
    @ColumnInfo(name = "updated_at") @SerialName("updated_at") @JsonNames("updatedAt") val updatedAt: String,
)

@Entity(
    tableName = "issue_labels",
    primaryKeys = ["issue_id", "label_id"],
    indices = [Index("label_id"), Index("team_id")],
)
@Serializable
data class IssueLabelEntity(
    @ColumnInfo(name = "issue_id") @SerialName("issue_id") @JsonNames("issueId") val issueId: String,
    @ColumnInfo(name = "label_id") @SerialName("label_id") @JsonNames("labelId") val labelId: String,
    @ColumnInfo(name = "team_id") @SerialName("team_id") @JsonNames("teamId") val teamId: String,
    // Denormalized issue→board id (v7 server trigger); stored so tolerant-apply
    // stops reporting it dropped. Nullable default for legacy-row decode.
    @ColumnInfo(name = "board_id") @SerialName("board_id") @JsonNames("boardId") val boardId: String? = null,
)

// One issue relation (EXP-736, the 20th Electric shape). The row is a DIRECTED
// edge in the canonical direction — `issue_id` blocks / parents / duplicates
// `related_issue_id`; `related` is symmetric and normalized server-side — so
// each side renders its own label off IssueRelationType. Board-scoped by the
// SOURCE issue, which is why `board_id` is nullable here like every other
// child mirror.
@Entity(
    tableName = "issue_relations",
    indices = [Index("issue_id"), Index("related_issue_id"), Index("team_id")],
)
@Serializable
data class IssueRelationEntity(
    @PrimaryKey val id: String,
    @ColumnInfo(name = "issue_id") @SerialName("issue_id") @JsonNames("issueId") val issueId: String,
    @ColumnInfo(name = "related_issue_id") @SerialName("related_issue_id") @JsonNames("relatedIssueId") val relatedIssueId: String,
    // One of DomainContract.issueRelationTypeValues; an unknown value from a
    // newer server renders as a plain link instead of failing.
    val type: String,
    // DomainContract.issueRelationSourceValues — `user` (picked) or
    // `reference` (auto-linked from a #IDENT mention).
    val source: String,
    @ColumnInfo(name = "team_id") @SerialName("team_id") @JsonNames("teamId") val teamId: String,
    @ColumnInfo(name = "board_id") @SerialName("board_id") @JsonNames("boardId") val boardId: String? = null,
    @ColumnInfo(name = "created_at") @SerialName("created_at") @JsonNames("createdAt") val createdAt: String,
    @ColumnInfo(name = "updated_at") @SerialName("updated_at") @JsonNames("updatedAt") val updatedAt: String,
)

@Entity(tableName = "users")
@Serializable
data class UserEntity(
    @PrimaryKey val id: String,
    val name: String? = null,
    val email: String,
    val image: String? = null,
    @ColumnInfo(name = "created_at") @SerialName("created_at") @JsonNames("createdAt") val createdAt: String,
    @ColumnInfo(name = "updated_at") @SerialName("updated_at") @JsonNames("updatedAt") val updatedAt: String,
)

@Entity(
    tableName = "team_members",
    indices = [Index("team_id"), Index("user_id")],
)
@Serializable
data class TeamMemberEntity(
    @PrimaryKey val id: String,
    @ColumnInfo(name = "team_id") @SerialName("team_id") @JsonNames("teamId") val teamId: String,
    @ColumnInfo(name = "user_id") @SerialName("user_id") @JsonNames("userId") val userId: String,
    val role: String,
    @ColumnInfo(name = "created_at") @SerialName("created_at") @JsonNames("createdAt") val createdAt: String,
    @ColumnInfo(name = "updated_at") @SerialName("updated_at") @JsonNames("updatedAt") val updatedAt: String,
)

@Entity(
    tableName = "team_invites",
    indices = [Index("team_id"), Index("token")],
)
@Serializable
data class TeamInviteEntity(
    @PrimaryKey val id: String,
    @ColumnInfo(name = "team_id") @SerialName("team_id") @JsonNames("teamId") val teamId: String,
    // Who created the invite (synced with the shape; not rendered yet).
    @ColumnInfo(name = "invited_by_id") @SerialName("invited_by_id") @JsonNames("invitedById") val invitedById: String? = null,
    val role: String,
    // No longer synced (server columns allowlist — the invite token is a
    // bearer secret; owners get it once from the create mutation). Nullable
    // default so token-less shape rows decode.
    val token: String? = null,
    // Optional invited address (EXP-188 invite-by-email) — display metadata
    // for the pending list; the server mails the invite link when it's set.
    val email: String? = null,
    // EXP-630: the placeholder member this email invite created — a roster row
    // (users + team_members) that exists before the person signs in. Member
    // lists badge it "Invited" / "Invite expired" while `accepted_at` is null.
    // Null for link invites and for invites to an existing account.
    @ColumnInfo(name = "placeholder_user_id") @SerialName("placeholder_user_id") @JsonNames("placeholderUserId") val placeholderUserId: String? = null,
    // EXP-1076: when the invite LINK was issued. Null = a roster row nobody
    // was ever invited (the Linear import seats its placeholders without a
    // mail) — member lists read "Not invited", never "Invite expired" (such
    // rows are minted with `expires_at = created_at`).
    @ColumnInfo(name = "sent_at") @SerialName("sent_at") @JsonNames("sentAt") val sentAt: String? = null,
    @ColumnInfo(name = "expires_at") @SerialName("expires_at") @JsonNames("expiresAt") val expiresAt: String,
    @ColumnInfo(name = "accepted_at") @SerialName("accepted_at") @JsonNames("acceptedAt") val acceptedAt: String? = null,
    @ColumnInfo(name = "created_at") @SerialName("created_at") @JsonNames("createdAt") val createdAt: String,
    @ColumnInfo(name = "updated_at") @SerialName("updated_at") @JsonNames("updatedAt") val updatedAt: String,
)

@Entity(
    tableName = "comments",
    indices = [Index("issue_id"), Index("team_id"), Index("parent_id")],
)
@Serializable
data class CommentEntity(
    @PrimaryKey val id: String,
    @ColumnInfo(name = "issue_id") @SerialName("issue_id") @JsonNames("issueId") val issueId: String,
    @ColumnInfo(name = "team_id") @SerialName("team_id") @JsonNames("teamId") val teamId: String,
    // Denormalized issue→board id (v7 server trigger).
    @ColumnInfo(name = "board_id") @SerialName("board_id") @JsonNames("boardId") val boardId: String? = null,
    // SLOP-4: NULL for a widget reporter's comment (source `reporter`) — the
    // card names the submission's reporter instead of a users row.
    @ColumnInfo(name = "author_id") @SerialName("author_id") @JsonNames("authorId") val authorId: String? = null,
    // EXP-741: the top-level comment this one replies to (one level deep);
    // null = a top-level card.
    @ColumnInfo(name = "parent_id") @SerialName("parent_id") @JsonNames("parentId") val parentId: String? = null,
    // EXP-741: `user` | `mcp` — an agent posted it over MCP ("via MCP");
    // SLOP-4: `reporter` — the widget reporter wrote it from their page.
    val source: String? = null,
    // SLOP-4: `team` | `reporter` — a member reply the server emailed to the
    // reporter carries `reporter` (the "to reporter" caption). Older servers
    // omit the column: every row then reads as a team comment.
    val audience: String = com.exponential.app.domain.DomainContract.commentAudienceTeam,
    @Serializable(with = JsonAsStringSerializer::class) val body: String? = null,
    val kind: String = "regular",
    @ColumnInfo(name = "edited_at") @SerialName("edited_at") @JsonNames("editedAt") val editedAt: String? = null,
    @ColumnInfo(name = "created_at") @SerialName("created_at") @JsonNames("createdAt") val createdAt: String,
    @ColumnInfo(name = "updated_at") @SerialName("updated_at") @JsonNames("updatedAt") val updatedAt: String,
    // #EXP-1383: the agent whose session wrote it (the card names the agent
    // and wears its mark; `author_id` keeps the member for audit).
    @ColumnInfo(name = "author_agent_id") @SerialName("author_agent_id") @JsonNames("authorAgentId") val authorAgentId: String? = null,
    // #VAPP-186: the app whose MCP tool wrote it ("via <app>"); SET NULL when
    // the app goes.
    @ColumnInfo(name = "via_app_id") @SerialName("via_app_id") @JsonNames("viaAppId") val viaAppId: String? = null,
)

enum class CommentKind { Regular }

/** EXP-741: an agent posted this comment over MCP (the "via MCP" caption). */
val CommentEntity.isViaMcp: Boolean
    get() = source == com.exponential.app.domain.DomainContract.commentSourceMcp

/** SLOP-4: the widget reporter wrote it (the "reporter" caption, no author row). */
val CommentEntity.isFromReporter: Boolean
    get() = source == com.exponential.app.domain.DomainContract.commentSourceReporter

/** SLOP-4: a member's reply the server emailed to the reporter ("to reporter"). */
val CommentEntity.isToReporter: Boolean
    get() = !isFromReporter &&
        audience == com.exponential.app.domain.DomainContract.commentAudienceReporter

// Comment kinds collapsed to regular-only (contract commentKindValues = ["regular"]);
// tolerant decode maps any legacy value to Regular.
fun commentKindOf(raw: String?): CommentKind = CommentKind.Regular

@Entity(
    tableName = "attachments",
    indices = [Index("issue_id"), Index("team_id")],
)
@Serializable
data class AttachmentEntity(
    @PrimaryKey val id: String,
    @ColumnInfo(name = "team_id") @SerialName("team_id") @JsonNames("teamId") val teamId: String,
    @ColumnInfo(name = "issue_id") @SerialName("issue_id") @JsonNames("issueId") val issueId: String,
    // Denormalized issue→board id (v7 server trigger).
    @ColumnInfo(name = "board_id") @SerialName("board_id") @JsonNames("boardId") val boardId: String? = null,
    @ColumnInfo(name = "comment_id") @SerialName("comment_id") @JsonNames("commentId") val commentId: String? = null,
    // NULLABLE (REV-7), mirroring the server column: a widget screenshot
    // attachment has no human uploader, and the FK is ON DELETE SET NULL, so a
    // deleted account nulls the uploader on attachments it left behind in a
    // surviving team. Required here, a null insert failed to decode (dropped
    // forever) and a SET NULL partial update threw NOT NULL inside the batch,
    // stalling the attachments shape on every poll.
    @ColumnInfo(name = "uploader_id") @SerialName("uploader_id") @JsonNames("uploaderId") val uploaderId: String? = null,
    val filename: String,
    @ColumnInfo(name = "content_type") @SerialName("content_type") @JsonNames("contentType") val contentType: String,
    @ColumnInfo(name = "size_bytes") @SerialName("size_bytes") @JsonNames("sizeBytes") val sizeBytes: Long,
    @ColumnInfo(name = "storage_key") @SerialName("storage_key") @JsonNames("storageKey") val storageKey: String,
    val url: String,
    // Probed image dimensions (parity with iOS) so the client can pre-size and
    // avoid layout shift. Nullable for non-image / not-yet-probed attachments.
    val width: Int? = null,
    val height: Int? = null,
    // EXP-824 inline media: probed playback length of a `video/*` / `audio/*`
    // row and the storage key of its poster frame (non-null = the poster route
    // `/api/attachments/{id}?poster=1` serves one). Both nullable with
    // defaults: a required field would stall the shape on a partial update.
    @ColumnInfo(name = "duration_ms") @SerialName("duration_ms") @JsonNames("durationMs") val durationMs: Long? = null,
    @ColumnInfo(name = "poster_storage_key") @SerialName("poster_storage_key") @JsonNames("posterStorageKey") val posterStorageKey: String? = null,
    // EXP-1247: uploaded through a FILE/paperclip path — never inlined, always
    // a Files row, whatever its type (`AttachmentFiles.isFileAttachment`).
    @ColumnInfo(name = "as_file", defaultValue = "0") @SerialName("as_file") @JsonNames("asFile") val asFile: PgBool = false,
    @ColumnInfo(name = "created_at") @SerialName("created_at") @JsonNames("createdAt") val createdAt: String,
    @ColumnInfo(name = "updated_at") @SerialName("updated_at") @JsonNames("updatedAt") val updatedAt: String,
) {
    /** True when the server holds a poster frame for this media row. */
    val hasPoster: Boolean get() = posterStorageKey != null
}

@Entity(
    tableName = "notifications",
    indices = [Index("user_id", "read_at")],
)
@Serializable
data class NotificationEntity(
    @PrimaryKey val id: String,
    @ColumnInfo(name = "user_id") @SerialName("user_id") @JsonNames("userId") val userId: String,
    @ColumnInfo(name = "issue_id") @SerialName("issue_id") @JsonNames("issueId") val issueId: String? = null,
    // Set on issue-less agent_message / session_blocked rows (the team they
    // belong to); NULL on issue-anchored rows (a reporter_reply too, SLOP-4).
    @ColumnInfo(name = "team_id") @SerialName("team_id") @JsonNames("teamId") val teamId: String? = null,
    // EXP-980: the coding run a `session_blocked` row is about — the inbox row
    // and its push both route to it. NULL on every other type, and on a row
    // whose run has since been pruned.
    @ColumnInfo(name = "session_id") @SerialName("session_id") @JsonNames("sessionId") val sessionId: String? = null,
    // #EXP-1534: the devices row an `agent_signed_out` row is about (team-less,
    // issue-less): the row and its push open that device's settings. NULL on
    // every other type, and once the device is removed.
    @ColumnInfo(name = "device_id") @SerialName("device_id") @JsonNames("deviceId") val deviceId: String? = null,
    val type: String,
    val title: String,
    val body: String? = null,
    @ColumnInfo(name = "read_at") @SerialName("read_at") @JsonNames("readAt") val readAt: String? = null,
    @ColumnInfo(name = "pushed_at") @SerialName("pushed_at") @JsonNames("pushedAt") val pushedAt: String? = null,
    @ColumnInfo(name = "created_at") @SerialName("created_at") @JsonNames("createdAt") val createdAt: String,
    @ColumnInfo(name = "updated_at") @SerialName("updated_at") @JsonNames("updatedAt") val updatedAt: String,
)

@Entity(
    tableName = "issue_subscribers",
    indices = [Index("user_id"), Index("team_id")],
)
@Serializable
data class IssueSubscriberEntity(
    @PrimaryKey val id: String,
    @ColumnInfo(name = "issue_id") @SerialName("issue_id") @JsonNames("issueId") val issueId: String,
    // Nullable now: widget-reporter rows carry an email instead of a user_id.
    @ColumnInfo(name = "user_id") @SerialName("user_id") @JsonNames("userId") val userId: String? = null,
    val email: String? = null,
    @ColumnInfo(name = "team_id") @SerialName("team_id") @JsonNames("teamId") val teamId: String,
    val source: String,
    val unsubscribed: PgBool = false,
    @ColumnInfo(name = "created_at") @SerialName("created_at") @JsonNames("createdAt") val createdAt: String,
    @ColumnInfo(name = "updated_at") @SerialName("updated_at") @JsonNames("updatedAt") val updatedAt: String,
)

@Entity(
    tableName = "issue_events",
    indices = [Index("issue_id"), Index("team_id")],
)
@Serializable
data class IssueEventEntity(
    @PrimaryKey val id: String,
    @ColumnInfo(name = "issue_id") @SerialName("issue_id") @JsonNames("issueId") val issueId: String,
    @ColumnInfo(name = "team_id") @SerialName("team_id") @JsonNames("teamId") val teamId: String,
    // Denormalized issue→board id (v7 server trigger).
    @ColumnInfo(name = "board_id") @SerialName("board_id") @JsonNames("boardId") val boardId: String? = null,
    @ColumnInfo(name = "actor_user_id") @SerialName("actor_user_id") @JsonNames("actorUserId") val actorUserId: String? = null,
    val type: String,
    @Serializable(with = JsonAsStringSerializer::class) val payload: String? = null,
    @ColumnInfo(name = "created_at") @SerialName("created_at") @JsonNames("createdAt") val createdAt: String,
    @ColumnInfo(name = "updated_at") @SerialName("updated_at") @JsonNames("updatedAt") val updatedAt: String,    // #EXP-1383: the agent whose session made the change (the row names it).
    @ColumnInfo(name = "actor_agent_id") @SerialName("actor_agent_id") @JsonNames("actorAgentId") val actorAgentId: String? = null,
)

// A registered machine (EXP-481, the 17th Electric shape): the caller's own
// devices plus SERVER machines teammates share with a common team. Rows are
// SERVER-AUTHORITATIVE device state — `launch_defaults` is the canonical copy
// of the machine's per-agent coding defaults (its local settings.json
// converges), and online-ness derives CLIENT-side from `last_seen_at`
// freshness (DeviceLiveness — devices heartbeat ~30s; no relay presence in
// the sync path). Every field that can be absent is defaulted: a required
// field missing on the wire silently drops the row forever (the
// attachments.uploader_id lesson).
@Entity(
    tableName = "devices",
    indices = [Index("user_id")],
)
@Serializable
data class DeviceEntity(
    @PrimaryKey val id: String,
    @ColumnInfo(name = "user_id") @SerialName("user_id") @JsonNames("userId") val userId: String,
    // The steer deviceId (start target) — NOT the row id.
    @ColumnInfo(name = "device_id") @SerialName("device_id") @JsonNames("deviceId") val deviceId: String,
    val label: String = "",
    /** `desktop` (the IDE) or `server` (a headless `exponential` daemon). */
    val kind: String = "desktop",
    val platform: String? = null,
    // EXP-924: the owner-picked display icon (contract `deviceIcon`, the
    // registry's `devicePickable` set). NULL — which is what every machine
    // registers with — is
    // the KIND default the clients derive (`deviceIconName`), never a hole.
    val icon: String? = null,
    val version: String? = null,
    // jsonb string arrays, kept as raw JSON text and parsed at the consumer
    // (DeviceRows) — the ActionEntity.inputs idiom.
    @Serializable(with = JsonAsStringSerializer::class) val agents: String? = null,
    @Serializable(with = JsonAsStringSerializer::class) val caps: String? = null,
    @ColumnInfo(name = "unauthed_agents") @SerialName("unauthed_agents") @JsonNames("unauthedAgents")
    @Serializable(with = JsonAsStringSerializer::class) val unauthedAgents: String? = null,
    // EXP-749: the agents this machine runs through the in-process ACP engine
    // (the session screen). The column is nullable and NULL still arrives for
    // a registry row whose machine never reported one, but it no longer MEANS
    // anything: the consumer reads it as "none", and a runnable agent missing
    // from the list cannot start there at all (EXP-773).
    @ColumnInfo(name = "acp_agents") @SerialName("acp_agents") @JsonNames("acpAgents")
    @Serializable(with = JsonAsStringSerializer::class) val acpAgents: String? = null,
    // The server-authoritative per-agent launch defaults (EXP-481) — a jsonb
    // object stored as its raw JSON text; NULL = never set, clients seed
    // static contract defaults.
    @ColumnInfo(name = "launch_defaults") @SerialName("launch_defaults") @JsonNames("launchDefaults")
    @Serializable(with = JsonAsStringSerializer::class) val launchDefaults: String? = null,
    @ColumnInfo(name = "launch_defaults_updated_at") @SerialName("launch_defaults_updated_at") @JsonNames("launchDefaultsUpdatedAt")
    val launchDefaultsUpdatedAt: String? = null,
    // EXP-484: the machine's READ-ONLY per-agent auth + usage status, shipped
    // on register/heartbeat. Two jsonb objects kept as their raw JSON text and
    // parsed at the consumer (AgentUsagePresentation) — the launch_defaults
    // idiom. `agent_accounts` is { [agent]: { signedIn, email?, plan?,
    // checkedAt } }, `agent_usage` { [agent]: { fetchedAt, stale, windows[] } }.
    // No credential ever rides here.
    @ColumnInfo(name = "agent_accounts") @SerialName("agent_accounts") @JsonNames("agentAccounts")
    @Serializable(with = JsonAsStringSerializer::class) val agentAccounts: String? = null,
    @ColumnInfo(name = "agent_usage") @SerialName("agent_usage") @JsonNames("agentUsage")
    @Serializable(with = JsonAsStringSerializer::class) val agentUsage: String? = null,
    // Server stamp of the last usage write. Moves every 3-10 minutes, so it is
    // NEVER a sync-nudge trigger — only a display fallback ("as of ...").
    @ColumnInfo(name = "agent_usage_at") @SerialName("agent_usage_at") @JsonNames("agentUsageAt")
    val agentUsageAt: String? = null,
    // EXP-1196/1218/1219: the machine's readiness report (`{ checkedAt,
    // items[] }`), shipped on register/heartbeat — raw JSON text, parsed at
    // the consumer (`parseDeviceDoctor`). NULL = an older build: no block.
    @Serializable(with = JsonAsStringSerializer::class) val doctor: String? = null,
    @ColumnInfo(name = "active_sessions") @SerialName("active_sessions") @JsonNames("activeSessions")
    val activeSessions: Int = 0,
    @ColumnInfo(name = "last_seen_at") @SerialName("last_seen_at") @JsonNames("lastSeenAt")
    val lastSeenAt: String? = null,
    // FEED-33: every team this (server) machine is shared with; empty =
    // private. A Postgres uuid[] — Electric ships it as the text literal
    // `{a,b}` inside a JSON string, hence the tolerant serializer.
    @ColumnInfo(name = "shared_team_ids") @SerialName("shared_team_ids") @JsonNames("sharedTeamIds")
    @Serializable(with = PgUuidArraySerializer::class) val sharedTeamIds: List<String> = emptyList(),
    // #EXP-2161 (member-space.json, [MIGRATION_134_135]): the teams whose
    // members may run their Assistant here (a subset of the shared ones), and
    // on a member SPACE row its host's row id and the team it was picked
    // through. A row with a host is never listed as a device ([listed]).
    @ColumnInfo(name = "assistant_team_ids") @SerialName("assistant_team_ids") @JsonNames("assistantTeamIds")
    @Serializable(with = PgUuidArraySerializer::class) val assistantTeamIds: List<String> = emptyList(),
    @ColumnInfo(name = "space_host_id") @SerialName("space_host_id") @JsonNames("spaceHostId")
    val spaceHostId: String? = null,
    @ColumnInfo(name = "space_team_id") @SerialName("space_team_id") @JsonNames("spaceTeamId")
    val spaceTeamId: String? = null,
    // #EXP-2231 (device-sandbox.json, [MIGRATION_138_139]): teammates' trees
    // run in this machine's sandbox, and the owner's allowlist of LAN
    // `host:port` entries it may reach (a Postgres text[], like the uuid[]s).
    val sandbox: PgBool = false,
    @ColumnInfo(name = "sandbox_hosts") @SerialName("sandbox_hosts") @JsonNames("sandboxHosts")
    @Serializable(with = PgUuidArraySerializer::class) val sandboxHosts: List<String> = emptyList(),
    // EXP-622: the ROW OWNER's default machine — the one every device picker
    // prefills. Honoured only when `user_id` is the signed-in user: a
    // teammate's shared server carries THEIR preference, not ours.
    @ColumnInfo(name = "is_default") @SerialName("is_default") @JsonNames("isDefault")
    val isDefault: PgBool = false,
    // Web "Update" click pending on the daemon (cleared by its next register).
    @ColumnInfo(name = "update_requested_at") @SerialName("update_requested_at") @JsonNames("updateRequestedAt")
    val updateRequestedAt: String? = null,
    // #EXP-1617 / #EXP-1804 (runner-settings.json, [MIGRATION_124_125]): the
    // owner's CI runner settings, `{enabled, labels, slots, timeoutMin}` as raw
    // JSON text (parsed by `RunnerSettings.parse`); NULL = never set up.
    @Serializable(with = JsonAsStringSerializer::class) val runner: String? = null,
    // #EXP-2248 (device-models.json, [MIGRATION_139_140]): the machine's
    // local models report `{dir, freeBytes, hardware, items[]}` as raw JSON
    // text (parsed by `DeviceModels.parse`); NULL = never reported: no block.
    @Serializable(with = JsonAsStringSerializer::class) val models: String? = null,
    @ColumnInfo(name = "created_at") @SerialName("created_at") @JsonNames("createdAt") val createdAt: String = "",
    @ColumnInfo(name = "updated_at") @SerialName("updated_at") @JsonNames("updatedAt") val updatedAt: String = "",
)

// One worktree a device reported (EXP-481, the 18th Electric shape) — powers
// the remote resume offer and the device-settings worktree list, from
// persisted data even while the machine is offline. `device_row_id` is the
// devices ROW id (uuid), never the steer device-id string.
@Entity(
    tableName = "device_worktrees",
    indices = [Index("device_row_id")],
)
@Serializable
data class DeviceWorktreeEntity(
    @PrimaryKey val id: String,
    @ColumnInfo(name = "device_row_id") @SerialName("device_row_id") @JsonNames("deviceRowId")
    val deviceRowId: String,
    @ColumnInfo(name = "repo_full_name") @SerialName("repo_full_name") @JsonNames("repoFullName")
    val repoFullName: String = "",
    val branch: String = "",
    // `exp/<IDENTIFIER>` linkage as the DEVICE parsed it; null on foreign
    // branches. Clients join against their own synced issues.
    @ColumnInfo(name = "issue_identifier") @SerialName("issue_identifier") @JsonNames("issueIdentifier")
    val issueIdentifier: String? = null,
    // Agents recorded in the worktree's .exp-agents resume marker (jsonb
    // string array as raw JSON text); NULL = pre-marker worktree, any agent
    // may resume.
    @Serializable(with = JsonAsStringSerializer::class) val agents: String? = null,
    // Documented varchar: clean | untracked | tracked | unknown.
    val dirty: String = "unknown",
    // A live local session currently holds this worktree's branch.
    val busy: PgBool = false,
    @ColumnInfo(name = "reported_at") @SerialName("reported_at") @JsonNames("reportedAt")
    val reportedAt: String? = null,
    @ColumnInfo(name = "created_at") @SerialName("created_at") @JsonNames("createdAt") val createdAt: String = "",
    @ColumnInfo(name = "updated_at") @SerialName("updated_at") @JsonNames("updatedAt") val updatedAt: String = "",
)

// #EXP-1832 (fixtures/sidebar-folders.json): one node of the caller's own
// sidebar layout (the 34th Electric shape on phones): a FOLDER (a name) or an
// ITEM entry placing one board / agent / app (`target_id`), optionally inside
// a folder (`parent_id`). Static per user (`user_id = me`); the
// phone only SHOWS it (read-only folders in the board pickers and the Apps
// list). Every field but the PK defaults (the attachments.uploader_id lesson).
@Entity(
    tableName = "sidebar_layout",
    indices = [Index(value = ["team_id", "section"])],
)
@Serializable
data class SidebarLayoutEntity(
    @PrimaryKey val id: String,
    @ColumnInfo(name = "user_id") @SerialName("user_id") @JsonNames("userId") val userId: String = "",
    @ColumnInfo(name = "team_id") @SerialName("team_id") @JsonNames("teamId") val teamId: String = "",
    // board | agent | app
    val section: String = "",
    // folder | item
    val kind: String = "",
    @ColumnInfo(name = "target_id") @SerialName("target_id") @JsonNames("targetId") val targetId: String? = null,
    @ColumnInfo(name = "parent_id") @SerialName("parent_id") @JsonNames("parentId") val parentId: String? = null,
    val name: String? = null,
    @ColumnInfo(name = "sort_order") @SerialName("sort_order") @JsonNames("sortOrder") val sortOrder: Double = 0.0,
    @ColumnInfo(name = "created_at") @SerialName("created_at") @JsonNames("createdAt") val createdAt: String = "",
    @ColumnInfo(name = "updated_at") @SerialName("updated_at") @JsonNames("updatedAt") val updatedAt: String = "",
) {
    fun toEntry(): com.exponential.app.domain.SidebarFolders.Entry =
        com.exponential.app.domain.SidebarFolders.Entry(id, kind, targetId, parentId, name, sortOrder)
}

// One unsent issue draft (EXP-878, the 22nd Electric shape): the create
// screen's form, saved when the screen closes with content in it. The shape is
// static per user (`user_id = me`), NOT team- or trash-scoped — so a draft renders only once its BOARD resolves from the synced
// boards table. Every field but the PK defaults: a column absent on the wire
// must never drop the row (the attachments.uploader_id lesson).
@Entity(
    tableName = "issue_drafts",
    indices = [Index("user_id"), Index("team_id"), Index("board_id")],
)
@Serializable
data class IssueDraftEntity(
    @PrimaryKey val id: String,
    @ColumnInfo(name = "user_id") @SerialName("user_id") @JsonNames("userId") val userId: String = "",
    @ColumnInfo(name = "team_id") @SerialName("team_id") @JsonNames("teamId") val teamId: String = "",
    @ColumnInfo(name = "board_id") @SerialName("board_id") @JsonNames("boardId") val boardId: String = "",
    val title: String = "",
    // Plain GFM, like issues.description. Inline images are already FINAL
    // `/api/attachments/{id}` URLs — the draft path uploads eagerly, so a
    // `draft://` placeholder never reaches the server.
    val description: String = "",
    // The precise per-team status row; null = the team's Backlog builtin.
    @ColumnInfo(name = "status_id") @SerialName("status_id") @JsonNames("statusId")
    val statusId: String? = null,
    val priority: String = "none",
    @ColumnInfo(name = "assignee_id") @SerialName("assignee_id") @JsonNames("assigneeId")
    val assigneeId: String? = null,
    // A Postgres uuid[] — Electric ships it as the text literal `{a,b}` inside
    // a JSON string, hence the tolerant serializer (devices.shared_team_ids).
    @ColumnInfo(name = "label_ids") @SerialName("label_ids") @JsonNames("labelIds")
    @Serializable(with = PgUuidArraySerializer::class) val labelIds: List<String> = emptyList(),
    // `YYYY-MM-DD` — the date-only due date (no time of day, REV2-49).
    @ColumnInfo(name = "due_date") @SerialName("due_date") @JsonNames("dueDate")
    val dueDate: String? = null,
    // EXP-1291: "New issue" from a chat — the chat ROOT session the issue
    // files into (create links it), so the draft keeps it across leave and
    // reopen. Synced as `session_id` (the local column keeps its v86 name).
    // SET NULL server-side: a deleted chat leaves a plain draft.
    @ColumnInfo(name = "thread_id") @SerialName("session_id") @JsonNames("sessionId", "thread_id", "threadId")
    val chatId: String? = null,
    @ColumnInfo(name = "created_at") @SerialName("created_at") @JsonNames("createdAt") val createdAt: String = "",
    @ColumnInfo(name = "updated_at") @SerialName("updated_at") @JsonNames("updatedAt") val updatedAt: String = "",    // #EXP-1383: an AGENT assignee (exclusive with `assignee_id`).
    @ColumnInfo(name = "assignee_agent_id") @SerialName("assignee_agent_id") @JsonNames("assigneeAgentId")
    val assigneeAgentId: String? = null,
)

// #FEED-219 (fixture `composer-draft.json`): one composer's synced DRAFT,
// keyed by its target (`comment:<issueId>`, `reply:<topCommentId>`,
// `session:<id>`, `agent:<id>`, `app:<id>`, `newChat:<teamId>`). Static per
// user like issue_drafts; only the TEXT is kept. Every field but the
// PK defaults: a column absent on the wire must never drop the row.
@Entity(tableName = "composer_drafts", indices = [Index("key")])
@Serializable
data class ComposerDraftEntity(
    @PrimaryKey val id: String,
    @ColumnInfo(name = "user_id") @SerialName("user_id") @JsonNames("userId") val userId: String = "",
    @ColumnInfo(name = "team_id") @SerialName("team_id") @JsonNames("teamId") val teamId: String = "",
    val key: String = "",
    val text: String = "",
    @ColumnInfo(name = "created_at") @SerialName("created_at") @JsonNames("createdAt") val createdAt: String = "",
    @ColumnInfo(name = "updated_at") @SerialName("updated_at") @JsonNames("updatedAt") val updatedAt: String = "",
)

// EXP-1291: ONE session tree (the `sessions` shape). A chat IS a
// root session (`kind = thread`, `parent_id` NULL); a team agent is a root of
// `kind = agent`; children are sub-sessions (kind `thread`, `parent_id` /
// `root_id` / `depth`). Visible = `shared OR user_id = me` inside the member
// teams. jsonb columns stay their raw TEXT off the wire (parsed at the
// consumer, tolerant). Every field but the PK defaults: a column absent on
// the wire must never drop the row. NEW-2: an agent is a definition
// (`agents`, its `instructions` server-only via `agents.get`); a root with
// `agent_id` is one member's conversation with it.
@Entity(
    tableName = "sessions",
    indices = [Index("team_id"), Index("root_id"), Index("parent_id")],
)
@Serializable
data class SessionEntity(
    @PrimaryKey val id: String,
    @ColumnInfo(name = "team_id") @SerialName("team_id") @JsonNames("teamId") val teamId: String = "",
    @ColumnInfo(name = "parent_id") @SerialName("parent_id") @JsonNames("parentId") val parentId: String? = null,
    // The root's id (its own on a root).
    @ColumnInfo(name = "root_id") @SerialName("root_id") @JsonNames("rootId") val rootId: String = "",
    @Serializable(with = PgIntSerializer::class) val depth: Int? = 0,
    // The STARTER (visibility keys on it).
    @ColumnInfo(name = "user_id") @SerialName("user_id") @JsonNames("userId") val userId: String = "",
    // The steer deviceId of the machine that runs it.
    @ColumnInfo(name = "device_id") @SerialName("device_id") @JsonNames("deviceId") val deviceId: String = "",
    // The agent CLI (contract `codingAgent`), its account profile, model, effort.
    val cli: String? = null,
    val account: String? = null,
    val model: String? = null,
    val effort: String? = null,
    @ColumnInfo(name = "plan_mode") @SerialName("plan_mode") @JsonNames("planMode") val planMode: PgBool = false,
    @ColumnInfo(name = "computer_use") @SerialName("computer_use") @JsonNames("computerUse") val computerUse: PgBool = false,
    // #EXP-2231 (device-sandbox.json, [MIGRATION_138_139]): runs in its
    // device's sandbox, decided at start (the header's chip).
    val sandboxed: PgBool = false,
    val ultracode: PgBool = false, // kept until #EXP-2307
    @ColumnInfo(name = "repository_id") @SerialName("repository_id") @JsonNames("repositoryId") val repositoryId: String? = null,
    // The session's working branch (device-written at claim).
    val branch: String? = null,
    // Contract `sessionStatus`: queued → running ⇄ idle → ended.
    val status: String = com.exponential.app.domain.DomainContract.sessionStatusQueued,
    // Device-written turn state: the ONLY list-spinner input ×4.
    val busy: PgBool = false,
    // EXP-1374: busy ONLY because background tasks (shell, workflow,
    // subagent) still run after the turn (device-written).
    @ColumnInfo(name = "background", defaultValue = "0") val background: PgBool = false,
    // A question/plan card waits for a person (the "Needs you" group).
    @ColumnInfo(name = "needs_input") @SerialName("needs_input") @JsonNames("needsInput") val needsInput: PgBool = false,
    // EXP-804: the usage wall (`{kind, agent, window, resetsAt, since}`), raw
    // jsonb TEXT; NULL = not blocked. A blocked session stays live.
    @ColumnInfo(name = "blocked") @SerialName("blocked")
    @Serializable(with = JsonAsStringSerializer::class) val blocked: String? = null,
    @ColumnInfo(name = "started_at") @SerialName("started_at") @JsonNames("startedAt") val startedAt: String? = null,
    @ColumnInfo(name = "last_turn_at") @SerialName("last_turn_at") @JsonNames("lastTurnAt") val lastTurnAt: String? = null,
    @ColumnInfo(name = "ended_at") @SerialName("ended_at") @JsonNames("endedAt") val endedAt: String? = null,
    // Stamped at creation: the device is shared with the team.
    val shared: PgBool = false,
    // A root's title (NULL = derived for display, `SessionTree.chatTitle`);
    // on a child the CLI's auto-name.
    val title: String? = null,
    // The chat's ONE Guide (the PR body), raw jsonb TEXT of
    // `CodingSessionResult[]`; NULL or `[]` = nothing published.
    @ColumnInfo(name = "guide") @SerialName("guide")
    @Serializable(with = JsonAsStringSerializer::class) val guide: String? = null,
    @ColumnInfo(name = "created_at") @SerialName("created_at") @JsonNames("createdAt") val createdAt: String = "",
    @ColumnInfo(name = "updated_at") @SerialName("updated_at") @JsonNames("updatedAt") val updatedAt: String = "",
    // NEW-2: the agent whose conversation this root is (one per agent and
    // member); NULL = a chat or a child. The kind derives from it.
    @ColumnInfo(name = "agent_id") @SerialName("agent_id") @JsonNames("agentId") val agentId: String? = null,
    // VAPP-110: the app this root is one member's EDITOR SESSION of (one per
    // app and member); NULL = anything else. Never a chat.
    @ColumnInfo(name = "app_id") @SerialName("app_id") @JsonNames("appId") val appId: String? = null,
    // #EXP-1383: when this session last fetched its agent's brief (the
    // "Instructions changed" banner compares it with the agent's stamp).
    @ColumnInfo(name = "agent_instructions_at") @SerialName("agent_instructions_at") @JsonNames("agentInstructionsAt") val agentInstructionsAt: String? = null,
    // #EXP-1383: the agent whose session started this root (an agent tree).
    @ColumnInfo(name = "started_by_agent_id") @SerialName("started_by_agent_id") @JsonNames("startedByAgentId") val startedByAgentId: String? = null,
    // EXP-1459 (sealed-content.json): the ROOT's tree key (base64url X25519
    // public + current epoch), both NULL until a key exists.
    @ColumnInfo(name = "seal_public_key") @SerialName("seal_public_key") @JsonNames("sealPublicKey") val sealPublicKey: String? = null,
    @ColumnInfo(name = "seal_epoch") @SerialName("seal_epoch") @JsonNames("sealEpoch")
    @Serializable(with = PgIntSerializer::class) val sealEpoch: Int? = null,
    // A body envelope of the title; [title] stays the neutral fallback. Read
    // through the DAO, which opens it into [title] when this install can.
    @ColumnInfo(name = "sealed_title") @SerialName("sealed_title") @JsonNames("sealedTitle") val sealedTitle: String? = null,
    // #VAPP-229 (via-app.json): the app whose tool started this session
    // ("via <app>" under the header); NOT [appId] (an editor session's app).
    @ColumnInfo(name = "via_app_id") @SerialName("via_app_id") @JsonNames("viaAppId") val viaAppId: String? = null,
    // #EXP-1715 ([MIGRATION_119_120], composer-menu.json `teamsPick`): the
    // Assistant conversation root's Teams pick, a Postgres uuid[] kept as the
    // wire text (Electric's `{a,b}` or a JSON array); NULL = every team. Read
    // [scopeTeamIdList].
    @ColumnInfo(name = "scope_team_ids") @SerialName("scope_team_ids") @JsonNames("scopeTeamIds")
    @Serializable(with = JsonAsStringSerializer::class) val scopeTeamIds: String? = null,
    // #EXP-1730 phase A ([MIGRATION_120_121]): the Chats list's digest of this
    // session's messages (domain-contract `conversationDigest`, mirrored
    // server-side from its conversation), raw jsonb TEXT; read through
    // [com.exponential.app.domain.Chats.parseDigest]. The DAO opens its sealed
    // slots with the root's keys.
    @ColumnInfo(name = "digest") @SerialName("digest")
    @Serializable(with = JsonAsStringSerializer::class) val digest: String? = null,
    // #NEW-49 ([MIGRATION_129_130]): what the session waits on, raw jsonb
    // TEXT of `[{id, kind, subjectId, label, at?}]`; NULL = nothing. Read
    // through [com.exponential.app.domain.SessionTree.parseWatching].
    @ColumnInfo(name = "watching") @SerialName("watching")
    @Serializable(with = JsonAsStringSerializer::class) val watching: String? = null,
    // #EDE-97 ([MIGRATION_130_131], sealed-content.json `clearTree`): ROOT
    // rows only, never changes: an outside MCP client started the tree, so it
    // stays in clear for life (writers send plaintext, nobody keys it).
    @ColumnInfo(name = "clear_tree", defaultValue = "0") @SerialName("clear_tree") @JsonNames("clearTree")
    val clearTree: PgBool = false,
    // #EXP-1943 ([MIGRATION_131_132], session-card.json `call`): a call
    // session's call, raw jsonb TEXT of `{callId, startedAt, segmentStartedAt,
    // endedAt, durationMs, summaryPending, readUpTo}`; NULL = not a call. Read
    // through [com.exponential.app.domain.SessionTree.parseVoiceCall].
    @ColumnInfo(name = "voice_call") @SerialName("voice_call") @JsonNames("voiceCall")
    @Serializable(with = JsonAsStringSerializer::class) val voiceCall: String? = null,
) {
    /** #EXP-1715: [scopeTeamIds] as ids; null (or empty) = every team. */
    val scopeTeamIdList: List<String>? get() = scopeTeamIds?.let(PgUuidArraySerializer::parseText)?.takeIf { it.isNotEmpty() }
    val isRoot: Boolean get() = parentId == null
    /** NEW-2: an agent's conversation session ([SessionKind.sessionKindOf]). */
    val isAgent: Boolean get() = !agentId.isNullOrEmpty()
    val isEnded: Boolean get() = status == com.exponential.app.domain.DomainContract.sessionStatusEnded
}

// NEW-2: a team agent = a DEFINITION, never a session. It runs as
// conversation sessions (`sessions.agent_id`, one per agent and member).
// `instructions` + `trigger_state` are server-only (tRPC `agents.get`);
// `triggers` = raw jsonb TEXT of `[{id, enabled, kind: schedule, cron, tz?} |
// {id, enabled, kind: event, name}]` (contract `agentTrigger`).
@Entity(
    tableName = "agents",
    indices = [Index("team_id")],
)
@Serializable
data class AgentDefinitionEntity(
    @PrimaryKey val id: String,
    @ColumnInfo(name = "team_id") @SerialName("team_id") @JsonNames("teamId") val teamId: String = "",
    val name: String = "",
    val icon: String? = null,
    val color: String? = null,
    @ColumnInfo(name = "triggers") @SerialName("triggers")
    @Serializable(with = JsonAsStringSerializer::class) val triggers: String? = null,
    // The steer deviceId its conversations run on, the CLI, account and model.
    @ColumnInfo(name = "device_id") @SerialName("device_id") @JsonNames("deviceId") val deviceId: String = "",
    val cli: String? = null,
    val account: String? = null,
    val model: String? = null,
    // #EXP-1730 phase A ([MIGRATION_120_121]): the runner defaults as one
    // object `{deviceId, cli, account, model}` (raw jsonb TEXT, trigger-kept
    // with the four legacy columns above, which phase B drops). Readers use
    // [runnerDefaults], never the legacy columns.
    @ColumnInfo(name = "defaults") @SerialName("defaults")
    @Serializable(with = JsonAsStringSerializer::class) val defaults: String? = null,
    @ColumnInfo(name = "owner_id") @SerialName("owner_id") @JsonNames("ownerId") val ownerId: String = "",
    @ColumnInfo(name = "sort_order") @SerialName("sort_order") @JsonNames("sortOrder") val sortOrder: Double = 0.0,
    @ColumnInfo(name = "created_at") @SerialName("created_at") @JsonNames("createdAt") val createdAt: String = "",
    @ColumnInfo(name = "updated_at") @SerialName("updated_at") @JsonNames("updatedAt") val updatedAt: String = "",
    // #EXP-1383: stamped only when the instructions TEXT changes.
    @ColumnInfo(name = "instructions_updated_at") @SerialName("instructions_updated_at") @JsonNames("instructionsUpdatedAt") val instructionsUpdatedAt: String? = null,
    // S-3: contract `agentRole` (assistant | agent); tolerant: missing = agent.
    @ColumnInfo(name = "role") val role: String? = null,
    // #EXP-1661: the skills every run of the agent starts with (raw jsonb
    // TEXT, a string array; [skillIdList] reads it).
    @ColumnInfo(name = "skill_ids") @SerialName("skill_ids")
    @Serializable(with = JsonAsStringSerializer::class) val skillIds: String? = null,
    // #EXP-1793 (agent-settings.json `mcpRow`): the team MCP servers every
    // run of the agent starts with (raw jsonb TEXT, a string array;
    // [mcpServerIdList] reads it).
    @ColumnInfo(name = "mcp_server_ids") @SerialName("mcp_server_ids") @JsonNames("mcpServerIds")
    @Serializable(with = JsonAsStringSerializer::class) val mcpServerIds: String? = null,
    // #EXP-1847 (agent-settings.json `voice`, [MIGRATION_128_129]): the
    // agent's own voice `{language?, clipId?, clipName?, transcript?,
    // wakePhrase?}` (raw jsonb TEXT, `{}` = the member's; [agentVoice] reads it).
    @ColumnInfo(name = "voice") @SerialName("voice")
    @Serializable(with = JsonAsStringSerializer::class) val voice: String? = null,
    // #EXP-1990 (agent-settings.json `groupChat`, [MIGRATION_133_134]): a
    // team agent's group chat root (null = none yet, or the server switch
    // is off); [com.exponential.app.domain.AgentSettings.agentChatOf] reads it.
    @ColumnInfo(name = "group_chat_id") @SerialName("group_chat_id") @JsonNames("groupChatId") val groupChatId: String? = null,
) {
    /** #EXP-1847: [voice] parsed (null / malformed = none of its own). */
    val agentVoice: com.exponential.app.domain.AgentVoiceLike
        get() = com.exponential.app.domain.AgentVoiceLike.parse(voice)

    /** #EXP-1661: [skillIds] as ids (null / malformed = none). */
    val skillIdList: List<String> get() = parseJsonStringList(skillIds)

    /** #EXP-1793: [mcpServerIds] as ids (null / malformed = none). */
    val mcpServerIdList: List<String> get() = parseJsonStringList(mcpServerIds)

    /** #EXP-1730: [defaults] parsed (null / malformed = no picks). */
    val runnerDefaults: AgentDefaults get() = AgentDefaults.parse(defaults)

    /** S-3: the member's own Assistant (brand mark, orchestrator + voice). */
    val isAssistant: Boolean get() = role == com.exponential.app.domain.DomainContract.agentRoleAssistant
}

/**
 * #EXP-1730 (db-schema `AgentDefaults`): an agent's runner defaults, the picks
 * every run of it starts with (`agents.defaults` jsonb). Blank strings read as
 * null; a missing or malformed object = no picks.
 */
data class AgentDefaults(
    val deviceId: String? = null,
    val cli: String? = null,
    val account: String? = null,
    val model: String? = null,
) {
    companion object {
        val NONE = AgentDefaults()

        fun parse(raw: String?): AgentDefaults {
            if (raw.isNullOrBlank()) return NONE
            val element = runCatching { kotlinx.serialization.json.Json.parseToJsonElement(raw) }.getOrNull()
            val obj = element as? kotlinx.serialization.json.JsonObject ?: return NONE
            fun text(key: String): String? =
                (obj[key] as? kotlinx.serialization.json.JsonPrimitive)
                    ?.takeIf { it.isString }?.content?.takeIf { it.isNotBlank() }
            return AgentDefaults(
                deviceId = text("deviceId"),
                cli = text("cli"),
                account = text("account"),
                model = text("model"),
            )
        }
    }
}

// NEW-2: an event (free-text `name`, raw jsonb `payload`), team-scoped;
// `emitted_by` = contract `eventEmitter` (session | user | server).
@Entity(
    tableName = "events",
    indices = [Index("team_id")],
)
@Serializable
data class EventEntity(
    @PrimaryKey val id: String,
    @ColumnInfo(name = "team_id") @SerialName("team_id") @JsonNames("teamId") val teamId: String = "",
    val name: String = "",
    @ColumnInfo(name = "payload") @SerialName("payload")
    @Serializable(with = JsonAsStringSerializer::class) val payload: String? = null,
    @ColumnInfo(name = "emitted_by") @SerialName("emitted_by") @JsonNames("emittedBy") val emittedBy: String = "",
    @ColumnInfo(name = "session_id") @SerialName("session_id") @JsonNames("sessionId") val sessionId: String? = null,
    @ColumnInfo(name = "user_id") @SerialName("user_id") @JsonNames("userId") val userId: String? = null,
    @ColumnInfo(name = "created_at") @SerialName("created_at") @JsonNames("createdAt") val createdAt: String = "",
)

// VAPP-110: a team's APP (fixtures/apps.json): a declarative Exponential UI
// package, the HEAD version's `package` riding along as raw jsonb TEXT (the
// editor's preview repaints from it); `head_version` 0 = no version yet;
// `deleted_at` = the trash mirror (hidden).
@Entity(
    tableName = "apps",
    indices = [Index("team_id")],
)
@Serializable
data class AppEntity(
    @PrimaryKey val id: String,
    @ColumnInfo(name = "team_id") @SerialName("team_id") @JsonNames("teamId") val teamId: String = "",
    val slug: String = "",
    val name: String = "",
    val icon: String? = null,
    val color: String? = null,
    val description: String = "",
    @ColumnInfo(name = "package") @SerialName("package")
    @Serializable(with = JsonAsStringSerializer::class) val packageJson: String? = null,
    @ColumnInfo(name = "head_version") @SerialName("head_version") @JsonNames("headVersion")
    @Serializable(with = PgIntSerializer::class) val headVersion: Int? = 0,
    // eApps V1 (#VAPP-210): `package` above = the PUBLISHED version's package
    // (null = never published); the published version's number (0 = never)
    // and the HEAD's package while it is ahead (null when head = published,
    // so `draftPackageJson ?: packageJson` is always the head).
    @ColumnInfo(name = "published_version") @SerialName("published_version") @JsonNames("publishedVersion")
    @Serializable(with = PgIntSerializer::class) val publishedVersion: Int? = 0,
    @ColumnInfo(name = "draft_package") @SerialName("draft_package") @JsonNames("draftPackage")
    @Serializable(with = JsonAsStringSerializer::class) val draftPackageJson: String? = null,
    // Release train 2026-10-23: apps.created_by is nullable server-side (migration 0186, ON DELETE SET NULL); Room keeps NOT NULL, "" means no creator.
    @ColumnInfo(name = "created_by") @SerialName("created_by") @JsonNames("createdBy")
    @Serializable(with = NullAsEmptyStringSerializer::class) val createdBy: String = "",
    // VAPP-120: the typed actions the app may run as the viewer without asking
    // (a JSON string[] of exact `exponential.<noun>.<op>` names; "[]" = none).
    @ColumnInfo(name = "granted_tools") @SerialName("granted_tools") @JsonNames("grantedTools")
    @Serializable(with = JsonAsStringSerializer::class) val grantedTools: String? = "[]",
    // #EXP-1730 phase A ([MIGRATION_120_121]): the app's agent (its editor =
    // the agent's root session); NULL = a standalone app.
    @ColumnInfo(name = "agent_id") @SerialName("agent_id") @JsonNames("agentId") val agentId: String? = null,
    // #VAPP-324 ([MIGRATION_141_142]): the format 7 envelopes, the ONLY
    // packages the app reads: `express` = the published one, `express_draft`
    // = the head while it is ahead (so `expressDraft ?: express` is the
    // head), `express_hash` = the published one's `blake3:` address.
    @ColumnInfo(name = "express") @SerialName("express")
    @Serializable(with = JsonAsStringSerializer::class) val express: String? = null,
    @ColumnInfo(name = "express_draft") @SerialName("express_draft") @JsonNames("expressDraft")
    @Serializable(with = JsonAsStringSerializer::class) val expressDraft: String? = null,
    @ColumnInfo(name = "express_hash") @SerialName("express_hash") @JsonNames("expressHash") val expressHash: String? = null,
    @ColumnInfo(name = "deleted_at") @SerialName("deleted_at") @JsonNames("deletedAt") val deletedAt: String? = null,
    @ColumnInfo(name = "created_at") @SerialName("created_at") @JsonNames("createdAt") val createdAt: String = "",
    @ColumnInfo(name = "updated_at") @SerialName("updated_at") @JsonNames("updatedAt") val updatedAt: String = "",
)

// VAPP-110: one version of an app (the Versions list); its `package` stays
// behind the shape (tRPC `apps.get {version}` on demand).
@Entity(
    tableName = "app_versions",
    indices = [Index("app_id"), Index("team_id")],
)
@Serializable
data class AppVersionEntity(
    @PrimaryKey val id: String,
    @ColumnInfo(name = "app_id") @SerialName("app_id") @JsonNames("appId") val appId: String = "",
    @ColumnInfo(name = "team_id") @SerialName("team_id") @JsonNames("teamId") val teamId: String = "",
    @Serializable(with = PgIntSerializer::class) val number: Int? = 0,
    val note: String? = null,
    @ColumnInfo(name = "session_id") @SerialName("session_id") @JsonNames("sessionId") val sessionId: String? = null,
    @ColumnInfo(name = "created_by") @SerialName("created_by") @JsonNames("createdBy") val createdBy: String? = null,
    @ColumnInfo(name = "created_at") @SerialName("created_at") @JsonNames("createdAt") val createdAt: String = "",
    // eApps R8 (#VAPP-233): the record sweep a publish of it started
    // (running | done | failed | superseded; apps.json `migrationCases`).
    @ColumnInfo(name = "migration_state") @SerialName("migration_state") @JsonNames("migrationState") val migrationState: String? = null,
    @ColumnInfo(name = "migration_total", defaultValue = "0") @SerialName("migration_total") @JsonNames("migrationTotal") @Serializable(with = PgIntSerializer::class) val migrationTotal: Int? = 0,
    @ColumnInfo(name = "migration_done", defaultValue = "0") @SerialName("migration_done") @JsonNames("migrationDone") @Serializable(with = PgIntSerializer::class) val migrationDone: Int? = 0,
    @ColumnInfo(name = "migration_error") @SerialName("migration_error") @JsonNames("migrationError") val migrationError: String? = null,
)

// VAPP-122: one RECORD of an app (its own data): a JSON object `data` of a
// `kind` the app's manifest declares. Trash never reaches a client (the
// shape's static predicates), so a delete is the row leaving the shape.
@Entity(
    tableName = "app_records",
    indices = [Index(value = ["app_id", "kind"]), Index("team_id")],
)
@Serializable
data class AppRecordEntity(
    @PrimaryKey val id: String,
    @ColumnInfo(name = "app_id") @SerialName("app_id") @JsonNames("appId") val appId: String = "",
    @ColumnInfo(name = "team_id") @SerialName("team_id") @JsonNames("teamId") val teamId: String = "",
    val kind: String = "",
    @ColumnInfo(name = "data") @SerialName("data")
    @Serializable(with = JsonAsStringSerializer::class) val data: String? = null,
    @ColumnInfo(name = "created_by") @SerialName("created_by") @JsonNames("createdBy") val createdBy: String? = null,
    // VAPP-187: whose record it is (null on a legacy row = `createdBy`) and
    // the last writer.
    @ColumnInfo(name = "author_id") @SerialName("author_id") @JsonNames("authorId") val authorId: String? = null,
    @ColumnInfo(name = "updated_by") @SerialName("updated_by") @JsonNames("updatedBy") val updatedBy: String? = null,
    // #VAPP-229 (via-app.json): the app whose tool created it (set on create
    // only; the Data tab's By cell reads "via <app>").
    @ColumnInfo(name = "via_app_id") @SerialName("via_app_id") @JsonNames("viaAppId") val viaAppId: String? = null,
    // #VAPP-241 (app-share.json): the public link a guest created it through
    // (a By cell reads Guest; phones have no By cell).
    @ColumnInfo(name = "share_name") @SerialName("share_name") @JsonNames("shareName") val shareName: String? = null,
    @ColumnInfo(name = "created_at") @SerialName("created_at") @JsonNames("createdAt") val createdAt: String = "",
    @ColumnInfo(name = "updated_at") @SerialName("updated_at") @JsonNames("updatedAt") val updatedAt: String = "",
)

// VAPP-235 (O1, app-records.json `outbox`): the OFFLINE OUTBOX, one row per
// app host record write (`records_upsert` / `delete` / `batch`), LOCAL ONLY
// (no shape): [writeId] = the client uuid the replay carries (the server's
// dedupe key), [seq] = enqueue order (FIFO), [writes] = the entry's writes as
// JSON, [state] = `pending` | `acked` ([ackedAt] = when the server took it;
// an acked row keeps overlaying until the shape reflects it).
@Entity(
    tableName = "app_record_outbox",
    indices = [Index("app_id")],
)
data class AppRecordOutboxEntity(
    @PrimaryKey @ColumnInfo(name = "write_id") val writeId: String,
    val seq: Long,
    @ColumnInfo(name = "app_id") val appId: String,
    val call: String,
    val writes: String,
    val at: String,
    val state: String,
    @ColumnInfo(name = "acked_at") val ackedAt: String? = null,
)

// #FEED-237 (message-delivery.json): the LOCAL session outbox (no shape): a
// person's message from the press until its synced row takes its place.
// [state] = `sending` | `failed`; [messageId] = the row the server stored
// (null until `sessions.send` answers); [attachmentIds] = the uploads that
// already landed, comma-joined (a resend after a restart carries them);
// [pendingFiles] (v127) = the picked files not uploaded yet, a JSON list of
// `OutboxFile` {filename, contentType, path} whose bytes sit under the app's
// files dir (`outbox/<clientId>/<n>`), so a restart resumes the uploads.
@Entity(
    tableName = "outbox",
    indices = [Index("session_id")],
)
data class OutboxEntity(
    @PrimaryKey @ColumnInfo(name = "client_id") val clientId: String,
    @ColumnInfo(name = "session_id") val sessionId: String,
    val text: String,
    @ColumnInfo(name = "created_at") val createdAt: String,
    val state: String,
    @ColumnInfo(name = "message_id") val messageId: String? = null,
    @ColumnInfo(name = "attachment_ids") val attachmentIds: String? = null,
    @ColumnInfo(name = "pending_files") val pendingFiles: String? = null,
) {
    val attachmentIdList: List<String> get() = attachmentIds?.split(',')?.filter { it.isNotBlank() }.orEmpty()
}

// NEW-2: a saved prompt (replaces actions): name + curated icon; the body is
// server-only (tRPC `prompts.get`).
@Entity(
    tableName = "prompts",
    indices = [Index("team_id")],
)
@Serializable
data class PromptEntity(
    @PrimaryKey val id: String,
    @ColumnInfo(name = "team_id") @SerialName("team_id") @JsonNames("teamId") val teamId: String = "",
    val name: String = "",
    val icon: String? = null,
    @ColumnInfo(name = "sort_order") @SerialName("sort_order") @JsonNames("sortOrder") val sortOrder: Double = 0.0,
    @ColumnInfo(name = "created_at") @SerialName("created_at") @JsonNames("createdAt") val createdAt: String = "",
    @ColumnInfo(name = "updated_at") @SerialName("updated_at") @JsonNames("updatedAt") val updatedAt: String = "",
)

// #EXP-1661: a team SKILL (fixtures/skills.json): name, description, the
// Default flag; the SKILL.md body is server-only (tRPC `skills.get`).
@Entity(
    tableName = "skills",
    indices = [Index("team_id")],
)
@Serializable
data class SkillEntity(
    @PrimaryKey val id: String,
    @ColumnInfo(name = "team_id") @SerialName("team_id") @JsonNames("teamId") val teamId: String = "",
    val name: String = "",
    val description: String = "",
    @ColumnInfo(name = "enabled_by_default", defaultValue = "0") @SerialName("enabled_by_default")
    @JsonNames("enabledByDefault") val enabledByDefault: PgBool = false,
    // #VAPP-213: a built-in (shipped, read-only; the list pill reads Built-in).
    @ColumnInfo(name = "builtin", defaultValue = "0") @SerialName("builtin") val builtin: PgBool = false,
    @ColumnInfo(name = "created_by_id") @SerialName("created_by_id") @JsonNames("createdById") val createdById: String? = null,
    @ColumnInfo(name = "created_at") @SerialName("created_at") @JsonNames("createdAt") val createdAt: String = "",
    @ColumnInfo(name = "updated_at") @SerialName("updated_at") @JsonNames("updatedAt") val updatedAt: String = "",
)

// EXP-1291: a chat's issues (n ↔ n), always on the ROOT session. Hidden
// with the issue's board server-side (static trash/archive predicates).
@Entity(
    tableName = "session_issues",
    indices = [Index("session_id"), Index("issue_id"), Index("team_id")],
)
@Serializable
data class SessionIssueEntity(
    @PrimaryKey val id: String,
    @ColumnInfo(name = "session_id") @SerialName("session_id") @JsonNames("sessionId") val sessionId: String = "",
    @ColumnInfo(name = "issue_id") @SerialName("issue_id") @JsonNames("issueId") val issueId: String = "",
    @ColumnInfo(name = "team_id") @SerialName("team_id") @JsonNames("teamId") val teamId: String = "",
    // Contract `sessionIssueSource`: user | agent.
    val source: String = com.exponential.app.domain.DomainContract.sessionIssueSourceUser,
    @ColumnInfo(name = "added_by") @SerialName("added_by") @JsonNames("addedBy") val addedBy: String? = null,
    @ColumnInfo(name = "added_by_session_id") @SerialName("added_by_session_id") @JsonNames("addedBySessionId")
    val addedBySessionId: String? = null,
    @ColumnInfo(name = "sort_order") @SerialName("sort_order") @JsonNames("sortOrder") val sortOrder: Double = 0.0,
    @ColumnInfo(name = "created_at") @SerialName("created_at") @JsonNames("createdAt") val createdAt: String = "",
    @ColumnInfo(name = "updated_at") @SerialName("updated_at") @JsonNames("updatedAt") val updatedAt: String = "",
)

// EXP-1291: the Conversation — one row per person message, agent turn reply
// and card. `consumed_at` NULL on a person's message = still queued (the
// queue bar ×4). `card` = raw jsonb TEXT (`{kind, …}`, contract
// `messageCardKind`); unknown kinds render nothing.
@Entity(
    tableName = "messages",
    // v123: (root_id, created_at, id) = a chat's newest page and its
    // result cards are range reads in transcript order (no sort of the tree).
    indices = [Index("conversation_id"), Index("session_id"), Index("root_id", "created_at", "id"), Index("team_id")],
)
@Serializable
data class MessageEntity(
    @PrimaryKey val id: String,
    // NEW-8: the conversation the row lives in (kept as synced; nothing reads
    // it since #EXP-1730 phase A, phase B drops it server-side).
    @ColumnInfo(name = "conversation_id") @SerialName("conversation_id") @JsonNames("conversationId")
    val conversationId: String = "",
    // #EXP-1730 phase A ([MIGRATION_120_121]): the session the row lives in
    // (trigger-kept beside conversation_id; NULL only on a dm/channel row).
    // Every reader keys a message by it.
    @ColumnInfo(name = "session_id") @SerialName("session_id") @JsonNames("sessionId")
    val sessionId: String? = null,
    @ColumnInfo(name = "root_id") @SerialName("root_id") @JsonNames("rootId") val rootId: String = "",
    @ColumnInfo(name = "team_id") @SerialName("team_id") @JsonNames("teamId") val teamId: String = "",
    // Contract `messageAuthorKind`: user | agent | system.
    @ColumnInfo(name = "author_kind") @SerialName("author_kind") @JsonNames("authorKind")
    val authorKind: String = com.exponential.app.domain.DomainContract.messageAuthorKindSystem,
    @ColumnInfo(name = "author_id") @SerialName("author_id") @JsonNames("authorId") val authorId: String? = null,
    // EXP-1323: the SESSION that posted it (a child asking its parent, a
    // child's report); NULL = a person or the server.
    @ColumnInfo(name = "author_session_id") @SerialName("author_session_id") @JsonNames("authorSessionId")
    val authorSessionId: String? = null,
    val body: String = "",
    @ColumnInfo(name = "card") @SerialName("card")
    @Serializable(with = JsonAsStringSerializer::class) val card: String? = null,
    // #EXP-1682: the files the message carries in the clear (a nullable
    // Postgres uuid[]). Kept as the wire text (Electric's `{a,b}` literal or
    // a JSON array) so a partial update binds as-is; read [attachmentIdList].
    @ColumnInfo(name = "attachment_ids") @SerialName("attachment_ids") @JsonNames("attachmentIds")
    @Serializable(with = JsonAsStringSerializer::class) val attachmentIds: String? = null,
    @ColumnInfo(name = "answered_at") @SerialName("answered_at") @JsonNames("answeredAt") val answeredAt: String? = null,
    @ColumnInfo(name = "consumed_at") @SerialName("consumed_at") @JsonNames("consumedAt") val consumedAt: String? = null,
    // #FEED-237 ([MIGRATION_125_126], message-delivery.json): the DEVICE
    // received the pending person message (its one check); NULL = not yet.
    @ColumnInfo(name = "delivered_at") @SerialName("delivered_at") @JsonNames("deliveredAt") val deliveredAt: String? = null,
    @ColumnInfo(name = "created_at") @SerialName("created_at") @JsonNames("createdAt") val createdAt: String = "",
    @ColumnInfo(name = "updated_at") @SerialName("updated_at") @JsonNames("updatedAt") val updatedAt: String = "",
) {
    /** #EXP-1682: [attachmentIds] as ids (null / malformed = none). */
    val attachmentIdList: List<String> get() = attachmentIds?.let(PgUuidArraySerializer::parseText).orEmpty()
}

// EXP-1323: the viewer's read mark of one session (a chat = its root's
// row), upserted by `sessions.markRead` when a chat or a session view opens.
// Static per user (`user_id = me`), never trash-scoped; a row only
// matters beside a synced session.
@Entity(
    tableName = "session_reads",
    indices = [Index("session_id")],
)
@Serializable
data class SessionReadEntity(
    @PrimaryKey val id: String,
    @ColumnInfo(name = "user_id") @SerialName("user_id") @JsonNames("userId") val userId: String = "",
    @ColumnInfo(name = "session_id") @SerialName("session_id") @JsonNames("sessionId") val sessionId: String = "",
    @ColumnInfo(name = "read_at") @SerialName("read_at") @JsonNames("readAt") val readAt: String = "",
    // #EXP-1388: the viewer archived the chat (per viewer, on the root's row).
    @ColumnInfo(name = "archived_at") @SerialName("archived_at") @JsonNames("archivedAt") val archivedAt: String? = null,
    // Still in the shape for old clients (#FEED-191), read by nothing here; a
    // later migration removes it.
    @ColumnInfo(name = "story_seen_at") @SerialName("story_seen_at") @JsonNames("storySeenAt") val storySeenAt: String? = null,
    @ColumnInfo(name = "created_at") @SerialName("created_at") @JsonNames("createdAt") val createdAt: String = "",
    @ColumnInfo(name = "updated_at") @SerialName("updated_at") @JsonNames("updatedAt") val updatedAt: String = "",
)

// EXP-1291: a pull request (all PR + branch state lives here, never on
// issues). Team-visible. `base_pull_request_id` = the open PR this one is
// stacked on (native GitHub stacks).
@Entity(
    tableName = "pull_requests",
    indices = [Index("team_id"), Index("root_session_id"), Index("session_id")],
)
@Serializable
data class PullRequestEntity(
    @PrimaryKey val id: String,
    @ColumnInfo(name = "team_id") @SerialName("team_id") @JsonNames("teamId") val teamId: String = "",
    @ColumnInfo(name = "root_session_id") @SerialName("root_session_id") @JsonNames("rootSessionId") val rootSessionId: String? = null,
    @ColumnInfo(name = "session_id") @SerialName("session_id") @JsonNames("sessionId") val sessionId: String? = null,
    @ColumnInfo(name = "repository_id") @SerialName("repository_id") @JsonNames("repositoryId") val repositoryId: String = "",
    @Serializable(with = PgIntSerializer::class) val number: Int? = null,
    val url: String = "",
    val title: String? = null,
    val head: String = "",
    val base: String = "",
    @ColumnInfo(name = "base_pull_request_id") @SerialName("base_pull_request_id") @JsonNames("basePullRequestId")
    val basePullRequestId: String? = null,
    // Contract `prState`: open | merged | closed.
    val state: String = com.exponential.app.domain.DomainContract.prStateOpen,
    @ColumnInfo(name = "merged_at") @SerialName("merged_at") @JsonNames("mergedAt") val mergedAt: String? = null,
    // #EXP-1610/1611: contract `prChecksState` (none | pending | success |
    // failure), the aggregate over its `pull_request_checks` rows.
    @ColumnInfo(name = "checks_state", defaultValue = "'none'") @SerialName("checks_state") @JsonNames("checksState")
    val checksState: String = com.exponential.app.domain.DomainContract.prChecksStateNone,
    // #EXP-1710 (merge-train.json STATE, [MIGRATION_118_119]): the merge
    // train's state of the PR (contract prMergeState), what a `checks` PR
    // still waits for, bounces, the hold reason (person | bounces |
    // timeout), the 24 h clock, an owner's Merge now, the queue place
    // (`Queued · 2nd`) and the testing run (`Testing with N` = the other
    // synced PRs sharing it).
    @ColumnInfo(name = "merge_state", defaultValue = "'checks'") @SerialName("merge_state") @JsonNames("mergeState")
    val mergeState: String = "checks",
    @ColumnInfo(name = "merge_wait") @SerialName("merge_wait") @JsonNames("mergeWait") val mergeWait: String? = null,
    @ColumnInfo(name = "merge_attempts") @SerialName("merge_attempts") @JsonNames("mergeAttempts")
    @Serializable(with = PgIntSerializer::class) val mergeAttempts: Int? = null,
    @ColumnInfo(name = "merge_hold") @SerialName("merge_hold") @JsonNames("mergeHold") val mergeHold: String? = null,
    @ColumnInfo(name = "merge_queued_since") @SerialName("merge_queued_since") @JsonNames("mergeQueuedSince")
    val mergeQueuedSince: String? = null,
    @ColumnInfo(name = "merge_now", defaultValue = "0") @SerialName("merge_now") @JsonNames("mergeNow") val mergeNow: PgBool = false,
    @ColumnInfo(name = "merge_position") @SerialName("merge_position") @JsonNames("mergePosition")
    @Serializable(with = PgIntSerializer::class) val mergePosition: Int? = null,
    @ColumnInfo(name = "merge_train_id") @SerialName("merge_train_id") @JsonNames("mergeTrainId") val mergeTrainId: String? = null,
    @ColumnInfo(name = "created_at") @SerialName("created_at") @JsonNames("createdAt") val createdAt: String = "",
    @ColumnInfo(name = "updated_at") @SerialName("updated_at") @JsonNames("updatedAt") val updatedAt: String = "",
)

// #EXP-1610/1611: one CI check per NAME at a PR's head commit (the chat
// header's Checks submenu, the Merge pill). Team-visible like pull_requests;
// the server-only `queued_flagged_at` stays behind the shape's allowlist.
@Entity(
    tableName = "pull_request_checks",
    indices = [Index("pull_request_id"), Index("team_id")],
)
@Serializable
data class PullRequestCheckEntity(
    @PrimaryKey val id: String,
    @ColumnInfo(name = "team_id") @SerialName("team_id") @JsonNames("teamId") val teamId: String = "",
    @ColumnInfo(name = "pull_request_id") @SerialName("pull_request_id") @JsonNames("pullRequestId") val pullRequestId: String = "",
    @ColumnInfo(name = "head_sha") @SerialName("head_sha") @JsonNames("headSha") val headSha: String = "",
    val name: String = "",
    // Contract `prCheckStatus`: queued | in_progress | completed.
    val status: String = com.exponential.app.domain.DomainContract.prCheckStatusQueued,
    // Contract `prCheckConclusion`; null until completed.
    val conclusion: String? = null,
    @ColumnInfo(defaultValue = "0") val required: PgBool = false,
    @ColumnInfo(name = "started_at") @SerialName("started_at") @JsonNames("startedAt") val startedAt: String? = null,
    @ColumnInfo(name = "completed_at") @SerialName("completed_at") @JsonNames("completedAt") val completedAt: String? = null,
    @ColumnInfo(name = "details_url") @SerialName("details_url") @JsonNames("detailsUrl") val detailsUrl: String? = null,
    @ColumnInfo(name = "created_at") @SerialName("created_at") @JsonNames("createdAt") val createdAt: String = "",
    @ColumnInfo(name = "updated_at") @SerialName("updated_at") @JsonNames("updatedAt") val updatedAt: String = "",
)

// #EXP-1617 / #EXP-1804 (ci-run.json): one run of our own CI, member-only by
// team. Every synced column is display data (the run page).
@Entity(
    tableName = "ci_runs",
    indices = [Index("team_id")],
)
@Serializable
data class CiRunEntity(
    @PrimaryKey val id: String,
    @ColumnInfo(name = "team_id") @SerialName("team_id") @JsonNames("teamId") val teamId: String = "",
    @ColumnInfo(name = "repository_id") @SerialName("repository_id") @JsonNames("repositoryId") val repositoryId: String = "",
    @Serializable(with = PgIntSerializer::class) val number: Int? = null,
    val name: String = "",
    val sha: String = "",
    val ref: String? = null,
    val trigger: String = "",
    @ColumnInfo(name = "pull_request_id") @SerialName("pull_request_id") @JsonNames("pullRequestId") val pullRequestId: String? = null,
    // pending | success | failure (the rollup over the jobs).
    val state: String = "pending",
    // The pipeline file did not plan (the page's error Alert).
    val error: String? = null,
    @ColumnInfo(name = "rerun_of") @SerialName("rerun_of") @JsonNames("rerunOf") val rerunOf: String? = null,
    @ColumnInfo(name = "created_by_user_id") @SerialName("created_by_user_id") @JsonNames("createdByUserId") val createdByUserId: String? = null,
    @ColumnInfo(name = "started_at") @SerialName("started_at") @JsonNames("startedAt") val startedAt: String? = null,
    @ColumnInfo(name = "completed_at") @SerialName("completed_at") @JsonNames("completedAt") val completedAt: String? = null,
    // #EXP-2172 ([MIGRATION_135_136]): `exponential` (ours) | `github` (a
    // GitHub Actions workflow run): its run id, page, attempt and the
    // installation's Actions access (`read` | `write`; null = unknown).
    @ColumnInfo(defaultValue = "'exponential'") val provider: String = "exponential",
    @ColumnInfo(name = "external_id") @SerialName("external_id") @JsonNames("externalId") val externalId: String? = null,
    @ColumnInfo(name = "external_url") @SerialName("external_url") @JsonNames("externalUrl") val externalUrl: String? = null,
    @ColumnInfo(name = "external_attempt") @SerialName("external_attempt") @JsonNames("externalAttempt")
    @Serializable(with = PgIntSerializer::class) val externalAttempt: Int? = null,
    @ColumnInfo(name = "external_access") @SerialName("external_access") @JsonNames("externalAccess") val externalAccess: String? = null,
    // #EXP-2172 redesign ([MIGRATION_136_137]): what the run is about (the
    // commit / PR line); null = the pipeline's name stands in.
    val title: String? = null,
    // #EXP-2214 ([MIGRATION_137_138]): the merge queue run this CI run tests
    // (trigger merge_train); null for every other run.
    @ColumnInfo(name = "merge_train_id") @SerialName("merge_train_id") @JsonNames("mergeTrainId") val mergeTrainId: String? = null,
    @ColumnInfo(name = "created_at") @SerialName("created_at") @JsonNames("createdAt") val createdAt: String = "",
    @ColumnInfo(name = "updated_at") @SerialName("updated_at") @JsonNames("updatedAt") val updatedAt: String = "",
)

// #EXP-2214 (ci-page.json MERGE QUEUE TAB, [MIGRATION_137_138]): one merge
// queue run, member-only by team: what is tested (`units` = PR ids per unit,
// jsonb kept as JSON text), on which base commit, the attempt and the bisect
// halves still to go (`pending`, JSON text). heads, run_ref, conflicts and
// error stay server-only behind the shape's allowlist.
@Entity(
    tableName = "merge_trains",
    indices = [Index("team_id"), Index("repository_id")],
)
@Serializable
data class MergeTrainEntity(
    @PrimaryKey val id: String,
    @ColumnInfo(name = "team_id") @SerialName("team_id") @JsonNames("teamId") val teamId: String = "",
    @ColumnInfo(name = "repository_id") @SerialName("repository_id") @JsonNames("repositoryId") val repositoryId: String = "",
    val base: String = "",
    @ColumnInfo(name = "base_sha") @SerialName("base_sha") @JsonNames("baseSha") val baseSha: String? = null,
    @Serializable(with = JsonAsStringSerializer::class) val units: String? = null,
    // dispatching | composing | testing | green | landed | red | conflict | cancelled | error
    val state: String = "",
    @ColumnInfo(defaultValue = "0") @Serializable(with = PgIntSerializer::class) val attempt: Int? = null,
    @ColumnInfo(name = "bisect_of") @SerialName("bisect_of") @JsonNames("bisectOf") val bisectOf: String? = null,
    @Serializable(with = JsonAsStringSerializer::class) val pending: String? = null,
    @ColumnInfo(defaultValue = "0") val untested: PgBool = false,
    @ColumnInfo(name = "tested_sha") @SerialName("tested_sha") @JsonNames("testedSha") val testedSha: String? = null,
    @ColumnInfo(name = "finished_at") @SerialName("finished_at") @JsonNames("finishedAt") val finishedAt: String? = null,
    @ColumnInfo(name = "created_at") @SerialName("created_at") @JsonNames("createdAt") val createdAt: String = "",
    @ColumnInfo(name = "updated_at") @SerialName("updated_at") @JsonNames("updatedAt") val updatedAt: String = "",
)

// #EXP-2214 ([MIGRATION_137_138]): the merge queue's history (Landed, Sent
// back), member-only by team; written only by the server's worker. `kind` =
// landed | failing | conflict | held | merge_now | resumed; `checks` and
// `files` = jsonb string arrays kept as JSON text.
@Entity(
    tableName = "merge_train_events",
    indices = [Index("team_id"), Index("repository_id"), Index("merge_train_id")],
)
@Serializable
data class MergeTrainEventEntity(
    @PrimaryKey val id: String,
    @ColumnInfo(name = "team_id") @SerialName("team_id") @JsonNames("teamId") val teamId: String = "",
    @ColumnInfo(name = "repository_id") @SerialName("repository_id") @JsonNames("repositoryId") val repositoryId: String = "",
    @ColumnInfo(name = "pull_request_id") @SerialName("pull_request_id") @JsonNames("pullRequestId") val pullRequestId: String = "",
    @ColumnInfo(name = "merge_train_id") @SerialName("merge_train_id") @JsonNames("mergeTrainId") val mergeTrainId: String? = null,
    val kind: String = "",
    val base: String = "",
    @ColumnInfo(defaultValue = "0") @Serializable(with = PgIntSerializer::class) val attempt: Int? = null,
    val reason: String? = null,
    @Serializable(with = JsonAsStringSerializer::class) val checks: String? = null,
    @ColumnInfo(name = "ci_job_id") @SerialName("ci_job_id") @JsonNames("ciJobId") val ciJobId: String? = null,
    @ColumnInfo(name = "job_url") @SerialName("job_url") @JsonNames("jobUrl") val jobUrl: String? = null,
    @Serializable(with = JsonAsStringSerializer::class) val files: String? = null,
    val sha: String? = null,
    @ColumnInfo(name = "by_user_id") @SerialName("by_user_id") @JsonNames("byUserId") val byUserId: String? = null,
    @ColumnInfo(name = "created_at") @SerialName("created_at") @JsonNames("createdAt") val createdAt: String = "",
)

// #EXP-1617 / #EXP-1804: one planned check of a CI run. The server-only
// columns (spec, the job token, dispatch/beat stamps, log chunks) stay behind
// the shape's allowlist; the log is read on demand (`ci.log`), never synced.
// The jsonb columns ride as raw JSON text.
@Entity(
    tableName = "ci_jobs",
    indices = [Index("run_id"), Index("team_id"), Index("runner_device_id")],
)
@Serializable
data class CiJobEntity(
    @PrimaryKey val id: String,
    @ColumnInfo(name = "team_id") @SerialName("team_id") @JsonNames("teamId") val teamId: String = "",
    @ColumnInfo(name = "run_id") @SerialName("run_id") @JsonNames("runId") val runId: String = "",
    val key: String = "",
    val check: String = "",
    @Serializable(with = PgIntSerializer::class) val position: Int? = null,
    @ColumnInfo(name = "runs_on") @SerialName("runs_on") @JsonNames("runsOn")
    @Serializable(with = JsonAsStringSerializer::class) val runsOn: String? = null,
    @Serializable(with = JsonAsStringSerializer::class) val needs: String? = null,
    @Serializable(with = JsonAsStringSerializer::class) val matrix: String? = null,
    @ColumnInfo(name = "timeout_min") @SerialName("timeout_min") @JsonNames("timeoutMin")
    @Serializable(with = PgIntSerializer::class) val timeoutMin: Int? = null,
    // Contract `prCheckStatus` / `prCheckConclusion`.
    val status: String = com.exponential.app.domain.DomainContract.prCheckStatusQueued,
    val conclusion: String? = null,
    val reason: String? = null,
    @ColumnInfo(name = "runner_device_id") @SerialName("runner_device_id") @JsonNames("runnerDeviceId") val runnerDeviceId: String? = null,
    @Serializable(with = JsonAsStringSerializer::class) val steps: String? = null,
    @ColumnInfo(name = "log_key") @SerialName("log_key") @JsonNames("logKey") val logKey: String? = null,
    @ColumnInfo(name = "log_bytes") @SerialName("log_bytes") @JsonNames("logBytes")
    @Serializable(with = PgIntSerializer::class) val logBytes: Int? = null,
    @ColumnInfo(name = "queued_at") @SerialName("queued_at") @JsonNames("queuedAt") val queuedAt: String? = null,
    @ColumnInfo(name = "started_at") @SerialName("started_at") @JsonNames("startedAt") val startedAt: String? = null,
    @ColumnInfo(name = "completed_at") @SerialName("completed_at") @JsonNames("completedAt") val completedAt: String? = null,
    // #EXP-2172 ([MIGRATION_135_136]): a GitHub Actions job (its log is read
    // from GitHub on demand).
    @ColumnInfo(defaultValue = "'exponential'") val provider: String = "exponential",
    @ColumnInfo(name = "external_id") @SerialName("external_id") @JsonNames("externalId") val externalId: String? = null,
    @ColumnInfo(name = "external_url") @SerialName("external_url") @JsonNames("externalUrl") val externalUrl: String? = null,
    @ColumnInfo(name = "created_at") @SerialName("created_at") @JsonNames("createdAt") val createdAt: String = "",
    @ColumnInfo(name = "updated_at") @SerialName("updated_at") @JsonNames("updatedAt") val updatedAt: String = "",
)

// EXP-1291: which issues a PR closes (n ↔ n).
@Entity(
    tableName = "pull_request_issues",
    indices = [Index("pull_request_id"), Index("issue_id"), Index("team_id")],
)
@Serializable
data class PullRequestIssueEntity(
    @PrimaryKey val id: String,
    @ColumnInfo(name = "pull_request_id") @SerialName("pull_request_id") @JsonNames("pullRequestId") val pullRequestId: String = "",
    @ColumnInfo(name = "issue_id") @SerialName("issue_id") @JsonNames("issueId") val issueId: String = "",
    @ColumnInfo(name = "team_id") @SerialName("team_id") @JsonNames("teamId") val teamId: String = "",
    @ColumnInfo(name = "created_at") @SerialName("created_at") @JsonNames("createdAt") val createdAt: String = "",
    @ColumnInfo(name = "updated_at") @SerialName("updated_at") @JsonNames("updatedAt") val updatedAt: String = "",
)

@Entity(tableName = "electric_offsets")
data class ElectricOffsetEntity(
    @PrimaryKey @ColumnInfo(name = "shape") val shape: String,
    val handle: String,
    val offset: String,
    // True once an up-to-date control was seen — only then may polls long-poll
    // with live=true; catch-up polls stay non-live per the Electric protocol.
    @ColumnInfo(name = "is_live") val isLive: Boolean = false,
    // Set when Electric told us to re-snapshot (409/400 or an inline
    // must-refetch) and cleared once the snapshot lands. The rows are NOT wiped
    // when this is set: the next poll requests offset=-1 and prepends the wipe
    // to its own batch, so the swap is one transaction and the UI never blanks.
    @ColumnInfo(name = "needs_refetch") val needsRefetch: Boolean = false,
)

// #EXP-2171 (sidebar-tree.json `teamItems`, the 34th shape): a team's
// repositories, member-only by team (archived rows drop out server-side). The
// server's columns (provider_config, remote_url, ci_config) stay behind the
// proxy's allowlist. `sync` = jsonb {mode: none|mirror|import, url?,
// lastSyncedAt?, lastError?} kept as JSON text. Every field but the PK
// defaults.
@Entity(
    tableName = "repositories",
    indices = [Index(value = ["team_id"])],
)
@Serializable
data class RepositoryEntity(
    @PrimaryKey val id: String,
    @ColumnInfo(name = "team_id") @SerialName("team_id") @JsonNames("teamId") val teamId: String = "",
    // github | ecode
    val provider: String = "github",
    @ColumnInfo(name = "full_name") @SerialName("full_name") @JsonNames("fullName") val fullName: String = "",
    val slug: String = "",
    val description: String? = null,
    @Serializable(with = JsonAsStringSerializer::class) val sync: String? = null,
    @ColumnInfo(name = "default_branch") @SerialName("default_branch") @JsonNames("defaultBranch") val defaultBranch: String = "main",
    @ColumnInfo(name = "default_branch_override") @SerialName("default_branch_override") @JsonNames("defaultBranchOverride")
    val defaultBranchOverride: String? = null,
    val private: PgBool = false,
    @ColumnInfo(name = "inaccessible_at") @SerialName("inaccessible_at") @JsonNames("inaccessibleAt") val inaccessibleAt: String? = null,
    @ColumnInfo(name = "shared_by_user_id") @SerialName("shared_by_user_id") @JsonNames("sharedByUserId") val sharedByUserId: String? = null,
    @ColumnInfo(name = "sort_order") @SerialName("sort_order") @JsonNames("sortOrder") val sortOrder: Double = 0.0,
    @ColumnInfo(name = "created_at") @SerialName("created_at") @JsonNames("createdAt") val createdAt: String = "",
    @ColumnInfo(name = "updated_at") @SerialName("updated_at") @JsonNames("updatedAt") val updatedAt: String = "",
) {
    /** The row's title: the full name's last segment. */
    val name: String get() = com.exponential.app.domain.SidebarTree.repositoryName(fullName)
}

// #EXP-2328 / #EXP-2329 (design-systems.json): a team DESIGN SYSTEM. `draft` =
// THE one editable draft document (JSON) or null; `revision` = the optimistic
// counter a save names; `published_version` 0 = never published.
@Entity(
    tableName = "design_systems",
    indices = [Index(value = ["team_id"])],
)
@Serializable
data class DesignSystemEntity(
    @PrimaryKey val id: String,
    @ColumnInfo(name = "team_id") @SerialName("team_id") @JsonNames("teamId") val teamId: String = "",
    val name: String = "",
    val description: String = "",
    @Serializable(with = JsonAsStringSerializer::class) val draft: String? = null,
    @Serializable(with = PgIntSerializer::class) val revision: Int? = 1,
    @ColumnInfo(name = "published_version") @SerialName("published_version") @JsonNames("publishedVersion")
    @Serializable(with = PgIntSerializer::class) val publishedVersion: Int? = 0,
    @ColumnInfo(name = "created_by_id") @SerialName("created_by_id") @JsonNames("createdById") val createdById: String? = null,
    @ColumnInfo(name = "updated_by_id") @SerialName("updated_by_id") @JsonNames("updatedById") val updatedById: String? = null,
    @ColumnInfo(name = "created_at") @SerialName("created_at") @JsonNames("createdAt") val createdAt: String = "",
    @ColumnInfo(name = "updated_at") @SerialName("updated_at") @JsonNames("updatedAt") val updatedAt: String = "",
) {
    val hasDraft: Boolean get() = draft != null && draft != "null"
}

// #EXP-2328: a published version (immutable); its `document` stays behind the
// shape (tRPC `designSystems.get {id, version}` on demand).
@Entity(
    tableName = "design_system_versions",
    indices = [Index(value = ["team_id"]), Index(value = ["design_system_id"])],
)
@Serializable
data class DesignSystemVersionEntity(
    @PrimaryKey val id: String,
    @ColumnInfo(name = "design_system_id") @SerialName("design_system_id") @JsonNames("designSystemId") val designSystemId: String = "",
    @ColumnInfo(name = "team_id") @SerialName("team_id") @JsonNames("teamId") val teamId: String = "",
    @Serializable(with = PgIntSerializer::class) val number: Int? = 0,
    val note: String? = null,
    @ColumnInfo(name = "published_by_id") @SerialName("published_by_id") @JsonNames("publishedById") val publishedById: String? = null,
    @ColumnInfo(name = "created_at") @SerialName("created_at") @JsonNames("createdAt") val createdAt: String = "",
)

// #EXP-2328: the team default (`repository_id` null) and each repository's
// override (`state` inherit | pinned | none | team).
@Entity(
    tableName = "design_system_defaults",
    indices = [Index(value = ["team_id"])],
)
@Serializable
data class DesignSystemDefaultEntity(
    @PrimaryKey val id: String,
    @ColumnInfo(name = "team_id") @SerialName("team_id") @JsonNames("teamId") val teamId: String = "",
    @ColumnInfo(name = "repository_id") @SerialName("repository_id") @JsonNames("repositoryId") val repositoryId: String? = null,
    val state: String = "",
    @ColumnInfo(name = "design_system_id") @SerialName("design_system_id") @JsonNames("designSystemId") val designSystemId: String? = null,
    @ColumnInfo(name = "version_id") @SerialName("version_id") @JsonNames("versionId") val versionId: String? = null,
    @ColumnInfo(name = "set_by_id") @SerialName("set_by_id") @JsonNames("setById") val setById: String? = null,
    @ColumnInfo(name = "created_at") @SerialName("created_at") @JsonNames("createdAt") val createdAt: String = "",
    @ColumnInfo(name = "updated_at") @SerialName("updated_at") @JsonNames("updatedAt") val updatedAt: String = "",
)

// #EXP-2363 (cloud-device.json, the 36th shape): the member's cloud device,
// member-only (the owner's row, and a row whose devices row is shared with one
// of the caller's teams; a `deleted` row drops out server-side). The server's
// columns (host_id, flags, vm_state, auth_session_id, shared_team_ids) stay
// behind the proxy's allowlist. `tier` s | m; `state` creating | running |
// suspended | resetting | failed | deleted; `queued` = waiting for a host;
// `step` = the create/reset progress step. Every field but the PK defaults.
@Entity(
    tableName = "cloud_devices",
    indices = [Index(value = ["user_id"])],
)
@Serializable
data class CloudDeviceEntity(
    @PrimaryKey val id: String,
    @ColumnInfo(name = "user_id") @SerialName("user_id") @JsonNames("userId") val userId: String = "",
    @ColumnInfo(name = "device_row_id") @SerialName("device_row_id") @JsonNames("deviceRowId") val deviceRowId: String? = null,
    val tier: String = "s",
    val state: String = "creating",
    val queued: PgBool = false,
    val step: String? = null,
    @ColumnInfo(name = "image_version") @SerialName("image_version") @JsonNames("imageVersion") val imageVersion: String? = null,
    @ColumnInfo(name = "period_start") @SerialName("period_start") @JsonNames("periodStart") val periodStart: String = "",
    @ColumnInfo(name = "active_seconds") @SerialName("active_seconds") @JsonNames("activeSeconds") val activeSeconds: Int = 0,
    @ColumnInfo(name = "egress_bytes") @SerialName("egress_bytes") @JsonNames("egressBytes") val egressBytes: Long = 0,
    @ColumnInfo(name = "disk_bytes") @SerialName("disk_bytes") @JsonNames("diskBytes") val diskBytes: Long = 0,
    @ColumnInfo(name = "last_active_at") @SerialName("last_active_at") @JsonNames("lastActiveAt") val lastActiveAt: String? = null,
    @ColumnInfo(name = "created_at") @SerialName("created_at") @JsonNames("createdAt") val createdAt: String = "",
    @ColumnInfo(name = "updated_at") @SerialName("updated_at") @JsonNames("updatedAt") val updatedAt: String = "",
)
