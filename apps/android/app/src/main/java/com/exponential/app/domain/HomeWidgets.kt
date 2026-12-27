package com.exponential.app.domain

import kotlinx.serialization.Serializable

/**
 * #EXP-1830: the home screen widgets' folds, the Android mirror of
 * `packages/domain-contract/src/home-widgets.ts` (iOS ExpCore
 * `HomeWidgets.swift`), locked by `fixtures/home-widgets.json`
 * (`HomeWidgetsTest`). The widgets (`com.exponential.app.widget`) draw them.
 */
object HomeWidgets {
    const val MY_ISSUES = "My issues"
    const val NEEDS_YOU = "Needs you"
    const val EMPTY_ISSUES = "No open issues"
    const val EMPTY_NEEDS_YOU = "Nothing needs you"
    const val SIGNED_OUT = "Sign in to Exponential"
    const val SEALED_ROW = "Encrypted chat"
    const val BOARD_GALLERY = "Board"
    const val EMPTY_APPS = "No app widgets"
    const val APP_GALLERY = "App"
    const val NO_VALUE = "–"
    const val LOGGED = "Logged"
    const val FAILED = "Not saved, tap again"
    const val GONE = "Not available"
    const val CANCEL = "Cancel"

    const val ICON_MY_ISSUES = "nav-my-issues"
    const val ICON_NEEDS_YOU = "nav-needs-you"
    const val ICON_PLAN = "coding-plan"
    const val ICON_QUESTION = "ui-help"
    const val ICON_LOGGED = "ui-check"

    val OPEN_CATEGORIES: List<String> = listOf("started", "unstarted", "backlog")
    val CATEGORY_ORDER: List<String> = listOf("started", "unstarted", "backlog")
    /** contract `issuePriority.displayOrder`. */
    val PRIORITY_ORDER: List<String> get() = DomainContract.issuePriorityDisplayOrder

    const val CAPACITY_SMALL = 3
    const val CAPACITY_MEDIUM = 3
    const val CAPACITY_LARGE = 8

    const val LOOK_PADDING = 14
    const val LOOK_HEADER_GAP = 8
    const val LOOK_ROW_HEIGHT = 28
    const val LOOK_GLYPH = 16
    const val LOOK_VALUE_TEXT = 32
    const val LOOK_BUTTON_HEIGHT = 32
    const val LOOK_BUTTON_GAP = 8
    const val LOOK_BUTTON_RADIUS = 8
    const val LOOK_BUTTON_COLUMN = 140

    const val APP_BUTTONS_SMALL = 1
    const val APP_BUTTONS_MEDIUM = 3

    data class Status(val id: String, val category: String, val color: String, val sortOrder: Double)

    data class Issue(
        val id: String,
        val identifier: String,
        val title: String,
        val statusId: String,
        val boardId: String,
        val teamId: String,
        val priority: String,
        val sortOrder: Double,
        val assigneeId: String?,
        val updatedAt: String,
    )

    data class IssueRow(
        val id: String,
        val identifier: String,
        val title: String,
        val statusCategory: String,
        val statusColor: String,
    )

    data class WidgetList<T>(val count: Int, val rows: List<T>)

    private data class Open(val issue: Issue, val status: Status)

    private fun openIssues(issues: List<Issue>, statuses: List<Status>): List<Open> {
        val byId = statuses.associateBy { it.id }
        return issues.mapNotNull { issue ->
            byId[issue.statusId]?.takeIf { it.category in OPEN_CATEGORIES }?.let { Open(issue, it) }
        }
    }

    private fun row(open: Open) = IssueRow(
        open.issue.id,
        open.issue.identifier,
        open.issue.title,
        open.status.category,
        open.status.color,
    )

    /** TS `indexOf` (an unknown value ranks first, -1). */
    private fun rank(list: List<String>, value: String): Int = list.indexOf(value)

    /** One board's open issues in its reading order. */
    fun boardWidget(boardId: String, statuses: List<Status>, issues: List<Issue>, max: Int): WidgetList<IssueRow> {
        val rows = openIssues(issues.filter { it.boardId == boardId }, statuses).sortedWith(
            compareBy<Open> { rank(CATEGORY_ORDER, it.status.category) }
                .thenBy { it.status.sortOrder }
                .thenBy { it.issue.sortOrder }
                .thenBy { it.issue.identifier },
        )
        return WidgetList(rows.size, rows.take(max).map(::row))
    }

    /** The viewer's open issues in the picked teams (none = every team). */
    fun myIssuesWidget(
        me: String,
        teamIds: List<String>,
        statuses: List<Status>,
        issues: List<Issue>,
        max: Int,
    ): WidgetList<IssueRow> {
        val mine = issues.filter { it.assigneeId == me && (teamIds.isEmpty() || it.teamId in teamIds) }
        val rows = openIssues(mine, statuses).sortedWith(
            compareBy<Open> { rank(PRIORITY_ORDER, it.issue.priority) }
                .thenByDescending { it.issue.updatedAt }
                .thenBy { it.issue.identifier },
        )
        return WidgetList(rows.size, rows.take(max).map(::row))
    }

    data class NeedsYouInput(
        val messageId: String,
        val sessionId: String,
        val rootId: String,
        val kind: String,
        val opens: String,
        val title: String,
        val age: String,
    )

    data class NeedsYouRow(
        val messageId: String,
        val sessionId: String,
        val rootId: String,
        val opens: String,
        val icon: String,
        val title: String,
        val age: String,
    )

    private val KIND_ICON = mapOf("plan" to ICON_PLAN, "question" to ICON_QUESTION)

    /** THE Needs you rows (needs-you.json order); a row of [sealedRootIds] reads
     *  `copy.sealedRow` (#EXP-2760: Android passes only the roots this install
     *  could not open, iOS every encrypted root). */
    fun needsYouWidget(rows: List<NeedsYouInput>, sealedRootIds: Collection<String>, max: Int): WidgetList<NeedsYouRow> {
        val sealed = sealedRootIds.toSet()
        return WidgetList(
            rows.size,
            rows.take(max).map { row ->
                NeedsYouRow(
                    messageId = row.messageId,
                    sessionId = row.sessionId,
                    rootId = row.rootId,
                    opens = row.opens,
                    icon = KIND_ICON[row.kind] ?: ICON_QUESTION,
                    title = if (row.rootId in sealed) SEALED_ROW else row.title,
                    age = row.age,
                )
            },
        )
    }

    // ---- #VAPP-358: an app's widget (home-widgets.json APP) ----

    /** What the server answers for one of an app's widgets (`apps.widgets.read`). */
    @Serializable
    data class AppCard(
        val title: String,
        val icon: String? = null,
        val color: String? = null,
        /** The formatted value, null = none yet. */
        val value: String? = null,
        val unit: String? = null,
        val label: String? = null,
        /** The app says today is logged. */
        val done: Boolean = false,
        val actions: List<AppCardAction> = emptyList(),
    )

    @Serializable
    data class AppCardAction(val title: String, val input: AppCardInput? = null)

    /** `kind`: `number` | `text`. */
    @Serializable
    data class AppCardInput(val kind: String, val placeholder: String? = null)

    data class AppButton(val index: Int, val title: String, val typed: Boolean, val primary: Boolean)

    data class AppLayout(
        val title: String,
        val icon: String?,
        val color: String?,
        val value: String,
        val label: String?,
        val buttons: List<AppButton>,
        val logged: String?,
    )

    /** An app's widget at one size; [failed] = the last tap was not saved. */
    fun appWidget(card: AppCard, small: Boolean, failed: Boolean = false): AppLayout {
        val offered = if (card.done) emptyList() else card.actions.take(if (small) APP_BUTTONS_SMALL else APP_BUTTONS_MEDIUM)
        return AppLayout(
            title = card.title,
            icon = card.icon,
            color = card.color,
            value = if (card.value == null) NO_VALUE else if (card.unit.isNullOrEmpty()) card.value else "${card.value} ${card.unit}",
            label = if (failed) FAILED else card.label,
            buttons = offered.mapIndexed { index, action -> AppButton(index, action.title, action.input != null, index == offered.lastIndex) },
            logged = LOGGED.takeIf { card.done && card.actions.isNotEmpty() },
        )
    }
}
