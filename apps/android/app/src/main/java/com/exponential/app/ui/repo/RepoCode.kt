package com.exponential.app.ui.repo

import android.app.DownloadManager
import android.content.Context
import android.net.Uri
import android.os.Build
import android.os.Environment
import android.util.Log
import android.webkit.MimeTypeMap
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import at.exponential.ui.host.MediaOptions
import at.exponential.ui.host.MediaRule
import com.exponential.app.data.api.RepositoriesApi
import com.exponential.app.data.api.TrpcException
import com.exponential.app.data.api.trpcErrorMessage
import com.exponential.app.domain.CodeBlame
import com.exponential.app.domain.CodeBlob
import com.exponential.app.domain.CodeFiles
import com.exponential.app.domain.CodeLastCommits
import com.exponential.app.domain.CodeLog
import com.exponential.app.domain.CodeRef
import com.exponential.app.domain.CodeRefs
import com.exponential.app.domain.CodeTree
import com.exponential.app.domain.CodeView
import com.exponential.app.domain.RepoPage
import com.exponential.app.domain.sanitizeFilename
import com.exponential.app.ui.ci.CiSurface
import com.exponential.app.ui.ci.CiSurfaceHandle
import com.exponential.app.ui.components.FailedAction
import com.exponential.app.ui.issue.openFile
import com.exponential.app.ui.issue.shareFile
import io.ktor.client.HttpClient
import io.ktor.client.plugins.timeout
import io.ktor.client.request.header
import io.ktor.client.request.prepareGet
import io.ktor.client.statement.bodyAsChannel
import io.ktor.http.isSuccess
import io.ktor.utils.io.readAvailable
import java.io.File
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.booleanOrNull
import kotlinx.serialization.json.contentOrNull

// #EXP-2227 (fixtures/code-view.json): the repo page's Code and Commits tabs
// on the phone. The trees are [CodeView]'s (web code-view.ts, replayed by
// CodeViewTest); this file holds their data (tRPC `repositories.refs / tree /
// blob / readme / lastCommits / log / blame / files`), the drill-down stack
// (a folder, a file, Go to file = a pushed page titled `screen.title`; back =
// the page under it) and the events.

/** The Code tab's reads, keyed by `ref` + `path`; a key present = read (null = none). */
data class RepoCodeState(
    val refsLoaded: Boolean = false,
    val refs: CodeRefs? = null,
    /** The drill-down stack; the last is shown. Empty until the refs are read. */
    val stack: List<CodeView.Route> = emptyList(),
    val trees: Map<String, CodeTree?> = emptyMap(),
    val lastCommits: Map<String, CodeLastCommits?> = emptyMap(),
    val readmes: Map<String, CodeBlob?> = emptyMap(),
    val blobs: Map<String, CodeBlob?> = emptyMap(),
    val blames: Map<String, CodeBlame?> = emptyMap(),
    /** By ref. */
    val files: Map<String, CodeFiles?> = emptyMap(),
    val expanded: List<String> = emptyList(),
    /** Go to file's query: the host ranks the paths (code-goto-search). */
    val query: String = "",
    /** #EXP-2236: the Code ref picker's server matches (null = no query). */
    val refMatches: List<CodeRef>? = null,
    val commits: RepoCommitsState = RepoCommitsState(),
)

/** The Commits tab: the ref + path it shows, the pages read (null = loading). */
data class RepoCommitsState(
    val ref: String? = null,
    val path: String = "",
    val log: CodeLog? = null,
    val loadingMore: Boolean = false,
    /** #EXP-2236: the Commits ref picker's server matches (null = no query). */
    val refMatches: List<CodeRef>? = null,
)

/** What an event asks of the screen (the clipboard, a toast, another tab, a file hand-off). */
sealed interface CodeEffect {
    data class Copy(val text: String, val toast: String) : CodeEffect
    data class Tab(val id: String) : CodeEffect
    data class Raw(val blob: CodeBlob) : CodeEffect
    data class Download(val blob: CodeBlob) : CodeEffect
}

private fun codeKey(ref: String, path: String) = "$ref\u0000$path"

private fun JsonObject?.str(key: String): String? = (this?.get(key) as? JsonPrimitive)?.contentOrNull

/**
 * The Code + Commits tabs' state and reads for one repository. [origin] =
 * the account's server (raw / download urls are made absolute with it),
 * [linkBase] = `<origin>/t/<team>/repos/<slug>/` (Copy link), null = unknown.
 */
class RepoCodeController(
    private val scope: CoroutineScope,
    private val api: RepositoriesApi,
    private val repositoryId: String,
    private val accountId: () -> String?,
    private val origin: () -> String?,
    private val linkBase: () -> String?,
    private val fail: (FailedAction) -> Unit,
) {
    private val _state = MutableStateFlow(RepoCodeState())
    val state: StateFlow<RepoCodeState> = _state

    /** Reads in flight (`<kind>:<key>`), so a recomposition never asks twice. */
    private val inFlight = HashSet<String>()
    private var fallbackBranch = "main"
    private var started = false
    /** #EXP-2236: the latest ref search per picker; an older answer is dropped. */
    private var codeRefAsk = 0
    private var commitsRefAsk = 0

    private fun update(change: (RepoCodeState) -> RepoCodeState) {
        _state.value = change(_state.value)
    }

    /** The route shown (before the refs: the root at [fallbackBranch]). */
    fun route(): CodeView.Route = _state.value.stack.lastOrNull() ?: CodeView.Route("tree", fallbackBranch)

    /** #EXP-2742: a link's branch (the Code tab's root) and commit (the
     *  Commits tab's first ref). */
    private var focusRef: String? = null
    private var focusCommit: String? = null

    /** Reads the refs once, then the root at the default branch ([ref] = a
     *  link's branch instead; [commit] = the Commits tab's first ref). */
    fun start(defaultBranch: String, ref: String? = null, commit: String? = null) {
        fallbackBranch = defaultBranch
        if (!started) {
            focusRef = ref
            focusCommit = commit
        }
        if (started) return
        started = true
        loadRefs()
    }

    private fun loadRefs() {
        val account = accountId() ?: return
        scope.launch {
            val refs = try {
                api.codeRefs(account, repositoryId)
            } catch (t: Throwable) {
                if (t is CancellationException) throw t
                fail(FailedAction("load", "the code", trpcErrorMessage(t, ""), retry = { loadRefs() }))
                null
            }
            update { s ->
                val root = CodeView.Route("tree", focusRef ?: refs?.defaultBranch ?: refs?.refs?.firstOrNull()?.name ?: fallbackBranch)
                s.copy(refsLoaded = true, refs = refs, stack = s.stack.ifEmpty { listOf(root) })
            }
            ensure(route())
        }
    }

    /** #EXP-2236: the ref picker's `code-ref-search` {query}: blank = no
     *  matches; else the server's matches (`repositories.refs {query}`),
     *  only the latest answer kept. [commits] = the Commits tab's picker. */
    private fun searchRefs(query: String, commits: Boolean) {
        val asked = if (commits) ++commitsRefAsk else ++codeRefAsk
        fun latest() = asked == (if (commits) commitsRefAsk else codeRefAsk)
        fun store(matches: List<CodeRef>?) = update { s ->
            if (commits) s.copy(commits = s.commits.copy(refMatches = matches)) else s.copy(refMatches = matches)
        }
        val q = query.trim()
        if (q.isEmpty()) return store(null)
        val account = accountId() ?: return
        scope.launch {
            val matches = try {
                api.codeRefs(account, repositoryId, q).refs
            } catch (t: Throwable) {
                if (t is CancellationException) throw t
                if (latest()) fail(FailedAction("search", "the branches", trpcErrorMessage(t, "")))
                return@launch
            }
            if (latest()) store(matches)
        }
    }

    /** One read of [kind] at [key] unless it is read or in flight; a failure toasts and stores none. */
    private fun <T> read(
        kind: String,
        key: String,
        what: String,
        has: (RepoCodeState) -> Boolean,
        fetch: suspend (account: String) -> T?,
        store: (RepoCodeState, T?) -> RepoCodeState,
    ) {
        val account = accountId() ?: return
        if (has(_state.value) || !inFlight.add("$kind:$key")) return
        scope.launch {
            val value = try {
                fetch(account)
            } catch (t: Throwable) {
                if (t is CancellationException) {
                    inFlight.remove("$kind:$key")
                    throw t
                }
                if ((t as? TrpcException)?.status?.value != 404) fail(FailedAction("load", what, trpcErrorMessage(t, "")))
                null
            }
            inFlight.remove("$kind:$key")
            update { store(it, value) }
        }
    }

    /** Raw and download urls absolute on the account's server. */
    private fun absolute(blob: CodeBlob?): CodeBlob? {
        val base = origin()?.trimEnd('/') ?: return blob
        fun abs(url: String) = if (url.startsWith("/") && !url.startsWith("//")) "$base$url" else url
        return blob?.copy(rawUrl = abs(blob.rawUrl), downloadUrl = abs(blob.downloadUrl))
    }

    /** Starts every read [route] shows on the phone. */
    fun ensure(route: CodeView.Route) {
        if (!_state.value.refsLoaded) return
        val (ref, path) = route.ref to route.path
        val key = codeKey(ref, path)
        when (route.kind) {
            "tree" -> {
                read("tree", key, "the folder", { key in it.trees }, { api.codeTree(it, repositoryId, ref, path) }) { s, v -> s.copy(trees = s.trees + (key to v)) }
                read("last", key, "the last commits", { key in it.lastCommits }, { api.codeLastCommits(it, repositoryId, ref, path) }) { s, v -> s.copy(lastCommits = s.lastCommits + (key to v)) }
                read("readme", key, "the README", { key in it.readmes }, { absolute(api.codeReadme(it, repositoryId, ref, path)) }) { s, v -> s.copy(readmes = s.readmes + (key to v)) }
            }
            "blob", "blame" -> {
                read("blob", key, "the file", { key in it.blobs }, { absolute(api.codeBlob(it, repositoryId, ref, path)) }) { s, v -> s.copy(blobs = s.blobs + (key to v)) }
                if (route.kind == "blame") {
                    read("blame", key, "the blame", { key in it.blames }, { api.codeBlame(it, repositoryId, ref, path) }) { s, v -> s.copy(blames = s.blames + (key to v)) }
                }
            }
            "find" -> read("files", ref, "the files", { ref in it.files }, { api.codeFiles(it, repositoryId, ref) }) { s, v -> s.copy(files = s.files + (ref to v)) }
        }
    }

    /** The Code tab's input for the shown route; a field not read yet is `pending`. */
    fun input(repo: CodeView.Repo, now: String, phone: Boolean = true): CodeView.Input {
        val s = _state.value
        val route = route()
        val pending = mutableListOf<String>()
        if (!s.refsLoaded) pending += "refs"
        val key = codeKey(route.ref, route.path)
        fun <T> pick(name: String, map: Map<String, T?>, k: String): T? {
            if (!map.containsKey(k)) {
                pending += name
                return null
            }
            return map[k]
        }
        val tree = route.kind == "tree"
        val file = route.kind == "blob" || route.kind == "blame"
        val lastCommits = when {
            tree -> pick("lastCommits", s.lastCommits, key)
            file -> s.lastCommits[codeKey(route.ref, CodeView.parentPath(route.path))]
            else -> null
        }
        return CodeView.Input(
            repo = repo,
            route = route,
            phone = phone,
            now = now,
            refs = s.refs,
            refMatches = s.refMatches,
            folder = if (tree) pick("folder", s.trees, key) else null,
            lastCommits = lastCommits,
            readme = if (tree) pick("readme", s.readmes, key) else null,
            blob = if (file) pick("blob", s.blobs, key) else null,
            blame = if (route.kind == "blame") pick("blame", s.blames, key) else null,
            files = if (route.kind == "find") pick("files", s.files, route.ref) else s.files[route.ref],
            expanded = s.expanded,
            query = if (route.kind == "find") s.query else "",
            // #EXP-2233: the folder's count (`lastCommits.count`; null = History).
            commitCount = lastCommits?.count,
            pending = pending,
        )
    }

    /** The page under the shown one; false = the root (the repo page's own back). */
    fun pop(): Boolean {
        val stack = _state.value.stack
        if (stack.size <= 1) return false
        update { it.copy(stack = stack.dropLast(1)) }
        ensure(route())
        return true
    }

    val canPop: Boolean get() = _state.value.stack.size > 1

    private fun go(stack: List<CodeView.Route>) {
        update { it.copy(stack = stack) }
        ensure(route())
    }

    private fun push(route: CodeView.Route) {
        val stack = _state.value.stack
        // Back to a page already under this one (a folder above) pops to it.
        val at = stack.indexOfFirst { it.kind == route.kind && it.ref == route.ref && it.path == route.path }
        go(if (at >= 0) stack.subList(0, at + 1) else stack + route)
    }

    private fun replaceTop(route: CodeView.Route) = go(_state.value.stack.dropLast(1) + route)

    private fun open(path: String, kind: String) {
        val ref = route().ref
        when (kind) {
            "dir" -> push(CodeView.Route("tree", ref, path))
            "file" -> {
                val file = CodeView.Route("blob", ref, path, plain = false)
                if (route().kind != "find") return push(file)
                // Go to file's pick takes its place: a file's back is its
                // parent folder, that one's back where Go to file opened.
                val below = _state.value.stack.dropLast(1)
                val parent = CodeView.Route("tree", ref, CodeView.parentPath(path))
                val under = below.lastOrNull()
                val same = under != null && under.kind == "tree" && under.ref == ref && under.path == parent.path
                go(below + (if (same || below.isEmpty()) emptyList() else listOf(parent)) + file)
            }
            // A submodule does nothing.
        }
    }

    /** The Commits tab at [ref] on [path] ('' = the whole ref), first page. */
    fun openCommits(ref: String, path: String) {
        commitsRefAsk++
        update { it.copy(commits = RepoCommitsState(ref = ref, path = path)) }
        loadLog(ref, path, null)
    }

    /** Opens the Commits tab's first read when it has none yet. */
    fun ensureCommits() {
        val c = _state.value.commits
        if (c.ref == null && _state.value.refsLoaded) openCommits(focusCommit ?: route().ref, "")
    }

    private fun loadLog(ref: String, path: String, cursor: String?) {
        val account = accountId() ?: return
        scope.launch {
            val page = try {
                api.codeLog(account, repositoryId, ref, path, cursor = cursor)
            } catch (t: Throwable) {
                if (t is CancellationException) throw t
                fail(FailedAction("load", "the commits", trpcErrorMessage(t, "")))
                null
            }
            update { s ->
                val c = s.commits
                if (c.ref != ref || c.path != path) return@update s
                val log = when {
                    cursor == null -> page ?: CodeLog()
                    page == null -> c.log
                    else -> CodeLog((c.log?.commits.orEmpty()) + page.commits, page.next)
                }
                s.copy(commits = c.copy(log = log, loadingMore = false))
            }
        }
    }

    fun commitsInput(repo: CodeView.Repo, utcOffsetMinutes: Int, phone: Boolean = true): CodeView.CommitsInput {
        val s = _state.value
        val c = s.commits
        val pending = buildList {
            if (!s.refsLoaded) add("refs")
            if (c.log == null) add("log")
        }
        return CodeView.CommitsInput(
            repo = repo,
            ref = c.ref ?: route().ref,
            path = c.path,
            phone = phone,
            utcOffsetMinutes = utcOffsetMinutes,
            refs = s.refs,
            refMatches = c.refMatches,
            log = c.log,
            loadingMore = c.loadingMore,
            pending = pending,
        )
    }

    /** A Code tab event (code-view.json `$comment` Events); [cloneUrl] = what Clone copies. */
    fun onCodeEvent(name: String, context: JsonObject?, payload: JsonObject?, cloneUrl: String): CodeEffect? {
        val value = payload.str("value") ?: context.str("value")
        val route = route()
        val blob = _state.value.blobs[codeKey(route.ref, route.path)]
        when (name) {
            CodeView.Events.REF -> value?.takeIf { it != route.ref }?.let { ref ->
                // The same path at the other ref, every page of the stack.
                go(_state.value.stack.map { it.copy(ref = ref, selection = null) })
            }
            CodeView.Events.OPEN -> {
                val path = context.str("path") ?: value ?: return null
                open(path, context.str("kind") ?: "file")
            }
            CodeView.Events.GOTO -> {
                update { it.copy(query = "") }
                push(CodeView.Route("find", route.ref))
            }
            CodeView.Events.REF_SEARCH -> searchRefs(payload.str("query") ?: context.str("query") ?: return null, commits = false)
            CodeView.Events.GOTO_SEARCH -> {
                val query = payload.str("query") ?: context.str("query") ?: return null
                update { it.copy(query = query) }
            }
            CodeView.Events.CLONE -> return CodeEffect.Copy(cloneUrl, CodeView.Copy.COPIED_CLONE)
            CodeView.Events.BRANCHES -> return CodeEffect.Tab(RepoPage.TAB_BRANCHES)
            CodeView.Events.HISTORY -> return history(route.ref, context.str("path") ?: route.path)
            CodeView.Events.MODE -> when (value) {
                "blame" -> replaceTop(route.copy(kind = "blame"))
                "preview" -> replaceTop(route.copy(kind = "blob", plain = false))
                "code" -> replaceTop(route.copy(kind = "blob", plain = CodeView.isMarkdownPath(route.path)))
            }
            CodeView.Events.FILE -> {
                val file = blob ?: return null
                when (context.str("action") ?: value) {
                    "raw" -> return CodeEffect.Raw(file)
                    "download" -> return CodeEffect.Download(file)
                    "copy" -> return file.text?.let { CodeEffect.Copy(it, CodeView.Copy.COPIED_FILE) }
                    "link" -> {
                        val base = linkBase() ?: return null
                        // The permalink: the file at its commit (web `code-file` link).
                        val sha = file.commit.ifEmpty { route.ref }
                        return CodeEffect.Copy(base + CodeView.codeHref("blob", sha, route.path, route.selection), CodeView.Copy.COPIED_LINK)
                    }
                    "history" -> return history(route.ref, route.path)
                }
            }
            CodeView.Events.COPY_PATH -> return CodeEffect.Copy(context.str("path") ?: route.path, CodeView.Copy.COPIED_PATH)
            CodeView.Events.SELECT -> {
                val anchor = payload.str("anchor") ?: context.str("anchor") ?: return null
                // The URL hash, replaced (no new page).
                update { s -> s.copy(stack = s.stack.dropLast(1) + route.copy(selection = anchor.removePrefix("#").ifEmpty { null })) }
            }
            // Wide only (the left Tree); harmless here.
            CodeView.Events.TREE_SELECT -> (payload.str("id") ?: context.str("id"))?.let { open(it, "file") }
            CodeView.Events.TREE_TOGGLE -> {
                val id = payload.str("id") ?: context.str("id") ?: return null
                val openFolder = (payload?.get("open") as? JsonPrimitive)?.booleanOrNull ?: true
                update { s -> s.copy(expanded = if (openFolder) (s.expanded + id).distinct() else s.expanded - id) }
            }
        }
        return null
    }

    private fun history(ref: String, path: String): CodeEffect {
        openCommits(ref, path)
        return CodeEffect.Tab(RepoPage.TAB_COMMITS)
    }

    /** A Commits tab event: the ref picker, a commit (its tree on the Code tab), Load more. */
    fun onCommitsEvent(name: String, context: JsonObject?, payload: JsonObject?): CodeEffect? {
        val c = _state.value.commits
        when (name) {
            CodeView.Events.REF -> (payload.str("value") ?: context.str("value"))?.let { openCommits(it, c.path) }
            CodeView.Events.REF_SEARCH -> searchRefs(payload.str("query") ?: context.str("query") ?: return null, commits = true)
            CodeView.Events.COMMIT -> {
                val sha = context.str("sha") ?: return null
                go(listOf(CodeView.Route("tree", sha)))
                return CodeEffect.Tab(RepoPage.TAB_CODE)
            }
            CodeView.Events.MORE -> {
                val next = c.log?.next ?: return null
                val ref = c.ref ?: return null
                if (c.loadingMore) return null
                update { it.copy(commits = c.copy(loadingMore = true)) }
                loadLog(ref, c.path, next)
            }
        }
        return null
    }
}

/** The media policy of the Code tab's surface: the session bearer rides the
 *  server's own raw endpoint (and attachments), never another host. */
internal fun codeMediaOptions(origin: String?, token: String?): MediaOptions? {
    val base = origin?.trimEnd('/') ?: return null
    val auth = token?.let { mapOf("Authorization" to "Bearer $it") }
    return MediaOptions(
        baseUrl = base,
        rules = if (auth != null) listOf(MediaRule("$base/api/repos/", auth), MediaRule("$base/api/attachments/", auth)) else emptyList(),
        schemes = listOfNotNull("https", base.substringBefore("://").takeIf { it == "http" }),
        allowPrivate = cardAllowPrivate(base),
    )
}

/** A VAPP-107 private host the dev / self-hosted LAN instance opts back in (its own host only). */
private fun cardAllowPrivate(origin: String): List<String>? =
    runCatching { java.net.URI(origin).host }.getOrNull()
        ?.removePrefix("[")?.removeSuffix("]")
        ?.takeIf { it.isNotEmpty() }
        ?.let { listOf(it.lowercase()) }

/** The Code tab's genUI tree, painted like the CI surfaces; every event to [onEvent]. */
@Composable
internal fun RepoCodeSurface(
    surfaceId: String,
    tree: JsonObject,
    mediaOptions: MediaOptions?,
    testTag: String,
    onEvent: (name: String, context: JsonObject?, payload: JsonObject?) -> Unit,
) {
    val handle = remember(surfaceId) { CiSurfaceHandle() }
    // #EXP-2235: Go to file opens with its field focused (the SearchList
    // appears once the files are read): its `search` part, whose id follows
    // the list's (`code-find.list` wide, `code-find` on phones).
    val field = remember(tree) { searchListId(tree)?.let { "$it.search" } }
    LaunchedEffect(surfaceId, field) {
        field?.let { handle.requestFocus(it) }
    }
    CiSurface(
        surfaceId = surfaceId,
        tree = tree,
        modifier = Modifier.fillMaxWidth().testTag(testTag),
        handle = handle,
        mediaOptions = mediaOptions,
        onAction = onEvent,
    )
}

/** The id of the tree's SearchList (Go to file), null when it shows none. */
internal fun searchListId(node: JsonElement): String? = when (node) {
    is JsonObject -> if ((node["component"] as? JsonPrimitive)?.contentOrNull == "SearchList") (node["id"] as? JsonPrimitive)?.contentOrNull
    else node.values.firstNotNullOfOrNull { searchListId(it) }
    is JsonArray -> node.firstNotNullOfOrNull { searchListId(it) }
    else -> null
}

// ── Raw / Download: the raw endpoint needs the session ─────────────────

private const val CODE_TRANSFER_TIMEOUT_MS = 300_000L

/** The mime type a viewer gets for [blob]. */
private fun codeMime(blob: CodeBlob): String = when {
    blob.kind == "image" && !blob.mime.isNullOrEmpty() -> blob.mime
    blob.kind == "text" || blob.kind == "too_large" -> "text/plain"
    else -> MimeTypeMap.getSingleton().getMimeTypeFromExtension(CodeView.baseName(blob.path).substringAfterLast('.', "").lowercase())
        ?: "application/octet-stream"
}

private fun sameInstance(url: String, origin: String?): Boolean {
    val base = origin?.trimEnd('/') ?: return false
    return url == base || url.startsWith("$base/")
}

/** The blob's bytes in the cache (the FileProvider's `attachments/` tree), streamed with the bearer. */
private suspend fun fetchCodeFile(client: HttpClient, context: Context, url: String, blob: CodeBlob, origin: String?, token: String?): File =
    withContext(Dispatchers.IO) {
        val dir = File(context.cacheDir, "attachments/code/${blob.sha.ifEmpty { blob.commit }.take(40)}").apply { mkdirs() }
        val file = File(dir, sanitizeFilename(CodeView.baseName(blob.path)))
        if (file.exists() && file.length() > 0) return@withContext file
        val part = File(dir, "${file.name}.part")
        client.prepareGet(url) {
            timeout { requestTimeoutMillis = CODE_TRANSFER_TIMEOUT_MS }
            if (token != null && sameInstance(url, origin)) header("Authorization", "Bearer $token")
        }.execute { response ->
            if (!response.status.isSuccess()) {
                Log.w("RepoCode", "raw HTTP ${response.status.value}")
                throw TrpcException("The file could not be downloaded (HTTP ${response.status.value})", response.status)
            }
            val channel = response.bodyAsChannel()
            val buffer = ByteArray(64 * 1024)
            part.outputStream().use { out ->
                while (true) {
                    val read = channel.readAvailable(buffer, 0, buffer.size)
                    if (read < 0) break
                    out.write(buffer, 0, read)
                }
            }
        }
        part.renameTo(file)
        file
    }

/** Raw: the file's bytes handed to a viewer app (GitHub's raw page). */
internal suspend fun openCodeRaw(client: HttpClient, context: Context, blob: CodeBlob, origin: String?, token: String?) {
    val file = fetchCodeFile(client, context, blob.rawUrl, blob, origin, token)
    openFile(context, file, codeMime(blob))
}

/** Download: into Downloads through the system's download manager (the
 *  bearer as its header; Android 10+), else the file to a share target. */
internal suspend fun downloadCode(client: HttpClient, context: Context, blob: CodeBlob, origin: String?, token: String?) {
    val name = sanitizeFilename(CodeView.baseName(blob.path))
    if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
        val request = DownloadManager.Request(Uri.parse(blob.downloadUrl))
            .setTitle(name)
            .setMimeType(codeMime(blob))
            .setNotificationVisibility(DownloadManager.Request.VISIBILITY_VISIBLE_NOTIFY_COMPLETED)
            .setDestinationInExternalPublicDir(Environment.DIRECTORY_DOWNLOADS, name)
        if (token != null && sameInstance(blob.downloadUrl, origin)) request.addRequestHeader("Authorization", "Bearer $token")
        val manager = context.getSystemService(Context.DOWNLOAD_SERVICE) as DownloadManager
        manager.enqueue(request)
        return
    }
    val file = fetchCodeFile(client, context, blob.downloadUrl, blob, origin, token)
    shareFile(context, file, codeMime(blob))
}
