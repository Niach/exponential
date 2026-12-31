package com.exponential.app.ui.theme

import android.app.Activity
import android.content.Context
import android.content.res.Configuration
import android.os.Build
import androidx.activity.ComponentActivity
import androidx.activity.SystemBarStyle
import androidx.activity.enableEdgeToEdge
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.compositeOver
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.window.DialogWindowProvider
import androidx.core.view.WindowCompat
import com.exponential.app.R
import com.exponential.app.domain.Appearance

/**
 * #EXP-2976: the mode this app draws in, from this device's choice
 * (`appearance.json`) and the system's look. Snapshot state: every colour
 * getter ([DesignTokens], [GlassTokens], [Ink]) reads [light], so whatever drew
 * one draws again on a switch. A colour is therefore READ, never kept in a
 * `val` outside a composable.
 */
object AppMode {
    var light: Boolean by mutableStateOf(false)
        private set

    var choice: Appearance by mutableStateOf(Appearance.Dark)
        private set

    private const val PREFS = "appearance"

    /** The stored choice, before the first frame (`ExponentialApp.onCreate`). */
    fun start(context: Context) {
        choice = Appearance.parse(context.getSharedPreferences(PREFS, Context.MODE_PRIVATE).getString(Appearance.STORAGE_KEY, null))
        follow(context.resources.configuration)
    }

    /** Keep [picked] on this device and draw in it at once. */
    fun choose(activity: Activity, picked: Appearance) {
        preset(activity, picked)
        // Android 12+ draws the start screen before the app runs, in the theme named here.
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
            activity.splashScreen.setSplashScreenTheme(
                when (picked) {
                    Appearance.Light -> R.style.Theme_Exponential_Splash_Light
                    Appearance.Dark -> R.style.Theme_Exponential_Splash
                    Appearance.System -> R.style.Theme_Exponential_Splash_System
                },
            )
        }
    }

    /** Keep [picked] and draw in it, with no screen up yet (the captures). */
    fun preset(context: Context, picked: Appearance) {
        context.getSharedPreferences(PREFS, Context.MODE_PRIVATE).edit().putString(Appearance.STORAGE_KEY, picked.value).apply()
        choice = picked
        follow(context.resources.configuration)
    }

    /** `System` follows the system's look ([configuration]). */
    fun follow(configuration: Configuration) {
        val systemDark = configuration.uiMode and Configuration.UI_MODE_NIGHT_MASK != Configuration.UI_MODE_NIGHT_NO
        light = choice.isLight(systemDark)
    }

    /** The clock and the navigation bar in ink that reads on the page. */
    fun applySystemBars(activity: ComponentActivity) {
        val clear = android.graphics.Color.TRANSPARENT
        val style = if (light) SystemBarStyle.light(clear, clear) else SystemBarStyle.dark(clear)
        activity.enableEdgeToEdge(statusBarStyle = style, navigationBarStyle = style)
        activity.window.setBackgroundDrawableResource(if (light) R.color.background_light else R.color.background)
    }
}

/** What the glass look washes and writes with: white on dark, near-black on light. */
val Ink: Color get() = if (AppMode.light) Color(0xFF0A0A0A) else Color.White

/** The ink on a solid [Ink] fill. */
val OnInk: Color get() = if (AppMode.light) Color.White else Color.Black

/**
 * The black stage a picture or a video opens on: black in both modes, so what
 * lies on it wears the dark look's values, not the page's.
 */
object Stage {
    val Ink = Color.White
    val MutedInk = Color(0xFFA1A1A1)
    val Card = Color(0x0FFFFFFF).compositeOver(Color(0xFF171717))
    val Stroke = Color(0x1AFFFFFF)
    val Active = Color(0x1CFFFFFF)

    /** White clock and navigation bar over the stage. */
    @Composable
    fun SystemBars() = com.exponential.app.ui.theme.SystemBars(light = false)
}

/**
 * The clock and the navigation bar of the window this draws in (a full-screen
 * dialog has its own): dark ink on a [light] ground, white on a dark one, and
 * what they were before once it leaves.
 */
@Composable
fun SystemBars(light: Boolean = AppMode.light) {
    val view = LocalView.current
    DisposableEffect(view, light) {
        val window = (view.parent as? DialogWindowProvider)?.window ?: (view.context as? Activity)?.window
        val bars = window?.let { WindowCompat.getInsetsController(it, view) }
        val status = bars?.isAppearanceLightStatusBars
        val navigation = bars?.isAppearanceLightNavigationBars
        bars?.isAppearanceLightStatusBars = light
        bars?.isAppearanceLightNavigationBars = light
        onDispose {
            if (status != null) bars?.isAppearanceLightStatusBars = status
            if (navigation != null) bars?.isAppearanceLightNavigationBars = navigation
        }
    }
}
