package com.exponential.app.ui.theme

/**
 * The 20-swatch label color palette: design-tokens `swatch.labelAuto`
 * (#EXP-2426), the same generated list iOS's `autoLabelPalette` reads, so a
 * label created or recolored on either client offers the same choices.
 */
object LabelPalette {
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
