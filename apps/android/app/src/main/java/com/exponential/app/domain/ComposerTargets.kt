package com.exponential.app.domain

/**
 * #EXP-2974 (new-composer.json `$comment`): who the New composer writes to,
 * as pure state. WHAT IS LIT IS WHAT SEND USES: [resolve] draws the row off
 * the pick, [sendTo] names the only target a send may reach (or none), and
 * [settle] holds the two rules the fixture states in words: the shown
 * default becomes the pick once the draft has content and the lists are in,
 * a play button's device the moment it resolves.
 */
object ComposerTargets {

    data class Pick(
        /** The picked tab; null = nothing picked (the default shows). */
        val tab: String? = null,
        /** The target's last known name (composer-draft.json `tabName`). */
        val name: String? = null,
        /** A play button that named no device: its device is on its way. */
        val seeking: Boolean = false,
        /** The default became the pick by itself; a late restored draft still wins. */
        val auto: Boolean = false,
        /** #EXP-2782: picked by a person or an opener and not seen on this
         *  server yet: another server's target moves the composer there. A
         *  target once seen here, or restored, never does. */
        val follow: Boolean = false,
    )

    /** What the clients' lists hold now. */
    data class Lists(
        val agents: List<NewComposer.TabsAgent>,
        val me: String?,
        /** Every listed device of this server. */
        val devices: List<NewComposer.TabsDevice>,
        val agentsLoaded: Boolean,
        val devicesLoaded: Boolean,
        /** The server has no relay: no device can ever be started. */
        val steeringOff: Boolean = false,
        /** The device a launch that names none starts on. */
        val launchDeviceId: String? = null,
        /** The other signed-in servers' targets (never picked by default). */
        val otherAgents: List<NewComposer.TabsAgent> = emptyList(),
        val otherDevices: List<NewComposer.TabsDevice> = emptyList(),
    ) {
        /** Whether [target] is this server's own row. */
        fun holds(target: NewComposer.Target): Boolean = when (target.kind) {
            NewComposer.TabKind.Issue -> true
            NewComposer.TabKind.Agent -> agents.any { it.id == target.id }
            NewComposer.TabKind.Device -> devices.any { it.id == target.id }
        }
    }

    /** The pick an opener starts with: its tab, else its device's, else (a
     *  subject to start on) the device still to be found. */
    fun opened(tab: String?, deviceId: String?, hasSubject: Boolean): Pick {
        val seeded = tab?.takeIf { NewComposer.target(it) != null } ?: deviceId?.takeIf { it.isNotEmpty() }?.let(NewComposer::deviceTab)
        return Pick(tab = seeded, seeking = seeded == null && hasSubject, follow = seeded != null)
    }

    /** A person's pick. */
    fun select(value: String, name: String?): Pick = Pick(tab = value, name = name, follow = true)

    /** A saved draft's tab: an opener's or a person's pick outranks it. */
    fun restore(pick: Pick, tab: String?, name: String?): Pick = when {
        tab == null || pick.seeking || (pick.tab != null && !pick.auto) -> pick
        else -> Pick(tab = tab, name = name)
    }

    fun resolve(pick: Pick, lists: Lists): NewComposer.Tabs {
        fun tabs(picked: String?, agents: List<NewComposer.TabsAgent>, devices: List<NewComposer.TabsDevice>) = NewComposer.tabs(
            agents = agents,
            me = lists.me,
            devices = devices,
            picked = picked,
            pickedName = pick.name,
            agentsLoaded = lists.agentsLoaded,
            devicesLoaded = lists.devicesLoaded,
        )
        val seeked = lists.launchDeviceId?.takeIf { pick.tab == null && pick.seeking }?.let(NewComposer::deviceTab)
        // The default is always this server's, never another one's first agent.
        val picked = pick.tab?.takeIf { NewComposer.target(it) != null } ?: seeked ?: tabs(null, lists.agents, lists.devices).selected
        // One device on two servers is ONE tab, this server's.
        val here = lists.devices.map { it.id }.toSet()
        // The pick, once this server's, is never answered by another one's row.
        fun other(value: String) = pick.follow || value != pick.tab
        val shown = tabs(
            picked,
            lists.agents + lists.otherAgents.filter { other(NewComposer.agentTab(it.id)) },
            lists.devices + lists.otherDevices.filter { it.id !in here && other(NewComposer.deviceTab(it.id)) }.distinctBy { it.id },
        )
        return if (waiting(pick, lists)) shown.copy(state = NewComposer.TargetState.Loading, notice = null) else shown
    }

    /** A play button's device may still come: nothing goes to the default. */
    private fun waiting(pick: Pick, lists: Lists): Boolean =
        pick.tab == null && pick.seeking && !lists.steeringOff &&
            (!lists.devicesLoaded || (lists.launchDeviceId == null && !lists.agentsLoaded))

    /** The pick after the lists or the draft moved. */
    fun settle(pick: Pick, lists: Lists, hasContent: Boolean): Pick {
        val shown = resolve(pick, lists)
        val label = shown.selectedTab.label
        if (pick.tab == null) {
            if (waiting(pick, lists)) return pick
            if (pick.seeking && !lists.steeringOff) return Pick(tab = shown.selected, name = label)
            if (hasContent && lists.agentsLoaded) return Pick(tab = shown.selected, name = label, auto = true)
            return pick
        }
        val name = if (shown.state == NewComposer.TargetState.Ready) label else pick.name
        val here = NewComposer.target(pick.tab)?.let(lists::holds) == true
        return pick.copy(name = name, follow = pick.follow && !here)
    }

    /** The one target a chat send may reach; null = nowhere (Issue, a target
     *  that is loading or gone, another server's). */
    fun sendTo(pick: Pick, lists: Lists): NewComposer.Target? {
        val shown = resolve(pick, lists)
        if (shown.state != NewComposer.TargetState.Ready) return null
        return NewComposer.target(shown.selected)?.takeIf { it.kind != NewComposer.TabKind.Issue && lists.holds(it) }
    }
}
