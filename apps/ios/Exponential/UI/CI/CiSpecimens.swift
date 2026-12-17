import ExpCore
import ExpUI
import SwiftUI

// #EXP-1804 (`sg_ci-run`, `sg_runner-settings`): the fixtures' `specimen`s
// drawn by the real views over fixture data (Android `CiSpecimens`, web
// `?dev=ci-run` / `?dev=runner-settings`). Capture only.

/// ci-run.json `specimen`: run #12 of `ci` on mint, `test (linux)` failed
/// and selected.
struct CiRunSpecimens: View {
    /// #EXP-2172: the same run as a GitHub Actions run of acme/mobile whose
    /// installation accepted Actions: write (capture only).
    var github = false
    /// #EXP-2214: a red merge queue run (its batch, What happened, Open log).
    var queue = false
    /// #EXP-2665: a phone drilled into the selected job (its LogView).
    var jobOpen = false

    private var model: CiRunView.Model {
        if queue { return CiRunView.queueSpecimenModel }
        guard github else { return CiRunView.specimenModel }
        let r = CiRun.specimenRun
        let run = CiRun.Run(
            id: "g1207", number: 1207, name: "build-ios", state: r.state, error: nil, sha: r.sha,
            startedAt: r.startedAt, completedAt: r.completedAt, ref: "release/2.4", provider: "github",
            externalUrl: "https://github.com/acme/mobile/actions/runs/1207", externalAccess: "write",
            title: "Bump the widget to 2.4.1", createdAt: r.createdAt, conclusion: r.conclusion
        )
        return CiRunView.Model(run: run, repository: "acme/mobile", pullRequest: nil, author: nil, jobs: CiRun.specimenJobs)
    }

    var body: some View {
        PushedSpecimen {
            ZStack {
                AppBackground()
                CiRunPage(
                    model: model,
                    selected: queue ? CiRunView.queueSpecimenSelected : CiRun.specimenSelected,
                    log: queue ? CiRunView.queueSpecimenLog : CiRun.specimenLog,
                    now: WireTimestamps.parse(queue ? CiRunView.queueSpecimenNow : CiRun.specimenNow) ?? Date(),
                    jobOpen: jobOpen
                )
            }
            .modifier(CiRunHeader(model: model))
        }
        .accessibilityIdentifier("ci-run-specimen")
    }
}

/// #EXP-2172 (`sg_ci`): ci-page.json `scenario`, #EXP-2665 the runs list,
/// as a phone draws it under the route's own pushed header (#EXP-2169:
/// Devices' header); the pickers work.
struct CiPageSpecimens: View {
    @State private var state = CiPageView.State(phone: true)

    var body: some View {
        PushedSpecimen {
            ZStack {
                AppBackground()
                CiPagePage(input: CiPage.specimen, state: state, onState: { state = $0 })
            }
            .pageHeader(CiPage.Copy.title, pushed: true)
        }
        .accessibilityIdentifier("ci-page-specimen")
    }
}

/// #EXP-2169: a specimen page one push deep, so it wears the route's pushed
/// header (THE round back, the title left) as the live screen does.
struct PushedSpecimen<Content: View>: View {
    @ViewBuilder let content: () -> Content

    var body: some View {
        NavigationStack(path: .constant(["page"])) {
            Color.clear
                .navigationDestination(for: String.self) { _ in
                    content()
                        // A preset path skips the push: pin the inline title.
                        .navigationBarTitleDisplayMode(.inline)
                        .bareBackButton()
                }
        }
        .preferredColorScheme(.dark)
    }
}

/// runner-settings.json `specimen`: mint's enabled runner,
/// owner viewing (a phone client: the phone notice shows).
struct RunnerSettingsSpecimens: View {
    var body: some View {
        VStack(alignment: .leading, spacing: 24) {
            RunnerSettingsView(
                caps: RunnerSettings.specimenCaps,
                kind: RunnerSettings.specimenKind,
                platform: RunnerSettings.specimenPlatform,
                settings: RunnerSettings.specimenSettings,
                owner: true
            )
            // #EXP-2816 (`specimen.unsupported`): the desktop app on Windows,
            // its runner off = the one muted line.
            RunnerSettingsView(
                caps: RunnerSettings.specimenCaps,
                kind: RunnerSettings.specimenUnsupportedKind,
                platform: RunnerSettings.specimenUnsupportedPlatform,
                settings: .defaults,
                owner: true
            )
        }
        .accessibilityIdentifier("runner-settings-specimen")
    }
}

/// #EXP-2169 (`sg_repo-runs`): acme/engine's page on its Runs tab over
/// ci-page.json `scenario`: #EXP-2665 the runs list of that repository.
struct RepoRunsSpecimens: View {
    @State private var filter = CiPage.RunsFilter.all

    var body: some View {
        PushedSpecimen {
            ZStack {
                AppBackground()
                VStack(spacing: 0) {
                    RepoTabStrip(tab: .runs)
                    ScrollView {
                        RepoRunsView(input: CiPage.specimen, repositoryId: "repo-engine", filter: filter, onFilter: { filter = $0 })
                            .padding(16)
                    }
                }
            }
            .pageHeader("acme/engine", pushed: true)
        }
        .accessibilityIdentifier("repo-runs-specimen")
    }
}

/// #EXP-1617 (repo-ci.json, `sg_repo-ci`): the Settings tab's CI section of a
/// GitHub repo over the same runs, a manager viewing (required `build`, two
/// secrets, Report to GitHub on, GitHub Actions on team devices off).
struct RepoCiSpecimens: View {
    @State private var settings = RepoCiSettings(
        config: RepoCiConfig(requiredChecks: RepoCi.specimenRequired, githubStatuses: true, actionsRunners: false),
        secrets: RepoCi.specimenSecrets,
        // #EXP-2724: the server's `checks` = each pipeline's newest run's checks.
        checks: RepoCi.requiredSuggestions(RepoCi.specimenRuns, jobs: RepoCi.specimenJobs, required: [])
    )

    /// #EXP-2176: the Settings tab's sync section above it, a mirror that
    /// last synced 2h ago and then failed (every row + the error Alert).
    @State private var sync = EcodeRepoSettings.Sync(
        mode: .mirror,
        url: "https://github.com/acme/engine",
        lastSyncedAt: ISO8601DateFormatter().string(from: Date().addingTimeInterval(-2 * 3600)),
        lastError: "! [remote rejected] main -> main (protected branch hook declined)",
        hasToken: false
    )

    var body: some View {
        VStack(alignment: .leading, spacing: 24) {
            RepoSyncSection(sync: sync, empty: false, isOwner: true, busy: false) { mode, url, _ in
                sync = EcodeRepoSettings.Sync(
                    mode: mode, url: url, lastSyncedAt: sync.lastSyncedAt, lastError: sync.lastError, hasToken: sync.hasToken
                )
            }
            ciSection
        }
        .accessibilityIdentifier("repo-ci-specimen")
    }

    private var ciSection: some View {
        RepoCiSectionView(
            provider: "github",
            runs: RepoCi.specimenRuns,
            settings: settings,
            manager: true,
            onSetRequired: { settings.config.requiredChecks = $0 },
            onSetSwitch: { key, on in
                switch key {
                case .githubStatuses: settings.config.githubStatuses = on
                case .actionsRunners: settings.config.actionsRunners = on
                case .pullRequestSecrets: settings.config.pullRequestSecrets = on
                }
            }
        )
    }
}
