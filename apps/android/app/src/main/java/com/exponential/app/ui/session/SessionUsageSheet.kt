package com.exponential.app.ui.session

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import com.exponential.app.ui.components.InlineSpinner
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.exponential.app.domain.AgentHealthRules
import com.exponential.app.domain.AgentUsagePresentation
import com.exponential.app.domain.ContextLayoutPresentation
import com.exponential.app.domain.caption
import com.exponential.app.domain.SessionAccountOption
import com.exponential.app.domain.SessionAccountSwitch
import com.exponential.app.domain.label
import com.exponential.app.ui.components.DEFAULT_AGENT
import com.exponential.app.ui.components.CircleIconButton
import com.exponential.app.ui.components.GroupDivider
import com.exponential.app.ui.components.LocalToaster
import com.exponential.app.ui.components.SegmentedTrack
import com.exponential.app.ui.components.contextToneColor
import com.exponential.app.ui.components.agentIconPainter
import com.exponential.app.ui.components.agentIconTint
import com.exponential.app.ui.components.GlassSheet
import com.exponential.app.ui.icons.ExpIcons
import com.exponential.app.ui.issue.NeedsInputAmber
import com.exponential.app.ui.theme.TextEmphasis

/**
 * THE Usage sheet (EXP-688/EXP-909) behind a session composer's ring and the
 * rate-limit wall's "Switch account": the run's account, its windows, the
 * context window and the other logins to switch to. The session view and the
 * chat / agent channel (the ROOT's view model) open the same one.
 */
@Composable
internal fun SessionUsageSheet(
    viewModel: AgentSessionViewModel,
    open: Boolean,
    onDismiss: () -> Unit,
) {
    val activity by viewModel.activity.collectAsStateWithLifecycle()
    val agentUsage by viewModel.agentUsage.collectAsStateWithLifecycle()
    val agentAccount by viewModel.agentAccount.collectAsStateWithLifecycle()
    val accountSwitch by viewModel.accountSwitch.collectAsStateWithLifecycle()
    val switchingAccount by viewModel.switchingAccount.collectAsStateWithLifecycle()
    val sessionUsage by viewModel.sessionUsage.collectAsStateWithLifecycle()
    val sessionContextLayout by viewModel.sessionContextLayout.collectAsStateWithLifecycle()
    val toaster = LocalToaster.current
    // EXP-1051: the context-window legend is folded by default — the bar and
    // its headline are the glance, the per-layer numbers the follow-up.
    var contextLayoutExpanded by rememberSaveable { mutableStateOf(false) }
    // The header's brand mark: the run's agent (claude when it named none).
    val session by viewModel.session.collectAsStateWithLifecycle()
    val workingAgent = session?.cli?.takeIf { it.isNotBlank() } ?: DEFAULT_AGENT
    // ── The Usage overlay (EXP-688/EXP-909) — behind the bar's ring
    // (EXP-893). It retires with the run: an ended row reports no windows, so
    // nothing here has anything to show. Stale numbers are NOT a reason to
    // hide it — they dim and date themselves instead.
    val sheetUsage = agentUsage
    // EXP-746: this run's own context/spend meter — a second, independent
    // source, so the sheet stays reachable while EITHER has something.
    val contextUsage = sessionUsage
    val switchOptions = accountSwitch.options
    // #EXP-2370: the Exponential AI account's week (the composer polls it).
    val weekly = rememberWeeklyUsage(viewModel)
    LaunchedEffect(sheetUsage, contextUsage, switchOptions, weekly) {
        if (sheetUsage == null && contextUsage == null && switchOptions.isEmpty() && weekly == null) {
            onDismiss()
        }
    }
    // EXP-909: one on-demand refresh of the run's login when the overlay
    // opens — the machine answers by re-reporting, which arrives through sync.
    // Once per open; the VM refuses it when there is nothing to ask.
    // #EXP-2370: the weekly figures are re-read on the same open.
    LaunchedEffect(open) {
        if (open) {
            viewModel.refreshRunUsage()
            viewModel.refreshWeeklyUsage()
        }
    }
    if (open && (sheetUsage != null || contextUsage != null || switchOptions.isNotEmpty() || weekly != null)) {
        // EXP-909: THE overlay, identical ×4 — the run's account as the
        // header, its windows, the Context line, then only the OTHER accounts.
        val nowMs = rememberUsageClock()
        val runAccount = switchOptions.firstOrNull { it.current }
        val otherAccounts = switchOptions.filter { it != runAccount }
        // Whose limits the header names — read one block early, so the context
        // window above it knows whether anything follows it (EXP-1051).
        val headerCaption = runAccount?.caption
            ?: agentAccount?.let(AgentUsagePresentation::accountCaption)
        GlassSheet(title = "Usage", onDismiss = onDismiss) {
            Column(
                modifier = Modifier
                    .fillMaxWidth()
                    .verticalScroll(rememberScrollState())
                    // EXP-698: 16dp — the group inset every other sheet uses.
                    .padding(horizontal = 16.dp),
                verticalArrangement = Arrangement.spacedBy(12.dp),
            ) {
                // ── #EXP-2370 (weekly-usage.json): the Exponential AI
                // account's week FIRST, above the context window.
                if (weekly != null) {
                    WeeklyUsageSection(weekly)
                    if (contextUsage != null || headerCaption != null || sheetUsage != null || otherAccounts.isNotEmpty()) {
                        GroupDivider()
                    }
                }
                // ── EXP-1051: where this run's context window actually GOES.
                // FIRST, above the machine's plan limits: the window is the
                // thing the person can act on (compact, start fresh), and the
                // layers say whether acting would even help. Folded to the bar
                // + headline; the legend is the tap.
                val contextWindow = ContextLayoutPresentation.contextWindowView(
                    contextUsage,
                    sessionContextLayout,
                )
                if (contextWindow != null) {
                    val fg = MaterialTheme.colorScheme.onSurface
                    Column(
                        modifier = Modifier
                            .fillMaxWidth()
                            .testTag("session-context-window"),
                        verticalArrangement = Arrangement.spacedBy(8.dp),
                    ) {
                        Row(
                            verticalAlignment = Alignment.CenterVertically,
                            modifier = Modifier
                                .fillMaxWidth()
                                .clickable { contextLayoutExpanded = !contextLayoutExpanded },
                        ) {
                            Text(
                                ContextLayoutPresentation.TITLE.uppercase(),
                                style = MaterialTheme.typography.labelSmall,
                                color = fg.copy(alpha = TextEmphasis.Tertiary),
                            )
                            Spacer(Modifier.weight(1f))
                            // The spend rides beside the numbers, where the
                            // old one-line Context block carried it.
                            AgentUsagePresentation.formatUsageCost(contextUsage)?.let { cost ->
                                Text(
                                    cost,
                                    style = MaterialTheme.typography.labelSmall,
                                    color = fg.copy(alpha = TextEmphasis.Tertiary),
                                    maxLines = 1,
                                )
                                Spacer(Modifier.width(8.dp))
                            }
                            Text(
                                contextWindow.headline,
                                style = MaterialTheme.typography.bodyMedium,
                                color = fg,
                                maxLines = 1,
                            )
                            Spacer(Modifier.width(6.dp))
                            Icon(
                                if (contextLayoutExpanded) {
                                    ExpIcons.uiChevronDown
                                } else {
                                    ExpIcons.uiChevronRight
                                },
                                contentDescription = null,
                                modifier = Modifier.size(12.dp),
                                tint = fg.copy(alpha = TextEmphasis.Tertiary),
                            )
                        }
                        SegmentedTrack(
                            slices = contextWindow.bar.map { slice ->
                                contextToneColor(slice.tone, fg) to slice.percent
                            },
                            ticks = contextWindow.ticks,
                        )
                        if (contextLayoutExpanded) {
                            contextWindow.legend.forEach { row ->
                                Column(
                                    modifier = Modifier.fillMaxWidth(),
                                    verticalArrangement = Arrangement.spacedBy(2.dp),
                                ) {
                                    Row(
                                        verticalAlignment = Alignment.CenterVertically,
                                        modifier = Modifier.fillMaxWidth(),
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
                                            // `≈` on every layer the device
                                            // guessed rather than counted.
                                            if (row.estimated) "≈${row.tokens}" else row.tokens,
                                            style = MaterialTheme.typography.labelSmall,
                                            color = fg.copy(alpha = TextEmphasis.Tertiary),
                                            maxLines = 1,
                                        )
                                        Spacer(Modifier.width(10.dp))
                                        Text(
                                            row.percent,
                                            style = MaterialTheme.typography.labelSmall,
                                            color = fg.copy(alpha = TextEmphasis.Secondary),
                                            maxLines = 1,
                                        )
                                    }
                                    // What the layer is made of, when the
                                    // device named it (`project`'s CLAUDE.md
                                    // list) — under the label, not beside it.
                                    row.detail?.let { detail ->
                                        Text(
                                            detail,
                                            style = MaterialTheme.typography.labelSmall,
                                            color = fg.copy(alpha = TextEmphasis.Quaternary),
                                            maxLines = 2,
                                            overflow = TextOverflow.Ellipsis,
                                            modifier = Modifier.padding(start = 18.dp),
                                        )
                                    }
                                }
                            }
                        }
                    }
                    if (headerCaption != null || sheetUsage != null) GroupDivider()
                }
                // ── Header: whose limits these are. The brand mark says the
                // agent, the caption the login, and the trailing slot carries
                // the health badge when there is one — else the plan, which is
                // then the only place the plan string appears.
                if (headerCaption != null) {
                    Row(
                        verticalAlignment = Alignment.CenterVertically,
                        modifier = Modifier.fillMaxWidth(),
                    ) {
                        Icon(
                            agentIconPainter(workingAgent),
                            contentDescription = null,
                            modifier = Modifier.size(16.dp),
                            tint = agentIconTint(workingAgent),
                        )
                        Spacer(Modifier.width(8.dp))
                        Text(
                            headerCaption,
                            style = MaterialTheme.typography.bodyMedium,
                            color = MaterialTheme.colorScheme.onSurface,
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis,
                            modifier = Modifier.weight(1f),
                        )
                        val headerBadge = runAccount
                            ?.let { AgentHealthRules.badgeLabel(it.health) }
                        val headerPlan = runAccount?.plan
                            ?.takeIf { it != headerCaption }
                            ?: agentAccount?.plan?.takeIf { it != headerCaption }
                        when {
                            headerBadge != null -> Text(
                                headerBadge,
                                style = MaterialTheme.typography.labelSmall,
                                color = NeedsInputAmber,
                                maxLines = 1,
                            )
                            headerPlan != null -> Text(
                                headerPlan,
                                style = MaterialTheme.typography.labelSmall,
                                color = MaterialTheme.colorScheme.onSurface.copy(
                                    alpha = TextEmphasis.Tertiary,
                                ),
                                maxLines = 1,
                            )
                        }
                    }
                }
                // ── The run's own windows. "Checking…" while its login has
                // reported none yet: a machine still working must not read as
                // a machine with nothing to say.
                if (sheetUsage != null && sheetUsage.windows.isNotEmpty()) {
                    UsageWindows(usage = sheetUsage)
                } else if (headerCaption != null) {
                    Text(
                        "Checking…",
                        style = MaterialTheme.typography.labelSmall,
                        color = MaterialTheme.colorScheme.onSurface.copy(alpha = TextEmphasis.Tertiary),
                    )
                }
                // EXP-1051: the old one-line "Context" block (title · numbers ·
                // cost + a single-fill meter) is GONE — the block at the top of
                // this sheet is the same reading, broken down.
                // ── EXP-849 phase 3 / EXP-909: the OTHER logins this machine
                // holds for the agent — the readout IS the switch control.
                // Claude only, idle only, owner only; a refused row keeps its
                // button and says why rather than hiding it mid-run.
                if (otherAccounts.isNotEmpty()) {
                    GroupDivider()
                    Text(
                        SessionAccountSwitch.SECTION_TITLE.uppercase(),
                        style = MaterialTheme.typography.labelSmall,
                        color = MaterialTheme.colorScheme.onSurface.copy(alpha = TextEmphasis.Tertiary),
                    )
                    otherAccounts.forEach { option ->
                        SessionAccountRow(
                            option = option,
                            refusal = accountSwitch.refusal(option, activity.turnState),
                            switching = switchingAccount == option.profileId,
                            nowMs = nowMs,
                            // EXP-849: `sessions.send({sessionId, account})`;
                            // the host resumes the same row on that login.
                            onSwitch = {
                                viewModel.switchAccount(option)
                                onDismiss()
                            },
                            // EXP-1051: a refused row no longer carries its
                            // reason as a permanent caption — tapping the
                            // disabled control says it, once.
                            onRefused = { toaster.error(it) },
                        )
                    }
                }
                Spacer(Modifier.height(8.dp))
            }
        }
    }
}

/**
 * EXP-849 phase 3 / EXP-909: ONE OTHER login of this run's agent on its
 * machine — the identity line, its health, its own numbers in the mini form,
 * and an ICON-ONLY switch. A refused switch keeps the button — the reason is
 * nearly always something the person can change (wait for the turn, sign in on
 * the machine), and a control that vanishes mid-run reads as a bug.
 *
 * EXP-1051: the reason is no longer a caption UNDER the row. Three of those
 * stacked under three rows pushed the sheet's real content off a phone, and
 * the reason is only wanted by whoever just tried: tapping the disabled
 * control hands it to [onRefused], which floats it once.
 *
 * No "Active login" / "Default" caption: the header above names the login the
 * run is ON, so every row here is by definition another one.
 */
@Composable
private fun SessionAccountRow(
    option: SessionAccountOption,
    refusal: String?,
    switching: Boolean,
    nowMs: Long,
    onSwitch: () -> Unit,
    onRefused: (String) -> Unit,
) {
    Column(
        modifier = Modifier
            .fillMaxWidth()
            // Per-profile, matching iOS's a11y ids: two account rows in one
            // overlay have to be tellable apart from a test.
            .testTag("session-account-${option.profileId}"),
        verticalArrangement = Arrangement.spacedBy(4.dp),
    ) {
        Row(verticalAlignment = Alignment.CenterVertically, modifier = Modifier.fillMaxWidth()) {
            Text(
                option.caption,
                style = MaterialTheme.typography.bodyMedium,
                color = MaterialTheme.colorScheme.onSurface,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
                modifier = Modifier.weight(1f),
            )
            AgentHealthRules.badgeLabel(option.health)?.let { badge ->
                Spacer(Modifier.width(6.dp))
                Text(
                    badge,
                    style = MaterialTheme.typography.labelSmall,
                    color = NeedsInputAmber,
                    maxLines = 1,
                )
            }
            Spacer(Modifier.width(8.dp))
            if (switching) {
                InlineSpinner(
                    size = 16.dp,
                    strokeWidth = 1.5.dp,
                    color = MaterialTheme.colorScheme.onSurface.copy(alpha = TextEmphasis.Secondary),
                )
            } else {
                // A refused switch: the button stays, disabled, and the AREA
                // around it takes the tap so the reason has somewhere to come
                // from (a disabled control swallows nothing).
                Box(
                    modifier = if (refusal != null) {
                        Modifier.clickable { onRefused(refusal) }
                    } else {
                        Modifier
                    },
                ) {
                    CircleIconButton(
                        ExpIcons.uiSwap,
                        contentDescription = SessionAccountSwitch.SWITCH_LABEL,
                        onClick = onSwitch,
                        enabled = refusal == null,
                        borderless = true,
                        modifier = Modifier.testTag("switch-account-${option.profileId}"),
                    )
                }
            }
        }
        AgentUsageMini(usage = option.usage)
        AgentUsagePresentation.usageAge(option.usage, nowMs)?.let { age ->
            Text(
                age,
                style = MaterialTheme.typography.labelSmall,
                color = MaterialTheme.colorScheme.onSurface.copy(alpha = TextEmphasis.Quaternary),
            )
        }
    }
}
