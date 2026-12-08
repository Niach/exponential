import ExpCore
import ExpUI
import SwiftUI

// #EXP-2582 (devices-list.json `lanes`): a device's job queue as THE genUI
// Section of Rows (`DevicesList.lanesTree`), after the readiness block and
// the genUI model block of the device's settings. No `doctor.lanes` = no
// section. The times run on this phone's clock (`DevicesList.laneRows`), ticking every second.

struct DeviceLanesSection: View {
    let lanes: [DeviceDoctor.Lane]?
    /// Capture only: a fixed clock instead of the ticking one.
    var now: Date?

    var body: some View {
        if lanes != nil {
            if let now {
                surface(now)
            } else {
                TimelineView(.periodic(from: .now, by: 1)) { context in
                    surface(context.date)
                }
            }
        }
    }

    private func surface(_ now: Date) -> some View {
        let view = DevicesList.laneRows(lanes, now: now)
        return CiSurface(surfaceId: "device-lanes", tree: DevicesList.lanesTree(count: view.count, rows: view.rows)) { _, _, _ in }
            .accessibilityElement(children: .contain)
            .accessibilityIdentifier("device-lanes")
    }
}

/// Capture only (`-uiTestingStyleguide device-lanes`): the first
/// `lanes.cases` input at its own `now`.
struct DeviceLanesSpecimens: View {
    static let now = DevicesList.parseIso("2026-12-08T12:00:00.000Z") ?? Date()
    static let lanes: [DeviceDoctor.Lane] = [
        .init(laneClass: "ios", state: "free"),
        .init(laneClass: "android", state: "free"),
        .init(laneClass: "heavy", state: "running", owner: "d4ef444c", since: "2026-12-08T11:48:00.000Z"),
        .init(laneClass: "heavy", state: "waiting", owner: "e9738662", since: "2026-12-08T11:52:00.000Z", place: 1),
        .init(laneClass: "heavy", state: "waiting", owner: "306f1d50", since: "2026-12-08T11:57:00.000Z", place: 2),
        .init(laneClass: "light", state: "running", owner: "25981acd", since: "2026-12-08T11:59:20.000Z"),
    ]

    var body: some View {
        DeviceLanesSection(lanes: Self.lanes, now: Self.now)
    }
}

/// Capture only (`-uiTestingStyleguide device-saturated`): a shared, online
/// card whose doctor holds the `saturated` row, beside a calm one.
struct DeviceSaturatedSpecimens: View {
    private static let saturated = ["git", "saturated"]

    var body: some View {
        VStack(spacing: DevicesList.Card.gap) {
            card("mint", doctorKeys: Self.saturated)
            card("macbook", doctorKeys: ["git"])
        }
    }

    private func card(_ name: String, doctorKeys: [String]) -> some View {
        DeviceCardHeader(
            icon: AppIcons.uiDevice,
            name: name,
            version: "0.14.212",
            outdated: false,
            accessibilityName: name
        ) {
            HStack(spacing: 6) {
                DeviceOnlineStatus()
                    .font(.expCaption)
                    .foregroundStyle(.white.opacity(TextOpacity.tertiary))
                DeviceTag("Shared")
                if let badge = DevicesList.saturatedBadge(online: true, doctorKeys: doctorKeys) {
                    CatalogBadge(text: badge.text, icon: badge.icon, variant: badge.variant)
                }
            }
        } trailing: {
            Color.clear.frame(width: DevicesList.Card.iconSize, height: DevicesList.Card.iconSize)
        }
        .padding(DevicesList.Card.padding)
        .frame(maxWidth: .infinity, alignment: .leading)
        .glassCard()
    }
}
