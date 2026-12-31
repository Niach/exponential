package com.exponential.app.ui.theme

import androidx.compose.runtime.Composable
import androidx.compose.runtime.SideEffect
import androidx.compose.ui.Modifier
import at.exponential.ui.compose.ExponentialSurface
import at.exponential.ui.model.SurfaceModel
import at.exponential.ui.theme.Mode

/** The mode a genUI surface of the app starts in ([AppMode]). */
val AppSurfaceMode: Mode get() = if (AppMode.light) Mode.Light else Mode.Dark

/** A genUI surface that is part of the app: it follows a light/dark switch while it shows. */
@Composable
fun AppSurface(model: SurfaceModel, modifier: Modifier = Modifier) {
    val mode = AppSurfaceMode
    SideEffect { if (model.mode != mode) model.setMode(mode) }
    ExponentialSurface(model, modifier)
}
