package com.exponential.app.ui.components

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.compositionLocalOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.layout.layout
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import com.exponential.app.domain.SettingsDialog
import com.exponential.app.ui.icons.ExpIcons
import com.exponential.app.ui.theme.TextEmphasis

/**
 * #EXP-2549 (settings-nav.json `dialog.search`): a settings page rendered in
 * FILTER MODE — the search results draw each page's own rows, live controls
 * and all, and every settings row primitive ([SwitchRow], [PickerValueRow],
 * [TextFieldRow], the navigational SettingsRow, [SettingsFilterRow] around a
 * page's own list rows) shows only when it matches: every query word in its
 * label, its description or its page's label ([SettingsDialog.rowMatches]).
 * A [SettingsBand] without a shown row hides, [SettingsChrome] (empty
 * states, leads, loose buttons) never draws, and every shown row counts
 * into the nearest [SettingsRowCounter] (the band's, the page's) — the
 * results hide a page with none and the head counts what the pages show.
 * Null = no search (the page as is).
 */
data class SettingsFilter(val words: List<String>, val pageLabel: String) {
    fun matches(label: String, description: String? = null): Boolean =
        SettingsDialog.rowMatches(words, label, description, pageLabel)
}

val LocalSettingsFilter = staticCompositionLocalOf<SettingsFilter?> { null }

/**
 * Counts the rows a filtered page (or one of its bands) shows; a band's
 * counter adds into its page's. Rows register while composed and shown.
 */
class SettingsRowCounter(private val parent: SettingsRowCounter? = null) {
    var count by mutableIntStateOf(0)
        private set

    fun add(delta: Int) {
        count += delta
        parent?.add(delta)
    }
}

val LocalSettingsRowCounter = staticCompositionLocalOf<SettingsRowCounter?> { null }

/** Whether a settings row with [label] / [description] shows (always, outside a search). */
@Composable
fun settingsRowShown(label: String, description: String? = null): Boolean {
    val filter = LocalSettingsFilter.current ?: return true
    val shown = filter.matches(label, description)
    if (shown) SettingsRowMark()
    return shown
}

/** One shown row: counts while composed. */
@Composable
private fun SettingsRowMark() {
    val counter = LocalSettingsRowCounter.current ?: return
    DisposableEffect(counter) {
        counter.add(1)
        onDispose { counter.add(-1) }
    }
}

/** Whether the page renders in filter mode (a search result). */
@Composable
fun settingsFiltering(): Boolean = LocalSettingsFilter.current != null

/**
 * A page's own row (a list row, a band's action pill, a loose button the
 * index names): [content] draws only when [label] / [description] match.
 */
@Composable
fun SettingsFilterRow(label: String, description: String? = null, content: @Composable () -> Unit) {
    if (settingsRowShown(label, description)) content()
}

/** Page chrome that is no settings row (an empty state, a lead, a skeleton): never in the results. */
@Composable
fun SettingsChrome(content: @Composable () -> Unit) {
    if (LocalSettingsFilter.current == null) content()
}

/**
 * The gap between a page's bands: [space] as is; in filter mode the bands
 * carry their own (a hidden band takes no gap), so none.
 */
@Composable
fun settingsBodyArrangement(space: Dp): Arrangement.Vertical =
    if (LocalSettingsFilter.current == null) Arrangement.spacedBy(space) else Arrangement.Top

/** The gap after each shown band in filter mode. */
private val FilteredBandGap = 16.dp

/**
 * ONE band of a settings page (its header + group): a [Column] as is; in
 * filter mode it counts its shown rows and hides (no space, no semantics)
 * while it holds none.
 */
@Composable
fun SettingsBand(
    modifier: Modifier = Modifier,
    verticalArrangement: Arrangement.Vertical = Arrangement.Top,
    horizontalAlignment: Alignment.Horizontal = Alignment.Start,
    content: @Composable ColumnScope.() -> Unit,
) {
    if (LocalSettingsFilter.current == null) {
        Column(modifier, verticalArrangement, horizontalAlignment, content)
        return
    }
    val parent = LocalSettingsRowCounter.current
    val counter = remember(parent) { SettingsRowCounter(parent) }
    val hidden = counter.count == 0
    CompositionLocalProvider(LocalSettingsRowCounter provides counter) {
        Column(
            modifier.settingsHidden(hidden).padding(bottom = if (hidden) 0.dp else FilteredBandGap),
            verticalArrangement,
            horizontalAlignment,
            content,
        )
    }
}

/** Takes no space, draws nothing and leaves the semantics while [hidden]; its content stays composed. */
fun Modifier.settingsHidden(hidden: Boolean): Modifier =
    if (!hidden) this else this.clearAndSetSemantics {}.layout { _, _ -> layout(0, 0) {} }

/** Wraps [content] (a sheet, a dialog) out of a page's filter mode. */
@Composable
fun NoSettingsFilter(content: @Composable () -> Unit) {
    if (LocalSettingsFilter.current == null && LocalSettingsRowCounter.current == null) {
        content()
        return
    }
    CompositionLocalProvider(LocalSettingsFilter provides null, LocalSettingsRowCounter provides null, content = content)
}

/**
 * #EXP-2549: the open settings page's head (`SettingsDialog.pageHead`): the
 * page's top bar says it ONCE ([settingsPageTitle], [SettingsPageScopeIcon]:
 * `Acme › General`); [SettingsPageLead] draws a personal page's muted
 * description as its first line. Provided by the nav host around a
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

/**
 * #EXP-2998: a settings page's top bar title: the head's one line (`Acme ›
 * General`) while the page shows [title], its own page's label; a sub-page's
 * title stays its own.
 */
@Composable
fun settingsPageTitle(title: String): String =
    LocalSettingsPageHead.current?.takeIf { it.title == title }?.heading ?: title

/** #EXP-2998: the top bar's glyph before that title: the team or device the page changes. */
@Composable
fun settingsPageScopeIcon(title: String): (@Composable () -> Unit)? {
    val icon = LocalSettingsPageHead.current?.takeIf { it.title == title }?.icon ?: return null
    val glyph = ExpIcons.byConcept(icon) ?: return null
    return { SettingsScopeIcon(glyph) }
}

/** [icon] at the top bar's glyph size. */
@Composable
fun SettingsScopeIcon(icon: ImageVector) {
    Icon(
        icon,
        contentDescription = null,
        tint = MaterialTheme.colorScheme.onSurface,
        modifier = Modifier.size(18.dp),
    )
}
