package com.exponential.app.domain

/**
 * #EXP-1616 THE REPO PAGE ×4 (fixtures/repo-page.json: its `$comment` is the
 * spec). Pure folds every host replays: the PR tree ([repoPrTree]), the
 * branch list ([repoBranches]) and a repo row's checks rollup on Settings ›
 * Repositories ([repoChecksRollup]). Mirrors the TS reference
 * `packages/domain-contract/src/repo-page.ts`; `RepoPageTest` replays every
 * case, comparing the whole result.
 */
object RepoPage {

    /** repo-page.json `tabs` ids. */
    const val TAB_CODE = "code"
    const val TAB_PULLS = "pulls"
    const val TAB_COMMITS = "commits"
    const val TAB_RUNS = "runs"
    const val TAB_BRANCHES = "branches"
    const val TAB_SETTINGS = "settings"

    data class Tab(val id: String, val label: String)

    /** repo-page.json `tabs`, in order. */
    val TABS: List<Tab> = listOf(
        Tab(TAB_CODE, "Code"),
        Tab(TAB_PULLS, "Pull requests"),
        Tab(TAB_COMMITS, "Commits"),
        Tab(TAB_RUNS, "Runs"),
        Tab(TAB_BRANCHES, "Branches"),
        Tab(TAB_SETTINGS, "Settings"),
    )

    /** repo-page.json `copy`. */
    object Copy {
        object Provider {
            const val GITHUB = "GitHub"
            const val ECODE = "Exponential"
        }

        object Add {
            const val TITLE = "Add repository"
            const val GITHUB = "GitHub"
            const val ECODE = "Exponential"
            const val NAME = "Name"
            const val DEFAULT_BRANCH = "Default branch"
            const val MIRROR = "Mirror to GitHub"
            const val MIRROR_URL = "Mirror URL"
            const val CANCEL = "Cancel"
            const val CREATE = "Create"
        }

        /** #EXP-2171 `copy.new`: the New › Repository page. */
        object New {
            const val TITLE = "New repository"
            const val HOSTED = "Host on Exponential"
            const val HOSTED_HINT = "Git hosted by Exponential. Nothing else to set up."
            const val GITHUB = "Link from GitHub"
            const val GITHUB_HINT = "The code stays on GitHub."
            const val DESCRIPTION = "Description"
            const val RUN_CI = "Run CI"
            const val CREATE = "Create repository"
            const val LINK = "Link repository"
            const val CONNECT_GITHUB = "Connect GitHub"
            /** #EXP-2176: the hosted form's sync mode row. */
            const val SYNC = "Sync with GitHub"
        }

        object Pulls {
            const val EMPTY = "No open pull requests"
        }

        object Runs {
            const val EMPTY = "No runs yet"
        }

        object Branches {
            const val EMPTY = "No branches yet"
            const val DEFAULT = "Default"
        }

        object Settings {
            const val PROVIDER = "Provider"
            const val DEFAULT_BRANCH = "Default branch"
            const val CLONE_URL = "Clone URL"
            const val BACKUPS = "Backups"
            const val NO_BACKUPS = "No backups yet"
            const val RESTORE = "Restore…"
            const val RESTORE_TITLE = "Restore this backup?"
            const val RESTORE_CONFIRM = "Restore"
            /** #EXP-2176: the Sync section. */
            const val SYNC = "Sync with GitHub"
            const val SYNC_MODE = "Sync"
            const val SYNC_URL = "URL"
            const val SYNC_TOKEN = "Token"
            const val LAST_SYNCED = "Last synced"
            /** #EXP-2171: the managers' last row, behind remove-repository. */
            const val REMOVE = "Remove repository"
        }

        /** #EXP-2176 `copy.sync`: the mode labels + the section's states. */
        object Sync {
            const val NONE = "Off"
            const val MIRROR = "Mirror to GitHub"
            const val IMPORT = "Import once"
            const val NEVER = "Never"
            const val FAILED = "Sync failed"
            const val TOKEN_SAVED = "Saved"

            /** `copy.sync[mode]`. */
            fun label(mode: String): String = when (mode) {
                SYNC_MIRROR -> MIRROR
                SYNC_IMPORT -> IMPORT
                else -> NONE
            }
        }

        data class Check(val label: String, val tone: String)

        /** `copy.checks`: a rollup state's chip label and dot tone (green | amber | red). */
        val CHECKS: Map<String, Check> = linkedMapOf(
            "success" to Check("Passing", "green"),
            "pending" to Check("Running", "amber"),
            "failure" to Check("Failing", "red"),
        )
    }

    /** `copy.provider` for a repo's provider (`ecode` | anything else = GitHub). */
    fun providerLabel(provider: String?): String =
        if (provider == PROVIDER_ECODE) Copy.Provider.ECODE else Copy.Provider.GITHUB

    const val PROVIDER_GITHUB = "github"
    const val PROVIDER_ECODE = "ecode"

    /** The Add form's default-branch options (`main` default). */
    val ADD_BRANCHES: List<String> = listOf("main", "master", "develop")

    /** The Add form's name rule: [A-Za-z0-9._-], not dot-led, no `.git` tail. */
    fun isValidName(name: String): Boolean =
        name.isNotEmpty() && name.all { it.isLetterOrDigit() && it.code < 128 || it == '.' || it == '_' || it == '-' } &&
            !name.startsWith(".") && !name.endsWith(".git")

    data class Pr(
        val id: String,
        val number: Int,
        val title: String?,
        val head: String,
        val base: String,
        val state: String,
        val checksState: String,
    )

    data class PrRow(
        val id: String,
        val number: Int,
        /** `#<number>`. */
        val identifier: String,
        val title: String,
        val depth: Int,
        /** `<head> → <base>`. */
        val subtitle: String,
        val draft: Boolean,
        /** The rollup chip; null = no checks (no chip). */
        val checks: String?,
    )

    data class BranchRow(
        val name: String,
        /** The first 7 characters of the sha. */
        val sha: String,
        val isDefault: Boolean,
        /** The live PR whose head this branch is, null = none. */
        val prNumber: Int?,
    )

    private val LIVE = setOf("open", "draft")

    /** Code-point order (Rust's `str` order). */
    private val byCodePoint = Comparator<String> { a, b ->
        val x = a.codePoints().toArray()
        val y = b.codePoints().toArray()
        for (i in 0 until minOf(x.size, y.size)) {
            val d = x[i] - y[i]
            if (d != 0) return@Comparator if (d < 0) -1 else 1
        }
        x.size - y.size
    }

    /** The live PRs as a tree: a PR's parent is the live PR whose head is its
     *  base (lowest number when two share a head). Roots newest first;
     *  children oldest first, depth-first; a loop starts at its newest. */
    fun repoPrTree(prs: List<Pr>): List<PrRow> {
        val live = prs.filter { it.state in LIVE }
        val byHead = LinkedHashMap<String, Pr>()
        for (pr in live.sortedBy { it.number }) if (!byHead.containsKey(pr.head)) byHead[pr.head] = pr
        fun parentOf(pr: Pr): Pr? = byHead[pr.base]?.takeIf { it.id != pr.id }
        val children = LinkedHashMap<String, MutableList<Pr>>()
        val roots = mutableListOf<Pr>()
        for (pr in live) {
            val parent = parentOf(pr)
            if (parent != null) children.getOrPut(parent.id) { mutableListOf() }.add(pr) else roots.add(pr)
        }
        val rows = mutableListOf<PrRow>()
        val seen = HashSet<String>()
        fun visit(pr: Pr, depth: Int) {
            if (!seen.add(pr.id)) return
            rows.add(
                PrRow(
                    id = pr.id,
                    number = pr.number,
                    identifier = "#${pr.number}",
                    title = pr.title ?: "",
                    depth = depth,
                    subtitle = "${pr.head} → ${pr.base}",
                    draft = pr.state == "draft",
                    checks = if (pr.checksState == "none") null else pr.checksState,
                ),
            )
            for (child in (children[pr.id] ?: emptyList<Pr>()).sortedBy { it.number }) visit(child, depth + 1)
        }
        for (root in roots.sortedByDescending { it.number }) visit(root, 0)
        // A loop of live PRs (no root): its newest member starts it at depth 0.
        for (pr in live.sortedByDescending { it.number }) visit(pr, 0)
        return rows
    }

    /** #EXP-2742 (`focusCases`): the Pull requests tab with a PR link's
     *  focus: the live tree, plus the focused PR's row last when it is merged
     *  or closed; `focus` = its row's index (null = none). */
    data class PrFocus(val rows: List<PrRow>, val focus: Int?)

    fun repoPrFocus(prs: List<Pr>, focus: Int?): PrFocus {
        val rows = repoPrTree(prs).toMutableList()
        val target = focus?.let { n -> prs.firstOrNull { it.number == n } }
        if (target != null && target.state !in LIVE) {
            rows.add(
                PrRow(
                    id = target.id,
                    number = target.number,
                    identifier = "#${target.number}",
                    title = target.title ?: "",
                    depth = 0,
                    subtitle = "${target.head} → ${target.base}",
                    draft = false,
                    checks = if (target.checksState == "none") null else target.checksState,
                ),
            )
        }
        val index = if (focus == null) -1 else rows.indexOfFirst { it.number == focus }
        return PrFocus(rows, index.takeIf { it >= 0 })
    }

    /** #EXP-2742: what a link opens the repo page on: a PR on Pull requests
     *  (scrolled into view, highlighted), the Code tab on a branch, the
     *  Commits tab from a commit. */
    sealed interface Focus {
        val tab: String

        data class Pull(val number: Int) : Focus { override val tab get() = TAB_PULLS }
        data class Branch(val ref: String) : Focus { override val tab get() = TAB_CODE }
        data class Commit(val sha: String) : Focus { override val tab get() = TAB_COMMITS }
    }

    /** A synced repository as a link names it. */
    data class LinkRepo(val slug: String, val fullName: String, val provider: String, val id: String? = null)

    /** #EXP-2738 (`pullLinkCases`): the repository a PR link
     *  (`/t/<team>/repos/<name>/pulls/<n>`, built from the hosted FULL NAME)
     *  names: the team's hosted repo whose full name is `<team>/<name>`, else
     *  its ONE hosted repo whose full name ends in `/<name>` (a renamed team),
     *  else the repo whose slug is `<name>`; null = none. */
    fun pullLinkRepo(repos: List<LinkRepo>, teamSlug: String, name: String): LinkRepo? {
        val hosted = repos.filter { it.provider == PROVIDER_ECODE }
        hosted.firstOrNull { it.fullName == "$teamSlug/$name" }?.let { return it }
        val tail = hosted.filter { it.fullName.split('/').last() == name }
        if (tail.size == 1) return tail[0]
        return repos.firstOrNull { it.slug == name }
    }

    /** #EXP-2742 (`repoLinkCases`): the repository a repo, branch or commit
     *  link names: the slug first (the route key), else [pullLinkRepo]. */
    fun repoLinkRepo(repos: List<LinkRepo>, teamSlug: String, name: String): LinkRepo? =
        repos.firstOrNull { it.slug == name } ?: pullLinkRepo(repos, teamSlug, name)

    /** The default branch first, then by name (code points). */
    fun repoBranches(branches: List<Pair<String, String>>, defaultBranch: String, prs: List<Pr>): List<BranchRow> {
        fun prOf(name: String): Int? =
            prs.filter { it.state in LIVE && it.head == name }.minByOrNull { it.number }?.number
        return branches
            .sortedWith { a, b ->
                when {
                    a.first == defaultBranch && b.first == defaultBranch -> 0
                    a.first == defaultBranch -> -1
                    b.first == defaultBranch -> 1
                    else -> byCodePoint.compare(a.first, b.first)
                }
            }
            .map { (name, sha) -> BranchRow(name, sha.take(7), name == defaultBranch, prOf(name)) }
    }

    /** A repo row's checks chip over its live PRs: failure (any) · pending
     *  (any) · success (all of the ones with checks) · null = none has checks. */
    fun repoChecksRollup(prs: List<Pr>): String? {
        val states = prs.filter { it.state in LIVE && it.checksState != "none" }.map { it.checksState }
        return when {
            states.isEmpty() -> null
            "failure" in states -> "failure"
            "pending" in states -> "pending"
            else -> "success"
        }
    }

    /** The tab a route's `tab` param opens: a known tab = itself, else Code,
     *  except Pull requests when the repository is known to have no commit
     *  (#EXP-2227; [hasCommits] null = not known yet = Code). */
    fun repoTab(param: String?, hasCommits: Boolean? = null): String =
        TABS.firstOrNull { it.id == param }?.id ?: if (hasCommits == false) TAB_PULLS else TAB_CODE

    const val SYNC_NONE = "none"
    const val SYNC_MIRROR = "mirror"
    const val SYNC_IMPORT = "import"

    /** #EXP-2176: the sync modes the Settings tab offers: Off and Mirror to
     *  GitHub always, Import once while the repository has no branch (or
     *  already imports). */
    fun syncModes(mode: String, empty: Boolean): List<String> =
        if (empty || mode == SYNC_IMPORT) listOf(SYNC_NONE, SYNC_MIRROR, SYNC_IMPORT) else listOf(SYNC_NONE, SYNC_MIRROR)

    /** #EXP-2176: a sync URL whose host is not github.com needs the deploy
     *  token (GitHub gets the team's App token per job); no URL, no token. */
    fun syncNeedsToken(url: String?): Boolean {
        val text = (url ?: "").trim()
        if (text.isEmpty()) return false
        val rest = if (text.contains("://")) text.substring(text.indexOf("://") + 3) else text
        val host = rest.split("/")[0].split(":")[0].lowercase()
        return host != "github.com"
    }
}
