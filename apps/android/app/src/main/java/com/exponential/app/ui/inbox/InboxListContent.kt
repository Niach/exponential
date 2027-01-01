package com.exponential.app.ui.inbox

import com.exponential.app.domain.InboxRoute
import com.exponential.app.domain.EmptyStateCopy
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.hilt.navigation.compose.hiltViewModel
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.exponential.app.data.db.NotificationEntity
import com.exponential.app.domain.DomainContract
import com.exponential.app.ui.components.SectionHeader
import com.exponential.app.ui.components.SkeletonRows
import com.exponential.app.ui.components.dockIcon
import com.exponential.app.ui.components.IssueRowContent
import com.exponential.app.ui.components.BottomBarInset
import com.exponential.app.ui.components.EmptyState
import com.exponential.app.ui.icons.ExpIcons
import com.exponential.app.ui.issue.compactRelativeTime
import com.exponential.app.ui.theme.DesignTokens
import com.exponential.app.ui.theme.GlassTokens
import com.exponential.app.ui.theme.TextEmphasis
import com.exponential.app.ui.theme.flatRow

// Linear-style single activity stream: one row per issue, showing the latest
// notification's sentence. Notification titles are already full human
// sentences ("Danny merged the pull request for …"), so the second line is
// the title verbatim — no composition, no actor avatar (the rows carry no
// actor column; the leading element is a type-icon badge instead).
//
// SLOP-4: a widget reporter's reply (`reporter_reply`) is issue-scoped, so it
// rides its issue's group like any comment — there is no Support surface.
//
// Rendered as the Inbox segment of the "My Work" tab (PersonalScreen) since
// EXP-58 — no longer a routed screen of its own; mark-all-read lives in the
// host screen's header.

@Composable
fun InboxListContent(
    onOpenIssue: (String) -> Unit,
    modifier: Modifier = Modifier,
    // EXP-980: a blocked-run row opens the run it is about.
    onOpenSession: (String) -> Unit = {},
    // #EXP-1534: an agent_signed_out row opens its device's settings
    // (the `devices` row id).
    onOpenDevice: (String) -> Unit = {},
    // #VAPP-356: an app's own notification opens the app on its screen.
    onOpenApp: (InboxRoute.AppTarget) -> Unit = {},
    // EXP-933: an issue row whose latest notification is an agent's message
    // opens the issue on its Results face.
    onOpenIssueGuide: (String) -> Unit = onOpenIssue,
    /** #EXP-2974 (inbox-route.json NEEDS YOU FIRST): null = nothing waits. */
    needsYou: InboxRoute.NeedsYouSection? = null,
    onOpenNeedsYouRow: (messageId: String) -> Unit = {},
    onOpenNeedsYou: () -> Unit = {},
    viewModel: InboxViewModel = hiltViewModel(),
) {
    val state by viewModel.state.collectAsStateWithLifecycle()

    if (!state.loaded) {
        // EXP-1275: the first load = skeleton rows in the inbox row's geometry.
        SkeletonRows(modifier = modifier.padding(horizontal = 16.dp).padding(top = 4.dp), rowHeight = 56.dp)
    } else if (state.entries.isEmpty() && needsYou == null) {
        EmptyState(EmptyStateCopy.inbox, modifier = modifier)
    } else {
        LazyColumn(
            modifier = modifier.fillMaxSize(),
            contentPadding = PaddingValues(start = 16.dp, end = 16.dp, top = 4.dp, bottom = BottomBarInset),
            verticalArrangement = Arrangement.spacedBy(6.dp),
        ) {
            if (needsYou != null) {
                item(key = "needs-you:header") {
                    SectionHeader(
                        InboxRoute.NeedsYouSpec.TITLE,
                        modifier = Modifier.testTag(InboxRoute.NeedsYouSpec.SECTION_ID),
                        trailing = {
                            Text(
                                "${needsYou.count}",
                                style = MaterialTheme.typography.labelMedium,
                                color = MaterialTheme.colorScheme.onSurface.copy(alpha = TextEmphasis.Tertiary),
                            )
                            Row(
                                modifier = Modifier
                                    .clip(CircleShape)
                                    .clickable(role = Role.Button, onClick = onOpenNeedsYou)
                                    .testTag(InboxRoute.NeedsYouSpec.VIEW_ALL_ID)
                                    .padding(start = 6.dp),
                                verticalAlignment = Alignment.CenterVertically,
                            ) {
                                Text(
                                    InboxRoute.NeedsYouSpec.VIEW_ALL,
                                    style = MaterialTheme.typography.labelMedium,
                                    color = MaterialTheme.colorScheme.onSurface.copy(alpha = TextEmphasis.Secondary),
                                )
                                RowChevron()
                            }
                        },
                    )
                }
                items(needsYou.rows, key = { "needs-you:${it.messageId}" }) { row -> NeedsYouInboxRow(row) { onOpenNeedsYouRow(row.messageId) } }
                if (state.entries.isNotEmpty()) {
                    item(key = "needs-you:updates") {
                        SectionHeader(InboxRoute.NeedsYouSpec.UPDATES, modifier = Modifier.padding(top = 8.dp).testTag(InboxRoute.NeedsYouSpec.UPDATES_ID))
                    }
                }
            }
            items(state.entries, key = { it.key }) { entry ->
                when (entry) {
                    is InboxEntry.Issue -> InboxRow(entry.group) {
                        viewModel.markGroupRead(entry.group)
                        if (entry.group.opensResults) {
                            onOpenIssueGuide(entry.group.issue.id)
                        } else {
                            onOpenIssue(entry.group.issue.id)
                        }
                    }
                    // An agent's message (EXP-801) marks read and, #EXP-1456,
                    // opens the session it names (an Assistant's decision, an
                    // @mention); a broadcast without one only marks read.
                    is InboxEntry.Message -> MessageInboxRow(
                        icon = ExpIcons.notificationAgentMessage,
                        notification = entry.notification,
                        teamName = entry.teamName,
                        unread = entry.unread,
                    ) {
                        viewModel.markMessageRead(entry.notification)
                        entry.app?.let(onOpenApp)
                        entry.sessionId?.let(onOpenSession)
                    }
                    // A blocked run (EXP-980): marks read and opens the run —
                    // unless it has been pruned, when the row is all there is.
                    is InboxEntry.Session -> MessageInboxRow(
                        icon = ExpIcons.notificationSessionBlocked,
                        notification = entry.notification,
                        teamName = entry.teamName,
                        unread = entry.unread,
                    ) {
                        viewModel.markMessageRead(entry.notification)
                        entry.sessionId?.let(onOpenSession)
                    }
                    // A lost agent login (#EXP-1534): the wall's row, team-less;
                    // marks read and opens the device's settings, unless the
                    // device has been removed.
                    is InboxEntry.Device -> MessageInboxRow(
                        icon = ExpIcons.notificationAgentSignedOut,
                        notification = entry.notification,
                        teamName = null,
                        unread = entry.unread,
                    ) {
                        viewModel.markMessageRead(entry.notification)
                        entry.deviceId?.let(onOpenDevice)
                    }
                }
            }
        }
    }
}

@Composable
private fun RowChevron() {
    Icon(
        ExpIcons.uiChevronRight,
        contentDescription = null,
        modifier = Modifier.size(14.dp),
        tint = MaterialTheme.colorScheme.onSurface.copy(alpha = TextEmphasis.Tertiary),
    )
}

/** #EXP-2974: one waiting question or plan; a tap opens it where Needs you
 *  does, never answered here. */
@Composable
private fun NeedsYouInboxRow(row: InboxRoute.NeedsYouRow, onClick: () -> Unit) {
    Row(
        Modifier
            .fillMaxWidth()
            .testTag(InboxRoute.NeedsYouSpec.ROW_ID)
            .flatRow()
            .clickable(role = Role.Button, onClick = onClick)
            .padding(horizontal = GlassTokens.RowPaddingH, vertical = GlassTokens.RowPaddingV),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        TypeIconBadge(dockIcon(row.icon), tint = DesignTokens.Semantic.Yellow)
        Column(Modifier.weight(1f)) {
            Text(
                row.label,
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurface.copy(alpha = TextEmphasis.Secondary),
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
            Text(
                row.title,
                style = MaterialTheme.typography.bodyMedium,
                fontWeight = FontWeight.SemiBold,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
        }
        Text(
            row.age,
            style = MaterialTheme.typography.labelSmall,
            color = MaterialTheme.colorScheme.onSurface.copy(alpha = TextEmphasis.Tertiary),
        )
        RowChevron()
    }
}

@Composable
private fun InboxRow(group: InboxGroup, onClick: () -> Unit) {
    val read = group.unread == 0
    Row(
        Modifier
            .fillMaxWidth()
            // EXP-627: the store slide's pop-out rect is measured off the first
            // row (`PopRects`), iOS parity.
            .testTag("notification-row")
            .alpha(if (read) 0.6f else 1f)
            .flatRow()
            .clickable(onClick = onClick)
            .padding(horizontal = GlassTokens.RowPaddingH, vertical = GlassTokens.RowPaddingV),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        // Type-icon badge: a circular muted container with the latest
        // notification's type icon.
        IssueRowContent(
            title = group.issue.title,
            leading = { TypeIconBadge(notificationTypeIcon(group.latest.type)) },
            identifier = group.issue.identifier,
            identifierGap = 8.dp,
            titleWeight = if (read) FontWeight.Normal else FontWeight.SemiBold,
            subLine = {
                Text(
                    group.latest.title,
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurface.copy(alpha = TextEmphasis.Secondary),
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
            },
            trailingGap = 8.dp,
            trailing = { TrailingTimeAndDot(time = compactRelativeTime(group.latest.createdAt), unread = group.unread) },
        )
    }
}

/**
 * One issue-less notification row: an agent message (EXP-801, the bot badge)
 * or a blocked coding run (EXP-980, the hourglass). The sentence ("Ada's
 * agent: Build finished", "EXP-12 hit a rate limit") is the headline, the team
 * name rides beside it when known, the body sits underneath. Same unread
 * styling as the other rows.
 */
@Composable
private fun MessageInboxRow(
    icon: ImageVector,
    notification: NotificationEntity,
    teamName: String?,
    unread: Int,
    onClick: () -> Unit,
) {
    val read = unread == 0
    val n = notification
    Row(
        Modifier
            .fillMaxWidth()
            .testTag("notification-row")
            .alpha(if (read) 0.6f else 1f)
            .flatRow()
            .clickable(onClick = onClick)
            .padding(horizontal = GlassTokens.RowPaddingH, vertical = GlassTokens.RowPaddingV),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        IssueRowContent(
            title = n.title,
            leading = { TypeIconBadge(icon) },
            titleWeight = if (read) FontWeight.Normal else FontWeight.SemiBold,
            titleAccessory = if (teamName != null) {
                {
                    Spacer(Modifier.width(8.dp))
                    Text(
                        teamName,
                        style = MaterialTheme.typography.labelMedium,
                        color = MaterialTheme.colorScheme.onSurface.copy(alpha = TextEmphasis.Tertiary),
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                    )
                }
            } else {
                null
            },
            subLine = {
                val body = n.body
                if (!body.isNullOrBlank()) {
                    Text(
                        body,
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurface.copy(alpha = TextEmphasis.Secondary),
                        maxLines = 2,
                        overflow = TextOverflow.Ellipsis,
                    )
                }
            },
            trailingGap = 8.dp,
            trailing = { TrailingTimeAndDot(time = compactRelativeTime(n.createdAt), unread = unread) },
        )
    }
}

/** Circular muted container with a small type icon (shared row leading). */
@Composable
private fun TypeIconBadge(
    icon: ImageVector,
    tint: Color = MaterialTheme.colorScheme.onSurface.copy(alpha = TextEmphasis.Secondary),
) {
    Box(
        Modifier
            .size(28.dp)
            .clip(CircleShape)
            .background(GlassTokens.CardFill),
        contentAlignment = Alignment.Center,
    ) {
        Icon(
            icon,
            contentDescription = null,
            modifier = Modifier.size(14.dp),
            tint = tint,
        )
    }
}

/**
 * Relative time + the unread dot (shared row trailing).
 *
 * EXP-698: ONE line. Stacked, the dot dropped below the timestamp and made the
 * unread row taller than its read neighbours; inline, it sits in a FIXED 8dp
 * slot that is simply empty on a read row, so the timestamps stay on one x
 * across the list either way.
 */
@Composable
private fun TrailingTimeAndDot(time: String, unread: Int) {
    Row(
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(6.dp),
    ) {
        Text(
            time,
            style = MaterialTheme.typography.labelSmall,
            color = MaterialTheme.colorScheme.onSurface.copy(alpha = TextEmphasis.Tertiary),
        )
        Box(Modifier.size(UnreadDotSize), contentAlignment = Alignment.Center) {
            if (unread > 0) {
                Box(
                    Modifier
                        .size(UnreadDotSize)
                        .clip(CircleShape)
                        .background(MaterialTheme.colorScheme.primary),
                )
            }
        }
    }
}

private val UnreadDotSize = 8.dp

// Locked type → icon mapping, straight off the shared icon registry (EXP-273).
private fun notificationTypeIcon(type: String): ImageVector = when (type) {
    DomainContract.notificationTypeIssueAssigned -> ExpIcons.notificationIssueAssigned
    DomainContract.notificationTypeIssueComment -> ExpIcons.notificationIssueComment
    DomainContract.notificationTypeIssueMention -> ExpIcons.notificationIssueMention
    DomainContract.notificationTypeIssueStatusChanged -> ExpIcons.notificationIssueStatusChanged
    DomainContract.notificationTypeIssueCreated -> ExpIcons.notificationIssueCreated
    DomainContract.notificationTypePrOpened -> ExpIcons.notificationPrOpened
    DomainContract.notificationTypePrMerged -> ExpIcons.notificationPrMerged
    // SLOP-4: a widget reporter answered on the issue (`notificationLabel`
    // "Reporter replied" is the row's sentence, written server-side).
    DomainContract.notificationTypeReporterReply -> ExpIcons.notificationReporterReply
    DomainContract.notificationTypeAgentMessage -> ExpIcons.notificationAgentMessage
    DomainContract.notificationTypeSessionBlocked -> ExpIcons.notificationSessionBlocked
    DomainContract.notificationTypeAgentSignedOut -> ExpIcons.notificationAgentSignedOut
    else -> ExpIcons.navNotifications
}
