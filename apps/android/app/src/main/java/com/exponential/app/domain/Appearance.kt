package com.exponential.app.domain

/**
 * #EXP-2976 (`appearance.json`, TS reference `appearance.ts`): the appearance
 * setting (Light, Dark, System, kept per device) and how a stored colour is
 * drawn on the light ground. `AppearanceTest` replays the fixture.
 */
enum class Appearance(val value: String, val label: String) {
    Light("light", "Light"),
    Dark("dark", "Dark"),
    System("system", "System"),
    ;

    /** Does the app draw light? */
    fun isLight(systemDark: Boolean): Boolean = when (this) {
        Light -> true
        Dark -> false
        System -> !systemDark
    }

    companion object {
        const val STORAGE_KEY = "exp.appearance"
        const val LABEL = "Appearance"

        /** Is the setting shown on Android yet? */
        const val AVAILABLE = false

        const val ROW_TAG = "appearance"

        /** The stored value; anything unknown (or nothing) is the default. */
        fun parse(stored: String?): Appearance = entries.firstOrNull { it.value == stored } ?: Dark

        const val INK_CONTRAST = 3.0
        const val INK_STEP_PERCENT = 2
        const val NEAR_WHITE_MIN = 240
        const val NEAR_WHITE_SPREAD = 8

        private val HEX = Regex("^#[0-9a-fA-F]{6}$")

        private fun luminance(channels: List<Int>): Double {
            val (r, g, b) = channels.map { value ->
                val c = value / 255.0
                if (c <= 0.04045) c / 12.92 else Math.pow((c + 0.055) / 1.055, 2.4)
            }
            return 0.2126 * r + 0.7152 * g + 0.0722 * b
        }

        /**
         * A stored colour as it is drawn in light: itself when it reads on white,
         * null (= the text colour) for the dark look's near-white, else the same
         * hue scaled down until it reads.
         */
        fun inkOnLight(hex: String): String? {
            if (!HEX.matches(hex)) return hex
            val channels = listOf(1, 3, 5).map { hex.substring(it, it + 2).toInt(16) }
            if (channels.min() >= NEAR_WHITE_MIN && channels.max() - channels.min() <= NEAR_WHITE_SPREAD) return null
            for (percent in 100 downTo 1 step INK_STEP_PERCENT) {
                val scaled = channels.map { (it * percent + 50) / 100 }
                if (1.05 / (luminance(scaled) + 0.05) >= INK_CONTRAST) {
                    return if (percent == 100) hex else "#" + scaled.joinToString("") { it.toString(16).padStart(2, '0') }
                }
            }
            return "#000000"
        }
    }
}
