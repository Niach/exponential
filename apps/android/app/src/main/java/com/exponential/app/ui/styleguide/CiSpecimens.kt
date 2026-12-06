package com.exponential.app.ui.styleguide

import androidx.compose.foundation.layout.Box
import com.exponential.app.ui.components.GlassSegmentedControl
import com.exponential.app.ui.components.PinnedScaffold
import com.exponential.app.ui.components.PageHeader
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.unit.dp
import com.exponential.app.data.api.RepoCiConfig
import com.exponential.app.data.api.RepoCiSecret
import com.exponential.app.data.api.RepoCiSettings
import com.exponential.app.data.api.RepoSync
import com.exponential.app.ui.repo.RepoSyncSection
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import com.exponential.app.domain.CiPage
import com.exponential.app.domain.CiPageSpecimen
import com.exponential.app.domain.CiPageView
import com.exponential.app.domain.CiRun
import com.exponential.app.domain.RepoCi
import com.exponential.app.domain.RepoPage
import com.exponential.app.domain.RunnerSettings
import com.exponential.app.domain.WireTimestamps
import com.exponential.app.ui.ci.CiPageContent
import com.exponential.app.ui.ci.CiRunPage
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.contentOrNull
import com.exponential.app.ui.ci.RunnerSettingsView
import com.exponential.app.ui.repo.RepoCiSection
import com.exponential.app.ui.repo.RepoRunsTab
import com.exponential.app.ui.theme.AppBackground

// #EXP-1617 / #EXP-1804: the CI specimens the styleguide lane shoots
// (no server), the same genUI trees web's `?dev=ci-run` / `?dev=runner-settings`
// paint: THE run page over ci-run.json `specimen` (shot sg_ci-run) and the
// device's CI runner section over runner-settings.json `specimen` +
// recentJobs[0] as a phone draws it (shot sg_runner-settings).

const val CiRunSpecimenTestId = "ci-run-specimen"
const val RunnerSettingsSpecimenTestId = "runner-settings-specimen"

/** ci-run.json `specimen`: run #12 of `ci` on mint, `test (linux)` selected. */
@Composable
fun CiRunSpecimenScreen() {
    var selected by remember { mutableStateOf(CiRun.SPECIMEN_SELECTED) }
    AppBackground {
        Box(Modifier.fillMaxSize().testTag(CiRunSpecimenTestId)) {
            CiRunPage(
                run = CiRun.SPECIMEN_RUN,
                jobs = CiRun.SPECIMEN_JOBS,
                selectedJobId = selected,
                log = if (selected == CiRun.SPECIMEN_SELECTED) CiRun.SPECIMEN_LOG else null,
                nowMs = WireTimestamps.parseEpochMs(CiRun.SPECIMEN_NOW) ?: 0L,
                busy = null,
                onSelectJob = { selected = it },
                onRerunFailed = {},
                onCancel = {},
                onBack = {},
                repository = CiRun.SPECIMEN_REPOSITORY,
                pullRequest = CiRun.SPECIMEN_PULL_REQUEST,
                author = CiRun.SPECIMEN_AUTHOR,
            )
        }
    }
}

const val CiPageSpecimenTestId = "ci-page-specimen"

/** #EXP-2172 (ci-page.json `scenario`, shot sg_ci): THE CI page as a phone
 *  draws it, on [tab] (#EXP-2247: the Overview first); the tabs and
 *  filters work in place. */
@Composable
fun CiPageSpecimenScreen(tab: String = CiPage.TAB_ORDER.first()) {
    var state by remember { mutableStateOf(CiPageView.State(tab = tab)) }
    AppBackground {
        Box(Modifier.fillMaxSize().testTag(CiPageSpecimenTestId)) {
            CiPageContent(
                input = CiPageSpecimen.INPUT,
                state = state,
                onBack = null,
                onEvent = { name, _, payload ->
                    val value = (payload?.get("value") as? JsonPrimitive)?.contentOrNull
                    val pick = value?.takeIf { it != "all" }
                    state = when (name) {
                        CiPageView.Events.TAB -> if (value != null) state.copy(tab = value) else state
                        CiPageView.Events.RUNNERS -> state.copy(tab = "runners")
                        CiPageView.Events.KIND -> if (value != null) state.copy(kind = value) else state
                        CiPageView.Events.STATUS -> if (value != null) state.copy(filter = state.filter.copy(status = value)) else state
                        CiPageView.Events.REPOSITORY -> state.copy(filter = state.filter.copy(repositoryId = pick))
                        else -> state
                    }
                },
            )
        }
    }
}

/** runner-settings.json `specimen`: mint's enabled runner, owner viewing. */
@Composable
fun RunnerSettingsSpecimenScreen() {
    var settings by remember { mutableStateOf(RunnerSettings.SPECIMEN_SETTINGS) }
    val now = WireTimestamps.parseEpochMs(RunnerSettings.SPECIMEN_NOW) ?: 0L
    val recent = remember { RunnerSettings.recentJobs(RunnerSettings.SPECIMEN_DEVICE_ID, RunnerSettings.SPECIMEN_JOBS, now) }
    AppBackground {
        Box(
            Modifier
                .fillMaxSize()
                .statusBarsPadding()
                .verticalScroll(rememberScrollState())
                .padding(16.dp)
                .testTag(RunnerSettingsSpecimenTestId),
        ) {
            RunnerSettingsView(
                caps = RunnerSettings.SPECIMEN_CAPS,
                kind = RunnerSettings.SPECIMEN_KIND,
                platform = RunnerSettings.SPECIMEN_PLATFORM,
                settings = settings,
                owner = true,
                recent = recent,
                onChange = { settings = it },
            )
        }
    }
}

const val RepoRunsSpecimenTestId = "repo-runs-specimen"
const val RepoCiSpecimenTestId = "repo-ci-specimen"

/** #EXP-1617 / #EXP-2169 (ci-page-view.json `repositoryId` cases, shot
 *  sg_repo-runs): the repo page's Runs tab = #EXP-2247 THE CI page's
 *  Overview · Merge queue of `acme/engine` over ci-page.json `scenario`, as
 *  a phone draws it (its switch works in place). #EXP-2425: inside the repo
 *  page's own frame (RepoPageScreen): the PageHeader (back + the repo's full
 *  name) and the repo tab strip on Runs, like iOS and web-mobile. */
@Composable
fun RepoRunsSpecimenScreen() {
    var tab by remember { mutableStateOf(CiPageView.REPO_TABS.first()) }
    val repo = CiPageSpecimen.INPUT.repos.first { it.id == "repo-engine" }
    AppBackground {
        PinnedScaffold(
            topBar = {
                PageHeader(title = repo.fullName, onBack = {}, modifier = Modifier.statusBarsPadding())
            },
        ) { padding ->
            Column(
                Modifier
                    .padding(padding)
                    .fillMaxSize()
                    .verticalScroll(rememberScrollState())
                    .padding(16.dp)
                    .testTag(RepoRunsSpecimenTestId),
                verticalArrangement = Arrangement.spacedBy(16.dp),
            ) {
                Box(Modifier.fillMaxWidth().horizontalScroll(rememberScrollState())) {
                    GlassSegmentedControl(
                        options = RepoPage.TABS.map { it.id },
                        selected = RepoPage.TAB_RUNS,
                        label = { id -> RepoPage.TABS.firstOrNull { it.id == id }?.label ?: id },
                        onSelect = {},
                        testTag = { id -> "repo-tab-$id" },
                        hug = true,
                    )
                }
                RepoRunsTab(CiPageSpecimen.INPUT, repo.id, tab) { name, _, payload ->
                    val value = (payload?.get("value") as? JsonPrimitive)?.contentOrNull
                    if (name == CiPageView.Events.TAB && value in CiPageView.REPO_TABS) tab = value!!
                }
            }
        }
    }
}

/** #EXP-1617 (repo-ci.json, shot sg_repo-ci): the Settings tab's CI section
 *  of a GitHub repo over the same runs, a manager viewing (required `build`,
 *  two secrets, Report to GitHub on). #EXP-2176: the Settings tab's sync
 *  section above it, a mirror that last synced 2h ago and then failed (every
 *  row + the error Alert). */
@Composable
fun RepoCiSpecimenScreen() {
    var ci by remember {
        mutableStateOf(
            RepoCiSettings(
                config = RepoCiConfig(requiredChecks = RepoCi.SPECIMEN_REQUIRED, githubStatuses = true, actionsRunners = false),
                secrets = RepoCi.SPECIMEN_SECRETS.map { (name, at) -> RepoCiSecret(name, at) },
            ),
        )
    }
    var sync by remember {
        mutableStateOf(
            RepoSync(
                mode = RepoPage.SYNC_MIRROR,
                url = "https://github.com/acme/engine",
                lastSyncedAt = java.time.Instant.now().minusSeconds(2 * 3600).toString(),
                lastError = "! [remote rejected] main -> main (protected branch hook declined)",
            ),
        )
    }
    AppBackground {
        Column(
            Modifier
                .fillMaxSize()
                .statusBarsPadding()
                .verticalScroll(rememberScrollState())
                .padding(16.dp)
                .testTag(RepoCiSpecimenTestId),
            verticalArrangement = Arrangement.spacedBy(24.dp),
        ) {
            RepoSyncSection(sync = sync, isOwner = true, busy = false, empty = false, onSetSync = { mode, url, _ ->
                sync = sync.copy(mode = mode, url = url)
            })
            RepoCiSection(
                provider = RepoPage.PROVIDER_GITHUB,
                runs = RepoCi.SPECIMEN_RUNS,
                jobs = RepoCi.SPECIMEN_JOBS,
                ci = ci,
                canManage = true,
                onSetRequired = { ci = ci.copy(config = ci.config.copy(requiredChecks = it)) },
                onSetSwitch = { switch, on ->
                    ci = ci.copy(
                        config = when (switch) {
                            RepoCi.Switch.GithubStatuses -> ci.config.copy(githubStatuses = on)
                            RepoCi.Switch.ActionsRunners -> ci.config.copy(actionsRunners = on)
                            RepoCi.Switch.PullRequestSecrets -> ci.config.copy(pullRequestSecrets = on)
                        },
                    )
                },
                onSaveSecret = { _, _, done -> done(true) },
                onDeleteSecret = {},
            )
        }
    }
}
