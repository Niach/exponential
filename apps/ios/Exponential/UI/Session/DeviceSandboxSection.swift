import ExpCore
import ExpUI
import SwiftUI

// #EXP-2231 (fixtures/device-sandbox.json UI ×4, web
// `components/devices/device-sandbox.tsx`): the Sandbox group of a server's
// Device settings, right under Sharing: THE toggle row (`copy.toggle`, no
// subtitle; THE badge beside it only when `unavailable`), then while it is on
// the `copy.hosts` row holding THE ChipInput (a genUI surface like the CI
// runner's labels, refused entries inline). Turning it off confirms first
// (the host's `offPrompt`); every string is the fixture's.

/// The group's rows as drawn (also the `device-sandbox` specimen).
struct DeviceSandboxRows: View {
    let checked: Bool
    /// The device's owner: the only one who turns it off and edits the hosts.
    let owner: Bool
    /// An owner of a team the device is shared with: the switch only while off.
    var teamOwner = false
    let badge: (badge: DeviceSandbox.Badge, tone: DeviceSandbox.Tone)?
    let hosts: [String]
    var busy = false
    /// The specimen: the hosts field opens on its inline refusal.
    var hostsRefused = false
    /// The switch moved (turning off is confirmed by the host first).
    let onToggle: (Bool) -> Void
    let onHosts: ([String]) -> Void

    var body: some View {
        let mayToggle = owner || (teamOwner && !checked)
        HStack(spacing: 8) {
            Text(DeviceSandbox.Copy.toggle)
                .foregroundStyle(.white.opacity(TextOpacity.primary))
                .lineLimit(1)
            // The switch says on or off; the badge speaks only when the
            // sandbox cannot run here.
            if badge?.badge == .unavailable {
                SandboxBadgeTag(badge)
            }
            Spacer(minLength: 8)
            GlassToggleRow(
                nil,
                isOn: Binding(get: { checked }, set: { onToggle($0) })
            )
            .disabled(!mayToggle || busy)
            .accessibilityLabel(DeviceSandbox.Copy.toggle)
            .accessibilityIdentifier("device-settings-sandbox")
        }
        if checked && owner {
            DeviceSandboxHostsField(hosts: hosts, disabled: busy, initialRefused: hostsRefused, onChange: onHosts)
        }
    }
}

/// THE ChipInput of `copy.hosts`: the bound `values` are the stored hosts, so
/// a refused or normalised entry is rewritten in the field.
struct DeviceSandboxHostsField: View {
    let hosts: [String]
    let disabled: Bool
    var initialRefused = false
    let onChange: ([String]) -> Void

    @State private var refused: Bool?
    @State private var handle = CiSurfaceHandle()

    private static func values(_ hosts: [String]) -> CardJSON { .array(hosts.map(CardJSON.string)) }

    var body: some View {
        CiSurface(
            surfaceId: DeviceSandbox.hostsId,
            tree: DeviceSandbox.hostsTree(disabled: disabled, refused: refused ?? initialRefused),
            data: [String(DeviceSandbox.hostsPath.dropFirst()): Self.values(hosts)],
            handle: handle
        ) { name, _, payload in
            guard let next = DeviceSandbox.hostsAfter(event: name, payload: payload) else { return }
            refused = next.refused
            // The stored hosts win in the field.
            handle.setData(DeviceSandbox.hostsPath, Self.values(next.hosts))
            if next.hosts != hosts { onChange(next.hosts) }
        }
        .onChange(of: hosts) { _, stored in
            handle.setData(DeviceSandbox.hostsPath, Self.values(stored))
        }
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier(DeviceSandbox.hostsId)
    }
}
