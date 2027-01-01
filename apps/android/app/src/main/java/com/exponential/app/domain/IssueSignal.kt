package com.exponential.app.domain

/**
 * #EXP-2974 THE CHATS CHIP (`packages/domain-contract/fixtures/issue-signal.json`,
 * TS reference `src/issue-signal.ts`, iOS ExpCore `IssueSignal.swift`, desktop
 * `domain::issue_signal`): the issue page's chip while a decision waits in its
 * chat. The phones draw no pill on an issue row, so they mirror
 * `issueChatAsk` only. `IssueSignalTest` replays `chatCases`.
 */
object IssueSignal {
    object Copy {
        const val QUESTION = "Question"
        const val PLAN = "Plan"
        const val SEPARATOR = " · "
    }

    data class Waiting(val messageId: String, val kind: NeedsYou.Kind, val rootId: String)

    data class ChatAsk(val kind: NeedsYou.Kind, val label: String, val messageId: String)

    /** The newest of [waiting] (THE needs-you fold's rows) in the chat
     *  [rootId]; null = the ordinary chip. */
    fun issueChatAsk(waiting: List<Waiting>, rootId: String, title: String): ChatAsk? {
        val row = waiting.firstOrNull { it.rootId == rootId } ?: return null
        val word = when (row.kind) {
            NeedsYou.Kind.Question -> Copy.QUESTION
            NeedsYou.Kind.Plan -> Copy.PLAN
        }
        return ChatAsk(row.kind, "$word${Copy.SEPARATOR}$title", row.messageId)
    }
}
