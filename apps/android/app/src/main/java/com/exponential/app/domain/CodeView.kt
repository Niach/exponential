package com.exponential.app.domain

import at.exponential.domain.ffi.DcCodeCommitsInput
import at.exponential.domain.ffi.DcCodeRepo
import at.exponential.domain.ffi.DcCodeRoute
import at.exponential.domain.ffi.DcCodeRouteKind
import at.exponential.domain.ffi.DcCodeViewInput
import at.exponential.domain.ffi.DcFast.codeBaseName
import at.exponential.domain.ffi.DcFast.codeBlobInfo
import at.exponential.domain.ffi.DcFast.codeCommitAuthor
import at.exponential.domain.ffi.DcFast.codeCommitDays
import at.exponential.domain.ffi.DcFast.codeCommitsTree as dcCodeCommitsTree
import at.exponential.domain.ffi.DcFast.codeFileModes
import at.exponential.domain.ffi.DcFast.codeFormatBytes
import at.exponential.domain.ffi.DcFast.codeGroupThousands
import at.exponential.domain.ffi.DcFast.codeHasCommits as dcCodeHasCommits
import at.exponential.domain.ffi.DcFast.codeHref as dcCodeHref
import at.exponential.domain.ffi.DcFast.codeIsMarkdownPath
import at.exponential.domain.ffi.DcFast.codeLoc as dcCodeLoc
import at.exponential.domain.ffi.DcFast.codeParentPath
import at.exponential.domain.ffi.DcFast.codeParseSplat
import at.exponential.domain.ffi.DcFast.codeRankGotoPaths
import at.exponential.domain.ffi.DcFast.codeShortAge
import at.exponential.domain.ffi.DcFast.codeShortSha
import at.exponential.domain.ffi.DcFast.codeSplatCandidates as dcCodeSplatCandidates
import at.exponential.domain.ffi.DcFast.codeTreeItems as dcCodeTreeItems
import at.exponential.domain.ffi.DcFast.codeTreeOpen as dcCodeTreeOpen
import at.exponential.domain.ffi.DcFast.codeViewScreen as dcCodeViewScreen
import kotlinx.serialization.Serializable
import kotlinx.serialization.builtins.ListSerializer
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject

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
 * file view, blame, Go to file and the Commits tab as genUI trees.
 * #EXP-2452: a thin wrapper over the Rust domain core (`domain::code_view`
 * through `domain-ffi`'s `code_*` / `code_view_*` exports): the server's
 * answers cross as their JSON, the trees come back as JSON. The screen adds
 * its chrome (the repo title, the tab switcher, back) and maps the events.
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

    // ── the bridge ────────────────────────────────────────────────────

    /** The server models as the core reads them: every key written (the
     *  computed `branchCount`/`tagCount` too), nulls as null. */
    private val json = Json { encodeDefaults = true; ignoreUnknownKeys = true }

    private fun dc(repo: Repo) = DcCodeRepo(fullName = repo.fullName, cloneUrl = repo.cloneUrl)

    private fun dc(route: Route) = DcCodeRoute(
        kind = when (route.kind) {
            "blob" -> DcCodeRouteKind.BLOB
            "blame" -> DcCodeRouteKind.BLAME
            "find" -> DcCodeRouteKind.FIND
            else -> DcCodeRouteKind.TREE
        },
        refName = route.ref,
        path = route.path,
        selection = route.selection,
        plain = route.plain,
    )

    private fun refsJson(refs: CodeRefs?) = refs?.let { json.encodeToString(CodeRefs.serializer(), it) }

    private fun matchesJson(matches: List<CodeRef>?) = matches?.map { json.encodeToString(CodeRef.serializer(), it) }

    private fun commitJson(commit: CodeCommit) = json.encodeToString(CodeCommit.serializer(), commit)

    private fun tree(text: String): JsonObject = Json.parseToJsonElement(text).jsonObject

    // ── pure rules ────────────────────────────────────────────────────

    /** Go to file's order for [query] (web `rankGotoPaths`). A blank query keeps [paths]. */
    fun rankGotoPaths(paths: List<String>, query: String): List<String> = codeRankGotoPaths(paths, query)

    /** The last path segment ('' for the root). */
    fun baseName(path: String): String = codeBaseName(path)

    /** The parent folder ('' for a top-level entry or the root). */
    fun parentPath(path: String): String = codeParentPath(path)

    /** The most candidates a splat yields (its 16 shortest prefixes); `code_splat_max_candidates`. */
    const val CODE_SPLAT_MAX_CANDIDATES = 16

    /** #EXP-2236: the ref names a URL splat may start with, LONGEST first. */
    fun codeSplatCandidates(splat: String): List<String> = dcCodeSplatCandidates(splat)

    /** `ref` + `path` out of a URL splat: the LONGEST known ref name wins; else the first segment. */
    fun parseCodeSplat(splat: String, refNames: List<String>): Pair<String, String> =
        codeParseSplat(splat, refNames).let { it.refName to it.path }

    /** JS `encodeURIComponent` (no core export: kept here). */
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
    fun codeHref(kind: String, ref: String, path: String, selection: String? = null): String =
        dcCodeHref(kind, ref, path, selection)

    /** `612 B`, `1.6 KB`, `2.3 MB`. */
    fun formatBytes(bytes: Long): String = codeFormatBytes(bytes.toDouble())

    /** `1,284`. */
    fun groupThousands(value: Long): String = codeGroupThousands(value)

    /** Lines holding anything but space, tab, CR; a trailing newline starts no line. */
    fun codeLoc(text: String): Int = dcCodeLoc(text).toInt()

    /** A blame block's short age: `now`, m, h, d, w, mo, y. */
    fun shortAge(at: String, now: String): String = codeShortAge(at, now)

    /** Markdown files get Preview: `.md`, `.markdown`, `.mdx` (any case). */
    fun isMarkdownPath(path: String): Boolean = codeIsMarkdownPath(path)

    fun shortSha(sha: String): String = codeShortSha(sha)

    /** Name, else login, else `copy.unknownAuthor`. */
    fun commitAuthor(commit: CodeCommit): String = codeCommitAuthor(commitJson(commit))

    /** The file bar's info (`41 lines (36 loc) · 1.5 KB`, …). */
    fun blobInfo(blob: CodeBlob): String = codeBlobInfo(json.encodeToString(CodeBlob.serializer(), blob))

    data class CommitDay(val id: String, val title: String, val commits: List<CodeCommit>)

    /** Day groups of a log, in the viewer's offset: `Commits on Nov 29, 2026`. */
    fun commitDays(commits: List<CodeCommit>, utcOffsetMinutes: Int): List<CommitDay> =
        codeCommitDays(json.encodeToString(ListSerializer(CodeCommit.serializer()), commits), utcOffsetMinutes.toLong()).map { day ->
            CommitDay(day.id, day.title, day.commitsJson.map { json.decodeFromString(CodeCommit.serializer(), it) })
        }

    /** Whether the repo has a commit once refs are known (null = not yet). */
    fun codeHasCommits(refs: CodeRefs?): Boolean? = dcCodeHasCommits(refsJson(refs))

    /** The left Tree's items from `files` (folders first, then files; open folders nest). */
    fun codeTreeItems(paths: List<String>, open: Set<String>): List<JsonObject> =
        Json.parseToJsonElement(dcCodeTreeItems(paths, open.toList())).jsonArray.map { it.jsonObject }

    /** The open folders: every ancestor of the path (the folder itself on a tree route) plus [expanded], sorted. */
    fun codeTreeOpen(route: Route, expanded: List<String>): List<String> = dcCodeTreeOpen(dc(route), expanded)

    /** The modes of a file and the current one. */
    fun fileModes(route: Route): Pair<List<Pair<String, String>>, String> =
        codeFileModes(dc(route)).let { modes -> modes.items.map { it.label to it.value } to modes.value }

    // ── screens ───────────────────────────────────────────────────────

    /** THE Code tab screen for a route (code-view.json `cases`). */
    fun codeViewScreen(input: Input): Screen {
        val screen = dcCodeViewScreen(
            DcCodeViewInput(
                repo = dc(input.repo),
                route = dc(input.route),
                phone = input.phone,
                now = input.now,
                refsJson = refsJson(input.refs),
                refMatchesJson = matchesJson(input.refMatches),
                folderJson = input.folder?.let { json.encodeToString(CodeTree.serializer(), it) },
                lastCommitsJson = input.lastCommits?.let { json.encodeToString(CodeLastCommits.serializer(), it) },
                readmeJson = input.readme?.let { json.encodeToString(CodeBlob.serializer(), it) },
                blobJson = input.blob?.let { json.encodeToString(CodeBlob.serializer(), it) },
                blameJson = input.blame?.let { json.encodeToString(CodeBlame.serializer(), it) },
                filesJson = input.files?.let { json.encodeToString(CodeFiles.serializer(), it) },
                expanded = input.expanded,
                query = input.query,
                commitCount = input.commitCount?.toLong(),
                pending = input.pending,
            ),
        )
        return Screen(screen.title, screen.tabs, tree(screen.treeJson))
    }

    /** The Commits tab (History): the ref picker (+ the path), the commits
     *  as day Sections, `Load more` while `next` (code-view.json `commitsCases`). */
    fun codeCommitsTree(input: CommitsInput): JsonObject = tree(
        dcCodeCommitsTree(
            DcCodeCommitsInput(
                repo = dc(input.repo),
                refName = input.ref,
                path = input.path,
                phone = input.phone,
                utcOffsetMinutes = input.utcOffsetMinutes.toLong(),
                refsJson = refsJson(input.refs),
                refMatchesJson = matchesJson(input.refMatches),
                logJson = input.log?.let { json.encodeToString(CodeLog.serializer(), it) },
                loadingMore = input.loadingMore,
                pending = input.pending,
            ),
        ),
    )
}
