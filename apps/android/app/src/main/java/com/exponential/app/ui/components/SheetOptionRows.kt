package com.exponential.app.ui.components

import androidx.compose.foundation.clickable
import androidx.compose.ui.draw.scale
import androidx.compose.foundation.layout.requiredSize
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.LocalContentColor
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Switch
import androidx.compose.material3.SwitchColors
import androidx.compose.material3.SwitchDefaults
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.painter.Painter
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.graphics.vector.rememberVectorPainter
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.exponential.app.R
import com.exponential.app.domain.DomainContract
import com.exponential.app.ui.components.picker.Picker
import com.exponential.app.ui.components.picker.PickerItem
import com.exponential.app.ui.components.picker.PickerMode
import com.exponential.app.ui.icons.ExpIcons
import com.exponential.app.ui.theme.AppSwitchColors
import at.exponential.ui.primitives.DrawnSwitch
import com.exponential.app.ui.theme.GlassTokens
import com.exponential.app.ui.theme.TextEmphasis
import com.exponential.app.ui.theme.glassGroup

// The grouped-sheet building blocks the unified Start-coding sheet introduced
// (EXP-208/EXP-211 — iOS Form parity), extracted for reuse by the
// device-settings sheet (EXP-481). Visuals are byte-identical to the
// originals; only the visibility moved — except [PickerRow], which since
// EXP-607 opens a sheet instead of an anchored dropdown (a dropdown over a
// bottom sheet lands wherever M3 can fit it; a sheet always presents the same
// way), and since EXP-1021 hands that sheet to the shared `Picker`.

// iOS-inset-grouped-section analog (EXP-208): a rounded glass container that
// wraps a group of rows, separated inside by [GroupDivider] hairlines. The
// 16dp inset is the sheet's own gutter; the surface itself is the shared
// borderless [glassGroup] (EXP-698).
@Composable
internal fun OptionGroup(content: @Composable () -> Unit) {
    // #EXP-2549: a group without a matching row hides in a settings search.
    SettingsBand(
        modifier = Modifier
            .fillMaxWidth()
            .padding(horizontal = 16.dp)
            .glassGroup(),
    ) {
        content()
    }
}

/** THE hairline between rows in a group — every list card uses this one. */
@Composable
fun GroupDivider() {
    // #EXP-2549: a page in a settings search draws its matching rows only, no hairlines.
    if (LocalSettingsFilter.current != null) return
    HorizontalDivider(thickness = GlassTokens.Hairline, color = GlassTokens.StrokeRow)
}

/**
 * One property row of a grouped glass card (iOS `GlassMetaRow`): a fixed-width
 * label on the left and the caller's value glyph + text pushed to the right.
 * Tappable when [enabled].
 *
 * EXP-698 r5 lifted it out of the create-issue screen: the issue-properties
 * sheet edits the SAME five properties and had grown its own row idiom (a
 * chevron per row, its own label column) that read as a different screen than
 * the one that created the issue.
 */
@Composable
fun MetaRow(
    label: String,
    enabled: Boolean,
    onClick: () -> Unit,
    value: @Composable RowScope.() -> Unit,
) {
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .then(if (enabled) Modifier.clickable(onClick = onClick) else Modifier)
            .padding(horizontal = 16.dp, vertical = 12.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Text(
            label,
            style = MaterialTheme.typography.bodyMedium,
            color = MaterialTheme.colorScheme.onSurface.copy(alpha = TextEmphasis.Secondary),
            modifier = Modifier.width(84.dp),
        )
        Spacer(Modifier.weight(1f))
        value()
    }
}

/**
 * EXP-862: a TEXT field as a glass row with its label INSIDE it — the board
 * form's shape on every client (web `GlassInputRow`, desktop `GlassTextField`
 * rows, iOS the same): no caption floating above a field, just one row that
 * says what it holds. The group around it owns the chrome, so the field itself
 * is borderless.
 *
 * The VALUE sits at the row's trailing edge (web `GlassInputRow`'s
 * `text-right text-foreground/70`, iOS `.multilineTextAlignment(.trailing)`):
 * the label keeps its width, the field takes the rest and right-aligns its
 * text AND its placeholder, in the picker rows' value type (body-medium at
 * Secondary emphasis). [textStyle] is merged over that (a monospace prefix).
 */
@Composable
internal fun TextFieldRow(
    label: String,
    value: String,
    onValueChange: (String) -> Unit,
    modifier: Modifier = Modifier,
    placeholder: String? = null,
    enabled: Boolean = true,
    keyboardOptions: KeyboardOptions = KeyboardOptions.Default,
    keyboardActions: KeyboardActions = KeyboardActions.Default,
    textStyle: TextStyle = TextStyle.Default,
    trailing: (@Composable () -> Unit)? = null,
    /** Fires when the field loses focus (a blur-saved row); null = nothing. */
    onFocusLost: (() -> Unit)? = null,
    /** VAPP-178: a muted word after the label (the Data form's `optional`). */
    labelHint: String? = null,
    /** #EXP-1617: a password field (repo-ci.json's secret value). */
    visualTransformation: androidx.compose.ui.text.input.VisualTransformation =
        androidx.compose.ui.text.input.VisualTransformation.None,
) {
    // #EXP-2549: a settings search draws only the matching rows.
    if (!settingsRowShown(label)) return
    var focused by remember { mutableStateOf(false) }
    Row(
        modifier = modifier.fillMaxWidth().padding(start = 16.dp, end = 8.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Text(
            label,
            style = MaterialTheme.typography.bodyLarge,
            color = MaterialTheme.colorScheme.onSurface,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
        )
        RowLabelHint(labelHint)
        val fieldStyle = MaterialTheme.typography.bodyMedium.copy(
            color = MaterialTheme.colorScheme.onSurface.copy(
                alpha = if (enabled) TextEmphasis.Secondary else TextEmphasis.Quaternary,
            ),
            textAlign = TextAlign.End,
        ).merge(textStyle)
        GlassTextField(
            value = value,
            onValueChange = onValueChange,
            placeholder = placeholder,
            enabled = enabled,
            singleLine = true,
            bordered = false,
            keyboardOptions = keyboardOptions,
            keyboardActions = keyboardActions,
            textStyle = fieldStyle,
            visualTransformation = visualTransformation,
            containerColor = Color.Transparent,
            modifier = Modifier.weight(1f).onFocusChanged { state ->
                if (focused && !state.isFocused) onFocusLost?.invoke()
                focused = state.isFocused
            },
        )
        trailing?.invoke()
    }
}

/**
 * iOS-Form-style picker row: label left, selected value + chevron right; tap
 * opens the options. Disabled = dimmed + non-interactive.
 *
 * EXP-1021: the OPTIONS ride the shared [Picker] — this file owns the form row
 * (the trigger), never a sheet of its own. The rows it used to draw were
 * [GlassSheetRow]s with a trailing check, so a flow that also opened a typed
 * picker showed a user two different "this is picked" languages; a flat option
 * list is exactly what the primitive renders, so there is nothing here it
 * cannot say.
 */
@Composable
internal fun PickerRow(
    label: String,
    value: String,
    options: List<String>,
    selected: String?,
    optionLabel: (String) -> String,
    onSelect: (String) -> Unit,
    enabled: Boolean = true,
    /**
     * EXP-827: the glyph an option carries, when the thing being picked HAS one
     * — the trigger form's action picker, where the curated icon is how an
     * action is recognised everywhere else in the app (its row, its chip, its
     * session). Null (the default, and a per-option null) keeps the bare label.
     */
    optionIcon: ((String) -> ImageVector?)? = null,
    /** VAPP-178: a muted word after the label (the Data form's `optional`). */
    labelHint: String? = null,
    modifier: Modifier = Modifier,
) {
    val rows = remember(options, optionLabel, optionIcon) {
        options.map { option ->
            PickerItem(
                value = option,
                label = optionLabel(option),
                icon = optionIcon?.invoke(option),
            )
        }
    }
    Picker(
        items = rows,
        mode = PickerMode.Single,
        value = setOfNotNull(selected),
        onChange = { picked -> picked.firstOrNull()?.let(onSelect) },
        title = label,
        enabled = enabled,
    ) { open ->
        PickerValueRow(
            label = label,
            value = value,
            valueIcon = selected?.let { optionIcon?.invoke(it) },
            enabled = enabled,
            onClick = open,
            labelHint = labelHint,
            modifier = modifier,
        )
    }
}

/**
 * The picker ROW on its own — label left, picked value + chevron right — with
 * no sheet of its own. EXP-1021 split it out of [PickerRow] so a form row can
 * be the TRIGGER of the shared `Picker` (the trigger form's action and
 * filter rows) while the surfaces that still carry their own option sheet keep
 * rendering exactly the same row.
 */
@Composable
internal fun PickerValueRow(
    label: String,
    value: String,
    /** #EXP-2295: null = a read-only row (no press, no chevron; the session
     *  details page's rows). */
    onClick: (() -> Unit)?,
    modifier: Modifier = Modifier,
    valueIcon: ImageVector? = null,
    /** EXP-1306: a login's agent BRAND mark before the value (the account
     *  picker chip's look), instead of a [valueIcon]. */
    valueAgent: String? = null,
    enabled: Boolean = true,
    /** VAPP-178: a muted word after the label (the Data form's `optional`). */
    labelHint: String? = null,
    /** #EXP-2295: the value in mono (a branch). */
    valueMono: Boolean = false,
    /** #EXP-2524: a muted second line under the label (the genUI fallback
     *  row); the label column then takes the rest and the value its width. */
    subtitle: String? = null,
) {
    // #EXP-2549: a settings search draws only the matching rows.
    if (!settingsRowShown(label, subtitle)) return
    val contentAlpha = if (enabled) TextEmphasis.Primary else TextEmphasis.Quaternary
    Row(
        modifier = modifier
            .fillMaxWidth()
            .then(if (onClick != null) Modifier.clickable(enabled = enabled, onClick = onClick) else Modifier)
            .padding(horizontal = 16.dp, vertical = 12.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        // EXP-697: the LABEL keeps its width and the VALUE takes the rest.
        // The other way round (a weighted label next to an unweighted value)
        // measures the value first at full width, so a long picked name — an
        // action's, say — squeezed the label down to a wrapped column of
        // single letters.
        if (subtitle != null) {
            // #EXP-2524: a two-line label (title + subtitle) wraps instead.
            Column(Modifier.weight(1f)) {
                Text(
                    label,
                    style = MaterialTheme.typography.bodyLarge,
                    color = MaterialTheme.colorScheme.onSurface.copy(alpha = contentAlpha),
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
                Text(
                    subtitle,
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurface.copy(
                        alpha = if (enabled) TextEmphasis.Tertiary else TextEmphasis.Quaternary,
                    ),
                )
            }
        } else {
            Text(
                label,
                style = MaterialTheme.typography.bodyLarge,
                color = MaterialTheme.colorScheme.onSurface.copy(alpha = contentAlpha),
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
            RowLabelHint(labelHint)
        }
        // The picked option's own glyph, right before its name: both sit at
        // the END of the weighted rest of the row (iOS/web), never against the
        // label.
        Row(
            modifier = (if (subtitle != null) Modifier else Modifier.weight(1f)).padding(start = 8.dp),
            horizontalArrangement = Arrangement.End,
            verticalAlignment = Alignment.CenterVertically,
        ) {
            if (valueAgent != null) {
                Icon(
                    agentIconPainter(valueAgent),
                    contentDescription = null,
                    modifier = Modifier.padding(end = 6.dp).size(16.dp),
                    tint = agentIconTint(
                        valueAgent,
                        MaterialTheme.colorScheme.onSurface.copy(
                            alpha = if (enabled) TextEmphasis.Secondary else TextEmphasis.Quaternary,
                        ),
                    ),
                )
            } else if (valueIcon != null) {
                Icon(
                    valueIcon,
                    contentDescription = null,
                    modifier = Modifier.padding(end = 6.dp).size(16.dp),
                    tint = MaterialTheme.colorScheme.onSurface.copy(
                        alpha = if (enabled) TextEmphasis.Secondary else TextEmphasis.Quaternary,
                    ),
                )
            }
            Text(
                value,
                style = MaterialTheme.typography.bodyMedium,
                fontFamily = if (valueMono) com.exponential.app.ui.theme.ExpMono else null,
                color = MaterialTheme.colorScheme.onSurface.copy(
                    alpha = if (enabled) TextEmphasis.Secondary else TextEmphasis.Quaternary,
                ),
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
                textAlign = TextAlign.End,
                modifier = Modifier.weight(1f, fill = false),
            )
        }
        if (onClick != null) {
            Icon(
                ExpIcons.uiChevronRight,
                contentDescription = null,
                modifier = Modifier.size(20.dp),
                tint = MaterialTheme.colorScheme.onSurface.copy(
                    alpha = if (enabled) TextEmphasis.Tertiary else TextEmphasis.Quaternary,
                ),
            )
        }
    }
}

// EXP-615: the loose agent pill strip is gone — every surface now renders ONE
// segmented capsule via [AgentSegmentedTabs] (LaunchOptionsSection.kt).

@Composable
internal fun SwitchRow(
    title: String,
    checked: Boolean,
    onCheckedChange: (Boolean) -> Unit,
    enabled: Boolean = true,
    modifier: Modifier = Modifier,
    /** NEW-57: the caption under the title (Meeting mode's who): smaller, muted, second line. */
    description: String? = null,
    /** VAPP-178: a muted word after the title (the Data form's `optional`). */
    labelHint: String? = null,
    /** #EXP-2231: a tag right after the title (the Sandbox row's
     *  `Sandbox unavailable`). */
    titleTrailing: (@Composable () -> Unit)? = null,
) {
    // #EXP-2549: a settings search draws only the matching rows.
    if (!settingsRowShown(title, description)) return
    Row(
        modifier = modifier
            .fillMaxWidth()
            // EXP-698: the ROW is the tap target, exactly like [PickerRow] —
            // which is what lets the Switch drop its own 48dp enforcement and
            // the row keep the group's 16/12 rhythm. `onCheckedChange = null`
            // makes the Switch a pure indicator (M3 then applies neither
            // `toggleable` nor `minimumInteractiveComponentSize` to it), so
            // TalkBack reads ONE switch control here, not a row plus a switch.
            .toggleable(
                value = checked,
                enabled = enabled,
                role = Role.Switch,
                onValueChange = onCheckedChange,
            )
            .padding(horizontal = 16.dp, vertical = 12.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Column(Modifier.weight(1f).padding(end = if (description != null) 12.dp else 0.dp)) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Text(
                    title,
                    style = MaterialTheme.typography.bodyLarge,
                    color = MaterialTheme.colorScheme.onSurface.copy(
                        alpha = if (enabled) TextEmphasis.Primary else TextEmphasis.Quaternary,
                    ),
                )
                RowLabelHint(labelHint)
                if (titleTrailing != null) {
                    Spacer(Modifier.width(8.dp))
                    titleTrailing()
                }
            }
            if (description != null) {
                Text(
                    description,
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurface.copy(
                        alpha = if (enabled) TextEmphasis.Secondary else TextEmphasis.Quaternary,
                    ),
                )
            }
        }
        GlassSwitch(checked = checked, onCheckedChange = null, enabled = enabled)
    }
}

/** VAPP-178: the muted word after a form row's label (`optional`). */
@Composable
private fun RowLabelHint(hint: String?) {
    if (hint == null) return
    Text(
        hint,
        style = MaterialTheme.typography.bodySmall,
        color = MaterialTheme.colorScheme.onSurface.copy(alpha = TextEmphasis.Tertiary),
        maxLines = 1,
        modifier = Modifier.padding(start = 6.dp),
    )
}

/** The slot a [GlassSwitch] fills: a settings row's full size, a menu row's,
 *  or a 28dp pill's (the M3 switch scaled into it). [Compact] is the eUI
 *  `Switch size=compact` (28×16, a 12dp thumb), drawn, not scaled: the
 *  in-row switch a trigger row carries on every platform. */
enum class GlassSwitchSize(internal val scale: Float, internal val width: Int, internal val height: Int) {
    Row(1f, 52, 32),
    Menu(0.8f, 44, 26),
    Pill(0.7f, 36, 22),
    Compact(1f, 28, 16),
}

/**
 * THE switch: every toggle in the app draws this, never a raw M3 `Switch`
 * ([glassSwitchColors] + [SwitchThumb]). [onCheckedChange] null = a pure
 * indicator inside a row or pill that is itself the toggleable target.
 */
@Composable
fun GlassSwitch(
    checked: Boolean,
    onCheckedChange: ((Boolean) -> Unit)?,
    modifier: Modifier = Modifier,
    enabled: Boolean = true,
    size: GlassSwitchSize = GlassSwitchSize.Row,
) {
    if (size == GlassSwitchSize.Compact) {
        DrawnSwitch(
            checked = checked,
            onCheckedChange = onCheckedChange,
            modifier = modifier,
            enabled = enabled,
            colors = AppSwitchColors,
            trackWidth = size.width.dp,
            trackHeight = size.height.dp,
            thumbSize = 12.dp,
        )
        return
    }
    if (size == GlassSwitchSize.Row) {
        Switch(
            checked = checked,
            onCheckedChange = onCheckedChange,
            enabled = enabled,
            colors = glassSwitchColors(),
            thumbContent = SwitchThumb,
            modifier = modifier,
        )
        return
    }
    Box(
        modifier = modifier.size(width = size.width.dp, height = size.height.dp),
        contentAlignment = Alignment.Center,
    ) {
        Switch(
            checked = checked,
            onCheckedChange = onCheckedChange,
            enabled = enabled,
            colors = glassSwitchColors(),
            thumbContent = SwitchThumb,
            modifier = Modifier.requiredSize(width = 52.dp, height = 32.dp).scale(size.scale),
        )
    }
}

/**
 * THE toggle chrome (EXP-698). M3's default unchecked switch is a hollow
 * outlined capsule with a 16dp knob rattling inside it — on the app's dark
 * glass that reads as "broken", not as "off". Off is the shared active fill
 * with a white knob and NO border; on is the primary track with a
 * primary-foreground knob. Every `Switch` in the app takes these. The
 * palette is the SDK drawn switch's ([AppSwitchColors], SLOP-18 / VAPP-89),
 * mapped onto M3's slots; the M3 geometry stays.
 */
@Composable
fun glassSwitchColors(): SwitchColors = AppSwitchColors.let { c ->
    SwitchDefaults.colors(
        checkedThumbColor = c.thumbOn,
        checkedTrackColor = c.trackOn,
        checkedBorderColor = Color.Transparent,
        checkedIconColor = Color.Transparent,
        uncheckedThumbColor = c.thumb,
        uncheckedTrackColor = c.trackOff,
        uncheckedBorderColor = Color.Transparent,
        uncheckedIconColor = Color.Transparent,
        disabledCheckedThumbColor = c.thumbOnDisabled,
        disabledCheckedTrackColor = c.trackOnDisabled,
        disabledCheckedBorderColor = Color.Transparent,
        disabledUncheckedThumbColor = c.thumbDisabled,
        disabledUncheckedTrackColor = c.trackOffDisabled,
        disabledUncheckedBorderColor = Color.Transparent,
    )
}

/**
 * A blank 24dp thumb slot. M3 shrinks an unchecked thumb to 16dp unless the
 * caller fills the icon slot, so the OFF knob came out visibly smaller than
 * the ON one; an empty box at [SwitchDefaults.IconSize] keeps ONE knob size
 * across both states (the icon color above is transparent, so nothing paints).
 */
val SwitchThumb: @Composable () -> Unit = {
    Spacer(Modifier.size(SwitchDefaults.IconSize))
}

// ── Agent launch-option vocabulary (shared by the start + settings sheets) ──

/** Sentinel-free UI state: an empty effort means "CLI default" (omit --effort). */
internal const val CLI_DEFAULT_EFFORT = ""

/**
 * The retired "CLI default" model sentinel. Every model is explicit now (no
 * picker offers it); it only survives as the label a stray blank reads as.
 */
internal const val CLI_DEFAULT_MODEL = ""

internal const val DEFAULT_AGENT = "claude"

internal fun modelValuesFor(agent: String): List<String> = when (agent) {
    "codex" -> DomainContract.codexModelValues
    // #EXP-2746: a phone's on-device models (phone-runner.json).
    "local" -> DomainContract.localModelValues
    else -> DomainContract.codingModelValues
}

internal fun effortValuesFor(agent: String): List<String> = when (agent) {
    "codex" -> DomainContract.codexEffortValues
    // #EXP-2746: the local agent has no effort.
    "local" -> emptyList()
    else -> DomainContract.codingEffortValues
}

/**
 * THE model vocabulary of every model pick (launch, computer use, the session's `/model`): the agent's own models, contract
 * order. No "Default" / "CLI default" entry: every model is explicit.
 */
internal fun modelOptionsFor(agent: String): List<String> = modelValuesFor(agent)

/** The contract work-model default (`deviceAgentDefaults.model` / `codexModel`). */
internal fun defaultModelFor(agent: String): String = when (agent) {
    "codex" -> DomainContract.deviceAgentDefaultsCodexModel
    // #EXP-2746: the first local model (the launch composer seeds the
    // phone's active one, `LocalLaunch.seedModel`).
    "local" -> DomainContract.localModelValues.first()
    else -> DomainContract.deviceAgentDefaultsModel
}

/** A stored model clamped to [agent]'s vocabulary, else [fallback]. */
internal fun seedModel(stored: String?, agent: String, fallback: String): String =
    stored?.takeIf { it in modelValuesFor(agent) } ?: fallback

/**
 * EXP-1005: auto-rotating accounts is a claude-only device setting (codex
 * keeps one login per session by contract) — web
 * `agentSupportsAccountRotation`, iOS `LaunchVocabulary.supportsAccountRotation`.
 */
internal fun supportsAccountRotation(agent: String): Boolean = agent == DEFAULT_AGENT

/**
 * EXP-1236: the Computer use model vocabulary = THE claude model list. A
 * DEVICE-level pick beside the Computer use switch: the setting always holds
 * a value.
 */
internal fun computerUseModelOptions(): List<String> = modelOptionsFor(DEFAULT_AGENT)

internal const val COMPUTER_USE_MODEL_LABEL = "Computer use model"

/**
 * The stored `launchDefaults.computerUseModel` as the picker's draft: a
 * contract alias as itself, anything else (absent, an older row, a future
 * model this build cannot name) the contract default.
 */
internal fun seedComputerUseModel(stored: String?): String =
    seedModel(stored, DEFAULT_AGENT, DomainContract.deviceComputerUseDefaultsModel)

/**
 * THE model picker row: [agent]'s whole model list (all three claude models /
 * the codex models), no default entry. Every settings-sheet model row (Model,
 * Chat model, Subagent model, Computer use model) is this one composable.
 */
@Composable
internal fun ModelPickerRow(
    label: String,
    agent: String,
    value: String,
    onSelect: (String) -> Unit,
    enabled: Boolean = true,
) {
    // EXP-1345: THE model picker (the composer pills ride it too).
    com.exponential.app.ui.components.picker.ModelPicker(
        options = modelOptionsFor(agent).map { com.exponential.app.ui.components.picker.ModelPickerOption(it, modelLabel(it)) },
        value = value,
        onChange = onSelect,
        title = label,
        enabled = enabled,
    ) { open ->
        PickerValueRow(label = label, value = modelLabel(value), enabled = enabled, onClick = open)
    }
}

/**
 * #EXP-2524: THE model picker row over an explicit option list (the genUI
 * model and its fallback, `GenuiModel.view`): the same picker and trigger
 * row as the agent form above, its options carrying disabled + description;
 * [subtitle] = the trigger row's muted second line.
 */
@Composable
internal fun ModelPickerRow(
    label: String,
    options: List<com.exponential.app.ui.components.picker.ModelPickerOption>,
    value: String,
    onSelect: (String) -> Unit,
    enabled: Boolean = true,
    subtitle: String? = null,
) {
    com.exponential.app.ui.components.picker.ModelPicker(
        options = options,
        value = value,
        onChange = onSelect,
        title = label,
        enabled = enabled,
    ) { open ->
        PickerValueRow(
            label = label,
            value = options.firstOrNull { it.value == value }?.label ?: value,
            enabled = enabled,
            onClick = open,
            subtitle = subtitle,
        )
    }
}

/**
 * NEW-59: the Work screen row under the Computer use model row (only while
 * computer use is on): THE [PickerRow], its options
 * `WorkScreen.options(displays, value, spaceOffered)` (`work-screen.json`);
 * [value] = the stored display id (#FEED-161) or #EXP-1514 the agent space's
 * value, null = Auto. [spaceOffered] = `WorkScreen.spaceOffered(doctor)`.
 */
@Composable
internal fun WorkScreenPickerRow(
    displays: List<com.exponential.app.domain.WorkScreenDisplay>?,
    value: String?,
    onSelect: (String?) -> Unit,
    enabled: Boolean = true,
    spaceOffered: Boolean = false,
) {
    val options = com.exponential.app.domain.WorkScreen.options(displays, value, spaceOffered)
    // #FEED-164: the contract's picker keys (no display id can read as Auto
    // or, #EXP-1514, as the agent space).
    val key: (String?) -> String = com.exponential.app.domain.WorkScreen::pickerKey
    val labels = options.associate { key(it.value) to it.label }
    // picker-presentation.json N-14 (2): inside the sheet the picker opens
    // inline and its rows go directly UNDER the trigger, so the tagged
    // wrapper stacks them (a Box drew them over the row).
    androidx.compose.foundation.layout.Column(
        modifier = Modifier.testTag(com.exponential.app.domain.WorkScreen.ROW_TEST_ID),
    ) {
        PickerRow(
            label = com.exponential.app.domain.WorkScreen.Copy.ROW,
            value = labels[key(value)] ?: com.exponential.app.domain.WorkScreen.Copy.AUTO,
            options = options.map { key(it.value) },
            selected = key(value),
            optionLabel = { labels[it] ?: it },
            onSelect = { picked -> onSelect(com.exponential.app.domain.WorkScreen.pickedId(picked)) },
            enabled = enabled,
        )
    }
}


internal fun agentLabel(value: String): String = when (value) {
    "claude" -> "Claude Code"
    "codex" -> "Codex"
    // #EXP-2746: a phone's on-device agent (phone-runner.json `agentLabel`).
    "local" -> com.exponential.app.domain.LocalLaunch.AGENT_LABEL
    else -> value
}

/**
 * Brand marks derived from the desktop IDE's SVG icons (EXP-208).
 * EXP-849: only the agents we ship have a mark — a historical `pi` row, or any
 * agent id this build does not know, gets the NEUTRAL concept glyph rather
 * than silently wearing claude's — the `settings-agents` concept, the same
 * neutral-glyph rule the desktop falls back to.
 *
 * Pair every `Icon(agentIconPainter(x))` with `tint = agentIconTint(x, …)`:
 * EXP-877 gave claude's drawable its own brand orange (the fill the web, iOS
 * and the IDE draw), so it must NOT take the content colour.
 */
@Composable
internal fun agentIconPainter(value: String): Painter = when (value) {
    "claude" -> painterResource(R.drawable.ic_agent_claude)
    "codex" -> painterResource(R.drawable.ic_agent_codex)
    else -> rememberVectorPainter(ExpIcons.settingsAgents)
}

/**
 * The tint for [agentIconPainter]'s glyph: claude's mark keeps its own brand
 * orange (`Color.Unspecified` = draw the drawable as authored); every other
 * mark takes [fallback], the content colour by default.
 */
@Composable
internal fun agentIconTint(value: String, fallback: Color = LocalContentColor.current): Color =
    if (value == "claude") Color.Unspecified else fallback

internal fun modelLabel(value: String): String = when (value) {
    CLI_DEFAULT_MODEL -> "CLI default"
    "gpt-6.3-astra" -> "GPT-6.3 Astra"
    "gpt-6.2-sol" -> "GPT-6.2 Sol"
    "gpt-6.2-astra" -> "GPT-6.2 Astra"
    "gpt-6.1-terra" -> "GPT-6.1 Terra"
    "gpt-6.1-sol" -> "GPT-6.1 Sol"
    "gpt-6-astra" -> "GPT-6 Astra"
    "gpt-6-sol" -> "GPT-6 Sol"
    "gpt-6-luna" -> "GPT-6 Luna"
    "gpt-5.6-terra" -> "GPT-5.6 Terra"
    "gpt-5.6-luna" -> "GPT-5.6 Luna"
    "grok-4.5" -> "Grok 4.5"
    // #EXP-2746: a phone's on-device model by phone-runner.json `modelLabels`.
    else -> com.exponential.app.domain.LocalLaunch.modelLabel(value) ?: value.replaceFirstChar { it.uppercaseChar() }
}

internal fun effortLabel(value: String): String = when (value) {
    CLI_DEFAULT_EFFORT -> "CLI default"
    "xhigh" -> "XHigh"
    else -> value.replaceFirstChar { it.uppercaseChar() }
}
