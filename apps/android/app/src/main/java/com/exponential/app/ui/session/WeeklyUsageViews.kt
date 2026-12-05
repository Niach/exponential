package com.exponential.app.ui.session

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.PlainTooltip
import androidx.compose.material3.Text
import androidx.compose.material3.TooltipBox
import androidx.compose.material3.TooltipDefaults
import androidx.compose.material3.rememberTooltipState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.LocalUriHandler
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.repeatOnLifecycle
import com.exponential.app.domain.WeeklyUsage
import com.exponential.app.ui.components.GlassPill
import com.exponential.app.ui.components.PillMode
import com.exponential.app.ui.components.PillSize
import com.exponential.app.ui.components.SegmentedTrack
import com.exponential.app.ui.components.contextToneColor
import com.exponential.app.ui.icons.ExpIcons
import com.exponential.app.ui.theme.DesignTokens
import com.exponential.app.ui.theme.TextEmphasis
import java.util.TimeZone
import kotlinx.coroutines.delay

// #EXP-2370 (weekly-usage.json): THE weekly limit of the Exponential AI
// account — the Usage sheet's first section and the inline Alert over the
// composer. Everything drawn comes from [WeeklyUsage.view]; these only draw
// it (web `weekly-usage-block.tsx`, desktop `ui::usage_sheet`, iOS
// `AgentUsageSheet`).

/** How often the feed is re-read while the session is on screen. */
private const val WEEKLY_USAGE_POLL_MS = 60_000L

/**
 * THE weekly view of [viewModel]'s session. [poll] (the composer, ONE
 * poller per session view): `billing.weeklyUsage` once a minute while the
 * screen is started; the sheet reads the same feed and refreshes on open
 * ([SessionUsageSheet]). The feed is folded through [WeeklyUsage.view] on the usage clock
 * in the viewer's zone. Null = nothing draws.
 */
@Composable
internal fun rememberWeeklyUsage(viewModel: AgentSessionViewModel, poll: Boolean = false): WeeklyUsage.View? {
    val lifecycleOwner = LocalLifecycleOwner.current
    LaunchedEffect(viewModel, lifecycleOwner, poll) {
        if (!poll) return@LaunchedEffect
        lifecycleOwner.repeatOnLifecycle(Lifecycle.State.STARTED) {
            while (true) {
                viewModel.refreshWeeklyUsage()
                delay(WEEKLY_USAGE_POLL_MS)
            }
        }
    }
    val feed by viewModel.weeklyUsageFeed.collectAsStateWithLifecycle()
    val nowMs = rememberUsageClock()
    return remember(feed, nowMs) {
        feed?.let {
            WeeklyUsage.view(
                WeeklyUsage.Input(
                    nowMs = nowMs,
                    utcOffsetMinutes = TimeZone.getDefault().getOffset(nowMs) / 60_000,
                    feed = it,
                ),
            )
        }
    }
}

/**
 * The sheet's section: the header (`Weekly limit` + the headline), ONE
 * [SegmentedTrack] (a slice per model), the context legend's rows (swatch,
 * label, share) and the muted reset line. A long-press on the bar or a row =
 * the shared tooltip with that model's label, share and the reset line.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
internal fun WeeklyUsageSection(view: WeeklyUsage.View) {
    val fg = MaterialTheme.colorScheme.onSurface
    Column(
        modifier = Modifier
            .fillMaxWidth()
            .testTag(WeeklyUsage.TestIds.SECTION),
        verticalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        Row(
            verticalAlignment = Alignment.CenterVertically,
            modifier = Modifier.fillMaxWidth(),
        ) {
            Text(
                view.title.uppercase(),
                style = MaterialTheme.typography.labelSmall,
                color = fg.copy(alpha = TextEmphasis.Tertiary),
            )
            Spacer(Modifier.weight(1f))
            Text(
                view.headline,
                style = MaterialTheme.typography.bodyMedium,
                color = fg,
                maxLines = 1,
            )
        }
        val barDetails = (view.rows.map { "${it.label} · ${it.share}" } + view.resets).joinToString("\n")
        TooltipBox(
            positionProvider = TooltipDefaults.rememberPlainTooltipPositionProvider(),
            tooltip = { PlainTooltip { Text(barDetails) } },
            state = rememberTooltipState(),
        ) {
            SegmentedTrack(
                slices = view.bar.map { slice -> contextToneColor(slice.tone, fg) to slice.percent },
                ticks = emptyList(),
                modifier = Modifier.testTag(WeeklyUsage.TestIds.BAR),
            )
        }
        view.rows.forEach { row ->
            TooltipBox(
                positionProvider = TooltipDefaults.rememberPlainTooltipPositionProvider(),
                tooltip = { PlainTooltip { Text("${row.label} · ${row.share}\n${view.resets}") } },
                state = rememberTooltipState(),
            ) {
                Row(
                    verticalAlignment = Alignment.CenterVertically,
                    modifier = Modifier
                        .fillMaxWidth()
                        .testTag(WeeklyUsage.TestIds.ROW),
                ) {
                    Box(
                        modifier = Modifier
                            .size(10.dp)
                            .clip(RoundedCornerShape(3.dp))
                            .background(contextToneColor(row.tone, fg)),
                    )
                    Spacer(Modifier.width(8.dp))
                    Text(
                        row.label,
                        style = MaterialTheme.typography.bodySmall,
                        color = fg.copy(alpha = TextEmphasis.Secondary),
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                        modifier = Modifier.weight(1f),
                    )
                    Text(
                        row.share,
                        style = MaterialTheme.typography.labelSmall,
                        color = fg.copy(alpha = TextEmphasis.Secondary),
                        maxLines = 1,
                    )
                }
            }
        }
        Text(
            view.resets,
            style = MaterialTheme.typography.labelSmall,
            color = fg.copy(alpha = TextEmphasis.Tertiary),
        )
    }
}

/**
 * The inline Alert over the composer (genUI `Alert` type `warning`, the
 * catalog Alert's look): the warning glyph, the title, the optional detail
 * and the actions in a row (the first filled, the rest outline). `upgrade` opens [WeeklyUsage.UPGRADE_URL];
 * `ownAccount` = THE session account switch ([onOwnAccount], the Usage
 * sheet's account picker — the usage wall's Switch account).
 * #EXP-2369: the cloud device's hours-used-up Alert draws through this same
 * Alert in the same slot ([testTag] `cloud-device-limit`, [actionTagPrefix] `cloud-alert`).
 */
@OptIn(ExperimentalLayoutApi::class)
@Composable
internal fun WeeklyLimitAlert(
    alert: WeeklyUsage.Alert,
    onOwnAccount: (() -> Unit)?,
    modifier: Modifier = Modifier,
    testTag: String = WeeklyUsage.TestIds.ALERT,
    actionTagPrefix: String = "weekly-limit",
) {
    val uriHandler = LocalUriHandler.current
    val tone = DesignTokens.Semantic.Yellow
    Row(
        horizontalArrangement = Arrangement.spacedBy(10.dp),
        modifier = modifier
            .fillMaxWidth()
            .clip(RoundedCornerShape(DesignTokens.Radius.Lg))
            .background(MaterialTheme.colorScheme.surface)
            .border(1.dp, tone.copy(alpha = 0.6f), RoundedCornerShape(DesignTokens.Radius.Lg))
            .padding(12.dp)
            .testTag(testTag),
    ) {
        Icon(ExpIcons.uiWarning, contentDescription = null, tint = tone, modifier = Modifier.size(16.dp))
        Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
            Text(
                alert.title,
                style = MaterialTheme.typography.labelLarge,
                color = MaterialTheme.colorScheme.onSurface,
            )
            alert.detail?.let { detail ->
                Text(
                    detail,
                    style = MaterialTheme.typography.labelMedium,
                    color = MaterialTheme.colorScheme.onSurface.copy(alpha = TextEmphasis.Secondary),
                )
            }
            FlowRow(
                horizontalArrangement = Arrangement.spacedBy(8.dp),
                verticalArrangement = Arrangement.spacedBy(8.dp),
                modifier = Modifier.padding(top = 4.dp),
            ) {
                alert.actions.forEachIndexed { index, action ->
                    val onClick: (() -> Unit)? = when (action.id) {
                        WeeklyUsage.ACTION_UPGRADE -> {
                            { runCatching { uriHandler.openUri(WeeklyUsage.UPGRADE_URL) } }
                        }
                        else -> onOwnAccount
                    }
                    // The first = the filled primary pill, the rest =
                    // outline (the GlassPill's rest paint: the card fill
                    // behind the hairline).
                    if (onClick != null) {
                        GlassPill(
                            action.label,
                            onClick = onClick,
                            size = PillSize.Sm,
                            mode = PillMode.Action,
                            primary = index == 0,
                            icon = null,
                            modifier = Modifier.testTag("$actionTagPrefix-${action.id}"),
                        )
                    }
                }
            }
        }
    }
}

/**
 * #EXP-2369 (cloud-device.json AT A SESSION): the cloud device's
 * hours-used-up Alert (`limitAlert`) in the weekly Alert's slot over the
 * composer, drawn by THE same [WeeklyLimitAlert]: `upgrade` opens the weekly
 * upgradeUrl, `ownAccount` = [onOwnAccount] (the session account switch).
 * Nothing when the hours are left.
 */
@Composable
internal fun CloudSessionLimitAlert(
    view: com.exponential.app.domain.CloudDevice.View,
    onOwnAccount: (() -> Unit)?,
    modifier: Modifier = Modifier,
) {
    val cloud = com.exponential.app.domain.CloudDevice.limitAlert(view.tier, view.activeSeconds, view.periodEnd) ?: return
    WeeklyLimitAlert(
        alert = WeeklyUsage.Alert(cloud.title, null, cloud.actions.map { WeeklyUsage.Action(it.key, it.label) }),
        onOwnAccount = onOwnAccount,
        modifier = modifier,
        testTag = CLOUD_SESSION_ALERT_TAG,
        actionTagPrefix = "cloud-alert",
    )
}
