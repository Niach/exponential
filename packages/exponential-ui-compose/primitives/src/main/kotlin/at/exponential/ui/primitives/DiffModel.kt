package at.exponential.ui.primitives

/**
 * #EDE-358 (packages/exponential-ui/docs/diff-graph-contract.md §1): the Diff
 * model, the SDK's src/diff.ts (eui-core `diff_view.rs`, Swift
 * `DiffModel.swift`); `DiffGraphTest` replays fixtures/diff.json through it.
 * ONE file's hunks-only patch (GitHub's PullFile `patch`: `@@` headers,
 * signed lines, `\` notes) → the counts and the rows the Diff body paints,
 * by the rules of the app's `parsePatch`.
 */
object Diff {
    /** style.json `diff` (px). */
    data class Geometry(
        val headerHeight: Double = 28.0,
        val lineHeight: Double = 18.0,
        val gutterWidth: Double = 40.0,
        val signWidth: Double = 16.0,
        val paddingX: Double = 12.0,
    )

    val GEOMETRY = Geometry()

    /** Every line number and count saturates here (i32::MAX), as the app's model. */
    const val LINE_MAX = 2147483647

    /** Rows above this are painted in their `kind` colour, never tokenized. */
    const val TOKENIZE_MAX_ROWS = 1500

    val STATUSES = listOf("added", "removed", "modified", "renamed", "copied")

    /** The header's one-letter status. */
    val STATUS_LETTER = mapOf("added" to "A", "removed" to "D", "modified" to "M", "renamed" to "R", "copied" to "C")

    /**
     * One body row: [kind] `gap` | `hunk` | `add` | `del` | `context` | `meta`;
     * [old] / [new] the 1-based numbers (null where the side has none);
     * [text] the line without its sign (a `hunk` row: the verbatim `@@`
     * line; a `gap`: ""); [count] the unchanged lines a `gap` stands for.
     */
    data class Row(val kind: String, val old: Int?, val new: Int?, val text: String, val count: Int)

    data class Model(val additions: Int = 0, val deletions: Int = 0, val binary: Boolean = false, val rows: List<Row> = emptyList())

    private val HUNK_HEADER = Regex("""^@@ -(\d+)(?:,(\d+))? \+(\d+)(?:,(\d+))? @@""")

    private fun clampDigits(digits: String): Int {
        val n = digits.toDoubleOrNull() ?: return LINE_MAX
        if (!n.isFinite()) return LINE_MAX
        if (n <= 0.0) return 0
        return if (n > LINE_MAX) LINE_MAX else n.toInt()
    }

    private fun step(n: Int): Int = if (n >= LINE_MAX) LINE_MAX else n + 1

    /** An unknown or missing status reads `modified`. */
    fun statusOf(value: Any?): String = (value as? String)?.takeIf { it in STATUSES } ?: "modified"

    /**
     * The patch → its rows: a `gap` before each hunk that skips context (> 0),
     * the `hunk` row, then its lines bounded by the header's counts (`\`
     * notes never count). A line past the counts ends the hunk; before any
     * hunk `Binary files …` / `GIT binary patch` marks the file binary. Not a
     * string or "" = no rows.
     */
    fun model(patch: Any?): Model {
        if (patch !is String || patch.isEmpty()) return Model()
        val rows = ArrayList<Row>()
        var additions = 0
        var deletions = 0
        var binary = false
        var inHunk = false
        var hunks = 0
        var prevEnd = 0
        var remOld = 0
        var remNew = 0
        var oldNo = 0
        var newNo = 0
        for (raw in patch.split("\n")) {
            if (raw.startsWith("@@")) {
                inHunk = false
                remOld = 0
                remNew = 0
                val m = HUNK_HEADER.find(raw) ?: continue
                val oldStart = clampDigits(m.groupValues[1])
                val oldLines = m.groups[2]?.value?.let(::clampDigits) ?: 1
                val newStart = clampDigits(m.groupValues[3])
                val newLines = m.groups[4]?.value?.let(::clampDigits) ?: 1
                val skipped = maxOf(0L, if (hunks == 0) newStart - 1L else newStart.toLong() - prevEnd).toInt()
                if (skipped > 0) rows.add(Row("gap", null, null, "", skipped))
                rows.add(Row("hunk", null, null, raw, 0))
                hunks += 1
                prevEnd = minOf(LINE_MAX.toLong(), newStart.toLong() + newLines).toInt()
                inHunk = true
                remOld = oldLines
                remNew = newLines
                oldNo = oldStart
                newNo = newStart
                continue
            }
            if (inHunk && raw.startsWith("\\")) {
                rows.add(Row("meta", null, null, if (raw.startsWith("\\ ")) raw.substring(2) else raw.substring(1), 0))
                continue
            }
            if (inHunk && (remOld > 0 || remNew > 0)) {
                val sign = raw.firstOrNull()
                if (sign == '+') {
                    additions += 1
                    rows.add(Row("add", null, newNo, raw.substring(1), 0))
                    newNo = step(newNo)
                    remNew -= 1
                    continue
                }
                if (sign == '-') {
                    deletions += 1
                    rows.add(Row("del", oldNo, null, raw.substring(1), 0))
                    oldNo = step(oldNo)
                    remOld -= 1
                    continue
                }
                if (sign == ' ' || raw.isEmpty()) {
                    rows.add(Row("context", oldNo, newNo, if (raw.isEmpty()) "" else raw.substring(1), 0))
                    oldNo = step(oldNo)
                    newNo = step(newNo)
                    remOld -= 1
                    remNew -= 1
                    continue
                }
                inHunk = false
                remOld = 0
                remNew = 0
            }
            if (hunks == 0 && (raw.startsWith("Binary files ") || raw.startsWith("GIT binary patch"))) binary = true
        }
        return Model(additions, deletions, binary, rows)
    }

    /** The strings.json id of the note a Diff without rows shows (the app's `noHunksNote`). */
    fun note(model: Model, status: Any?): String {
        if (model.binary) return "diffBinary"
        return when (statusOf(status)) {
            "added" -> "diffEmptyAdded"
            "removed" -> "diffRemoved"
            "renamed" -> "diffRenamed"
            "copied" -> "diffCopied"
            else -> "diffNoText"
        }
    }

    data class PathParts(val dir: String, val base: String)

    /** The header's path halves: the directory (with its trailing `/`) and the basename. */
    fun pathParts(path: Any?): PathParts {
        val text = path as? String ?: ""
        val slash = text.lastIndexOf('/')
        return PathParts(if (slash >= 0) text.substring(0, slash + 1) else "", text.substring(slash + 1))
    }

    data class CountLabels(val additions: String, val deletions: String)

    /** `+12` and `−3` (U+2212 MINUS SIGN, as the app). */
    fun countLabels(model: Model): CountLabels = CountLabels("+${model.additions}", "−${model.deletions}")

    /** catalog/code.json `extensions` (gated equal by `DiffGraphTest`). */
    val CODE_EXTENSIONS: Map<String, String> = mapOf(
        "json" to "json", "jsonc" to "json", "json5" to "json", "js" to "js", "mjs" to "js", "cjs" to "js", "jsx" to "tsx",
        "ts" to "ts", "mts" to "ts", "cts" to "ts", "tsx" to "tsx", "rs" to "rust", "swift" to "swift", "kt" to "kotlin",
        "kts" to "kotlin", "py" to "python", "pyi" to "python", "sh" to "bash", "bash" to "bash", "zsh" to "bash", "fish" to "bash",
        "html" to "html", "htm" to "html", "vue" to "html", "svelte" to "html", "astro" to "html", "css" to "css", "scss" to "scss",
        "sass" to "scss", "less" to "scss", "sql" to "sql", "yml" to "yaml", "yaml" to "yaml", "md" to "markdown",
        "markdown" to "markdown", "mdx" to "markdown", "go" to "go", "java" to "java", "c" to "c", "h" to "c", "cpp" to "cpp",
        "cc" to "cpp", "cxx" to "cpp", "hpp" to "cpp", "hh" to "cpp", "hxx" to "cpp", "cs" to "csharp", "rb" to "ruby",
        "rake" to "ruby", "gemspec" to "ruby", "php" to "php", "lua" to "lua", "xml" to "xml", "svg" to "xml", "plist" to "xml",
        "xsd" to "xml", "csproj" to "xml", "toml" to "toml", "ini" to "toml", "cfg" to "toml", "dockerfile" to "dockerfile",
        "diff" to "diff", "patch" to "diff", "log" to "ansi",
    )

    /** catalog/code.json `filenames` (gated equal by `DiffGraphTest`). */
    val CODE_FILENAMES: Map<String, String> = mapOf(
        "dockerfile" to "dockerfile", "containerfile" to "dockerfile", "makefile" to "bash", "gemfile" to "ruby",
        "rakefile" to "ruby", "cargo.lock" to "toml", ".bashrc" to "bash", ".zshrc" to "bash", ".profile" to "bash",
        ".bash_profile" to "bash", ".env" to "bash",
    )

    /**
     * #EXP-2224 (fixtures/code-language.json): the language a file path is
     * coloured in (src/code.ts `codeLanguageForPath`): its last segment
     * lower-cased in `filenames`, else its extension in `extensions`, else
     * the part before its first `.` in `filenames`, else `plain`.
     */
    fun languageForPath(path: Any?): String {
        if (path !is String) return "plain"
        val name = path.substring(maxOf(path.lastIndexOf('/'), path.lastIndexOf('\\')) + 1).lowercase()
        if (name.isEmpty()) return "plain"
        CODE_FILENAMES[name]?.let { return it }
        val dot = name.lastIndexOf('.')
        if (dot > 0) {
            CODE_EXTENSIONS[name.substring(dot + 1)]?.let { return it }
            CODE_FILENAMES[name.substring(0, name.indexOf('.'))]?.let { return it }
        }
        return "plain"
    }

    /** A code line with every tab expanded to the next 4-column stop (CSS `tab-size: 4`). */
    fun expandTabs(text: String): String {
        if ('\t' !in text) return text
        val b = StringBuilder()
        var col = 0
        for (ch in text) {
            if (ch == '\t') {
                val n = 4 - col % 4
                repeat(n) { b.append(' ') }
                col += n
            } else {
                b.append(ch)
                col += 1
            }
        }
        return b.toString()
    }
}
