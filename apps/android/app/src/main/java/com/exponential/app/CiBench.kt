package com.exponential.app

import android.util.Log
import com.exponential.app.domain.CiPage
import com.exponential.app.domain.CiPageView
import com.exponential.app.domain.perfTrace
import java.time.Instant
import java.time.ZoneOffset
import java.time.format.DateTimeFormatter

// #EXP-2452 perf rig (NOT committed): the CI page's recompute over a seeded
// input, the same body CiPageScreen runs, timed in a release (R8) build.
object CiBench {
    private val iso = DateTimeFormatter.ofPattern("yyyy-MM-dd'T'HH:mm:ss.SSS'Z'").withZone(ZoneOffset.UTC)
    private val base = Instant.parse("2026-12-04T12:00:00.123Z").toEpochMilli()
    private fun at(ms: Long) = iso.format(Instant.ofEpochMilli(ms))

    fun input(k: Int): CiPage.Input {
        val repos = (0 until 3).map { CiPage.Repo("repo-$it", "acme/repo-$it", "main") }
        val nPr = 20 * k
        val prStates = listOf("testing", "queued", "checks", "failing", "conflict", "merged", "held", "open")
        val prs = (0 until nPr).map { i ->
            val ms = prStates[i % prStates.size]
            CiPage.Pr(
                id = "pr-$i", number = 100 + i, title = "Pull request number $i with a title", repositoryId = repos[i % 3].id,
                rootSessionId = "s-$i", base = "main", state = if (ms == "merged") "merged" else "open", mergeState = ms,
                mergeWait = if (ms == "checks") "checks" else null, mergeHold = if (ms == "held") "bounces" else null, mergeNow = i % 11 == 0,
                mergeAttempts = i % 3, mergePosition = if (ms == "queued") i else null, mergeTrainId = if (ms == "testing") "train-${i % 3}" else null,
            )
        }
        val sessions = (0 until nPr).map { CiPage.Session("s-$it", "u-${it % 5}") }
        val users = (0 until 5).map { CiPage.User("u-$it", "Person $it", null) }
        val triggers = listOf("pull_request", "push", "merge_train", "tag", "schedule")
        val nRuns = 50 * k
        val runs = (0 until nRuns).map { i ->
            val created = base - i * 20 * 60_000L
            val pending = i < 3 * k
            val trigger = triggers[i % triggers.size]
            CiPage.Run(
                id = "run-$i", repositoryId = repos[i % 3].id, number = 1000 + i, name = "gate", sha = "%040x".format(i.toLong() * 7919),
                ref = if (trigger == "pull_request") "exp/APP-$i" else "main", trigger = trigger,
                state = if (pending) "pending" else if (i % 7 == 0) "failure" else "success",
                pullRequestId = if (trigger == "pull_request") "pr-${i % nPr}" else null, createdByUserId = "u-${i % 5}",
                provider = if (i % 2 == 0) "exponential" else "github", startedAt = at(created), completedAt = if (pending) null else at(created + 5 * 60_000L),
                createdAt = at(created), title = "Run $i: make the thing faster", mergeTrainId = if (trigger == "merge_train") "train-${i % 3}" else null,
            )
        }
        val jobs = runs.flatMap { r ->
            (0 until 4).map { j ->
                val pending = r.state == "pending"
                CiPage.Job(
                    id = "${r.id}-j$j", runId = r.id, check = "check $j", status = if (pending) (if (j == 0) "in_progress" else "queued") else "completed",
                    conclusion = if (pending) null else if (r.state == "failure" && j == 1) "failure" else "success",
                    runsOn = listOf("linux"), runnerDeviceId = if (pending && j == 0) "dev-0" else null, provider = r.provider,
                )
            }
        }
        val runners = (0 until 4 * k).map { CiPage.Runner("dev-$it", "runner $it", "linux", listOf("GPU"), 2, at(base - it * 30_000L)) }
        val trains = (0 until 3 * k).map { i ->
            CiPage.Train(
                id = "train-$i", repositoryId = repos[i % 3].id, base = "main", baseSha = null, units = listOf(listOf("pr-${i % nPr}")),
                state = if (i == 0) "testing" else "landed", attempt = 0, bisectOf = null, pending = emptyList(), untested = false, testedSha = null,
                createdAt = at(base - i * 3_600_000L), finishedAt = if (i == 0) null else at(base - i * 3_600_000L + 600_000L),
            )
        }
        val kinds = listOf("landed", "failing", "conflict", "held", "merge_now")
        val events = (0 until 20 * k).map { i ->
            CiPage.TrainEvent(
                id = "e-$i", repositoryId = repos[i % 3].id, pullRequestId = "pr-${i % nPr}", mergeTrainId = "train-${i % (3 * k)}", kind = kinds[i % kinds.size],
                base = "main", attempt = i % 3, reason = null, checks = listOf("test (linux)"), ciJobId = null, jobUrl = null, files = emptyList(), sha = null,
                byUserId = null, createdAt = at(base - i * 1_800_000L),
            )
        }
        return CiPage.Input(runs, jobs, repos, prs, sessions, runners, users, trains, events, "u-0", at(base), 60)
    }

    private fun stats(xs: List<Double>): String {
        val s = xs.sorted()
        fun q(p: Double) = s[((s.size - 1) * p).let { Math.round(it).toInt() }]
        return "median=%.2f p95=%.2f min=%.2f n=%d".format(q(0.5), q(0.95), s.first(), s.size)
    }

    fun run() {
        Thread.sleep(8_000) // past the cold start
        val warm = 15
        val n = 40
        for (k in listOf(1, 5)) {
            val input = input(k)
            for (variant in CiBenchVariant.variants()) {
                for (tab in listOf("overview", "train", "runners")) {
                    val state = CiPageView.State(tab = tab, filter = CiPage.RunFilter(), kind = "all", phone = true)
                    for (scenario in listOf("tick", "sync")) {
                        val recompute = variant.second()
                        val times = ArrayList<Double>()
                        for (i in 0 until warm + n) {
                            val now = at(base + (i + 1) * 1_000L)
                            val next = if (scenario == "tick") {
                                input.copy(now = now)
                            } else {
                                // One job row changes (a sync delivers a new list).
                                val flip = input.jobs.mapIndexed { j, job -> if (j == 0 && i % 2 == 0) job.copy(status = "completed", conclusion = "success") else job }
                                input.copy(jobs = flip, now = now)
                            }
                            val t0 = System.nanoTime()
                            perfTrace("CiPage.recompute") { recompute(next, state) }
                            val dt = (System.nanoTime() - t0) / 1e6
                            if (i >= warm) times += dt
                        }
                        Log.i("CiBench", "RESULT size=${50 * k}runs/${input.jobs.size}jobs variant=${variant.first} tab=$tab scenario=$scenario ${stats(times)}")
                    }
                }
            }
        }
        Log.i("CiBench", "DONE")
    }
}
