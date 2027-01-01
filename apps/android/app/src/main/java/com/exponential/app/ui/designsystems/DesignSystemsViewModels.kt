package com.exponential.app.ui.designsystems

import android.content.Context
import android.net.Uri
import android.provider.OpenableColumns
import androidx.lifecycle.SavedStateHandle
import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import com.exponential.app.data.ARG_TEAM
import com.exponential.app.data.api.DesignSystemsApi
import com.exponential.app.data.api.IssueImagesApi
import com.exponential.app.data.api.SessionsSendInput
import com.exponential.app.data.api.TrpcException
import com.exponential.app.data.api.parseDesignSystemDocument
import com.exponential.app.data.api.trpcErrorMessage
import com.exponential.app.data.auth.AuthRepository
import com.exponential.app.data.db.AppEntity
import com.exponential.app.data.db.DatabaseHolder
import com.exponential.app.data.db.DesignSystemDefaultEntity
import com.exponential.app.data.db.DesignSystemEntity
import com.exponential.app.data.db.accountDatabaseFlow
import com.exponential.app.data.db.scopedQuery
import com.exponential.app.data.screenTeamFlow
import com.exponential.app.domain.DesignSystemPages
import com.exponential.app.ui.components.FailedAction
import com.exponential.app.ui.steer.SessionSender
import com.exponential.app.ui.steer.steerDeviceFlow
import dagger.hilt.android.lifecycle.HiltViewModel
import dagger.hilt.android.qualifiers.ApplicationContext
import javax.inject.Inject
import javax.inject.Singleton
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.SharingStarted
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.emitAll
import kotlinx.coroutines.flow.filterNotNull
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.flatMapLatest
import kotlinx.coroutines.flow.flow
import kotlinx.coroutines.flow.flowOf
import kotlinx.coroutines.flow.flowOn
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.flow.stateIn
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeoutOrNull
import kotlinx.serialization.json.JsonObject

// #EXP-2329 (design-system-pages.json): the design systems' pages on a phone.
// THE LIST reads the team's synced `design_systems` + `design_system_defaults`
// rows; THE SPECIMEN PAGE and THE EDITOR read one synced row (its draft rides
// the shape) and fetch a published version's document with
// `designSystems.get`. Every member writes.

/** The team default of a team's defaults rows (repository null). */
internal fun teamDefaultId(rows: List<DesignSystemDefaultEntity>): String? =
    rows.firstOrNull { it.repositoryId == null && it.state != "none" }?.designSystemId

/**
 * THE EDITOR CHAT's send (design-system-pages.json EDITOR CHAT), shared by
 * the editor's composer and the list's screenshot import: `sessions.send
 * {designSystemId, deviceId, text, attachmentIds}` on the viewer's default
 * online device (else the first online one); none online = [NoDeviceException].
 */
@Singleton
class DesignSystemChatSender @Inject constructor(
    private val auth: AuthRepository,
    private val holder: DatabaseHolder,
    private val sender: SessionSender,
    private val images: IssueImagesApi,
    @ApplicationContext private val context: Context,
) {
    class NoDeviceException : Exception(DesignSystemPages.Copy.NO_DEVICE)

    /** #EXP-2782: the server holding [teamId] (no active account). */
    private suspend fun accountOf(teamId: String): String? =
        com.exponential.app.data.db.teamAccount(auth, holder, teamId) ?: auth.defaultAccountId.value

    /** The device a new editor chat starts on (null = none online). */
    suspend fun device(teamId: String): String? {
        val account = accountOf(teamId)
        val me = auth.accounts.value.firstOrNull { it.id == account }?.userId
        val devices = withTimeoutOrNull(5_000) {
            steerDeviceFlow(accountDatabaseFlow(flowOf(account), holder), flowOf(teamId), flowOf(me)).filterNotNull().first()
        // #EXP-2746: never a phone (it runs only the launch composer's `local`).
        }.orEmpty().filter { it.pickable && !it.isPhone }
        return (devices.firstOrNull { it.isDefault } ?: devices.firstOrNull())?.deviceId
    }

    /** One image picked from the photo picker, uploaded for a session not
     *  started yet (the team's session files); its attachment id. */
    suspend fun uploadPicture(teamId: String, uri: Uri): Pair<String, String> {
        val accountId = accountOf(teamId) ?: throw TrpcException("Not signed in")
        val (bytes, name, type) = withContext(Dispatchers.IO) {
            val resolver = context.contentResolver
            val type = resolver.getType(uri) ?: "image/png"
            val name = resolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)?.use { c ->
                if (c.moveToFirst()) c.getString(0) else null
            } ?: "screenshot.png"
            val bytes = resolver.openInputStream(uri)?.use { it.readBytes() } ?: throw TrpcException("Couldn't read the picture")
            Triple(bytes, name, type)
        }
        return images.uploadTeamSessionImage(accountId, teamId, bytes, name, type).id to name
    }

    /** Send [text] (+ [attachmentIds]) into the viewer's editor chat of the
     *  system; the chat's root session id. */
    suspend fun send(designSystemId: String, teamId: String, text: String, attachmentIds: List<String> = emptyList()): String {
        val device = device(teamId) ?: throw NoDeviceException()
        return sender.send(SessionsSendInput.toDesignSystem(designSystemId, text, device, attachmentIds), accountOf(teamId)).sessionId
    }
}

/** THE LIST (`team/{teamId}/design-systems`) + the New menu's actions. */
@OptIn(ExperimentalCoroutinesApi::class)
@HiltViewModel
class DesignSystemsListViewModel @Inject constructor(
    savedStateHandle: SavedStateHandle,
    private val auth: AuthRepository,
    holder: DatabaseHolder,
    private val api: DesignSystemsApi,
    private val chat: DesignSystemChatSender,
) : ViewModel() {
    /** #EXP-2782: the account this screen shows: its route's, else the default. */
    private val screenAccountId: kotlinx.coroutines.flow.StateFlow<String?> =
        com.exponential.app.data.auth.screenAccountId(auth, savedStateHandle)


    private val dbFlow = accountDatabaseFlow(screenAccountId, holder)

    val teamId: StateFlow<String?> = screenTeamFlow(dbFlow, savedStateHandle)
        .stateIn(viewModelScope, SharingStarted.Eagerly, savedStateHandle.get<String>(ARG_TEAM))

    /** THE LIST's rows (`listRows`); null = still loading. */
    val rows: StateFlow<List<DesignSystemPages.ListRow>?> = combine(
        dbFlow.scopedQueryTeam(teamId) { db, team -> db.designSystemDao().observeByTeam(team) },
        dbFlow.scopedQueryTeam(teamId) { db, team -> db.designSystemDefaultDao().observeByTeam(team) },
    ) { rows, defaults ->
        rows?.let {
            DesignSystemPages.listRows(
                it.map { row -> DesignSystemPages.ListInput(row.id, row.name, row.description, row.publishedVersion ?: 0, row.hasDraft) },
                teamDefaultId(defaults.orEmpty()),
            )
        }
    }.flowOn(Dispatchers.Default).stateIn(viewModelScope, SharingStarted.WhileSubscribed(5_000), null)

    /** The import sheet's `app` Select: the team's live apps by name. */
    val apps: StateFlow<List<AppEntity>> = combine(
        dbFlow.scopedQuery(emptyList<AppEntity>()) { it.appDao().observeAll() },
        teamId,
    ) { rows, team -> rows.filter { it.teamId == team && it.deletedAt == null }.sortedBy { it.name.lowercase() } }
        .flowOn(Dispatchers.Default).stateIn(viewModelScope, SharingStarted.WhileSubscribed(5_000), emptyList())

    private val _busy = MutableStateFlow(false)
    val busy: StateFlow<Boolean> = _busy

    private val _failure = MutableStateFlow<FailedAction?>(null)
    val failure: StateFlow<FailedAction?> = _failure
    fun clearFailure() {
        _failure.value = null
    }

    private val _toast = MutableStateFlow<String?>(null)
    val toast: StateFlow<String?> = _toast
    fun clearToast() {
        _toast.value = null
    }

    private fun run(verb: String, thing: String, block: suspend (accountId: String, teamId: String) -> Unit) {
        if (_busy.value) return
        val accountId = screenAccountId.value ?: return
        val team = teamId.value ?: return
        _busy.value = true
        viewModelScope.launch {
            try {
                block(accountId, team)
            } catch (t: Throwable) {
                if (t is CancellationException) throw t
                _failure.value = when (t) {
                    is DesignSystemChatSender.NoDeviceException -> FailedAction(verb, thing, title = DesignSystemPages.Copy.NO_DEVICE)
                    else -> FailedAction(verb, thing, trpcErrorMessage(t, "")) { run(verb, thing, block) }
                }
            } finally {
                _busy.value = false
            }
        }
    }

    /** NEW: `designSystems.create {teamId}` (no name), then its editor. */
    fun create(onOpen: (id: String, tab: String?) -> Unit) = run("create", "the design system") { accountId, team ->
        onOpen(api.create(accountId, team), null)
    }

    /** A paste / app / package import: toast, then the editor on Details. */
    fun import(kind: String, name: String, content: String?, appId: String?, onOpen: (id: String, tab: String?) -> Unit) =
        run("import", "the design system") { accountId, team ->
            val imported = api.import(accountId, team, kind, name = name, content = content, appId = appId)
            _toast.value = DesignSystemPages.importedToast(imported.warnings)
            onOpen(imported.id, "details")
        }

    /** SCREENSHOT: import kind screenshot (its file name), then the editor on
     *  Chat, the picture sent with `imports.screenshotPrompt` as the first message. */
    fun importScreenshot(uri: Uri, onOpen: (id: String, tab: String?) -> Unit) =
        run("import", "the screenshot") { accountId, team ->
            val (attachmentId, fileName) = chat.uploadPicture(team, uri)
            val imported = api.import(accountId, team, "screenshot", fileName = fileName)
            // Sent BEFORE the editor opens, so its `editorSession` finds the chat.
            try {
                chat.send(imported.id, team, DesignSystemPages.Imports.SCREENSHOT_PROMPT, listOf(attachmentId))
            } finally {
                onOpen(imported.id, "chat")
            }
        }
}

/** The team flow's per-team query (null while there is no db or team). */
@OptIn(ExperimentalCoroutinesApi::class)
private fun <T> kotlinx.coroutines.flow.Flow<com.exponential.app.data.db.ExponentialDatabase?>.scopedQueryTeam(
    team: kotlinx.coroutines.flow.Flow<String?>,
    query: (com.exponential.app.data.db.ExponentialDatabase, String) -> kotlinx.coroutines.flow.Flow<T>,
): kotlinx.coroutines.flow.Flow<T?> = combine(this, team) { db, t -> db to t }
    .flatMapLatest { (db, t) -> if (db == null || t == null) flowOf(null) else query(db, t) }

/** How long a system with no synced row waits before "not found" (web `SYNC_GRACE_MS`). */
private const val SYNC_GRACE_MS = 4_000L

/** The edited (unsaved) state of THE EDITOR. */
data class DesignSystemEdit(
    val document: JsonObject,
    val name: String,
    val description: String,
    val unlink: List<String> = emptyList(),
)

/**
 * THE SPECIMEN PAGE (`design-system/{designSystemId}`) and THE
 * EDITOR (`design-system-editor/{designSystemId}?tab=`): one synced row, the
 * picked version's document, the team default, and the editor's edits.
 */
@OptIn(ExperimentalCoroutinesApi::class)
@HiltViewModel
class DesignSystemViewModel @Inject constructor(
    savedStateHandle: SavedStateHandle,
    private val auth: AuthRepository,
    holder: DatabaseHolder,
    private val api: DesignSystemsApi,
    private val chat: DesignSystemChatSender,
) : ViewModel() {
    /** #EXP-2782: the account this screen shows: its route's, else the default. */
    private val screenAccountId: kotlinx.coroutines.flow.StateFlow<String?> =
        com.exponential.app.data.auth.screenAccountId(auth, savedStateHandle)


    val id: String = savedStateHandle.get<String>("designSystemId").orEmpty()

    /** The editor's requested tab (`?tab=`, `editorTab` picks). */
    val requestedTab: String? = savedStateHandle.get<String>(DesignSystemPages.TAB_SEARCH)?.takeIf { it.isNotEmpty() }

    private val dbFlow = accountDatabaseFlow(screenAccountId, holder)

    /** The live synced row; null while syncing or once deleted ([missing]). */
    val row: StateFlow<DesignSystemEntity?> =
        dbFlow.scopedQuery<DesignSystemEntity?>(null) { it.designSystemDao().observeById(id) }
            .distinctUntilChanged()
            .flowOn(Dispatchers.Default).stateIn(viewModelScope, SharingStarted.Eagerly, null)

    private val teamId: StateFlow<String?> = row.map { it?.teamId }.filterNotNull()
        .stateIn(viewModelScope, SharingStarted.Eagerly, null)

    /** This system IS the team default. */
    val isDefault: StateFlow<Boolean> = combine(dbFlow, teamId) { db, team -> db to team }
        .flatMapLatest { (db, team) ->
            if (db == null || team == null) flowOf(emptyList()) else db.designSystemDefaultDao().observeByTeam(team)
        }
        .map { teamDefaultId(it) == id }
        .flowOn(Dispatchers.Default).stateIn(viewModelScope, SharingStarted.WhileSubscribed(5_000), false)

    // ── The specimen page: the version Select + mode ────────────────────

    private val _version = MutableStateFlow<Int?>(null)
    private var versionPicked = false
    /** The picked version (null = the draft). */
    val version: StateFlow<Int?> = _version

    private val _mode = MutableStateFlow(DesignSystemPages.DEFAULT_MODE)
    val mode: StateFlow<String> = _mode
    fun pickMode(mode: String) {
        _mode.value = mode
    }

    /** A published version's fetched document (number → document). */
    private val fetched = MutableStateFlow<Map<Int, JsonObject>>(emptyMap())
    private val _loadFailed = MutableStateFlow(false)
    val loadFailed: StateFlow<Boolean> = _loadFailed

    init {
        // The Select opens on its FIRST option: the draft while there is one,
        // else the newest published version.
        viewModelScope.launch {
            row.filterNotNull().collect { r ->
                if (!versionPicked) {
                    _version.value = if (r.hasDraft) null else (r.publishedVersion ?: 0).takeIf { it > 0 }
                }
                if (!r.hasDraft) (r.publishedVersion ?: 0).takeIf { it > 0 }?.let(::fetch)
            }
        }
    }

    fun pickVersion(version: Int?) {
        versionPicked = true
        _version.value = version
        _loadFailed.value = false
        version?.let(::fetch)
    }

    private fun fetch(number: Int) {
        if (fetched.value.containsKey(number)) return
        val accountId = screenAccountId.value ?: return
        viewModelScope.launch {
            try {
                val read = api.get(accountId, id, number)
                fetched.value = fetched.value + (number to read.document)
            } catch (t: Throwable) {
                if (t is CancellationException) throw t
                if (_version.value == number) {
                    _loadFailed.value = true
                    _failure.value = FailedAction("load", "the design system", trpcErrorMessage(t, "")) { pickVersion(number) }
                }
            }
        }
    }

    /** The picked version's document (null = loading / failed). */
    val document: StateFlow<JsonObject?> = combine(row, _version, fetched) { r, v, docs ->
        when {
            r == null -> null
            v == null -> parseDesignSystemDocument(r.draft)
            else -> docs[v]
        }
    }.flowOn(Dispatchers.Default).stateIn(viewModelScope, SharingStarted.WhileSubscribed(5_000), null)

    // ── The editor ─────────────────────────────────────────────────────

    /** What the editor starts from: the draft, else the newest published. */
    val saved: StateFlow<DesignSystemEdit?> = combine(row, fetched) { r, docs ->
        if (r == null) {
            null
        } else {
            val doc = parseDesignSystemDocument(r.draft) ?: docs[r.publishedVersion ?: 0]
            doc?.let { DesignSystemEdit(it, r.name, r.description) }
        }
    }.distinctUntilChanged().stateIn(viewModelScope, SharingStarted.Eagerly, null)

    private val _edit = MutableStateFlow<DesignSystemEdit?>(null)
    /** The edited (unsaved) state; null until the saved row lands. */
    val edit: StateFlow<DesignSystemEdit?> = _edit

    /** The editor's preview + tokens mode (the colour group's Segmented). */
    private val _editorMode = MutableStateFlow(DesignSystemPages.DEFAULT_MODE)
    val editorMode: StateFlow<String> = _editorMode
    fun pickEditorMode(mode: String) {
        _editorMode.value = mode
    }

    init {
        // A synced change while NOT dirty (the chat's agent saved) = the new
        // draft at once; while dirty the edits stay.
        viewModelScope.launch {
            var last: DesignSystemEdit? = null
            saved.collect { next ->
                val current = _edit.value
                if (current == null || current == last) _edit.value = next
                last = next
            }
        }
    }

    val dirty: StateFlow<Boolean> = combine(_edit, saved) { e, s ->
        e != null && s != null && (e.document != s.document || e.name != s.name || e.description != s.description || e.unlink.isNotEmpty())
    }.stateIn(viewModelScope, SharingStarted.Eagerly, false)

    fun change(transform: (DesignSystemEdit) -> DesignSystemEdit) {
        _edit.value = _edit.value?.let(transform)
    }

    fun setField(path: String, value: kotlinx.serialization.json.JsonElement?) =
        change { it.copy(document = DesignSystemPages.setField(it.document, path, _editorMode.value, value)) }

    fun unlink(ref: String) = change { it.copy(document = DesignSystemPages.withoutSource(it.document, ref), unlink = (it.unlink + ref).distinct()) }

    // ── Writes ─────────────────────────────────────────────────────────

    private val _busy = MutableStateFlow(false)
    val busy: StateFlow<Boolean> = _busy

    /** #EXP-3001: no such system: its row went away (never while its own
     *  Delete runs), or none came within the sync grace. */
    val missing: StateFlow<Boolean> = flow {
        withTimeoutOrNull(SYNC_GRACE_MS) { row.filterNotNull().first() }
        emitAll(combine(row, _busy) { r, busy -> r == null && !busy })
    }.stateIn(viewModelScope, SharingStarted.Eagerly, false)

    private val _failure = MutableStateFlow<FailedAction?>(null)
    val failure: StateFlow<FailedAction?> = _failure
    fun clearFailure() {
        _failure.value = null
    }

    private val _toast = MutableStateFlow<String?>(null)
    val toast: StateFlow<String?> = _toast
    fun clearToast() {
        _toast.value = null
    }

    private fun write(verb: String, thing: String, block: suspend (accountId: String, row: DesignSystemEntity) -> Unit) {
        if (_busy.value) return
        val accountId = screenAccountId.value ?: return
        val r = row.value ?: return
        _busy.value = true
        viewModelScope.launch {
            try {
                block(accountId, r)
            } catch (t: Throwable) {
                if (t is CancellationException) throw t
                val message = if ((t as? TrpcException)?.code == "CONFLICT") DesignSystemPages.ERROR_REVISION_CONFLICT else trpcErrorMessage(t, "")
                _failure.value = FailedAction(verb, thing, message)
            } finally {
                _busy.value = false
            }
        }
    }

    /** SAVE: `designSystems.update` against the saved revision. */
    fun save() = write("save", "the design system") { accountId, r ->
        val e = _edit.value ?: return@write
        val s = saved.value
        api.update(
            accountId,
            id,
            expectedRevision = r.revision ?: 1,
            document = e.document,
            name = e.name.trim().takeIf { it.isNotEmpty() && it != s?.name },
            description = e.description.takeIf { it != s?.description },
            unlink = e.unlink,
        )
        // The synced row follows; until then the edits ARE the saved state.
        _edit.value = e.copy(unlink = emptyList())
        _toast.value = DesignSystemPages.Copy.SAVED_TOAST
    }

    fun publish() = write("publish", "the design system") { accountId, r ->
        val n = api.publish(accountId, id, r.revision ?: 1)
        _toast.value = DesignSystemPages.publishedToast(n)
        if (!versionPicked) _version.value = n.takeIf { it > 0 }
    }

    fun setDefault(on: Boolean) = write("change", "the team default") { accountId, r ->
        api.setTeamDefault(accountId, r.teamId, if (on) id else null)
    }

    fun delete(onDeleted: (teamId: String) -> Unit) = write("delete", "the design system") { accountId, r ->
        api.delete(accountId, id)
        onDeleted(r.teamId)
    }

    // ── The editor chat ────────────────────────────────────────────────

    private val _sessionId = MutableStateFlow<String?>(null)
    /** The viewer's editor chat root (null = none yet). */
    val sessionId: StateFlow<String?> = _sessionId

    private val _sending = MutableStateFlow(false)
    val sending: StateFlow<Boolean> = _sending

    /** `designSystems.editorSession {id}` (on the editor's open). */
    fun loadEditorSession() {
        val accountId = screenAccountId.value ?: return
        viewModelScope.launch {
            runCatching { api.editorSession(accountId, id) }
                .onSuccess { found -> if (found != null) _sessionId.value = found }
        }
    }

    /** The composer's send (no chat yet = a new root on the default device). */
    fun send(text: String, onSent: () -> Unit) {
        if (text.isBlank() || _sending.value) return
        val team = row.value?.teamId ?: return
        _sending.value = true
        viewModelScope.launch {
            try {
                _sessionId.value = chat.send(id, team, text)
                onSent()
            } catch (t: Throwable) {
                if (t is CancellationException) throw t
                _failure.value = if (t is DesignSystemChatSender.NoDeviceException) {
                    FailedAction("send", "the message", title = DesignSystemPages.Copy.NO_DEVICE)
                } else {
                    FailedAction("send", "the message", trpcErrorMessage(t, "")) { send(text, onSent) }
                }
            } finally {
                _sending.value = false
            }
        }
    }
}
