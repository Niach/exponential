package com.exponential.app.ui.agent

import com.exponential.app.data.db.AgentDefinitionEntity
import com.exponential.app.data.db.DeviceEntity
import com.exponential.app.data.db.ExponentialDatabase
import com.exponential.app.data.db.SessionEntity
import com.exponential.app.data.db.scopedQuery
import com.exponential.app.domain.ComposerMenu
import com.exponential.app.domain.SessionTree
import com.exponential.app.domain.toSteerDevice
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.SharingStarted
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.stateIn
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch

// #FEED-316 (composer-menu.json `conditions.computerUsePick`, the web
// `agentComputerUse` / `useAgentComputerUse`): a send to an AGENT carries THE
// Computer use toggle's pick, offered off the agent's own device, seeded from
// the viewer's conversation with it (none yet = off).

/** The agent's device ([deviceId]) offers computer use (`computerUse.offered`). */
internal fun agentDeviceOffersComputerUse(deviceId: String?, devices: List<DeviceEntity>, me: String?): Boolean {
    if (deviceId.isNullOrBlank()) return false
    val now = System.currentTimeMillis()
    return devices.any { it.deviceId == deviceId && it.toSteerDevice(now, me).canToggleComputerUse }
}

/** The seed: the viewer's conversation with [agent] (its synced
 *  `computer_use`); no conversation yet = off. */
internal fun agentConversationComputerUse(agent: AgentDefinitionEntity?, sessions: List<SessionEntity>, me: String?): Boolean {
    if (agent == null) return false
    val chat = SessionTree.agentChat(agent.id, agent.groupChatId, sessions.map(SessionTree::session), me) ?: return false
    return sessions.firstOrNull { it.id == chat.id }?.computerUse == true
}

/** Offered + seed of a send to [agent], off the synced devices and sessions. */
internal fun agentComputerUseFlows(
    dbFlow: Flow<ExponentialDatabase?>,
    agent: Flow<AgentDefinitionEntity?>,
    me: Flow<String?>,
): Pair<Flow<Boolean>, Flow<Boolean>> {
    val offered = combine(agent, dbFlow.scopedQuery(emptyList<DeviceEntity>()) { it.deviceDao().observeAll() }, me) { row, devices, user ->
        agentDeviceOffersComputerUse(row?.deviceId, devices, user)
    }.distinctUntilChanged()
    val seed = combine(agent, dbFlow.scopedQuery(emptyList<SessionEntity>()) { it.sessionDao().observeAll() }, me) { row, sessions, user ->
        agentConversationComputerUse(row, sessions, user)
    }.distinctUntilChanged()
    return offered to seed
}

/**
 * The toggle's state: the person's pick over the [seed]; a pick clears when
 * [resetKey] (the agent / chat) changes and once the synced seed holds it.
 */
internal class AgentComputerUsePick(
    scope: CoroutineScope,
    offered: Flow<Boolean>,
    seed: Flow<Boolean>,
    resetKey: Flow<Any?>,
) {
    private val pick = MutableStateFlow<Boolean?>(null)
    val offered: StateFlow<Boolean> = offered.stateIn(scope, SharingStarted.Eagerly, false)
    val seed: StateFlow<Boolean> = seed.stateIn(scope, SharingStarted.Eagerly, false)
    val on: StateFlow<Boolean> = combine(pick, this.seed) { picked, base -> picked ?: base }
        .stateIn(scope, SharingStarted.Eagerly, false)

    init {
        scope.launch { resetKey.distinctUntilChanged().collect { pick.value = null } }
        // A sent pick the synced row now holds is the seed again.
        scope.launch { this@AgentComputerUsePick.seed.collect { base -> pick.update { if (it == base) null else it } } }
    }

    fun set(value: Boolean) {
        pick.value = value
    }

    /** The `computerUse` key the next send carries (`computerUseSendKey`). */
    fun sendKey(): Boolean? =
        ComposerMenu.computerUseSendKey(ComposerMenu.ComputerUseSendTarget.Agent, offered.value, on.value, seed.value)
}
