package com.exponential.app.ui.components

import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.currentCompositeKeyHash
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.style.LineHeightStyle
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.exponential.app.domain.DeviceSandbox
import com.exponential.app.domain.DevicesList
import com.exponential.app.ui.ci.CiSurface
import com.exponential.app.ui.ci.CiSurfaceHandle
import com.exponential.app.ui.icons.ExpIcons
import com.exponential.app.ui.theme.DesignTokens
import com.exponential.app.ui.theme.ExpSans
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.addJsonObject
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put
import kotlinx.serialization.json.putJsonArray
import kotlinx.serialization.json.putJsonObject

// #EXP-2231 (fixtures/device-sandbox.json, UI ×4; web
// `components/devices/device-sandbox.tsx`): the card's `Shared` tag
// (`DEVICE_TAG_CLASS`: hairline border, small radius, 20 high, 12 text, 6
// horizontal padding, 4 gap) and, #EXP-2426, the sandbox badge and the
// session header's chip = THE catalog outline Badge ([CatalogBadge]).

private val TAG_SHAPE = RoundedCornerShape(4.dp)
private val TAG_MUTED get() = DesignTokens.Palette.MutedForeground
private val TAG_BORDER get() = DesignTokens.Palette.Border.copy(alpha = DesignTokens.Palette.Border.alpha * 0.6f)
private val TAG_WARNING get() = DesignTokens.Semantic.Yellow
private val TAG_HEIGHT = 20.dp
private val TAG_PADDING = 6.dp
private val TAG_GAP = 4.dp
private val TAG_ICON = 12.dp
private const val TAG_TEXT_SP = 12f

/** The web `md` breakpoint: narrower, the session chip is its shield only. */
private const val CHIP_TEXT_MIN_WIDTH_DP = 768

private fun tagStyle(size: Float) = TextStyle(
    fontFamily = ExpSans,
    fontSize = size.sp,
    lineHeight = size.sp,
    letterSpacing = 0.sp,
    lineHeightStyle = LineHeightStyle(LineHeightStyle.Alignment.Center, LineHeightStyle.Trim.Both),
)

/** THE tag of a device card: muted, or the warning tone (yellow text and
 *  border); [shield] leads with the `shield-check` mark. */
@Composable
fun DeviceTag(text: String, modifier: Modifier = Modifier, warning: Boolean = false, shield: Boolean = false) {
    val tint = if (warning) TAG_WARNING else TAG_MUTED
    Row(
        modifier = modifier
            .height(TAG_HEIGHT)
            .border(1.dp, if (warning) TAG_WARNING.copy(alpha = 0.4f) else TAG_BORDER, TAG_SHAPE)
            .padding(horizontal = TAG_PADDING),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(TAG_GAP),
    ) {
        if (shield) Icon(ExpIcons.`shield-check`, contentDescription = null, tint = tint, modifier = Modifier.size(TAG_ICON))
        Text(text, style = tagStyle(TAG_TEXT_SP), color = tint, maxLines = 1, softWrap = false)
    }
}

/** #EXP-2426 (device-sandbox.json THE BADGE, team-setup.json's devices
 *  step, #EXP-2349): THE catalog Badge's tree, `outline`, no colour of its
 *  own, [icon] before the text (`shield-check` / `ui-warning`), one line
 *  that never shrinks (web `sandboxBadgeNode`, desktop `catalog_badge`). The
 *  Badge node's id is `$id-badge`. */
fun catalogBadgeTree(id: String, text: String, icon: String, variant: String = "outline"): JsonObject = buildJsonObject {
    // A horizontal Stack, so the Badge hugs its text.
    put("id", id)
    put("component", "Stack")
    putJsonObject("props") {
        put("direction", "horizontal")
        put("gap", "none")
    }
    putJsonArray("children") {
        addJsonObject {
            put("id", "$id-badge")
            put("component", "Badge")
            putJsonObject("props") {
                put("text", text)
                put("variant", variant)
                put("icon", icon)
            }
            putJsonObject("style") { put("flexShrink", 0) }
        }
    }
}

/** The badge's width before its surface has laid it out (a surface has no
 *  intrinsic width); then the laid-out one, remembered per text. */
private const val BADGE_GUESS_DP = 112f
private val badgeWidths = mutableMapOf<String, Float>()

/** THE catalog Badge (`outline` + [icon]), painted by the core catalog,
 *  sized to its own laid-out width. */
@Composable
fun CatalogBadge(id: String, text: String, icon: String, modifier: Modifier = Modifier, variant: String = "outline") {
    val tree = remember(id, text, icon, variant) { catalogBadgeTree(id, text, icon, variant) }
    val handle = remember(id) { CiSurfaceHandle() }
    // `passCount` first: the node index exists only after a layout pass, and
    // reading it subscribes this composable to the passes.
    val laid = handle.model?.let { m -> m.passCount.let { m.indexOf("$id-badge") }?.let { m.frame(it).width } } ?: 0f
    val key = "$variant|$icon|$text"
    if (laid > 0f) badgeWidths[key] = laid
    val width = if (laid > 0f) laid else badgeWidths[key] ?: BADGE_GUESS_DP
    Box(modifier.width(width.dp)) {
        CiSurface(surfaceId = id, tree = tree, handle = handle, modifier = Modifier.fillMaxWidth())
    }
}

/** The badge's icon: the shield when sandboxed, `ui-warning` else. */
fun sandboxBadgeIcon(warning: Boolean): String = if (warning) "ui-warning" else "shield-check"

/** THE sandbox badge (`badgeCases`): nothing for an unshared device. */
@Composable
fun DeviceSandboxBadge(badge: DeviceSandbox.Badge?, modifier: Modifier = Modifier) {
    if (badge == null) return
    val id = "device-sandbox-badge-${badge.kind}"
    CatalogBadge(id = "$id-${currentCompositeKeyHash.toString(36)}", text = badge.text, icon = sandboxBadgeIcon(badge.warning), modifier = modifier.testTag(id))
}

/** #EXP-2582 THE Saturated badge (devices-list.json `saturated`): the
 *  catalog Badge, `destructive` + `triangle-alert`; nothing when null. */
@Composable
fun DeviceSaturatedBadge(badge: DevicesList.Badge?, modifier: Modifier = Modifier) {
    if (badge == null) return
    val id = "device-saturated-badge"
    CatalogBadge(
        id = "$id-${currentCompositeKeyHash.toString(36)}",
        text = badge.text,
        icon = badge.icon ?: DevicesList.Saturated.ICON,
        variant = badge.variant,
        modifier = modifier.testTag(id),
    )
}

/** THE session's chip: the same outline Badge (the shield, then
 *  `copy.sessionChip` {device}). Where the header is short (phones) only
 *  the shield shows, its text the accessibility label. */
@Composable
fun SandboxSessionChip(device: String?, modifier: Modifier = Modifier) {
    val text = DeviceSandbox.sessionChip(device)
    val wide = LocalConfiguration.current.screenWidthDp >= CHIP_TEXT_MIN_WIDTH_DP
    val chip = modifier.testTag("session-sandbox-chip").clearAndSetSemantics { contentDescription = text }
    if (wide) {
        CatalogBadge(id = "session-sandbox-chip", text = text, icon = "shield-check", modifier = chip)
    } else {
        Icon(ExpIcons.`shield-check`, contentDescription = null, tint = TAG_MUTED, modifier = chip.size(TAG_ICON))
    }
}
