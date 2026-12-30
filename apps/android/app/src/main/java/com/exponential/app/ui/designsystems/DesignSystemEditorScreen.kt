package com.exponential.app.ui.designsystems

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.consumeWindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import androidx.hilt.navigation.compose.hiltViewModel
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import at.exponential.ui.json.JsonValue
import at.exponential.ui.primitives.EmptyStateSize
import at.exponential.ui.theme.ThemeHandle
import com.exponential.app.domain.DesignSystemPages
import com.exponential.app.ui.chat.ChatHeader
import com.exponential.app.ui.chat.ChatUiCopy
import com.exponential.app.ui.components.ComposerSubmitButton
import com.exponential.app.ui.components.EmptyState
import com.exponential.app.ui.components.FailedActionToast
import com.exponential.app.ui.components.GlassComposer
import com.exponential.app.ui.components.GlassDropdownMenu
import com.exponential.app.ui.components.GlassMenuItem
import com.exponential.app.ui.components.GlassPill
import com.exponential.app.ui.components.GenUiTabsBar
import com.exponential.app.ui.components.GlassSheet
import com.exponential.app.ui.components.GlassSheetRow
import com.exponential.app.ui.components.GlassTextField
import com.exponential.app.ui.components.GroupDivider
import com.exponential.app.ui.components.PillSize
import com.exponential.app.ui.components.SectionHeader
import com.exponential.app.ui.components.SheetPrimaryAction
import com.exponential.app.ui.components.SkeletonRows
import com.exponential.app.ui.icons.ExpIcons
import com.exponential.app.ui.theme.ExpMono
import com.exponential.app.ui.theme.TextEmphasis
import com.exponential.app.ui.theme.glassGroup
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.doubleOrNull

// #EXP-2329 (design-system-pages.json THE EDITOR, view
// `design-system-editor`): the app editor's layout on a phone. The header =
// Back + the name + `Draft` while the saved row has a draft + Save draft
// (only while DIRTY) or Publish (only while clean with a draft) + the `…`
// (`detailMenu` without publish); ONE Segmented of `tabs.phone` under it
// (Chat · Preview · Tokens · Details, opening on `editorTab`). Chat = the
// viewer's EDITOR CHAT in place (THE session page) or, none yet, the
// chat-size empty state over THE composer whose first send opens it
// (`sessions.send {designSystemId}`); Preview = the mode Segmented + the
// specimens of the EDITED document; Tokens = THE TOKEN EDITOR (data-driven
// from `tokenGroups`); Details = name, description, guidance, then the
// extensions and the sources (a linked source's Unlink).

/** THE EDITOR (`design-system-editor/{designSystemId}?tab=`). */
@Composable
fun DesignSystemEditorScreen(
    onBack: () -> Unit,
    onOpenSession: (sessionId: String) -> Unit,
    onDeleted: (teamId: String) -> Unit,
    viewModel: DesignSystemViewModel = hiltViewModel(),
) {
    val row by viewModel.row.collectAsStateWithLifecycle()
    val missing by viewModel.missing.collectAsStateWithLifecycle()
    val edit by viewModel.edit.collectAsStateWithLifecycle()
    val dirty by viewModel.dirty.collectAsStateWithLifecycle()
    val isDefault by viewModel.isDefault.collectAsStateWithLifecycle()
    val busy by viewModel.busy.collectAsStateWithLifecycle()
    val failure by viewModel.failure.collectAsStateWithLifecycle()
    val toast by viewModel.toast.collectAsStateWithLifecycle()
    val sessionId by viewModel.sessionId.collectAsStateWithLifecycle()
    FailedActionToast(failure, onShown = viewModel::clearFailure)
    ToastLine(toast, viewModel::clearToast)
    LaunchedEffect(viewModel.id) { viewModel.loadEditorSession() }
    var tab by rememberSaveable { mutableStateOf(DesignSystemPages.editorTab(phone = true, requested = viewModel.requestedTab)) }
    var deleteOpen by rememberSaveable { mutableStateOf(false) }
    val entry = row
    Scaffold(
        containerColor = Color.Transparent,
        modifier = Modifier.testTag(DesignSystemPages.TestIds.EDITOR),
        topBar = {
            ChatHeader(
                title = if (missing) DesignSystemPages.Copy.TITLE else (edit?.name ?: entry?.name).orEmpty().ifEmpty { DesignSystemPages.Copy.UNTITLED },
                subtitle = null,
                lead = {},
                onBack = onBack,
                titleTrailing = if (entry?.hasDraft == true) {
                    { GlassPill(DesignSystemPages.Copy.DRAFT, size = PillSize.Sm) }
                } else null,
                action = if (entry != null) {
                    {
                        when {
                            dirty -> GlassPill(
                                DesignSystemPages.Copy.SAVE,
                                primary = true,
                                size = PillSize.Sm,
                                loading = busy,
                                onClick = viewModel::save,
                                modifier = Modifier.testTag(DesignSystemPages.TestIds.SAVE),
                            )
                            entry.hasDraft -> GlassPill(
                                DesignSystemPages.Copy.PUBLISH,
                                size = PillSize.Sm,
                                loading = busy,
                                onClick = viewModel::publish,
                                modifier = Modifier.testTag(DesignSystemPages.TestIds.PUBLISH),
                            )
                            else -> Unit
                        }
                    }
                } else null,
                more = if (entry != null) {
                    {
                        DesignSystemMenu(
                            title = entry.name,
                            items = DesignSystemPages.detailMenu(entry.hasDraft, isDefault, editor = true),
                            onPick = { item ->
                                when (item) {
                                    "setDefault" -> viewModel.setDefault(true)
                                    "clearDefault" -> viewModel.setDefault(false)
                                    "delete" -> deleteOpen = true
                                }
                            },
                        )
                    }
                } else null,
                tabs = {
                    GenUiTabsBar(
                        options = DesignSystemPages.TABS_PHONE,
                        selected = tab,
                        label = { DesignSystemPages.Copy.TABS.getValue(it) },
                        onSelect = { tab = it },
                        modifier = Modifier.padding(horizontal = 16.dp).testTag(DesignSystemPages.TestIds.TABS),
                        fill = true,
                        surfaceId = "design-system-tabs",
                    )
                },
            )
        },
    ) { padding ->
        val current = edit
        if (entry == null || current == null) {
            Box(Modifier.padding(padding).fillMaxSize()) {
                if (missing) {
                    DesignSystemNotFound(Modifier.padding(16.dp))
                } else {
                    SkeletonRows(modifier = Modifier.align(Alignment.TopCenter).padding(16.dp))
                }
            }
            return@Scaffold
        }
        when (tab) {
            "chat" -> {
                val root = sessionId
                if (root != null) {
                    key(root) {
                        com.exponential.app.ui.components.PageViewModelStore {
                            com.exponential.app.ui.session.SessionPage(
                                sessionId = root,
                                padding = padding,
                                onOpenIssue = {},
                                onOpenOrigin = { id, _ -> onOpenSession(id) },
                            )
                        }
                    }
                } else {
                    EditorChatEmpty(viewModel, padding)
                }
            }
            else -> Column(
                modifier = Modifier
                    .padding(padding)
                    .fillMaxSize()
                    .verticalScroll(rememberScrollState())
                    .padding(16.dp),
            ) {
                when (tab) {
                    "preview" -> EditorPreview(viewModel, current)
                    "tokens" -> TokenEditor(viewModel, current)
                    "details" -> EditorDetails(viewModel, current)
                }
                Spacer(Modifier.height(24.dp))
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

/** No editor chat yet: the chat-size empty state over THE composer. */
@Composable
private fun EditorChatEmpty(viewModel: DesignSystemViewModel, padding: PaddingValues) {
    val sending by viewModel.sending.collectAsStateWithLifecycle()
    var text by rememberSaveable { mutableStateOf("") }
    val bottomInset = padding.calculateBottomPadding()
    Box(
        modifier = Modifier
            .fillMaxSize()
            .consumeWindowInsets(PaddingValues(bottom = bottomInset))
            .imePadding(),
    ) {
        EmptyState(
            title = DesignSystemPages.Copy.CHAT_EMPTY,
            icon = ExpIcons.appEditorChat,
            size = EmptyStateSize.List,
            modifier = Modifier.padding(padding).padding(horizontal = 24.dp).align(Alignment.Center),
        )
        GlassComposer(
            modifier = Modifier
                .align(Alignment.BottomCenter)
                .padding(bottom = bottomInset)
                .padding(horizontal = 12.dp, vertical = 8.dp)
                .testTag("design-system-composer"),
            flat = true,
            submit = {
                ComposerSubmitButton(
                    ExpIcons.uiSubmit,
                    contentDescription = ChatUiCopy.SEND,
                    onClick = { viewModel.send(text) { text = "" } },
                    enabled = text.isNotBlank(),
                    sending = sending,
                    modifier = Modifier.testTag("design-system-composer-submit"),
                )
            },
        ) {
            GlassTextField(
                value = text,
                onValueChange = { text = it },
                modifier = Modifier.fillMaxWidth().testTag("design-system-composer-field"),
                placeholder = DesignSystemPages.Copy.CHAT_EMPTY,
                maxLines = 8,
                bordered = false,
            )
        }
    }
}

/** Preview: the mode Segmented, then the specimens of the EDITED document. */
@Composable
private fun EditorPreview(viewModel: DesignSystemViewModel, edit: DesignSystemEdit) {
    val mode by viewModel.editorMode.collectAsStateWithLifecycle()
    ModeSegmented(mode, viewModel::pickEditorMode, modifier = Modifier.padding(bottom = 12.dp))
    DesignSystemSpecimen(
        document = edit.document,
        themeJson = DesignSystemPages.stampTheme(edit.document, viewModel.id, edit.name, null).toString(),
        mode = mode,
    )
}

/** Details: name, description, guidance, then the extensions and sources. */
@Composable
private fun EditorDetails(viewModel: DesignSystemViewModel, edit: DesignSystemEdit) {
    val labels = DesignSystemPages.Copy.DETAILS
    FieldLabel(labels.getValue("name"))
    GlassTextField(
        value = edit.name,
        onValueChange = { v -> viewModel.change { it.copy(name = v) } },
        singleLine = true,
        placeholder = DesignSystemPages.Copy.UNTITLED,
        modifier = Modifier.fillMaxWidth().testTag("design-system-name"),
    )
    FieldLabel(labels.getValue("description"))
    GlassTextField(
        value = edit.description,
        onValueChange = { v -> viewModel.change { it.copy(description = v) } },
        minLines = 2,
        modifier = Modifier.fillMaxWidth().testTag("design-system-description"),
    )
    FieldLabel(labels.getValue("guidance"))
    GlassTextField(
        value = DesignSystemPages.guidance(edit.document),
        onValueChange = { v -> viewModel.change { it.copy(document = DesignSystemPages.withGuidance(it.document, v)) } },
        minLines = 6,
        textStyle = MaterialTheme.typography.bodySmall.copy(fontFamily = ExpMono),
        modifier = Modifier.fillMaxWidth().testTag("design-system-guidance"),
    )
    DesignSystemExtensions(edit.document)
    DesignSystemSources(edit.document, onUnlink = viewModel::unlink)
}

@Composable
private fun FieldLabel(text: String) {
    Text(
        text,
        style = MaterialTheme.typography.labelMedium,
        color = MaterialTheme.colorScheme.onSurface.copy(alpha = TextEmphasis.Secondary),
        modifier = Modifier.padding(top = 12.dp, bottom = 6.dp),
    )
}

// ── THE TOKEN EDITOR ────────────────────────────────────────────────────

/** The base theme (`theme.extends`) a field's unset value shows. */
private class BaseTheme(val handle: ThemeHandle?) {
    private val resolved: JsonValue? = handle?.let { runCatching { JsonValue.parse(it.theme.resolvedJson()) }.getOrNull() }

    /** The base's value of [path] in [mode] as the control's string. */
    fun value(path: String, mode: String): String? {
        val keys = path.replace("{mode}", mode).split(".")
        if (keys.size == 5 && keys[0] == "theme" && keys[1] == "modes" && keys[3] == "color") {
            return handle?.colorHex(keys[4], modeOf(keys[2]))?.lowercase()
        }
        if (keys.firstOrNull() == "theme" && keys.getOrNull(1) == "tokens") {
            var at: JsonValue? = resolved
            for (key in keys.drop(1)) at = at?.get(key)
            return at?.let { v -> v.string ?: v.number?.let(::formatNumber) ?: v.array?.firstOrNull()?.string }
        }
        return when (path) {
            "theme.extends" -> DesignSystemPages.DEFAULT_THEME
            "density" -> "default"
            else -> null
        }
    }
}

private fun formatNumber(n: Double): String = if (n == Math.floor(n) && !n.isInfinite()) n.toLong().toString() else n.toString()

/** A field's value as the control's string (the document's, else the base's). */
private fun JsonObject.fieldString(path: String, mode: String): String? =
    (DesignSystemPages.fieldValue(this, path, mode) as? JsonPrimitive)?.let { p ->
        if (p.isString) p.content else p.doubleOrNull?.let(::formatNumber) ?: p.content
    }

@Composable
private fun TokenEditor(viewModel: DesignSystemViewModel, edit: DesignSystemEdit) {
    val mode by viewModel.editorMode.collectAsStateWithLifecycle()
    val extends = edit.document.fieldString("theme.extends", mode) ?: DesignSystemPages.DEFAULT_THEME
    val base = remember(extends) { BaseTheme(ThemeHandle.builtin(extends) ?: ThemeHandle.builtin(DesignSystemPages.DEFAULT_THEME)) }
    DesignSystemPages.TOKEN_GROUPS.forEachIndexed { index, group ->
        if (index > 0) Spacer(Modifier.height(16.dp))
        SectionHeader(DesignSystemPages.Copy.TOKEN_GROUPS[group.id] ?: group.id) {
            if (group.modeSwitch) ModeSegmented(mode, viewModel::pickEditorMode)
        }
        Column(Modifier.fillMaxWidth().glassGroup().testTag("design-system-tokens-${group.id}")) {
            group.fields.forEachIndexed { i, field ->
                if (i > 0) GroupDivider()
                val set = DesignSystemPages.fieldValue(edit.document, field.path, mode) != null
                TokenRow(
                    field = field,
                    value = edit.document.fieldString(field.path, mode) ?: base.value(field.path, mode).orEmpty(),
                    resettable = set && field.resettable != false,
                    onChange = { viewModel.setField(field.path, it) },
                )
            }
        }
    }
}

@Composable
private fun TokenRow(
    field: DesignSystemPages.TokenField,
    value: String,
    resettable: Boolean,
    onChange: (kotlinx.serialization.json.JsonElement?) -> Unit,
) {
    Row(
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(8.dp),
        modifier = Modifier.fillMaxWidth().padding(horizontal = 12.dp, vertical = 8.dp).testTag("design-system-token-${field.path}"),
    ) {
        Text(field.label, style = MaterialTheme.typography.bodyMedium, modifier = Modifier.weight(1f))
        when (field.kind) {
            "select" -> OptionSelect(DesignSystemPages.fieldOptions(field), value) { onChange(JsonPrimitive(it)) }
            "color" -> HexField(value, onChange)
            "number" -> NumberField(field, value, onChange)
        }
        if (resettable) {
            GlassPill(DesignSystemPages.Copy.RESET, size = PillSize.Sm, onClick = { onChange(null) })
        }
    }
}

/** THE numeric Input: typed numbers apply on commit (Done or focus loss;
 *  `setField` clamps to `min`/`max`), the `unit` as its suffix. */
@Composable
private fun NumberField(field: DesignSystemPages.TokenField, value: String, onChange: (kotlinx.serialization.json.JsonElement?) -> Unit) {
    var text by remember(value) { mutableStateOf(value) }
    val commit = {
        val number = text.replace(',', '.').toDoubleOrNull()
        if (text != value) {
            if (number != null) onChange(JsonPrimitive(number)) else text = value
        }
    }
    GlassTextField(
        value = text,
        onValueChange = { text = it },
        singleLine = true,
        keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Decimal, imeAction = ImeAction.Done),
        keyboardActions = KeyboardActions(onDone = { commit() }),
        textStyle = TextStyle(fontFamily = ExpMono),
        modifier = Modifier.width(96.dp).onFocusChanged { if (!it.isFocused) commit() },
    )
    field.unit?.let { Text(it, style = MaterialTheme.typography.bodySmall) }
}

/** The colour control: a round swatch of the value + a mono hex Input; a
 *  typed `#rgb`/`#rrggbb` applies on commit (Done or focus loss), anything
 *  else stays unapplied with THE inline error `copy.colorInvalid`. */
@Composable
private fun HexField(value: String, onChange: (kotlinx.serialization.json.JsonElement?) -> Unit) {
    var text by remember(value) { mutableStateOf(value) }
    var invalid by remember(value) { mutableStateOf(false) }
    val commit = {
        if (text != value) {
            val hex = DesignSystemPages.normalizeHex(text)
            if (hex != null) {
                invalid = false
                text = hex
                onChange(JsonPrimitive(hex))
            } else {
                invalid = true
            }
        }
    }
    Column(horizontalAlignment = Alignment.End) {
        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            Box(
                Modifier.size(20.dp)
                    .clip(CircleShape)
                    .background(parseHexColor(value) ?: Color.Transparent)
                    .border(1.dp, MaterialTheme.colorScheme.onSurface.copy(alpha = 0.15f), CircleShape),
            )
            GlassTextField(
                value = text,
                onValueChange = {
                    text = it
                    invalid = false
                },
                placeholder = "#000000",
                singleLine = true,
                keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Ascii, imeAction = ImeAction.Done, autoCorrectEnabled = false),
                keyboardActions = KeyboardActions(onDone = { commit() }),
                textStyle = TextStyle(fontFamily = ExpMono),
                modifier = Modifier.width(112.dp).onFocusChanged { if (!it.isFocused) commit() },
            )
        }
        if (invalid) {
            Text(DesignSystemPages.Copy.COLOR_INVALID, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.error)
        }
    }
}

private fun parseHexColor(value: String): Color? =
    DesignSystemPages.normalizeHex(value)?.let { runCatching { Color(android.graphics.Color.parseColor(it)) }.getOrNull() }

/** THE Select over a field's options. */
@Composable
private fun OptionSelect(options: List<String>, value: String, onPick: (String) -> Unit) {
    var open by remember { mutableStateOf(false) }
    Box {
        GlassPill(
            value,
            size = PillSize.Sm,
            onClick = { open = true },
            trailing = { Icon(ExpIcons.uiChevronDown, contentDescription = null, modifier = Modifier.padding(start = 2.dp).width(12.dp)) },
        )
        GlassDropdownMenu(expanded = open, onDismissRequest = { open = false }) {
            options.forEach { option ->
                GlassMenuItem(
                    text = { Text(option) },
                    onClick = {
                        open = false
                        onPick(option)
                    },
                    trailingIcon = if (option == value) ({ Icon(ExpIcons.uiCheck, contentDescription = null) }) else null,
                )
            }
        }
    }
}

// ── THE IMPORT SHEET ────────────────────────────────────────────────────

/**
 * THE sheet of a paste / app / package import (`copy.importTitles[kind]`):
 * `css` and `tailwind` = an optional name + a mono paste; `package` = the
 * package's JSON; `app` = the team's apps. Submit = `designSystems.import`.
 */
@Composable
internal fun DesignSystemImportSheet(
    kind: String,
    apps: List<Pair<String, String>>,
    busy: Boolean,
    onDismiss: () -> Unit,
    onSubmit: (name: String, content: String?, appId: String?) -> Unit,
) {
    var name by rememberSaveable(kind) { mutableStateOf("") }
    var content by rememberSaveable(kind) { mutableStateOf("") }
    var appId by rememberSaveable(kind) { mutableStateOf<String?>(null) }
    val paste = kind != "app"
    val tooLarge = content.toByteArray().size > DesignSystemPages.Imports.CONTENT_MAX_BYTES
    val ready = if (paste) content.isNotBlank() && !tooLarge else appId != null
    GlassSheet(
        title = DesignSystemPages.Copy.IMPORT_TITLES[kind] ?: DesignSystemPages.Copy.TITLE,
        onDismiss = onDismiss,
        modifier = Modifier.testTag(DesignSystemPages.TestIds.IMPORT_SHEET),
        primaryAction = SheetPrimaryAction(
            label = DesignSystemPages.Copy.IMPORT_SUBMIT,
            onClick = { onSubmit(name, content.takeIf { paste }, appId.takeIf { !paste }) },
            enabled = ready && !busy,
            loading = busy,
            testTag = "design-system-import-submit",
        ),
    ) {
        Column(Modifier.fillMaxWidth().padding(horizontal = 16.dp)) {
            if (kind == "css" || kind == "tailwind") {
                FieldLabel(DesignSystemPages.Copy.IMPORT_NAME)
                GlassTextField(
                    value = name,
                    onValueChange = { name = it },
                    singleLine = true,
                    modifier = Modifier.fillMaxWidth().testTag("design-system-import-name"),
                )
            }
            if (paste) {
                FieldLabel(DesignSystemPages.Copy.IMPORT_PASTE)
                GlassTextField(
                    value = content,
                    onValueChange = { content = it },
                    placeholder = DesignSystemPages.Copy.IMPORT_PASTE,
                    minLines = 8,
                    maxLines = 16,
                    textStyle = MaterialTheme.typography.bodySmall.copy(fontFamily = ExpMono),
                    modifier = Modifier.fillMaxWidth().testTag("design-system-import-content"),
                )
            } else {
                FieldLabel(DesignSystemPages.Copy.IMPORT_APP)
            }
        }
        if (!paste) {
            apps.forEach { (id, label) ->
                GlassSheetRow(label = label, onClick = { appId = id }, selected = appId == id)
            }
        }
        Spacer(Modifier.height(16.dp))
    }
}
