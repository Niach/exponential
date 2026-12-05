package com.exponential.app.ui.components

import com.exponential.app.data.api.SteerDevice
import com.exponential.app.data.db.BoardEntity
import com.exponential.app.data.db.IssueEntity
import com.exponential.app.data.db.LabelEntity
import com.exponential.app.data.db.UserEntity
import com.exponential.app.domain.AccountOption
import com.exponential.app.domain.AgentHealthRules
import com.exponential.app.domain.IssuePriority
import com.exponential.app.domain.IssueStatus
import com.exponential.app.domain.LaunchDeviceRules
import com.exponential.app.domain.ResolvedIssueStatus
import com.exponential.app.domain.statusIcon
import com.exponential.app.domain.issuePriorityOrder
import com.exponential.app.ui.components.picker.AccountPickerOption
import com.exponential.app.ui.components.picker.AssigneePickerMember
import com.exponential.app.ui.components.picker.BoardPickerBoard
import com.exponential.app.ui.components.picker.DevicePickerDevice
import com.exponential.app.ui.components.picker.IssuePickerIssue
import com.exponential.app.ui.components.picker.LabelPickerLabel
import com.exponential.app.ui.components.picker.PriorityPickerOption
import com.exponential.app.ui.components.picker.StatusPickerStatus
import com.exponential.app.ui.theme.resolvedStatusColor
import com.exponential.app.ui.theme.statusColor

/**
 * EXP-1021: the app's rows as the shared picker contract's rows. The picker
 * package is the CONTRACT (the same five types on web, iOS and the IDE), so it
 * never learns about Room entities — the mapping lives here, once, and every
 * screen that picks a status/priority/assignee/board/label/issue goes through
 * it. A second copy of one of these is how the four sheets drifted apart in
 * the first place.
 */

/**
 * A resolved team status (EXP-314) as a picker row. Glyph and tint are handed
 * in RESOLVED: a started row's glyph is its position's pie clock and a builtin
 * row's colour is its semantic token, neither of which the category alone
 * carries.
 */
fun ResolvedIssueStatus.toPickerRow(): StatusPickerStatus = StatusPickerStatus(
    id = id,
    name = name,
    category = category.wire,
    colorHex = colorHex,
    iconName = iconName,
    color = resolvedStatusColor(this),
)

/** The contract's priority table in its display order (urgent → none). */
fun issuePriorityPickerOptions(): List<PriorityPickerOption> =
    issuePriorityOrder.map { PriorityPickerOption(value = it.wire, label = it.label) }

fun UserEntity.toPickerMember(): AssigneePickerMember = AssigneePickerMember(
    id = id,
    name = userDisplayName(this, id),
    email = email.takeIf { it.isNotBlank() },
    image = image,
)

fun BoardEntity.toPickerBoard(): BoardPickerBoard = BoardPickerBoard(
    id = id,
    name = name,
    // The board glyph rule lives in `BoardIconUi` ([boardIconName]); the
    // picker draws the resolved NAME and never guesses from a null.
    icon = boardIconName(icon, repositoryId),
    colorHex = color,
    teamId = teamId,
)

fun LabelEntity.toPickerLabel(): LabelPickerLabel =
    LabelPickerLabel(id = id, name = name, colorHex = color)

/**
 * An issue as a picker row, with the STATUS glyph the relations linker and the
 * duplicate picker have always drawn on it — the anchor enum's pair, exactly
 * what [StatusIcon] renders in a list row, so the sheet and the list say the
 * same thing about the same issue.
 */
fun IssueEntity.toPickerIssue(disabled: Boolean = false): IssuePickerIssue {
    val anchor = IssueStatus.fromWire(status)
    return IssuePickerIssue(
        id = id,
        identifier = identifier,
        title = title,
        disabled = disabled,
        icon = statusIcon(anchor),
        color = statusColor(anchor),
    )
}

/**
 * A machine as a device row (EXP-432: a teammate's shared server carries its
 * owner, so [deviceOptionLabel] is what a machine READS as everywhere).
 *
 * With [startGate] on (a launch), a machine that cannot take a start renders
 * DISABLED with the reason as its description — the device picker's contract
 * rule, and unreachable until the adapter fills those two in.
 * [LaunchDeviceRules] owns both the verdict and the sentence (web parity), so
 * a sheet row can never invent a third wording for "offline" or "nothing
 * signed in". A trigger's "Runs on" picker passes `startGate = false`:
 * every trigger-capable machine is equally bindable, offline or signed out,
 * because a schedule catches up when the machine comes back (EXP-615, the web
 * trigger device picker rule) — its live state belongs on the Triggers
 * tab's rows, not in the picker.
 */
fun SteerDevice.toPickerDevice(
    startGate: Boolean = true,
    /** #EXP-2369/#EXP-2473 (`devicePresence`), default = the device's own: a
     *  cloud device that is not running reads its state badge's label (never
     *  Offline) and stays pickable while a send wakes it (`pickable`); a
     *  failed one is disabled. */
    presence: com.exponential.app.domain.CloudDevice.Presence? = null,
): DevicePickerDevice {
    val p = presence ?: this.presence
    return DevicePickerDevice(
        id = deviceId,
        name = deviceOptionLabel(this),
        icon = icon,
        isServer = isServer,
        description = when {
            !startGate -> null
            p.badge != null -> p.badge.label
            !online -> "Offline"
            else -> LaunchDeviceRules.blockedCaption(this)
        },
        disabled = startGate && !(p.pickable && hasRunnableAgent),
        sandbox = com.exponential.app.domain.DeviceSandbox.badge(this),
    )
}

/**
 * One of a machine's logins (EXP-872) as an account row: the health verdict
 * rides as the badge text and the EXP-992 windows as the row's limit preview,
 * so the sheet row says exactly what the EXP-991 menu row said.
 */
fun AccountOption.toPickerAccount(): AccountPickerOption = AccountPickerOption(
    key = key,
    agent = agent,
    email = email,
    healthNote = AgentHealthRules.badgeLabel(health),
    limits = limits,
)

/** The priority a picker value names. */
fun pickedPriority(values: Set<String>): IssuePriority? =
    values.firstOrNull()?.let(IssuePriority::fromWire)

/** #EXP-1383: a synced agent definition as an assignee picker row. */
fun com.exponential.app.data.db.AgentDefinitionEntity.toPickerAgent(): com.exponential.app.ui.components.picker.AssigneePickerAgent =
    com.exponential.app.ui.components.picker.AssigneePickerAgent(
        id = id,
        name = name,
        icon = icon,
        color = color,
        sortOrder = sortOrder,
    )
