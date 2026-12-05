import ExpCore
import ExpUI
import SwiftUI

/// #EXP-2231 (`sg_device-sandbox`, web `?dev=device-sandbox`): the
/// fixture's states, each under its case name. Live, the group sits under
/// Sharing in a server's Device settings, the badge on the Devices cards and
/// the device pickers, the chip in the session header. Capture only.
struct DeviceSandboxSpecimens: View {
    @State private var checked = true
    @State private var hosts = ["registry.lan:5000", "192.168.1.20:5432"]

    private static func badge(_ shared: Bool, _ sandbox: Bool, _ available: Bool) -> (badge: DeviceSandbox.Badge, tone: DeviceSandbox.Tone)? {
        DeviceSandbox.badge(shared: shared, sandbox: sandbox, available: available)
    }

    var body: some View {
        Form {
            group("shared, sandboxed · shared, full access · shared, sandbox on but unavailable") {
                // The badges never shrink: two lines on a phone.
                VStack(alignment: .leading, spacing: 8) {
                    HStack(spacing: 6) {
                        DeviceTag("Shared")
                        SandboxBadgeTag(Self.badge(true, true, true))
                    }
                    HStack(spacing: 6) {
                        SandboxBadgeTag(Self.badge(true, false, true))
                        SandboxBadgeTag(Self.badge(true, true, false))
                    }
                }
            }
            group("a teammate's tree on a sandboxed device") {
                VStack(alignment: .leading, spacing: 10) {
                    HStack(spacing: 6) {
                        Text("Sort today's widget reports")
                            .font(.expHeadline)
                            .foregroundStyle(.white)
                            .lineLimit(1)
                        SandboxSessionChip(device: "Acme build server", compact: false)
                    }
                    HStack(spacing: 6) {
                        Text("Sort today's widget reports")
                            .font(.expHeadline)
                            .foregroundStyle(.white)
                            .lineLimit(1)
                        SandboxSessionChip(device: "Acme build server")
                    }
                }
            }
            group("shared, sandboxed") {
                DeviceSandboxRows(
                    checked: checked, owner: true, badge: Self.badge(true, checked, true), hosts: hosts,
                    onToggle: { checked = $0 }, onHosts: { hosts = $0 }
                )
            }
            group("no port") {
                DeviceSandboxRows(checked: true, owner: true, badge: Self.badge(true, true, true), hosts: [], hostsRefused: true, onToggle: { _ in }, onHosts: { _ in })
            }
            group("shared, sandbox on but unavailable") {
                DeviceSandboxRows(checked: true, owner: true, badge: Self.badge(true, true, false), hosts: [], onToggle: { _ in }, onHosts: { _ in })
            }
            group("shared, full access") {
                DeviceSandboxRows(checked: false, owner: true, badge: Self.badge(true, false, true), hosts: [], onToggle: { _ in }, onHosts: { _ in })
            }
            group("a team owner turns it on") {
                DeviceSandboxRows(checked: false, owner: false, teamOwner: true, badge: Self.badge(true, false, true), hosts: [], onToggle: { _ in }, onHosts: { _ in })
            }
            group("a member never changes it") {
                DeviceSandboxRows(checked: true, owner: false, badge: Self.badge(true, true, true), hosts: [], onToggle: { _ in }, onHosts: { _ in })
            }
        }
        .scrollContentBackground(.hidden)
        .listSectionSpacing(8)
        .tint(DesignTokens.Palette.primary)
        .preferredColorScheme(.dark)
    }

    private func group(_ name: String, @ViewBuilder content: () -> some View) -> some View {
        Section {
            content()
        } header: {
            GlassSectionHeader(name)
        }
        .listRowBackground(glassFormRowFill)
    }
}
