package com.exponential.app.domain

import com.exponential.app.data.api.DeviceOwner
import com.exponential.app.data.api.SteerDevice
import com.exponential.app.ui.agent.ComposerSubject
import com.exponential.app.ui.agent.LaunchDraft
import com.exponential.app.ui.agent.launchSendInput
import com.exponential.app.ui.components.accountOptionsFor
import com.exponential.app.ui.components.agentLabel
import com.exponential.app.ui.components.agentSeed
import com.exponential.app.ui.components.availableAgentsFor
import com.exponential.app.ui.components.defaultAgentFor
import com.exponential.app.ui.components.effortValuesFor
import com.exponential.app.ui.components.modelLabel
import com.exponential.app.ui.components.modelOptionsFor
import java.io.File
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/** #EXP-2746: the launch composer on a phone (phone-runner.json, composer-menu.json). */
class LocalLaunchTest {
    private val fixture: JsonObject = run {
        val path = System.getProperty("exponential.phoneRunner.fixture")
            ?: error("exponential.phoneRunner.fixture is not set (app/build.gradle.kts)")
        Json.parseToJsonElement(File(path).readText()).jsonObject
    }

    private fun item(id: String, state: String, active: Boolean? = null) =
        DeviceModels.Item(id = id, kind = "llm", role = "llm", name = id, bytes = 1, state = state, active = active)

    private fun report(vararg items: DeviceModels.Item) = DeviceModels.Report(dir = "/m", items = items.toList())

    private fun phone(agents: List<String>? = listOf("local"), models: DeviceModels.Report? = null) =
        SteerDevice(deviceId = "phone-1", deviceLabel = "Pixel", kind = "phone", agents = agents, caps = listOf("local-model"), models = models)

    @Test
    fun theLabelsAreTheFixtures() {
        assertEquals(fixture.getValue("agentLabel").jsonPrimitive.content, LocalLaunch.AGENT_LABEL)
        val labels = fixture.getValue("modelLabels").jsonObject.mapValues { it.value.jsonPrimitive.content }
        assertEquals(labels, LocalLaunch.MODEL_LABELS)
        assertEquals(DomainContract.localModelValues.toSet(), labels.keys)
        assertEquals("local", LocalLaunch.AGENT)
        assertEquals("On-device", agentLabel("local"))
        assertEquals("Qwen 3.5 2B", modelLabel("qwen3.5-2b"))
        assertEquals("Opus", modelLabel("opus"))
    }

    @Test
    fun aPhoneRunsOnlyTheLocalAgent() {
        assertEquals(listOf("local"), phone().runnableAgents)
        assertEquals(listOf("local"), phone(listOf("claude", "local")).runnableAgents)
        assertTrue(phone().hasRunnableAgent)
        // No model downloaded = no agent; an old row never falls back to claude.
        assertEquals(emptyList<String>(), phone(emptyList()).runnableAgents)
        assertEquals(emptyList<String>(), phone(null).runnableAgents)
        assertFalse(phone(emptyList()).hasRunnableAgent)
        assertFalse(phone().agentNotReady("local"))
        assertTrue(phone(emptyList()).agentNotReady("local"))
        assertEquals(listOf("local"), availableAgentsFor(phone()))
        assertEquals("local", defaultAgentFor(phone()))
    }

    @Test
    fun desktopsAndServersAreUnchanged() {
        val desktop = SteerDevice(deviceId = "d", kind = "desktop", agents = listOf("claude", "codex", "local"))
        assertEquals(listOf("claude", "codex"), desktop.runnableAgents)
        assertEquals(listOf("claude"), SteerDevice(deviceId = "d", agents = null).runnableAgents)
        assertEquals(emptyList<String>(), SteerDevice(deviceId = "d", agents = emptyList()).runnableAgents)
        assertEquals(listOf("codex"), SteerDevice(deviceId = "s", kind = "server", agents = listOf("codex", "local")).runnableAgents)
        assertFalse(desktop.isPhone)
        // A desktop never runs the local agent.
        assertTrue(desktop.agentNotReady("local"))
    }

    @Test
    fun theModelRowListsTheLocalModelsDisabledUntilInstalled() {
        val models = report(
            item("llm.qwen3.5-0.8b", "installed"),
            item("llm.qwen3.5-2b", "downloading"),
            item("voice.whisper", "installed"),
        )
        assertEquals(
            listOf(
                LocalLaunch.ModelChoice("qwen3.5-2b", "Qwen 3.5 2B", disabled = true),
                LocalLaunch.ModelChoice("qwen3.5-0.8b", "Qwen 3.5 0.8B", disabled = false),
            ),
            LocalLaunch.modelChoices(models),
        )
        assertTrue(LocalLaunch.modelChoices(null).all { it.disabled })
        assertEquals(DomainContract.localModelValues, modelOptionsFor("local"))
        assertEquals(emptyList<String>(), effortValuesFor("local"))
    }

    @Test
    fun theLaunchStartsOnTheActiveModel() {
        val both = report(item("llm.qwen3.5-2b", "installed"), item("llm.qwen3.5-0.8b", "installed", active = true))
        assertEquals(listOf("qwen3.5-2b", "qwen3.5-0.8b"), LocalLaunch.installedModels(both))
        assertEquals("qwen3.5-0.8b", LocalLaunch.activeModel(both))
        // None active = the first installed; none installed = the first localModel.
        assertEquals("qwen3.5-0.8b", LocalLaunch.activeModel(report(item("llm.qwen3.5-2b", "failed"), item("llm.qwen3.5-0.8b", "installed"))))
        assertNull(LocalLaunch.activeModel(null))
        assertEquals("qwen3.5-2b", LocalLaunch.seedModel(null))
        val seed = agentSeed(phone(models = both), "local")
        assertEquals("qwen3.5-0.8b", seed.model)
        assertEquals("", seed.effort)
    }

    @Test
    fun aPhoneHasNoLogins() {
        assertEquals(emptyList<AccountOption>(), accountOptionsFor(phone(), availableAgentsFor(phone())))
    }

    private val launchConditions = ComposerMenuConditions(
        temporary = true,
        device = true,
        account = true,
        model = true,
        repositories = true,
        mcp = true,
        mcpPick = true,
        skills = true,
        computerUse = true,
        computerUsePick = true,
        prompts = true,
    )

    private fun rowIds(agent: String) = LocalLaunch.layout(
        ComposerMenu.composerMenuLayout(ComposerMenuSurface.Launch, LocalLaunch.conditions(launchConditions, agent)),
        agent,
    ).map { (it as? ComposerMenuEntry.Row)?.id?.wire ?: "-" }

    @Test
    fun theLocalAgentDropsTheWorkRows() {
        assertEquals(
            listOf("add-file", "implement-issue", "prompts", "-", "model"),
            rowIds("local"),
        )
        // Every other agent keeps the full menu.
        assertEquals(
            listOf(
                "add-file", "implement-issue", "prompts", "-", "model", "repository", "-",
                "effort", "-", "mcp-servers", "skills", "computer-use",
            ),
            rowIds("claude"),
        )
    }

    private fun send(draft: LaunchDraft) = launchSendInput(
        draft = draft,
        teamId = "t",
        deviceId = "phone-1",
        text = "hi",
        attachmentIds = emptyList(),
        subject = ComposerSubject.Issues(listOf("i1", "i2")),
        repositoryId = "repo",
        computerUse = false,
        mcpServerIds = listOf("m"),
        skillIds = listOf("s"),
        scopeTeamIds = emptyList(),
    )

    @Test
    fun aPhoneSendCarriesItsModelOnly() {
        val local = send(LaunchDraft(agent = "local", model = "qwen3.5-2b", effort = "high", account = "acc"))
        assertEquals("phone-1", local.deviceId)
        assertEquals("local", local.cli)
        assertEquals("qwen3.5-2b", local.model)
        assertNull(local.repositoryId)
        assertNull(local.effort)
        assertNull(local.account)
        assertNull(local.computerUse)
        assertNull(local.mcpServerIds)
        assertNull(local.skillIds)
        assertEquals(listOf("i1", "i2"), local.issueIds)

        val claude = send(LaunchDraft(agent = "claude", model = "opus", effort = "high", account = "acc"))
        assertEquals("repo", claude.repositoryId)
        assertEquals("high", claude.effort)
        assertEquals("acc", claude.account)
        assertEquals(false, claude.computerUse)
        assertEquals(listOf("m"), claude.mcpServerIds)
        assertEquals(listOf("s"), claude.skillIds)
    }

    @Test
    fun noOtherPickerTakesAPhone() {
        val desktop = SteerDevice(deviceId = "d", deviceLabel = "Mac", agents = listOf("claude"))
        // Moving a session: a phone is never a target, nor listed.
        assertEquals(SessionDeviceMove.REASON_NO_LOGIN, SessionDeviceMove.targetReason(phone(), "t", shared = false, cli = "local"))
        assertEquals(SessionDeviceMove.REASON_NO_LOGIN, SessionDeviceMove.targetReason(phone(), "t", shared = false, cli = "claude"))
        val rows = SessionDeviceMove.rows(listOf(desktop, phone()), deviceId = "d", teamId = "t", shared = false, cli = "claude")
        assertEquals(listOf("d"), rows.map { it.id })
        // The Assistant's Runs on lists desktops only.
        assertEquals(
            listOf("d"),
            AgentSettings.runsOnDeviceIds(
                listOf(AgentSettings.RunsOnDevice("d", "desktop"), AgentSettings.RunsOnDevice("phone-1", "phone")),
                boundId = null,
                assistant = true,
            ),
        )
        // A team agent's and the Assistant's Runs on, the app slot, "Start on…":
        // no phone, except the one already bound.
        assertEquals(listOf("d"), LocalLaunch.withoutPhones(listOf(desktop, phone())).map { it.deviceId })
        assertEquals(listOf("d"), LocalLaunch.withoutPhones(listOf(desktop, phone()), keep = "d").map { it.deviceId })
        assertEquals(listOf("d", "phone-1"), LocalLaunch.withoutPhones(listOf(desktop, phone()), keep = "phone-1").map { it.deviceId })
        // A teammate's phone has no logins either.
        assertEquals(emptyList<AccountOption>(), accountOptionsFor(phone().copy(owner = DeviceOwner("u", "Ann")), listOf("local")))
    }

    @Test
    fun theNewComposerDeviceTabOnAPhoneIsTheModelAlone() {
        val fields = NewComposer.bottomRow(NewComposer.TabKind.Device).fields
        // A phone's local agent: no repository, no account (composer-context-row.json `local`).
        assertEquals(listOf("model"), com.exponential.app.ui.agent.deviceTabFields(fields, "local").map { it.id })
        // A desktop keeps the whole row.
        assertEquals(NewComposer.DEVICE_FIELDS, com.exponential.app.ui.agent.deviceTabFields(fields, "claude").map { it.id })
        // The Model Select: one row per local model (no effort), the ones the phone lacks disabled.
        val choices = LocalLaunch.modelChoices(report(item("llm.qwen3.5-0.8b", "installed")))
        val props = com.exponential.app.ui.agent.modelEffortProps(
            "local",
            choices.map { it.value },
            "qwen3.5-0.8b",
            "",
            choices.filter { it.disabled }.map { it.value }.toSet(),
        )
        val options = props.getValue("options").let { it as kotlinx.serialization.json.JsonArray }.map { it.jsonObject }
        assertEquals(listOf("qwen3.5-2b", "qwen3.5-0.8b"), options.map { it.getValue("value").jsonPrimitive.content })
        assertEquals(listOf(true, false), options.map { it["disabled"]?.jsonPrimitive?.content == "true" })
        assertEquals("qwen3.5-0.8b", props.getValue("value").jsonPrimitive.content)
    }
}
