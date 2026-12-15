package com.exponential.app.domain

/**
 * #EXP-2742: THE one tokenizer of inline references (`fixtures/inline-refs.json`,
 * whose `$comment` is the rule): `#IDENT`, `@email`, `~/…` and app URLs, and
 * the chip each one draws. Mirrors web `lib/inline-refs.ts`, desktop
 * `domain::inline_refs` and iOS ExpCore `InlineRefs.swift`; `InlineRefsTest`
 * replays every case. Display only: nothing here ever serializes. Indices are
 * UTF-16 (Kotlin `String`), like the TS reference.
 */
object InlineRefs {

    sealed interface Token {
        val text: String

        data class Issue(override val text: String, val identifier: String) : Token
        data class Mention(override val text: String, val email: String) : Token

        /** An in-app link ([AppLink], never `External` or `Ignore`). */
        data class Link(override val text: String, val link: AppLink) : Token

        /** Another site's http(s) URL: a plain link. */
        data class Url(override val text: String) : Token
    }

    /** A plain run of text, or a token. */
    sealed interface Segment {
        data class Text(val text: String) : Segment
        data class Ref(val token: Token) : Segment
    }

    private const val STOPS = " \t\r\n<>()[]`\"'"
    private const val TRAILING = ".,;:!?*_~"

    private fun isWord(ch: Char?): Boolean =
        ch != null && (ch in 'A'..'Z' || ch in 'a'..'z' || ch in '0'..'9' || ch == '_')

    private fun isLetter(ch: Char?): Boolean = ch != null && (ch in 'A'..'Z' || ch in 'a'..'z')
    private fun isDigit(ch: Char?): Boolean = ch != null && ch in '0'..'9'
    private fun isMentionLocal(ch: Char): Boolean = isLetter(ch) || isDigit(ch) || ch in "._%+-"
    private fun isMentionDomain(ch: Char): Boolean = isLetter(ch) || isDigit(ch) || ch == '.' || ch == '-'

    private fun linkAt(text: String, at: Int, origin: String, team: String?): Token? {
        val shorthand = text.startsWith("~/", at)
        if (!shorthand && !text.regionMatches(at, "http://", 0, 7, ignoreCase = true) &&
            !text.regionMatches(at, "https://", 0, 8, ignoreCase = true)
        ) {
            return null
        }
        val prev = text.getOrNull(at - 1)
        if (isWord(prev) || prev == '[' || prev == '<' || (prev == '(' && text.getOrNull(at - 2) == ']')) return null
        if (shorthand && (prev == '/' || prev == '.' || prev == '-' || prev == '~')) return null
        var end = at
        while (end < text.length && text[end] !in STOPS) end += 1
        while (end > at && text[end - 1] in TRAILING) end -= 1
        val candidate = text.substring(at, end)
        return when (val link = classifyAppLink(candidate, origin, team)) {
            AppLink.Ignore -> null
            is AppLink.External -> if (shorthand) null else Token.Url(candidate)
            is AppLink.App -> if (shorthand) null else Token.Link(candidate, link)
            else -> Token.Link(candidate, link)
        }
    }

    private fun mentionAt(text: String, at: Int): Token? {
        if (text[at] != '@') return null
        var i = at + 1
        while (i < text.length && isMentionLocal(text[i])) i += 1
        if (i == at + 1 || text.getOrNull(i) != '@') return null
        val domainStart = i + 1
        var runEnd = domainStart
        while (runEnd < text.length && isMentionDomain(text[runEnd])) runEnd += 1
        // The longest prefix `X.L` of the run: X non-empty, L two or more letters.
        var end = runEnd
        while (end > domainStart) {
            var letters = end
            while (letters > domainStart && isLetter(text[letters - 1])) letters -= 1
            if (end - letters >= 2 && letters - 1 > domainStart && text[letters - 1] == '.') {
                val token = text.substring(at, end)
                return Token.Mention(token, token.substring(1))
            }
            end -= 1
        }
        return null
    }

    /** `{PREFIX}-{number}` at [from]: a letter, letters or digits, `-`,
     *  digits ([upper] = the letters uppercase only); its end, or -1. */
    private fun identifierEnd(text: String, from: Int, upper: Boolean): Int {
        val first = text.getOrNull(from)
        if (first == null || !(if (upper) first in 'A'..'Z' else isLetter(first))) return -1
        var i = from + 1
        while (i < text.length && (if (upper) text[i] in 'A'..'Z' || isDigit(text[i]) else isLetter(text[i]) || isDigit(text[i]))) i += 1
        if (text.getOrNull(i) != '-') return -1
        i += 1
        val digits = i
        while (i < text.length && isDigit(text[i])) i += 1
        return if (i == digits) -1 else i
    }

    private fun issueAt(text: String, at: Int, bare: Boolean): Token? {
        val prev = text.getOrNull(at - 1)
        val start: Int
        val upper: Boolean
        if (text[at] == '#') {
            if (isWord(prev) || prev == '#') return null
            start = at + 1
            upper = false
        } else if (bare) {
            if (isWord(prev) || prev == '#' || prev == '-') return null
            start = at
            upper = true
        } else {
            return null
        }
        val end = identifierEnd(text, start, upper)
        if (end < 0) return null
        val after = text.getOrNull(end)
        if (isWord(after) || after == '-') return null
        return Token.Issue(text.substring(at, end), text.substring(start, end))
    }

    /** The text as plain segments and tokens that concatenate back to it. */
    fun segments(text: String, origin: String, team: String?, bare: Boolean = false): List<Segment> {
        val out = mutableListOf<Segment>()
        var plainFrom = 0
        var at = 0
        while (at < text.length) {
            val token = linkAt(text, at, origin, team) ?: mentionAt(text, at) ?: issueAt(text, at, bare)
            if (token == null) {
                at += 1
                continue
            }
            if (at > plainFrom) out.add(Segment.Text(text.substring(plainFrom, at)))
            out.add(Segment.Ref(token))
            at += token.text.length
            plainFrom = at
        }
        if (plainFrom < text.length) out.add(Segment.Text(text.substring(plainFrom)))
        return out
    }

    /** The tokens with their start offsets, in order. */
    fun spans(text: String, origin: String, team: String?, bare: Boolean = false): List<Pair<Int, Token>> {
        val out = mutableListOf<Pair<Int, Token>>()
        var at = 0
        for (segment in segments(text, origin, team, bare)) {
            when (segment) {
                is Segment.Text -> at += segment.text.length
                is Segment.Ref -> {
                    out.add(at to segment.token)
                    at += segment.token.text.length
                }
            }
        }
        return out
    }

    /** The tokens alone, in order. */
    fun tokens(text: String, origin: String, team: String?, bare: Boolean = false): List<Token> =
        segments(text, origin, team, bare).mapNotNull { (it as? Segment.Ref)?.token }

    // ── Chips ────────────────────────────────────────────────────────────────

    enum class ChipKind(val wire: String) {
        Issue("issue"), Mention("mention"), Session("session"), Board("board"), Agent("agent"),
        Repo("repo"), Pull("pull"), Branch("branch"), Commit("commit"), Ci("ci");

        companion object {
            fun of(wire: String): ChipKind? = entries.firstOrNull { it.wire == wire }
        }
    }

    /** `kinds.tones`. */
    enum class Tone(val wire: String) {
        Green("green"), Violet("violet"), Red("red"), Blue("blue"), Muted("muted");

        companion object {
            fun of(wire: String?): Tone? = entries.firstOrNull { it.wire == wire }
        }
    }

    /** THE genUI inline Chip: [icon] (a concept; `status` = the issue's own
     *  status glyph), [ident] painted mono before [label], [tone] colours the icon. */
    data class Chip(
        val kind: ChipKind,
        val label: String,
        val icon: String? = null,
        val ident: String? = null,
        val tone: Tone? = null,
    )

    /** A text run's render: plain text, a plain link, or a chip. */
    sealed interface Shown {
        data class Text(val text: String) : Shown
        data class Link(val text: String, val href: String) : Shown
        data class ChipRef(val text: String, val href: String?, val chip: Chip) : Shown
    }

    data class Look(val icon: String, val tone: Tone)
    data class IssueRow(val identifier: String, val title: String)
    data class PullRow(val title: String?, val state: String)

    /** [status] = ci-run.json's run/job status (`queued` | `running` | `passed` | `failed` | `cancelled`). */
    data class CiRunRow(val name: String, val number: Int, val status: String)
    data class CiJobRow(val runId: String, val name: String, val status: String)

    /** What the viewer has SYNCED, each answer null when it does not. */
    open class World {
        open fun issue(identifier: String): IssueRow? = null
        open fun member(email: String): String? = null
        open fun session(id: String): String? = null
        open fun board(slug: String): String? = null
        open fun agent(id: String): String? = null
        open fun repos(): List<RepoPage.LinkRepo> = emptyList()
        open fun pull(repo: RepoPage.LinkRepo, number: Int): PullRow? = null
        open fun ciRun(id: String): CiRunRow? = null
        open fun ciJob(id: String): CiJobRow? = null
        /** #EXP-2767: the team's boards' prefixes, current and previous
         *  (renames.json `currentIdentifier`); empty = no aliases. */
        open fun boardPrefixes(): List<Renames.PrefixHolder> = emptyList()
    }

    /** inline-refs.json `kinds` (InlineRefsTest locks them). */
    object Kinds {
        const val ISSUE_ICON = "status"
        const val SESSION_ICON = "coding-running"
        const val SESSION_BLANK = "Session"
        const val BOARD_ICON = "nav-boards"
        const val AGENT_ICON = "settings-agents"
        const val REPO_ICON = "ui-repository"
        const val BRANCH_ICON = "ui-branch"
        const val COMMIT_ICON = "ui-commit"
        const val SHA_LENGTH = 7
        val PULL_STATES: Map<String, Look> = linkedMapOf(
            "open" to Look("pr-open", Tone.Green),
            "merged" to Look("pr-merged", Tone.Violet),
            "closed" to Look("pr-closed", Tone.Red),
            "draft" to Look("pr-draft", Tone.Muted),
        )
        val CI_STATUSES: Map<String, Look> = linkedMapOf(
            "queued" to Look("ci-queued", Tone.Muted),
            "running" to Look("ci-running", Tone.Blue),
            "passed" to Look("ci-passed", Tone.Green),
            "failed" to Look("ci-failed", Tone.Red),
            "cancelled" to Look("ci-skipped", Tone.Muted),
        )
    }

    private fun issueChip(world: World, identifier: String): Chip? {
        val upper = identifier.uppercase()
        val issue = world.issue(upper)
            ?: Renames.currentIdentifier(upper, world.boardPrefixes()).takeIf { it != upper }?.let(world::issue)
            ?: return null
        val title = issue.title.trim()
        return if (title.isNotEmpty()) {
            Chip(ChipKind.Issue, title, icon = Kinds.ISSUE_ICON, ident = issue.identifier)
        } else {
            Chip(ChipKind.Issue, issue.identifier, icon = Kinds.ISSUE_ICON)
        }
    }

    /** The chip a route link draws, null = a plain link. */
    fun linkChip(link: AppLink, team: String?, world: World): Chip? {
        if (team.isNullOrEmpty()) return null
        val linkTeam = appLinkTeam(link).takeIf { link !is AppLink.App } ?: return null
        if (!linkTeam.equals(team, ignoreCase = true)) return null
        fun repoOf(name: String) = RepoPage.repoLinkRepo(world.repos(), team, name)
        return when (link) {
            is AppLink.Issue -> issueChip(world, link.identifier)
            is AppLink.IssueRef -> issueChip(world, link.identifier)
            is AppLink.Session -> world.session(link.sessionId)?.let {
                Chip(ChipKind.Session, it.trim().ifEmpty { Kinds.SESSION_BLANK }, icon = Kinds.SESSION_ICON)
            }
            is AppLink.Board -> world.board(link.boardSlug)?.let { Chip(ChipKind.Board, it, icon = Kinds.BOARD_ICON) }
            is AppLink.Agent -> world.agent(link.agentId)?.let { Chip(ChipKind.Agent, it, icon = Kinds.AGENT_ICON) }
            is AppLink.Repo -> repoOf(link.repo)?.let { Chip(ChipKind.Repo, it.fullName, icon = Kinds.REPO_ICON) }
            is AppLink.Pull -> {
                val repo = RepoPage.pullLinkRepo(world.repos(), team, link.repo) ?: return null
                val pr = world.pull(repo, link.number) ?: return null
                val look = Kinds.PULL_STATES[pr.state] ?: return null
                val title = (pr.title ?: "").trim()
                val ident = "#${link.number}"
                if (title.isNotEmpty()) {
                    Chip(ChipKind.Pull, title, icon = look.icon, ident = ident, tone = look.tone)
                } else {
                    Chip(ChipKind.Pull, ident, icon = look.icon, tone = look.tone)
                }
            }
            is AppLink.Branch -> repoOf(link.repo)?.let { Chip(ChipKind.Branch, link.ref, icon = Kinds.BRANCH_ICON) }
            is AppLink.Commit -> repoOf(link.repo)?.let {
                Chip(ChipKind.Commit, link.sha.take(Kinds.SHA_LENGTH).lowercase(), icon = Kinds.COMMIT_ICON)
            }
            is AppLink.CiRun -> {
                val run = world.ciRun(link.runId) ?: return null
                val job = link.jobId?.let(world::ciJob)?.takeIf { it.runId == link.runId }
                val (label, status) = if (job != null) job.name to job.status else "${run.name} #${run.number}" to run.status
                val look = Kinds.CI_STATUSES[status] ?: Kinds.CI_STATUSES.getValue("queued")
                Chip(ChipKind.Ci, label, icon = look.icon, tone = look.tone)
            }
            else -> null
        }
    }

    /** One token's render: a chip, a plain link, or null = text. */
    fun tokenChip(token: Token, team: String?, world: World): Shown? = when (token) {
        is Token.Issue -> issueChip(world, token.identifier)?.let { chip ->
            Shown.ChipRef(token.text, "~/issues/${chip.ident ?: chip.label}", chip)
        }
        is Token.Mention -> world.member(token.email.lowercase())?.let { name ->
            Shown.ChipRef(token.text, null, Chip(ChipKind.Mention, "@${name.trim().ifEmpty { token.email }}"))
        }
        is Token.Url -> Shown.Link(token.text, token.text)
        is Token.Link -> linkChip(token.link, team, world)?.let { Shown.ChipRef(token.text, token.text, it) }
            ?: Shown.Link(token.text, token.text)
    }

    /** The render of a text run: plain text (merged), plain links and chips. */
    fun chipSegments(text: String, origin: String, team: String?, bare: Boolean, world: World): List<Shown> {
        val out = mutableListOf<Shown>()
        fun pushText(piece: String) {
            if (piece.isEmpty()) return
            val last = out.lastOrNull()
            if (last is Shown.Text) out[out.size - 1] = Shown.Text(last.text + piece) else out.add(Shown.Text(piece))
        }
        for (segment in segments(text, origin, team, bare)) {
            when (segment) {
                is Segment.Text -> pushText(segment.text)
                is Segment.Ref -> tokenChip(segment.token, team, world)?.let(out::add) ?: pushText(segment.token.text)
            }
        }
        return out
    }

    /** #EXP-1674 / #EXP-2742: a `hostLinks` Text's links (an app surface's Row
     *  subtitle): every token as a plain link, `#IDENT` through its issue's
     *  team ([teamOf], null = unresolved = text, #EXP-2664); null = no link. */
    fun textLinks(
        text: String,
        origin: String,
        team: String?,
        teamOf: (identifier: String) -> String?,
    ): List<Pair<String, String?>>? {
        var linked = false
        val out = segments(text, origin, team).map { segment ->
            val token = (segment as? Segment.Ref)?.token
            when {
                token == null -> (segment as Segment.Text).text to null
                token is Token.Mention -> token.text to null
                else -> {
                    val href = if (token is Token.Issue) {
                        expandTeamLink("~/issues/${token.identifier}", teamOf(token.identifier))
                    } else {
                        token.text
                    }
                    if (href != null) linked = true
                    token.text to href
                }
            }
        }
        return if (linked) out else null
    }

    // ── Bare app URLs in markdown ────────────────────────────────────────────

    private fun isFenceLine(line: String): Boolean {
        var at = 0
        while (at < 3 && line.getOrNull(at) == ' ') at += 1
        return line.startsWith("```", at) || line.startsWith("~~~", at)
    }

    /** A bare app URL that chips, as its team shorthand; null = as written. */
    private fun shorthandOf(token: Token?, team: String, world: World): String? {
        if (token !is Token.Link || !token.text.contains("://") || linkChip(token.link, team, world) == null) return null
        val rest = token.text.substring(token.text.indexOf("://") + 3)
        val pathStart = rest.indexOfFirst { it == '/' || it == '?' || it == '#' }.let { if (it < 0) rest.length else it }
        val path = rest.substring(pathStart)
        val plain = path.substringBefore('#')
        val match = Regex("^/t/[^/?]+/(.*)$", RegexOption.DOT_MATCHES_ALL).find(plain) ?: return null
        return "~/${match.groupValues[1]}"
    }

    private fun urlsOfLine(line: String, origin: String, team: String, world: World): String {
        val out = StringBuilder()
        var at = 0
        while (at < line.length) {
            val ch = line[at]
            if (ch == '`') {
                var run = at
                while (line.getOrNull(run) == '`') run += 1
                val width = run - at
                var close = run
                var end = -1
                while (close < line.length) {
                    if (line[close] != '`') {
                        close += 1
                        continue
                    }
                    var closeRun = close
                    while (line.getOrNull(closeRun) == '`') closeRun += 1
                    if (closeRun - close == width) {
                        end = closeRun
                        break
                    }
                    close = closeRun
                }
                val stop = if (end == -1) run else end
                out.append(line, at, stop)
                at = stop
                continue
            }
            if (ch == 'h' || ch == 'H') {
                val token = linkAt(line, at, origin, team)
                if (token != null) {
                    out.append(shorthandOf(token, team, world) ?: token.text)
                    at += token.text.length
                    continue
                }
            }
            out.append(ch)
            at += 1
        }
        return out.toString()
    }

    /** Markdown with every bare app URL that chips rewritten to its `~/` form,
     *  outside fences and code spans (inline-refs.json `proseCases`). */
    fun appUrls(markdown: String, origin: String, team: String?, world: World): String {
        if (team.isNullOrEmpty() || !markdown.contains("://")) return markdown
        var fence: String? = null
        return markdown.split('\n').joinToString("\n") { line ->
            if (isFenceLine(line)) {
                val mark = line.trimStart().take(3)
                if (fence == null) fence = mark else if (fence == mark) fence = null
                line
            } else if (fence == null) {
                urlsOfLine(line, origin, team, world)
            } else {
                line
            }
        }
    }
}
