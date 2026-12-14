package com.exponential.app.ui.session

import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.isImeVisible
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.items
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.input.key.key
import androidx.compose.ui.layout.layout
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.text.input.TextFieldValue
import androidx.compose.ui.unit.dp
import com.exponential.app.domain.STEER_COMPOSER_PLACEHOLDER
import com.exponential.app.ui.components.ContextRing
import com.exponential.app.ui.components.FloatingComposer
import com.exponential.app.ui.components.modelLabel
import com.exponential.app.ui.components.modelOptionsFor
import com.exponential.app.ui.agent.ComposerPlusMenuSheet
import com.exponential.app.ui.agent.AgentIssueInsertPage
import com.exponential.app.ui.agent.insertIssueRef
import com.exponential.app.ui.agent.IssueOption
import com.exponential.app.domain.ComposerMenuConditions
import com.exponential.app.domain.ComposerMenuRowId
import com.exponential.app.domain.McpServerOption
import com.exponential.app.domain.mcpPickValue
import com.exponential.app.domain.MAX_STEER_FILES
import com.exponential.app.domain.MAX_STEER_IMAGES
import com.exponential.app.ui.components.picker.DevicePickerDevice
import com.exponential.app.ui.components.picker.McpServerPicker
import com.exponential.app.domain.PendingAttachment
import com.exponential.app.domain.label
import com.exponential.app.ui.components.ComposerSubmitButton
import com.exponential.app.ui.components.DEFAULT_AGENT
import com.exponential.app.ui.components.ComposerToolButton
import com.exponential.app.ui.components.GlassComposer
import com.exponential.app.ui.components.GlassTextField
import com.exponential.app.ui.components.PendingAttachmentStrip
import com.exponential.app.ui.icons.ExpIcons

/**
 * The steering composer (EXP-511) restyled to the comment composer's chrome
 * (EXP-554): ONE rounded card — the near-opaque bottom-bar pill fill under a
 * hairline stroke — holding the pending-image strip, a transparent text field,
 * and the footer row.
 *
 * EXP-790: it folds while it is unfocused and empty (the issue's comment bar
 * rule) — since EXP-893 into the Work screen's floating bar, whose capsule
 * reopens it — the send glyph is the shared `ui-submit` concept, and while
 * the agent works with nothing typed that glyph is a Stop that interrupts the
 * turn. EXP-893: the footer is the desktop composer's — attach, the model (a `/model <alias>` picker on claude), and
 * the context ring into the Usage sheet.
 *
 * Chrome only: the image cap, the upload-on-send path and the frozen steer
 * message wire format are untouched.
 *
 * EXP-621: the text is NOT owned here — it belongs to the connection, so the
 * composer is a pure function of a draft that outlives the screen. It also
 * renders while the stream is down ([live] false), with sending disabled: a
 * reconnect must never eat what the user was typing.
 */
@OptIn(ExperimentalLayoutApi::class)
@Composable
internal fun SteerComposer(
    /**
     * EXP-802/EXP-805: the value is a TextFieldValue owned by the FACE, not
     * a string owned here — the `@`/`#`/`:` menu is a sibling above this
     * composer and splices at the caret, so the caret has to be visible up
     * there. The draft text itself still belongs to the connection.
     */
    value: TextFieldValue,
    /** A user edit — the only write that may arm the autocomplete. */
    onValueChange: (TextFieldValue) -> Unit,
    /** The composer's own rewrites (image markers, renumbering): the same
     *  state, but never arming — nobody typed a trigger. */
    onValueRewrite: (TextFieldValue) -> Unit,
    /** EXP-724: the face's key handling for the open `/` menu (↑/↓/Enter/
     *  Escape) — the composer itself knows nothing about commands. */
    fieldModifier: Modifier = Modifier,
    pendingImages: List<PendingAttachment>,
    sending: Boolean,
    /** The relay stream is up — only then can a message actually go out. */
    live: Boolean,
    /** EXP-790: the agent is mid-turn — with nothing typed, the send glyph
     *  is a Stop that interrupts it. */
    working: Boolean,
    onInterrupt: () -> Unit,
    /** #EXP-2370 (weekly-usage.json `sendDisabled`): Send off, Stop kept. */
    sendDisabled: Boolean = false,
    /** EXP-790: expanded (the card with its field) or folded to the bar. */
    expanded: Boolean,
    onExpandedChange: (Boolean) -> Unit,
    /** EXP-1635: the "+"'s add-file row, hosted above the folding card. */
    attach: com.exponential.app.ui.agent.ComposerAttachPicker,
    /** EXP-1334: the "+" menu's rows and the live picks. */
    menu: SessionComposerMenu,
    onRemoveImage: (Int) -> Unit,
    onSend: () -> Unit,
    /** EXP-893: the footer — the run's model (a picker on claude, a label
     *  elsewhere; hidden when the engine named none), and the context ring
     *  that opens the Usage sheet. S-3: no Plan switch. */
    model: String?,
    modelPickable: Boolean,
    onPickModel: (String) -> Unit,
    contextPercent: Int?,
    hasUsage: Boolean,
    onOpenUsage: () -> Unit,
    /** The collapsed bar's right circle — the host's Start (EXP-1150);
     *  null = none. The expanded composer carries no switcher:
     *  the face tabs sit above it, under the top bar. */
    trailing: (@Composable () -> Unit)?,
    /** EXP-1191: the collapsed bar's Merge circle, right of the capsule. */
    merge: (@Composable () -> Unit)? = null,
    /** The host's copy (the chat's `Reply…`, an agent channel's). */
    placeholder: String = STEER_COMPOSER_PLACEHOLDER,
    capsuleTestTag: String = "steer-composer-capsule",
) {
    // EXP-893: ONE placeholder ×4 (`STEER_COMPOSER_PLACEHOLDER`); typing is
    // always allowed while the stream is down, the message just waits for it
    // to come back (EXP-621), and the placeholder says so.
    val shownPlaceholder = if (live) placeholder else "$placeholder (reconnecting…)"
    // EXP-1316: the fold / expand / collapse-on-blur machinery is THE
    // [FloatingComposer] the chat wears too; this keeps the steer card.
    // EXP-893: the folded composer IS the Work screen's bar — the placeholder
    // capsule that opens the card, the host's circle on the right.
    // #EXP-2109: a composer coming back (another tab, a popped page) takes the
    // keyboard only if it had it: the Assistant tab must not open over its own
    // bar. An empty one folds.
    val hasDraft = value.text.isNotBlank() || pendingImages.isNotEmpty()
    var keyboard by rememberSaveable { mutableStateOf(false) }
    var takeFocus by remember { mutableStateOf(keyboard) }
    val imeVisible = WindowInsets.isImeVisible
    LaunchedEffect(Unit) { if (expanded && !hasDraft && !takeFocus) onExpandedChange(false) }
    LaunchedEffect(imeVisible) { keyboard = imeVisible }
    FloatingComposer(
        expanded = expanded,
        onExpandedChange = { open ->
            // A draft that arrives opens the card without the keyboard.
            if (open && !hasDraft) takeFocus = true
            onExpandedChange(open)
        },
        placeholder = shownPlaceholder,
        hasDraft = hasDraft,
        working = working,
        capsuleTestTag = capsuleTestTag,
        // The folded bar is the capsule alone: the ring lives in the card.
        left = null,
        right = trailing,
        afterCentre = merge,
    ) {
        ExpandedSteerComposer(
            value = value,
            takeFocus = takeFocus,
            onValueChange = onValueChange,
            onValueRewrite = onValueRewrite,
            fieldModifier = fieldModifier.then(this.fieldModifier),
            placeholder = shownPlaceholder,
            pendingImages = pendingImages,
            sending = sending,
            live = live,
            working = working,
            onInterrupt = onInterrupt,
            sendDisabled = sendDisabled,
            attach = attach,
            menu = menu,
            onRemoveImage = onRemoveImage,
            onSend = onSend,
            model = model,
            modelPickable = modelPickable,
            onPickModel = onPickModel,
            contextPercent = contextPercent,
            hasUsage = hasUsage,
            onOpenUsage = onOpenUsage,
            onMenuOpenChange = onMenuOpenChange,
        )
    }
}

/** EXP-931: the expanded composer's own menus, as the keys of its open set. */
private const val COMPOSER_MENU_PLUS = "plus"
private const val COMPOSER_MENU_ATTACH = "attach"

/**
 * EXP-1334: what THE session composer's "+" offers in a running session —
 * composer-menu.json's rows, the live picks (the synced row, overridden by
 * the person's changes until they land) and the `sessions.configure` call.
 * Immutable and value-equal, so the composer skips the feed's ticks.
 */
@Immutable
internal data class SessionComposerMenu(
    val agent: String,
    val effort: String,
    val computerUse: Boolean,
    val canComputerUse: Boolean,
    val mcpServers: List<McpServerOption>,
    val mcpServerIds: List<String>,
    val issues: List<IssueOption>,
    /** An ended session: the option rows are read-only. */
    val readOnly: Boolean,
    /** #FEED-204: an app editor's Device ›; null = no row. */
    val device: SessionComposerDevice? = null,
    val onConfigure: (AgentSessionViewModel.ConfigurePicks) -> Unit,
    /** S-3: which composer this is (composer-menu.json `surfaces`). */
    val surface: com.exponential.app.domain.ComposerMenuSurface = com.exponential.app.domain.ComposerMenuSurface.Session,
    /** #EXP-1434: Prompts › = the team's prompts (the `/` menu's list) ... */
    val prompts: List<com.exponential.app.domain.SlashPrompt> = emptyList(),
    /** ... and its pick = the `/` menu's pick (the body into the draft). */
    val onPickPrompt: (com.exponential.app.domain.SlashPrompt) -> Unit = {},
    /** #EXP-1535: Account ›, while the session's device is online and the
     *  viewer steers it; null = no row. */
    val account: SessionComposerAccount? = null,
    /** #EXP-1715: the viewer's Assistant's Teams pick; null = no row, no chips. */
    val teams: com.exponential.app.ui.agent.TeamsPickBinding? = null,
    /** #EXP-1793 (`mcpPick`): an agent chat's MCP servers › toggle (THE
     *  launch composer's picker rows over [mcpServers]); null = no row. */
    val onToggleMcp: ((String) -> Unit)? = null,
    /** #FEED-316 (`computerUsePick`): an agent chat's Computer use toggle
     *  (the next send's pick, [computerUse] its value, shown while
     *  [canComputerUse]); null = no row. */
    val onComputerUse: ((Boolean) -> Unit)? = null,
    /** #EXP-2772 (composer-context-row.json `design`): a session's design
     *  system, the read-only Select leading the row; null = none. */
    val designSystem: com.exponential.app.data.api.SessionDesignSystem? = null,
)

/**
 * #FEED-204 (apps.json EDITOR DEVICE): an app editor's Device › = THE device
 * picker's rows, the value = the device's name.
 */
@Immutable
data class SessionComposerDevice(
    val devices: List<DevicePickerDevice>,
    val value: String?,
    val onPick: (String) -> Unit,
) {
    val label: String? get() = devices.firstOrNull { it.id == value }?.name
}

/**
 * #EXP-1535: the session composer's Account › = THE AccountPicker rows over
 * the session's agent's logins (the current one checked, a refused one
 * disabled), and a pick = THE usage wall's switch
 * ([AgentSessionViewModel.switchAccount]: `sessions.send {sessionId,
 * account}`, no text).
 */
/** #EXP-1729: an app editor's Model › (an ended root's pick for its next
 *  send): the model shown and the pick. */
@Immutable
internal data class SessionComposerModel(
    val value: String,
    val onPick: (String) -> Unit,
)

@Immutable
internal data class SessionComposerAccount(
    val options: List<com.exponential.app.ui.components.picker.AccountPickerOption>,
    /** The current login's key, null when the run's login is unknowable. */
    val value: String?,
    val onPick: (String) -> Unit,
    /** #EXP-1729: why the whole switch is refused right now (an app editor's
     *  live root: offline, not steerable, no login); non-null = the row
     *  draws disabled and a tap says this. */
    val refusal: String? = null,
)

@Composable
private fun ExpandedSteerComposer(
    /** Opened by the person (or back with its keyboard): the field takes focus. */
    takeFocus: Boolean,
    value: TextFieldValue,
    onValueChange: (TextFieldValue) -> Unit,
    onValueRewrite: (TextFieldValue) -> Unit,
    fieldModifier: Modifier,
    placeholder: String,
    pendingImages: List<PendingAttachment>,
    sending: Boolean,
    live: Boolean,
    working: Boolean,
    onInterrupt: () -> Unit,
    sendDisabled: Boolean,
    attach: com.exponential.app.ui.agent.ComposerAttachPicker,
    menu: SessionComposerMenu,
    onRemoveImage: (Int) -> Unit,
    onSend: () -> Unit,
    model: String?,
    modelPickable: Boolean,
    onPickModel: (String) -> Unit,
    contextPercent: Int?,
    hasUsage: Boolean,
    onOpenUsage: () -> Unit,
    /** EXP-931: this composer's own menus, so the host never collapses under
     *  one — keyed per menu, so two menus never clear each other's guard. */
    onMenuOpenChange: (id: String, open: Boolean) -> Unit = { _, _ -> },
) {
    val canSend = (value.text.isNotBlank() || pendingImages.isNotEmpty()) && !sending && live && !sendDisabled
    // EXP-790: nothing to send and the agent mid-turn — the glyph is a Stop.
    val stop = working && live && value.text.isBlank() && pendingImages.isEmpty()
    // EXP-698: the value carries its SELECTION, because picking an image drops
    // an `[Image #k]` marker at the caret. Since EXP-802/EXP-805 that value —
    // and its reconciliation with the connection's draft string — lives on the
    // FACE, where the autocomplete menu can splice at the caret; this
    // composer only reads it and reports its edits back.
    // Each newly picked image inserts its own marker, so the writer can say
    // "crop [Image #2]" without typing the token. Removing one renumbers the
    // draft (below), so the markers always name images the composer still has.
    // Wave D: only IMAGES are numbered — a file tile carries no marker.
    // #EXP-1841: THE placeholders of every composer (composer-attachments.json).
    com.exponential.app.ui.agent.ComposerImageMarkers(pendingImages, value, onValueRewrite)
    // Opening the card is what a tap on the folded capsule means: the field
    // takes focus (and the keyboard) at once.
    val focusRequester = remember { FocusRequester() }
    LaunchedEffect(Unit) { if (takeFocus) focusRequester.requestFocus() }
    // EXP-893: the model menu = THE model list (all four claude models, no
    // Default: every model is explicit); a pick sends `/model <alias>` as a
    // plain message and the re-emitted `config_state` is the confirmation,
    // so nothing here waits or locks.
    // The model in force leads the list when this build has no row for it (a
    // legacy alias still renders checked), as on web.
    // S-3: the Model › row on claude AND codex (composer-menu.json `model`).
    val modelSwitches = menu.agent == DEFAULT_AGENT || menu.agent == "codex"
    val modelChoices = remember(model, menu.agent) {
        val options = modelOptionsFor(if (modelSwitches) menu.agent else DEFAULT_AGENT)
        if (model != null && model.isNotEmpty() && model !in options) listOf(model) + options else options
    }
    var plusOpen by remember { mutableStateOf(false) }
    // #EXP-1793: an agent chat's MCP servers › (THE launch composer's picker).
    var mcpPickerOpen by remember { mutableStateOf(false) }
    Column(modifier = Modifier.fillMaxWidth()) {
    GlassComposer(
        // The composer floats over the scrolling activity feed.
        opaque = true,
        modifier = Modifier.padding(start = 12.dp, end = 12.dp, top = 8.dp),
        // #EXP-2253: dropped files stage like a pick.
        onDrop = attach::drop,
        strip = {
            PendingAttachmentStrip(
                items = pendingImages,
                enabled = !sending,
                onRemove = { index ->
                    com.exponential.app.ui.agent.removeComposerAttachment(pendingImages, index, value, onValueRewrite, onRemoveImage)
                },
            )
        },
        // #EXP-1762: THE flat one-line card (web's `<Composer flat>`): the
        // "+" (composer-menu.json's rows) LEFT of the field, the context ring
        // + send RIGHT, bottom-aligned while the field grows upward.
        flat = true,
        tools = {
            Box {
                ComposerToolButton(
                    ExpIcons.uiAdd,
                    contentDescription = com.exponential.app.domain.ComposerMenu.PLUS_LABEL,
                    onClick = {
                        plusOpen = true
                        onMenuOpenChange(COMPOSER_MENU_PLUS, true)
                    },
                    enabled = !sending,
                    modifier = Modifier.testTag(com.exponential.app.domain.ComposerMenu.PLUS_TEST_ID),
                )
                com.exponential.app.ui.agent.ComposerAttachMenu(attach) {
                    onMenuOpenChange(COMPOSER_MENU_ATTACH, false)
                }
            }
        },
        // S-3 (composer-menu.json): the "+" is the card's ONLY tool; the
        // model is its Model › row, the device never moves here.
        submit = {
            Row(
                modifier = Modifier.testTag("steer-options-line"),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                if (hasUsage) {
                    Box(
                        modifier = Modifier
                            .size(32.dp)
                            .clip(CircleShape)
                            .clickable(role = Role.Button, onClick = onOpenUsage)
                            .testTag("steer-context-ring"),
                        contentAlignment = Alignment.Center,
                    ) {
                        ContextRing(percent = contextPercent, size = 16.dp)
                    }
                }
                ComposerSubmitButton(
                    if (stop) ExpIcons.uiStop else ExpIcons.uiSubmit,
                    contentDescription = if (stop) "Stop" else "Send",
                    // The draft is cleared by the send itself, and only once the
                    // message is out (EXP-621) — a failed image upload leaves the
                    // whole composition intact to retry.
                    onClick = {
                        when {
                            stop -> onInterrupt()
                            canSend -> onSend()
                        }
                    },
                    enabled = stop || canSend,
                    sending = sending,
                )
            }
        },
    ) {
        GlassTextField(
            value = value,
            onValueChange = onValueChange,
            modifier = Modifier
                .fillMaxWidth()
                .focusRequester(focusRequester)
                .then(fieldModifier),
            placeholder = placeholder,
            // #EXP-1762: one line at rest, growing with the input up to
            // web's max-h-60 (~8 lines) before it scrolls.
            maxLines = 8,
            // The composer card owns the chrome; the field is just its text.
            bordered = false,
        )
    }
    // #EXP-2696 plan v4 (new-composer.json, one rule): the box holds the
    // text, "+" and send on one line; the device and login Selects stand in
    // the quiet row UNDER it (a refused switch reads as muted text), never +
    // rows. #EXP-2763: an existing chat has no team pick (no scope pill).
    val devices = menu.device?.devices?.isNotEmpty() == true
    val accounts = menu.account?.options?.isNotEmpty() == true
    if (devices || accounts || menu.designSystem != null) {
        com.exponential.app.ui.agent.ComposerSelectsRow(
            modifier = Modifier.padding(start = 14.dp, end = 14.dp, top = 2.dp),
            testTag = "steer-selects-row",
        ) {
            menu.designSystem?.let { SessionDesignSelect(it) }
            SessionInlineSelects(menu.device, menu.account, enabled = !sending)
        }
    }
    }

    if (plusOpen) {
        val closePlus = {
            plusOpen = false
            onMenuOpenChange(COMPOSER_MENU_PLUS, false)
        }
        ComposerPlusMenuSheet(
            layout = com.exponential.app.domain.ComposerMenu.composerMenuLayout(
                menu.surface,
                // S-3: a session / an agent chat changes its model only (on a
                // model-switching agent); its device only in an app editor.
                ComposerMenuConditions(
                    model = model != null && (modelPickable || modelSwitches),
                    prompts = menu.prompts.isNotEmpty(),
                    mcp = menu.mcpServers.isNotEmpty(),
                    mcpPick = menu.onToggleMcp != null,
                    computerUsePick = menu.onComputerUse != null,
                    computerUse = menu.onComputerUse != null && menu.canComputerUse,
                ),
            ),
            codex = menu.agent == "codex",
            effortValue = null,
            // #EXP-1793: an agent chat's MCP pick rides its next send, which
            // continues an ended conversation: never read-only there.
            rowsReadOnly = menu.readOnly && menu.onToggleMcp == null,
            mcpValue = if (menu.onToggleMcp != null) mcpPickValue(menu.mcpServerIds.size) else null,
            computerUse = menu.computerUse,
            canAttach = pendingImages.count { it.isImage } < MAX_STEER_IMAGES ||
                pendingImages.count { !it.isImage } < MAX_STEER_FILES,
            onRow = { row ->
                closePlus()
                when (row) {
                    ComposerMenuRowId.AddFile -> {
                        onMenuOpenChange(COMPOSER_MENU_ATTACH, true)
                        attach.open = true
                    }
                    ComposerMenuRowId.McpServers -> mcpPickerOpen = true
                    else -> Unit
                }
            },
            onComputerUseChange = { on -> menu.onComputerUse?.invoke(on) },
            onDismiss = closePlus,
            // S-3: Issue › on a session's / an agent chat's composer = THE
            // issue search list; a pick inserts `#IDENT` at the caret.
            issuePage = { close ->
                AgentIssueInsertPage(
                    issues = menu.issues,
                    onPick = { option ->
                        onValueRewrite(insertIssueRef(value, option.identifier))
                        close()
                    },
                )
            },
            values = mapOf(
                ComposerMenuRowId.Model to model?.let(::modelLabel),
            ),
            pages = mapOf(
                // #EXP-1434: the `/` menu's pick, from the "+".
                ComposerMenuRowId.Prompts to { close ->
                    com.exponential.app.ui.agent.ComposerPromptsPage(
                        prompts = menu.prompts,
                        onPick = { prompt ->
                            menu.onPickPrompt(prompt)
                            close()
                        },
                    )
                },
                ComposerMenuRowId.Model to { close ->
                    // THE model picker's rows inline in the pushed page.
                    com.exponential.app.ui.components.picker.ModelPicker(
                        options = modelChoices.map { com.exponential.app.ui.components.picker.ModelPickerOption(it, modelLabel(it)) },
                        value = model,
                        onChange = { alias -> if (live && alias != model) onPickModel(alias) },
                        open = true,
                        onOpenChange = { open -> if (!open) close() },
                    )
                },
            ),
        )
    }
    val toggleMcp = menu.onToggleMcp
    if (mcpPickerOpen && toggleMcp != null) {
        McpServerPicker(
            servers = menu.mcpServers,
            value = menu.mcpServerIds,
            onToggle = toggleMcp,
            open = true,
            onOpenChange = { open -> if (!open) mcpPickerOpen = false },
        )
    }
}

/** #EXP-2696: a session composer's device and login Selects, in the quiet
 *  row under its box (subtle triggers, each ellipsizing). */
@Composable
internal fun SessionInlineSelects(
    device: SessionComposerDevice?,
    account: SessionComposerAccount?,
    enabled: Boolean = true,
) {
    if (device != null && device.devices.isNotEmpty()) {
        com.exponential.app.ui.agent.NewComposerField(
            id = "session-device",
            props = remember(device.devices, device.value, enabled) {
                com.exponential.app.ui.agent.fieldSelectProps(
                    "device", "Device", device.value.orEmpty(),
                    device.devices.map { com.exponential.app.ui.agent.FieldOption(it.name, it.id, icon = "monitor") },
                    readOnly = !enabled,
                )
            },
            onChange = { id -> if (id.isNotEmpty() && id != device.value) device.onPick(id) },
            maxWidth = INLINE_SELECT_MAX,
            testTag = "steer-device-select",
        )
    }
    if (account != null && account.options.isNotEmpty()) {
        val refused = account.refusal != null || !enabled
        com.exponential.app.ui.agent.NewComposerField(
            id = "session-account",
            props = remember(account.options, account.value, refused) {
                com.exponential.app.ui.agent.fieldSelectProps(
                    "account", "Account", account.value.orEmpty(),
                    account.options.map { com.exponential.app.ui.agent.FieldOption(it.email, it.key) },
                    readOnly = refused,
                )
            },
            onChange = { key -> if (key.isNotEmpty() && key != account.value) account.onPick(key) },
            description = account.refusal,
            maxWidth = INLINE_SELECT_MAX,
            testTag = "steer-account-select",
        )
    }
}

/** #EXP-2772 (composer-context-row.json `design`): THE same Select,
 *  read-only, leading with the palette concept; text = the system's name. */
@Composable
internal fun SessionDesignSelect(designSystem: com.exponential.app.data.api.SessionDesignSystem) {
    com.exponential.app.ui.agent.NewComposerField(
        id = "session-design",
        props = remember(designSystem) {
            com.exponential.app.ui.agent.fieldSelectProps(
                "design",
                "${com.exponential.app.domain.ComposerContextRow.COPY_DESIGN_TITLE}: ${designSystem.name} v${designSystem.version}",
                designSystem.id,
                listOf(com.exponential.app.ui.agent.FieldOption(designSystem.name, designSystem.id, icon = "settings-design-systems")),
                readOnly = true,
                placeholder = designSystem.name,
            )
        },
        onChange = {},
        maxWidth = INLINE_SELECT_MAX,
        testTag = com.exponential.app.domain.ComposerContextRow.TEST_ID_DESIGN,
    )
}

private val INLINE_SELECT_MAX = 180.dp
