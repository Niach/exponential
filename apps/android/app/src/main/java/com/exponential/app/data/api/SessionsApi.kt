package com.exponential.app.data.api

import com.exponential.app.data.sealed.CardItemAction
import com.exponential.app.data.sealed.CardItemWire
import com.exponential.app.data.sealed.CardItemWire.str
import com.exponential.app.data.sealed.CardItemWire.text
import com.exponential.app.data.sealed.CardTap
import com.exponential.app.data.sealed.CardTapWire
import com.exponential.app.data.sealed.SealedWriter
import com.exponential.app.data.sealed.StaleTree
import javax.inject.Inject
import javax.inject.Singleton
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive

// EXP-1291: THE session router (apps/web/src/lib/trpc/sessions.ts)
// and the PR router beside it. ONE entrypoint starts and messages every
// session: `sessions.send` (a new chat root, a child, a message to an
// existing session, or NEW-2 a message to an agent = into the caller's own
// conversation session with it), landing in the ACTIVE team. The DB is
// the bus: the answer carries ids + a txid this client never awaits; the
// rows arrive through the sessions / messages shapes. Field names and
// optionality match `sessionsSendInputSchema` (db-schema/domain.ts) exactly;
// a null field is OMITTED (the shared Json has explicitNulls = false).

/**
 * The `sessions.send` input. Build it through the four factories on the
 * companion ([root], [toAgent], [child], [message]) — the server refuses
 * mixed forms (`sessionId` + `parentId`, root facets on a message, …).
 */
@Serializable
data class SessionsSendInput(
    val teamId: String? = null,
    val sessionId: String? = null,
    val parentId: String? = null,
    // Runner pickers (new sessions; `account` alone on a message = a switch).
    val deviceId: String? = null,
    val cli: String? = null,
    val account: String? = null,
    val model: String? = null,
    val effort: String? = null,
    val computerUse: Boolean? = null,
    val mcpServerIds: List<String>? = null,
    /** #EXP-1661: the skills a NEW root runs with (omitted when none). */
    val skillIds: List<String>? = null,
    // The message.
    val text: String? = null,
    val attachmentIds: List<String>? = null,
    // Facets of a NEW root chat.
    val issueIds: List<String>? = null,
    // NEW-2: a new root run from a saved prompt (its body + [text]).
    val promptId: String? = null,
    val repositoryId: String? = null,
    // NEW-2: a message to an AGENT (into the caller's conversation with it).
    val agentId: String? = null,
    // VAPP-110: a message to an APP = into the caller's editor session with it.
    val appId: String? = null,
    // #EXP-2329: a message to a DESIGN SYSTEM = into the caller's editor
    // chat for it (a new root titled `editorTitle` on first use).
    val designSystemId: String? = null,
    /** #EXP-2772 (design-systems.json `composerPick`): a NEW session's
     *  design system (a system id or `none`), only when it differs from
     *  the default; omitted = the brief resolves the default itself. */
    val designSystemPick: String? = null,
    // EXP-1459 (contract addendum 2, #EXP-1458), set by [SessionsApi.send]
    // alone: the `@email` mentions as user ids (the server cannot read a
    // sealed text), and the tree key of a root that has none yet.
    val mentionUserIds: List<String>? = null,
    /** The `#IDENT` issue refs of the text, resolved by the writer. */
    val refIssueIds: List<String>? = null,
    val seal: SealInput? = null,
    /**
     * #EXP-2122 (composer-menu.json `teamsPick`): a plain chat's other
     * teams. A JSON array of team ids, or [JsonNull] = its own team only;
     * a Kotlin null = omitted. Build it with [scope]. #EXP-2782: an Assistant
     * or agent send never carries it.
     */
    val scopeTeamIds: JsonElement? = null,
    /** #FEED-237 (F21): the sender's idempotency key, the outbox entry's
     *  clientId; a resend with the same key gets the row already stored. */
    val clientMessageId: String? = null,
    /** EXP-1341: a new session's display name; the sealing writer moves it
     *  into [sealedName] for a keyed tree (never sent beside it). */
    val name: String? = null,
    /** EXP-1458: [name] as a body envelope (`sessions.sealed_title`). */
    val sealedName: String? = null,
    /** #EXP-1958 (sealed-content.json `cardStamps`): the SEALED replies /
     *  suggestions card item this send answers; the server stamps it. */
    val cardItem: CardItemRef? = null,
    /** #EXP-2067 (chat-express.json ACTIONS): a press on a genUI surface:
     *  THE `action` card (clear tree), or (a keyed tree) its envelope
     *  `{kind: "action", sealed}`, sealed by [SessionsApi.send]'s writer. */
    val actionCard: JsonObject? = null,
) {
    companion object {
        /** #EXP-2122: the wire of a plain chat's Teams pick (null = its own
         *  team only). #EXP-2782: the Assistant never sends one. */
        fun scope(picked: List<String>?): JsonElement =
            picked?.let { ids -> JsonArray(ids.map(::JsonPrimitive)) } ?: JsonNull

        /**
         * A NEW chat root in [teamId] on [deviceId]: text,
         * issues or a saved prompt ([promptId]) — at least one of them.
         */
        fun root(
            teamId: String,
            deviceId: String,
            text: String? = null,
            attachmentIds: List<String>? = null,
            issueIds: List<String>? = null,
            promptId: String? = null,
            repositoryId: String? = null,
            cli: String? = null,
            account: String? = null,
            model: String? = null,
            effort: String? = null,
            computerUse: Boolean? = null,
            mcpServerIds: List<String>? = null,
            skillIds: List<String>? = null,
            /** A plain chat's OTHER picked teams; empty = omitted. */
            scopeTeamIds: List<String> = emptyList(),
            /** #EXP-2772: the + menu's Design pick (`composerPick.send`). */
            designSystemPick: String? = null,
        ): SessionsSendInput = SessionsSendInput(
            teamId = teamId,
            designSystemPick = designSystemPick,
            scopeTeamIds = scopeTeamIds.takeIf { it.isNotEmpty() }?.let(::scope),
            deviceId = deviceId,
            cli = cli,
            account = account,
            model = model,
            effort = effort,
            computerUse = computerUse,
            mcpServerIds = mcpServerIds?.takeIf { it.isNotEmpty() },
            skillIds = skillIds?.takeIf { it.isNotEmpty() },
            text = text?.takeIf { it.isNotBlank() },
            attachmentIds = attachmentIds?.takeIf { it.isNotEmpty() },
            issueIds = issueIds?.takeIf { it.isNotEmpty() },
            promptId = promptId,
            repositoryId = repositoryId,
        )

        /**
         * NEW-2: a message to the agent [agentId] = into the caller's OWN
         * conversation session with it (created on first use; it runs on the
         * agent's device, so no runner picks). EXP-1686: an empty text is
         * OMITTED (a bare issue forward), never `""`.
         */
        fun toAgent(
            agentId: String,
            text: String?,
            attachmentIds: List<String>? = null,
            /** EXP-1450: the composer's issue chips, forwarded onto the DM. */
            issueIds: List<String>? = null,
            /** #EXP-1793: the conversation's new MCP pick (an empty list
             *  clears and IS sent); null = omitted (unchanged). */
            mcpServerIds: List<String>? = null,
            /** #FEED-316: the turn's Computer use pick
             *  (`ComposerMenu.computerUseSendKey`); null = omitted. */
            computerUse: Boolean? = null,
        ): SessionsSendInput = SessionsSendInput(
            agentId = agentId,
            mcpServerIds = mcpServerIds,
            computerUse = computerUse,
            text = text?.takeIf { it.isNotBlank() },
            attachmentIds = attachmentIds?.takeIf { it.isNotEmpty() },
            issueIds = issueIds?.takeIf { it.isNotEmpty() },
        )

        /**
         * VAPP-110: a message to the app [appId] = into the caller's OWN
         * editor session with it (created on first use on [deviceId]; an
         * ended one continues server-side).
         */
        fun toApp(
            appId: String,
            text: String,
            deviceId: String?,
            attachmentIds: List<String>? = null,
        ): SessionsSendInput = SessionsSendInput(
            appId = appId,
            deviceId = deviceId,
            text = text,
            attachmentIds = attachmentIds?.takeIf { it.isNotEmpty() },
        )

        /**
         * #EXP-2329 (design-system-pages.json EDITOR CHAT): a message to the
         * design system [designSystemId] = into the caller's OWN editor chat
         * for it (created on first use on [deviceId]; an ended one continues
         * server-side), exactly like [toApp].
         */
        fun toDesignSystem(
            designSystemId: String,
            text: String,
            deviceId: String?,
            attachmentIds: List<String>? = null,
        ): SessionsSendInput = SessionsSendInput(
            designSystemId = designSystemId,
            deviceId = deviceId,
            text = text,
            attachmentIds = attachmentIds?.takeIf { it.isNotEmpty() },
        )

        /** A CHILD session under [parentId] (a follow-up / sub-session). */
        fun child(
            parentId: String,
            deviceId: String,
            text: String,
            attachmentIds: List<String>? = null,
        ): SessionsSendInput = SessionsSendInput(
            parentId = parentId,
            deviceId = deviceId,
            text = text,
            attachmentIds = attachmentIds?.takeIf { it.isNotEmpty() },
        )

        /**
         * A message to an existing session (resumes an idle one; an ENDED
         * chat continues server-side). Needs text or attachments.
         */
        fun message(
            sessionId: String,
            text: String,
            attachmentIds: List<String>? = null,
            /** #EXP-2122: a plain root's Teams pick ([scope]); null = omitted.
             *  #EXP-2782: never on an Assistant send. */
            scopeTeamIds: JsonElement? = null,
        ): SessionsSendInput = SessionsSendInput(
            sessionId = sessionId,
            text = text,
            attachmentIds = attachmentIds?.takeIf { it.isNotEmpty() },
            scopeTeamIds = scopeTeamIds,
        )

        /** #EXP-2067: a press's person message ([body] may be empty) + its card. */
        fun action(sessionId: String, body: String, card: JsonObject): SessionsSendInput =
            SessionsSendInput(sessionId = sessionId, text = body, actionCard = card)

        /**
         * EXP-849: the mid-session account SWITCH — `{sessionId, account}`, no
         * text. The server moves the synced `sessions.account` and the host
         * device resumes the SAME row on that login between turns.
         */
        fun switchAccount(sessionId: String, account: String): SessionsSendInput =
            SessionsSendInput(sessionId = sessionId, account = account)

        /**
         * EXP-1252: MOVE the session to [deviceId] — `{sessionId, deviceId}`,
         * no text (NEW-1): a queued row re-targets; a live one ends here and
         * continues on the target in a new session on the same branch.
         */
        fun moveToDevice(sessionId: String, deviceId: String): SessionsSendInput =
            SessionsSendInput(sessionId = sessionId, deviceId = deviceId)
    }
}

/** EXP-1459: `sessions.send` `seal`: the new root's tree key (epoch 1), wrapped for every reader the writer resolved (its own install among them). */
@Serializable
data class SealInput(
    val installId: String,
    val publicKey: String,
    val epoch: Int,
    val wraps: List<TreeKeyWrap>,
)

@Serializable
data class SendTargetInput(val agentId: String? = null, val appId: String? = null)

/** `sessions.sendTarget`: the conversation root (null = none yet) and its key (null = keyless). */
@Serializable
data class SessionSendTarget(
    val rootId: String? = null,
    val epoch: Int? = null,
    val publicKey: String? = null,
    val brief: String? = null,
    /** #EDE-97: the root stays in clear (an outside MCP client started it); absent = false. */
    val clearTree: Boolean = false,
    /** #EXP-1941: the root's rotation is due (a call on it waits for the rotation); absent = false. */
    val rotationDue: Boolean = false,
    /** #EXP-1950 (install-trust.json R3): a signed wrap of that epoch vouching for [publicKey]; none on an older server. */
    val vouch: com.exponential.app.data.sealed.Vouch? = null,
)

/** `sessions.send`'s answer: the session it landed in and the message row
 *  (null for a start without text). */
@Serializable
data class SessionsSendResult(
    val sessionId: String,
    val messageId: String? = null,
    val txid: Long? = null,
)

@Serializable
private data class SessionIdInput(val sessionId: String)

/** Session 58cb32df: `sessions.stop`'s answer. [delivered] = false when the
 *  relay reached no device for a live, non-queued session (chats.json
 *  `copy.toasts.stopNotDelivered`); absent on an older server = delivered. */
@Serializable
data class SessionStopResult(val txid: Long? = null, val delivered: Boolean = true)

/** Session 58cb32df: `sessions.delete`'s answer. */
@Serializable
data class SessionDeleteResult(val txid: Long? = null)

/** #EXP-1388 `sessions.setRead` input. */
@Serializable
data class SessionsSetReadInput(val sessionIds: List<String>, val read: Boolean)

/** #EXP-1388 `sessions.setArchived` input. */
@Serializable
data class SessionsSetArchivedInput(val sessionIds: List<String>, val archived: Boolean)

@Serializable
private data class MessageIdInput(val messageId: String)

/** #NEW-49: `sessions.unwatch` (cancel watches by `watching` id). */
@Serializable
data class SessionsUnwatchInput(val sessionId: String, val ids: List<String>)

@Serializable
private data class LinkIssuesInput(val sessionId: String, val issueIds: List<String>)

@Serializable
private data class UnlinkIssueInput(val sessionId: String, val issueId: String)

/** EXP-1323 `sessions.startSuggestion`: [where] = `child` (a new child of
 *  the posting session, optional runner picks) | `here` (a message to it). */
@Serializable
data class StartSuggestionInput(
    val messageId: String,
    val itemId: String,
    val where: String,
    val deviceId: String? = null,
    val account: String? = null,
    val model: String? = null,
)

@Serializable
private data class SuggestionItemInput(val messageId: String, val itemId: String)

/** #EXP-1958: a sealed card this install cannot open (nothing leaves), or an item it lacks. */
private const val LOCKED_CARD = "This card can't be answered on this device yet."
private const val ITEM_GONE = "This suggestion was already handled"

/** #EXP-1958: `sessions.send` `cardItem` = the sealed card item a send answers. */
@Serializable
data class CardItemRef(val messageId: String, val itemId: String)

/** #EXP-1958: File as issue on a SEALED card names the item's title + text. */
@Serializable
private data class FileSuggestionInput(val messageId: String, val itemId: String, val title: String? = null, val text: String? = null)

/** #EXP-1958: `itemIds` = a SEALED card's open replies. */
@Serializable
private data class DismissRepliesInput(val messageId: String, val itemIds: List<String>? = null)

/** `sessions.answer`: [answer] for a `question` card, [decision]
 *  (`approved` | `rejected`) + optional [feedback] for a `plan` card.
 *  EXP-1280 (plan-card.json): [answers] = a plan's `{questionId: labels}`
 *  object or a question's labels array ([planAnswers] / [questionAnswers]
 *  build it); [surfaceData] = the inline surface's data model at answer time. */
@Serializable
data class AnswerInput(
    val messageId: String,
    val answer: String? = null,
    val decision: String? = null,
    /** An approval that starts in a fresh context (ask-dock.json
     *  `planOptions`); only with decision `approved`, else omitted. */
    val fresh: Boolean? = null,
    val feedback: String? = null,
    val answers: JsonElement? = null,
    val surfaceData: JsonObject? = null,
    /** EXP-1459: the FULL card re-sealed with the answer (`{...clear, sealed}`);
     *  set by [SessionsApi.answer] alone, which then sends no plaintext answer. */
    val sealedCard: JsonObject? = null,
    /** #EXP-1561 (waiting-cards.json DISMISS): `true` = dismiss the card;
     *  sent ALONE (nothing else rides along); null = omitted. */
    val dismissed: Boolean? = null,
    /** #EXP-2324 (plan-card.json ANSWER ATTACHMENTS): the answer's uploaded
     *  pictures and files, strip order; null = none (a dismiss never). */
    val attachmentIds: List<String>? = null,
    /** #EXP-2740 (annotation.json): the annotated pictures among them
     *  (`Annotation.itemsJson`); a sealed card carries them INSIDE its
     *  envelope instead (`answerAnnotations`), never here. */
    val annotations: JsonArray? = null,
) {
    companion object {
        /** #EXP-1561: THE dismiss (`sessions.answer({messageId, dismissed: true})`). */
        fun dismiss(messageId: String): AnswerInput = AnswerInput(messageId = messageId, dismissed = true)

        fun planAnswers(answers: Map<String, List<String>>): JsonObject =
            JsonObject(answers.mapValues { (_, labels) -> JsonArray(labels.map(::JsonPrimitive)) })

        fun questionAnswers(labels: List<String>): JsonArray = JsonArray(labels.map(::JsonPrimitive))
    }
}

/** EXP-1334 `sessions.configure`: a running session's launch picks changed
 *  live from THE session composer; a null field is omitted (unchanged). */
@Serializable
data class SessionConfigureInput(
    val sessionId: String,
    val effort: String? = null,
    val computerUse: Boolean? = null,
    val mcpServerIds: List<String>? = null,
)

/** #EXP-2772 `sessions.designSystem`: a session's design system (its pin,
 *  else what its first brief will pin); null = none. */
@Serializable
data class SessionDesignSystem(val id: String, val name: String, val version: Int)

@Serializable
data class SessionDesignSystemResult(val designSystem: SessionDesignSystem? = null)

/** EXP-1334 `sessions.mcpPicks`: the session's server-only MCP picks. */
@Serializable
data class SessionMcpPicks(val mcpServerIds: List<String> = emptyList())

private val stopJson = kotlinx.serialization.json.Json { ignoreUnknownKeys = true; explicitNulls = false }

@Singleton
class SessionsApi @Inject constructor(
    private val trpc: TrpcClient,
    private val sealer: dagger.Lazy<SealedWriter>,
) {

    /**
     * THE entrypoint: start a root / child, or message a session / agent.
     * EXP-1459: the text goes out SEALED for its tree ([SealedWriter]).
     */
    suspend fun send(accountId: String, input: SessionsSendInput): SessionsSendResult =
        // #FEED-250 (sealed-content.json `staleTree`): a key write the server
        // refuses as stale re-resolves the tree from the server and goes again once.
        StaleTree.sendOnce { fresh ->
            val prepared = sealer.get().prepareSend(accountId, input, fresh)
            // #EXP-1958 (`cardStamps`): a sealed card's opened text leaves sealed or not at all.
            if (!CardItemWire.leavesSealed(prepared.input)) throw TrpcException(com.exponential.app.data.sealed.NO_KEY_REFUSAL)
            val result = trpc.mutation(
                accountId,
                path = "sessions.send",
                input = prepared.input,
                inputSerializer = SessionsSendInput.serializer(),
                outputSerializer = SessionsSendResult.serializer(),
            )
            // EXP-1522: a new tree's key is kept here (Keystore + a synchronous
            // prefs commit): never on the caller's (main) thread.
            kotlinx.coroutines.withContext(kotlinx.coroutines.Dispatchers.IO) { prepared.onSent(result) }
            result
        }

    /** #FEED-250 `sessions.sendTarget`: the server's word on the caller's conversation with an agent / app. */
    suspend fun sendTarget(accountId: String, agentId: String?, appId: String?): SessionSendTarget =
        trpc.query(
            accountId,
            path = "sessions.sendTarget",
            input = SendTargetInput(agentId, appId),
            inputSerializer = SendTargetInput.serializer(),
            outputSerializer = SessionSendTarget.serializer(),
        )

    /**
     * #EXP-1641: [send] into the encrypted tree [rootId] named explicitly (a
     * notification's reply); always sealed, refused when it cannot be.
     */
    suspend fun sendSealed(accountId: String, input: SessionsSendInput, rootId: String): SessionsSendResult {
        val prepared = sealer.get().prepareSealedSend(accountId, input, rootId)
        return trpc.mutation(
            accountId,
            path = "sessions.send",
            input = prepared.input,
            inputSerializer = SessionsSendInput.serializer(),
            outputSerializer = SessionsSendResult.serializer(),
        )
    }

    /** Interrupt the current turn (the session stays live, goes idle). */
    suspend fun stop(accountId: String, sessionId: String): SessionStopResult {
        val raw = trpc.mutation(
            accountId,
            path = "sessions.stop",
            input = SessionIdInput(sessionId),
            inputSerializer = SessionIdInput.serializer(),
            outputSerializer = JsonElement.serializer(),
        )
        // Lenient: an older server answers nothing (or a bare txid).
        return runCatching { stopJson.decodeFromJsonElement(SessionStopResult.serializer(), raw) }
            .getOrDefault(SessionStopResult())
    }

    /** Session 58cb32df (chats.json): delete a ROOT chat — the server ends what
     *  is live, then deletes the tree and its messages. FORBIDDEN / NOT_FOUND /
     *  BAD_REQUEST (not a root chat) surface as a [TrpcException]. */
    suspend fun delete(accountId: String, sessionId: String): SessionDeleteResult {
        val raw = trpc.mutation(
            accountId,
            path = "sessions.delete",
            input = SessionIdInput(sessionId),
            inputSerializer = SessionIdInput.serializer(),
            outputSerializer = JsonElement.serializer(),
        )
        return runCatching { stopJson.decodeFromJsonElement(SessionDeleteResult.serializer(), raw) }
            .getOrDefault(SessionDeleteResult())
    }

    /** End a session (agents refuse); ending a ROOT ends its whole tree. */
    suspend fun end(accountId: String, sessionId: String) =
        unit(accountId, "sessions.end", sessionId)

    /** Link issues to a chat (lands on the ROOT). 1–30 ids. */
    suspend fun linkIssues(accountId: String, sessionId: String, issueIds: List<String>) {
        trpc.mutationUnit(
            accountId,
            path = "sessions.linkIssues",
            input = LinkIssuesInput(sessionId, issueIds),
            inputSerializer = LinkIssuesInput.serializer(),
        )
    }

    suspend fun unlinkIssue(accountId: String, sessionId: String, issueId: String) {
        trpc.mutationUnit(
            accountId,
            path = "sessions.unlinkIssue",
            input = UnlinkIssueInput(sessionId, issueId),
            inputSerializer = UnlinkIssueInput.serializer(),
        )
    }

    /** Answer a `question` card or decide a `plan` card IN the card. */
    suspend fun answer(accountId: String, input: AnswerInput) {
        trpc.mutationUnit(
            accountId,
            path = "sessions.answer",
            input = sealer.get().prepareAnswer(accountId, input),
            inputSerializer = AnswerInput.serializer(),
        )
    }

    /** EXP-1334: the session's MCP picks (anyone who may steer it). */
    suspend fun mcpPicks(accountId: String, sessionId: String): SessionMcpPicks =
        trpc.query(
            accountId,
            path = "sessions.mcpPicks",
            input = SessionIdInput(sessionId),
            inputSerializer = SessionIdInput.serializer(),
            outputSerializer = SessionMcpPicks.serializer(),
        )

    /** #EXP-2772 (composer-context-row.json `design`): the session's design system. */
    suspend fun designSystem(accountId: String, sessionId: String): SessionDesignSystem? =
        trpc.query(
            accountId,
            path = "sessions.designSystem",
            input = SessionIdInput(sessionId),
            inputSerializer = SessionIdInput.serializer(),
            outputSerializer = SessionDesignSystemResult.serializer(),
        ).designSystem

    /** EXP-1334: change a running session's Plan / Effort /
     *  Computer use / MCP servers. */
    suspend fun configure(accountId: String, input: SessionConfigureInput) {
        trpc.mutationUnit(
            accountId,
            path = "sessions.configure",
            input = input,
            inputSerializer = SessionConfigureInput.serializer(),
        )
    }

    /** #NEW-49 (dock.json `watches`): stop waiting on [ids] (`sessions.watching`
     *  entries); anyone who may steer the session. The row re-syncs without them. */
    suspend fun unwatch(accountId: String, sessionId: String, ids: List<String>) {
        trpc.mutationUnit(
            accountId,
            path = "sessions.unwatch",
            input = SessionsUnwatchInput(sessionId, ids),
            inputSerializer = SessionsUnwatchInput.serializer(),
        )
    }

    /** Revoke one of your own messages the device has not consumed yet. */
    suspend fun unqueue(accountId: String, messageId: String) {
        trpc.mutationUnit(
            accountId,
            path = "sessions.unqueue",
            input = MessageIdInput(messageId),
            inputSerializer = MessageIdInput.serializer(),
        )
    }

    /** EXP-1323: stamp the viewer's read of a session (a chat = its root). */
    suspend fun markRead(accountId: String, sessionId: String) =
        unit(accountId, "sessions.markRead", sessionId)

    /** #EXP-1388: Mark read / unread a batch of chats (up to 200 roots). */
    suspend fun setRead(accountId: String, sessionIds: List<String>, read: Boolean) {
        trpc.mutationUnit(
            accountId,
            path = "sessions.setRead",
            input = SessionsSetReadInput(sessionIds, read),
            inputSerializer = SessionsSetReadInput.serializer(),
        )
    }

    /** #EXP-1388: Archive / unarchive a batch of chats for the viewer. */
    suspend fun setArchived(accountId: String, sessionIds: List<String>, archived: Boolean) {
        trpc.mutationUnit(
            accountId,
            path = "sessions.setArchived",
            input = SessionsSetArchivedInput(sessionIds, archived),
            inputSerializer = SessionsSetArchivedInput.serializer(),
        )
    }

    /**
     * #EXP-1958 (sealed-content.json `cardStamps`, [CardItemWire]): a tap on
     * a replies / suggestions card. An UNSEALED card keeps the server action;
     * a SEALED card this install opened sends the item's text SEALED through
     * [send] (the composer's writer) with `cardItem`, or has the server stamp
     * it; one it cannot open is refused here (nothing leaves).
     */
    private suspend fun cardTap(accountId: String, messageId: String, action: CardItemAction): CardTap? {
        val tap = sealer.get().cardTap(accountId, messageId)
        return when (CardItemWire.route(tap?.sealed == true, tap?.opened != null, action).wire) {
            CardTapWire.Server -> null
            CardTapWire.Refused -> throw TrpcException(LOCKED_CARD)
            CardTapWire.Sealed, CardTapWire.Stamp -> tap
        }
    }

    private fun CardTap.item(itemId: String): JsonObject =
        opened?.let { CardItemWire.item(it, itemId) } ?: throw TrpcException(ITEM_GONE)

    private fun CardTap.target(): String = sessionId ?: throw TrpcException(LOCKED_CARD)

    /** A sealed Start: a child of the card's session, its request + title sealed by [send]. */
    private suspend fun sealedStart(accountId: String, tap: CardTap, messageId: String, item: JsonObject, input: StartSuggestionInput?) {
        val itemId = item.str("id") ?: throw TrpcException(ITEM_GONE)
        val title = item.text("title")
        val issueIds = sealer.get().startIssueIds(accountId, CardItemWire.issueIds(item))
        send(
            accountId,
            SessionsSendInput(
                parentId = tap.target(),
                text = CardItemWire.request(title, item.text("text")),
                name = title.trim().takeIf { it.isNotEmpty() }?.take(255),
                issueIds = issueIds.takeIf { it.isNotEmpty() },
                deviceId = input?.deviceId,
                account = input?.account,
                model = input?.model,
                cardItem = CardItemRef(messageId, itemId),
            ),
        )
    }

    /** EXP-1323: Start / Do it here on one suggested task. */
    suspend fun startSuggestion(accountId: String, input: StartSuggestionInput) {
        val action = if (input.where == "here") CardItemAction.Here else CardItemAction.Start
        val tap = cardTap(accountId, input.messageId, action)
        if (tap != null) {
            val item = tap.item(input.itemId)
            if (action == CardItemAction.Start) return sealedStart(accountId, tap, input.messageId, item, input)
            send(
                accountId,
                SessionsSendInput(
                    sessionId = tap.target(),
                    text = CardItemWire.request(item.text("title"), item.text("text")),
                    cardItem = CardItemRef(input.messageId, input.itemId),
                ),
            )
            return
        }
        trpc.mutationUnit(
            accountId,
            path = "sessions.startSuggestion",
            input = input,
            inputSerializer = StartSuggestionInput.serializer(),
        )
    }

    /** EXP-1323: Start all — every open item of a suggestions card (sealed: one Start each, in card order). */
    suspend fun startAllSuggestions(accountId: String, messageId: String) {
        val tap = cardTap(accountId, messageId, CardItemAction.StartAll)
        if (tap != null) {
            val card = tap.opened ?: throw TrpcException(LOCKED_CARD)
            for (itemId in CardItemWire.openIds(card, CardItemWire::suggestionOpen)) {
                sealedStart(accountId, tap, messageId, tap.item(itemId), null)
            }
            return
        }
        trpc.mutationUnit(
            accountId,
            path = "sessions.startAllSuggestions",
            input = MessageIdInput(messageId),
            inputSerializer = MessageIdInput.serializer(),
        )
    }

    /** EXP-1323: × / Dismiss one suggested task (sealed: the server stamps it). */
    suspend fun dismissSuggestion(accountId: String, messageId: String, itemId: String) {
        // A sealed card's item this install no longer reads fails here, never a stamp for nothing.
        cardTap(accountId, messageId, CardItemAction.Dismiss)?.item(itemId)
        suggestionItem(accountId, "sessions.dismissSuggestion", messageId, itemId)
    }

    /** EXP-1323: File as issue — the item becomes an issue of the chat (sealed: its title + text named). */
    suspend fun fileSuggestion(accountId: String, messageId: String, itemId: String) {
        val item = cardTap(accountId, messageId, CardItemAction.File)?.item(itemId)
        trpc.mutationUnit(
            accountId,
            path = "sessions.fileSuggestion",
            input = FileSuggestionInput(messageId, itemId, item?.text("title"), item?.text("text")),
            inputSerializer = FileSuggestionInput.serializer(),
        )
    }

    /** EXP-1211: one quick reply = the session's next message (at once; sealed: sent by [send]). */
    suspend fun sendReply(accountId: String, messageId: String, itemId: String) {
        val tap = cardTap(accountId, messageId, CardItemAction.Reply)
            ?: return suggestionItem(accountId, "sessions.sendReply", messageId, itemId)
        val text = tap.item(itemId).text("text").takeIf { it.isNotBlank() } ?: throw TrpcException(ITEM_GONE)
        send(accountId, SessionsSendInput(sessionId = tap.target(), text = text, cardItem = CardItemRef(messageId, itemId)))
    }

    /** EXP-1211: dismiss the quick-reply row (the whole card; sealed: every open reply id). */
    suspend fun dismissReplies(accountId: String, messageId: String) {
        val tap = cardTap(accountId, messageId, CardItemAction.DismissReplies)
        val itemIds = tap?.opened?.let { CardItemWire.openIds(it, CardItemWire::replyOpen) }
        trpc.mutationUnit(
            accountId,
            path = "sessions.dismissReplies",
            input = DismissRepliesInput(messageId, itemIds?.takeIf { it.isNotEmpty() }),
            inputSerializer = DismissRepliesInput.serializer(),
        )
    }

    private suspend fun suggestionItem(accountId: String, path: String, messageId: String, itemId: String) {
        trpc.mutationUnit(
            accountId,
            path = path,
            input = SuggestionItemInput(messageId, itemId),
            inputSerializer = SuggestionItemInput.serializer(),
        )
    }

    private suspend fun unit(accountId: String, path: String, sessionId: String) {
        trpc.mutationUnit(
            accountId,
            path = path,
            input = SessionIdInput(sessionId),
            inputSerializer = SessionIdInput.serializer(),
        )
    }
}

// ── pullRequests (EXP-1291: the PR model, synced via pull_requests) ─────────

@Serializable
private data class PullRequestIdInput(val pullRequestId: String)

/** #EXP-1710: `pullRequests.hold` (hold = false = Resume auto-merge / Retry). */
@Serializable
private data class HoldPullRequestInput(val pullRequestId: String, val hold: Boolean)

/** #EXP-2994: `pullRequests.runFirst`. */
@Serializable
private data class RunFirstInput(val pullRequestId: String, val first: Boolean)

@Serializable
private data class RunFirstResult(val refused: String? = null)

@Serializable
private data class MergePullRequestInput(
    val pullRequestId: String,
    val stack: Boolean? = null,
    val headSha: String? = null,
    val heads: Map<String, String>? = null,
)

/** `pullRequests.merge`'s answer: [queued] = a merge queue took it; [error]
 *  = GitHub's refusal (render via `MergeFailure`). */
@Serializable
data class PullRequestMergeResult(
    val merged: Boolean = false,
    val queued: Boolean? = null,
    val error: String? = null,
    val txid: Long? = null,
)

@Serializable
data class PullRequestFile(
    val path: String,
    val additions: Int = 0,
    val deletions: Int = 0,
    val patch: String? = null,
    /** #EXP-2975: names this file's patch; null = it can't be marked as viewed
     *  (or the server is older). */
    val viewKey: String? = null,
    /** This account marked exactly this patch as viewed. */
    val viewed: Boolean = false,
)

/** [complete] false = the forge may have left files out. */
@Serializable
data class PullRequestFilesResult(
    val files: List<PullRequestFile> = emptyList(),
    val complete: Boolean = false,
    /** The commit they are of (#EXP-3000: what an approval names). */
    val headSha: String? = null,
)

@Serializable
data class SetFileViewedInput(val pullRequestId: String, val viewKey: String, val viewed: Boolean)

@Singleton
class PullRequestsApi @Inject constructor(private val trpc: TrpcClient) {

    /** Squash-merge; [stack] = merge THROUGH this member of a native stack;
     *  [headSha] = the commit the person saw (CONFLICT when another is newest),
     *  [heads] = the same per PR of the stack, by id. */
    suspend fun merge(
        accountId: String,
        pullRequestId: String,
        stack: Boolean? = null,
        headSha: String? = null,
        heads: Map<String, String>? = null,
    ): PullRequestMergeResult =
        trpc.mutation(
            accountId,
            path = "pullRequests.merge",
            input = MergePullRequestInput(pullRequestId, stack, headSha, heads),
            inputSerializer = MergePullRequestInput.serializer(),
            outputSerializer = PullRequestMergeResult.serializer(),
        )

    /** #EXP-1710 (merge-train.json MENU): an owner's Merge now — next,
     *  alone, untested (a stack member lands its whole stack). */
    suspend fun mergeNow(accountId: String, pullRequestId: String) {
        trpc.mutationUnit(
            accountId,
            path = "pullRequests.mergeNow",
            input = PullRequestIdInput(pullRequestId),
            inputSerializer = PullRequestIdInput.serializer(),
        )
    }

    /** #EXP-1710: a member's Hold auto-merge ([hold] true) or Resume
     *  auto-merge / Needs you Retry ([hold] false). */
    suspend fun hold(accountId: String, pullRequestId: String, hold: Boolean) {
        trpc.mutationUnit(
            accountId,
            path = "pullRequests.hold",
            input = HoldPullRequestInput(pullRequestId, hold),
            inputSerializer = HoldPullRequestInput.serializer(),
        )
    }

    /** #EXP-2994 (pr-checks.json FIRST): an owner's Run checks first ([first]
     *  true) / Stop running first; the server's words when it refuses. */
    suspend fun runFirst(accountId: String, pullRequestId: String, first: Boolean): String? =
        trpc.mutation(
            accountId,
            path = "pullRequests.runFirst",
            input = RunFirstInput(pullRequestId, first),
            inputSerializer = RunFirstInput.serializer(),
            outputSerializer = RunFirstResult.serializer(),
        ).refused

    /** Close without merging. */
    suspend fun close(accountId: String, pullRequestId: String) {
        trpc.mutationUnit(
            accountId,
            path = "pullRequests.close",
            input = PullRequestIdInput(pullRequestId),
            inputSerializer = PullRequestIdInput.serializer(),
        )
    }

    /** The PR's changed files, with this account's viewed marks, and their
     *  commit. */
    suspend fun files(accountId: String, pullRequestId: String): PullRequestFilesResult =
        trpc.query(
            accountId,
            path = "pullRequests.files",
            input = PullRequestIdInput(pullRequestId),
            inputSerializer = PullRequestIdInput.serializer(),
            outputSerializer = PullRequestFilesResult.serializer(),
        )

    /** #EXP-2975: mark a file's patch as viewed for this account, or take the
     *  mark back. It never touches the PR. */
    suspend fun setFileViewed(accountId: String, pullRequestId: String, viewKey: String, viewed: Boolean) {
        trpc.mutationUnit(
            accountId,
            path = "pullRequests.setFileViewed",
            input = SetFileViewedInput(pullRequestId, viewKey, viewed),
            inputSerializer = SetFileViewedInput.serializer(),
        )
    }
}
