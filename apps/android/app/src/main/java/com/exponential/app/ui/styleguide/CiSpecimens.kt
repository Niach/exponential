package com.exponential.app.ui.styleguide

import androidx.compose.foundation.layout.Box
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
// device's CI runner section over runner-settings.json `specimen`
// as a phone draws it (shot sg_runner-settings).

const val CiRunSpecimenTestId = "ci-run-specimen"
const val RunnerSettingsSpecimenTestId = "runner-settings-specimen"

/** ci-run.json `specimen`: run #12 of `ci` on mint, `test (linux)` selected.
 *  A job row drills into its log (#EXP-2665: ONE LogView), Back returns;
 *  [openJob] = drilled into the selected job. */
@Composable
fun CiRunSpecimenScreen(openJob: Boolean = false) {
    var selected by remember { mutableStateOf(CiRun.SPECIMEN_SELECTED) }
    var jobOpen by remember { mutableStateOf(openJob) }
    AppBackground {
        Box(Modifier.fillMaxSize().testTag(CiRunSpecimenTestId)) {
            CiRunPage(
                run = CiRun.SPECIMEN_RUN,
                jobs = CiRun.SPECIMEN_JOBS,
                selectedJobId = selected,
                log = if (selected == CiRun.SPECIMEN_SELECTED) CiRun.SPECIMEN_LOG else null,
                nowMs = WireTimestamps.parseEpochMs(CiRun.SPECIMEN_NOW) ?: 0L,
                busy = null,
                jobOpen = jobOpen,
                onSelectJob = { selected = it; jobOpen = true },
                onRerunFailed = {},
                onCancel = {},
                onBack = { jobOpen = false },
                repository = CiRun.SPECIMEN_REPOSITORY,
                pullRequest = CiRun.SPECIMEN_PULL_REQUEST,
                author = CiRun.SPECIMEN_AUTHOR,
            )
        }
    }
}

const val CiPageSpecimenTestId = "ci-page-specimen"

/** #EXP-2172 (ci-page.json `scenario`, shot sg_ci): THE CI page as a phone
 *  draws it: #EXP-2665 the runs list; its pickers work in place. */
@Composable
fun CiPageSpecimenScreen() {
    var state by remember { mutableStateOf(CiPageView.State()) }
    AppBackground {
        Box(Modifier.fillMaxSize().testTag(CiPageSpecimenTestId)) {
            CiPageContent(
                input = CiPageSpecimen.INPUT,
                state = state,
                onBack = null,
                onEvent = { name, _, payload ->
                    val value = (payload?.get("value") as? JsonPrimitive)?.contentOrNull
                    CiPageView.filterAfter(state.filter, name, value)?.let { state = state.copy(filter = it) }
                },
            )
        }
    }
}

/** runner-settings.json `specimen`: mint's enabled runner, owner viewing. */
@Composable
fun RunnerSettingsSpecimenScreen() {
    var settings by remember { mutableStateOf(RunnerSettings.SPECIMEN_SETTINGS) }
    AppBackground {
        Box(
            Modifier
                .fillMaxSize()
                .statusBarsPadding()
                .verticalScroll(rememberScrollState())
                .padding(16.dp)
                .testTag(RunnerSettingsSpecimenTestId),
        ) {
            Column(verticalArrangement = Arrangement.spacedBy(24.dp)) {
                RunnerSettingsView(
                    caps = RunnerSettings.SPECIMEN_CAPS,
                    kind = RunnerSettings.SPECIMEN_KIND,
                    platform = RunnerSettings.SPECIMEN_PLATFORM,
                    settings = settings,
                    owner = true,
                    onChange = { settings = it },
                )
                // #EXP-2816 (`specimen.unsupported`): the desktop app on
                // Windows, its runner off = the one muted line.
                RunnerSettingsView(
                    caps = RunnerSettings.SPECIMEN_CAPS,
                    kind = RunnerSettings.SPECIMEN_UNSUPPORTED_KIND,
                    platform = RunnerSettings.SPECIMEN_UNSUPPORTED_PLATFORM,
                    settings = RunnerSettings.DEFAULTS,
                    owner = true,
                    onChange = {},
                )
            }
        }
    }
}

const val RepoRunsSpecimenTestId = "repo-runs-specimen"
const val RepoCiSpecimenTestId = "repo-ci-specimen"

/** #EXP-1617 / #EXP-2169 (ci-page-view.json `runsCases` with a
 *  `repositoryId`, shot sg_repo-runs): the repo page's Runs tab = #EXP-2665
 *  THE CI page's runs list of `acme/engine` over ci-page.json `scenario`, as
 *  a phone draws it (its pickers work in place). #EXP-2425: inside the repo
 *  page's own frame (RepoPageScreen): the PageHeader (back + the repo's full
 *  name) and the repo tab strip on Runs, like iOS and web-mobile. */
@Composable
fun RepoRunsSpecimenScreen() {
    var filter by remember { mutableStateOf(CiPage.RunsFilter()) }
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
                com.exponential.app.ui.repo.RepoTabsBar(selected = RepoPage.TAB_RUNS) {}
                RepoRunsTab(CiPageSpecimen.INPUT, repo.id, filter) { name, _, payload ->
                    val value = (payload?.get("value") as? JsonPrimitive)?.contentOrNull
                    CiPageView.filterAfter(filter, name, value)?.let { filter = it }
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
                // #EXP-2724: the server's checks, as it folds them.
                checks = RepoCi.requiredSuggestions(RepoCi.SPECIMEN_RUNS, RepoCi.SPECIMEN_JOBS, emptyList()),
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
