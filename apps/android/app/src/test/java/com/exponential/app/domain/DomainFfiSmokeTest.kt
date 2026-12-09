package com.exponential.app.domain

import at.exponential.domain.ffi.*
import at.exponential.domain.ffi.DcFast.agentAccountValue
import at.exponential.domain.ffi.DcFast.agentAssigneeOrder
import at.exponential.domain.ffi.DcFast.agentChatMemberOrder
import at.exponential.domain.ffi.DcFast.agentChatTeams
import at.exponential.domain.ffi.DcFast.agentCheckIn
import at.exponential.domain.ffi.DcFast.agentInTeam
import at.exponential.domain.ffi.DcFast.agentLeadOrder
import at.exponential.domain.ffi.DcFast.agentMcpServersValue
import at.exponential.domain.ffi.DcFast.agentModelValue
import at.exponential.domain.ffi.DcFast.agentOrdered
import at.exponential.domain.ffi.DcFast.agentPick
import at.exponential.domain.ffi.DcFast.agentRunsOnRows
import at.exponential.domain.ffi.DcFast.agentSettingsSpec
import at.exponential.domain.ffi.DcFast.agentTriggerTexts
import at.exponential.domain.ffi.DcFast.agentValidateForm
import at.exponential.domain.ffi.DcFast.agentVoiceOf
import at.exponential.domain.ffi.DcFast.agentWakeListeners
import at.exponential.domain.ffi.DcFast.agentWakeRow
import at.exponential.domain.ffi.DcFast.agentWakeToggle
import at.exponential.domain.ffi.DcFast.agentWithCheckIn
import at.exponential.domain.ffi.DcFast.ciPageBadge
import at.exponential.domain.ffi.DcFast.ciPageCopy
import at.exponential.domain.ffi.DcFast.ciPageDayTitle
import at.exponential.domain.ffi.DcFast.ciPageIsMine
import at.exponential.domain.ffi.DcFast.ciPageKindFilterLabel
import at.exponential.domain.ffi.DcFast.ciPageNeedsYou
import at.exponential.domain.ffi.DcFast.ciPageQueue
import at.exponential.domain.ffi.DcFast.ciPageRepoName
import at.exponential.domain.ffi.DcFast.ciPageRepoOptions
import at.exponential.domain.ffi.DcFast.ciPageRunContext
import at.exponential.domain.ffi.DcFast.ciPageRunGroups
import at.exponential.domain.ffi.DcFast.ciPageRunKind
import at.exponential.domain.ffi.DcFast.ciPageRunList
import at.exponential.domain.ffi.DcFast.ciPageRunRow
import at.exponential.domain.ffi.DcFast.ciPageRunnerChip
import at.exponential.domain.ffi.DcFast.ciPageRunnerLabels
import at.exponential.domain.ffi.DcFast.ciPageRunnerRows
import at.exponential.domain.ffi.DcFast.ciPageRunningJobs
import at.exponential.domain.ffi.DcFast.ciPageRunningNow
import at.exponential.domain.ffi.DcFast.ciPageRuns
import at.exponential.domain.ffi.DcFast.ciPageRunsBranchOptions
import at.exponential.domain.ffi.DcFast.ciPageRunsRepoOptions
import at.exponential.domain.ffi.DcFast.ciPageRunsSnapshot
import at.exponential.domain.ffi.DcFast.ciPageScenario
import at.exponential.domain.ffi.DcFast.ciPageSnapshot
import at.exponential.domain.ffi.DcFast.ciPageSource
import at.exponential.domain.ffi.DcFast.ciPageStatusTone
import at.exponential.domain.ffi.DcFast.ciPageTabCounts
import at.exponential.domain.ffi.DcFast.ciPageTabLabel
import at.exponential.domain.ffi.DcFast.ciPageTestId
import at.exponential.domain.ffi.DcFast.ciPageTrainEta
import at.exponential.domain.ffi.DcFast.ciPageTypicalTrainMs
import at.exponential.domain.ffi.DcFast.ciRunActions
import at.exponential.domain.ffi.DcFast.ciRunChips
import at.exponential.domain.ffi.DcFast.ciRunCopy
import at.exponential.domain.ffi.DcFast.ciRunDefaultJob
import at.exponential.domain.ffi.DcFast.ciRunFailureSummary
import at.exponential.domain.ffi.DcFast.ciRunFixPrompt
import at.exponential.domain.ffi.DcFast.ciRunJobGraph
import at.exponential.domain.ffi.DcFast.ciRunJobRows
import at.exponential.domain.ffi.DcFast.ciRunJobStatus
import at.exponential.domain.ffi.DcFast.ciRunJobSummary
import at.exponential.domain.ffi.DcFast.ciRunJobsCaption
import at.exponential.domain.ffi.DcFast.ciRunLimits
import at.exponential.domain.ffi.DcFast.ciRunLink
import at.exponential.domain.ffi.DcFast.ciRunLogLines
import at.exponential.domain.ffi.DcFast.ciRunLogSections
import at.exponential.domain.ffi.DcFast.ciRunLogView
import at.exponential.domain.ffi.DcFast.ciRunPage
import at.exponential.domain.ffi.DcFast.ciRunStatus
import at.exponential.domain.ffi.DcFast.ciRunStatusTone
import at.exponential.domain.ffi.DcFast.ciRunSteps
import at.exponential.domain.ffi.DcFast.ciRunStepsOf
import at.exponential.domain.ffi.DcFast.ciRunTestId
import at.exponential.domain.ffi.DcFast.ciRunTitle
import at.exponential.domain.ffi.DcFast.codeBaseName
import at.exponential.domain.ffi.DcFast.codeBlobInfo
import at.exponential.domain.ffi.DcFast.codeCommitAuthor
import at.exponential.domain.ffi.DcFast.codeCommitDays
import at.exponential.domain.ffi.DcFast.codeCommitsTree
import at.exponential.domain.ffi.DcFast.codeFileModes
import at.exponential.domain.ffi.DcFast.codeFormatBytes
import at.exponential.domain.ffi.DcFast.codeGroupThousands
import at.exponential.domain.ffi.DcFast.codeHasCommits
import at.exponential.domain.ffi.DcFast.codeHref
import at.exponential.domain.ffi.DcFast.codeIsMarkdownPath
import at.exponential.domain.ffi.DcFast.codeLoc
import at.exponential.domain.ffi.DcFast.codeParentPath
import at.exponential.domain.ffi.DcFast.codeParseSplat
import at.exponential.domain.ffi.DcFast.codeRankGotoPaths
import at.exponential.domain.ffi.DcFast.codeShortAge
import at.exponential.domain.ffi.DcFast.codeShortSha
import at.exponential.domain.ffi.DcFast.codeSplatCandidates
import at.exponential.domain.ffi.DcFast.codeSplatMaxCandidates
import at.exponential.domain.ffi.DcFast.codeTreeItems
import at.exponential.domain.ffi.DcFast.codeTreeOpen
import at.exponential.domain.ffi.DcFast.codeViewCopy
import at.exponential.domain.ffi.DcFast.codeViewEvents
import at.exponential.domain.ffi.DcFast.codeViewScreen
import at.exponential.domain.ffi.DcFast.diffAdditionsLabel
import at.exponential.domain.ffi.DcFast.diffDeletionsLabel
import at.exponential.domain.ffi.DcFast.diffFileTree
import at.exponential.domain.ffi.DcFast.diffFileTreeCompact
import at.exponential.domain.ffi.DcFast.diffFromPullFile
import at.exponential.domain.ffi.DcFast.diffLineMax
import at.exponential.domain.ffi.DcFast.diffMergeFilesByPath
import at.exponential.domain.ffi.DcFast.diffParse
import at.exponential.domain.ffi.DcFast.diffParseCompact
import at.exponential.domain.ffi.DcFast.diffParsePatch
import at.exponential.domain.ffi.DcFast.diffRender
import at.exponential.domain.ffi.DcFast.diffRenderTree
import at.exponential.domain.ffi.DcFast.diffSummaryLabel
import at.exponential.domain.ffi.DcFast.diffTotals
import at.exponential.domain.ffi.DcFast.diffUnchangedBefore
import at.exponential.domain.ffi.DcFast.diffUnchangedBetween
import at.exponential.domain.ffi.DcFast.diffUnchangedLabel
import at.exponential.domain.ffi.DcFast.dockAutoOpen
import at.exponential.domain.ffi.DcFast.dockChatDockQueue
import at.exponential.domain.ffi.DcFast.dockChatQueueChildState
import at.exponential.domain.ffi.DcFast.dockChatQueueProbe
import at.exponential.domain.ffi.DcFast.dockLayout
import at.exponential.domain.ffi.DcFast.dockRows
import at.exponential.domain.ffi.DcFast.dockSpec
import at.exponential.domain.ffi.DcFast.dockSuggestionSources
import at.exponential.domain.ffi.DcFast.promptsDestructiveTool
import at.exponential.domain.ffi.DcFast.promptsRender
import at.exponential.domain.ffi.DcFast.promptsSpecs
import at.exponential.domain.ffi.DcFast.runnerCopy
import at.exponential.domain.ffi.DcFast.runnerLimits
import at.exponential.domain.ffi.DcFast.runnerMemoryOptions
import at.exponential.domain.ffi.DcFast.runnerNormalizeLabel
import at.exponential.domain.ffi.DcFast.runnerNotice
import at.exponential.domain.ffi.DcFast.runnerOnboardingLabel
import at.exponential.domain.ffi.DcFast.runnerOnboardingRows
import at.exponential.domain.ffi.DcFast.runnerOsLabel
import at.exponential.domain.ffi.DcFast.runnerSettings
import at.exponential.domain.ffi.DcFast.runnerTestId
import at.exponential.domain.ffi.DcFast.runnerTimeoutOptions
import at.exponential.domain.ffi.DcFast.runnerUnsupported
import at.exponential.domain.ffi.DcFast.issueIndexApply
import at.exponential.domain.ffi.DcFast.issueIndexDrop
import at.exponential.domain.ffi.DcFast.issueIndexNew
import at.exponential.domain.ffi.DcFast.issueIndexRank
import at.exponential.domain.ffi.DcFast.sessionIndexApply
import at.exponential.domain.ffi.DcFast.sessionIndexBadges
import at.exponential.domain.ffi.DcFast.sessionIndexChats
import at.exponential.domain.ffi.DcFast.sessionIndexDrop
import at.exponential.domain.ffi.DcFast.sessionIndexNew
import java.io.File
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * #EXP-2444 (P4a of #EXP-2408): every export of the domain core's facade
 * (`domain-ffi`) called once THROUGH the Kotlin binding, against its host
 * build (`cargo build -p domain-ffi --release`, loaded by JNA from
 * `jna.library.path`). This catches what the Rust replays cannot: names,
 * optionals, enums, nested lists and Unicode crossing JNA. The behaviour
 * itself is the fixtures' (replayed in `domain` and through the exports in
 * `domain-ffi`); a case here asserts one representative answer.
 *
 * [everyExportHasASmokeCase] fails when `exports.json` names an export this
 * table does not exercise (or the table names one that is gone).
 */
class DomainFfiSmokeTest {
    private val now = "2026-11-27T10:30:00.000Z"
    private val nowMs = 1_795_861_800_000L
    private val scenario: DcCiPageInput by lazy { ciPageScenario() }
    private fun run(id: String): DcCiPageRun = scenario.runs.first { it.id == id }

    private val job = DcCiJob(
        id = "j1", check = "test (linux)", position = 0, status = "completed", conclusion = "failure", reason = null,
        runnerLabel = "mint", startedAt = "2026-11-13T10:00:00.000Z", completedAt = "2026-11-13T10:08:25.000Z",
    )
    private val passed = job.copy(id = "j0", check = "build", conclusion = "success", position = 1)
    private val ciRun = DcCiRun(
        id = "r12", number = 12, name = "ci", state = "failure", error = null, sha = "8f3c2a9d1e7b4c6a5f0e9d8c7b6a5f4e3d2c1b0a",
        startedAt = "2026-11-13T10:00:00.000Z", completedAt = "2026-11-13T10:12:40.000Z", refName = "exp/APP-33",
        provider = "exponential", externalUrl = null, externalAccess = null, title = null, createdAt = null,
    )
    private val jobNowMs = 1_794_564_600_000L // 2026-11-13T10:10:00Z

    private val route = DcCodeRoute(kind = DcCodeRouteKind.BLOB, refName = "main", path = "docs/README.md", selection = null, plain = false)
    private val repo = DcCodeRepo(fullName = "acme/engine", cloneUrl = "exp://acme/engine")
    private val commit = """{"sha":"8f3c2a9d1e7b","message":"Fix the café","authorName":"Mara Lind","authorLogin":"mara","authoredAt":"2026-11-29T09:00:00.000Z"}"""

    private val patch = "@@ -1,2 +1,3 @@\n a\n-b\n+c\n+d"
    private val unified = "diff --git a/src/café.rs b/src/café.rs\n--- a/src/café.rs\n+++ b/src/café.rs\n$patch\n"
    private val file: DcDiffFile by lazy { diffParsePatch("src/café.rs", DcDiffStatus.MODIFIED, patch) }

    // #EXP-2452: the index (rows patched in, one call per recompute) answers what the one-shot snapshot
    // answers over the same rows.
    private val anyFilter = DcCiRunFilter(status = null, repositoryId = null, source = null)
    private fun query(tab: DcCiTab, input: DcCiPageInput = scenario) = DcCiPageQuery(tab, anyFilter, null, null, input.now, input.utcOffsetMinutes)
    private fun whole(i: DcCiPageInput) = DcCiPagePatch(
        viewerId = i.viewerId,
        runs = DcCiRunsPatch(i.runs.map { it.id }, emptyList(), i.runs, emptyList()),
        jobs = DcCiJobsPatch(i.jobs.map { it.id }, emptyList(), i.jobs, emptyList()),
        repos = DcCiReposPatch(i.repos.map { it.id }, emptyList(), i.repos, emptyList()),
        pullRequests = DcCiPullRequestsPatch(i.pullRequests.map { it.id }, emptyList(), i.pullRequests, emptyList()),
        sessions = DcCiSessionsPatch(i.sessions.map { it.id }, emptyList(), i.sessions, emptyList()),
        runners = DcCiRunnersPatch(i.runners.map { it.id }, emptyList(), i.runners, emptyList()),
        users = DcCiUsersPatch(i.users.map { it.id }, emptyList(), i.users, emptyList()),
        trains = DcCiTrainsPatch(i.trains.map { it.id }, emptyList(), i.trains, emptyList()),
        trainEvents = DcCiTrainEventsPatch(i.trainEvents.map { it.id }, emptyList(), i.trainEvents, emptyList()),
    )
    private val allRuns = DcCiRunsFilter(status = DcCiRunsStatus.ALL, repositoryId = null, branch = null, event = null)
    private val noPatch = DcCiPagePatch(null, null, null, null, null, null, null, null, null, null)

    // #EXP-2493 (P5a): the settings group.
    private val schedule = DcAgentTrigger(id = "t1", enabled = true, kind = DcTriggerKind.SCHEDULE, cron = "0 9 * * *", tz = null, name = null, record = null, op = null, preset = null, run = null)
    private val checkInTrigger = schedule.copy(id = "t0", cron = "0 * * * *", preset = "1h")
    private val agents = listOf(
        DcAgentRef(id = "b", teamId = "t-a", name = "Triage", role = "agent", ownerId = "u-x", sortOrder = 1.0),
        DcAgentRef(id = "me", teamId = "t-a", name = "Assistant", role = "assistant", ownerId = "u-me", sortOrder = 5.0),
        DcAgentRef(id = "a", teamId = "t-a", name = "Ärzte", role = "agent", ownerId = "u-x", sortOrder = 1.0),
    )
    private val member = DcMemberVoice(language = "en", voiceFile = "", voiceTranscript = "", wakePhrase = "")
    private val noVoice = DcAgentVoice(null, null, null, null, null)
    private val wake = DcWakeInput(
        voiceDeviceId = "d-mac", agentId = "a-bro", wakeWord = true, wakeAgentIds = listOf("a-tri"), member = member,
        agents = listOf(
            DcWakeAgent("a-bro", "assistant", "Bro", noVoice.copy(wakePhrase = "Hey Brother")),
            DcWakeAgent("a-tri", "agent", "Triage", noVoice.copy(wakePhrase = "Hey Triage")),
            DcWakeAgent("a-ops", "agent", "Ops", noVoice),
        ),
    )

    private val smokes: Map<String, () -> Unit> = linkedMapOf(
        // ── agent_settings ──
        "agent_settings_spec" to {
            val spec = agentSettingsSpec()
            assertEquals("Agents", spec.copy.title)
            assertEquals("When an issue is created", spec.copy.eventTexts[spec.copy.eventNames.indexOf("issue.created")])
            assertEquals("1h", spec.assistant.defaultSchedule)
            assertEquals("Wake word", spec.voice.wakeWord)
        },
        "agent_trigger_texts" to {
            val texts = agentTriggerTexts(listOf(schedule, schedule.copy(enabled = false, run = DcTriggerRun(null, true, "create", "lead", null, null, null))))
            assertEquals("Every day at 09:00", texts[0].summary)
            assertNull(texts[0].detail)
            assertEquals("Every day at 09:00 · Paused", texts[1].summary)
            assertEquals("Runs records.create lead", texts[1].detail)
        },
        "agent_check_in" to {
            val checkIn = agentCheckIn(listOf(checkInTrigger, schedule))
            assertEquals("1h", checkIn.value)
            assertEquals(listOf(1u), checkIn.listed)
        },
        "agent_with_check_in" to {
            val edit = agentWithCheckIn(listOf(schedule, checkInTrigger.copy(tz = "Europe/Vienna")), "daily", "UTC")
            assertEquals("t0", edit.front?.id)
            assertEquals("Europe/Vienna", edit.front?.tz)
            assertEquals("0 9 * * *", edit.front?.cron)
            assertEquals(listOf(0u), edit.kept)
            assertNull(agentWithCheckIn(listOf(checkInTrigger), "off", null).front)
        },
        "agent_validate_form" to {
            assertEquals(listOf("identity", "device"), agentValidateForm("  ", null, "").map { it.field })
            assertTrue(agentValidateForm("Triage", "dev-1", "").isEmpty())
        },
        "agent_account_value" to {
            val options = listOf(DcAccountOption("p-1", "claude", "a@x", true), DcAccountOption("p-2", "codex", "b@x", false))
            assertEquals(1u, agentAccountValue(options, "p-2", null))
            assertEquals(0u, agentAccountValue(options, null, null))
            assertNull(agentAccountValue(emptyList(), null, null))
        },
        "agent_runs_on_rows" to {
            val rows = agentRunsOnRows(listOf(DcRunsOnDevice("d-1", "desktop", false), DcRunsOnDevice("d-2", "server", true)), "gone", true)
            assertEquals(listOf("gone", "d-1"), rows.map { it.id })
            assertEquals("Offline", rows[1].description)
            assertTrue(rows[1].disabled)
        },
        "agent_model_value" to { assertEquals("opus", agentModelValue("opus", "claude")) },
        "agent_mcp_servers_value" to { assertEquals("a, b +1", agentMcpServersValue(listOf("a", "b", "c"))) },
        "agent_ordered" to { assertEquals(listOf(1u, 0u, 2u), agentOrdered(agents, "u-me")) },
        "agent_in_team" to { assertEquals(listOf(0u, 1u, 2u), agentInTeam(agents, "t-a", listOf("t-a"), "u-me")) },
        "agent_pick" to {
            assertEquals("me", agentPick(agents, "t-a", listOf("t-a"), "u-me", "page"))
            assertEquals("page", agentPick(agents, "t-b", listOf("t-a", "t-b"), "u-me", "page"))
        },
        "agent_assignee_order" to { assertEquals(listOf(0u, 2u, 1u), agentAssigneeOrder(agents)) },
        "agent_lead_order" to {
            val members = listOf(DcMemberRef("u3", "Zoe", null), DcMemberRef("u2", "Ann", null), DcMemberRef("u1", "Ann", null))
            assertEquals(listOf(2u, 1u, 0u), agentLeadOrder(members))
        },
        "agent_chat_member_order" to {
            val members = listOf(DcMemberRef("u-z", null, "zed@x"), DcMemberRef("u-a", "Alex", "alex@x"))
            assertEquals(listOf(1u, 0u), agentChatMemberOrder(members))
        },
        "agent_chat_teams" to {
            assertEquals(listOf("t-a"), agentChatTeams("t-a", listOf("t-a", "t-b"), listOf("t-b")))
            assertEquals(listOf("t-b"), agentChatTeams("t-p", listOf("t-a", "t-b"), listOf("t-b")))
        },
        "agent_voice_of" to {
            val voice = agentVoiceOf("agent", "Sloppy", noVoice.copy(clipId = "c-1", clipName = "sloppy.wav"), member)
            assertEquals(DcVoiceClip.Attachment("c-1"), voice.clip)
            assertEquals("sloppy.wav", voice.clipLabel)
            assertEquals("en", voice.language)
        },
        "agent_wake_listeners" to { assertEquals(listOf("a-bro", "a-tri"), agentWakeListeners(wake).map { it.agentId }) },
        "agent_wake_row" to {
            val row = agentWakeRow(wake, "a-tri")
            assertTrue(row.on)
            assertTrue(row.listening)
            assertNull(row.error)
            assertFalse(agentWakeRow(wake, "a-ops").on)
        },
        "agent_wake_toggle" to {
            assertEquals(listOf("a-tri", "a-ops"), agentWakeToggle(wake, "a-ops", true).wakeAgentIds)
            val gone = agentWakeToggle(wake, "a-gone", true)
            assertEquals(listOf("a-tri"), gone.wakeAgentIds)
            assertNull(gone.error)
        },
        // ── dock ──
        "dock_spec" to {
            val spec = dockSpec()
            assertEquals("{count} queued", spec.queuedMany)
            assertEquals(3L, spec.stackVisible)
            assertEquals(1500L, spec.autoOpenGraceMs)
        },
        "dock_rows" to {
            val rows = dockRows(
                listOf(
                    DcDockSource.Ask("p1", true, "# Fold the **café** [menu](u)", "Ask dock", 2, 20),
                    DcDockSource.Queued(listOf(DcDockEntry("m1", "hi"), DcDockEntry("m2", "yo"))),
                    DcDockSource.Tasks(DcDockQueue("3 to do", listOf(DcDockQueueItem("Measure", "2m")), "1 done"), "Child"),
                ),
            )
            assertEquals(listOf("queued", "tasks", "p1"), rows.map { it.id })
            assertEquals("2 queued", rows[0].label)
            assertEquals("Child · 1 done", rows[1].caption)
            assertEquals("Fold the café menu", rows[2].title)
            assertEquals("2 questions", rows[2].meta)
            assertEquals(DcDockTint.PLAN, rows[2].tint)
        },
        "dock_layout" to {
            val cards = listOf("a", "b", "c", "d").map { DcDockCard(it, it != "d") }
            val pile = dockLayout(cards, false, "d")
            assertEquals(DcDockMode.PILE, pile.mode)
            assertEquals("d", pile.frontId)
            assertNull(pile.openId)
            assertEquals(1L, pile.hidden)
            assertEquals(DcDockMode.FANNED, dockLayout(cards, true, "a").mode)
        },
        "dock_auto_open" to {
            assertEquals("q", dockAutoOpen(listOf("p"), listOf(DcDockKindCard("p", DcDockKind.PLAN), DcDockKindCard("q", DcDockKind.QUESTION))))
        },
        "dock_suggestion_sources" to {
            val rows = listOf(DcDockSuggestionsRow("m4", "3 suggested tasks · 1 started", listOf(DcDockEntry("started", "a"), DcDockEntry("open", "b"))))
            assertEquals(DcDockSource.Suggestions("m4", "3 suggested tasks", "1 started", "b", 1), dockSuggestionSources(rows).single())
        },
        "dock_chat_dock_queue" to {
            val candidates = listOf(
                DcChatQueueCandidate("a", "A", false, false, 50, true),
                DcChatQueueCandidate("b", "B", false, false, 70, true),
            )
            assertEquals(DcChatDockQueue("b", "B"), dockChatDockQueue(candidates))
        },
        "dock_chat_queue_probe" to {
            val children = listOf(DcChatQueueProbe("a", 100, DcChildQueueState.CLOSED), DcChatQueueProbe("b", 50, DcChildQueueState.UNKNOWN))
            assertEquals("b", dockChatQueueProbe(false, children))
            assertNull(dockChatQueueProbe(true, children))
        },
        "dock_chat_queue_child_state" to {
            assertEquals(DcChildQueueState.CLOSED, dockChatQueueChildState(false, false, DcChildStream(DcChildStreamPhase.LIVE, false, 15_000)))
            assertEquals(DcChildQueueState.UNKNOWN, dockChatQueueChildState(false, false, null))
        },
        // ── prompts ──
        "prompts_render" to {
            val prompt = promptsRender(DcPromptRequest.DeleteIssues(3))
            assertEquals("Move 3 issues to trash?", prompt.title)
            assertEquals(DcPromptRole.DESTRUCTIVE, prompt.actions.last().role)
            assertEquals("cancel", prompt.focus)
            assertEquals("Remove the passkey \"Passkey\"?", promptsRender(DcPromptRequest.RemovePasskey(null)).title)
            assertEquals(DcPromptRole.CANCEL, promptsRender(DcPromptRequest.StopRun).actions.first().role)
        },
        "prompts_specs" to {
            val specs = promptsSpecs()
            assertEquals("delete-issue", specs.first().id)
            assertTrue(specs.single { it.id == "delete-issues" }.copyKeys.containsAll(listOf("titleOne", "titleMany")))
        },
        "prompts_destructive_tool" to {
            assertTrue(promptsDestructiveTool("exponential_issues", "delete"))
            assertFalse(promptsDestructiveTool("exponential_sessions_send", "endless"))
        },
        // ── ci_page ──
        "ci_page_copy" to { assertEquals("CI", ciPageCopy("title")) },
        "ci_page_test_id" to { assertEquals("ci-page", ciPageTestId("page")) },
        "ci_page_tab_label" to { assertEquals("Queue", ciPageTabLabel(DcCiTab.TRAIN, true)) },
        "ci_page_kind_filter_label" to {
            assertEquals("All kinds", ciPageKindFilterLabel(null))
            assertEquals("Pull requests", ciPageKindFilterLabel(DcCiRunKind.PULL_REQUEST))
        },
        "ci_page_source" to { assertEquals(DcCiSource.GITHUB, ciPageSource("github")) },
        "ci_page_status_tone" to { assertEquals(DcCiStatusTone(glyph = "ci-running", tone = "info"), ciPageStatusTone(DcCiRunStatus.RUNNING)) },
        "ci_page_is_mine" to { assertFalse(ciPageIsMine(run("r483"), "nobody", scenario.pullRequests, scenario.sessions)) },
        "ci_page_run_kind" to { assertEquals(DcCiRunKind.PULL_REQUEST, ciPageRunKind(run("r483"), scenario.repos)) },
        "ci_page_repo_name" to { assertEquals("acme/engine", ciPageRepoName(scenario.repos, "repo-engine")) },
        "ci_page_run_row" to {
            val row = ciPageRunRow(run("r483"), scenario)
            assertEquals("r483", row.id)
            assertEquals("exp/APP-32", row.refName)
            assertEquals(DcCiRunKind.PULL_REQUEST, row.kind)
        },
        "ci_page_run_list" to {
            val all = ciPageRunList(scenario, DcCiRunFilter(status = null, repositoryId = null, source = null), null)
            assertEquals(scenario.runs.size, all.size)
            val failed = ciPageRunList(scenario, DcCiRunFilter(status = DcCiFilter.FAILED, repositoryId = null, source = null), null)
            assertTrue(failed.isNotEmpty() && failed.all { it.status == "failed" })
        },
        "ci_page_day_title" to { assertEquals("Today", ciPageDayTitle("2026-11-27", now, 60)) },
        "ci_page_run_groups" to {
            val groups = ciPageRunGroups(scenario, DcCiRunFilter(status = null, repositoryId = null, source = null), listOf(DcCiRunKind.RELEASE))
            assertTrue(groups.isNotEmpty() && groups.all { it.rows.all { row -> row.kind == DcCiRunKind.RELEASE } })
        },
        "ci_page_repo_options" to { assertEquals(DcOption(label = "All repositories", value = "all"), ciPageRepoOptions(scenario).first()) },
        "ci_page_runner_chip" to { assertEquals(DcCiRunnerChip(label = "2 of 3 runners", online = true), ciPageRunnerChip(scenario)) },
        "ci_page_runner_labels" to { assertTrue(ciPageRunnerLabels(scenario.runners.first()).contains("linux")) },
        "ci_page_runner_rows" to { assertEquals(scenario.runners.size, ciPageRunnerRows(scenario).size) },
        "ci_page_tab_counts" to { assertEquals(DcCiTabCounts(overview = 2, train = 5, runners = 3), ciPageTabCounts(scenario)) },
        "ci_page_needs_you" to { assertEquals(2, ciPageNeedsYou(scenario).size) },
        "ci_page_badge" to { assertEquals(DcCountBadge(count = 2, tone = "attention"), ciPageBadge(scenario)) },
        "ci_page_running_now" to { assertEquals("train.train-91", ciPageRunningNow(scenario, null).first().id) },
        "ci_page_typical_train_ms" to {
            assertEquals(420_000L, ciPageTypicalTrainMs(scenario, "repo-engine"))
            assertNull(ciPageTypicalTrainMs(scenario, "repo-mobile"))
        },
        "ci_page_train_eta" to { assertEquals(DcCiTrainEta(eta = "about 6 min left", progress = 23), ciPageTrainEta(420_000L, 100_000L)) },
        "ci_page_queue" to { assertTrue(ciPageQueue(scenario).any { it.repositoryId == "repo-engine" }) },
        "ci_page_run_context" to {
            val context = ciPageRunContext(run("r91"), scenario)
            assertEquals(DcCiRunKind.TRAIN, context.kind)
            assertEquals("Testing #211, #212, #213 together", context.title)
        },
        "ci_page_scenario" to { assertEquals("u-me", scenario.viewerId) },
        "ci_page_snapshot" to {
            val snap = ciPageSnapshot(scenario, DcCiTab.RUNNERS, DcCiRunFilter(status = null, repositoryId = null, source = null), null, null)
            assertEquals(scenario.runners.size, snap.runnerRows.size)
            assertEquals(ciPageTabCounts(scenario), snap.tabCounts)
            assertTrue(snap.queue.isEmpty() && snap.needsYou.isEmpty())
        },
        // #EXP-2665: THE runs list, its pickers, the running-jobs badge.
        "ci_page_runs" to {
            val rows = ciPageRuns(scenario, allRuns)
            assertEquals(listOf("r91", "r483"), rows.take(2).map { it.row.id })
            assertEquals("engine · main", rows.first().phoneDetail)
        },
        "ci_page_runs_repo_options" to { assertEquals(DcOption(label = "All repositories", value = "all"), ciPageRunsRepoOptions(scenario).first()) },
        "ci_page_runs_branch_options" to {
            assertEquals(listOf("all", "main", "exp/APP-32", "exp/APP-33", "exp/spike"), ciPageRunsBranchOptions(scenario, null).map { it.value })
        },
        "ci_page_runs_snapshot" to {
            val snap = ciPageRunsSnapshot(scenario, allRuns, "repo-engine")
            assertTrue(snap.repoOptions.isEmpty() && snap.rows.all { it.row.repositoryId == "repo-engine" })
        },
        "ci_page_running_jobs" to { assertEquals(DcCountBadge(count = 2, tone = "muted"), ciPageRunningJobs(scenario.runs, scenario.jobs)) },
        "DcCiPageIndex.runs" to {
            DcCiPageIndex().use { index ->
                assertEquals(ciPageRunsSnapshot(scenario, allRuns, null), index.runs(DcCiRunsQuery(allRuns, null, scenario.now), whole(scenario)))
            }
        },
        "DcCiPageIndex.new" to {
            DcCiPageIndex().use { assertEquals(0L, it.snapshot(query(DcCiTab.RUNNERS), noPatch).tabCounts.runners) }
        },
        "DcCiPageIndex.snapshot" to {
            DcCiPageIndex().use { index ->
                // Whole, then a clock tick with no rows, then one run changed in place.
                for (tab in DcCiTab.entries) {
                    assertEquals(ciPageSnapshot(scenario, tab, anyFilter, null, null), index.snapshot(query(tab), if (tab == DcCiTab.OVERVIEW) whole(scenario) else noPatch))
                }
                val later = scenario.copy(now = "2026-11-27T10:31:00.000Z", runs = scenario.runs.mapIndexed { i, r -> if (i == 0) r.copy(state = "failure") else r })
                val flip = noPatch.copy(runs = DcCiRunsPatch(null, emptyList(), listOf(later.runs[0]), listOf(-1L)))
                assertEquals(ciPageSnapshot(later, DcCiTab.OVERVIEW, anyFilter, null, null), index.snapshot(query(DcCiTab.OVERVIEW, later), flip))
                // A row it does not hold: Stale, nothing applied.
                val stale = noPatch.copy(runs = DcCiRunsPatch(null, listOf("nope"), emptyList(), emptyList()))
                try { index.snapshot(query(DcCiTab.OVERVIEW, later), stale); throw AssertionError("not stale") } catch (_: DcException.Stale) {}
            }
        },
        // ── ci_run ──
        "ci_run_copy" to { assertEquals("Run #{number}", ciRunCopy("title")) },
        "ci_run_test_id" to { assertEquals("ci-run", ciRunTestId("page")) },
        "ci_run_limits" to {
            assertEquals(20L, ciRunLimits().logMaxLinesPhone)
            assertEquals(8L, ciRunLimits().jobFilterAbove)
        },
        "ci_run_title" to { assertEquals("Run #482", ciRunTitle(482)) },
        "ci_run_status" to { assertEquals(DcCiRunStatus.FAILED, ciRunStatus("failure", listOf(job, passed))) },
        "ci_run_status_tone" to { assertEquals(DcCiTone.INFO, ciRunStatusTone(DcCiRunStatus.RUNNING)) },
        "ci_run_job_status" to { assertEquals(DcCiRunStatus.QUEUED, ciRunJobStatus("queued", null)) },
        "ci_run_job_rows" to {
            val rows = ciRunJobRows(listOf(job, passed), jobNowMs)
            assertEquals(listOf("j1", "j0"), rows.map { it.id })
            assertEquals(DcCheckGlyph.FAILED, rows.first().glyph)
        },
        "ci_run_jobs_caption" to { assertEquals("1 failed · 1 passed", ciRunJobsCaption(listOf(job, passed))) },
        "ci_run_job_summary" to { assertEquals("Failed after 8m 25s on mint", ciRunJobSummary(job, jobNowMs)) },
        "ci_run_chips" to {
            val chips = ciRunChips(ciRun, listOf(job), DcCiPullRequest(number = 213, base = "main"), "Mara Lind", jobNowMs)
            assertEquals("exp/APP-33 → main", chips.first { it.id == "ref" }.label)
            assertEquals("mint", chips.first { it.id == "runner" }.label)
        },
        "ci_run_failure_summary" to {
            assertEquals(DcCiFailureSummary(title = "Failed in build", message = "Error: boom"), ciRunFailureSummary("build", "ok\n##[error]Error: boom\n"))
        },
        "ci_run_default_job" to { assertEquals("j1", ciRunDefaultJob(listOf(passed, job), null)) },
        "ci_run_steps_of" to {
            val steps = ciRunStepsOf("""[{"name":"Checkout","status":"completed","conclusion":"success","startedAt":1,"completedAt":4001},{"bad":1}]""")
            assertEquals(listOf(DcCiStep(name = "Checkout", status = "completed", conclusion = "success", startedAt = 1L, completedAt = 4001L)), steps)
        },
        "ci_run_steps" to {
            val items = ciRunSteps(listOf(DcCiStep(name = "Checkout", status = "completed", conclusion = "success", startedAt = 0L, completedAt = 4000L)), 5000L)
            assertEquals(listOf(DcCiTraceItem(title = "Checkout", status = DcCiTraceStatus.DONE, description = "4s")), items)
        },
        // #EXP-2665: the JobGraph and the LogView's sections.
        "ci_run_job_graph" to {
            val graph = ciRunJobGraph(listOf(DcCiGraphJobInput(passed, "build", emptyList()), DcCiGraphJobInput(job, "test", listOf("build"))), jobNowMs)
            assertEquals(listOf("j0"), graph.first { it.id == "j1" }.needs)
            assertEquals("failed", graph.first { it.id == "j1" }.status)
        },
        "ci_run_log_lines" to { assertEquals(listOf("a", "b"), ciRunLogLines("a\nb\n")) },
        "ci_run_log_sections" to {
            val steps = listOf(DcCiStep(name = "Checkout", status = "completed", conclusion = "success", startedAt = 0L, completedAt = 4000L))
            assertEquals(listOf(DcCiLogSection(status = "passed", duration = "4s"), DcCiLogSection(status = "failed", duration = null)), ciRunLogSections("##[group]Checkout abc\n##[endgroup]\n##[group]Build\n##[error]boom\n", steps, false, 5000L))
        },
        "ci_run_log_view" to { assertEquals(listOf(2L), ciRunLogView("ok\n##[error]boom\n").highlight) },
        // #EXP-2453: the run page's reads in one call (iOS's run page).
        "ci_run_page" to {
            val page = ciRunPage(ciRun, listOf(passed, job), null, "Mara Lind", jobNowMs, null, emptyList(), "ok\n##[error]Error: boom\n")
            assertEquals("j1", page.selected)
            assertEquals(listOf(DcCiRunStatus.PASSED, DcCiRunStatus.FAILED), page.jobStatuses)
            assertEquals("Failed after 8m 25s on mint", page.selectedSummary)
            assertEquals(DcCiFailureSummary(title = "Failed in test (linux)", message = "Error: boom"), page.failureSummary)
        },
        "ci_run_actions" to {
            assertEquals(DcCiRunActions(primary = DcCiPrimary.RERUN_FAILED, fix = true, menu = listOf("rerunAll")), ciRunActions(ciRun))
        },
        "ci_run_fix_prompt" to { assertTrue(ciRunFixPrompt(ciRun, "acme/engine", "test (linux)", "boom").startsWith("CI run #12 (ci) failed on acme/engine")) },
        "ci_run_link" to {
            assertEquals(DcCiRunLink(teamSlug = "acme", runId = "r1", jobId = "j2"), ciRunLink("/t/acme/ci/r1?job=j2"))
            assertNull(ciRunLink("/t/acme/issues"))
        },
        "runner_copy" to { assertTrue(runnerCopy("section").isNotEmpty()) },
        "runner_test_id" to { assertEquals("runner-settings", runnerTestId("section")) },
        "runner_settings" to {
            val settings = runnerSettings("""{"enabled":true,"labels":["gpu"]}""")
            assertTrue(settings.enabled)
            assertEquals(listOf("gpu"), settings.labels)
            assertFalse(runnerSettings(null).enabled)
        },
        "runner_limits" to { assertEquals(16L, runnerLimits().labels) },
        "runner_timeout_options" to { assertTrue(runnerTimeoutOptions().isNotEmpty()) },
        "runner_memory_options" to { assertTrue(runnerMemoryOptions().isNotEmpty()) },
        "runner_normalize_label" to {
            assertEquals("big-disk", runnerNormalizeLabel("  Big-Disk "))
            assertNull(runnerNormalizeLabel("-no"))
        },
        "runner_unsupported" to { assertTrue(runnerUnsupported("desktop", "macos")) },
        "runner_notice" to { assertEquals(DcRunnerNotice.PHONE, runnerNotice("android", listOf("ci-runner"), "desktop", "linux")) },
        "runner_onboarding_label" to { assertTrue(runnerOnboardingLabel().isNotEmpty()) },
        "runner_onboarding_rows" to {
            val rows = runnerOnboardingRows(
                listOf(
                    DcRunnerDevice(id = "d1", label = "mint", kind = "desktop", platform = "linux", caps = listOf("ci-runner"), runnerJson = """{"enabled":true}"""),
                    DcRunnerDevice(id = "d2", label = "phone", kind = "phone", platform = "android", caps = emptyList(), runnerJson = null),
                ),
            )
            assertEquals(listOf(DcRunnerOnboardingRow(deviceId = "d1", title = "mint", notice = null, checked = true, disabled = false)), rows)
        },
        "runner_os_label" to { assertEquals("mac", runnerOsLabel("darwin")) },
        // ── code_view ──
        "code_view_copy" to { assertEquals("Branch or tag", codeViewCopy("ref")) },
        "code_view_events" to { assertTrue(codeViewEvents().contains("code-open")) },
        "code_view_screen" to {
            val input = DcCodeViewInput(
                repo = repo, route = route.copy(kind = DcCodeRouteKind.TREE, path = ""), phone = true, now = now,
                refsJson = null, refMatchesJson = null, folderJson = null, lastCommitsJson = null, readmeJson = null, blobJson = null,
                blameJson = null, filesJson = null, expanded = emptyList(), query = "", commitCount = null, pending = listOf("refs"),
            )
            val screen = codeViewScreen(input)
            assertEquals("acme/engine", screen.title)
            assertTrue(screen.tabs)
            assertNotNull(Json.parseToJsonElement(screen.treeJson).jsonObject["component"])
        },
        "code_commits_tree" to {
            val tree = codeCommitsTree(
                DcCodeCommitsInput(
                    repo = repo, refName = "main", path = "", phone = false, utcOffsetMinutes = 60, refsJson = null, refMatchesJson = null,
                    logJson = """{"commits":[$commit],"next":null}""", loadingMore = false, pending = emptyList(),
                ),
            )
            assertEquals("commits", Json.parseToJsonElement(tree).jsonObject["id"]?.jsonPrimitive?.content)
        },
        "code_rank_goto_paths" to { assertEquals(listOf("src/main.rs"), codeRankGotoPaths(listOf("docs/main.md", "src/main.rs"), "main.rs")) },
        "code_base_name" to { assertEquals("README.md", codeBaseName("docs/README.md")) },
        "code_parent_path" to { assertEquals("docs", codeParentPath("docs/README.md")) },
        "code_splat_candidates" to { assertEquals(listOf("a/b", "a"), codeSplatCandidates("a/b")) },
        "code_parse_splat" to { assertEquals(DcCodeSplat(refName = "release/0.4", path = "src"), codeParseSplat("release/0.4/src", listOf("release/0.4"))) },
        "code_href" to { assertEquals("tree/main/src/pack", codeHref("tree", "main", "src/pack", null)) },
        "code_format_bytes" to { assertEquals("612 B", codeFormatBytes(612.0)) },
        "code_group_thousands" to { assertEquals("12,345", codeGroupThousands(12345)) },
        "code_loc" to { assertEquals(2L, codeLoc("a\n\n b\n")) },
        "code_short_age" to { assertTrue(codeShortAge("2026-11-26T10:30:00.000Z", now).isNotEmpty()) },
        "code_is_markdown_path" to { assertTrue(codeIsMarkdownPath("docs/README.md")) },
        "code_short_sha" to { assertEquals("8f3c2a9", codeShortSha("8f3c2a9d1e7b")) },
        "code_commit_author" to { assertEquals("Mara Lind", codeCommitAuthor(commit)) },
        "code_blob_info" to {
            val blob = """{"commit":"c","path":"README.md","sha":"s","size":467,"rawUrl":"","downloadUrl":"","kind":"text","text":"a\n","lines":1}"""
            assertTrue(codeBlobInfo(blob).contains("467 B"))
        },
        "code_commit_days" to {
            val days = codeCommitDays("[$commit]", 60)
            assertEquals(1, days.size)
            assertEquals("Fix the café", Json.parseToJsonElement(days.first().commitsJson.first()).jsonObject["message"]?.jsonPrimitive?.content)
        },
        "code_has_commits" to {
            assertEquals(false, codeHasCommits("""{"refs":[]}"""))
            assertNull(codeHasCommits(null))
        },
        "code_tree_items" to {
            val items = Json.parseToJsonElement(codeTreeItems(listOf("src/a.rs", "README.md"), listOf("src"))).jsonArray
            assertEquals("src", items.first().jsonObject["id"]?.jsonPrimitive?.content)
        },
        "code_tree_open" to { assertEquals(listOf("docs", "x"), codeTreeOpen(route, listOf("x"))) },
        "code_file_modes" to {
            val modes = codeFileModes(route)
            assertEquals(listOf("preview", "code", "blame"), modes.items.map { it.value })
            assertEquals("preview", modes.value)
        },
        "code_splat_max_candidates" to { assertEquals(16L, codeSplatMaxCandidates()) },
        // ── diff ──
        "diff_line_max" to { assertEquals(Int.MAX_VALUE, diffLineMax()) },
        "diff_parse" to {
            val parsed = diffParse(unified)
            assertEquals("src/café.rs", parsed.files.single().path)
            assertEquals(2, parsed.files.single().additions)
        },
        // #EXP-2453: the same parse as one byte payload (iOS's diff screen).
        "diff_parse_compact" to {
            val bytes = diffParseCompact(unified)
            val path = "src/café.rs".toByteArray()
            val head = java.nio.ByteBuffer.wrap(bytes).order(java.nio.ByteOrder.LITTLE_ENDIAN)
            assertEquals(-1, head.getInt())
            assertEquals(1, head.getInt())
            assertEquals(path.size, head.getInt())
            assertEquals(path.toList(), bytes.copyOfRange(12, 12 + path.size).toList())
        },
        "diff_parse_patch" to { assertEquals(listOf(DcDiffLineKind.CONTEXT, DcDiffLineKind.DEL, DcDiffLineKind.ADD, DcDiffLineKind.ADD), file.hunks.single().lines.map { it.kind }) },
        "diff_from_pull_file" to {
            val pulled = diffFromPullFile("b.rs", "a.rs", "renamed", 3, 1, null)
            assertEquals(DcDiffStatus.RENAMED, pulled.status)
            assertEquals("a.rs", pulled.previousPath)
            assertEquals(3, pulled.additions)
        },
        "diff_totals" to { assertEquals(DcDiffTotals(files = 2, additions = 4, deletions = 2), diffTotals(listOf(file, file))) },
        "diff_merge_files_by_path" to { assertEquals(2, diffMergeFilesByPath(listOf(file, file)).single().hunks.size) },
        "diff_unchanged_before" to { assertEquals(0, diffUnchangedBefore(file.hunks.single())) },
        "diff_unchanged_between" to {
            val later = file.hunks.single().copy(newStart = 10)
            assertEquals(6, diffUnchangedBetween(file.hunks.single(), later))
        },
        "diff_unchanged_label" to { assertEquals("1 unchanged line", diffUnchangedLabel(1)) },
        "diff_additions_label" to { assertEquals("+12", diffAdditionsLabel(12)) },
        "diff_deletions_label" to { assertEquals("−3", diffDeletionsLabel(3)) },
        "diff_summary_label" to { assertEquals("1 file +2 −1", diffSummaryLabel(1, 2, 1)) },
        "diff_render" to { assertTrue(diffRender(diffParse(unified)).isNotEmpty()) },
        // #EXP-2453: the same tree over bytes (iOS's file sheet).
        "diff_file_tree_compact" to {
            val path = file.path.toByteArray()
            val input = java.nio.ByteBuffer.allocate(16 + path.size).order(java.nio.ByteOrder.LITTLE_ENDIAN)
                .putInt(1).putInt(path.size).put(path).putInt(file.additions).putInt(file.deletions).array()
            val out = java.nio.ByteBuffer.wrap(diffFileTreeCompact(input, "")).order(java.nio.ByteOrder.LITTLE_ENDIAN)
            assertEquals(1, out.getInt())
            assertEquals(0.toByte(), out.get())
        },
        "diff_file_tree" to {
            val tree = diffFileTree(listOf(file), "")
            assertEquals(DcDiffTreeKind.DIR, tree.single().kind)
            assertEquals(0L, tree.single().children.single().index)
        },
        "diff_render_tree" to { assertTrue(diffRenderTree(diffFileTree(listOf(file), "")).isNotEmpty()) },
        // ── issue_index (#EXP-2562) ──
        "issue_index_new" to { withIssueIndex { assertTrue(it != 0L) } },
        "issue_index_drop" to {
            val handle = issueIndexNew()
            assertTrue(issueIndexDrop(handle))
            assertFalse(issueIndexDrop(handle))
        },
        "issue_index_apply" to { withIssueIndex { h -> assertEquals(2L, issueIndexApply(h, issuesPatch)) } },
        "issue_index_rank" to {
            withIssueIndex { h ->
                issueIndexApply(h, issuesPatch)
                assertEquals(listOf(7, 3), issueIndexRank(h, DcIssueRankQuery("café", 0, emptyList(), nowMs)))
                assertEquals(listOf(3), issueIndexRank(h, DcIssueRankQuery("by:ann", 30, emptyList(), nowMs)))
                assertEquals(listOf(7), issueIndexRank(h, DcIssueRankQuery("", 30, listOf("i1"), nowMs)))
            }
        },
        // ── session_index (#EXP-2547) ──
        "session_index_new" to { withIndex { assertTrue(it != 0L) } },
        "session_index_drop" to {
            val handle = sessionIndexNew()
            assertTrue(sessionIndexDrop(handle))
            assertFalse(sessionIndexDrop(handle))
        },
        "session_index_apply" to { withIndex { h -> assertEquals(1L, sessionIndexApply(h, chatsPatch)) } },
        "session_index_chats" to {
            withIndex { h ->
                sessionIndexApply(h, chatsPatch)
                val list = sessionIndexChats(h, DcChatsQuery(DcChatListView.LIST, nowMs, 0, 0L))
                val row = list.fresh.single()
                assertEquals(listOf(-1), list.keep)
                assertEquals("Fix the café", row.title)
                assertEquals(DcChatPreviewKind.AGENT, row.previewKind)
                assertEquals("Done ü ✓", row.previewText)
                assertEquals("10:00", row.time)
                assertEquals(1L, row.unreadCount)
                // The same minute again: the row is kept, nothing crosses.
                val again = sessionIndexChats(h, DcChatsQuery(DcChatListView.LIST, nowMs, 0, list.generation))
                assertEquals(listOf(0), again.keep)
                assertTrue(again.fresh.isEmpty())
            }
        },
        "session_index_badges" to {
            withIndex { h ->
                sessionIndexApply(h, chatsPatch)
                val badges = sessionIndexBadges(h, nowMs)
                assertEquals(1L, badges.chats.count)
                assertEquals(listOf(DcRowBadge("s1", 1L, false)), badges.rows)
            }
        },
    )

    // #EXP-2547: the session index (one root, its digest, the viewer's read).
    private val chatRoot = DcChatSession(
        id = "s1", teamId = "t1", parentId = null, rootId = "s1", userId = "u1", status = "idle", busy = false, needsInput = false,
        blocked = null, title = "Fix the café", deviceId = "dev-1", agentId = null, appId = null,
        createdAt = "2026-11-28T09:00:00.000Z", updatedAt = "2026-11-28T10:00:00.000Z", watching = emptyList(),
    )
    private val chatDigest = """{"preview":{"id":"m1","authorKind":"agent","body":"Done **ü** ✓","createdAt":"2026-11-28T10:00:00.000Z"},"agentTimes":["2026-11-28T10:00:00.000Z"]}"""
    private val chatsPatch = DcSessionIndexPatch(
        viewer = DcViewer("u1"),
        sessions = DcChatSessionsPatch(true, listOf(chatRoot), emptyList()),
        links = null,
        issues = null,
        reads = DcSessionReadsPatch(true, listOf(DcSessionRead("s1", "2026-11-28T09:30:00.000Z", null)), emptyList()),
        pullRequests = null,
        digests = DcChatDigestsPatch(true, listOf(DcChatDigest("s1", chatDigest)), emptyList()),
        members = null,
        devices = null,
    )
    // #EXP-2562: the issue index (two issues; tags 3 and 7).
    private val issuesPatch = DcSearchIssuesPatch(
        reset = true,
        rows = listOf(
            DcSearchIssue(3, "i1", "EXP-1", "Theme", "The café menu ü", "2026-11-01T10:00:00.000Z", null, "done", "Done", "Ann Lee", "ann@x.at", null),
            DcSearchIssue(7, "i2", "EXP-2", "Café thumbnails", null, "2026-11-02T10:00:00.000Z", null, "backlog", "Backlog", null, null, "Coder"),
        ),
        removed = emptyList(),
    )
    private fun <T> withIssueIndex(body: (Long) -> T): T {
        val handle = issueIndexNew()
        try {
            return body(handle)
        } finally {
            issueIndexDrop(handle)
        }
    }

    private fun <T> withIndex(body: (Long) -> T): T {
        val handle = sessionIndexNew()
        try {
            return body(handle)
        } finally {
            sessionIndexDrop(handle)
        }
    }

    private fun exports(): List<String> {
        val path = System.getProperty("exponential.domain.exports") ?: error("exponential.domain.exports is unset (app/build.gradle.kts)")
        return Json.parseToJsonElement(File(path).readText()).jsonObject["functions"]!!.jsonArray.map { it.jsonPrimitive.content }
    }

    @Test
    fun everyExportHasASmokeCase() {
        val exports = exports()
        assertEquals("exports without a smoke case", emptyList<String>(), exports.filter { it !in smokes })
        assertEquals("smoke cases for no export", emptyList<String>(), smokes.keys.filter { it !in exports })
    }

    @Test
    fun everyExportAnswersThroughTheBinding() {
        val failures = smokes.mapNotNull { (name, smoke) ->
            runCatching(smoke).exceptionOrNull()?.let { "$name: $it" }
        }
        assertEquals(emptyList<String>(), failures)
    }

    /**
     * #EXP-2500: the cases above call through `DcFast` (the app's transport);
     * the same answers come back through UniFFI's own functions, including
     * Unicode, an answer larger than the thread's first frame, and an argument
     * larger than it.
     */
    @Test
    fun theFastTransportAnswersAsUniffi() {
        val names = List(3000) { "server ü $it ✓" }
        assertEquals(at.exponential.domain.ffi.agentMcpServersValue(names), agentMcpServersValue(names))
        assertEquals(at.exponential.domain.ffi.ciPageScenario(), ciPageScenario())
        assertEquals(at.exponential.domain.ffi.agentSettingsSpec(), agentSettingsSpec())
        assertEquals(at.exponential.domain.ffi.diffParsePatch("src/café.rs", DcDiffStatus.MODIFIED, patch), file)
        assertTrue(DcFastCall.INITIAL < names.sumOf { it.length })
    }

    @Test
    fun aMalformedArgumentIsAnErrorNotACrash() {
        val error = runCatching { codeCommitAuthor("{") }.exceptionOrNull()
        assertTrue("$error", error is DcException.Json)
    }
}
