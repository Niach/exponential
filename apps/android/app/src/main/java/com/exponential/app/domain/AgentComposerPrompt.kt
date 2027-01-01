package com.exponential.app.domain

/**
 * EXP-825: the composer's free text on the wire. With a subject picked it is
 * OPTIONAL additional instructions (the desktop renders it as an "Additional
 * instructions from the requester" section); with none it IS the chat prompt,
 * and for the Chat and Create action builtins the server requires it. Images
 * ride it as the steer embed format ([buildSteerImageMessage], byte-identical
 * ×4): prose, blank line, one `![image](/api/attachments/<id>)` line per
 * upload, `[Image #k]` markers in the prose, then (wave D) one
 * `[<filename>](/api/attachments/<id>)` line per non-image file. The contract caps the length
 * (`startPrompt`) and the attachments (`sessionsSend`). Mirrors iOS `AgentComposerPrompt`.
 */
object AgentComposerPrompt {

    /** The contract's `startPrompt.maxLength` (16384). */
    const val MAX_LENGTH: Int = DomainContract.startPromptMaxLength

    /** #EXP-2900: the ONE attachment cap (contract
     * `sessionsSend.maxAttachments`), images and files together, the same the
     * steer composer carries ([MAX_STEER_ATTACHMENTS]). */
    const val MAX_ATTACHMENTS: Int = DomainContract.sessionsSendMaxAttachments

    /**
     * The `prompt` to send: null when there is nothing to say (blank text and
     * no images), so the wire omits the key and the server sees NO prompt
     * rather than an empty one.
     */
    fun build(text: String, attachmentIds: List<String>, files: List<SteerFile> = emptyList()): String? {
        val trimmed = text.trim()
        if (trimmed.isEmpty() && attachmentIds.isEmpty() && files.isEmpty()) return null
        return buildSteerMessage(trimmed, attachmentIds, files)
    }

    /**
     * Whether the COMPOSED prompt — the trimmed draft plus one embed line per
     * pending image — fits the contract cap; the server measures the whole
     * string (`startPromptSchema`), not the prose. Attachment ids are UUIDs,
     * so a fixed-width stand-in measures the embeds exactly before the
     * upload has minted them.
     */
    fun withinLimit(text: String, imageCount: Int = 0, fileNames: List<String> = emptyList()): Boolean =
        (
            build(
                text,
                List(imageCount) { ATTACHMENT_ID_STAND_IN },
                fileNames.map { SteerFile(ATTACHMENT_ID_STAND_IN, it) },
            )?.length ?: 0
            ) <= MAX_LENGTH

    /** A 36-char UUID-shaped placeholder for a not-yet-uploaded attachment. */
    private const val ATTACHMENT_ID_STAND_IN = "00000000-0000-0000-0000-000000000000"

    /** What the composer is about to start. */
    sealed interface Subject {
        /** No subject: a chat. */
        data object None : Subject

        /** [count] checked issues (1 = a single-issue run, 2+ = a batch). */
        data class Issues(val count: Int) : Subject

        /** A team action or a builtin. */
        data object Action : Subject

        /** NEW-3 (composer-menu.json `message-agent`): a message into the
         *  caller's DM with a team agent. */
        data object Agent : Subject
    }

    /**
     * The submit label — the ×4 contract: "Start chat" / "Start coding" /
     * "Start batch · N" / "Start session" (a prompt) / "Send" (an agent).
     */
    fun submitTitle(subject: Subject): String = when (subject) {
        Subject.None -> "Start chat"
        is Subject.Issues -> if (subject.count > 1) "Start batch · ${subject.count}" else "Start coding"
        // NEW-2 (web `submitLabelFor`): a prompt starts a session.
        Subject.Action -> PROMPT_SUBMIT
        Subject.Agent -> AGENT_SUBMIT
    }

    /** NEW-2: the submit while a saved prompt is the subject. */
    const val PROMPT_SUBMIT = "Start session"

    /** NEW-3: the submit while an agent is the subject (web `submitLabelFor`). */
    const val AGENT_SUBMIT = "Send"

    /**
     * EXP-1038: the composer's HEADLINE verb, above the field and beside the
     * subject chips — the contract's `composerUi*` copy ×4 (none for a prompt or an agent: the chip is the headline): "Run" for an
     * action, "Implement" for issue chips, "Ask the agent" for a subjectless
     * chat (which has no chips, so the verb stands alone).
     */
    fun headline(subject: Subject): String = when (subject) {
        Subject.None -> DomainContract.composerUiChatHeadline
        is Subject.Issues -> DomainContract.composerUiImplementHeadline
        // NEW-2 (web `launchHeadlineVerb`): the prompt's chip IS the headline.
        Subject.Action -> ""
        // NEW-3 (web `launchHeadlineVerb`): the agent's chip IS the headline.
        Subject.Agent -> ""
    }
}
