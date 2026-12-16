package com.exponential.app.ui.session

import com.exponential.app.ui.theme.DesignTokens
import com.exponential.app.data.db.observeFirstTitleRowsByRoot
import com.exponential.app.data.db.keyedMessages
import android.text.format.Formatter
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.size
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.State
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.unit.dp
import com.exponential.app.data.api.SteerDevice
import com.exponential.app.data.db.PromptEntity
import com.exponential.app.data.db.BoardEntity
import com.exponential.app.data.db.SessionEntity
import com.exponential.app.data.db.TeamMemberEntity
import com.exponential.app.domain.SessionTree
import com.exponential.app.domain.SettingsNav
import com.exponential.app.ui.components.AgentRunMark
import com.exponential.app.data.db.CommentEntity
import com.exponential.app.data.db.ExponentialDatabase
import com.exponential.app.data.db.IssueEntity
import com.exponential.app.data.db.IssueStatusEntity
import com.exponential.app.data.db.LabelEntity
import com.exponential.app.data.db.scopedQuery
import com.exponential.app.domain.DeviceLiveness
import com.exponential.app.domain.DomainContract
import com.exponential.app.domain.EntityPreview
import com.exponential.app.domain.EntityRef
import com.exponential.app.domain.IssuePriority
import com.exponential.app.domain.IssueStatus
import com.exponential.app.domain.IssueStatusResolver
import com.exponential.app.domain.ResolvedIssueStatus
import com.exponential.app.navigation.EntityTarget
import com.exponential.app.navigation.LocalEntityNavigator
import com.exponential.app.ui.components.BoardIcon
import com.exponential.app.ui.components.EntityChip
import com.exponential.app.ui.components.EntityChipGlyph
import com.exponential.app.ui.components.EntityPreviewCard
import com.exponential.app.ui.components.EntityPreviewRow
import com.exponential.app.ui.components.EntityPreviewSheet
import com.exponential.app.ui.components.GlassPill
import com.exponential.app.ui.components.LabelChip
import com.exponential.app.ui.components.LabelDot
import com.exponential.app.ui.components.PillMode
import com.exponential.app.ui.components.PillSize
import com.exponential.app.ui.components.PriorityIcon
import com.exponential.app.ui.components.StatusIcon
import com.exponential.app.ui.components.TeamAvatar
import com.exponential.app.ui.components.UserAvatar
import com.exponential.app.ui.components.deviceIcon
import com.exponential.app.ui.components.entityConceptIcon
import com.exponential.app.ui.components.commentAuthorName
import com.exponential.app.ui.components.commentCaption
import com.exponential.app.ui.components.userDisplayName
import com.exponential.app.ui.icons.ExpIcons
import com.exponential.app.ui.issue.relativeTime
import com.exponential.app.ui.markdown.LocalAppLinks
import com.exponential.app.ui.markdown.LocalIssueRefs
import com.exponential.app.ui.markdown.MdStyle
import com.exponential.app.ui.parseColor
import com.exponential.app.ui.theme.TextEmphasis
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.flowOf
import kotlinx.coroutines.flow.map
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonArray

/**
 * EXP-920: what a preview sheet resolves its ref against — the account DB the
 * run's screen already queries, the run's team (a ref names a row of THAT
 * team) and the viewer (notifications are per user). Provided by [RunFace];
 * absent = every sheet is the slim card.
 */
class EntityRefResolver(
    val db: Flow<ExponentialDatabase?>,
    val teamId: String?,
    val userId: String?,
    /** #EXP-2097 (agent-settings.json `assistant.chatTeams`): the teams the
     *  chat's lists read; the session's own team while it is synced. */
    val chatTeamIds: List<String> = listOfNotNull(teamId),
) {
    // #EXP-2097: a board, prompt, label or status ref names a row of ITS OWN
    // team (the Assistant's chat sits in a personal team that never syncs),
    // so each resolves by id over every synced row, as issue refs do.
    fun board(boards: List<BoardEntity>, id: String): BoardEntity? = boards.firstOrNull { it.id == id }

    fun prompt(prompts: List<PromptEntity>, id: String): PromptEntity? = prompts.firstOrNull { it.id == id }

    fun label(labels: List<LabelEntity>, id: String): LabelEntity? = labels.firstOrNull { it.id == id }

    /** The status row [id], resolved among its own team's rows (its
     *  pie-clock reads its place among that team's started statuses). */
    fun status(rows: List<IssueStatusEntity>, id: String): ResolvedIssueStatus? {
        val own = rows.firstOrNull { it.id == id }?.teamId ?: return null
        return IssueStatusResolver.teamStatuses(rows.filter { it.teamId == own }).firstOrNull { it.rowId == id }
    }

    /** A member has no team of their own: the role is their row in the
     *  first chat team that has them ([memberships] = the user's rows). */
    fun memberRole(memberships: List<TeamMemberEntity>, userId: String): String? =
        chatTeamIds.firstNotNullOfOrNull { team -> memberships.firstOrNull { it.teamId == team && it.userId == userId } }?.role
}

val LocalEntityRefResolver = staticCompositionLocalOf<EntityRefResolver?> { null }

/**
 * EXP-920: the wrapping row of entity chips under a settled Exponential tool
 * row — one chip per [EntityPreview.groupRefs] group (a `list` ref and the
 * members behind it are ONE chip), each opening [EntityRefPreviewSheet].
 * An issue chip paints its resolved status glyph (the `#IDENTIFIER` chip
 * in the line above does the same); every other kind its concept glyph.
 */
@OptIn(ExperimentalLayoutApi::class)
@Composable
fun EntityRefChips(refs: List<EntityRef>, modifier: Modifier = Modifier) {
    val groups = remember(refs) { EntityPreview.groupRefs(refs) }
    var open by remember { mutableStateOf<EntityPreview.Group?>(null) }
    FlowRow(
        modifier = modifier,
        horizontalArrangement = Arrangement.spacedBy(6.dp),
        verticalArrangement = Arrangement.spacedBy(6.dp),
    ) {
        groups.forEach { group ->
            val ref = group.ref
            EntityChip(
                icon = { EntityRefGlyph(ref) },
                label = EntityPreview.chipLabel(ref),
                detail = EntityPreview.chipDetail(ref),
                monoLabel = ref.kind == "issue" && !ref.identifier.isNullOrBlank(),
                onClick = { open = group },
            )
        }
    }
    open?.let { group ->
        EntityRefPreviewSheet(ref = group.ref, members = group.members, onDismiss = { open = null })
    }
}

/** A chip's glyph: an issue's synced status glyph, else the kind's concept. */
@Composable
private fun EntityRefGlyph(ref: EntityRef) {
    if (ref.kind == "issue") {
        val status = ref.identifier?.let { LocalIssueRefs.current?.resolve(it) }?.resolvedStatus
        if (status != null) {
            StatusIcon(status, size = MdStyle.chipIconSize)
            return
        }
    }
    EntityChipGlyph(conceptGlyph(EntityPreview.refIcon(ref)))
}

private fun conceptGlyph(concept: String): ImageVector =
    entityConceptIcon(concept) ?: ExpIcons.uiChecklist

// ── The sheet ──────────────────────────────────────────────────────────────

/**
 * The phone's hover card: [ref] resolved from the synced rows into an
 * [EntityPreviewCard] inside a [GlassSheet]. A ref this client has not synced
 * (another team's, a trashed board, an unsynced kind) still renders what the
 * answer said — the slim card: eyebrow, label, and Open where the target
 * needs no row.
 */
@Composable
fun EntityRefPreviewSheet(
    ref: EntityRef,
    members: List<EntityRef>,
    onDismiss: () -> Unit,
) {
    val chatTeam = LocalAppLinks.current?.teamId
    val navigator = LocalEntityNavigator.current
    val open: (EntityTarget) -> Unit = { target ->
        onDismiss()
        navigator.open(target)
    }
    val title = when {
        ref.kind == "list" -> EntityPreview.chipLabel(ref)
        ref.kind == "issue" && !ref.identifier.isNullOrBlank() -> ref.identifier.orEmpty()
        else -> capitalizedNoun(ref.kind)
    }
    EntityPreviewSheet(title = title, onDismiss = onDismiss) {
        when (ref.kind) {
            "issue" -> IssueCard(ref, open)
            "board" -> BoardCard(ref, open)
            // NEW-2: prompts replace actions (an old `action` ref resolves
            // against the same synced rows, i.e. usually not at all).
            "prompt", "action" -> PromptCard(ref, open)
            "comment" -> CommentCard(ref, open)
            "session" -> SessionCard(ref, open)
            "label" -> LabelCard(ref, open)
            "status" -> StatusCard(ref, open)
            "device" -> DeviceCard(ref, open)
            "member" -> MemberCard(ref, open)
            "team" -> TeamCard(ref, open)
            "invite" -> InviteCard(ref, open)
            "notification" -> NotificationCard(ref, open)
            "attachment" -> AttachmentCard(ref, open)
            "repository" -> SlimCard(ref, onOpen = { open(teamSettingsTarget(ref.kind, chatTeam)) })
            "list" -> ListCard(ref, members, open)
            else -> SlimCard(ref, onOpen = null)
        }
    }
}

private fun capitalizedNoun(kind: String): String =
    EntityPreview.kindNoun(kind, 1).replaceFirstChar { it.uppercase() }

/** What the ref itself says — the fallback for anything unresolved. */
@Composable
private fun SlimCard(ref: EntityRef, onOpen: (() -> Unit)?, subtitle: String? = null) {
    EntityPreviewCard(
        icon = { EntityChipGlyph(conceptGlyph(EntityPreview.refIcon(ref)), tint = MaterialTheme.colorScheme.onSurface) },
        eyebrow = capitalizedNoun(ref.kind),
        title = ref.title?.takeIf { it.isNotBlank() } ?: EntityPreview.chipLabel(ref),
        subtitle = subtitle,
        onOpen = onOpen,
    )
}

/** A concept glyph at the card header's size, in the body colour. */
@Composable
private fun HeaderGlyph(icon: ImageVector) {
    Icon(
        icon,
        contentDescription = null,
        modifier = Modifier.size(20.dp),
        tint = MaterialTheme.colorScheme.onSurface.copy(alpha = TextEmphasis.Secondary),
    )
}

/**
 * Observe one account-scoped query, re-subscribing when [key] changes; [empty]
 * while no account is active or before the first row lands.
 */
@Composable
private fun <T> observeScoped(
    key: Any?,
    empty: T,
    query: (ExponentialDatabase) -> Flow<T>,
): State<T> {
    val resolver = LocalEntityRefResolver.current
    val flow = remember(resolver, key) {
        resolver?.db?.scopedQuery(empty, query) ?: flowOf(empty)
    }
    return flow.collectAsState(empty)
}

/** [ofBoardId] (#EXP-2079, agent-settings.json `assistant.chatTeams` (6)):
 *  an issue's status reads the ISSUE's own team (through its board), never
 *  the session's; null = the run's team. */
@Composable
private fun teamStatuses(ofBoardId: String? = null): List<ResolvedIssueStatus> {
    val runTeamId = LocalEntityRefResolver.current?.teamId
    val board by observeScoped(ofBoardId, null as BoardEntity?) { db ->
        if (ofBoardId == null) flowOf(null) else db.boardDao().observeAll().map { rows -> rows.firstOrNull { it.id == ofBoardId } }
    }
    val teamId = if (ofBoardId == null) runTeamId else board?.teamId ?: runTeamId
    val rows by observeScoped(teamId, emptyList<IssueStatusEntity>()) { db ->
        if (teamId == null) flowOf(emptyList()) else db.issueStatusDao().observeByTeam(teamId)
    }
    return remember(rows) {
        if (rows.isEmpty()) IssueStatusResolver.builtinDefaults else IssueStatusResolver.teamStatuses(rows)
    }
}

// #EXP-2097: every synced row (the viewer's teams'); a ref resolves by id
// through [EntityRefResolver], so it reads its own team, never the session's.
@Composable
private fun syncedLabels(): List<LabelEntity> {
    val rows by observeScoped(Unit, emptyList<LabelEntity>()) { it.labelDao().observeAll() }
    return rows
}

@Composable
private fun syncedBoards(): List<BoardEntity> {
    val rows by observeScoped(Unit, emptyList<BoardEntity>()) { it.boardDao().observeAll() }
    return rows
}

@Composable
private fun syncedPrompts(): List<PromptEntity> {
    val rows by observeScoped(Unit, emptyList<PromptEntity>()) { it.promptDao().observeAll() }
    return rows
}

// ── Per kind ───────────────────────────────────────────────────────────────

@Composable
private fun IssueCard(ref: EntityRef, open: (EntityTarget) -> Unit) {
    val issue by observeScoped(ref.id, null) { it.issueDao().observeById(ref.id) }
    val row = issue ?: run {
        SlimCard(ref, subtitle = ref.title?.takeIf { !ref.identifier.isNullOrBlank() }, onOpen = { open(EntityTarget.Issue(ref.id)) })
        return
    }
    val statuses = teamStatuses(ofBoardId = row.boardId)
    val labels = syncedLabels()
    val joins by observeScoped(row.id, emptyList()) { it.issueLabelDao().observeByIssue(row.id) }
    val status = remember(row, statuses) { IssueStatusResolver.resolve(row, statuses) }
    val priority = remember(row.priority) { IssuePriority.fromWire(row.priority) }
    val issueLabels = remember(joins, labels) {
        val ids = joins.map { it.labelId }.toSet()
        labels.filter { it.id in ids }
    }
    EntityPreviewCard(
        icon = { StatusIcon(status, size = 20.dp) },
        eyebrow = row.identifier,
        title = row.title.ifBlank { "Untitled issue" },
        body = remember(row.description) { row.description?.let { plainExcerpt(it, EXCERPT_MAX) } },
        facts = {
            GlassPill(status.name, size = PillSize.Sm, mode = PillMode.Readonly, leading = { StatusIcon(status, size = 12.dp) })
            if (priority != IssuePriority.None) {
                GlassPill(priority.label, size = PillSize.Sm, mode = PillMode.Readonly, leading = { PriorityIcon(priority, size = 12.dp) })
            }
            issueLabels.forEach { LabelChip(it) }
        },
        onOpen = { open(EntityTarget.Issue(row.id)) },
    )
}

@Composable
private fun BoardCard(ref: EntityRef, open: (EntityTarget) -> Unit) {
    val board = LocalEntityRefResolver.current?.board(syncedBoards(), ref.id) ?: run {
        SlimCard(ref, onOpen = { open(EntityTarget.Board(ref.id)) })
        return
    }
    val statuses = teamStatuses(ofBoardId = board.id)
    val issues by observeScoped(board.id, emptyList<IssueEntity>()) { it.issueDao().observeByBoard(board.id) }
    val openIssues = remember(issues) {
        issues.filter { IssueStatus.fromWire(it.status) !in CLOSED_STATUSES }
    }
    val shown = openIssues.take(BOARD_PREVIEW_ROWS)
    EntityPreviewCard(
        icon = { BoardIcon(board, size = 20.dp) },
        eyebrow = "Board",
        title = board.name,
        subtitle = "${openIssues.size} open " + if (openIssues.size == 1) "issue" else "issues",
        rows = shown.map { issue ->
            val status = IssueStatusResolver.resolve(issue, statuses)
            EntityPreviewRow(
                icon = { StatusIcon(status, size = 14.dp) },
                primary = issue.identifier,
                secondary = issue.title,
                monoPrimary = true,
                onClick = { open(EntityTarget.Issue(issue.id)) },
            )
        },
        more = (openIssues.size - shown.size).takeIf { it > 0 }?.let { "+$it more" },
        onOpen = { open(EntityTarget.Board(board.id)) },
    )
}

@Composable
private fun PromptCard(ref: EntityRef, open: (EntityTarget) -> Unit) {
    val chatTeam = LocalAppLinks.current?.teamId
    val prompt = LocalEntityRefResolver.current?.prompt(syncedPrompts(), ref.id) ?: run {
        SlimCard(ref, onOpen = { open(EntityTarget.Prompts(chatTeam)) })
        return
    }
    EntityPreviewCard(
        icon = { HeaderGlyph(prompt.icon?.let { ExpIcons.byName(it) } ?: ExpIcons.actionDefault) },
        eyebrow = "Prompt",
        title = prompt.name,
        onOpen = { open(EntityTarget.Prompt(prompt.id)) },
    )
}

@Composable
private fun CommentCard(ref: EntityRef, open: (EntityTarget) -> Unit) {
    val comment by observeScoped(ref.id, null) { it.commentDao().observeById(ref.id) }
    val row: CommentEntity = comment ?: run {
        SlimCard(ref, onOpen = null)
        return
    }
    // SLOP-4: a reporter's comment has no author row (the card has no
    // submission to name them from, so it reads the anonymous name).
    val author by observeScoped(row.authorId, null) { db ->
        row.authorId?.let { db.userDao().observeById(it) } ?: flowOf(null)
    }
    val issue by observeScoped(row.issueId, null) { it.issueDao().observeById(row.issueId) }
    // #VAPP-186: the app whose MCP tool wrote it ("via <app>").
    val viaApp by observeScoped(row.viaAppId, null) { db ->
        row.viaAppId?.let { db.appDao().observeById(it) } ?: flowOf(null)
    }
    val statuses = teamStatuses(ofBoardId = issue?.boardId)
    val name = commentAuthorName(row, author, reporterName = null)
    EntityPreviewCard(
        icon = { UserAvatar(author, name, size = 24.dp, userId = row.authorId) },
        eyebrow = "Comment",
        title = name,
        subtitle = relativeTime(row.createdAt) + (commentCaption(row, viaApp?.name)?.let { " · $it" } ?: ""),
        body = remember(row.body) { row.body?.let { plainExcerpt(it, EXCERPT_MAX) } },
        rows = listOfNotNull(
            issue?.let { target ->
                val status = IssueStatusResolver.resolve(target, statuses)
                EntityPreviewRow(
                    icon = { StatusIcon(status, size = 14.dp) },
                    primary = target.identifier,
                    secondary = target.title,
                    monoPrimary = true,
                    onClick = { open(EntityTarget.Issue(target.id)) },
                )
            },
        ),
        onOpen = { open(EntityTarget.Issue(row.issueId)) },
    )
}

@Composable
private fun SessionCard(ref: EntityRef, open: (EntityTarget) -> Unit) {
    val session by observeScoped(ref.id, null) { it.sessionDao().observeById(ref.id) }
    // #EXP-2744: an ended child is not synced up front: a card naming one loads it.
    // #EXP-2782: on the screen's own server.
    val screenAccount = com.exponential.app.data.auth.LocalScreenAccount.current
    androidx.compose.runtime.LaunchedEffect(ref.id, screenAccount) {
        val rows = com.exponential.app.data.electric.SessionRows.shared ?: return@LaunchedEffect
        rows.accountOf(screenAccount)?.let { rows.rows(it, listOf(ref.id)) }
    }
    val row: SessionEntity = session ?: run {
        SlimCard(ref, onOpen = { open(EntityTarget.Session(ref.id)) })
        return
    }
    // EXP-1291: the ×4 session card — state word, name, elapsed; EXP-1341:
    // the name = THE shared session title (the tree's links + messages).
    val rootId = row.rootId.ifEmpty { row.id }
    val links by observeScoped(rootId, emptyList()) { it.sessionIssueDao().observeByRoot(rootId) }
    // Large chats: the title reads the tree's title rows, never its transcript.
    val messages by observeScoped(rootId, emptyList()) { it.keyedMessages(it.messageDao().observeFirstTitleRowsByRoot(rootId)) }
    // #ERR-23: only the tree's linked issues, never a copy of the whole table per card.
    val linkedIds = remember(links) { links.map { it.issueId }.distinct() }
    val issues by observeScoped(linkedIds, emptyList()) { it.issueDao().observeByIds(linkedIds) }
    val title = remember(row, links, messages, issues) {
        val ids = linkedIds.toSet()
        SessionTree.sessionTitle(
            SessionTree.session(row),
            links.map(SessionTree::sessionIssue),
            issues.filter { it.id in ids }.map { SessionTree.issue(it) },
            messages,
        )
    }
    // #NEW-49: its tree too: an idle card reads what it waits on (its live
    // children by the names their cards show, its watches).
    val tree by observeScoped(rootId, emptyList()) { it.sessionDao().observeTreeNoDigest(rootId) }
    val waiting = remember(row, tree, links, messages, issues) {
        val ids = linkedIds.toSet()
        val treeSessions = tree.map(SessionTree::session)
        SessionTree.sessionWaitingIn(SessionTree.session(row), treeSessions) { child ->
            SessionTree.sessionTitle(
                child,
                links.map(SessionTree::sessionIssue),
                issues.filter { it.id in ids }.map { SessionTree.issue(it) },
                messages,
            )
        }
    }
    val nowMs = System.currentTimeMillis()
    val card = remember(row, title, waiting, nowMs / 60_000) {
        SessionTree.sessionCard(SessionTree.session(row), title, SessionTree.nowIso(nowMs), waiting)
    }
    EntityPreviewCard(
        icon = { AgentRunMark(agent = row.cli, state = card.state, size = 16.dp, badgeSize = 6.dp) },
        eyebrow = "Session",
        title = card.name,
        facts = {
            GlassPill(card.kindWord, size = PillSize.Sm, mode = PillMode.Readonly)
            row.startedAt?.let {
                GlassPill("Started ${relativeTime(it, nowMs)}", size = PillSize.Sm, mode = PillMode.Readonly)
            }
        },
        onOpen = { open(EntityTarget.Session(row.id)) },
    )
}

@Composable
private fun LabelCard(ref: EntityRef, open: (EntityTarget) -> Unit) {
    val chatTeam = LocalAppLinks.current?.teamId
    val label = LocalEntityRefResolver.current?.label(syncedLabels(), ref.id) ?: run {
        SlimCard(ref, onOpen = { open(teamSettingsTarget("label", chatTeam)) })
        return
    }
    val color = remember(label.color) { parseColor(label.color) }
    EntityPreviewCard(
        icon = { LabelDot(color, size = 12.dp) },
        eyebrow = "Label",
        title = label.name,
        onOpen = { open(teamSettingsTarget("label", chatTeam)) },
    )
}

@Composable
private fun StatusCard(ref: EntityRef, open: (EntityTarget) -> Unit) {
    val chatTeam = LocalAppLinks.current?.teamId
    val statusRows by observeScoped(Unit, emptyList<IssueStatusEntity>()) { it.issueStatusDao().observeAll() }
    val status = LocalEntityRefResolver.current?.status(statusRows, ref.id) ?: run {
        SlimCard(ref, onOpen = { open(teamSettingsTarget("status", chatTeam)) })
        return
    }
    EntityPreviewCard(
        icon = { StatusIcon(status, size = 20.dp) },
        eyebrow = "Status",
        title = status.name,
        subtitle = status.category.wire.replaceFirstChar { it.uppercase() },
        onOpen = { open(teamSettingsTarget("status", chatTeam)) },
    )
}

@Composable
private fun DeviceCard(ref: EntityRef, open: (EntityTarget) -> Unit) {
    val devices by observeScoped(Unit, emptyList()) { it.deviceDao().observeAll() }
    val device = devices.firstOrNull { it.id == ref.id || it.deviceId == ref.id } ?: run {
        SlimCard(ref, onOpen = { open(EntityTarget.Devices) })
        return
    }
    val isServer = device.kind == SteerDevice.KIND_SERVER
    val online = DeviceLiveness.isOnline(device.lastSeenAt)
    // #EXP-2369 (`devicePresence`): a cloud device that is not running shows its state badge.
    val cloudView = com.exponential.app.ui.components.LocalCloudDeviceSource.current.view(device.id)
    val presence = com.exponential.app.domain.CloudDevice.devicePresence(
        online,
        cloudView?.let { com.exponential.app.domain.CloudDevice.CloudPresenceInput(it.state, it.queued) },
    )
    EntityPreviewCard(
        icon = { HeaderGlyph(deviceIcon(device.icon, isServer)) },
        eyebrow = "Device",
        title = device.label.ifBlank { ref.title?.takeIf { it.isNotBlank() } ?: "Device" },
        facts = {
            val cloudBadge = presence.badge
            if (cloudBadge != null) com.exponential.app.ui.components.CloudPresenceBadge(cloudBadge) else GlassPill(
                if (online) "Online" else "Offline",
                size = PillSize.Sm,
                mode = PillMode.Readonly,
                dot = if (online) OnlineGreen else MaterialTheme.colorScheme.onSurface.copy(alpha = TextEmphasis.Quaternary),
            )
            device.platform?.takeIf { it.isNotBlank() }?.let { GlassPill(it, size = PillSize.Sm, mode = PillMode.Readonly) }
        },
        onOpen = { open(EntityTarget.Devices) },
    )
}

@Composable
private fun MemberCard(ref: EntityRef, open: (EntityTarget) -> Unit) {
    val chatTeam = LocalAppLinks.current?.teamId
    val resolver = LocalEntityRefResolver.current
    val user by observeScoped(ref.id, null) { it.userDao().observeById(ref.id) }
    val members by observeScoped(ref.id, emptyList()) { it.teamMemberDao().observeByUser(ref.id) }
    val row = user ?: run {
        SlimCard(ref, onOpen = { open(teamSettingsTarget("member", chatTeam)) })
        return
    }
    val role = resolver?.memberRole(members, row.id)
    val name = userDisplayName(row, row.id)
    EntityPreviewCard(
        icon = { UserAvatar(row, name, size = 24.dp) },
        eyebrow = "Member",
        title = name,
        subtitle = row.email,
        facts = if (role == null) {
            null
        } else {
            { GlassPill(role.replaceFirstChar { c -> c.uppercase() }, size = PillSize.Sm, mode = PillMode.Readonly) }
        },
        onOpen = { open(teamSettingsTarget("member", chatTeam)) },
    )
}

@Composable
private fun TeamCard(ref: EntityRef, open: (EntityTarget) -> Unit) {
    val chatTeam = LocalAppLinks.current?.teamId
    val team by observeScoped(ref.id, null) { it.teamDao().observeById(ref.id) }
    val row = team ?: run {
        SlimCard(ref, onOpen = { open(teamSettingsTarget("team", chatTeam)) })
        return
    }
    EntityPreviewCard(
        icon = { TeamAvatar(row.iconUrl, size = 24.dp) },
        eyebrow = "Team",
        title = row.name,
        onOpen = { open(teamSettingsTarget("team", chatTeam)) },
    )
}

@Composable
private fun InviteCard(ref: EntityRef, open: (EntityTarget) -> Unit) {
    val chatTeam = LocalAppLinks.current?.teamId
    val teamId = LocalEntityRefResolver.current?.teamId
    val invites by observeScoped(teamId, emptyList()) { db ->
        if (teamId == null) flowOf(emptyList()) else db.teamInviteDao().observeByTeam(teamId)
    }
    val invite = invites.firstOrNull { it.id == ref.id } ?: run {
        SlimCard(ref, onOpen = { open(teamSettingsTarget("invite", chatTeam)) })
        return
    }
    EntityPreviewCard(
        icon = { HeaderGlyph(ExpIcons.uiInvite) },
        eyebrow = "Invite",
        title = invite.email?.takeIf { it.isNotBlank() } ?: "Invite link",
        facts = { GlassPill(invite.role.replaceFirstChar { it.uppercase() }, size = PillSize.Sm, mode = PillMode.Readonly) },
        onOpen = { open(teamSettingsTarget("invite", chatTeam)) },
    )
}

@Composable
private fun NotificationCard(ref: EntityRef, open: (EntityTarget) -> Unit) {
    val userId = LocalEntityRefResolver.current?.userId
    val notifications by observeScoped(userId, emptyList()) { db ->
        if (userId == null) flowOf(emptyList()) else db.notificationDao().observeByUser(userId)
    }
    val row = notifications.firstOrNull { it.id == ref.id } ?: run {
        SlimCard(ref, onOpen = { open(EntityTarget.Inbox) })
        return
    }
    EntityPreviewCard(
        icon = { HeaderGlyph(ExpIcons.navNotifications) },
        eyebrow = "Notification",
        title = row.title,
        subtitle = relativeTime(row.createdAt),
        body = row.body?.takeIf { it.isNotBlank() }?.let { plainExcerpt(it, EXCERPT_MAX) },
        onOpen = { open(row.issueId?.let { EntityTarget.Issue(it) } ?: EntityTarget.Inbox) },
    )
}

@Composable
private fun AttachmentCard(ref: EntityRef, open: (EntityTarget) -> Unit) {
    val attachment by observeScoped(ref.id, null) { it.attachmentDao().observeById(ref.id) }
    val row = attachment ?: run {
        SlimCard(ref, onOpen = null)
        return
    }
    val context = LocalContext.current
    EntityPreviewCard(
        icon = { HeaderGlyph(ExpIcons.uiAttach) },
        eyebrow = "Attachment",
        title = row.filename,
        subtitle = Formatter.formatShortFileSize(context, row.sizeBytes) + " · " + row.contentType,
        onOpen = { open(EntityTarget.Issue(row.issueId)) },
    )
}

/**
 * A `list` chip's card: the chip label as the header, one row per member
 * ref (an issue row paints its synced status glyph; every row taps through
 * to its own target), and "+N more" when the answer counted more than it
 * named. A list has no Open of its own.
 */
@Composable
private fun ListCard(ref: EntityRef, members: List<EntityRef>, open: (EntityTarget) -> Unit) {
    val issueRefs = LocalIssueRefs.current
    val chatTeam = LocalAppLinks.current?.teamId
    val count = maxOf(0, ref.count ?: 0)
    EntityPreviewCard(
        icon = { HeaderGlyph(conceptGlyph(EntityPreview.refIcon(ref))) },
        eyebrow = "List",
        title = EntityPreview.chipLabel(ref),
        rows = members.map { member ->
            val isIssue = member.kind == "issue" && !member.identifier.isNullOrBlank()
            val target = if (isIssue) member.identifier?.let { issueRefs?.resolve(it) } else null
            EntityPreviewRow(
                icon = {
                    val status = target?.resolvedStatus
                    if (status != null) {
                        StatusIcon(status, size = 14.dp)
                    } else {
                        EntityChipGlyph(conceptGlyph(EntityPreview.refIcon(member)))
                    }
                },
                primary = EntityPreview.chipLabel(member),
                secondary = EntityPreview.chipDetail(member) ?: target?.title?.takeIf { !isIssue },
                monoPrimary = isIssue,
                onClick = memberTarget(member, chatTeam)?.let { t -> { open(t) } },
            )
        },
        more = (count - members.size).takeIf { it > 0 && members.isNotEmpty() }?.let { "+$it more" },
        onOpen = null,
    )
}

/** #EXP-1381: a team-scoped kind opens ITS settings category's page
 *  (settings-nav.json); a status (no phone page) or a team opens the team's page,
 *  never the owner-only General page (iOS `.teamSettings(nil)`). */
private fun teamSettingsTarget(kind: String, teamId: String?): EntityTarget = when (kind) {
    "label" -> EntityTarget.TeamSettings(teamId, SettingsNav.LABELS)
    "member", "invite" -> EntityTarget.TeamSettings(teamId, SettingsNav.MEMBERS)
    "repository" -> EntityTarget.TeamSettings(teamId, SettingsNav.REPOSITORIES)
    else -> EntityTarget.Team(teamId)
}

/** Where a list member's row lands — the same mapping the Open rows use,
 *  minus the kinds that need a synced row to know their issue. */
private fun memberTarget(ref: EntityRef, teamId: String?): EntityTarget? = when (ref.kind) {
    "issue" -> EntityTarget.Issue(ref.id)
    "board" -> EntityTarget.Board(ref.id)
    "session" -> EntityTarget.Session(ref.id)
    "prompt", "action" -> EntityTarget.Prompt(ref.id)
    "agent" -> EntityTarget.Agent(ref.id)
    "device" -> EntityTarget.Devices
    "label", "status", "member", "invite", "team", "repository" -> teamSettingsTarget(ref.kind, teamId)
    "notification" -> EntityTarget.Inbox
    else -> null
}

// ── Helpers ────────────────────────────────────────────────────────────────

private const val EXCERPT_MAX = 240
private const val BOARD_PREVIEW_ROWS = 6
private val CLOSED_STATUSES = setOf(IssueStatus.Done, IssueStatus.Cancelled, IssueStatus.Duplicate)
private val OnlineGreen = DesignTokens.Semantic.Live

private val MD_IMAGE = Regex("""!\[[^\]]*]\([^)]*\)""")
private val MD_LINK = Regex("""\[([^\]]*)]\([^)]*\)""")
private val MD_CODE_FENCE = Regex("""```[\s\S]*?```""")
private val MD_MARKS = Regex("""(^|\n)\s{0,3}(#{1,6}\s+|>\s?|[-*+]\s+|\d+\.\s+|\|)""")
private val MD_INLINE = Regex("""[*_`~]+""")
private val WHITESPACE = Regex("""\s+""")

/**
 * A GFM body as ONE line of plain text for a card excerpt: images dropped,
 * links reduced to their text, fences dropped, block and inline marks
 * stripped, whitespace collapsed, cut at [max] code points with an ellipsis.
 */
internal fun plainExcerpt(markdown: String, max: Int): String {
    val text = markdown
        .replace(MD_CODE_FENCE, " ")
        .replace(MD_IMAGE, " ")
        .replace(MD_LINK) { it.groupValues[1] }
        .replace(MD_MARKS) { it.groupValues[1] }
        .replace(MD_INLINE, "")
        .replace(WHITESPACE, " ")
        .trim()
    val points = text.codePointCount(0, text.length)
    if (points <= max) return text
    return text.substring(0, text.offsetByCodePoints(0, max - 1)).trimEnd() + "…"
}
