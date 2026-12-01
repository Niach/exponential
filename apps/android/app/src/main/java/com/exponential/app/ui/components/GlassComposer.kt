package com.exponential.app.ui.components

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import com.exponential.app.ui.components.picker.InlinePickerRow
import com.exponential.app.ui.theme.DesignTokens
import com.exponential.app.ui.theme.GlassTokens
import com.exponential.app.ui.theme.TextEmphasis

/**
 * The ONE composer shell (EXP-698) — the issue detail's docked comment box,
 * the steer screen's "message the agent" box and the support chat's reply
 * box. All three drew the same thing by hand with different corner radii (24
 * / 24 / none), different fills and a different tool row; they are this now.
 *
 * The card is the standard [GlassTokens.CardRadius] glass card, NOT a 24dp
 * capsule-ish blob: a composer is a card with a field in it, the same rung as
 * every other card on the screen. [opaque] is for a composer that FLOATS over
 * scrolling content (the docked comment bar; the steer bar sits UNDER its
 * transcript since #EXP-1782) — the translucent fill lets the feed ghost
 * through otherwise. No elevation, no shadow: the hairline is the edge.
 *
 * Slots, top to bottom: [leading] (a row above the field — the support
 * chat's Reply / Internal-note pills), [strip] (queued attachments),
 * [field], and a bottom row of [tools] (ghost glyph buttons) with [submit]
 * pushed to the end. EXP-893: [footer] REPLACES that bottom row's layout when
 * given — the steer composer's `Plan mode · + · … · model · ring` strip owns
 * the whole row, so the submit glyph sits inside it wherever it wants.
 *
 * #EXP-1762: [flat] = the FLAT one-line card (the session screen's reply
 * box, web's `<Composer flat>`): [tools] sit LEFT of the field, [submit]
 * RIGHT, all bottom-aligned on the field's row, so the card starts as one
 * line and grows upward with the input. [footer] is ignored when flat.
 *
 * #EXP-2253: [onDrop] makes the card a drop target ([rememberComposerDrop]):
 * files dragged from another app paint the drop look (the `ring` hairline
 * over the `accent` fill) and a drop hands their URIs to the host, which
 * stages them like a pick. No [onDrop] = no target.
 */
@Composable
fun GlassComposer(
    modifier: Modifier = Modifier,
    opaque: Boolean = false,
    leading: (@Composable ColumnScope.() -> Unit)? = null,
    strip: (@Composable ColumnScope.() -> Unit)? = null,
    tools: (@Composable RowScope.() -> Unit)? = null,
    submit: (@Composable () -> Unit)? = null,
    footer: (@Composable RowScope.() -> Unit)? = null,
    flat: Boolean = false,
    onDrop: ((List<android.net.Uri>) -> Unit)? = null,
    field: @Composable ColumnScope.() -> Unit,
) {
    val shape = RoundedCornerShape(GlassTokens.CardRadius)
    val drop = rememberComposerDrop(onDrop)
    val over = drop?.over == true
    Column(
        modifier = modifier
            .fillMaxWidth()
            .composerDropTarget(drop)
            .clip(shape)
            // N-12: ONE gray ×4: the card composite under the card hairline,
            // floating or not ([opaque] keeps its API; the look is one).
            // #EXP-2253: a hovering file drag = the drop look (ring over accent).
            .background(if (over) GlassComposerDefaults.DropFill else GlassTokens.OpaqueCardFill, shape)
            .border(GlassTokens.Hairline, if (over) GlassComposerDefaults.DropStroke else GlassTokens.StrokeCard, shape)
            .padding(
                horizontal = if (flat) GlassComposerDefaults.FlatHorizontalPadding else GlassComposerDefaults.HorizontalPadding,
                vertical = if (flat) GlassComposerDefaults.FlatVerticalPadding else GlassComposerDefaults.VerticalPadding,
            ),
    ) {
        leading?.invoke(this)
        strip?.invoke(this)
        if (flat) {
            Row(
                modifier = Modifier.fillMaxWidth(),
                verticalAlignment = Alignment.Bottom,
            ) {
                // The 48dp glyph buttons centre on the field's FIRST line
                // (56dp tall) and stay there while the field grows upward.
                Row(
                    modifier = Modifier.padding(bottom = GlassComposerDefaults.FlatButtonInset),
                    verticalAlignment = Alignment.CenterVertically,
                ) { tools?.invoke(this) }
                Column(modifier = Modifier.weight(1f)) { field() }
                Box(modifier = Modifier.padding(bottom = GlassComposerDefaults.FlatButtonInset)) {
                    submit?.invoke()
                }
            }
            return@Column
        }
        field()
        if (footer != null) {
            // N-14: the footer is a ROW host: a pin opened inline (the
            // composer inside a sheet) discloses its rows under the WHOLE
            // row, as wide as it; collapsed the row is exactly as before.
            InlinePickerRow(
                verticalAlignment = Alignment.CenterVertically,
                scroll = false,
                content = footer,
            )
        } else if (tools != null || submit != null) {
            Row(
                modifier = Modifier.fillMaxWidth(),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                tools?.invoke(this)
                Spacer(Modifier.weight(1f))
                submit?.invoke()
            }
        }
    }
}

/**
 * One ghost glyph in a composer's tool row — attach, mention, issue-ref,
 * emoji. No chrome of its own (the composer card is the surface); a secondary
 * glyph that dims to quaternary when it cannot act.
 */
@Composable
fun ComposerToolButton(
    icon: ImageVector,
    contentDescription: String,
    onClick: () -> Unit,
    enabled: Boolean = true,
    // EXP-825: the Agent page composer tags its three tools for the capture
    // suites (byte-identical with the iOS identifiers).
    modifier: Modifier = Modifier,
) {
    IconButton(onClick = onClick, enabled = enabled, modifier = modifier) {
        Icon(
            icon,
            contentDescription = contentDescription,
            modifier = Modifier.size(GlassComposerDefaults.ToolGlyphSize),
            tint = Color.White.copy(
                alpha = if (enabled) TextEmphasis.Secondary else TextEmphasis.Quaternary,
            ),
        )
    }
}

/**
 * The composer's submit — a ghost round button whose GLYPH carries the state:
 * full white when there is something to send, quaternary when there is not,
 * a spinner while it is in flight. No filled capsule: the send arrow is the
 * only bright thing in the composer, so it needs no second signal.
 */
@Composable
fun ComposerSubmitButton(
    icon: ImageVector,
    contentDescription: String,
    onClick: () -> Unit,
    enabled: Boolean,
    sending: Boolean = false,
    // EXP-827: the Agent page composer tags its submit for the capture suites
    // (byte-identical with the iOS identifier).
    modifier: Modifier = Modifier,
) {
    // EXP-1275 PENDING: disabled at once, but the icon slot turns into the
    // spinner only after the pending delay, so a fast send never flashes.
    val pendingShown = rememberDelayedFlag(sending)
    IconButton(
        onClick = onClick,
        enabled = enabled && !sending,
        modifier = modifier,
    ) {
        if (pendingShown) {
            CircularProgressIndicator(
                modifier = Modifier.size(GlassComposerDefaults.SpinnerSize),
                strokeWidth = 2.dp,
                color = Color.White,
            )
        } else {
            Icon(
                icon,
                contentDescription = contentDescription,
                modifier = Modifier.size(GlassComposerDefaults.SubmitGlyphSize),
                tint = if (enabled) Color.White else Color.White.copy(alpha = TextEmphasis.Quaternary),
            )
        }
    }
}

/** The composer's own numbers, so no call site re-types an inset (EXP-698). */
object GlassComposerDefaults {
    val HorizontalPadding: Dp = 12.dp
    val VerticalPadding: Dp = 8.dp
    /** #EXP-1762: the flat card's insets: the 48dp touch targets already
     *  carry their own air. */
    val FlatHorizontalPadding: Dp = 2.dp
    val FlatVerticalPadding: Dp = 0.dp
    val FlatButtonInset: Dp = 4.dp
    val ToolGlyphSize: Dp = DesignTokens.Size.ControlSm
    val SubmitGlyphSize: Dp = 24.dp
    val SpinnerSize: Dp = 18.dp
    /** #EXP-2253: the drop look (genUI Composer/FileUpload `dragover`). */
    val DropStroke: Color = DesignTokens.Palette.Ring
    val DropFill: Color = DesignTokens.Palette.Accent
}
