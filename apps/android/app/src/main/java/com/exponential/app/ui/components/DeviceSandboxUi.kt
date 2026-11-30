package com.exponential.app.ui.components

import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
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
import com.exponential.app.ui.icons.ExpIcons
import com.exponential.app.ui.theme.DesignTokens
import com.exponential.app.ui.theme.ExpSans

// #EXP-2231 (fixtures/device-sandbox.json, UI ×4; web
// `components/devices/device-sandbox.tsx`, `DEVICE_TAG_CLASS`): THE tag, ONE
// size everywhere (the card's `Shared` tag, the sandbox badge and the session
// header's chip): hairline border, small radius, 20 high, 12 text, 6
// horizontal padding, 4 gap, a 12 shield.

private val TAG_SHAPE = RoundedCornerShape(4.dp)
private val TAG_MUTED = DesignTokens.Palette.MutedForeground
private val TAG_BORDER = DesignTokens.Palette.Border.copy(alpha = DesignTokens.Palette.Border.alpha * 0.6f)
private val TAG_WARNING = DesignTokens.Semantic.Yellow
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

/** THE sandbox badge (`badgeCases`): nothing for an unshared device. */
@Composable
fun DeviceSandboxBadge(badge: DeviceSandbox.Badge?, modifier: Modifier = Modifier) {
    if (badge == null) return
    DeviceTag(
        badge.text,
        modifier = modifier.testTag("device-sandbox-badge-${badge.kind}"),
        warning = badge.warning,
        shield = badge.kind == DeviceSandbox.BADGE_SANDBOXED,
    )
}

/** THE session's chip: the shield, then `copy.sessionChip` ({device}), THE
 *  tag at the same size. Where the header is short (phones) only the
 *  shield shows, its text the accessibility label. */
@Composable
fun SandboxSessionChip(device: String?, modifier: Modifier = Modifier) {
    val text = DeviceSandbox.sessionChip(device)
    val wide = LocalConfiguration.current.screenWidthDp >= CHIP_TEXT_MIN_WIDTH_DP
    Row(
        modifier = modifier
            .testTag("session-sandbox-chip")
            .clearAndSetSemantics { contentDescription = text }
            .height(TAG_HEIGHT)
            .then(if (wide) Modifier.border(1.dp, TAG_BORDER, TAG_SHAPE).padding(horizontal = TAG_PADDING) else Modifier),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(TAG_GAP),
    ) {
        Icon(ExpIcons.`shield-check`, contentDescription = null, tint = TAG_MUTED, modifier = Modifier.size(TAG_ICON))
        if (wide) Text(text, style = tagStyle(TAG_TEXT_SP), color = TAG_MUTED, maxLines = 1, softWrap = false)
    }
}
