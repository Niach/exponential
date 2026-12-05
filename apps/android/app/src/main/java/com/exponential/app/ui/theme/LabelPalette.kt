package com.exponential.app.ui.theme

/**
 * The two label palettes, both generated from design-tokens' `swatch` group
 * (#EXP-2426). [picker] is what every colour picker offers (board, label,
 * agent, app): `swatch.label`, the list web, iOS and desktop pickers read,
 * same 20 swatches in the same order (#EXP-2485). [colors] is ONLY the
 * quick-create auto palette behind [autoColor] (`swatch.labelAuto`, iOS's
 * `autoLabelPalette` too), so a quick-created label gets the same colour on
 * every client.
 */
object LabelPalette {
    val picker: List<String> = DesignTokens.Swatch.Label

    val colors: List<String> = DesignTokens.Swatch.LabelAuto

    /**
     * Deterministic quick-create color (EXP-240) — the shared cross-platform
     * rule `palette[abs(hash(lowercased name)) % palette.count]`, with hash =
     * the Java-style 31-based 32-bit wrapping string hash (spelled out so the
     * iOS twin can mirror it byte-for-byte; Swift's Hashable is seeded per
     * launch and unusable here). abs via Long so Int.MIN_VALUE can't overflow.
     */
    fun autoColor(name: String): String {
        val hash = name.lowercase().fold(0) { acc, c -> acc * 31 + c.code }
        val index = (kotlin.math.abs(hash.toLong()) % colors.size).toInt()
        return colors[index]
    }
}
