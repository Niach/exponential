package com.exponential.app.ui.settings

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.layout.layout
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import at.exponential.ui.primitives.EmptyStateSize
import com.exponential.app.data.ARG_TEAM
import com.exponential.app.domain.SettingsDialog
import com.exponential.app.domain.SettingsDialogTables
import com.exponential.app.domain.SettingsNav
import com.exponential.app.navigation.Routes
import com.exponential.app.ui.apps.ArgsStore
import com.exponential.app.ui.components.EmptyState
import com.exponential.app.ui.components.GlassPill
import com.exponential.app.ui.components.LocalSettingsFilter
import com.exponential.app.ui.components.LocalSettingsPageHead
import com.exponential.app.ui.components.LocalSettingsRowCounter
import com.exponential.app.ui.components.PillSize
import com.exponential.app.ui.components.SectionHeader
import com.exponential.app.ui.components.SettingsFilter
import com.exponential.app.ui.components.SettingsRowCounter
import com.exponential.app.ui.components.settingsHidden
import com.exponential.app.ui.icons.ExpIcons
import com.exponential.app.ui.theme.TextEmphasis

/**
 * #EXP-2549 `search` (settings-nav.json `dialog`, `searchCases[].view`):
 * THE results — the head (`Results for “q”` over the muted count of what
 * the pages really show), then one band per page with matches in nav order
 * ([SettingsDialog.searchView]): caption = the page's label with its `Open`
 * action (opens the page, clears the search), node id = the section's id,
 * and INSIDE it the PAGE ITSELF in filter mode ([SettingsPageBody] under
 * [LocalSettingsFilter]), live controls and all. A band whose page shows no
 * matching row hides (it stays composed, so data arriving can bring it
 * back); none left = the list EmptyState.
 */
@Composable
internal fun SettingsSearchResults(
    query: String,
    viewer: SettingsDialog.Viewer,
    /** The switcher's team (team pages are its). */
    teamId: String?,
    /** The active account (the Account page's). */
    accountId: String?,
    onOpen: (page: String) -> Unit,
    onNavigate: (route: String) -> Unit,
) {
    val view = SettingsDialog.searchView(query, viewer) ?: return
    if (view.sections.isEmpty()) {
        EmptyState(
            title = view.empty ?: SettingsDialog.searchEmpty(query),
            icon = ExpIcons.navSearch,
            size = EmptyStateSize.List,
            modifier = Modifier.testTag(SettingsDialogTables.TestIds.RESULTS),
        )
        return
    }
    val words = SettingsDialog.searchWords(query)
    val indexed = remember(query, viewer) { SettingsDialog.search(query, viewer).associate { it.page to it.rows.size } }
    // One counter per page band; `measured` once its page composed (until
    // then the index's count stands in, like web's first guess).
    val counters = remember { HashMap<String, SettingsRowCounter>() }
    val measured = remember { mutableStateMapOf<String, Boolean>() }
    val shown = view.sections.map { section ->
        val counter = counters.getOrPut(section.page) { SettingsRowCounter() }
        val rows = if (measured[section.page] == true) counter.count else indexed[section.page] ?: 0
        section to rows
    }
    val pages = shown.count { (_, rows) -> rows > 0 }
    val noMatch = pages == 0
    val head = SettingsDialog.searchHead(query, rows = shown.sumOf { it.second }, pages = pages)

    Column(Modifier.fillMaxWidth().testTag(SettingsDialogTables.TestIds.RESULTS)) {
        Column(Modifier.testTag("settings-results-head")) {
            Text(
                view.title,
                style = MaterialTheme.typography.titleMedium.copy(fontSize = 17.sp, fontWeight = FontWeight.SemiBold, letterSpacing = 0.sp),
                color = MaterialTheme.colorScheme.onSurface,
            )
            if (!noMatch) {
                Text(
                    head.description,
                    style = MaterialTheme.typography.bodyMedium,
                    color = MaterialTheme.colorScheme.onSurface.copy(alpha = TextEmphasis.Tertiary),
                    modifier = Modifier.testTag("settings-results-caption"),
                )
            }
        }
        if (noMatch) {
            EmptyState(
                title = SettingsDialog.searchEmpty(query),
                icon = ExpIcons.navSearch,
                size = EmptyStateSize.List,
                modifier = Modifier.padding(top = 20.dp).testTag("settings-search-empty"),
            )
        }
        shown.forEach { (section, rows) ->
            val counter = counters.getValue(section.page)
            val hidden = measured[section.page] == true && rows == 0
            Column(
                verticalArrangement = Arrangement.spacedBy(8.dp),
                modifier = Modifier
                    .settingsHidden(hidden)
                    .padding(top = if (hidden) 0.dp else 20.dp)
                    .testTag(section.id),
            ) {
                SectionHeader(section.title) {
                    GlassPill(label = section.action, onClick = { onOpen(section.page) }, size = PillSize.Sm)
                }
                CompositionLocalProvider(
                    LocalSettingsFilter provides SettingsFilter(words, section.title),
                    LocalSettingsRowCounter provides counter,
                    // A band never draws its page's lead.
                    LocalSettingsPageHead provides null,
                ) {
                    SettingsPageBody(section.page, teamId = teamId, accountId = accountId, onOpen = onOpen, onNavigate = onNavigate)
                }
                LaunchedEffect(section.page) { measured[section.page] = true }
            }
        }
    }
}

/**
 * #EXP-2549: ONE settings page's content, embeddable (no top bar, no scroll
 * of its own): the page as its route shows it, here in a search result's
 * band. Its view models live in a store of their own with the route's
 * arguments (the team, the section, the account), gone with the band.
 */
@Composable
internal fun SettingsPageBody(
    page: String,
    teamId: String?,
    accountId: String?,
    onOpen: (page: String) -> Unit,
    onNavigate: (route: String) -> Unit,
) {
    val section = if (page == "all-boards") SettingsNav.BOARDS else page
    val team = teamId
    ArgsStore(mapOf(ARG_TEAM to teamId, "section" to section, "accountId" to accountId)) {
        when (page) {
            "account" -> if (accountId != null) ServerDetailBody(accountId = accountId, onLeave = {})
            "assistant" -> Bleed(16.dp) { AssistantSettingsBody() }
            "notifications" -> NotificationSettingsBody()
            "security" -> SecuritySettingsBody()
            SettingsNav.AGENTS -> if (team != null) {
                AgentsSettingsList(
                    onOpenAgent = { id -> onNavigate(Routes.agentSettings(id)) },
                    onNewAgent = { onNavigate(Routes.agentNew(team)) },
                )
            }
            SettingsNav.PROMPTS -> if (team != null) {
                PromptsSettingsList(
                    onOpenPrompt = { id -> onNavigate(Routes.promptSettings(id)) },
                    onNewPrompt = { onNavigate(Routes.promptNew(team)) },
                )
            }
            SettingsNav.MCP -> if (team != null) McpSettingsBody(onOpenActivity = { onNavigate(Routes.mcpActivity(team)) })
            SettingsNav.DESIGN_SYSTEMS -> com.exponential.app.ui.designsystems.DesignSystemsSettingsBody(
                onOpen = { id -> onNavigate(Routes.designSystem(id)) },
                onOpenEditor = { id, tab -> onNavigate(Routes.designSystemEditor(id, tab)) },
            )
            SettingsNav.SKILLS -> SkillsSettingsBody(onOpenSkill = { id -> onNavigate(Routes.skillSettings(id)) })
            SettingsNav.GENERAL, SettingsNav.MEMBERS, SettingsNav.LABELS, SettingsNav.REPOSITORIES, SettingsNav.BOARDS, "all-boards" ->
                if (team != null) {
                    TeamSettingsBody(
                        onDeleted = {},
                        onOpenRepo = { id -> onNavigate(Routes.repo(team, id)) },
                        onLeftTeam = { onOpen(page) },
                    )
                }
            else -> Unit
        }
    }
}

/** Widens [content] by [inset] on both sides: a page whose groups inset themselves (the agent page's). */
@Composable
private fun Bleed(inset: Dp, content: @Composable () -> Unit) {
    Column(
        Modifier.layout { measurable, constraints ->
            val extra = (inset * 2).roundToPx()
            val placeable = measurable.measure(
                constraints.copy(
                    minWidth = (constraints.minWidth + extra).coerceAtLeast(0),
                    maxWidth = if (constraints.hasBoundedWidth) constraints.maxWidth + extra else constraints.maxWidth,
                ),
            )
            val width = (placeable.width - extra).coerceAtLeast(0)
            layout(width, placeable.height) { placeable.place(-extra / 2, 0) }
        },
    ) { content() }
}
