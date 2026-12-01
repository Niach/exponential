package com.exponential.app.ui.components

import androidx.compose.foundation.LocalIndication
import androidx.compose.foundation.clickable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.collectIsPressedAsState
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.size
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.lerp
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import at.exponential.ui.primitives.PillStyle
import at.exponential.ui.primitives.PillView
import com.exponential.app.domain.FeedbackStates
import com.exponential.app.ui.theme.DesignTokens
import com.exponential.app.ui.theme.GlassTokens
import com.exponential.app.ui.theme.PrimaryPressedAlpha
import com.exponential.app.ui.theme.TextEmphasis
import com.exponential.app.ui.theme.TintedStrokeAlpha
import com.exponential.app.ui.theme.pressScale

/** A primary pill in flight: web's disabled Button `opacity-50`. */
private const val PendingPrimaryAlpha = 0.5f

/** The two pill rungs — a 32dp control and a 24dp inline badge. */
enum class PillSize { Md, Sm }

/**
 * What a pill IS, which is the only thing that may change its chrome:
 * [Action] taps and does something, [Select] carries a [GlassPill] `selected`
 * state, [Readonly] is a label that happens to be capsule-shaped.
 */
enum class PillMode { Action, Select, Readonly }

/**
 * The ONE capsule on Android (EXP-698).
 *
 * Before this the app drew fourteen of them: `GlassPillButton`, `PropertyChip`,
 * `FilterPill`, `LabelChip`, `OriginChip`, `RepoNameChip`, `SuggestionKindChip`,
 * `NoticeChip`, `AgentTabChip`, the members role badge, the sync chips, plus
 * twenty-five bare `Modifier.glassButton()` rows — each with its own height,
 * padding, glyph size and label alpha, and one with a hand-typed `0.9f`
 * emphasis that exists nowhere else in the design system. They are all this
 * now; [GlassPillDefaults] pins the numbers and `GlassPillDefaultsTest` keeps
 * them from being re-typed at a call site.
 *
 * Chrome is a pure function of ([size], [mode], [selected], [primary]): the
 * capsule is always [GlassTokens.CardFill] behind a [GlassTokens.StrokeCard] hairline
 * with a secondary-emphasis label, and ONLY a selected [PillMode.Select] pill
 * brightens to the shared active fill + stroke and a primary label. A
 * [PillMode.Readonly] pill takes the same rest chrome, is not clickable and
 * shows no ripple. [primary] is the one emphatic paint — a solid capsule for
 * the single call to action on a surface.
 *
 * [leading] is a free slot (a progress ring, a status glyph, an avatar) drawn
 * in the pill's own content color; [icon] is the common case of a plain glyph.
 * [dot] draws the 6dp colour disc a label pill needs (the label palette's
 * colour, the agent's brand tint). [trailing] is the dismiss `×` of a filter
 * pill.
 */
@Composable
fun GlassPill(
    /** Empty renders an icon-only capsule. */
    label: String,
    modifier: Modifier = Modifier,
    onClick: (() -> Unit)? = null,
    size: PillSize = PillSize.Md,
    mode: PillMode = if (onClick == null) PillMode.Readonly else PillMode.Action,
    selected: Boolean = false,
    /**
     * PAINT, orthogonal to [size] and [mode] (EXP-698 r4 — web `primary`,
     * desktop `.primary()`, iOS `primary:`): the solid primary fill with
     * primary-foreground content and no hairline, for the ONE call to action
     * on a surface. EXP-1676: a disabled one keeps the solid paint with the
     * whole capsule at web's `disabled:opacity-50`.
     */
    primary: Boolean = false,
    /**
     * A TONE the capsule takes for its label and its hairline (EXP-698 r5):
     * the text paints in [tint], the stroke at 40% of it. Added for the ONE
     * readonly status badge on the coding-now card, whose colour IS its
     * meaning — web and the IDE draw the same recipe. Ignored by a [primary]
     * or disabled pill, which own their paint outright.
     */
    tint: Color? = null,
    icon: ImageVector? = null,
    leading: (@Composable () -> Unit)? = null,
    dot: Color? = null,
    trailing: (@Composable () -> Unit)? = null,
    opaque: Boolean = false,
    enabled: Boolean = true,
    /** A call in flight: the glyph slot becomes a spinner (a pill that had
     *  an [icon] or [leading] keeps its width; one without grows by the
     *  glyph, as web's does) and the caller only has to dim it via
     *  [enabled]. */
    loading: Boolean = false,
    /** Monospace for an identifier or a `owner/repo` name (web `font-mono`,
     *  iOS `.monospaced()`). Null keeps the rung's own family. */
    fontFamily: FontFamily? = null,
    /**
     * ONE line, ellipsized — the only value a fixed-height capsule can honour,
     * so it is the default and raising it is a caller's explicit choice on a
     * pill it has also given room to grow. Text that can genuinely need two
     * lines is a NOTICE, not a pill (see the sync/steer captions).
     */
    maxLines: Int = 1,
    /** Overrides the emphasis-derived content color — the ONE destructive
     *  pill (Delete team) is red on the same glass. Nothing else may use it. */
    contentColor: Color? = null,
    /** Names the pill for accessibility when the LABEL does not — the
     *  icon-only capsule, whose glyph is its whole meaning. */
    contentDescription: String? = null,
    /** EXP-1551: the label ellipsizes under a width cap and [trailing] keeps
     *  its room (PillView `shrinkLabel`); bounded parents only. */
    shrinkLabel: Boolean = false,
    /** #EXP-2275: 0..1 of the way from the rest paint to [primary]'s (the
     *  scope pill's flash). */
    flash: Float = 0f,
) {
    // A DISABLED select pill is never lit: the active fill plus a quaternary
    // label rendered as a bright capsule with near-invisible text in it.
    val active = enabled && mode == PillMode.Select && selected
    // EXP-1676: one disabled look ×4: a primary keeps its solid fill and the
    // whole capsule draws at web's `disabled:opacity-50`; the same for a
    // primary call IN FLIGHT ([loading], web's pending Button).
    val pendingPrimary = (loading || !enabled) && primary
    val emphatic = primary
    // A tone only paints on a live, non-emphatic capsule: a disabled or
    // primary pill already has one answer for its content colour.
    val toned = tint?.takeIf { enabled && !emphatic }
    val restFg = contentColor ?: when {
        emphatic -> DesignTokens.Palette.PrimaryForeground
        toned != null -> toned
        else -> MaterialTheme.colorScheme.onSurface.copy(
            alpha = when {
                !enabled -> TextEmphasis.Quaternary
                active -> TextEmphasis.Primary
                else -> TextEmphasis.Secondary
            },
        )
    }
    val fg = if (flash > 0f) lerp(restFg, DesignTokens.Palette.PrimaryForeground, flash) else restFg
    val tap = if (enabled && mode != PillMode.Readonly) onClick else null
    // An icon-only capsule insets by whatever centres its glyph, so it comes
    // out a CIRCLE. The label padding would have made it a stubby 28x24 oval.
    val iconOnly = label.isEmpty()
    // Aliased because inside `semantics {}` the bare name resolves to THIS
    // parameter, not to the receiver's property of the same name.
    val describedAs = contentDescription
    // Only a solid fill needs a press state of its own — the glass rungs get
    // theirs from the ripple, and collecting the interaction stream for them
    // would recompose fifty capsules for nothing.
    val interactionSource = remember { MutableInteractionSource() }
    val pressed = if (emphatic) interactionSource.collectIsPressedAsState().value else false
    // SLOP-18 / VAPP-89: the drawing is the SDK's `PillView`; this composable
    // only maps the rung, mode and paint onto a `PillStyle`. Centred content,
    // so a pill told to fillMaxWidth (the one destructive "Delete team"
    // capsule) centres instead of hugging the left edge.
    PillView(
        label = label,
        // EXP-1243 (D17): the primary capsule presses to 0.97.
        modifier = when {
            pendingPrimary -> modifier.alpha(PendingPrimaryAlpha)
            emphatic -> modifier.pressScale(pressed)
            else -> modifier
        },
        style = GlassPillDefaults.pillStyle(
            size = size,
            label = fg,
            active = active,
            opaque = opaque,
            primary = emphatic,
            pressed = pressed,
            tint = toned,
            fontFamily = fontFamily,
        ).let { style ->
            if (flash <= 0f) {
                style
            } else {
                style.copy(
                    fill = lerp(style.fill, DesignTokens.Palette.Primary, flash),
                    stroke = style.stroke?.let { it.copy(alpha = it.alpha * (1f - flash)) },
                )
            }
        },
        dot = dot,
        maxLines = maxLines,
        // An icon-only capsule insets by whatever centres its glyph, so it
        // comes out a CIRCLE, not a stubby 28x24 oval.
        horizontalPadding = if (iconOnly) {
            GlassPillDefaults.iconOnlyHorizontalPadding(size)
        } else {
            GlassPillDefaults.horizontalPadding(size)
        },
        innerModifier = Modifier
            .then(
                if (tap != null) {
                    Modifier.clickable(
                        interactionSource = interactionSource,
                        // The primary capsule's press cue IS the fill dipping;
                        // a ripple over a solid fill only muddies it.
                        indication = if (emphatic) null else LocalIndication.current,
                        onClick = tap,
                    )
                } else {
                    Modifier
                },
            )
            .then(
                if (describedAs != null) {
                    Modifier.semantics { this.contentDescription = describedAs }
                } else {
                    Modifier
                },
            ),
        leading = when {
            loading -> {
                {
                    // D8.2: the pending spinner (`pending.spinner`) centred in
                    // the glyph slot, so the pill keeps its width.
                    Box(Modifier.size(GlassPillDefaults.glyphSize(size)), contentAlignment = Alignment.Center) {
                        InlineSpinner(size = FeedbackStates.PENDING_SPINNER.dp, color = fg)
                    }
                }
            }
            leading != null -> leading
            icon != null -> {
                { Icon(icon, contentDescription = null, modifier = Modifier.size(GlassPillDefaults.glyphSize(size)), tint = fg) }
            }
            else -> null
        },
        trailing = trailing,
        shrinkLabel = shrinkLabel,
    )
}

/**
 * The pill's own numbers (EXP-698), pinned by `GlassPillDefaultsTest` — the
 * capsule is drawn at fifty call sites and none of them may re-type a height,
 * a padding or a glyph size.
 */
object GlassPillDefaults {
    /** [PillSize.Md] — the control rung every other 32dp control sits on. */
    val MdHeight: Dp = GlassTokens.ControlSize
    val MdHorizontalPadding: Dp = DesignTokens.Size.PillPaddingMd
    val MdSpacing: Dp = DesignTokens.Size.PillGapMd
    val MdGlyphSize: Dp = DesignTokens.Size.PillGlyphMd

    /** [PillSize.Sm] — an inline badge inside a list row or a title line. */
    val SmHeight: Dp = DesignTokens.Size.ControlSm
    val SmHorizontalPadding: Dp = DesignTokens.Size.PillPaddingSm
    val SmSpacing: Dp = DesignTokens.Size.PillGapSm
    val SmGlyphSize: Dp = DesignTokens.Size.PillGlyphSm

    /** The colour disc of a label / agent pill. */
    val DotSize: Dp = DesignTokens.Size.PillDot

    /**
     * A person in a pill (the assignee chip). An avatar is a face, not a
     * glyph, so it gets its own rung above the 12dp glyph — the shared
     * `size.pillAvatar` (16, web `UserAvatar size={16}`, iOS, the IDE's
     * XSmall). EXP-1822: it was 18dp here alone, which left the face 3dp
     * off a 24dp capsule's edges where every other client keeps 4.
     */
    val AvatarSize: Dp = DesignTokens.Size.PillAvatar

    /**
     * The labels chip's colour dots (web `h-2 w-2`): the LAYOUT box; the
     * page-coloured ring is drawn outside it, as web's `ring-1` is.
     */
    val LabelDotSize: Dp = DesignTokens.Size.PillLabelDot

    /** The property chip box (issue page, New issue): wrap gap + inner padding. */
    val ChipBoxGap: Dp = DesignTokens.Size.ChipBoxGap
    val ChipBoxPadding: Dp = DesignTokens.Size.ChipBoxPadding

    fun height(size: PillSize): Dp = if (size == PillSize.Md) MdHeight else SmHeight

    fun horizontalPadding(size: PillSize): Dp =
        if (size == PillSize.Md) MdHorizontalPadding else SmHorizontalPadding

    fun spacing(size: PillSize): Dp = if (size == PillSize.Md) MdSpacing else SmSpacing

    fun glyphSize(size: PillSize): Dp = if (size == PillSize.Md) MdGlyphSize else SmGlyphSize

    /** Whatever centres the glyph — an icon-only pill is a circle, not an oval. */
    fun iconOnlyHorizontalPadding(size: PillSize): Dp = (height(size) - glyphSize(size)) / 2

    /**
     * The SDK pill style for a rung in a paint (VAPP-89): the rung's geometry
     * and font, then glass or solid, the ONE branch the old `glassButton`
     * chain drew: [primary] = the solid primary fill (dipped while
     * [pressed]) with no hairline; else the card fill (the active fill when
     * [active]) over the opaque card when [opaque], under the card hairline
     * (active stroke, or [tint] at 40%).
     */
    @Composable
    fun pillStyle(
        size: PillSize,
        label: Color,
        active: Boolean = false,
        opaque: Boolean = false,
        primary: Boolean = false,
        pressed: Boolean = false,
        tint: Color? = null,
        fontFamily: FontFamily? = null,
    ): PillStyle = PillStyle(
        height = height(size),
        horizontalPadding = horizontalPadding(size),
        spacing = spacing(size),
        fill = when {
            primary && pressed -> DesignTokens.Palette.Primary.copy(alpha = PrimaryPressedAlpha)
            primary -> DesignTokens.Palette.Primary
            active -> GlassTokens.RowFillActive
            else -> GlassTokens.CardFill
        },
        stroke = when {
            primary -> null
            tint != null -> tint.copy(alpha = TintedStrokeAlpha)
            active -> GlassTokens.StrokeActive
            else -> GlassTokens.StrokeCard
        },
        strokeWidth = GlassTokens.Hairline,
        label = label,
        dotSize = DotSize,
        glyphSize = glyphSize(size),
        textStyle = textStyle(size).let { if (fontFamily != null) it.copy(fontFamily = fontFamily) else it },
        underlay = if (!primary && opaque) DesignTokens.Palette.Card else null,
    )

    /** Medium weight on both rungs — a pill never announces itself by weight. */
    @Composable
    fun textStyle(size: PillSize): TextStyle = when (size) {
        PillSize.Md -> MaterialTheme.typography.labelLarge
        PillSize.Sm -> MaterialTheme.typography.labelMedium
    }.copy(fontWeight = FontWeight.Medium)
}
