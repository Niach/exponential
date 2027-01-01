package com.exponential.app.data.electric

import androidx.room.withTransaction
import com.exponential.app.data.auth.AuthRepository
import com.exponential.app.data.db.DatabaseHolder
import com.exponential.app.data.db.SessionEntity
import io.ktor.client.HttpClient
import io.ktor.client.request.header
import io.ktor.client.request.parameter
import io.ktor.client.request.prepareGet
import io.ktor.client.statement.bodyAsChannel
import io.ktor.http.isSuccess
import io.ktor.utils.io.jvm.javaio.toInputStream
import java.io.InputStream
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.atomic.AtomicBoolean
import javax.inject.Inject
import javax.inject.Singleton
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Deferred
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.async
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.channels.trySendBlocking
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import kotlinx.io.IOException
import kotlinx.serialization.DeserializationStrategy
import kotlinx.serialization.builtins.ListSerializer
import kotlinx.serialization.descriptors.SerialDescriptor
import kotlinx.serialization.descriptors.buildClassSerialDescriptor
import kotlinx.serialization.encoding.CompositeDecoder
import kotlinx.serialization.encoding.Decoder
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.decodeFromStream
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.jsonPrimitive

/**
 * #EXP-2744 (web: `lib/collections.ts`, `lib/session-children.ts`): the
 * `sessions` table is fed by TWO shapes.
 * * The ROOTS (`/api/shapes/session-roots`, ~900 rows on prod) sync whole,
 *   like every other shape.
 * * The CHILDREN (~4,850 rows) stream from `/api/shapes/sessions` with
 *   `log=changes_only`: no snapshot, only the changes from its cursor on.
 *   An insert lands; an update of a row this install never loaded touches
 *   nothing (a column-wise `UPDATE … WHERE id`). The rows themselves load as
 *   subset snapshots ([SessionRows]): the live children at start, a tree when
 *   its chat opens, a row by id (a link, a wait, a push, a preview).
 * The old full `sessions` read stays served for the shipped builds.
 */
object SessionShapes {
    const val ROOTS = "session_roots"
    const val ROOTS_PATH = "/api/shapes/session-roots"
    const val CHILDREN = "session_children"
    const val CHILDREN_PATH = "/api/shapes/sessions"
    val CHILDREN_PARAMS: Map<String, String> = mapOf("log" to "changes_only")

    /** The children's stream starts at the server's NOW: from `-1` Electric
     *  replays the shape's whole change log (the live children come from a
     *  subset read every time the stream starts fresh). */
    const val CHILDREN_START = "now"

    /** A roots re-snapshot replaces the roots only: the children's rows come
     *  from the other stream and stay. */
    const val ROOTS_REFETCH_SQL = "DELETE FROM sessions WHERE parent_id IS NULL"

    /** How many ids one by-id snapshot names. */
    const val IDS_PER_READ = 100

    /** One `subset__*` read: its where clause and its bound params. */
    data class Subset(val where: String, val params: Map<String, String> = emptyMap())

    /** Every running child (the sidebar's live rows, waits, steering). */
    val LIVE = Subset("\"parent_id\" IS NOT NULL AND \"ended_at\" IS NULL")

    /** Every session of [rootId]'s tree (the root comes along). */
    fun tree(rootId: String) = Subset("\"root_id\" = \$1", mapOf("1" to rootId))

    /** #EXP-2746: the live sessions a phone runner runs ([deviceId], agent [cli]). */
    fun onDevice(deviceId: String, cli: String) = Subset(
        "\"device_id\" = \$1 AND \"cli\" = \$2 AND \"ended_at\" IS NULL",
        mapOf("1" to deviceId, "2" to cli),
    )

    /** A session id (`id` is a uuid column: anything else fails the whole read). */
    private val UUID = Regex("^[0-9a-fA-F]{8}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{12}$")

    fun isId(id: String): Boolean = UUID.matches(id)

    /** The rows [ids] names (session ids only), [IDS_PER_READ] a read. */
    fun ids(ids: Collection<String>): List<Subset> =
        ids.filter(::isId).distinct().sorted().chunked(IDS_PER_READ).map { chunk ->
            Subset(
                where = "\"id\" IN (${chunk.indices.joinToString(", ") { "\$${it + 1}" }})",
                params = chunk.withIndex().associate { (i, id) -> "${i + 1}" to id },
            )
        }

    /** The query params of [subset]'s read (beside the bearer). */
    fun query(subset: Subset): List<Pair<String, String>> = buildList {
        add("offset" to INITIAL_OFFSET)
        addAll(CHILDREN_PARAMS.toList())
        add("subset__where" to subset.where)
        if (subset.params.isNotEmpty()) {
            val params = JsonObject(subset.params.mapValues { JsonPrimitive(it.value) })
            add("subset__params" to params.toString())
        }
    }

    /** The inserts of a subset snapshot body (`{metadata, data: [...]}`, or a bare array). */
    fun rows(json: Json, body: String): List<SessionEntity> =
        ArrayList<SessionEntity>().also { out -> forEachRow(json, body.byteInputStream()) { out.add(it) } }

    /**
     * #ERR-54 / ANDROID-49: the inserts of a subset snapshot body, decoded
     * ONE row at a time off [input] (`{metadata, data: [...]}`, or a bare
     * array). A big tree (2,000 children with digests = a 12 MB body) read
     * whole held its bytes, its text, its JSON tree and its rows at once
     * (~50 MB), twice when a chat opened as the children's stream started.
     * Throws [IOException] on a body that does not decode.
     */
    @OptIn(kotlinx.serialization.ExperimentalSerializationApi::class)
    fun forEachRow(json: Json, input: InputStream, onRow: (SessionEntity) -> Unit) {
        val stream = java.io.BufferedInputStream(input, 64 * 1024)
        val first = firstSignificant(stream) ?: throw IOException("session snapshot body")
        val rows = RowsReader { element -> rowOf(json, element)?.let(onRow) }
        val reader: DeserializationStrategy<Unit> = when (first) {
            '['.code -> rows
            '{'.code -> BodyReader(rows)
            else -> throw IOException("session snapshot body")
        }
        try {
            json.decodeFromStream(reader, stream)
        } catch (error: IllegalArgumentException) {
            // SerializationException is one.
            throw IOException("session snapshot body", error)
        }
    }

    /** The first non-blank byte of [stream], left unread; null = an empty body. */
    private fun firstSignificant(stream: java.io.BufferedInputStream): Int? {
        while (true) {
            stream.mark(1)
            val b = stream.read()
            if (b == -1) return null
            if (b != ' '.code && b != '\n'.code && b != '\r'.code && b != '\t'.code) {
                stream.reset()
                return b
            }
        }
    }

    /** One message of the body as a row: an insert's value, null otherwise. */
    private fun rowOf(json: Json, element: JsonElement): SessionEntity? {
        val msg = element as? JsonObject ?: return null
        val operation = (msg["headers"] as? JsonObject)?.get("operation")?.jsonPrimitive?.contentOrNull
        if (operation != null && operation != "insert") return null
        val value = msg["value"] as? JsonObject ?: return null
        return runNonFatal { json.decodeFromJsonElement(SessionEntity.serializer(), value) }.getOrNull()
    }

    /** The message array, each element handed on as it is decoded (never collected). */
    private class RowsReader(private val onElement: (JsonElement) -> Unit) : DeserializationStrategy<Unit> {
        override val descriptor: SerialDescriptor = ListSerializer(JsonElement.serializer()).descriptor

        override fun deserialize(decoder: Decoder) {
            val list = decoder.beginStructure(descriptor)
            while (true) {
                val index = list.decodeElementIndex(descriptor)
                if (index == CompositeDecoder.DECODE_DONE) break
                onElement(list.decodeSerializableElement(descriptor, index, JsonElement.serializer()))
            }
            list.endStructure(descriptor)
        }
    }

    /** `{metadata, data}`: the metadata skipped, the data streamed through [rows]. */
    private class BodyReader(private val rows: RowsReader) : DeserializationStrategy<Unit> {
        override val descriptor: SerialDescriptor = buildClassSerialDescriptor("SubsetBody") {
            element("metadata", JsonElement.serializer().descriptor, isOptional = true)
            element("data", rows.descriptor, isOptional = true)
        }

        override fun deserialize(decoder: Decoder) {
            val body = decoder.beginStructure(descriptor)
            while (true) {
                when (val index = body.decodeElementIndex(descriptor)) {
                    CompositeDecoder.DECODE_DONE -> break
                    1 -> body.decodeSerializableElement(descriptor, 1, rows)
                    else -> body.decodeSerializableElement(descriptor, index, JsonElement.serializer())
                }
            }
            body.endStructure(descriptor)
        }
    }

    /** Whether a snapshot's [incoming] row may replace [local]: a change the
     *  stream applied after the snapshot was taken is newer and stays. */
    fun replaces(local: SessionEntity?, incoming: SessionEntity): Boolean =
        local == null || local.updatedAt <= incoming.updatedAt

    /**
     * One subset read of the children's shape, its body spooled
     * ([SpooledBody]: a big one goes to a temp file, never into one array);
     * the caller closes it. Throws on a failed read.
     */
    internal suspend fun fetch(client: HttpClient, baseUrl: String, token: String, subset: Subset): SpooledBody =
        client.prepareGet("${baseUrl.trimEnd('/')}$CHILDREN_PATH") {
            header("Authorization", "Bearer $token")
            for ((name, value) in query(subset)) parameter(name, value)
        }.execute { response ->
            if (!response.status.isSuccess()) throw IOException("session snapshot ${response.status.value}")
            withContext(Dispatchers.IO) { SpooledBody.of(response.bodyAsChannel().toInputStream(), "subset") }
        }
}

/**
 * #EXP-2744: loads the child sessions a screen reads into the account's
 * `sessions` table (see [SessionShapes]). A read never waits for the
 * children's stream: once the stream holds a cursor (its first poll after a
 * launch or a re-snapshot), the live children and every tree and row this
 * process loaded load again, so no change between a read and the stream's
 * start is lost. A read's row never replaces a newer one the stream wrote.
 */
@Singleton
class SessionRows @Inject constructor(
    private val client: HttpClient,
    private val json: Json,
    private val auth: AuthRepository,
    private val dbs: DatabaseHolder,
) {
    init {
        shared = this
    }

    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)

    private class Account {
        /** The next poll of the stream loads the live children (+ what this process loaded). */
        val reload = AtomicBoolean(true)
        val trees: MutableSet<String> = java.util.Collections.synchronizedSet(LinkedHashSet())
        val ids: MutableSet<String> = ConcurrentHashMap.newKeySet()
        val inflight = ConcurrentHashMap<String, Deferred<Boolean>>()
    }

    private val accounts = ConcurrentHashMap<String, Account>()

    private fun account(accountId: String) = accounts.getOrPut(accountId) { Account() }

    // ── the stream's hooks (SyncManager) ──

    /** [accountId]'s children stream (re)launched: the next poll reloads. */
    fun streamLaunched(accountId: String) {
        account(accountId).reload.set(true)
    }

    /** The stream re-snapshots: its cursor jumps to now, so what it carried
     *  in between is missed; the next poll reloads. */
    fun streamResnapshot(accountId: String) {
        account(accountId).reload.set(true)
    }

    /** A poll of the stream succeeded (its cursor is stored). */
    fun streamPolled(accountId: String) {
        val state = account(accountId)
        if (!state.reload.compareAndSet(true, false)) return
        scope.launch {
            val ok = load(accountId, "re:live", SessionShapes.LIVE)
            val trees = synchronized(state.trees) { state.trees.toList() }
            val treesOk = trees.map { root -> load(accountId, "re:tree:$root", SessionShapes.tree(root)) }.all { it }
            val idsOk = loadIds(accountId, state.ids.toList())
            if (!(ok && treesOk && idsOk)) state.reload.set(true)
        }
    }

    // ── the readers ──

    /** Loads every session of [rootId]'s tree; true once they are here. */
    suspend fun tree(accountId: String, rootId: String): Boolean {
        if (!SessionShapes.isId(rootId)) return true
        val state = account(accountId)
        synchronized(state.trees) {
            state.trees.remove(rootId)
            state.trees.add(rootId)
            while (state.trees.size > MAX_TREES) state.trees.remove(state.trees.first())
        }
        return load(accountId, "tree:$rootId", SessionShapes.tree(rootId))
    }

    /** Loads the rows [ids] names that are not here yet (each asked once per
     *  process: an id the viewer may not see stays unknown); true once done. */
    suspend fun rows(accountId: String, ids: Collection<String>): Boolean {
        val state = account(accountId)
        val wanted = ids.filter { SessionShapes.isId(it) && it !in state.ids }.distinct()
        if (wanted.isEmpty()) return true
        val dao = dbs.database(accountId).sessionDao()
        val missing = wanted.filter { dao.getById(it) == null }
        if (missing.isEmpty()) return true
        state.ids.addAll(missing)
        val ok = loadIds(accountId, missing)
        if (!ok) state.ids.removeAll(missing.toSet())
        return ok
    }

    /** #EXP-2782: a composable's account ([com.exponential.app.data.auth.LocalScreenAccount]; null = the default). */
    fun accountOf(screenAccount: String?): String? = screenAccount ?: auth.defaultAccountId.value

    /** The row [id], loaded first when it is not here; null when it is not visible. */
    suspend fun ensure(accountId: String, id: String): SessionEntity? {
        val dao = dbs.database(accountId).sessionDao()
        dao.getById(id)?.let { return it }
        rows(accountId, listOf(id))
        return dao.getById(id)
    }

    /** #EXP-2746: loads the live sessions targeted at the phone [deviceId]
     *  (its runner's pickup reads them; in the background no shape runs). */
    suspend fun onDevice(accountId: String, deviceId: String, cli: String): Boolean =
        load(accountId, "device:$deviceId:$cli", SessionShapes.onDevice(deviceId, cli))

    /** Fire-and-forget [rows] (a painter asks on the main thread). */
    fun request(accountId: String, ids: Collection<String>) {
        scope.launch { runNonFatal { rows(accountId, ids) } }
    }

    private suspend fun loadIds(accountId: String, ids: List<String>): Boolean =
        SessionShapes.ids(ids).map { subset -> load(accountId, "ids:${subset.params.values.joinToString(",")}", subset) }.all { it }

    /** One subset read, shared by concurrent callers of the same [key]. */
    private suspend fun load(accountId: String, key: String, subset: SessionShapes.Subset): Boolean {
        val state = account(accountId)
        val running = state.inflight[key]
        if (running != null && running.isActive) return running.await()
        val job = scope.async { read(accountId, subset) }
        state.inflight[key] = job
        return try {
            job.await()
        } finally {
            state.inflight.remove(key, job)
        }
    }

    private suspend fun read(accountId: String, subset: SessionShapes.Subset): Boolean = runCatching {
        val account = auth.accounts.value.firstOrNull { it.id == accountId } ?: return@runCatching false
        val token = account.token ?: return@runCatching false
        SessionShapes.fetch(client, account.instanceUrl, token, subset).use { body -> apply(accountId, body) }
        true
    }.getOrElse { error ->
        error.rethrowIfFatal()
        if (error is kotlinx.coroutines.CancellationException) throw error
        android.util.Log.w("SessionRows", "session snapshot failed: ${error.message}")
        false
    }

    /**
     * #ERR-54 / ANDROID-49: applies a spooled subset body in ONE transaction,
     * a row at a time: the decoder hands rows over a small channel, so at
     * most [APPLY_ROWS_BUFFERED] decoded rows are alive, whatever the tree.
     */
    private suspend fun apply(accountId: String, body: SpooledBody) = coroutineScope {
        val rows = Channel<SessionEntity>(APPLY_ROWS_BUFFERED)
        launch(Dispatchers.IO) {
            try {
                body.open().use { input -> SessionShapes.forEachRow(json, input) { rows.trySendBlocking(it).getOrThrow() } }
                rows.close()
            } catch (error: Throwable) {
                rows.close(error)
            }
        }
        val db = dbs.database(accountId)
        val dao = db.sessionDao()
        try {
            db.withTransaction {
                for (row in rows) if (SessionShapes.replaces(dao.getById(row.id), row)) dao.upsert(row)
            }
        } finally {
            // A failed apply stops the decoder (its blocked send fails).
            rows.cancel()
        }
    }

    companion object {
        /** The process's instance, for the painters Hilt does not reach. */
        @Volatile
        var shared: SessionRows? = null
            private set

        /** How many opened trees reload after a re-snapshot. */
        private const val MAX_TREES = 32

        /** Decoded rows waiting for the transaction ([apply]). */
        private const val APPLY_ROWS_BUFFERED = 64
    }
}
