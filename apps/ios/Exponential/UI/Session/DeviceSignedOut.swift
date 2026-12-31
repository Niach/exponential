import ExpCore
import ExpUI
import SwiftUI

// #EXP-2873 (devices-list.json `signedOut`): a device whose sign-in was
// ended: its status line, and the notice where the viewer's own device opens
// (the settings sheet, a cloud device's card).

/// The status line of a signed-out device, in warning tone.
struct DeviceSignedOutLine: View {
    let line: String

    init(_ line: String) { self.line = line }

    var body: some View {
        Text(line)
            .font(.expCaption)
            .foregroundStyle(DesignTokens.Semantic.yellow)
            .lineLimit(1)
            .accessibilityIdentifier("device-signed-out")
    }
}

/// The notice in the warning look of the limit Alert (`WeeklyUsage.alertTree`):
/// a server's copyable command, a cloud device's Reset.
struct DeviceSignedOutNotice: View {
    /// The device's kind; `cloud` = a cloud device.
    let kind: String
    /// The server the command names (nil = this account's).
    var origin: String?
    var cloud: CloudDevice.View?

    @Environment(AppDependencies.self) private var deps
    @Environment(\.accountId) private var accountId

    var body: some View {
        let alert = DevicesList.signedOutAlert(
            kind: kind, origin: origin ?? ServerInstallSnippet.origin(accountId: accountId, auth: deps.auth) ?? ""
        )
        HStack(alignment: .top, spacing: 8) {
            AppIcon(AppIcons.uiWarning, size: AppIcon.Size.small)
                .foregroundStyle(DesignTokens.Semantic.yellow)
                .padding(.top, 2)
            VStack(alignment: .leading, spacing: 4) {
                Text(alert.title)
                    .font(.expSubheadline.weight(.medium))
                    .foregroundStyle(.ink)
                Text(alert.body)
                    .font(.expSubheadline)
                    .foregroundStyle(.ink(TextOpacity.secondary))
                    .fixedSize(horizontal: false, vertical: true)
                if let command = alert.command {
                    CopyCommandLine(command, identifier: "device-signed-out-command") {
                        Platform.copyToPasteboard(command)
                    }
                }
                if let cloud {
                    CloudResetButton(view: cloud)
                        .padding(.top, 4)
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
        }
        .padding(12)
        .background(DesignTokens.Palette.card, in: RoundedRectangle(cornerRadius: 12))
        .overlay(
            RoundedRectangle(cornerRadius: 12)
                .strokeBorder(DesignTokens.Semantic.yellow.opacity(0.6), lineWidth: GlassTokens.hairline)
        )
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("device-signed-out-alert")
    }
}

/// The notice's way to Reset, behind the same question as the card menu's and
/// disabled where that one is.
private struct CloudResetButton: View {
    let view: CloudDevice.View

    @Environment(\.cloudDeviceSource) private var source
    @Environment(\.toaster) private var toaster
    @State private var confirm: CloudDeviceConfirm?

    var body: some View {
        let enabled = CloudDevice.menuItems(state: view.state).contains { $0.key == "reset" && $0.enabled }
        GlassPill(CloudDevice.Copy.resetConfirm, size: .sm, mode: .action {
            confirm = CloudDeviceConfirm(action: "reset")
        }, enabled: enabled)
        .fixedSize()
        .accessibilityIdentifier("cloud-device-signed-out-reset")
        .cloudDeviceConfirm($confirm) { key in
            if let action = CloudDeviceSource.Action(key: key) { source.run(action, toaster: toaster) }
        }
    }
}

/// Capture only (`sg_device-signed-out`, web `?dev=device-signed-out`): the
/// notice by kind, then the card of an own and of a teammate's server.
struct DeviceSignedOutSpecimens: View {
    var body: some View {
        ZStack {
            AppBackground()
            ScrollView {
                VStack(alignment: .leading, spacing: 12) {
                    DeviceSignedOutNotice(kind: "server", origin: "https://app.exponential.at")
                    DeviceSignedOutNotice(kind: "desktop")
                    DeviceSignedOutNotice(kind: "cloud", cloud: CloudDevice.Specimen.page)
                    card("Build server", mine: true)
                    card("Team server", mine: false)
                }
                .padding()
            }
        }
        .tint(DesignTokens.Palette.primary)
    }

    /// The Devices card's header (AgentsView `deviceCard`).
    private func card(_ name: String, mine: Bool) -> some View {
        DeviceCardHeader(
            icon: DeviceIconDisplay.iconName(icon: nil, kind: "server"),
            name: name,
            version: "0.14.226",
            muted: true,
            accessibilityName: name
        ) {
            if let line = DevicesList.signedOutLine(signedOut: true, mine: mine) {
                DeviceSignedOutLine(line)
            }
        } trailing: {
            if mine {
                DeviceCardMenu(
                    deviceId: name, deviceName: name, updateItem: nil, updating: false,
                    onUpdate: {}, onSettings: {}, onRemoveFromTeam: nil
                )
            }
        }
        .padding(DevicesList.Card.padding)
        .frame(maxWidth: .infinity, alignment: .leading)
        .glassCard()
    }
}
