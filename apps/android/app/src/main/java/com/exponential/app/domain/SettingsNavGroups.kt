package com.exponential.app.domain

/**
 * S-3 (owner 2026-10-28): THE settings nav ×4 = `settings-nav.json` `nav`
 * (groups, injected `@lists`, `children`, `pages`, per-platform pages), the
 * Android mirror of TS `settingsNavGroups` (`navCases`, `SettingsNavTest`).
 * The Features and Advanced groups are gone; Voice lives on the Assistant
 * page.
 */
object SettingsNavGroups {
    const val PLATFORM = "android"

    /** #EXP-1987: the Assistant is an ACCOUNT page (Personal, after Account). */
    const val ASSISTANT = "assistant"
    const val AGENTS = "@agents"
    const val NEW_AGENT = "@new-agent"
    const val BOARDS = "@boards"
    const val NEW_BOARD = "@new-board"
    const val APPS = "@apps"
    const val NEW_APP = "@new-app"
    const val NEW_REPOSITORY = "@new-repository"

    data class Page(val label: String, val icon: String, val visible: String, val platforms: List<String>? = null)

    data class Group(val id: String, val label: String, val platforms: List<String>? = null, val items: List<String>)

    val GROUPS: List<Group> = listOf(
        Group("team", "Team", items = listOf("general", "members", "issues", "repositories", "prompts", "widget", "storage", "import")),
        Group("boards", "Boards", items = listOf(BOARDS, NEW_BOARD, "all-boards")),
        Group("agents", "Agents", items = listOf(AGENTS, NEW_AGENT, "mcp", "skills")),
        Group("apps", "Apps", items = listOf(APPS, NEW_APP)),
        Group("device", "This device", platforms = listOf("desktop"), items = listOf("tools", "coding-clis", "worktrees", "sessions", "models")),
        Group("personal", "Personal", items = listOf("account", ASSISTANT, "model-jobs", "notifications", "security", "about")),
    )

    val CHILDREN: Map<String, List<String>> = mapOf("issues" to listOf("labels", "statuses"))

    val PAGES: Map<String, Page> = linkedMapOf(
        "storage" to Page("Storage", "settings-storage", "owner"),
        "import" to Page("Import", "settings-import", "owner", listOf("web")),
        "all-boards" to Page("All boards", "settings-boards", "all"),
        "tools" to Page("Tools", "settings-tools", "all", listOf("desktop")),
        "coding-clis" to Page("Coding CLIs", "settings-agents", "all", listOf("desktop")),
        "worktrees" to Page("Worktrees", "settings-local-repos", "all", listOf("desktop")),
        "sessions" to Page("Sessions", "settings-sessions", "all", listOf("desktop")),
        "models" to Page("Models", "settings-models", "all", listOf("desktop")),
        "account" to Page("Account", "settings-account", "all"),
        ASSISTANT to Page("Assistant", "settings-agents", "all"),
        "model-jobs" to Page("Models", "settings-models", "all"),
        "notifications" to Page("Notifications", "settings-notifications", "all"),
        "security" to Page("Security", "settings-api", "all"),
        // #EXP-2519: the desktop personal nav's row to this device's settings page.
        "this-device" to Page("This device", "ui-device", "all", listOf("desktop")),
        "about" to Page("About", "settings-about", "all", listOf("desktop", "ios", "android")),
    )

    val ROW_PLATFORMS: Map<String, List<String>> = mapOf(
        "devices" to listOf("ios", "android", "web-mobile"),
    )

    val NEW_ENTRIES: Map<String, String> = mapOf(NEW_BOARD to "owner", NEW_AGENT to "owner", NEW_APP to "owner", NEW_REPOSITORY to "owner")

    /** #EXP-2109 `nav.phone`: the Settings page's pages (#EXP-2171: Devices
     *  moved to the More tab), and a team's settings page in order. */
    val PHONE_SETTINGS: List<String> = listOf("account", ASSISTANT, "model-jobs", "notifications", "security", "about")
    val PHONE_TEAM: List<String> = listOf("general", "members", "labels", "repositories", "prompts", "boards", "agents", "mcp", "skills")

    /** The Settings page's rows in their groups (account… · about). */
    fun phoneSettingsGroups(): List<List<String>> = PHONE_SETTINGS
        .filter { id -> page(id)?.platforms?.let { PLATFORM in it } ?: true }
        .groupBy { if (it == "about") it else "account" }
        .values.toList()

    /** The team settings page's rows a viewer sees, in order. */
    fun phoneTeamRows(isOwner: Boolean): List<SettingsNav.Row> =
        PHONE_TEAM.map(SettingsNav::row).filter { SettingsNav.isVisible(it, isOwner, cloud = false) }

    private fun visible(visible: String, isOwner: Boolean, cloud: Boolean): Boolean = when (visible) {
        "all" -> true
        "owner" -> isOwner
        "ownerCloud" -> isOwner && cloud
        else -> false
    }

    /** The label + icon of a page id (a `rows` row or a `pages` page). */
    fun page(id: String): Page? {
        SettingsNav.ROWS.firstOrNull { it.id == id }?.let { return Page(it.label, it.icon, it.visible, ROW_PLATFORMS[id]) }
        return PAGES[id]
    }

    /** One item (page id or `@list`) for a viewer on a platform. */
    fun itemVisible(item: String, platform: String, isOwner: Boolean, cloud: Boolean): Boolean {
        if (item.startsWith("@")) {
            val v = NEW_ENTRIES[item] ?: return true
            return visible(v, isOwner, cloud)
        }
        val page = page(item) ?: return false
        if (page.platforms != null && platform !in page.platforms) return false
        return visible(page.visible, isOwner, cloud)
    }

    /** The nav's groups for a viewer on a platform: group id → items in
     *  order (an empty group is dropped). */
    fun groups(platform: String = PLATFORM, isOwner: Boolean, cloud: Boolean = false): LinkedHashMap<String, List<String>> {
        val out = LinkedHashMap<String, List<String>>()
        for (group in GROUPS) {
            if (group.platforms != null && platform !in group.platforms) continue
            val items = group.items.filter { itemVisible(it, platform, isOwner, cloud) }
            if (items.isNotEmpty()) out[group.id] = items
        }
        return out
    }

    fun groupLabel(id: String): String = GROUPS.first { it.id == id }.label
}
