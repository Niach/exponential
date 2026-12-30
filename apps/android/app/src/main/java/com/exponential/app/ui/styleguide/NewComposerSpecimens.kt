package com.exponential.app.ui.styleguide

import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.ui.unit.dp
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.input.TextFieldValue
import com.exponential.app.domain.ComposerMenuConditions
import com.exponential.app.domain.ComposerMenuRowId
import com.exponential.app.domain.ComposerMenuSurface
import com.exponential.app.domain.IssuePropertySelect
import com.exponential.app.domain.IssueStatusResolver
import com.exponential.app.domain.NewComposer
import com.exponential.app.domain.ScopePicker
import com.exponential.app.ui.agent.ComposerAccountPicker
import com.exponential.app.ui.agent.FieldOption
import com.exponential.app.ui.agent.IssueOption
import com.exponential.app.ui.agent.NewComposerField
import com.exponential.app.ui.agent.NewComposerGlyphs
import com.exponential.app.ui.agent.NewComposerMoreRow
import com.exponential.app.ui.agent.NewComposerPage
import com.exponential.app.ui.agent.NewComposerPlusMenu
import com.exponential.app.ui.agent.asField
import com.exponential.app.ui.agent.assigneeFieldProps
import com.exponential.app.ui.agent.fieldSelectProps
import com.exponential.app.ui.agent.modelEffortProps
import com.exponential.app.ui.agent.readOnlyField
import com.exponential.app.ui.agent.teamFilterProps
import com.exponential.app.ui.components.GenUiSelect
import com.exponential.app.ui.components.modelLabel
import com.exponential.app.ui.components.modelOptionsFor
import com.exponential.app.ui.issue.toSelectStatus
import com.exponential.app.ui.theme.AppBackground

/**
 * #EXP-2696: THE New composer's styleguide specimens (`sg_new-composer-*`),
 * the real [NewComposerPage] over fixture data (new-composer.json's tabs
 * cases: Issue, the Assistant first, team agents, a divider, the online
 * coding device), no server.
 */
enum class NewComposerSpecimenKind(val testId: String) {
    Issue("new-composer-specimen-issue"),
    Assistant("new-composer-specimen-assistant"),
    Agent("new-composer-specimen-agent"),
    Device("new-composer-specimen-device"),
    Teams("new-composer-specimen-teams"),
    Context("new-composer-specimen-context"),
    /** #EXP-2763: the + sheet at its root, the Team row first; #EXP-2782: on
     *  a device tab (an agent tab has no team filter). */
    Plus("new-composer-specimen-plus"),
    /** #EXP-2772: a device tab's + sheet, Design · Acme › after Issue. */
    Design("new-composer-specimen-design"),
    /** #EXP-2782: a device tab's Account pick open = THE AccountPicker,
     *  each login with its usage (5h when reported, week, model). */
    Account("new-composer-specimen-account"),
    /** Opus 5.6 (2026-12-21): the Assistant tab's Model pick open, every
     *  contract model (Fable, Opus = the default, Haiku), no Default row. */
    Model("new-composer-specimen-model"),
    /** #EXP-2974: the grouped row (Issue · the picked agent · Device), the
     *  agent picker's menu open, the recipient ticked. */
    Agents("new-composer-specimen-agents"),
}

private const val ME = "u1"
private const val DEVICE = "Alex's MacBook Pro"
private const val ACCOUNT = "alex@acme.dev"

private val specimenAgents = listOf(
    NewComposer.TabsAgent("a0", "Assistant", com.exponential.app.domain.DomainContract.agentRoleAssistant, ME, 0),
    NewComposer.TabsAgent("a1", "Builder", null, "u2", 1),
    NewComposer.TabsAgent("a2", "Bug hunter", null, "u2", 2),
    NewComposer.TabsAgent("a3", "Release", null, "u2", 3),
)
/** #EXP-2782: two logins with usage, one with a 5h window, one week-only (EXP-1626). */
private val specimenAccounts = listOf(
    com.exponential.app.ui.components.picker.AccountPickerOption(
        key = "claude:p1",
        agent = "claude",
        email = ACCOUNT,
        limits = com.exponential.app.domain.AccountLimits(
            fiveHour = 0.42,
            week = 0.68,
            model = com.exponential.app.domain.AccountModelLimit("Opus", 0.31),
        ),
    ),
    com.exponential.app.ui.components.picker.AccountPickerOption(
        key = "codex:p2",
        agent = "codex",
        email = "alex.morgan@gmail.com",
        limits = com.exponential.app.domain.AccountLimits(fiveHour = null, week = 0.24),
    ),
)

private val specimenDevices = listOf(NewComposer.TabsDevice("d1", DEVICE, online = true, coding = true))
private val specimenTeams = listOf(
    NewComposer.NamedTeam("t1", "Acme"),
    NewComposer.NamedTeam("t2", "Exponential"),
    NewComposer.NamedTeam("t3", "Nova"),
)

private val tabIcons = mapOf(
    NewComposer.ISSUE_TAB to NewComposerGlyphs.ISSUE,
    "agent:a0" to NewComposerGlyphs.ASSISTANT,
    "agent:a1" to "hammer",
    "agent:a2" to "bug",
    "agent:a3" to "rocket",
    "device:d1" to NewComposerGlyphs.DEVICE,
)

/** #EXP-2696: each agent's colour on its tab glyph (the Assistant none). */
private val tabIconColors = mapOf(
    "agent:a1" to "#60a5fa",
    "agent:a2" to "#f472b6",
    "agent:a3" to "#f59e0b",
)

private val specimenIssues = listOf(
    specimenIssue("i3", "APP-3", "Dark mode contrast pass across settings", "in_progress"),
    specimenIssue("i6", "APP-6", "Push notification deep links open the wrong tab", "backlog"),
    specimenIssue("i9", "APP-9", "Offline queue drops edits on reconnect", "backlog"),
    specimenIssue("i5", "APP-5", "Group board issues by assignee", "todo"),
)

private fun specimenIssue(id: String, ident: String, title: String, status: String) = IssueOption(
    id = id,
    identifier = ident,
    title = title,
    repositoryId = null,
    status = status,
    priority = null,
    description = null,
    createdAt = "2026-12-01T10:00:00Z",
    updatedAt = "2026-12-01T10:00:00Z",
    resolvedStatus = null,
)

@Composable
fun NewComposerSpecimenScreen(kind: NewComposerSpecimenKind) {
    val picked = when (kind) {
        NewComposerSpecimenKind.Issue -> NewComposer.ISSUE_TAB
        NewComposerSpecimenKind.Agent, NewComposerSpecimenKind.Agents -> "agent:a3"
        // #EXP-2782: the team filter lives on device (and issue) tabs only.
        NewComposerSpecimenKind.Device, NewComposerSpecimenKind.Design, NewComposerSpecimenKind.Account,
        NewComposerSpecimenKind.Plus, NewComposerSpecimenKind.Teams -> "device:d1"
        else -> null
    }
    val tabs = NewComposer.tabs(specimenAgents, ME, specimenDevices, picked)
    val selected = tabs.selectedTab
    val text = when (kind) {
        NewComposerSpecimenKind.Issue -> "The dot stays on New after Discard draft. Seen on #APP-3 too."
        NewComposerSpecimenKind.Agent, NewComposerSpecimenKind.Agents -> "Cut the 0.14 release notes from what merged this week."
        NewComposerSpecimenKind.Device, NewComposerSpecimenKind.Design, NewComposerSpecimenKind.Account,
        NewComposerSpecimenKind.Plus, NewComposerSpecimenKind.Teams -> "Profile the cold start and trim the splash work."
        NewComposerSpecimenKind.Context -> "Compare #APP-3 and #APP-6 before the release "
        else -> "What blocks the mobile release?"
    }
    var field by remember(kind) { mutableStateOf(TextFieldValue(text, TextRange(text.length))) }
    val row = NewComposer.bottomRow(selected.kind, assistant = selected.value == "agent:a0", pinsModel = selected.value == "agent:a3")
    val models = modelOptionsFor("claude")
    val toaster = remember { com.exponential.app.ui.components.Toaster() }
    androidx.compose.runtime.CompositionLocalProvider(com.exponential.app.ui.components.LocalToaster provides toaster) {
    AppBackground {
        Box(Modifier.fillMaxSize().testTag(kind.testId)) {
            // The page the composer was opened on (Chats), dimmed behind a
            // chat tab's sheet; the Issue tab covers it.
            SpecimenBackdrop()
            NewComposerPage(
                animateIn = false,
                tabs = tabs,
                tabIcons = tabIcons,
                tabIconColors = tabIconColors,
                onPickTab = {},
                openMenu = NewComposer.TabKind.Agent.takeIf { kind == NewComposerSpecimenKind.Agents },
                onBack = {},
                more = { close -> NewComposerMoreRow(NewComposer.Copy.DISCARD, onClick = close, destructive = true) },
                moreOpen = false,
                onMoreOpenChange = {},
                title = if (selected.kind == NewComposer.TabKind.Issue) "Draft dot outlives Discard" else null,
                onTitleChange = {},
                field = field,
                onFieldChange = { field = it },
                placeholder = when (selected.kind) {
                    NewComposer.TabKind.Issue -> NewComposer.Copy.DESCRIPTION_PLACEHOLDER
                    NewComposer.TabKind.Agent -> NewComposer.Copy.agentPlaceholder(selected.label)
                    NewComposer.TabKind.Device -> NewComposer.Copy.devicePlaceholder(selected.label)
                },
                action = row.action,
                actionLabel = if (row.action == NewComposer.Action.Create) NewComposer.Copy.CREATE else "Send",
                actionEnabled = true,
                sending = false,
                onAction = {},
                onPlus = {},
                chipRefs = remember {
                    com.exponential.app.ui.markdown.IssueRefHandler(
                        specimenIssues.map { com.exponential.app.ui.markdown.IssueRefTarget(it.id, it.identifier, it.title) },
                    ) {}
                },
            ) {
                when (selected.kind) {
                    NewComposer.TabKind.Issue -> {
                        val world = ScopePicker.World(
                            teams = listOf(ScopePicker.Team("t1", "Acme")),
                            boards = listOf(ScopePicker.Board("b1", "t1", "Mobile App", "APP", 0.0, color = "#3B82F6")),
                        )
                        NewComposerField("teamBoard", ScopePicker.selectProps(world, ScopePicker.Mode.TEAM_BOARD, ScopePicker.Value("t1", "b1")).asField())
                        val statuses = IssueStatusResolver.builtinDefaults.map { it.toSelectStatus() }
                        NewComposerField("status", IssuePropertySelect.statusProps(statuses, statuses.first().id).asField())
                        NewComposerField("priority", IssuePropertySelect.priorityProps("high").asField())
                        NewComposerField("assignee", assigneeFieldProps(listOf(FieldOption("Alex Morgan", "u1", image = "")), emptyList(), "u1"))
                        NewComposerField(
                            "labels",
                            fieldSelectProps("labels", "Labels", "l1", listOf(FieldOption("Bug", "l1", icon = "circle", iconColor = "#EF4444")), multiple = true, countLabel = "{count} labels"),
                        )
                    }
                    NewComposer.TabKind.Agent -> {
                        NewComposerField("device", readOnlyField("device", "Device", DEVICE, NewComposerGlyphs.DEVICE))
                        NewComposerField("account", readOnlyField("account", "Account", ACCOUNT))
                        if (kind == NewComposerSpecimenKind.Model) {
                            // THE model field's genUI Select (NewComposerField's), held open.
                            val codingModels = com.exponential.app.domain.DomainContract.codingModelValues
                            GenUiSelect(
                                surfaceId = "new-composer-model",
                                props = fieldSelectProps(
                                    "model",
                                    com.exponential.app.ui.agent.MODEL_LABEL,
                                    com.exponential.app.domain.DomainContract.deviceAgentDefaultsModel,
                                    codingModels.map { FieldOption(modelLabel(it), it) },
                                ),
                                onChange = {},
                                modifier = Modifier.widthIn(max = 220.dp).testTag("${NewComposer.TestIds.BOTTOM_ROW}-model"),
                                open = true,
                                description = com.exponential.app.ui.agent.MODEL_LABEL,
                                node = "model",
                            )
                        } else if (row.fields.last().mode == NewComposer.FieldMode.Read) {
                            NewComposerField("model", readOnlyField("model", "Model", modelLabel(models.first()), NewComposerGlyphs.MODEL))
                        } else {
                            NewComposerField("model", modelEffortProps("claude", models, models.first(), "high"))
                        }
                    }
                    NewComposer.TabKind.Device -> {
                        NewComposerField("repository", fieldSelectProps("repository", "Repository", "r1", listOf(FieldOption("acme/mobile", "r1", icon = NewComposerGlyphs.REPOSITORY))))
                        NewComposerField("model", modelEffortProps("claude", models, models.first(), "high"))
                        ComposerAccountPicker(
                            options = specimenAccounts,
                            value = "claude:p1",
                            onChange = {},
                            testTag = "${NewComposer.TestIds.BOTTOM_ROW}-account",
                            initiallyOpen = kind == NewComposerSpecimenKind.Account,
                        )
                    }
                }
            }
            when (kind) {
                NewComposerSpecimenKind.Teams -> GenUiSelect(
                    surfaceId = "new-composer-teams",
                    props = teamFilterProps(specimenTeams, null),
                    onChange = {},
                    open = true,
                    hidden = true,
                    node = "teams",
                )
                NewComposerSpecimenKind.Plus -> NewComposerPlusMenu(
                    surface = ComposerMenuSurface.Launch,
                    conditions = ComposerMenuConditions(temporary = true),
                    codex = false,
                    effortValue = null,
                    mcpValue = null,
                    computerUse = false,
                    canAttach = true,
                    onRow = {},
                    onComputerUseChange = {},
                    onDismiss = {},
                    issues = specimenIssues,
                    text = field.text,
                    onToggleIssue = { _, _ -> },
                    prompts = emptyList(),
                    onPickPrompt = {},
                    teamRow = NewComposer.teamFilterLabel(null, specimenTeams) to {},
                )
                NewComposerSpecimenKind.Design -> {
                    // design-systems.json `composerPick`: two published
                    // systems, the team default (Acme) picked untouched.
                    val pick = com.exponential.app.domain.DesignSystemPick.composerPick(
                        systems = listOf(
                            com.exponential.app.domain.DesignSystemPick.System("ds1", "Acme", 3),
                            com.exponential.app.domain.DesignSystemPick.System("ds2", "Marketing site", 1),
                        ),
                        teamDefault = "ds1",
                        repository = null,
                        picked = null,
                    )
                    NewComposerPlusMenu(
                        surface = ComposerMenuSurface.Launch,
                        conditions = ComposerMenuConditions(temporary = true, designSystems = pick.visible),
                        codex = false,
                        effortValue = null,
                        mcpValue = null,
                        computerUse = false,
                        canAttach = true,
                        onRow = {},
                        onComputerUseChange = {},
                        onDismiss = {},
                        issues = specimenIssues,
                        text = field.text,
                        onToggleIssue = { _, _ -> },
                        prompts = emptyList(),
                        onPickPrompt = {},
                        values = mapOf(ComposerMenuRowId.DesignSystem to pick.label),
                        teamRow = NewComposer.teamFilterLabel(null, specimenTeams) to {},
                    )
                }
                NewComposerSpecimenKind.Context -> NewComposerPlusMenu(
                    surface = ComposerMenuSurface.Agent,
                    conditions = ComposerMenuConditions(),
                    codex = false,
                    effortValue = null,
                    mcpValue = null,
                    computerUse = false,
                    canAttach = true,
                    onRow = {},
                    onComputerUseChange = {},
                    onDismiss = {},
                    issues = specimenIssues,
                    text = field.text,
                    onToggleIssue = { _, _ -> },
                    prompts = emptyList(),
                    onPickPrompt = {},
                    initialPage = ComposerMenuRowId.ImplementIssue,
                )
                else -> Unit
            }
        }
    }
}
}

/** The Chats page behind the specimen's sheet (header + a few rows). */
@Composable
private fun SpecimenBackdrop() {
    androidx.compose.foundation.layout.Column(Modifier.fillMaxSize().statusBarsPadding()) {
        com.exponential.app.ui.components.PageHeader(title = "Chats", buttons = false, actions = null)
        listOf(
            "Release notes for 0.14" to "Release · 2m",
            "Cold start profiling" to "Alex's MacBook Pro · 1h",
            "Triage the push deep links" to "Assistant · 3h",
            "Offline queue drops edits" to "Bug hunter · yesterday",
        ).forEach { (title, meta) ->
            androidx.compose.foundation.layout.Column(
                Modifier.fillMaxWidth().padding(horizontal = 20.dp, vertical = 12.dp),
            ) {
                androidx.compose.material3.Text(title, style = androidx.compose.material3.MaterialTheme.typography.bodyLarge)
                androidx.compose.material3.Text(
                    meta,
                    style = androidx.compose.material3.MaterialTheme.typography.bodySmall,
                    color = androidx.compose.material3.MaterialTheme.colorScheme.onSurface.copy(alpha = com.exponential.app.ui.theme.TextEmphasis.Tertiary),
                )
            }
        }
    }
}
