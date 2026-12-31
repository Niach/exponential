package com.exponential.app.ui.components

import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalUriHandler
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import at.exponential.ui.primitives.MeterTrack
import com.exponential.app.data.api.SteerDevice
import com.exponential.app.data.api.TrpcException
import com.exponential.app.data.api.isTransportError
import com.exponential.app.data.api.trpcErrorMessage
import com.exponential.app.domain.CloudDevice
import com.exponential.app.domain.DevicesList
import com.exponential.app.domain.WeeklyUsage
import com.exponential.app.ui.ci.CiSurface
import com.exponential.app.ui.icons.ExpIcons
import com.exponential.app.ui.theme.DesignTokens
import com.exponential.app.ui.theme.GlassTokens
import com.exponential.app.ui.theme.TextEmphasis
import com.exponential.app.ui.theme.glassRow
import kotlinx.coroutines.launch
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put
import kotlinx.serialization.json.putJsonObject

// #EXP-2369 (fixtures/cloud-device.json, UI ×4): the cloud device's pieces,
// every one reading ONE typed seam ([CloudDeviceSource]): the create card (the
// FIRST card of the device-setup block), the header badges, the hours-used-up
// Alert, the Usage rows and the gear menu's rows with their destructive
// confirms. Live = [LiveCloudDeviceSource]: the synced `cloud_devices` rows
// (a device IS a cloud device when a row names its devices row), the plan from
// `cloud.status` and the `cloud.*` mutations; a refusal toasts the fixture's
// copy. The specimen (`sg_cloud-device`) feeds it the fixture's `specimen` views.

/** #EXP-2372: the person's starter repository on their cloud device (the
 *  first-prompt card's row and the composer it opens: the team, the
 *  repository and the device's machine id). */
data class CloudStarter(val repositoryId: String, val teamId: String, val remote: String, val machineId: String)

/** THE seam: the person's own cloud device, a device's cloud view, and the actions. */
interface CloudDeviceSource {
    /** false = no plan and no cloud device: the create card stays hidden. */
    val enabled: Boolean

    /** The plan's tier: the create card's tier, preselected and not pickable (null = pickable). */
    val entitlementTier: String? get() = null

    /** The person's own cloud device (null = none, or a deleted one). */
    fun mine(): CloudDevice.View?

    /** The cloud view of the devices row [deviceRowId] (null = not a cloud device). */
    fun view(deviceRowId: String): CloudDevice.View?

    /** THE cloud test: a cloud_devices row names this devices row (never `devices.kind`). */
    fun isCloud(deviceRowId: String?): Boolean = deviceRowId != null && view(deviceRowId) != null

    /** #EXP-2372: set while the person's card offers the first prompt (`firstPrompt`). */
    fun starter(): CloudStarter? = null

    /** Re-reads the plan (`cloud.status`); the device-setup block and Agents call it on show. */
    suspend fun refresh() {}

    /** create(tier, teamId), suspend, restart, reset, delete. The limit Alert's `upgrade` and
     *  `ownAccount` never come here: they open the pricing page / the device's sign-in.
     *  [teamId] (create, #EXP-2372) = the team the card is shown in: the starter team. */
    suspend fun act(action: String, tier: String? = null, teamId: String? = null): Result<Unit>
}

/** No cloud data (previews, tests): no card, every action fails. */
object NoCloudDeviceSource : CloudDeviceSource {
    override val enabled = false
    override fun mine(): CloudDevice.View? = null
    override fun view(deviceRowId: String): CloudDevice.View? = null
    override suspend fun act(action: String, tier: String?, teamId: String?): Result<Unit> =
        Result.failure(UnsupportedOperationException(CloudDevice.Copy.TITLE))
}

/** The specimen's source: fixed views, every action fails like live. */
class SpecimenCloudDeviceSource(
    private val own: CloudDevice.View?,
    private val views: Map<String, CloudDevice.View> = emptyMap(),
    private val starter: CloudStarter? = null,
) : CloudDeviceSource {
    override val enabled = true
    override fun mine(): CloudDevice.View? = own
    override fun view(deviceRowId: String): CloudDevice.View? = views[deviceRowId]
    override fun starter(): CloudStarter? = starter
    override suspend fun act(action: String, tier: String?, teamId: String?): Result<Unit> = NoCloudDeviceSource.act(action, tier, teamId)
}

/** The app root provides [LiveCloudDeviceSource]; its reads are snapshot state. */
val LocalCloudDeviceSource = staticCompositionLocalOf<CloudDeviceSource> { NoCloudDeviceSource }

/** Whether [device] is a cloud device: its devices row has a cloud_devices row. */
@Composable
fun isCloudDevice(device: SteerDevice): Boolean = LocalCloudDeviceSource.current.isCloud(device.rowId)

/**
 * #EXP-2369 (cloud-device.json PRESENCE IN LISTS, `devicePresence`): how a
 * device row in a list draws its presence. A cloud device that is not running
 * = no live dot, not muted, its state badge ([CloudPresenceBadge]) in place
 * of the online dot / Offline line; every other device keeps the heartbeat.
 */
fun CloudDeviceSource.presence(device: SteerDevice): CloudDevice.Presence {
    // #EXP-2873: a signed-out one is offline, no cloud state.
    if (device.signedOut) return CloudDevice.devicePresence(online = false, cloud = null)
    val view = device.rowId?.let(::view)
    return CloudDevice.devicePresence(device.online, view?.let { CloudDevice.CloudPresenceInput(it.state, it.queued) } ?: device.cloud)
}

/** [CloudDeviceSource.presence] through the composition's seam. */
@Composable
fun devicePresence(device: SteerDevice): CloudDevice.Presence = LocalCloudDeviceSource.current.presence(device)

/** The state badge a list row draws where its online dot goes (the header's state badge). */
@Composable
fun CloudPresenceBadge(badge: CloudDevice.Badge, modifier: Modifier = Modifier) {
    GlassPill(badge.label, size = PillSize.Sm, dot = toneColor(badge.tone), modifier = modifier.testTag("cloud-device-presence"))
}

/** The failed-action toast of an action through the seam. */
@Composable
fun rememberCloudAction(): (action: String, tier: String?) -> Unit {
    val act = rememberCloudCreate()
    return { action, tier -> act(action, tier, null) }
}

/** [rememberCloudAction] with the create's starter team (#EXP-2372). */
@Composable
private fun rememberCloudCreate(): (action: String, tier: String?, teamId: String?) -> Unit {
    val source = LocalCloudDeviceSource.current
    val toaster = LocalToaster.current
    val scope = androidx.compose.runtime.rememberCoroutineScope()
    return { action, tier, teamId ->
        scope.launch {
            // `Couldn't <verb> cloud device` (the toast's words are
            // FeedbackStates'), a refusal's fixture copy as its description.
            source.act(action, tier, teamId).onFailure { error ->
                val message = if (error is TrpcException || isTransportError(error)) trpcErrorMessage(error, "") else null
                toaster.failedAction(action, CloudDevice.Copy.TITLE.lowercase(), message)
            }
        }
    }
}

/** A badge tone's dot colour (`badges[*].tone`). */
@Composable
private fun toneColor(tone: String): Color = when (tone) {
    "success" -> DesignTokens.Semantic.Green
    "danger" -> DesignTokens.Semantic.Red
    "info" -> DesignTokens.Semantic.Blue
    "warning" -> DesignTokens.Semantic.Yellow
    else -> MaterialTheme.colorScheme.onSurface.copy(alpha = TextEmphasis.Tertiary)
}

/** A meter's fill by its row's tone (`usageRows`). */
private fun meterColor(tone: String): Color = when (tone) {
    "danger" -> DesignTokens.Semantic.Red
    "warning" -> DesignTokens.Semantic.Yellow
    else -> GlassTokens.UsageFill
}

// ── THE create card ──

/**
 * The device-setup block's FIRST section for [view] (`createCard`): `create` =
 * the tier rows + `copy.create`, `progress` = the Progress bar over the four
 * steps, `firstPrompt` (#EXP-2372, [starter] set) = the starter repository's
 * row + `copy.firstPrompt` ([onFirstPrompt] opens THE composer), `none` =
 * nothing. [tierPick] seeds the picked tier (null = default); a plan's tier
 * ([CloudDeviceSource.entitlementTier]) is fixed: preselected, not pickable.
 * [teamId] = the team the card is shown in (the create's starter team).
 */
@Composable
fun CloudCreateCard(
    view: CloudDevice.View?,
    modifier: Modifier = Modifier,
    tierPick: String? = null,
    teamId: String? = null,
    starter: CloudStarter? = null,
    onFirstPrompt: ((CloudStarter) -> Unit)? = null,
) {
    val card = CloudDevice.createCard(view?.state, view?.step, starter != null)
    if (card == "none") return
    val act = rememberCloudCreate()
    val planTier = LocalCloudDeviceSource.current.entitlementTier
    var pickedState by remember { mutableStateOf(tierPick) }
    val picked = planTier ?: pickedState
    Column(
        // #EXP-2502 (one card level): a plain section of its host's card (the
        // team-setup step card, the Add device sheet), never a card of its
        // own. The tier rows are radio controls, so they keep their outline.
        modifier = modifier.fillMaxWidth().testTag("cloud-device-card"),
        verticalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        CardHeader(icon = ExpIcons.uiCloud, title = CloudDevice.Copy.TITLE)
        if (card == "create") {
            Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                CloudDevice.tierRows(picked).forEach { row ->
                    TierRow(row, onClick = if (planTier == null) ({ pickedState = row.key }) else null)
                }
            }
            Row {
                GlassPill(
                    label = CloudDevice.Copy.CREATE,
                    primary = true,
                    size = PillSize.Sm,
                    onClick = { act("create", picked ?: CloudDevice.DEFAULT_TIER, teamId) },
                    modifier = Modifier.testTag("cloud-device-create"),
                )
            }
        } else if (card == "firstPrompt" && starter != null) {
            StarterRow(starter.remote)
            Row {
                GlassPill(
                    label = CloudDevice.Copy.FIRST_PROMPT,
                    primary = true,
                    size = PillSize.Sm,
                    onClick = { onFirstPrompt?.invoke(starter) },
                    modifier = Modifier.testTag("cloud-device-first-prompt"),
                )
            }
        } else if (view != null) {
            val progress = CloudDevice.createProgress(view.state, view.step, view.queued)
            MeterTrack(
                fraction = progress.value.toFloat(),
                height = 4.dp,
                track = GlassTokens.StrokeStrong,
                fill = MaterialTheme.colorScheme.onSurface,
            )
            Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
                progress.steps.forEach { step -> StepRow(step) }
            }
        }
    }
}

/** The starter repository's ONE row: the `ui-repository` concept, its remote. */
@Composable
private fun StarterRow(remote: String) {
    Row(
        modifier = Modifier
            .fillMaxWidth()
            // #EXP-2502: a plain row of the card, no box of its own.
            .padding(vertical = 4.dp)
            .testTag("cloud-device-starter"),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(10.dp),
    ) {
        Icon(
            ExpIcons.byConcept("ui-repository") ?: ExpIcons.uiRepository,
            contentDescription = null,
            tint = MaterialTheme.colorScheme.onSurface.copy(alpha = TextEmphasis.Secondary),
            modifier = Modifier.size(16.dp),
        )
        Text(
            remote,
            style = MaterialTheme.typography.bodyMedium,
            color = MaterialTheme.colorScheme.onSurface,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
            modifier = Modifier.weight(1f),
        )
    }
}

/** One tier: bold label, the muted spec, the picked one bordered + ticked. */
@Composable
private fun TierRow(row: CloudDevice.TierRow, onClick: (() -> Unit)?) {
    val shape = RoundedCornerShape(GlassTokens.RowRadius)
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .glassRow(active = row.selected)
            .then(if (row.selected) Modifier.border(1.dp, MaterialTheme.colorScheme.onSurface.copy(alpha = TextEmphasis.Secondary), shape) else Modifier)
            .then(if (onClick != null) Modifier.clickable(onClick = onClick) else Modifier)
            .padding(horizontal = 12.dp, vertical = 10.dp)
            .testTag("cloud-tier-${row.key}"),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(10.dp),
    ) {
        Text(
            row.label,
            style = MaterialTheme.typography.bodyLarge.copy(fontWeight = FontWeight.Bold),
            color = MaterialTheme.colorScheme.onSurface,
        )
        Text(
            row.spec,
            style = MaterialTheme.typography.bodyMedium,
            color = MaterialTheme.colorScheme.onSurface.copy(alpha = TextEmphasis.Tertiary),
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
            modifier = Modifier.weight(1f),
        )
        if (row.selected) {
            Icon(ExpIcons.uiCheck, contentDescription = null, tint = MaterialTheme.colorScheme.onSurface, modifier = Modifier.size(16.dp))
        }
    }
}

/** The readiness marks by CONCEPT (web `STEP_ICON`); running = THE spinner. */
private val STEP_ICONS = mapOf("done" to "trace-task-done", "pending" to "trace-task-pending", "error" to "trace-failed")

/** One create step with its device-readiness mark: done ✓, running spinner,
 *  pending dashed ring, error the failed mark; the `detail` (Queued) muted trailing. */
@Composable
private fun StepRow(step: CloudDevice.ProgressStep) {
    Row(
        modifier = Modifier.fillMaxWidth().testTag("cloud-step-${step.key}"),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(10.dp),
    ) {
        Box(Modifier.size(16.dp), contentAlignment = Alignment.Center) {
            when (step.status) {
                "running" -> InlineSpinner(size = 14.dp, color = MaterialTheme.colorScheme.onSurface)
                else -> Icon(
                    ExpIcons.byConcept(STEP_ICONS.getValue(step.status)) ?: ExpIcons.uiMore,
                    contentDescription = step.status,
                    tint = when (step.status) {
                        "done" -> DesignTokens.Semantic.Green
                        "error" -> DesignTokens.Semantic.Red
                        else -> MaterialTheme.colorScheme.onSurface.copy(alpha = TextEmphasis.Tertiary)
                    },
                    modifier = Modifier.size(16.dp),
                )
            }
        }
        Text(
            step.label,
            style = MaterialTheme.typography.bodyLarge,
            color = MaterialTheme.colorScheme.onSurface.copy(alpha = if (step.status == "pending") TextEmphasis.Tertiary else 1f),
            modifier = Modifier.weight(1f),
        )
        step.detail?.let {
            Text(it, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurface.copy(alpha = TextEmphasis.Tertiary))
        }
    }
}

// ── THE device page's cloud pieces ──

/** The header's badges: the tier (`tiers[tier].label`), then the state
 *  (`stateBadge`), or #EXP-2873's line while the device is [signedOut]. */
@Composable
fun CloudDeviceBadges(view: CloudDevice.View, signedOut: Boolean = false) {
    GlassPill(CloudDevice.TIERS[view.tier]?.label.orEmpty(), size = PillSize.Sm, modifier = Modifier.testTag("cloud-tier-badge"))
    DevicesList.signedOutLine(signedOut, mine = true)?.let {
        DeviceSignedOutLine(it)
        return
    }
    CloudDevice.stateBadge(view.state, view.queued)?.let { badge ->
        GlassPill(badge.label, size = PillSize.Sm, dot = toneColor(badge.tone), modifier = Modifier.testTag("cloud-state-badge"))
    }
}

/**
 * The inline Alert once the period's hours are used up (`limitAlert`), its actions as
 * buttons, like the weekly bar's Alert (#3931): `upgrade` opens [WeeklyUsage.UPGRADE_URL],
 * `ownAccount` = [onOwnAccount] (the device's Add account sign-in). Neither goes through
 * the seam, so neither ends in the failed-action toast; a null [onOwnAccount]
 * (the specimen) leaves that button inert.
 */
@Composable
fun CloudLimitAlert(view: CloudDevice.View, modifier: Modifier = Modifier, onOwnAccount: (() -> Unit)? = null) {
    val alert = CloudDevice.limitAlert(view.tier, view.activeSeconds, view.periodEnd) ?: return
    val uriHandler = LocalUriHandler.current
    val tree = remember(alert.title) {
        buildJsonObject {
            put("id", "cloud-limit-alert")
            put("component", "Alert")
            putJsonObject("props") {
                put("type", "warning")
                put("title", alert.title)
            }
        }
    }
    Column(modifier = modifier.fillMaxWidth().testTag("cloud-limit-alert"), verticalArrangement = Arrangement.spacedBy(8.dp)) {
        CiSurface(surfaceId = "cloud-limit-alert", tree = tree, modifier = Modifier.fillMaxWidth())
        FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
            alert.actions.forEachIndexed { i, action ->
                GlassPill(
                    action.label,
                    size = PillSize.Sm,
                    primary = i == 0,
                    onClick = {
                        when (action.key) {
                            "upgrade" -> runCatching { uriHandler.openUri(WeeklyUsage.UPGRADE_URL) }
                            else -> onOwnAccount?.invoke()
                        }
                    },
                    modifier = Modifier.testTag("cloud-alert-${action.key}"),
                )
            }
        }
    }
}

/** `copy.usage`: the three rows, label + value on a line, the meter under it (phones). */
@Composable
fun CloudUsageSection(view: CloudDevice.View, modifier: Modifier = Modifier) {
    // The page's section geometry: the band inset like Accounts/Running.
    Column(modifier = modifier.fillMaxWidth().padding(horizontal = 16.dp).testTag("cloud-usage")) {
        SectionHeader(CloudDevice.Copy.USAGE)
        CloudDevice.usageRows(view.tier, view.activeSeconds, view.diskBytes, view.busySessions).forEach { row ->
            Column(
                Modifier.fillMaxWidth().padding(horizontal = 12.dp, vertical = 8.dp).testTag("cloud-usage-${row.key}"),
                verticalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Text(row.label, style = MaterialTheme.typography.bodyLarge, color = MaterialTheme.colorScheme.onSurface, modifier = Modifier.weight(1f))
                    Text(row.value, style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurface.copy(alpha = TextEmphasis.Secondary))
                }
                MeterTrack(
                    fraction = row.fraction.toFloat(),
                    height = UsageTrackMiniHeight,
                    track = GlassTokens.StrokeStrong,
                    fill = meterColor(row.tone),
                )
            }
        }
    }
}

/** The gear menu's cloud rows (`menuItems`), in order; Reset/Delete ask
 *  first ([onConfirm] gets their key), the others act at once. */
fun cloudMenuItems(view: CloudDevice.View, onAct: (String) -> Unit, onConfirm: (String) -> Unit): List<ChatMenuItem> =
    CloudDevice.menuItems(view.state).map { item ->
        ChatMenuItem(
            label = item.label,
            icon = ExpIcons.byConcept(CLOUD_MENU_ICONS.getValue(item.key)) ?: ExpIcons.uiMore,
            onClick = { if (item.destructive) onConfirm(item.key) else onAct(item.key) },
            destructive = item.destructive,
            enabled = item.enabled,
            testTag = "cloud-menu-${item.key}",
        )
    }

private val CLOUD_MENU_ICONS = mapOf(
    "suspend" to "run-pause",
    "restart" to "ui-refresh",
    "reset" to "ui-undo",
    "delete" to "ui-delete",
)

/** THE destructive confirm of Reset (`copy.reset*`) or Delete (`copy.delete*`). */
@Composable
fun CloudDeviceConfirm(action: String, onConfirm: () -> Unit, onDismiss: () -> Unit) {
    val c = CloudDevice.Copy
    val (title, body, confirm) = if (action == "reset") {
        Triple(c.RESET_TITLE, c.RESET_BODY, c.RESET_CONFIRM)
    } else {
        Triple(c.DELETE_TITLE, c.DELETE_BODY, c.DELETE_CONFIRM)
    }
    GlassAlert(
        title = title,
        body = body,
        onDismiss = onDismiss,
        trailing = listOf(
            GlassAlertAction("Cancel", onClick = onDismiss),
            GlassAlertAction(confirm, destructive = true, onClick = onConfirm, testTag = "cloud-confirm-$action"),
        ),
        defaultAction = 0,
    )
}

/** #EXP-2873: the signed-out notice's way to Reset, behind the same question
 *  as the menu's and disabled where the menu's is. */
@Composable
fun CloudResetButton(view: CloudDevice.View) {
    val act = rememberCloudAction()
    var asking by remember { mutableStateOf(false) }
    GlassPill(
        CloudDevice.Copy.RESET_CONFIRM,
        size = PillSize.Sm,
        enabled = CloudDevice.menuItems(view.state).any { it.key == "reset" && it.enabled },
        onClick = { asking = true },
        modifier = Modifier.testTag("cloud-device-signed-out-reset"),
    )
    if (asking) {
        CloudDeviceConfirm(
            action = "reset",
            onConfirm = {
                asking = false
                act("reset", null)
            },
            onDismiss = { asking = false },
        )
    }
}

/** The header's second line: the cloud glyph, the tier + state badges, the version. */
@Composable
fun CloudDeviceBadgeLine(view: CloudDevice.View, version: String?, modifier: Modifier = Modifier, signedOut: Boolean = false) {
    Row(
        modifier = modifier.testTag("cloud-device-badges"),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        Icon(
            ExpIcons.uiCloud,
            contentDescription = null,
            tint = MaterialTheme.colorScheme.onSurface.copy(alpha = TextEmphasis.Secondary),
            modifier = Modifier.size(16.dp),
        )
        CloudDeviceBadges(view, signedOut)
        version?.takeIf { it.isNotBlank() }?.let {
            Text(
                "v$it",
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurface.copy(alpha = TextEmphasis.Secondary),
                maxLines = 1,
            )
        }
    }
}

/** A cloud device's own sections, above its Accounts/Running: the badge line,
 *  the hours-used-up Alert (when due; [onOwnAccount] = its Use own account), then Usage. */
@Composable
fun CloudDeviceSections(
    view: CloudDevice.View,
    version: String?,
    modifier: Modifier = Modifier,
    signedOut: Boolean = false,
    onOwnAccount: (() -> Unit)? = null,
) {
    Column(modifier = modifier.fillMaxWidth(), verticalArrangement = Arrangement.spacedBy(12.dp)) {
        CloudDeviceBadgeLine(view, version, Modifier.padding(horizontal = 16.dp), signedOut)
        CloudLimitAlert(view, Modifier.padding(horizontal = 16.dp), onOwnAccount)
        CloudUsageSection(view)
    }
}
