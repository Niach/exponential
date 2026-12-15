package com.exponential.app.domain

/**
 * #EXP-2746 (fixtures/phone-runner.json, composer-menu.json): the launch
 * composer on a PHONE, which runs its `local` agent on an on-device model.
 * Mirrors the web (`lib/steer-devices.ts` `isLocalAgent`,
 * `launch-options-pane.tsx` `deviceModelChoices`, `use-launch-options.ts`
 * `deviceSeed`, `composer-plus-menu.tsx`) and the TS reference
 * `packages/domain-contract/src/phone-runner.ts`; `LocalLaunchTest` pins the
 * copy to the fixture.
 */
object LocalLaunch {

    /** The phone's agent (contract `localAgent`). */
    val AGENT: String = DomainContract.localAgentValues.first()

    /** phone-runner.json `agentLabel`. */
    const val AGENT_LABEL = "On-device"

    /** phone-runner.json `modelLabels`. */
    val MODEL_LABELS: Map<String, String> = mapOf(
        "qwen3.5-2b" to "Qwen 3.5 2B",
        "qwen3.5-0.8b" to "Qwen 3.5 0.8B",
    )

    /** The `devices.models` item id prefix a phone reports a local model under. */
    private const val ITEM_PREFIX = "llm."

    /** The report state of a model the phone holds. */
    private const val INSTALLED = "installed"

    fun isLocalAgent(agent: String?): Boolean = agent != null && agent in DomainContract.localAgentValues

    /** A local model's label (`modelLabels`); null for an id that is not one. */
    fun modelLabel(id: String): String? = MODEL_LABELS[id] ?: id.takeIf { it in DomainContract.localModelValues }

    /** The local models the phone's models report holds (state `installed`),
     *  by their `localModel` id, in report order (TS `installedLocalModels`). */
    fun installedModels(report: DeviceModels.Report?): List<String> =
        installedItems(report).map { it.id.removePrefix(ITEM_PREFIX) }

    /** The model a launch starts on: the active installed one, else the first
     *  installed one, else null (TS `activeLocalModel`). */
    fun activeModel(report: DeviceModels.Report?): String? {
        val installed = installedItems(report)
        return (installed.firstOrNull { it.active == true } ?: installed.firstOrNull())?.id?.removePrefix(ITEM_PREFIX)
    }

    /** The launch seed's model: the phone's active one, none = the first
     *  `localModel` (web `deviceSeed`, `defaultModelFor('local')`). */
    fun seedModel(report: DeviceModels.Report?): String =
        activeModel(report) ?: DomainContract.localModelValues.first()

    data class ModelChoice(val value: String, val label: String, val disabled: Boolean)

    /** The Model row's choices: every `localModel` by its label, disabled
     *  until the phone holds `llm.<id>` installed (web `deviceModelChoices`). */
    fun modelChoices(report: DeviceModels.Report?): List<ModelChoice> {
        val installed = installedModels(report)
        return DomainContract.localModelValues.map { id ->
            ModelChoice(id, modelLabel(id) ?: id, disabled = id !in installed)
        }
    }

    /**
     * The `+` menu's conditions for [agent]: the local agent has no login,
     * repository, MCP servers, skills or computer use (composer-menu.json
     * `$comment` #EXP-2746) and no design system (#EXP-2772, web `!local`), every other agent keeps [base] as is.
     */
    fun conditions(base: ComposerMenuConditions, agent: String): ComposerMenuConditions =
        if (!isLocalAgent(agent)) {
            base
        } else {
            base.copy(account = false, repositories = false, mcpPick = false, skills = false, computerUse = false, designSystems = false)
        }

    /**
     * The `+` menu's rows for [agent]: the local agent has no efforts, so
     * Effort binds to nothing and drops with its separators (tidied again:
     * never leading, trailing or doubled).
     */
    fun layout(layout: List<ComposerMenuEntry>, agent: String): List<ComposerMenuEntry> {
        if (!isLocalAgent(agent)) return layout
        val out = mutableListOf<ComposerMenuEntry>()
        for (entry in layout) {
            if (entry is ComposerMenuEntry.Row && entry.id == ComposerMenuRowId.Effort) continue
            if (entry == ComposerMenuEntry.Separator && (out.isEmpty() || out.last() == ComposerMenuEntry.Separator)) continue
            out += entry
        }
        while (out.lastOrNull() == ComposerMenuEntry.Separator) out.removeAt(out.lastIndex)
        return out
    }

    /** The devices a picker OTHER than the launch composer offers: never a
     *  phone (it runs only the launch composer's `local` agent), except
     *  [keep] (the device already bound, which names itself). */
    fun withoutPhones(devices: List<com.exponential.app.data.api.SteerDevice>, keep: String? = null): List<com.exponential.app.data.api.SteerDevice> =
        devices.filter { !it.isPhone || (keep != null && it.deviceId == keep) }

    private fun installedItems(report: DeviceModels.Report?): List<DeviceModels.Item> =
        report?.items.orEmpty().filter { it.id.startsWith(ITEM_PREFIX) && it.state == INSTALLED }
}
