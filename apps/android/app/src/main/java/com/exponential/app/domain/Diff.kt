package com.exponential.app.domain

import at.exponential.domain.ffi.DcDiffFile
import at.exponential.domain.ffi.DcDiffHunk
import at.exponential.domain.ffi.DcDiffLine
import at.exponential.domain.ffi.DcDiffLineKind
import at.exponential.domain.ffi.DcDiffParsed
import at.exponential.domain.ffi.DcDiffStatus
import at.exponential.domain.ffi.DcFast.diffAdditionsLabel
import at.exponential.domain.ffi.DcFast.diffDeletionsLabel
import at.exponential.domain.ffi.DcFast.diffFromPullFile
import at.exponential.domain.ffi.DcFast.diffMergeFilesByPath
import at.exponential.domain.ffi.DcFast.diffParse
import at.exponential.domain.ffi.DcFast.diffParsePatch
import at.exponential.domain.ffi.DcFast.diffRender
import at.exponential.domain.ffi.DcFast.diffSummaryLabel
import at.exponential.domain.ffi.DcFast.diffTotals
import at.exponential.domain.ffi.DcFast.diffUnchangedBefore
import at.exponential.domain.ffi.DcFast.diffUnchangedBetween
import at.exponential.domain.ffi.DcFast.diffUnchangedLabel

/**
 * EXP-895 — the ONE diff model every client renders, and the ONE parser that
 * builds it, byte-locked by `fixtures/diff/cases.json` + `summary.json`.
 * #EXP-2452: a thin wrapper over the Rust domain core (`domain::diff` through
 * `domain-ffi`'s `diff_*` exports); this file keeps the Kotlin model the
 * screens draw and maps it across.
 *
 * Three producers feed the same model:
 *   1. `git diff` output from the desktop worktree (`diff --git` sections),
 *   2. the steer relay's per-call tool diffs (bare `--- a/x` / `+++ b/x`
 *      sections, optionally cut with a trailing `\ N more lines truncated`
 *      marker),
 *   3. GitHub's PullFile `patch` (hunks only; the path and status arrive
 *      beside it) — [parsePatch] / [fromPullFile].
 */
object Diff {

    // ── Model ───────────────────────────────────────────────────────────────

    enum class Status(val wire: String) {
        ADDED("added"),
        REMOVED("removed"),
        MODIFIED("modified"),
        RENAMED("renamed"),
        COPIED("copied");

        companion object {
            /**
             * GitHub's file status vocabulary → ours. `changed`, `unchanged`
             * and anything a future API adds read as [MODIFIED].
             */
            fun fromPullFile(raw: String): Status = when (raw) {
                "added" -> ADDED
                "removed" -> REMOVED
                "modified" -> MODIFIED
                "renamed" -> RENAMED
                "copied" -> COPIED
                else -> MODIFIED
            }
        }
    }

    enum class LineKind { ADD, DEL, CONTEXT, META }

    data class Line(
        val kind: LineKind,
        /** 1-based line number on the old side; absent on `add`/`meta`. */
        val oldNo: Int? = null,
        /** 1-based line number on the new side; absent on `del`/`meta`. */
        val newNo: Int? = null,
        /** The line's content, its one-character sign stripped. */
        val text: String,
    )

    data class Hunk(
        val oldStart: Int,
        val oldLines: Int,
        val newStart: Int,
        val newLines: Int,
        /** The verbatim `@@ … @@` line, section heading and all. */
        val header: String,
        val lines: List<Line>,
    )

    data class File(
        val path: String,
        /** Only on [Status.RENAMED]/[Status.COPIED]: where the file came from. */
        val previousPath: String? = null,
        val status: Status = Status.MODIFIED,
        val additions: Int = 0,
        val deletions: Int = 0,
        val binary: Boolean = false,
        val hunks: List<Hunk> = emptyList(),
    )

    data class Parsed(
        val files: List<File>,
        /**
         * Lines the PUBLISHER dropped, read back off its `\ N more lines
         * truncated` marker (EXP-786). Null when the diff is whole.
         */
        val truncatedLines: Int? = null,
    )

    /**
     * Every line number and count saturates here (i32::MAX, the core's
     * `diff_line_max`) — the natives carry 32-bit counters.
     */
    const val LINE_MAX: Int = 2147483647

    // ── the bridge ──────────────────────────────────────────────────────────

    internal fun dc(status: Status): DcDiffStatus = DcDiffStatus.valueOf(status.name)

    private fun dc(line: Line) = DcDiffLine(kind = DcDiffLineKind.valueOf(line.kind.name), oldNo = line.oldNo, newNo = line.newNo, text = line.text)

    private fun dc(hunk: Hunk) = DcDiffHunk(
        oldStart = hunk.oldStart, oldLines = hunk.oldLines, newStart = hunk.newStart, newLines = hunk.newLines,
        header = hunk.header, lines = hunk.lines.map { dc(it) },
    )

    /** [withHunks] false = the counts only (a derivation that never reads a hunk). */
    internal fun dc(file: File, withHunks: Boolean = true) = DcDiffFile(
        path = file.path, previousPath = file.previousPath, status = dc(file.status),
        additions = file.additions, deletions = file.deletions, binary = file.binary,
        hunks = if (withHunks) file.hunks.map { dc(it) } else emptyList(),
    )

    private fun dc(parsed: Parsed) = DcDiffParsed(files = parsed.files.map { dc(it) }, truncatedLines = parsed.truncatedLines)

    /** A hunk's header numbers only (the unchanged-run rules never read its lines). */
    private fun header(hunk: Hunk) = DcDiffHunk(hunk.oldStart, hunk.oldLines, hunk.newStart, hunk.newLines, hunk.header, emptyList())

    private fun of(line: DcDiffLine) = Line(kind = LineKind.valueOf(line.kind.name), oldNo = line.oldNo, newNo = line.newNo, text = line.text)

    private fun of(hunk: DcDiffHunk) = Hunk(hunk.oldStart, hunk.oldLines, hunk.newStart, hunk.newLines, hunk.header, hunk.lines.map { of(it) })

    private fun of(file: DcDiffFile) = File(
        path = file.path, previousPath = file.previousPath, status = Status.valueOf(file.status.name),
        additions = file.additions, deletions = file.deletions, binary = file.binary, hunks = file.hunks.map { of(it) },
    )

    // ── Parsing ─────────────────────────────────────────────────────────────

    /**
     * Read any of the three forms into the model, auto-detected (a hunks-only
     * text = ONE file with an EMPTY path, status `modified`). Garbage,
     * whitespace and the empty string all yield no files.
     */
    fun parse(text: String): Parsed {
        if (text.isEmpty()) return Parsed(emptyList())
        // Agent output is untrusted: a core failure parses as nothing, as garbage does.
        val parsed = try { diffParse(text) } catch (_: at.exponential.domain.ffi.DcException) { return Parsed(emptyList()) }
        return Parsed(parsed.files.map { of(it) }, parsed.truncatedLines)
    }

    /**
     * EXP-938 (perf): does [text] OPEN on a file header that names a path — a
     * `diff --git <a> <b>` line or a bare `--- <path>` opener — so [parse] is
     * certain to seal a pathed file from its first section? Decided on the
     * first line alone, with the parser's own path rules, so a caller asking
     * only "any row at all?" can skip the parse. No core export: kept here.
     */
    fun opensNamedFile(text: String): Boolean {
        val first = text.substringBefore('\n')
        return when {
            first.startsWith("diff --git ") ->
                !diffGitNewPath(first.substring("diff --git ".length)).isNullOrEmpty()
            first.startsWith("--- ") -> {
                val payload = cutPath(first.substring(4))
                payload != "/dev/null" && payload.isNotEmpty() && stripAb(payload).isNotEmpty()
            }
            else -> false
        }
    }

    /** The quoted form of a `diff --git <a> <b>` pair, which parses exactly. */
    private val DIFF_GIT_QUOTED = Regex("""(?:"(?:[^"]*)"|\S+)\s+"([^"]*)"""")

    /** A header payload → a display path: one trailing `\r` dropped, cut at the first TAB, quotes unwrapped. */
    private fun cutPath(raw: String): String {
        val line = raw.removeSuffix("\r")
        val tab = line.indexOf('\t')
        var s = if (tab >= 0) line.substring(0, tab) else line
        if (s.length >= 2 && s.startsWith("\"") && s.endsWith("\"")) s = s.substring(1, s.length - 1)
        return s
    }

    /** Drop the one `a/`/`b/` prefix git puts on `---`, `+++` and `diff --git` paths. */
    private fun stripAb(s: String): String =
        if (s.startsWith("a/") || s.startsWith("b/")) s.substring(2) else s

    /** The b-side of a `diff --git <a> <b>` line: quoted pairs exactly, else the last ` b/`. */
    private fun diffGitNewPath(rest: String): String? {
        val quoted = DIFF_GIT_QUOTED.matchEntire(rest)
        if (quoted != null) return stripAb(quoted.groupValues[1])
        val at = rest.lastIndexOf(" b/")
        if (at >= 0) return rest.substring(at + 3)
        val trimmed = rest.trim()
        return if (trimmed.isNotEmpty()) stripAb(trimmed) else null
    }

    /**
     * A hunks-only patch whose path and status the CALLER knows (GitHub's
     * PullFile, the desktop's per-file `git diff` wrappers). A missing or
     * empty patch is a file with no hunks.
     */
    fun parsePatch(path: String, status: Status, patch: String?): File {
        if (patch.isNullOrEmpty()) return File(path = path, status = status)
        return try { of(diffParsePatch(path, dc(status), patch)) } catch (_: at.exponential.domain.ffi.DcException) { File(path = path, status = status) }
    }

    /**
     * One GitHub PullFile → one [File] (web `fromPullFile`). Without hunks
     * GitHub's own counts are kept, clamped to `0..LINE_MAX`.
     */
    fun fromPullFile(
        filename: String,
        previousFilename: String?,
        status: String,
        additions: Long,
        deletions: Long,
        patch: String?,
    ): File = of(diffFromPullFile(filename, previousFilename, status, additions, deletions, patch))

    // ── Derivations ─────────────────────────────────────────────────────────

    data class Totals(val files: Int, val additions: Int, val deletions: Int)

    fun totals(files: List<File>): Totals {
        val totals = diffTotals(files.map { dc(it, withHunks = false) })
        return Totals(totals.files.toInt(), totals.additions, totals.deletions)
    }

    /**
     * Fold sections that name the SAME path into one file, in order of first
     * appearance: hunks concatenate, counts sum, the LATER section's status,
     * binary flag and (when it has one) previousPath win.
     */
    fun mergeFilesByPath(files: List<File>): List<File> = diffMergeFilesByPath(files.map { dc(it) }).map { of(it) }

    /** Unchanged lines above a file's FIRST hunk. */
    fun unchangedBefore(first: Hunk): Int = diffUnchangedBefore(header(first))

    /** Unchanged lines between two consecutive hunks of one file. */
    fun unchangedBetween(prev: Hunk, next: Hunk): Int = diffUnchangedBetween(header(prev), header(next))

    fun unchangedLabel(n: Int): String = diffUnchangedLabel(n)

    fun additionsLabel(n: Int): String = diffAdditionsLabel(n)

    /** U+2212 MINUS SIGN, not a hyphen. */
    fun deletionsLabel(n: Int): String = diffDeletionsLabel(n)

    fun summaryLabel(files: Int, additions: Int, deletions: Int): String =
        diffSummaryLabel(files.toLong(), additions, deletions)

    /** The byte-lock projection: one string per row, the whole [Parsed] flattened (the fixture's `expected`). */
    fun render(parsed: Parsed): List<String> = diffRender(dc(parsed))
}
