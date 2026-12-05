package com.exponential.app.ui.chat

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.runtime.Composable
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import at.exponential.ui.compose.ExponentialSurface
import at.exponential.ui.model.SurfaceOptions
import at.exponential.ui.model.SurfaceSettings
import at.exponential.ui.theme.Mode
import at.exponential.ui.theme.ThemeHandle
import com.exponential.app.domain.CardSurface
import com.exponential.app.domain.SessionTree
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonElement

/**
 * #EXP-2329 (design-system-pages.json THEMED RENDER): THE themed render, the
 * reusable entry point. Phase 3 (#EXP-2323) renders a plan page's inline
 * surfaces with it; phase 2's specimen page and the design-system editor's
 * preview draw every specimen surface through it.
 *
 * [surface] is a nested genUI surface in the `exponential_show` / plan-card
 * form (`{version, root: {id, component, props, children, slots}, data?}`),
 * painted by THE card renderer ([rememberCardSurfaceModel]: the core
 * catalog, the card host's links and media) with:
 *  - [themeJson]: a STAMPED eUI theme file (`DesignSystemPages.stampTheme`,
 *    or `designSystems.get`'s `theme`) through [ThemeHandle.loadOrDefault]:
 *    an unusable theme paints the default theme and never throws; null =
 *    the default theme;
 *  - [mode]: light or dark;
 *  - [density]: the document's `density` (`compact` | `default` |
 *    `comfortable`);
 *  - READ-ONLY: inputs show their values, presses do nothing (every pointer
 *    event stops before the surface);
 *  - [background]: true = the frame fills with the theme's `background`
 *    colour in [mode] (a specimen's canvas), false = transparent.
 *
 * A theme, mode or density change switches the SAME model in place (the
 * editor's preview follows every token edit without rebuilding it). A
 * surface the core refuses, or one that is not A2UI `1.0`, paints nothing.
 */
@Composable
fun ThemedSurface(
    surface: CardSurface,
    themeJson: String?,
    mode: Mode,
    density: String = "default",
    modifier: Modifier = Modifier,
    background: Boolean = false,
    contentPadding: Dp = 0.dp,
) {
    if (!surface.readable) return
    val theme = remember(themeJson) { themeJson?.let { ThemeHandle.loadOrDefault(it) } }
    val settings = remember(density) { SurfaceSettings(density = density) }
    val model = rememberCardSurfaceModel(
        surface,
        options = theme?.let { SurfaceOptions(theme = it, mode = mode, settings = settings) }
            ?: SurfaceOptions(mode = mode, settings = settings),
    ) ?: return
    SideEffect {
        theme?.let { if (model.theme !== it) model.setTheme(it) }
        if (model.mode != mode) model.setMode(mode)
        model.setSettings(settings)
    }
    val canvas = if (background) (model.theme ?: theme)?.color("background", mode) else null
    Box(
        modifier
            .fillMaxWidth()
            .then(if (canvas != null) Modifier.background(canvas) else Modifier)
            .padding(contentPadding)
            .blockTouches(),
    ) { ExponentialSurface(model) }
}

/** [ThemedSurface] over a raw surface JSON (an object with a `root`); a
 *  malformed one paints nothing. */
@Composable
fun ThemedSurface(
    surfaceJson: String,
    themeJson: String?,
    mode: Mode,
    density: String = "default",
    modifier: Modifier = Modifier,
    background: Boolean = false,
    contentPadding: Dp = 0.dp,
) {
    val surface = remember(surfaceJson) {
        runCatching { SessionTree.cardSurface(Json.parseToJsonElement(surfaceJson)) }.getOrNull()
    } ?: return
    ThemedSurface(surface, themeJson, mode, density, modifier, background, contentPadding)
}

/** [ThemedSurface] over a parsed surface element. */
@Composable
fun ThemedSurface(
    surface: JsonElement,
    themeJson: String?,
    mode: Mode,
    density: String = "default",
    modifier: Modifier = Modifier,
    background: Boolean = false,
    contentPadding: Dp = 0.dp,
) {
    val parsed = remember(surface) { SessionTree.cardSurface(surface) } ?: return
    ThemedSurface(parsed, themeJson, mode, density, modifier, background, contentPadding)
}
