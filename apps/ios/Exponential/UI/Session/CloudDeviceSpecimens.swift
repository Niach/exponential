import ExpCore
import ExpUI
import SwiftUI

/// #EXP-2369 (`sg_cloud-device`, web `?dev=cloud-device`): the fixture's
/// `specimen` views through the seam, each drawn by the real pieces: the
/// create card (S picked), the progress card, the queued card, then the
/// device card for `page` and for `limit`. One phone screen holds either
/// half: `sg_cloud-device` = the create cards (#EXP-2372: also `cloning`, a
/// running device on the Repository step, and `firstPrompt`, the starter
/// repository `specimen.starterRemote` with Write the first prompt),
/// `sg_cloud-device-page` (`page: true`) = the two device cards. Capture only.
struct CloudDeviceSpecimens: View {
    private typealias S = CloudDevice.Specimen
    var page = false

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 12) {
                if page {
                    deviceCard(S.page)
                    deviceCard(S.limit)
                    sessionAlert(S.limit)
                } else {
                    createCard(S.create)
                    createCard(S.progress)
                    createCard(S.queued)
                    createCard(S.cloning)
                    createCard(S.firstPrompt, starter: true)
                }
            }
            .padding()
        }
        // Five create cards outgrow a phone screen: the shot opens at the
        // bottom so the first-prompt card (#EXP-2372) is whole in it.
        .defaultScrollAnchor(page ? .top : .bottom)
        .preferredColorScheme(.dark)
        .tint(DesignTokens.Palette.primary)
    }

    private func createCard(_ mine: CloudDevice.View?, starter: Bool = false) -> some View {
        // #EXP-2502: the section has no frame of its own; here it sits in the
        // card that hosts it (the team-setup step card, the Add device sheet).
        CloudDeviceCreateCard()
            .environment(\.cloudDeviceSource, .specimen(mine: mine, starter: starter))
            .padding(10)
            .frame(maxWidth: .infinity, alignment: .leading)
            .glassCard()
    }

    /// AT A SESSION (`sessionAlert`): the same Alert in THE inline slot over
    /// a session's composer (AgentSessionView `composerAlert`), inert here.
    @ViewBuilder
    private func sessionAlert(_ view: CloudDevice.View) -> some View {
        if let alert = CloudDevice.limitAlert(tier: view.tier, activeSeconds: view.activeSeconds, periodEnd: view.periodEnd) {
            CiSurface(
                surfaceId: "cloud-device-session-limit-specimen",
                tree: WeeklyUsage.alertTree(alert.composerAlert, testId: CloudDeviceUsage.limitTestId)
            ) { _, _, _ in }
            .accessibilityIdentifier("cloud-device-session-limit")
        }
    }

    /// The Devices card's cloud form (AgentsView `deviceCard`).
    private func deviceCard(_ view: CloudDevice.View) -> some View {
        VStack(alignment: .leading, spacing: 12) {
            DeviceCardHeader(
                icon: DeviceIconDisplay.iconName(icon: nil, kind: "cloud"),
                name: CloudDevice.Copy.title,
                version: "0.14.22",
                accessibilityName: CloudDevice.Copy.title
            ) {
                CloudDeviceBadges(view: view)
            } trailing: {
                DeviceCardMenu(
                    deviceId: "cloud",
                    deviceName: CloudDevice.Copy.title,
                    updateItem: nil,
                    updating: false,
                    onUpdate: {},
                    onSettings: {},
                    onRemoveFromTeam: nil,
                    cloudItems: CloudDevice.menuItems(state: view.state)
                )
            }
            CloudDeviceUsage(view: view)
        }
        .padding(DevicesList.Card.padding)
        .frame(maxWidth: .infinity, alignment: .leading)
        .glassCard()
        .environment(\.cloudDeviceSource, .specimen(mine: view, devices: ["cloud": view]))
    }
}
