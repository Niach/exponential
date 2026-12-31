package com.exponential.app.ui.theme

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.compositeOver
import androidx.compose.ui.layout.layout
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp

/**
 * Glass design tokens — a 1:1 port of the iOS app's GlassTheme.swift so the two
 * clients read as the same product. The look is translucent "glass" surfaces (a
 * faint white fill + hairline white stroke) floating over a zinc gradient
 * [AppBackground]. We approximate iOS's `.ultraThinMaterial` with a low-alpha
 * white fill over the gradient (the chosen alpha-fill approach — no real blur,
 * no extra dependency).
 */
object GlassTokens {
    // EXP-698: every member below is an ALIAS of the generated
    // [DesignTokens] twin — the hand-written literals this object used to
    // carry drifted from the shared design-token source by a percent or two on
    // every rung. Nothing here may be written down again; add a token to
    // packages/design-tokens/tokens.json and alias it.

    // Background gradient — iOS Zinc 950 -> 900 (top -> bottom).
    val BackgroundTop get() = DesignTokens.Glass.BackgroundTop
    val BackgroundBottom get() = DesignTokens.Glass.BackgroundBottom

    // Surface fills (approximating .ultraThinMaterial over dark).
    val RowFill get() = DesignTokens.Glass.FillRow
    val RowFillActive get() = DesignTokens.Glass.FillActive
    /** A card's or a group's fill: the row wash in dark, a white card (with its hairline) in light. */
    val GroupFill: Color get() = if (AppMode.light) CardFill else RowFill
    val SectionFill get() = DesignTokens.Glass.FillSection
    val CardFill get() = DesignTokens.Glass.FillCard
    /** The cutout main panel's wash over the page gradient (EXP-723; web + desktop only). */
    val PanelFill get() = DesignTokens.Glass.FillPanel

    /**
     * [CardFill] composited over the opaque card base (white .06 over #171717 ==
     * #252525) — the ONE opaque glass fill for surfaces that float over
     * arbitrary scrolling content (EXP-165/332/357). Compose has no cheap
     * backdrop blur, so the translucent fills above ghost whatever scrolls
     * behind them; anything that must stay READABLE while content moves under
     * it (menus, floating captions) uses this.
     */
    val OpaqueCardFill: Color get() = CardFill.compositeOver(DesignTokens.Palette.Card)

    /** #EXP-1864: the viewer's OWN message bubble (`glass.fillOwn`, #132034;
     *  everyone else's wears [OpaqueCardFill]). */
    val OwnBubbleFill get() = DesignTokens.Glass.FillOwn

    // Hairline strokes.
    val StrokeRow get() = DesignTokens.Glass.StrokeRow
    val StrokeSection get() = DesignTokens.Glass.StrokeSection
    val StrokeCard get() = DesignTokens.Glass.StrokeCard

    /** The heaviest non-active hairline — bars, composers, segmented capsules. */
    val StrokeStrong get() = DesignTokens.Glass.StrokeStrong
    val StrokeActive get() = DesignTokens.Glass.StrokeActive
    /** #EXP-2428: web's 1px `border`, one dp (was 0.5, half web's line). */
    val Hairline = DesignTokens.Size.Hairline

    /**
     * The filled portion of a progress/usage track (the agent rate-limit bar).
     * It is NOT a glass fill: a track has to read as a solid quantity against
     * the glass row it sits in, so it is opaque white at 30% — the one place
     * in the app that draws one, named here so it stays one number.
     */
    val UsageFill: Color get() = Ink.copy(alpha = 0.30f)

    // Corner radii (iOS GlassRow 10 / GlassGroup 12 / GlassCard 16).
    val RowRadius = DesignTokens.Radius.Md
    val GroupRadius = DesignTokens.Radius.Lg
    val CardRadius = DesignTokens.Radius.Xl

    /**
     * EXP-1176: the ONE text-button shape on every client — the row-radius
     * rectangle (web `Button` rounded-md, desktop `web_md`, iOS
     * `GlassSubmitButton`). `GlassSubmitButton`, `GlassOAuthButton` and every
     * Material `Button`/`OutlinedButton` wear it; Material's own default is a
     * capsule, and the capsule here belongs to `GlassPill` alone.
     */
    val ButtonShape: RoundedCornerShape get() = RoundedCornerShape(RowRadius)

    /** The one circular/segmented control diameter (iOS 32pt). */
    val ControlSize = DesignTokens.Size.ControlMd

    // Standard row padding.
    val RowPaddingH = 12.dp
    val RowPaddingV = 10.dp
}


/** iOS `TextOpacity` tiers — apply as foreground alpha over onSurface / white.
 *  tokens.json `type.emphasis` (SLOP-18). */
object TextEmphasis {
    const val Primary = DesignTokens.Typography.Emphasis.Primary
    const val Secondary = DesignTokens.Typography.Emphasis.Secondary
    /** Light needs more: half-black on white falls under 4.5:1. */
    val Tertiary: Float get() = if (AppMode.light) 0.62f else DesignTokens.Typography.Emphasis.Tertiary
    val Quaternary: Float get() = if (AppMode.light) 0.42f else DesignTokens.Typography.Emphasis.Quaternary
}

/**
 * Full-bleed dark zinc gradient that every screen floats on (iOS `AppBackground`).
 * Place once behind the NavHost; screens then use transparent Scaffolds / top
 * bars so the gradient shows through.
 */
@Composable
fun AppBackground(
    modifier: Modifier = Modifier,
    content: @Composable BoxScope.() -> Unit,
) {
    Box(
        modifier = modifier
            .fillMaxSize()
            .background(
                Brush.verticalGradient(
                    listOf(GlassTokens.BackgroundTop, GlassTokens.BackgroundBottom),
                ),
            ),
        content = content,
    )
}

/**
 * Frosted pill/row surface — iOS `.glassRow()`. [opaque] lays a solid Card
 * fill beneath the glass tint (same shape) for rows floating over scrolling
 * content, where the low-alpha fill alone lets it bleed through (EXP-165 —
 * the steer screen's floating Latest-changes chip).
 */
fun Modifier.glassRow(active: Boolean = false, opaque: Boolean = false): Modifier {
    val shape = RoundedCornerShape(GlassTokens.RowRadius)
    return this
        .clip(shape)
        .then(if (opaque) Modifier.background(DesignTokens.Palette.Card, shape) else Modifier)
        .background(if (active) GlassTokens.RowFillActive else GlassTokens.GroupFill, shape)
        .border(GlassTokens.Hairline, if (active) GlassTokens.StrokeActive else GlassTokens.StrokeRow, shape)
}

/**
 * EXP-818: the FLAT list row — no stroke, no fill of its own. Rows stack under
 * a [glassSectionBand] and read as a TABLE instead of a stack of cards; the
 * only paint a flat row ever takes is the [active] wash of a selected row.
 * This is the row every LIST wears since EXP-818 (machines, actions,
 * triggers, sessions, inbox, support, the settings lists); [glassRow] stays
 * for the few real cards, and a settings SECTION keeps its card chrome.
 * Web `ListRow` / desktop `surface::flat_row` twin — layout (padding, click,
 * test tag) stays the caller's job, exactly like [glassRow].
 */
fun Modifier.flatRow(active: Boolean = false): Modifier {
    val shape = RoundedCornerShape(GlassTokens.RowRadius)
    return this
        .clip(shape)
        .then(if (active) Modifier.background(GlassTokens.RowFillActive, shape) else Modifier)
}

/**
 * EXP-818: the GROUP BAND — the filled strip a list's group header sits in
 * (web `GlassSectionHeader`, desktop `surface::glass_section_band`): full
 * width, [GlassTokens.SectionFill], radius Md, with its rows directly under it.
 * It replaced the plain-text header above gapped card rows on every list
 * surface. The ONE caller is `SectionBand` (components/Scaffolding.kt), the
 * strip `SectionHeader` and every other band draws through; the paint lives
 * here with the other glass rungs, the layout there.
 */
fun Modifier.glassSectionBand(): Modifier {
    val shape = RoundedCornerShape(GlassTokens.RowRadius)
    return this
        .clip(shape)
        .background(GlassTokens.SectionFill, shape)
}

/**
 * Frosted grouped-row container — iOS `.glassGroup()`. BORDERLESS on purpose
 * (EXP-698): a group is a stack of rows separated by hairlines, so an outer
 * stroke around it drew a second, competing edge. A bordered panel around FREE
 * content is [glassCard] instead.
 */
fun Modifier.glassGroup(): Modifier {
    val shape = RoundedCornerShape(GlassTokens.GroupRadius)
    return this
        .clip(shape)
        .background(GlassTokens.GroupFill, shape)
        // A white group on the paper needs its edge; dark has the fill alone.
        .then(if (AppMode.light) Modifier.border(GlassTokens.Hairline, GlassTokens.StrokeRow, shape) else Modifier)
}

/**
 * Frosted elevated card — iOS `.glassCard()`. N-12 (owner 2026-10-22): ONE
 * gray ×4: the fill is always [GlassTokens.OpaqueCardFill] (web
 * `bg-glass-card-opaque`), never the translucent wash, so every card reads the
 * same tone wherever it sits. [opaque] keeps its API; the look is one.
 */
@Suppress("UNUSED_PARAMETER")
fun Modifier.glassCard(
    opaque: Boolean = false,
    /**
     * The ONE caller that overrides the card radius (EXP-698 r5): the floating
     * bulk bar, whose 52dp height wants the XL3 rung so it reads as a bar
     * rather than a slab. Everything else takes the card radius.
     */
    cornerRadius: Dp = GlassTokens.CardRadius,
): Modifier {
    val shape = RoundedCornerShape(cornerRadius)
    return this
        .clip(shape)
        .background(GlassTokens.OpaqueCardFill, shape)
        .border(GlassTokens.Hairline, GlassTokens.StrokeCard, shape)
}

/**
 * Capsule glass button / filter pill — iOS `.glassButton()`. [opaque] lays a
 * solid Card fill beneath the glass tint (same shape) for pills floating over
 * scrolling content, where the low-alpha fill alone lets it bleed through
 * (EXP-165).
 *
 * EXP-698: a BUTTON is the card rung (fill + hairline), a notch above the row
 * rung it used to borrow — a pill has to read as a control against the rows
 * around it, not as another row. This modifier is the chrome UNDER
 * `components/GlassPill.kt` and has no other caller: a capsule with a label in
 * it is a `GlassPill`, never a hand-rolled Row with this on it.
 */
fun Modifier.glassButton(
    active: Boolean = false,
    opaque: Boolean = false,
    /**
     * The ONE emphatic capsule (EXP-698 r4, mirrored on every client — web
     * `primary`, desktop `.primary()`, iOS `primary:`): the solid near-white
     * [DesignTokens.Palette.Primary] with dark content and NO hairline, for
     * the single call to action on a surface (the issue card's "Watch"). It is
     * PAINT only — orthogonal to the pill's size and mode — and never applies
     * to a disabled pill, which keeps the ordinary dimmed glass.
     */
    primary: Boolean = false,
    /** Held down: the primary fill dips, since it has no glass to brighten. */
    pressed: Boolean = false,
    /**
     * A TONE the capsule borrows for its hairline (EXP-698 r5, web/IDE
     * parity): the one readonly status badge — "Coding now" and its parked
     * siblings — draws its stroke at 40% of the state colour so the badge
     * reads as that state without becoming a filled chip. Text tinting is the
     * pill's own business; this modifier only owns the edge.
     */
    tint: Color? = null,
): Modifier {
    val shape = RoundedCornerShape(percent = 50)
    if (primary) {
        return this
            .clip(shape)
            .background(
                if (pressed) {
                    DesignTokens.Palette.Primary.copy(alpha = PrimaryPressedAlpha)
                } else {
                    DesignTokens.Palette.Primary
                },
                shape,
            )
    }
    return this
        .clip(shape)
        .then(if (opaque) Modifier.background(DesignTokens.Palette.Card, shape) else Modifier)
        .background(if (active) GlassTokens.RowFillActive else GlassTokens.CardFill, shape)
        .border(
            GlassTokens.Hairline,
            when {
                tint != null -> tint.copy(alpha = TintedStrokeAlpha)
                active -> GlassTokens.StrokeActive
                else -> GlassTokens.StrokeCard
            },
            shape,
        )
}

/** The tone-tinted hairline of a status badge — the same 40% every other
 *  client draws (web `color-mix(.. 40%)`, IDE `.opacity(0.4)`). */
internal const val TintedStrokeAlpha = 0.4f

/** How far a pressed primary capsule dims — the glass rungs use fill/stroke
 *  swaps for this, which a solid fill has nothing to swap to. */
internal const val PrimaryPressedAlpha = 0.85f

/**
 * Let an element escape its parent's horizontal padding and run edge to edge
 * (EXP-327 — the rule above the activity timeline). Compose has no negative
 * padding, so the layout is re-measured [inset] wider on each side and placed
 * back at `-inset`.
 */
fun Modifier.fullBleed(inset: Dp): Modifier = layout { measurable, constraints ->
    val extra = inset.roundToPx() * 2
    val placeable = measurable.measure(
        constraints.copy(
            minWidth = (constraints.minWidth + extra).coerceAtLeast(0),
            maxWidth = if (constraints.maxWidth == Constraints.Infinity) {
                Constraints.Infinity
            } else {
                constraints.maxWidth + extra
            },
        )
    )
    // Report the ORIGINAL width so siblings keep laying out inside the padding.
    layout(placeable.width - extra, placeable.height) {
        placeable.place(-inset.roundToPx(), 0)
    }
}
