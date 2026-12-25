package com.exponential.app.domain

/**
 * #EXP-2919 (`packages/domain-contract/src/desktop-app.ts`): one computer is
 * one device. Where the background service and the desktop app run on one
 * computer the SERVICE is the device (kind `server`) and says with [CAP] that
 * the desktop app is there: wherever a rule asks for a desktop it counts.
 */
object DesktopApp {
    const val CAP = "desktop-app"

    /** The desktop app runs on the device: it can be the voice device. */
    fun isOn(kind: String?, caps: List<String>?): Boolean =
        kind == "desktop" || (kind == "server" && caps?.contains(CAP) == true)

    /** [isOn] over a synced row's `caps` (a JSON array as text). */
    fun isOnRow(kind: String?, capsJson: String?): Boolean =
        isOn(kind, if (capsJson?.contains("\"$CAP\"") == true) listOf(CAP) else null)

    /** The kind the desktop-only pickers read. */
    fun pickerKind(kind: String?, caps: List<String>?): String? = if (isOn(kind, caps)) "desktop" else kind

    fun pickerKindOfRow(kind: String?, capsJson: String?): String? = if (isOnRow(kind, capsJson)) "desktop" else kind
}
