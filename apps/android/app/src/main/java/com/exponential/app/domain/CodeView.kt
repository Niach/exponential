package com.exponential.app.domain

import java.time.Instant
import java.time.ZoneOffset
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive

// ── the Code tab's data (web lib/ecode/code-types.ts; tRPC `repositories.*`) ──

/** One branch or tag (`refs`). */
@Serializable
data class CodeRef(val name: String, val kind: String, val sha: String)

/** A repo's branches and tags (`repositories.refs`): #EXP-2236 ONE page
 *  (the first, or a query's matches) with the repo's counts; an older
 *  server without the counts = the page's own. */
@Serializable
data class CodeRefs(
    val defaultBranch: String? = null,
    val refs: List<CodeRef> = emptyList(),
    val branchCount: Int = refs.count { it.kind == "branch" },
    val tagCount: Int = refs.count { it.kind == "tag" },
)

/** One entry directly in a folder (`tree`): kind file | dir | symlink | submodule. */
@Serializable
data class CodeTreeEntry(
    val name: String,
    val path: String,
    val kind: String,
    val sha: String = "",
    val size: Long? = null,
    val mode: String = "",
)

/** One folder at a commit (`repositories.tree`). */
@Serializable
data class CodeTree(val commit: String, val path: String, val sha: String = "", val entries: List<CodeTreeEntry> = emptyList())

/** A commit as the Code tab shows it. */
@Serializable
data class CodeCommit(
    val sha: String,
    val message: String,
    val authorName: String? = null,
    val authorEmail: String? = null,
    val authorLogin: String? = null,
    val authorAvatarUrl: String? = null,
    val authoredAt: String,
)

/** The last commit touching each entry of one folder (`repositories.lastCommits`). */
@Serializable
data class CodeLastCommits(
    val commit: String,
    val path: String,
    val folder: CodeCommit? = null,
    val entries: Map<String, CodeCommit?> = emptyMap(),
    /** #EXP-2233: the commits reachable from `commit` touching `path` (the root's `N commits`); null = unknown. */
    val count: Int? = null,
)

/** One page of a path's history (`repositories.log`); `count` = the path's whole history length. */
@Serializable
data class CodeLog(val commits: List<CodeCommit> = emptyList(), val next: String? = null, val count: Int? = null)

@Serializable
data class CodeBlameRange(val startLine: Int, val endLine: Int, val commit: CodeCommit)

/** A file's blame (`repositories.blame`). */
@Serializable
data class CodeBlame(val commit: String, val path: String, val ranges: List<CodeBlameRange> = emptyList())

/** Every file path at a commit (`repositories.files`). */
@Serializable
data class CodeFiles(val commit: String, val paths: List<String> = emptyList(), val truncated: Boolean = false)

/** A file (`repositories.blob` / `readme`): kind text | image | binary | lfs | too_large;
 *  the kind's own fields are null on the others. */
@Serializable
data class CodeBlob(
    val commit: String,
    val path: String,
    val sha: String = "",
    val size: Long,
    val rawUrl: String,
    val downloadUrl: String,
    val kind: String,
    val text: String? = null,
    val lines: Int? = null,
    val mime: String? = null,
    val oid: String? = null,
    val lfsSize: Long? = null,
)

/**
 * #EXP-2227 (fixtures/code-view.json, #EXP-2173 Phase 3): THE CODE TAB, the
 * file view, blame, Go to file and the Commits tab as genUI trees, a
 * node-for-node port of web `apps/web/src/lib/code-view.ts`
 * (`CodeViewTest` replays every case group, comparing the whole output).
 * The screen adds its chrome (the repo title, the tab switcher, back) and
 * maps the events.
 */
object CodeView {

    /** code-view.json `copy`. */
    object Copy {
        const val REF = "Branch or tag"
        const val CLONE = "Clone"
        const val COPY_CLONE = "Copy {url}"
        const val COPY_CLONE_URL = "Copy clone URL"
        const val BRANCH = "branch"
        const val BRANCHES = "branches"
        const val TAG = "tag"
        const val TAGS = "tags"
        const val GO_TO_FILE = "Go to file"
        const val COMMIT = "commit"
        const val COMMITS = "commits"
        const val HISTORY = "History"
        const val HISTORY_FOR = "History for {path}"
        const val COLUMN_NAME = "Name"
        const val COLUMN_MESSAGE = "Last commit message"
        const val COLUMN_AGE = "Last commit date"
        const val FILES = "Files"
        const val FILE = "file"
        const val FILES_COUNT = "files"
        const val NOT_FOUND = "This path does not exist at this ref"
        const val PREVIEW = "Preview"
        const val CODE = "Code"
        const val BLAME = "Blame"
        const val RAW = "Raw"
        const val VIEW_RAW = "View raw"
        const val COPY = "Copy"
        const val DOWNLOAD = "Download"
        const val COPY_LINK = "Copy link"
        const val COPY_LINK_TO = "Copy link to {lines}"
        const val MORE = "More"
        const val LINE = "line"
        const val LINES = "lines"
        const val LOC = "loc"
        const val LFS = "Stored with Git LFS"
        const val BINARY = "Binary file not shown"
        const val TOO_LARGE = "This file is too large to show"
        const val EMPTY = "No commits yet"
        const val EMPTY_HINT = "Push to {url} and the code shows here."
        const val UNKNOWN_AUTHOR = "Unknown"
        const val JUST_NOW = "now"
        const val COMMITS_ON = "Commits on {date}"
        const val NO_COMMITS = "No commits"
        const val LOAD_MORE = "Load more"
        const val TAB_CODE = "Code"
        const val TAB_COMMITS = "Commits"
        /** The toasts of code-clone, code-file copy / link, code-copy-path. */
        const val COPIED_CLONE = "Clone URL copied"
        const val COPIED_FILE = "File copied"
        const val COPIED_LINK = "Link copied"
        const val COPIED_PATH = "Path copied"
    }

    /** Events the trees fire (web `CODE_VIEW_EVENTS` + `code-more`). */
    object Events {
        const val REF = "code-ref"
        const val OPEN = "code-open"
        const val GOTO = "code-goto"
        const val CLONE = "code-clone"
        const val BRANCHES = "code-branches"
        const val HISTORY = "code-history"
        const val MODE = "code-mode"
        const val FILE = "code-file"
        const val COPY_PATH = "code-copy-path"
        const val SELECT = "code-select"
        const val TREE_SELECT = "code-tree-select"
        const val TREE_TOGGLE = "code-tree-toggle"
        const val COMMIT = "code-commit"
        const val MORE = "code-more"
        /** Go to file's field (`query` in the payload): rank again. */
        const val GOTO_SEARCH = "code-goto-search"
        /** #EXP-2236: the ref picker's field (`query` in the payload): the
         *  host asks the server (`repositories.refs {query}`) and rebuilds
         *  with `refMatches` (a blank query = null). */
        const val REF_SEARCH = "code-ref-search"
    }

    /** Where the Code tab is: kind tree | blob | blame | find at [ref]. */
    data class Route(
        val kind: String,
        val ref: String,
        /** Repo-relative, no slash at either end ('' = the root). */
        val path: String = "",
        /** `L16` / `L16-L22`, null = none. */
        val selection: String? = null,
        /** A Markdown file's Code view (GitHub's `?plain=1`). */
        val plain: Boolean = false,
    )

    data class Repo(val fullName: String, val cloneUrl: String)

    /** Everything one Code tab screen shows (web `CodeViewInput`). */
    data class Input(
        val repo: Repo,
        val route: Route,
        val phone: Boolean,
        val now: String,
        /** The FIRST page of branches and tags with the repo's counts. */
        val refs: CodeRefs?,
        /** #EXP-2236: the server's answer to the ref picker's query (null =
         *  no query): the picker's options instead of [refs]. */
        val refMatches: List<CodeRef>? = null,
        val folder: CodeTree?,
        val lastCommits: CodeLastCommits?,
        val readme: CodeBlob?,
        val blob: CodeBlob?,
        val blame: CodeBlame?,
        val files: CodeFiles?,
        val expanded: List<String> = emptyList(),
        val query: String = "",
        val commitCount: Int? = null,
        val pending: List<String> = emptyList(),
    )

    /** The screen: its page title, whether the repo tabs show above it
     *  (false = a pushed phone page with back) and the tree. */
    data class Screen(val title: String, val tabs: Boolean, val tree: JsonObject)

    /** The Commits tab's input (web `CodeCommitsInput`). */
    data class CommitsInput(
        val repo: Repo,
        val ref: String,
        val path: String,
        val phone: Boolean,
        val utcOffsetMinutes: Int,
        val refs: CodeRefs?,
        /** The ref picker's server matches (null = no query). */
        val refMatches: List<CodeRef>? = null,
        val log: CodeLog?,
        val loadingMore: Boolean = false,
        val pending: List<String> = emptyList(),
    )

    // ── pure rules ────────────────────────────────────────────────────

    /** The last path segment ('' for the root). */
    /** Go to file's order for [query] (web `rankGotoPaths`): whitespace
     *  dropped, ASCII letters lower-cased; a path matches when the query's
     *  characters appear in it in order; tier 0 the file name starts with it,
     *  1 the name contains it, 2 the path contains it, 3 in order only; then
     *  the shorter path (UTF-16 code units), then code-unit order. A blank
     *  query keeps [paths]. */
    fun rankGotoPaths(paths: List<String>, query: String): List<String> {
        fun lowerAscii(text: String) = buildString { for (c in text) append(if (c in 'A'..'Z') c + 32 else c) }
        val q = lowerAscii(query.filter { it != ' ' && it != '\t' && it != '\n' && it != '\r' })
        if (q.isEmpty()) return paths.toList()
        val ranked = mutableListOf<Pair<Int, String>>()
        for (path in paths) {
            val lower = lowerAscii(path)
            val name = baseName(lower)
            val tier = when {
                name.startsWith(q) -> 0
                name.contains(q) -> 1
                lower.contains(q) -> 2
                else -> {
                    var k = 0
                    for (c in lower) if (k < q.length && c == q[k]) k++
                    if (k == q.length) 3 else -1
                }
            }
            if (tier >= 0) ranked += tier to path
        }
        return ranked.sortedWith(compareBy<Pair<Int, String>>({ it.first }, { it.second.length }).thenBy { it.second }).map { it.second }
    }

    fun baseName(path: String): String {
        val at = path.lastIndexOf('/')
        return if (at < 0) path else path.substring(at + 1)
    }

    /** The parent folder ('' for a top-level entry or the root). */
    fun parentPath(path: String): String {
        val at = path.lastIndexOf('/')
        return if (at < 0) "" else path.substring(0, at)
    }

    /** The most candidates a splat yields (its 16 shortest prefixes). */
    const val CODE_SPLAT_MAX_CANDIDATES = 16

    /** #EXP-2236: the ref names a URL splat may start with: every prefix
     *  ending at a segment end, LONGEST first (`a/b/c` → `a/b/c`, `a/b`,
     *  `a`), at most the 16 shortest. Empty segments drop. */
    fun codeSplatCandidates(splat: String): List<String> {
        val parts = splat.split('/').filter { it.isNotEmpty() }
        return (minOf(parts.size, CODE_SPLAT_MAX_CANDIDATES) downTo 1).map { n -> parts.take(n).joinToString("/") }
    }

    /** `ref` + `path` out of a URL splat: the LONGEST known ref name that is
     *  the splat or a prefix ending at a `/` wins; else the first segment. */
    fun parseCodeSplat(splat: String, refNames: List<String>): Pair<String, String> {
        val clean = splat.split('/').filter { it.isNotEmpty() }.joinToString("/")
        var best = ""
        for (name in refNames) {
            if (name.length > best.length && (clean == name || clean.startsWith("$name/"))) best = name
        }
        if (best.isNotEmpty()) return best to (if (clean.length > best.length) clean.substring(best.length + 1) else "")
        val at = clean.indexOf('/')
        return if (at < 0) clean to "" else clean.substring(0, at) to clean.substring(at + 1)
    }

    /** JS `encodeURIComponent`. */
    fun encodeComponent(value: String): String {
        val keep = "-_.!~*'()"
        val out = StringBuilder()
        for (b in value.toByteArray(Charsets.UTF_8)) {
            val c = b.toInt() and 0xff
            val ch = c.toChar()
            if (c < 128 && (ch.isLetterOrDigit() || ch in keep)) out.append(ch)
            else out.append('%').append("0123456789ABCDEF"[c shr 4]).append("0123456789ABCDEF"[c and 15])
        }
        return out.toString()
    }

    /** The URL tail after `/repos/<slug>/`: `tree/<ref>[/<path>]`,
     *  `blob|blame/<ref>/<path>[#L..]`, `find/<ref>`, `commits/<ref>[/<path>]`. */
    fun codeHref(kind: String, ref: String, path: String, selection: String? = null): String {
        fun enc(value: String) = value.split('/').joinToString("/") { encodeComponent(it) }
        val tail = if (path.isNotEmpty() && kind != "find") "/${enc(path)}" else ""
        val hash = if (!selection.isNullOrEmpty() && (kind == "blob" || kind == "blame")) "#$selection" else ""
        return "$kind/${enc(ref)}$tail$hash"
    }

    /** `612 B`, `1.6 KB`, `2.3 MB`: 1024-based, one decimal rounded half up, `.0` dropped. */
    fun formatBytes(bytes: Long): String {
        if (bytes < 1024) return "$bytes B"
        val units = listOf("KB", "MB", "GB", "TB")
        var value = bytes / 1024.0
        var unit = 0
        while (value >= 1024 && unit < units.size - 1) {
            value /= 1024
            unit += 1
        }
        var tenths = kotlin.math.floor(value * 10 + 0.5).toLong()
        if (tenths >= 10240 && unit < units.size - 1) {
            unit += 1
            tenths = 10
        }
        val whole = tenths / 10
        val rest = tenths % 10
        return "${if (rest == 0L) "$whole" else "$whole.$rest"} ${units[unit]}"
    }

    /** `1,284`. */
    fun groupThousands(value: Long): String {
        val digits = kotlin.math.abs(value).toString()
        val out = StringBuilder()
        for (i in digits.indices) {
            if (i > 0 && (digits.length - i) % 3 == 0) out.append(',')
            out.append(digits[i])
        }
        return if (value < 0) "-$out" else out.toString()
    }

    /** Lines holding anything but space, tab, CR; a trailing newline starts no line. */
    fun codeLoc(text: String): Int {
        val lines = text.split('\n').toMutableList()
        if (lines.isNotEmpty() && lines.last().isEmpty()) lines.removeAt(lines.size - 1)
        return lines.count { line -> line.any { it != ' ' && it != '\t' && it != '\r' } }
    }

    private fun epochMs(iso: String): Long = Instant.parse(iso).toEpochMilli()

    /** A blame block's short age: `now`, m, h, d (< 7 days), w (< 30), mo (< 365), y. */
    fun shortAge(at: String, now: String): String {
        val seconds = maxOf(0L, Math.floorDiv(epochMs(now) - epochMs(at), 1000L))
        if (seconds < 60) return Copy.JUST_NOW
        val minutes = seconds / 60
        if (minutes < 60) return "${minutes}m"
        val hours = minutes / 60
        if (hours < 24) return "${hours}h"
        val days = hours / 24
        if (days < 7) return "${days}d"
        if (days < 30) return "${days / 7}w"
        if (days < 365) return "${days / 30}mo"
        return "${days / 365}y"
    }

    /** Markdown files get Preview: `.md`, `.markdown`, `.mdx` (any case). */
    fun isMarkdownPath(path: String): Boolean {
        val name = baseName(path).lowercase()
        return name.endsWith(".md") || name.endsWith(".markdown") || name.endsWith(".mdx")
    }

    fun shortSha(sha: String): String = sha.take(7)

    /** Name, else login, else `copy.unknownAuthor`. */
    fun commitAuthor(commit: CodeCommit): String =
        commit.authorName?.takeIf { it.isNotEmpty() } ?: commit.authorLogin?.takeIf { it.isNotEmpty() } ?: Copy.UNKNOWN_AUTHOR

    private fun lineWord(n: Int) = if (n == 1) Copy.LINE else Copy.LINES

    /** The file bar's info (`41 lines (36 loc) · 1.5 KB`, …). */
    fun blobInfo(blob: CodeBlob): String {
        val size = formatBytes(blob.size)
        return when (blob.kind) {
            "text" -> {
                val lines = blob.lines ?: 0
                "${groupThousands(lines.toLong())} ${lineWord(lines)} (${groupThousands(codeLoc(blob.text.orEmpty()).toLong())} ${Copy.LOC}) · $size"
            }
            "too_large" -> blob.lines?.let { "${groupThousands(it.toLong())} ${lineWord(it)} · $size" } ?: size
            "lfs" -> "${Copy.LFS} · ${formatBytes(blob.lfsSize ?: 0)}"
            else -> size
        }
    }

    data class CommitDay(val id: String, val title: String, val commits: List<CodeCommit>)

    private val MONTHS = listOf("Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec")

    /** Day groups of a log, in the viewer's offset: `Commits on Nov 29, 2026`. */
    fun commitDays(commits: List<CodeCommit>, utcOffsetMinutes: Int): List<CommitDay> {
        val groups = mutableListOf<Triple<String, String, MutableList<CodeCommit>>>()
        for (commit in commits) {
            val local = Instant.ofEpochMilli(epochMs(commit.authoredAt) + utcOffsetMinutes * 60_000L).atOffset(ZoneOffset.UTC)
            val y = local.year
            val m = local.monthValue
            val d = local.dayOfMonth
            val id = "$y-${m.toString().padStart(2, '0')}-${d.toString().padStart(2, '0')}"
            val last = groups.lastOrNull()
            if (last != null && last.first == id) last.third.add(commit)
            else groups.add(Triple(id, Copy.COMMITS_ON.replace("{date}", "${MONTHS[m - 1]} $d, $y"), mutableListOf(commit)))
        }
        return groups.map { CommitDay(it.first, it.second, it.third) }
    }

    /** Whether the repo has a commit once refs are known (null = not yet). */
    fun codeHasCommits(refs: CodeRefs?): Boolean? = refs?.let { it.refs.isNotEmpty() }

    // ── JSON ─────────────────────────────────────────────────────────

    /** A JSON value: String, Number, Boolean, JsonElement, List, Map; null = JsonNull. */
    private fun json(value: Any?): JsonElement = when (value) {
        null -> JsonNull
        is JsonElement -> value
        is String -> JsonPrimitive(value)
        is Number -> JsonPrimitive(value)
        is Boolean -> JsonPrimitive(value)
        is List<*> -> JsonArray(value.map(::json))
        is Map<*, *> -> JsonObject(value.entries.associate { (k, v) -> k.toString() to json(v) })
        else -> error("not JSON: $value")
    }

    /** An object of [pairs]; a null pair is left out (an optional key). */
    private fun obj(vararg pairs: Pair<String, Any?>?): JsonObject =
        JsonObject(LinkedHashMap<String, JsonElement>().apply { for (p in pairs) if (p != null) put(p.first, json(p.second)) })

    private fun node(
        id: String,
        component: String,
        props: JsonObject? = null,
        children: List<JsonObject>? = null,
        slots: JsonObject? = null,
        on: JsonObject? = null,
        style: JsonObject? = null,
    ): JsonObject = obj(
        "id" to id,
        "component" to component,
        props?.let { "props" to it },
        style?.let { "style" to it },
        slots?.let { "slots" to it },
        on?.let { "on" to it },
        children?.let { "children" to it },
    )

    private fun vstack(id: String, children: List<JsonObject>, gap: String = "md", style: JsonObject? = null) =
        node(id, "Stack", obj("direction" to "vertical", "gap" to gap, "align" to "stretch"), children, style = style)

    private fun hstack(id: String, children: List<JsonObject>, gap: String = "sm") =
        node(id, "Stack", obj("direction" to "horizontal", "gap" to gap, "align" to "center"), children)

    private fun relative(value: String) = obj("@call" to "formatRelativeTime", "args" to obj("value" to value))

    private fun at(path: String) = obj("@path" to path)

    private fun event(name: String, context: JsonObject? = null) =
        obj("event" to if (context != null) obj("name" to name, "context" to context) else obj("name" to name))

    private fun on(trigger: String, name: String, context: JsonObject? = null) = obj(trigger to event(name, context))

    private fun skeleton(id: String, rows: Int = 6) = node(id, "Skeleton", obj("rows" to rows))

    private fun pending(input: Input, key: String) = key in input.pending

    private fun fill(author: String, at: String) =
        obj("@call" to "fill", "args" to obj("template" to "{author} · {age}", "params" to obj("author" to author, "age" to relative(at))))

    private fun avatar(id: String, commit: CodeCommit): JsonObject {
        val author = commitAuthor(commit)
        return node(
            id, "Avatar",
            obj("name" to author, commit.authorAvatarUrl?.takeIf { it.isNotEmpty() }?.let { "src" to it }, "seed" to (commit.authorEmail ?: author), "size" to "sm"),
        )
    }

    // ── nodes ─────────────────────────────────────────────────────────

    /** A full or abbreviated commit sha (7 to 64 hex digits). */
    private val SHA_LIKE = Regex("^[0-9a-fA-F]{7,64}$")

    /** The ref picker: the first page of branches, then tags, or the
     *  server's matches while a query is typed ([Input.refMatches]); the
     *  current ref first when not among them (its kind when known, a sha
     *  short with `hash`, else a branch). Typing fires `code-ref-search`. */
    private fun refSelect(input: Input, variant: String): JsonObject {
        val known = input.refs?.refs.orEmpty()
        val shown = input.refMatches ?: known
        fun option(ref: CodeRef) = obj("label" to ref.name, "value" to ref.name, "icon" to if (ref.kind == "tag") "tag" else "git-branch")
        val options = shown.map(::option).toMutableList()
        val current = input.route.ref
        if (shown.none { it.name == current }) {
            val named = known.firstOrNull { it.name == current } ?: input.refMatches?.firstOrNull { it.name == current }
            options.add(
                0,
                when {
                    named != null -> option(named)
                    SHA_LIKE.matches(current) -> obj("label" to shortSha(current), "value" to current, "icon" to "hash")
                    else -> obj("label" to current, "value" to current, "icon" to "git-branch")
                },
            )
        }
        return node(
            "code-ref", "Select",
            obj("name" to "ref", "options" to options, "value" to current, "triggerVariant" to variant, "triggerIcon" to true, "searchable" to true),
            on = obj("change" to event(Events.REF), "search" to event(Events.REF_SEARCH)),
        )
    }

    private fun cloneMenu(input: Input, phone: Boolean): JsonObject {
        val buttonProps = obj("label" to Copy.CLONE, "icon" to "code", "size" to "sm")
        if (phone) return node("code-clone", "Button", buttonProps, on = on("press", Events.CLONE))
        return node(
            "code-clone", "Menu",
            obj(
                "label" to Copy.CLONE, "icon" to "code",
                "items" to listOf(obj("label" to Copy.COPY_CLONE.replace("{url}", input.repo.cloneUrl), "value" to "copy", "icon" to "copy")),
            ),
            listOf(node("code-clone.button", "Button", buttonProps)),
            on = on("select", Events.CLONE),
        )
    }

    private fun repoToolbar(input: Input): JsonObject {
        if (input.phone) {
            return node(
                "code-toolbar", "Toolbar",
                children = listOf(refSelect(input, "pill")),
                slots = obj(
                    "trailing" to hstack(
                        "code-toolbar.end",
                        listOf(
                            node("code-goto", "Button", obj("icon" to "search", "variant" to "outline", "size" to "icon"), on = on("press", Events.GOTO)),
                            cloneMenu(input, true),
                        ),
                        "xs",
                    ),
                ),
            )
        }
        // #EXP-2236: the repo's counts, never the page's.
        val branches = input.refs?.branchCount ?: 0
        val tags = input.refs?.tagCount ?: 0
        fun count(id: String, n: Int, one: String, many: String, icon: String, kind: String) = node(
            id, "Button",
            obj("label" to "${groupThousands(n.toLong())} ${if (n == 1) one else many}", "icon" to icon, "variant" to "ghost", "size" to "sm"),
            on = on("press", Events.BRANCHES, obj("kind" to kind)),
        )
        return node(
            "code-toolbar", "Toolbar",
            children = listOf(
                refSelect(input, "button"),
                count("code-branches", branches, Copy.BRANCH, Copy.BRANCHES, "git-branch", "branch"),
                count("code-tags", tags, Copy.TAG, Copy.TAGS, "tag", "tag"),
            ),
            slots = obj(
                "trailing" to hstack(
                    "code-toolbar.end",
                    listOf(
                        node("code-goto", "Button", obj("label" to Copy.GO_TO_FILE, "icon" to "search", "variant" to "outline", "size" to "sm"), on = on("press", Events.GOTO)),
                        cloneMenu(input, false),
                    ),
                ),
            ),
        )
    }

    /** The commit Row card; no commit = its skeleton while `lastCommits` is pending, else none. */
    private fun commitRow(input: Input, commit: CodeCommit?, path: String, countLabel: Boolean): JsonObject? {
        val id = "code-commit"
        if (commit == null) return if (pending(input, "lastCommits")) skeleton(id, 1) else null
        val count = input.commitCount
        val label = if (countLabel && count != null) "${groupThousands(count.toLong())} ${if (count == 1) Copy.COMMIT else Copy.COMMITS}" else Copy.HISTORY
        val history = if (input.phone) {
            node("$id.history", "Button", obj("icon" to "history", "variant" to "ghost", "size" to "icon"), on = on("press", Events.HISTORY, obj("path" to path)))
        } else {
            node("$id.history", "Button", obj("label" to label, "icon" to "history", "variant" to "ghost", "size" to "sm"), on = on("press", Events.HISTORY, obj("path" to path)))
        }
        val trailing = if (input.phone) history else hstack("$id.trailing", listOf(node("$id.sha", "Text", obj("text" to shortSha(commit.sha), "variant" to "code")), history))
        return node(
            id, "Row",
            obj("title" to commit.message, "subtitle" to fill(commitAuthor(commit), commit.authoredAt), "surface" to "card"),
            slots = obj("leading" to avatar("$id.avatar", commit), "trailing" to trailing),
        )
    }

    private data class EntryRow(val id: String, val name: String, val kind: String, val icon: String, val message: String, val age: String?)

    private fun entryRows(input: Input, folder: CodeTree): List<EntryRow> {
        val last = input.lastCommits?.takeIf { it.path == folder.path }?.entries
        return folder.entries.map { entry ->
            val commit = last?.get(entry.name)
            EntryRow(
                id = entry.path,
                name = entry.name,
                kind = if (entry.kind == "dir" || entry.kind == "submodule") entry.kind else "file",
                icon = when (entry.kind) {
                    "dir" -> "folder"
                    "submodule" -> "package"
                    "symlink" -> "link"
                    else -> "file"
                },
                message = commit?.message ?: "",
                age = commit?.authoredAt,
            )
        }
    }

    private fun fileTable(input: Input, folder: CodeTree): JsonObject {
        val rows = entryRows(input, folder).toMutableList()
        if (folder.path.isNotEmpty()) rows.add(0, EntryRow(parentPath(folder.path), "..", "dir", "folder", "", null))
        return node(
            "code-files", "Table",
            obj(
                "columns" to listOf(
                    obj("key" to "name", "label" to Copy.COLUMN_NAME, "type" to "slot", "slot" to "name"),
                    obj("key" to "message", "label" to Copy.COLUMN_MESSAGE, "truncate" to true),
                    obj("key" to "age", "label" to Copy.COLUMN_AGE, "type" to "relativeTime", "align" to "end", "width" to 140),
                ),
                "rows" to rows.map { obj("id" to it.id, "name" to it.name, "kind" to it.kind, "icon" to it.icon, "message" to it.message, "age" to it.age) },
                "header" to false,
                "density" to "compact",
            ),
            slots = obj(
                "name" to hstack(
                    "code-files.name",
                    listOf(
                        node("code-files.icon", "Icon", obj("name" to at("icon"), "size" to "sm", "tone" to "neutral")),
                        node("code-files.label", "Text", obj("text" to at("name"))),
                    ),
                ),
            ),
            on = on("rowPress", Events.OPEN, obj("path" to at("id"), "kind" to at("kind"))),
        )
    }

    private fun fileList(input: Input, folder: CodeTree): JsonObject = node(
        "code-files", "List", obj("divided" to true),
        entryRows(input, folder).map { row ->
            node(
                "code-files.${row.id}", "Row",
                obj("title" to row.name, "icon" to row.icon, row.age?.let { "meta" to relative(it) }, "chevron" to if (row.kind == "dir") "right" else "none", "pressable" to true),
                on = on("press", Events.OPEN, obj("path" to row.id, "kind" to row.kind)),
            )
        },
    )

    private fun readmeCard(input: Input): JsonObject? {
        if (pending(input, "readme")) return skeleton("code-readme", 4)
        val readme = input.readme ?: return null
        if (readme.kind != "text") return null
        return node("code-readme", "Card", obj("title" to baseName(readme.path)), listOf(node("code-readme.text", "Markdown", obj("text" to readme.text.orEmpty()))))
    }

    private class Dir {
        val dirs = LinkedHashMap<String, Dir>()
        val files = mutableListOf<String>()
    }

    /** The left Tree's items from `files` (folders first, then files; open folders nest). */
    fun codeTreeItems(paths: List<String>, open: Set<String>): List<JsonObject> {
        val root = Dir()
        for (path in paths) {
            val parts = path.split('/')
            var dir = root
            for (i in 0 until parts.size - 1) dir = dir.dirs.getOrPut(parts[i]) { Dir() }
            dir.files.add(parts.last())
        }
        fun build(dir: Dir, prefix: String): List<JsonObject> {
            val out = mutableListOf<JsonObject>()
            for (name in dir.dirs.keys.sorted()) {
                val id = if (prefix.isNotEmpty()) "$prefix/$name" else name
                out += if (id in open) obj("id" to id, "title" to name, "icon" to "folder", "children" to build(dir.dirs.getValue(name), id))
                else obj("id" to id, "title" to name, "icon" to "folder", "hasChildren" to true)
            }
            for (name in dir.files.sorted()) {
                val id = if (prefix.isNotEmpty()) "$prefix/$name" else name
                out += obj("id" to id, "title" to name, "icon" to "file")
            }
            return out
        }
        return build(root, "")
    }

    /** The open folders: every ancestor of the path (the folder itself on a tree route) plus [expanded], sorted. */
    fun codeTreeOpen(route: Route, expanded: List<String>): List<String> {
        val open = LinkedHashSet(expanded)
        val parts = if (route.path.isNotEmpty()) route.path.split('/') else emptyList()
        val upTo = if (route.kind == "tree") parts.size else parts.size - 1
        for (i in 1..upTo) open.add(parts.subList(0, i).joinToString("/"))
        return open.sorted()
    }

    private fun leftPane(input: Input): JsonObject {
        val id = "code-pane"
        val open = codeTreeOpen(input.route, input.expanded)
        val files = input.files
        val tree = if (pending(input, "files") || files == null) {
            skeleton("$id.tree", 8)
        } else {
            node(
                "$id.tree", "Tree",
                obj("label" to Copy.FILES, "items" to codeTreeItems(files.paths, open.toSet()), "expanded" to open, "value" to input.route.path),
                on = obj("select" to event(Events.TREE_SELECT), "toggle" to event(Events.TREE_TOGGLE), "load" to event(Events.TREE_TOGGLE)),
            )
        }
        return vstack(
            id,
            listOf(
                hstack(
                    "$id.head",
                    listOf(
                        node("$id.ref", "Box", children = listOf(refSelect(input, "field")), style = obj("flexGrow" to 1, "minWidth" to 0)),
                        node("$id.search", "Button", obj("icon" to "search", "variant" to "outline", "size" to "icon"), on = on("press", Events.GOTO)),
                    ),
                ),
                node(
                    "$id.goto", "Input",
                    obj("label" to Copy.GO_TO_FILE, "name" to "goto", "placeholder" to Copy.GO_TO_FILE, "variant" to "box", "size" to "sm"),
                    on = on("focus", Events.GOTO),
                ),
                tree,
            ),
            "sm",
            obj("width" to 260, "flexShrink" to 0),
        )
    }

    private fun split(left: JsonObject, right: List<JsonObject>) = node(
        "code-split", "Stack", obj("direction" to "horizontal", "gap" to "lg", "align" to "start"),
        listOf(left, vstack("code-main", right, "md", obj("flexGrow" to 1, "minWidth" to 0))),
    )

    private fun crumbs(input: Input): JsonObject {
        val parts = if (input.route.path.isNotEmpty()) input.route.path.split('/') else emptyList()
        val items = listOf(obj("label" to baseName(input.repo.fullName), "value" to "")) +
            parts.mapIndexed { i, label -> obj("label" to label, "value" to parts.subList(0, i + 1).joinToString("/")) }
        return hstack(
            "code-crumbs",
            listOf(
                node("code-crumbs.path", "Breadcrumb", obj("items" to items), on = on("select", Events.OPEN, obj("kind" to "dir"))),
                node("code-crumbs.copy", "Button", obj("icon" to "copy", "variant" to "ghost", "size" to "icon-xs"), on = on("press", Events.COPY_PATH, obj("path" to input.route.path))),
            ),
            "xs",
        )
    }

    private fun phoneCaption(text: String) = node("code-caption", "Text", obj("text" to text, "variant" to "muted"))

    private fun notFound() = node("code-missing", "EmptyState", obj("icon" to "file", "title" to Copy.NOT_FOUND, "size" to "list"))

    private fun folderCommit(input: Input, path: String): CodeCommit? = input.lastCommits?.takeIf { it.path == path }?.folder

    private fun fileCommit(input: Input): CodeCommit? {
        val parent = parentPath(input.route.path)
        val last = input.lastCommits?.takeIf { it.path == parent } ?: return null
        return last.entries[baseName(input.route.path)]
    }

    /** The modes of a file and the current one. */
    fun fileModes(route: Route): Pair<List<Pair<String, String>>, String> {
        val markdown = isMarkdownPath(route.path)
        val items = (if (markdown) listOf(Copy.PREVIEW to "preview") else emptyList()) + listOf(Copy.CODE to "code", Copy.BLAME to "blame")
        val value = if (route.kind == "blame") "blame" else if (markdown && !route.plain) "preview" else "code"
        return items to value
    }

    private fun modeSegments(input: Input): JsonObject {
        val (items, value) = fileModes(input.route)
        return node(
            "code-mode", "Segmented",
            obj("items" to items.map { obj("label" to it.first, "value" to it.second) }, "value" to value, "size" to "sm"),
            on = on("change", Events.MODE),
        )
    }

    private fun fileContent(input: Input, blob: CodeBlob): JsonObject {
        val id = "code-content"
        fun box(icon: String, title: String, description: String, action: String, act: String) = node(
            id, "Card",
            children = listOf(
                node(
                    "$id.state", "EmptyState",
                    obj("icon" to icon, "title" to title, "description" to description, "actionLabel" to action, "size" to "page"),
                    on = on("press", Events.FILE, obj("action" to act)),
                ),
            ),
        )
        val selection = input.route.selection?.takeIf { it.isNotEmpty() }
        return when (blob.kind) {
            "image" -> node(
                id, "Card",
                children = listOf(node("$id.image", "Image", obj("src" to blob.rawUrl, "alt" to baseName(blob.path), "fit" to "contain"), style = obj("maxHeight" to 640))),
            )
            "binary" -> box("file", Copy.BINARY, formatBytes(blob.size), Copy.DOWNLOAD, "download")
            "lfs" -> box("file", Copy.LFS, formatBytes(blob.lfsSize ?: 0), Copy.DOWNLOAD, "download")
            "too_large" -> box("file", Copy.TOO_LARGE, formatBytes(blob.size), Copy.VIEW_RAW, "raw")
            else -> {
                val mode = fileModes(input.route).second
                if (mode == "preview") {
                    val markdownProps = obj("text" to blob.text.orEmpty())
                    return if (input.phone) node(id, "Markdown", markdownProps) else node(id, "Card", children = listOf(node("$id.markdown", "Markdown", markdownProps)))
                }
                fun props(vararg extra: Pair<String, Any?>?) = obj(
                    "code" to blob.text.orEmpty(), "title" to blob.path, "header" to false, "lineNumbers" to true, "anchors" to true, "copyable" to false,
                    *extra,
                    selection?.let { "selection" to it },
                )
                if (mode == "blame") {
                    if (pending(input, "blame")) return skeleton(id, 12)
                    val blame = input.blame ?: return node(id, "CodeBlock", props(), on = on("select", Events.SELECT))
                    val entries = blame.ranges.map { range ->
                        obj(
                            "start" to range.startLine,
                            "author" to commitAuthor(range.commit),
                            "age" to shortAge(range.commit.authoredAt, input.now),
                            "message" to range.commit.message,
                            "commit" to shortSha(range.commit.sha),
                            "seed" to (range.commit.authorEmail ?: commitAuthor(range.commit)),
                        )
                    }
                    return node(id, "CodeBlock", props("gutter" to "blame", "blame" to entries), on = on("select", Events.SELECT))
                }
                node(id, "CodeBlock", props(), on = on("select", Events.SELECT))
            }
        }
    }

    private fun modeSegmentsFor(input: Input, blob: CodeBlob): List<JsonObject> = if (blob.kind == "text") listOf(modeSegments(input)) else emptyList()

    private fun fileBar(input: Input, blob: CodeBlob): JsonObject {
        fun action(id: String, act: String, props: JsonObject) = node(id, "Button", props, on = on("press", Events.FILE, obj("action" to act)))
        val end = mutableListOf(action("code-bar.raw", "raw", obj("label" to Copy.RAW, "variant" to "outline", "size" to "sm")))
        if (blob.kind == "text") end += action("code-bar.copy", "copy", obj("icon" to "copy", "variant" to "ghost", "size" to "icon"))
        end += action("code-bar.download", "download", obj("icon" to "download", "variant" to "ghost", "size" to "icon"))
        return node(
            "code-bar", "Toolbar",
            children = modeSegmentsFor(input, blob) + node("code-bar.info", "Text", obj("text" to blobInfo(blob), "variant" to "muted")),
            slots = obj("trailing" to hstack("code-bar.end", end, "xs")),
        )
    }

    private fun phoneMenu(input: Input, blob: CodeBlob): JsonObject {
        val items = mutableListOf(obj("label" to Copy.RAW, "value" to "raw", "icon" to "file-text"))
        if (blob.kind == "text") items += obj("label" to Copy.COPY, "value" to "copy", "icon" to "copy")
        items += obj("label" to Copy.DOWNLOAD, "value" to "download", "icon" to "download")
        val selection = input.route.selection?.takeIf { it.isNotEmpty() }
        items += obj("label" to (selection?.let { Copy.COPY_LINK_TO.replace("{lines}", it) } ?: Copy.COPY_LINK), "value" to "link", "icon" to "link")
        items += obj("label" to Copy.HISTORY, "value" to "history", "icon" to "history")
        return node(
            "code-menu", "Menu",
            obj("label" to Copy.MORE, "icon" to "ellipsis", "items" to items),
            listOf(node("code-menu.button", "Button", obj("icon" to "ellipsis", "variant" to "ghost", "size" to "icon"))),
            on = on("select", Events.FILE),
        )
    }

    // ── screens ───────────────────────────────────────────────────────

    private fun emptyRepo(input: Input) = Screen(
        input.repo.fullName,
        true,
        node(
            "code-empty", "EmptyState",
            obj("icon" to "code", "title" to Copy.EMPTY, "description" to Copy.EMPTY_HINT.replace("{url}", input.repo.cloneUrl), "actionLabel" to Copy.COPY_CLONE_URL, "size" to "page"),
            on = on("press", Events.CLONE, obj("value" to "copy")),
        ),
    )

    private fun folderScreen(input: Input): Screen {
        val path = input.route.path
        val root = path.isEmpty()
        val folder = input.folder
        val body = mutableListOf<JsonObject>()
        if (pending(input, "folder")) body += skeleton("code-files", 8)
        else if (folder == null) body += notFound()
        if (input.phone) {
            if (root) body.add(0, repoToolbar(input))
            else body.add(0, phoneCaption((listOf(baseName(input.repo.fullName)) + path.split('/')).joinToString(" / ")))
            if (folder != null) {
                commitRow(input, folderCommit(input, path), path, root)?.let { body += it }
                body += fileList(input, folder)
                readmeCard(input)?.let { body += it }
            }
            return Screen(if (root) input.repo.fullName else baseName(path), root, vstack("code", body, "md"))
        }
        if (folder != null) {
            val commit = commitRow(input, folderCommit(input, path), path, root)
            body += vstack("code-listing", listOfNotNull(commit, fileTable(input, folder)), "none")
            readmeCard(input)?.let { body += it }
        }
        if (root) return Screen(input.repo.fullName, true, vstack("code", listOf(repoToolbar(input)) + body, "md"))
        return Screen(input.repo.fullName, true, vstack("code", listOf(split(leftPane(input), listOf(crumbs(input)) + body)), "md"))
    }

    private fun fileScreen(input: Input): Screen {
        val path = input.route.path
        val blob = input.blob
        if (input.phone) {
            val body = mutableListOf<JsonObject>()
            val where = parentPath(path).ifEmpty { baseName(input.repo.fullName) }
            if (pending(input, "blob")) {
                body += phoneCaption(where)
                body += skeleton("code-content", 12)
            } else if (blob == null) {
                body += notFound()
            } else {
                body += phoneCaption("$where · ${blobInfo(blob)}")
                body += node("code-bar", "Toolbar", children = modeSegmentsFor(input, blob), slots = obj("trailing" to phoneMenu(input, blob)))
                body += fileContent(input, blob)
            }
            return Screen(baseName(path), false, vstack("code", body, "md"))
        }
        val commit = if (blob != null || pending(input, "blob")) commitRow(input, if (pending(input, "lastCommits")) null else fileCommit(input), path, false) else null
        val right = mutableListOf(crumbs(input))
        if (commit != null) right += commit
        if (pending(input, "blob")) right += skeleton("code-content", 12)
        else if (blob == null) right += notFound()
        else right += vstack("code-file", listOf(fileBar(input, blob), fileContent(input, blob)), "sm")
        return Screen(input.repo.fullName, true, vstack("code", listOf(split(leftPane(input), right)), "md"))
    }

    private fun findScreen(input: Input): Screen {
        val files = input.files
        val list = if (pending(input, "files") || files == null) {
            skeleton("code-find.list", 8)
        } else {
            node(
                "code-find.list", "SearchList",
                // The host ranks (`on.search`): the best match first and picked.
                rankGotoPaths(files.paths, input.query).let { ranked ->
                    obj(
                        "items" to ranked.map { obj("label" to it, "value" to it, "icon" to "file") },
                        if (input.query.isNotBlank() && ranked.isNotEmpty()) "value" to ranked.first() else null,
                        "placeholder" to Copy.GO_TO_FILE,
                        "maxRows" to 12,
                        "showCount" to true,
                    )
                },
                on = JsonObject(on("select", Events.OPEN, obj("kind" to "file")) + on("search", Events.GOTO_SEARCH)),
            )
        }
        if (input.phone) {
            val renamed = JsonObject(list + ("id" to JsonPrimitive("code-find")))
            return Screen(Copy.GO_TO_FILE, false, vstack("code", listOf(renamed), "md"))
        }
        val count = files?.let { "${groupThousands(it.paths.size.toLong())} ${if (it.paths.size == 1) Copy.FILE else Copy.FILES_COUNT}" } ?: ""
        return Screen(
            input.repo.fullName,
            true,
            vstack(
                "code",
                listOf(
                    repoToolbar(input),
                    node(
                        "code-find", "Card",
                        obj("title" to Copy.GO_TO_FILE, "description" to if (count.isNotEmpty()) "${input.route.ref} · $count" else input.route.ref),
                        listOf(list),
                    ),
                ),
                "md",
            ),
        )
    }

    /** THE Code tab screen for a route (code-view.json `cases`). */
    fun codeViewScreen(input: Input): Screen {
        if (pending(input, "refs")) return Screen(input.repo.fullName, true, skeleton("code", 8))
        if (input.refs != null && input.refs.refs.isEmpty()) return emptyRepo(input)
        return when (input.route.kind) {
            "find" -> findScreen(input)
            "blob", "blame" -> fileScreen(input)
            else -> folderScreen(input)
        }
    }

    // ── Commits tab ───────────────────────────────────────────────────

    /** The Commits tab (History): the ref picker (+ the path), the commits
     *  as day Sections, `Load more` while `next` (code-view.json `commitsCases`). */
    fun codeCommitsTree(input: CommitsInput): JsonObject {
        val asView = Input(
            repo = input.repo,
            route = Route("tree", input.ref, input.path),
            phone = input.phone,
            now = "",
            refs = input.refs,
            refMatches = input.refMatches,
            folder = null, lastCommits = null, readme = null, blob = null, blame = null, files = null,
        )
        val head = mutableListOf(refSelect(asView, if (input.phone) "pill" else "button"))
        if (input.path.isNotEmpty()) head += node("commits-path", "Text", obj("text" to Copy.HISTORY_FOR.replace("{path}", input.path), "variant" to "muted"))
        val toolbar = node("commits-toolbar", "Toolbar", children = head)
        val log = input.log
        if ("refs" in input.pending || "log" in input.pending || log == null) return vstack("commits", listOf(toolbar, skeleton("commits-list", 8)), "md")
        if (log.commits.isEmpty()) {
            return vstack("commits", listOf(toolbar, node("commits-list", "EmptyState", obj("icon" to "history", "title" to Copy.NO_COMMITS, "size" to "list"))), "md")
        }
        val sections = commitDays(log.commits, input.utcOffsetMinutes).map { day ->
            node(
                "commits-day.${day.id}", "Section", obj("title" to day.title),
                day.commits.map { commit ->
                    val id = "commits-row.${commit.sha}"
                    node(
                        id, "Row",
                        obj(
                            "title" to commit.message,
                            "subtitle" to fill(commitAuthor(commit), commit.authoredAt),
                            if (input.phone) null else "meta" to shortSha(commit.sha),
                            "pressable" to true,
                        ),
                        slots = obj("leading" to avatar("$id.avatar", commit)),
                        on = on("press", Events.COMMIT, obj("sha" to commit.sha)),
                    )
                },
            )
        }
        val children = mutableListOf(toolbar, vstack("commits-list", sections, "lg"))
        if (log.next != null) {
            children += node("commits-more", "Button", obj("label" to Copy.LOAD_MORE, "variant" to "outline", "loading" to input.loadingMore), on = on("press", Events.MORE))
        }
        return vstack("commits", children, "md")
    }
}
