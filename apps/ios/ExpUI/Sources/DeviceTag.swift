import ExpCore
import SwiftUI

// THE tag of a device card (web my-machines.tsx `Shared`, device-sandbox.tsx
// `DEVICE_TAG_CLASS`): a hairline border, a small radius, never a filled
// pill. #EXP-2231 (device-sandbox.json THE BADGE): ONE size everywhere (web
// `h-5 text-xs`, 12pt icons): the Shared tag, the sandbox badge (muted with
// the shield when sandboxed, the warning tone else) and the session header's
// chip all wear it.

public enum DeviceTagTokens {
    public static let height: CGFloat = 20
    public static let font: CGFloat = 12
    public static let icon: CGFloat = 12
    public static let radius: CGFloat = 4
    public static let hPadding: CGFloat = 6
    public static let gap: CGFloat = 4
}

public struct DeviceTag: View {
    public enum Tone: Equatable, Sendable { case muted, warning }

    let text: String
    let icon: String?
    let tone: Tone

    public init(_ text: String, icon: String? = nil, tone: Tone = .muted) {
        self.text = text
        self.icon = icon
        self.tone = tone
    }

    public var body: some View {
        HStack(spacing: DeviceTagTokens.gap) {
            if let icon {
                AppIcon(icon, size: DeviceTagTokens.icon)
                    .accessibilityHidden(true)
            }
            Text(text)
                .font(.exp(size: DeviceTagTokens.font))
                .lineLimit(1)
        }
        .fixedSize()
        .foregroundStyle(DeviceTag.foreground(tone))
        .padding(.horizontal, DeviceTagTokens.hPadding)
        .frame(height: DeviceTagTokens.height)
        .overlay(
            RoundedRectangle(cornerRadius: DeviceTagTokens.radius)
                .strokeBorder(DeviceTag.border(tone), lineWidth: 1)
        )
    }

    /// Web `text-muted-foreground` / `text-yellow-400`.
    static func foreground(_ tone: Tone) -> Color {
        tone == .warning ? DesignTokens.Semantic.yellow : DesignTokens.Palette.mutedForeground
    }

    /// Web `border-border/60` / `border-yellow-400/40`.
    static func border(_ tone: Tone) -> Color {
        tone == .warning ? DesignTokens.Semantic.yellow.opacity(0.4) : DesignTokens.Palette.border.opacity(0.6)
    }
}

/// #EXP-2231: THE sandbox badge of a shared device (nothing for an unshared
/// one): `copy.badge.*`, the shield before `Sandboxed`.
public struct SandboxBadgeTag: View {
    let badge: (badge: DeviceSandbox.Badge, tone: DeviceSandbox.Tone)?

    public init(_ badge: (badge: DeviceSandbox.Badge, tone: DeviceSandbox.Tone)?) {
        self.badge = badge
    }

    public init(device: SteerDevice) {
        self.badge = device.sandboxBadge
    }

    public var body: some View {
        if let badge {
            DeviceTag(
                badge.badge.text,
                icon: badge.badge == .sandboxed ? DeviceSandbox.shieldIcon : nil,
                tone: badge.tone == .warning ? .warning : .muted
            )
            .accessibilityIdentifier("device-sandbox-badge")
        }
    }
}

/// #EXP-2231: a sandboxed session's header chip: THE tag, same size, the
/// shield then `copy.sessionChip`. `compact` (a phone's short header) shows
/// only the shield, the text its accessibility label, so the title keeps its
/// room.
public struct SandboxSessionChip: View {
    let device: String
    /// nil = the size class decides (a compact width is a phone's header).
    let forcedCompact: Bool?

    @Environment(\.horizontalSizeClass) private var sizeClass

    public init(device: String?, compact: Bool? = nil) {
        self.device = device ?? ""
        self.forcedCompact = compact
    }

    private var compact: Bool { forcedCompact ?? (sizeClass != .regular) }

    public var body: some View {
        let text = DeviceSandbox.Copy.sessionChip(device: device)
        HStack(spacing: DeviceTagTokens.gap) {
            AppIcon(DeviceSandbox.shieldIcon, size: DeviceTagTokens.icon)
            if !compact {
                Text(text)
                    .font(.exp(size: DeviceTagTokens.font))
                    .lineLimit(1)
            }
        }
        .fixedSize()
        .foregroundStyle(DeviceTag.foreground(.muted))
        .padding(.horizontal, compact ? 0 : DeviceTagTokens.hPadding)
        .frame(height: DeviceTagTokens.height)
        .overlay(
            RoundedRectangle(cornerRadius: DeviceTagTokens.radius)
                .strokeBorder(compact ? Color.clear : DeviceTag.border(.muted), lineWidth: 1)
        )
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(text)
        .accessibilityIdentifier("session-sandbox-chip")
    }
}
