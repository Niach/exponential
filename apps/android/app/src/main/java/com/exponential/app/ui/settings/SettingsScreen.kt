package com.exponential.app.ui.settings

import androidx.compose.foundation.layout.statusBarsPadding
import com.exponential.app.ui.components.PageHeader
import com.exponential.app.ui.components.PinnedScaffold
import com.exponential.app.domain.SettingsDialog
import com.exponential.app.domain.SettingsDialogTables
import com.exponential.app.domain.SettingsNavGroups
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.hilt.navigation.compose.hiltViewModel
import androidx.lifecycle.ViewModel
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.viewModelScope
import at.exponential.ui.primitives.EmptyStateSize
import com.exponential.app.AppConstants
import com.exponential.app.PlayStore
import com.exponential.app.data.auth.AuthRepository
import com.exponential.app.data.auth.ServerAccount
import com.exponential.app.data.api.SteerDevice
import com.exponential.app.data.db.TeamEntity
import com.exponential.app.ui.components.EmptyState
import com.exponential.app.ui.components.GlassPill
import com.exponential.app.ui.components.GlassTextField
import com.exponential.app.ui.components.LocalSettingsFilter
import com.exponential.app.ui.components.LocalToaster
import com.exponential.app.ui.components.PickerValueRow
import com.exponential.app.ui.components.PillSize
import com.exponential.app.ui.components.SettingsFilter
import com.exponential.app.ui.components.SettingsPageLead
import com.exponential.app.ui.components.picker.Picker
import com.exponential.app.ui.components.picker.PickerItem
import com.exponential.app.ui.components.picker.PickerMode
import com.exponential.app.data.chatstore.ChatStoreSettings
import com.exponential.app.data.chatstore.KeepToolSteps
import com.exponential.app.ui.components.SectionHeader
import com.exponential.app.ui.components.pageEnd
import com.exponential.app.ui.components.settingsRowShown
import com.exponential.app.ui.gettingstarted.GettingStartedCopy
import com.exponential.app.ui.gettingstarted.GettingStartedSheet
import com.exponential.app.ui.gettingstarted.GettingStartedViewModel
import com.exponential.app.ui.icons.ExpIcons
import com.exponential.app.ui.theme.TextEmphasis
import com.exponential.app.ui.theme.glassGroup
import dagger.hilt.android.lifecycle.HiltViewModel
import javax.inject.Inject
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.SharingStarted
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.flatMapLatest
import kotlinx.coroutines.flow.flowOf
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.flow.stateIn

/** What the settings list reads about the team in its switcher (#EXP-2109 counts). */
data class SettingsTeamCounts(val members: Int = 0, val boards: Int = 0, val agents: Int = 0)

@OptIn(kotlinx.coroutines.ExperimentalCoroutinesApi::class)
@HiltViewModel
class SettingsViewModel @Inject constructor(
    private val auth: AuthRepository,
    holder: com.exponential.app.data.db.DatabaseHolder,
    private val chatStoreSettings: ChatStoreSettings,
) : ViewModel() {
    private val dbFlow = com.exponential.app.data.db.accountDatabaseFlow(auth, holder)

    val accounts: StateFlow<List<ServerAccount>> = auth.accounts
    val activeAccountId: StateFlow<String?> = auth.activeAccountId

    /** #EDE-114 (chat-store.json THE STORAGE SETTING): this device's `Keep tool steps` (null = Forever). */
    val keepToolStepsDays: StateFlow<Int?> = chatStoreSettings.days

    fun setKeepToolSteps(days: Int?) = chatStoreSettings.setDays(days)

    /** #EXP-2549: the viewer's teams, in THE team order (the switcher's options). */
    val teams: StateFlow<List<TeamEntity>> = dbFlow
        .flatMapLatest { db -> db?.teamDao()?.observeAll()?.map { com.exponential.app.data.crossTeamOrder(it) } ?: flowOf(emptyList()) }
        .stateIn(viewModelScope, SharingStarted.WhileSubscribed(5_000), emptyList())

    /** The teams the viewer owns (`visible: owner` pages). */
    val ownedTeamIds: StateFlow<Set<String>> = com.exponential.app.data.ownedTeamIdsFlow(dbFlow, auth.userId)
        .stateIn(viewModelScope, SharingStarted.WhileSubscribed(5_000), emptySet())

    /** #EXP-2549 `devices`: the viewer's OWN devices (devices-list.json `mine`). */
    val ownDevices: StateFlow<List<SteerDevice>> =
        com.exponential.app.ui.steer.steerDeviceFlow(dbFlow, flowOf(null), auth.userId, allTeams = true)
            .map { rows -> rows.orEmpty().filter { it.isMine } }
            .stateIn(viewModelScope, SharingStarted.WhileSubscribed(5_000), emptyList())

    /** The team in the switcher (null = the first team). */
    val selectedTeamId = MutableStateFlow<String?>(null)

    /** The Team rows' counts for the switcher's team (Members 8 · Boards 3 · Agents 2). */
    val counts: StateFlow<SettingsTeamCounts> = combine(dbFlow, selectedTeamId, teams) { db, picked, all ->
        Triple(db, picked ?: all.firstOrNull()?.id, Unit)
    }.flatMapLatest { (db, teamId, _) ->
        if (db == null || teamId == null) {
            flowOf(SettingsTeamCounts())
        } else {
            combine(
                db.teamMemberDao().observeByTeam(teamId),
                db.boardDao().observeByTeam(teamId),
                db.agentDefinitionDao().observeByTeam(teamId),
            ) { members, boards, agents ->
                // #EXP-1987: the Agents page lists the team's agents only.
                SettingsTeamCounts(members.size, boards.size, agents.count { !it.isAssistant })
            }
        }
    }.stateIn(viewModelScope, SharingStarted.WhileSubscribed(5_000), SettingsTeamCounts())
}

private fun conceptGlyph(name: String): ImageVector =
    ExpIcons.byConcept(name) ?: ExpIcons.byName(name) ?: ExpIcons.uiChevronRight

/**
 * #EXP-2549 (settings-nav.json `dialog`, phones): THE SETTINGS LIST — the
 * search field, then `phone.groups` as Sections of Rows with a right
 * chevron: Personal (no caption), Devices (one row per OWN device → its
 * settings page), Team (the caption's inline team switcher re-scopes the
 * team rows) and About; under them the servers and General. Reached from
 * More › Settings and from a team's `…` › Settings ([initialTeamId] in the
 * switcher, [onBack] the pushed page's back). Typing searches every row:
 * the results replace the list.
 */
@Composable
fun SettingsScreen(
    /** A page of the dialog: a personal / team page id, or `device:<deviceId>`. */
    onOpenPage: (page: String, teamId: String?) -> Unit,
    onOpenAccount: (accountId: String) -> Unit,
    onOpenSyncDiagnostics: () -> Unit,
    onAddServer: () -> Unit,
    /** EXP-1270: Getting started's "Start a run": the composer. */
    onOpenComposer: () -> Unit,
    /** A pushed list (a team's `…` › Settings) wears the back. */
    onBack: (() -> Unit)? = null,
    initialTeamId: String? = null,
    viewModel: SettingsViewModel = hiltViewModel(),
    gettingStartedViewModel: GettingStartedViewModel = hiltViewModel(),
) {
    val accounts by viewModel.accounts.collectAsStateWithLifecycle()
    val activeId by viewModel.activeAccountId.collectAsStateWithLifecycle()
    val teams by viewModel.teams.collectAsStateWithLifecycle()
    val owned by viewModel.ownedTeamIds.collectAsStateWithLifecycle()
    val ownDevices by viewModel.ownDevices.collectAsStateWithLifecycle()
    val counts by viewModel.counts.collectAsStateWithLifecycle()
    val pickedTeam by viewModel.selectedTeamId.collectAsStateWithLifecycle()
    LaunchedEffect(initialTeamId) { if (initialTeamId != null) viewModel.selectedTeamId.value = initialTeamId }
    if (onBack == null) {
        com.exponential.app.navigation.TabProbeMark(com.exponential.app.navigation.MainTabs.SETTINGS, com.exponential.app.navigation.TabSwitchProbe.FRAME)
        com.exponential.app.navigation.TabProbeMark(com.exponential.app.navigation.MainTabs.SETTINGS, com.exponential.app.navigation.TabSwitchProbe.CONTENT, accounts.isNotEmpty())
    }
    // EXP-1270: the phones' Getting started ENTRY (web + IDE: the sidebar
    // entry) — the same block in a bottom sheet, gone once complete.
    val gettingStarted by gettingStartedViewModel.state.collectAsStateWithLifecycle()
    var gettingStartedOpen by remember { mutableStateOf(false) }
    val context = LocalContext.current
    val toaster = LocalToaster.current
    val account = accounts.firstOrNull { it.id == activeId }
    var query by rememberSaveable { mutableStateOf("") }

    val team = teams.firstOrNull { it.id == pickedTeam } ?: teams.firstOrNull()
    val viewer = SettingsDialog.Viewer(
        isOwner = team != null && team.id in owned,
        devices = ownDevices.map { SettingsDialog.Device(it.deviceId, it.deviceLabel.ifBlank { it.deviceId }) },
        teams = teams.map { it.slug },
    )
    val groups = SettingsDialog.groups(viewer)
    val openPage: (String) -> Unit = { page ->
        when {
            page == "account" -> account?.let { onOpenAccount(it.id) }
            else -> onOpenPage(page, team?.id)
        }
    }

    Scaffold(containerColor = Color.Transparent) { padding ->
        com.exponential.app.ui.components.PinnedHeaderColumn(
            modifier = Modifier
                .padding(padding)
                .fillMaxSize()
                .testTag("settings-tab")
                .then(if (initialTeamId != null) Modifier.testTag(com.exponential.app.ui.teams.TeamsTestIds.TEAM_SETTINGS) else Modifier),
            header = {
                if (onBack != null) {
                    PageHeader(title = SettingsDialogTables.PHONE_TITLE, onBack = onBack, modifier = Modifier.statusBarsPadding())
                } else {
                    PageHeader(title = SettingsDialogTables.PHONE_TITLE)
                }
            },
        ) {
            Column(
                modifier = Modifier
                    .fillMaxSize()
                    .verticalScroll(rememberScrollState())
                    .padding(bottom = com.exponential.app.ui.components.BottomBarInset)
                    .padding(horizontal = 16.dp),
                verticalArrangement = Arrangement.spacedBy(20.dp),
            ) {
                val clearSearch: (@Composable () -> Unit)? = if (query.isEmpty()) null else ({
                    Icon(
                        ExpIcons.uiClose,
                        contentDescription = "Clear",
                        tint = MaterialTheme.colorScheme.onSurface.copy(alpha = TextEmphasis.Tertiary),
                        modifier = Modifier.size(18.dp).clickable { query = "" },
                    )
                })
                GlassTextField(
                    value = query,
                    onValueChange = { query = it },
                    placeholder = SettingsDialogTables.Search.PLACEHOLDER,
                    singleLine = true,
                    leadingIcon = {
                        Icon(
                            ExpIcons.navSearch,
                            contentDescription = null,
                            tint = MaterialTheme.colorScheme.onSurface.copy(alpha = TextEmphasis.Tertiary),
                        )
                    },
                    trailingIcon = clearSearch,
                    modifier = Modifier.fillMaxWidth().testTag(SettingsDialogTables.TestIds.SEARCH),
                )
                if (SettingsDialog.searchWords(query).isNotEmpty()) {
                    SettingsSearchResults(
                        query = query,
                        viewer = viewer,
                        onOpen = { page ->
                            query = ""
                            openPage(page)
                        },
                    )
                    return@Column
                }
                groups.forEach { group ->
                    Column(verticalArrangement = Arrangement.spacedBy(8.dp), modifier = Modifier.testTag("settings-group-${group.id}")) {
                        if (group.id == "team" && team != null) {
                            SectionHeader(group.label ?: "") {
                                TeamSwitcher(teams, team) { viewModel.selectedTeamId.value = it }
                            }
                        } else if (group.label != null) {
                            SectionHeader(group.label)
                        }
                        Column(Modifier.fillMaxWidth().glassGroup().padding(vertical = 4.dp)) {
                            group.items.forEach { id ->
                                val deviceId = SettingsDialog.devicePageDevice(id)
                                if (deviceId != null) {
                                    val device = ownDevices.firstOrNull { it.deviceId == deviceId } ?: return@forEach
                                    SettingsRow(
                                        // The device's own icon (contract `deviceIcon`: the owner's pick, else its kind default).
                                        icon = com.exponential.app.ui.components.deviceIcon(device, cloud = device.cloud != null),
                                        title = device.deviceLabel.ifBlank { device.deviceId },
                                        onClick = { onOpenPage(id, team?.id) },
                                        modifier = Modifier.testTag("${SettingsDialogTables.TestIds.NAV_ROW}-device"),
                                    )
                                } else {
                                    DialogPageRow(
                                        id = id,
                                        count = when (id) {
                                            "members" -> counts.members
                                            "boards" -> counts.boards
                                            "agents" -> counts.agents
                                            else -> null
                                        },
                                        team = group.id == "team",
                                        onClick = { openPage(id) },
                                    )
                                }
                            }
                        }
                    }
                }
                Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    SectionHeader("Servers")
                    Column(Modifier.fillMaxWidth().glassGroup().padding(vertical = 4.dp)) {
                        // EXP-1320: an entity list = flat gapless rows, no dividers.
                        accounts.forEach { row -> ServerRow(account = row, onClick = { onOpenAccount(row.id) }) }
                        SettingsRow(icon = ExpIcons.uiAdd, title = "Add server", showChevron = false, onClick = onAddServer)
                    }
                }
                Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    SectionHeader("General")
                    Column(Modifier.fillMaxWidth().glassGroup().padding(vertical = 4.dp)) {
                        if (gettingStarted.visible) {
                            Box(Modifier.testTag(GettingStartedCopy.ENTRY_TEST_ID)) {
                                SettingsRow(
                                    icon = ExpIcons.navGettingStarted,
                                    title = GettingStartedCopy.TITLE,
                                    onClick = { gettingStartedOpen = true },
                                )
                            }
                        }
                        // EXP-232: staging-only — exposes live shape status and
                        // a "Resync now" data-wipe hatch, not for store builds.
                        if (AppConstants.IS_STAGING) {
                            SettingsRow(icon = ExpIcons.settingsSync, title = "Sync diagnostics", onClick = onOpenSyncDiagnostics)
                        }
                        // EXP-260 — Android is the only client with a store
                        // listing so far, so this row is Android-only.
                        SettingsRow(
                            icon = ExpIcons.settingsRate,
                            title = "Rate our app",
                            trailingIcon = ExpIcons.uiExternalLink,
                            onClick = {
                                // Neither Play nor a browser: say so rather
                                // than leave the row looking inert.
                                if (!PlayStore.openListing(context)) toaster.error("Couldn't open Google Play")
                            },
                        )
                        KeepToolStepsRow(viewModel)
                    }
                }
            }
        }
    }
    if (gettingStartedOpen) {
        GettingStartedSheet(onOpenAgent = onOpenComposer, onDismiss = { gettingStartedOpen = false })
    }
}

/** The Team caption's trailing control: the inline Select of the viewer's teams. */
@Composable
private fun TeamSwitcher(teams: List<TeamEntity>, team: TeamEntity, onPick: (String) -> Unit) {
    Picker(
        items = teams.map { PickerItem(value = it.id, label = it.name) },
        mode = PickerMode.Single,
        value = setOf(team.id),
        onChange = { picked -> picked.firstOrNull()?.let(onPick) },
        title = "Team",
    ) { open ->
        GlassPill(
            label = team.name,
            onClick = open,
            size = PillSize.Sm,
            trailing = {
                Icon(
                    ExpIcons.uiChevronDown,
                    contentDescription = null,
                    modifier = Modifier.size(14.dp),
                    tint = MaterialTheme.colorScheme.onSurface.copy(alpha = TextEmphasis.Tertiary),
                )
            },
            modifier = Modifier.testTag(SettingsDialogTables.TestIds.SWITCHER),
        )
    }
}

/** One page's row in the list: its icon + label, a chevron (team rows: their count). */
@Composable
private fun DialogPageRow(id: String, count: Int?, team: Boolean, onClick: () -> Unit) {
    val page = SettingsDialog.page(id) ?: return
    SettingsRow(
        icon = conceptGlyph(page.icon),
        title = page.label,
        trailingCount = count,
        onClick = onClick,
        // The shots walk + tests address personal rows by id, team rows by the nav row id.
        modifier = if (team) Modifier.testTag(com.exponential.app.domain.SettingsNav.ROW_TEST_ID) else Modifier.testTag("settings-$id"),
        // #EXP-1987: the brand mark, never the page's concept glyph.
        leading = if (id == SettingsNavGroups.ASSISTANT) {
            { com.exponential.app.ui.components.ExponentialMark(size = 22.dp, tint = MaterialTheme.colorScheme.onSurface) }
        } else {
            null
        },
    )
}

/**
 * #EXP-2549 `search`: THE results — the head (`Results for “q”` over the
 * muted count), then one Section per page with matches in nav order, caption
 * = the page's label with its `Open` action, holding the matching rows. A
 * page with a filter mode (Notifications) draws its OWN rows, live switches
 * and all; the rest of the index's rows read as rows that open their page.
 * No match = the list EmptyState.
 */
@Composable
private fun SettingsSearchResults(
    query: String,
    viewer: SettingsDialog.Viewer,
    onOpen: (page: String) -> Unit,
) {
    val results = SettingsDialog.search(query, viewer)
    val words = SettingsDialog.searchWords(query)
    if (results.isEmpty()) {
        EmptyState(
            title = SettingsDialog.searchEmpty(query),
            size = EmptyStateSize.List,
            modifier = Modifier.testTag(SettingsDialogTables.TestIds.RESULTS),
        )
        return
    }
    val head = SettingsDialog.searchHead(query, results)
    Column(verticalArrangement = Arrangement.spacedBy(20.dp), modifier = Modifier.testTag(SettingsDialogTables.TestIds.RESULTS)) {
        Column {
            Text(
                head.title,
                style = MaterialTheme.typography.titleMedium.copy(fontSize = 17.sp, fontWeight = FontWeight.SemiBold, letterSpacing = 0.sp),
                color = MaterialTheme.colorScheme.onSurface,
            )
            Text(
                head.description,
                style = MaterialTheme.typography.bodyMedium,
                color = MaterialTheme.colorScheme.onSurface.copy(alpha = TextEmphasis.Tertiary),
            )
        }
        results.forEach { result ->
            val label = SettingsDialog.page(result.page)?.label ?: result.page
            Column(verticalArrangement = Arrangement.spacedBy(8.dp), modifier = Modifier.testTag(SettingsDialogTables.TestIds.RESULT_GROUP)) {
                SectionHeader(label) {
                    GlassPill(label = SettingsDialogTables.Search.OPEN, onClick = { onOpen(result.page) }, size = PillSize.Sm)
                }
                CompositionLocalProvider(LocalSettingsFilter provides SettingsFilter(words, label)) {
                    when (result.page) {
                        "notifications" -> NotificationSettingsSearchBands { drawn ->
                            IndexRows(result.rows.filter { it.label !in drawn }) { onOpen(result.page) }
                        }
                        else -> IndexRows(result.rows) { onOpen(result.page) }
                    }
                }
            }
        }
    }
}

/** The index's matching rows of a page without a filter mode: each opens its page. */
@Composable
private fun IndexRows(rows: List<SettingsDialogTables.IndexRow>, onOpen: () -> Unit) {
    if (rows.isEmpty()) return
    Column(Modifier.fillMaxWidth().glassGroup().padding(vertical = 4.dp)) {
        rows.forEach { row ->
            PickerValueRow(label = row.label, value = "", subtitle = row.description, onClick = onOpen)
        }
    }
}

/**
 * #EDE-114 (chat-store.json THE STORAGE SETTING): `Keep tool steps`, this
 * device's chat store window, THE picker row + `Picker` sheet the settings
 * pages already use (label, value + chevron; no subtitle).
 */
@Composable
private fun KeepToolStepsRow(viewModel: SettingsViewModel) {
    val days by viewModel.keepToolStepsDays.collectAsStateWithLifecycle()
    KeepToolStepsRow(days, viewModel::setKeepToolSteps)
}

@Composable
internal fun KeepToolStepsRow(days: Int?, onPick: (Int?) -> Unit) {
    val selected = KeepToolSteps.option(days)
    Picker(
        items = KeepToolSteps.OPTIONS.map { PickerItem(value = it.id, label = it.label) },
        mode = PickerMode.Single,
        value = setOf(selected.id),
        onChange = { picked -> picked.firstOrNull()?.let(KeepToolSteps::fromId)?.let { onPick(it.days) } },
        title = KeepToolSteps.LABEL,
    ) { open ->
        PickerValueRow(
            label = KeepToolSteps.LABEL,
            value = selected.label,
            onClick = open,
            modifier = Modifier.testTag(KeepToolSteps.TEST_ID),
        )
    }
}

// A navigational glass row: leading icon (22dp, secondary), title (+ optional
// subtitle), then a trailing chevron (quaternary) by default. iOS settingsRow.
@Composable
internal fun SettingsRow(
    icon: ImageVector,
    title: String,
    subtitle: String? = null,
    trailingIcon: ImageVector = ExpIcons.uiChevronRight,
    showChevron: Boolean = true,
    /** A team settings row's count (Members 8 · Boards 3). */
    trailingCount: Int? = null,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    /** S-3: a drawn lead instead of [icon] (the Assistant's brand mark). */
    leading: (@Composable () -> Unit)? = null,
    /** #EXP-2109: a drawn trailing before the chevron (a count badge). */
    trailing: (@Composable () -> Unit)? = null,
) {
    // #EXP-2549: a settings search draws only the matching rows.
    if (!settingsRowShown(title, subtitle)) return
    Row(
        verticalAlignment = Alignment.CenterVertically,
        modifier = modifier
            .fillMaxWidth()
            .clickable(onClick = onClick)
            .padding(horizontal = 16.dp, vertical = 12.dp),
    ) {
        if (leading != null) {
            Box(Modifier.size(22.dp), contentAlignment = Alignment.Center) { leading() }
        } else {
            Icon(
                icon,
                contentDescription = null,
                modifier = Modifier.size(22.dp),
                tint = MaterialTheme.colorScheme.onSurface.copy(alpha = TextEmphasis.Secondary),
            )
        }
        Spacer(Modifier.width(12.dp))
        Column(modifier = Modifier.weight(1f)) {
            Text(
                title,
                style = MaterialTheme.typography.bodyMedium,
                color = MaterialTheme.colorScheme.onSurface,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
            if (subtitle != null) {
                Text(
                    subtitle,
                    style = MaterialTheme.typography.labelSmall,
                    color = MaterialTheme.colorScheme.onSurface.copy(alpha = TextEmphasis.Tertiary),
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
            }
        }
        if (trailingCount != null && trailingCount > 0) {
            Text(
                trailingCount.toString(),
                style = MaterialTheme.typography.bodyMedium,
                color = MaterialTheme.colorScheme.onSurface.copy(alpha = TextEmphasis.Tertiary),
            )
        }
        trailing?.invoke()
        if (showChevron) {
            Spacer(Modifier.width(8.dp))
            Icon(
                trailingIcon,
                contentDescription = null,
                modifier = Modifier.size(18.dp),
                tint = MaterialTheme.colorScheme.onSurface.copy(alpha = TextEmphasis.Quaternary),
            )
        }
    }
}

@Composable
private fun ServerRow(account: ServerAccount, onClick: () -> Unit) {
    // EXP-311: the row is always titled by the server ("Exponential Cloud" /
    // hostname, iOS parity) with the signed-in email below — the account
    // identity (avatar, name, email) lives in the detail screen.
    Row(
        verticalAlignment = Alignment.CenterVertically,
        modifier = Modifier
            .fillMaxWidth()
            .clickable(onClick = onClick)
            .padding(horizontal = 16.dp, vertical = 12.dp),
    ) {
        Icon(
            ExpIcons.settingsServers,
            contentDescription = null,
            modifier = Modifier.size(22.dp),
            tint = MaterialTheme.colorScheme.onSurface.copy(alpha = TextEmphasis.Secondary),
        )
        Spacer(Modifier.width(12.dp))
        Column(modifier = Modifier.weight(1f)) {
            Text(
                account.displayName,
                style = MaterialTheme.typography.bodyMedium,
                color = MaterialTheme.colorScheme.onSurface,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
            when {
                account.token == null -> Text(
                    "Signed out",
                    style = MaterialTheme.typography.labelSmall,
                    color = MaterialTheme.colorScheme.tertiary,
                )
                !account.userEmail.isNullOrBlank() -> Text(
                    account.userEmail!!,
                    style = MaterialTheme.typography.labelSmall,
                    color = MaterialTheme.colorScheme.onSurface.copy(alpha = TextEmphasis.Tertiary),
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
                else -> Text(
                    "Signed in",
                    style = MaterialTheme.typography.labelSmall,
                    color = MaterialTheme.colorScheme.onSurface.copy(alpha = TextEmphasis.Tertiary),
                )
            }
        }
        Spacer(Modifier.width(8.dp))
        Icon(
            ExpIcons.uiChevronRight,
            contentDescription = null,
            modifier = Modifier.size(18.dp),
            tint = MaterialTheme.colorScheme.onSurface.copy(alpha = TextEmphasis.Quaternary),
        )
    }
}

/** #EXP-2109 (settings-nav.json `security`): how the account signs in. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun SecuritySettingsScreen(
    onBack: () -> Unit,
    settings: SettingsViewModel = hiltViewModel(),
    viewModel: ServerDetailViewModel = hiltViewModel(),
) {
    val accounts by settings.accounts.collectAsStateWithLifecycle()
    val activeId by settings.activeAccountId.collectAsStateWithLifecycle()
    val account = accounts.firstOrNull { it.id == activeId }
    PinnedScaffold(
        topBar = {
            PageHeader(
                title = SettingsNavGroups.PAGES.getValue("security").label,
                onBack = onBack,
                modifier = Modifier.statusBarsPadding(),
            )
        },
    ) { padding ->
        Column(
            modifier = Modifier
                .padding(padding)
                .fillMaxSize()
                .verticalScroll(rememberScrollState())
                .padding(horizontal = 16.dp, vertical = 8.dp)
                .pageEnd(),
        ) {
            SettingsPageLead()
            if (account?.token != null) {
                LaunchedEffect(account.id, account.token) { viewModel.loadMethods(account.id) }
                SignInMethodsSection(accountId = account.id, viewModel = viewModel)
            }
        }
    }
}

/**
 * #EXP-2549: hosts a settings dialog page on phones — provides its head
 * (`SettingsDialog.pageHead`, `{team}` = [teamId]'s name) so the page draws
 * the muted description as its first line ([SettingsPageLead]); the title
 * stays the page's top bar's, ONCE.
 */
@Composable
fun SettingsPageHost(
    page: String,
    teamId: String? = null,
    viewModel: SettingsViewModel = hiltViewModel(),
    content: @Composable () -> Unit,
) {
    val teams by viewModel.teams.collectAsStateWithLifecycle()
    val id = if (page == "boards" && SettingsDialog.page("boards") == null) "all-boards" else page
    val head = SettingsDialog.pageHead(id, team = teams.firstOrNull { it.id == teamId }?.name)
    CompositionLocalProvider(com.exponential.app.ui.components.LocalSettingsPageHead provides head) {
        content()
    }
}
