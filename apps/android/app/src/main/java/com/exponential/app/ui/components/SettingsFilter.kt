package com.exponential.app.ui.components

import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.compositionLocalOf
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.unit.dp
import com.exponential.app.domain.SettingsDialog
import com.exponential.app.ui.theme.TextEmphasis

/**
 * #EXP-2549 (settings-nav.json `dialog.search`): a settings page rendered in
 * FILTER MODE — the search results draw each page's own rows, live controls
 * and all, and every settings row primitive ([SwitchRow], [PickerValueRow],
 * [TextFieldRow], the navigational SettingsRow) shows only when it matches:
 * every query word in its label, its description or its page's label
 * ([SettingsDialog.rowMatches]). Null = no search (the page as is).
 */
data class SettingsFilter(val words: List<String>, val pageLabel: String) {
    fun matches(label: String, description: String? = null): Boolean =
        SettingsDialog.rowMatches(words, label, description, pageLabel)
}

val LocalSettingsFilter = staticCompositionLocalOf<SettingsFilter?> { null }

/** Whether a settings row with [label] / [description] shows (always, outside a search). */
@Composable
fun settingsRowShown(label: String, description: String? = null): Boolean =
    LocalSettingsFilter.current?.matches(label, description) ?: true

/**
 * #EXP-2549: the open settings page's head (`SettingsDialog.pageHead`): the
 * title rides the page's top bar ONCE; [SettingsPageLead] draws the muted
 * description as the page's first line. Provided by the nav host around a
 * settings page; null = not opened as a settings page.
 */
val LocalSettingsPageHead = compositionLocalOf<SettingsDialog.Head?> { null }

/** The muted description line under a settings page's top bar. */
@Composable
fun SettingsPageLead(modifier: Modifier = Modifier, head: SettingsDialog.Head? = LocalSettingsPageHead.current) {
    if (head == null || head.description.isEmpty() || LocalSettingsFilter.current != null) return
    Text(
        head.description,
        style = MaterialTheme.typography.bodyMedium,
        color = MaterialTheme.colorScheme.onSurface.copy(alpha = TextEmphasis.Tertiary),
        modifier = modifier.fillMaxWidth().padding(bottom = 4.dp).testTag("settings-page-description"),
    )
}
