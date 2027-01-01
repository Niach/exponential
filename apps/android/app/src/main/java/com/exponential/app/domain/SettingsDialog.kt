package com.exponential.app.domain

import java.net.URLDecoder
import java.text.Normalizer

/**
 * #EXP-2549 (Danny 2026-12-07, draft v2): SETTINGS IS ONE DIALOG ×4. The
 * Android mirror of TS `settings-dialog.ts` over the generated
 * [SettingsDialogTables] (`settings-nav.json` `dialog`): the groups of the
 * phone list, every page's head, the deep links and the search over every
 * row. `SettingsDialogTest` replays `dialogCases`, `linkCases`,
 * `searchCases` and `headCases`.
 */
object SettingsDialog {
    const val PLATFORM = "android"

    data class Device(val id: String, val name: String)

    data class Viewer(
        val platform: String = PLATFORM,
        val isOwner: Boolean,
        val isCloud: Boolean = false,
        /** The viewer's THIS device (desktop only). */
        val device: Device? = null,
        /** The viewer's own devices, in the devices list's order. */
        val devices: List<Device> = emptyList(),
        /** The viewer's teams (slugs); none = no Team group. */
        val teams: List<String> = emptyList(),
    )

    data class Group(
        val id: String,
        /** The caption, `{device}` filled; null = no caption. */
        val label: String?,
        /** Page ids; a remote device = `device:<deviceId>`. */
        val items: List<String>,
    )

    /**
     * A page's head: [description] = the muted line (personal pages and
     * About), [scope] = the team or device the page changes (null = none, or
     * not synced yet), [icon] = its icon concept, [heading] = the whole head
     * as one line (the top bar's title).
     */
    data class Head(
        val title: String,
        val description: String,
        val scope: String? = null,
        val icon: String? = null,
        val heading: String = title,
    )

    data class Target(
        /** null = the phones' list. */
        val page: String?,
        /** The team slug in the switcher. */
        val team: String?,
        /** A page's own sub-page (`b-1`, `new`, `activity`…). */
        val sub: String?,
    )

    data class SearchGroup(val page: String, val rows: List<SettingsDialogTables.IndexRow>)

    /** One band of the results pane (`searchCases[].view.sections`): caption
     *  = the page's label, action `search.open`, node id `resultGroup-<page>`,
     *  [render] `page` = the PAGE ITSELF in filter mode, never index rows. */
    data class SearchSection(val page: String, val title: String, val action: String, val id: String, val render: String)

    /** THE results pane (`searchCases[].view`). */
    data class SearchView(val title: String, val caption: String, val sections: List<SearchSection>, val empty: String?)

    private val PAGES: Map<String, SettingsDialogTables.Page> = SettingsDialogTables.PAGES.associateBy { it.id }

    val PERSONAL_PAGES = listOf("account", "assistant", "model-jobs", "notifications", "security", "about")
    val DEVICE_PAGES: List<String> = SettingsDialogTables.GROUPS.firstOrNull { it.id == "this-device" }?.items ?: emptyList()
    private val PERSONAL_SET: Set<String> = (PERSONAL_PAGES + DEVICE_PAGES).toSet()

    fun page(id: String): SettingsDialogTables.Page? = PAGES[id]

    fun isPhone(platform: String): Boolean = platform == "ios" || platform == "android" || platform == "web-mobile"

    /** Whether [id] is a team-scoped page (no personal / device page). */
    fun isTeamPage(id: String): Boolean = PAGES.containsKey(id) && id !in PERSONAL_SET

    fun devicePageId(deviceId: String): String = "device:$deviceId"

    fun devicePageDevice(page: String): String? =
        if (page.startsWith("device:")) page.removePrefix("device:") else null

    /** Whether a page shows for a viewer on a platform (`visible` + `platforms`). */
    fun pageVisible(id: String, platform: String, isOwner: Boolean, isCloud: Boolean): Boolean {
        val page = PAGES[id] ?: return false
        if (page.platforms != null && platform !in page.platforms) return false
        return when (page.visible) {
            "all" -> true
            "owner" -> isOwner
            "ownerCloud" -> isOwner && isCloud
            else -> false
        }
    }

    /** THE nav: the groups a viewer sees, in order (an empty group is dropped). */
    fun groups(viewer: Viewer): List<Group> {
        val phone = isPhone(viewer.platform)
        val specs = if (phone) SettingsDialogTables.PHONE_GROUPS else SettingsDialogTables.GROUPS
        val out = mutableListOf<Group>()
        for (group in specs) {
            if (group.platforms != null && viewer.platform !in group.platforms) continue
            if (group.id == "team" && viewer.teams.isEmpty()) continue
            val items = mutableListOf<String>()
            for (item in group.items) {
                if (item == "@devices") {
                    for (device in viewer.devices) if (device.id != viewer.device?.id) items += devicePageId(device.id)
                    continue
                }
                if (phone && viewer.platform != "web-mobile" && item in SettingsDialogTables.PHONE_WEB_ONLY) continue
                if (pageVisible(item, viewer.platform, viewer.isOwner, viewer.isCloud)) items += item
            }
            if (items.isEmpty()) continue
            val label = if (group.label != null && viewer.device != null) group.label.replace("{device}", viewer.device.name) else group.label
            out += Group(group.id, label, items)
        }
        return out
    }

    /** [text] in at most [max] characters (code points), a longer one clipped with `…`. */
    fun clipText(text: String, max: Int): String =
        if (text.codePointCount(0, text.length) <= max) text
        else "${text.substring(0, text.offsetByCodePoints(0, max - 1)).trimEnd()}…"

    /** A page's head (`headCases`): whose setting it is, then its label. */
    fun pageHead(id: String, team: String? = null, device: String? = null, deviceName: String? = null): Head {
        val spec = SettingsDialogTables.HeadSpec
        if (devicePageDevice(id) != null) return Head(deviceName ?: "", "", icon = spec.DEVICE_ICON)
        val page = PAGES[id] ?: return Head("", "")
        val name = when (page.scope) {
            "team" -> team
            "device" -> device
            else -> null
        }
        if (name.isNullOrEmpty()) return Head(page.label, page.description)
        return Head(
            title = page.label,
            description = "",
            scope = name,
            icon = if (page.scope == "team") spec.TEAM_ICON else spec.DEVICE_ICON,
            heading = "${clipText(name, spec.SCOPE_MAX)} ${spec.SEPARATOR} ${page.label}",
        )
    }

    private fun firstVisible(items: List<String>, platform: String, isOwner: Boolean, isCloud: Boolean): String? =
        items.firstOrNull { pageVisible(it, platform, isOwner, isCloud) }

    private val DEVICE_PATH = Regex("^/devices/([^/]+)/settings$")
    private val TEAM_PATH = Regex("^/t/([^/]+)/settings(?:/(.*))?$")

    private fun decode(text: String): String = runCatching { URLDecoder.decode(text.replace("+", "%2B"), "UTF-8") }.getOrDefault(text)

    /**
     * DEEP LINKS (`linkCases`): a settings URL → the page the layer opens on.
     * `/settings[/<id>]`, `/t/<team>/settings[/<id>[/<sub>]]`,
     * `/devices/<id>/settings`, `~/settings/<id>` (the current team). Null =
     * not a settings link.
     */
    fun linkTarget(
        path: String,
        platform: String = PLATFORM,
        isOwner: Boolean,
        isCloud: Boolean = false,
        currentTeam: String?,
        thisDevice: String? = null,
    ): Target? {
        val phone = isPhone(platform)
        val clean = path.trim().split('?', '#').first().trimEnd('/')
        DEVICE_PATH.find(clean)?.let { match ->
            val id = decode(match.groupValues[1])
            val own = platform == "desktop" && thisDevice != null && id == thisDevice
            return Target(if (own) "device" else devicePageId(id), currentTeam, null)
        }
        val team: String?
        val segments: List<String>
        var teamIndex = false
        val teamPath = TEAM_PATH.find(clean)
        if (clean == "~/settings" || clean.startsWith("~/settings/")) {
            team = currentTeam
            segments = clean.removePrefix("~/settings").split('/').filter { it.isNotEmpty() }
        } else if (clean == "/settings" || clean.startsWith("/settings/")) {
            team = currentTeam
            segments = clean.removePrefix("/settings").split('/').filter { it.isNotEmpty() }
        } else if (teamPath != null) {
            team = decode(teamPath.groupValues[1])
            segments = teamPath.groupValues[2].split('/').filter { it.isNotEmpty() }
            teamIndex = true
        } else {
            return null
        }
        if (segments.isEmpty()) {
            if (phone) return Target(null, team, null)
            val teamItems = SettingsDialogTables.GROUPS.first { it.id == "team" }.items
            val page = if (teamIndex) firstVisible(teamItems, platform, isOwner, isCloud) else "account"
            return Target(page, team, null)
        }
        var id = SettingsDialogTables.ALIASES[segments[0]] ?: segments[0]
        if (phone) id = SettingsDialogTables.PHONE_ALIASES[id] ?: id
        var sub: String? = if (segments.size > 1) segments.drop(1).joinToString("/") else null
        if (!pageVisible(id, platform, isOwner, isCloud)) {
            val group = if (id in PERSONAL_SET) "personal" else "team"
            id = firstVisible(SettingsDialogTables.GROUPS.first { it.id == group }.items, platform, isOwner, isCloud) ?: "account"
            sub = null
        }
        return Target(id, team, sub)
    }

    // ── Search ──────────────────────────────────────────────────────────

    private val MARKS = Regex("\\p{M}+")
    private val SPACE = Regex("\\s+")

    /** Case- and diacritic-folded, as the search compares. */
    fun fold(text: String): String = MARKS.replace(Normalizer.normalize(text, Normalizer.Form.NFKD), "").lowercase()

    /** The query's words (empty = no search). */
    fun searchWords(query: String): List<String> = fold(query).split(SPACE).filter { it.isNotEmpty() }

    /** Whether ONE row matches: every word in its label, description or page label. */
    fun rowMatches(words: List<String>, label: String, description: String?, pageLabel: String): Boolean {
        if (words.isEmpty()) return false
        val haystack = fold("$label ${description ?: ""} $pageLabel")
        return words.all { haystack.contains(it) }
    }

    /** THE results over the index (`searchCases`): the pages with matching
     *  rows, in nav order (remote devices excluded), each with its rows in
     *  page order. */
    fun search(query: String, viewer: Viewer): List<SearchGroup> {
        val words = searchWords(query)
        if (words.isEmpty()) return emptyList()
        val out = mutableListOf<SearchGroup>()
        for (group in groups(viewer)) {
            for (page in group.items) {
                if (devicePageDevice(page) != null) continue
                val label = PAGES[page]?.label ?: page
                val rows = (SettingsDialogTables.INDEX[page] ?: emptyList()).filter { rowMatches(words, it.label, it.description, label) }
                if (rows.isNotEmpty()) out += SearchGroup(page, rows)
            }
        }
        return out
    }

    /** The results head: `Results for “q”` over `4 settings on 2 pages`. */
    fun searchHead(query: String, groups: List<SearchGroup>): Head =
        searchHead(query, rows = groups.sumOf { it.rows.size }, pages = groups.size)

    /** The results head over the counts the filtered pages really show. */
    fun searchHead(query: String, rows: Int, pages: Int): Head {
        val copy = SettingsDialogTables.Search
        return Head(
            title = copy.TITLE.replace("{query}", query.trim()),
            description = copy.CAPTION
                .replace("{rows}", rows.toString())
                .replace("{rowsWord}", if (rows == 1) copy.ROWS_ONE else copy.ROWS_OTHER)
                .replace("{pages}", pages.toString())
                .replace("{pagesWord}", if (pages == 1) copy.PAGES_ONE else copy.PAGES_OTHER),
        )
    }

    /** The EmptyState line when nothing matches. */
    fun searchEmpty(query: String): String = SettingsDialogTables.Search.EMPTY.replace("{query}", query.trim())

    /** THE results pane: head, then one band per page with matches (nav
     *  order) holding the page in filter mode; null = no search. Counts are
     *  the index's; the renderer re-counts what its filtered pages show. */
    fun searchView(query: String, viewer: Viewer): SearchView? {
        if (searchWords(query).isEmpty()) return null
        val groups = search(query, viewer)
        val head = searchHead(query, groups)
        val none = groups.isEmpty()
        return SearchView(
            title = head.title,
            caption = if (none) "" else head.description,
            sections = groups.map { group ->
                SearchSection(
                    page = group.page,
                    title = PAGES[group.page]?.label ?: group.page,
                    action = SettingsDialogTables.Search.OPEN,
                    id = "${SettingsDialogTables.TestIds.RESULT_GROUP}-${group.page.replace(Regex("[^a-zA-Z0-9]"), "_")}",
                    render = SettingsDialogTables.Search.RENDER,
                )
            },
            empty = if (none) searchEmpty(query) else null,
        )
    }

    // ── Opening ─────────────────────────────────────────────────────────

    /** A page the layer opened on: its id (`device:<id>` too) and team. */
    data class OpenPage(val page: String, val teamId: String?)

    /**
     * OPENING (phones): the page last open in this app run. The Settings
     * entry (More › Settings) opens the list WITH it pushed over it (back =
     * the list); none yet = the list alone. Every settings page records
     * itself when it shows; a search result's band never does.
     */
    class PageMemory {
        @Volatile
        private var last: OpenPage? = null

        fun record(page: String, teamId: String?) {
            if (PAGES.containsKey(page) || devicePageDevice(page) != null) last = OpenPage(page, teamId)
        }

        /** The page the entry pushes over the list; null = the list alone. */
        fun entryPage(): OpenPage? = last

        fun reset() {
            last = null
        }
    }

    /** THE app run's memory. */
    val lastPage = PageMemory()
}
