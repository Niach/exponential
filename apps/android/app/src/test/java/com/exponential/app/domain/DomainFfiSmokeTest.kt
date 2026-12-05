package com.exponential.app.domain

import at.exponential.domain.ffi.*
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
    private val noPatch = DcCiPagePatch(null, null, null, null, null, null, null, null, null, null)

    private val smokes: Map<String, () -> Unit> = linkedMapOf(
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
        "runner_recent_jobs" to {
            val jobs = listOf(
                DcRunnerJob(id = "j", runnerDeviceId = "d1", check = "build", runNumber = 7, repo = "engine", status = "completed",
                    conclusion = "success", startedAt = "2026-11-13T10:00:00.000Z", completedAt = "2026-11-13T10:01:00.000Z"),
            )
            assertEquals(listOf("j"), runnerRecentJobs("d1", jobs, jobNowMs).map { it.id })
        },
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
    )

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

    @Test
    fun aMalformedArgumentIsAnErrorNotACrash() {
        val error = runCatching { codeCommitAuthor("{") }.exceptionOrNull()
        assertTrue("$error", error is DcException.Json)
    }
}
