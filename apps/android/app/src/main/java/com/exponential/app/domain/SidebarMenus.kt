package com.exponential.app.domain

/**
 * #EXP-2124, #EXP-2109 (fixtures/sidebar-menus.json, its `$comment` IS the
 * spec; the pure reference is `packages/domain-contract/src/sidebar-menus.ts`):
 * THE one menu table of the sidebar's rows. A phone opens it on a long-press of
 * a Teams tab row or a device's card, minus [PHONE_DROPS] (Open alone = none). `SidebarMenusTest` replays `menuCases`,
 * `newCases`, `phoneCases`, `moveCases` and compares the table.
 */
object SidebarMenus {
    const val SEPARATOR = "separator"

    val GROUPS: List<String> = listOf("open", "kind", "arrange", "settings", "danger")

    val COPY: Map<String, String> = linkedMapOf(
        "open" to "Open",
        "open-new-tab" to "Open in new tab",
        "new-chat" to "New chat",
        "new" to "New",
        "new-folder" to "New folder",
        "design-systems" to "Design systems",
        "new-issue" to "New issue",
        "new-repo-chat" to "New chat in this repository",
        "pull-requests" to "Pull requests",
        "runs" to "Runs",
        "new-team" to "New team",
        "join-team" to "Join team",
        "add-device" to "Add device",
        "compact" to "Compact conversation",
        "new-conversation" to "New conversation",
        "edit" to "Edit",
        "rename" to "Rename",
        "copy-link" to "Copy link",
        "copy-clone-url" to "Copy clone URL",
        "move" to "Move to folder",
        "ungroup" to "Ungroup",
        "add-to-sidebar" to "Add to sidebar",
        "remove-from-sidebar" to "Remove from sidebar",
        "settings" to "Settings",
        "archive" to "Archive",
        "delete" to "Delete",
        "top-level" to "Top level",
        "newTab" to "New tab",
        "linkCopied" to "Link copied",
        "cloneUrlCopied" to "Clone URL copied",
        // #EXP-2583: a board's Flow page.
        "flow" to "Flow",
    )

    /** Concept names. */
    val ICONS: Map<String, String> = linkedMapOf(
        "open" to "ui-arrow-right",
        "open-new-tab" to "ui-external-link",
        "new-chat" to "action-chat",
        "new" to "ui-add",
        "new-folder" to "ui-folder",
        "design-systems" to "settings-design-systems",
        "new-issue" to "nav-create-issue",
        "new-repo-chat" to "action-chat",
        "pull-requests" to "pr-open",
        "runs" to "nav-ci",
        "new-team" to "ui-add",
        "join-team" to "ui-invite",
        "add-device" to "ui-add",
        "compact" to "coding-compact",
        "new-conversation" to "action-chat",
        "edit" to "ui-edit",
        "rename" to "ui-edit",
        "copy-link" to "ui-link",
        "copy-clone-url" to "ui-copy",
        "move" to "ui-folder",
        "ungroup" to "ui-minus",
        "add-to-sidebar" to "ui-add",
        "remove-from-sidebar" to "ui-minus",
        "settings" to "nav-settings",
        "archive" to "ui-archive",
        "delete" to "ui-delete",
        "flow" to "board-flow",
    )

    /** One table entry, shown only while the [Input] flag [when] is true. */
    data class Entry(val id: String, val flag: String? = null)

    data class Input(val owner: Boolean = false, val mine: Boolean = false, val canDelete: Boolean = false) {
        fun flag(name: String): Boolean = when (name) {
            "owner" -> owner
            "mine" -> mine
            "canDelete" -> canDelete
            else -> false
        }
    }

    private fun kind(vararg groups: Pair<String, List<Entry>>): Map<String, List<Entry>> = mapOf(*groups)

    /** Kind → group → entries (an absent group is empty). */
    val KINDS: Map<String, Map<String, List<Entry>>> = linkedMapOf(
        "assistant" to kind(
            "open" to listOf(Entry("open"), Entry("open-new-tab")),
            "kind" to listOf(Entry("compact"), Entry("new-conversation")),
            "settings" to listOf(Entry("settings")),
        ),
        "home" to kind(
            "open" to listOf(Entry("open"), Entry("open-new-tab")),
            "kind" to listOf(Entry("new-chat")),
        ),
        "needs-you" to kind(
            "open" to listOf(Entry("open"), Entry("open-new-tab")),
        ),
        "chats" to kind(
            "open" to listOf(Entry("open"), Entry("open-new-tab")),
            "kind" to listOf(Entry("new-chat")),
        ),
        "drafts" to kind(
            "open" to listOf(Entry("open"), Entry("open-new-tab")),
        ),
        "ci" to kind(
            "open" to listOf(Entry("open"), Entry("open-new-tab")),
        ),
        "devices" to kind(
            "kind" to listOf(Entry("add-device")),
        ),
        "device" to kind(
            "open" to listOf(Entry("open"), Entry("open-new-tab")),
            "arrange" to listOf(Entry("rename", "mine"), Entry("copy-link")),
            "settings" to listOf(Entry("settings")),
        ),
        "teams" to kind(
            "kind" to listOf(Entry("new-team"), Entry("join-team")),
        ),
        "team" to kind(
            "kind" to listOf(Entry("new"), Entry("new-folder"), Entry("design-systems")),
            "settings" to listOf(Entry("settings")),
        ),
        "folder" to kind(
            "arrange" to listOf(Entry("rename"), Entry("ungroup")),
        ),
        "board" to kind(
            "open" to listOf(Entry("open"), Entry("open-new-tab")),
            "kind" to listOf(Entry("new-issue"), Entry("flow")),
            "arrange" to listOf(Entry("copy-link"), Entry("move")),
            "settings" to listOf(Entry("settings", "owner")),
            "danger" to listOf(Entry("archive", "owner")),
        ),
        "repository" to kind(
            "open" to listOf(Entry("open"), Entry("open-new-tab")),
            "kind" to listOf(Entry("new-repo-chat"), Entry("pull-requests"), Entry("runs")),
            "arrange" to listOf(Entry("copy-clone-url"), Entry("move")),
            "settings" to listOf(Entry("settings")),
        ),
        "design-system" to kind(
            "open" to listOf(Entry("open"), Entry("open-new-tab")),
            "kind" to listOf(Entry("edit")),
            "arrange" to listOf(Entry("copy-link"), Entry("move")),
        ),
        "app" to kind(
            "open" to listOf(Entry("open"), Entry("open-new-tab")),
            "kind" to listOf(Entry("edit")),
            "arrange" to listOf(Entry("copy-link"), Entry("move")),
            "settings" to listOf(Entry("settings")),
        ),
        "agent" to kind(
            "open" to listOf(Entry("open"), Entry("open-new-tab")),
            "kind" to listOf(Entry("compact"), Entry("new-conversation")),
            "arrange" to listOf(Entry("move")),
            "settings" to listOf(Entry("settings", "owner")),
        ),
        "session" to kind(
            "open" to listOf(Entry("open"), Entry("open-new-tab")),
            "arrange" to listOf(Entry("copy-link"), Entry("move"), Entry("remove-from-sidebar")),
        ),
        "active-session" to kind(
            "open" to listOf(Entry("open"), Entry("open-new-tab")),
            "arrange" to listOf(Entry("copy-link"), Entry("add-to-sidebar")),
            "danger" to listOf(Entry("delete", "canDelete")),
        ),
        "getting-started" to kind(
            "open" to listOf(Entry("open")),
        ),
    )

    val NEW_KINDS: List<String> = listOf("session", "agent", "app", "board", "repository", "design-system")
    val NEW_OWNER_ONLY: List<String> = listOf("agent", "app", "board", "repository")
    val NEW_COPY: Map<String, String> = linkedMapOf(
        "session" to "Chat",
        "agent" to "Agent",
        "app" to "App",
        "board" to "Board",
        "repository" to "Repository",
        "design-system" to "Design system",
    )
    val NEW_ICONS: Map<String, String> = linkedMapOf(
        "session" to "action-chat",
        "agent" to "settings-agents",
        "app" to "nav-apps",
        "board" to "nav-boards",
        "repository" to "action-repository",
        "design-system" to "settings-design-systems",
    )
    val PHONE_DROPS: List<String> = listOf("open-new-tab")

    /** A `danger` row: drawn destructive, asks first. */
    fun destructive(kind: String, action: String): Boolean =
        KINDS.getValue(kind)["danger"].orEmpty().any { it.id == action }

    /** A kind's menu: the groups in order, [SEPARATOR] between the non-empty ones. */
    fun itemMenu(kind: String, input: Input = Input()): List<String> = buildList {
        val table = KINDS.getValue(kind)
        for (group in GROUPS) {
            val rows = table[group].orEmpty().filter { it.flag == null || input.flag(it.flag) }
            if (rows.isEmpty()) continue
            if (isNotEmpty()) add(SEPARATOR)
            rows.forEach { add(it.id) }
        }
    }

    /** THE New list: a chat and a design system (#EXP-2773) for every member, the rest owners'. */
    fun newKinds(owner: Boolean): List<String> = NEW_KINDS.filter { owner || it !in NEW_OWNER_ONLY }

    /** A row's long-press menu on a phone, in groups (no empty one). */
    fun phoneMenuGroups(kind: String, input: Input = Input()): List<List<String>> {
        val groups = mutableListOf(mutableListOf<String>())
        for (id in itemMenu(kind, input)) {
            if (id == SEPARATOR) groups.add(mutableListOf()) else if (id !in PHONE_DROPS) groups.last().add(id)
        }
        return groups.filter { it.isNotEmpty() }.takeUnless { it == listOf(listOf("open")) }.orEmpty()
    }

    /** A device's card: the verbs that lead somewhere on a phone (it has no
     *  device page, so no Open; Settings is its owner's). */
    fun phoneDeviceMenu(mine: Boolean): List<List<String>> =
        phoneMenuGroups("device", Input(mine = mine))
            .map { group -> group.filter { it != "open" && (mine || it == "copy-link") } }
            .filter { it.isNotEmpty() }

    /** `sidebarPhoneMenu`: [phoneMenuGroups] flattened with separators. */
    fun phoneMenu(kind: String, input: Input = Input()): List<String> =
        phoneMenuGroups(kind, input).flatMapIndexed { index, group -> if (index > 0) listOf(SEPARATOR) + group else group }

    data class MoveFolder(val id: String, val name: String?)

    /** [topLevel] = the folder holding it (Top level = `after` it); null = none. */
    data class MoveTargets(val folders: List<MoveFolder>, val topLevel: String?)

    data class MoveRow(val kind: String, val id: String, val depth: Int, val name: String?)

    /** Move to folder › over a team's rows, depth 0 = its top level. */
    fun moveTargets(rows: List<MoveRow>, id: String): MoveTargets {
        var topLevel: String? = null
        var holder: String? = null
        for (row in rows) {
            val folder = row.kind == SidebarFolders.KIND_FOLDER
            if (folder) holder = row.id else if (row.depth == 0) holder = null
            if (row.id == id) topLevel = if (folder) null else holder
        }
        return MoveTargets(
            folders = rows.filter { it.kind == SidebarFolders.KIND_FOLDER && it.id != topLevel }.map { MoveFolder(it.id, it.name) },
            topLevel = topLevel,
        )
    }
}
