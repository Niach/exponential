package com.exponential.app.domain

// #EXP-2668: the composer's CONTEXT ROW under the card (team · device ·
// account), a 1:1 port of `packages/domain-contract/src/composer-context-row.ts`
// (iOS `ComposerContextRow.swift`, desktop `domain::composer_context_row`),
// locked by `fixtures/composer-context-row.json` (`ComposerContextRowTest`),
// whose `$comment` holds the rules. Every value is THE genUI Select, subtle;
// a `read` value is the same Select `readOnly`.

object ComposerContextRow {
    /** The row's left value. */
    enum class Start(val wire: String) { Teams("teams"), TeamRead("team-read") }

    enum class Device(val wire: String) { Pick("pick"), Move("move"), Read("read") }

    enum class Account(val wire: String) { Pick("pick"), Switch("switch"), Read("read") }

    enum class Surface(val wire: String) { Launch("launch"), Session("session"), Agent("agent") }

    /** Launch: composer-home.json `agentRow`'s pick. */
    enum class Recipient(val wire: String) { Temporary("temporary"), Assistant("assistant"), Agent("agent") }

    data class Input(
        val surface: Surface,
        val recipient: Recipient? = null,
        /** The viewer is in several teams. */
        val multiTeam: Boolean = false,
        /** session / agent: composer-menu.json's `assistant` condition. */
        val teamsPick: Boolean = false,
        /** session: an app editor's composer. */
        val editor: Boolean = false,
        /** session: the session (an editor: its root) is live. */
        val live: Boolean = false,
        val canSteer: Boolean = false,
        val deviceOnline: Boolean = false,
        /** #EXP-2746 (phone-runner.json): the picked (launch) or session
         *  device is a phone running its `local` agent: no login, so no
         *  account value. */
        val local: Boolean = false,
    )

    /** [account] null = no account value at all (no value, no placeholder). */
    data class Row(val start: Start?, val device: Device, val account: Account?)

    const val COPY_TEAM_TITLE = "Team"
    const val COPY_DEVICE_TITLE = "Device"
    const val COPY_ACCOUNT_TITLE = "Account"
    const val COPY_NO_DEVICE = "No device"
    const val COPY_CHOOSE_DEVICE = "Choose device"
    const val COPY_CHOOSE_ACCOUNT = "Choose account"
    /** #EXP-2772: a session's design system, read-only (`<title>: <name> v<n>`). */
    const val COPY_DESIGN_TITLE = "Design system"

    /** The popup's search shows past this many options. */
    const val SEARCH_FROM = 8

    const val TEST_ID_ROW = "composer-context-row"
    const val TEST_ID_START = "composer-context-start"
    const val TEST_ID_DEVICE = "composer-context-device"
    const val TEST_ID_ACCOUNT = "composer-context-account"
    const val TEST_ID_DESIGN = "composer-context-design"

    /** Phones: a value's hit box (its look stays the subtle trigger's). */
    const val TOUCH_TARGET = 44

    fun contextRow(input: Input): Row {
        val row = baseContextRow(input)
        return if (input.local) row.copy(account = null) else row
    }

    /** #EXP-2746: a device running [agent] has no account value when it is a
     *  phone's `local` agent (the [Input.local] of a launch or a session). */
    fun isLocal(agent: String?): Boolean = LocalLaunch.isLocalAgent(agent)

    private fun baseContextRow(input: Input): Row {
        val multi = input.multiTeam
        val steer = input.canSteer && input.deviceOnline
        if (input.surface == Surface.Launch) {
            return when (input.recipient ?: Recipient.Temporary) {
                Recipient.Temporary -> Row(if (multi) Start.Teams else null, Device.Pick, Account.Pick)
                Recipient.Assistant -> Row(if (multi) Start.Teams else null, Device.Read, Account.Read)
                Recipient.Agent -> Row(Start.TeamRead, Device.Read, Account.Read)
            }
        }
        // #EXP-2763: an existing chat never picks teams (only a NEW chat does).
        val start: Start? = null
        if (input.surface == Surface.Agent) return Row(start, Device.Read, if (steer) Account.Switch else Account.Read)
        if (input.editor) {
            return if (input.live) Row(start, Device.Read, Account.Switch) else Row(start, Device.Pick, Account.Pick)
        }
        val live = input.live && steer
        return Row(start, if (live) Device.Move else Device.Read, if (live) Account.Switch else Account.Read)
    }
}
