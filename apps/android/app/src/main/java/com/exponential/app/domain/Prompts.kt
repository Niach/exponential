package com.exponential.app.domain

import at.exponential.domain.ffi.DcPrompt
import at.exponential.domain.ffi.DcPromptRequest
import at.exponential.domain.ffi.DcPromptRole
import at.exponential.domain.ffi.promptsDestructiveTool
import at.exponential.domain.ffi.promptsRender
import at.exponential.domain.ffi.promptsSpecs

/**
 * EXP-1215: the wording of every confirm and choice prompt, byte-identical ×4
 * (fixtures/prompts.json). A site renders ONE entry by its builder and hands
 * the result to `PromptAlert`, keying its handlers by [Prompts.Action.id].
 * #EXP-2493 (P5a of #EXP-2408): a thin wrapper over the Rust domain core
 * (`domain-ffi`'s `prompts_*`, which replay the fixture); this file only maps
 * the binding's `Dc…` records to the app's types.
 */
object Prompts {

    /** The contract's `roles`, in its order. */
    enum class Role(val key: String) {
        Cancel("cancel"),
        Default("default"),
        Primary("primary"),
        Destructive("destructive"),
        QuietDestructive("quietDestructive"),
    }

    /** One answer: [id] keys the site's handler, [label] is what it reads. */
    data class Action(val id: String, val label: String, val role: Role)

    /** A rendered prompt: [actions] in DISPLAY order, [focus] = an action id. */
    data class Prompt(
        val title: String,
        val body: String?,
        val actions: List<Action>,
        val focus: String,
    )

    /** One fixture entry: [copy] = every `title*`/`body*` key with its
     *  `{param}` template, [params] = the param names in fixture order. */
    data class Spec(
        val id: String,
        val copy: Map<String, String>,
        val params: List<String>,
        val actions: List<Action>,
        val focus: String,
    )

    private fun role(role: DcPromptRole): Role = when (role) {
        DcPromptRole.CANCEL -> Role.Cancel
        DcPromptRole.DEFAULT -> Role.Default
        DcPromptRole.PRIMARY -> Role.Primary
        DcPromptRole.DESTRUCTIVE -> Role.Destructive
        DcPromptRole.QUIET_DESTRUCTIVE -> Role.QuietDestructive
    }

    private fun DcPrompt.app(): Prompt = Prompt(title, body, actions.map { Action(it.id, it.label, role(it.role)) }, focus)

    private val rendered = DomainMemo<DcPromptRequest, Prompt>()

    private fun render(request: DcPromptRequest): Prompt = rendered.get(request) { promptsRender(it).app() }

    object DeleteIssue {
        fun prompt(identifier: String) = render(DcPromptRequest.DeleteIssue(identifier))
    }

    /** #EXP-1797: Delete forever, from the issue trash (owners). */
    object PurgeIssue {
        fun prompt(identifier: String) = render(DcPromptRequest.PurgeIssue(identifier))
    }

    object DeleteIssues {
        fun prompt(count: Int) = render(DcPromptRequest.DeleteIssues(count.toLong()))
    }

    object DeleteFile {
        fun prompt(filename: String) = render(DcPromptRequest.DeleteFile(filename))
    }

    object MoveIssue {
        fun prompt(identifier: String, board: String) = render(DcPromptRequest.MoveIssue(identifier, board))
    }

    object MergeIssuePr {
        fun prompt(number: Int?, issueCount: Int = 1) =
            render(DcPromptRequest.MergeIssuePr(number?.toLong(), issueCount.toLong()))
    }

    object MergeRunPr {
        fun prompt(number: Int?) = render(DcPromptRequest.MergeRunPr(number?.toLong()))
    }

    /** #EXP-1707 (merge-train.json `mergeNowPrompt`): an owner's Merge now. */
    object MergeNowPr {
        val spec get() = all.getValue("merge-now-pr")
        fun prompt(number: Int?, stack: Boolean = false) = render(DcPromptRequest.MergeNowPr(number?.toLong(), stack))
    }

    object StopRun {
        fun prompt() = render(DcPromptRequest.StopRun)
    }

    object ResumeRun {
        fun prompt(device: String?) = render(DcPromptRequest.ResumeRun(device))
    }

    object DeleteTrigger {
        fun prompt() = render(DcPromptRequest.DeleteTrigger)
    }

    object DeleteAction {
        fun prompt(name: String) = render(DcPromptRequest.DeleteAction(name))
    }

    object RemoveDevice {
        fun prompt(name: String) = render(DcPromptRequest.RemoveDevice(name))
    }

    /** FEED-149: a team OWNER drops a teammate's share of a machine from the team. */
    object RemoveDeviceShare {
        fun prompt(name: String) = render(DcPromptRequest.RemoveDeviceShare(name))
    }

    object DeleteTeam {
        fun prompt(name: String) = render(DcPromptRequest.DeleteTeam(name))
    }

    object TrashBoard {
        fun prompt(name: String) = render(DcPromptRequest.TrashBoard(name))
    }

    object DeleteLabel {
        fun prompt(name: String) = render(DcPromptRequest.DeleteLabel(name))
    }

    object RemoveMember {
        fun prompt(name: String) = render(DcPromptRequest.RemoveMember(name))
    }

    object LeaveTeam {
        fun prompt(name: String) = render(DcPromptRequest.LeaveTeam(name))
    }

    object MakeOwner {
        fun prompt(name: String) = render(DcPromptRequest.MakeOwner(name))
    }

    object MakeMember {
        fun prompt(name: String) = render(DcPromptRequest.MakeMember(name))
    }

    object RemoveRepository {
        fun prompt(fullName: String) = render(DcPromptRequest.RemoveRepository(fullName))
    }

    object UnlinkSignInMethod {
        fun prompt(provider: String) = render(DcPromptRequest.UnlinkSignInMethod(provider))
    }

    object RemovePassword {
        fun prompt() = render(DcPromptRequest.RemovePassword)
    }

    object RemovePasskey {
        fun prompt(name: String?) = render(DcPromptRequest.RemovePasskey(name))
    }

    object DeleteAccount {
        fun prompt(server: String) = render(DcPromptRequest.DeleteAccount(server))
    }

    object RemoveServer {
        fun prompt(server: String) = render(DcPromptRequest.RemoveServer(server))
    }

    /** #VAPP-238: the app Settings tab's Webhooks group, a row's Rotate secret. */
    object RotateWebhookSecret {
        fun prompt(hook: String) = render(DcPromptRequest.RotateWebhookSecret(hook))
    }

    /** #VAPP-185: Settings › MCP › Clients, a row's Revoke. */
    object RevokeMcpClient {
        fun prompt(client: String) = render(DcPromptRequest.RevokeMcpClient(client))
    }

    /** VAPP-107: a word of the tool name or of its `op` argument is
     *  destructive (the destructive consent entry's `variants`). */
    fun destructiveTool(tool: String, op: String? = null): Boolean = promptsDestructiveTool(tool, op)

    /** VAPP-91 / VAPP-107: the consent card's copy for a call: the
     *  destructive entry when it sounds destructive, else the plain one. */
    fun exponentialUiConsent(tool: String, destructive: Boolean): Prompt =
        render(DcPromptRequest.ExponentialUiConsent(tool, destructive))

    /** Every entry, keyed by its fixture id, fixture order. */
    val all: Map<String, Spec> by lazy {
        promptsSpecs().associate { spec ->
            spec.id to Spec(
                id = spec.id,
                copy = spec.copyKeys.zip(spec.copyTexts).toMap(),
                params = spec.params,
                actions = spec.actions.map { Action(it.id, it.label, role(it.role)) },
                focus = spec.focus,
            )
        }
    }
}
