package com.exponential.app.ui.designsystems

import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.PickVisualMediaRequest
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.hilt.navigation.compose.hiltViewModel
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import at.exponential.ui.primitives.EmptyStateSize
import at.exponential.ui.theme.Mode
import com.exponential.app.domain.DesignSystemPages
import com.exponential.app.domain.FeedbackStates
import com.exponential.app.domain.SidebarTree
import com.exponential.app.ui.chat.ThemedSurface
import com.exponential.app.ui.components.ChatMenuItem
import com.exponential.app.ui.components.ChatMenuSheet
import com.exponential.app.ui.components.EmptyState
import com.exponential.app.ui.components.FailedActionToast
import com.exponential.app.ui.components.GlassAlert
import com.exponential.app.ui.components.GlassAlertAction
import com.exponential.app.ui.components.GlassDropdownMenu
import com.exponential.app.ui.components.GlassMenuItem
import com.exponential.app.ui.components.GlassPill
import com.exponential.app.ui.components.GenUiTabsBar
import com.exponential.app.ui.components.GroupDivider
import com.exponential.app.ui.components.LocalToaster
import com.exponential.app.ui.components.PageHeader
import com.exponential.app.ui.components.PageHeaderCircle
import com.exponential.app.ui.components.PillSize
import com.exponential.app.ui.components.PinnedScaffold
import com.exponential.app.ui.components.SectionHeader
import com.exponential.app.ui.components.SkeletonRows
import com.exponential.app.ui.components.pageEnd
import com.exponential.app.ui.icons.ExpIcons
import com.exponential.app.ui.theme.GlassTokens
import com.exponential.app.ui.theme.TextEmphasis
import com.exponential.app.ui.theme.flatRow
import com.exponential.app.ui.theme.glassGroup
import kotlinx.serialization.json.JsonObject

// #EXP-2329 (design-system-pages.json): the design systems on a phone,
// pages of their own like a repository's (#EXP-3001). THE LIST (view
// `settings-design-systems`) = the header `Design systems` whose `New` pill
// opens THE menu (New design system + the imports) over one flat row per
// system; THE SPECIMEN PAGE (view `settings-design-system`) = the system's
// page: Edit + `…`, the version Select and the mode Segmented, then the
// component and screen specimens drawn by THE themed render
// ([ThemedSurface]), its sources and its extensions.

/** The palette glyph (concept `settings-design-systems`). */
internal val designSystemGlyph: ImageVector
    get() = ExpIcons.byConcept(SidebarTree.DESIGN_SYSTEM_GLYPH) ?: ExpIcons.settingsDesignSystems

private fun concept(name: String?): ImageVector = name?.let(ExpIcons::byConcept) ?: ExpIcons.uiAdd

/** Toasts a view model's one-shot line. */
@Composable
internal fun ToastLine(line: String?, onShown: () -> Unit) {
    val toaster = LocalToaster.current
    LaunchedEffect(line) {
        line?.let {
            toaster.success(it)
            onShown()
        }
    }
}

/** The palette glyph before a pushed page's title. */
@Composable
private fun HeaderGlyph() {
    Icon(
        designSystemGlyph,
        contentDescription = null,
        tint = MaterialTheme.colorScheme.onSurface.copy(alpha = TextEmphasis.Secondary),
        modifier = Modifier.size(18.dp),
    )
}

/** A missing or deleted system, the repository page's not-found state. */
@Composable
internal fun DesignSystemNotFound(modifier: Modifier = Modifier) {
    EmptyState(title = "Design system not found", icon = designSystemGlyph, size = EmptyStateSize.List, modifier = modifier)
}

/** THE LIST (`team/{teamId}/design-systems`). */
@Composable
fun DesignSystemsScreen(
    onBack: () -> Unit,
    onOpen: (designSystemId: String) -> Unit,
    onOpenEditor: (designSystemId: String, tab: String?) -> Unit,
    viewModel: DesignSystemsListViewModel = hiltViewModel(key = "design-systems-list"),
) {
    val rows by viewModel.rows.collectAsStateWithLifecycle()
    val apps by viewModel.apps.collectAsStateWithLifecycle()
    val busy by viewModel.busy.collectAsStateWithLifecycle()
    val failure by viewModel.failure.collectAsStateWithLifecycle()
    val toast by viewModel.toast.collectAsStateWithLifecycle()
    FailedActionToast(failure, onShown = viewModel::clearFailure)
    ToastLine(toast, viewModel::clearToast)
    var menuOpen by remember { mutableStateOf(false) }
    var importKind by rememberSaveable { mutableStateOf<String?>(null) }
    val picker = rememberLauncherForActivityResult(ActivityResultContracts.PickVisualMedia()) { uri ->
        if (uri != null) viewModel.importScreenshot(uri, onOpenEditor)
    }
    PinnedScaffold(
        topBar = {
            PageHeader(
                title = DesignSystemPages.Copy.TITLE,
                onBack = onBack,
                modifier = Modifier.statusBarsPadding(),
                leading = { HeaderGlyph() },
                ownActions = {
                    GlassPill(
                        DesignSystemPages.Copy.NEW,
                        icon = ExpIcons.uiAdd,
                        size = PillSize.Sm,
                        onClick = { menuOpen = true },
                        loading = busy,
                        modifier = Modifier.testTag(DesignSystemPages.TestIds.NEW),
                    )
                },
            )
        },
    ) { padding ->
        Column(
            modifier = Modifier
                .padding(padding)
                .fillMaxSize()
                .verticalScroll(rememberScrollState())
                .padding(16.dp)
                .pageEnd(),
        ) {
            DesignSystemsList(rows = rows, onOpen = onOpen)
        }
    }
    if (menuOpen) {
        ChatMenuSheet(
            title = DesignSystemPages.Copy.TITLE,
            onDismiss = { menuOpen = false },
            testTag = "design-systems-new-menu",
            items = DesignSystemPages.NEW_MENU.mapIndexedNotNull { index, item ->
                if (item == "separator") return@mapIndexedNotNull null
                ChatMenuItem(
                    label = DesignSystemPages.Copy.NEW_MENU.getValue(item),
                    icon = concept(DesignSystemPages.NEW_MENU_ICONS[item]),
                    dividerBefore = DesignSystemPages.NEW_MENU.getOrNull(index - 1) == "separator",
                    testTag = "design-systems-new-$item",
                    onClick = {
                        menuOpen = false
                        when (item) {
                            "new" -> viewModel.create(onOpenEditor)
                            "screenshot" -> picker.launch(PickVisualMediaRequest(ActivityResultContracts.PickVisualMedia.ImageOnly))
                            else -> importKind = item
                        }
                    },
                )
            },
        )
    }
    importKind?.let { kind ->
        DesignSystemImportSheet(
            kind = kind,
            apps = apps.map { it.id to it.name },
            busy = busy,
            onDismiss = { importKind = null },
            onSubmit = { name, content, appId ->
                viewModel.import(kind, name, content, appId) { id, tab ->
                    importKind = null
                    onOpenEditor(id, tab)
                }
            },
        )
    }
}

/** THE LIST's rows: null [rows] = still loading (skeleton rows). */
@Composable
internal fun DesignSystemsList(
    rows: List<DesignSystemPages.ListRow>?,
    onOpen: (String) -> Unit,
) {
    Column(Modifier.testTag(DesignSystemPages.TestIds.LIST)) {
        when {
            rows == null -> SkeletonRows(modifier = Modifier.padding(vertical = 4.dp))
            rows.isEmpty() -> EmptyState(title = DesignSystemPages.Copy.EMPTY, icon = designSystemGlyph, size = EmptyStateSize.List)
            else -> rows.forEachIndexed { index, row ->
                if (index > 0) GroupDivider()
                DesignSystemRow(row, onClick = { onOpen(row.id) })
            }
        }
    }
}

@Composable
private fun DesignSystemRow(row: DesignSystemPages.ListRow, onClick: () -> Unit) {
    val muted = MaterialTheme.colorScheme.onSurface.copy(alpha = TextEmphasis.Secondary)
    Row(
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(12.dp),
        modifier = Modifier
            .fillMaxWidth()
            .testTag(DesignSystemPages.TestIds.ROW)
            .flatRow()
            .clickable(onClick = onClick)
            .padding(horizontal = 12.dp, vertical = 10.dp),
    ) {
        Icon(designSystemGlyph, contentDescription = null, modifier = Modifier.size(16.dp), tint = muted)
        Column(Modifier.weight(1f)) {
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                Text(
                    row.title,
                    style = MaterialTheme.typography.bodyMedium,
                    fontWeight = FontWeight.Medium,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                    modifier = Modifier.weight(1f, fill = false),
                )
                row.pill?.let { GlassPill(it, size = PillSize.Sm) }
            }
            row.caption?.let {
                Text(it, style = MaterialTheme.typography.bodySmall, color = muted, maxLines = 1, overflow = TextOverflow.Ellipsis)
            }
        }
        Text(row.meta, style = MaterialTheme.typography.bodySmall, color = muted, maxLines = 1)
    }
}

// ── THE SPECIMEN PAGE ───────────────────────────────────────────────────

/** ONE system's page (`design-system/{designSystemId}`). */
@Composable
fun DesignSystemPageScreen(
    onBack: () -> Unit,
    onEdit: (designSystemId: String) -> Unit,
    onDeleted: (teamId: String) -> Unit,
    viewModel: DesignSystemViewModel = hiltViewModel(),
) {
    val row by viewModel.row.collectAsStateWithLifecycle()
    val missing by viewModel.missing.collectAsStateWithLifecycle()
    val version by viewModel.version.collectAsStateWithLifecycle()
    val mode by viewModel.mode.collectAsStateWithLifecycle()
    val document by viewModel.document.collectAsStateWithLifecycle()
    val loadFailed by viewModel.loadFailed.collectAsStateWithLifecycle()
    val isDefault by viewModel.isDefault.collectAsStateWithLifecycle()
    val busy by viewModel.busy.collectAsStateWithLifecycle()
    val failure by viewModel.failure.collectAsStateWithLifecycle()
    val toast by viewModel.toast.collectAsStateWithLifecycle()
    FailedActionToast(failure, onShown = viewModel::clearFailure)
    ToastLine(toast, viewModel::clearToast)
    val entry = row
    var deleteOpen by rememberSaveable { mutableStateOf(false) }
    PinnedScaffold(
        topBar = {
            PageHeader(
                title = if (missing) DesignSystemPages.Copy.TITLE else entry?.name.orEmpty(),
                onBack = onBack,
                modifier = Modifier.statusBarsPadding(),
                leading = { HeaderGlyph() },
                ownActions = if (entry != null) {
                    {
                        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                            GlassPill(
                                DesignSystemPages.Copy.EDIT,
                                icon = ExpIcons.uiEdit,
                                primary = true,
                                size = PillSize.Sm,
                                onClick = { onEdit(viewModel.id) },
                                modifier = Modifier.testTag(DesignSystemPages.TestIds.EDIT),
                            )
                            DesignSystemMenu(
                                title = entry.name,
                                items = DesignSystemPages.detailMenu(entry.hasDraft, isDefault, editor = false),
                                onPick = { item ->
                                    when (item) {
                                        "publish" -> viewModel.publish()
                                        "setDefault" -> viewModel.setDefault(true)
                                        "clearDefault" -> viewModel.setDefault(false)
                                        "delete" -> deleteOpen = true
                                    }
                                },
                            )
                        }
                    }
                } else null,
            )
        },
    ) { padding ->
        Column(
            modifier = Modifier
                .padding(padding)
                .fillMaxSize()
                .verticalScroll(rememberScrollState())
                .padding(16.dp)
                .pageEnd()
                .testTag(DesignSystemPages.TestIds.PAGE),
        ) {
            if (entry == null) {
                if (missing) DesignSystemNotFound() else SkeletonRows(modifier = Modifier.padding(vertical = 4.dp))
                return@Column
            }
            Row(
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(8.dp),
                modifier = Modifier.fillMaxWidth().padding(bottom = 12.dp),
            ) {
                VersionSelect(
                    options = DesignSystemPages.versionOptions(entry.publishedVersion ?: 0, entry.hasDraft),
                    value = version,
                    onPick = viewModel::pickVersion,
                )
                Spacer(Modifier.weight(1f))
                // A surface fills its width: compact at the right (#EXP-3001).
                ModeSegmented(mode, viewModel::pickMode, Modifier.width((144 * LocalDensity.current.fontScale).dp))
            }
            val shown = document
            when {
                shown != null -> {
                    DesignSystemSpecimen(
                        document = shown,
                        themeJson = DesignSystemPages.stampTheme(shown, entry.id, entry.name, version).toString(),
                        mode = mode,
                    )
                    DesignSystemSources(shown)
                    DesignSystemExtensions(shown)
                }
                loadFailed -> Column(
                    horizontalAlignment = Alignment.CenterHorizontally,
                    modifier = Modifier.fillMaxWidth().padding(vertical = 16.dp),
                ) {
                    EmptyState(title = DesignSystemPages.Copy.TITLE, icon = designSystemGlyph, size = EmptyStateSize.List)
                    TextButton(onClick = { viewModel.pickVersion(version) }) { Text(FeedbackStates.RETRY) }
                }
                else -> SkeletonRows(modifier = Modifier.padding(vertical = 4.dp))
            }
        }
    }
    if (deleteOpen && entry != null) {
        DeleteDesignSystemAlert(
            name = entry.name,
            busy = busy,
            onDismiss = { deleteOpen = false },
            onConfirm = {
                viewModel.delete { teamId ->
                    deleteOpen = false
                    onDeleted(teamId)
                }
            },
        )
    }
}

/** THE confirm prompt of Delete. */
@Composable
internal fun DeleteDesignSystemAlert(name: String, busy: Boolean, onDismiss: () -> Unit, onConfirm: () -> Unit) {
    GlassAlert(
        title = DesignSystemPages.deleteTitle(name),
        body = DesignSystemPages.Copy.DELETE_BODY,
        onDismiss = { if (!busy) onDismiss() },
        trailing = listOf(
            GlassAlertAction("Cancel", onClick = onDismiss),
            GlassAlertAction(
                DesignSystemPages.Copy.DELETE_CONFIRM,
                destructive = true,
                loading = busy,
                testTag = "design-system-delete-confirm",
                onClick = onConfirm,
            ),
        ),
        defaultAction = 0,
    )
}

/** THE `…`: the `detailMenu` entries as THE menu sheet titled by the name. */
@Composable
internal fun DesignSystemMenu(title: String, items: List<String>, onPick: (String) -> Unit) {
    var open by remember { mutableStateOf(false) }
    PageHeaderCircle(ExpIcons.uiMore, "Design system actions", onClick = { open = true }, modifier = Modifier.testTag("design-system-menu"))
    if (open) {
        var separated = false
        ChatMenuSheet(
            title = title.ifEmpty { DesignSystemPages.Copy.UNTITLED },
            onDismiss = { open = false },
            testTag = "design-system-menu-sheet",
            items = items.mapNotNull { item ->
                if (item == "separator") {
                    separated = true
                    return@mapNotNull null
                }
                val divider = separated
                separated = false
                ChatMenuItem(
                    label = DesignSystemPages.Copy.MENU.getValue(item),
                    icon = concept(DesignSystemPages.MENU_ICONS[item]),
                    destructive = item == "delete",
                    dividerBefore = divider,
                    testTag = "design-system-menu-$item",
                    onClick = {
                        open = false
                        onPick(item)
                    },
                )
            },
        )
    }
}

/** THE version Select: a pill naming the pick over THE menu of options. */
@Composable
internal fun VersionSelect(options: List<DesignSystemPages.VersionOption>, value: Int?, onPick: (Int?) -> Unit) {
    var open by remember { mutableStateOf(false) }
    val label = options.firstOrNull { it.value == value }?.label ?: options.firstOrNull()?.label.orEmpty()
    Box {
        GlassPill(
            label,
            size = PillSize.Sm,
            onClick = { open = true },
            enabled = options.size > 1,
            trailing = { Icon(ExpIcons.uiChevronDown, contentDescription = null, modifier = Modifier.size(12.dp)) },
            modifier = Modifier.testTag(DesignSystemPages.TestIds.VERSION),
        )
        GlassDropdownMenu(expanded = open, onDismissRequest = { open = false }) {
            options.forEach { option ->
                GlassMenuItem(
                    text = { Text(option.label) },
                    onClick = {
                        open = false
                        onPick(option.value)
                    },
                    trailingIcon = if (option.value == value) ({ Icon(ExpIcons.uiCheck, contentDescription = null) }) else null,
                )
            }
        }
    }
}

/** THE mode switch (`modes`, labels `copy.modes`) as THE genUI Tabs (#EXP-2696). */
@Composable
internal fun ModeSegmented(mode: String, onPick: (String) -> Unit, modifier: Modifier = Modifier) {
    GenUiTabsBar(
        options = DesignSystemPages.MODES,
        selected = mode,
        label = { DesignSystemPages.Copy.MODES.getValue(it) },
        onSelect = onPick,
        modifier = modifier.testTag(DesignSystemPages.TestIds.MODE),
        fill = true,
        surfaceId = "design-system-mode",
    )
}

internal fun modeOf(mode: String): Mode = Mode.of(mode) ?: Mode.Dark

/**
 * THE COMPONENT SPECIMEN + each screen in its framed box, drawn by THE
 * themed render with [themeJson] (stamped), [mode] and the document's density.
 */
@Composable
internal fun DesignSystemSpecimen(document: JsonObject, themeJson: String, mode: String) {
    val density = DesignSystemPages.density(document)
    val shape = RoundedCornerShape(GlassTokens.RowRadius)
    Column(Modifier.fillMaxWidth().testTag(DesignSystemPages.TestIds.SPECIMEN)) {
        SectionHeader(DesignSystemPages.Copy.SECTIONS.getValue("components"))
        ThemedSurface(
            surfaceJson = DesignSystemPages.SPECIMEN_COMPONENTS_JSON,
            themeJson = themeJson,
            mode = modeOf(mode),
            density = density,
            background = true,
            // #EXP-2425: inset 16 like iOS and desktop, never flush on the border.
            contentPadding = 16.dp,
            modifier = Modifier
                .clip(shape)
                .border(1.dp, GlassTokens.StrokeCard, shape)
                .padding(1.dp),
        )
        Spacer(Modifier.height(16.dp))
        SectionHeader(DesignSystemPages.Copy.SECTIONS.getValue("screens"))
        DesignSystemPages.SPECIMEN_SCREENS.forEach { screen ->
            Column(
                modifier = Modifier
                    .fillMaxWidth()
                    .padding(bottom = 12.dp)
                    .clip(shape)
                    .background(GlassTokens.RowFill, shape)
                    .border(1.dp, GlassTokens.StrokeCard, shape),
            ) {
                Text(
                    screen.title,
                    style = MaterialTheme.typography.bodyMedium,
                    fontWeight = FontWeight.Medium,
                    modifier = Modifier.padding(horizontal = 12.dp, vertical = 8.dp),
                )
                GroupDivider()
                Box(Modifier.fillMaxWidth().height(DesignSystemPages.SPECIMEN_SCREEN_HEIGHT.dp).clip(RoundedCornerShape(0.dp))) {
                    ThemedSurface(
                        surfaceJson = screen.surfaceJson,
                        themeJson = themeJson,
                        mode = modeOf(mode),
                        density = density,
                        background = true,
                        modifier = Modifier.fillMaxSize(),
                    )
                }
            }
        }
    }
}

/** The Sources section (only while the document has a source). [onUnlink]
 *  (the editor's Details) adds Unlink to a LINKED source's row. */
@Composable
internal fun DesignSystemSources(document: JsonObject, onUnlink: ((String) -> Unit)? = null) {
    val sources = DesignSystemPages.sources(document)
    if (sources.isEmpty()) return
    val muted = MaterialTheme.colorScheme.onSurface.copy(alpha = TextEmphasis.Secondary)
    Spacer(Modifier.height(16.dp))
    SectionHeader(DesignSystemPages.Copy.SECTIONS.getValue("sources"))
    Column(Modifier.fillMaxWidth().glassGroup()) {
        sources.forEachIndexed { i, source ->
            if (i > 0) GroupDivider()
            Row(
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(8.dp),
                modifier = Modifier.fillMaxWidth().padding(horizontal = 12.dp, vertical = 10.dp),
            ) {
                Column(Modifier.weight(1f)) {
                    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                        Text(
                            source.ref,
                            style = MaterialTheme.typography.bodyMedium,
                            fontWeight = FontWeight.Medium,
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis,
                            modifier = Modifier.weight(1f, fill = false),
                        )
                        if (source.linked) GlassPill(DesignSystemPages.Copy.LINKED, size = PillSize.Sm)
                    }
                    Text(
                        DesignSystemPages.Copy.SOURCE_KINDS[source.kind] ?: source.kind,
                        style = MaterialTheme.typography.bodySmall,
                        color = muted,
                    )
                }
                DesignSystemPages.warningCount(source.warnings.size)?.let {
                    Text(it, style = MaterialTheme.typography.bodySmall, color = muted)
                }
                if (onUnlink != null && source.linked) {
                    GlassPill(DesignSystemPages.Copy.UNLINK, size = PillSize.Sm, onClick = { onUnlink(source.ref) })
                }
            }
            source.warnings.forEach { warning ->
                Row(
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                    modifier = Modifier.fillMaxWidth().padding(start = 12.dp, end = 12.dp, bottom = 8.dp),
                ) {
                    Icon(ExpIcons.uiWarning, contentDescription = null, modifier = Modifier.size(14.dp), tint = muted)
                    Column(Modifier.weight(1f)) {
                        Text(warning.message, style = MaterialTheme.typography.bodySmall)
                        if (warning.path.isNotEmpty()) Text(warning.path, style = MaterialTheme.typography.labelSmall, color = muted)
                    }
                }
            }
        }
    }
}

/** The Extensions section (only while the document has extensions). */
@Composable
internal fun DesignSystemExtensions(document: JsonObject) {
    val extensions = DesignSystemPages.extensions(document)
    if (extensions.isEmpty()) return
    val muted = MaterialTheme.colorScheme.onSurface.copy(alpha = TextEmphasis.Secondary)
    Spacer(Modifier.height(16.dp))
    SectionHeader(DesignSystemPages.Copy.SECTIONS.getValue("extensions"))
    Column(Modifier.fillMaxWidth().glassGroup()) {
        extensions.forEachIndexed { i, extension ->
            if (i > 0) GroupDivider()
            Row(
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(8.dp),
                modifier = Modifier.fillMaxWidth().padding(horizontal = 12.dp, vertical = 10.dp),
            ) {
                Column(Modifier.weight(1f)) {
                    Text("${extension.name}@${extension.version}", style = MaterialTheme.typography.bodyMedium, fontWeight = FontWeight.Medium)
                    if (extension.components.isNotEmpty()) {
                        Text(extension.components.joinToString(", "), style = MaterialTheme.typography.bodySmall, color = muted)
                    }
                    DesignSystemPages.extensionWarning(extension.requires, extension.platforms)?.let {
                        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                            Icon(ExpIcons.uiWarning, contentDescription = null, modifier = Modifier.size(12.dp), tint = muted)
                            Text(it, style = MaterialTheme.typography.bodySmall, color = muted)
                        }
                    }
                }
                Text(extension.requires, style = MaterialTheme.typography.bodySmall, color = muted)
            }
        }
    }
}
