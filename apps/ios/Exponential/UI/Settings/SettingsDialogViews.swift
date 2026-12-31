import ExpCore
import ExpUI
import SwiftUI

// #EXP-2549 (settings-nav.json `dialog`): the phones' settings layer is the
// app's stack: the LIST (`SettingsTabView`) → a PAGE pushed over it: the
// title ONCE in the top bar, the muted description (`SettingsDialog.pageHead`)
// as the page's first line, then the page's own content.

extension EnvironmentValues {
    /// The team a team settings page names in its head (`{team}`).
    @Entry var settingsTeamName: String?
}

/// A settings page's head line: its muted description, the page's FIRST
/// LINE (it scrolls with the content, Android `SettingsPageLead`).
struct SettingsPageLead: View {
    let description: String

    var body: some View {
        if !description.isEmpty {
            Text(description)
                .font(.expSubheadline)
                .foregroundStyle(.white.opacity(TextOpacity.secondary))
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding(.horizontal, 4)
                .accessibilityIdentifier("settings-page-description")
        }
    }
}

extension View {
    /// A Form page's head line (a Form has no first line of its own): the
    /// muted description pinned under the top bar's title, on the page's
    /// ground so rows scrolling up pass under it.
    func settingsPageHead(_ description: String) -> some View {
        safeAreaInset(edge: .top, spacing: 0) {
            if !description.isEmpty {
                Text(description)
                    .font(.expSubheadline)
                    .foregroundStyle(.white.opacity(TextOpacity.secondary))
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .padding(.horizontal, 20)
                    .padding(.top, 4)
                    .padding(.bottom, 8)
                    .background(GlassTokens.backgroundTop)
                    .accessibilityIdentifier("settings-page-description")
            }
        }
    }

    /// The head of a dialog page by id (personal pages: no team).
    func settingsPageHead(page: String, team: String? = nil) -> some View {
        settingsPageHead(SettingsDialog.pageHead(page, team: team).description)
    }
}

/// ONE settings page's chrome (#EXP-2549): the app background, the
/// scrolling column, the title once in the top bar, the muted description
/// as the first line. In a search (`settingsFilter`) the page draws only its
/// content, stacked with no gap (each band's `.settingsBand()` carries its
/// own), inside the results' band.
struct SettingsPageScaffold<Content: View>: View {
    let title: String
    let description: String
    /// #EXP-2998: the team the page changes, before its name in the title.
    var glyph: PageHeaderGlyphKind?
    var spacing: CGFloat = 24
    @ViewBuilder let content: Content
    @Environment(\.settingsFilter) private var filter

    var body: some View {
        if filter != nil {
            VStack(alignment: .leading, spacing: 0) {
                content
            }
            .frame(maxWidth: .infinity, alignment: .leading)
        } else {
            ZStack {
                AppBackground()
                ScrollView {
                    VStack(alignment: .leading, spacing: spacing) {
                        SettingsPageLead(description: description)
                        content
                    }
                    .padding(16)
                }
            }
            // settings-nav.json `dialog` HEAD: the head once, in the top bar;
            // a personal page's muted description as the first line.
            .pageHeader(title, pushed: true, glyph: glyph)
        }
    }
}

/// A device's whole settings as a PAGE of the layer (Settings › Devices ›
/// a device): today's device settings, the device's name as the title.
struct DeviceSettingsPage: View {
    let deviceId: String

    @Environment(AppDependencies.self) private var deps
    @Environment(TeamState.self) private var teamState
    @Environment(\.accountId) private var accountId
    @State private var viewModel: AgentsViewModel?

    var body: some View {
        Group {
            if let viewModel, viewModel.devices != nil {
                DeviceSettingsSheet(viewModel: viewModel, deviceId: deviceId, teams: teamState.teams, asPage: true)
            } else {
                ZStack { AppBackground() }
                    .pageHeader("", pushed: true)
            }
        }
        .onAppear {
            if viewModel == nil {
                viewModel = AgentsViewModel(accountId: accountId, userId: deps.auth.userId(forAccountId: accountId), db: deps.db)
            }
            viewModel?.devicesApi = deps.devicesApi
            viewModel?.startObserving()
        }
        .onDisappear { viewModel?.stopObserving() }
    }
}
